//! Writing characters to the database (`save_manager.cpp` and
//! `iologindata_save_player.cpp`): the logout, the periodic save, the shutdown
//! and `player:save()` all write the same thing.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use sqlx::MySqlPool;

use crate::creatures::creature::Creature;
use crate::creatures::player::combat_state::now_ms;
use crate::creatures::player::player::{DeathRules, Player};
use crate::creatures::player::systems::proficiency_shape::proficiencies_to_blob;
use crate::database::appearance::PlayerAppearance;
use crate::database::models::{PlayerItemRow, PlayerPreyRow, PlayerRow, PlayerStorageRow};
use crate::database::progress::{self, ProgressRow};
use crate::database::{queries, with_deadlock_retry_anyhow};
use crate::game::game::GameWorld;
use crate::server::protocol::game_loop::{
    build_depot_rows, build_player_container_rows, build_player_item_list_rows, build_player_item_rows, build_player_prey_rows,
    build_player_storage_rows,
};
use crate::utils::definitions::{CreatureId, Position};

const SKULL_RED: u8 = 4;
const SKULL_BLACK: u8 = 5;
/// Outfits past this are a corrupted value, and the old one stays.
const LAST_LOOK_TYPE: u16 = 10_000;

/// The number of the last save of each character that reached the database.
/// Saves run in the background, and an old one must not undo a newer one.
static WRITTEN: Mutex<Option<HashMap<i32, Arc<tokio::sync::Mutex<u64>>>>> = Mutex::new(None);
static NEXT_SAVE: AtomicU64 = AtomicU64::new(1);

fn written(player_id: i32) -> Arc<tokio::sync::Mutex<u64>> {
    WRITTEN.lock().get_or_insert_default().entry(player_id).or_default().clone()
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A character as it goes to the database.
pub(crate) struct PlayerSave {
    number: u64,
    logging_out: bool,
    row: PlayerRow,
    items: Vec<PlayerItemRow>,
    inbox: Vec<PlayerItemRow>,
    depot: Vec<PlayerItemRow>,
    rewards: Vec<PlayerItemRow>,
    storage: Vec<PlayerStorageRow>,
    spells: Vec<String>,
    conditions: Vec<u8>,
    /// Empty when it could not be loaded.
    wheel: Vec<u8>,
    prey: Vec<PlayerPreyRow>,
    appearance: PlayerAppearance,
    stash: Vec<(u16, u32)>,
    /// `None` when it could not be loaded.
    progress: Option<ProgressRow>,
}

impl PlayerSave {
    /// `temple` is where a dead character comes back.
    pub(crate) fn of(player: &mut Player, creature: &Creature, temple: Position) -> Self {
        let id = player.id as i32;
        player.change_held(|_| ());
        player.store_gift_of_life_cooldown();
        let mut wheel = Vec::new();
        if player.wheel.loaded {
            player.save_wheel_gems();
            wheel = player.wheel.save_slot_points();
        }
        let mut spells: Vec<String> = player.learned_spells.iter().cloned().collect();
        spells.sort_unstable();
        Self {
            number: NEXT_SAVE.fetch_add(1, Ordering::Relaxed),
            logging_out: false,
            items: build_player_item_rows(id, player),
            inbox: build_player_container_rows(id, &player.depot_inbox),
            depot: build_depot_rows(id, player),
            rewards: build_player_item_list_rows(id, 0, &player.lasting_rewards(now_ms())),
            storage: build_player_storage_rows(id, player, &creature.name),
            spells,
            conditions: crate::game::condition_blob::serialize(&creature.conditions),
            wheel,
            prey: build_player_prey_rows(id, player),
            appearance: PlayerAppearance::from_storage(&player.storage),
            stash: player.stash_items.iter().map(|(&item, &count)| (item, count)).collect(),
            progress: player.progress.loaded.then(|| ProgressRow::of(player)),
            row: player_row(player, creature, temple),
        }
    }

    /// The last save of a session also closes it.
    fn closing(mut self, session_started_at: u64) -> Self {
        let now = unix_now();
        self.logging_out = true;
        self.row.lastlogout = now;
        self.row.onlinetime = now.saturating_sub(session_started_at).min(i32::MAX as u64) as i32;
        self
    }

    pub(crate) async fn write(&self, pool: &MySqlPool) -> anyhow::Result<()> {
        let id = self.row.id;
        let turn = written(id);
        let mut last = turn.lock().await;
        if *last > self.number {
            return Ok(());
        }
        // Sample characters are never written, see `players.save`.
        if self.row.save != 0 {
            with_deadlock_retry_anyhow(|| self.write_rows(pool)).await?;
        } else if self.logging_out {
            queries::save_player_lastlogin_only(pool, id, self.row.lastlogin, self.row.lastip).await?;
        }
        *last = self.number;
        Ok(())
    }

    async fn write_rows(&self, pool: &MySqlPool) -> anyhow::Result<()> {
        let mut tx = pool.begin().await?;
        queries::save_player_all(
            &mut tx,
            &self.row,
            &self.items,
            &self.inbox,
            &self.storage,
            &self.spells,
            &self.conditions,
            &self.depot,
            &self.rewards,
            &self.wheel,
            &self.prey,
            &self.appearance,
        )
        .await?;
        queries::save_player_stash(&mut tx, self.row.id, &self.stash).await?;
        if let Some(progress) = &self.progress {
            progress::save(&mut tx, self.row.id as u32, progress).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Write it, and say it in the log when that fails.
    async fn write_or_warn(&self, pool: &MySqlPool) -> bool {
        let saved = self.write(pool).await;
        if let Err(e) = &saved {
            tracing::error!("Player {} was not saved: {e:#}", self.row.name);
        }
        saved.is_ok()
    }

    /// Write the last save of a session without holding the world.
    /// `done` hears about it when the character may come back.
    pub(crate) fn write_and_leave(self, done: Option<tokio::sync::oneshot::Sender<()>>) {
        let Some((pool, handle)) = GameWorld::db_context() else { return };
        handle.spawn(async move {
            if self.write_or_warn(pool).await {
                tracing::info!("Player {} saved", self.row.name);
            }
            let id = self.row.id as u32;
            let offline = with_deadlock_retry_anyhow(|| queries::set_player_online(pool, id, false)).await;
            if let Err(e) = offline {
                tracing::warn!("Player {} still shows as online: {e:#}", self.row.name);
            }
            if let Some(done) = done {
                let _ = done.send(());
            }
        });
    }
}

/// The health and mana of a character that comes back from the dead.
pub(crate) fn revived_vitals(player: &Player, creature: &Creature) -> (i32, i32) {
    if player.skull == SKULL_BLACK {
        DeathRules::from_config().black_skull_vitals(creature)
    } else {
        (creature.health_max, creature.mana_max)
    }
}

/// `last_login`, `last_ip`, `onlinetime` and `looktype` only change the row
/// when they are not 0.
fn player_row(player: &Player, creature: &Creature, temple: Position) -> PlayerRow {
    let (health, mana, position) = if player.dead {
        let (health, mana) = revived_vitals(player, creature);
        (health, mana, temple)
    } else {
        (creature.health, creature.mana, creature.position)
    };
    let lasting_skull = matches!(player.skull, SKULL_RED | SKULL_BLACK);
    let skulltime = if player.skull_time > 0 { unix_now() + player.skull_time } else { 0 };
    let look_type = player.outfit.look_type;
    let blessing = |id| player.blessing_count(id) as i8;
    let level = |skill: usize| u32::from(player.skills[skill].level);
    let tries = |skill: usize| player.skills[skill].tries;
    PlayerRow {
        id: player.id as i32,
        name: creature.name.clone(),
        account_id: player.account_id,
        group_id: i32::from(player.group_id),
        vocation: player.vocation as i32,
        health: health.max(1),
        healthmax: creature.health_max - player.get_var_stat(Player::STAT_MAX_HP),
        mana,
        manamax: creature.mana_max - player.get_var_stat(Player::STAT_MAX_MANA),
        experience: player.experience as i64,
        level: player.level as i32,
        maglevel: player.magic_level as i32,
        manaspent: player.magic_level_tries,
        soul: player.soul,
        stamina: player.stamina,
        blessings: player.blessings.len().min(i8::MAX as usize) as i8,
        blessings1: blessing(1),
        blessings2: blessing(2),
        blessings3: blessing(3),
        blessings4: blessing(4),
        blessings5: blessing(5),
        blessings6: blessing(6),
        blessings7: blessing(7),
        blessings8: blessing(8),
        lookbody: i32::from(player.outfit.look_body),
        lookfeet: i32::from(player.outfit.look_feet),
        lookhead: i32::from(player.outfit.look_head),
        looklegs: i32::from(player.outfit.look_legs),
        looktype: if look_type > LAST_LOOK_TYPE { 0 } else { i32::from(look_type) },
        lookaddons: i32::from(player.outfit.look_addons),
        posx: i32::from(position.x),
        posy: i32::from(position.y),
        posz: i32::from(position.z),
        cap: (player.capacity / 100) as i32,
        sex: player.sex as i32,
        pronoun: player.pronoun as i32,
        town_id: player.town_id as i32,
        balance: player.balance,
        // `guild_membership` has these.
        guild_id: player.guild_id,
        guild_rank: player.guild_rank,
        guild_nick: Some(player.guild_nick.clone()),
        skill_fist: level(0),
        skill_fist_tries: tries(0),
        skill_club: level(1),
        skill_club_tries: tries(1),
        skill_sword: level(2),
        skill_sword_tries: tries(2),
        skill_axe: level(3),
        skill_axe_tries: tries(3),
        skill_dist: level(4),
        skill_dist_tries: tries(4),
        skill_shielding: level(5),
        skill_shielding_tries: tries(5),
        skill_fishing: level(6),
        skill_fishing_tries: tries(6),
        skill_critical_hit_chance: level(7),
        skill_critical_hit_chance_tries: tries(7),
        skill_critical_hit_damage: level(8),
        skill_critical_hit_damage_tries: tries(8),
        skill_life_leech_chance: level(9),
        skill_life_leech_chance_tries: tries(9),
        skill_life_leech_amount: level(10),
        skill_life_leech_amount_tries: tries(10),
        skill_mana_leech_chance: level(11),
        skill_mana_leech_chance_tries: tries(11),
        skill_mana_leech_amount: level(12),
        skill_mana_leech_amount_tries: tries(12),
        lastlogin: player.session_started_at,
        lastlogout: player.last_logout,
        lastip: player.last_ip,
        onlinetime: 0,
        skull: if lasting_skull { i32::from(player.skull) } else { 0 },
        skulltime: skulltime.min(i64::MAX as u64) as i64,
        offlinetraining_time: (player.offline_training_time / 1000).min(u32::from(u16::MAX)) as u16,
        offlinetraining_skill: i32::from(player.offline_training_skill),
        manashield: creature.mana_shield,
        max_manashield: creature.max_mana_shield,
        xpboost_value: player.xpboost_value,
        xpboost_stamina: player.xpboost_stamina,
        quickloot_fallback: player.quickloot_fallback,
        lookmounthead: i32::from(player.outfit.look_mount_head),
        lookmountbody: i32::from(player.outfit.look_mount_body),
        lookmountlegs: i32::from(player.outfit.look_mount_legs),
        lookmountfeet: i32::from(player.outfit.look_mount_feet),
        lookfamiliarstype: i32::from(player.active_familiar),
        randomize_mount: player.randomize_mount,
        prey_wildcard: player.prey_cards as i32,
        task_points: player.task_points,
        boss_points: player.boss_points.min(i32::MAX as u64) as i32,
        forge_dusts: player.forge.dust,
        forge_dust_level: player.forge.dust_limit,
        weapon_proficiencies: proficiencies_to_blob(&player.weapon_proficiencies),
        isreward: player.isreward,
        save: player.save,
    }
}

impl GameWorld {
    fn player_save(&mut self, player_id: CreatureId) -> Option<PlayerSave> {
        let temple = self.temple_position(self.players.get(&player_id)?.town_id);
        let player = self.players.get_mut(&player_id)?;
        Some(PlayerSave::of(player, self.creatures.get(&player_id)?, temple))
    }

    /// The save of a session that ends now.
    pub(crate) fn closing_save(&mut self, player_id: CreatureId) -> Option<PlayerSave> {
        let started_at = self.players.get(&player_id)?.session_started_at;
        // Characters that do not come from the database.
        if started_at == 0 {
            return None;
        }
        Some(self.player_save(player_id)?.closing(started_at))
    }

    fn player_saves(&mut self) -> Vec<PlayerSave> {
        let online: Vec<CreatureId> =
            self.players.keys().copied().filter(|id| !self.offline_players.contains(id)).collect();
        online.into_iter().filter_map(|id| self.player_save(id)).collect()
    }

    /// Write everything that logging out would write, and only return when it is
    /// in the database: scripts read the tables right after it.
    pub(crate) fn save_player_now(&mut self, player_id: CreatureId) -> bool {
        let Some((pool, handle)) = Self::db_context() else { return false };
        let Some(save) = self.player_save(player_id) else { return false };
        handle.block_on(save.write_or_warn(pool))
    }

    /// C++ `SaveManager::scheduleAll`: the characters and the houses, in the
    /// background.
    pub(crate) fn save_in_background(&mut self, reason: &'static str) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let started = std::time::Instant::now();
        let saves = self.player_saves();
        tracing::info!("Saving {} players ({reason}), read in {:?}", saves.len(), started.elapsed());
        for save in saves {
            handle.spawn(async move { save.write_or_warn(pool).await });
        }
        crate::game::tick::spawn_persist_house_tile_store(self, reason);
    }

    /// Everybody leaves, whether they may or not (C++ `GAME_STATE_SHUTDOWN`).
    /// The process ends after this, so it waits for the database.
    pub(crate) fn log_everybody_out(&mut self) {
        let players: Vec<CreatureId> = self.players.keys().copied().collect();
        for &id in players.iter().filter(|id| !self.offline_players.contains(id)) {
            self.session_event_allows(id, "logout");
        }
        let Some((pool, handle)) = Self::db_context() else {
            tracing::warn!("No database: the players are not saved");
            return;
        };
        let saves: Vec<PlayerSave> = players.into_iter().filter_map(|id| self.closing_save(id)).collect();
        let saved = handle.block_on(async {
            let mut saved = 0;
            for save in &saves {
                saved += usize::from(save.write_or_warn(pool).await);
                if let Err(e) = queries::set_player_online(pool, save.row.id as u32, false).await {
                    tracing::warn!("Player {} still shows as online: {e:#}", save.row.name);
                }
            }
            saved
        });
        tracing::info!("Players saved: {saved} of {}", saves.len());
    }
}
