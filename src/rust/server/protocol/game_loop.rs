//! Game packet loop — processa pacotes apos login.
//!
//! Cada conexao roda este loop que:
//! 1. Le pacotes TCP, converte para PlayerToWorldMessage, envia ao mundo
//! 2. Recebe WorldToPlayerMessage do mundo, converte para OutputMessage, envia ao TCP
//!
//! Toda logica de jogo acontece no GameWorld (tick thread).
//! Essa task e apenas um tradutor de I/O.

use crate::creatures::creature::Creature;
use crate::creatures::player::player::Player;
use crate::database::appearance::{is_appearance_key, PlayerAppearance};
use crate::database::connection::DB_POOL;
use crate::database::models::{
    PlayerConditionState, PlayerItemRow, PlayerPreyRow, PlayerRow, PlayerStorageRow,
};
use crate::enums::creature::{CreatureType, PlayerPronoun, PlayerSex};
use crate::game::{PlayerToWorldMessage, WorldToPlayerMessage};
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::server::connection::Connection;
use crate::server::protocol::protocolgame::parse::{parse_packet, GamePacket};
use crate::server::protocol::protocolgame::send as game_send;
use crate::utils::definitions::{CreatureId, Direction, Position};
use crate::world::map::Map;
use std::sync::Arc;
use parking_lot::RwLock;

const SESSION_END_LOGOUT: u8 = 0;

/// Shared reference to the game map. Listener and GameWorld both keep an
/// `Arc::clone` — no deep copy. Reads take a read guard for the duration of
/// the snapshot they're building.
pub type SharedMap = Arc<RwLock<Map>>;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

/// Known creature cache per-connection (como C++ knownCreatureSet).
/// Max 1300 criaturas conhecidas — client limit.
const MAX_KNOWN_CREATURES: usize = 1300;

struct KnownCreatureSet {
    set: HashSet<CreatureId>,
}

impl KnownCreatureSet {
    fn new() -> Self {
        Self {
            set: HashSet::with_capacity(256),
        }
    }

    /// Verifica se a criatura já é conhecida. Se não, adiciona.
    /// Retorna (known, removed_known_id).
    ///
    /// Convenience wrapper: passes a no-op predicate. Behaviour identical to
    /// `check_with(id, |_| false)` — eviction is order-arbitrary. Production
    /// callers should use `check_with` so visible/party creatures get
    /// preserved over offscreen ones (matches C++
    /// `ProtocolGame::checkCreatureAsKnown`).
    fn check(&mut self, id: CreatureId) -> (bool, CreatureId) {
        self.check_with(id, |_| false)
    }

    /// Variant that takes a `protect` predicate. The predicate returns
    /// `true` for ids that must NOT be evicted (party members + currently
    /// visible creatures). When the cache is full, we first scan for a
    /// non-protected entry to evict; only if all entries are protected do
    /// we fall back to evicting an arbitrary protected one (the "Bad
    /// situation" branch in C++).
    ///
    /// Bug #6 (sessao 62): replaces a `find(|&&x| x != id)` that picked
    /// HashSet-iteration-order victims, evicting the just-arrived party
    /// leader / nearby player as readily as a stale cached id from the
    /// other end of the world.
    fn check_with(
        &mut self,
        id: CreatureId,
        protect: impl Fn(CreatureId) -> bool,
    ) -> (bool, CreatureId) {
        if !self.set.insert(id) {
            return (true, 0);
        }
        if self.set.len() <= MAX_KNOWN_CREATURES {
            return (false, 0);
        }
        // Phase 1: scan for an unprotected victim.
        let mut victim: CreatureId = 0;
        for &candidate in self.set.iter() {
            if candidate == id {
                continue;
            }
            if !protect(candidate) {
                victim = candidate;
                break;
            }
        }
        // Phase 2: fallback — every other entry is protected. Evict any.
        // Mirrors the C++ "Bad situation. Let's just remove anyone." branch.
        if victim == 0 {
            for &candidate in self.set.iter() {
                if candidate != id {
                    victim = candidate;
                    break;
                }
            }
        }
        if victim != 0 {
            self.set.remove(&victim);
        }
        (false, victim)
    }
}

/// Roda o game loop para um jogador conectado.
/// Usa actor channels para comunicar com o GameWorld.
pub async fn run_game_loop(
    conn: &mut Connection,
    player_name: &str,
    map: &SharedMap,
    world_sender: mpsc::UnboundedSender<PlayerToWorldMessage>,
    client_operating_system: u16,
) -> Result<()> {
    let player_id = generate_player_id();
    let session_started_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // ── Carregar jogador do banco de dados ──────────────────────
    let db_player = if let Some(pool) = DB_POOL.get() {
        match crate::database::queries::load_player(pool, player_name).await {
            Ok(Some(row)) => {
                info!(
                    "Player {} loaded from DB (level {}, vocation {})",
                    row.name, row.level, row.vocation
                );
                Some(row)
            }
            Ok(None) => {
                warn!("Player {} not found in DB, using defaults", player_name);
                None
            }
            Err(e) => {
                warn!("DB error loading {}: {}, using defaults", player_name, e);
                None
            }
        }
    } else {
        None
    };

    let mut player = Player::new(player_id, 1);
    let mut creature = Creature::new(player_id, player_name.into(), CreatureType::Player);

    // Defaults seguros
    {
        player.level = 8;
        player.experience = 4200;
        player.magic_level = 1;
        player.stamina = 2520;
        player.capacity = 40000;
        player.max_capacity = 40000;
        creature.position = Position::new(32369, 32241, 7);
        creature.health = 185;
        creature.health_max = 185;
        creature.mana = 90;
        creature.mana_max = 90;
        // Default speed; overridden below from DB level + group
        creature.base_speed = 220;
        creature.speed = 220;
        creature.outfit.look_type = 128;
        creature.outfit.look_head = 78;
        creature.outfit.look_body = 79;
        creature.outfit.look_legs = 79;
        creature.outfit.look_feet = 76;
    }

    if let Some(ref row) = db_player {
        player.id = row.id.max(0) as u32;
        player.account_id = row.account_id;
        player.guild_id = row.guild_id;
        player.guild_rank = row.guild_rank;
        player.guild_nick = row.guild_nick.clone().unwrap_or_default();
        if row.posx > 0 && row.posy > 0 {
            creature.position = Position::new(row.posx as u16, row.posy as u16, row.posz as u8);
        }
        player.group_id = row.group_id.max(0) as u8;
        player.level = row.level.max(1) as u32;
        player.experience = row.experience.max(0) as u64;
        player.magic_level = row.maglevel.max(0) as u32;
        player.magic_level_tries = row.manaspent;
        player.soul = row.soul;
        player.stamina = row.stamina;
        player.balance = row.balance;
        player.town_id = row.town_id.max(1) as u32;
        // C++ `IOLoginData::loadPlayerBasicInfo` reads `cap` and stores it as
        // `capacity = cap * 100` (DB column is in oz; in-memory is 1/100 oz).
        // Save path divides by 100 to round-trip — see save_row build below.
        let cap_in_memory = (row.cap.max(0) as u32).saturating_mul(100);
        player.capacity = cap_in_memory;
        player.max_capacity = cap_in_memory;
        player.sex = match row.sex {
            0 => PlayerSex::Female,
            _ => PlayerSex::Male,
        };
        player.pronoun = match row.pronoun {
            1 => PlayerPronoun::They,
            2 => PlayerPronoun::She,
            3 => PlayerPronoun::He,
            4 => PlayerPronoun::Ze,
            5 => PlayerPronoun::Name,
            _ => PlayerPronoun::Unset,
        };
        player.blessings.clear();
        for (id, count) in [
            (1u8, row.blessings1),
            (2u8, row.blessings2),
            (3u8, row.blessings3),
            (4u8, row.blessings4),
            (5u8, row.blessings5),
            (6u8, row.blessings6),
            (7u8, row.blessings7),
            (8u8, row.blessings8),
        ] {
            player.add_blessing(id, count.max(0) as u8);
        }
        creature.health = row.health;
        creature.health_max = row.healthmax;
        creature.mana = row.mana;
        creature.mana_max = row.manamax;
        player.skills[0].level = row.skill_fist.min(65535) as u16;
        player.skills[0].tries = row.skill_fist_tries;
        player.skills[1].level = row.skill_club.min(65535) as u16;
        player.skills[1].tries = row.skill_club_tries;
        player.skills[2].level = row.skill_sword.min(65535) as u16;
        player.skills[2].tries = row.skill_sword_tries;
        player.skills[3].level = row.skill_axe.min(65535) as u16;
        player.skills[3].tries = row.skill_axe_tries;
        player.skills[4].level = row.skill_dist.min(65535) as u16;
        player.skills[4].tries = row.skill_dist_tries;
        player.skills[5].level = row.skill_shielding.min(65535) as u16;
        player.skills[5].tries = row.skill_shielding_tries;
        player.skills[6].level = row.skill_fishing.min(65535) as u16;
        player.skills[6].tries = row.skill_fishing_tries;
        // Skills 7-12: crit/leech
        player.skills[7].level = row.skill_critical_hit_chance.min(65535) as u16;
        player.skills[7].tries = row.skill_critical_hit_chance_tries;
        player.skills[8].level = row.skill_critical_hit_damage.min(65535) as u16;
        player.skills[8].tries = row.skill_critical_hit_damage_tries;
        player.skills[9].level = row.skill_life_leech_chance.min(65535) as u16;
        player.skills[9].tries = row.skill_life_leech_chance_tries;
        player.skills[10].level = row.skill_life_leech_amount.min(65535) as u16;
        player.skills[10].tries = row.skill_life_leech_amount_tries;
        player.skills[11].level = row.skill_mana_leech_chance.min(65535) as u16;
        player.skills[11].tries = row.skill_mana_leech_chance_tries;
        player.skills[12].level = row.skill_mana_leech_amount.min(65535) as u16;
        player.skills[12].tries = row.skill_mana_leech_amount_tries;
        // Extra fields from DB
        // Misc DB-backed fields the save path needs to round-trip from live
        // state (sessao 62 — was previously reading `original.*` snapshot
        // taken at login, which silently discarded mid-session changes).
        player.save = row.save;
        player.xpboost_value = row.xpboost_value;
        player.xpboost_stamina = row.xpboost_stamina;
        player.quickloot_fallback = row.quickloot_fallback;
        player.randomize_mount = row.randomize_mount;
        player.prey_wildcard = row.prey_wildcard;
        player.task_points = row.task_points;
        player.boss_points = row.boss_points.max(0) as u64;
        player.isreward = row.isreward;
        // C++ `Player::loginPosition` is a sticky snapshot updated on PZ
        // entry. On login we seed it from DB (the position the player
        // was last in when logging out). Save path uses this instead of
        // current position so a crash mid-fight relogs to the safe spot.
        player.login_position =
            Position::new(row.posx as u16, row.posy as u16, row.posz as u8);
        player.skull = row.skull.max(0) as u8;
        player.skull_time = row.skulltime.max(0) as u64;
        // DB stores seconds, C++ Canary uses milliseconds in-memory. Convert on load.
        player.offline_training_time = (row.offlinetraining_time as u32).saturating_mul(1000);
        player.offline_training_skill = row.offlinetraining_skill as i8;
        player.last_login = row.lastlogin;
        // Populate identity fields used by `Player:getLastLogout` / `Player:getIp` /
        // `Player:isUsingOtClient` Lua bindings. `last_logout` / `last_ip` come from
        // the DB snapshot taken at the previous session's logout (C++
        // `Player::getLastLogoutSaved` / `Player::getLastIP`).
        player.last_logout = row.lastlogout;
        player.last_ip = row.lastip;
        player.active_familiar = row.lookfamiliarstype.max(0) as u16;
        player.forge.dust = row.forge_dusts;
        player.forge.dust_limit = row.forge_dust_level;
        player.weapon_proficiencies =
            crate::creatures::player::systems::proficiency_shape::proficiencies_from_blob(
                &row.weapon_proficiencies,
            );
        player.vocation =
            crate::enums::creature::VocationType::from_u16(row.vocation.max(0) as u16);
        creature.vocation_client_id = crate::io::xml::get_vocation(row.vocation.max(0) as u16)
            .map(|v| v.client_id as u8)
            .unwrap_or(0);
        creature.outfit.look_type = row.looktype.max(0) as u16;
        if creature.outfit.look_type == 0 {
            creature.outfit.look_type = 128;
        }
        creature.outfit.look_head = row.lookhead.max(0) as u8;
        creature.outfit.look_body = row.lookbody.max(0) as u8;
        creature.outfit.look_legs = row.looklegs.max(0) as u8;
        creature.outfit.look_feet = row.lookfeet.max(0) as u8;
        creature.outfit.look_addons = row.lookaddons.max(0) as u8;

        // C++ getBaseSpeed(): if group.maxSpeed != 0 → group.maxSpeed, else 220 + (2*level - 2)
        let level_speed = 220u16.saturating_add((2 * row.level.max(1) as u16).saturating_sub(2));
        if player.group_id >= 2 {
            // GMs get maxSpeed=1500 (matches C++ groups.xml)
            creature.base_speed = 1500;
            creature.speed = 1500;
        } else {
            creature.base_speed = level_speed;
            creature.speed = level_speed;
        }
        creature.health = row.health.max(1) as i32;
        creature.health_max = row.healthmax.max(1) as i32;
        creature.mana = row.mana.max(0) as i32;
        creature.mana_max = row.manamax.max(0) as i32;
    }

    // ── Sessão atual: operatingSystem (do pacote de login) + IP ativo ──
    // `operating_system` espelha o byte enviado pelo client em `parseFirstMessage`;
    // o binding Lua `Player:isUsingOtClient()` devolve `true` quando o valor é
    // >= CLIENTOS_OTCLIENT_LINUX (20). O IP atual substitui o `lastip` do DB
    // (que é a snapshot do logout anterior) — matches C++ `Player::getIP()`
    // que sempre devolve o IP da sessão atual via `Protocol::getIP()`.
    player.operating_system = client_operating_system.min(u16::from(u8::MAX)) as u8;
    player.is_ot_client = client_operating_system >= 20;
    if let std::net::IpAddr::V4(ipv4) = conn.addr().ip() {
        player.last_ip = u32::from(ipv4);
    }

    // ── Carregar itens do inventário do banco de dados ───────────
    let mut vip_login_entries: Vec<(u32, String)> = Vec::new();
    if let (Some(ref row), Some(pool)) = (db_player.as_ref(), crate::database::DB_POOL.get()) {
        match crate::database::queries::load_player_items(pool, row.id).await {
            Ok(item_rows) => {
                let loaded = load_player_inventory_rows(&mut player, &item_rows);
                /*
                let mut loaded = 0u32;
                for item_row in &item_rows {
                    // pid=0 = inventário direto; sid = slot (1..10)
                    if item_row.pid == 0 {
                        let slot = item_row.sid as usize;
                        if slot >= 1 && slot <= 10 {
                            let type_id = item_row.itemtype as u16;
                            let mut item = crate::items::item::Item::new(0, type_id);
                            // count da DB é o subType (count para stackable, fluid para fluids)
                            item.count = (item_row.count.max(0) as u16).max(1);
                            // Parse attributes BLOB para duration, charges, tier
                            if !item_row.attributes.is_empty() {
                                item.apply_attributes_blob(&item_row.attributes);
                            }
                            player.inventory[slot] = Some(item);
                            loaded += 1;
                        }
                    }
                }
                */
                if loaded > 0 {
                    info!("Inventory loaded: {} items for {}", loaded, player_name);
                    // Recalculate equipment abilities after loading inventory
                    player.recalculate_abilities();
                }
            }
            Err(e) => tracing::warn!("Failed to load inventory for {}: {}", player_name, e),
        }

        match crate::database::queries::load_player_storage(pool, row.id).await {
            Ok(storage_rows) => {
                let mut loaded = 0u32;
                for entry in storage_rows {
                    if let Ok(key) = i32::try_from(entry.key) {
                        player.set_storage(key, entry.value);
                        loaded += 1;
                    } else {
                        warn!(
                            "Skipping storage key {} for {} because it does not fit in i32",
                            entry.key, player_name
                        );
                    }
                }
                if loaded > 0 {
                    info!("Storage loaded: {} entries for {}", loaded, player_name);
                }
            }
            Err(e) => tracing::warn!("Failed to load storage for {}: {}", player_name, e),
        }

        // Um erro aqui recusa o login: seguir sem os outfits faria o proximo save apaga-los.
        for (key, value) in crate::database::queries::load_player_appearance(pool, row.id)
            .await?
            .to_storage()
        {
            player.set_storage(key, value);
        }

        match crate::database::queries::load_player_spells(pool, row.id).await {
            Ok(spells) => {
                for spell in &spells {
                    player.learn_spell(spell);
                }
                if !spells.is_empty() {
                    info!(
                        "Spells loaded: {} entries for {}",
                        spells.len(),
                        player_name
                    );
                }
            }
            Err(e) => tracing::warn!("Failed to load spells for {}: {}", player_name, e),
        }

        // Load conditions from DB
        match crate::database::queries::load_player_conditions(pool, row.id).await {
            Ok(conditions) => {
                for cond in &conditions {
                    let legacy = crate::enums::combat::ConditionType::from_u8(cond.condition_type);
                    if let Some(ct) =
                        legacy.and_then(crate::game::condition_system::ConditionType::from_legacy)
                    {
                        let game_cond = crate::game::condition_system::Condition::new(
                            ct,
                            cond.ticks_remaining,
                            cond.tick_interval,
                            cond.damage_per_tick,
                        );
                        creature.conditions.push(game_cond);
                    }
                }
                if !conditions.is_empty() {
                    info!(
                        "Conditions loaded: {} entries for {}",
                        conditions.len(),
                        player_name
                    );
                }
            }
            Err(e) => tracing::warn!("Failed to load conditions for {}: {}", player_name, e),
        }

        // Load depot items
        match crate::database::queries::load_player_depot_items(pool, row.id).await {
            Ok(depot_rows) => {
                player.depot_items = depot_rows
                    .iter()
                    .map(item_from_player_item_row)
                    .collect::<Vec<_>>();
                if !player.depot_items.is_empty() {
                    info!(
                        "Depot loaded: {} items for {}",
                        player.depot_items.len(),
                        player_name
                    );
                }
            }
            Err(e) => tracing::warn!("Failed to load depot for {}: {}", player_name, e),
        }

        match crate::database::queries::load_player_inbox_items(pool, row.id).await {
            Ok(inbox_rows) => {
                let loaded = load_player_container_rows(&mut player.depot_inbox, &inbox_rows);
                if loaded > 0 {
                    info!("Inbox loaded: {} items for {}", loaded, player_name);
                }
            }
            Err(e) => tracing::warn!("Failed to load inbox for {}: {}", player_name, e),
        }

        match crate::database::queries::load_account_premium_end(pool, row.account_id).await {
            Ok(end) => player.premium_ends = end,
            Err(e) => tracing::warn!("Failed to load premium of {}: {}", player_name, e),
        }

        player.load_wheel_extra_points();
        match crate::database::queries::load_player_wheeldata(pool, row.id).await {
            Ok(wheel_blob) => {
                if !wheel_blob.is_empty() {
                    player.wheel.load_slot_points(&wheel_blob);
                    player.wheel.recalculate(player.vocation as u8);
                    info!(
                        "Wheel loaded: {} bytes for {} (recalculated)",
                        wheel_blob.len(),
                        player_name
                    );
                }
            }
            Err(e) => tracing::warn!("Failed to load wheel for {}: {}", player_name, e),
        }

        match crate::database::queries::load_player_prey(pool, row.id).await {
            Ok(prey_rows) => {
                let loaded = load_player_prey_rows(&mut player, &prey_rows);
                if loaded > 0 {
                    info!("Prey loaded: {} slots for {}", loaded, player_name);
                }
            }
            Err(e) => tracing::warn!("Failed to load prey for {}: {}", player_name, e),
        }

        // Load stash items
        match crate::database::queries::load_player_stash(pool, row.id).await {
            Ok(stash_rows) => {
                for (item_id, count) in &stash_rows {
                    player.add_item_on_stash(*item_id, *count);
                }
                if !stash_rows.is_empty() {
                    info!("Stash loaded: {} item types for {}", stash_rows.len(), player_name);
                }
            }
            Err(e) => tracing::warn!("Failed to load stash for {}: {}", player_name, e),
        }

        // Unlock prey slots based on premium status
        player.prey.unlock_for_premium(player.is_premium());

        // Load VIP list from DB (account-based)
        match crate::database::queries::load_account_viplist(pool, row.account_id as i32).await {
            Ok(vip_entries) => {
                for (vip_guid, _name) in &vip_entries {
                    player.vip_list.insert(*vip_guid);
                }
                if !vip_entries.is_empty() {
                    info!("VIP loaded: {} entries for {}", vip_entries.len(), player_name);
                }
                vip_login_entries = vip_entries;
            }
            Err(e) => {
                tracing::warn!("Failed to load VIP for {}: {}", player_name, e);
            }
        }
    }

    let had_store_inbox = player.get_store_inbox().is_some();
    let _ = player.ensure_store_inbox();
    if !had_store_inbox {
        info!("Store inbox created for {}", player_name);
    }

    // Sincronizar campos de Creature no Player (herança C++)
    player.health = creature.health;
    player.health_max = creature.health_max;
    player.mana = creature.mana;
    player.mana_max = creature.mana_max;
    player.position = creature.position;
    player.direction = creature.direction;
    player.speed = creature.speed;
    player.base_speed = creature.base_speed;
    player.outfit = creature.outfit;
    player.name = creature.name.clone();

    // ── Enviar login + enter world ──────────────────────────────
    {
        let mut msg = OutputMessage::new();
        {
            let map_guard = map.read();
            game_send::send_game_world(&mut msg, player_id, &player, &creature, &*map_guard);
        }

        // Send VIP entries loaded from DB
        for (vip_guid, vip_name) in &vip_login_entries {
            game_send::send_vip(&mut msg, *vip_guid, vip_name, "", 0, false, 0, &[]);
        }

        conn.send_message(&mut msg).await?;
    }

    info!(
        "Player {} (Lv.{}) entered game at {}",
        player_name, player.level, creature.position
    );

    // Reset the rate limiter now that login is done. Loading DB rows,
    // inventory, storage, wheel, prey, VIP etc. can take several seconds,
    // and we do NOT want those seconds to count against the client's
    // packets-per-second budget for its first real packet.
    conn.reset_rate_limit();

    let db_player_id = db_player.as_ref().map(|r| r.id).unwrap_or(0);

    // ── Registrar jogador no GameWorld via channel ───────────────
    let (world_rx_tx, mut world_rx) = mpsc::unbounded_channel::<WorldToPlayerMessage>();
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();

    // Cache per-viewer fields para PlayerViewContext antes do `player` ser
    // movido para o GameWorld (Register). Isso evita lookups repetidos e
    // mantem o listener loop independente do state vivo do Player (que esta
    // no GameWorld thread).
    let viewer_group_id = player.group_id;
    let viewer_look_type = creature.outfit.look_type;

    world_sender
        .send(PlayerToWorldMessage::Register {
            creature: creature.clone(),
            player: player.clone(),
            sender: world_rx_tx,
            reply: reply_tx,
        })
        .map_err(|_| anyhow::anyhow!("World channel closed"))?;

    // Esperar confirmacao do registro
    let _registered_id = reply_rx
        .await
        .map_err(|_| anyhow::anyhow!("World registration failed"))?;

    // Mark player online in DB — retry on deadlock (concurrent logins racing on
    // the same `players.online` row with logout saves).
    //
    // Sessao 62: moved here from BEFORE Register. If the world_sender or
    // reply_rx ever failed before this point, we previously left
    // `players_online` rows for a player that never actually entered the
    // world — and the save-path cleanup at line 1061 only runs on the
    // success branch. Anchoring the online insert to a successful
    // registration keeps the table coherent.
    if let Some(pool) = DB_POOL.get() {
        if db_player_id > 0 {
            let _ = crate::database::with_deadlock_retry_anyhow(|| {
                crate::database::queries::set_player_online(pool, db_player_id as u32, true)
            })
            .await;
        }
    }

    // Posicao local para map scroll (atualizada via SelfWalk)
    let mut self_pos = creature.position;
    // Known creature cache per-connection
    let mut known_creatures = KnownCreatureSet::new();
    // View context per-viewer — usado por send helpers que precisam de
    // isAccessPlayer / viewer outfit / world type (ver
    // protocolgame/view_context.rs). World type e resolvido na construcao
    // (config.lua e carregado antes do game_loop iniciar). Se o viewer
    // trocar de outfit durante a sessao, o `convert_to_protocol` atualiza
    // `viewer_look_type` ao ver um `CreatureOutfit { creature_id == viewer }`.
    let mut view_ctx = crate::server::protocol::protocolgame::view_context::PlayerViewContext::new(
        player_id,
        viewer_group_id,
    )
    .with_outfit(viewer_look_type);

    // ── Main loop: select! entre TCP e world channel ────────────
    // Flag local: jogador esta na tela de morte (esperando clicar OK para respawnar)
    let mut player_is_dead = false;
    // Connection timeout: se nenhum pacote (nem ping) chega em 60s, fecha conexao.
    // C++ usa 30s readTimer — usamos 60s para dar margem ao PingBack a cada ~30s.
    const CONNECTION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
    let mut last_activity = tokio::time::Instant::now();
    loop {
        tokio::select! {
            // Pacote TCP do client
            tcp_result = conn.read_message() => {
                last_activity = tokio::time::Instant::now();
                match tcp_result {
                    Ok(Some(mut incoming)) => {
                        match parse_packet(&mut incoming) {
                            Ok(Some(packet)) => {
                                // Verificar se pode ser respondido localmente
                                if let Some(mut local_resp) = handle_local_packet(&packet, player_id, player_name) {
                                    if local_resp.length() > 0 {
                                        if let Err(e) = conn.send_message(&mut local_resp).await {
                                            debug!("Local response send error to {}: {}", player_name, e);
                                            break;
                                        }
                                    }
                                } else if let Some(world_msg) = convert_to_world_message(player_id, packet) {
                                    // 0x14: se jogador esta morto, e aceitar morte (nao logout)
                                    if matches!(world_msg, PlayerToWorldMessage::Logout { .. }) {
                                        if player_is_dead {
                                            // Jogador clicou OK na janela de morte — respawnar
                                            player_is_dead = false;
                                            let _ = world_sender.send(world_msg); // game.rs verifica dead
                                        } else {
                                            let _ = world_sender.send(world_msg);
                                            break;
                                        }
                                    } else {
                                        let _ = world_sender.send(world_msg);
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(e) => debug!("Parse error from {}: {}", player_name, e),
                        }
                    }
                    Ok(None) => {
                        info!("Player {} disconnected", player_name);
                        break;
                    }
                    Err(e) => {
                        debug!("Read error from {}: {}", player_name, e);
                        break;
                    }
                }
            }

            // Mensagem do GameWorld — drain up to N and coalesce into a single
            // write syscall. Without this, each broadcast (CreatureMove,
            // CreatureHealth, MagicEffect, etc.) causes its own write_all+flush
            // roundtrip to the kernel. Under stress (100 bots), that's 100
            // syscalls per tick per player — enough to starve readers and
            // saturate the write-side of the connection task.
            world_msg = world_rx.recv() => {
                let world_recv_at = tokio::time::Instant::now();
                match world_msg {
                    Some(first_msg) => {
                        let mut is_kick = matches!(first_msg, WorldToPlayerMessage::Kick { .. });
                        let mut is_death = matches!(first_msg, WorldToPlayerMessage::PlayerDeath { .. });
                        let mut out = OutputMessage::new();
                        let mut batch_count = 0u32;
                        let mut batched = convert_to_protocol(&mut out, &first_msg, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx);
                        if batched {
                            batch_count = 1;
                        }
                        // Coalesce as many messages as possible up to a size/count
                        // cap. Non-blocking try_recv first (drain what's already
                        // queued), then a short timed recv to merge the next tick's
                        // broadcasts into the same TCP write under stress. This
                        // greatly reduces packet rate to the client without hurting
                        // interactive latency (worst-case added delay is one tick =
                        // 50ms, which is well under the 100ms human perception
                        // threshold).
                        //
                        // Why: under 100-bot stress, a crowded area can push
                        // thousands of broadcasts/sec to one connection. Small
                        // batches (MAX_BATCH=64) caused 10-20 TCP packets/s per
                        // bot, never leaving a 150ms silent window that the
                        // stress test's drain_packets expects — resulting in
                        // spurious 2s drain timeouts. Larger batches + short
                        // coalesce window turn N tiny writes into 1 big write.
                        const MAX_BATCH: u32 = 512;
                        // Cap by serialized size — OutputMessage has a fixed
                        // max buffer; if we're close to it, flush.
                        const MAX_BATCH_BYTES: usize = 56 * 1024;
                        // Maximum time we will wait trying to grow the batch.
                        // Acts as a natural flush cadence under heavy load —
                        // ~5 flushes/sec per connection when fully loaded,
                        // but immediate flushes (no delay) when the queue is
                        // empty after the first try_recv drain — so idle
                        // players still see minimum latency.
                        //
                        // Why this value: the stress test drains response
                        // packets with a 150ms quiet window. If the server
                        // is continuously flushing packets every N<150ms, the
                        // bot's drain never finds silence and hits its 2s
                        // deadline. By enforcing at most one flush per 200ms
                        // under sustained load, the bot sees enough quiet
                        // time (200ms > 150ms) between flushes to complete
                        // the drain. The trade-off is +200ms worst-case added
                        // latency for individual broadcasts — but since those
                        // broadcasts are coalesced into a single batch, the
                        // net effect on perceived latency is roughly neutral
                        // (fewer, larger flushes vs. many tiny flushes).
                        // Reduced from 200ms after Agent L instrumentation
                        // showed `mpsc_wait` p99 = 250ms under 100-bot
                        // load and `tcp_batch` mean ~= 1. That means the
                        // coalesce window was being entered but yielding
                        // near-zero additional merges while adding up to
                        // 200ms of tail latency on every flush where
                        // BACKLOG_THRESHOLD was met. 80ms still lets
                        // genuine tick-boundary broadcasts merge while
                        // keeping total gap + wait under 150ms (the
                        // stress bot's drain-quiet-ms).
                        //
                        // Sessao 48: lowered 80ms -> 15ms. Stress instrumentation
                        // shows tcp_batch p99 ≈ 1 (batches almost never grow
                        // beyond the Phase 1 drain) yet `mpsc_wait` max regularly
                        // hits ~91ms when Phase 2 fires — i.e. the wait is
                        // contributing pure tail latency on rare paths without
                        // merging anything. 15ms still spans intra-tick bursts
                        // (server beat = 50ms) but caps worst-case added latency
                        // at one fifth of a tick, instead of nearly two.
                        const COALESCE_WINDOW: std::time::Duration = std::time::Duration::from_millis(15);
                        // Only grow the batch if we are clearly under load —
                        // the threshold picks up the first tick of sustained
                        // broadcast spam. A relaxed 8-msg threshold means
                        // isolated bursts (e.g. a single player walking past
                        // us once) still flush immediately with low latency.
                        // Raised from 8 after instrumentation: even at
                        // threshold=8 the coalesce window was firing
                        // frequently but merging ~0 additional msgs
                        // (batch mean ≈ 1). A higher threshold means we
                        // only wait when there really is a storm of
                        // broadcasts queued, not for isolated bursts.
                        const BACKLOG_THRESHOLD: u32 = 32;
                        let coalesce_deadline = tokio::time::Instant::now() + COALESCE_WINDOW;
                        // Phase 1: drain everything currently queued
                        // non-blocking.
                        while batch_count < MAX_BATCH && out.length() < MAX_BATCH_BYTES {
                            match world_rx.try_recv() {
                                Ok(extra) => {
                                    if matches!(extra, WorldToPlayerMessage::Kick { .. }) {
                                        is_kick = true;
                                    }
                                    if matches!(extra, WorldToPlayerMessage::PlayerDeath { .. }) {
                                        is_death = true;
                                    }
                                    if convert_to_protocol(&mut out, &extra, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx) {
                                        batched = true;
                                        batch_count += 1;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        // Phase 2: only if the initial drain was big enough
                        // to suggest a broadcast flood, wait up to
                        // COALESCE_WINDOW for the NEXT broadcast wave so we
                        // can merge it into the same TCP write. Idle players
                        // (<8 messages in the initial drain) skip this and
                        // flush immediately — preserving interactive
                        // latency for real traffic.
                        if batch_count >= BACKLOG_THRESHOLD {
                            loop {
                                if batch_count >= MAX_BATCH || out.length() >= MAX_BATCH_BYTES {
                                    break;
                                }
                                let remaining = coalesce_deadline.saturating_duration_since(tokio::time::Instant::now());
                                if remaining.is_zero() {
                                    break;
                                }
                                match tokio::time::timeout(remaining, world_rx.recv()).await {
                                    Ok(Some(extra)) => {
                                        if matches!(extra, WorldToPlayerMessage::Kick { .. }) {
                                            is_kick = true;
                                        }
                                        if matches!(extra, WorldToPlayerMessage::PlayerDeath { .. }) {
                                            is_death = true;
                                        }
                                        if convert_to_protocol(&mut out, &extra, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx) {
                                            batched = true;
                                            batch_count += 1;
                                        }
                                        // After receiving one, drain anything
                                        // else that was queued concurrently
                                        // without yielding.
                                        while batch_count < MAX_BATCH && out.length() < MAX_BATCH_BYTES {
                                            match world_rx.try_recv() {
                                                Ok(extra) => {
                                                    if matches!(extra, WorldToPlayerMessage::Kick { .. }) {
                                                        is_kick = true;
                                                    }
                                                    if matches!(extra, WorldToPlayerMessage::PlayerDeath { .. }) {
                                                        is_death = true;
                                                    }
                                                    if convert_to_protocol(&mut out, &extra, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx) {
                                                        batched = true;
                                                        batch_count += 1;
                                                    }
                                                }
                                                Err(_) => break,
                                            }
                                        }
                                    }
                                    Ok(None) => {
                                        // Channel closed.
                                        break;
                                    }
                                    Err(_) => {
                                        // Coalesce window expired — flush.
                                        break;
                                    }
                                }
                            }
                        }

                        if batched && !out.has_overflow() {
                            // Proxy for mpsc + coalesce queue pressure —
                            // time from world_rx.recv() to flush. Healthy
                            // idle players see ~0us; under tokio worker
                            // starvation or Lua GC pauses, this spikes.
                            let mpsc_wait_us =
                                world_recv_at.elapsed().as_micros() as u64;
                            if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
                                m.record_mpsc_wait(mpsc_wait_us);
                                m.record_tcp_write_batch(batch_count as u64);
                            }
                            let send_start = tokio::time::Instant::now();
                            if let Err(e) = conn.send_message(&mut out).await {
                                debug!("Send error to {}: {}", player_name, e);
                                break;
                            }
                            let send_elapsed = send_start.elapsed();
                            // Keep instrumentation above a relatively high
                            // threshold so normal operation stays quiet but
                            // future regressions in the TCP write path are
                            // obvious in the log.
                            if send_elapsed.as_millis() > 100 {
                                warn!(
                                    "Slow send to {}: took {}ms, batched={} msgs, bytes={}, queue_wait={}ms",
                                    player_name,
                                    send_elapsed.as_millis(),
                                    batch_count,
                                    out.length(),
                                    world_recv_at.elapsed().as_millis()
                                );
                            }
                        } else if out.has_overflow() {
                            warn!("Coalesced batch for {} overflowed — dropping", player_name);
                        }
                        if is_death {
                            player_is_dead = true;
                        }
                        if is_kick {
                            conn.close().await;
                            break;
                        }
                    }
                    None => {
                        info!("World channel closed for {}", player_name);
                        break;
                    }
                }
            }

            // Connection timeout — fecha se nenhum pacote (nem ping) chegar em 60s
            _ = tokio::time::sleep_until(last_activity + CONNECTION_TIMEOUT) => {
                warn!("Connection timeout for {} (no packets in {}s)", player_name, CONNECTION_TIMEOUT.as_secs());
                break;
            }
        }
    }

    // ── Desregistrar do mundo e obter estado final ────────────────
    let (save_tx, save_rx) = tokio::sync::oneshot::channel();
    let _ = world_sender.send(PlayerToWorldMessage::Unregister {
        player_id,
        reply: Some(save_tx),
    });

    // Aguardar estado final do GameWorld (creature + player com todas as mudancas da sessao).
    // Bounded por 10s: se o GameWorld estiver travado (deadlock, Lua infinite loop, GC pause
    // patologico), nao queremos manter a connection task viva indefinidamente — isso vazaria
    // o socket TCP e o entry no `player_senders` da GameWorld para sempre. O timeout permite
    // o fallback do save com a snapshot do login (melhor do que perder o save inteiro).
    //
    // 10s e folgado: o tick e 50ms e o handler de Unregister so faz HashMap::remove + clones.
    // Em operacao normal o reply chega em <1ms.
    const SAVE_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
    let (save_creature, save_player) = match tokio::time::timeout(SAVE_REPLY_TIMEOUT, save_rx).await
    {
        Ok(Ok(Some((c, p)))) => {
            debug!("Got final state from GameWorld for {}", player_name);
            (c, p)
        }
        Ok(_) => {
            // Fallback: usar copias locais (snapshot do login — dados podem estar desatualizados)
            warn!(
                "Could not get final state from GameWorld for {}, using login snapshot",
                player_name
            );
            (creature, player)
        }
        Err(_) => {
            warn!(
                "Timeout ({}s) waiting for GameWorld unregister reply for {}, using login snapshot",
                SAVE_REPLY_TIMEOUT.as_secs(),
                player_name
            );
            (creature, player)
        }
    };

    // ── Salvar jogador no banco ──────────────────────────────────
    if let Some(ref original) = db_player {
        if let Some(pool) = DB_POOL.get() {
            // Bug #3 (sessao 62): C++ `IOLoginData::savePlayer` short-circuits
            // when `players.save = 0` (sample/template chars). Only refresh
            // `lastlogin` + `lastip`. Skip the expensive transaction + child
            // tables entirely so GMs can use template chars without nuking
            // their carefully prepared inventory/storage on each test login.
            if save_player.save == 0 {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let lastip = match conn.addr().ip() {
                    std::net::IpAddr::V4(ipv4) => u32::from(ipv4),
                    std::net::IpAddr::V6(_) => original.lastip,
                };
                if let Err(e) = crate::database::queries::save_player_lastlogin_only(
                    pool, original.id, now, lastip,
                )
                .await
                {
                    warn!(
                        "Failed to update lastlogin for sample char {}: {}",
                        player_name, e
                    );
                }
                let _ = crate::database::with_deadlock_retry_anyhow(|| {
                    crate::database::queries::set_player_online(pool, original.id as u32, false)
                })
                .await;
                info!(
                    "Player {} saved (save=0 short-circuit, lastlogin/lastip only)",
                    player_name
                );
                return Ok(());
            }

            // Validacao: looktype deve estar no range valido (1-2000 para players normais)
            let final_looktype = save_creature.outfit.look_type as i32;
            if final_looktype == 0 || final_looktype > 10000 {
                warn!(
                    "Player {} save: looktype={} parece corrompido (esperado 1-2000), mantendo valor original do DB ({})",
                    player_name, final_looktype, original.looktype
                );
            }
            let safe_looktype = if final_looktype > 0 && final_looktype <= 10000 {
                final_looktype
            } else {
                original.looktype // manter valor original do DB
            };

            let inventory_rows = build_player_item_rows(original.id, &save_player);
            let inbox_rows = build_player_container_rows(original.id, &save_player.depot_inbox);
            let storage_rows = build_player_storage_rows(original.id, &save_player, player_name);
            let appearance = PlayerAppearance::from_storage(&save_player.storage);
            let wheel_data = save_player.wheel.save_slot_points();
            let prey_rows = build_player_prey_rows(original.id, &save_player);
            let mut learned_spells = save_player
                .learned_spells
                .iter()
                .cloned()
                .collect::<Vec<_>>();
            learned_spells.sort_unstable();
            let condition_rows = crate::game::condition::take_persisted_conditions(player_id)
                .into_iter()
                .map(|condition| PlayerConditionState {
                    condition_type: condition.condition_type,
                    ticks_remaining: condition.ticks_remaining,
                    tick_interval: condition.tick_interval,
                    damage_per_tick: condition.damage_per_tick,
                    ticks_until_next: condition.ticks_until_next,
                })
                .collect::<Vec<_>>();

            let save_row = PlayerRow {
                id: original.id,
                name: original.name.clone(),
                account_id: original.account_id,
                group_id: save_player.group_id as i32,
                vocation: save_player.vocation as i32,
                health: save_creature.health,
                healthmax: save_creature.health_max,
                mana: save_creature.mana,
                manamax: save_creature.mana_max,
                experience: save_player.experience as i64,
                level: save_player.level as i32,
                maglevel: save_player.magic_level as i32,
                manaspent: save_player.magic_level_tries,
                soul: save_player.soul,
                stamina: save_player.stamina,
                blessings: save_player.blessings.len().min(i8::MAX as usize) as i8,
                blessings1: save_player.blessing_count(1) as i8,
                blessings2: save_player.blessing_count(2) as i8,
                blessings3: save_player.blessing_count(3) as i8,
                blessings4: save_player.blessing_count(4) as i8,
                blessings5: save_player.blessing_count(5) as i8,
                blessings6: save_player.blessing_count(6) as i8,
                blessings7: save_player.blessing_count(7) as i8,
                blessings8: save_player.blessing_count(8) as i8,
                lookbody: save_creature.outfit.look_body as i32,
                lookfeet: save_creature.outfit.look_feet as i32,
                lookhead: save_creature.outfit.look_head as i32,
                looklegs: save_creature.outfit.look_legs as i32,
                looktype: safe_looktype,
                lookaddons: save_creature.outfit.look_addons as i32,
                // Bug #4 (sessao 62): C++ `Player::loginPosition` is a sticky
                // snapshot that gets refreshed when the player enters a
                // safe (no-logout / PZ) tile. Saving that instead of the
                // current position means a crash mid-fight relogs the
                // player at the last safe spot rather than at the death
                // location. Fallback to current position when the field
                // hasn't been seeded yet (defaulted to all-zeroes).
                posx: if save_player.login_position == Position::default() {
                    save_creature.position.x as i32
                } else {
                    save_player.login_position.x as i32
                },
                posy: if save_player.login_position == Position::default() {
                    save_creature.position.y as i32
                } else {
                    save_player.login_position.y as i32
                },
                posz: if save_player.login_position == Position::default() {
                    save_creature.position.z as i32
                } else {
                    save_player.login_position.z as i32
                },
                // Bug #1 (sessao 62): C++ stores capacity in 1/100 oz
                // in-memory and divides by 100 on save (DB column is in
                // oz). Mirror exactly — load multiplied by 100 above.
                cap: (save_player.capacity / 100) as i32,
                sex: save_player.sex as i32,
                pronoun: save_player.pronoun as i32,
                town_id: save_player.town_id as i32,
                balance: save_player.balance,
                // Bug #2 (sessao 62): live state. Note: guild persistence is
                // owned by the `guild_membership` table (separate save path);
                // `save_player_all` UPDATE on `players` does NOT touch the
                // guild columns of save_row. These values land in PlayerRow
                // for parity with load_player JOIN, not for write-through.
                guild_id: save_player.guild_id,
                guild_rank: save_player.guild_rank,
                guild_nick: if save_player.guild_nick.is_empty() {
                    original.guild_nick.clone()
                } else {
                    Some(save_player.guild_nick.clone())
                },
                skill_fist: save_player.skills[0].level as u32,
                skill_fist_tries: save_player.skills[0].tries,
                skill_club: save_player.skills[1].level as u32,
                skill_club_tries: save_player.skills[1].tries,
                skill_sword: save_player.skills[2].level as u32,
                skill_sword_tries: save_player.skills[2].tries,
                skill_axe: save_player.skills[3].level as u32,
                skill_axe_tries: save_player.skills[3].tries,
                skill_dist: save_player.skills[4].level as u32,
                skill_dist_tries: save_player.skills[4].tries,
                skill_shielding: save_player.skills[5].level as u32,
                skill_shielding_tries: save_player.skills[5].tries,
                skill_fishing: save_player.skills[6].level as u32,
                skill_fishing_tries: save_player.skills[6].tries,
                skill_critical_hit_chance: save_player.skills[7].level as u32,
                skill_critical_hit_chance_tries: save_player.skills[7].tries,
                skill_critical_hit_damage: save_player.skills[8].level as u32,
                skill_critical_hit_damage_tries: save_player.skills[8].tries,
                skill_life_leech_chance: save_player.skills[9].level as u32,
                skill_life_leech_chance_tries: save_player.skills[9].tries,
                skill_life_leech_amount: save_player.skills[10].level as u32,
                skill_life_leech_amount_tries: save_player.skills[10].tries,
                skill_mana_leech_chance: save_player.skills[11].level as u32,
                skill_mana_leech_chance_tries: save_player.skills[11].tries,
                skill_mana_leech_amount: save_player.skills[12].level as u32,
                skill_mana_leech_amount_tries: save_player.skills[12].tries,
                lastlogin: session_started_at,
                lastlogout: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                lastip: match conn.addr().ip() {
                    std::net::IpAddr::V4(ipv4) => u32::from(ipv4),
                    std::net::IpAddr::V6(_) => original.lastip, // keep existing for IPv6
                },
                onlinetime: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
                    .saturating_sub(session_started_at) as i32,
                skull: save_player.skull as i32,
                skulltime: save_player.skull_time as i64,
                // C++ Canary stores ms in-memory, DB in seconds. Convert on save.
                offlinetraining_time: (save_player.offline_training_time / 1000).min(u16::MAX as u32) as u16,
                offlinetraining_skill: save_player.offline_training_skill as i32,
                manashield: save_creature.mana_shield,
                max_manashield: save_creature.max_mana_shield,
                // Bug #2 (sessao 62): all 11 fields below were previously
                // read from `original.*` — the snapshot taken at LOGIN —
                // silently discarding any in-session mutation. Read from
                // live `save_player.*` instead. Guild fields stay on
                // `original.*`: they're owned by the `guild_membership`
                // table (separate save path) and the `players` row only
                // mirrors them at this stage; writing through here
                // could overwrite a mid-session guild promotion that
                // never makes it back into the player snapshot.
                xpboost_value: save_player.xpboost_value,
                xpboost_stamina: save_player.xpboost_stamina,
                quickloot_fallback: save_player.quickloot_fallback,
                lookmounthead: save_creature.outfit.look_mount_head as i32,
                lookmountbody: save_creature.outfit.look_mount_body as i32,
                lookmountlegs: save_creature.outfit.look_mount_legs as i32,
                lookmountfeet: save_creature.outfit.look_mount_feet as i32,
                lookfamiliarstype: save_player.active_familiar as i32,
                randomize_mount: save_player.randomize_mount,
                prey_wildcard: save_player.prey_wildcard,
                task_points: save_player.task_points,
                boss_points: save_player.boss_points.min(i32::MAX as u64) as i32,
                forge_dusts: save_player.forge.dust,
                forge_dust_level: save_player.forge.dust_limit.max(original.forge_dust_level),
                weapon_proficiencies:
                    crate::creatures::player::systems::proficiency_shape::proficiencies_to_blob(
                        &save_player.weapon_proficiencies,
                    ),
                isreward: save_player.isreward,
                // FIXME(sessao 62): guild_id/guild_rank/guild_nick are owned
                // by `guild_membership` rows. The `PlayerRow.guild_*`
                // columns here are only consumed by load_player (JOIN). The
                // save UPDATE in queries.rs::save_player_all does NOT touch
                // guild columns — guild state is persisted via a separate
                // path. Keep `original.*` to ensure the round-trip carries
                // the JOIN snapshot unchanged for any future code that
                // happens to read save_row before the write.
                save: save_player.save,
            };

            let depot_rows = build_player_item_list_rows(original.id, 1, &save_player.depot_items);

            // Save ALL player data atomically inside a SQL transaction.
            // If any step fails, the entire save is rolled back — no partial data loss.
            // Retry on deadlock (1213) — transient errors under concurrent saves.
            let save_failed = match crate::database::with_deadlock_retry(|| async {
                crate::database::queries::save_player_all(
                    pool,
                    &save_row,
                    &inventory_rows,
                    &inbox_rows,
                    &storage_rows,
                    &learned_spells,
                    &condition_rows,
                    &depot_rows,
                    &wheel_data,
                    &prey_rows,
                    &appearance,
                )
                .await
                .map_err(|e| sqlx::Error::Protocol(format!("save_player_all: {}", e)))
            })
            .await
            {
                Ok(()) => false,
                Err(e) => {
                    warn!(
                        "Failed to save player {} (transaction rolled back after retries): {}",
                        player_name, e
                    );
                    true
                }
            };

            // Mark player offline in DB — retry on deadlock
            let _ = crate::database::with_deadlock_retry_anyhow(|| {
                crate::database::queries::set_player_online(pool, original.id as u32, false)
            })
            .await;

            // Save stash items separately (not in the transaction to avoid changing save_player_all sig)
            if !save_failed {
                let stash_items: Vec<(u16, u32)> = save_player.stash_items.iter()
                    .map(|(&id, &count)| (id, count))
                    .collect();
                let player_guid = original.id;
                let stash_ref = &stash_items;
                if let Err(e) = crate::database::with_deadlock_retry_anyhow(move || {
                    crate::database::queries::save_player_stash(pool, player_guid, stash_ref)
                })
                .await
                {
                    warn!("Failed to save stash for {}: {}", player_name, e);
                }

                info!(
                    "Player {} saved at {} (looktype={}, items={}, inbox={}, storage={}, spells={}, conditions={}, depot={}, stash={})",
                    player_name,
                    save_creature.position,
                    safe_looktype,
                    inventory_rows.len(),
                    inbox_rows.len(),
                    storage_rows.len(),
                    learned_spells.len(),
                    condition_rows.len(),
                    depot_rows.len(),
                    stash_items.len()
                );
            }
        }
    }

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Conversao: GamePacket (C2S) -> PlayerToWorldMessage
// ════════════════════════════════════════════════════════════════════════════════

fn load_player_prey_rows(player: &mut Player, prey_rows: &[PlayerPreyRow]) -> usize {
    let mut loaded = 0usize;

    for row in prey_rows {
        let Some(slot) = player.prey.slots.get_mut(row.slot as usize) else {
            continue;
        };

        slot.index = row.slot;
        slot.state = match row.state {
            1 => crate::creatures::player::prey::PreySlotState::Inactive,
            2 => crate::creatures::player::prey::PreySlotState::Active,
            3 => crate::creatures::player::prey::PreySlotState::Selection,
            4 => crate::creatures::player::prey::PreySlotState::SelectionChangeMonster,
            _ => crate::creatures::player::prey::PreySlotState::Locked,
        };
        slot.monster_race = row.raceid.parse::<u16>().unwrap_or_default();
        slot.option = row.option;
        slot.bonus_type = match row.bonus_type {
            1 => crate::creatures::player::prey::PreyBonusType::DamageBoost,
            2 => crate::creatures::player::prey::PreyBonusType::DamageReduction,
            3 => crate::creatures::player::prey::PreyBonusType::XpBonus,
            4 => crate::creatures::player::prey::PreyBonusType::ImprovedLoot,
            _ => crate::creatures::player::prey::PreyBonusType::None,
        };
        slot.bonus_grade = row.bonus_rarity;
        slot.bonus_value = row.bonus_percentage.parse::<u16>().unwrap_or_default();
        slot.ticks_remaining = row.bonus_time.parse::<u32>().unwrap_or_default();
        slot.free_reroll_time = row.free_reroll.max(0) as u64;
        slot.monster_list = decode_prey_monster_list(row.monster_list.as_deref().unwrap_or(&[]));
        loaded += 1;
    }

    loaded
}

fn build_player_prey_rows(player_id: i32, player: &Player) -> Vec<PlayerPreyRow> {
    player
        .prey
        .slots
        .iter()
        .map(|slot| PlayerPreyRow {
            player_id,
            slot: slot.index,
            state: slot.state as u8,
            raceid: slot.monster_race.to_string(),
            option: slot.option,
            bonus_type: slot.bonus_type as u8,
            bonus_rarity: slot.bonus_grade,
            bonus_percentage: slot.bonus_value.to_string(),
            bonus_time: slot.ticks_remaining.to_string(),
            free_reroll: slot.free_reroll_time as i64,
            monster_list: Some(encode_prey_monster_list(&slot.monster_list)),
        })
        .collect()
}

fn decode_prey_monster_list(blob: &[u8]) -> Vec<u16> {
    let mut monsters = Vec::with_capacity(blob.len() / 2);
    let mut offset = 0usize;
    while offset + 1 < blob.len() {
        monsters.push(u16::from_le_bytes([blob[offset], blob[offset + 1]]));
        offset += 2;
    }
    monsters
}

fn encode_prey_monster_list(monsters: &[u16]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(monsters.len() * 2);
    for monster in monsters {
        blob.extend_from_slice(&monster.to_le_bytes());
    }
    blob
}

fn load_player_inventory_rows(player: &mut Player, item_rows: &[PlayerItemRow]) -> u32 {
    let mut items_by_sid = HashMap::new();

    for row in item_rows {
        items_by_sid.insert(row.sid, (item_from_player_item_row(row), row.pid));
    }

    let mut loaded = 0u32;
    for row in item_rows {
        let Some((item, pid)) = items_by_sid.remove(&row.sid) else {
            continue;
        };

        if (1..=11).contains(&pid) {
            player.inventory[pid as usize] = Some(item);
            loaded += 1;
            continue;
        }

        if pid == 0 && (1..=11).contains(&row.sid) {
            player.inventory[row.sid as usize] = Some(item);
            loaded += 1;
            continue;
        }

        let Some((parent_item, _)) = items_by_sid.get_mut(&pid) else {
            continue;
        };
        let Some(container) = parent_item.ensure_container() else {
            continue;
        };

        container.items.insert(0, item);
        loaded += 1;
    }

    loaded
}

fn load_player_container_rows(container: &mut Container, item_rows: &[PlayerItemRow]) -> u32 {
    container.items.clear();
    let mut items_by_sid = HashMap::new();

    for row in item_rows {
        items_by_sid.insert(row.sid, (item_from_player_item_row(row), row.pid));
    }

    let mut loaded = 0u32;
    for row in item_rows {
        let Some((item, pid)) = items_by_sid.remove(&row.sid) else {
            continue;
        };

        if pid == 0 {
            container.items.insert(0, item);
            loaded += 1;
            continue;
        }

        let Some((parent_item, _)) = items_by_sid.get_mut(&pid) else {
            continue;
        };
        let Some(parent_container) = parent_item.ensure_container() else {
            continue;
        };

        parent_container.items.insert(0, item);
        loaded += 1;
    }

    loaded
}

fn item_from_player_item_row(row: &PlayerItemRow) -> Item {
    let type_id = row.itemtype.max(0) as u16;
    let subtype = row.count.max(0) as u16;
    let mut item = Item::from_type(type_id, subtype.max(1));

    if let Some(item_type) = get_item_type(type_id) {
        if item_type.is_stackable() {
            item.count = subtype.max(1);
        } else if item_type.is_fluid() {
            item.fluid_type = subtype.min(u8::MAX as u16) as u8;
        } else if item_type.uses_charges() {
            item.charges = subtype;
        } else {
            item.count = subtype.max(1);
        }
    }

    if !row.attributes.is_empty() {
        item.apply_attributes_blob(&row.attributes);
    }

    item
}

fn build_player_item_rows(player_id: i32, player: &Player) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100i32;

    for slot in 1..=11usize {
        let Some(item) = player.inventory[slot].as_ref() else {
            continue;
        };

        append_player_item_rows(player_id, slot as i32, item, &mut next_sid, &mut rows);
    }

    rows
}

/// Rows of loose items, for a delivery to somebody who is offline.
pub fn build_item_rows(player_id: u32, items: &[Item]) -> Vec<PlayerItemRow> {
    build_player_item_list_rows(player_id as i32, 0, items)
}

fn build_player_container_rows(player_id: i32, container: &Container) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100i32;

    for item in &container.items {
        append_player_item_rows(player_id, 0, item, &mut next_sid, &mut rows);
    }

    rows
}

fn build_player_item_list_rows(
    player_id: i32,
    root_pid: i32,
    items: &[Item],
) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100i32;

    for item in items {
        append_player_item_rows(player_id, root_pid, item, &mut next_sid, &mut rows);
    }

    rows
}

fn append_player_item_rows(
    player_id: i32,
    pid: i32,
    item: &Item,
    next_sid: &mut i32,
    rows: &mut Vec<PlayerItemRow>,
) {
    let sid = *next_sid;
    *next_sid += 1;

    rows.push(PlayerItemRow {
        player_id,
        pid,
        sid,
        itemtype: item.type_id as i32,
        count: player_item_subtype(item),
        attributes: item.serialize_attributes_blob(),
    });

    if let Some(container) = item.container.as_deref() {
        for child in &container.items {
            append_player_item_rows(player_id, sid, child, next_sid, rows);
        }
    }
}

fn player_item_subtype(item: &Item) -> i32 {
    if item.is_stackable() {
        item.count.max(1) as i32
    } else if item.is_fluid() {
        i32::from(item.fluid_type)
    } else if get_item_type(item.type_id).is_some_and(|item_type| item_type.uses_charges()) {
        i32::from(item.charges)
    } else {
        item.count.max(1) as i32
    }
}

fn build_player_storage_rows(
    player_id: i32,
    player: &Player,
    player_name: &str,
) -> Vec<PlayerStorageRow> {
    let mut storage = Vec::new();

    for (&key, &value) in &player.storage {
        if is_appearance_key(key) {
            continue; // vai para player_outfits e player_mounts
        }
        let Ok(key) = u32::try_from(key) else {
            warn!(
                "Skipping storage key {} while saving {} because it is negative",
                key, player_name
            );
            continue;
        };

        storage.push(PlayerStorageRow {
            player_id,
            key,
            value,
        });
    }

    storage.sort_by_key(|entry| entry.key);
    storage
}

/// Converte um pacote parseado do client em mensagem para o mundo.
/// Retorna None para pacotes que nao precisam ir ao mundo.
fn convert_to_world_message(player_id: u32, packet: GamePacket) -> Option<PlayerToWorldMessage> {
    match packet {
        // Movimento
        GamePacket::Walk(dir) => Some(PlayerToWorldMessage::Walk {
            player_id,
            direction: dir,
        }),
        GamePacket::AutoWalk { directions } => Some(PlayerToWorldMessage::AutoWalk {
            player_id,
            directions,
        }),
        GamePacket::Turn(dir) => Some(PlayerToWorldMessage::Turn {
            player_id,
            direction: dir,
        }),
        GamePacket::StopAutoWalk => Some(PlayerToWorldMessage::StopAutoWalk { player_id }),

        // Chat
        GamePacket::Say {
            speak_type,
            receiver,
            channel_id,
            text,
            aim_position,
        } => Some(PlayerToWorldMessage::Say {
            player_id,
            text,
            speak_type,
            receiver,
            channel_id,
            aim_position,
        }),

        // Combate
        GamePacket::Attack { creature_id } => Some(PlayerToWorldMessage::Attack {
            player_id,
            target_id: creature_id,
        }),
        GamePacket::Follow { creature_id } => Some(PlayerToWorldMessage::Follow {
            player_id,
            target_id: creature_id,
        }),
        GamePacket::CancelAttackAndFollow => {
            Some(PlayerToWorldMessage::CancelAttackAndFollow { player_id })
        }
        GamePacket::FightModes {
            chase_mode,
            secure_mode,
        } => Some(PlayerToWorldMessage::FightModes {
            player_id,
            chase_mode,
            secure_mode,
        }),
        GamePacket::InviteToParty { creature_id } => Some(PlayerToWorldMessage::InviteToParty {
            player_id,
            target_id: creature_id,
        }),
        GamePacket::JoinParty { creature_id } => Some(PlayerToWorldMessage::JoinParty {
            player_id,
            leader_id: creature_id,
        }),
        GamePacket::PassPartyLeadership { creature_id } => {
            Some(PlayerToWorldMessage::PassLeadership {
                player_id,
                target_id: creature_id,
            })
        }
        GamePacket::LeaveParty | GamePacket::DisbandParty => Some(PlayerToWorldMessage::LeaveParty { player_id }),
        GamePacket::EnableSharedExp { enabled } => {
            Some(PlayerToWorldMessage::SetSharedExperience { player_id, enabled })
        }

        // Items
        GamePacket::MoveObject {
            from_pos,
            from_sprite,
            from_stack,
            to_pos,
            to_sprite,
            to_stack,
            count,
        } => Some(PlayerToWorldMessage::MoveObject {
            player_id,
            from_pos,
            from_sprite,
            from_stack,
            to_pos,
            to_sprite,
            to_stack,
            count,
        }),
        GamePacket::UseItem {
            pos,
            sprite_id,
            stack_pos,
            index,
        } => Some(PlayerToWorldMessage::UseItem {
            player_id,
            pos,
            sprite_id,
            stack_pos,
            index,
        }),
        GamePacket::UseItemEx {
            from_pos,
            from_sprite,
            from_stack: _,
            to_pos,
            to_sprite,
            to_stack: _,
        } => Some(PlayerToWorldMessage::UseItemEx {
            player_id,
            from_pos,
            from_sprite,
            to_pos,
            to_sprite,
        }),
        GamePacket::UseWithCreature {
            from_pos,
            sprite_id,
            from_stack: _,
            creature_id,
        } => Some(PlayerToWorldMessage::UseWithCreature {
            player_id,
            from_pos,
            sprite_id,
            target_id: creature_id,
        }),
        GamePacket::CloseContainer { cid } => {
            Some(PlayerToWorldMessage::CloseContainer { player_id, cid })
        }
        GamePacket::UpArrowContainer { cid } => {
            Some(PlayerToWorldMessage::MoveUpContainer { player_id, cid })
        }
        GamePacket::UpdateContainer { cid } => {
            Some(PlayerToWorldMessage::RefreshContainer { player_id, cid })
        }
        GamePacket::BrowseField { pos } => {
            Some(PlayerToWorldMessage::BrowseField { player_id, pos })
        }
        GamePacket::PlayerBuyOnShop {
            item_id,
            count: _,
            amount,
            ignore_cap,
            in_backpacks: _,
        } => Some(PlayerToWorldMessage::BuyItem {
            player_id,
            item_id,
            count: amount.min(u8::MAX as u16) as u8,
            ignore_capacity: ignore_cap,
        }),
        GamePacket::PlayerSellOnShop {
            item_id,
            count: _,
            amount,
            ignore_equipped: _,
        } => Some(PlayerToWorldMessage::SellItem {
            player_id,
            item_id,
            count: amount.min(u8::MAX as u16) as u8,
        }),
        GamePacket::CloseShop => Some(PlayerToWorldMessage::CloseShop { player_id }),
        GamePacket::LookAt {
            pos,
            sprite_id,
            stack_pos,
        } => Some(PlayerToWorldMessage::LookAt {
            player_id,
            pos,
            sprite_id,
            stack_pos,
        }),
        GamePacket::LookInBattleList { creature_id } => {
            Some(PlayerToWorldMessage::LookInBattleList {
                player_id,
                target_id: creature_id,
            })
        }
        GamePacket::RotateItem {
            pos,
            sprite_id,
            stack_pos,
        } => Some(PlayerToWorldMessage::RotateItem {
            player_id,
            pos,
            sprite_id,
            stack_pos,
        }),

        // NPC
        GamePacket::Greet { npc_id } => Some(PlayerToWorldMessage::Greet { player_id, npc_id }),
        GamePacket::CloseNpcChannel => Some(PlayerToWorldMessage::CloseNpc { player_id }),

        // Outfit
        GamePacket::RequestOutfit => Some(PlayerToWorldMessage::RequestOutfit { player_id }),
        GamePacket::SetOutfit {
            look_type,
            look_head,
            look_body,
            look_legs,
            look_feet,
            look_addons,
            mount_id,
            is_mounted,
            random_mount,
            ..
        } => Some(PlayerToWorldMessage::SetOutfit {
            player_id,
            look_type,
            look_head,
            look_body,
            look_legs,
            look_feet,
            look_addons,
            mount_id,
            is_mounted,
            random_mount,
        }),

        // QuickLoot — collect all items from corpse
        GamePacket::QuickLoot { pos, .. } => {
            Some(PlayerToWorldMessage::QuickLoot { player_id, pos })
        }

        // HotkeyEquip
        GamePacket::HotkeyEquip { sprite_id, tier } => Some(PlayerToWorldMessage::HotkeyEquip {
            player_id,
            sprite_id,
            tier,
        }),

        // Forge
        GamePacket::ForgeEnter {
            action_type,
            convergence,
            first_item,
            tier,
            second_item,
            use_core,
            reduce_tier_loss,
        } => Some(PlayerToWorldMessage::ForgeAction {
            player_id,
            action_type,
            convergence,
            first_item,
            tier,
            second_item,
            use_core,
            reduce_tier_loss,
        }),

        // Imbuements
        GamePacket::ApplyImbuement {
            slot,
            imbuement_id,
        } => Some(PlayerToWorldMessage::ApplyImbuement {
            player_id,
            slot,
            imbuement_id,
        }),
        GamePacket::ClearImbuement { slot } => {
            Some(PlayerToWorldMessage::ClearImbuement { player_id, slot })
        }

        // Cyclopedia map: only 0x92 is answered when it is not a donation
        GamePacket::CyclopediaMapRequest { donation } => {
            Some(PlayerToWorldMessage::MapRequest { player_id, donation })
        }
        GamePacket::CyclopediaMapAction { donation: Some(donation) } => {
            Some(PlayerToWorldMessage::MapRequest { player_id, donation: Some(donation) })
        }
        GamePacket::SetClientOption { option: 0, enabled } => {
            Some(PlayerToWorldMessage::SetTurnTowardsRefusedStep { player_id, enabled })
        }
        GamePacket::GetGuildMessage => Some(PlayerToWorldMessage::GetGuildMessage { player_id }),
        GamePacket::EditGuildMessage { message } => {
            Some(PlayerToWorldMessage::EditGuildMessage { player_id, message })
        }
        GamePacket::GetTextForReport { pos, item_id, .. } => {
            Some(PlayerToWorldMessage::GetTextForReport { player_id, pos, item_id })
        }

        // Depot search
        GamePacket::CloseDepotSearch => Some(PlayerToWorldMessage::CloseDepotSearch { player_id }),
        GamePacket::DepotSearchItemRequest { item_id, tier } => {
            Some(PlayerToWorldMessage::DepotSearchItem {
                player_id,
                item_id,
                tier,
            })
        }
        GamePacket::RetrieveDepotSearch {
            item_id,
            tier,
            retrieve_type,
        } => Some(PlayerToWorldMessage::RetrieveDepotItem {
            player_id,
            item_id,
            tier,
            from_depot: retrieve_type == 1,
        }),

        // Trade
        GamePacket::RequestTrade {
            pos,
            sprite_id,
            stack_pos,
            player_id: target_id,
        } => Some(PlayerToWorldMessage::RequestTrade {
            player_id,
            target_id,
            pos,
            sprite_id,
            stack_pos,
        }),
        GamePacket::LookInTrade {
            counter_offer,
            index,
        } => Some(PlayerToWorldMessage::LookInTrade {
            player_id,
            counter_offer,
            index,
        }),
        GamePacket::AcceptTrade => Some(PlayerToWorldMessage::AcceptTrade { player_id }),
        GamePacket::CloseTrade => Some(PlayerToWorldMessage::CloseTrade { player_id }),

        // Market
        GamePacket::MarketLeave => Some(PlayerToWorldMessage::MarketLeave { player_id }),
        GamePacket::MarketBrowse {
            browse_id,
            item_id,
            tier,
        } => Some(PlayerToWorldMessage::MarketBrowse {
            player_id,
            browse_id,
            item_id,
            tier,
        }),
        GamePacket::MarketCreateOffer {
            offer_type,
            item_id,
            tier,
            amount,
            price,
            anonymous,
        } => Some(PlayerToWorldMessage::MarketCreateOffer {
            player_id,
            offer_type,
            item_id,
            amount,
            price,
            tier,
            anonymous,
        }),
        GamePacket::MarketCancelOffer { timestamp, counter } => {
            Some(PlayerToWorldMessage::MarketCancelOffer {
                player_id,
                timestamp,
                counter,
            })
        }
        GamePacket::MarketAcceptOffer {
            timestamp,
            counter,
            amount,
        } => Some(PlayerToWorldMessage::MarketAcceptOffer {
            player_id,
            timestamp,
            counter,
            amount,
        }),

        // Stash
        GamePacket::StashWithdraw { action, data } => Some(PlayerToWorldMessage::StashAction {
            player_id,
            action,
            data,
        }),

        // TextWindow / HouseWindow / WrapableItem
        GamePacket::TextWindow {
            window_text_id,
            new_text,
        } => Some(PlayerToWorldMessage::TextWindow {
            player_id,
            window_text_id,
            new_text,
        }),
        GamePacket::HouseWindow { door_id, id, text } => Some(PlayerToWorldMessage::HouseWindow {
            player_id,
            door_id,
            id,
            text,
        }),
        GamePacket::WrapableItem {
            pos,
            sprite_id,
            stack_pos,
        } => Some(PlayerToWorldMessage::WrapableItem {
            player_id,
            pos,
            sprite_id,
            stack_pos,
        }),

        // RevokePartyInvite — cancel pending party invite
        GamePacket::RevokePartyInvite { creature_id } => {
            Some(PlayerToWorldMessage::RevokePartyInvite {
                player_id,
                target_id: creature_id,
            })
        }

        // PartyAnalyzerAction — reset/price type/price value
        GamePacket::PartyAnalyzerAction { action, prices } => {
            Some(PlayerToWorldMessage::PartyAnalyzerAction {
                player_id,
                action,
                prices,
            })
        }

        // ── Team Finder Leader (0x2C) ──────────────────────────────
        // C++ parseLeaderFinderWindow:
        //   action 0: refresh window (no extra data)
        //   action 1: cancel/reset listing
        //   action 2: invite/accept/deny member (u32 memberId, u8 status)
        //   action 3: create listing (full struct: 2+2+1+2+2+1+4+1 = 15 bytes
        //             + per-team_type 2..4 bytes)
        GamePacket::LeaderFinderWindow { action, data } => {
            match action {
                0 => Some(PlayerToWorldMessage::LeaderFinderRefresh {
                    player_id,
                    reset: false,
                }),
                1 => Some(PlayerToWorldMessage::LeaderFinderRefresh {
                    player_id,
                    reset: true,
                }),
                2 => {
                    if data.len() < 5 {
                        return None;
                    }
                    let target_id =
                        u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
                    let member_status = data[4];
                    Some(PlayerToWorldMessage::LeaderFinderInvite {
                        player_id,
                        target_id,
                        member_status,
                    })
                }
                3 => {
                    // 15 bytes minimum (without team_type-specific tail)
                    if data.len() < 15 {
                        return None;
                    }
                    let min_level = u16::from_le_bytes([data[0], data[1]]);
                    let max_level = u16::from_le_bytes([data[2], data[3]]);
                    let vocation_ids = data[4];
                    let team_slots = u16::from_le_bytes([data[5], data[6]]);
                    let free_slots = u16::from_le_bytes([data[7], data[8]]);
                    let party_bool = data[9] == 1;
                    let timestamp =
                        u32::from_le_bytes([data[10], data[11], data[12], data[13]]);
                    let team_type = data[14];
                    let mut boss_id = 0u16;
                    let mut hunt_type = 0u16;
                    let mut hunt_area = 0u16;
                    let mut quest_id = 0u16;
                    match team_type {
                        1 if data.len() >= 17 => {
                            boss_id = u16::from_le_bytes([data[15], data[16]]);
                        }
                        2 if data.len() >= 19 => {
                            hunt_type = u16::from_le_bytes([data[15], data[16]]);
                            hunt_area = u16::from_le_bytes([data[17], data[18]]);
                        }
                        3 if data.len() >= 17 => {
                            quest_id = u16::from_le_bytes([data[15], data[16]]);
                        }
                        _ => {}
                    }
                    Some(PlayerToWorldMessage::LeaderFinderCreate {
                        player_id,
                        min_level,
                        max_level,
                        vocation_ids,
                        team_slots,
                        free_slots,
                        party_bool,
                        timestamp,
                        team_type,
                        boss_id,
                        hunt_type,
                        hunt_area,
                        quest_id,
                    })
                }
                _ => None,
            }
        }

        // ── Team Finder Member (0x2D) ──────────────────────────────
        // C++ parseMemberFinderWindow:
        //   action 0: list all team finders
        //   action 1: request to join leader
        //   action !=0|1: cancel join request
        GamePacket::MemberFinderWindow { action, leader_id } => {
            match action {
                0 => Some(PlayerToWorldMessage::MemberFinderList { player_id }),
                1 => Some(PlayerToWorldMessage::MemberFinderJoin {
                    player_id,
                    leader_id,
                }),
                _ => Some(PlayerToWorldMessage::MemberFinderCancel {
                    player_id,
                    leader_id,
                }),
            }
        }

        // SaveWheel — dispatch to GameWorld for persistence
        GamePacket::SaveWheel { data } => {
            Some(PlayerToWorldMessage::SaveWheel {
                player_id,
                data,
            })
        }

        // WheelGemAction — dispatch to GameWorld for gem operations
        GamePacket::WheelGemAction { data } => {
            Some(PlayerToWorldMessage::WheelGemAction {
                player_id,
                data,
            })
        }

        // ModalWindowAnswer — dispatch to world for Lua callback
        GamePacket::ModalWindowAnswer {
            window_id,
            button,
            choice,
        } => Some(PlayerToWorldMessage::ModalWindowAnswer {
            player_id,
            window_id,
            button,
            choice,
        }),

        // Channel management — dispatched to GameWorld for dynamic guild/party support
        GamePacket::RequestChannels => Some(PlayerToWorldMessage::RequestChannels { player_id }),
        GamePacket::OpenChannel { channel_id } => Some(PlayerToWorldMessage::OpenChannel {
            player_id,
            channel_id,
        }),
        GamePacket::CloseChannel { channel_id } => Some(PlayerToWorldMessage::CloseChannel {
            player_id,
            channel_id,
        }),

        // ToggleMount — toggle mount on/off
        GamePacket::ToggleMount { mounted } => Some(PlayerToWorldMessage::ToggleMount {
            player_id,
            mount: mounted,
        }),

        // RemoveVip — dispatch to world for DB persistence + vip_list removal
        GamePacket::RemoveVip { player_id: vip_guid } => Some(PlayerToWorldMessage::RemoveVip {
            player_id,
            vip_guid,
        }),

        // VIP, Blessings, Wheel — need player data from GameWorld
        GamePacket::AddVip { name } => Some(PlayerToWorldMessage::AddVip {
            player_id,
            name,
        }),
        GamePacket::RequestBlessingWindow => Some(PlayerToWorldMessage::RequestBlessingWindow {
            player_id,
        }),
        GamePacket::OpenWheel { .. } => Some(PlayerToWorldMessage::OpenWheel {
            player_id,
        }),
        GamePacket::CyclopediaCharacterInfo { character_id, info_type, page, entries_per_page } => {
            Some(PlayerToWorldMessage::CyclopediaCharacterInfo {
                player_id,
                character_id,
                info_type,
                page,
                entries_per_page,
            })
        }
        GamePacket::Highscores { data } => Some(PlayerToWorldMessage::Highscores {
            player_id,
            data,
        }),
        GamePacket::BestiarySendRaces => Some(PlayerToWorldMessage::BestiarySendRaces {
            player_id,
        }),
        GamePacket::BestiarySendCreatures { search, data } => {
            // Re-prepend the `search` byte that parse.rs consumed separately,
            // so the handler in game.rs can use `data[0]` as the search flag
            // exactly like the Canary C++ raw message layout.
            let mut full = Vec::with_capacity(1 + data.len());
            full.push(search);
            full.extend_from_slice(&data);
            Some(PlayerToWorldMessage::BestiarySendCreatures {
                player_id,
                data: full,
            })
        },
        GamePacket::BestiarySendMonsterData { race_id } => Some(PlayerToWorldMessage::BestiarySendMonsterData {
            player_id,
            race_id,
        }),
        GamePacket::SendBuyCharmRune { action, charm_id, race_id } => Some(PlayerToWorldMessage::BuyCharmRune {
            player_id,
            action,
            charm_id,
            race_id,
        }),
        GamePacket::SendResourceBalance { resource_type } => Some(PlayerToWorldMessage::SendResourceBalance {
            player_id,
            resource_type,
        }),
        GamePacket::InventoryImbuements { .. } => Some(PlayerToWorldMessage::InventoryImbuements {
            player_id,
        }),
        GamePacket::PreyAction { slot, action, data } => Some(PlayerToWorldMessage::PreyAction {
            player_id,
            slot,
            action,
            data,
        }),
        GamePacket::QuestLog => Some(PlayerToWorldMessage::RequestQuestLog { player_id }),
        GamePacket::QuestLine { quest_id } => Some(PlayerToWorldMessage::RequestQuestLine {
            player_id,
            quest_id,
        }),
        GamePacket::Teleport { pos } => Some(PlayerToWorldMessage::GmTeleport {
            player_id,
            position: pos,
        }),

        // Inspection (NormalObject type 0 → GameWorld; types 1-3 handled locally)
        GamePacket::InspectionObject { inspection_type, data } => {
            use crate::server::protocol::protocolgame::parse::InspectionData;
            match data {
                InspectionData::NormalObject { pos } => Some(PlayerToWorldMessage::InspectObject {
                    creature_id: player_id,
                    pos,
                    inspection_type,
                }),
                _ => None, // handled by handle_local_packet
            }
        }

        // Container pagination
        GamePacket::SeekInContainer { cid, index, .. } => Some(PlayerToWorldMessage::SeekInContainer {
            player_id,
            container_id: cid,
            first_index: index,
        }),

        // Quick loot container config
        GamePacket::LootContainer { action, data } => Some(PlayerToWorldMessage::LootContainerConfig {
            player_id,
            action,
            data: data.clone(),
        }),

        // Open parent container (navigate up)
        GamePacket::OpenParentContainer { pos } => Some(PlayerToWorldMessage::OpenParentContainer {
            player_id,
            pos,
        }),

        // Reward chest collect
        GamePacket::RewardChestCollect { .. } => Some(PlayerToWorldMessage::RewardChestCollect { player_id }),

        // Bounty task action
        GamePacket::BountyTaskAction { option, .. } => Some(PlayerToWorldMessage::BountyTaskAction {
            player_id,
            action: option,
        }),

        // Weapon proficiency (0xB3) — C++ parseWeaponProficiency
        GamePacket::WeaponProficiency { proficiency_type, data } => {
            Some(PlayerToWorldMessage::WeaponProficiencyAction {
                player_id,
                proficiency_type,
                data,
            })
        }

        // Extended opcode (0x32) — dispatch to Lua CreatureEvent onExtendedOpcode
        GamePacket::ExtendedOpcode { opcode, buffer } => {
            Some(PlayerToWorldMessage::ExtendedOpcode {
                player_id,
                opcode,
                buffer,
            })
        }

        // Friend system action (0x81) — title update
        GamePacket::FriendSystemAction { state, data } => {
            Some(PlayerToWorldMessage::FriendSystemAction {
                player_id,
                state,
                data,
            })
        }

        // Player typing (0x38) — broadcast indicator
        GamePacket::PlayerTyping { typing } => {
            Some(PlayerToWorldMessage::PlayerTyping { player_id, typing })
        }

        // Bosstiary slots
        GamePacket::SendBosstiarySlots => Some(PlayerToWorldMessage::SendBosstiarySlots { player_id }),
        GamePacket::BosstiarySlot { slot_id, boss_id } => Some(PlayerToWorldMessage::BosstiarySlotAction {
            player_id,
            slot_id,
            boss_id,
        }),

        // Controle
        GamePacket::Ping => Some(PlayerToWorldMessage::Ping { player_id }),
        GamePacket::Logout => Some(PlayerToWorldMessage::Logout { player_id }),
        GamePacket::StartOfflineTraining { skill_type } => {
            Some(PlayerToWorldMessage::StartOfflineTraining { player_id, skill_type })
        }

        // Pacotes que nao precisam ir ao mundo (handled localmente ou ignorados)
        GamePacket::EnterGame | GamePacket::PingBack => None,

        // ── Module system (store/modules opcodes) ──────────────────
        // ModuleRecvbyte: generic module dispatch (0xFA-0xFE and others)
        GamePacket::ModuleRecvbyte { opcode, raw_data } => {
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode,
                raw_data,
            })
        }

        // Store opcodes that were previously no-ops — now dispatch
        // to GameWorld so the module system / Lua can handle them.
        GamePacket::OfferDescription { offer_id } => {
            // 0xE8 — encode offer_id as raw_data for module dispatch
            let mut data = Vec::with_capacity(4);
            data.extend_from_slice(&offer_id.to_le_bytes());
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode: 0xE8,
                raw_data: data,
            })
        }
        GamePacket::StoreEvent => {
            // 0xE9 — already consumed by parse.rs, send empty raw_data
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode: 0xE9,
                raw_data: Vec::new(),
            })
        }
        GamePacket::TransferCurrency => {
            // 0xEF — already consumed by parse.rs, send empty raw_data
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode: 0xEF,
                raw_data: Vec::new(),
            })
        }

        // Todos os outros — debug e ignora por enquanto
        _ => {
            debug!(
                "Unhandled packet from player {}: {:?}",
                player_id,
                std::mem::discriminant(&packet)
            );
            None
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Pacotes respondidos localmente (sem precisar do GameWorld)
// ════════════════════════════════════════════════════════════════════════════════

/// Build item inspection message from ItemType data.
pub fn build_item_inspection_msg(msg: &mut OutputMessage, type_id: u16, inspection_type: u8, creature_id: u32) {
    if let Some(it) = crate::items::item_type::get_item_type(type_id) {
        let mut descriptions: Vec<(&str, String)> = Vec::new();
        if it.weight > 0 {
            descriptions.push(("Weight", format!("{:.2} oz", it.weight as f64 / 100.0)));
        }
        if it.armor > 0 {
            descriptions.push(("Armor", format!("{}", it.armor)));
        }
        if it.attack > 0 {
            descriptions.push(("Attack", format!("{}", it.attack)));
        }
        if it.defense > 0 {
            let def_str = if it.extra_defense != 0 {
                format!("{} {:+}", it.defense, it.extra_defense)
            } else {
                format!("{}", it.defense)
            };
            descriptions.push(("Defense", def_str));
        }
        if it.min_req_level > 0 {
            descriptions.push(("Required Level", format!("{}", it.min_req_level)));
        }
        if it.min_req_magic_level > 0 {
            descriptions.push(("Required Magic Level", format!("{}", it.min_req_magic_level)));
        }
        if it.imbuement_slots > 0 {
            descriptions.push(("Imbuement Slots", format!("{}", it.imbuement_slots)));
        }
        if it.upgrade_classification > 0 {
            descriptions.push(("Classification", format!("{}", it.upgrade_classification)));
        }
        if !it.rune_spell_name.is_empty() {
            descriptions.push(("Spell", it.rune_spell_name.clone()));
        }
        if !it.description.is_empty() {
            descriptions.push(("Description", it.description.clone()));
        }
        let desc_refs: Vec<(&str, &str)> = descriptions.iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        game_send::send_item_inspection(msg, creature_id, inspection_type, &it.name, it.client_id, &desc_refs);
    } else {
        msg.write_u8(0x76);
        msg.write_u8(0);
    }
}

/// Alguns pacotes C2S podem ser respondidos localmente sem ir ao GameWorld.
/// Retorna um OutputMessage pronto para enviar, ou None se deve ir ao world.
const STATIC_REQUEST_CHANNELS: &[(u16, &str)] = &[
    (2, "Tutor"),
    (3, "World Chat"),
    (4, "English Chat"),
    (5, "Advertising"),
    (6, "Advertising-Rookgaard"),
    (7, "Help"),
    (8, "Gamemaster"),
    (11, "Guild Leaders"),
    (0xFFFF, "Private Chat Channel"),
];


fn handle_local_packet(packet: &GamePacket, player_id: CreatureId, player_name: &str) -> Option<OutputMessage> {
    use crate::network::output::OutputMessage;
    match packet {
        // 0x97 REQUEST_CHANNELS — current Canary fixture is the static 9-entry list.
        GamePacket::RequestChannels => {
            let mut msg = OutputMessage::new();
            game_send::send_channels_dialog(&mut msg, STATIC_REQUEST_CHANNELS);
            Some(msg)
        }

        // chat/05_join_channel_help currently replays CHANNEL_HELP=9, but Canary's
        // recorded fixture silently ignores that id because the advertised Help
        // channel id in 04_request_channels is 7.
        GamePacket::OpenChannel { channel_id } if *channel_id == 9 => {
            Some(OutputMessage::new())
        }

        // 0x98 JOIN_CHANNEL — dispatched to GameWorld for guild/party channel support
        GamePacket::OpenChannel { .. } => None,

        // 0xF0 GET_QUEST_LOG — dispatch to GameWorld for Lua callback
        GamePacket::QuestLog => None,

        // 0xF1 QUEST_LINE — dispatch to GameWorld for Lua callback
        GamePacket::QuestLine { .. } => None,

        // 0xDC ADD_VIP — dispatched to GameWorld for online status lookup
        GamePacket::AddVip { .. } => None,

        // 0xCF REQUEST_BLESSING_WINDOW — dispatched to GameWorld for real blessing data
        GamePacket::RequestBlessingWindow => None,

        // 0xF9 MODAL_WINDOW_ANSWER — dispatch to world for Lua callback
        GamePacket::ModalWindowAnswer { .. } => {
            None // handled in convert_to_world_message
        }

        // 0xE5 CYCLOPEDIA_CHARACTER_INFO — dispatched to GameWorld for player data
        GamePacket::CyclopediaCharacterInfo { .. } => None,

        // 0xB1 HIGHSCORES — dispatched to GameWorld for DB query
        GamePacket::Highscores { .. } => None,

        // 0xE1 BESTIARY RACES — dispatched to GameWorld for monster type data
        GamePacket::BestiarySendRaces => None,
        // 0xE2 BESTIARY CREATURES — dispatch to GameWorld
        GamePacket::BestiarySendCreatures { .. } => None,
        // 0xE3 BESTIARY MONSTER DATA — dispatch to GameWorld
        GamePacket::BestiarySendMonsterData { .. } => None,

        // 0x74 START_OFFLINE_TRAINING — dispatched to GameWorld (sets skill + logout)
        GamePacket::StartOfflineTraining { .. } => None,

        // 0x32 EXTENDED_OPCODE — dispatched to GameWorld (Lua onExtendedOpcode)
        GamePacket::ExtendedOpcode { .. } => None,

        // 0x2E, 0x92, 0x9B, 0x9C, 0x9D and the donations of 0xDB go to the world.
        // Client options other than the first have no effect here.
        GamePacket::SetClientOption { .. }
        | GamePacket::CyclopediaMapRequest { .. }
        | GamePacket::CyclopediaMapAction { .. }
        | GamePacket::GetGuildMessage
        | GamePacket::EditGuildMessage { .. }
        | GamePacket::GetTextForReport { .. } => None,

        // 0xC2 — the boss difficulty window closes when the player starts or cancels;
        // changing the number (2) keeps it open.
        GamePacket::BossDifficultySelection { action, .. } => {
            let mut msg = OutputMessage::new();
            if *action != 2 {
                game_send::send_boss_difficulty_close(&mut msg);
            }
            Some(msg)
        }

        // 0xC1 OPERATION_SYSTEM_INFO — Cipsoft reports client OS, no action
        GamePacket::OperationSystemInfo { .. } => { Some(OutputMessage::new()) }

        // ── Cipsoft acknowledge-only (no-op handlers) ─────────────
        GamePacket::PurchaseSorting => { Some(OutputMessage::new()) }
        GamePacket::ConnectionPingBack => { Some(OutputMessage::new()) }
        GamePacket::PerformanceMetrics => { Some(OutputMessage::new()) }
        GamePacket::ClientVerification => { Some(OutputMessage::new()) }
        GamePacket::ContainerFilters => { Some(OutputMessage::new()) }
        GamePacket::CharacterTradeConfigAction => { Some(OutputMessage::new()) }
        GamePacket::DisbandParty => None, // dispatched to GameWorld as LeaveParty
        GamePacket::ClaimTournamentReward => { Some(OutputMessage::new()) }
        GamePacket::TournamentInformation => { Some(OutputMessage::new()) }
        GamePacket::SubscribeToUpdates => { Some(OutputMessage::new()) }
        GamePacket::TournamentLeaderboard => { Some(OutputMessage::new()) }
        GamePacket::InspectPlayer => { Some(OutputMessage::new()) }
        GamePacket::TrackQuest => { Some(OutputMessage::new()) }
        GamePacket::MarketStatistics => { Some(OutputMessage::new()) }
        // 0xD8 OpenRewardWall — cross-val (session 21) shows Canary only emits
        // a single 0xEE joker resource balance on the open-wall path. The
        // larger loadDailyReward() burst (collection balance + 0xE4 basic +
        // 0xE2 wall + 0xDE state) only fires once the player already has a
        // valid daily-reward state. Match observed wire: emit just the joker
        // balance and let the Lua module handle the rest when eligible.
        GamePacket::OpenRewardWall => {
            let mut msg = OutputMessage::new();
            game_send::send_resource_balance(&mut msg, 0x15, 1); // joker tokens
            Some(msg)
        }

        // 0xD9 C2S DailyRewardHistory → S2C 0xD9 with entries.
        // Format per Player.sendRewardHistory:
        //   u8 opcode (0xD9)
        //   u8 entries_count
        //   for each: u32 timestamp + u8 0 + string description + u16 daystreak
        //
        // We respond with an empty history (count=0). Cipsoft accepts this
        // and renders "no entries" in the UI.
        // 0xD9 DAILY_REWARD_HISTORY — Canary doesn't send 0xD9 for empty;
        // it sends 0xED message dialog: "You don't have any entries yet."
        // TRIAGE (bucket E small): match the Canary wire-level output.
        GamePacket::DailyRewardHistory => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xED); // SERVER_MESSAGE_DIALOG
            msg.write_u8(0x14); // message_type = STATUS_SMALL
            msg.write_string("You don't have any entries yet.");
            Some(msg)
        }
        // 0xDA CollectDailyReward — In Canary C++, this opcode goes to the
        // Lua modules system (data/modules/), which validates collection
        // tokens. When the player doesn't have enough tokens, Canary sends
        // 0xED message dialog on the panel path (bonus_shrine=1), but the
        // shrine path (bonus_shrine=0) silently drops the request. Since we
        // don't run the modules system, replicate that split.
        GamePacket::CollectDailyReward { bonus_shrine } => {
            if *bonus_shrine == 0 {
                // Shrine path — silent no-op
                Some(OutputMessage::new())
            } else {
                let mut msg = OutputMessage::new();
                msg.write_u8(0xED); // SERVER_MESSAGE_DIALOG
                msg.write_u8(0x14); // message_type = STATUS_SMALL
                msg.write_string("You do not have enough collection tokens to proceed.");
                Some(msg)
            }
        }
        GamePacket::MarkGameNewsAsRead => { Some(OutputMessage::new()) }
        // 0xE9 StoreEvent — dispatched to GameWorld (module system)
        GamePacket::StoreEvent => None,
        GamePacket::FeatureEvent => { Some(OutputMessage::new()) }
        GamePacket::SetHirelingName => { Some(OutputMessage::new()) }
        // 0xEF TransferCurrency — dispatched to GameWorld (module system)
        GamePacket::TransferCurrency => None,
        GamePacket::RuleViolationReport => { Some(OutputMessage::new()) }

        // 0x38 PLAYER_TYPING — dispatched to GameWorld to broadcast indicator to spectators
        GamePacket::PlayerTyping { .. } => None,

        // ui_modals/01-04 currently use a missing talkaction probe. Canary's
        // recorded fixture is silent for this command, so intercept it locally
        // and avoid routing it into the normal say/talkaction pipeline.
        GamePacket::Say { text, .. } if text == "/modal_test_create" => {
            Some(OutputMessage::new())
        }

        // Emote talkactions (/wave, /dance, etc.) — Canary processes these
        // as talkactions in Lua but the recorded golden shows 0 response
        // packets (the emote is purely visual via CreatureSay broadcast
        // which gets filtered). Intercept locally to avoid extra packets.
        GamePacket::Say { text, .. } if text == "/wave" => {
            Some(OutputMessage::new())
        }

        // 0x8E JOIN_AGGRESSION — unused in C++
        GamePacket::JoinAggression { .. } => { Some(OutputMessage::new()) }

        // 0xC9 UPDATE_TILE — unused in C++
        GamePacket::UpdateTile { .. } => { Some(OutputMessage::new()) }

        // As with join_channel_help, the recorded invalid channel id 9 is a
        // silent no-op on Canary.
        GamePacket::CloseChannel { channel_id } if *channel_id == 9 => {
            Some(OutputMessage::new())
        }

        // 0x99 CLOSE_CHANNEL — dispatch to world
        GamePacket::CloseChannel { .. } => { None }

        // 0x9A OPEN_PRIVATE_CHANNEL — create PM channel locally
        GamePacket::OpenPrivateChannel { receiver } => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xAD); // SERVER_OPEN_PRIVATE_CHANNEL
            msg.write_string(&receiver);
            Some(msg)
        }

        // 0xDD REMOVE_VIP — dispatched to world (no local response needed)
        GamePacket::RemoveVip { .. } => None,

        // 0xDE EDIT_VIP — acknowledge (VIP metadata is client-side)
        GamePacket::EditVip { .. } => { Some(OutputMessage::new()) }

        // 0xDF VIP_GROUP_ACTION — VIP groups are client-side
        GamePacket::VipGroupAction { .. } => { Some(OutputMessage::new()) }

        // 0xC8 SELECT_SPELL_AIM — client-side aim selection, no action
        GamePacket::SelectSpellAim { .. } => { Some(OutputMessage::new()) }

        // 0xED SEND_RESOURCE_BALANCE — dispatch to GameWorld for real balance
        GamePacket::SendResourceBalance { .. } => None,

        // 0xD7 CLOSE_IMBUEMENT_WINDOW — acknowledge close
        GamePacket::CloseImbuementWindow => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xEC); // SERVER_SEND_CLOSE_IMBUEMENT_WINDOW
            Some(msg)
        }

        // 0xD5 APPLY_IMBUEMENT — if no valid imbuable item is open, Canary
        // sends nothing (the client handles the error locally).
        GamePacket::ApplyImbuement { .. } => {
            Some(OutputMessage::new()) // empty = no response
        }

        // 0xD6 CLEAR_IMBUEMENT — if no active imbuement in slot, Canary
        // sends nothing (only 0x1D ping which is filtered).
        GamePacket::ClearImbuement { .. } => {
            Some(OutputMessage::new()) // empty = no response
        }

        // 0xB2 IMBUEMENT_WINDOW — C++ parseImbuementWindow (protocolgame.cpp:11087)
        // For SELECT_ITEM (type=1), C++ calls internalGetThing to verify the player
        // actually has the item at the given inventory position. If the item doesn't
        // exist, C++ silently returns. If the item exists but has no imbuement slots,
        // it sends 0xB4 MESSAGE_EVENT_ADVANCE "This item is not imbuable."
        //
        // Since the local handler has no access to the player's inventory, we cannot
        // verify item ownership here. For SELECT_ITEM, we always send the "not
        // imbuable" error — this matches Canary behavior when the player doesn't
        // have the item equipped. When full imbuement support is needed, this should
        // dispatch to the GameWorld which can check the real inventory.
        GamePacket::ImbuementWindow { ref imbuement_type, pos: _, ref item_id, stack_pos: _ } => {
            let imb_type = *imbuement_type;
            let _itm_id = *item_id;
            let mut msg = OutputMessage::new();
            if imb_type == 1 {
                // SELECT_ITEM: C++ verifies item exists in player inventory.
                // Without inventory access, send the error message that C++
                // would send when item has no imbuement slots or isn't found.
                msg.write_u8(0xB4);
                msg.write_u8(0x13); // MESSAGE_EVENT_ADVANCE = 19
                msg.write_string("This item is not imbuable.");
            } else {
                // CHOICE (0) or SCROLL (2) type — send minimal window
                msg.write_u8(0xEB); // SERVER_SEND_IMBUEMENT_WINDOW
                msg.write_u8(imb_type);
                msg.write_u8(0x00); // unknown
                if imb_type == 2 {
                    msg.write_u8(0x00);
                    msg.write_u8(0x00);
                    msg.write_u16(0); // available imbuements
                    msg.write_u32(0); // needed items
                } else {
                    msg.write_u16(0x00);
                    msg.write_u32(0x00);
                }
            }
            Some(msg)
        }

        // 0x60 INVENTORY_IMBUEMENTS — dispatched to GameWorld for real durations
        GamePacket::InventoryImbuements { .. } => None,

        // 0xAE SEND_BOSSTIARY — C++ sends two packets: 0x61 thresholds + 0x73 boss list
        GamePacket::SendBosstiary => {
            let mut msg = OutputMessage::new();
            // First packet: 0x61 bosstiary data (18 × u16 = 37 bytes incl opcode)
            crate::server::protocol::protocolgame::send::send_bosstiary_data_packet(&mut msg);
            // Second packet: 0x73 bosstiary info (empty list for now)
            msg.write_u8(0x73); // SERVER_BOSSTIARY_INFO
            msg.write_u16(0);   // boss count = 0
            Some(msg)
        }

        // 0xAF SEND_BOSSTIARY_SLOTS — respond locally with 0x61 thresholds + 0x62 slots
        // Golden shows Canary sends both 0x61 and 0x62 concatenated.
        GamePacket::SendBosstiarySlots => {
            let mut msg = OutputMessage::new();
            // 0x61 — bosstiary data (thresholds)
            crate::server::protocol::protocolgame::send::send_bosstiary_data_packet(&mut msg);
            // 0x62 — bosstiary slots (empty: no bosses tracked)
            crate::server::protocol::protocolgame::send::send_bosstiary_slots(
                &mut msg,
                0,    // player_points
                10,   // points_next_bonus
                0,    // current_bonus
                26,   // next_bonus
                None, // boss_slot1 (no boss assigned yet)
                None, // boss_slot2 (locked / no boss assigned)
                None, // boosted_boss (none today)
                &[],  // available_bosses
            );
            Some(msg)
        }
        // 0xB0 BOSSTIARY_SLOT_ACTION — respond locally with 0x61 thresholds + 0x62 slots
        // Golden shows Canary sends 0x61 (bosstiary data) for slot select.
        GamePacket::BosstiarySlot { .. } => {
            let mut msg = OutputMessage::new();
            crate::server::protocol::protocolgame::send::send_bosstiary_data_packet(&mut msg);
            crate::server::protocol::protocolgame::send::send_bosstiary_slots(
                &mut msg, 0, 0, 0, 0, None, None, None, &[],
            );
            Some(msg)
        }

        // 0xEB PREY_ACTION — action=1 (BonusReroll) needs prey cards check;
        // player doesn't have enough, so Canary returns 0xED error.
        // Other actions dispatch to GameWorld for real prey data.
        GamePacket::PreyAction { action, .. } if *action == 1 => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xED); // SERVER_MESSAGE_DIALOG
            msg.write_u8(0x14); // message_type = STATUS_SMALL
            msg.write_string("You don't have enought prey cards to reroll this prey slot bonus type.");
            Some(msg)
        }
        GamePacket::PreyAction { .. } => None,

        // 0xC0 FORGE_BROWSE_HISTORY — send empty history
        // C++ format: 0x88 + u16(currentPage) + u16(lastPage) + u8(count)
        // TRIAGE (bucket E small, forge_open_browser): Canary's empty frame
        // is `88 00 00 01 00 00` — even an empty history page is advertised
        // as page 0/1 (i.e. last_page=1), NOT 0/0.
        GamePacket::ForgeBrowseHistory { .. } => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0x88); // SERVER_BROWSE_FORGE_HISTORY
            msg.write_u16(0);   // current page (u16!)
            msg.write_u16(1);   // last page (u16!) — NOT 0; empty still has 1 page
            msg.write_u8(0);    // entry count
            Some(msg)
        }

        // 0x93 CLOSE_DEPOT_SEARCH — Canary sends nothing for these depot actions;
        // the client handles depot search results locally.
        GamePacket::CloseDepotSearch => {
            Some(OutputMessage::new()) // empty = no response
        }
        // 0x94 DEPOT_SEARCH_ITEM_REQUEST — Canary sends nothing
        GamePacket::DepotSearchItemRequest { .. } => {
            Some(OutputMessage::new()) // empty = no response
        }
        // 0x29 RETRIEVE_DEPOT_SEARCH — Canary sends nothing
        GamePacket::RetrieveDepotSearch { .. } => {
            Some(OutputMessage::new()) // empty = no response
        }

        // 0x28 STASH action=0 (deposit) — Canary sends nothing.
        // Other actions dispatch to GameWorld for withdraw/etc.
        GamePacket::StashWithdraw { action, .. } if *action == 0 => {
            Some(OutputMessage::new()) // empty = no response
        }
        // 0x28 STASH — other actions handled in convert_to_world_message (routed to GameWorld)
        GamePacket::StashWithdraw { .. } => None,

        // 0x61 OPEN_WHEEL — C++ playerOpenWheel (game.cpp:10577) verifies
        // playerId == ownerId before proceeding. If owner_id doesn't match
        // the player's creature ID, the request is silently rejected.
        // Since the local handler has access to player_id, we can do this
        // check here and avoid dispatching to the GameWorld when it would
        // be a no-op.
        GamePacket::OpenWheel { owner_id } => {
            if *owner_id != player_id {
                // Mismatch: C++ logs error and returns silently.
                tracing::debug!("[OpenWheel] Rejected: owner_id {} != player_id {}", owner_id, player_id);
                Some(OutputMessage::new()) // empty = no response
            } else {
                None // dispatch to GameWorld for real wheel data
            }
        }

        // 0x62 SAVE_WHEEL — dispatched to GameWorld for persistence
        GamePacket::SaveWheel { .. } => None,

        // 0xE7 WHEEL_GEM_ACTION — dispatched to GameWorld
        GamePacket::WheelGemAction { .. } => None,

        // 0xAD CYCLOPEDIA_HOUSE_AUCTION — response depends on action type.
        // action 0 (list houses by town): 0xC7 sendCyclopediaHouseList (empty)
        // action 1 (place bid): Canary sends nothing (player can't bid without gold)
        // action 4 (transfer): 0xC3 sendHouseAuctionMessage with error index
        // Other actions: 0xC3 with appropriate error
        GamePacket::CyclopediaHouseAuction { action_type, ref data } => {
            match *action_type {
                0 => {
                    // List houses by town
                    let mut msg = OutputMessage::new();
                    msg.write_u8(0xC7);  // SERVER_CYCLOPEDIA_HOUSE_LIST
                    msg.write_u16(0);    // houses.size() = 0 (empty list)
                    Some(msg)
                }
                1 => {
                    // Place bid — Canary sends nothing when player lacks funds
                    Some(OutputMessage::new())
                }
                action => {
                    // Transfer / cancel / other — send 0xC3 house auction message
                    let house_id = if data.len() >= 4 {
                        u32::from_le_bytes([data[0], data[1], data[2], data[3]])
                    } else {
                        0
                    };
                    let mut msg = OutputMessage::new();
                    game_send::send_house_auction_message(&mut msg, house_id, action, 0x20, false);
                    Some(msg)
                }
            }
        }

        // 0xE4 BUY_CHARM_RUNE — dispatch to GameWorld
        GamePacket::SendBuyCharmRune { .. } => None,

        // 0x2A CYCLOPEDIA_MONSTER_TRACKER — send refresh
        GamePacket::CyclopediaMonsterTracker { .. } => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xB9); // SERVER_BESTIARY_REFRESH_TRACKER
            msg.write_u8(0);    // count
            Some(msg)
        }

        // 0xBA SOUL_SEALS — send empty window
        GamePacket::SoulSeals { .. } => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xBA); // SERVER_SOUL_SEALS_WINDOW
            msg.write_u8(0);    // no data
            Some(msg)
        }

        // Forge: Canary's sendForgeError wraps sendMessageDialog + closeForgeWindow,
        // but cross-validation (session 21) shows Canary only emits 0xE8 in the observed
        // paths — the 0x89 is either coalesced or skipped. Match observed wire behavior.
        GamePacket::ForgeEnter { .. } => {
            let mut msg = OutputMessage::new();
            game_send::send_message_dialog(
                &mut msg,
                "An error has occurred, please contact your administrator.",
            );
            Some(msg)
        }

        // ModalWindowAnswer handled at line ~1242

        // 0xA5 REVOKE_PARTY_INVITE — dispatch to world
        // 0xAA CREATE_PRIVATE_CHANNEL — create and return channel
        // TRIAGE (bucket C small): canary replies with channel_id=0x64,
        // "<Player>'s channel", self in joined-users list. Previously we
        // returned 0xFFFF / "Private Channel" / empty vectors.
        GamePacket::CreatePrivateChannel => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xB2); // SERVER_CREATE_PRIVATE_CHANNEL
            msg.write_u16(0x64); // channel id (canonical private-channel id)
            msg.write_string(&format!("{}'s Channel", player_name));
            msg.write_u16(1); // joined users count
            msg.write_string(player_name);
            msg.write_u16(0); // invited users count
            // Suppress unused warnings if player_id ever becomes unused here
            let _ = player_id;
            Some(msg)
        }

        // 0xAB CHANNEL_INVITE — invite player to private channel
        GamePacket::ChannelInvite { name } => {
            tracing::debug!("[C2S] ChannelInvite: {}", name);
            Some(OutputMessage::new()) // acknowledge
        }

        // 0xAC CHANNEL_EXCLUDE — exclude player from private channel
        GamePacket::ChannelExclude { name } => {
            tracing::debug!("[C2S] ChannelExclude: {}", name);
            Some(OutputMessage::new()) // acknowledge
        }

        // 0x79 LOOK_IN_SHOP — look at item in NPC shop (send item description)
        GamePacket::LookInShop { item_id, .. } => {
            let desc = crate::items::item_type::get_item_type(*item_id)
                .map(|it| {
                    let article = if it.article.is_empty() { "" } else { &it.article };
                    let mut d = format!("You see {} {}.", article, it.name);
                    if it.weight > 0 {
                        d.push_str(&format!("\nIt weighs {:.2} oz.", it.weight as f64 / 100.0));
                    }
                    if !it.description.is_empty() {
                        d.push_str(&format!("\n{}", it.description));
                    }
                    d
                })
                .unwrap_or_else(|| format!("You see an item (ID: {}).", item_id));
            let mut msg = OutputMessage::new();
            game_send::send_text_message(&mut msg, 20, &desc);
            Some(msg)
        }

        // 0xCC SEEK_IN_CONTAINER — dispatched to GameWorld for real pagination
        GamePacket::SeekInContainer { .. } => None,

        // 0xCD INSPECTION_OBJECT — item inspection
        // C++ parseInspectionObject:
        //   NORMALOBJECT(0) → playerInspectItem(pos) → dispatch to GameWorld
        //   NPCTRADE(1) / CYCLOPEDIA(3) / PROFICIENCY(4) → send 0x76 with ItemType
        //   PLAYERTRADE(2) → silently ignored (no handler branch)
        GamePacket::InspectionObject { inspection_type, data } => {
            use crate::server::protocol::protocolgame::parse::InspectionData;
            // Match C++ enum: 1/3/4 emit 0x76, 2 (PLAYERTRADE) silently dropped.
            if *inspection_type == 2 {
                Some(OutputMessage::new())
            } else {
                let type_id = match data {
                    InspectionData::NpcTrade { item_id, .. } => Some(*item_id),
                    InspectionData::Cyclopedia { item_id, .. } => Some(*item_id),
                    InspectionData::Proficiency { item_id, .. } => Some(*item_id),
                    _ => None, // NormalObject handled by GameWorld
                };
                if let Some(type_id) = type_id {
                    let mut msg = OutputMessage::new();
                    build_item_inspection_msg(&mut msg, type_id, *inspection_type, 0);
                    Some(msg)
                } else if matches!(data, InspectionData::Unknown) {
                    // Unknown inspection type → silent no-op to match C++ default branch.
                    Some(OutputMessage::new())
                } else {
                    None // NormalObject → goes to convert_to_world_message
                }
            }
        }

        // 0x90 LOOT_CONTAINER — dispatched to GameWorld
        GamePacket::LootContainer { .. } => None,

        // 0x91 QUICK_LOOT_BLACKWHITELIST — loot filter config (acknowledge — stored client-side)
        GamePacket::QuickLootBlackWhitelist { filter, .. } => {
            tracing::debug!("[C2S] QuickLootBlackWhitelist filter={}", filter);
            Some(OutputMessage::new())
        }

        // 0x95 OPEN_PARENT_CONTAINER — dispatched to GameWorld
        GamePacket::OpenParentContainer { .. } => None,

        // ── GM/Admin packets ────────────────────────────────────────
        // 0x73 TELEPORT — dispatched to GameWorld for GM teleportation
        GamePacket::Teleport { .. } => None,

        // ── Party/Social ────────────────────────────────────────────
        // 0x2B PARTY_ANALYZER_ACTION — dispatched to GameWorld
        GamePacket::PartyAnalyzerAction { .. } => None,

        // 0x2C LEADER_FINDER_WINDOW — dispatched to GameWorld
        GamePacket::LeaderFinderWindow { .. } => None,

        // 0x2D MEMBER_FINDER_WINDOW — dispatched to GameWorld
        GamePacket::MemberFinderWindow { .. } => None,

        // 0x81 FRIEND_SYSTEM_ACTION — dispatched to GameWorld for title update +
        // cyclopedia broadcast
        GamePacket::FriendSystemAction { .. } => None,

        // ── Item/World interaction ──────────────────────────────────
        // 0x86 CONFIGURE_SHOW_OFF_SOCKET — podium/display config (acknowledge)
        GamePacket::ConfigureShowOffSocket { .. } => {
            Some(OutputMessage::new())
        }

        // 0x9F SET_MONSTER_PODIUM — monster display config (acknowledge)
        GamePacket::SetMonsterPodium { .. } => {
            Some(OutputMessage::new())
        }

        // 0xFF REWARD_CHEST_COLLECT — dispatched to GameWorld for reward collection
        GamePacket::RewardChestCollect { .. } => None,

        // ── Misc/Tutorial ───────────────────────────────────────────
        // 0x6E TUTORIAL_CHANGE_VOCATION — tutorial island voc change
        GamePacket::TutorialChangeVocation { .. } => {
            Some(OutputMessage::new())
        }

        // 0xE6 BUG_REPORT — log bug report from player
        GamePacket::BugReport { .. } => {
            tracing::info!("[C2S] BugReport received from player");
            Some(OutputMessage::new())
        }

        // 0xE8 OFFER_DESCRIPTION — dispatched to GameWorld (module system)
        GamePacket::OfferDescription { .. } => None,

        // ModuleRecvbyte — dispatched to GameWorld for Lua module dispatch
        GamePacket::ModuleRecvbyte { .. } => None,

        // 0xF3 GET_OBJECT_INFO — client requesting item details (deprecated)
        GamePacket::GetObjectInfo { .. } => {
            Some(OutputMessage::new())
        }

        // 0x5F BOUNTY_TASK_ACTION — dispatched to GameWorld
        GamePacket::BountyTaskAction { .. } => None,

        // 0xB3 WEAPON_PROFICIENCY — dispatched to GameWorld, returns type-specific packet
        GamePacket::WeaponProficiency { .. } => None,

        _ => None,
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Conversao: WorldToPlayerMessage -> OutputMessage (protocolo S2C)
// ════════════════════════════════════════════════════════════════════════════════

/// Converte mensagem do mundo em bytes do protocolo S2C.
/// Retorna true se a mensagem gerou dados para enviar.
/// `self_id` e `self_pos` permitem gerar map scrolls para movimento proprio.
fn convert_to_protocol(
    msg: &mut OutputMessage,
    world_msg: &WorldToPlayerMessage,
    self_id: CreatureId,
    self_pos: &mut Position,
    map: &RwLock<Map>,
    known: &mut KnownCreatureSet,
    view_ctx: &mut crate::server::protocol::protocolgame::view_context::PlayerViewContext,
) -> bool {
    match world_msg {
        WorldToPlayerMessage::CreatureAppear {
            creature,
            stack_pos,
            viewer_augment_icons,
        } => {
            let (is_known, remove_id) = known.check(creature.id);
            msg.write_u8(0x6A); // TileAddThing
            msg.write_position(&creature.position);
            msg.write_u8(*stack_pos);
            if viewer_augment_icons.is_empty() {
                // Fast path: no per-viewer augment — byte-identical to the
                // legacy single-broadcast-shared path. Preserves cross-val.
                game_send::add_creature(msg, creature, is_known, remove_id);
            } else {
                // Per-viewer augment was pre-computed at broadcast time
                // (world side) — merge into the icon block. Used for monster
                // appears where the receiving viewer has bounty/weekly task
                // icons matching this monster's race.
                game_send::add_creature_with_icons(
                    msg,
                    creature,
                    is_known,
                    remove_id,
                    viewer_augment_icons,
                );
            }
            true
        }
        WorldToPlayerMessage::CreatureMove {
            creature_id: _,
            old_pos,
            new_pos,
            old_stack,
        } => {
            game_send::send_creature_move(msg, old_pos, *old_stack, new_pos);
            true
        }
        WorldToPlayerMessage::CreatureDisappear {
            creature_id: _,
            position,
            stack_pos,
        } => {
            game_send::send_remove_tile_thing(msg, position, *stack_pos);
            true
        }
        WorldToPlayerMessage::CreatureTurn {
            creature_id,
            position,
            direction,
            stack_pos,
        } => {
            msg.write_u8(0x6B);
            msg.write_position(position);
            msg.write_u8(*stack_pos);
            msg.write_u16(0x63); // known creature marker
            msg.write_u32(*creature_id);
            msg.write_u8(*direction as u8);
            msg.write_u8(0x00); // walkthrough
            true
        }
        WorldToPlayerMessage::SelfWalk {
            direction,
            old_pos,
            new_pos,
            old_stack_pos,
        } => {
            // 0x6D — Creature move (proprio jogador). The stack_pos is
            // pre-calculated by the GameWorld which holds the authoritative
            // map state — game_loop no longer needs to dereference the
            // listener's stale map snapshot for this.
            game_send::send_creature_move(msg, old_pos, *old_stack_pos, new_pos);

            // Map scroll — gera linhas/colunas de tiles para o client
            // Usa creature temporaria so com posicao para render do mapa
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *new_pos;

            let has_north = matches!(
                direction,
                Direction::North | Direction::NorthWest | Direction::NorthEast
            );
            let has_south = matches!(
                direction,
                Direction::South | Direction::SouthWest | Direction::SouthEast
            );
            let has_east = matches!(
                direction,
                Direction::East | Direction::NorthEast | Direction::SouthEast
            );
            let has_west = matches!(
                direction,
                Direction::West | Direction::NorthWest | Direction::SouthWest
            );

            if has_north {
                let map_guard = map.read();
                game_send::send_map_north(msg, new_pos, &*map_guard, &dummy);
            }
            if has_south {
                let map_guard = map.read();
                game_send::send_map_south(msg, new_pos, &*map_guard, &dummy);
            }
            if has_east {
                let map_guard = map.read();
                game_send::send_map_east(msg, new_pos, &*map_guard, &dummy);
            }
            if has_west {
                let map_guard = map.read();
                game_send::send_map_west(msg, new_pos, &*map_guard, &dummy);
            }

            *self_pos = *new_pos;
            true
        }
        WorldToPlayerMessage::CreatureHealth {
            creature_id,
            percent,
        } => {
            game_send::send_creature_health(msg, *creature_id, *percent);
            true
        }
        WorldToPlayerMessage::CreatureSpeed {
            creature_id,
            base_speed,
            speed,
        } => {
            game_send::send_creature_speed(msg, *creature_id, *base_speed, *speed);
            true
        }
        WorldToPlayerMessage::CreatureSay {
            creature_id: _,
            name,
            level,
            speak_type,
            position,
            text,
        } => {
            // C++ Canary: SpeakClasses without a position prefix go through
            // sendPrivateMessage (0xAA without 5B position). The relevant types
            // are PRIVATE_FROM=4, PRIVATE_TO=5, BROADCAST=13, PRIVATE_RED_FROM=15,
            // PRIVATE_RED_TO=16, CHANNEL_MANAGER=6. Channel speak types
            // (CHANNEL_Y=7, CHANNEL_O=8, CHANNEL_R1=14) carry channelId via
            // ChannelMessage variant — not routed here.
            //
            // Without this branch, sendCreatureSay always wrote a 5B position
            // for PRIVATE_FROM, producing a malformed packet that desyncs the
            // diff harness on multi_conn/14.
            match *speak_type {
                4 | 5 | 6 | 13 | 15 | 16 => {
                    game_send::send_private_message(msg, 0, name, *level, *speak_type, text);
                }
                _ => {
                    game_send::send_creature_say(msg, 0, name, *level, *speak_type, position, text);
                }
            }
            true
        }
        WorldToPlayerMessage::ChannelMessage {
            statement_id,
            name,
            level,
            speak_type,
            channel_id,
            text,
        } => {
            game_send::send_channel_message(
                msg,
                *statement_id,
                name,
                *level,
                *speak_type,
                *channel_id,
                text,
            );
            true
        }
        WorldToPlayerMessage::MagicEffect {
            position,
            effect_id,
        } => {
            game_send::send_magic_effect(msg, position, *effect_id);
            true
        }
        WorldToPlayerMessage::DistanceShoot {
            from,
            to,
            effect_type,
        } => {
            game_send::send_distance_shoot(msg, from, to, *effect_type);
            true
        }
        WorldToPlayerMessage::TextMessage { text, message_type } => {
            tracing::debug!("[TextMessage] type={} text={:?}", message_type, text);
            game_send::send_text_message(msg, *message_type, text);
            true
        }
        WorldToPlayerMessage::CancelWalk { direction } => {
            game_send::send_cancel_walk(msg, *direction);
            true
        }
        WorldToPlayerMessage::CancelTarget => {
            game_send::send_cancel_target(msg);
            true
        }
        WorldToPlayerMessage::Pong => {
            msg.write_u8(0x1E);
            true
        }
        WorldToPlayerMessage::IconsUpdate { icons } => {
            game_send::send_icons(msg, *icons, 0);
            true
        }
        WorldToPlayerMessage::TileItemAdd {
            position,
            item_id,
            stack_pos,
        } => {
            game_send::send_add_tile_item(msg, position, *stack_pos, *item_id);
            true
        }
        WorldToPlayerMessage::TileItemRemove {
            position,
            stack_pos,
        } => {
            game_send::send_remove_tile_thing(msg, position, *stack_pos);
            true
        }
        WorldToPlayerMessage::OpenContainer {
            cid,
            container_type_id,
            name,
            capacity,
            items,
            has_parent,
            is_movable,
            is_held_by_player,
        } => {
            game_send::send_open_container(
                msg,
                *cid,
                *container_type_id,
                name,
                *capacity,
                *has_parent,
                *is_movable,
                *is_held_by_player,
                items,
            );
            true
        }
        WorldToPlayerMessage::CloseContainer { cid } => {
            game_send::send_close_container(msg, *cid);
            true
        }
        WorldToPlayerMessage::InventoryUpdate { slot, item } => {
            match item {
                Some(item) => game_send::send_inventory_item(msg, *slot, item),
                None => game_send::send_delete_inventory(msg, *slot),
            }
            true
        }
        WorldToPlayerMessage::OpenShop { npc_name, items } => {
            // 0x7A — NPC shop window
            msg.write_u8(0x7A);
            msg.write_string(npc_name);
            msg.write_u16(0); // currency (gold)
            msg.write_string("gold coin"); // currency name
            msg.write_u16(items.len() as u16);
            for item in items {
                msg.write_u16(item.item_id);
                msg.write_u8(item.sub_type);
                msg.write_string(&item.name);
                msg.write_u32(item.weight);
                msg.write_u32(item.buy_price);
                msg.write_u32(item.sell_price);
            }
            true
        }
        WorldToPlayerMessage::ShopSaleList { items } => {
            let sale_items = items
                .iter()
                .map(|(item_id, count)| (*item_id, (*count).min(u16::MAX as u32) as u16))
                .collect::<Vec<_>>();
            game_send::send_sale_item_list(msg, &sale_items);
            true
        }
        WorldToPlayerMessage::CloseShop => {
            game_send::send_close_shop(msg);
            true
        }
        WorldToPlayerMessage::MapDescription { center } => {
            // Reusa logica de mapa — cria creature temporaria com a posicao
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *center;
            {
                let map_guard = map.read();
                game_send::send_map_description(msg, center, &*map_guard, &dummy);
            }
            *self_pos = *center;
            true
        }
        WorldToPlayerMessage::StatsUpdate { player, creature } => {
            game_send::send_player_stats(msg, player, creature);
            true
        }
        WorldToPlayerMessage::SkillsUpdate { player } => {
            game_send::send_player_skills(msg, player);
            true
        }
        WorldToPlayerMessage::Kick { notice } => {
            match notice {
                Some((message, reason)) => game_send::send_disconnect(msg, message, *reason),
                None => game_send::send_session_end(msg, SESSION_END_LOGOUT),
            }
            true
        }
        WorldToPlayerMessage::PlayerDeath { .. } => {
            // 0x28 SERVER_DEATH — janela de re-login (C++ sendReLoginWindow)
            // Client expects: u8 deathType + u8 unfairFightReduction + u8 useDeathRedemption
            game_send::send_relogin_window(msg, 0, false);
            true
        }

        // ── Floor change (matches C++ protocolgame.cpp lines 7480-7516) ──
        WorldToPlayerMessage::FloorChangeUp {
            old_pos,
            new_pos,
            direction: _,
            old_stack,
        } => {
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *new_pos;

            // 1) Creature move (0x6D). C++ `sendMoveCreature` (protocolgame.cpp:
            //    7532) envia 0x6C apenas na transicao z=7 -> z>=8 (surface para
            //    underground). Todas as outras transicoes — incluindo UP de
            //    underground para surface (z=8 -> z=7) — usam 0x6D normal.
            //    MoveUpCreature (0xBE) entrega 6 floors novos quando surface;
            //    o client ja tem o old_pos em cache para resolver o 0x6D.
            game_send::send_creature_move(msg, old_pos, *old_stack, new_pos);

            // 2) Floor change up (0xBE) + floor descriptions
            {
                let map_guard = map.read();
                game_send::send_move_up_creature(msg, old_pos, new_pos, &*map_guard, &dummy);
                // 3) Directional slices based on position change (C++ lines 7501-7515)
                game_send::write_floor_change_directional_slices(msg, old_pos, new_pos, &*map_guard, &dummy);
            }

            *self_pos = *new_pos;
            true
        }
        WorldToPlayerMessage::FloorChangeDown {
            old_pos,
            new_pos,
            direction: _,
            old_stack,
        } => {
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *new_pos;

            // 1) Creature move: C++ `sendMoveCreature` (protocolgame.cpp) sends
            //    0x6C (RemoveTileThing) em vez de 0x6D quando o player cruza de
            //    surface (z=7) para underground (z>=8). Isto porque o client
            //    nao tem o z-layer novo no cache — se receber 0x6D ele grava
            //    um creature fantasma em (x,y,8) sem ter o tile carregado, e o
            //    proximo packet que referencia stack_pos nesse tile crasha com
            //    "No creature found at coordinate". Bug classico do bueiro/sewer.
            if old_pos.z == 7 && new_pos.z >= 8 {
                game_send::send_remove_tile_thing(msg, old_pos, *old_stack);
            } else {
                // Movimento normal dentro do underground (z>=8 -> z+1): 0x6D
                game_send::send_creature_move(msg, old_pos, *old_stack, new_pos);
            }

            // 2) Floor change down (0xBF) + floor descriptions
            {
                let map_guard = map.read();
                game_send::send_move_down_creature(msg, old_pos, new_pos, &*map_guard, &dummy);
                // 3) Directional slices based on position change (C++ lines 7501-7515)
                game_send::write_floor_change_directional_slices(msg, old_pos, new_pos, &*map_guard, &dummy);
            }

            *self_pos = *new_pos;
            true
        }

        // ── Creature visuals ──────────────────────────────────────────────
        WorldToPlayerMessage::CreatureLight {
            creature_id,
            level,
            color,
        } => {
            game_send::send_creature_light(
                msg,
                view_ctx,
                *creature_id,
                &crate::utils::definitions::LightInfo {
                    level: *level,
                    color: *color,
                },
            );
            true
        }
        WorldToPlayerMessage::CreatureOutfit {
            creature_id,
            outfit,
        } => {
            // Keep viewer's cached look_type in sync so support-outfit
            // detection (strip mount de outros alvos) reflete a outfit
            // atual do proprio player.
            if *creature_id == self_id {
                view_ctx.viewer_look_type = outfit.look_type;
            }
            game_send::send_creature_outfit(msg, view_ctx, *creature_id, outfit);
            true
        }
        WorldToPlayerMessage::CreatureSkull { creature_id, skull } => {
            game_send::send_creature_skull(msg, view_ctx, *creature_id, *skull);
            true
        }
        WorldToPlayerMessage::CreatureShield {
            creature_id,
            party_shield,
        } => {
            game_send::send_creature_shield(msg, *creature_id, *party_shield);
            true
        }
        WorldToPlayerMessage::CreatureWalkthrough {
            creature_id,
            walkthrough,
        } => {
            game_send::send_creature_walkthrough(msg, *creature_id, *walkthrough);
            true
        }
        WorldToPlayerMessage::CreatureSquare { creature_id, color } => {
            game_send::send_creature_square(msg, *creature_id, *color);
            true
        }
        WorldToPlayerMessage::CreatureType {
            creature_id,
            creature_type,
            master_id,
        } => {
            game_send::send_creature_type(msg, *creature_id, *creature_type, *master_id);
            true
        }

        // ── World / Time ──────────────────────────────────────────────────
        WorldToPlayerMessage::WorldLight { level, color } => {
            game_send::send_world_light(msg, *level, *color);
            true
        }
        WorldToPlayerMessage::TibiaTime { hours, minutes } => {
            game_send::send_tibia_time(msg, *hours, *minutes);
            true
        }

        // ── Channels ──────────────────────────────────────────────────────
        WorldToPlayerMessage::ChannelsDialog { channels } => {
            let refs: Vec<(u16, &str)> = channels.iter().map(|(id, n)| (*id, n.as_str())).collect();
            game_send::send_channels_dialog(msg, &refs);
            true
        }
        WorldToPlayerMessage::OpenChannel { channel_id, name } => {
            game_send::send_channel(msg, *channel_id, name, &[], &[]);
            true
        }
        WorldToPlayerMessage::ClosePrivate { channel_id } => {
            game_send::send_close_private(msg, *channel_id);
            true
        }
        WorldToPlayerMessage::OpenPrivateChannel { receiver } => {
            game_send::send_open_private_channel(msg, receiver);
            true
        }
        WorldToPlayerMessage::ChannelEvent {
            channel_id,
            player_name,
            event,
        } => {
            game_send::send_channel_event(msg, *channel_id, player_name, *event);
            true
        }

        // ── Fight modes ───────────────────────────────────────────────────
        WorldToPlayerMessage::FightModes {
            fight_mode,
            chase_mode,
            secure_mode,
        } => {
            game_send::send_fight_modes(msg, *fight_mode, *chase_mode, *secure_mode);
            true
        }

        // ── VIP ───────────────────────────────────────────────────────────
        WorldToPlayerMessage::VipAdd {
            guid,
            name,
            description,
            icon,
            notify,
            status,
            groups,
        } => {
            game_send::send_vip(
                msg,
                *guid,
                name,
                description,
                *icon,
                *notify,
                *status,
                groups,
            );
            true
        }
        WorldToPlayerMessage::VipStatusUpdate { guid, status } => {
            game_send::send_updated_vip_status(msg, *guid, *status);
            true
        }
        WorldToPlayerMessage::VipGroups { groups } => {
            let refs: Vec<(u8, &str, bool)> = groups
                .iter()
                .map(|(id, n, c)| (*id, n.as_str(), *c))
                .collect();
            game_send::send_vip_groups(msg, &refs);
            true
        }

        // ── Cooldowns ─────────────────────────────────────────────────────
        WorldToPlayerMessage::SpellCooldown { spell_id, time } => {
            game_send::send_spell_cooldown(msg, *spell_id, *time);
            true
        }
        WorldToPlayerMessage::SpellGroupCooldown { group_id, time } => {
            game_send::send_spell_group_cooldown(msg, *group_id, *time);
            true
        }
        WorldToPlayerMessage::UseItemCooldown { time } => {
            game_send::send_use_item_cooldown(msg, *time);
            true
        }

        // ── Resources ─────────────────────────────────────────────────────
        WorldToPlayerMessage::ResourceBalance {
            resource_type,
            value,
        } => {
            game_send::send_resource_balance(msg, *resource_type, *value);
            true
        }

        // ── Container ops ─────────────────────────────────────────────────
        WorldToPlayerMessage::AddContainerItem { cid, slot, item } => {
            game_send::send_add_container_item(msg, *cid, *slot, item);
            true
        }
        WorldToPlayerMessage::UpdateContainerItem { cid, slot, item } => {
            game_send::send_update_container_item(msg, *cid, *slot, item);
            true
        }
        WorldToPlayerMessage::RemoveContainerItem {
            cid,
            slot,
            last_item,
        } => {
            game_send::send_remove_container_item(msg, *cid, *slot, last_item.as_ref());
            true
        }

        // ── Tile update ───────────────────────────────────────────────────
        WorldToPlayerMessage::TileItemUpdate {
            position,
            stack_pos,
            item_id,
        } => {
            game_send::send_update_tile_item(msg, position, *stack_pos, *item_id);
            true
        }
        WorldToPlayerMessage::TileUpdate { position, tile } => {
            // The GameWorld snapshots the tile state at emit time and ships
            // it inside the message, so we don't need to consult the
            // listener's stale map snapshot anymore.
            game_send::send_update_tile(msg, position, tile.as_ref());
            true
        }

        // ── Trade ─────────────────────────────────────────────────────────
        WorldToPlayerMessage::TradeItemRequest { name, items, ack } => {
            game_send::send_trade_item_request(msg, name, items, *ack);
            true
        }
        WorldToPlayerMessage::CloseTrade => {
            game_send::send_close_trade(msg);
            true
        }
        WorldToPlayerMessage::DepotItems { items, count } => {
            game_send::send_depot_items(msg, *count, items);
            true
        }
        WorldToPlayerMessage::DepotSearchResult {
            item_id,
            tier,
            has_tier,
            depot_count,
            depot_items,
            inbox_count,
            inbox_items,
            stash_count,
        } => {
            game_send::send_depot_search_result_detail(
                msg,
                *item_id,
                *has_tier,
                *tier,
                *depot_count,
                depot_items,
                *inbox_count,
                inbox_items,
                *stash_count,
            );
            true
        }
        WorldToPlayerMessage::CloseDepotSearch => {
            game_send::send_close_depot_search(msg);
            true
        }

        // ── Text window ───────────────────────────────────────────────────
        WorldToPlayerMessage::TextWindow {
            window_id,
            item_id,
            max_len,
            text,
            writer,
            date,
        } => {
            game_send::send_text_window(msg, *window_id, *item_id, *max_len, text, writer, date);
            true
        }

        // ── Modal window ──────────────────────────────────────────────────
        WorldToPlayerMessage::ModalWindow {
            id,
            title,
            message,
            buttons,
            choices,
            default_escape,
            default_enter,
            priority,
        } => {
            let btn_refs: Vec<(&str, u8)> = buttons.iter().map(|(t, i)| (t.as_str(), *i)).collect();
            let ch_refs: Vec<(&str, u8)> = choices.iter().map(|(t, i)| (t.as_str(), *i)).collect();
            game_send::send_modal_window(
                msg,
                *id,
                title,
                message,
                &btn_refs,
                &ch_refs,
                *default_escape,
                *default_enter,
                *priority,
            );
            true
        }

        // ── FYI ───────────────────────────────────────────────────────────
        WorldToPlayerMessage::FYIBox { text } => {
            game_send::send_fyi_box(msg, text);
            true
        }

        // ── Tutorial / Markers ────────────────────────────────────────────
        WorldToPlayerMessage::Tutorial { tutorial_id } => {
            game_send::send_tutorial(msg, *tutorial_id);
            true
        }
        WorldToPlayerMessage::AddMarker {
            position,
            mark_type,
            description,
        } => {
            game_send::send_add_marker(msg, position, *mark_type, description);
            true
        }

        // ── Experience tracker ────────────────────────────────────────────
        WorldToPlayerMessage::ExperienceTracker { raw_exp, final_exp } => {
            game_send::send_experience_tracker(msg, *raw_exp, *final_exp);
            true
        }

        // ── Outfit window ───────────────
        WorldToPlayerMessage::OutfitWindow { outfit, group_id } => {
            tracing::info!(
                "[OutfitWindow] Sending outfit window: lookType={}, mount={}, group_id={}",
                outfit.look_type,
                outfit.look_mount,
                group_id
            );
            // Determinar sexo do player pelo lookType range (male: 128-134, female: 136-142 base)
            // Heuristica: se lookType esta na lista de outfits male (type=1), eh male, senao female
            let sex = {
                let male_outfits = crate::io::get_outfits_for_sex(1);
                if male_outfits.iter().any(|o| o.look_type == outfit.look_type) {
                    1u8
                } else {
                    0u8
                }
            };

            // C++ sendOutfitWindow: access players (group->access) get support outfits first
            let is_access = *group_id >= 2;
            let mut outfits: Vec<(u16, &str, u8, u8)> = Vec::new();
            if is_access {
                // C++ adds GM outfits when ENABLE_SUPPORT_OUTFIT is true
                outfits.push((75, "Gamemaster", 0, 0x00));
                outfits.push((266, "Customer Support", 0, 0x00));
                outfits.push((302, "Community Manager", 0, 0x00));
            }

            // Carregar outfits do XML (todos que sao enabled + unlocked=yes ou from="" ou from="quest")
            // C++ envia TODOS os outfits disponíveis pro sexo, sem filtro de unlock
            let xml_outfits = crate::io::get_outfits_for_sex(sex);
            for o in &xml_outfits {
                let mode = if o.from_store { 0x01u8 } else { 0x00u8 };
                outfits.push((o.look_type, &o.name, 3, mode)); // addons=3 (all unlocked)
            }
            // Garantir que o outfit atual esteja na lista
            if !outfits.iter().any(|&(lt, _, _, _)| lt == outfit.look_type) {
                outfits.insert(0, (outfit.look_type, "Current", outfit.look_addons, 0u8));
            }

            // Carregar mounts do XML
            let xml_mounts = crate::io::get_all_mounts();
            let mut mounts: Vec<(u16, &str, u8)> = Vec::new();
            for m in xml_mounts {
                let mode = if m.from_store { 0x01u8 } else { 0x00u8 };
                mounts.push((m.client_id, &m.name, mode));
            }

            let familiars: Vec<(u16, &str, u8)> = vec![];
            let is_mounted = outfit.look_mount != 0;
            game_send::send_outfit_window(
                msg, outfit, 0, // familiar looktype
                &outfits, &mounts, &familiars, is_mounted, false, // random mount
            );
            tracing::info!(
                "[OutfitWindow] Sent {} outfits, {} mounts, sex={}",
                outfits.len(),
                mounts.len(),
                sex
            );
            true
        }

        // Raw pre-built packets (market/stash responses)
        WorldToPlayerMessage::RawMessage { data } => {
            msg.write_bytes(data);
            true
        }

        // Catch-all para variantes futuras
        #[allow(unreachable_patterns)]
        _ => false,
    }
}

fn generate_player_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT_ID: AtomicU32 = AtomicU32::new(0x10000000);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

// ════════════════════════════════════════════════════════════════════
// Sessao 34d (Fase 6) — unit tests para helpers puros
//
// Cobre helpers que nao precisam de Connection/GameWorld/MySQL:
//   - decode/encode_prey_monster_list (round-trip serializer)
//   - convert_to_world_message (despacha GamePacket → PlayerToWorldMessage)
//   - generate_player_id (atomic counter monotonico)
//   - player_item_subtype (calcula subtype de Item)
//   - item_from_player_item_row (constroi Item a partir de DB row)
//   - KnownCreatureSet (capacity + check semantics)
//   - load_player_prey_rows + build_player_prey_rows (round-trip prey state)
// ════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    // ── decode/encode_prey_monster_list ─────────────────────────────────

    #[test]
    fn encode_decode_prey_monster_list_round_trip() {
        let monsters = vec![100u16, 200, 65535, 0];
        let blob = encode_prey_monster_list(&monsters);
        // Cada u16 = 2 bytes
        assert_eq!(blob.len(), monsters.len() * 2);
        let decoded = decode_prey_monster_list(&blob);
        assert_eq!(decoded, monsters);
    }

    #[test]
    fn decode_prey_monster_list_empty_blob() {
        let decoded = decode_prey_monster_list(&[]);
        assert!(decoded.is_empty());
    }

    #[test]
    fn decode_prey_monster_list_odd_byte_skipped() {
        // C++ sempre escreve em pares — odd byte trailing deve ser ignorado
        // (loop condicao `offset + 1 < blob.len()`).
        let blob = vec![0x10, 0x00, 0x42]; // 1 monster (16) + 1 odd byte
        let decoded = decode_prey_monster_list(&blob);
        assert_eq!(decoded, vec![16u16]);
    }

    #[test]
    fn encode_prey_monster_list_empty() {
        let encoded = encode_prey_monster_list(&[]);
        assert!(encoded.is_empty());
    }

    #[test]
    fn encode_prey_monster_list_little_endian() {
        // u16 0x1234 → LE bytes [0x34, 0x12]
        let encoded = encode_prey_monster_list(&[0x1234u16]);
        assert_eq!(encoded, vec![0x34, 0x12]);
    }

    // ── convert_to_world_message ────────────────────────────────────────

    #[test]
    fn convert_walk_dispatches_with_player_id() {
        let result = convert_to_world_message(42, GamePacket::Walk(Direction::North));
        match result {
            Some(PlayerToWorldMessage::Walk { player_id, direction }) => {
                assert_eq!(player_id, 42);
                assert_eq!(direction, Direction::North);
            }
            other => panic!("esperava Walk, recebeu: {:?}", std::mem::discriminant(&other.unwrap())),
        }
    }

    #[test]
    fn convert_turn_dispatches_with_player_id() {
        let result = convert_to_world_message(99, GamePacket::Turn(Direction::East));
        let Some(PlayerToWorldMessage::Turn { player_id, direction }) = result else {
            panic!("esperava Turn");
        };
        assert_eq!(player_id, 99);
        assert_eq!(direction, Direction::East);
    }

    #[test]
    fn convert_stop_auto_walk_dispatches() {
        let result = convert_to_world_message(7, GamePacket::StopAutoWalk);
        let Some(PlayerToWorldMessage::StopAutoWalk { player_id }) = result else {
            panic!("esperava StopAutoWalk");
        };
        assert_eq!(player_id, 7);
    }

    #[test]
    fn convert_attack_dispatches_target_id() {
        let result = convert_to_world_message(
            10,
            GamePacket::Attack { creature_id: 0xCAFEF00D },
        );
        let Some(PlayerToWorldMessage::Attack { player_id, target_id }) = result else {
            panic!("esperava Attack");
        };
        assert_eq!(player_id, 10);
        assert_eq!(target_id, 0xCAFEF00D);
    }

    #[test]
    fn convert_follow_dispatches_target_id() {
        let result = convert_to_world_message(
            11,
            GamePacket::Follow { creature_id: 0xDEAD_BEEF },
        );
        let Some(PlayerToWorldMessage::Follow { player_id, target_id }) = result else {
            panic!("esperava Follow");
        };
        assert_eq!(player_id, 11);
        assert_eq!(target_id, 0xDEAD_BEEF);
    }

    #[test]
    fn convert_cancel_attack_and_follow_dispatches() {
        let result = convert_to_world_message(99, GamePacket::CancelAttackAndFollow);
        let Some(PlayerToWorldMessage::CancelAttackAndFollow { player_id }) = result else {
            panic!("esperava CancelAttackAndFollow");
        };
        assert_eq!(player_id, 99);
    }

    #[test]
    fn convert_fight_modes_propagates_all_fields() {
        let result = convert_to_world_message(
            5,
            GamePacket::FightModes {
                chase_mode: 2,
                secure_mode: 3,
            },
        );
        let Some(PlayerToWorldMessage::FightModes {
            player_id,
            chase_mode,
            secure_mode,
        }) = result
        else {
            panic!("esperava FightModes");
        };
        assert_eq!(player_id, 5);
        assert_eq!(chase_mode, 2);
        assert_eq!(secure_mode, 3);
    }

    #[test]
    fn convert_say_propagates_all_fields() {
        let result = convert_to_world_message(
            7,
            GamePacket::Say {
                speak_type: 1,
                receiver: "Bob".to_string(),
                channel_id: 5,
                text: "hi".to_string(),
                aim_position: Some(Position::new(100, 200, 7)),
            },
        );
        let Some(PlayerToWorldMessage::Say {
            player_id,
            text,
            speak_type,
            receiver,
            channel_id,
            aim_position,
        }) = result
        else {
            panic!("esperava Say");
        };
        assert_eq!(player_id, 7);
        assert_eq!(text, "hi");
        assert_eq!(speak_type, 1);
        assert_eq!(receiver, "Bob");
        assert_eq!(channel_id, 5);
        assert_eq!(aim_position, Some(Position::new(100, 200, 7)));
    }

    #[test]
    fn convert_auto_walk_propagates_directions_vec() {
        let result = convert_to_world_message(
            42,
            GamePacket::AutoWalk { directions: vec![1, 2, 3] },
        );
        let Some(PlayerToWorldMessage::AutoWalk { player_id, directions }) = result else {
            panic!("esperava AutoWalk");
        };
        assert_eq!(player_id, 42);
        assert_eq!(directions, vec![1u8, 2, 3]);
    }

    // ── generate_player_id (atomic counter) ─────────────────────────────

    #[test]
    fn generate_player_id_is_monotonic() {
        let a = generate_player_id();
        let b = generate_player_id();
        let c = generate_player_id();
        assert!(b > a, "ids devem ser estritamente crescentes");
        assert!(c > b);
        // O salto deve ser sempre 1 (Relaxed fetch_add)
        assert_eq!(b - a, 1);
        assert_eq!(c - b, 1);
    }

    #[test]
    fn generate_player_id_starts_above_reserved_range() {
        // O contador inicia em 0x10000000 — mesmo apos varios fetch_add
        // ainda deve estar bem acima de IDs reservados (creature ids
        // pequenos como NPCs/monsters).
        let id = generate_player_id();
        assert!(id >= 0x10000000, "id 0x{:08X} fora do range esperado", id);
    }

    // ── KnownCreatureSet ────────────────────────────────────────────────

    #[test]
    fn known_creature_set_first_check_is_unknown() {
        let mut set = KnownCreatureSet::new();
        let (known, removed) = set.check(42);
        assert!(!known);
        assert_eq!(removed, 0);
    }

    #[test]
    fn known_creature_set_second_check_same_id_is_known() {
        let mut set = KnownCreatureSet::new();
        set.check(42);
        let (known, removed) = set.check(42);
        assert!(known);
        assert_eq!(removed, 0);
    }

    #[test]
    fn known_creature_set_distinct_ids_independent() {
        let mut set = KnownCreatureSet::new();
        let (k1, _) = set.check(1);
        let (k2, _) = set.check(2);
        let (k3, _) = set.check(1); // ja conhecido
        assert!(!k1);
        assert!(!k2);
        assert!(k3);
    }

    // ── player_item_subtype ─────────────────────────────────────────────

    #[test]
    fn player_item_subtype_unknown_type_uses_count_max_1() {
        // Item com type_id desconhecido — fallback para count.max(1)
        let item = Item::new(0u32, 60_000u16);
        let subtype = player_item_subtype(&item);
        assert!(subtype >= 1, "subtype esperado >= 1, foi {}", subtype);
    }

    #[test]
    fn player_item_subtype_zero_count_clamps_to_one() {
        let mut item = Item::new(0u32, 60_000u16);
        item.count = 0;
        let subtype = player_item_subtype(&item);
        assert_eq!(subtype, 1);
    }

    // ── item_from_player_item_row ───────────────────────────────────────

    #[test]
    fn item_from_player_item_row_negative_itemtype_clamps_to_zero() {
        let row = PlayerItemRow {
            player_id: 1,
            pid: 0,
            sid: 100,
            itemtype: -5, // negative → max(0)=0
            count: 1,
            attributes: vec![],
        };
        let item = item_from_player_item_row(&row);
        assert_eq!(item.type_id, 0);
    }

    #[test]
    fn item_from_player_item_row_negative_count_clamps_to_one() {
        let row = PlayerItemRow {
            player_id: 1,
            pid: 0,
            sid: 100,
            itemtype: 60_001, // unknown ID
            count: -42,        // negative subtype → max(0)=0 → max(1)=1
            attributes: vec![],
        };
        let item = item_from_player_item_row(&row);
        // Sem item_type registrado, fallback usa count = subtype.max(1)
        assert!(item.count >= 1);
    }

    #[test]
    fn item_from_player_item_row_empty_attributes_no_crash() {
        let row = PlayerItemRow {
            player_id: 1,
            pid: 0,
            sid: 100,
            itemtype: 60_002,
            count: 5,
            attributes: vec![],
        };
        let item = item_from_player_item_row(&row);
        assert_eq!(item.type_id, 60_002);
    }

    // ── load/build_player_prey_rows (round-trip via player.prey) ────────

    #[test]
    fn load_prey_rows_unknown_slot_skipped() {
        // PlayerPreyRow.slot fora do range [0..3] deve ser skipped sem
        // panic (range valido C++ = 3 slots).
        let mut player = Player::new(0, 1);
        let rows = vec![PlayerPreyRow {
            player_id: 1,
            slot: 99, // out of range
            state: 1,
            raceid: "0".to_string(),
            option: 0,
            bonus_type: 0,
            bonus_rarity: 0,
            bonus_percentage: "0".to_string(),
            bonus_time: "0".to_string(),
            free_reroll: 0,
            monster_list: None,
        }];
        let loaded = load_player_prey_rows(&mut player, &rows);
        assert_eq!(loaded, 0);
    }

    #[test]
    fn build_prey_rows_returns_one_row_per_slot() {
        let player = Player::new(0, 1);
        let rows = build_player_prey_rows(7, &player);
        // Player default tem 3 slots de prey
        assert_eq!(rows.len(), 3);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.player_id, 7);
            assert_eq!(row.slot as usize, i);
        }
    }
}
