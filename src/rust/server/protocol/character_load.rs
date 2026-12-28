//! A character as the database has it: for the login, and for the scripts that
//! ask for a player who is not online.
//!
//! C++ side: `IOLoginData::loadPlayer`.

use anyhow::Result;
use sqlx::MySqlPool;
use tracing::{info, warn};

use super::game_loop::{
    load_depot_boxes, load_depot_rows, load_player_container_rows, load_player_inventory_rows, load_player_prey_rows,
};
use crate::creatures::creature::Creature;
use crate::creatures::player::player::Player;
use crate::creatures::player::systems::proficiency_shape::proficiencies_from_blob;
use crate::database::models::PlayerRow;
use crate::database::queries;
use crate::enums::creature::{CreatureType, PlayerPronoun, PlayerSex, VocationType};
use crate::game::player_save::unix_now;
use crate::utils::definitions::{CreatureId, Position};

pub struct LoadedCharacter {
    pub player: Player,
    pub creature: Creature,
    /// Id and name of who is in the VIP list of the account.
    pub vips: Vec<(u32, String)>,
}

/// `player_id` is the id the character has in the world. What did not load
/// would be saved empty, so any failure of those parts is one of the whole.
pub async fn load(
    pool: Option<&MySqlPool>,
    player_id: CreatureId,
    name: &str,
    row: Option<&PlayerRow>,
) -> Result<LoadedCharacter> {
    let session_started_at = unix_now();
    let mut player = Player::new(player_id, 1);
    let mut creature = Creature::new(player_id, name.into(), CreatureType::Player);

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

    if let Some(row) = row {
        player.id = row.id.max(0) as u32;
        player.account_id = row.account_id;
        player.guild_id = row.guild_id;
        player.guild_rank = row.guild_rank;
        player.guild_nick = row.guild_nick.clone().unwrap_or_default();
        if row.posx > 0 && row.posy > 0 {
            creature.position = Position::new(row.posx as u16, row.posy as u16, row.posz as u8);
        }
        player.set_group(row.group_id.clamp(0, 255) as u8);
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
        player.prey_cards = row.prey_wildcard.max(0) as u32;
        player.task_points = row.task_points;
        player.boss_points = row.boss_points.max(0) as u64;
        player.isreward = row.isreward;
        // It runs out offline too. C++ rounds up.
        let skull_ends = row.skulltime.max(0) as u64;
        if skull_ends > session_started_at {
            player.skull = row.skull.max(0) as u8;
            player.skull_time = skull_ends - session_started_at + 2;
        }
        player.session_started_at = session_started_at;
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
            proficiencies_from_blob(
                &row.weapon_proficiencies,
            );
        player.vocation =
            VocationType::from_u16(row.vocation.max(0) as u16);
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
        if player.has_flag(crate::creatures::player::combat_state::FLAG_SET_MAX_SPEED) {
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

    // ── Carregar itens do inventário do banco de dados ───────────
    let mut vips: Vec<(u32, String)> = Vec::new();
    if let (Some(row), Some(pool)) = (row, pool) {
        match queries::load_player_items(pool, row.id).await {
            Ok(item_rows) => {
                let loaded = load_player_inventory_rows(&mut player, &item_rows);
                if loaded > 0 {
                    info!("Inventory loaded: {} items for {}", loaded, name);
                    // Recalculate equipment abilities after loading inventory
                    player.recalculate_abilities();
                }
            }
            Err(e) => return Err(e.context("inventory")),
        }

        match queries::load_player_storage(pool, row.id).await {
            Ok(storage_rows) => {
                let mut loaded = 0u32;
                for entry in storage_rows {
                    if let Ok(key) = i32::try_from(entry.key) {
                        player.set_storage(key, entry.value);
                        loaded += 1;
                    } else {
                        warn!(
                            "Skipping storage key {} for {} because it does not fit in i32",
                            entry.key, name
                        );
                    }
                }
                if loaded > 0 {
                    info!("Storage loaded: {} entries for {}", loaded, name);
                }
            }
            Err(e) => return Err(e.context("storage")),
        }

        // Um erro aqui recusa o login: seguir sem os outfits faria o proximo save apaga-los.
        for (key, value) in queries::load_player_appearance(pool, row.id)
            .await?
            .to_storage()
        {
            player.set_storage(key, value);
        }

        match queries::load_player_spells(pool, row.id).await {
            Ok(spells) => {
                for spell in &spells {
                    player.learn_spell(spell);
                }
                if !spells.is_empty() {
                    info!(
                        "Spells loaded: {} entries for {}",
                        spells.len(),
                        name
                    );
                }
            }
            Err(e) => return Err(e.context("spells")),
        }

        // Load conditions from DB
        match queries::load_player_conditions(pool, row.id).await {
            // They start when the player enters the world.
            Ok(blob) => creature.conditions = crate::game::condition_blob::deserialize(&blob),
            Err(e) => return Err(e.context("conditions")),
        }

        // Load depot items
        match queries::load_player_depot_items(pool, row.id).await {
            Ok(depot_rows) => {
                for (number, items) in load_depot_boxes(&depot_rows) {
                    player.fill_depot_box(number.max(0) as usize, items);
                }
                if !depot_rows.is_empty() {
                    info!(
                        "Depot loaded: {} items for {}",
                        depot_rows.len(),
                        name
                    );
                }
            }
            Err(e) => return Err(e.context("depot")),
        }

        let rewards = queries::load_player_reward_items(pool, row.id).await?;
        player.rewards = load_depot_rows(&rewards);

        match queries::load_player_inbox_items(pool, row.id).await {
            Ok(inbox_rows) => {
                let loaded = load_player_container_rows(&mut player.depot_inbox, &inbox_rows);
                if loaded > 0 {
                    info!("Inbox loaded: {} items for {}", loaded, name);
                }
            }
            Err(e) => return Err(e.context("inbox")),
        }

        match queries::load_account_premium_end(pool, row.account_id).await {
            Ok(end) => player.premium_ends = end,
            Err(e) => tracing::warn!("Failed to load premium of {}: {}", name, e),
        }

        player.load_wheel_extra_points();
        match queries::load_player_wheeldata(pool, row.id).await {
            Ok(wheel_blob) => {
                player.wheel.load_slot_points(&wheel_blob);
                player.load_wheel_gems();
            }
            Err(e) => tracing::warn!("Failed to load wheel for {}: {}", name, e),
        }

        match queries::load_player_prey(pool, row.id).await {
            Ok(prey_rows) => {
                if load_player_prey_rows(&mut player, &prey_rows) {
                    player.prey.after_load(player.is_premium());
                } else {
                    player.prey.start(player.is_premium(), player.level);
                }
            }
            Err(e) => return Err(e.context("prey")),
        }

        // Load stash items
        match queries::load_player_stash(pool, row.id).await {
            Ok(stash_rows) => {
                for (item_id, count) in &stash_rows {
                    player.add_item_on_stash(*item_id, *count);
                }
                if !stash_rows.is_empty() {
                    info!("Stash loaded: {} item types for {}", stash_rows.len(), name);
                }
            }
            Err(e) => return Err(e.context("stash")),
        }

        match crate::database::progress::load(pool, row.id as u32).await {
            Ok(progress) => progress.apply(&mut player),
            Err(e) => tracing::error!("Failed to load the progress of {}: {}", name, e),
        }

        player.exiva = crate::creatures::player::exiva::ExivaRestrictions::load(player.id);

        // Load VIP list from DB (account-based)
        match queries::load_account_viplist(pool, row.account_id as i32).await {
            Ok(vip_entries) => {
                for (vip_guid, _name) in &vip_entries {
                    player.vip_list.insert(*vip_guid);
                }
                if !vip_entries.is_empty() {
                    info!("VIP loaded: {} entries for {}", vip_entries.len(), name);
                }
                vips = vip_entries;
            }
            Err(e) => {
                tracing::warn!("Failed to load VIP for {}: {}", name, e);
            }
        }
    }

    let had_store_inbox = player.get_store_inbox().is_some();
    let _ = player.ensure_store_inbox();
    if !had_store_inbox {
        info!("Store inbox created for {}", name);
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

    Ok(LoadedCharacter { player, creature, vips })
}
