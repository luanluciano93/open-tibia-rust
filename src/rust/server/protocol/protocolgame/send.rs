//! Server->Client game protocol — todos os pacotes S2C.
//!
//! Conversao completa de C++ `protocolgame.cpp` (funcoes send*).
//! Opcodes validados contra TibiaTrace ServerOpcodes.hpp.
//! Branches oldProtocol IGNORADAS — somente protocolo mais recente (15.23+).
//!
//! Organizacao:
//!   1. Login sequence
//!   2. Map / Tile
//!   3. Creature
//!   4. Container / Inventory
//!   5. Chat / Channel
//!   6. Stats / Skills
//!   7. Combat / Effects
//!   8. NPC / Shop / Trade
//!   9. VIP
//!  10. Party
//!  11. Quest / Modal
//!  12. Market
//!  13. Cyclopedia / Bestiary / Bosstiary
//!  14. Prey
//!  15. Forge
//!  16. Imbuement
//!  17. Depot Search / Stash / Loot
//!  18. Misc (Screenshot, Sound, Wheel, etc)
//!  19. Helpers internos

// Opcodes S2C disponiveis em super::opcodes::ServerOpcodes para referencia.
// As funcoes send_* usam hex literals diretamente — o enum e a fonte canonica
// dos valores e serve para logging/debugging.

use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::{LootEntry, MonsterType, MONSTER_TYPES};
use crate::creatures::player::player::Player;
use crate::creatures::player::prey::{PreySlot, PreySlotState};
use crate::creatures::player::systems::proficiency_shape::ShapedSlot;
use crate::enums::creature::CreatureType;
use crate::enums::network::Resource;
use crate::io::xml::{
    get_all_mounts, get_outfits_for_sex, get_vocation, load_mounts, load_outfits, MOUNTS, OUTFITS,
};
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::utils::constants::SERVER_BEAT;
use crate::utils::definitions::{CreatureId, LightInfo, Outfit, Position};
use crate::world::map::Map;
use crate::world::tile::Tile;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
struct FamiliarData {
    vocation: u16,
    look_type: u16,
    name: String,
    familiar_type: String,
    enabled: bool,
}

static FAMILIARS: OnceLock<Vec<FamiliarData>> = OnceLock::new();

// ════════════════════════════════════════════════════════════════════════════════
// 1. LOGIN SEQUENCE
// ════════════════════════════════════════════════════════════════════════════════

/// Sequencia completa de login — enviada com XTEA apos autenticacao.
/// Contem: 0x17 + 0x1A + 0xEF + 0x0A + 0x0F + map + inventory + stats + skills + ...
pub fn send_game_world(
    msg: &mut OutputMessage,
    player_id: CreatureId,
    player: &Player,
    creature: &Creature,
    map: &Map,
) {
    // 0x17 — Player data (DEVE ser primeiro)
    send_add_player(msg, player_id);

    // 0x1A — Allow bug report
    send_allow_bug_report(msg);

    // 0xEF — Tibia time
    let clock = crate::game::world_clock::now();
    send_tibia_time(msg, (clock.minutes() / 60) as u8, (clock.minutes() % 60) as u8);

    // 0x0A — Pending state entered
    send_pending_state_entered(msg);

    // 0x0F — Enter world
    send_enter_world(msg);

    // 0x64 — Map description
    send_map_description(msg, &creature.position, map, creature);

    // 0x78/0x79 — Inventory
    send_inventory(msg, player);

    // 0xA0 — Stats
    send_player_stats(msg, player, creature);

    // 0xA1 — Skills
    send_player_skills(msg, player);

    // 0x9C — Bless
    send_bless_status(msg, player);

    // 0x9F — Basic data
    // Resolve magic_shield from vocation flag (C++ getVocation()->getMagicShield())
    // and is_gm from group_id >= GROUP_TYPE_GAMEMASTER (>= 2).
    let voc_magic_shield = crate::io::xml::get_vocation(player.vocation as u16)
        .map(|v| v.magic_shield)
        .unwrap_or(false);
    let is_gm = player.group_id >= 2;
    send_basic_data(msg, player, &[], voc_magic_shield, is_gm); // spell list populated by caller if needed

    // 0xCD — Items price (empty during login, populated lazily from NPC shops)
    send_items_price(msg, &[]);

    // 0x9E — Premium trigger
    send_premium_trigger(msg);

    // 0xCD — Items price (already sent above, skip duplicate)

    // 0xE9 — Prey prices
    // C++ sends player->getPreyRerollPrice() which is level-based: 2000 * pow(level/100+1, 2)
    // For level 100: 2000 * 4 = 8000. Default config: bonus_reroll=1, selection_list=5.
    let prey_reroll_price = {
        let level_stage = (player.level / 100) + 1;
        2000u32.saturating_mul(level_stage as u32 * level_stage as u32)
    };
    send_prey_prices(msg, prey_reroll_price, 1, 5);

    // 0xE8 — Prey slot data (3 slots)
    // C++ player->sendPreyData(): sends sendPreyData(slot) for each + sendResourcesBalance(money, bank, preyCards)
    for slot in &player.prey.slots {
        send_login_prey_slot(msg, slot, player.is_premium());
    }
    // C++ sendResourcesBalance is called inside player->sendPreyData() with:
    //   RESOURCE_BANK(0x00), RESOURCE_INVENTORY_MONEY(0x01), RESOURCE_PREY_CARDS(0x0A),
    //   RESOURCE_TASK_HUNTING(0x32), RESOURCE_FORGE_DUST(0x46), RESOURCE_FORGE_SLIVER(0x47),
    //   RESOURCE_FORGE_CORES(0x48)
    // These are sent by the existing send_resources_balance() call at the end of this function.

    // 0xBF — Forging data
    send_forging_data(msg, player.forge.dust_limit);

    // 0x82 — World light
    send_world_light(msg, clock.level(), crate::game::world_clock::LIGHT_COLOR);

    // 0x8D — Creature light. Usa PlayerViewContext para GM light-override.
    let login_ctx = super::view_context::PlayerViewContext::new(player_id, player.group_id)
        .with_outfit(creature.outfit.look_type);
    send_creature_light(msg, &login_ctx, player_id, &creature.shown_light());

    // 0xD2 — VIP groups
    send_vip_groups(msg, &[]);

    // 0xBE — Inventory IDs
    send_inventory_ids(msg, &[], &[]);

    // 0xC0 — Loot containers
    send_loot_containers(msg, false, &[]);

    // 0x9F — Basic data (already sent above, skip duplicate)

    // 0xC7 — Houses info
    send_houses_info(msg, 0, 0, &[]);

    // 0xC1 — Monk status and active stances. C++ sends the three before the
    // player appears; harmony and serene have no state in this server yet.
    send_harmony_protocol(msg, 0);
    send_serene_protocol(msg, false);
    send_stance_protocol(msg, &player.active_stance_spell_ids());

    // 0xA2 — Icons (condition icons from active conditions)
    let mut condition_icons: u64 = 0;
    for condition in &creature.conditions {
        if let Some(icon_bit) = condition.condition_type.icon_bit() {
            condition_icons |= icon_bit;
        }
    }
    send_icons(msg, condition_icons, 0);

    // 0xA7 — Fight modes (use player's saved modes)
    send_fight_modes(
        msg,
        player.fight_mode as u8,
        if player.chase_mode { 1 } else { 0 },
        if player.secure_mode { 1 } else { 0 },
    );

    // 0x83 — Login magic effect (teleport effect at player position)
    send_magic_effect(msg, &creature.position, 11); // CONST_ME_TELEPORT

    // 0xDE — Disable login music
    send_disable_login_music(msg);

    // 0xEE — Resource balances (bank balance from player)
    send_resources_balance(msg, player, None);
}

const CYCLOPEDIA_BLESSING_NAMES: [&str; 8] = [
    "Twist Of Fate",
    "The Wisdom Of Solitude",
    "The Spark Of The Phoenix",
    "The Fire Of The Suns",
    "The Spiritual Shielding",
    "The Embrace Of Tibia",
    "Hearth Of The Mountain",
    "Blood Of The Mountain",
];

const DEFAULT_CYCLOPEDIA_FAMILIAR_VOCATIONS: [u16; 2] = [4, 8];

fn project_xml_path(file_name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join("XML")
        .join(file_name)
}

fn ensure_outfits_loaded() {
    OUTFITS.get_or_init(|| load_outfits(&project_xml_path("outfits.xml")).unwrap_or_default());
}

fn ensure_mounts_loaded() {
    MOUNTS.get_or_init(|| load_mounts(&project_xml_path("mounts.xml")).unwrap_or_default());
}

fn parse_familiars(path: &Path) -> Vec<FamiliarData> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut familiars = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) if e.name().as_ref() == b"familiar" => {
                let mut vocation = 0u16;
                let mut look_type = 0u16;
                let mut name = String::new();
                let mut familiar_type = String::new();
                let mut enabled = false;

                for attr in e.attributes().flatten() {
                    let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                    let val = std::str::from_utf8(&attr.value).unwrap_or("");
                    match key {
                        "vocation" => vocation = val.parse().unwrap_or(0),
                        "lookType" | "looktype" => look_type = val.parse().unwrap_or(0),
                        "name" => name = val.to_string(),
                        "type" => familiar_type = val.to_string(),
                        "enabled" => enabled = matches!(val, "yes" | "true" | "1"),
                        _ => {}
                    }
                }

                if look_type > 0 {
                    familiars.push(FamiliarData {
                        vocation,
                        look_type,
                        name,
                        familiar_type,
                        enabled,
                    });
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => return Vec::new(),
            _ => {}
        }
        buf.clear();
    }

    familiars
}

fn ensure_familiars_loaded() {
    FAMILIARS.get_or_init(|| parse_familiars(&project_xml_path("familiars.xml")));
}

fn infer_outfit_sex(look_type: u16) -> u8 {
    ensure_outfits_loaded();
    OUTFITS
        .get()
        .and_then(|all| all.iter().find(|entry| entry.look_type == look_type))
        .map(|entry| entry.sex)
        .unwrap_or(1)
}

fn cyclopedia_source_type(source: &str) -> u8 {
    match source {
        "quest" => 1,
        "store" => 2,
        _ => 0,
    }
}

fn cyclopedia_default_familiars() -> Vec<&'static FamiliarData> {
    ensure_familiars_loaded();
    let mut selected = Vec::new();
    if let Some(entries) = FAMILIARS.get() {
        for familiar in entries.iter().filter(|entry| {
            entry.enabled && DEFAULT_CYCLOPEDIA_FAMILIAR_VOCATIONS.contains(&entry.vocation)
        }) {
            if selected
                .iter()
                .any(|existing: &&FamiliarData| existing.look_type == familiar.look_type)
            {
                continue;
            }
            selected.push(familiar);
        }
    }
    selected
}

fn player_has_infinite_capacity(player: &Player) -> bool {
    player.group_id >= 2
}

fn send_login_prey_slot(msg: &mut OutputMessage, slot: &PreySlot, is_premium: bool) {
    // C++ computes free reroll seconds as: max(0, (freeRerollTimeStamp - OTSYS_TIME()) / 1000)
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let free_reroll_secs = slot.free_reroll_time.saturating_sub(now) as u32;

    match slot.state {
        PreySlotState::Locked => {
            send_prey_data(
                msg,
                slot.index,
                PreySlotState::Locked as u8,
                None,
                &[],
                is_premium,
                free_reroll_secs,
                slot.option,
                &[],
            );
        }
        PreySlotState::Inactive => {
            send_prey_data(
                msg,
                slot.index,
                PreySlotState::Inactive as u8,
                None,
                &[],
                false,
                free_reroll_secs,
                slot.option,
                &[],
            );
        }
        PreySlotState::Active => {
            // Look up real monster name from the global registry.
            // MonsterType doesn't store outfit data directly — we use lookTypeEx = race_id
            // as the item appearance, which is what C++ sends when the monster's outfit.lookType == 0.
            let name = bestiary_monster_by_race_id(slot.monster_race)
                .map(|mtype| mtype.name.as_str())
                .unwrap_or("Unknown");
            let bonus = Some((
                name,
                0u16,  // look_type = 0 (item appearance mode)
                0u8, 0u8, 0u8, 0u8, 0u8,  // head/body/legs/feet/addons (unused when look_type=0)
                slot.monster_race,         // look_type_ex = race as item sprite
                slot.bonus_type as u8,
                slot.bonus_value,
                slot.bonus_grade,
                (slot.ticks_remaining / 20).min(u16::MAX as u32) as u16,
            ));
            send_prey_data(
                msg,
                slot.index,
                PreySlotState::Active as u8,
                bonus,
                &[],
                false,
                free_reroll_secs,
                slot.option,
                &[],
            );
        }
        PreySlotState::Selection | PreySlotState::SelectionChangeMonster => {
            // For Selection/SelectionChangeMonster, build monster list from slot.monster_list.
            // MonsterType doesn't store outfit — use lookTypeEx = 0 as fallback.
            let mut selection_entries: Vec<(&str, u16, u16, u8, u8, u8, u8, u8)> = Vec::new();
            for &race_id in &slot.monster_list {
                if let Some(mtype) = bestiary_monster_by_race_id(race_id) {
                    selection_entries.push((
                        &mtype.name,
                        0u16,   // look_type (0 = item appearance)
                        0u16,   // look_type_ex
                        0u8, 0u8, 0u8, 0u8, 0u8,  // head/body/legs/feet/addons
                    ));
                }
            }
            // For SelectionChangeMonster, also need bonus data
            let active_data = if slot.state == PreySlotState::SelectionChangeMonster {
                Some((
                    "", 0u16, 0u8, 0u8, 0u8, 0u8, 0u8, 0u16,
                    slot.bonus_type as u8,
                    slot.bonus_value,
                    slot.bonus_grade,
                    0u16, // bonusTimeLeft (erased in SelectionChangeMonster)
                ))
            } else {
                None
            };
            send_prey_data(
                msg,
                slot.index,
                slot.state as u8,
                active_data,
                &selection_entries,
                false,
                free_reroll_secs,
                slot.option,
                &[],
            );
        }
    }
}

pub fn bestiary_monster_by_race_id(race_id: u16) -> Option<&'static MonsterType> {
    MONSTER_TYPES
        .get()
        .and_then(|types| types.values().find(|monster| monster.race_id == race_id))
}

pub fn calculate_bestiary_loot_difficulty(chance: u32) -> u8 {
    let chance_percent = chance as f32 / 1000.0;
    if chance_percent < 0.2 {
        4
    } else if chance_percent < 1.0 {
        3
    } else if chance_percent < 5.0 {
        2
    } else if chance_percent < 25.0 {
        1
    } else {
        0
    }
}

fn bestiary_loot_should_show_name(current_level: u8, difficulty: u8) -> bool {
    match current_level {
        1 => false,
        2 => difficulty < 2,
        3 => difficulty < 3,
        _ => true,
    }
}

pub fn build_bestiary_loot_entries(
    loot: &[LootEntry],
    current_level: u8,
) -> Vec<BestiaryLootEntryData> {
    loot.iter()
        .map(|entry| {
            let difficulty = calculate_bestiary_loot_difficulty(entry.chance);
            let show_name = bestiary_loot_should_show_name(current_level, difficulty);
            let item_type = get_item_type(entry.item_id);
            BestiaryLootEntryData {
                item_id: if show_name { entry.item_id } else { 0 },
                difficulty,
                special_event: false,
                name: if show_name {
                    item_type.map(|item| item.name.clone())
                } else {
                    None
                },
                has_stack: show_name && item_type.map(|item| item.is_stackable()).unwrap_or(false),
            }
        })
        .collect()
}

/// 0x17 — Player enter world (SERVER_LOGIN_SUCCESS).
fn send_add_player(msg: &mut OutputMessage, player_id: CreatureId) {
    msg.write_u8(0x17);
    msg.write_u32(player_id);
    msg.write_u16(SERVER_BEAT);

    // Speed formula constants (addDouble: precision u8 + encoded u32)
    add_double(msg, 857.36, 3); // speedA
    add_double(msg, 261.29, 3); // speedB
    add_double(msg, -4795.01, 3); // speedC

    msg.write_u8(0x00); // can_change_pvp
    msg.write_u8(0x00); // expert_mode
    msg.write_string(""); // store images URL
    msg.write_u16(25); // store coin packets
    msg.write_u8(0x00); // exiva restrictions
}

/// 0x0A — Pending state entered (SERVER_LOGIN_OR_PENDING_STATE).
pub fn send_pending_state_entered(msg: &mut OutputMessage) {
    msg.write_u8(0x0A);
}

/// 0x0F — Enter world (SERVER_ENTER_GAME).
pub fn send_enter_world(msg: &mut OutputMessage) {
    msg.write_u8(0x0F);
}

/// 0x18 — Session end information (SERVER_SESSION_END).
pub fn send_session_end(msg: &mut OutputMessage, reason: u8) {
    msg.write_u8(0x18);
    msg.write_u8(reason);
}

/// 0x1A — Allow bug report (SERVER_BUG_REPORT).
pub fn send_allow_bug_report(msg: &mut OutputMessage) {
    msg.write_u8(0x1A);
    msg.write_u8(0x00); // disabled
}

/// 0x1C — NPC dialog options (SERVER_NPC_DIALOG_OPTIONS).
pub fn send_npc_dialog_options(
    msg: &mut OutputMessage,
    npc_id: u32,
    conversation_id: u8,
    options: &[(u8, &str)],
) {
    msg.write_u8(0x1C);
    msg.write_u8(0x00); // unknown
    msg.write_u8(conversation_id);
    // C++: se conversationId == 0, envia 0x00 e retorna sem npcId/options
    if conversation_id == 0 {
        msg.write_u8(0x00); // unknown
        return;
    }
    msg.write_u32(npc_id);
    msg.write_u8(options.len() as u8);
    for (id, text) in options {
        msg.write_u8(*id);
        msg.write_string(text);
    }
}

/// 0x28 — Death / Re-login window (SERVER_DEATH).
pub fn send_relogin_window(
    msg: &mut OutputMessage,
    unfair_fight_reduction: u8,
    use_death_redemption: bool,
) {
    msg.write_u8(0x28);
    msg.write_u8(0x00);
    msg.write_u8(unfair_fight_reduction);
    msg.write_u8(if use_death_redemption { 0x01 } else { 0x00 });
}

/// 0x15 — FYI box (SERVER_LOGIN_ADVICE).
pub fn send_fyi_box(msg: &mut OutputMessage, text: &str) {
    msg.write_u8(0x15);
    msg.write_string(text);
}

/// 0x63 — Client check (SERVER_SEND_CLIENT_CHECK).
pub fn send_client_check(msg: &mut OutputMessage) {
    msg.write_u8(0x63);
    msg.write_u32(1);
    msg.write_u8(1);
}

/// 0x98 — Game news (SERVER_SEND_GAME_NEWS).
pub fn send_game_news(msg: &mut OutputMessage) {
    msg.write_u8(0x98);
    msg.write_u32(1);
    msg.write_u8(1);
}

// ════════════════════════════════════════════════════════════════════════════════
// 2. MAP / TILE
// ════════════════════════════════════════════════════════════════════════════════

/// 0x64 — Map description (SERVER_MAP_DESCRIPTION).
pub fn send_map_description(
    msg: &mut OutputMessage,
    center: &Position,
    map: &Map,
    creature: &Creature,
) {
    msg.write_u8(0x64);
    msg.write_position(center);

    let (start_z, end_z, z_step): (i8, i8, i8) = if center.z > 7 {
        let start = (center.z as i8 - 2).max(0);
        let end = (center.z as i8 + 2).min(15);
        (start, end, 1)
    } else {
        (7, 0, -1)
    };

    let mut skip: i32 = -1;
    let mut z = start_z;
    loop {
        get_floor_description(msg, center, z as u8, &mut skip, map, creature);
        if z == end_z {
            break;
        }
        z += z_step;
    }

    if skip >= 0 {
        msg.write_u8(skip as u8);
        msg.write_u8(0xFF);
    }
}

/// 0x69 — Update tile (SERVER_UPDATE_TILE).
/// Re-serializes the entire tile (ground, top items, creatures, down items)
/// to force a client-side re-sync. Used after any operation that changes the
/// client-visible stack ordering (e.g. item transform crossing the top/down
/// boundary, like a closed door → opened door).
pub fn send_update_tile(msg: &mut OutputMessage, pos: &Position, tile: Option<&Tile>) {
    msg.write_u8(0x69);
    msg.write_position(pos);
    if let Some(tile) = tile {
        // Fetch the creatures currently on this tile from the GameWorld and
        // pass them to get_tile_description so the client rebuilds its stack
        // including them. Without this, a re-sync would delete the player
        // from the tile.
        let creatures_owned: Vec<Creature> = crate::lua::world_bridge::with_world(|w| {
            tile.creatures
                .iter()
                .filter_map(|cid| w.creatures.get(cid).cloned())
                .collect()
        })
        .unwrap_or_default();
        let creature_refs: Vec<&Creature> = creatures_owned.iter().collect();
        get_tile_description(msg, tile, &creature_refs);
        msg.write_u8(0x00);
        msg.write_u8(0xFF);
    } else {
        msg.write_u8(0x01);
        msg.write_u8(0xFF);
    }
}

/// Whether the client knows how to draw `type_id` on a tile. Since 15.30 it
/// refuses the whole map packet when a tile holds an unknown appearance, so
/// those items are left out (C++ `Item::items[id].id == 0`). Without a loaded
/// `appearances.dat` only id 0 is refused.
fn has_client_appearance(type_id: u16) -> bool {
    type_id != 0
        && crate::io::appearances::APPEARANCE_FLAGS
            .get()
            .is_none_or(|flags| flags.is_empty() || flags.contains_key(&type_id))
}

/// 0x6A — Tile add thing (SERVER_TILE_ADD_THING).
pub fn send_add_tile_item(msg: &mut OutputMessage, pos: &Position, stack_pos: u8, item_id: u16) {
    if !has_client_appearance(item_id) {
        return;
    }
    msg.write_u8(0x6A);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_item(msg, item_id);
}

/// 0x6A — Tile add thing with real item data.
pub fn send_add_tile_item_real(
    msg: &mut OutputMessage,
    pos: &Position,
    stack_pos: u8,
    item: &crate::items::item::Item,
) {
    if !has_client_appearance(item.type_id) {
        return;
    }
    msg.write_u8(0x6A);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_item_with_item(msg, item);
}

/// 0x6B — Update tile thing with real item data.
pub fn send_update_tile_item_real(
    msg: &mut OutputMessage,
    pos: &Position,
    stack_pos: u8,
    item: &crate::items::item::Item,
) {
    if !has_client_appearance(item.type_id) {
        return;
    }
    msg.write_u8(0x6B);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_item_with_item(msg, item);
}

/// 0x6A — Tile add creature.
pub fn send_add_tile_creature(
    msg: &mut OutputMessage,
    pos: &Position,
    stack_pos: u8,
    creature: &Creature,
    known: bool,
    remove_known_id: CreatureId,
) {
    msg.write_u8(0x6A);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_creature(msg, creature, known, remove_known_id);
}

/// 0x6B — Update tile thing (SERVER_TILE_UPDATE_THING).
pub fn send_update_tile_item(msg: &mut OutputMessage, pos: &Position, stack_pos: u8, item_id: u16) {
    if !has_client_appearance(item_id) {
        return;
    }
    msg.write_u8(0x6B);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_item(msg, item_id);
}

/// 0x6B — Update tile creature.
pub fn send_update_tile_creature(
    msg: &mut OutputMessage,
    pos: &Position,
    stack_pos: u8,
    creature: &Creature,
) {
    msg.write_u8(0x6B);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_creature(msg, creature, true, 0);
}

/// 0x6C — Remove tile thing (SERVER_TILE_REMOVE_THING).
/// C++ RemoveTileThing: guarda stackpos >= 10 (early return).
pub fn send_remove_tile_thing(msg: &mut OutputMessage, pos: &Position, stack_pos: u8) {
    if stack_pos >= 10 {
        return; // C++ guard: stackpos >= 10 is invalid
    }
    msg.write_u8(0x6C);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
}

/// 0x6D — Move creature (SERVER_MOVE_CREATURE).
/// C++ sendMoveCreature: quando `oldStackPos >= 10` faz full map resync em vez de
/// 0x6D. O chamador e responsavel por detectar esse caso; este helper apenas
/// grava os bytes. Se `stack_pos >= 10` for enviado, o client crasha.
pub fn send_creature_move(
    msg: &mut OutputMessage,
    old_pos: &Position,
    old_stack_pos: u8,
    new_pos: &Position,
) {
    debug_assert!(
        old_stack_pos < 10,
        "send_creature_move called with stack_pos {} >= 10; caller must send full map resync",
        old_stack_pos
    );
    msg.write_u8(0x6D);
    msg.write_position(old_pos);
    msg.write_u8(old_stack_pos);
    msg.write_position(new_pos);
}

/// 0x65 — Map: nova linha norte (SERVER_MAP_MOVE_NORTH).
pub fn send_map_north(msg: &mut OutputMessage, center: &Position, map: &Map, creature: &Creature) {
    msg.write_u8(0x65);
    get_map_slice(msg, center, map, creature, SliceDirection::North);
}

/// 0x66 — Map: nova coluna leste (SERVER_MAP_MOVE_EAST).
pub fn send_map_east(msg: &mut OutputMessage, center: &Position, map: &Map, creature: &Creature) {
    msg.write_u8(0x66);
    get_map_slice(msg, center, map, creature, SliceDirection::East);
}

/// 0x67 — Map: nova linha sul (SERVER_MAP_MOVE_SOUTH).
pub fn send_map_south(msg: &mut OutputMessage, center: &Position, map: &Map, creature: &Creature) {
    msg.write_u8(0x67);
    get_map_slice(msg, center, map, creature, SliceDirection::South);
}

/// 0x68 — Map: nova coluna oeste (SERVER_MAP_MOVE_WEST).
pub fn send_map_west(msg: &mut OutputMessage, center: &Position, map: &Map, creature: &Creature) {
    msg.write_u8(0x68);
    get_map_slice(msg, center, map, creature, SliceDirection::West);
}

/// 0xBE — Floor change up (C++ MoveUpCreature).
/// Envia floor change up + novos floors + west/north re-sync strips.
/// C++ always sends west (0x68) + north (0x65) strips AFTER the floor data.
pub fn send_move_up_creature(
    msg: &mut OutputMessage,
    old_pos: &Position,
    new_pos: &Position,
    map: &Map,
    creature: &Creature,
) {
    use crate::utils::constants::{
        MAP_INIT_SURFACE_LAYER, MAP_MAX_CLIENT_VIEW_PORT_X, MAP_MAX_CLIENT_VIEW_PORT_Y,
    };

    msg.write_u8(0xBE);

    if new_pos.z == MAP_INIT_SURFACE_LAYER as u8 {
        // Going to surface — send floors 5,4,3,2,1,0 with offsets 3,4,5,6,7,8
        let mut skip: i32 = -1;
        let floors_and_offsets: [(u8, i32); 6] = [(5, 3), (4, 4), (3, 5), (2, 6), (1, 7), (0, 8)];
        for (floor, offset) in floors_and_offsets {
            get_floor_description_with_offset(
                msg,
                old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
                old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
                floor,
                (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
                (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
                offset,
                &mut skip,
                map,
                creature,
            );
        }
        if skip >= 0 {
            msg.write_u8(skip as u8);
            msg.write_u8(0xFF);
        }
    } else if new_pos.z > MAP_INIT_SURFACE_LAYER as u8 {
        // Underground, going one floor up — offset 3
        let mut skip: i32 = -1;
        get_floor_description_with_offset(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            (old_pos.z as i32 - 3).max(0) as u8,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            3,
            &mut skip,
            map,
            creature,
        );
        if skip >= 0 {
            msg.write_u8(skip as u8);
            msg.write_u8(0xFF);
        }
    }

    // C++ ALWAYS sends west + north re-sync strips after floor data
    // West strip: 0x68 + GetMapDescription(oldPos.x - 8, oldPos.y - 5, newPos.z, 1, 14)
    msg.write_u8(0x68);
    get_map_description_abs(
        msg,
        old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
        old_pos.y as i32 - (MAP_MAX_CLIENT_VIEW_PORT_Y - 1),
        new_pos.z,
        1,
        (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
        map,
        creature,
    );
    // North strip: 0x65 + GetMapDescription(oldPos.x - 8, oldPos.y - 6, newPos.z, 18, 1)
    msg.write_u8(0x65);
    get_map_description_abs(
        msg,
        old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
        old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
        new_pos.z,
        (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
        1,
        map,
        creature,
    );
}

/// 0xBF — Floor change down (C++ MoveDownCreature).
/// Envia floor change down + novos floors + east/south re-sync strips.
/// C++ always sends east (0x66) + south (0x67) strips AFTER the floor data.
pub fn send_move_down_creature(
    msg: &mut OutputMessage,
    old_pos: &Position,
    new_pos: &Position,
    map: &Map,
    creature: &Creature,
) {
    use crate::utils::constants::{
        MAP_INIT_SURFACE_LAYER, MAP_LAYER_VIEW_LIMIT, MAP_MAX_CLIENT_VIEW_PORT_X,
        MAP_MAX_CLIENT_VIEW_PORT_Y, MAP_MAX_LAYERS,
    };

    msg.write_u8(0xBF);

    if new_pos.z == (MAP_INIT_SURFACE_LAYER + 1) as u8 {
        // Going from surface to underground — send 3 floors with offsets -1, -2, -3
        let mut skip: i32 = -1;
        get_floor_description_with_offset(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            new_pos.z,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            -1,
            &mut skip,
            map,
            creature,
        );
        get_floor_description_with_offset(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            new_pos.z + 1,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            -2,
            &mut skip,
            map,
            creature,
        );
        get_floor_description_with_offset(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            new_pos.z + 2,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            -3,
            &mut skip,
            map,
            creature,
        );
        if skip >= 0 {
            msg.write_u8(skip as u8);
            msg.write_u8(0xFF);
        }
    } else if new_pos.z > old_pos.z
        && new_pos.z > (MAP_INIT_SURFACE_LAYER + 1) as u8
        && (new_pos.z as i8) < MAP_MAX_LAYERS - MAP_LAYER_VIEW_LIMIT
    {
        // Going further underground — send 1 floor with offset -3
        let mut skip: i32 = -1;
        get_floor_description_with_offset(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            old_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            (new_pos.z as i8 + MAP_LAYER_VIEW_LIMIT) as u8,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            -3,
            &mut skip,
            map,
            creature,
        );
        if skip >= 0 {
            msg.write_u8(skip as u8);
            msg.write_u8(0xFF);
        }
    }

    // C++ ALWAYS sends east + south re-sync strips after floor data
    // East strip: 0x66 + GetMapDescription(oldPos.x + 9, oldPos.y - 7, newPos.z, 1, 14)
    msg.write_u8(0x66);
    get_map_description_abs(
        msg,
        old_pos.x as i32 + MAP_MAX_CLIENT_VIEW_PORT_X + 1,
        old_pos.y as i32 - (MAP_MAX_CLIENT_VIEW_PORT_Y + 1),
        new_pos.z,
        1,
        (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
        map,
        creature,
    );
    // South strip: 0x67 + GetMapDescription(oldPos.x - 8, oldPos.y + 7, newPos.z, 18, 1)
    msg.write_u8(0x67);
    get_map_description_abs(
        msg,
        old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
        old_pos.y as i32 + MAP_MAX_CLIENT_VIEW_PORT_Y + 1,
        new_pos.z,
        (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
        1,
        map,
        creature,
    );
}

/// Directional map slices sent AFTER MoveUp/MoveDown based on position change.
/// Matches C++ protocolgame.cpp lines 7501-7515 in sendMoveCreature.
pub fn write_floor_change_directional_slices(
    msg: &mut OutputMessage,
    old_pos: &Position,
    new_pos: &Position,
    map: &Map,
    creature: &Creature,
) {
    use crate::utils::constants::{MAP_MAX_CLIENT_VIEW_PORT_X, MAP_MAX_CLIENT_VIEW_PORT_Y};

    // North/South based on y change
    if old_pos.y > new_pos.y {
        // moved north
        msg.write_u8(0x65);
        get_map_description_abs(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            new_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            new_pos.z,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            1,
            map,
            creature,
        );
    } else if old_pos.y < new_pos.y {
        // moved south
        msg.write_u8(0x67);
        get_map_description_abs(
            msg,
            old_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            new_pos.y as i32 + MAP_MAX_CLIENT_VIEW_PORT_Y + 1,
            new_pos.z,
            (MAP_MAX_CLIENT_VIEW_PORT_X + 1) * 2,
            1,
            map,
            creature,
        );
    }

    // East/West based on x change
    if old_pos.x < new_pos.x {
        // moved east
        msg.write_u8(0x66);
        get_map_description_abs(
            msg,
            new_pos.x as i32 + MAP_MAX_CLIENT_VIEW_PORT_X + 1,
            new_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            new_pos.z,
            1,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            map,
            creature,
        );
    } else if old_pos.x > new_pos.x {
        // moved west
        msg.write_u8(0x68);
        get_map_description_abs(
            msg,
            new_pos.x as i32 - MAP_MAX_CLIENT_VIEW_PORT_X,
            new_pos.y as i32 - MAP_MAX_CLIENT_VIEW_PORT_Y,
            new_pos.z,
            1,
            (MAP_MAX_CLIENT_VIEW_PORT_Y + 1) * 2,
            map,
            creature,
        );
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 3. CREATURE
// ════════════════════════════════════════════════════════════════════════════════

/// Computa icons "augmented" (intrinsic + per-viewer task icons).
///
/// Corresponde ao C++ `addCreatureIcon` (protocolgame.cpp:3578-3597) que
/// inspeciona BountyTaskData e WeeklyTaskData do viewer e adiciona icones
/// per-monster baseando-se em `monster->getRaceId()`.
///
/// `race_id == 0` indica nao-monstro: nenhum augment e adicionado.
///
/// Retorna `Vec` somente quando ha augment a aplicar; caso contrario o caller
/// deve usar `creature.icons` diretamente (fast path, sem alocacao).
pub fn compute_viewer_task_icons(viewer: &Player, race_id: u16) -> Vec<(u8, u8, u16)> {
    if race_id == 0 {
        return Vec::new();
    }
    let mut augment: Vec<(u8, u8, u16)> = Vec::new();

    // C++ Modifications enum: WeeklyTask=8, BountyTask=9; category Modifications=1.
    const CATEGORY_MODIFICATIONS: u8 = 1;
    const SERIALIZE_WEEKLY_TASK: u8 = 8;
    const SERIALIZE_BOUNTY_TASK: u8 = 9;

    // Bounty task icon: state Active && activeTask.raceId == raceId.
    if viewer.bounty_tasks.is_active() && viewer.bounty_tasks.current_race == race_id {
        augment.push((SERIALIZE_BOUNTY_TASK, CATEGORY_MODIFICATIONS, 0));
    }

    // Weekly task icon: any kill task with matching raceId still in progress.
    for task in &viewer.weekly_tasks.kill_tasks {
        if task.monster_race == race_id && task.kills_done < task.kills_needed {
            augment.push((SERIALIZE_WEEKLY_TASK, CATEGORY_MODIFICATIONS, 0));
            break;
        }
    }

    augment
}

/// Escreve a secao de icones do `add_creature` no stream.
///
/// C++ `addCreatureIcon` (protocolgame.cpp:3599-3607): cap em 3 icones
/// (comentario literal C++: "client only supports 3 icons, otherwise it
/// will crash"). Cada entry e (serialize_id u8, category u8, count u16).
fn write_creature_icons_block(msg: &mut OutputMessage, icons: &[(u8, u8, u16)]) {
    let icon_count = icons.len().min(3);
    msg.write_u8(icon_count as u8);
    for &(serialize_id, category, count) in icons.iter().take(3) {
        write_creature_icon(msg, serialize_id, category, count);
    }
}

/// One icon entry. The trailing byte exists since 15.30 (C++ always sends 0).
fn write_creature_icon(msg: &mut OutputMessage, serialize_id: u8, category: u8, count: u16) {
    msg.write_u8(serialize_id);
    msg.write_u8(category);
    msg.write_u16(count);
    msg.write_u8(0);
}

/// Adiciona creature ao stream do protocolo.
/// Corresponde ao C++ AddCreature().
pub fn add_creature(
    msg: &mut OutputMessage,
    creature: &Creature,
    known: bool,
    remove_known_id: CreatureId,
) {
    add_creature_inner_with_extra(msg, creature, known, remove_known_id, &[]);
}

/// Variante per-viewer de `add_creature`: aplica augment de bounty/weekly
/// task icons conforme `compute_viewer_task_icons`. C++ `addCreatureIcon`
/// e invocado tanto de `AddCreature` quanto de `sendCreatureIcon` —
/// portanto inline icons em `addCreature` *tambem* recebem augment.
///
/// `race_id` deve ser o race_id do monstro (`monster.get_race_id()`), ou
/// 0 para nao-monstros (skips augment, comportamento identico ao C++ que
/// faz `creature->getMonster()` antes de inspecionar tasks).
///
/// Quando `compute_viewer_task_icons` retorna vazio (caso comum: viewer
/// sem bounty ativo, monstro sem weekly match), o output e byte-identico
/// ao `add_creature` original — preserva goldens cross-val.
pub fn add_creature_with_viewer(
    msg: &mut OutputMessage,
    creature: &Creature,
    known: bool,
    remove_known_id: CreatureId,
    viewer: &Player,
    race_id: u16,
) {
    let augment = compute_viewer_task_icons(viewer, race_id);
    add_creature_inner_with_extra(msg, creature, known, remove_known_id, &augment);
}

/// Variante de `add_creature` que aceita um vetor de icons ja-computado
/// (typicamente por `compute_viewer_task_icons` numa thread separada).
///
/// Usado pelo broadcast world-side: o tick thread ja tem acesso a
/// `world.players` e `world.monsters`, calcula o augment per-viewer, e
/// embute no `WorldToPlayerMessage::CreatureAppear { viewer_augment_icons }`.
/// O game_loop entao chama esta funcao para evitar segunda lookup do
/// player no game_loop task (que nao tem acesso ao GameWorld).
///
/// `extra_icons` vazio = byte-identico ao `add_creature` original.
pub fn add_creature_with_icons(
    msg: &mut OutputMessage,
    creature: &Creature,
    known: bool,
    remove_known_id: CreatureId,
    extra_icons: &[(u8, u8, u16)],
) {
    add_creature_inner_with_extra(msg, creature, known, remove_known_id, extra_icons);
}

fn add_creature_inner_with_extra(
    msg: &mut OutputMessage,
    creature: &Creature,
    known: bool,
    remove_known_id: CreatureId,
    extra_icons: &[(u8, u8, u16)],
) {
    let is_hidden = creature.hidden;
    // C++: first creature type byte uses ORIGINAL type (Monster stays Monster)
    // Summon conversion only happens in the SECOND creature type byte
    let raw_creature_type = creature.creature_type;

    if known {
        msg.write_u16(0x62); // known creature
        msg.write_u32(creature.id);
    } else {
        msg.write_u16(0x61); // unknown creature
        msg.write_u32(remove_known_id);
        msg.write_u32(creature.id);
        // C++: healthHidden → CREATURETYPE_HIDDEN; first byte uses RAW type
        // MAS para o byte 1, o tipo usado é o já-convertido (SummonPlayer se master),
        // pois o master_id que vem DEPOIS depende do tipo declarado aqui.
        let first_type = if is_hidden {
            CreatureType::Hidden
        } else if raw_creature_type == CreatureType::Monster && creature.master.is_some() {
            CreatureType::SummonPlayer
        } else {
            raw_creature_type
        };
        msg.write_u8(first_type as u8);
        // C++ AddCreature (linhas 8354-8360): no bloco unknown, escreve master_id
        // logo apos o byte de tipo se creatureType == CREATURETYPE_SUMMON_PLAYER.
        // Sem isso, o client shifta todos os bytes subsequentes e para de parsear.
        if first_type == CreatureType::SummonPlayer {
            msg.write_u32(creature.master.unwrap_or(0));
        }
        // C++: healthHidden → empty name
        if is_hidden {
            msg.write_string("");
        } else {
            msg.write_string(&creature.name);
        }
    }

    // C++: healthHidden → 0 health percent
    if is_hidden {
        msg.write_u8(0x00);
    } else {
        msg.write_u8(creature.health_percent());
    }

    msg.write_u8(creature.direction as u8);

    // C++: ghost/invisible → empty outfit
    let is_invisible =
        creature.has_active_condition(crate::game::condition_system::ConditionType::Invisible);
    if is_invisible {
        add_outfit(msg, &Outfit::default());
    } else {
        add_outfit(msg, &creature.outfit);
    }

    let light = creature.shown_light();
    msg.write_u8(light.level);
    msg.write_u8(light.color);
    msg.write_u16(creature.speed);
    // C++ addCreatureIcon (protocolgame.cpp:3578-3607): serialize creature
    // icons (fiendish/influenced/boss) + per-viewer task icons (bounty/weekly)
    // pre-computados pelo caller (world side broadcast loop ou
    // compute_viewer_task_icons). Cap final em 3 porque "client only supports
    // 3 icons, otherwise it will crash" (comentario literal C++).
    if extra_icons.is_empty() {
        // Fast path: nenhuma augment → escreve direto sem alocar.
        write_creature_icons_block(msg, &creature.icons);
    } else {
        let mut merged: Vec<(u8, u8, u16)> =
            Vec::with_capacity(creature.icons.len() + extra_icons.len());
        merged.extend_from_slice(&creature.icons);
        merged.extend_from_slice(extra_icons);
        write_creature_icons_block(msg, &merged);
    }
    msg.write_u8(0); // 15.30: count of a second icon list, only in AddCreature
    msg.write_u8(creature.skull as u8); // Static skull (viewer-relative only differs in guild war edge cases)
    msg.write_u8(creature.party_shield); // C++: player->getPartyShield()

    if !known {
        msg.write_u8(creature.guild_emblem); // C++: player->getGuildEmblem()
    }

    // Second creature type byte — C++ converts Monster+master → SummonPlayer here only
    let second_type = if raw_creature_type == CreatureType::Monster && creature.master.is_some() {
        CreatureType::SummonPlayer
    } else {
        raw_creature_type
    };
    if is_hidden {
        msg.write_u8(CreatureType::Hidden as u8);
    } else {
        msg.write_u8(second_type as u8);
    }
    if second_type == CreatureType::SummonPlayer {
        msg.write_u32(creature.master.unwrap_or(0));
    }
    if second_type == CreatureType::Player {
        msg.write_u8(creature.vocation_client_id);
    }

    msg.write_u8(creature.speech_bubble);
    msg.write_u8(0xFF); // MARK_UNMARKED
    msg.write_u8(0x00); // inspection type
                        // C++ walkthrough: canWalkthroughEx ? 0x00 : 0x01
    msg.write_u8(if creature.creature_type == CreatureType::Player {
        0x00
    } else {
        0x01
    });
}

/// 0x6B — Creature turn (SERVER_TILE_UPDATE_THING para turn).
pub fn send_creature_turn(msg: &mut OutputMessage, creature: &Creature, stack_pos: u8) {
    msg.write_u8(0x6B);
    msg.write_position(&creature.position);
    msg.write_u8(stack_pos);
    msg.write_u16(0x63); // known creature marker
    msg.write_u32(creature.id);
    msg.write_u8(creature.direction as u8);
    // C++ walkthrough: canWalkthroughEx ? 0x00 : 0x01
    msg.write_u8(if creature.creature_type == CreatureType::Player {
        0x00
    } else {
        0x01
    });
}

/// 0x8B — Creature update info (SERVER_CREATURE_UPDATE_INFO).
pub fn send_creature_update_info(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    update_type: u8,
    data: &[u8],
) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(update_type);
    for byte in data {
        msg.write_u8(*byte);
    }
}

/// 0x8C — Creature health (SERVER_CREATURE_DATA).
pub fn send_creature_health(msg: &mut OutputMessage, creature_id: CreatureId, health_percent: u8) {
    msg.write_u8(0x8C);
    msg.write_u32(creature_id);
    msg.write_u8(health_percent);
}

/// 0x8D — Creature light (SERVER_CREATURE_LIGHT).
///
/// Branch C++ (protocolgame.cpp:8939):
/// `player->isAccessPlayer() ? 0xFF : lightInfo.level` — GMs/gods recebem luz
/// plena no proprio `creature_id`. `color` tambem mapeado para 0xFF no override.
pub fn send_creature_light(
    msg: &mut OutputMessage,
    ctx: &super::view_context::PlayerViewContext,
    creature_id: CreatureId,
    light: &LightInfo,
) {
    msg.write_u8(0x8D);
    msg.write_u32(creature_id);
    if ctx.is_access_player() && creature_id == ctx.viewer_id {
        // Access player ve sempre com luz plena — replica C++ linha 8939.
        msg.write_u8(0xFF);
        msg.write_u8(0xFF);
    } else {
        msg.write_u8(light.level);
        msg.write_u8(light.color);
    }
}

/// 0x8E — Creature outfit (SERVER_CREATURE_OUTFIT).
///
/// Branch C++ (protocolgame.cpp:3542): quando o viewer esta vestindo support
/// outfit (GM/tutor outfits 75/266/302), qualquer mount visualizado em
/// terceiros e zerado — replica `newOutfit.lookMount = 0`. O efeito colateral
/// C++ `player->setCurrentMount(0)` fica a cargo do handler no GameWorld (nao
/// mutamos Player aqui).
pub fn send_creature_outfit(
    msg: &mut OutputMessage,
    ctx: &super::view_context::PlayerViewContext,
    creature_id: CreatureId,
    outfit: &Outfit,
) {
    msg.write_u8(0x8E);
    msg.write_u32(creature_id);
    if ctx.viewer_wearing_support_outfit() {
        let mut stripped = *outfit;
        stripped.look_mount = 0;
        stripped.look_mount_head = 0;
        stripped.look_mount_body = 0;
        stripped.look_mount_legs = 0;
        stripped.look_mount_feet = 0;
        add_outfit(msg, &stripped);
    } else {
        add_outfit(msg, outfit);
    }
}

/// 0x8F — Creature speed (SERVER_CREATURE_SPEED).
pub fn send_creature_speed(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    base_speed: u16,
    speed: u16,
) {
    msg.write_u8(0x8F);
    msg.write_u32(creature_id);
    msg.write_u16(base_speed);
    msg.write_u16(speed);
}

/// 0x90 — Creature skull (SERVER_CREATURE_SKULL).
///
/// Branch C++ (protocolgame.cpp:3688): packet so e enviado se
/// `g_game().getWorldType() != WORLD_TYPE_PVP`. Em Open-PvP worlds
/// (`WORLD_TYPE_PVP`, valor 0), o client mantem o skull local por killing
/// frags e o servidor nao deve sobrescrever. No-PvP (1) e PvP-enforced (2)
/// permitem updates.
pub fn send_creature_skull(
    msg: &mut OutputMessage,
    ctx: &super::view_context::PlayerViewContext,
    creature_id: CreatureId,
    skull: u8,
) {
    if ctx.world_type == super::view_context::WorldType::Pvp {
        // Mesmo comportamento do C++: skip silencioso em Open-PvP worlds.
        return;
    }
    msg.write_u8(0x90);
    msg.write_u32(creature_id);
    msg.write_u8(skull);
}

/// 0x91 — Creature shield/party (SERVER_CREATURE_SHIELD).
pub fn send_creature_shield(msg: &mut OutputMessage, creature_id: CreatureId, party_shield: u8) {
    msg.write_u8(0x91);
    msg.write_u32(creature_id);
    msg.write_u8(party_shield);
}

/// 0x92 — Creature walkthrough (SERVER_CREATURE_WALKTHROUGH).
pub fn send_creature_walkthrough(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    walkthrough: bool,
) {
    msg.write_u8(0x92);
    msg.write_u32(creature_id);
    // C++ inverts: walkthrough=true sends 0x00 (can walk through), false sends 0x01 (blocked)
    msg.write_u8(if walkthrough { 0x00 } else { 0x01 });
}

/// 0x93 — Creature square (SERVER_CREATURE_SQUARE).
pub fn send_creature_square(msg: &mut OutputMessage, creature_id: CreatureId, color: u8) {
    msg.write_u8(0x93);
    msg.write_u32(creature_id);
    msg.write_u8(0x01);
    msg.write_u8(color);
}

/// 0x93 — Mark over a creature. With a weapon type it is the melee swing the
/// client draws in the direction of the attacker; without one, the old square.
pub fn send_creature_mark(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    mark: u8,
    weapon_type: Option<u8>,
) {
    match weapon_type.filter(|&weapon| weapon != u8::MAX) {
        None => send_creature_square(msg, creature_id, mark),
        Some(weapon) => {
            msg.write_u8(0x93);
            msg.write_u32(creature_id);
            msg.write_u8(mark);
            msg.write_u8(weapon);
        }
    }
}

/// 0x95 — Creature type (SERVER_CREATURE_TYPE).
pub fn send_creature_type(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    creature_type: u8,
    master_id: Option<u32>,
) {
    msg.write_u8(0x95);
    msg.write_u32(creature_id);
    // C++: SUMMON_OTHERS → SUMMON_PLAYER no protocolo
    let ct = if creature_type == CreatureType::SummonOthers as u8 {
        CreatureType::SummonPlayer as u8
    } else {
        creature_type
    };
    msg.write_u8(ct);
    // Novo protocolo: se SUMMON_PLAYER, envia master ID
    if ct == CreatureType::SummonPlayer as u8 {
        msg.write_u32(master_id.unwrap_or(0));
    }
}

/// 0x8B type 14 — Creature icon (SERVER_CREATURE_UPDATE_INFO).
/// C++ addCreatureIcon: per-icon writes icon.serialize()(u8) + category(u8) + count(u16).
pub fn send_creature_icon(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    icons: &[(u8, u8, u16)], // (serialize_id, category, count)
) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(14); // type: creature icon
    write_creature_icons_block(msg, icons);
}

/// 0x8B type 14 — Creature icon vazio (sem icones).
pub fn send_creature_icon_empty(msg: &mut OutputMessage, creature_id: CreatureId) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(14); // type: creature icon
    msg.write_u8(0); // zero icons
}

// ── CreatureIcon constants (C++ creatures_definitions.hpp) ──
// Modifications enum values — used as serialize_id (u8) on the wire.
/// `CreatureIconModifications_t::WeeklyTask` (= 8).
pub const CREATURE_ICON_WEEKLY_TASK: u8 = 8;
/// `CreatureIconModifications_t::BountyTask` (= 9).
pub const CREATURE_ICON_BOUNTY_TASK: u8 = 9;
/// `CreatureIconCategory_t::Modifications` (= 1).
pub const CREATURE_ICON_CATEGORY_MODIFICATIONS: u8 = 1;

/// 0x8B type 14 — Creature icon with per-viewer task augment.
///
/// Mirrors C++ `ProtocolGame::addCreatureIcon` (protocolgame.cpp ~3578-3597):
/// the viewer's own bounty/weekly task targets contribute extra icons that are
/// appended after the creature's intrinsic icons (fiendish/influenced/boss/etc).
/// The total is capped at 3 — additional icons would crash the client.
///
/// `intrinsic_icons` should be `creature.icons` from the monster being rendered.
/// `monster_race_id` is the bestiary race ID (0 for non-bestiary creatures —
/// players, summons, NPCs — which never receive task icons). `viewer` is the
/// player receiving this packet (icon visibility is inherently per-viewer).
pub fn send_creature_icon_with_augment(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    intrinsic_icons: &[(u8, u8, u16)],
    viewer: &Player,
    monster_race_id: u16,
) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(14); // type: creature icon

    let extra = compute_viewer_task_icons(viewer, monster_race_id);
    let total = (intrinsic_icons.len() + extra.len()).min(3);
    msg.write_u8(total as u8);

    let mut written = 0usize;
    for &(serialize_id, category, count) in intrinsic_icons.iter() {
        if written >= total {
            return;
        }
        write_creature_icon(msg, serialize_id, category, count);
        written += 1;
    }
    for &(serialize_id, category, count) in extra.iter() {
        if written >= total {
            return;
        }
        write_creature_icon(msg, serialize_id, category, count);
        written += 1;
    }
}

/// 0x6A — Creature emblem update (remove + re-add creature para atualizar emblem).
/// C++ sendCreatureEmblem: remove do tile e re-adiciona com novos dados.
pub fn send_creature_emblem(
    msg: &mut OutputMessage,
    creature: &Creature,
    pos: &Position,
    stack_pos: u8,
) {
    // Remove thing
    send_remove_tile_thing(msg, pos, stack_pos);
    // Re-add creature
    msg.write_u8(0x6A);
    msg.write_position(pos);
    msg.write_u8(stack_pos);
    add_creature(msg, creature, false, creature.id);
}

/// 0x8F — Creature change speed (SERVER_CREATURE_SPEED).
/// C++ sendChangeSpeed: identico a sendCreatureSpeed mas aceita creature ref.
pub fn send_change_speed(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    base_speed: u16,
    speed: u16,
) {
    send_creature_speed(msg, creature_id, base_speed, speed);
}

/// 0x6B — Full creature update (re-serializa creature no tile).
/// C++ sendUpdateCreature: remove e re-adiciona creature no mesmo stack_pos.
pub fn send_update_creature(msg: &mut OutputMessage, creature: &Creature, stack_pos: u8) {
    msg.write_u8(0x6B);
    msg.write_position(&creature.position);
    msg.write_u8(stack_pos);
    add_creature(msg, creature, false, 0);
}

// ════════════════════════════════════════════════════════════════════════════════
// 4. CONTAINER / INVENTORY
// ════════════════════════════════════════════════════════════════════════════════

/// 0x78/0x79 — Inventory slots (SERVER_SET_INVENTORY / SERVER_DELETE_INVENTORY).
pub fn send_inventory(msg: &mut OutputMessage, player: &Player) {
    for slot in 1..=11u8 {
        if let Some(item) = player
            .inventory
            .get(slot as usize)
            .and_then(|opt| opt.as_ref())
        {
            msg.write_u8(0x78);
            msg.write_u8(slot);
            add_item_with_item(msg, item);
        } else {
            msg.write_u8(0x79);
            msg.write_u8(slot);
        }
    }
}

/// 0x78 — Set inventory item.
pub fn send_inventory_item(msg: &mut OutputMessage, slot: u8, item: &crate::items::item::Item) {
    msg.write_u8(0x78);
    msg.write_u8(slot);
    add_item_with_item(msg, item);
}

/// 0x79 — Delete inventory item.
pub fn send_delete_inventory(msg: &mut OutputMessage, slot: u8) {
    msg.write_u8(0x79);
    msg.write_u8(slot);
}

/// 0x6E — Open container (SERVER_OPEN_CONTAINER).
pub fn send_container(
    msg: &mut OutputMessage,
    cid: u8,
    item_id: u16,
    name: &str,
    capacity: u8,
    has_parent: bool,
    can_depot_search: bool,
    unlocked: bool,
    has_pagination: bool,
    container_size: u16,
    first_index: u16,
    items: &[u16],
) {
    msg.write_u8(0x6E);
    msg.write_u8(cid);
    add_item(msg, item_id);
    msg.write_string(name);
    msg.write_u8(capacity);
    msg.write_u8(if has_parent { 0x01 } else { 0x00 });
    msg.write_u8(if can_depot_search { 0x01 } else { 0x00 }); // novo protocolo
    msg.write_u8(if unlocked { 0x01 } else { 0x00 });
    msg.write_u8(if has_pagination { 0x01 } else { 0x00 });
    msg.write_u16(container_size);
    msg.write_u16(first_index);
    msg.write_u8(items.len().min(255) as u8);
    for &item in items.iter().take(255) {
        add_item(msg, item);
    }
    // C++ 13.21+: store inbox categories (or 0x00 0x00 for non-store containers)
    msg.write_u8(0x00); // category count
    msg.write_u8(0x00); // selected category
                        // C++ container options:
    msg.write_u8(0x01); // isMovable (pickupable) — default true for most containers
    msg.write_u8(0x01); // getHoldingPlayer — default true (player is holding it)
}

/// 0x6F — Close container (SERVER_CLOSE_CONTAINER).
pub fn send_close_container(msg: &mut OutputMessage, cid: u8) {
    msg.write_u8(0x6F);
    msg.write_u8(cid);
}

/// 0x70 — Add container item (SERVER_CREATE_CONTAINER).
pub fn send_add_container_item(
    msg: &mut OutputMessage,
    cid: u8,
    slot: u16,
    item: &crate::items::item::Item,
) {
    msg.write_u8(0x70);
    msg.write_u8(cid);
    msg.write_u16(slot);
    add_item_with_item(msg, item);
}

/// 0x71 — Update container item (SERVER_CHANGE_IN_CONTAINER).
pub fn send_update_container_item(
    msg: &mut OutputMessage,
    cid: u8,
    slot: u16,
    item: &crate::items::item::Item,
) {
    msg.write_u8(0x71);
    msg.write_u8(cid);
    msg.write_u16(slot);
    add_item_with_item(msg, item);
}

/// 0x72 — Remove container item (SERVER_DELETE_IN_CONTAINER).
pub fn send_remove_container_item(
    msg: &mut OutputMessage,
    cid: u8,
    slot: u16,
    last_item: Option<&crate::items::item::Item>,
) {
    msg.write_u8(0x72);
    msg.write_u8(cid);
    msg.write_u16(slot);
    if let Some(item) = last_item {
        add_item_with_item(msg, item);
    } else {
        msg.write_u16(0x0000);
    }
}

/// 0xF5 — Player inventory IDs (SERVER_PLAYER_INVENTORY).
/// C++ sendInventoryIds: writes 11 equipped-slot entries (slot INDEX 1-11), then inventory items.
/// Count encoding: <0x40 = 1 byte, <0x4000 = 2 bytes ((high+64), low), else 4 bytes (0x80, high, mid, low).
pub fn send_inventory_ids(
    msg: &mut OutputMessage,
    equipped_slots: &[(u16, u8)], // (slot_index 1-11, tier) — C++ writes slot INDEX, not item ID
    items: &[(u16, u8, u32)],     // (item_id, tier, count)
) {
    msg.write_u8(0xF5);
    // Total count = equipped slots + inventory items
    msg.write_u16((equipped_slots.len() + items.len()) as u16);

    // 1) Equipped slot entries: C++ writes slot INDEX (1-11) as u16, tier 0x00, count 0x01
    for &(slot_index, _tier) in equipped_slots {
        msg.write_u16(slot_index);
        msg.write_u8(0x00); // tier
        msg.write_u8(0x01); // count = 1 (always 1 byte since < 0x40)
    }

    // 2) Inventory items with C++ variable-length count encoding
    for &(item_id, tier, count) in items {
        msg.write_u16(item_id);
        msg.write_u8(tier);
        // C++ encoding: count < 0x40 (64): 1 byte
        //               count < 0x4000 (16384): 2 bytes ((count>>8)+64, count&0xFF)
        //               else: 4 bytes (0x80, (count>>16)&0xFF, (count>>8)&0xFF, count&0xFF)
        if count < 0x40 {
            msg.write_u8(count as u8);
        } else if count < 0x4000 {
            msg.write_u8(((count >> 8) as u8) + 64);
            msg.write_u8((count & 0xFF) as u8);
        } else {
            msg.write_u8(0x80);
            msg.write_u8(((count >> 16) & 0xFF) as u8);
            msg.write_u8(((count >> 8) & 0xFF) as u8);
            msg.write_u8((count & 0xFF) as u8);
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 5. CHAT / CHANNEL
// ════════════════════════════════════════════════════════════════════════════════

/// 0xAA — Talk / creature say (SERVER_TALK).
pub fn send_creature_say(
    msg: &mut OutputMessage,
    statement_id: u32,
    name: &str,
    level: u16,
    speak_type: u8,
    pos: &Position,
    text: &str,
) {
    msg.write_u8(0xAA);
    msg.write_u32(statement_id);
    msg.write_string(name);
    // C++ sendCreatureSay: always sends traded byte (not conditioned on statementId)
    msg.write_u8(0x00); // isTraded
    msg.write_u16(level);
    msg.write_u8(speak_type);
    msg.write_position(pos);
    msg.write_string(text);
}

/// 0xAA — Channel message (SERVER_TALK para channel).
pub fn send_channel_message(
    msg: &mut OutputMessage,
    statement_id: u32,
    name: &str,
    level: u16,
    speak_type: u8,
    channel_id: u16,
    text: &str,
) {
    msg.write_u8(0xAA);
    msg.write_u32(statement_id);
    msg.write_string(name);
    // C++ sendChannelMessage: statementId always 0, no traded byte written.
    // But newest protocol ALWAYS writes traded byte after name (sendCreatureSay does).
    // To be safe and match generic talk format: always write it.
    msg.write_u8(0x00); // isTraded
    msg.write_u16(level);
    msg.write_u8(speak_type);
    msg.write_u16(channel_id);
    msg.write_string(text);
}

/// 0xAA — Private message.
pub fn send_private_message(
    msg: &mut OutputMessage,
    statement_id: u32,
    name: &str,
    level: u16,
    speak_type: u8,
    text: &str,
) {
    msg.write_u8(0xAA);
    msg.write_u32(statement_id);
    msg.write_string(name);
    // C++ newest protocol: always write traded byte after name
    msg.write_u8(0x00); // isTraded
    msg.write_u16(level);
    msg.write_u8(speak_type);
    msg.write_string(text);
}

/// 0xAA — Send to channel (SERVER_TALK para channel, suporta creature anonima).
/// C++ sendToChannel: se creature==null ou type==CHANNEL_R2, envia como anonimo.
/// CHANNEL_R2 (14) → converted to CHANNEL_R1 (13) and sent as anonymous.
pub fn send_to_channel(
    msg: &mut OutputMessage,
    statement_id: u32,
    creature_name: Option<&str>,
    creature_level: u16,
    speak_type: u8,
    channel_id: u16,
    text: &str,
) {
    const TALKTYPE_CHANNEL_R1: u8 = 13;
    const TALKTYPE_CHANNEL_R2: u8 = 14;

    msg.write_u8(0xAA);
    msg.write_u32(statement_id);

    // C++: if creature==null OR type==CHANNEL_R2 → anonymous (u32(0) instead of name)
    let is_anonymous = creature_name.is_none() || speak_type == TALKTYPE_CHANNEL_R2;

    if is_anonymous {
        msg.write_u32(0x00); // anonymous: creature id = 0
        msg.write_u8(0x00); // isTraded
    } else {
        msg.write_string(creature_name.unwrap());
        msg.write_u8(0x00); // isTraded
        msg.write_u16(creature_level);
    }

    // C++: CHANNEL_R2 → CHANNEL_R1 conversion
    let final_type = if speak_type == TALKTYPE_CHANNEL_R2 {
        TALKTYPE_CHANNEL_R1
    } else {
        speak_type
    };
    msg.write_u8(final_type);
    msg.write_u16(channel_id);
    msg.write_string(text);
}

/// 0xAB — Channels dialog (SERVER_CHANNELS_DIALOG).
pub fn send_channels_dialog(msg: &mut OutputMessage, channels: &[(u16, &str)]) {
    msg.write_u8(0xAB);
    msg.write_u8(channels.len().min(255) as u8);
    for (id, name) in channels {
        msg.write_u16(*id);
        msg.write_string(name);
    }
}

/// 0xAC — Open channel (SERVER_CHANNEL).
pub fn send_channel(
    msg: &mut OutputMessage,
    channel_id: u16,
    name: &str,
    users: &[&str],
    invited: &[&str],
) {
    msg.write_u8(0xAC);
    msg.write_u16(channel_id);
    msg.write_string(name);
    msg.write_u16(users.len() as u16);
    for user in users {
        msg.write_string(user);
    }
    msg.write_u16(invited.len() as u16);
    for inv in invited {
        msg.write_string(inv);
    }
}

/// 0xAD — Open private channel (SERVER_OPEN_PRIVATE_CHANNEL).
pub fn send_open_private_channel(msg: &mut OutputMessage, receiver: &str) {
    msg.write_u8(0xAD);
    msg.write_string(receiver);
}

/// 0xB2 — Create private channel (SERVER_CREATE_PRIVATE_CHANNEL).
pub fn send_create_private_channel(
    msg: &mut OutputMessage,
    channel_id: u16,
    name: &str,
    owner: &str,
) {
    msg.write_u8(0xB2);
    msg.write_u16(channel_id);
    msg.write_string(name);
    msg.write_u16(1); // 1 user
    msg.write_string(owner);
    msg.write_u16(0); // 0 invited
}

/// 0xB3 — Close private channel (SERVER_CLOSE_PRIVATE).
pub fn send_close_private(msg: &mut OutputMessage, channel_id: u16) {
    msg.write_u8(0xB3);
    msg.write_u16(channel_id);
}

/// 0xF3 — Channel event (SERVER_CHANNEL_EVENT).
pub fn send_channel_event(msg: &mut OutputMessage, channel_id: u16, player_name: &str, event: u8) {
    msg.write_u8(0xF3);
    msg.write_u16(channel_id);
    msg.write_string(player_name);
    msg.write_u8(event);
}

// ════════════════════════════════════════════════════════════════════════════════
// 6. STATS / SKILLS
// ════════════════════════════════════════════════════════════════════════════════

/// 0xA0 — Player stats (SERVER_PLAYER_STATS).
pub fn send_player_stats(msg: &mut OutputMessage, player: &Player, creature: &Creature) {
    msg.write_u8(0xA0);
    msg.write_u32(creature.health.max(0) as u32);
    msg.write_u32(player.get_max_health().max(0) as u32); // includes Wheel bonus
    msg.write_u32(player.get_effective_capacity());
    msg.write_u64(player.experience);
    msg.write_u16(player.level as u16);
    msg.write_u16(get_level_percent(player)); // level percent (*100)
    msg.write_u16(100); // base XP gain rate
                        // C++: xpBoostPercent from condition + storeXpBoostPercent
    let xp_boost_pct = player.get_storage(90003).max(0) as u16; // storage key for XP boost %
    msg.write_u16(xp_boost_pct); // grinding XP boost
    msg.write_u16(xp_boost_pct); // XP boost percent (same as grinding in practice)
                                 // Stamina XP boost: 150% if stamina > 2400 min, 100% if > 840, 50% otherwise
    let stamina_boost = if player.stamina > 2520 {
        150u16
    } else if player.stamina > 840 {
        100
    } else {
        50
    };
    msg.write_u16(stamina_boost);
    msg.write_u32(creature.mana.max(0) as u32);
    msg.write_u32(player.get_max_mana().max(0) as u32); // includes Wheel bonus
    msg.write_u8(player.soul.min(255) as u8);
    msg.write_u16(player.stamina);
    msg.write_u16(creature.base_speed);
    // Food ticks: from regeneration condition ticks_remaining, converted to seconds
    let food_ticks = creature
        .conditions
        .iter()
        .find(|c| c.condition_type == crate::game::condition_system::ConditionType::Regeneration)
        .map(|c| c.ticks_remaining)
        .unwrap_or(0);
    // Each tick is tick_interval * 50ms. Food ticks in protocol = seconds remaining.
    msg.write_u16((food_ticks / 20).min(u16::MAX as u32) as u16); // ticks to seconds (/20 = 50ms*20=1s)
                                                                  // Offline training time (minutes) from storage
    msg.write_u16(player.get_storage(90002).max(0) as u16);
    // XP boost time remaining (seconds)
    let xp_boost_time = player.get_storage(90004).max(0) as u16;
    msg.write_u16(xp_boost_time);
    msg.write_u8(0x01); // store boost available
                        // Mana shield: look for ManaShield condition → use param as current shield amount
    let mana_shield = creature
        .conditions
        .iter()
        .find(|c| c.condition_type == crate::game::condition_system::ConditionType::ManaShield);
    let (shield_current, shield_max) = match mana_shield {
        Some(c) => (c.param.max(0) as u32, c.mana_delta.unsigned_abs()),
        None => (0, 0),
    };
    msg.write_u32(shield_current);
    msg.write_u32(shield_max);
}

fn get_level_percent(player: &Player) -> u16 {
    let current_level = player.level.max(1);
    let current_level_exp = if current_level <= 1 {
        0
    } else {
        Player::exp_for_level(current_level)
    };
    let next_level_exp = Player::exp_for_level(current_level.saturating_add(1));

    if next_level_exp <= current_level_exp || player.experience <= current_level_exp {
        return 0;
    }

    let gained = player.experience.saturating_sub(current_level_exp);
    let needed = next_level_exp - current_level_exp;
    ((gained.saturating_mul(10_000) / needed).min(10_000)) as u16
}

fn get_magic_level_percent_scaled(player: &Player) -> u16 {
    let Some(vocation) = get_vocation(player.vocation as u16) else {
        return player.magic_level_percent as u16 * 100;
    };

    let required = vocation.get_req_mana(player.magic_level + 1);
    if required == 0 {
        return 0;
    }

    let progress = (player.magic_level_tries as f64 / required as f64) * 10000.0;
    progress.round().clamp(0.0, 10000.0) as u16
}

/// 0xA1 — Player skills (SERVER_PLAYER_SKILLS).
pub fn send_player_skills(msg: &mut OutputMessage, player: &Player) {
    msg.write_u8(0xA1);

    // Magic level: level, base, loyalty, percent*100
    msg.write_u16(player.magic_level as u16);
    msg.write_u16(player.magic_level as u16);
    msg.write_u16(player.magic_level as u16);
    msg.write_u16(player.magic_level_percent as u16 * 100);

    // 7 skills (FIST..FISHING): level, base, loyalty, percent*100
    for i in 0..7 {
        let skill = &player.skills[i];
        msg.write_u16(skill.level);
        msg.write_u16(skill.level);
        msg.write_u16(skill.level);
        msg.write_u16(skill.percent as u16 * 100);
    }

    msg.write_u8(0x00); // terminator / extra skills count

    // Capacity
    msg.write_u32(player.capacity);
    msg.write_u32(player.max_capacity);

    // Weapon attack info from equipped items
    // Flat damage bonus from equipment abilities (imbuements, etc.)
    let flat_bonus = player.total_abilities.skills[0..7]
        .iter()
        .map(|&v| v.max(0) as u16)
        .max()
        .unwrap_or(0);
    msg.write_u16(flat_bonus);
    // Get attack from left hand weapon (slot 6 = left hand)
    let weapon_attack = player
        .inventory
        .get(6)
        .and_then(|s| s.as_ref())
        .and_then(|i| crate::items::item_type::get_item_type(i.type_id))
        .map(|it| it.attack.max(0) as u16)
        .unwrap_or(7); // fist attack = 7
    msg.write_u16(weapon_attack);
    // C++ AddPlayerSkills: first element byte is ALWAYS CIPBIA_ELEMENTAL_PHYSICAL (= 0).
    // Converted damage ratio is `elementalAttack / attackValue` (no *100).
    // Second element byte is the actual element (`getCipbiaElement`).
    const CIPBIA_ELEMENTAL_PHYSICAL: u8 = 0;
    msg.write_u8(CIPBIA_ELEMENTAL_PHYSICAL);
    let elem_type = player.total_abilities.element_type as u8;
    let elem_damage = player.total_abilities.element_damage.max(0) as f64;
    let total_attack = weapon_attack.max(1) as f64;
    let converted_ratio = if elem_damage > 0.0 {
        elem_damage / total_attack
    } else {
        0.0
    };
    add_double(msg, converted_ratio, 4);
    msg.write_u8(cipbia_element(elem_type)); // actual element type

    // Leech/crit from skills array (indices 7-12, stored as integer * 100)
    let life_leech = player.skills[10].level as f64 / 100.0;
    let mana_leech = player.skills[12].level as f64 / 100.0;
    let crit_chance = player.skills[7].level as f64 / 100.0;
    let crit_damage = player.skills[8].level as f64 / 100.0;
    add_double(msg, life_leech, 4);
    add_double(msg, mana_leech, 4);
    add_double(msg, crit_chance, 4);
    add_double(msg, crit_damage, 4);
    // Onslaught: forge bonus from weapon (slot 6) tier
    let onslaught = get_forge_bonus(player, 6, 0.50);
    add_double(msg, onslaught, 4);

    // Defense from equipped shield (slot 5) + armor from all equipped items
    let shield_def = player
        .inventory
        .get(5)
        .and_then(|s| s.as_ref())
        .and_then(|i| crate::items::item_type::get_item_type(i.type_id))
        .map(|it| it.defense.max(0) as u16)
        .unwrap_or(0);
    let total_armor: u16 = (1..=10usize)
        .filter_map(|s| player.inventory.get(s)?.as_ref())
        .filter_map(|i| crate::items::item_type::get_item_type(i.type_id))
        .map(|it| it.armor.max(0) as u16)
        .sum();
    msg.write_u16(shield_def);
    msg.write_u16(total_armor);
    // Mantra total from wheel + equipment mantra absorb
    let wheel_mantra = player.wheel.stats.iter().sum::<i32>().max(0) as u16 / 100;
    let equip_mantra: i32 = player.total_abilities.mantra_absorb_value.iter().sum();
    msg.write_u16(wheel_mantra + equip_mantra.max(0) as u16);
    // Mitigation: C++ = totalArmor * 0.017 (capped)
    let mitigation = total_armor as f64 * 0.017;
    add_double(msg, mitigation, 4);
    // Dodge: forge bonus from armor (slot 5)
    let dodge = get_forge_bonus(player, 5, 0.25);
    add_double(msg, dodge, 4);
    // Reflection from equipment
    let reflection: i16 = player.total_abilities.reflect_percent.iter().sum();
    msg.write_u16(reflection.max(0) as u16);

    // Element absorption from equipment
    let mut absorb_entries: Vec<(u8, i16)> = Vec::new();
    for (idx, &pct) in player.total_abilities.absorb_percent.iter().enumerate() {
        if pct != 0 {
            absorb_entries.push((cipbia_element(idx as u8), pct));
        }
    }
    msg.write_u8(absorb_entries.len() as u8);
    for (elem, pct) in &absorb_entries {
        msg.write_u8(*elem);
        msg.write_u8(pct.unsigned_abs() as u8);
    }

    // Forge bonuses from equipped items
    let momentum = get_forge_bonus(player, 4, 0.25); // head (slot 4)
    let transcendence = get_forge_bonus(player, 8, 0.25); // legs (slot 8)
    let amplification = get_forge_bonus(player, 9, 0.25); // feet (slot 9)
    add_double(msg, momentum, 4);
    add_double(msg, transcendence, 4);
    add_double(msg, amplification, 4);
}

/// 0x9C — Bless status (SERVER_BLESSINGS).
/// C++ sendBlessStatus: glow if vocation>0 && ((inventoryGlow && blessCount>=5) || level<adventurerLevel).
pub fn send_bless_status(msg: &mut OutputMessage, player: &Player) {
    msg.write_u8(0x9C);
    // Count blessings (skip id 1 = Twist of Fate)
    let bless_count = player.blessings.iter().filter(|&&b| b != 1).count();
    // C++: glow = vocation > 0 && (blessCount >= 5 || level < 21)
    // adventurerBlessingLevel is typically 21 in config
    let glow = player.vocation as u16 > 0 && (bless_count >= 5 || player.level < 21);
    // 15.30: the owned blessings as `1 << id` (Twist of Fate included), and the
    // old glow flag only when there is none.
    let mask = player
        .blessings
        .iter()
        .filter(|&&id| id < 16)
        .fold(0u16, |mask, &id| mask | (1 << id));
    msg.write_u16(if mask > 0 { mask } else { u16::from(glow) });
    // C++: tier = blessCount>=7 → 3, blessCount>=5 → 2, else 1
    let tier = if bless_count >= 7 {
        3u8
    } else if bless_count >= 5 {
        2
    } else {
        1
    };
    msg.write_u8(tier);
}

/// 0x9F — Basic data (SERVER_PLAYER_DATA_BASIC).
/// C++ sendBasicData: premium, vocation, has_reached_main, spell list, magic shield.
///
/// `magic_shield` deve ser resolvido pelo caller via `vocation.getMagicShield()`
/// (C++ Vocation::getMagicShield) — flag estatica da vocacao, nao storage.
/// `is_gm` deve ser `player.group_id >= GROUP_TYPE_GAMEMASTER` (>= 2 no Canary):
/// GMs sempre veem `hasReachedMain == true` mesmo com vocation == None.
pub fn send_basic_data(
    msg: &mut OutputMessage,
    player: &Player,
    spell_ids: &[u16],
    magic_shield: bool,
    is_gm: bool,
) {
    msg.write_u8(0x9F);
    msg.write_u8(if player.is_premium() { 0x01 } else { 0x00 });
    msg.write_u32(if player.premium_ends > 0 {
        player.premium_ends as u32
    } else {
        0
    });
    let voc_client_id = crate::io::xml::get_vocation(player.vocation as u16)
        .map(|v| v.client_id as u8)
        .unwrap_or(0);
    msg.write_u8(voc_client_id);
    // C++ hasReachedMain: false if vocation==None AND not GM; GM sempre true
    let has_reached_main = is_gm || player.vocation as u8 != 0;
    msg.write_u8(if has_reached_main { 0x01 } else { 0x00 });
    // Spell list
    msg.write_u16(spell_ids.len() as u16);
    for &spell_id in spell_ids {
        msg.write_u16(spell_id);
    }
    // Magic shield active: usa flag estatica da vocacao (C++ getVocation()->getMagicShield()).
    msg.write_u8(if magic_shield { 0x01 } else { 0x00 });
}

/// 0x9E — Premium trigger (SERVER_PREMIUM_TRIGGER).
pub fn send_premium_trigger(msg: &mut OutputMessage) {
    msg.write_u8(0x9E);
    msg.write_u8(0x10); // 16 triggers
    for _ in 0..16 {
        msg.write_u8(0x01); // all disabled
    }
}

/// 0xA2 — Player flags/icons (SERVER_PLAYER_FLAGS).
pub fn send_icons(msg: &mut OutputMessage, icons: u64, bakragore: u8) {
    msg.write_u8(0xA2);
    msg.write_u64(icons); // novo protocolo: u64
    msg.write_u8(bakragore);
}

/// 0xA2 — Icon bakragore (SERVER_PLAYER_FLAGS, com icones normais zerados).
/// C++ sendIconBakragore: envia icones normais vazios + bakragore icon.
pub fn send_icon_bakragore(msg: &mut OutputMessage, bakragore: u8) {
    msg.write_u8(0xA2);
    msg.write_u64(0); // icones normais vazios
    msg.write_u8(bakragore);
}

/// 0xB7 — Unjustified stats (SERVER_UNJUSTIFIED_STATS).
pub fn send_unjustified_points(
    msg: &mut OutputMessage,
    day_progress: u8,
    day_left: u8,
    week_progress: u8,
    week_left: u8,
    month_progress: u8,
    month_left: u8,
    skull_duration: u8,
) {
    msg.write_u8(0xB7);
    msg.write_u8(day_progress);
    msg.write_u8(day_left);
    msg.write_u8(week_progress);
    msg.write_u8(week_left);
    msg.write_u8(month_progress);
    msg.write_u8(month_left);
    msg.write_u8(skull_duration);
}

/// 0xB8 — Open PVP situations (SERVER_PVP_SITUATIONS).
pub fn send_open_pvp_situations(msg: &mut OutputMessage, situations: u8) {
    msg.write_u8(0xB8);
    msg.write_u8(situations);
}

/// 0xCD — Items price (SERVER_SEND_ITEMS_PRICE).
/// C++ sendItemsPrice: iterates g_game().getItemsPrice() → item_id(u16) + optional tier(u8) + price(u64).
/// Tier byte is written only if upgradeClassification > 0.
pub fn send_items_price(msg: &mut OutputMessage, prices: &[(u16, u64)]) {
    msg.write_u8(0xCD);
    msg.write_u16(prices.len() as u16);
    for &(item_id, price) in prices {
        msg.write_u16(item_id);
        // C++: if item has upgradeClassification > 0, write tier byte
        // For simplicity, check appearance flags for upgradeable
        let flags = crate::io::appearances::get_appearance_flags(item_id)
            .copied()
            .unwrap_or_default();
        if flags.upgradeable {
            msg.write_u8(0); // tier 0 (base tier price)
        }
        msg.write_u64(price);
    }
}

/// 0xEE — Resource balance (SERVER_RESOURCE_BALANCE).
///
/// C++ sendResourceBalance (Resource_t, u64) writes u32 for
/// `RESOURCE_BOUNTY_POINTS (0x56)` and `RESOURCE_SOULSEALS_POINTS (0x57)`;
/// u64 otherwise.
///
/// C++ sendCharmResourceBalance (CharmResource_t, u32) is a **separate**
/// overload for the charm family: `RESOURCE_CHARM (0x1E)`,
/// `RESOURCE_MINOR_CHARM (0x1F)`, `RESOURCE_MAX_CHARM (0x20)`,
/// `RESOURCE_MAX_MINOR_CHARM (0x21)`. Those MUST be u32 on the wire —
/// sending u64 here shifts the buffer by 4 bytes and the Cipsoft client
/// crashes on the next packet (was observed as a "ghost" `0xEE 1E`
/// resource followed by a padded `0x00` opcode in TibiaTrace captures).
///
/// This helper now autodetects the charm family and switches to u32 so
/// call sites that don't go through `send_charm_resource_balance` (e.g.
/// the dynamic dispatcher in `WorldToPlayerMessage::ResourceBalance`
/// and the C2S `SendResourceBalance` handler) stay byte-perfect.
pub fn send_resource_balance(msg: &mut OutputMessage, resource_type: u8, value: u64) {
    msg.write_u8(0xEE);
    msg.write_u8(resource_type);
    match resource_type {
        // CharmResource_t: always u32 (server_definitions.hpp:76-81)
        0x1E | 0x1F | 0x20 | 0x21 => msg.write_u32(value as u32),
        // RESOURCE_BOUNTY_POINTS, RESOURCE_SOULSEALS_POINTS: u32
        // (server_definitions.hpp:72-73; protocolgame.cpp:5435-5438)
        0x56 | 0x57 => msg.write_u32(value as u32),
        _ => msg.write_u64(value),
    }
}

/// Every common balance, in the C++ `sendResourcesBalance` order. The guild
/// bank only goes out for guild members: receiving it is what makes the 15.30
/// client show the guild bank.
pub fn send_resources_balance(
    msg: &mut OutputMessage,
    player: &Player,
    guild_bank_balance: Option<u64>,
) {
    let mut resources = vec![Resource::Bank, Resource::InventoryMoney];
    if guild_bank_balance.is_some() {
        resources.push(Resource::GuildBank);
    }
    resources.extend([
        Resource::PreyCards,
        Resource::TaskHunting,
        Resource::SoulSealsPoints,
        Resource::ForgeDust,
        Resource::ForgeSliver,
        Resource::ForgeCores,
        Resource::LunarAscensionOrbs,
    ]);
    for resource in resources {
        let value = match resource {
            Resource::GuildBank => guild_bank_balance.unwrap_or(0),
            other => player.resource_balance(other),
        };
        send_resource_balance(msg, resource as u8, value);
    }
}

/// 0xAF — Experience tracker (SERVER_EXPERIENCE_TRACKER).
pub fn send_experience_tracker(msg: &mut OutputMessage, raw_exp: i64, final_exp: i64) {
    msg.write_u8(0xAF);
    msg.write_u64(raw_exp as u64);
    msg.write_u64(final_exp as u64);
}

/// 0x8B type 13 — Player vocation (SERVER_CREATURE_UPDATE_INFO).
/// C++ sendPlayerVocation: envia vocation do player (mesmo formato que party vocation).
pub fn send_player_vocation(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    vocation_client_id: u8,
) {
    send_party_player_vocation(msg, creature_id, vocation_client_id);
}

/// 0xEE — Charm resource balance (SERVER_RESOURCE_BALANCE).
/// C++ sendCharmResourceBalance: envia balance de charm (tipo u8, valor u32).
pub fn send_charm_resource_balance(msg: &mut OutputMessage, resource_type: u8, value: u32) {
    msg.write_u8(0xEE);
    msg.write_u8(resource_type);
    msg.write_u32(value);
}

/// Envia balances de todos os charm resources.
/// C++ sendCharmResourcesBalance: 4 chamadas sendCharmResourceBalance.
pub fn send_charm_resources_balance(
    msg: &mut OutputMessage,
    charm: u32,
    minor_charm: u32,
    max_charm: u32,
    max_minor_charm: u32,
) {
    // CharmResource_t: RESOURCE_CHARM=0x1E, RESOURCE_MINOR_CHARM=0x1F, RESOURCE_MAX_CHARM=0x20, RESOURCE_MAX_MINOR_CHARM=0x21
    send_charm_resource_balance(msg, 0x1E, charm);
    send_charm_resource_balance(msg, 0x1F, minor_charm);
    send_charm_resource_balance(msg, 0x20, max_charm);
    send_charm_resource_balance(msg, 0x21, max_minor_charm);
}

/// 0xCC — Update input analyzer / damage received tracker (SERVER_UPDATE_INPUT_ANALYZER).
/// C++ sendUpdateInputAnalyzer: damage received de um elemento especifico.
pub fn send_update_input_analyzer(
    msg: &mut OutputMessage,
    analyzer_type: u8,
    amount: u32,
    element: u8,
    target: &str,
) {
    msg.write_u8(0xCC);
    msg.write_u8(analyzer_type);
    msg.write_u32(amount);
    msg.write_u8(element);
    msg.write_string(target);
}

// ════════════════════════════════════════════════════════════════════════════════
// 7. COMBAT / EFFECTS
// ════════════════════════════════════════════════════════════════════════════════

/// 0x83 — Magic effect (SERVER_MAGIC_EFFECT).
/// Novo protocolo: pos + loop de efeitos.
pub fn send_magic_effect(msg: &mut OutputMessage, pos: &Position, effect_id: u16) {
    msg.write_u8(0x83);
    msg.write_position(pos);
    msg.write_u8(0x03); // MAGIC_EFFECTS_CREATE_EFFECT
    msg.write_u16(effect_id);
    msg.write_u8(0x00); // source = CREATURES_EVENT (Canary: SourceEffect_t)
    msg.write_u8(0x00); // MAGIC_EFFECTS_END_LOOP
}

/// 0x83 — Distance shoot (SERVER_MAGIC_EFFECT, sub-type distance).
pub fn send_distance_shoot(
    msg: &mut OutputMessage,
    from: &Position,
    to: &Position,
    effect_type: u16,
) {
    msg.write_u8(0x83);
    msg.write_position(from);
    msg.write_u8(0x04); // MAGIC_EFFECTS_CREATE_DISTANCEEFFECT
    msg.write_u16(effect_type);
    let dx = (to.x as i32 - from.x as i32).clamp(-128, 127) as u8;
    let dy = (to.y as i32 - from.y as i32).clamp(-128, 127) as u8;
    msg.write_u8(dx);
    msg.write_u8(dy);
    msg.write_u8(0x00); // source
    msg.write_u8(0x00); // MAGIC_EFFECTS_END_LOOP
}

/// 0x84 — Remove magic effect (SERVER_ANIMATED_TEXT).
pub fn send_remove_magic_effect(msg: &mut OutputMessage, pos: &Position, effect_type: u16) {
    msg.write_u8(0x84);
    msg.write_position(pos);
    msg.write_u16(effect_type); // novo protocolo: u16
}

/// 0x83 — Sound effect (single).
pub fn send_single_sound_effect(
    msg: &mut OutputMessage,
    pos: &Position,
    sound_type: u8,
    source_type: u8,
    sound_id: u16,
) {
    msg.write_u8(0x83);
    msg.write_position(pos);
    msg.write_u8(sound_type);
    msg.write_u8(source_type);
    msg.write_u16(sound_id);
    msg.write_u8(0x00); // end loop
}

/// 0x83 — Double sound effect.
pub fn send_double_sound_effect(
    msg: &mut OutputMessage,
    pos: &Position,
    source1: u8,
    id1: u16,
    source2: u8,
    id2: u16,
) {
    msg.write_u8(0x83);
    msg.write_position(pos);
    msg.write_u8(0x06); // MAGIC_EFFECTS_CREATE_SOUND_MAIN_EFFECT
    msg.write_u8(source1);
    msg.write_u16(id1);
    msg.write_u8(0x07); // MAGIC_EFFECTS_CREATE_SOUND_SECONDARY_EFFECT
    msg.write_u8(0x01); // useless enum (C++)
    msg.write_u8(source2);
    msg.write_u16(id2);
    msg.write_u8(0x00); // end loop
}

/// 0x85 — Ambient sound effect (SERVER_START_AND_STOP_MUSIC).
pub fn send_ambient_sound_effect(msg: &mut OutputMessage, sound_id: u16) {
    msg.write_u8(0x85);
    msg.write_u8(0x00); // ambient type
    msg.write_u16(sound_id);
}

/// 0x85 — Music sound effect.
pub fn send_music_sound_effect(msg: &mut OutputMessage, sound_id: u16) {
    msg.write_u8(0x85);
    msg.write_u8(0x01); // music type
    msg.write_u16(sound_id);
}

/// 0x85 — Disable login music.
pub fn send_disable_login_music(msg: &mut OutputMessage) {
    msg.write_u8(0x85);
    msg.write_u8(0x01);
    msg.write_u16(0x0000);
}

/// 0xA3 — Cancel target (SERVER_CANCEL_ATTACK).
pub fn send_cancel_target(msg: &mut OutputMessage) {
    msg.write_u8(0xA3);
    msg.write_u32(0x00);
    msg.write_u32(0x00); // 15.30
}

/// 0xA7 — Fight modes (SERVER_FIGHT_MODES).
pub fn send_fight_modes(msg: &mut OutputMessage, fight_mode: u8, chase_mode: u8, secure_mode: u8) {
    msg.write_u8(0xA7);
    msg.write_u8(fight_mode);
    msg.write_u8(chase_mode);
    msg.write_u8(secure_mode);
    msg.write_u8(0x00); // PVP_MODE_DOVE
}

/// 0xB4 — Text message (SERVER_TEXT_MESSAGE).
/// Handles the wire format for all message types:
///   - Types 33,34,35 (GUILD, PARTY_MANAGEMENT, PARTY): include channelId=0 before text
///   - All others: opcode + type + text
pub fn send_text_message(msg: &mut OutputMessage, message_type: u8, text: &str) {
    msg.write_u8(0xB4);
    msg.write_u8(message_type);
    // C++ sendTextMessage: types 33/34/35 write channelId(u16) before text
    if matches!(message_type, 33 | 34 | 35) {
        msg.write_u16(0); // channelId — party/guild messages use 0
    }
    msg.write_string(text);
}

/// 0xB4 — Text message com dados de dano/cura (MESSAGE_DAMAGE_DEALT, _RECEIVED, _OTHERS, _HEALED).
/// C++ sendTextMessage: envia posição + primary value/color + secondary value/color.
pub fn send_text_message_damage(
    msg: &mut OutputMessage,
    message_type: u8,
    text: &str,
    pos: &Position,
    primary_value: u32,
    primary_color: u8,
    secondary_value: u32,
    secondary_color: u8,
) {
    msg.write_u8(0xB4);
    msg.write_u8(message_type);
    msg.write_position(pos);
    msg.write_u32(primary_value);
    msg.write_u8(primary_color);
    msg.write_u32(secondary_value);
    msg.write_u8(secondary_color);
    msg.write_string(text);
}

/// 0xB4 — Text message com dados de cura (MESSAGE_HEALED, MESSAGE_HEALED_OTHERS).
/// C++ sendTextMessage: envia posição + primary value/color SOMENTE (sem secondary).
pub fn send_text_message_healed(
    msg: &mut OutputMessage,
    message_type: u8,
    text: &str,
    pos: &Position,
    primary_value: u32,
    primary_color: u8,
) {
    msg.write_u8(0xB4);
    msg.write_u8(message_type);
    msg.write_position(pos);
    msg.write_u32(primary_value);
    msg.write_u8(primary_color);
    msg.write_string(text);
}

/// 0xB4 — Text message com dados de experiência (MESSAGE_EXPERIENCE, MESSAGE_EXPERIENCE_OTHERS).
/// C++ sendTextMessage: envia posição + u64 value + u8 color.
pub fn send_text_message_experience(
    msg: &mut OutputMessage,
    message_type: u8,
    text: &str,
    pos: &Position,
    value: u64,
    color: u8,
) {
    msg.write_u8(0xB4);
    msg.write_u8(message_type);
    msg.write_position(pos);
    msg.write_u64(value);
    msg.write_u8(color);
    msg.write_string(text);
}

/// 0xB4 — Text message com channel ID (MESSAGE_GUILD, MESSAGE_PARTY_MANAGEMENT, MESSAGE_PARTY).
pub fn send_text_message_channel(
    msg: &mut OutputMessage,
    message_type: u8,
    text: &str,
    channel_id: u16,
) {
    msg.write_u8(0xB4);
    msg.write_u8(message_type);
    msg.write_u16(channel_id);
    msg.write_string(text);
}

/// 0xB5 — Cancel walk (SERVER_CANCEL_WALK).
pub fn send_cancel_walk(msg: &mut OutputMessage, direction: u8) {
    msg.write_u8(0xB5);
    msg.write_u8(direction);
}

/// 0xA4 — Spell cooldown (SERVER_SPELL_DELAY).
pub fn send_spell_cooldown(msg: &mut OutputMessage, spell_id: u16, time: u32) {
    msg.write_u8(0xA4);
    msg.write_u16(spell_id); // novo protocolo: u16
    msg.write_u32(time);
}

/// 0xA5 — Spell group cooldown (SERVER_SPELL_GROUP_DELAY).
pub fn send_spell_group_cooldown(msg: &mut OutputMessage, group_id: u8, time: u32) {
    msg.write_u8(0xA5);
    msg.write_u8(group_id);
    msg.write_u32(time);
}

/// 0xA6 — Use item cooldown (SERVER_MULTI_USE_DELAY).
pub fn send_use_item_cooldown(msg: &mut OutputMessage, time: u32) {
    msg.write_u8(0xA6);
    msg.write_u32(time);
}

// ════════════════════════════════════════════════════════════════════════════════
// 8. NPC / SHOP / TRADE
// ════════════════════════════════════════════════════════════════════════════════

/// 0x7A — Open NPC trade (SERVER_OPEN_NPC_TRADE).
pub fn send_shop(
    msg: &mut OutputMessage,
    npc_name: &str,
    currency: u16,
    currency_name: &str,
    items: &[(u16, u8, &str, u32, u32, u32)],
) {
    msg.write_u8(0x7A);
    msg.write_string(npc_name);
    msg.write_u16(currency); // novo protocolo
    msg.write_string(currency_name); // novo protocolo
    msg.write_u16(items.len() as u16);
    for &(item_id, sub_type, name, weight, buy_price, sell_price) in items {
        msg.write_u16(item_id);
        msg.write_u8(sub_type);
        msg.write_string(name);
        msg.write_u32(weight);
        msg.write_u32(buy_price);
        msg.write_u32(sell_price);
    }
}

/// 0x7B — Player goods / sale items (SERVER_PLAYER_GOODS).
pub fn send_sale_item_list(msg: &mut OutputMessage, items: &[(u16, u16)]) {
    msg.write_u8(0x7B);
    msg.write_u16(items.len() as u16);
    for &(item_id, count) in items {
        msg.write_u16(item_id);
        msg.write_u16(count); // novo protocolo: u16
    }
}

/// 0x7C — Close NPC trade (SERVER_CLOSE_NPC_TRADE).
pub fn send_close_shop(msg: &mut OutputMessage) {
    msg.write_u8(0x7C);
}

/// 0x7D/0x7E — Trade item request (SERVER_OWN_TRADE / SERVER_COUNTER_TRADE).
pub fn send_trade_item_request(msg: &mut OutputMessage, name: &str, items: &[u16], ack: bool) {
    msg.write_u8(if ack { 0x7D } else { 0x7E });
    msg.write_string(name);
    msg.write_u8(items.len().min(255) as u8);
    for &item_id in items.iter().take(255) {
        add_item(msg, item_id);
    }
}

/// 0x7D/0x7E — Trade item request with real item data (SERVER_OWN_TRADE / SERVER_COUNTER_TRADE).
/// C++ sendTradeItemRequest: recursively flattens containers, uses AddItem(msg, item) per item.
pub fn send_trade_item_request_real(
    msg: &mut OutputMessage,
    name: &str,
    items: &[crate::items::item::Item],
    ack: bool,
) {
    msg.write_u8(if ack { 0x7D } else { 0x7E });
    msg.write_string(name);
    msg.write_u8(items.len().min(255) as u8);
    for item in items.iter().take(255) {
        add_item_with_item(msg, item);
    }
}

/// 0x7F — Close trade (SERVER_CLOSE_TRADE).
pub fn send_close_trade(msg: &mut OutputMessage) {
    msg.write_u8(0x7F);
}

// ════════════════════════════════════════════════════════════════════════════════
// 9. VIP
// ════════════════════════════════════════════════════════════════════════════════

/// 0xD2 — VIP add (SERVER_VIP_ADD).
pub fn send_vip(
    msg: &mut OutputMessage,
    guid: u32,
    name: &str,
    description: &str,
    icon: u32,
    notify: bool,
    status: u8,
    groups: &[u8],
) {
    msg.write_u8(0xD2);
    msg.write_u32(guid);
    msg.write_string(name);
    msg.write_string(description);
    // C++ clamps icon to max 10 (std::min<uint32_t>(10, icon))
    msg.write_u32(icon.min(10));
    msg.write_u8(if notify { 0x01 } else { 0x00 });
    msg.write_u8(status);
    msg.write_u8(groups.len() as u8);
    for &g in groups {
        msg.write_u8(g);
    }
}

/// 0xD3 — VIP status update (SERVER_VIP_STATE).
pub fn send_updated_vip_status(msg: &mut OutputMessage, guid: u32, status: u8) {
    msg.write_u8(0xD3);
    msg.write_u32(guid);
    msg.write_u8(status);
}

/// 0xD4 — VIP groups (SERVER_VIP_GROUPS).
/// C++ sendVIPGroups: lista de grupos + max remaining slots.
pub fn send_vip_groups(msg: &mut OutputMessage, groups: &[(u8, &str, bool)]) {
    msg.write_u8(0xD4);
    msg.write_u8(groups.len() as u8);
    for (id, name, customizable) in groups {
        msg.write_u8(*id);
        msg.write_string(name);
        msg.write_u8(if *customizable { 0x01 } else { 0x00 });
    }
    // C++: player->vip().getMaxGroupEntries() - vipGroups.size()
    // Default max entries is typically 5, so remaining = 5 - count
    msg.write_u8(5u8.saturating_sub(groups.len() as u8));
}

// ════════════════════════════════════════════════════════════════════════════════
// 10. PARTY
// ════════════════════════════════════════════════════════════════════════════════

/// 0x8B type 0 — Party creature full update (envia creature completa no update info).
/// C++ sendPartyCreatureUpdate: envia AddCreature dentro de 0x8B type 0.
pub fn send_party_creature_update(
    msg: &mut OutputMessage,
    creature: &Creature,
    known: bool,
    remove_known_id: CreatureId,
) {
    msg.write_u8(0x8B);
    msg.write_u32(creature.id);
    msg.write_u8(0); // type: full creature update
    add_creature(msg, creature, known, remove_known_id);
}

/// 0x91 — Party creature shield (SERVER_CREATURE_SHIELD).
/// C++ sendPartyCreatureShield: envia shield do party member.
pub fn send_party_creature_shield(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    party_shield: u8,
) {
    send_creature_shield(msg, creature_id, party_shield);
}

/// 0x90 — Party creature skull (SERVER_CREATURE_SKULL).
/// C++ sendPartyCreatureSkull: envia skull do party member.
///
/// Mesmo gate de world type do `send_creature_skull` se aplica (C++ chama a
/// primitiva no final).
pub fn send_party_creature_skull(
    msg: &mut OutputMessage,
    ctx: &super::view_context::PlayerViewContext,
    creature_id: CreatureId,
    skull: u8,
) {
    send_creature_skull(msg, ctx, creature_id, skull);
}

/// 0x8C — Party creature health (SERVER_CREATURE_DATA).
/// C++ sendPartyCreatureHealth: envia health percent do party member.
pub fn send_party_creature_health(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    health_percent: u8,
) {
    send_creature_health(msg, creature_id, health_percent.min(100));
}

/// 0x8B update type 11 — Party player mana.
/// C++ sendPartyPlayerMana: `std::min<uint8_t>(100, manaPercent)` — clamp obrigatorio,
/// valores > 100 fazem o client renderizar barra quebrada.
pub fn send_party_player_mana(msg: &mut OutputMessage, creature_id: CreatureId, mana_percent: u8) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(11);
    msg.write_u8(mana_percent.min(100));
}

/// 0x8B update type 12 — Party creature show status.
pub fn send_party_creature_show_status(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    show_status: bool,
) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(12);
    msg.write_u8(if show_status { 0x01 } else { 0x00 });
}

/// 0x8B update type 13 — Party player vocation.
pub fn send_party_player_vocation(
    msg: &mut OutputMessage,
    creature_id: CreatureId,
    vocation_client_id: u8,
) {
    msg.write_u8(0x8B);
    msg.write_u32(creature_id);
    msg.write_u8(13);
    msg.write_u8(vocation_client_id);
}

/// 0x2B — Party tracker/analyzer (SERVER_PARTY_ANALYZER).
///
/// BUG FIX (sessao audit): antes escrevia `write_u8(0x00)` hardcoded para
/// "no names update", então clientes nunca recebiam nomes dos membros (UI
/// mostrava IDs em vez de nomes). C++ escreve 0x01 + tabela de nomes
/// quando `membersData` não é vazio. Agora aceita `member_names`; se
/// non-empty, escreve 0x01 + entry list.
pub fn send_party_analyzer(
    msg: &mut OutputMessage,
    analyzer_time: u32,
    leader_id: u32,
    price_type: u8,
    members: &[(u32, bool, u64, u64, u64, u64)],
    member_names: &[(u32, String)],
) {
    msg.write_u8(0x2B);
    msg.write_u32(analyzer_time);
    msg.write_u32(leader_id);
    msg.write_u8(price_type);
    msg.write_u8(members.len() as u8);
    for &(id, online, loot, supply, damage, healing) in members {
        msg.write_u32(id);
        msg.write_u8(if online { 0x01 } else { 0x00 });
        msg.write_u64(loot);
        msg.write_u64(supply);
        msg.write_u64(damage);
        msg.write_u64(healing);
    }
    // C++: showNames = !membersData.empty(). Escrevemos a tabela de nomes
    // se member_names non-empty (caller deve passar quando members também
    // for non-empty para casar com C++).
    if member_names.is_empty() {
        msg.write_u8(0x00); // no names update
    } else {
        msg.write_u8(0x01); // names update follows
        msg.write_u8(member_names.len() as u8);
        for (id, name) in member_names {
            msg.write_u32(*id);
            msg.write_string(name);
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 11. QUEST / MODAL
// ════════════════════════════════════════════════════════════════════════════════

/// 0xF0 — Quest log (SERVER_QUEST_LIST).
pub fn send_quest_log(msg: &mut OutputMessage, quests: &[(u16, &str, bool)]) {
    msg.write_u8(0xF0);
    msg.write_u16(quests.len() as u16);
    for &(id, name, completed) in quests {
        msg.write_u16(id);
        msg.write_string(name);
        msg.write_u8(if completed { 0x01 } else { 0x00 });
    }
}

/// 0xF1 — Quest line (SERVER_QUEST_LINE).
pub fn send_quest_line(msg: &mut OutputMessage, quest_id: u16, missions: &[(u16, &str, &str)]) {
    msg.write_u8(0xF1);
    msg.write_u16(quest_id);
    msg.write_u8(missions.len() as u8);
    for &(id, name, description) in missions {
        msg.write_u16(id);
        msg.write_string(name);
        msg.write_string(description);
    }
}

/// 0x1B — Multi offline training dialog (SERVER_MULTI_OFFLINE_TRAINING_DIALOG).
/// C++ ProtocolGame::sendMultiOfflineTrainingDialog — sends empty 0x1B packet
/// to open the client-side offline training skill selection UI.
pub fn send_multi_offline_training_dialog(msg: &mut OutputMessage) {
    msg.write_u8(0x1B);
}

/// 0xFA — Modal window (SERVER_MODAL_DIALOG).
pub fn send_modal_window(
    msg: &mut OutputMessage,
    id: u32,
    title: &str,
    message: &str,
    buttons: &[(&str, u8)],
    choices: &[(&str, u8)],
    default_escape: u8,
    default_enter: u8,
    priority: bool,
) {
    msg.write_u8(0xFA);
    msg.write_u32(id);
    msg.write_string(title);
    msg.write_string(message);
    msg.write_u8(buttons.len() as u8);
    for (text, id) in buttons {
        msg.write_string(text);
        msg.write_u8(*id);
    }
    msg.write_u8(choices.len() as u8);
    for (text, id) in choices {
        msg.write_string(text);
        msg.write_u8(*id);
    }
    msg.write_u8(default_escape);
    msg.write_u8(default_enter);
    msg.write_u8(if priority { 0x01 } else { 0x00 });
}

/// 0xDC — Tutorial hint (SERVER_TUTORIAL).
pub fn send_tutorial(msg: &mut OutputMessage, tutorial_id: u8) {
    msg.write_u8(0xDC);
    msg.write_u8(tutorial_id);
}

/// 0xDD — Add map marker (SERVER_ADD_MARKER).
pub fn send_add_marker(msg: &mut OutputMessage, pos: &Position, mark_type: u8, description: &str) {
    msg.write_u8(0xDD);
    msg.write_u8(0x00); // CyclopediaMapData (novo protocolo)
    msg.write_position(pos);
    msg.write_u8(mark_type);
    msg.write_string(description);
}

// ════════════════════════════════════════════════════════════════════════════════
// 12. MARKET
// ════════════════════════════════════════════════════════════════════════════════

/// 0xF6 — Market enter (SERVER_MARKET_ENTER).
/// C++ sendMarketEnter: tier byte is CONDITIONAL on upgradeClassification > 0.
pub fn send_market_enter(
    msg: &mut OutputMessage,
    offers_count: u8,
    depot_items: &[(u16, bool, u8, u16)], // (item_id, has_tier, tier, count)
) {
    msg.write_u8(0xF6);
    msg.write_u8(offers_count);
    msg.write_u16(depot_items.len() as u16);
    for &(item_id, has_tier, tier, count) in depot_items {
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier); // Only written when upgradeClassification > 0
        }
        msg.write_u16(count);
    }
}

/// `DisconnectClient_t`: how the client treats the message of a 0x14.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DisconnectReason {
    Default = 0,
    /// Another session took over.
    Notice = 1,
    Outdated = 2,
}

/// 0x14 — the session ends with a message.
pub fn send_disconnect(msg: &mut OutputMessage, message: &str, reason: DisconnectReason) {
    msg.write_u8(0x14);
    msg.write_string(message);
    msg.write_u8(reason as u8);
}

/// 0xF7 — Market leave (SERVER_MARKET_LEAVE).
pub fn send_market_leave(msg: &mut OutputMessage) {
    msg.write_u8(0xF7);
}

/// 0xF8 — Market detail (SERVER_MARKET_DETAIL).
/// C++ sendMarketDetail: 26 string fields with item stats, then buy/sell transaction history.
pub fn send_market_detail(msg: &mut OutputMessage, item_id: u16, has_tier: bool, tier: u8) {
    msg.write_u8(0xF8);
    msg.write_u16(item_id);
    if has_tier {
        msg.write_u8(tier);
    }

    // Populate strings from ItemType data
    let it = crate::items::item_type::get_item_type(item_id);

    // Helper: write a string field (empty string = u16(0))
    macro_rules! write_field {
        ($val:expr) => {
            msg.write_string($val);
        };
        () => {
            msg.write_u16(0);
        }; // empty string
    }

    // 1: armor
    if let Some(it) = it.as_ref().filter(|i| i.armor > 0) {
        write_field!(&it.armor.to_string());
    } else {
        write_field!();
    }
    // 2: attack
    if let Some(it) = it.as_ref().filter(|i| i.attack > 0) {
        write_field!(&it.attack.to_string());
    } else {
        write_field!();
    }
    // 3: container capacity
    if let Some(it) = it.as_ref().filter(|i| i.max_items > 0) {
        write_field!(&it.max_items.to_string());
    } else {
        write_field!();
    }
    // 4: defense
    if let Some(it) = it.as_ref().filter(|i| i.defense > 0) {
        let extra = it.extra_defense;
        if extra != 0 {
            write_field!(&format!("{} {:+}", it.defense, extra));
        } else {
            write_field!(&it.defense.to_string());
        }
    } else {
        write_field!();
    }
    // 5: description
    if let Some(it) = it.as_ref().filter(|i| !i.description.is_empty()) {
        write_field!(&it.description);
    } else {
        write_field!();
    }
    // 6: expireTime (decay)
    if let Some(it) = it.as_ref().filter(|i| i.decay_time > 0) {
        write_field!(&format!("{} seconds", it.decay_time));
    } else {
        write_field!();
    }
    // 7: absorptions
    write_field!();
    // 8: minLevel
    if let Some(it) = it.as_ref().filter(|i| i.min_req_level > 0) {
        write_field!(&it.min_req_level.to_string());
    } else {
        write_field!();
    }
    // 9: minMagicLevel
    if let Some(it) = it.as_ref().filter(|i| i.min_req_magic_level > 0) {
        write_field!(&it.min_req_magic_level.to_string());
    } else {
        write_field!();
    }
    // 10: vocationString
    write_field!();
    // 11: runeSpellName
    if let Some(it) = it.as_ref().filter(|i| !i.rune_spell_name.is_empty()) {
        write_field!(&it.rune_spell_name);
    } else {
        write_field!();
    }
    // 12: skills (composite: skill modifiers, magic level, specialized magic, speed >> 1)
    // C++ Item::getDescriptions field 12 concatena: skills nao-zero, magicLevelPoints,
    // specializedMagicLevel por elemento, e speed dividida por 2 (HALF — match C++
    // Item::getWeaponName/skill display que mostra speed como pontos).
    {
        let mut parts: Vec<String> = Vec::new();
        if let Some(it) = it.as_ref() {
            // Skill modifiers from abilities (Fist, Club, Sword, Axe, Distance,
            // Shield, Fishing, CritChance, CritDmg, LifeLeechChance, LifeLeechAmt,
            // ManaLeechChance, ManaLeechAmt). Names alinhados ao C++ getSkillName().
            const SKILL_NAMES: [&str; 13] = [
                "fist fighting",
                "club fighting",
                "sword fighting",
                "axe fighting",
                "distance fighting",
                "shielding",
                "fishing",
                "critical hit chance",
                "critical hit damage",
                "life leech chance",
                "life leech amount",
                "mana leech chance",
                "mana leech amount",
            ];
            if let Some(ab) = it.abilities.as_ref() {
                for (i, &val) in ab.skills.iter().enumerate() {
                    if val != 0 {
                        parts.push(format!("{} {:+}", SKILL_NAMES[i], val));
                    }
                }
                // magicLevelPoints (stat[3] = Magic).
                let magic_level_points = ab.stats[3];
                if magic_level_points != 0 {
                    parts.push(format!("magic level {:+}", magic_level_points));
                }
                // specializedMagicLevel per combat type.
                const ELEMENT_NAMES: [&str; 14] = [
                    "physical", "energy", "earth", "fire", "undefined",
                    "lifedrain", "manadrain", "healing", "drown", "ice",
                    "holy", "death", "neutral", "agony",
                ];
                for (i, &val) in ab.specialized_magic_level.iter().enumerate() {
                    if val != 0 {
                        let name = ELEMENT_NAMES.get(i).copied().unwrap_or("unknown");
                        parts.push(format!("{} magic level {:+}", name, val));
                    }
                }
            }
            // Speed dividida por 2 (C++ HALF: speed >> 1).
            if it.speed != 0 {
                let half = it.speed / 2;
                if half != 0 {
                    parts.push(format!("speed {:+}", half));
                }
            }
        }
        if parts.is_empty() {
            write_field!();
        } else {
            write_field!(&parts.join(", "));
        }
    }
    // 13: charges
    if let Some(it) = it.as_ref().filter(|i| i.charges > 0) {
        write_field!(&it.charges.to_string());
    } else {
        write_field!();
    }
    // 14: weaponName
    if let Some(it) = it.as_ref().filter(|i| i.weapon_type > 0) {
        let wt = match it.weapon_type {
            1 => "sword",
            2 => "club",
            3 => "axe",
            4 => "shield",
            5 => "distance",
            6 => "wand",
            7 => "ammo",
            _ => "",
        };
        if !wt.is_empty() {
            write_field!(wt);
        } else {
            write_field!();
        }
    } else {
        write_field!();
    }
    // 15: weight
    if let Some(it) = it.as_ref().filter(|i| i.weight > 0) {
        let w = it.weight as f64 / 100.0;
        write_field!(&format!("{:.2} oz", w));
    } else {
        write_field!();
    }
    // 16: augments
    write_field!();
    // 17: imbuementSlots
    if let Some(it) = it.as_ref().filter(|i| i.imbuement_slots > 0) {
        write_field!(&it.imbuement_slots.to_string());
    } else {
        write_field!();
    }
    // 18-26: magicShield, cleave, reflection, perfectShot, upgradeClassification,
    //        elementalBond, mantra, imbuementEffect, tierDetail
    for _ in 0..9 {
        write_field!();
    }

    msg.write_u8(0x00); // no purchase transactions
    msg.write_u8(0x00); // no sale transactions
}

/// 0xF9 — Market browse (SERVER_MARKET_BROWSE).
/// C++ sendMarketBrowseItem: tier is CONDITIONAL on upgradeClassification > 0.
pub fn send_market_browse_item(
    msg: &mut OutputMessage,
    item_id: u16,
    has_tier: bool,
    tier: u8,
    buy_offers: &[(u32, u16, u16, u64, &str)],
    sell_offers: &[(u32, u16, u16, u64, &str)],
) {
    msg.write_u8(0xF9);
    msg.write_u8(0x03); // MARKETREQUEST_ITEM_BROWSE (C++ value = 3)
    msg.write_u16(item_id);
    if has_tier {
        msg.write_u8(tier); // Only when upgradeClassification > 0
    }

    msg.write_u32(buy_offers.len() as u32);
    for &(timestamp, counter, amount, price, name) in buy_offers {
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_string(name);
    }
    msg.write_u32(sell_offers.len() as u32);
    for &(timestamp, counter, amount, price, name) in sell_offers {
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_string(name);
    }
}

/// 0xF2 — Coin balance updating indicator (first of 2 packets).
/// C++ sendCoinBalance sends TWO separate packets: 0xF2 then 0xDF.
/// Caller must flush msg after this, then call send_coin_balance_data.
pub fn send_coin_balance_updating(msg: &mut OutputMessage) {
    msg.write_u8(0xF2);
    msg.write_u8(0x01);
}

/// 0xDF — Coin balance data (second of 2 packets).
/// C++ sendCoinBalance: second packet with actual coin values.
pub fn send_coin_balance_data(
    msg: &mut OutputMessage,
    normal: u32,
    transferable: u32,
    reserved_auction: u32,
) {
    msg.write_u8(0xDF);
    msg.write_u8(0x01);
    msg.write_u32(normal);
    msg.write_u32(transferable);
    msg.write_u32(reserved_auction);
}

/// 0xEE — RESOURCE_COIN_NORMAL (0x5A) and RESOURCE_COIN_TRANSFERRABLE (0x5B),
/// sent by C++ sendCoinBalance right after 0xDF.
pub fn send_coin_resources(msg: &mut OutputMessage, normal: u32, transferable: u32) {
    send_resource_balance(msg, 0x5A, u64::from(normal));
    send_resource_balance(msg, 0x5B, u64::from(transferable));
}

/// 0xF9 — Market accept offer (SERVER_MARKET_BROWSE para item).
/// C++ sendMarketAcceptOffer: envia confirmacao de oferta aceita.
pub fn send_market_accept_offer(
    msg: &mut OutputMessage,
    item_id: u16,
    tier: u8,
    has_tier: bool,
    is_buy: bool,
    timestamp: u32,
    counter: u16,
    amount: u16,
    price: u64,
    player_name: &str,
) {
    msg.write_u8(0xF9);
    msg.write_u8(0x03); // MARKETREQUEST_ITEM_BROWSE (C++ value = 3)
    msg.write_u16(item_id);
    if has_tier {
        msg.write_u8(tier);
    }
    if is_buy {
        msg.write_u32(1); // 1 buy offer
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_string(player_name);
        msg.write_u32(0); // 0 sell offers
    } else {
        msg.write_u32(0); // 0 buy offers
        msg.write_u32(1); // 1 sell offer
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_string(player_name);
    }
}

/// 0xF9 — Market browse own offers (SERVER_MARKET_BROWSE).
/// C++ sendMarketBrowseOwnOffers: lista de ofertas do player.
pub fn send_market_browse_own_offers(
    msg: &mut OutputMessage,
    buy_offers: &[(u32, u16, u16, bool, u8, u16, u64)], // (timestamp, counter, item_id, has_tier, tier, amount, price)
    sell_offers: &[(u32, u16, u16, bool, u8, u16, u64)],
) {
    msg.write_u8(0xF9);
    msg.write_u8(0x02); // MARKETREQUEST_OWN_OFFERS (C++ value = 2)
    msg.write_u32(buy_offers.len() as u32);
    for &(timestamp, counter, item_id, has_tier, tier, amount, price) in buy_offers {
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier);
        }
        msg.write_u16(amount);
        msg.write_u64(price);
    }
    msg.write_u32(sell_offers.len() as u32);
    for &(timestamp, counter, item_id, has_tier, tier, amount, price) in sell_offers {
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier);
        }
        msg.write_u16(amount);
        msg.write_u64(price);
    }
}

/// 0xF9 — Market cancel offer (SERVER_MARKET_BROWSE).
/// C++ sendMarketCancelOffer: confirmacao de oferta cancelada.
pub fn send_market_cancel_offer(
    msg: &mut OutputMessage,
    is_buy: bool,
    timestamp: u32,
    counter: u16,
    item_id: u16,
    has_tier: bool,
    tier: u8,
    amount: u16,
    price: u64,
) {
    msg.write_u8(0xF9);
    msg.write_u8(0x02); // MARKETREQUEST_OWN_OFFERS (C++ value = 2)
    if is_buy {
        msg.write_u32(1); // 1 buy offer
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier);
        }
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_u32(0); // 0 sell offers
    } else {
        msg.write_u32(0); // 0 buy offers
        msg.write_u32(1); // 1 sell offer
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier);
        }
        msg.write_u16(amount);
        msg.write_u64(price);
    }
}

/// 0xF9 — Market browse own history (SERVER_MARKET_BROWSE).
/// C++ sendMarketBrowseOwnHistory: historico de ofertas do player.
pub fn send_market_browse_own_history(
    msg: &mut OutputMessage,
    buy_history: &[(u32, u16, u16, bool, u8, u16, u64, u8)], // (timestamp, counter, item_id, has_tier, tier, amount, price, state)
    sell_history: &[(u32, u16, u16, bool, u8, u16, u64, u8)],
) {
    msg.write_u8(0xF9);
    msg.write_u8(0x01); // MARKETREQUEST_OWN_HISTORY (C++ value = 1)
    // C++ cap: min(size, 810 + max(0, 810 - other.size)). Total packet cap ~1620 entries
    // para evitar estourar o buffer do client. Se nao limitado, players com historico
    // grande recebem packet gigante e o client crasha.
    let buy_cap = buy_history.len().min(
        810 + (810usize).saturating_sub(sell_history.len()),
    );
    let sell_cap = sell_history.len().min(
        810 + (810usize).saturating_sub(buy_history.len()),
    );
    msg.write_u32(buy_cap as u32);
    for &(timestamp, counter, item_id, has_tier, tier, amount, price, state) in buy_history.iter().take(buy_cap) {
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier);
        }
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_u8(state);
    }
    msg.write_u32(sell_cap as u32);
    for &(timestamp, counter, item_id, has_tier, tier, amount, price, state) in sell_history.iter().take(sell_cap) {
        msg.write_u32(timestamp);
        msg.write_u16(counter);
        msg.write_u16(item_id);
        if has_tier {
            msg.write_u8(tier);
        }
        msg.write_u16(amount);
        msg.write_u64(price);
        msg.write_u8(state);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 13. CYCLOPEDIA / BESTIARY / BOSSTIARY
// ════════════════════════════════════════════════════════════════════════════════

/// 0xDA — Cyclopedia character info (SERVER_CYCLOPEDIA_CHARACTER_INFO_DATA).
pub fn send_cyclopedia_character_no_data(msg: &mut OutputMessage, info_type: u8, error_code: u8) {
    msg.write_u8(0xDA);
    msg.write_u8(info_type);
    msg.write_u8(error_code);
}

/// 0xDA — Base information.
pub fn send_cyclopedia_character_base_info(
    msg: &mut OutputMessage,
    name: &str,
    vocation: &str,
    level: u16,
    outfit: &Outfit,
    title: &str,
) {
    msg.write_u8(0xDA);
    msg.write_u8(0x00); // BASEINFORMATION
    msg.write_u8(0x00); // success
    msg.write_string(name);
    msg.write_string(vocation);
    msg.write_u16(level);
    add_outfit_no_mount(msg, outfit); // C++ AddOutfit(msg, outfit, false) — sem mount
    msg.write_u8(0x01);
    msg.write_string(title);
}

/// 0xD5 — Bestiary races (SERVER_BESTIARY_RACES).
/// C++ parseBestiarySendRaces: u16(race_count) + per race: string(className) + u16(total) + u16(unlocked).
pub fn send_bestiary_races(msg: &mut OutputMessage, races: &[(&str, u16, u16)]) {
    msg.write_u8(0xD5);
    msg.write_u16(races.len() as u16);
    for &(class_name, total_count, unlocked_count) in races {
        msg.write_string(class_name);
        msg.write_u16(total_count);
        msg.write_u16(unlocked_count);
    }
}

/// One creature of the 0xD6 list.
#[derive(Debug, Clone, Copy, Default)]
pub struct BestiaryOverviewEntry {
    pub race_id: u16,
    /// The player has beaten this creature's Echo Warden (15.30).
    pub leader_killed: bool,
    /// 0 = never killed, 1..4 = unlocked stages.
    pub progress: u8,
    pub occurrence: u8,
    pub animus_bonus: u16,
}

/// 0xD6 — Bestiary overview (SERVER_BESTIARY_OVERVIEW).
pub fn send_bestiary_overview(
    msg: &mut OutputMessage,
    class_name: &str,
    entries: &[BestiaryOverviewEntry],
    animus_points: u16,
) {
    msg.write_u8(0xD6);
    msg.write_string(class_name);
    msg.write_u16(entries.len() as u16);
    for entry in entries {
        msg.write_u16(entry.race_id);
        msg.write_u8(u8::from(entry.leader_killed));
        msg.write_u8(entry.progress);
        if entry.progress > 0 {
            msg.write_u8(entry.occurrence);
            msg.write_u8(0); // 15.30, meaning unknown; C++ sends 0
        }
        msg.write_u16(entry.animus_bonus);
    }
    msg.write_u16(animus_points);
}

/// 0xD9 — Bestiary entry changed (SERVER_BESTIARY_ENTRY_CHANGED).
pub fn send_bestiary_entry_changed(msg: &mut OutputMessage, race_id: u16) {
    msg.write_u8(0xD9);
    msg.write_u16(race_id);
}

#[derive(Debug, Clone, Default)]
pub struct BestiaryLootEntryData {
    pub item_id: u16,
    pub difficulty: u8,
    pub special_event: bool,
    pub name: Option<String>,
    pub has_stack: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BestiaryMonsterCoreStats {
    pub charm_points: u16,
    pub attack_mode: u8,
    pub health_max: u32,
    pub experience: u32,
    pub speed: u16,
    pub armor: u16,
    pub mitigation: f64,
}

#[derive(Debug, Clone, Default)]
pub struct BestiaryMonsterAdvancedStats {
    pub elements: Vec<(u8, u16)>,
    pub locations: Vec<String>,
}

/// 0xD7 — Bestiary monster data (SERVER_BESTIARY_MONSTER_DATA).
#[allow(clippy::too_many_arguments)]
pub fn send_bestiary_monster_data(
    msg: &mut OutputMessage,
    race_id: u16,
    class_name: &str,
    current_level: u8,
    animus_bonus: u16,
    animus_points: u16,
    kill_counter: u32,
    thresholds: (u16, u16, u16),
    leader_charm_points: u8,
    stars: u8,
    occurrence: u8,
    loot: &[BestiaryLootEntryData],
    core_stats: Option<&BestiaryMonsterCoreStats>,
    advanced_stats: Option<&BestiaryMonsterAdvancedStats>,
) {
    msg.write_u8(0xD7);
    msg.write_u16(race_id);
    msg.write_string(class_name);
    msg.write_u8(current_level);
    msg.write_u16(animus_bonus);
    msg.write_u16(animus_points);
    msg.write_u32(kill_counter);
    msg.write_u16(thresholds.0);
    msg.write_u16(thresholds.1);
    msg.write_u16(thresholds.2);
    // 15.30: charm points earned from this creature's Echo Warden, 0 = not beaten.
    msg.write_u8(leader_charm_points);
    msg.write_u8(stars);
    if current_level == 0 {
        return;
    }
    msg.write_u8(occurrence);
    msg.write_u8(loot.len().min(u8::MAX as usize) as u8);

    for entry in loot.iter().take(u8::MAX as usize) {
        msg.write_u16(entry.item_id);
        msg.write_u8(entry.difficulty);
        msg.write_u8(u8::from(entry.special_event));
        if let Some(name) = &entry.name {
            msg.write_string(name);
            msg.write_u8(u8::from(entry.has_stack));
        }
    }

    if current_level > 1 {
        let stats = core_stats.cloned().unwrap_or_default();
        msg.write_u16(stats.charm_points);
        msg.write_u8(stats.attack_mode);
        msg.write_u8(0x02);
        msg.write_u32(stats.health_max);
        msg.write_u32(stats.experience);
        msg.write_u16(stats.speed);
        msg.write_u16(stats.armor);
        add_double(msg, stats.mitigation, 4);
    }

    if current_level > 2 {
        let stats = advanced_stats.cloned().unwrap_or_default();
        msg.write_u8(stats.elements.len().min(u8::MAX as usize) as u8);
        for &(element, value) in stats.elements.iter().take(u8::MAX as usize) {
            msg.write_u8(element);
            msg.write_u16(value);
        }

        msg.write_u16(stats.locations.len().min(u16::MAX as usize) as u16);
        for location in stats.locations.iter().take(u16::MAX as usize) {
            msg.write_string(location);
        }
    }
}

/// 0xB9 — Refresh cyclopedia monster tracker (SERVER_BESTIARY_REFRESH_TRACKER).
pub fn send_refresh_monster_tracker(
    msg: &mut OutputMessage,
    is_boss: bool,
    monsters: &[(u16, u32, u16, u16, u16, bool)],
) {
    msg.write_u8(0xB9);
    msg.write_u8(if is_boss { 0x01 } else { 0x00 });
    msg.write_u8(monsters.len() as u8);
    for &(race_id, kills, stage1, stage2, stage3, completed) in monsters {
        msg.write_u16(race_id);
        msg.write_u32(kills);
        msg.write_u16(stage1);
        msg.write_u16(stage2);
        msg.write_u16(stage3);
        // C++ writes `completed ? 4 : 0` — Cipsoft client expects value 4, not 1.
        msg.write_u8(if completed { 4 } else { 0 });
    }
}

/// Kind of the charm a race already holds, as 0xD8 writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AssignedCharm {
    Major = 0,
    Minor = 2,
}

/// A race that can still take a charm (15.30 layout of the 0xD8 tail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharmRace {
    pub race_id: u16,
    /// The bestiary entry is not complete, so no major charm yet.
    pub only_minor: bool,
    pub assigned: Option<AssignedCharm>,
}

/// 0xD8 — Bestiary charms (SERVER_BESTIARY_CHARMS_DATA).
/// C++ first u64 = resetAllCharmsCost (NOT charm_points).
/// C++ per-charm format: u8(id) + u8(tier) + u8(hasRace) [+ u16(raceId) + u32(removeCost)]
/// After charms: u8(availableSlots) + u16(count) + the races that can take a charm.
pub fn send_bestiary_charms(
    msg: &mut OutputMessage,
    reset_all_charms_cost: u64,
    charms: &[(u8, u8, bool, u16, u32)], // (id, tier, has_race, race_id, remove_cost)
    available_slots: u8,
    finished_races: &[CharmRace],
) {
    msg.write_u8(0xD8);
    msg.write_u64(reset_all_charms_cost);
    msg.write_u8(charms.len() as u8);
    for &(id, tier, has_race, race_id, remove_cost) in charms {
        msg.write_u8(id);
        msg.write_u8(tier);
        if has_race {
            msg.write_u8(0x01);
            msg.write_u16(race_id);
            msg.write_u32(remove_cost);
        } else {
            msg.write_u8(0x00);
        }
    }
    msg.write_u8(available_slots);
    msg.write_u16(finished_races.len() as u16);
    for race in finished_races {
        msg.write_u16(race.race_id);
        msg.write_u8(u8::from(race.only_minor));
        match race.assigned {
            Some(charm) => {
                msg.write_u8(0x01);
                msg.write_u8(charm as u8);
            }
            None => msg.write_u8(0x00),
        }
    }
}

/// 0xE6 — Bosstiary entry changed (SERVER_BOSSTIARY_ENTRY_CHANGED).
/// C++ sendBosstiaryEntryChanged: opcode + u32 bossId.
pub fn send_bosstiary_entry_changed(msg: &mut OutputMessage, boss_id: u32) {
    msg.write_u8(0xE6);
    msg.write_u32(boss_id);
}

/// 0xBD — Bosstiary cooldown timer (SERVER_BOSSTIARY_COOLDOWN_TIMER).
pub fn send_bosstiary_cooldown_timer(msg: &mut OutputMessage, bosses: &[(u32, u64)]) {
    msg.write_u8(0xBD);
    msg.write_u16(bosses.len() as u16);
    for &(race_id, cooldown_secs) in bosses {
        msg.write_u32(race_id);
        msg.write_u64(cooldown_secs);
    }
}

/// 0xB1 — Highscores sem dados (SERVER_HIGHSCORES).
pub fn send_highscores_no_data(msg: &mut OutputMessage) {
    msg.write_u8(0xB1);
    msg.write_u8(0x01);
}

/// 0xB1 — Highscores com dados (SERVER_HIGHSCORES).
/// C++ sendHighscores: lista completa de highscores com vocations e categorias.
#[allow(clippy::too_many_arguments)]
pub fn send_highscores(
    msg: &mut OutputMessage,
    server_name: &str,
    vocations: &[(u32, &str)], // (base_id, name)
    selected_vocation: u32,
    categories: &[(u8, &str)], // (id, name)
    selected_category: u8,
    page: u16,
    pages: u16,
    characters: &[HighscoreCharacter],
    player_guid: u32,
    update_timer: u32,
) {
    msg.write_u8(0xB1);
    msg.write_u8(0x00); // all data available

    msg.write_u8(1); // world count
    msg.write_string(server_name);
    msg.write_string(server_name); // selected world

    msg.write_u8(0); // world category
    msg.write_u8(0); // battle eye type

    // Vocations: "all" + lista real
    msg.write_u8((vocations.len() + 1) as u8);
    msg.write_u32(0xFFFFFFFF); // all vocations
    msg.write_string("(all)");
    for &(base_id, name) in vocations {
        msg.write_u32(base_id);
        msg.write_string(name);
    }
    msg.write_u32(selected_vocation);

    // Categories
    msg.write_u8(categories.len() as u8);
    for &(id, name) in categories {
        msg.write_u8(id);
        msg.write_string(name);
    }
    msg.write_u8(selected_category);

    // Page
    msg.write_u16(page);
    msg.write_u16(pages);

    // Characters
    msg.write_u8(characters.len() as u8);
    for ch in characters {
        msg.write_u32(ch.rank);
        msg.write_string(&ch.name);
        msg.write_string(&ch.loyalty_title);
        msg.write_u8(ch.vocation);
        msg.write_string(server_name);
        msg.write_u16(ch.level);
        msg.write_u8(if ch.id == player_guid { 0x01 } else { 0x00 });
        msg.write_u64(ch.points);
    }

    msg.write_u8(0xFF);
    msg.write_u8(0);
    msg.write_u8(1);
    msg.write_u32(update_timer);
}

/// Dados de um character no highscore.
pub struct HighscoreCharacter {
    pub rank: u32,
    pub name: String,
    pub loyalty_title: String,
    pub vocation: u8,
    pub level: u16,
    pub id: u32,
    pub points: u64,
}

/// 0xBA — Soul seals window (SERVER_SOUL_SEALS_WINDOW).
pub fn send_soul_seals_window(msg: &mut OutputMessage, mastered_races: &[u16]) {
    msg.write_u8(0xBA);
    msg.write_u16(mastered_races.len() as u16);
    for &race_id in mastered_races {
        msg.write_u16(race_id);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 14. PREY
// ════════════════════════════════════════════════════════════════════════════════

/// 0xE7 — Prey time left (SERVER_SEND_PREY_TIME_LEFT).
pub fn send_prey_time_left(msg: &mut OutputMessage, slot: u8, bonus_time: u16) {
    msg.write_u8(0xE7);
    msg.write_u8(slot);
    msg.write_u16(bonus_time);
}

/// 0xE9 — Prey prices (SERVER_SEND_PREY_REROLL_PRICE).
pub fn send_prey_prices(
    msg: &mut OutputMessage,
    reroll_price: u32,
    bonus_reroll: u8,
    selection_list: u8,
) {
    msg.write_u8(0xE9);
    msg.write_u32(reroll_price);
    msg.write_u8(bonus_reroll);
    msg.write_u8(selection_list);
}

// ════════════════════════════════════════════════════════════════════════════════
// 15. FORGE
// ════════════════════════════════════════════════════════════════════════════════

/// The dust limit as the 15.30 client reads it: how many upgrades of 20 were
/// bought on top of the initial 100. The other forge settings left the packet.
pub fn forge_dust_level_byte(dust_limit: u64) -> u8 {
    (dust_limit.saturating_sub(100) / 20).min(225) as u8
}

/// 0x86 — Forging data (SERVER_FORGING_DATA).
/// C++ sendForgingData: classifications + core prices + convergence prices + dust limit level.
pub fn send_forging_data(msg: &mut OutputMessage, dust_limit: u64) {
    msg.write_u8(0x86);
    msg.write_u8(0); // classifications count (0 = no tiers)
                     // Exalted core table per tier
    msg.write_u8(0); // core prices count
                     // Convergence fusion prices per tier
    msg.write_u8(0); // convergence fusion prices count
                     // Convergence transfer prices per tier
    msg.write_u8(0); // convergence transfer prices count
    msg.write_u8(forge_dust_level_byte(dust_limit));
}

/// 0x87 — Open forge (SERVER_TRAPPERS).
/// C++ sendOpenForge: fusion + convergence_fusion(u16) + transfer(u8) + convergence_transfer(u8) + dust.
///
/// Payload structures:
///
/// - `fusion_items`: `(item_id, tier, count)` — uniformemente group_size=1 (C++).
///
/// - `convergence_fusion_groups`: lista de grupos (1 por slot equipavel). Cada
///   grupo e um `Vec<(item_id, tier, count)>`. Wire: count(u8) + entries.
///
/// - `transfer_donors`: doadores de tier (donor por item_id). Cada um:
///   `(item_id, donor_tiers, receive_items)` onde:
///     * `donor_tiers: Vec<(tier, count)>` — todos os tiers do donor (item_id repetido)
///     * `receive_items: Vec<(item_id, count)>` — items receivers compativeis
///   Wire: u8 transfer_count, depois por donor: u16 item_id, u16 donor_tiers.len(),
///   por tier: (u16 item_id, u8 tier, u16 count); u16 receivers.len(), por receiver:
///   (u16 item_id, u16 count).
///
/// - `convergence_transfer_groups`: lista de grupos (1 por classification). Cada grupo:
///   `(donors, receivers)` com `donors: Vec<(item_id, tier, count)>` (tier >= 1) e
///   `receivers: Vec<(item_id, count)>` (tier == 0). Wire: u8 group_count, por grupo:
///   u16 donors.len(), donors entries (u16+u8+u16); u16 receivers.len(), receivers
///   (u16+u16).
pub fn send_open_forge(
    msg: &mut OutputMessage,
    fusion_items: &[(u16, u8, u16)],
    convergence_fusion_groups: &[Vec<(u16, u8, u16)>],
    transfer_donors: &[(u16, Vec<(u8, u16)>, Vec<(u16, u16)>)],
    convergence_transfer_groups: &[(Vec<(u16, u8, u16)>, Vec<(u16, u16)>)],
    dust_limit: u64,
) {
    msg.write_u8(0x87);
    msg.write_u16(fusion_items.len() as u16);
    for &(item_id, tier, count) in fusion_items {
        msg.write_u8(0x01); // group size (C++ hardcoded 0x01)
        msg.write_u16(item_id);
        msg.write_u8(tier);
        msg.write_u16(count);
    }

    // Convergence fusion: u16 group count, depois por grupo (u8 entry count + entries).
    msg.write_u16(convergence_fusion_groups.len() as u16);
    for group in convergence_fusion_groups {
        msg.write_u8(group.len() as u8);
        for &(item_id, tier, count) in group {
            msg.write_u16(item_id);
            msg.write_u8(tier);
            msg.write_u16(count);
        }
    }

    // Transfer donors: u8 count, depois por donor.
    msg.write_u8(transfer_donors.len() as u8);
    for (donor_item_id, donor_tiers, receive_items) in transfer_donors {
        msg.write_u16(donor_tiers.len() as u16);
        for &(tier, count) in donor_tiers {
            msg.write_u16(*donor_item_id);
            msg.write_u8(tier);
            msg.write_u16(count);
        }
        msg.write_u16(receive_items.len() as u16);
        for &(receive_item_id, receive_count) in receive_items {
            msg.write_u16(receive_item_id);
            msg.write_u16(receive_count);
        }
    }

    // Convergence transfer: u8 group count, depois por grupo (donors + receivers).
    msg.write_u8(convergence_transfer_groups.len() as u8);
    for (donors, receivers) in convergence_transfer_groups {
        msg.write_u16(donors.len() as u16);
        for &(item_id, tier, count) in donors {
            msg.write_u16(item_id);
            msg.write_u8(tier);
            msg.write_u16(count);
        }
        msg.write_u16(receivers.len() as u16);
        for &(item_id, count) in receivers {
            msg.write_u16(item_id);
            msg.write_u16(count);
        }
    }

    msg.write_u8(forge_dust_level_byte(dust_limit));
}

/// 0x88 — Forge history (SERVER_BROWSE_FORGE_HISTORY).
pub fn send_forge_history(
    msg: &mut OutputMessage,
    current_page: u16,
    last_page: u16,
    entries: &[(u32, u8, &str, u8)],
) {
    msg.write_u8(0x88);
    msg.write_u16(current_page);
    msg.write_u16(last_page);
    msg.write_u8(entries.len() as u8);
    for &(created_at, action, description, bonus) in entries {
        msg.write_u32(created_at);
        msg.write_u8(action);
        msg.write_string(description);
        // C++: (history.bonus >= 1 && history.bonus < 8) ? 0x01 : 0x00
        msg.write_u8(if bonus >= 1 && bonus < 8 { 0x01 } else { 0x00 });
    }
}

/// 0x89 — Close forge window (SERVER_CLOSE_FORGE_WINDOW).
pub fn send_close_forge_window(msg: &mut OutputMessage) {
    msg.write_u8(0x89);
}

/// 0x8A — Forge result (SERVER_FORGE_RESULT).
/// C++ sendForgeResult: convergence+fusion swap, transfer bonus override, conditional extra bytes.
/// action: 0=fusion, 1=transfer
/// bonus type 2 = extra core_count byte; bonus 4-8 = extra item_id(u16)+tier(u8)
pub fn send_forge_result(
    msg: &mut OutputMessage,
    action: u8,
    convergence: bool,
    success: bool,
    left_item: u16,
    left_tier: u8,
    right_item: u16,
    right_tier: u8,
    bonus: u8,
    core_count: u8, // only used when bonus == 2
) {
    msg.write_u8(0x8A);
    msg.write_u8(action);

    // C++: if convergence && action == FUSION → std::swap(leftItemId, rightItemId)
    // and force success = true. Crucially, ONLY the IDs are swapped — tiers
    // remain in their original positions (leftTier stays at the "left" slot,
    // rightTier stays at the "right" slot).
    //
    // BUG FIX (sessao audit): the previous Rust impl swapped both id and tier,
    // producing (origRight_id, origRight_tier) / (origLeft_id, origLeft_tier).
    // Correct C++ output is (origRight_id, origLeft_tier) / (origLeft_id, origRight_tier).
    let is_fusion = action == 0;
    let (final_left, final_right, final_success) = if convergence && is_fusion {
        (right_item, left_item, true) // IDs swapped, success forced
    } else {
        (left_item, right_item, success)
    };
    // Tiers ALWAYS keep their positions (left_tier first, right_tier second).
    let final_left_tier = left_tier;
    let final_right_tier = right_tier;

    msg.write_u8(if convergence { 0x01 } else { 0x00 });
    msg.write_u8(if final_success { 0x01 } else { 0x00 });
    msg.write_u16(final_left);
    msg.write_u8(final_left_tier);
    msg.write_u16(final_right);
    msg.write_u8(final_right_tier);

    if is_fusion {
        // C++: write actual bonus, with optional extra data
        msg.write_u8(bonus);
        if bonus == 2 {
            msg.write_u8(core_count);
        } else if bonus >= 4 && bonus <= 8 {
            // C++ writes leftItemId + leftTier (post-swap leftItemId, original leftTier)
            msg.write_u16(final_left);
            msg.write_u8(final_left_tier);
        }
    } else {
        // C++: for transfer, always write bonus = 0x00
        msg.write_u8(0x00);
    }
}

/// Forge error: envia dialog de erro + fecha janela do forge.
/// C++ sendForgeError: chama sendMessageDialog + closeForgeWindow.
pub fn send_forge_error(msg: &mut OutputMessage, error_message: &str) {
    send_message_dialog(msg, error_message);
    send_close_forge_window(msg);
}

// ════════════════════════════════════════════════════════════════════════════════
// 16. IMBUEMENT
// ════════════════════════════════════════════════════════════════════════════════

/// 0xEB — Open imbuement window (SERVER_SEND_IMBUEMENT_WINDOW).
/// C++ openImbuementWindow: 3 sub-types with different byte layouts.
pub fn send_imbuement_window(
    msg: &mut OutputMessage,
    window_type: u8, // 0=choice, 1=select_item, 2=scroll
    item_id: u16,
    has_tier: bool,
    tier: u8,
    slots: u8,
) {
    msg.write_u8(0xEB);
    msg.write_u8(window_type);
    msg.write_u8(0x00); // unknown byte

    match window_type {
        0 => {
            // IMBUEMENT_WINDOW_CHOICE: C++ writes u16(0) + u32(0)
            msg.write_u16(0x00);
            msg.write_u32(0x00);
        }
        1 => {
            // IMBUEMENT_WINDOW_SELECT_ITEM: full item + slots + imbuements + needs
            msg.write_u16(item_id);
            if has_tier {
                msg.write_u8(tier);
            }
            msg.write_u8(slots);
            for _ in 0..slots {
                msg.write_u8(0x00); // slot empty
            }
            msg.write_u16(0); // available imbuements count
            msg.write_u32(0); // needed items count
        }
        2 => {
            // IMBUEMENT_WINDOW_SCROLL: C++ writes u8(0) + u8(0) + imbuements + needs
            msg.write_u8(0x00);
            msg.write_u8(0x00);
            msg.write_u16(0); // available imbuements count
            msg.write_u32(0); // needed items count
        }
        _ => {
            // Fallback: same as choice
            msg.write_u16(0x00);
            msg.write_u32(0x00);
        }
    }
}

/// 0xEC — Close imbuement window (SERVER_SEND_CLOSE_IMBUEMENT_WINDOW).
pub fn send_close_imbuement_window(msg: &mut OutputMessage) {
    msg.write_u8(0xEC);
}

/// 0xED — Imbuement result (SERVER_SEND_ERROR).
pub fn send_imbuement_result(msg: &mut OutputMessage, message: &str) {
    msg.write_u8(0xED);
    msg.write_u8(0x01);
    msg.write_string(message);
}

/// 0xED — Message dialog (generico).
pub fn send_message_dialog(msg: &mut OutputMessage, message: &str) {
    msg.write_u8(0xED);
    msg.write_u8(0x14);
    msg.write_string(message);
}

/// 0x5D — Inventory imbuement durations (SERVER_IMBUEMENT_DURATIONS).
/// C++ ProtocolGame::sendInventoryImbuements (protocolgame.cpp:9651).
///
/// Format (verified against C++ AddItem for items with classification):
/// - opcode (u8): 0x5D
/// - itemCount (u8) — NOT u16!
/// - For each item:
///   - equipSlot (u8)
///   - AddItem(msg, item) — writes itemId (u16) + tier (u8) when upgrade_classification > 0
///   - imbuementSlotsCount (u8)
///   - For each slot:
///     - has_imbuement (u8): 0 = empty, 1 = active
///     - if active:
///       - imbuementName (string: u16 length + bytes)
///       - iconId (u16)
///       - duration (u32)  — seconds remaining
///       - state (u8): 0 = paused, 1 = decaying
///
/// BUG FIX (sessao audit): antigamente escrevia apenas write_u16(item_id) sem tier,
/// causando desync de protocolo para items classified (tier > 0). Agora aceita
/// `&Item` real e delega a `add_item_with_item` que já trata todos os flags
/// (stackable, fluid, podium, **upgradeable/tier**, expire, wearout, wrap kit).
pub fn send_inventory_imbuements(
    msg: &mut OutputMessage,
    items: &[(u8, &crate::items::item::Item, Vec<Option<(String, u16, u32, bool)>>)],
) {
    msg.write_u8(0x5D);
    msg.write_u8(items.len() as u8);
    for (equip_slot, item, imbu_slots) in items {
        msg.write_u8(*equip_slot);
        // C++ AddItem(msg, item) — writes id (u16) + tier (u8) if classification > 0,
        // plus stackable/fluid/podium/expire/wearout/wrapkit fields when applicable.
        add_item_with_item(msg, item);
        msg.write_u8(imbu_slots.len() as u8);
        for imbu in imbu_slots {
            match imbu {
                Some((name, icon_id, duration, decaying)) => {
                    msg.write_u8(0x01);
                    msg.write_string(name);
                    msg.write_u16(*icon_id);
                    msg.write_u32(*duration);
                    msg.write_u8(if *decaying { 1 } else { 0 });
                }
                None => {
                    msg.write_u8(0x00);
                }
            }
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 17. DEPOT SEARCH / STASH / LOOT
// ════════════════════════════════════════════════════════════════════════════════

/// 0x94 — Depot search items (SERVER_PLAYER_HELPERS).
/// C++ sendDepotItems: tier only written if tier > 0, AND writes tier - 1.
pub fn send_depot_items(msg: &mut OutputMessage, count: u16, items: &[(u16, u8, u16)]) {
    msg.write_u8(0x94);
    msg.write_u16(count); // C++ passes count separately (may differ from items.len())
    for &(item_id, tier, item_count) in items {
        msg.write_u16(item_id);
        if tier > 0 {
            msg.write_u8(tier - 1); // C++ writes tier - 1
        }
        msg.write_u16(item_count);
    }
}

/// 0x9A — Close depot search.
pub fn send_close_depot_search(msg: &mut OutputMessage) {
    msg.write_u8(0x9A);
}

/// 0x99 — Depot search result detail (SERVER_DEPOT_SEARCH_RESULT_DETAIL).
/// C++ sendDepotSearchResultDetail: detalhes de item encontrado no depot.
pub fn send_depot_search_result_detail(
    msg: &mut OutputMessage,
    item_id: u16,
    has_tier: bool,
    tier: u8,
    depot_count: u32,
    depot_items: &[crate::items::item::Item],
    inbox_count: u32,
    inbox_items: &[crate::items::item::Item],
    stash_count: u32,
) {
    msg.write_u8(0x99);
    msg.write_u16(item_id);
    if has_tier {
        msg.write_u8(tier);
    }
    // Depot items
    msg.write_u32(depot_count);
    msg.write_u8(depot_items.len().min(255) as u8);
    for item in depot_items.iter().take(255) {
        add_item_with_item(msg, item);
    }
    // Inbox items
    msg.write_u32(inbox_count);
    msg.write_u8(inbox_items.len().min(255) as u8);
    for item in inbox_items.iter().take(255) {
        add_item_with_item(msg, item);
    }
    // Stash
    msg.write_u8(if stash_count > 0 { 0x01 } else { 0x00 });
    if stash_count > 0 {
        msg.write_u16(item_id);
        msg.write_u32(stash_count);
    }
}

/// 0x29 — Supply stash (SERVER_SUPPLY_STASH).
pub fn send_open_stash(msg: &mut OutputMessage, items: &[(u16, u32)]) {
    msg.write_u8(0x29);
    msg.write_u16(items.len() as u16);
    for &(item_id, count) in items {
        msg.write_u16(item_id);
        msg.write_u32(count);
    }
}

/// 0x2A — Special containers available (SERVER_SPECIAL_CONTAINER).
pub fn send_special_containers_available(msg: &mut OutputMessage, stash: bool, market: bool) {
    msg.write_u8(0x2A);
    msg.write_u8(if stash { 0x01 } else { 0x00 });
    msg.write_u8(if market { 0x01 } else { 0x00 });
}

/// 0xC0 — Loot containers (SERVER_LOOT_CONTAINERS).
pub fn send_loot_containers(
    msg: &mut OutputMessage,
    fallback_to_main: bool,
    containers: &[(u8, u16, u16)],
) {
    msg.write_u8(0xC0);
    msg.write_u8(if fallback_to_main { 0x01 } else { 0x00 });
    msg.write_u8(containers.len() as u8);
    for &(category, loot_cid, obtain_cid) in containers {
        msg.write_u8(category);
        msg.write_u16(loot_cid);
        msg.write_u16(obtain_cid);
    }
}

/// 0xCF — Loot stats (SERVER_SEND_UPDATE_LOOT_TRACKER).
/// C++ ProtocolGame::sendLootStats clona o Item, ajusta count e usa AddItem(msg, item)
/// — preserva count de stackables (gold piles, etc.). Antes existia uma variante
/// `send_loot_stats(item_id, name)` que escrevia count=0 (footgun) — removida.
pub fn send_loot_stats(msg: &mut OutputMessage, item: &crate::items::item::Item, name: &str) {
    msg.write_u8(0xCF);
    add_item_with_item(msg, item);
    msg.write_string(name);
}

/// 0xD1 — Kill tracker (SERVER_KILL_TRACKER).
///
/// `corpse_items`: lista `(item_id, count)` — count e usado para stackables
/// (C++ AddItem(msg, id, count) ou clone+setItemCount). Antes a assinatura
/// recebia somente `&[u16]` e usava `add_item` (count=0) o que enviava 0
/// para items stackable e quebrava display no client.
pub fn send_kill_tracker(
    msg: &mut OutputMessage,
    name: &str,
    outfit: &Outfit,
    corpse_items: &[(u16, u8)],
) {
    msg.write_u8(0xD1);
    msg.write_string(name);
    // C++ kill tracker uses truncated outfit: lookType + head/body/legs/feet/addons (NO mount)
    let look_type = if outfit.look_type != 0 {
        outfit.look_type
    } else {
        21
    };
    msg.write_u16(look_type);
    msg.write_u8(if outfit.look_type != 0 {
        outfit.look_head
    } else {
        0
    });
    msg.write_u8(if outfit.look_type != 0 {
        outfit.look_body
    } else {
        0
    });
    msg.write_u8(if outfit.look_type != 0 {
        outfit.look_legs
    } else {
        0
    });
    msg.write_u8(if outfit.look_type != 0 {
        outfit.look_feet
    } else {
        0
    });
    msg.write_u8(if outfit.look_type != 0 {
        outfit.look_addons
    } else {
        0
    });
    msg.write_u8(corpse_items.len() as u8);
    for &(item_id, count) in corpse_items {
        add_item_with_count(msg, item_id, count, 0);
    }
}

/// 0xCE — Supply tracker update (SERVER_SEND_UPDATE_SUPPLY_TRACKER).
pub fn send_update_supply_tracker(msg: &mut OutputMessage, item_id: u16) {
    msg.write_u8(0xCE);
    msg.write_u16(item_id);
}

/// 0xCC — Impact tracker (SERVER_SEND_UPDATE_IMPACT_TRACKER).
pub fn send_update_impact_tracker(
    msg: &mut OutputMessage,
    analyzer_type: u8,
    amount: u32,
    element: Option<u8>,
) {
    msg.write_u8(0xCC);
    msg.write_u8(analyzer_type);
    msg.write_u32(amount);
    if let Some(el) = element {
        msg.write_u8(el);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 18. MISC (Outfit, Wheel, House, Bless, Screenshot, Bounty Task, etc)
// ════════════════════════════════════════════════════════════════════════════════

/// 0xC8 — Outfit window (SERVER_CHOOSE_OUTFIT).
pub fn send_outfit_window(
    msg: &mut OutputMessage,
    current: &Outfit,
    familiar: u16,
    outfits: &[(u16, &str, u8, u8)],
    mounts: &[(u16, &str, u8)],
    familiars: &[(u16, &str, u8)],
    is_mounted: bool,
    random_mount: bool,
) {
    msg.write_u8(0xC8);
    add_outfit(msg, current);
    // C++ explicitly writes mount colors when lookMount == 0 (add_outfit skips them)
    if current.look_mount == 0 {
        msg.write_u8(0); // mount head
        msg.write_u8(0); // mount body
        msg.write_u8(0); // mount legs
        msg.write_u8(0); // mount feet
    }
    msg.write_u16(familiar);

    msg.write_u16(outfits.len() as u16);
    for &(look_type, name, addons, mode) in outfits {
        msg.write_u16(look_type);
        msg.write_string(name);
        msg.write_u8(addons);
        msg.write_u8(mode);
        // C++ store outfits (mode 0x01) write an extra u32(0)
        if mode == 0x01 {
            msg.write_u32(0);
        }
    }

    msg.write_u16(mounts.len() as u16);
    for &(client_id, name, mode) in mounts {
        msg.write_u16(client_id);
        msg.write_string(name);
        msg.write_u8(mode);
        // C++ store mounts (mode 0x01) write an extra u32(0)
        if mode == 0x01 {
            msg.write_u32(0);
        }
    }

    msg.write_u16(familiars.len() as u16);
    for &(look_type, name, flag) in familiars {
        msg.write_u16(look_type);
        msg.write_string(name);
        msg.write_u8(flag);
    }

    msg.write_u8(0x00); // SelectOutfit type
    msg.write_u8(if is_mounted { 0x01 } else { 0x00 });
    msg.write_u8(if random_mount { 0x01 } else { 0x00 });
}

/// 0x82 — World light (SERVER_WORLD_LIGHT).
pub fn send_world_light(msg: &mut OutputMessage, level: u8, color: u8) {
    msg.write_u8(0x82);
    msg.write_u8(level);
    msg.write_u8(color);
}

/// 0xEF — Tibia time (SERVER_TIBIA_TIME).
pub fn send_tibia_time(msg: &mut OutputMessage, hours: u8, minutes: u8) {
    msg.write_u8(0xEF);
    msg.write_u8(hours);
    msg.write_u8(minutes);
}

/// 0xA9 — Resting area status (SERVER_SEND_RESTING_AREA_STATE).
pub fn send_resting_status(
    msg: &mut OutputMessage,
    protection: bool,
    daily_streak: bool,
    description: &str,
) {
    msg.write_u8(0xA9);
    msg.write_u8(if protection { 0x01 } else { 0x00 });
    msg.write_u8(if daily_streak { 0x01 } else { 0x00 });
    msg.write_string(description);
}

/// 0x9B — Blessing window (SERVER_SEND_BLESS_DIALOG).
/// C++ sendBlessingWindow: blessings + promotion + reduction percentages + skull/aol + trailing zero.
pub fn send_blessing_window(
    msg: &mut OutputMessage,
    blessings: &[(u16, u8, u8)],
    is_promoted: bool,
    has_skull: bool,
    using_aol: bool,
) {
    msg.write_u8(0x9B);
    msg.write_u8(blessings.len() as u8);
    for &(id, count, bought) in blessings {
        msg.write_u16(id);
        msg.write_u8(count);
        msg.write_u8(bought);
    }
    // Trailing block required by client (C++ protocolgame.cpp:4757)
    msg.write_u8(if is_promoted { 0x01 } else { 0x00 }); // isPromoted
    msg.write_u8(30); // promotion reduction percent
                      // Loss reduction percentages (simplified defaults)
    let bless_count = blessings.iter().filter(|(_, count, _)| *count > 0).count() as u8;
    let min_reduction = if bless_count >= 5 {
        100
    } else {
        bless_count * 8
    };
    msg.write_u8(min_reduction); // min reduction %
    msg.write_u8(0); // max PvP loss %
    msg.write_u8(min_reduction); // min reduction 2
                                 // Equipment loss
    let equip_loss = if has_skull && !using_aol { 100 } else { 0 };
    msg.write_u8(equip_loss); // equipment loss 1
    msg.write_u8(equip_loss); // equipment loss 2
    msg.write_u8(if has_skull { 0x01 } else { 0x00 }); // has skull
    msg.write_u8(if using_aol { 0x01 } else { 0x00 }); // using aol
    msg.write_u8(0x00); // trailing zero
}

/// 0x96 — Text window / edit text (SERVER_EDIT_TEXT).
pub fn send_text_window(
    msg: &mut OutputMessage,
    window_id: u32,
    item_id: u16,
    max_len: u16,
    text: &str,
    writer: &str,
    date: &str,
) {
    msg.write_u8(0x96);
    msg.write_u32(window_id);
    add_item(msg, item_id);
    msg.write_u16(max_len);
    msg.write_string(text);
    msg.write_string(writer);
    msg.write_u8(0x00); // showTraded (novo protocolo)
    msg.write_string(date);
}

/// 0x97 — House window / edit list (SERVER_EDIT_LIST).
pub fn send_house_window(msg: &mut OutputMessage, window_id: u32, text: &str) {
    msg.write_u8(0x97);
    msg.write_u8(0x00);
    msg.write_u32(window_id);
    msg.write_string(text);
}

/// 0x76 — Item inspection (SERVER_ITEM_INSPECTION).
/// C++ sendItemInspection: u8 opcode + u8 0 + u8 type + u32 player_id + u8 1 + string name + AddItem + u8 0 + descriptions.
pub fn send_item_inspection(
    msg: &mut OutputMessage,
    player_id: u32,
    inspection_type: u8,
    item_name: &str,
    item_id: u16,
    descriptions: &[(&str, &str)],
) {
    msg.write_u8(0x76);
    msg.write_u8(0x00); // unknown
    msg.write_u8(inspection_type); // 0=normal, 1=cyclopedia, 2=proficiency
    msg.write_u32(player_id); // creature ID (MISSING before!)
    msg.write_u8(0x01); // item count
    msg.write_string(item_name); // item name
    add_item(msg, item_id);
    msg.write_u8(0x00); // unknown
    msg.write_u8(descriptions.len() as u8);
    for (key, value) in descriptions {
        msg.write_string(key);
        msg.write_string(value);
    }
}

/// 0x1D — Ping back (SERVER_PING_BACK).
pub fn send_ping(msg: &mut OutputMessage) {
    msg.write_u8(0x1D);
}

/// 0x1E — Ping (SERVER_PING).
pub fn send_ping_back(msg: &mut OutputMessage) {
    msg.write_u8(0x1E);
}

/// 0x5B — Task board data (SERVER_TASK_BOARD).
pub fn send_task_board_data(msg: &mut OutputMessage, sub_type: u8, data: &[u8]) {
    msg.write_u8(0x5B);
    msg.write_u8(sub_type);
    for &b in data {
        msg.write_u8(b);
    }
}

/// 0x5C — Weapon proficiency experience (SERVER_WEAPON_PROFICIENCY_EXPERIENCE).
pub fn send_weapon_proficiency_experience(msg: &mut OutputMessage, item_id: u16, experience: u32) {
    msg.write_u8(0x5C);
    msg.write_u16(item_id);
    msg.write_u32(experience);
    msg.write_u8(0x00);
}

/// 0xC4 — Weapon proficiency info (SERVER_WEAPON_PROFICIENCY_INFO).
pub fn send_weapon_proficiency_info(
    msg: &mut OutputMessage,
    item_id: u16,
    experience: u32,
    perks: &[(u8, u8)],
    shaped: &[ShapedSlot],
) {
    msg.write_u8(0xC4);
    msg.write_u16(item_id);
    msg.write_u32(experience);
    msg.write_u8(perks.len() as u8);
    for &(level, position) in perks {
        msg.write_u8(level.saturating_sub(1));
        msg.write_u8(position.saturating_sub(1));
    }
    // 15.30: the slots changed with "Perk Shaping".
    msg.write_u8(shaped.len() as u8);
    for slot in shaped {
        msg.write_u8(slot.level.saturating_sub(1));
        msg.write_u8(slot.position.saturating_sub(1));
        msg.write_u16(slot.perk);
        msg.write_u8(slot.rank);
    }
}

/// 0xBB — The perks offered by a reshape (15.30). `slot` is the slot being
/// reshaped; every offer is shown at the rank it already has.
pub fn send_weapon_proficiency_reshape_offers(
    msg: &mut OutputMessage,
    item_id: u16,
    slot: &ShapedSlot,
    offers: &[u16],
) {
    msg.write_u8(0xBB);
    msg.write_u16(item_id);
    msg.write_u8(slot.level.saturating_sub(1));
    msg.write_u8(slot.position.saturating_sub(1));
    msg.write_u8(offers.len() as u8);
    for &perk in offers {
        msg.write_u16(perk);
        msg.write_u8(slot.rank);
    }
}

/// 0x75 — Screenshot and banner (SERVER_SCREENSHOT_AND_BANNER).
pub fn send_screenshot_and_banner(msg: &mut OutputMessage, banner_type: u8, data: &[u8]) {
    msg.write_u8(0x75);
    msg.write_u8(banner_type);
    for &b in data {
        msg.write_u8(b);
    }
}

/// 0xC1 — Monk status: harmony (SERVER_MONK_STATUS sub 0).
pub fn send_harmony_protocol(msg: &mut OutputMessage, value: u8) {
    msg.write_u8(0xC1);
    msg.write_u8(0x00);
    msg.write_u8(value);
}

/// 0xC1 — Monk status: serene (SERVER_MONK_STATUS sub 1).
pub fn send_serene_protocol(msg: &mut OutputMessage, is_serene: bool) {
    msg.write_u8(0xC1);
    msg.write_u8(0x01);
    msg.write_u8(if is_serene { 0x01 } else { 0x00 });
}

/// 0xC1 — Active stances (SERVER_MONK_STATUS sub 2, 15.25).
/// Always the complete set of highlighted spell ids; an empty list clears it.
pub fn send_stance_protocol(msg: &mut OutputMessage, spell_ids: &[u16]) {
    msg.write_u8(0xC1);
    msg.write_u8(0x02);
    msg.write_u8(spell_ids.len() as u8);
    for &spell_id in spell_ids {
        msg.write_u16(spell_id);
    }
}

/// 0xC6 — Houses info (SERVER_CYCLOPEDIA_HOUSES_INFO).
/// C++ sendHousesInfo: house_client_id, account_house_count, house list.
pub fn send_houses_info(
    msg: &mut OutputMessage,
    house_client_id: u32,
    account_house_count: u8,
    house_ids: &[u32],
) {
    msg.write_u8(0xC6);
    msg.write_u32(house_client_id);
    msg.write_u8(0x00); // unknown
    msg.write_u8(account_house_count); // C++: accountHouseCount
    msg.write_u8(0x00); // unknown
    msg.write_u8(3);
    msg.write_u8(3);
    msg.write_u8(0x01);
    msg.write_u8(0x01);
    msg.write_u32(house_client_id);
    msg.write_u16(house_ids.len() as u16);
    for &id in house_ids {
        msg.write_u32(id);
    }
}

/// 0xC7 — House list (SERVER_CYCLOPEDIA_HOUSE_LIST).
/// Minimal version — sends house IDs with state but no per-state detail data.
/// The client expects additional fields depending on the state byte:
///   State 0 (Available): string(bidder) + u8(isBidder) + u8(disableIndex) + optional auction data
///   State 1 (Rented): string(owner) + u32(paidUntil) + u8(isOwner) + optional owner data
///   State 2 (Transfer): complex transfer data
///   State 3 (MoveOut): complex moveout data
/// For full house data, use send_cyclopedia_house_list_full or build raw bytes in game.rs.
pub fn send_cyclopedia_house_list(msg: &mut OutputMessage, houses: &[(u32, u8)]) {
    msg.write_u8(0xC7);
    msg.write_u16(houses.len() as u16);
    for &(client_id, state) in houses {
        msg.write_u32(client_id);
        msg.write_u8(0x01); // 0x01 = Available category
        msg.write_u8(state);
        // When state == 0 (Available) with no bidder, C++ writes:
        //   string("") + u8(0) + u8(0)
        // We must include this to avoid client parse errors.
        if state == 0 {
            msg.write_string(""); // bidder name (empty)
            msg.write_u8(0); // isBidder = false
            msg.write_u8(0); // disableIndex = 0 (no error)
        }
    }
}

/// 0xC3 — House auction message (SERVER_CYCLOPEDIA_HOUSE_AUCTION_MESSAGE).
/// C++ sendHouseAuctionMessage: conditional bidSuccess byte when auction_type==1.
pub fn send_house_auction_message(
    msg: &mut OutputMessage,
    house_id: u32,
    auction_type: u8,
    index: u8,
    bid_success: bool,
) {
    msg.write_u8(0xC3);
    msg.write_u32(house_id);
    msg.write_u8(auction_type);
    // C++: if (bidSuccess && typeValue == 1) msg.addByte(0x00);
    if bid_success && auction_type == 1 {
        msg.write_u8(0x00);
    }
    msg.write_u8(index);
}

/// 0xC2 — Monster podium window.
/// C++ sendMonsterPodiumWindow: boss lookup + podium details list.
/// unlocked_monsters: Vec of (race_id, looktype) from player bestiary.
pub fn send_monster_podium_window(
    msg: &mut OutputMessage,
    pos: &Position,
    item_id: u16,
    stack_pos: u8,
    unlocked_monsters: &[(u16, u16)], // (race_id, looktype)
) {
    msg.write_u8(0xC2);
    // Boss looktype — not selected
    msg.write_u16(0); // isBossSelected = false → looktype 0
    msg.write_u16(0); // else branch: empty looktype
                      // Unknown list size (C++ u16)
    msg.write_u16(0);
    // isBossPodium flag
    msg.write_u8(0x00); // not boss podium
                        // sendPodiumDetails: u16(count) + entries — list of unlocked monsters
    msg.write_u16(unlocked_monsters.len().min(u16::MAX as usize) as u16);
    for &(race_id, looktype) in unlocked_monsters {
        msg.write_u16(race_id);
        msg.write_u16(looktype);
        // Default outfit colors
        msg.write_u8(0); // head
        msg.write_u8(0); // body
        msg.write_u8(0); // legs
        msg.write_u8(0); // feet
        msg.write_u8(0); // addons
    }
    // Position, item, stack
    msg.write_position(pos);
    msg.write_u16(item_id);
    msg.write_u8(stack_pos);
    // Flags
    msg.write_u8(0x01); // podiumVisible
    msg.write_u8(0x00); // hasBossSelected = false
    msg.write_u8(0x02); // lookDirection = south
}

/// 0x5F — Open wheel window (SERVER_OPEN_WHEEL).
pub fn send_open_wheel_window(msg: &mut OutputMessage, data: &[u8]) {
    msg.write_u8(0x5F);
    for &b in data {
        msg.write_u8(b);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 18b. CYCLOPEDIA CHARACTER INFO — funções avançadas
// ════════════════════════════════════════════════════════════════════════════════

/// 0xDA type 1 — Cyclopedia character general stats.
///
/// BUG FIX Onda 2 (sessao 64 audit, MEDIUM): antes escrevia `level` repetido
/// 3 vezes nos campos `level / baseLevel / loyaltyLevel` e ignorava o loop
/// `specializedMagicLevel`. C++ escreve respectivamente `getSkillLevel /
/// getBaseSkill / getLoyaltySkill` + 14 entries `(cipbiaElement, level)`.
///
/// `specialized_magic_levels`: 14 entradas (uma por CombatType / COMBAT_COUNT).
/// Indices nao-zero sao emitidos como `(cipbiaElement, level)`. Caller resolve
/// do `Player::specialized_magic_level` agregado dos items equipados.
///
/// O wrapper antigo `send_cyclopedia_character_general_stats` continua
/// passando zeros para base/loyalty (callers que ainda nao tem os dados);
/// `_full` aceita os arrays explicitamente.
pub fn send_cyclopedia_character_general_stats(
    msg: &mut OutputMessage,
    player: &Player,
    creature: &Creature,
    specialized_magic_levels: &[i16; 14],
) {
    send_cyclopedia_character_general_stats_full(
        msg, player, creature,
        0, // base_magic_level — caller-default 0
        0, // loyalty_magic_level
        [0; 7], // base_skills
        [0; 7], // loyalty_skills
        specialized_magic_levels,
    )
}

/// Versão extendida com dados reais de base/loyalty para magic + 7 skills.
/// Callers que possuem getBaseSkill / getLoyaltySkill devem usar esta API.
pub fn send_cyclopedia_character_general_stats_full(
    msg: &mut OutputMessage,
    player: &Player,
    creature: &Creature,
    base_magic_level: u16,
    loyalty_magic_level: u16,
    base_skills: [u32; 7],
    loyalty_skills: [u32; 7],
    specialized_magic_levels: &[i16; 14],
) {
    msg.write_u8(0xDA);
    msg.write_u8(1); // CYCLOPEDIA_CHARACTERINFO_GENERALSTATS
    msg.write_u8(0x00); // no error
    msg.write_u64(player.experience);
    msg.write_u16(player.level as u16);
    msg.write_u16(get_level_percent(player)); // level percent * 100
    msg.write_u16(100); // base xp gain
                        // Low level bonus: C++ gives +50% below level 50
    let low_level_bonus = if player.level < 50 { 50u16 } else { 0 };
    msg.write_u16(low_level_bonus);
    let xp_boost_pct = player.get_storage(90003).max(0) as u16;
    msg.write_u16(xp_boost_pct); // xp boost percent
    let stamina_boost = if player.stamina > 2520 {
        150u16
    } else if player.stamina > 840 {
        100
    } else {
        50
    };
    msg.write_u16(stamina_boost);
    let xp_boost_time = player.get_storage(90004).max(0) as u16;
    msg.write_u16(xp_boost_time); // xp boost remaining time
    msg.write_u8(if xp_boost_pct == 0 { 0x01 } else { 0x00 }); // can buy xp boost
    // C++: add<uint32_t>(std::min<int32_t>(health, u16::MAX)) — clamp a 65535
    // mesmo enviando 32 bits (comportamento de cyclopedia antigo).
    let clamp_hpmana = |v: i32| -> u32 { v.max(0).min(u16::MAX as i32) as u32 };
    msg.write_u32(clamp_hpmana(creature.health));
    msg.write_u32(clamp_hpmana(creature.health_max));
    msg.write_u32(clamp_hpmana(creature.mana));
    msg.write_u32(clamp_hpmana(creature.mana_max));
    msg.write_u8(player.soul.min(255) as u8);
    msg.write_u16(player.stamina);
    // Food ticks from regeneration condition
    let food_ticks = creature
        .conditions
        .iter()
        .find(|c| c.condition_type == crate::game::condition_system::ConditionType::Regeneration)
        .map(|c| c.ticks_remaining / 20) // convert to seconds
        .unwrap_or(0);
    msg.write_u16(food_ticks.min(u16::MAX as u32) as u16);
    msg.write_u16(player.get_storage(90002).max(0) as u16); // offline training minutes
    msg.write_u16(creature.speed);
    msg.write_u16(creature.base_speed);
    let infinite_capacity = player_has_infinite_capacity(player);
    msg.write_u32(if infinite_capacity {
        u32::MAX
    } else {
        player.capacity
    });
    msg.write_u32(if infinite_capacity {
        u32::MAX
    } else {
        player.max_capacity
    });
    msg.write_u32(if infinite_capacity {
        1_000_000
    } else {
        player.get_free_capacity().max(0) as u32
    });
    // 8 skill entries: magic + 7 combat skills
    // C++ writes: skillLevel, baseSkill, loyaltySkill, percent*100.
    msg.write_u8(8);
    msg.write_u8(1); // magic level ID
    msg.write_u16(player.magic_level as u16);
    msg.write_u16(if base_magic_level > 0 { base_magic_level } else { player.magic_level as u16 });
    msg.write_u16(loyalty_magic_level); // 0 default if caller has no data
    msg.write_u16(get_magic_level_percent_scaled(player));
    let hardcoded_ids: [u8; 7] = [11, 9, 8, 10, 7, 6, 13];
    for i in 0..7usize {
        msg.write_u8(hardcoded_ids[i]);
        let lvl = player.skills[i].level;
        msg.write_u16(lvl);
        // Base skill: real value when caller passa, fallback para skill atual (sem modificadores).
        let base = base_skills[i].min(u16::MAX as u32) as u16;
        msg.write_u16(if base > 0 { base } else { lvl });
        // Loyalty skill: real value when caller passa; default 0 (sem loyalty bonus).
        msg.write_u16(loyalty_skills[i].min(u16::MAX as u32) as u16);
        msg.write_u16(player.skills[i].percent as u16 * 100);
    }
    // Special magic levels: itera COMBAT_COUNT, escreve count + per-element
    // (cipbiaElement, specializedMagicLevel). Cipbia elements alinhados com
    // C++ getCipbiaElement(): physical=0, fire=1, earth=2, energy=3, ice=4,
    // holy=5, death=6, drown=7, lifedrain=8 (others mapped por C++).
    // Mapeamento simples: index do CombatType -> cipbia (combatTypeToIndex).
    const CIPBIA: [u8; 14] = [
        0, // physical
        3, // energy
        2, // earth
        1, // fire
        0, // undefined -> physical
        8, // lifedrain
        0, // manadrain -> physical (no cipbia)
        0, // healing
        7, // drown
        4, // ice
        5, // holy
        6, // death
        0, // neutral
        0, // agony -> physical
    ];
    let mut entries: Vec<(u8, i16)> = Vec::new();
    for (i, &val) in specialized_magic_levels.iter().enumerate() {
        if val != 0 {
            entries.push((CIPBIA[i], val));
        }
    }
    msg.write_u8(entries.len() as u8);
    for (cipbia, level) in entries {
        msg.write_u8(cipbia);
        msg.write_u16(level as u16);
    }
}

/// 0xDA type 3 — Recent deaths (paginado).
pub fn send_cyclopedia_character_recent_deaths(
    msg: &mut OutputMessage,
    page: u16,
    pages: u16,
    entries: &[(u32, &str)], // (timestamp, cause)
) {
    msg.write_u8(0xDA);
    msg.write_u8(3); // CYCLOPEDIA_CHARACTERINFO_RECENTDEATHS
    msg.write_u8(0x00);
    msg.write_u16(page);
    msg.write_u16(pages);
    msg.write_u16(entries.len() as u16);
    for &(ts, cause) in entries {
        msg.write_u32(ts);
        msg.write_string(cause);
    }
}

/// 0xDA type 4 — Recent PvP kills (paginado).
pub fn send_cyclopedia_character_recent_pvp_kills(
    msg: &mut OutputMessage,
    page: u16,
    pages: u16,
    entries: &[(u32, &str, u8)], // (timestamp, description, status)
) {
    let (page, pages) = if entries.is_empty() {
        (0, 0)
    } else {
        (page, pages)
    };
    msg.write_u8(0xDA);
    msg.write_u8(4); // CYCLOPEDIA_CHARACTERINFO_RECENTPVPKILLS
    msg.write_u8(0x00);
    msg.write_u16(page);
    msg.write_u16(pages);
    msg.write_u16(entries.len() as u16);
    for &(ts, desc, status) in entries {
        msg.write_u32(ts);
        msg.write_string(desc);
        msg.write_u8(status);
    }
}

/// 0xDA type 5 — Achievements.
pub fn send_cyclopedia_character_achievements(
    msg: &mut OutputMessage,
    achievement_points: u16,
    secrets_unlocked: u16,
    achievements: &[(u16, u32, bool, &str, &str, u8)], // (id, timestamp, secret, name, description, grade)
) {
    msg.write_u8(0xDA);
    msg.write_u8(5); // CYCLOPEDIA_CHARACTERINFO_ACHIEVEMENTS
    msg.write_u8(0x00);
    msg.write_u16(achievement_points);
    msg.write_u16(secrets_unlocked);
    msg.write_u16(achievements.len() as u16);
    for &(id, ts, secret, name, desc, grade) in achievements {
        msg.write_u16(id);
        msg.write_u32(ts);
        msg.write_u8(if secret { 0x01 } else { 0x00 });
        if secret {
            msg.write_string(name);
            msg.write_string(desc);
            msg.write_u8(grade);
        }
    }
}

/// 0xDA type 6 — Item summary (listas de itens por localização).
/// Defaults to 0 counts; real data sent via send_cyclopedia_character_item_summary_real().
pub fn send_cyclopedia_character_item_summary(msg: &mut OutputMessage) {
    send_cyclopedia_character_item_summary_real(msg, 0, 0, 0, 0, 0);
}

/// Item summary with counts only (no item lists).
/// C++ sends: for each section, u16 count + [itemId(u16) + optional tier(u8) + count(u32)] per item.
/// We must send 0 for all counts since we don't have the per-item detail data.
/// The count parameters are accepted for API compatibility but currently ignored since
/// the protocol requires itemId+tier+count per entry, not just a total count.
///
/// For full item summary with per-item data, use `send_cyclopedia_character_item_summary_full`.
pub fn send_cyclopedia_character_item_summary_real(
    msg: &mut OutputMessage,
    _inventory: u16,
    _store_inbox: u16,
    _stash: u16,
    _depot: u16,
    _inbox: u16,
) {
    msg.write_u8(0xDA);
    msg.write_u8(6);
    msg.write_u8(0x00);
    // Each section: u16 count + item entries. Without per-item data, send 0 for all.
    msg.write_u16(0); // inventory items count
    msg.write_u16(0); // store inbox items count
    msg.write_u16(0); // stash items count
    msg.write_u16(0); // depot items count
    msg.write_u16(0); // inbox items count
}

/// Item summary entry for the full version.
pub struct ItemSummaryEntry {
    pub item_id: u16,
    pub has_tier: bool,
    pub tier: u8,
    pub count: u32,
}

/// Item summary with full per-item data for each section.
/// C++ sendCyclopediaCharacterItemSummary: 5 sections, each with u16(count) +
/// per item [u16(itemId) + optional u8(tier if upgradeClassification > 0) + u32(count)].
pub fn send_cyclopedia_character_item_summary_full(
    msg: &mut OutputMessage,
    inventory: &[ItemSummaryEntry],
    store_inbox: &[ItemSummaryEntry],
    stash: &[ItemSummaryEntry],
    depot: &[ItemSummaryEntry],
    inbox: &[ItemSummaryEntry],
) {
    msg.write_u8(0xDA);
    msg.write_u8(6);
    msg.write_u8(0x00);

    // Helper closure to write one section
    fn write_section(msg: &mut OutputMessage, items: &[ItemSummaryEntry]) {
        msg.write_u16(items.len() as u16);
        for entry in items {
            msg.write_u16(entry.item_id);
            if entry.has_tier {
                msg.write_u8(entry.tier);
            }
            msg.write_u32(entry.count);
        }
    }

    write_section(msg, inventory);
    write_section(msg, store_inbox);
    write_section(msg, stash);
    write_section(msg, depot);
    write_section(msg, inbox);
}

/// 0xDA type 7 — Outfits and mounts.
/// C++ sendCyclopediaCharacterOutfitsMounts: outfits + colors, mounts + colors, familiars.
pub fn send_cyclopedia_character_outfits_mounts(msg: &mut OutputMessage, outfit: &Outfit) {
    msg.write_u8(0xDA);
    msg.write_u8(7); // CYCLOPEDIA_CHARACTERINFO_OUTFITSMOUNTS
    msg.write_u8(0x00);
    ensure_outfits_loaded();
    ensure_mounts_loaded();

    let sex = infer_outfit_sex(outfit.look_type);
    let outfits = get_outfits_for_sex(sex);
    let mounts = get_all_mounts();
    let familiars = cyclopedia_default_familiars();

    if outfits.is_empty() {
        msg.write_u16(1);
        msg.write_u16(outfit.look_type);
        msg.write_string("");
        msg.write_u8(outfit.look_addons);
        msg.write_u8(0);
        msg.write_u32(1000);
    } else {
        msg.write_u16(outfits.len().min(u16::MAX as usize) as u16);
        for entry in outfits.iter().take(u16::MAX as usize) {
            msg.write_u16(entry.look_type);
            msg.write_string(&entry.name);
            msg.write_u8(0x03);
            msg.write_u8(cyclopedia_source_type(&entry.from));
            msg.write_u32(if entry.look_type == outfit.look_type {
                1000
            } else {
                0
            });
        }
    }

    msg.write_u8(outfit.look_head);
    msg.write_u8(outfit.look_body);
    msg.write_u8(outfit.look_legs);
    msg.write_u8(outfit.look_feet);

    msg.write_u16(mounts.len().min(u16::MAX as usize) as u16);
    for mount in mounts.iter().take(u16::MAX as usize) {
        msg.write_u16(mount.client_id);
        msg.write_string(&mount.name);
        msg.write_u8(cyclopedia_source_type(&mount.mount_type));
        msg.write_u32(1000);
    }
    if !mounts.is_empty() {
        msg.write_u8(outfit.look_mount_head);
        msg.write_u8(outfit.look_mount_body);
        msg.write_u8(outfit.look_mount_legs);
        msg.write_u8(outfit.look_mount_feet);
    }

    msg.write_u16(familiars.len().min(u16::MAX as usize) as u16);
    for familiar in familiars.iter().take(u16::MAX as usize) {
        msg.write_u16(familiar.look_type);
        msg.write_string(&familiar.name);
        msg.write_u8(cyclopedia_source_type(&familiar.familiar_type));
        msg.write_u32(0);
    }
}

/// 0xDA type 8 — Store summary.
/// Defaults to 0; real data sent via send_cyclopedia_character_store_summary_real().
pub fn send_cyclopedia_character_store_summary(msg: &mut OutputMessage) {
    send_cyclopedia_character_store_summary_real(msg, 0, 0);
}

/// Store summary with real blessing/prey counts.
pub fn send_cyclopedia_character_store_summary_real(
    msg: &mut OutputMessage,
    blessings: u8,
    prey_slots: u8,
) {
    msg.write_u8(0xDA);
    msg.write_u8(8);
    msg.write_u8(0x00);
    msg.write_u32(0); // xp boost time
    msg.write_u32(0); // daily reward xp boost time
    msg.write_u8(CYCLOPEDIA_BLESSING_NAMES.len() as u8);
    for (index, name) in CYCLOPEDIA_BLESSING_NAMES.iter().enumerate() {
        msg.write_string(name);
        msg.write_u8(if (index as u8) < blessings { 1 } else { 0 });
    }
    msg.write_u8(prey_slots); // prey slot expansions
    msg.write_u8(0); // prey wildcards
    msg.write_u8(0); // weekly task expansion
    msg.write_u8(0); // instant rewards
    msg.write_u8(0); // charm expansion
    msg.write_u8(0); // hirelings
    msg.write_u8(0); // hireling skills count
    msg.write_u8(0); // hireling outfits count
    // House items: C++ sends u16(count) + per item [u16(itemId) + string(name) + u8(count)]
    msg.write_u16(0); // house items count
}

/// Store summary with full details including hireling skills and house items.
/// C++ sendCyclopediaCharacterStoreSummary — complete format with all sections.
pub fn send_cyclopedia_character_store_summary_full(
    msg: &mut OutputMessage,
    blessings: u8,
    prey_slots: u8,
    prey_wildcards: u8,
    weekly_task_expansion: bool,
    instant_rewards: u8,
    charm_expansion: bool,
    hirelings: u8,
    hireling_skills: &[u8],       // skill IDs (already subtracted by 1000 in C++)
    house_items: &[(u16, &str, u8)], // (itemId, name, count)
) {
    let _ = prey_slots;
    msg.write_u8(0xDA);
    msg.write_u8(8);
    msg.write_u8(0x00);
    msg.write_u32(0); // xp boost time
    msg.write_u32(0); // daily reward xp boost time
    msg.write_u8(CYCLOPEDIA_BLESSING_NAMES.len() as u8);
    for (index, name) in CYCLOPEDIA_BLESSING_NAMES.iter().enumerate() {
        msg.write_string(name);
        msg.write_u8(if (index as u8) < blessings { 1 } else { 0 });
    }
    msg.write_u8(prey_slots); // prey slot expansions
    msg.write_u8(prey_wildcards); // prey wildcards
    msg.write_u8(if weekly_task_expansion { 0x01 } else { 0x00 }); // weekly task expansion
    msg.write_u8(instant_rewards); // instant rewards
    msg.write_u8(if charm_expansion { 0x01 } else { 0x00 }); // charm expansion
    msg.write_u8(hirelings); // hirelings count
    // Hireling skills: C++ writes u8(count) + per skill u8(id - 1000)
    msg.write_u8(hireling_skills.len().min(255) as u8);
    for &skill_id in hireling_skills.iter().take(255) {
        msg.write_u8(skill_id);
    }
    msg.write_u8(0); // hireling outfits count (C++ has this commented out)
    // House items: C++ writes u16(count) + per item [u16(itemId) + string(name) + u8(count)]
    msg.write_u16(house_items.len().min(u16::MAX as usize) as u16);
    for &(item_id, name, count) in house_items {
        msg.write_u16(item_id);
        msg.write_string(name);
        msg.write_u8(count);
    }
}

/// 0xDA type 9 — Character inspection (itens equipados + dados do personagem).
/// Defaults to empty; real data sent via send_cyclopedia_character_inspection_real().
pub fn send_cyclopedia_character_inspection(
    msg: &mut OutputMessage,
    name: &str,
    outfit: &Outfit,
    level: u16,
    vocation: &str,
) {
    send_cyclopedia_character_inspection_real(msg, name, outfit, level, vocation, &[]);
}

/// Character inspection with real equipped items.
/// C++ sendCyclopediaCharacterInspection: items with descriptions + player summary.
/// Player summary always includes Level, Vocation, and Outfit; optionally Character Title,
/// Loyalty Title, Marriage, and Active Prey descriptions.
///
/// `equipped`: (slot, client_id, item_name) — each item sends 0 imbuements & 0 descriptions.
/// For full per-item details, use `send_cyclopedia_character_inspection_full`.
pub fn send_cyclopedia_character_inspection_real(
    msg: &mut OutputMessage,
    name: &str,
    outfit: &Outfit,
    level: u16,
    vocation: &str,
    equipped: &[(u8, u16, &str)], // (slot, client_id, item_name)
) {
    // Convert to the full format with empty imbuements and descriptions per item.
    let full: Vec<InspectionItem> = equipped.iter()
        .map(|&(slot, client_id, item_name)| InspectionItem {
            slot,
            client_id,
            name: item_name,
            imbuement_icons: &[],
            descriptions: &[],
        })
        .collect();
    send_cyclopedia_character_inspection_full(
        msg, name, outfit, level, vocation, &full, &[],
    );
}

/// Equipped item entry for full cyclopedia character inspection.
pub struct InspectionItem<'a> {
    pub slot: u8,
    pub client_id: u16,
    pub name: &'a str,
    pub imbuement_icons: &'a [u16],          // icon IDs from imbuement data
    pub descriptions: &'a [(&'a str, &'a str)], // (key, value) pairs
}

/// Character inspection with full per-item details (imbuements + descriptions)
/// and extended player summary fields.
///
/// C++ sendCyclopediaCharacterInspection format:
///   opcode(DA) + type(09) + error(00) + u8(item_count) +
///   per item: u8(slot) + string(name) + AddItem(id) + u8(imbue_count) + [u16(icon)]* + u8(desc_count) + [string+string]*
///   + string(player_name) + AddOutfit(no mount) +
///   u8(summary_count) + [string+string]* (Level, Vocation, Title, Loyalty, Marriage, Prey, Outfit)
///
/// `extra_descriptions`: additional player summary entries beyond Level+Vocation+Outfit
/// (e.g. "Character Title"="...", "Loyalty Title"="...", "Married to"="...", "Active Prey N"="...")
pub fn send_cyclopedia_character_inspection_full(
    msg: &mut OutputMessage,
    name: &str,
    outfit: &Outfit,
    level: u16,
    vocation: &str,
    equipped: &[InspectionItem<'_>],
    extra_descriptions: &[(&str, &str)],
) {
    msg.write_u8(0xDA);
    msg.write_u8(9);
    msg.write_u8(0x00);
    msg.write_u8(equipped.len().min(255) as u8);
    for item in equipped.iter().take(255) {
        msg.write_u8(item.slot);
        msg.write_string(item.name);
        add_item(msg, item.client_id);
        // Imbuement icons (C++ iterates imbuement slots, writes icon u16 per active)
        msg.write_u8(item.imbuement_icons.len().min(255) as u8);
        for &icon in item.imbuement_icons.iter().take(255) {
            msg.write_u16(icon);
        }
        // Item descriptions (C++ calls Item::getDescriptions — key/value pairs)
        msg.write_u8(item.descriptions.len().min(255) as u8);
        for &(key, value) in item.descriptions.iter().take(255) {
            msg.write_string(key);
            msg.write_string(value);
        }
    }
    msg.write_string(name);
    add_outfit_no_mount(msg, outfit);

    // Player summary: C++ always includes Level + Vocation + Outfit (min 3).
    // Additionally includes Character Title, Loyalty Title, Marriage, Active Prey
    // when applicable. extra_descriptions carries those optional entries.
    let outfit_name = {
        let sex = infer_outfit_sex(outfit.look_type);
        ensure_outfits_loaded();
        let outfits = get_outfits_for_sex(sex);
        outfits.iter()
            .find(|o| o.look_type == outfit.look_type)
            .map(|o| o.name.clone())
            .unwrap_or_else(|| "unknown".to_string())
    };
    // Count: Level + Vocation + extras + Outfit (C++ writes Outfit last)
    let desc_count = 3u8 + extra_descriptions.len().min(252) as u8;
    msg.write_u8(desc_count);
    msg.write_string("Level");
    msg.write_string(&level.to_string());
    msg.write_string("Vocation");
    msg.write_string(vocation);
    for &(key, value) in extra_descriptions.iter().take(252) {
        msg.write_string(key);
        msg.write_string(value);
    }
    msg.write_string("Outfit");
    msg.write_string(&outfit_name);
}

/// 0xDA type 10 — Badges (online, premium, title, badge list).
pub fn send_cyclopedia_character_badges(
    msg: &mut OutputMessage,
    is_online: bool,
    is_premium: bool,
    loyalty_title: &str,
    badges: &[(u32, &str)], // (id, name)
) {
    msg.write_u8(0xDA);
    msg.write_u8(10); // CYCLOPEDIA_CHARACTERINFO_BADGES
    msg.write_u8(0x00);
    msg.write_u8(0x01); // ShowAccountInformation
    msg.write_u8(if is_online { 0x01 } else { 0x00 });
    msg.write_u8(if is_premium { 0x01 } else { 0x00 });
    msg.write_string(loyalty_title);
    msg.write_u8(badges.len().min(255) as u8);
    for &(id, name) in badges.iter().take(255) {
        msg.write_u32(id);
        msg.write_string(name);
    }
}

/// 0xDA type 11 — Titles.
pub fn send_cyclopedia_character_titles(
    msg: &mut OutputMessage,
    current_title: u8,
    titles: &[(u8, &str, &str, bool, bool)], // (id, name, description, permanent, unlocked)
) {
    msg.write_u8(0xDA);
    msg.write_u8(11); // CYCLOPEDIA_CHARACTERINFO_TITLES
    msg.write_u8(0x00);
    msg.write_u8(current_title);
    msg.write_u8(titles.len().min(255) as u8);
    for &(id, name, desc, permanent, unlocked) in titles.iter().take(255) {
        msg.write_u8(id);
        msg.write_string(name);
        msg.write_string(desc);
        msg.write_u8(if permanent { 0x01 } else { 0x00 });
        msg.write_u8(if unlocked { 0x01 } else { 0x00 });
    }
}

/// 0xDA type 13 — Offence stats (basic: shows 0 entries but no error).
pub fn send_cyclopedia_character_offence_stats(msg: &mut OutputMessage) {
    // Payload real em C++: addCyclopediaSkills x4 + multiplos doubles + weapon block
    // (ver protocolgame.cpp:4378). Serializar resposta com "0 entries" NAO funciona aqui
    // porque o tipo 13 nao tem cabecalho de contagens; o client leria doubles do
    // trailer. Retorna "no data available" (error=1) ate refactor real.
    send_cyclopedia_character_no_data(msg, 13, 1);
}

/// 0xDA type 14 — Defence stats.
/// C++ sendCyclopediaCharacterDefenceStats: dodge doubles + magic shield + armor
/// + mitigation + absorb table (15.25: sem o u16 zero apos a defesa da roda e
/// sem o sexto double, o do fight mode). Sem implementacao real, envia "no data" em vez
/// de payload malformado (byte-level errado no formato anterior).
pub fn send_cyclopedia_character_defence_stats(msg: &mut OutputMessage) {
    send_cyclopedia_character_no_data(msg, 14, 1);
}

/// 0xDA type 15 — Misc stats.
/// C++ sendCyclopediaCharacterMiscStats: habilidade concoctions + regeneration +
/// stamina bonuses. Sem implementacao real, envia "no data" em vez de payload
/// malformado (byte-level errado no formato anterior).
pub fn send_cyclopedia_character_misc_stats(msg: &mut OutputMessage) {
    send_cyclopedia_character_no_data(msg, 15, 1);
}

// ════════════════════════════════════════════════════════════════════════════════
// 18c. PREY DATA
// ════════════════════════════════════════════════════════════════════════════════

/// 0xE8 — Prey slot data (SERVER_SEND_PREY_DATA).
/// Implementação completa com suporte a estados básicos.
/// slot_id: 0-2, state: 0=Locked, 1=Inactive, 2=Active, 3=Selection, etc.
pub fn send_prey_data(
    msg: &mut OutputMessage,
    slot_id: u8,
    state: u8,
    // Para state=Active: (name, looktype, lookhead, lookbody, looklegs, lookfeet, lookaddons,
    //                      looktype_ex, bonus, bonus_pct, bonus_rarity, bonus_time_left)
    active: Option<(&str, u16, u8, u8, u8, u8, u8, u16, u8, u16, u8, u16)>,
    // Para state=Selection: lista de (name, looktype, looktype_ex, lookhead, lookbody, looklegs, lookfeet, lookaddons)
    selection: &[(&str, u16, u16, u8, u8, u8, u8, u8)],
    // Para state=Locked: 1=premium unlocked, 0=locked
    is_premium: bool,
    free_reroll_secs: u32,
    option: u8,
    // Para state=ListSelection (5): lista de raceIds do bestiary global.
    // BUG FIX (sessao audit): antes era write_u16(0) hardcoded com TODO.
    bestiary_races: &[u16],
) {
    msg.write_u8(0xE8);
    msg.write_u8(slot_id);
    msg.write_u8(state);
    match state {
        0 => {
            // Locked
            msg.write_u8(if is_premium { 0x01 } else { 0x00 });
        }
        1 => { // Inactive — sem dados extras
        }
        2 => {
            // Active
            if let Some((
                name,
                look_type,
                head,
                body,
                legs,
                feet,
                addons,
                look_ex,
                bonus,
                bonus_pct,
                bonus_rarity,
                bonus_time,
            )) = active
            {
                msg.write_string(name);
                msg.write_u16(look_type);
                if look_type == 0 {
                    msg.write_u16(look_ex);
                } else {
                    msg.write_u8(head);
                    msg.write_u8(body);
                    msg.write_u8(legs);
                    msg.write_u8(feet);
                    msg.write_u8(addons);
                }
                msg.write_u8(bonus);
                msg.write_u16(bonus_pct);
                msg.write_u8(bonus_rarity);
                msg.write_u16(bonus_time);
            }
        }
        3 => {
            // Selection
            msg.write_u8(selection.len().min(255) as u8);
            for &(name, look_type, look_ex, head, body, legs, feet, addons) in
                selection.iter().take(255)
            {
                msg.write_string(name);
                msg.write_u16(look_type);
                if look_type == 0 {
                    msg.write_u16(look_ex);
                } else {
                    msg.write_u8(head);
                    msg.write_u8(body);
                    msg.write_u8(legs);
                    msg.write_u8(feet);
                    msg.write_u8(addons);
                }
            }
        }
        4 => {
            // SelectionChangeMonster — C++ sends: bonus info + monster selection list
            // (same as Active's bonus + Selection's list)
            if let Some((_, _, _, _, _, _, _, _, bonus, bonus_pct, bonus_rarity, _)) = active {
                msg.write_u8(bonus);
                msg.write_u16(bonus_pct);
                msg.write_u8(bonus_rarity);
            }
            msg.write_u8(selection.len().min(255) as u8);
            for &(name, look_type, look_ex, head, body, legs, feet, addons) in
                selection.iter().take(255)
            {
                msg.write_string(name);
                msg.write_u16(look_type);
                if look_type == 0 {
                    msg.write_u16(look_ex);
                } else {
                    msg.write_u8(head);
                    msg.write_u8(body);
                    msg.write_u8(legs);
                    msg.write_u8(feet);
                    msg.write_u8(addons);
                }
            }
        }
        5 => {
            // ListSelection — C++ sends u16(bestiaryList.size()) + u16[] raceIds
            // C++ source: g_game().getBestiaryList() iterated as (raceId, name).
            msg.write_u16(bestiary_races.len() as u16);
            for &race_id in bestiary_races {
                msg.write_u16(race_id);
            }
        }
        _ => { // outros estados: enviar mínimo seguro
        }
    }
    msg.write_u32(free_reroll_secs);
    msg.write_u8(option);
}

// ════════════════════════════════════════════════════════════════════════════════
// 18d. BOSSTIARY DATA
// ════════════════════════════════════════════════════════════════════════════════

/// 0x61 — Bosstiary data (kill thresholds para Bane/Archfoe/Nemesis).
/// SERVER_BOSSTIARY_DATA — enviado antes de sendBosstiarySlots.
pub fn send_bosstiary_data_packet(msg: &mut OutputMessage) {
    msg.write_u8(0x61);
    // Bane thresholds: prowess / expertise / mastery
    msg.write_u16(25);
    msg.write_u16(100);
    msg.write_u16(300);
    // Archfoe thresholds
    msg.write_u16(5);
    msg.write_u16(20);
    msg.write_u16(60);
    // Nemesis thresholds
    msg.write_u16(1);
    msg.write_u16(3);
    msg.write_u16(5);
    // Points for Bane
    msg.write_u16(5);
    msg.write_u16(15);
    msg.write_u16(30);
    // Points for Archfoe
    msg.write_u16(10);
    msg.write_u16(30);
    msg.write_u16(60);
    // Points for Nemesis
    msg.write_u16(10);
    msg.write_u16(30);
    msg.write_u16(60);
}

/// Helper para escrever os 13 bytes detalhados de um slot bosstiary atribuído.
/// Equivalente a C++ `sendBosstiarySlotsBytes(msg, race, killCount, bonus, killBonus, isInactive, removePrice)`.
fn write_bosstiary_slot_bytes(
    msg: &mut OutputMessage,
    boss_race: u8,
    boss_kill_count: u32,
    bonus_loot: u16,
    kill_bonus: u8,
    is_inactive: u8,
    remove_price: u32,
) {
    msg.write_u8(boss_race);
    msg.write_u32(boss_kill_count);
    msg.write_u16(bonus_loot);
    msg.write_u8(kill_bonus);
    msg.write_u8(boss_race);
    // C++: msg.add<uint32_t>(isSlotInactive == 1 ? 0 : removePrice)
    msg.write_u32(if is_inactive == 1 { 0 } else { remove_price });
    msg.write_u8(is_inactive);
}

/// Detalhes de um slot bosstiary atribuído (C++ sendBosstiarySlotsBytes args).
/// Tuple: (boss_race, kill_count, bonus_loot, kill_bonus, is_inactive, remove_price).
pub type BosstiarySlotDetail = (u8, u32, u16, u8, u8, u32);

/// 0x62 — Bosstiary slots window (boss tracker + pontos).
/// C++ parseSendBosstiarySlots: points + 3 slots (each with isUnlocked + bossId + optional detail) + boss list.
///
/// BUG FIX (sessao audit): antes escrevia `write_u32(0)` hardcoded para slot1/slot2
/// boss IDs, ignorando completamente boss assignment. UI bossiary não exibia
/// dados (race / kill count / loot bonus). Agora aceita opcionais
/// `boss_slot1` / `boss_slot2` com (boss_id, detail). Quando `Some`, escreve
/// boss_id + bytes detalhados via `write_bosstiary_slot_bytes`. Igual para
/// boosted boss slot.
pub fn send_bosstiary_slots(
    msg: &mut OutputMessage,
    player_points: u32,
    points_next_bonus: u32,
    current_bonus: u16,
    next_bonus: u16,
    // Slot 1: Some((boss_id, detail)) quando atribuído; None deixa boss_id=0 sem detail bytes.
    boss_slot1: Option<(u32, BosstiarySlotDetail)>,
    // Slot 2: Some((boss_id, detail)) quando atribuído; None deixa boss_id=0 sem detail bytes.
    boss_slot2: Option<(u32, BosstiarySlotDetail)>,
    // Boosted boss: Some((boss_id, detail)) quando ativo; None deixa boss_id=0.
    boosted_boss: Option<(u32, BosstiarySlotDetail)>,
    available_bosses: &[(u32, u8)], // (boss_id, boss_race)
) {
    msg.write_u8(0x62);
    msg.write_u32(player_points);
    msg.write_u32(points_next_bonus);
    msg.write_u16(current_bonus);
    msg.write_u16(next_bonus);

    // === Slot 1 ===
    // C++: isSlotOneUnlocked = (bossesUnlockedList.size() > 0)
    // Mantemos heurística existente (player_points > 0 || available_bosses não vazio || slot atribuído).
    let slot_one_unlocked = player_points > 0
        || !available_bosses.is_empty()
        || boss_slot1.is_some();
    msg.write_u8(if slot_one_unlocked { 0x01 } else { 0x00 });
    if let Some((boss_id, detail)) = boss_slot1 {
        msg.write_u32(if slot_one_unlocked { boss_id } else { 0 });
        if slot_one_unlocked && boss_id != 0 {
            let (race, kills, bonus, kill_bonus, inactive, price) = detail;
            write_bosstiary_slot_bytes(msg, race, kills, bonus, kill_bonus, inactive, price);
        }
    } else {
        msg.write_u32(0); // bossIdSlotOne = 0 (no boss assigned)
        // C++: no sendBosstiarySlotsBytes when bossId == 0
    }

    // === Slot 2 (unlocked if playerBossPoints >= 1500) ===
    let slot_two_unlocked = player_points >= 1500;
    msg.write_u8(if slot_two_unlocked { 0x01 } else { 0x00 });
    if slot_two_unlocked {
        match boss_slot2 {
            Some((boss_id, detail)) => {
                msg.write_u32(boss_id);
                if boss_id != 0 {
                    let (race, kills, bonus, kill_bonus, inactive, price) = detail;
                    write_bosstiary_slot_bytes(msg, race, kills, bonus, kill_bonus, inactive, price);
                }
            }
            None => {
                msg.write_u32(0); // unlocked but no boss assigned
            }
        }
    } else {
        msg.write_u32(1500); // points needed to unlock
    }

    // === Boosted boss slot ===
    msg.write_u8(0x01); // isTodaySlotUnlocked = true (config BOOSTED_BOSS_SLOT)
    match boosted_boss {
        Some((boss_id, detail)) => {
            msg.write_u32(boss_id);
            if boss_id != 0 {
                let (race, kills, bonus, kill_bonus, inactive, price) = detail;
                write_bosstiary_slot_bytes(msg, race, kills, bonus, kill_bonus, inactive, price);
            }
        }
        None => {
            msg.write_u32(0); // no boosted boss
        }
    }

    // === Available bosses list ===
    if available_bosses.is_empty() {
        msg.write_u8(0x00); // hasAvailableBosses = false
    } else {
        msg.write_u8(0x01); // hasAvailableBosses = true
        msg.write_u16(available_bosses.len() as u16);
        for &(boss_id, boss_race) in available_bosses {
            msg.write_u32(boss_id);
            msg.write_u8(boss_race);
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 18e. TASK HUNTING / BOUNTY / WEEKLY
// ════════════════════════════════════════════════════════════════════════════════

/// sendTaskHuntingData — no C++ a função é completamente vazia (vazia, sem pacote).
/// Mantida como no-op para compatibilidade.
pub fn send_task_hunting_data(_msg: &mut OutputMessage) {
    // C++ equivalente é uma funcao vazia: void sendTaskHuntingData(...) { // }
    // Não enviamos nenhum dado.
}

/// 0x5B sub 0 (TASK_BOARD_BOUNTY) — Bounty task data.
/// Bounty task base state — no active tasks (C++ also minimal).
pub fn send_bounty_task_data(msg: &mut OutputMessage) {
    msg.write_u8(0x5B);
    msg.write_u8(0x00); // TASK_BOARD_BOUNTY = 0
                        // offer list
    msg.write_u8(0); // 0 offers
                     // reroll tokens
    msg.write_u8(0); // tokens
    msg.write_u8(1); // reroll mode: 1 = timer running
    msg.write_u8(0); // difficulty: 0 = Beginner
                     // talisman tiers (4 tiers: multiplier1, multiplier2, isActivedUpgrade, bountyPointsToUpgrade)
    for _ in 0..4 {
        msg.write_u8(1); // multiplier1
        msg.write_u8(1); // multiplier2
        msg.write_u8(0); // isActivedUpgrade
        msg.write_u16(0); // bountyPointsToUpgrade
    }
    msg.write_u8(0); // preferred lists count
}

/// 0x5B sub 1 (TASK_BOARD_WEEKLY) — Weekly task data.
/// Weekly task base state — no active tasks (Lua-driven).
pub fn send_weekly_task_data(msg: &mut OutputMessage) {
    msg.write_u8(0x5B);
    msg.write_u8(0x01); // TASK_BOARD_WEEKLY = 1
    msg.write_u16(0); // anyCreatureTotalKills
    msg.write_u16(0); // anyCreatureCurrentKills
    msg.write_u8(0); // kill tasks count
    msg.write_u8(0); // delivery tasks count
    msg.write_u8(0); // difficulty multiplier
    msg.write_u32(0); // kill task reward exp
    msg.write_u32(0); // delivery task reward exp
    msg.write_u8(0); // completed kill tasks
    msg.write_u8(0); // completed delivery tasks
    msg.write_u8(0); // weekly progress finished
    msg.write_u8(0); // unlocked difficulty
    msg.write_u32(0); // reset timestamp
    msg.write_u8(0); // weekly task expansion
    msg.write_u32(0); // reward hunting task points
    msg.write_u32(0); // reward soulseals
}

/// 0x5B — Hunting task shop data (SERVER_TASK_BOARD sub-type HUNT_SHOP).
/// C++ sendHuntingTaskShopData: envia ofertas da loja de hunting tasks.
/// offers: Vec<(offer_type, name, description, looktype_or_item_id, addon, item_id2, price, status)>
pub fn send_hunting_task_shop_data(
    msg: &mut OutputMessage,
    offers: &[(u8, &str, &str, u32, u8, u32, u32, u8)],
) {
    msg.write_u8(0x5B);
    // C++ Canary: TASK_BOARD_HUNT_SHOP = 2 (ioweeklytasks.hpp:21)
    msg.write_u8(0x02);
    msg.write_u8(offers.len().min(255) as u8);
    for &(offer_type, name, description, looktype_or_item, addon, item_id2, price, status) in offers
    {
        if offer_type == 4 {
            // BONUS_PROMOTION: special format
            msg.write_u8(4);
            msg.write_u16(0); // already purchased (store not implemented)
            msg.write_u32(price);
            msg.write_u8(status);
        } else {
            let client_type = if offer_type == 5 { 0 } else { offer_type };
            msg.write_u8(client_type);
            msg.write_string(name);
            msg.write_string(description);
            msg.write_u32(looktype_or_item);
            if offer_type == 1 {
                // Outfit
                msg.write_u8(addon);
            }
            if offer_type == 3 {
                // Item double
                msg.write_u32(item_id2);
            }
            msg.write_u32(price);
            msg.write_u8(status);
        }
    }
}

/// sendTakeScreenshot — no-op (C++ also empty/unimplemented).
pub fn send_take_screenshot(msg: &mut OutputMessage, screenshot_type: u8) {
    msg.write_u8(0xFC);
    msg.write_u8(screenshot_type);
}

// ════════════════════════════════════════════════════════════════════════════════
// 18f. FEATURES (OTCv8 / OTCR)
// ════════════════════════════════════════════════════════════════════════════════

/// 0x43 — OTCv8 features (SERVER_EXTENDED_OPCODE / game features).
/// Ativa ExtendedOpcode (feature 1).
pub fn send_features(msg: &mut OutputMessage) {
    msg.write_u8(0x43);
    msg.write_u16(1); // 1 feature
    msg.write_u8(1); // ExtendedOpcode = 1
    msg.write_u8(1); // enabled
}

/// 0x43 — OTCR features (mesmo opcode, lista de features OTCR habilitadas).
pub fn send_otcr_features(msg: &mut OutputMessage, features: &[(u8, bool)]) {
    msg.write_u8(0x43);
    msg.write_u16(features.len() as u16);
    for &(feature_id, enabled) in features {
        msg.write_u8(feature_id);
        msg.write_u8(if enabled { 0x01 } else { 0x00 });
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 18g. EFEITOS VISUAIS OTCR (attached effects, shaders, player typing)
// ════════════════════════════════════════════════════════════════════════════════

/// 0x34 — Attach visual effect to creature (OTCR only).
pub fn send_attached_effect(msg: &mut OutputMessage, creature_id: CreatureId, effect_id: u16) {
    msg.write_u8(0x34);
    msg.write_u32(creature_id);
    msg.write_u16(effect_id);
}

/// 0x35 — Detach visual effect from creature (OTCR only).
pub fn send_detach_effect(msg: &mut OutputMessage, creature_id: CreatureId, effect_id: u16) {
    msg.write_u8(0x35);
    msg.write_u32(creature_id);
    msg.write_u16(effect_id);
}

/// 0x36 — Set creature shader (OTCR only).
pub fn send_shader(msg: &mut OutputMessage, creature_id: CreatureId, shader_name: &str) {
    msg.write_u8(0x36);
    msg.write_u32(creature_id);
    msg.write_string(shader_name);
}

/// 0x37 — Set map shader (OTCR only).
pub fn send_map_shader(msg: &mut OutputMessage, shader_name: &str) {
    msg.write_u8(0x37);
    msg.write_string(shader_name);
}

/// 0x38 — Player typing indicator (OTCR only).
pub fn send_player_typing(msg: &mut OutputMessage, creature_id: CreatureId, typing: u8) {
    msg.write_u8(0x38);
    msg.write_u32(creature_id);
    msg.write_u8(typing);
}

/// Outfit window custom OTCR — extensão OTCR do 0xC8 com wings/auras/effects/shaders.
/// Envia contagens 0 (sem itens OTCR desbloqueados) — appended após send_outfit_window normal.
/// OTCR custom extension — wings/auras/effects for OTClient.
/// Not used in standard Canary protocol. Attached effects use send_attached_effect() instead.
pub fn send_outfit_window_custom_otcr(msg: &mut OutputMessage) {
    msg.write_u8(0); // wings count (OTCR only)
    msg.write_u8(0); // auras count
    msg.write_u8(0); // effects count
    msg.write_u8(0); // shaders count
}

// ════════════════════════════════════════════════════════════════════════════════
// 18h. TEAM FINDER (legacy — implementacao real esta no fim do arquivo)
// ════════════════════════════════════════════════════════════════════════════════

// Implementacoes ricas estao na secao "Team Finder" abaixo (proximo aos
// testes), com signature que cobre o leader entry + secondary count byte
// exatos do C++ sendLeaderTeamFinder.

#[allow(dead_code, clippy::too_many_arguments)]
fn _legacy_unused_send_team_finder_list(
    msg: &mut OutputMessage,
    teams: &[(u32, &str, u16, u16, u8, u16, u16, u32, u8, &[u16], u8)],
) {
    msg.write_u8(0x2D);
    msg.write_u8(0x00); // no rate limit
    msg.write_u16(teams.len() as u16);
    for &(guid, name, min_lvl, max_lvl, voc_ids, slots, filled, ts, team_type, type_data, status) in
        teams
    {
        msg.write_u32(guid);
        msg.write_string(name);
        msg.write_u16(min_lvl);
        msg.write_u16(max_lvl);
        msg.write_u8(voc_ids);
        msg.write_u16(slots);
        msg.write_u16(filled);
        msg.write_u32(ts);
        msg.write_u8(team_type);
        // C++: team_type data — 1=boss(u16), 2=hunt(u16+u16), 3=quest(u16)
        for &val in type_data {
            msg.write_u16(val);
        }
        msg.write_u8(status);
    }
}

#[allow(dead_code, clippy::too_many_arguments)]
fn _legacy_unused_send_leader_team_finder(
    msg: &mut OutputMessage,
    reset: bool,
    min_level: u16,
    max_level: u16,
    voc_ids: u8,
    slots: u16,
    free_slots: u16,
    timestamp: u32,
    team_type: u8,
    type_data: &[u16],
    members: &[(u32, &str, u16, u8, u8)], // (guid, name, level, vocation, status)
) {
    msg.write_u8(0x2C);
    msg.write_u8(if reset { 0x01 } else { 0x00 });
    if reset {
        return;
    }
    msg.write_u16(min_level);
    msg.write_u16(max_level);
    msg.write_u8(voc_ids);
    msg.write_u16(slots);
    msg.write_u16(free_slots);
    msg.write_u32(timestamp);
    msg.write_u8(team_type);
    // C++: team_type data — 1=boss(u16), 2=hunt(u16+u16), 3=quest(u16)
    for &val in type_data {
        msg.write_u16(val);
    }
    msg.write_u16(members.len() as u16);
    for &(guid, name, level, vocation, status) in members {
        msg.write_u32(guid);
        msg.write_string(name);
        msg.write_u16(level);
        msg.write_u8(vocation);
        msg.write_u8(status);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 18i. SCREENSHOT AND BANNER (0x75 sub-tipos individuais)
// ════════════════════════════════════════════════════════════════════════════════

/// 0x75 sub 0 — Banner type info.
pub fn send_banner_type(msg: &mut OutputMessage, banner_type: u8) {
    msg.write_u8(0x75);
    msg.write_u8(0x01); // SCREENSHOT_AND_BANNER_TYPE_BANNER_INFO = 1
    msg.write_u8(banner_type);
}

/// 0x75 sub 2 — Unlocked achievement banner.
pub fn send_screenshot_banner_achievement(msg: &mut OutputMessage, achievement_name: &str) {
    msg.write_u8(0x75);
    msg.write_u8(0x02); // SCREENSHOT_AND_BANNER_TYPE_ACHIEVEMENT = 2
    msg.write_string(achievement_name);
}

/// 0x75 sub 3 — Unlocked title banner.
pub fn send_screenshot_banner_title(msg: &mut OutputMessage, title_name: &str) {
    msg.write_u8(0x75);
    msg.write_u8(0x03); // SCREENSHOT_AND_BANNER_TYPE_TITLE = 3
    msg.write_string(title_name);
}

/// 0x75 sub 9 — Unlocked cosmetic banner.
pub fn send_screenshot_banner_cosmetic(
    msg: &mut OutputMessage,
    look_type: u16,
    skin_name: &str,
    skin_type: u8,
) {
    msg.write_u8(0x75);
    msg.write_u8(0x09); // SCREENSHOT_AND_BANNER_TYPE_COSMETIC = 9
    msg.write_u16(look_type);
    msg.write_string(skin_name);
    msg.write_u8(skin_type);
}

/// 0x75 sub 4 — Level up banner.
pub fn send_screenshot_banner_level(msg: &mut OutputMessage, level: u16) {
    msg.write_u8(0x75);
    msg.write_u8(0x04); // SCREENSHOT_AND_BANNER_TYPE_LEVEL
    msg.write_u16(level);
}

/// 0x75 sub 5 — Skill up banner.
pub fn send_screenshot_banner_skill(msg: &mut OutputMessage, skill_type: u8, skill_level: u16) {
    msg.write_u8(0x75);
    msg.write_u8(0x05); // SCREENSHOT_AND_BANNER_TYPE_SKILL
    msg.write_u8(skill_type);
    msg.write_u16(skill_level);
}

/// 0x75 sub 6/7 — Bestiary/Bosstiary progress race banner.
pub fn send_screenshot_banner_progress_race(
    msg: &mut OutputMessage,
    race_id: u16,
    progress_level: u8,
    is_boss: bool,
) {
    msg.write_u8(0x75);
    msg.write_u8(if is_boss { 0x07 } else { 0x06 }); // BOSSTIARY_PROGRESS or BESTIARY_PROGRESS
    msg.write_u16(race_id);
    msg.write_u8(progress_level);
}

/// 0x75 sub 8 — Quest progress banner.
pub fn send_screenshot_banner_quest(msg: &mut OutputMessage, quest_name: &str, completed: bool) {
    msg.write_u8(0x75);
    msg.write_u8(0x08); // SCREENSHOT_AND_BANNER_TYPE_QUEST
    msg.write_string(quest_name);
    msg.write_u8(if completed { 0x01 } else { 0x00 });
}

/// 0x75 sub 10 — Proficiency progress banner.
pub fn send_screenshot_banner_proficiency(msg: &mut OutputMessage, item_id: u16, message: &str) {
    msg.write_u8(0x75);
    msg.write_u8(0x0A); // SCREENSHOT_AND_BANNER_TYPE_PROFICIENCY = 10
    msg.write_u16(item_id);
    msg.write_string(message);
}

/// 0x75 sub 11 — Bounty task finished (15.25).
pub fn send_banner_bounty_task(msg: &mut OutputMessage, race_id: u16) {
    msg.write_u8(0x75);
    msg.write_u8(0x0B); // SCREENSHOT_AND_BANNER_TYPE_BOUNTY_TASK
    msg.write_u16(race_id);
}

/// 0x75 sub 12 — Weekly task for a specific creature finished (15.25).
pub fn send_banner_weekly_task(msg: &mut OutputMessage, race_id: u16) {
    msg.write_u8(0x75);
    msg.write_u8(0x0C); // SCREENSHOT_AND_BANNER_TYPE_WEEKLY_TASK_SPECIFIC
    msg.write_u16(race_id);
}

/// 0x75 sub 13 — New spell available (15.25). The id is a u32 here.
pub fn send_banner_spell(msg: &mut OutputMessage, spell_id: u16) {
    msg.write_u8(0x75);
    msg.write_u8(0x0D); // SCREENSHOT_AND_BANNER_TYPE_SPELL
    msg.write_u32(u32::from(spell_id));
}

/// 0x75 sub 14 — First Echo Warden of a creature beaten (15.30).
pub fn send_banner_leader_monster(msg: &mut OutputMessage, race_id: u16, charm_points: u32) {
    msg.write_u8(0x75);
    msg.write_u8(0x0E); // SCREENSHOT_AND_BANNER_TYPE_LEADER_MONSTER
    msg.write_u16(race_id);
    msg.write_u32(charm_points);
}

// ════════════════════════════════════════════════════════════════════════════════
// 18i-b. PROTOCOLO 15.30
// ════════════════════════════════════════════════════════════════════════════════

/// Discovery state of a main area of the Cyclopedia map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveryMainArea {
    pub area_id: u16,
    /// 0..3
    pub status: u8,
    /// Percentage, or 0xFF when the area cannot be discovered.
    pub progress: u8,
}

/// Last discovery state sent to a player, repeated when the client asks for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryData {
    pub main_areas: Vec<DiscoveryMainArea>,
    pub discovered: Vec<u16>,
    pub discoverable: Vec<u16>,
}

/// Gold donated to an area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveryDonation {
    pub area_id: u16,
    pub improved_respawn: bool,
    pub donated: u64,
}

/// 0xDD sub 1 — Discovery progress of the Cyclopedia map.
pub fn send_map_discovery_data(msg: &mut OutputMessage, data: &DiscoveryData) {
    msg.write_u8(0xDD);
    msg.write_u8(1);
    msg.write_u16(data.main_areas.len() as u16);
    for area in &data.main_areas {
        msg.write_u16(area.area_id);
        msg.write_u8(area.status);
        msg.write_u8(area.progress);
    }
    for areas in [&data.discovered, &data.discoverable] {
        msg.write_u16(areas.len() as u16);
        for &area_id in areas {
            msg.write_u16(area_id);
        }
    }
}

/// 0xDD sub 5 — Viewpoints of the area being discovered.
pub fn send_map_discovery_area(
    msg: &mut OutputMessage,
    area_id: u16,
    active: bool,
    target: u8,
    points: &[(Position, u8)],
) {
    msg.write_u8(0xDD);
    msg.write_u8(5);
    msg.write_u16(area_id);
    msg.write_u8(u8::from(active));
    msg.write_u8(target);
    msg.write_u8(points.len().min(u8::MAX as usize) as u8);
    for (position, state) in points.iter().take(u8::MAX as usize) {
        msg.write_position(position);
        msg.write_u8(*state);
    }
}

/// 0xDD sub 9 — Donations for the improved respawn of each area.
pub fn send_map_donations(msg: &mut OutputMessage, goal: u64, donations: &[DiscoveryDonation]) {
    msg.write_u8(0xDD);
    msg.write_u8(9);
    msg.write_u64(goal);
    msg.write_u8(donations.len().min(u8::MAX as usize) as u8);
    for donation in donations.iter().take(u8::MAX as usize) {
        msg.write_u16(donation.area_id);
        msg.write_u8(u8::from(donation.improved_respawn));
        msg.write_u64(donation.donated);
    }
}

/// 0xDD sub 10 — Area the player is standing in.
pub fn send_map_current_area(msg: &mut OutputMessage, area_id: u16) {
    msg.write_u8(0xDD);
    msg.write_u8(10);
    msg.write_u16(area_id);
}

/// 0xDD sub 11 — Area the player is discovering (0 = none).
pub fn send_map_exploring_area(msg: &mut OutputMessage, area_id: u16) {
    msg.write_u8(0xDD);
    msg.write_u8(11);
    msg.write_u16(area_id);
}

/// Numbers of the boss difficulty window. The names are what the client shows;
/// the first, second and fourth have no known meaning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BossDifficultyWindow {
    pub selected: u8,
    pub field1: u32,
    pub field2: u8,
    pub race_id: u16,
    pub field4: u16,
    pub group_highest: u16,
    pub personal_highest: u16,
    pub bad_luck: u32,
    pub banners: [String; 5],
    pub drawbacks: Vec<String>,
    pub benefits: Vec<String>,
}

/// 0x2F — Open the boss difficulty window.
pub fn send_boss_difficulty_selection(msg: &mut OutputMessage, window: &BossDifficultyWindow) {
    msg.write_u8(0x2F);
    msg.write_u8(window.selected);
    msg.write_u32(window.field1);
    msg.write_u8(window.field2);
    msg.write_u16(window.race_id);
    msg.write_u16(window.field4);
    msg.write_u16(window.group_highest);
    msg.write_u16(window.personal_highest);
    msg.write_u32(window.bad_luck);
    for banner in &window.banners {
        msg.write_string(banner);
    }
    msg.write_u16(0);
    for mods in [&window.drawbacks, &window.benefits] {
        msg.write_u8(mods.len().min(u8::MAX as usize) as u8);
        for text in mods.iter().take(u8::MAX as usize) {
            msg.write_string(text);
        }
    }
}

/// 0x2F — Close the boss difficulty window.
pub fn send_boss_difficulty_close(msg: &mut OutputMessage) {
    msg.write_u8(0x2F);
    msg.write_u8(0x01);
}

/// 0xDB — Ask for a hireling's new name.
pub fn send_hireling_name_change(msg: &mut OutputMessage, creature_id: u32, object_id: u32) {
    msg.write_u8(0xDB);
    msg.write_u32(creature_id);
    msg.write_u32(object_id);
}

/// 0x60 — Wheel of Destiny grade of each upgraded spell, `(spell_id, grade)`.
pub fn send_spell_data_modification(msg: &mut OutputMessage, grades: &[(u16, u32)]) {
    msg.write_u8(0x60);
    msg.write_u16(grades.len() as u16);
    for &(spell_id, grade) in grades {
        msg.write_u16(spell_id);
        msg.write_u8(0); // SpellDataModification: WHEEL_GRADE
        msg.write_u32(grade);
    }
}

/// 0xC5 — A gem was revealed in the gem atelier.
pub fn send_gem_revealed(msg: &mut OutputMessage, gem_index: u16) {
    msg.write_u8(0xC5);
    msg.write_u16(gem_index);
}

/// 0xAE — Editor of the guild message, for the leader.
pub fn send_edit_guild_message(msg: &mut OutputMessage, message: &str) {
    msg.write_u8(0xAE);
    msg.write_string(message);
}

/// 0x81 — Text of a readable item, for the report window.
pub fn send_text_for_report(msg: &mut OutputMessage, text_id: u32, text: &str, author: &str) {
    msg.write_u8(0x81);
    msg.write_u32(text_id);
    msg.write_string(text);
    msg.write_string(author);
}

// ════════════════════════════════════════════════════════════════════════════════
// 18j. MORTE / RESPAWN
// ════════════════════════════════════════════════════════════════════════════════

/// 0x28 SERVER_DEATH — janela de morte/re-login.
/// Formato CORRETO (OTClient parseDeath + C++ sendReLoginWindow):
///   u8  death_type           (0=regular, 1=blessed)
///   u8  penalty              (somente se death_type==0: unfair fight reduction 0-100)
///   u8  use_death_redemption (bool, client >= 1281)
/// Delega para send_relogin_window que já tem formato correto.
pub fn send_death_window(
    msg: &mut OutputMessage,
    unfair_fight_reduction: u8,
    use_death_redemption: bool,
) {
    send_relogin_window(msg, unfair_fight_reduction, use_death_redemption);
}

// ════════════════════════════════════════════════════════════════════════════════
// 18b. CONTAINERS
// ════════════════════════════════════════════════════════════════════════════════

/// 0x6E — Abrir container (SERVER_OPEN_CONTAINER).
/// Formato validado contra Canary C++ protocolgame.cpp:5107 (Tibia 15.23, not oldProtocol).
pub fn send_open_container(
    msg: &mut OutputMessage,
    cid: u8,
    container_type_id: u16,
    name: &str,
    capacity: u8,
    has_parent: bool,
    is_movable: bool,
    is_held_by_player: bool,
    items: &[crate::items::item::Item],
) {
    msg.write_u8(0x6E);
    msg.write_u8(cid);
    add_item(msg, container_type_id);
    msg.write_string(name);
    msg.write_u8(capacity);
    msg.write_u8(if has_parent { 1 } else { 0 });
    msg.write_u8(0x00); // depot search = false
    msg.write_u8(0x01); // isUnlocked = true (drag and drop habilitado)
    msg.write_u8(0x00); // hasPagination = false
    let item_count = items.len() as u16;
    msg.write_u16(item_count); // total items
    msg.write_u16(0x00); // firstIndex = 0
    let visible = item_count.min(capacity as u16) as u8;
    msg.write_u8(visible);
    for item in &items[..visible as usize] {
        add_item_with_item(msg, item);
    }
    // Categorias do container (não-store-inbox): two zero bytes
    msg.write_u8(0x00);
    msg.write_u8(0x00);
    // Opções de menu do container
    msg.write_u8(if is_movable { 1 } else { 0 });
    msg.write_u8(if is_held_by_player { 1 } else { 0 });
}

// ════════════════════════════════════════════════════════════════════════════════
// 19. HELPERS INTERNOS
// ════════════════════════════════════════════════════════════════════════════════

/// Get forge tier bonus from an equipped item slot.
/// C++ IOForge::calculateTierMultiplier: tier * factor per slot.
fn get_forge_bonus(player: &Player, slot: usize, factor: f64) -> f64 {
    player
        .inventory
        .get(slot)
        .and_then(|s| s.as_ref())
        .map(|item| item.tier as f64 * factor)
        .unwrap_or(0.0)
}

/// Convert internal CombatType index to CIPBIA element index for client.
/// C++ combatTypeToIndex mapping.
fn cipbia_element(combat_type: u8) -> u8 {
    match combat_type {
        0 => 0,  // None → Physical
        1 => 0,  // Physical
        2 => 5,  // Energy
        3 => 3,  // Earth/Poison
        4 => 1,  // Fire
        5 => 0,  // LifeDrain → Physical
        6 => 0,  // ManaDrain → Physical
        7 => 6,  // Healing
        8 => 0,  // Drown → Physical
        9 => 4,  // Ice
        10 => 7, // Holy
        11 => 8, // Death
        12 => 0, // undefined
        13 => 0, // undefined
        _ => 0,
    }
}

/// Escreve um double no formato addDouble do Canary (precision u8 + encoded u32).
pub fn add_double(msg: &mut OutputMessage, value: f64, precision: u8) {
    msg.write_u8(precision);
    // C++: (value * pow(SCALING_BASE, precision)) + INT32_MAX
    // SCALING_BASE = 10, INT32_MAX = 0x7FFFFFFF = 2147483647
    let scale = 10f64.powi(precision as i32);
    let encoded = ((value * scale) as i64 + 0x7FFFFFFFi64) as u32;
    msg.write_u32(encoded);
}

/// Escreve outfit no stream do protocolo.
fn add_outfit(msg: &mut OutputMessage, outfit: &Outfit) {
    msg.write_u16(outfit.look_type);
    if outfit.look_type != 0 {
        msg.write_u8(outfit.look_head);
        msg.write_u8(outfit.look_body);
        msg.write_u8(outfit.look_legs);
        msg.write_u8(outfit.look_feet);
        msg.write_u8(outfit.look_addons);
    } else {
        msg.write_u16(outfit.look_type_ex);
    }
    msg.write_u16(outfit.look_mount);
    if outfit.look_mount != 0 {
        msg.write_u8(outfit.look_mount_head);
        msg.write_u8(outfit.look_mount_body);
        msg.write_u8(outfit.look_mount_legs);
        msg.write_u8(outfit.look_mount_feet);
    }
}

/// Escreve outfit SEM mount (C++ AddOutfit com addMount=false).
/// Usado em cyclopedia base info e inspection.
fn add_outfit_no_mount(msg: &mut OutputMessage, outfit: &Outfit) {
    msg.write_u16(outfit.look_type);
    if outfit.look_type != 0 {
        msg.write_u8(outfit.look_head);
        msg.write_u8(outfit.look_body);
        msg.write_u8(outfit.look_legs);
        msg.write_u8(outfit.look_feet);
        msg.write_u8(outfit.look_addons);
    } else {
        msg.write_u16(outfit.look_type_ex);
    }
}

/// Escreve item no stream do protocolo com count e tier opcionais.
/// Mapeia para C++ ProtocolGame::AddItem(msg, id, count, tier) — overload "by ID".
/// Ordem dos bytes DEVE ser exata: stackable, fluid, container, podium, tier, expire, wearout, wrapkit.
pub fn add_item_with_count(msg: &mut OutputMessage, item_id: u16, count: u8, tier: u8) {
    use crate::io::appearances::get_appearance_flags;
    use crate::items::item_type::get_item_type;

    if item_id == 0 {
        return;
    }

    msg.write_u16(item_id);

    let flags = match get_appearance_flags(item_id) {
        Some(f) => f,
        None => return,
    };

    if flags.stackable {
        msg.write_u8(count);
    }
    if flags.splash || flags.fluid_container {
        msg.write_u8(count); // fluid type = count parameter
    }
    if flags.container {
        msg.write_u8(0x00);
    }
    if flags.is_podium {
        msg.write_u16(0);
        msg.write_u16(0);
        msg.write_u16(0);
        msg.write_u8(2);
        msg.write_u8(0x01);
    }
    if flags.upgradeable {
        msg.write_u8(tier);
    }
    if flags.expire || flags.expire_stop || flags.clock_expire {
        let decay_time = get_item_type(item_id).map(|it| it.decay_time).unwrap_or(0);
        msg.write_u32(decay_time);
        msg.write_u8(0x01);
    }
    if flags.wearout {
        let charges = get_item_type(item_id)
            .map(|it| it.charges as u32)
            .unwrap_or(0);
        msg.write_u32(charges);
        msg.write_u8(0x01);
    }
    if flags.is_wrap_kit {
        msg.write_u16(0x00);
    }
}

/// Escreve item no stream do protocolo (count=1, tier=0 defaults).
fn add_item(msg: &mut OutputMessage, item_id: u16) {
    use crate::io::appearances::get_appearance_flags;
    use crate::items::item_type::get_item_type;

    if item_id == 0 {
        tracing::warn!("add_item: item_id 0 ignorado");
        return;
    }

    msg.write_u16(item_id);

    let flags = match get_appearance_flags(item_id) {
        Some(f) => f,
        None => {
            tracing::trace!("add_item: {} sem flags no appearances", item_id);
            return;
        }
    };

    if flags.expire
        || flags.expire_stop
        || flags.clock_expire
        || flags.wearout
        || flags.upgradeable
        || flags.is_podium
        || flags.is_wrap_kit
    {
        tracing::info!(
            "add_item: id={} expire={} expire_stop={} clock_expire={} wearout={} upgradeable={} podium={} wrapkit={}",
            item_id, flags.expire, flags.expire_stop, flags.clock_expire,
            flags.wearout, flags.upgradeable, flags.is_podium, flags.is_wrap_kit
        );
    }

    // 1) Stackable: u8 count
    if flags.stackable {
        msg.write_u8(1);
    }

    // 2) Splash ou fluid container: u8 fluid type
    if flags.splash || flags.fluid_container {
        msg.write_u8(0);
    }

    // 3) Container: u8 container special type
    if flags.container {
        msg.write_u8(0x00); // ContainerSpecial_t::None
    }

    // 4) Podium (show_off_socket): outfit + mount + direction + visible
    if flags.is_podium {
        msg.write_u16(0); // lookType = 0 (sem outfit)
        msg.write_u16(0); // lookTypeEx = 0
        msg.write_u16(0); // lookMount = 0
        msg.write_u8(2); // direction = south
        msg.write_u8(0x01); // visible
    }

    // 5) Upgrade classification: u8 tier
    if flags.upgradeable {
        msg.write_u8(0);
    }

    // 6) Expire / expire stop / clock expire: u32 decay_time + u8 brand_new
    if flags.expire || flags.expire_stop || flags.clock_expire {
        let decay_time = get_item_type(item_id).map(|it| it.decay_time).unwrap_or(0);
        msg.write_u32(decay_time);
        msg.write_u8(0x01);
    }

    // 7) Wear out: u32 charges + u8 brand_new
    if flags.wearout {
        let charges = get_item_type(item_id)
            .map(|it| it.charges as u32)
            .unwrap_or(0);
        msg.write_u32(charges);
        msg.write_u8(0x01);
    }

    // 8) Wrap kit (deco kit): u16 unwrap_id
    if flags.is_wrap_kit {
        msg.write_u16(0x00);
    }
}

/// Escreve item com atributos REAIS de uma instância de Item (inventário, containers).
/// Usa valores do Item em vez de defaults — contagem real, tier real, fluid real, charges reais.
/// Mapeia para C++ ProtocolGame::AddItem(msg, item) — overload "by Item".
fn add_item_with_item(msg: &mut OutputMessage, item: &crate::items::item::Item) {
    use crate::io::appearances::get_appearance_flags;

    let type_id = item.type_id;
    if type_id == 0 {
        return;
    }

    msg.write_u16(type_id);

    let default_flags = crate::io::appearances::AppearanceItemFlags::default();
    let flags = get_appearance_flags(type_id).unwrap_or(&default_flags);

    // 1) Stackable: contagem real (arrows=100, gold=500, etc.)
    if flags.stackable {
        msg.write_u8(item.count.min(255) as u8);
    }

    // 2) Splash ou fluid container: fluid type real
    if flags.splash || flags.fluid_container {
        // fluid_type vem do item; para itens carregados do DB o count é o subType (fluid)
        // Se fluid_type foi setado explicitamente, usa ele; senão usa count
        let fluid = if item.fluid_type > 0 {
            item.fluid_type
        } else {
            item.count.min(255) as u8
        };
        msg.write_u8(fluid);
    }

    // 3) Container: None (0x00)
    if flags.container {
        msg.write_u8(0x00);
    }

    // 4) Podium: outfit vazio
    if flags.is_podium {
        msg.write_u16(0); // lookType = 0
        msg.write_u16(0); // lookTypeEx = 0
        msg.write_u16(0); // lookMount = 0
        msg.write_u8(2); // direction = south
        msg.write_u8(0x01); // visible
    }

    // 5) Upgrade classification: tier real (forge tier)
    if flags.upgradeable {
        msg.write_u8(item.tier);
    }

    // 6) Expire: duração real (segundos restantes)
    // C++ ProtocolGame::AddItem(msg, item): msg.add<uint32_t>(item->getDuration() / 1000).
    // Rust item.duration é em milissegundos (decayTime * 1000) — converter para segundos.
    if flags.expire || flags.expire_stop || flags.clock_expire {
        let max_decay_secs = crate::items::item_type::get_item_type(type_id)
            .map(|it| it.decay_time)
            .unwrap_or(0);
        let decay_secs = if item.duration > 0 {
            (item.duration as u32) / 1000
        } else {
            max_decay_secs
        };
        msg.write_u32(decay_secs);
        // brandNew: 1 se duration == decayTime (item nunca foi usado), 0 caso contrário — C++ match
        msg.write_u8(if decay_secs == max_decay_secs && max_decay_secs > 0 {
            0x01
        } else {
            0x00
        });
    }

    // 7) Wear out: charges reais
    if flags.wearout {
        let charges = if item.charges > 0 {
            item.charges as u32
        } else {
            crate::items::item_type::get_item_type(type_id)
                .map(|it| it.charges as u32)
                .unwrap_or(0)
        };
        let max_charges = crate::items::item_type::get_item_type(type_id)
            .map(|it| it.charges as u32)
            .unwrap_or(0);
        msg.write_u32(charges);
        // brandNew: 1 se item está com charges completas
        msg.write_u8(if charges >= max_charges && max_charges > 0 {
            0x01
        } else {
            0x00
        });
    }

    // 8) Wrap kit: 0x00 (unwrapId não implementado ainda)
    if flags.is_wrap_kit {
        msg.write_u16(0x00);
    }
}

// ── Map helpers internos ───────────────────────────────────────────────────────

fn get_floor_description(
    msg: &mut OutputMessage,
    center: &Position,
    z: u8,
    skip: &mut i32,
    map: &Map,
    creature: &Creature,
) {
    let z_offset = center.z as i32 - z as i32;
    let start_x = center.x as i32 - 8 + z_offset;
    let start_y = center.y as i32 - 6 + z_offset;

    for x in start_x..start_x + 18 {
        for y in start_y..start_y + 14 {
            let has_tile = if x >= 0 && y >= 0 && x <= u16::MAX as i32 && y <= u16::MAX as i32 {
                let pos = Position::new(x as u16, y as u16, z);
                map.get_tile(&pos)
            } else {
                None
            };

            if let Some(tile) = has_tile {
                if *skip >= 0 {
                    msg.write_u8(*skip as u8);
                    msg.write_u8(0xFF);
                }
                *skip = 0;
                let creatures_here: Vec<&Creature> = if creature.position.x == x as u16
                    && creature.position.y == y as u16
                    && creature.position.z == z
                {
                    vec![creature]
                } else {
                    vec![]
                };

                get_tile_description_for_viewer(
                    msg,
                    tile,
                    &creatures_here,
                    creature.id,
                    &creature.position,
                );
            } else {
                *skip += 1;
                if *skip == 0xFF {
                    msg.write_u8(0xFF);
                    msg.write_u8(0xFF);
                    *skip = -1;
                }
            }
        }
    }
}

/// Escreve um TileItem com subtype real (count para stackable, fluid para fluid container).
fn add_tile_item_desc(msg: &mut OutputMessage, type_id: u16, subtype: u8) {
    use crate::io::appearances::get_appearance_flags;
    use crate::items::item_type::get_item_type;

    if type_id == 0 {
        return;
    }
    msg.write_u16(type_id);

    let flags = match get_appearance_flags(type_id) {
        Some(f) => f,
        None => return,
    };

    if flags.stackable {
        msg.write_u8(subtype.max(1));
    }
    if flags.splash || flags.fluid_container {
        msg.write_u8(subtype);
    }
    if flags.container {
        msg.write_u8(0x00);
    }
    if flags.is_podium {
        msg.write_u16(0);
        msg.write_u16(0);
        msg.write_u16(0);
        msg.write_u8(2);
        msg.write_u8(0x01);
    }
    if flags.upgradeable {
        msg.write_u8(0);
    }
    if flags.expire || flags.expire_stop || flags.clock_expire {
        let decay = get_item_type(type_id).map(|it| it.decay_time).unwrap_or(0);
        msg.write_u32(decay);
        msg.write_u8(0x01);
    }
    if flags.wearout {
        let charges = get_item_type(type_id)
            .map(|it| it.charges as u32)
            .unwrap_or(0);
        msg.write_u32(charges);
        msg.write_u8(0x01);
    }
    if flags.is_wrap_kit {
        msg.write_u16(0x00);
    }
}

/// C++ GetTileDescription: garantia de que o player é visível no próprio tile.
/// Se count atinge 9 no tile do player, para de adicionar items para reservar slot pro player.
/// `viewer_id` e `viewer_pos`: ID e posição do jogador que está vendo o mapa.
fn get_tile_description(msg: &mut OutputMessage, tile: &Tile, creatures_on_tile: &[&Creature]) {
    get_tile_description_for_viewer(msg, tile, creatures_on_tile, 0, &Position::default());
}

fn get_tile_description_for_viewer(
    msg: &mut OutputMessage,
    tile: &Tile,
    creatures_on_tile: &[&Creature],
    viewer_id: CreatureId,
    viewer_pos: &Position,
) {
    use crate::io::appearances::is_item_on_top;
    let mut count: usize = 0;
    let is_player_tile = viewer_id != 0 && tile.position == *viewer_pos;

    // 1) Ground item
    if let Some(ground_id) = tile.ground {
        if has_client_appearance(ground_id as u16) {
            add_item(msg, ground_id as u16);
            count += 1;
        }
    }

    // 2) Top items (clip/bottom/top flags) — antes das criaturas
    for item in &tile.items {
        if count >= 10 {
            break;
        }
        // C++: se tile do player e count == 9, para para reservar slot pro player
        if is_player_tile && count >= 9 {
            break;
        }
        if is_item_on_top(item.type_id) && has_client_appearance(item.type_id) {
            add_tile_item_desc(msg, item.type_id, item.subtype);
            count += 1;
        }
    }

    // 3) Creatures (C++ iterates all creatures in reverse order)
    // C++: se tile do player e count == 9 e player não foi adicionado, força player primeiro
    let mut player_added = false;
    for c in creatures_on_tile {
        if count >= 10 {
            break;
        }
        if is_player_tile && count == 9 && !player_added && c.id != viewer_id {
            // Skip non-player creatures at slot 9 to reserve for player
            continue;
        }
        add_creature(msg, c, false, 0);
        count += 1;
        if c.id == viewer_id {
            player_added = true;
        }
    }

    // 4) Regular items (sem clip/bottom/top) — depois das criaturas
    for item in &tile.items {
        if count >= 10 {
            break;
        }
        if !is_item_on_top(item.type_id) && has_client_appearance(item.type_id) {
            add_tile_item_desc(msg, item.type_id, item.subtype);
            count += 1;
        }
    }
}

enum SliceDirection {
    North,
    East,
    South,
    West,
}

fn get_map_slice(
    msg: &mut OutputMessage,
    center: &Position,
    map: &Map,
    creature: &Creature,
    direction: SliceDirection,
) {
    let (start_z, end_z, z_step): (i8, i8, i8) = if center.z > 7 {
        let start = (center.z as i8 - 2).max(0);
        let end = (center.z as i8 + 2).min(15);
        (start, end, 1)
    } else {
        (7, 0, -1)
    };

    let mut skip: i32 = -1;
    let mut z = start_z;
    loop {
        let z_offset = center.z as i32 - z as i32;
        match direction {
            SliceDirection::North => {
                let y = center.y as i32 - 6 + z_offset;
                let start_x = center.x as i32 - 8 + z_offset;
                for x in start_x..start_x + 18 {
                    write_tile_at(msg, x, y, z as u8, &mut skip, map, creature);
                }
            }
            SliceDirection::South => {
                let y = center.y as i32 + 7 + z_offset;
                let start_x = center.x as i32 - 8 + z_offset;
                for x in start_x..start_x + 18 {
                    write_tile_at(msg, x, y, z as u8, &mut skip, map, creature);
                }
            }
            SliceDirection::East => {
                let x = center.x as i32 + 9 + z_offset;
                let start_y = center.y as i32 - 6 + z_offset;
                for y in start_y..start_y + 14 {
                    write_tile_at(msg, x, y, z as u8, &mut skip, map, creature);
                }
            }
            SliceDirection::West => {
                let x = center.x as i32 - 8 + z_offset;
                let start_y = center.y as i32 - 6 + z_offset;
                for y in start_y..start_y + 14 {
                    write_tile_at(msg, x, y, z as u8, &mut skip, map, creature);
                }
            }
        }
        if z == end_z {
            break;
        }
        z += z_step;
    }

    if skip >= 0 {
        msg.write_u8(skip as u8);
        msg.write_u8(0xFF);
    }
}

fn write_tile_at(
    msg: &mut OutputMessage,
    x: i32,
    y: i32,
    z: u8,
    skip: &mut i32,
    map: &Map,
    creature: &Creature,
) {
    let has_tile = if x >= 0 && y >= 0 && x <= u16::MAX as i32 && y <= u16::MAX as i32 {
        map.get_tile(&Position::new(x as u16, y as u16, z))
    } else {
        None
    };

    if let Some(tile) = has_tile {
        if *skip >= 0 {
            msg.write_u8(*skip as u8);
            msg.write_u8(0xFF);
        }
        *skip = 0;
        let creatures_here: Vec<&Creature> = if creature.position.x == x as u16
            && creature.position.y == y as u16
            && creature.position.z == z
        {
            vec![creature]
        } else {
            vec![]
        };

        get_tile_description_for_viewer(
            msg,
            tile,
            &creatures_here,
            creature.id,
            &creature.position,
        );
    } else {
        *skip += 1;
        if *skip == 0xFF {
            msg.write_u8(0xFF);
            msg.write_u8(0xFF);
            *skip = -1;
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// 20. FLOOR/MAP HELPERS (absolute coordinates — para floor change)
// ════════════════════════════════════════════════════════════════════════════════

/// GetFloorDescription com coordenadas absolutas (como C++ GetFloorDescription).
/// Usado por MoveUpCreature/MoveDownCreature.
#[allow(dead_code)]
fn get_floor_description_abs(
    msg: &mut OutputMessage,
    start_x: i32,
    start_y: i32,
    z: u8,
    width: i32,
    height: i32,
    skip: &mut i32,
    map: &Map,
    creature: &Creature,
) {
    get_floor_description_with_offset(
        msg, start_x, start_y, z, width, height, 0, skip, map, creature,
    );
}

/// Like get_floor_description_abs but with an offset applied to both x and y tile lookups.
/// Matches C++ GetFloorDescription which uses: tile = getTile(x + nx + offset, y + ny + offset, z)
fn get_floor_description_with_offset(
    msg: &mut OutputMessage,
    start_x: i32,
    start_y: i32,
    z: u8,
    width: i32,
    height: i32,
    offset: i32,
    skip: &mut i32,
    map: &Map,
    creature: &Creature,
) {
    for nx in 0..width {
        for ny in 0..height {
            write_tile_at(
                msg,
                start_x + nx + offset,
                start_y + ny + offset,
                z,
                skip,
                map,
                creature,
            );
        }
    }
}

/// GetMapDescription com coordenadas absolutas (como C++ GetMapDescription).
/// Itera sobre floors visíveis e escreve tiles.
#[allow(dead_code)]
fn get_map_description_abs(
    msg: &mut OutputMessage,
    start_x: i32,
    start_y: i32,
    z: u8,
    width: i32,
    height: i32,
    map: &Map,
    creature: &Creature,
) {
    use crate::utils::constants::{MAP_INIT_SURFACE_LAYER, MAP_LAYER_VIEW_LIMIT, MAP_MAX_LAYERS};

    let (z_start, z_end, z_step): (i8, i8, i8) = if z > MAP_INIT_SURFACE_LAYER as u8 {
        let start = (z as i8 - MAP_LAYER_VIEW_LIMIT).max(0);
        let end = (z as i8 + MAP_LAYER_VIEW_LIMIT).min(MAP_MAX_LAYERS - 1);
        (start, end, 1)
    } else {
        (7, 0, -1)
    };

    let mut skip: i32 = -1;
    let mut cz = z_start;
    loop {
        // C++: GetFloorDescription(msg, x, y, nz, width, height, z - nz, skip)
        // O offset z - nz é aplicado a x e y para deslocar a vista por floor.
        let offset = z as i32 - cz as i32;
        get_floor_description_with_offset(
            msg, start_x, start_y, cz as u8, width, height, offset, &mut skip, map, creature,
        );
        if cz == z_end {
            break;
        }
        cz += z_step;
    }

    if skip >= 0 {
        msg.write_u8(skip as u8);
        msg.write_u8(0xFF);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Team Finder (Leader/Member windows)
// ════════════════════════════════════════════════════════════════════════════════

/// Membro de uma listagem de team finder, no formato esperado pelo client.
/// `(guid, name, level, vocation_client_id, status)`.
pub type TeamFinderMember<'a> = (u32, &'a str, u16, u8, u8);

/// 0x2C — sendLeaderTeamFinder (leader window).
///
/// `reset=true` envia apenas `[0x2C, 0x01]` para sinalizar ao client que a
/// listing foi removida (C++ tambem chama `removeTeamFinderListed` no envio).
///
/// Quando `reset=false`, escreve a struct completa: criterios + lista de
/// membros (sempre incluindo o leader como primeiro entry, status fixo `3`).
///
/// `team_type_payload` deve corresponder ao C++:
///   - team_type 1 (boss):  `[boss_id u16]`
///   - team_type 2 (hunt):  `[hunt_type u16, hunt_area u16]`
///   - team_type 3 (quest): `[quest_id u16]`
///   - outro:               vazio
#[allow(clippy::too_many_arguments)]
pub fn send_leader_team_finder(
    msg: &mut OutputMessage,
    reset: bool,
    min_level: u16,
    max_level: u16,
    vocation_ids: u8,
    team_slots: u16,
    free_slots: u16,
    timestamp: u32,
    team_type: u8,
    team_type_payload: &[u8],
    leader: TeamFinderMember,
    members: &[TeamFinderMember],
) {
    msg.write_u8(0x2C);
    msg.write_u8(if reset { 1 } else { 0 });
    if reset {
        return;
    }

    msg.write_u16(min_level);
    msg.write_u16(max_level);
    msg.write_u8(vocation_ids);
    msg.write_u16(team_slots);
    msg.write_u16(free_slots);
    msg.write_u32(timestamp);
    msg.write_u8(team_type);
    msg.write_bytes(team_type_payload);

    // Total members (leader + listed members already filtered to online only).
    let total = 1u16 + members.len() as u16;
    msg.write_u16(total);

    // Leader entry
    let (lid, lname, llevel, lvoc, _) = leader;
    msg.write_u32(lid);
    msg.write_string(lname);
    msg.write_u16(llevel);
    msg.write_u8(lvoc);
    msg.write_u8(3); // C++ hardcodes leader status as 3 (accepted)

    // Member count + entries (already filtered to online players only).
    msg.write_u8(members.len() as u8);
    for &(id, name, level, voc, status) in members {
        msg.write_u32(id);
        msg.write_string(name);
        msg.write_u16(level);
        msg.write_u8(voc);
        msg.write_u8(status);
    }
}

/// Entrada de uma listing no member-finder window.
/// `(leader_guid, leader_name, min_level, max_level, vocation_ids, team_slots,
/// filled_slots, timestamp, team_type, team_type_payload, my_status)`.
pub struct TeamFinderListing<'a> {
    pub leader_guid: u32,
    pub leader_name: &'a str,
    pub min_level: u16,
    pub max_level: u16,
    pub vocation_ids: u8,
    pub team_slots: u16,
    pub filled_slots: u16,
    pub timestamp: u32,
    pub team_type: u8,
    pub team_type_payload: &'a [u8],
    pub my_status: u8,
}

/// 0x2D — sendTeamFinderList (member window).
///
/// `exceeded`: true sinaliza ao client que ele excedeu rate limit (C++ envia
/// como bool — comportamento atual no Rust deve enviar 0).
pub fn send_team_finder_list(
    msg: &mut OutputMessage,
    exceeded: bool,
    listings: &[TeamFinderListing],
) {
    msg.write_u8(0x2D);
    msg.write_u8(if exceeded { 1 } else { 0 });
    msg.write_u16(listings.len() as u16);
    for l in listings {
        msg.write_u32(l.leader_guid);
        msg.write_string(l.leader_name);
        msg.write_u16(l.min_level);
        msg.write_u16(l.max_level);
        msg.write_u8(l.vocation_ids);
        msg.write_u16(l.team_slots);
        msg.write_u16(l.filled_slots);
        msg.write_u32(l.timestamp);
        msg.write_u8(l.team_type);
        msg.write_bytes(l.team_type_payload);
        msg.write_u8(l.my_status);
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Testes
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::creature::VocationType;

    fn bytes_from_hex(hex: &str) -> Vec<u8> {
        hex.split_whitespace()
            .map(|chunk| u8::from_str_radix(chunk, 16).unwrap())
            .collect()
    }

    fn read_u8(bytes: &[u8], cursor: &mut usize) -> u8 {
        let value = bytes[*cursor];
        *cursor += 1;
        value
    }

    fn read_u16(bytes: &[u8], cursor: &mut usize) -> u16 {
        let value = u16::from_le_bytes([bytes[*cursor], bytes[*cursor + 1]]);
        *cursor += 2;
        value
    }

    fn read_u32(bytes: &[u8], cursor: &mut usize) -> u32 {
        let value = u32::from_le_bytes([
            bytes[*cursor],
            bytes[*cursor + 1],
            bytes[*cursor + 2],
            bytes[*cursor + 3],
        ]);
        *cursor += 4;
        value
    }

    fn read_string(bytes: &[u8], cursor: &mut usize) -> String {
        let len = read_u16(bytes, cursor) as usize;
        let value = std::str::from_utf8(&bytes[*cursor..*cursor + len])
            .unwrap()
            .to_string();
        *cursor += len;
        value
    }

    fn ensure_vocations_loaded_for_tests() {
        crate::io::xml::VOCATIONS.get_or_init(|| {
            crate::io::xml::load_vocations(&project_xml_path("vocations.xml")).unwrap()
        });
    }

    #[test]
    fn test_send_world_light() {
        let mut msg = OutputMessage::new();
        send_world_light(&mut msg, 215, 215);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x82);
        assert_eq!(bytes[1], 215);
        assert_eq!(bytes[2], 215);
    }

    #[test]
    fn test_add_double() {
        let mut msg = OutputMessage::new();
        add_double(&mut msg, 857.36, 3);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 3);
        let val = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
        assert_eq!(val, 2148341007);
    }

    #[test]
    fn test_tibia_time() {
        let mut msg = OutputMessage::new();
        send_tibia_time(&mut msg, 12, 30);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xEF);
        assert_eq!(bytes[1], 12);
        assert_eq!(bytes[2], 30);
    }

    #[test]
    fn test_send_text_message() {
        let mut msg = OutputMessage::new();
        send_text_message(&mut msg, 0x13, "Hello");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 0x13);
    }

    #[test]
    fn test_send_cancel_target() {
        let mut msg = OutputMessage::new();
        send_cancel_target(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xA3);
        assert_eq!(
            u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]),
            0
        );
    }

    #[test]
    fn test_send_creature_health() {
        let mut msg = OutputMessage::new();
        send_creature_health(&mut msg, 42, 75);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8C);
        assert_eq!(
            u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]),
            42
        );
        assert_eq!(bytes[5], 75);
    }

    #[test]
    fn test_send_ping() {
        let mut msg = OutputMessage::new();
        send_ping(&mut msg);
        assert_eq!(msg.as_bytes()[0], 0x1D);
    }

    #[test]
    fn test_send_close_container() {
        let mut msg = OutputMessage::new();
        send_close_container(&mut msg, 5);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x6F);
        assert_eq!(bytes[1], 5);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 33d — unit tests byte-a-byte para helpers de serializacao
    //
    // Cobertura Fase 1+2 do escopo `send.rs`. Cada helper testado em casos
    // normais, edge cases e branches condicionais. Goldens calculados a
    // mao a partir do C++ Canary `protocolgame.cpp`.
    // ════════════════════════════════════════════════════════════════════

    use super::super::view_context::{PlayerViewContext, WorldType};

    // ── 0x6D send_creature_move ────────────────────────────────────────

    #[test]
    fn send_creature_move_basic() {
        // Caso normal: andar leste 1 tile no mesmo z
        let mut msg = OutputMessage::new();
        let old = Position::new(100, 100, 7);
        let new = Position::new(101, 100, 7);
        send_creature_move(&mut msg, &old, 1, &new);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 1 + 5 + 1 + 5);
        assert_eq!(bytes[0], 0x6D);
        // old position
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 100);
        assert_eq!(u16::from_le_bytes([bytes[3], bytes[4]]), 100);
        assert_eq!(bytes[5], 7);
        // old stack_pos
        assert_eq!(bytes[6], 1);
        // new position
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 101);
        assert_eq!(u16::from_le_bytes([bytes[9], bytes[10]]), 100);
        assert_eq!(bytes[11], 7);
    }

    #[test]
    fn send_creature_move_diagonal() {
        // Diagonal NE — old/new diferem em x e y
        let mut msg = OutputMessage::new();
        let old = Position::new(50, 50, 7);
        let new = Position::new(51, 49, 7);
        send_creature_move(&mut msg, &old, 0, &new);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x6D);
        assert_eq!(bytes[6], 0); // stack_pos
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 51);
        assert_eq!(u16::from_le_bytes([bytes[9], bytes[10]]), 49);
    }

    #[test]
    fn send_creature_move_max_valid_stack_pos() {
        // stack_pos = 9 e o maximo valido (< 10). Nao deve panicar.
        let mut msg = OutputMessage::new();
        let old = Position::new(1000, 1000, 7);
        let new = Position::new(1001, 1000, 7);
        send_creature_move(&mut msg, &old, 9, &new);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x6D);
        assert_eq!(bytes[6], 9);
    }

    #[test]
    #[should_panic(expected = "stack_pos")]
    #[cfg(debug_assertions)]
    fn send_creature_move_invalid_stack_pos_panics_in_debug() {
        // C++ guard: stack_pos >= 10 deve causar full map resync — o caller
        // e responsavel por detectar. Este helper tem `debug_assert!` que
        // panica em debug, no-op em release.
        let mut msg = OutputMessage::new();
        let old = Position::new(100, 100, 7);
        let new = Position::new(101, 100, 7);
        send_creature_move(&mut msg, &old, 10, &new);
    }

    // ── 0x8E send_creature_outfit ──────────────────────────────────────

    fn full_outfit() -> Outfit {
        Outfit {
            look_type: 128,
            look_type_ex: 0,
            look_mount: 369,
            look_head: 78,
            look_body: 88,
            look_legs: 58,
            look_feet: 76,
            look_addons: 3,
            look_mount_head: 10,
            look_mount_body: 20,
            look_mount_legs: 30,
            look_mount_feet: 40,
        }
    }

    #[test]
    fn send_creature_outfit_normal_viewer_keeps_mount() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(128); // normal outfit
        let outfit = full_outfit();
        let mut msg = OutputMessage::new();
        send_creature_outfit(&mut msg, &ctx, 42, &outfit);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8E);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 42);
        // look_type
        assert_eq!(u16::from_le_bytes([bytes[5], bytes[6]]), 128);
        // head/body/legs/feet/addons
        assert_eq!(bytes[7], 78);
        assert_eq!(bytes[8], 88);
        assert_eq!(bytes[9], 58);
        assert_eq!(bytes[10], 76);
        assert_eq!(bytes[11], 3);
        // look_mount preservado
        assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), 369);
        assert_eq!(bytes[14], 10);
        assert_eq!(bytes[15], 20);
        assert_eq!(bytes[16], 30);
        assert_eq!(bytes[17], 40);
    }

    #[test]
    fn send_creature_outfit_support_viewer_strips_mount() {
        // Viewer vestindo outfit 75 (GM) — mount do alvo zerado (replica
        // C++ `newOutfit.lookMount = 0`).
        for support_lt in [75u16, 266, 302] {
            let ctx = PlayerViewContext::new(1, 3).with_outfit(support_lt);
            let outfit = full_outfit();
            let mut msg = OutputMessage::new();
            send_creature_outfit(&mut msg, &ctx, 42, &outfit);
            let bytes = msg.as_bytes();
            assert_eq!(bytes[0], 0x8E, "look_type {support_lt}");
            // look_type ainda 128
            assert_eq!(u16::from_le_bytes([bytes[5], bytes[6]]), 128);
            // look_mount foi para 0
            assert_eq!(
                u16::from_le_bytes([bytes[12], bytes[13]]),
                0,
                "support outfit {support_lt} deveria zerar look_mount"
            );
            // Como look_mount==0, NAO escreve mount_head/body/legs/feet
            // → packet termina logo apos os 2 bytes de look_mount=0
            assert_eq!(bytes.len(), 1 + 4 + 2 + 5 + 2);
        }
    }

    #[test]
    fn send_creature_outfit_look_type_zero_uses_look_type_ex() {
        // look_type=0 → escreve look_type_ex (item-as-outfit, e.g. fly podium)
        let mut outfit = Outfit::default();
        outfit.look_type = 0;
        outfit.look_type_ex = 1234;
        let ctx = PlayerViewContext::new(1, 1).with_outfit(128);
        let mut msg = OutputMessage::new();
        send_creature_outfit(&mut msg, &ctx, 7, &outfit);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8E);
        assert_eq!(u16::from_le_bytes([bytes[5], bytes[6]]), 0); // look_type
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 1234); // look_type_ex
        // Sem mount (default 0)
        assert_eq!(u16::from_le_bytes([bytes[9], bytes[10]]), 0);
    }

    // ── 0x90 send_creature_skull ────────────────────────────────────────

    #[test]
    fn send_creature_skull_pvp_world_skips() {
        // Open-PvP: o packet NAO deve ser escrito (skip silencioso C++).
        let ctx = PlayerViewContext {
            viewer_id: 1,
            group_id: 1,
            world_type: WorldType::Pvp,
            is_ot_client: false,
            viewer_look_type: 0,
        };
        let mut msg = OutputMessage::new();
        send_creature_skull(&mut msg, &ctx, 99, 4);
        assert_eq!(msg.length(), 0, "Pvp world deve skip silencioso");
    }

    #[test]
    fn send_creature_skull_no_pvp_writes() {
        let ctx = PlayerViewContext {
            viewer_id: 1,
            group_id: 1,
            world_type: WorldType::NoPvp,
            is_ot_client: false,
            viewer_look_type: 0,
        };
        let mut msg = OutputMessage::new();
        send_creature_skull(&mut msg, &ctx, 99, 4);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 6);
        assert_eq!(bytes[0], 0x90);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 99);
        assert_eq!(bytes[5], 4); // skull
    }

    #[test]
    fn send_creature_skull_pvp_enforced_writes() {
        let ctx = PlayerViewContext {
            viewer_id: 1,
            group_id: 1,
            world_type: WorldType::PvpEnforced,
            is_ot_client: false,
            viewer_look_type: 0,
        };
        let mut msg = OutputMessage::new();
        send_creature_skull(&mut msg, &ctx, 1234, 5);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x90);
        assert_eq!(bytes[5], 5);
    }

    // ── 0x8D send_creature_light ────────────────────────────────────────

    #[test]
    fn send_creature_light_normal_player_writes_actual() {
        let ctx = PlayerViewContext::new(42, 1); // group=1 (player normal)
        let light = LightInfo { level: 7, color: 215 };
        let mut msg = OutputMessage::new();
        send_creature_light(&mut msg, &ctx, 42, &light);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 7);
        assert_eq!(bytes[0], 0x8D);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 42);
        assert_eq!(bytes[5], 7);
        assert_eq!(bytes[6], 215);
    }

    #[test]
    fn send_creature_light_gm_self_overrides_to_full() {
        // Access player (group >=3) com creature_id == viewer_id → 0xFF/0xFF
        let ctx = PlayerViewContext::new(42, 3); // GM
        let light = LightInfo { level: 0, color: 0 };
        let mut msg = OutputMessage::new();
        send_creature_light(&mut msg, &ctx, 42, &light);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8D);
        assert_eq!(bytes[5], 0xFF);
        assert_eq!(bytes[6], 0xFF);
    }

    #[test]
    fn send_creature_light_gm_other_target_uses_actual() {
        // GM olhando para OUTRO creature → usa light real (nao override)
        let ctx = PlayerViewContext::new(42, 6); // god
        let light = LightInfo { level: 5, color: 100 };
        let mut msg = OutputMessage::new();
        send_creature_light(&mut msg, &ctx, 99, &light); // 99 != 42 (viewer)
        let bytes = msg.as_bytes();
        assert_eq!(bytes[5], 5);
        assert_eq!(bytes[6], 100);
    }

    #[test]
    fn send_creature_light_normal_player_self_no_override() {
        // Player normal (group=1) no proprio cid: NAO override (so GM ganha)
        let ctx = PlayerViewContext::new(42, 1);
        let light = LightInfo { level: 0, color: 0 };
        let mut msg = OutputMessage::new();
        send_creature_light(&mut msg, &ctx, 42, &light);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[5], 0);
        assert_eq!(bytes[6], 0);
    }

    // ── 0x8B+11 send_party_player_mana ──────────────────────────────────

    #[test]
    fn send_party_player_mana_normal() {
        let mut msg = OutputMessage::new();
        send_party_player_mana(&mut msg, 12345, 50);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 1 + 4 + 1 + 1);
        assert_eq!(bytes[0], 0x8B);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 12345);
        assert_eq!(bytes[5], 11); // update type 11 = mana
        assert_eq!(bytes[6], 50);
    }

    #[test]
    fn send_party_player_mana_at_cap_100() {
        let mut msg = OutputMessage::new();
        send_party_player_mana(&mut msg, 1, 100);
        assert_eq!(msg.as_bytes()[6], 100);
    }

    #[test]
    fn send_party_player_mana_above_cap_clamps_to_100() {
        // C++ `std::min<uint8_t>(100, manaPercent)` — valores >100 viram 100
        for raw in [101u8, 150, 200, 255] {
            let mut msg = OutputMessage::new();
            send_party_player_mana(&mut msg, 1, raw);
            assert_eq!(
                msg.as_bytes()[6],
                100,
                "mana_percent={raw} deveria clampar para 100"
            );
        }
    }

    #[test]
    fn send_party_player_mana_zero() {
        let mut msg = OutputMessage::new();
        send_party_player_mana(&mut msg, 7, 0);
        assert_eq!(msg.as_bytes()[6], 0);
    }

    // ── 0xAA send_creature_say / send_private_message ───────────────────

    #[test]
    fn send_creature_say_writes_position() {
        let mut msg = OutputMessage::new();
        let pos = Position::new(1000, 1000, 7);
        send_creature_say(&mut msg, 0xAABBCCDD, "Sorcerer", 100, 1, &pos, "hello");
        let bytes = msg.as_bytes();
        let mut c = 0;
        assert_eq!(bytes[c], 0xAA); c += 1;
        // statement_id
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 0xAABBCCDD);
        c += 4;
        // string "Sorcerer"
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 8); c += 2;
        assert_eq!(&bytes[c..c+8], b"Sorcerer"); c += 8;
        // isTraded
        assert_eq!(bytes[c], 0x00); c += 1;
        // level
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 100); c += 2;
        // speak_type
        assert_eq!(bytes[c], 1); c += 1;
        // position
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 1000); c += 2;
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 1000); c += 2;
        assert_eq!(bytes[c], 7); c += 1;
        // text "hello"
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 5); c += 2;
        assert_eq!(&bytes[c..c+5], b"hello");
    }

    #[test]
    fn send_private_message_no_position_prefix() {
        // PRIVATE_TO/PRIVATE_FROM nao incluem position (apenas SAY/WHISPER/YELL)
        let mut msg = OutputMessage::new();
        send_private_message(&mut msg, 0x12345678, "Druid", 50, 4, "hi");
        let bytes = msg.as_bytes();
        let mut c = 0;
        assert_eq!(bytes[c], 0xAA); c += 1;
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 0x12345678);
        c += 4;
        // string "Druid"
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 5); c += 2;
        assert_eq!(&bytes[c..c+5], b"Druid"); c += 5;
        // isTraded
        assert_eq!(bytes[c], 0x00); c += 1;
        // level
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 50); c += 2;
        // speak_type
        assert_eq!(bytes[c], 4); c += 1;
        // SEM position — pula direto para text
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 2); c += 2;
        assert_eq!(&bytes[c..c+2], b"hi"); c += 2;
        // Total: 1 + 4 + 2+5 + 1 + 2 + 1 + 2+2 = 20
        assert_eq!(bytes.len(), c);
        assert_eq!(bytes.len(), 20);
    }

    // ── 0xA3 send_cancel_target ─────────────────────────────────────────

    #[test]
    fn send_cancel_target_format_9_bytes() {
        let mut msg = OutputMessage::new();
        send_cancel_target(&mut msg);
        let bytes = msg.as_bytes();
        // 15.30: opcode + two u32(0)
        assert_eq!(bytes, &[0xA3, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    // ── 0x5D send_inventory_imbuements ──────────────────────────────────

    #[test]
    fn send_inventory_imbuements_empty() {
        let mut msg = OutputMessage::new();
        send_inventory_imbuements(&mut msg, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 2);
        assert_eq!(bytes[0], 0x5D);
        assert_eq!(bytes[1], 0); // count u8 (NAO u16 — fix sessao 10)
    }

    #[test]
    fn send_inventory_imbuements_single_item_no_imbuements() {
        // 1 item equipado em slot 5 (legs), com 1 imbu slot vazio
        let mut msg = OutputMessage::new();
        let item = crate::items::item::Item::from_type(3939, 1);
        let items = vec![(5u8, &item, vec![None])];
        send_inventory_imbuements(&mut msg, &items);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x5D);
        assert_eq!(bytes[1], 1); // 1 item
        assert_eq!(bytes[2], 5); // equip_slot
        // add_item_with_item: u16 itemId (+ tier u8 if classification > 0)
        // For items not present in appearances/item_type, only the u16 is written
        assert_eq!(u16::from_le_bytes([bytes[3], bytes[4]]), 3939); // item_id
        // imbu slots count immediately after AddItem fields (here just u16)
        assert_eq!(bytes[5], 1); // 1 imbu_slot
        assert_eq!(bytes[6], 0x00); // slot vazio
        assert_eq!(bytes.len(), 7);
    }

    #[test]
    fn send_inventory_imbuements_active_imbuement() {
        // 1 imbuement ativo: name + iconId + duration_secs + decaying
        let mut msg = OutputMessage::new();
        let item = crate::items::item::Item::from_type(3939, 1);
        let items = vec![(
            5u8,
            &item,
            vec![Some(("Strike".to_string(), 91u16, 7200u32, true))],
        )];
        send_inventory_imbuements(&mut msg, &items);
        let bytes = msg.as_bytes();
        let mut c = 0;
        assert_eq!(bytes[c], 0x5D); c += 1;
        assert_eq!(bytes[c], 1); c += 1; // count
        assert_eq!(bytes[c], 5); c += 1; // equip_slot
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 3939); c += 2;
        assert_eq!(bytes[c], 1); c += 1; // 1 imbu_slot
        // active marker
        assert_eq!(bytes[c], 0x01); c += 1;
        // name "Strike"
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 6); c += 2;
        assert_eq!(&bytes[c..c+6], b"Strike"); c += 6;
        // icon_id u16
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 91); c += 2;
        // duration u32
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 7200); c += 4;
        // decaying u8
        assert_eq!(bytes[c], 1); c += 1;
        assert_eq!(bytes.len(), c);
    }

    #[test]
    fn send_inventory_imbuements_multi_slot_mixed() {
        // 1 item com 3 slots: [Some(active), None, Some(decaying)]
        let mut msg = OutputMessage::new();
        let item = crate::items::item::Item::from_type(3939, 1);
        let items = vec![(
            6u8, // FEET
            &item,
            vec![
                Some(("Powerful Vampirism".to_string(), 14u16, 14400u32, true)),
                None,
                Some(("Basic Strike".to_string(), 91u16, 0u32, false)),
            ],
        )];
        send_inventory_imbuements(&mut msg, &items);
        let bytes = msg.as_bytes();
        let mut c = 0;
        assert_eq!(bytes[c], 0x5D); c += 1;
        assert_eq!(bytes[c], 1); c += 1; // count
        assert_eq!(bytes[c], 6); c += 1; // equip_slot
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 3939); c += 2;
        assert_eq!(bytes[c], 3); c += 1; // 3 imbu slots
        // slot 0: active "Powerful Vampirism" icon=14 dur=14400 decaying=1
        assert_eq!(bytes[c], 0x01); c += 1;
        let name_len = u16::from_le_bytes([bytes[c], bytes[c+1]]) as usize;
        assert_eq!(name_len, "Powerful Vampirism".len()); c += 2;
        assert_eq!(&bytes[c..c+name_len], b"Powerful Vampirism"); c += name_len;
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 14); c += 2;
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 14400); c += 4;
        assert_eq!(bytes[c], 1); c += 1;
        // slot 1: empty
        assert_eq!(bytes[c], 0x00); c += 1;
        // slot 2: active "Basic Strike" icon=91 dur=0 decaying=0
        assert_eq!(bytes[c], 0x01); c += 1;
        let name_len = u16::from_le_bytes([bytes[c], bytes[c+1]]) as usize;
        assert_eq!(name_len, "Basic Strike".len()); c += 2;
        assert_eq!(&bytes[c..c+name_len], b"Basic Strike"); c += name_len;
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 91); c += 2;
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 0); c += 4;
        assert_eq!(bytes[c], 0); c += 1;
        assert_eq!(bytes.len(), c);
    }

    #[test]
    fn send_inventory_imbuements_two_items_distinct_icons() {
        // 2 items, cada um com 1 imbu ativo de icon distinto. Garante que
        // o serializer nao reusa state entre items consecutivos.
        let mut msg = OutputMessage::new();
        let item_a = crate::items::item::Item::from_type(3939, 1);
        let item_b = crate::items::item::Item::from_type(3940, 1);
        let items = vec![
            (4u8, &item_a, vec![Some(("Powerful Strike".to_string(), 91u16, 5000u32, true))]),
            (5u8, &item_b, vec![Some(("Basic Void".to_string(), 7u16, 1u32, true))]),
        ];
        send_inventory_imbuements(&mut msg, &items);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x5D);
        assert_eq!(bytes[1], 2); // count = 2 items
        // Quick sanity: ambos icons aparecem (91 e 7) em algum lugar do payload
        let mut found_91 = false;
        let mut found_7 = false;
        for i in 2..bytes.len().saturating_sub(1) {
            let v = u16::from_le_bytes([bytes[i], bytes[i+1]]);
            if v == 91 { found_91 = true; }
            if v == 7 { found_7 = true; }
        }
        assert!(found_91, "icon 91 (Strike) ausente no payload");
        assert!(found_7, "icon 7 (Void) ausente no payload");
    }

    // ── 0x5F send_open_wheel_window ─────────────────────────────────────

    #[test]
    fn send_open_wheel_window_empty_data() {
        let mut msg = OutputMessage::new();
        send_open_wheel_window(&mut msg, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 1);
        assert_eq!(bytes[0], 0x5F);
    }

    #[test]
    fn send_open_wheel_window_passthrough_data() {
        // Helper apenas prepende 0x5F + escreve bytes opacos
        let payload: Vec<u8> = (0u8..32).collect();
        let mut msg = OutputMessage::new();
        send_open_wheel_window(&mut msg, &payload);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 1 + payload.len());
        assert_eq!(bytes[0], 0x5F);
        assert_eq!(&bytes[1..], payload.as_slice());
    }

    // ── 0xDA send_cyclopedia_character_no_data ──────────────────────────

    #[test]
    fn send_cyclopedia_character_no_data_5_byte_frame() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_no_data(&mut msg, 1, 0xFF);
        let bytes = msg.as_bytes();
        // C++ no-data frame: 0xDA + info_type + error_code = 3 bytes
        // (NAO 5 bytes — correção do escopo: opcode + 2 u8 = 3 bytes)
        assert_eq!(bytes.len(), 3);
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 1);
        assert_eq!(bytes[2], 0xFF);
    }

    #[test]
    fn send_cyclopedia_character_no_data_each_info_type() {
        // info_types 0..15 com error_code 0
        for info_type in 0u8..16 {
            let mut msg = OutputMessage::new();
            send_cyclopedia_character_no_data(&mut msg, info_type, 0);
            let bytes = msg.as_bytes();
            assert_eq!(bytes[0], 0xDA);
            assert_eq!(bytes[1], info_type);
            assert_eq!(bytes[2], 0);
        }
    }

    // ── 0xF9 send_market_browse_own_history (cap formula) ───────────────

    #[test]
    fn send_market_browse_own_history_empty() {
        let mut msg = OutputMessage::new();
        send_market_browse_own_history(&mut msg, &[], &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xF9);
        assert_eq!(bytes[1], 0x01); // MARKETREQUEST_OWN_HISTORY
        assert_eq!(u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]), 0); // buy
        assert_eq!(u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]), 0); // sell
    }

    #[test]
    fn send_market_browse_own_history_single_buy_no_tier() {
        let buy = vec![(1234u32, 1u16, 100u16, false, 0u8, 50u16, 5000u64, 1u8)];
        let mut msg = OutputMessage::new();
        send_market_browse_own_history(&mut msg, &buy, &[]);
        let bytes = msg.as_bytes();
        let mut c = 0;
        assert_eq!(bytes[c], 0xF9); c += 1;
        assert_eq!(bytes[c], 0x01); c += 1;
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 1); c += 4; // buy_cap
        // Entry: timestamp, counter, item_id, [SEM tier], amount, price, state
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 1234); c += 4;
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 1); c += 2;
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 100); c += 2;
        // sem tier (has_tier=false)
        assert_eq!(u16::from_le_bytes([bytes[c], bytes[c+1]]), 50); c += 2;
        assert_eq!(u64::from_le_bytes(bytes[c..c+8].try_into().unwrap()), 5000); c += 8;
        assert_eq!(bytes[c], 1); c += 1; // state
        assert_eq!(u32::from_le_bytes([bytes[c], bytes[c+1], bytes[c+2], bytes[c+3]]), 0); c += 4; // sell_cap=0
        assert_eq!(bytes.len(), c);
    }

    #[test]
    fn send_market_browse_own_history_with_tier_writes_extra_byte() {
        let buy = vec![(1u32, 0u16, 200u16, true, 5u8, 1u16, 100u64, 0u8)];
        let mut msg = OutputMessage::new();
        send_market_browse_own_history(&mut msg, &buy, &[]);
        let bytes = msg.as_bytes();
        // 0xF9(1) + sub(1) + buy_cap(4) + ts(4) + counter(2) + item_id(2)
        // + tier(1) + amount(2) + price(8) + state(1) + sell_cap(4) = 30
        assert_eq!(bytes.len(), 30);
        // Tier byte e o 14o (cursor-wise: 0xF9 + sub + cap(4) + ts(4) + counter(2) + item(2) = offset 14)
        assert_eq!(bytes[14], 5);
    }

    #[test]
    fn send_market_browse_own_history_caps_at_810_when_other_empty() {
        // Quando other.len()==0: cap = 810 + max(0, 810-0) = 810 + 810 = 1620
        // (cap soma os 2 limites pq o "other" nao consume nada)
        // Logo: 1500 entries → todos enviados (1500 < 1620)
        let buy: Vec<_> = (0..1500u32)
            .map(|i| (i, 0u16, 100u16, false, 0u8, 1u16, 1u64, 0u8))
            .collect();
        let mut msg = OutputMessage::new();
        send_market_browse_own_history(&mut msg, &buy, &[]);
        let bytes = msg.as_bytes();
        // buy_cap esta nos bytes [2..6]
        let buy_cap = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        assert_eq!(buy_cap, 1500); // todos cabem (ate 1620)
    }

    #[test]
    fn send_market_browse_own_history_caps_when_other_full() {
        // Quando other.len()>=810: cap = 810 + max(0, 810-other) = 810
        let sell: Vec<_> = (0..810u32)
            .map(|i| (i, 0u16, 100u16, false, 0u8, 1u16, 1u64, 0u8))
            .collect();
        let buy: Vec<_> = (0..2000u32)
            .map(|i| (i, 0u16, 100u16, false, 0u8, 1u16, 1u64, 0u8))
            .collect();
        let mut msg = OutputMessage::new();
        send_market_browse_own_history(&mut msg, &buy, &sell);
        let bytes = msg.as_bytes();
        // Locate buy_cap u32 logo apos opcode+sub
        let buy_cap = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        assert_eq!(buy_cap, 810, "quando sell esta cheio, buy cap=810");
    }

    // ── add_outfit (helper privado, branches importantes) ───────────────

    #[test]
    fn add_outfit_normal_writes_full_block() {
        let outfit = full_outfit();
        let mut msg = OutputMessage::new();
        add_outfit(&mut msg, &outfit);
        let bytes = msg.as_bytes();
        // look_type(2) + head/body/legs/feet/addons(5) + look_mount(2) + mount h/b/l/f(4) = 13
        assert_eq!(bytes.len(), 13);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 128);
    }

    #[test]
    fn add_outfit_zero_look_type_writes_look_type_ex() {
        let outfit = Outfit { look_type: 0, look_type_ex: 9999, ..Default::default() };
        let mut msg = OutputMessage::new();
        add_outfit(&mut msg, &outfit);
        let bytes = msg.as_bytes();
        // look_type(2) + look_type_ex(2) + look_mount(2) = 6
        assert_eq!(bytes.len(), 6);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 9999);
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 0); // look_mount
    }

    #[test]
    fn add_outfit_zero_mount_skips_mount_colors() {
        let outfit = Outfit { look_type: 128, look_mount: 0, ..Default::default() };
        let mut msg = OutputMessage::new();
        add_outfit(&mut msg, &outfit);
        let bytes = msg.as_bytes();
        // look_type(2) + 5 colors + look_mount(2) = 9 (sem mount colors)
        assert_eq!(bytes.len(), 9);
    }

    // ── 0x6C send_remove_tile_thing (guard stack_pos) ───────────────────

    #[test]
    fn send_remove_tile_thing_writes_normally() {
        let mut msg = OutputMessage::new();
        send_remove_tile_thing(&mut msg, &Position::new(50, 60, 7), 3);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x6C);
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 50);
        assert_eq!(u16::from_le_bytes([bytes[3], bytes[4]]), 60);
        assert_eq!(bytes[5], 7);
        assert_eq!(bytes[6], 3);
    }

    #[test]
    fn send_remove_tile_thing_invalid_stack_pos_silent_skip() {
        // C++ guard: stackpos>=10 e invalido. Helper retorna sem escrever.
        let mut msg = OutputMessage::new();
        send_remove_tile_thing(&mut msg, &Position::new(50, 60, 7), 10);
        assert_eq!(msg.length(), 0);
    }

    // ── 0x91 send_creature_shield ───────────────────────────────────────

    #[test]
    fn send_creature_shield_basic() {
        let mut msg = OutputMessage::new();
        send_creature_shield(&mut msg, 42, 7);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 6);
        assert_eq!(bytes[0], 0x91);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 42);
        assert_eq!(bytes[5], 7);
    }

    // ── 0x92 send_creature_walkthrough (inversao C++) ───────────────────

    #[test]
    fn send_creature_walkthrough_true_writes_zero() {
        // C++ inverte: walkthrough=true → 0x00 (pode atravessar)
        let mut msg = OutputMessage::new();
        send_creature_walkthrough(&mut msg, 1, true);
        assert_eq!(msg.as_bytes()[5], 0x00);
    }

    #[test]
    fn send_creature_walkthrough_false_writes_one() {
        let mut msg = OutputMessage::new();
        send_creature_walkthrough(&mut msg, 1, false);
        assert_eq!(msg.as_bytes()[5], 0x01);
    }

    // ── 0x93 send_creature_square ───────────────────────────────────────

    #[test]
    fn send_creature_square_with_color() {
        let mut msg = OutputMessage::new();
        send_creature_square(&mut msg, 99, 0xC0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x93);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 99);
        assert_eq!(bytes[5], 0x01); // length flag
        assert_eq!(bytes[6], 0xC0);
    }

    // ── 0x8F send_creature_speed ────────────────────────────────────────

    #[test]
    fn send_creature_speed_writes_base_then_current() {
        let mut msg = OutputMessage::new();
        send_creature_speed(&mut msg, 7, 220, 350);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8F);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 7);
        assert_eq!(u16::from_le_bytes([bytes[5], bytes[6]]), 220);
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 350);
    }

    #[test]
    fn test_send_cyclopedia_character_general_stats_matches_golden() {
        ensure_vocations_loaded_for_tests();

        let mut player = Player::new(1, 1);
        player.level = 100;
        player.experience = 15_694_800;
        player.set_vocation(VocationType::Knight);
        player.group_id = 6;
        player.soul = 19;
        player.stamina = 2520;
        player.capacity = 1000;
        player.max_capacity = 1000;
        player.magic_level = 0;
        player.storage.insert(90002, 720);
        for skill in &mut player.skills[..7] {
            skill.level = 10;
            skill.percent = 0;
        }

        let required = get_vocation(VocationType::Knight as u16)
            .unwrap()
            .get_req_mana(1);
        player.magic_level_tries = ((required as f64) * 0.4594).round() as u64;

        let mut creature = Creature::new(1, "th_combat".into(), CreatureType::Player);
        creature.health = 500;
        creature.health_max = 500;
        creature.mana = 99;
        creature.mana_max = 500;
        creature.speed = 1500;
        creature.base_speed = 1500;

        let mut msg = OutputMessage::new();
        send_cyclopedia_character_general_stats(&mut msg, &player, &creature, &[0i16; 14]);

        // BUG FIX (sessao audit, BUG #6): C++ writes (level, baseLevel, loyaltyLevel, percent*100).
        // Pre-fix Rust escrevia level 3x. Após o fix, o caller default (sem
        // dados de base/loyalty) escreve (level, level-fallback-when-base=0,
        // 0 loyalty). Para magic_level=0: (0, 0, 0). Para skills lvl=10: (10, 10, 0, 0).
        let expected = bytes_from_hex(
            "DA 01 00 D0 7B EF 00 00 00 00 00 64 00 00 00 64
             00 00 00 00 00 64 00 00 00 01 F4 01 00 00 F4 01
             00 00 63 00 00 00 F4 01 00 00 13 D8 09 00 00 D0
             02 DC 05 DC 05 FF FF FF FF FF FF FF FF 40 42 0F
             00 08 01 00 00 00 00 00 00 F2 11 0B 0A 00 0A 00
             00 00 00 00 09 0A 00 0A 00 00 00 00 00 08 0A 00
             0A 00 00 00 00 00 0A 0A 00 0A 00 00 00 00 00 07
             0A 00 0A 00 00 00 00 00 06 0A 00 0A 00 00 00 00
             00 0D 0A 00 0A 00 00 00 00 00 00",
        );
        assert_eq!(msg.as_bytes(), expected.as_slice());
    }

    #[test]
    fn test_send_cyclopedia_character_recent_pvp_kills_empty_matches_golden() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_recent_pvp_kills(&mut msg, 1, 1, &[]);

        let expected = bytes_from_hex("DA 04 00 00 00 00 00 00 00");
        assert_eq!(msg.as_bytes(), expected.as_slice());
    }

    #[test]
    fn test_send_cyclopedia_character_outfits_mounts_layout_matches_seed() {
        let outfit = Outfit {
            look_type: 128,
            look_head: 78,
            look_body: 78,
            look_legs: 78,
            look_feet: 78,
            look_addons: 0,
            look_mount_head: 0,
            look_mount_body: 0,
            look_mount_legs: 0,
            look_mount_feet: 0,
            ..Default::default()
        };

        let mut msg = OutputMessage::new();
        send_cyclopedia_character_outfits_mounts(&mut msg, &outfit);
        let bytes = msg.as_bytes();

        let mut cursor = 0usize;
        assert_eq!(read_u8(bytes, &mut cursor), 0xDA);
        assert_eq!(read_u8(bytes, &mut cursor), 0x07);
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);

        let outfit_count = read_u16(bytes, &mut cursor);
        assert_eq!(outfit_count, 130);
        assert_eq!(read_u16(bytes, &mut cursor), 128);
        assert_eq!(read_string(bytes, &mut cursor), "Citizen");
        assert_eq!(read_u8(bytes, &mut cursor), 3);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u32(bytes, &mut cursor), 1000);

        for _ in 1..outfit_count {
            let _look_type = read_u16(bytes, &mut cursor);
            let _name = read_string(bytes, &mut cursor);
            let _addons = read_u8(bytes, &mut cursor);
            let _source = read_u8(bytes, &mut cursor);
            let _selected = read_u32(bytes, &mut cursor);
        }

        assert_eq!(read_u8(bytes, &mut cursor), 78);
        assert_eq!(read_u8(bytes, &mut cursor), 78);
        assert_eq!(read_u8(bytes, &mut cursor), 78);
        assert_eq!(read_u8(bytes, &mut cursor), 78);

        let mount_count = read_u16(bytes, &mut cursor);
        // 250 mounts em 15.24, mais Radiant Nimbus e Jaracal em 15.30.
        assert_eq!(mount_count, 252);
        for _ in 0..mount_count {
            let _client_id = read_u16(bytes, &mut cursor);
            let _name = read_string(bytes, &mut cursor);
            let _source = read_u8(bytes, &mut cursor);
            let _selected = read_u32(bytes, &mut cursor);
        }

        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);

        let familiar_count = read_u16(bytes, &mut cursor);
        assert_eq!(familiar_count, 2);
        assert_eq!(read_u16(bytes, &mut cursor), 991);
        assert_eq!(read_string(bytes, &mut cursor), "Skullfrost");
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u32(bytes, &mut cursor), 0);
        assert_eq!(read_u16(bytes, &mut cursor), 1365);
        assert_eq!(read_string(bytes, &mut cursor), "Snowbash");
        assert_eq!(read_u8(bytes, &mut cursor), 1);
        assert_eq!(read_u32(bytes, &mut cursor), 0);
        assert_eq!(cursor, bytes.len());
    }

    #[test]
    fn test_send_cyclopedia_character_store_summary_matches_golden() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_store_summary_real(&mut msg, 0, 1);

        let expected = bytes_from_hex(
            "DA 08 00 00 00 00 00 00 00 00 00 08 0D 00 54 77
             69 73 74 20 4F 66 20 46 61 74 65 00 16 00 54 68
             65 20 57 69 73 64 6F 6D 20 4F 66 20 53 6F 6C 69
             74 75 64 65 00 18 00 54 68 65 20 53 70 61 72 6B
             20 4F 66 20 54 68 65 20 50 68 6F 65 6E 69 78 00
             14 00 54 68 65 20 46 69 72 65 20 4F 66 20 54 68
             65 20 53 75 6E 73 00 17 00 54 68 65 20 53 70 69
             72 69 74 75 61 6C 20 53 68 69 65 6C 64 69 6E 67
             00 14 00 54 68 65 20 45 6D 62 72 61 63 65 20 4F
             66 20 54 69 62 69 61 00 16 00 48 65 61 72 74 68
             20 4F 66 20 54 68 65 20 4D 6F 75 6E 74 61 69 6E
             00 15 00 42 6C 6F 6F 64 20 4F 66 20 54 68 65 20
             4D 6F 75 6E 74 61 69 6E 00 01 00 00 00 00 00 00
             00 00 00",
        );
        assert_eq!(msg.as_bytes(), expected.as_slice());
    }

    #[test]
    fn test_send_bestiary_monster_data_matches_rat_golden() {
        let mut msg = OutputMessage::new();
        let loot = vec![
            BestiaryLootEntryData::default(),
            BestiaryLootEntryData::default(),
            BestiaryLootEntryData::default(),
        ];

        send_bestiary_monster_data(
            &mut msg,
            21,
            "Mammal",
            1,
            0,
            0,
            0,
            (10, 100, 250),
            0,
            1,
            0,
            &loot,
            None,
            None,
        );

        let expected = bytes_from_hex(
            "D7 15 00 06 00 4D 61 6D 6D 61 6C 01 00 00 00 00
             00 00 00 00 0A 00 64 00 FA 00 00 01 00 03 00 00
             00 00 00 00 00 00 00 00 00 00",
        );
        assert_eq!(msg.as_bytes(), expected.as_slice());
    }

    #[test]
    fn test_send_game_world_uses_player_prey_slot_states() {
        let player = Player::new(1, 1);
        let creature = Creature::new(1, "Test".into(), CreatureType::Player);
        let map = Map::new();
        let mut msg = OutputMessage::new();
        send_game_world(&mut msg, 1, &player, &creature, &map);

        let bytes = msg.as_bytes();
        // Prey prices (0xE9): level 1 → level_stage=1, price=2000(0xD0 0x07),
        // bonus_reroll=1, selection_list=5
        let prey_prices_pos = bytes
            .windows(7)
            .position(|window| window == [0xE9, 0xD0, 0x07, 0x00, 0x00, 0x01, 0x05])
            .expect("0xE9 prey prices packet not found with expected dynamic price");
        // After prey prices come 3 prey slot packets (0xE8 each)
        let prey_bytes = &bytes[prey_prices_pos + 7..prey_prices_pos + 33];
        let expected = bytes_from_hex(
            "E8 00 01 00 00 00 00 00
             E8 01 00 00 00 00 00 00 00
             E8 02 00 00 00 00 00 00 00",
        );
        assert_eq!(prey_bytes, expected.as_slice());
    }

    #[test]
    fn test_full_login_produces_data() {
        let player = Player::new(1, 1);
        let creature = Creature::new(1, "Test".into(), CreatureType::Player);
        let map = Map::new();
        let mut msg = OutputMessage::new();
        send_game_world(&mut msg, 1, &player, &creature, &map);
        assert!(msg.length() > 100);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 33e — Fase 3: helpers que precisam de fixtures Player/Creature/Item
    //
    // Fixtures inline (sem modulo separado) — `Player::new` e `Creature::new`
    // ja produzem instancias usaveis. Os testes aqui cobrem branches especificos
    // ja documentados em sessoes anteriores: clamp HP/Mana u16::MAX, duration
    // ms->s, brand_new flag, icons cap 3, etc.
    // ════════════════════════════════════════════════════════════════════

    use crate::enums::creature::Skull;
    use crate::game::condition_system::{Condition, ConditionType as RtConditionType};

    /// Helper de fixture: cria um Player basico testavel.
    /// Usa IDs e dados simples; tests devem mutar campos de interesse antes de chamar o helper alvo.
    fn build_test_player(id: CreatureId, level: u32, vocation: VocationType) -> Player {
        let mut p = Player::new(id, id as u32);
        p.name = "Tester".into();
        p.level = level;
        p.set_vocation(vocation);
        p
    }

    /// Helper de fixture: cria um Creature basico testavel (sem condicoes, icons, etc.).
    fn build_test_creature(id: CreatureId, name: &str, ctype: CreatureType) -> Creature {
        Creature::new(id, name.into(), ctype)
    }

    // ════════════════════════════════════════════════════════════════════
    // 0xA0 send_player_stats — Player + Creature (forge bonuses, food, mana shield)
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn send_player_stats_basic_format() {
        // Vocation None evita lookup em VOCATIONS; nao precisa init
        let player = build_test_player(1, 8, VocationType::None);
        let mut creature = build_test_creature(1, "Tester", CreatureType::Player);
        creature.health = 150;
        creature.health_max = 150;
        creature.mana = 0;
        creature.mana_max = 0;
        creature.base_speed = 220;

        let mut msg = OutputMessage::new();
        send_player_stats(&mut msg, &player, &creature);
        let bytes = msg.as_bytes();

        // Layout C++ AddPlayerStats: opcode + health(4) + max_health(4) + capacity(4)
        // + experience(8) + level(2) + level_pct(2) + base_xp(2) + grinding_xp(2)
        // + xp_boost(2) + stamina_boost(2) + mana(4) + max_mana(4) + soul(1)
        // + stamina(2) + base_speed(2) + food_ticks(2) + offline_train(2)
        // + xp_boost_time(2) + store_boost(1) + mana_shield(4) + max_mana_shield(4)
        // = 1 + 4 + 4 + 4 + 8 + 2*5 + 4 + 4 + 1 + 2 + 2 + 2 + 2 + 2 + 1 + 4 + 4 = 61 bytes
        assert_eq!(bytes[0], 0xA0);
        assert_eq!(bytes.len(), 61);
        // health
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 150);
        // experience offset = 1 + 4 + 4 + 4 = 13 (8 bytes)
        assert_eq!(u64::from_le_bytes(bytes[13..21].try_into().unwrap()), 0);
        // level offset = 21
        assert_eq!(u16::from_le_bytes([bytes[21], bytes[22]]), 8);
        // soul: opcode(1) + h(4) + maxh(4) + cap(4) + exp(8) + level(2) + pct(2)
        //       + base_xp(2) + grind(2) + xp_boost(2) + stamina_boost(2)
        //       + mana(4) + max_mana(4) = offset 41
        assert_eq!(bytes[41], 100); // soul default
    }

    #[test]
    fn send_player_stats_clamps_negative_health_to_zero() {
        // C++ usa max(0, health). Sanity: morte com health < 0 nao paniqueia.
        let player = build_test_player(2, 1, VocationType::None);
        let mut creature = build_test_creature(2, "Dead", CreatureType::Player);
        creature.health = -50;
        creature.health_max = 100;

        let mut msg = OutputMessage::new();
        send_player_stats(&mut msg, &player, &creature);
        let bytes = msg.as_bytes();
        // health (offset 1): clamped to 0
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 0);
    }

    #[test]
    fn send_player_stats_stamina_boost_brackets() {
        // C++ formula: stamina > 2520 → 150, > 840 → 100, else → 50
        for (stamina, expected) in [(2521u16, 150u16), (2520, 100), (841, 100), (840, 50), (0, 50)]
        {
            let mut player = build_test_player(3, 1, VocationType::None);
            player.stamina = stamina;
            let creature = build_test_creature(3, "S", CreatureType::Player);

            let mut msg = OutputMessage::new();
            send_player_stats(&mut msg, &player, &creature);
            let bytes = msg.as_bytes();
            // stamina_boost offset:
            //   opcode(1) + h(4) + maxh(4) + cap(4) + exp(8) + level(2) + pct(2)
            //   + base_xp(2) + grinding(2) + xp_boost(2) = offset 31
            let got = u16::from_le_bytes([bytes[31], bytes[32]]);
            assert_eq!(got, expected, "stamina={stamina} esperado={expected}");
        }
    }

    #[test]
    fn send_player_stats_mana_shield_from_condition() {
        // ManaShield condition: param=current, mana_delta=-(max)
        let player = build_test_player(4, 1, VocationType::None);
        let mut creature = build_test_creature(4, "Sh", CreatureType::Player);
        let mut cond = Condition::new(RtConditionType::ManaShield, 1000, 1, 250);
        cond.mana_delta = -500; // unsigned_abs() == 500 (max)
        creature.conditions.push(cond);

        let mut msg = OutputMessage::new();
        send_player_stats(&mut msg, &player, &creature);
        let bytes = msg.as_bytes();
        // mana_shield + max_mana_shield estao nos ultimos 8 bytes
        let len = bytes.len();
        let cur = u32::from_le_bytes(bytes[len - 8..len - 4].try_into().unwrap());
        let max = u32::from_le_bytes(bytes[len - 4..len].try_into().unwrap());
        assert_eq!(cur, 250);
        assert_eq!(max, 500);
    }

    #[test]
    fn send_player_stats_food_ticks_converted_to_seconds() {
        // C++ envia food_ticks/20 (cada tick = 50ms; /20 = segundos)
        let player = build_test_player(5, 1, VocationType::None);
        let mut creature = build_test_creature(5, "F", CreatureType::Player);
        let cond = Condition::new(RtConditionType::Regeneration, 200, 1, 0); // 200 ticks → 10s
        creature.conditions.push(cond);

        let mut msg = OutputMessage::new();
        send_player_stats(&mut msg, &player, &creature);
        let bytes = msg.as_bytes();
        // food_ticks offset = opcode(1) + h(4) + maxh(4) + cap(4) + exp(8) + level(2)
        //   + pct(2) + base_xp(2) + grind(2) + xp_boost(2) + stamina_boost(2)
        //   + mana(4) + max_mana(4) + soul(1) + stamina(2) + base_speed(2) = 46
        assert_eq!(u16::from_le_bytes([bytes[46], bytes[47]]), 10);
    }

    // ════════════════════════════════════════════════════════════════════
    // 0xDA type 1 send_cyclopedia_character_general_stats — clamp u16::MAX
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn send_cyclopedia_general_stats_clamps_health_to_u16_max() {
        // Sessao 32 batch 4d: HP > 65535 deve clamp para 65535 (u16::MAX)
        // mas escrito como u32 (cyclopedia legacy)
        ensure_vocations_loaded_for_tests();
        let player = build_test_player(1, 1, VocationType::None);
        let mut creature = build_test_creature(1, "Big", CreatureType::Player);
        creature.health = 70_000; // > 65535
        creature.health_max = 70_000;
        creature.mana = 50_000;
        creature.mana_max = 50_000;

        let mut msg = OutputMessage::new();
        send_cyclopedia_character_general_stats(&mut msg, &player, &creature, &[0i16; 14]);
        let bytes = msg.as_bytes();
        // health offset: 0xDA(1) + type(1) + err(1) + exp(8) + level(2) + level_pct(2)
        //   + base_xp(2) + low_bonus(2) + xp_boost_pct(2) + stamina_boost(2)
        //   + xp_boost_time(2) + can_buy(1) = 26
        let h = u32::from_le_bytes([bytes[26], bytes[27], bytes[28], bytes[29]]);
        let max_h = u32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]);
        assert_eq!(h, u16::MAX as u32);
        assert_eq!(max_h, u16::MAX as u32);
    }

    #[test]
    fn send_cyclopedia_general_stats_no_clamp_for_normal_values() {
        ensure_vocations_loaded_for_tests();
        let player = build_test_player(1, 1, VocationType::None);
        let mut creature = build_test_creature(1, "OK", CreatureType::Player);
        creature.health = 50_000;
        creature.health_max = 50_000;
        creature.mana = 30_000;
        creature.mana_max = 30_000;

        let mut msg = OutputMessage::new();
        send_cyclopedia_character_general_stats(&mut msg, &player, &creature, &[0i16; 14]);
        let bytes = msg.as_bytes();
        let h = u32::from_le_bytes([bytes[26], bytes[27], bytes[28], bytes[29]]);
        let mp = u32::from_le_bytes([bytes[34], bytes[35], bytes[36], bytes[37]]);
        let max_mp = u32::from_le_bytes([bytes[38], bytes[39], bytes[40], bytes[41]]);
        assert_eq!(h, 50_000);
        assert_eq!(mp, 30_000);
        assert_eq!(max_mp, 30_000);
    }

    #[test]
    fn send_cyclopedia_general_stats_negative_health_clamped_to_zero() {
        // health=-1 (creature morrendo) → clamp 0
        ensure_vocations_loaded_for_tests();
        let player = build_test_player(1, 1, VocationType::None);
        let mut creature = build_test_creature(1, "Dead", CreatureType::Player);
        creature.health = -1;
        creature.health_max = 100;

        let mut msg = OutputMessage::new();
        send_cyclopedia_character_general_stats(&mut msg, &player, &creature, &[0i16; 14]);
        let bytes = msg.as_bytes();
        let h = u32::from_le_bytes([bytes[26], bytes[27], bytes[28], bytes[29]]);
        assert_eq!(h, 0);
    }

    #[test]
    fn send_cyclopedia_general_stats_low_level_bonus_below_50() {
        // C++ low level bonus: +50 abaixo de level 50, 0 a partir de 50
        ensure_vocations_loaded_for_tests();
        let mut msg49 = OutputMessage::new();
        let p49 = build_test_player(1, 49, VocationType::None);
        let c = build_test_creature(1, "L", CreatureType::Player);
        send_cyclopedia_character_general_stats(&mut msg49, &p49, &c, &[0i16; 14]);
        let b49 = msg49.as_bytes();

        let mut msg50 = OutputMessage::new();
        let p50 = build_test_player(1, 50, VocationType::None);
        send_cyclopedia_character_general_stats(&mut msg50, &p50, &c, &[0i16; 14]);
        let b50 = msg50.as_bytes();

        // low_level_bonus offset: 0xDA(1) + type(1) + err(1) + exp(8) + level(2)
        //  + level_pct(2) + base_xp(2) = 17
        assert_eq!(u16::from_le_bytes([b49[17], b49[18]]), 50);
        assert_eq!(u16::from_le_bytes([b50[17], b50[18]]), 0);
    }

    #[test]
    fn send_cyclopedia_general_stats_infinite_capacity_for_gms() {
        // group_id >= 2 → cap = u32::MAX
        ensure_vocations_loaded_for_tests();
        let mut player = build_test_player(1, 1, VocationType::None);
        player.group_id = 6; // god
        player.capacity = 100;
        player.max_capacity = 200;
        let creature = build_test_creature(1, "GM", CreatureType::Player);

        let mut msg = OutputMessage::new();
        send_cyclopedia_character_general_stats(&mut msg, &player, &creature, &[0i16; 14]);
        let bytes = msg.as_bytes();
        // capacity offset: opcode(1) + type(1) + err(1) + exp(8) + level(2) + pct(2)
        //   + base_xp(2) + low(2) + boost_pct(2) + stamina_boost(2) + boost_time(2)
        //   + can_buy(1) + h(4) + maxh(4) + mp(4) + maxmp(4) + soul(1) + stamina(2)
        //   + food(2) + offline(2) + speed(2) + base_speed(2) = 53
        let cap = u32::from_le_bytes([bytes[53], bytes[54], bytes[55], bytes[56]]);
        let max_cap = u32::from_le_bytes([bytes[57], bytes[58], bytes[59], bytes[60]]);
        assert_eq!(cap, u32::MAX);
        assert_eq!(max_cap, u32::MAX);
    }

    // ════════════════════════════════════════════════════════════════════
    // add_creature (subroutine) — branches: known/unknown, hidden, summon, icons cap 3
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn add_creature_known_writes_short_block() {
        // known=true: apenas marker 0x62 + creature_id (4) + ... (sem name/type1)
        let mut creature = build_test_creature(99, "Bob", CreatureType::Player);
        creature.outfit = Outfit::default(); // default look_type=0 → 6 bytes outfit
        let mut msg = OutputMessage::new();
        add_creature(&mut msg, &creature, true, 0);
        let bytes = msg.as_bytes();
        // marker u16 (0x62)
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0x62);
        // creature_id
        assert_eq!(u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]), 99);
    }

    #[test]
    fn add_creature_unknown_writes_remove_id_and_name() {
        let mut creature = build_test_creature(42, "Alice", CreatureType::Player);
        creature.outfit = Outfit::default();
        let mut msg = OutputMessage::new();
        add_creature(&mut msg, &creature, false, 0xCAFE_F00D);
        let bytes = msg.as_bytes();
        // marker 0x61
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0x61);
        // remove_known_id
        assert_eq!(
            u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]),
            0xCAFE_F00D
        );
        // creature_id
        assert_eq!(u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]), 42);
        // type byte (Player = 0)
        assert_eq!(bytes[10], CreatureType::Player as u8);
        // name string
        assert_eq!(u16::from_le_bytes([bytes[11], bytes[12]]), 5); // "Alice"
        assert_eq!(&bytes[13..18], b"Alice");
    }

    #[test]
    fn add_creature_hidden_zeros_health_and_empty_name() {
        // hidden=true: name vazio, health_pct=0, type byte = Hidden (5)
        let mut creature = build_test_creature(7, "Ghost", CreatureType::Player);
        creature.hidden = true;
        creature.health = 100;
        creature.health_max = 100;
        let mut msg = OutputMessage::new();
        add_creature(&mut msg, &creature, false, 0);
        let bytes = msg.as_bytes();
        // type1 byte (offset 10) = Hidden (5)
        assert_eq!(bytes[10], CreatureType::Hidden as u8);
        // name string = "" (length 0)
        assert_eq!(u16::from_le_bytes([bytes[11], bytes[12]]), 0);
        // health_pct (offset 13) = 0
        assert_eq!(bytes[13], 0);
    }

    #[test]
    fn add_creature_summon_writes_master_id_after_first_type() {
        // Monster com master_id != None → SummonPlayer; escreve master_id
        // logo apos type1 byte (C++ AddCreature linha 8354+).
        let mut creature = build_test_creature(123, "Demon Skel", CreatureType::Monster);
        creature.master = Some(0x12345678);
        let mut msg = OutputMessage::new();
        add_creature(&mut msg, &creature, false, 0);
        let bytes = msg.as_bytes();
        // marker 0x61(2) + remove_id(4) + creature_id(4) = offset 10 (type1)
        assert_eq!(bytes[10], CreatureType::SummonPlayer as u8);
        // master_id u32 vem em seguida
        assert_eq!(
            u32::from_le_bytes([bytes[11], bytes[12], bytes[13], bytes[14]]),
            0x12345678
        );
    }

    #[test]
    fn add_creature_icons_capped_at_3() {
        // C++ comentario literal: "client only supports 3 icons, otherwise
        // it will crash". 4+ icons devem ser truncados para 3.
        let mut creature = build_test_creature(1, "Boss", CreatureType::Monster);
        creature.outfit = Outfit::default();
        creature.icons = vec![
            (1, 0, 100),
            (2, 0, 200),
            (3, 0, 300),
            (4, 0, 400), // este nao deve ir
            (5, 0, 500),
        ];
        let mut msg = OutputMessage::new();
        add_creature(&mut msg, &creature, true, 0); // known reduz overhead

        // Encontrar icon_count: known=true → 0x62(2) + cid(4) + health_pct(1)
        //   + direction(1) + outfit(6 default) + light_level(1) + light_color(1)
        //   + speed(2) = offset 18
        let bytes = msg.as_bytes();
        let icon_count_offset = 2 + 4 + 1 + 1 + 6 + 1 + 1 + 2;
        assert_eq!(bytes[icon_count_offset], 3, "icon count deve ser capped a 3");
        // Os 3 primeiros icons: (id, cat, count u16, 0) = 5 bytes cada
        let mut c = icon_count_offset + 1;
        for &(expected_id, expected_cat, expected_count) in
            &[(1u8, 0u8, 100u16), (2, 0, 200), (3, 0, 300)]
        {
            assert_eq!(bytes[c], expected_id);
            assert_eq!(bytes[c + 1], expected_cat);
            assert_eq!(u16::from_le_bytes([bytes[c + 2], bytes[c + 3]]), expected_count);
            assert_eq!(bytes[c + 4], 0);
            c += 5;
        }
        // Depois, a segunda lista de icons (vazia) e o skull
        assert_eq!(bytes[c], 0);
        assert_eq!(bytes[c + 1], Skull::None as u8);
    }

    #[test]
    fn add_creature_player_writes_vocation_client_id() {
        let mut creature = build_test_creature(1, "Knight", CreatureType::Player);
        creature.vocation_client_id = 4; // Knight
        let mut msg = OutputMessage::new();
        add_creature(&mut msg, &creature, true, 0);
        let bytes = msg.as_bytes();
        // Para Player (known), apos: 0x62(2) + cid(4) + h_pct(1) + dir(1)
        //  + outfit(6) + l_level(1) + l_color(1) + speed(2) + icon_count(1)
        //  + icon_count_2(1) + skull(1) + party_shield(1) + type2(1) = offset 23
        // (sem guild_emblem porque known=true)
        let vocation_offset = 2 + 4 + 1 + 1 + 6 + 1 + 1 + 2 + 1 + 1 + 1 + 1 + 1;
        assert_eq!(bytes[vocation_offset], 4);
    }

    // ════════════════════════════════════════════════════════════════════
    // add_creature_with_viewer — augment de bounty/weekly task icons
    // ════════════════════════════════════════════════════════════════════

    /// Le o bloco de icons do packet, retornando (count, [(id, cat, cnt); 3]).
    /// known=true: 0x62(2) + cid(4) + h_pct(1) + dir(1) + outfit(6 default)
    ///           + l_level(1) + l_color(1) + speed(2) = offset 18.
    fn read_known_creature_icons(bytes: &[u8]) -> (u8, Vec<(u8, u8, u16)>) {
        let icon_count_offset = 2 + 4 + 1 + 1 + 6 + 1 + 1 + 2;
        let n = bytes[icon_count_offset];
        let mut icons = Vec::new();
        let mut c = icon_count_offset + 1;
        for _ in 0..n {
            let id = bytes[c];
            let cat = bytes[c + 1];
            let cnt = u16::from_le_bytes([bytes[c + 2], bytes[c + 3]]);
            icons.push((id, cat, cnt));
            c += 4;
        }
        (n, icons)
    }

    #[test]
    fn add_creature_for_viewer_with_bounty_emits_augmented_icons() {
        // Viewer com bounty Active no race do monstro → adiciona icon
        // (serialize=9 BountyTask, category=1 Modifications, count=0).
        let creature = build_test_creature(123, "Rotworm", CreatureType::Monster);
        // creature.icons vazio → so o augment vai aparecer.
        let mut viewer = build_test_player(7, 50, VocationType::None);
        viewer.bounty_tasks.current_race = 42;
        viewer.bounty_tasks.kills_done = 0;
        viewer.bounty_tasks.kills_needed = 100;
        // is_active() → true.

        let mut msg = OutputMessage::new();
        add_creature_with_viewer(&mut msg, &creature, true, 0, &viewer, 42);
        let bytes = msg.as_bytes();
        let (n, icons) = read_known_creature_icons(bytes);
        assert_eq!(n, 1, "deve emitir 1 augment icon");
        assert_eq!(icons[0], (9, 1, 0), "BountyTask serialize=9 cat=Modifications=1");
    }

    #[test]
    fn add_creature_for_viewer_without_bounty_emits_intrinsic_only() {
        // Viewer sem bounty active e sem weekly task: output deve ser
        // byte-identico ao add_creature original (preserva goldens).
        let mut creature = build_test_creature(55, "Boss", CreatureType::Monster);
        creature.icons = vec![(5, 1, 0)]; // intrinsic Fiendish icon
        let viewer = build_test_player(7, 50, VocationType::None);
        // bounty_tasks default: current_race=0 → is_active()=false.

        let mut msg_aug = OutputMessage::new();
        add_creature_with_viewer(&mut msg_aug, &creature, true, 0, &viewer, 99);
        let mut msg_plain = OutputMessage::new();
        add_creature(&mut msg_plain, &creature, true, 0);
        assert_eq!(
            msg_aug.as_bytes(),
            msg_plain.as_bytes(),
            "fast path: sem augment deve ser byte-identico ao original"
        );
        let (n, icons) = read_known_creature_icons(msg_aug.as_bytes());
        assert_eq!(n, 1);
        assert_eq!(icons[0], (5, 1, 0)); // so o intrinsic
    }

    #[test]
    fn add_creature_for_non_monster_creature_skips_augment() {
        // race_id=0 sinaliza nao-monstro → mesmo viewer com bounty active
        // nao recebe augment. Replica C++ guard `creature->getMonster()`.
        let creature = build_test_creature(8, "Player2", CreatureType::Player);
        let mut viewer = build_test_player(7, 50, VocationType::None);
        viewer.bounty_tasks.current_race = 42;
        viewer.bounty_tasks.kills_needed = 100;

        let mut msg = OutputMessage::new();
        add_creature_with_viewer(&mut msg, &creature, true, 0, &viewer, 0);
        let bytes = msg.as_bytes();
        let (n, _) = read_known_creature_icons(bytes);
        assert_eq!(n, 0, "race_id=0 nao deve emitir augment");
    }

    #[test]
    fn add_creature_two_viewers_different_targets_get_different_packets() {
        // Mesmo creature/race, dois viewers com bounty em races diferentes:
        // viewer A tem bounty no race 42 → augment;
        // viewer B tem bounty em race 99 → sem augment.
        let creature = build_test_creature(200, "Rotworm", CreatureType::Monster);
        let mut viewer_a = build_test_player(1, 50, VocationType::None);
        viewer_a.bounty_tasks.current_race = 42;
        viewer_a.bounty_tasks.kills_needed = 100;
        let mut viewer_b = build_test_player(2, 50, VocationType::None);
        viewer_b.bounty_tasks.current_race = 99;
        viewer_b.bounty_tasks.kills_needed = 100;

        let mut msg_a = OutputMessage::new();
        add_creature_with_viewer(&mut msg_a, &creature, true, 0, &viewer_a, 42);
        let mut msg_b = OutputMessage::new();
        add_creature_with_viewer(&mut msg_b, &creature, true, 0, &viewer_b, 42);

        assert_ne!(
            msg_a.as_bytes(),
            msg_b.as_bytes(),
            "viewers com targets diferentes recebem packets diferentes"
        );
        let (na, _) = read_known_creature_icons(msg_a.as_bytes());
        let (nb, _) = read_known_creature_icons(msg_b.as_bytes());
        assert_eq!(na, 1, "viewer A com bounty match → 1 augment");
        assert_eq!(nb, 0, "viewer B com bounty em outro race → 0 augment");
    }

    #[test]
    fn add_creature_with_viewer_weekly_task_match_emits_icon() {
        use crate::creatures::player::systems::weekly_tasks::WeeklyKillTask;
        // Viewer com weekly kill task em progresso (kills_done < kills_needed)
        // matching o race do monstro → emite WeeklyTask icon (serialize=8 cat=1).
        let creature = build_test_creature(300, "Cyclops", CreatureType::Monster);
        let mut viewer = build_test_player(7, 50, VocationType::None);
        viewer.weekly_tasks.kill_tasks.push(WeeklyKillTask {
            monster_race: 77,
            kills_needed: 300,
            kills_done: 50,
        });

        let mut msg = OutputMessage::new();
        add_creature_with_viewer(&mut msg, &creature, true, 0, &viewer, 77);
        let (n, icons) = read_known_creature_icons(msg.as_bytes());
        assert_eq!(n, 1);
        assert_eq!(icons[0], (8, 1, 0), "WeeklyTask serialize=8 cat=Modifications=1");
    }

    // ════════════════════════════════════════════════════════════════════
    // 0xB4 send_text_message_* — variantes channel/damage/heal/exp
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn send_text_message_guild_writes_channel_id_zero() {
        // C++ types 33/34/35 escrevem u16 channelId(0) antes do text
        let mut msg = OutputMessage::new();
        send_text_message(&mut msg, 33, "Hello guild");
        let bytes = msg.as_bytes();
        // 0xB4 + type(1) + channel_id(2) + text(2+11)
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 33);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0); // channel
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 11); // text len
        assert_eq!(&bytes[6..17], b"Hello guild");
    }

    #[test]
    fn send_text_message_party_management_includes_channel() {
        let mut msg = OutputMessage::new();
        send_text_message(&mut msg, 34, "x");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[1], 34);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0);
        // length total: 1 + 1 + 2 + 2 + 1 = 7
        assert_eq!(bytes.len(), 7);
    }

    #[test]
    fn send_text_message_party_includes_channel() {
        let mut msg = OutputMessage::new();
        send_text_message(&mut msg, 35, "ok");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[1], 35);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0);
    }

    #[test]
    fn send_text_message_other_types_skip_channel() {
        // type 22 (server status) e regular: nao deve escrever channelId
        let mut msg = OutputMessage::new();
        send_text_message(&mut msg, 22, "Welcome");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 22);
        // text length logo apos type (sem channel)
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 7); // "Welcome"
        assert_eq!(&bytes[4..11], b"Welcome");
    }

    #[test]
    fn send_text_message_damage_layout_15_bytes_plus_text() {
        // damage type 23: 0xB4(1) + type(1) + position(5) + primary_value(4)
        //   + primary_color(1) + secondary_value(4) + secondary_color(1)
        //   + text(2+N)
        let mut msg = OutputMessage::new();
        let pos = Position::new(100, 200, 7);
        send_text_message_damage(&mut msg, 23, "5 hp", &pos, 5, 0xC0, 0, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 23);
        // position
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 100);
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 200);
        assert_eq!(bytes[6], 7);
        // primary_value
        assert_eq!(u32::from_le_bytes([bytes[7], bytes[8], bytes[9], bytes[10]]), 5);
        assert_eq!(bytes[11], 0xC0); // primary_color
        // secondary_value
        assert_eq!(u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]), 0);
        assert_eq!(bytes[16], 0);
        // text "5 hp"
        assert_eq!(u16::from_le_bytes([bytes[17], bytes[18]]), 4);
        assert_eq!(&bytes[19..23], b"5 hp");
    }

    #[test]
    fn send_text_message_healed_no_secondary() {
        // heal type 25: 0xB4 + type + pos(5) + value(4) + color(1) + text
        let mut msg = OutputMessage::new();
        let pos = Position::new(50, 60, 7);
        send_text_message_healed(&mut msg, 25, "+10", &pos, 10, 0x40);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 25);
        assert_eq!(u32::from_le_bytes([bytes[7], bytes[8], bytes[9], bytes[10]]), 10);
        assert_eq!(bytes[11], 0x40);
        assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), 3); // "+10"
    }

    #[test]
    fn send_text_message_experience_uses_u64() {
        // exp type 26: pos(5) + u64(8) + color(1) + text
        let mut msg = OutputMessage::new();
        let pos = Position::new(10, 20, 7);
        send_text_message_experience(&mut msg, 26, "exp", &pos, 1_234_567_890u64, 0x95);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 26);
        // position 5 bytes
        assert_eq!(bytes[6], 7);
        // u64 value
        let value = u64::from_le_bytes(bytes[7..15].try_into().unwrap());
        assert_eq!(value, 1_234_567_890u64);
        assert_eq!(bytes[15], 0x95);
    }

    #[test]
    fn send_text_message_channel_explicit_channel_id() {
        // helper send_text_message_channel: opcode + type + u16 channel + text
        let mut msg = OutputMessage::new();
        send_text_message_channel(&mut msg, 33, "test", 9999);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB4);
        assert_eq!(bytes[1], 33);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 9999);
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 4); // "test"
    }

    // ════════════════════════════════════════════════════════════════════
    // add_item_with_item — depende de APPEARANCE_FLAGS + ITEM_TYPES (OnceLock)
    //
    // NOTA: OnceLock e compartilhado entre tests da mesma binary. Se outro
    // teste init com IDs diferentes, nossos itens podem nao estar visiveis.
    // Estrategia: usar IDs do conjunto comum (3031 stackable, 100 simples)
    // que outros tests ja registram. Para branches duration/charges/podium
    // documentados em sessoes anteriores (ms->s, brand_new flag), nao da
    // pra testar aqui sem refatorar os helpers — DOCUMENTADO no relatorio.
    // ════════════════════════════════════════════════════════════════════

    /// Inicializa registries minimas se ainda nao houverem sido — usa
    /// `get_or_init`, entao no-op se outro modulo ja tiver inicializado.
    /// Se outro tests ja iniciou com IDs diferentes, nossos add_item tests
    /// dependem dos IDs registrados por aquele teste.
    fn try_seed_item_registries() {
        use crate::io::appearances::{AppearanceItemFlags, APPEARANCE_FLAGS};
        use crate::items::item_type::{ItemFlags, ItemType, ITEM_TYPES};
        use std::collections::HashMap;

        ITEM_TYPES.get_or_init(|| {
            let mut map = HashMap::new();
            // Item simples (no flags) — mesmo set usado por items/item.rs::ensure_item_registry
            let helmet = ItemType::new(100);
            map.insert(helmet.id, helmet);
            let mut gold = ItemType::new(3031);
            gold.flags = ItemFlags { stackable: true, ..Default::default() };
            map.insert(gold.id, gold);
            let mut backpack = ItemType::new(1988);
            backpack.flags = ItemFlags { container: true, ..Default::default() };
            map.insert(backpack.id, backpack);
            map
        });
        APPEARANCE_FLAGS.get_or_init(|| {
            let mut map = HashMap::new();
            map.insert(100, AppearanceItemFlags::default()); // sem flags
            map.insert(
                3031,
                AppearanceItemFlags { stackable: true, ..Default::default() },
            );
            map.insert(
                1988,
                AppearanceItemFlags { container: true, ..Default::default() },
            );
            map
        });
    }

    #[test]
    fn add_item_with_item_type_zero_writes_nothing() {
        // type_id == 0 → early return
        let mut msg = OutputMessage::new();
        let item = crate::items::item::Item::new(0u32, 0u16);
        add_item_with_item(&mut msg, &item);
        assert_eq!(msg.length(), 0);
    }

    #[test]
    fn add_item_with_item_unknown_id_writes_only_id() {
        // type_id != 0 mas sem APPEARANCE_FLAGS → apenas u16 do id (default flags = no extras)
        try_seed_item_registries();
        let mut msg = OutputMessage::new();
        // Use ID 60000 que nao deve estar em nenhum APPEARANCE_FLAGS map
        let item = crate::items::item::Item::new(0u32, 60_000u16);
        add_item_with_item(&mut msg, &item);
        let bytes = msg.as_bytes();
        // Sem flags → sem extras: apenas u16 com type_id
        assert_eq!(bytes.len(), 2);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 60_000);
    }

    #[test]
    fn add_item_with_item_stackable_writes_count_byte() {
        try_seed_item_registries();
        // 3031 e stackable conforme seed compartilhada
        if crate::io::appearances::get_appearance_flags(3031).map_or(true, |f| !f.stackable) {
            // Outro teste registrou primeiro sem stackable — skip silencioso
            return;
        }
        let mut item = crate::items::item::Item::new(0u32, 3031u16);
        item.count = 42;
        let mut msg = OutputMessage::new();
        add_item_with_item(&mut msg, &item);
        let bytes = msg.as_bytes();
        // u16 type_id + u8 count
        assert_eq!(bytes.len(), 3);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 3031);
        assert_eq!(bytes[2], 42);
    }

    #[test]
    fn add_item_with_item_stackable_clamps_count_to_255() {
        try_seed_item_registries();
        if crate::io::appearances::get_appearance_flags(3031).map_or(true, |f| !f.stackable) {
            return;
        }
        let mut item = crate::items::item::Item::new(0u32, 3031u16);
        item.count = 1000; // > u8::MAX
        let mut msg = OutputMessage::new();
        add_item_with_item(&mut msg, &item);
        let bytes = msg.as_bytes();
        // C++ envia (uint8_t) min(count, 255)
        assert_eq!(bytes[2], 255);
    }

    #[test]
    fn add_item_with_item_container_writes_zero_special_byte() {
        try_seed_item_registries();
        if crate::io::appearances::get_appearance_flags(1988).map_or(true, |f| !f.container) {
            return;
        }
        let item = crate::items::item::Item::new(0u32, 1988u16);
        let mut msg = OutputMessage::new();
        add_item_with_item(&mut msg, &item);
        let bytes = msg.as_bytes();
        // u16 + u8(0x00)
        assert_eq!(bytes.len(), 3);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 1988);
        assert_eq!(bytes[2], 0x00);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 34d (Fase 6) — bateria adicional de helpers send.rs
    //
    // Cobre helpers ainda nao testados: distance_shoot, sounds, vip,
    // change_speed, walkthrough, square, type, modal_window, quest_log,
    // tutorial, marker, resource_balance (com branches), spell_cooldown,
    // experience_tracker, fyi_box, ambient/music sound, party helpers.
    // ════════════════════════════════════════════════════════════════════

    // ── 0x83 send_distance_shoot ─────────────────────────────────────────

    #[test]
    fn send_distance_shoot_basic_east() {
        let mut msg = OutputMessage::new();
        let from = Position::new(100, 100, 7);
        let to = Position::new(105, 100, 7);
        send_distance_shoot(&mut msg, &from, &to, 11);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x83);
        // position from
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 100);
        assert_eq!(u16::from_le_bytes([bytes[3], bytes[4]]), 100);
        assert_eq!(bytes[5], 7);
        // sub-type create distance effect
        assert_eq!(bytes[6], 0x04);
        // effect_type u16
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 11);
        // dx = +5, dy = 0
        assert_eq!(bytes[9] as i8, 5);
        assert_eq!(bytes[10] as i8, 0);
        // source byte + end loop
        assert_eq!(bytes[11], 0x00);
        assert_eq!(bytes[12], 0x00);
    }

    #[test]
    fn send_distance_shoot_negative_delta_clamped() {
        // delta deve ser clamped em [-128, 127] — usar dx=200 (> 127) e
        // dy=-200 (< -128) para verificar o clamp.
        let mut msg = OutputMessage::new();
        let from = Position::new(1000, 1000, 7);
        let to = Position::new(1300, 800, 7); // dx=+300, dy=-200
        send_distance_shoot(&mut msg, &from, &to, 1);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[9] as i8, 127); // clamp positivo
        assert_eq!(bytes[10] as i8, -128); // clamp negativo
    }

    #[test]
    fn send_distance_shoot_diagonal_se() {
        // Diagonal SE: dx=+1, dy=+1
        let mut msg = OutputMessage::new();
        let from = Position::new(50, 50, 7);
        let to = Position::new(51, 51, 7);
        send_distance_shoot(&mut msg, &from, &to, 3);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[9] as i8, 1);
        assert_eq!(bytes[10] as i8, 1);
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 3);
    }

    // ── 0x83 send_single_sound_effect / send_double_sound_effect ─────────

    #[test]
    fn send_single_sound_effect_layout() {
        let mut msg = OutputMessage::new();
        let pos = Position::new(10, 20, 7);
        send_single_sound_effect(&mut msg, &pos, 0x05, 0x01, 0xCAFE);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x83);
        // pos(5) + sound_type + source_type + sound_id(2) + end
        assert_eq!(bytes[6], 0x05);
        assert_eq!(bytes[7], 0x01);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0xCAFE);
        assert_eq!(bytes[10], 0x00);
        assert_eq!(bytes.len(), 11);
    }

    #[test]
    fn send_double_sound_effect_layout() {
        let mut msg = OutputMessage::new();
        let pos = Position::new(1, 2, 7);
        send_double_sound_effect(&mut msg, &pos, 0x10, 0x1111, 0x20, 0x2222);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x83);
        // opcode + pos(5) + 0x06 + source1 + id1(2) + 0x07 + 0x01 + source2 + id2(2) + end
        assert_eq!(bytes[6], 0x06);
        assert_eq!(bytes[7], 0x10);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0x1111);
        assert_eq!(bytes[10], 0x07);
        assert_eq!(bytes[11], 0x01);
        assert_eq!(bytes[12], 0x20);
        assert_eq!(u16::from_le_bytes([bytes[13], bytes[14]]), 0x2222);
        assert_eq!(bytes[15], 0x00);
    }

    // ── 0x85 ambient/music ──────────────────────────────────────────────

    #[test]
    fn send_ambient_sound_effect_marker() {
        let mut msg = OutputMessage::new();
        send_ambient_sound_effect(&mut msg, 0x1234);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x85);
        assert_eq!(bytes[1], 0x00); // ambient marker
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0x1234);
    }

    #[test]
    fn send_music_sound_effect_marker() {
        let mut msg = OutputMessage::new();
        send_music_sound_effect(&mut msg, 0xBEEF);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x85);
        assert_eq!(bytes[1], 0x01); // music marker
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0xBEEF);
    }

    #[test]
    fn send_disable_login_music_writes_zero_id() {
        let mut msg = OutputMessage::new();
        send_disable_login_music(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x85);
        assert_eq!(bytes[1], 0x01);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0);
    }

    // ── 0x84 send_remove_magic_effect ─────────────────────────────────

    #[test]
    fn send_remove_magic_effect_writes_u16_effect() {
        let mut msg = OutputMessage::new();
        let pos = Position::new(7, 8, 7);
        send_remove_magic_effect(&mut msg, &pos, 0x0042);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x84);
        // pos(5)
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 7);
        assert_eq!(u16::from_le_bytes([bytes[3], bytes[4]]), 8);
        assert_eq!(bytes[5], 7);
        // u16 effect
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 0x0042);
        assert_eq!(bytes.len(), 8);
    }

    // ── 0x83 send_magic_effect ──────────────────────────────────────────

    #[test]
    fn send_magic_effect_writes_create_effect_marker() {
        let mut msg = OutputMessage::new();
        let pos = Position::new(50, 60, 5);
        send_magic_effect(&mut msg, &pos, 0xABCD);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x83);
        assert_eq!(bytes[6], 0x03); // CREATE_EFFECT marker
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 0xABCD);
        assert_eq!(bytes[9], 0x00); // source
        assert_eq!(bytes[10], 0x00); // end loop
    }

    // ── 0x8F send_creature_speed / send_change_speed ─────────────────────

    #[test]
    fn send_creature_speed_layout() {
        let mut msg = OutputMessage::new();
        send_creature_speed(&mut msg, 0xDEADBEEF, 220, 350);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8F);
        assert_eq!(
            u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]),
            0xDEADBEEF
        );
        assert_eq!(u16::from_le_bytes([bytes[5], bytes[6]]), 220);
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 350);
    }

    #[test]
    fn send_change_speed_delegates_to_creature_speed() {
        // Mesma serializacao byte-a-byte que send_creature_speed.
        let mut a = OutputMessage::new();
        let mut b = OutputMessage::new();
        send_creature_speed(&mut a, 42, 100, 200);
        send_change_speed(&mut b, 42, 100, 200);
        assert_eq!(a.as_bytes(), b.as_bytes());
    }

    // ── 0x91 send_creature_shield ───────────────────────────────────────

    #[test]
    fn send_creature_shield_layout() {
        let mut msg = OutputMessage::new();
        send_creature_shield(&mut msg, 7, 0x05);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x91);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 7);
        assert_eq!(bytes[5], 0x05);
        assert_eq!(bytes.len(), 6);
    }

    // ── 0x92 send_creature_walkthrough (inverte byte) — fase 6 ───────────

    #[test]
    fn send_creature_walkthrough_true_writes_zero_fase6() {
        let mut msg = OutputMessage::new();
        send_creature_walkthrough(&mut msg, 99, true);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x92);
        assert_eq!(bytes[5], 0x00); // walkthrough=true → byte 0 (pode atravessar)
    }

    #[test]
    fn send_creature_walkthrough_false_writes_one_fase6() {
        let mut msg = OutputMessage::new();
        send_creature_walkthrough(&mut msg, 99, false);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[5], 0x01); // walkthrough=false → byte 1 (bloqueado)
    }

    // ── 0x93 send_creature_square ───────────────────────────────────────

    #[test]
    fn send_creature_square_writes_marker_and_color() {
        let mut msg = OutputMessage::new();
        send_creature_square(&mut msg, 12345, 0x0F);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x93);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 12345);
        assert_eq!(bytes[5], 0x01); // marker
        assert_eq!(bytes[6], 0x0F); // color
    }

    // ── 0x95 send_creature_type ─────────────────────────────────────────

    #[test]
    fn send_creature_type_player_no_master_id() {
        let mut msg = OutputMessage::new();
        send_creature_type(&mut msg, 1, CreatureType::Player as u8, None);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x95);
        assert_eq!(bytes[5], CreatureType::Player as u8);
        // Sem master_id porque nao e SummonPlayer
        assert_eq!(bytes.len(), 6);
    }

    #[test]
    fn send_creature_type_summon_player_writes_master_id() {
        let mut msg = OutputMessage::new();
        send_creature_type(&mut msg, 1, CreatureType::SummonPlayer as u8, Some(0xCAFEF00D));
        let bytes = msg.as_bytes();
        assert_eq!(bytes[5], CreatureType::SummonPlayer as u8);
        assert_eq!(
            u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]),
            0xCAFEF00D
        );
    }

    #[test]
    fn send_creature_type_summon_others_remapped_to_player() {
        // C++ SUMMON_OTHERS → SUMMON_PLAYER no protocolo (sem leakar tipo interno).
        let mut msg = OutputMessage::new();
        send_creature_type(&mut msg, 1, CreatureType::SummonOthers as u8, Some(7));
        let bytes = msg.as_bytes();
        assert_eq!(bytes[5], CreatureType::SummonPlayer as u8);
        assert_eq!(
            u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]),
            7
        );
    }

    // ── 0x8B type 14 send_creature_icon ─────────────────────────────────

    #[test]
    fn send_creature_icon_caps_at_three() {
        let mut msg = OutputMessage::new();
        let icons = vec![(1u8, 0u8, 100u16), (2, 0, 200), (3, 0, 300), (4, 0, 400)];
        send_creature_icon(&mut msg, 99, &icons);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8B);
        assert_eq!(bytes[5], 14); // type icon
        assert_eq!(bytes[6], 3); // count capped a 3
        // 5 bytes por icone desde o 15.30
        assert_eq!(bytes.len(), 1 + 4 + 1 + 1 + 15);
        // Primeiro icon
        assert_eq!(bytes[7], 1);
        assert_eq!(bytes[8], 0);
        assert_eq!(u16::from_le_bytes([bytes[9], bytes[10]]), 100);
    }

    #[test]
    fn send_creature_icon_empty_writes_zero_count() {
        let mut msg = OutputMessage::new();
        send_creature_icon_empty(&mut msg, 7);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8B);
        assert_eq!(bytes[5], 14);
        assert_eq!(bytes[6], 0);
        assert_eq!(bytes.len(), 7);
    }

    // ── compute_viewer_task_icons + send_creature_icon_with_augment ─────

    /// Helper: build a Player viewer with optional bounty + weekly task targets.
    fn make_viewer_with_targets(
        bounty_race: Option<u16>,
        weekly_races: &[u16],
    ) -> Player {
        let mut p = Player::new(1, 1);
        if let Some(race) = bounty_race {
            p.bounty_tasks.current_race = race;
            p.bounty_tasks.kills_done = 0;
            p.bounty_tasks.kills_needed = 100;
        }
        for &race in weekly_races {
            p.weekly_tasks.kill_tasks.push(
                crate::creatures::player::systems::weekly_tasks::WeeklyKillTask {
                    monster_race: race,
                    kills_needed: 300,
                    kills_done: 0,
                },
            );
        }
        p
    }

    #[test]
    fn viewer_without_tasks_gets_intrinsic_icons_only() {
        let viewer = Player::new(1, 1);
        let intrinsic = vec![(5u8, 1u8, 0u16)]; // Fiendish
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 1234);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8B);
        assert_eq!(bytes[5], 14);
        assert_eq!(bytes[6], 1); // count = 1 (intrinsic only)
        assert_eq!(bytes[7], 5); // Fiendish serialize_id
        assert_eq!(bytes[8], 1); // Modifications category
    }

    #[test]
    fn viewer_with_bounty_target_gets_extra_bounty_icon() {
        let viewer = make_viewer_with_targets(Some(1234), &[]);
        let intrinsic: Vec<(u8, u8, u16)> = vec![]; // no intrinsic icons
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 1234);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 1); // count = 1 (bounty only)
        assert_eq!(bytes[7], CREATURE_ICON_BOUNTY_TASK);
        assert_eq!(bytes[8], CREATURE_ICON_CATEGORY_MODIFICATIONS);
        assert_eq!(u16::from_le_bytes([bytes[9], bytes[10]]), 0);
    }

    #[test]
    fn viewer_with_weekly_target_gets_extra_weekly_icon() {
        let viewer = make_viewer_with_targets(None, &[1234]);
        let intrinsic = vec![(4u8, 1u8, 0u16)]; // Influenced
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 1234);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 2); // intrinsic + weekly
        assert_eq!(bytes[7], 4); // Influenced first
        assert_eq!(bytes[12], CREATURE_ICON_WEEKLY_TASK); // weekly second
        assert_eq!(bytes[13], CREATURE_ICON_CATEGORY_MODIFICATIONS);
    }

    #[test]
    fn task_icons_skipped_for_non_matching_race() {
        let viewer = make_viewer_with_targets(Some(9999), &[8888]);
        let intrinsic: Vec<(u8, u8, u16)> = vec![];
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 1234);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 0); // no icons match this race
    }

    #[test]
    fn task_icons_skipped_when_race_zero() {
        // Players, summons, NPCs never receive task augment.
        let viewer = make_viewer_with_targets(Some(1234), &[1234]);
        let intrinsic = vec![(5u8, 1u8, 0u16)];
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 1); // intrinsic only, no augment
        assert_eq!(bytes[7], 5);
    }

    #[test]
    fn intrinsic_plus_bounty_plus_weekly_caps_at_three() {
        let viewer = make_viewer_with_targets(Some(1234), &[1234]);
        // 2 intrinsic + 2 augment = 4 → cap at 3
        let intrinsic = vec![(1u8, 1u8, 0u16), (2u8, 1u8, 0u16), (3u8, 1u8, 0u16)];
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 1234);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 3); // capped at 3
        // Only the 3 intrinsic should fit; augment displaced
        assert_eq!(bytes[7], 1);
        assert_eq!(bytes[12], 2);
        assert_eq!(bytes[17], 3);
        // Total length = header(1) + cid(4) + type(1) + count(1) + 3*5 = 22
        assert_eq!(bytes.len(), 22);
    }

    #[test]
    fn two_viewers_with_different_targets_get_different_packets() {
        let intrinsic = vec![(5u8, 1u8, 0u16)]; // shared intrinsic
        let viewer_a = make_viewer_with_targets(Some(1234), &[]);
        let viewer_b = make_viewer_with_targets(Some(9999), &[]);

        let mut msg_a = OutputMessage::new();
        let mut msg_b = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg_a, 42, &intrinsic, &viewer_a, 1234);
        send_creature_icon_with_augment(&mut msg_b, 42, &intrinsic, &viewer_b, 1234);

        // Viewer A: intrinsic + bounty (race matches) → 2 icons
        assert_eq!(msg_a.as_bytes()[6], 2);
        // Viewer B: intrinsic only (bounty targets a different race) → 1 icon
        assert_eq!(msg_b.as_bytes()[6], 1);
        assert_ne!(msg_a.as_bytes(), msg_b.as_bytes());
    }

    #[test]
    fn completed_bounty_does_not_emit_icon() {
        let mut viewer = make_viewer_with_targets(Some(1234), &[]);
        // Mark bounty completed (kills_done >= kills_needed).
        viewer.bounty_tasks.kills_done = viewer.bounty_tasks.kills_needed;
        let intrinsic: Vec<(u8, u8, u16)> = vec![];
        let mut msg = OutputMessage::new();
        send_creature_icon_with_augment(&mut msg, 42, &intrinsic, &viewer, 1234);
        assert_eq!(msg.as_bytes()[6], 0);
    }

    // ── 0xA4 / 0xA5 / 0xA6 cooldowns ─────────────────────────────────────

    #[test]
    fn send_spell_cooldown_writes_u16_id() {
        let mut msg = OutputMessage::new();
        send_spell_cooldown(&mut msg, 0xABCD, 1500);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xA4);
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 0xABCD);
        assert_eq!(u32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]), 1500);
    }

    #[test]
    fn send_spell_group_cooldown_writes_u8_group() {
        let mut msg = OutputMessage::new();
        send_spell_group_cooldown(&mut msg, 5, 8000);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xA5);
        assert_eq!(bytes[1], 5);
        assert_eq!(u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]), 8000);
    }

    #[test]
    fn send_use_item_cooldown_layout() {
        let mut msg = OutputMessage::new();
        send_use_item_cooldown(&mut msg, 60_000);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xA6);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 60_000);
    }

    // ── 0xB5 send_cancel_walk ────────────────────────────────────────────

    #[test]
    fn send_cancel_walk_writes_direction() {
        let mut msg = OutputMessage::new();
        send_cancel_walk(&mut msg, 3); // SOUTH
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB5);
        assert_eq!(bytes[1], 3);
    }

    // ── 0xA7 send_fight_modes ────────────────────────────────────────────

    #[test]
    fn send_fight_modes_writes_pvp_dove_byte() {
        let mut msg = OutputMessage::new();
        send_fight_modes(&mut msg, 1, 0, 1);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xA7);
        assert_eq!(bytes[1], 1);
        assert_eq!(bytes[2], 0);
        assert_eq!(bytes[3], 1);
        assert_eq!(bytes[4], 0x00); // PVP_MODE_DOVE
        assert_eq!(bytes.len(), 5);
    }

    // ── 0xB7 send_unjustified_points ────────────────────────────────────

    #[test]
    fn send_unjustified_points_layout() {
        let mut msg = OutputMessage::new();
        send_unjustified_points(&mut msg, 10, 20, 30, 40, 50, 60, 7);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB7);
        assert_eq!(bytes[1..=7], [10, 20, 30, 40, 50, 60, 7]);
    }

    // ── 0xB8 send_open_pvp_situations ────────────────────────────────────

    #[test]
    fn send_open_pvp_situations_layout() {
        let mut msg = OutputMessage::new();
        send_open_pvp_situations(&mut msg, 5);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB8);
        assert_eq!(bytes[1], 5);
    }

    // ── 0xEE send_resource_balance — branches signed/unsigned ────────────

    #[test]
    fn send_resource_balance_default_writes_u64() {
        // resource_type = 0x00 (RESOURCE_BANK) → u64
        let mut msg = OutputMessage::new();
        send_resource_balance(&mut msg, 0x00, 0x1122334455667788);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xEE);
        assert_eq!(bytes[1], 0x00);
        assert_eq!(bytes.len(), 1 + 1 + 8);
        let v = u64::from_le_bytes(bytes[2..10].try_into().unwrap());
        assert_eq!(v, 0x1122334455667788);
    }

    #[test]
    fn send_resource_balance_charm_family_writes_u32() {
        // 0x1E..0x21 são CharmResource_t — devem usar u32 para nao
        // dessincronizar o cliente (bug documentado em send.rs).
        for resource_type in [0x1Eu8, 0x1F, 0x20, 0x21] {
            let mut msg = OutputMessage::new();
            send_resource_balance(&mut msg, resource_type, 0xFFFF_FFFF);
            let bytes = msg.as_bytes();
            assert_eq!(bytes[0], 0xEE);
            assert_eq!(bytes[1], resource_type);
            assert_eq!(bytes.len(), 1 + 1 + 4, "charm 0x{:02X} deve usar u32", resource_type);
            let v = u32::from_le_bytes(bytes[2..6].try_into().unwrap());
            assert_eq!(v, 0xFFFF_FFFF);
        }
    }

    #[test]
    fn send_resource_balance_bounty_soulseals_writes_u32() {
        for resource_type in [0x56u8, 0x57] {
            let mut msg = OutputMessage::new();
            send_resource_balance(&mut msg, resource_type, 1000);
            let bytes = msg.as_bytes();
            assert_eq!(bytes.len(), 1 + 1 + 4);
            assert_eq!(u32::from_le_bytes(bytes[2..6].try_into().unwrap()), 1000);
        }
    }

    // ── 0xEE send_charm_resource_balance (overload u32) ─────────────────

    #[test]
    fn send_charm_resource_balance_writes_u32() {
        let mut msg = OutputMessage::new();
        send_charm_resource_balance(&mut msg, 0x1E, 0xCAFEF00D);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xEE);
        assert_eq!(bytes[1], 0x1E);
        assert_eq!(u32::from_le_bytes(bytes[2..6].try_into().unwrap()), 0xCAFEF00D);
        assert_eq!(bytes.len(), 6);
    }

    // ── 0xAF send_experience_tracker ────────────────────────────────────

    #[test]
    fn send_experience_tracker_writes_two_u64() {
        let mut msg = OutputMessage::new();
        send_experience_tracker(&mut msg, 12345, 67890);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xAF);
        assert_eq!(u64::from_le_bytes(bytes[1..9].try_into().unwrap()), 12345);
        assert_eq!(u64::from_le_bytes(bytes[9..17].try_into().unwrap()), 67890);
        assert_eq!(bytes.len(), 1 + 8 + 8);
    }

    // ── 0xD2 send_vip ────────────────────────────────────────────────────

    #[test]
    fn send_vip_clamps_icon_to_10() {
        let mut msg = OutputMessage::new();
        send_vip(&mut msg, 42, "Bob", "best friend", 999, true, 1, &[3, 5]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD2);
        // guid u32
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 42);
        // name string ("Bob" len=3)
        let mut cur = 5;
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 3);
        cur += 2 + 3;
        // description "best friend" len=11
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 11);
        cur += 2 + 11;
        // icon clamped to 10
        let icon = u32::from_le_bytes([bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3]]);
        assert_eq!(icon, 10);
        cur += 4;
        assert_eq!(bytes[cur], 0x01); // notify=true
        cur += 1;
        assert_eq!(bytes[cur], 1); // status
        cur += 1;
        assert_eq!(bytes[cur], 2); // 2 groups
        assert_eq!(bytes[cur + 1], 3);
        assert_eq!(bytes[cur + 2], 5);
    }

    #[test]
    fn send_vip_notify_false_writes_zero() {
        let mut msg = OutputMessage::new();
        send_vip(&mut msg, 0, "x", "y", 0, false, 0, &[]);
        let bytes = msg.as_bytes();
        // pular ate o notify byte: opcode(1) + guid(4) + name(2+1) + desc(2+1) + icon(4) = 15
        assert_eq!(bytes[15], 0x00);
    }

    // ── 0xD3 send_updated_vip_status ────────────────────────────────────

    #[test]
    fn send_updated_vip_status_layout() {
        let mut msg = OutputMessage::new();
        send_updated_vip_status(&mut msg, 0xCAFEBABE, 2);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD3);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 0xCAFEBABE);
        assert_eq!(bytes[5], 2);
        assert_eq!(bytes.len(), 6);
    }

    // ── 0xD4 send_vip_groups ─────────────────────────────────────────────

    #[test]
    fn send_vip_groups_remaining_slots() {
        let mut msg = OutputMessage::new();
        send_vip_groups(&mut msg, &[(1, "Friends", true), (2, "Foes", false)]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD4);
        assert_eq!(bytes[1], 2); // count
        // remaining = 5 - 2 = 3
        let last = *bytes.last().unwrap();
        assert_eq!(last, 3);
    }

    #[test]
    fn send_vip_groups_saturating_when_full() {
        let mut msg = OutputMessage::new();
        let groups = vec![
            (1u8, "g1", true),
            (2, "g2", true),
            (3, "g3", true),
            (4, "g4", true),
            (5, "g5", true),
            (6, "g6", true), // > 5 → saturating to 0
        ];
        send_vip_groups(&mut msg, &groups);
        let bytes = msg.as_bytes();
        assert_eq!(*bytes.last().unwrap(), 0); // saturating sub
    }

    // ── 0xF0 send_quest_log ──────────────────────────────────────────────

    #[test]
    fn send_quest_log_layout() {
        let mut msg = OutputMessage::new();
        send_quest_log(
            &mut msg,
            &[(1, "Quest A", false), (2, "Quest B", true)],
        );
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xF0);
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 2);
        // primeiro quest
        assert_eq!(u16::from_le_bytes([bytes[3], bytes[4]]), 1);
        assert_eq!(u16::from_le_bytes([bytes[5], bytes[6]]), 7); // "Quest A"
        assert_eq!(&bytes[7..14], b"Quest A");
        assert_eq!(bytes[14], 0x00); // not completed
        // segundo quest
        assert_eq!(u16::from_le_bytes([bytes[15], bytes[16]]), 2);
        assert_eq!(u16::from_le_bytes([bytes[17], bytes[18]]), 7);
        assert_eq!(&bytes[19..26], b"Quest B");
        assert_eq!(bytes[26], 0x01); // completed
    }

    // ── 0xF1 send_quest_line ─────────────────────────────────────────────

    #[test]
    fn send_quest_line_layout() {
        let mut msg = OutputMessage::new();
        send_quest_line(&mut msg, 42, &[(1, "M1", "Desc1")]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xF1);
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 42);
        assert_eq!(bytes[3], 1); // 1 mission
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1); // mission id
        // M1 (2)
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 2);
        assert_eq!(&bytes[8..10], b"M1");
        // Desc1 (5)
        assert_eq!(u16::from_le_bytes([bytes[10], bytes[11]]), 5);
        assert_eq!(&bytes[12..17], b"Desc1");
    }

    // ── 0xFA send_modal_window ───────────────────────────────────────────

    #[test]
    fn send_modal_window_layout() {
        let mut msg = OutputMessage::new();
        send_modal_window(
            &mut msg,
            999,
            "Title",
            "Hi",
            &[("OK", 1), ("Cancel", 2)],
            &[("A", 10)],
            2,
            1,
            true,
        );
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xFA);
        assert_eq!(u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]), 999);
        let mut cur = 5;
        // title "Title" (5)
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 5);
        cur += 2 + 5;
        // message "Hi" (2)
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 2);
        cur += 2 + 2;
        // buttons count
        assert_eq!(bytes[cur], 2);
        cur += 1;
        // button 1: "OK" (2) + id(1)
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 2);
        cur += 2 + 2;
        assert_eq!(bytes[cur], 1);
        cur += 1;
        // button 2: "Cancel" (6) + id(2)
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 6);
        cur += 2 + 6;
        assert_eq!(bytes[cur], 2);
        cur += 1;
        // choices count
        assert_eq!(bytes[cur], 1);
        cur += 1;
        // choice "A" (1) + id(10)
        assert_eq!(u16::from_le_bytes([bytes[cur], bytes[cur + 1]]), 1);
        cur += 2 + 1;
        assert_eq!(bytes[cur], 10);
        cur += 1;
        // default escape, default enter, priority
        assert_eq!(bytes[cur], 2);
        assert_eq!(bytes[cur + 1], 1);
        assert_eq!(bytes[cur + 2], 0x01); // priority=true
    }

    // ── 0xDC send_tutorial / 0xDD send_add_marker ────────────────────────

    #[test]
    fn send_tutorial_layout() {
        let mut msg = OutputMessage::new();
        send_tutorial(&mut msg, 7);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDC);
        assert_eq!(bytes[1], 7);
        assert_eq!(bytes.len(), 2);
    }

    #[test]
    fn send_add_marker_layout() {
        let mut msg = OutputMessage::new();
        let pos = Position::new(100, 200, 7);
        send_add_marker(&mut msg, &pos, 3, "X marks the spot");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDD);
        assert_eq!(bytes[1], 0x00); // CyclopediaMapData
        // pos(5)
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 100);
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 200);
        assert_eq!(bytes[6], 7);
        // mark_type
        assert_eq!(bytes[7], 3);
        // string len
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 16);
        assert_eq!(&bytes[10..26], b"X marks the spot");
    }

    // ── 0x15 send_fyi_box / 0x63 send_client_check ───────────────────────

    #[test]
    fn send_fyi_box_layout() {
        let mut msg = OutputMessage::new();
        send_fyi_box(&mut msg, "Heads up!");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x15);
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 9);
        assert_eq!(&bytes[3..12], b"Heads up!");
    }

    #[test]
    fn send_client_check_layout() {
        let mut msg = OutputMessage::new();
        send_client_check(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x63); // SERVER_CLIENT_CHECK
                                    // resto e payload fixo — basta verificar que escreveu mais que 1 byte
        assert!(bytes.len() > 1);
    }

    // ── 0x91 send_creature_shield e 0x90 party shield gate ──────────────

    #[test]
    fn send_party_creature_shield_delegates_to_creature_shield() {
        let mut a = OutputMessage::new();
        let mut b = OutputMessage::new();
        send_creature_shield(&mut a, 99, 0x07);
        send_party_creature_shield(&mut b, 99, 0x07);
        assert_eq!(a.as_bytes(), b.as_bytes());
    }

    // ── 0x8C send_creature_health gate (party_creature_health clamps 100) ─

    #[test]
    fn send_party_creature_health_clamps_to_100() {
        // mana_percent > 100 deve ser clamped a 100 (nao quebra a barra do client).
        let mut msg = OutputMessage::new();
        send_party_creature_health(&mut msg, 1, 200);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8C);
        assert_eq!(bytes[5], 100);
    }

    // ── 0x8B type 11 send_party_player_mana clamp ────────────────────────

    #[test]
    fn send_party_player_mana_clamp_to_100() {
        let mut msg = OutputMessage::new();
        send_party_player_mana(&mut msg, 1, 250);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8B);
        assert_eq!(bytes[5], 11); // type
        assert_eq!(bytes[6], 100); // clamped
    }

    #[test]
    fn send_party_player_mana_under_limit_passes_through() {
        let mut msg = OutputMessage::new();
        send_party_player_mana(&mut msg, 1, 73);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 73);
    }

    // ── 0x8B type 12 show_status / type 13 vocation ──────────────────────

    #[test]
    fn send_party_creature_show_status_true_writes_one() {
        let mut msg = OutputMessage::new();
        send_party_creature_show_status(&mut msg, 1, true);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[5], 12);
        assert_eq!(bytes[6], 0x01);
    }

    #[test]
    fn send_party_creature_show_status_false_writes_zero() {
        let mut msg = OutputMessage::new();
        send_party_creature_show_status(&mut msg, 1, false);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6], 0x00);
    }

    #[test]
    fn send_player_vocation_delegates_to_party_player_vocation() {
        let mut a = OutputMessage::new();
        let mut b = OutputMessage::new();
        send_player_vocation(&mut a, 7, 4);
        send_party_player_vocation(&mut b, 7, 4);
        assert_eq!(a.as_bytes(), b.as_bytes());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Sessao 35 — Fase 7: helpers grandes nao testados em send.rs
    //
    // Cobertura por categoria:
    //  - Cyclopedia (DA types 3/4/6/7/8/9/10/11/13/14/15) + house list (C7)
    //  - Forge (87/88/89/8A) + house auction (C3)
    //  - Wheel (5F)
    //  - Bestiary (D5/D6/D7/D8/D9/B9) + Bosstiary (62/BD/E6/BA)
    //  - Daily reward / store-related: open_store delega a modules Lua, mas
    //    helpers Rust diretos: relogin/death window (28), houses_info (C6),
    //    text_window (96), house_window (97), item_inspection (76),
    //    blessing_window (9B), resting_status (A9), monster_podium (C2)
    //  - Misc: pending/enter/session, premium_trigger, soul_seals (BA),
    //    bosstiary_data_packet, screenshot/banner helpers
    // ════════════════════════════════════════════════════════════════════════

    // ── Cyclopedia 0xDA ────────────────────────────────────────────────────

    #[test]
    fn cyclopedia_no_data_layout() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_no_data(&mut msg, 9, 1);
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0xDA, 9, 1]);
    }

    #[test]
    fn cyclopedia_recent_deaths_empty() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_recent_deaths(&mut msg, 1, 1, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 3); // type 3 = recent deaths
        assert_eq!(bytes[2], 0x00); // success
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 1); // page
        assert_eq!(read_u16(bytes, &mut cursor), 1); // pages
        assert_eq!(read_u16(bytes, &mut cursor), 0); // entries
        assert_eq!(bytes.len(), 9);
    }

    #[test]
    fn cyclopedia_recent_deaths_with_entries() {
        let mut msg = OutputMessage::new();
        let entries = [(1234567890u32, "killed by demon"), (9999u32, "drowned")];
        send_cyclopedia_character_recent_deaths(&mut msg, 2, 5, &entries);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 3);
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_u16(bytes, &mut cursor), 5);
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_u32(bytes, &mut cursor), 1234567890);
        assert_eq!(read_string(bytes, &mut cursor), "killed by demon");
        assert_eq!(read_u32(bytes, &mut cursor), 9999);
        assert_eq!(read_string(bytes, &mut cursor), "drowned");
    }

    #[test]
    fn cyclopedia_recent_pvp_kills_empty_zeros_pages() {
        // C++ behavior: empty entries forces page=0 + pages=0 mesmo se chamados com valores != 0
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_recent_pvp_kills(&mut msg, 5, 10, &[]);
        let bytes = msg.as_bytes();
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 0);
        assert_eq!(read_u16(bytes, &mut cursor), 0);
        assert_eq!(read_u16(bytes, &mut cursor), 0);
    }

    #[test]
    fn cyclopedia_recent_pvp_kills_with_entries_keeps_pages() {
        let mut msg = OutputMessage::new();
        let entries = [(1u32, "killed Foo", 0u8), (2u32, "Bar killed you", 1u8)];
        send_cyclopedia_character_recent_pvp_kills(&mut msg, 3, 7, &entries);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[1], 4); // type 4
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 3);
        assert_eq!(read_u16(bytes, &mut cursor), 7);
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        cursor += 4; // ts
        assert_eq!(read_string(bytes, &mut cursor), "killed Foo");
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        cursor += 4;
        assert_eq!(read_string(bytes, &mut cursor), "Bar killed you");
        assert_eq!(read_u8(bytes, &mut cursor), 1);
    }

    #[test]
    fn cyclopedia_achievements_secret_includes_extra_fields() {
        let mut msg = OutputMessage::new();
        let achievements = [(10u16, 1234u32, true, "Secret One", "Hidden", 3u8)];
        send_cyclopedia_character_achievements(&mut msg, 100, 5, &achievements);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 5);
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 100); // points
        assert_eq!(read_u16(bytes, &mut cursor), 5); // secrets
        assert_eq!(read_u16(bytes, &mut cursor), 1); // count
        assert_eq!(read_u16(bytes, &mut cursor), 10); // id
        assert_eq!(read_u32(bytes, &mut cursor), 1234);
        assert_eq!(read_u8(bytes, &mut cursor), 1); // secret flag
        assert_eq!(read_string(bytes, &mut cursor), "Secret One");
        assert_eq!(read_string(bytes, &mut cursor), "Hidden");
        assert_eq!(read_u8(bytes, &mut cursor), 3);
    }

    #[test]
    fn cyclopedia_achievements_non_secret_skips_strings() {
        let mut msg = OutputMessage::new();
        let achievements = [(11u16, 0u32, false, "Public", "Visible", 2u8)];
        send_cyclopedia_character_achievements(&mut msg, 0, 0, &achievements);
        let bytes = msg.as_bytes();
        // After header (3) + points(2) + secrets(2) + count(2) + id(2) + ts(4) + secret(1=0)
        // Não deve haver strings: total = 3 + 2 + 2 + 2 + 2 + 4 + 1 = 16
        assert_eq!(bytes.len(), 16);
        assert_eq!(bytes[15], 0); // secret flag = false
    }

    #[test]
    fn cyclopedia_item_summary_default_zeros() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_item_summary(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 6);
        assert_eq!(bytes[2], 0);
        // 5 sections * u16 zero = 10 bytes after header
        assert_eq!(bytes.len(), 3 + 10);
        for chunk in bytes[3..].chunks(2) {
            assert_eq!(chunk, &[0, 0]);
        }
    }

    #[test]
    fn cyclopedia_item_summary_full_writes_per_section() {
        let mut msg = OutputMessage::new();
        let inv = [ItemSummaryEntry { item_id: 100, has_tier: false, tier: 0, count: 5 }];
        let store = [];
        let stash = [ItemSummaryEntry { item_id: 200, has_tier: true, tier: 3, count: 9 }];
        let depot = [];
        let inbox = [];
        send_cyclopedia_character_item_summary_full(&mut msg, &inv, &store, &stash, &depot, &inbox);
        let bytes = msg.as_bytes();
        let mut cursor = 3;
        // inventory
        assert_eq!(read_u16(bytes, &mut cursor), 1);
        assert_eq!(read_u16(bytes, &mut cursor), 100);
        assert_eq!(read_u32(bytes, &mut cursor), 5);
        // store empty
        assert_eq!(read_u16(bytes, &mut cursor), 0);
        // stash with tier
        assert_eq!(read_u16(bytes, &mut cursor), 1);
        assert_eq!(read_u16(bytes, &mut cursor), 200);
        assert_eq!(read_u8(bytes, &mut cursor), 3); // tier
        assert_eq!(read_u32(bytes, &mut cursor), 9);
        // depot + inbox empty
        assert_eq!(read_u16(bytes, &mut cursor), 0);
        assert_eq!(read_u16(bytes, &mut cursor), 0);
    }

    #[test]
    fn cyclopedia_store_summary_default_zeros() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_store_summary(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 8);
        assert_eq!(bytes[2], 0);
        let mut cursor = 3;
        assert_eq!(read_u32(bytes, &mut cursor), 0); // xp boost time
        assert_eq!(read_u32(bytes, &mut cursor), 0); // daily reward xp boost
        // 8 blessings each: string("...") + u8(0)
        assert_eq!(read_u8(bytes, &mut cursor), 8);
        for _ in 0..8 {
            let _name = read_string(bytes, &mut cursor);
            assert_eq!(read_u8(bytes, &mut cursor), 0);
        }
        // 7 single bytes: prey_slots, prey_wildcards, weekly, instant, charm, hirelings, skills, outfits
        for _ in 0..8 {
            assert_eq!(read_u8(bytes, &mut cursor), 0);
        }
        // u16 house items count
        assert_eq!(read_u16(bytes, &mut cursor), 0);
    }

    #[test]
    fn cyclopedia_store_summary_real_marks_blessings_below_count() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_store_summary_real(&mut msg, 3, 5);
        let bytes = msg.as_bytes();
        // skip header(3) + xp boost(8)
        let mut cursor = 3 + 8;
        assert_eq!(read_u8(bytes, &mut cursor), 8); // blessings count (constant)
        for index in 0..8u8 {
            let _name = read_string(bytes, &mut cursor);
            let owned = read_u8(bytes, &mut cursor);
            assert_eq!(owned, if index < 3 { 1 } else { 0 });
        }
        assert_eq!(read_u8(bytes, &mut cursor), 5); // prey_slots
    }

    #[test]
    fn cyclopedia_store_summary_full_writes_hireling_skills() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_store_summary_full(
            &mut msg, 0, 1, 2, true, 3, false, 4, &[7u8, 8u8], &[(123u16, "Box", 2u8)],
        );
        let bytes = msg.as_bytes();
        // skip header(3) + xp boost(8) + blessings (1 + 8*(2 + name + 1))
        let mut cursor = 3 + 8;
        assert_eq!(read_u8(bytes, &mut cursor), 8);
        for _ in 0..8 {
            let _ = read_string(bytes, &mut cursor);
            let _ = read_u8(bytes, &mut cursor);
        }
        assert_eq!(read_u8(bytes, &mut cursor), 1); // prey_slots
        assert_eq!(read_u8(bytes, &mut cursor), 2); // prey_wildcards
        assert_eq!(read_u8(bytes, &mut cursor), 1); // weekly_task=true
        assert_eq!(read_u8(bytes, &mut cursor), 3); // instant_rewards
        assert_eq!(read_u8(bytes, &mut cursor), 0); // charm_expansion=false
        assert_eq!(read_u8(bytes, &mut cursor), 4); // hirelings
        assert_eq!(read_u8(bytes, &mut cursor), 2); // hireling_skills count
        assert_eq!(read_u8(bytes, &mut cursor), 7);
        assert_eq!(read_u8(bytes, &mut cursor), 8);
        assert_eq!(read_u8(bytes, &mut cursor), 0); // outfits count (sempre 0)
        assert_eq!(read_u16(bytes, &mut cursor), 1); // house items count
        assert_eq!(read_u16(bytes, &mut cursor), 123);
        assert_eq!(read_string(bytes, &mut cursor), "Box");
        assert_eq!(read_u8(bytes, &mut cursor), 2);
    }

    #[test]
    fn cyclopedia_badges_layout() {
        let mut msg = OutputMessage::new();
        let badges = [(7u32, "Veteran"), (42u32, "Forge Master")];
        send_cyclopedia_character_badges(&mut msg, true, false, "Legend", &badges);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 10);
        let mut cursor = 3;
        assert_eq!(read_u8(bytes, &mut cursor), 0x01); // ShowAccountInformation
        assert_eq!(read_u8(bytes, &mut cursor), 1); // online
        assert_eq!(read_u8(bytes, &mut cursor), 0); // premium
        assert_eq!(read_string(bytes, &mut cursor), "Legend");
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_u32(bytes, &mut cursor), 7);
        assert_eq!(read_string(bytes, &mut cursor), "Veteran");
        assert_eq!(read_u32(bytes, &mut cursor), 42);
        assert_eq!(read_string(bytes, &mut cursor), "Forge Master");
    }

    #[test]
    fn cyclopedia_titles_layout() {
        let mut msg = OutputMessage::new();
        let titles = [
            (1u8, "Hunter", "Kill 100 monsters", true, true),
            (2u8, "Rookie", "Reach level 10", false, false),
        ];
        send_cyclopedia_character_titles(&mut msg, 1, &titles);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xDA);
        assert_eq!(bytes[1], 11);
        let mut cursor = 3;
        assert_eq!(read_u8(bytes, &mut cursor), 1); // current_title
        assert_eq!(read_u8(bytes, &mut cursor), 2); // count
        assert_eq!(read_u8(bytes, &mut cursor), 1);
        assert_eq!(read_string(bytes, &mut cursor), "Hunter");
        assert_eq!(read_string(bytes, &mut cursor), "Kill 100 monsters");
        assert_eq!(read_u8(bytes, &mut cursor), 1); // permanent
        assert_eq!(read_u8(bytes, &mut cursor), 1); // unlocked
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_string(bytes, &mut cursor), "Rookie");
        assert_eq!(read_string(bytes, &mut cursor), "Reach level 10");
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
    }

    #[test]
    fn cyclopedia_offence_stats_no_data() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_offence_stats(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0xDA, 13, 1]);
    }

    #[test]
    fn cyclopedia_defence_stats_no_data() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_defence_stats(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0xDA, 14, 1]);
    }

    #[test]
    fn cyclopedia_misc_stats_no_data() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_character_misc_stats(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0xDA, 15, 1]);
    }

    // ── Cyclopedia 0xC7 house list + 0xC6 houses_info ──────────────────────

    #[test]
    fn cyclopedia_house_list_empty() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_house_list(&mut msg, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xC7);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 0);
        assert_eq!(bytes.len(), 3);
    }

    #[test]
    fn cyclopedia_house_list_state_zero_writes_extra_fields() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_house_list(&mut msg, &[(100u32, 0u8)]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xC7);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 1); // count
        assert_eq!(read_u32(bytes, &mut cursor), 100); // client_id
        assert_eq!(read_u8(bytes, &mut cursor), 0x01); // category
        assert_eq!(read_u8(bytes, &mut cursor), 0); // state
        // state == 0: bidder string + isBidder + disableIndex
        assert_eq!(read_string(bytes, &mut cursor), "");
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
    }

    #[test]
    fn cyclopedia_house_list_state_nonzero_skips_extra_fields() {
        let mut msg = OutputMessage::new();
        send_cyclopedia_house_list(&mut msg, &[(50u32, 1u8)]);
        let bytes = msg.as_bytes();
        // header (1) + count (2) + client_id (4) + category (1) + state (1) = 9
        assert_eq!(bytes.len(), 9);
        assert_eq!(bytes[8], 1);
    }

    #[test]
    fn houses_info_layout() {
        let mut msg = OutputMessage::new();
        send_houses_info(&mut msg, 999, 5, &[10u32, 20u32]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xC6);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 999);
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);
        assert_eq!(read_u8(bytes, &mut cursor), 5);
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);
        assert_eq!(read_u8(bytes, &mut cursor), 3);
        assert_eq!(read_u8(bytes, &mut cursor), 3);
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 999);
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_u32(bytes, &mut cursor), 10);
        assert_eq!(read_u32(bytes, &mut cursor), 20);
    }

    #[test]
    fn house_auction_message_writes_extra_byte_when_bid_success_type_one() {
        let mut msg_success = OutputMessage::new();
        send_house_auction_message(&mut msg_success, 1234, 1, 7, true);
        let bytes = msg_success.as_bytes();
        assert_eq!(bytes[0], 0xC3);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 1234);
        assert_eq!(read_u8(bytes, &mut cursor), 1); // auction_type
        assert_eq!(read_u8(bytes, &mut cursor), 0x00); // extra byte (bid success)
        assert_eq!(read_u8(bytes, &mut cursor), 7); // index

        let mut msg_no = OutputMessage::new();
        send_house_auction_message(&mut msg_no, 1234, 2, 7, true);
        let bytes2 = msg_no.as_bytes();
        // Sem extra byte: header(1) + house_id(4) + auction_type(1) + index(1) = 7
        assert_eq!(bytes2.len(), 7);
    }

    // ── Forge ──────────────────────────────────────────────────────────────

    #[test]
    fn forge_history_empty() {
        let mut msg = OutputMessage::new();
        send_forge_history(&mut msg, 1, 1, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x88);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 1); // current_page
        assert_eq!(read_u16(bytes, &mut cursor), 1); // last_page
        assert_eq!(read_u8(bytes, &mut cursor), 0); // count
        assert_eq!(bytes.len(), 6);
    }

    #[test]
    fn forge_history_bonus_in_range_writes_one() {
        let mut msg = OutputMessage::new();
        let entries = [(100u32, 1u8, "fusion ok", 5u8)];
        send_forge_history(&mut msg, 1, 1, &entries);
        let bytes = msg.as_bytes();
        // Header: opcode(1) + current_page(2) + last_page(2) + count(1) = 6
        let mut cursor = 6;
        assert_eq!(read_u32(bytes, &mut cursor), 100);
        assert_eq!(read_u8(bytes, &mut cursor), 1);
        assert_eq!(read_string(bytes, &mut cursor), "fusion ok");
        assert_eq!(read_u8(bytes, &mut cursor), 0x01); // bonus 5 in [1..8) -> 1
    }

    #[test]
    fn forge_history_bonus_out_of_range_writes_zero() {
        let mut msg = OutputMessage::new();
        let entries = [(0u32, 0u8, "x", 0u8), (0u32, 0u8, "y", 8u8)];
        send_forge_history(&mut msg, 0, 0, &entries);
        let bytes = msg.as_bytes();
        // bonus 0 -> 0; bonus 8 -> 0 (limite exclusivo)
        // Last byte de cada entry e o flag bonus.
        // Buscar from end: ultimo byte e flag do segundo entry.
        assert_eq!(*bytes.last().unwrap(), 0x00);
    }

    #[test]
    fn forge_settings_layout() {
        let mut msg = OutputMessage::new();
        send_forging_data(&mut msg, 100);
        // Four empty price lists and the dust limit level.
        assert_eq!(msg.as_bytes(), &[0x86, 0, 0, 0, 0, 0]);

        let mut msg = OutputMessage::new();
        send_forging_data(&mut msg, 240);
        assert_eq!(msg.as_bytes(), &[0x86, 0, 0, 0, 0, 7]);
        assert_eq!(forge_dust_level_byte(0), 0);
        assert_eq!(forge_dust_level_byte(119), 0);
        assert_eq!(forge_dust_level_byte(u64::MAX), 225);
    }

    #[test]
    fn forge_close_window_single_byte() {
        let mut msg = OutputMessage::new();
        send_close_forge_window(&mut msg);
        assert_eq!(msg.as_bytes(), &[0x89]);
    }

    #[test]
    fn forge_open_layout() {
        let mut msg = OutputMessage::new();
        let fusion = [(123u16, 2u8, 5u16)];
        send_open_forge(&mut msg, &fusion, &[], &[], &[], 260);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x87);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 1); // fusion count
        assert_eq!(read_u8(bytes, &mut cursor), 0x01); // group size
        assert_eq!(read_u16(bytes, &mut cursor), 123);
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_u16(bytes, &mut cursor), 5);
        assert_eq!(read_u16(bytes, &mut cursor), 0); // convergence fusion (u16)
        assert_eq!(read_u8(bytes, &mut cursor), 0); // transfer (u8)
        assert_eq!(read_u8(bytes, &mut cursor), 0); // convergence transfer (u8)
        assert_eq!(read_u8(bytes, &mut cursor), 8); // dust limit level
        assert_eq!(cursor, bytes.len());
    }

    #[test]
    fn forge_open_layout_with_convergence_and_transfer() {
        let mut msg = OutputMessage::new();
        let fusion = [(100u16, 1u8, 3u16)];
        let conv_fusion = vec![vec![(200u16, 0u8, 5u16), (201u16, 1u8, 4u16)]];
        let donors: Vec<(u16, Vec<(u8, u16)>, Vec<(u16, u16)>)> = vec![(
            300u16,
            vec![(2u8, 1u16), (3u8, 2u16)],
            vec![(301u16, 5u16)],
        )];
        let conv_transfer: Vec<(Vec<(u16, u8, u16)>, Vec<(u16, u16)>)> = vec![(
            vec![(400u16, 1u8, 1u16)],
            vec![(401u16, 3u16)],
        )];
        send_open_forge(&mut msg, &fusion, &conv_fusion, &donors, &conv_transfer, 100);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x87);
        let mut c = 1;
        assert_eq!(read_u16(bytes, &mut c), 1); // fusion count
        c += 1 + 2 + 1 + 2; // skip fusion entry
        assert_eq!(read_u16(bytes, &mut c), 1); // conv fusion groups
        assert_eq!(read_u8(bytes, &mut c), 2); // entries in group
        c += 2 * (2 + 1 + 2); // skip 2 entries
        assert_eq!(read_u8(bytes, &mut c), 1); // transfer donor count
        // donor entry: tier_count(u16) + 2 tiers (u16+u8+u16) + receiver_count(u16) + 1 receiver(u16+u16)
        assert_eq!(read_u16(bytes, &mut c), 2); // donor tiers count
        c += 2 * (2 + 1 + 2);
        assert_eq!(read_u16(bytes, &mut c), 1); // receivers
        c += 2 + 2;
        assert_eq!(read_u8(bytes, &mut c), 1); // conv transfer groups
        assert_eq!(read_u16(bytes, &mut c), 1); // donors
        c += 2 + 1 + 2;
        assert_eq!(read_u16(bytes, &mut c), 1); // receivers
        c += 2 + 2;
        assert_eq!(read_u8(bytes, &mut c), 0); // dust limit level
        assert_eq!(c, bytes.len());
    }

    #[test]
    fn forge_result_fusion_failure_no_extra_bytes() {
        let mut msg = OutputMessage::new();
        send_forge_result(&mut msg, 0, false, false, 100, 1, 100, 1, 0, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8A);
        assert_eq!(bytes[1], 0); // action = fusion
        assert_eq!(bytes[2], 0); // convergence = false
        assert_eq!(bytes[3], 0); // success = false
        // Sem bonus extra (bonus=0)
        // Header(1) + action(1) + conv(1) + success(1) + left(2+1) + right(2+1) + bonus(1) = 11
        assert_eq!(bytes.len(), 11);
    }

    #[test]
    fn forge_result_fusion_bonus_two_writes_core_count() {
        let mut msg = OutputMessage::new();
        send_forge_result(&mut msg, 0, false, true, 100, 2, 200, 3, 2, 7);
        let bytes = msg.as_bytes();
        // 11 bytes base + 1 byte core_count
        assert_eq!(bytes.len(), 12);
        assert_eq!(bytes[10], 2); // bonus value
        assert_eq!(bytes[11], 7); // core_count
    }

    #[test]
    fn forge_result_fusion_bonus_four_writes_extra_item_and_tier() {
        let mut msg = OutputMessage::new();
        send_forge_result(&mut msg, 0, false, true, 100, 5, 200, 1, 4, 0);
        let bytes = msg.as_bytes();
        // base(11) + extra item u16(2) + tier u8(1) = 14
        assert_eq!(bytes.len(), 14);
        assert_eq!(bytes[10], 4); // bonus
        let mut cursor = 11;
        assert_eq!(read_u16(bytes, &mut cursor), 100); // final_left
        assert_eq!(read_u8(bytes, &mut cursor), 5); // final_left_tier
    }

    #[test]
    fn forge_result_convergence_swaps_left_and_right() {
        let mut msg = OutputMessage::new();
        // convergence + fusion → C++ std::swap(leftItemId, rightItemId) only.
        // Tiers stay in place. Success forced true.
        send_forge_result(&mut msg, 0, true, false, 100, 1, 200, 3, 0, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x8A);
        assert_eq!(bytes[1], 0); // action=fusion
        assert_eq!(bytes[2], 0x01); // convergence
        assert_eq!(bytes[3], 0x01); // success forced true
        let mut cursor = 4;
        // C++ semantics: IDs swapped, tiers KEEP original positions.
        // Output is (origRight_id=200, origLeft_tier=1) / (origLeft_id=100, origRight_tier=3).
        assert_eq!(read_u16(bytes, &mut cursor), 200); // swapped: origRight id
        assert_eq!(read_u8(bytes, &mut cursor), 1);    // unchanged: origLeft tier
        assert_eq!(read_u16(bytes, &mut cursor), 100); // swapped: origLeft id
        assert_eq!(read_u8(bytes, &mut cursor), 3);    // unchanged: origRight tier
    }

    #[test]
    fn forge_result_transfer_writes_bonus_zero() {
        let mut msg = OutputMessage::new();
        send_forge_result(&mut msg, 1, false, true, 100, 1, 200, 2, 7, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[1], 1); // action = transfer
        // Mesmo passando bonus=7, transfer ignora e escreve 0
        assert_eq!(*bytes.last().unwrap(), 0);
    }

    // ── Wheel ──────────────────────────────────────────────────────────────

    #[test]
    fn wheel_open_window_writes_raw_data() {
        let mut msg = OutputMessage::new();
        let payload = [0x01u8, 0x02, 0x03, 0xFF];
        send_open_wheel_window(&mut msg, &payload);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x5F);
        assert_eq!(&bytes[1..], &payload);
    }

    #[test]
    fn wheel_open_window_empty() {
        let mut msg = OutputMessage::new();
        send_open_wheel_window(&mut msg, &[]);
        assert_eq!(msg.as_bytes(), &[0x5F]);
    }

    // ── Bestiary / Bosstiary ───────────────────────────────────────────────

    #[test]
    fn bestiary_races_layout() {
        let mut msg = OutputMessage::new();
        let races = [("dragons", 50u16, 25u16), ("undead", 30u16, 10u16)];
        send_bestiary_races(&mut msg, &races);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD5);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_string(bytes, &mut cursor), "dragons");
        assert_eq!(read_u16(bytes, &mut cursor), 50);
        assert_eq!(read_u16(bytes, &mut cursor), 25);
        assert_eq!(read_string(bytes, &mut cursor), "undead");
        assert_eq!(read_u16(bytes, &mut cursor), 30);
        assert_eq!(read_u16(bytes, &mut cursor), 10);
    }

    #[test]
    fn bestiary_overview_layout() {
        let mut msg = OutputMessage::new();
        let entries = [
            BestiaryOverviewEntry {
                race_id: 123,
                leader_killed: true,
                progress: 3,
                occurrence: 2,
                animus_bonus: 5,
            },
            BestiaryOverviewEntry { race_id: 456, ..Default::default() },
        ];
        send_bestiary_overview(&mut msg, "Bird", &entries, 9);
        let expected = bytes_from_hex(
            "D6 04 00 42 69 72 64 02 00
             7B 00 01 03 02 00 05 00
             C8 01 00 00 00 00
             09 00",
        );
        assert_eq!(msg.as_bytes(), expected.as_slice());
    }

    #[test]
    fn bestiary_entry_changed_layout() {
        let mut msg = OutputMessage::new();
        send_bestiary_entry_changed(&mut msg, 0xCAFE);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD9);
        assert_eq!(bytes[1], 0xFE);
        assert_eq!(bytes[2], 0xCA);
    }

    #[test]
    fn bestiary_monster_data_level_one_no_stats() {
        let mut msg = OutputMessage::new();
        send_bestiary_monster_data(
            &mut msg, 100, "rats", 1, 0, 0, 5, (10u16, 50u16, 100u16), 30, 0, 0, &[], None, None,
        );
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD7);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 100);
        assert_eq!(read_string(bytes, &mut cursor), "rats");
        assert_eq!(read_u8(bytes, &mut cursor), 1); // level
        assert_eq!(read_u16(bytes, &mut cursor), 0); // animus_bonus
        assert_eq!(read_u16(bytes, &mut cursor), 0); // animus_points
        assert_eq!(read_u32(bytes, &mut cursor), 5); // kill counter
        assert_eq!(read_u16(bytes, &mut cursor), 10);
        assert_eq!(read_u16(bytes, &mut cursor), 50);
        assert_eq!(read_u16(bytes, &mut cursor), 100);
        assert_eq!(read_u8(bytes, &mut cursor), 30); // Echo Warden charm points
        assert_eq!(read_u8(bytes, &mut cursor), 0); // stars
        assert_eq!(read_u8(bytes, &mut cursor), 0); // occurrence
        assert_eq!(read_u8(bytes, &mut cursor), 0); // loot count
        // Level==1 não escreve core_stats
        assert_eq!(cursor, bytes.len());
    }

    #[test]
    fn bestiary_monster_data_level_two_includes_core_stats() {
        let mut msg = OutputMessage::new();
        let core = BestiaryMonsterCoreStats {
            charm_points: 50,
            attack_mode: 1,
            health_max: 1234,
            experience: 5678,
            speed: 200,
            armor: 30,
            mitigation: 1.5,
        };
        send_bestiary_monster_data(
            &mut msg, 1, "x", 2, 0, 0, 0, (0u16, 0u16, 0u16), 0, 0, 0, &[], Some(&core), None,
        );
        let bytes = msg.as_bytes();
        // Após contagens base + loot count(0): inclui core stats
        // Core: charm(2) + attack(1) + 0x02(1) + health(4) + exp(4) + speed(2) + armor(2) + mitigation(5)
        // = 21 bytes adicionais
        // Não testamos cursor exato — apenas sanity de que ficou maior do que level 1
        let mut msg2 = OutputMessage::new();
        send_bestiary_monster_data(
            &mut msg2, 1, "x", 1, 0, 0, 0, (0u16, 0u16, 0u16), 0, 0, 0, &[], None, None,
        );
        assert!(bytes.len() > msg2.as_bytes().len());
    }

    #[test]
    fn bestiary_charms_with_finished_races() {
        let mut msg = OutputMessage::new();
        let charms = [(1u8, 2u8, true, 100u16, 5000u32), (2u8, 0u8, false, 0u16, 0u32)];
        let finished = [
            CharmRace { race_id: 10, only_minor: true, assigned: None },
            CharmRace { race_id: 20, only_minor: false, assigned: Some(AssignedCharm::Major) },
            CharmRace { race_id: 30, only_minor: false, assigned: Some(AssignedCharm::Minor) },
        ];
        send_bestiary_charms(&mut msg, 100_000, &charms, 5, &finished);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xD8);
        let mut cursor = 1;
        // u64 reset cost
        let reset = u64::from_le_bytes([
            bytes[cursor], bytes[cursor+1], bytes[cursor+2], bytes[cursor+3],
            bytes[cursor+4], bytes[cursor+5], bytes[cursor+6], bytes[cursor+7],
        ]);
        assert_eq!(reset, 100_000);
        cursor += 8;
        assert_eq!(read_u8(bytes, &mut cursor), 2); // charms count
        // charm 1: id=1, tier=2, hasRace=1, raceId=100, removeCost=5000
        assert_eq!(read_u8(bytes, &mut cursor), 1);
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u16(bytes, &mut cursor), 100);
        assert_eq!(read_u32(bytes, &mut cursor), 5000);
        // charm 2: id=2, tier=0, hasRace=0
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);
        // available_slots
        assert_eq!(read_u8(bytes, &mut cursor), 5);
        // finished
        assert_eq!(read_u16(bytes, &mut cursor), 3);
        assert_eq!(
            &bytes[cursor..],
            &[10, 0, 1, 0, 20, 0, 0, 1, 0, 30, 0, 0, 1, 2]
        );
    }

    #[test]
    fn protocol_1530_packets_layout() {
        fn packet(write: impl FnOnce(&mut OutputMessage)) -> Vec<u8> {
            let mut msg = OutputMessage::new();
            write(&mut msg);
            msg.as_bytes().to_vec()
        }

        assert_eq!(
            packet(|m| send_banner_leader_monster(m, 0x0102, 30)),
            [0x75, 14, 2, 1, 30, 0, 0, 0]
        );
        let data = DiscoveryData {
            main_areas: vec![DiscoveryMainArea { area_id: 1, status: 2, progress: 50 }],
            discovered: vec![7],
            discoverable: vec![8, 9],
        };
        assert_eq!(
            packet(|m| send_map_discovery_data(m, &data)),
            [0xDD, 1, 1, 0, 1, 0, 2, 50, 1, 0, 7, 0, 2, 0, 8, 0, 9, 0]
        );
        let points = [(Position::new(0x0102, 0x0304, 7), 1u8)];
        assert_eq!(
            packet(|m| send_map_discovery_area(m, 5, true, 7, &points)),
            [0xDD, 5, 5, 0, 1, 7, 1, 2, 1, 4, 3, 7, 1]
        );
        let donation = DiscoveryDonation { area_id: 3, improved_respawn: true, donated: 4 };
        assert_eq!(
            packet(|m| send_map_donations(m, 10, &[donation])),
            [0xDD, 9, 10, 0, 0, 0, 0, 0, 0, 0, 1, 3, 0, 1, 4, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(packet(|m| send_map_current_area(m, 6)), [0xDD, 10, 6, 0]);
        assert_eq!(packet(|m| send_map_exploring_area(m, 6)), [0xDD, 11, 6, 0]);
        assert_eq!(packet(send_boss_difficulty_close), [0x2F, 1]);
        assert_eq!(packet(|m| send_gem_revealed(m, 4)), [0xC5, 4, 0]);
        assert_eq!(packet(|m| send_edit_guild_message(m, "ab")), [0xAE, 2, 0, b'a', b'b']);
        assert_eq!(
            packet(|m| send_text_for_report(m, 1, "a", "b")),
            [0x81, 1, 0, 0, 0, 1, 0, b'a', 1, 0, b'b']
        );
        assert_eq!(
            packet(|m| send_hireling_name_change(m, 1, 2)),
            [0xDB, 1, 0, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            packet(|m| send_spell_data_modification(m, &[(261, 2)])),
            [0x60, 1, 0, 5, 1, 0, 2, 0, 0, 0]
        );
        let window = BossDifficultyWindow {
            selected: 3,
            race_id: 9,
            drawbacks: vec!["x".into()],
            ..Default::default()
        };
        let bytes = packet(|m| send_boss_difficulty_selection(m, &window));
        // selected + 17 bytes of numbers + 5 empty strings + u16 + lists
        assert_eq!(bytes.len(), 2 + 17 + 10 + 2 + 1 + 3 + 1);
        assert_eq!(&bytes[..9], &[0x2F, 3, 0, 0, 0, 0, 0, 9, 0]);

        let slot = ShapedSlot { level: 2, position: 3, perk: 251, rank: 4 };
        assert_eq!(
            packet(|m| send_weapon_proficiency_info(m, 1, 2, &[(1, 1)], &[slot])),
            [0xC4, 1, 0, 2, 0, 0, 0, 1, 0, 0, 1, 1, 2, 251, 0, 4]
        );
        assert_eq!(
            packet(|m| send_weapon_proficiency_reshape_offers(m, 1, &slot, &[281, 1])),
            [0xBB, 1, 0, 1, 2, 2, 25, 1, 4, 1, 0, 4]
        );
        assert_eq!(
            packet(|m| send_weapon_proficiency_experience(m, 1, 2)),
            [0x5C, 1, 0, 2, 0, 0, 0, 0]
        );
    }

    #[test]
    fn bless_status_sends_the_blessings_mask() {
        let mut player = Player::new(1, 1);
        player.level = 100;
        player.blessings = vec![1, 2, 8];
        let mut msg = OutputMessage::new();
        send_bless_status(&mut msg, &player);
        assert_eq!(msg.as_bytes(), &[0x9C, 0b0000_0110, 0b0000_0001, 1]);
    }

    #[test]
    fn bestiary_refresh_tracker_completed_writes_four() {
        let mut msg = OutputMessage::new();
        let monsters = [(100u16, 50u32, 5u16, 25u16, 100u16, true)];
        send_refresh_monster_tracker(&mut msg, false, &monsters);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xB9);
        assert_eq!(bytes[1], 0x00); // is_boss=false
        assert_eq!(bytes[2], 1); // count
        // Sequence: race(2) + kills(4) + s1(2) + s2(2) + s3(2) + completed(1)
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 100);
        assert_eq!(read_u32(bytes, &mut cursor), 50);
        assert_eq!(read_u16(bytes, &mut cursor), 5);
        assert_eq!(read_u16(bytes, &mut cursor), 25);
        assert_eq!(read_u16(bytes, &mut cursor), 100);
        assert_eq!(read_u8(bytes, &mut cursor), 4); // completed = 4 (não 1!)
    }

    #[test]
    fn bestiary_refresh_tracker_incomplete_writes_zero() {
        let mut msg = OutputMessage::new();
        let monsters = [(100u16, 50u32, 5u16, 25u16, 100u16, false)];
        send_refresh_monster_tracker(&mut msg, true, &monsters);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[1], 0x01); // is_boss=true
        assert_eq!(*bytes.last().unwrap(), 0); // completed=false → 0
    }

    #[test]
    fn bosstiary_entry_changed_writes_u32() {
        let mut msg = OutputMessage::new();
        send_bosstiary_entry_changed(&mut msg, 0xDEADBEEF);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xE6);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 0xDEADBEEF);
    }

    #[test]
    fn bosstiary_cooldown_timer_layout() {
        let mut msg = OutputMessage::new();
        let bosses = [(123u32, 1234u64), (456u32, 5678u64)];
        send_bosstiary_cooldown_timer(&mut msg, &bosses);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xBD);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_u32(bytes, &mut cursor), 123);
        // u64
        let cd1 = u64::from_le_bytes([
            bytes[cursor], bytes[cursor+1], bytes[cursor+2], bytes[cursor+3],
            bytes[cursor+4], bytes[cursor+5], bytes[cursor+6], bytes[cursor+7],
        ]);
        assert_eq!(cd1, 1234);
        cursor += 8;
        assert_eq!(read_u32(bytes, &mut cursor), 456);
    }

    #[test]
    fn bosstiary_slots_below_threshold_writes_unlock_cost() {
        let mut msg = OutputMessage::new();
        send_bosstiary_slots(&mut msg, 100, 1500, 0, 5, None, None, None, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x62);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 100); // points
        assert_eq!(read_u32(bytes, &mut cursor), 1500); // points_next_bonus
        assert_eq!(read_u16(bytes, &mut cursor), 0); // current_bonus
        assert_eq!(read_u16(bytes, &mut cursor), 5); // next_bonus
        // Slot 1: unlocked porque player_points > 0
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 0); // boss_id_slot_one
        // Slot 2: locked (points < 1500)
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);
        assert_eq!(read_u32(bytes, &mut cursor), 1500); // points needed
        // Boosted slot
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 0);
        // No available bosses
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);
    }

    #[test]
    fn bosstiary_slots_above_threshold_unlocks_slot_two() {
        let mut msg = OutputMessage::new();
        // boosted boss assigned: race=2, kills=10, bonus_loot=25, kill_bonus=3, inactive=0, price=5000
        let boosted = Some((42u32, (2u8, 10u32, 25u16, 3u8, 0u8, 5000u32)));
        send_bosstiary_slots(
            &mut msg, 2000, 3000, 5, 10, None, None, boosted, &[(99u32, 2u8)],
        );
        let bytes = msg.as_bytes();
        let mut cursor = 1 + 4 + 4 + 2 + 2; // skip header + points*2 + bonuses
        // Slot 1
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 0);
        // Slot 2 unlocked
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 0); // boss_id when unlocked = 0
        // Boosted
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 42);
        // Boosted boss detail bytes (sendBosstiarySlotsBytes)
        assert_eq!(read_u8(bytes, &mut cursor), 2);   // race
        assert_eq!(read_u32(bytes, &mut cursor), 10); // kill_count
        assert_eq!(read_u16(bytes, &mut cursor), 25); // bonus loot
        assert_eq!(read_u8(bytes, &mut cursor), 3);   // kill_bonus
        assert_eq!(read_u8(bytes, &mut cursor), 2);   // race (repeat)
        assert_eq!(read_u32(bytes, &mut cursor), 5000); // remove price (inactive=0)
        assert_eq!(read_u8(bytes, &mut cursor), 0);   // inactive
        // Available bosses present
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u16(bytes, &mut cursor), 1);
        assert_eq!(read_u32(bytes, &mut cursor), 99);
        assert_eq!(read_u8(bytes, &mut cursor), 2);
    }

    #[test]
    fn bosstiary_slots_slot1_assigned_writes_detail_bytes() {
        let mut msg = OutputMessage::new();
        // Slot 1 assigned: boss_id=77, race=1, kills=300, bonus=50, kill_bonus=0, inactive=1 → price=0
        let slot1 = Some((77u32, (1u8, 300u32, 50u16, 0u8, 1u8, 9999u32)));
        send_bosstiary_slots(&mut msg, 200, 1500, 1, 5, slot1, None, None, &[]);
        let bytes = msg.as_bytes();
        let mut cursor = 1 + 4 + 4 + 2 + 2;
        // Slot 1 unlocked + boss_id=77 + 13 detail bytes
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u32(bytes, &mut cursor), 77);
        assert_eq!(read_u8(bytes, &mut cursor), 1);    // race
        assert_eq!(read_u32(bytes, &mut cursor), 300); // kill_count
        assert_eq!(read_u16(bytes, &mut cursor), 50);  // bonus
        assert_eq!(read_u8(bytes, &mut cursor), 0);    // kill_bonus
        assert_eq!(read_u8(bytes, &mut cursor), 1);    // race repeat
        assert_eq!(read_u32(bytes, &mut cursor), 0);   // remove price (inactive=1 forces 0)
        assert_eq!(read_u8(bytes, &mut cursor), 1);    // inactive byte
    }

    #[test]
    fn soul_seals_window_layout() {
        let mut msg = OutputMessage::new();
        let races = [10u16, 20u16, 30u16];
        send_soul_seals_window(&mut msg, &races);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xBA);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 3);
        assert_eq!(read_u16(bytes, &mut cursor), 10);
        assert_eq!(read_u16(bytes, &mut cursor), 20);
        assert_eq!(read_u16(bytes, &mut cursor), 30);
    }

    // ── Imbuement / Message Dialog ─────────────────────────────────────────

    #[test]
    fn imbuement_window_choice_layout() {
        let mut msg = OutputMessage::new();
        send_imbuement_window(&mut msg, 0, 0, false, 0, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xEB);
        assert_eq!(bytes[1], 0); // window_type = choice
        assert_eq!(bytes[2], 0); // unknown
        // choice: u16(0) + u32(0) = 6 bytes
        assert_eq!(bytes.len(), 3 + 2 + 4);
    }

    #[test]
    fn imbuement_window_select_item_with_tier() {
        let mut msg = OutputMessage::new();
        send_imbuement_window(&mut msg, 1, 100, true, 3, 2);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xEB);
        assert_eq!(bytes[1], 1);
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 100); // item_id
        assert_eq!(read_u8(bytes, &mut cursor), 3); // tier
        assert_eq!(read_u8(bytes, &mut cursor), 2); // slots
        assert_eq!(read_u8(bytes, &mut cursor), 0); // slot empty
        assert_eq!(read_u8(bytes, &mut cursor), 0); // slot empty
        assert_eq!(read_u16(bytes, &mut cursor), 0); // available imbuements
        assert_eq!(read_u32(bytes, &mut cursor), 0); // needed items
    }

    #[test]
    fn imbuement_window_select_item_no_tier_skips_byte() {
        let mut msg = OutputMessage::new();
        send_imbuement_window(&mut msg, 1, 200, false, 0, 1);
        let bytes = msg.as_bytes();
        let mut cursor = 3;
        assert_eq!(read_u16(bytes, &mut cursor), 200);
        // Sem tier byte
        assert_eq!(read_u8(bytes, &mut cursor), 1); // slots
    }

    #[test]
    fn imbuement_window_scroll_layout() {
        let mut msg = OutputMessage::new();
        send_imbuement_window(&mut msg, 2, 0, false, 0, 0);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xEB);
        assert_eq!(bytes[1], 2);
        // 3 + 1 + 1 + 2 + 4 = 11
        assert_eq!(bytes.len(), 11);
    }

    #[test]
    fn imbuement_close_window_single_byte() {
        let mut msg = OutputMessage::new();
        send_close_imbuement_window(&mut msg);
        assert_eq!(msg.as_bytes(), &[0xEC]);
    }

    #[test]
    fn imbuement_result_layout() {
        let mut msg = OutputMessage::new();
        send_imbuement_result(&mut msg, "ok!");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xED);
        assert_eq!(bytes[1], 0x01);
        let mut cursor = 2;
        assert_eq!(read_string(bytes, &mut cursor), "ok!");
    }

    #[test]
    fn message_dialog_layout() {
        let mut msg = OutputMessage::new();
        send_message_dialog(&mut msg, "hello");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xED);
        assert_eq!(bytes[1], 0x14);
        let mut cursor = 2;
        assert_eq!(read_string(bytes, &mut cursor), "hello");
    }

    #[test]
    fn forge_error_combines_dialog_and_close() {
        let mut msg = OutputMessage::new();
        send_forge_error(&mut msg, "fail");
        let bytes = msg.as_bytes();
        // Mensagem (0xED, 0x14, str) + close forge (0x89)
        assert_eq!(bytes[0], 0xED);
        assert_eq!(bytes[1], 0x14);
        let mut cursor = 2;
        assert_eq!(read_string(bytes, &mut cursor), "fail");
        assert_eq!(bytes[cursor], 0x89);
    }

    // ── Hireling-related: blessings, resting, items_price, blessing_window ──

    #[test]
    fn blessing_window_layout_no_skull() {
        let mut msg = OutputMessage::new();
        let blessings = [(1u16, 2u8, 1u8), (2u16, 0u8, 0u8)];
        send_blessing_window(&mut msg, &blessings, true, false, true);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x9B);
        let mut cursor = 1;
        assert_eq!(read_u8(bytes, &mut cursor), 2); // blessings count
        // Bless 1: id=1, count=2, bought=1
        assert_eq!(read_u16(bytes, &mut cursor), 1);
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_u8(bytes, &mut cursor), 1);
        // Bless 2
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        // Trailing block
        assert_eq!(read_u8(bytes, &mut cursor), 0x01); // is_promoted
        assert_eq!(read_u8(bytes, &mut cursor), 30); // promotion reduction %
        // bless_count = 1 (only one with count > 0) -> min_reduction = 8
        assert_eq!(read_u8(bytes, &mut cursor), 8);
        assert_eq!(read_u8(bytes, &mut cursor), 0); // max PvP loss
        assert_eq!(read_u8(bytes, &mut cursor), 8); // min reduction 2
        // No skull and using aol -> equipment loss = 0
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0); // has_skull
        assert_eq!(read_u8(bytes, &mut cursor), 1); // using_aol
        assert_eq!(read_u8(bytes, &mut cursor), 0); // trailing zero
    }

    #[test]
    fn blessing_window_skull_no_aol_writes_equipment_loss_100() {
        let mut msg = OutputMessage::new();
        send_blessing_window(&mut msg, &[(1u16, 1u8, 1u8)], false, true, false);
        let bytes = msg.as_bytes();
        // Skip header(1) + count(1) + bless(4) + isPromoted(1) + promReduction(1) + minReduction(1) + maxPvp(1) + minRed2(1)
        let cursor = 1 + 1 + 4 + 1 + 1 + 1 + 1 + 1;
        assert_eq!(bytes[cursor], 100); // equipment loss 1
        assert_eq!(bytes[cursor + 1], 100); // equipment loss 2
        assert_eq!(bytes[cursor + 2], 0x01); // has_skull
        assert_eq!(bytes[cursor + 3], 0x00); // using_aol
    }

    #[test]
    fn blessing_window_full_blessings_caps_at_100() {
        let mut msg = OutputMessage::new();
        // 5+ blessings com count > 0 → min_reduction = 100
        let blessings: Vec<(u16, u8, u8)> = (1..=6).map(|i| (i as u16, 1u8, 1u8)).collect();
        send_blessing_window(&mut msg, &blessings, false, false, false);
        let bytes = msg.as_bytes();
        // count(1) + 6 blessings (24 bytes) + isPromoted(1) + promReduction(1)
        let idx = 1 + 1 + 6 * 4 + 1 + 1;
        assert_eq!(bytes[idx], 100); // min_reduction maxed at 100
    }

    #[test]
    fn resting_status_layout() {
        let mut msg = OutputMessage::new();
        send_resting_status(&mut msg, true, false, "You are resting");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xA9);
        assert_eq!(bytes[1], 0x01); // protection
        assert_eq!(bytes[2], 0x00); // daily streak
        let mut cursor = 3;
        assert_eq!(read_string(bytes, &mut cursor), "You are resting");
    }

    // ── Misc state helpers ─────────────────────────────────────────────────

    #[test]
    fn pending_state_entered_single_byte() {
        let mut msg = OutputMessage::new();
        send_pending_state_entered(&mut msg);
        assert_eq!(msg.as_bytes(), &[0x0A]);
    }

    #[test]
    fn enter_world_single_byte() {
        let mut msg = OutputMessage::new();
        send_enter_world(&mut msg);
        assert_eq!(msg.as_bytes(), &[0x0F]);
    }

    #[test]
    fn session_end_with_reason() {
        let mut msg = OutputMessage::new();
        send_session_end(&mut msg, 5);
        assert_eq!(msg.as_bytes(), &[0x18, 5]);
    }

    #[test]
    fn premium_trigger_writes_16_disabled() {
        let mut msg = OutputMessage::new();
        send_premium_trigger(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x9E);
        assert_eq!(bytes[1], 0x10);
        assert_eq!(bytes.len(), 2 + 16);
        for b in &bytes[2..] {
            assert_eq!(*b, 0x01);
        }
    }

    // ── House / Item windows ───────────────────────────────────────────────

    #[test]
    fn house_window_layout() {
        let mut msg = OutputMessage::new();
        send_house_window(&mut msg, 42, "guest list");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x97);
        assert_eq!(bytes[1], 0x00);
        let mut cursor = 2;
        assert_eq!(read_u32(bytes, &mut cursor), 42);
        assert_eq!(read_string(bytes, &mut cursor), "guest list");
    }

    // ── Bosstiary data + Task helpers ──────────────────────────────────────

    #[test]
    fn bounty_task_data_layout() {
        let mut msg = OutputMessage::new();
        send_bounty_task_data(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x5B);
        assert_eq!(bytes[1], 0x00); // TASK_BOARD_BOUNTY
        // header(2) + offers(1) + tokens(1) + reroll(1) + difficulty(1)
        // + 4 talisman tiers (4*5 bytes) + preferred(1)
        // = 2 + 4 + 20 + 1 = 27
        assert_eq!(bytes.len(), 27);
    }

    #[test]
    fn weekly_task_data_layout() {
        let mut msg = OutputMessage::new();
        send_weekly_task_data(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x5B);
        assert_eq!(bytes[1], 0x01); // TASK_BOARD_WEEKLY
    }

    #[test]
    fn hunting_task_shop_data_outfit_writes_addon() {
        let mut msg = OutputMessage::new();
        let offers = [(1u8, "outfit", "desc", 100u32, 2u8, 0u32, 500u32, 1u8)];
        send_hunting_task_shop_data(&mut msg, &offers);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x5B);
        assert_eq!(bytes[1], 0x02); // HUNT_SHOP
        assert_eq!(bytes[2], 1); // count
        let mut cursor = 3;
        assert_eq!(read_u8(bytes, &mut cursor), 1); // offer type=1
        assert_eq!(read_string(bytes, &mut cursor), "outfit");
        assert_eq!(read_string(bytes, &mut cursor), "desc");
        assert_eq!(read_u32(bytes, &mut cursor), 100); // looktype
        assert_eq!(read_u8(bytes, &mut cursor), 2); // addon
        assert_eq!(read_u32(bytes, &mut cursor), 500); // price
        assert_eq!(read_u8(bytes, &mut cursor), 1); // status
    }

    #[test]
    fn hunting_task_shop_data_bonus_promotion_special_format() {
        let mut msg = OutputMessage::new();
        // offer_type 4 = BONUS_PROMOTION
        let offers = [(4u8, "x", "y", 0u32, 0u8, 0u32, 999u32, 0u8)];
        send_hunting_task_shop_data(&mut msg, &offers);
        let bytes = msg.as_bytes();
        // header(2) + count(1) + offer_type(1) + already_purchased(2) + price(4) + status(1) = 11
        assert_eq!(bytes.len(), 11);
        let mut cursor = 3;
        assert_eq!(read_u8(bytes, &mut cursor), 4);
        assert_eq!(read_u16(bytes, &mut cursor), 0);
        assert_eq!(read_u32(bytes, &mut cursor), 999);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
    }

    // ── Features (OTCv8 / OTCR) ────────────────────────────────────────────

    #[test]
    fn features_writes_extended_opcode_enabled() {
        let mut msg = OutputMessage::new();
        send_features(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x43);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 1);
        assert_eq!(read_u8(bytes, &mut cursor), 1); // ExtendedOpcode
        assert_eq!(read_u8(bytes, &mut cursor), 1); // enabled
    }

    #[test]
    fn otcr_features_layout() {
        let mut msg = OutputMessage::new();
        send_otcr_features(&mut msg, &[(2u8, true), (3u8, false)]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x43);
        let mut cursor = 1;
        assert_eq!(read_u16(bytes, &mut cursor), 2);
        assert_eq!(read_u8(bytes, &mut cursor), 2);
        assert_eq!(read_u8(bytes, &mut cursor), 0x01);
        assert_eq!(read_u8(bytes, &mut cursor), 3);
        assert_eq!(read_u8(bytes, &mut cursor), 0x00);
    }

    // ── OTCR effects / shaders ─────────────────────────────────────────────

    #[test]
    fn attached_effect_layout() {
        let mut msg = OutputMessage::new();
        send_attached_effect(&mut msg, 12345, 100);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x34);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 12345);
        assert_eq!(read_u16(bytes, &mut cursor), 100);
    }

    #[test]
    fn detach_effect_layout() {
        let mut msg = OutputMessage::new();
        send_detach_effect(&mut msg, 678, 99);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x35);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 678);
        assert_eq!(read_u16(bytes, &mut cursor), 99);
    }

    #[test]
    fn shader_layout() {
        let mut msg = OutputMessage::new();
        send_shader(&mut msg, 555, "neon");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x36);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 555);
        assert_eq!(read_string(bytes, &mut cursor), "neon");
    }

    #[test]
    fn map_shader_layout() {
        let mut msg = OutputMessage::new();
        send_map_shader(&mut msg, "darkness");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x37);
        let mut cursor = 1;
        assert_eq!(read_string(bytes, &mut cursor), "darkness");
    }

    #[test]
    fn player_typing_layout() {
        let mut msg = OutputMessage::new();
        send_player_typing(&mut msg, 999, 1);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x38);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 999);
        assert_eq!(read_u8(bytes, &mut cursor), 1);
    }

    // ── Death / Take screenshot / Highscores no_data ───────────────────────

    #[test]
    fn highscores_no_data_layout() {
        let mut msg = OutputMessage::new();
        send_highscores_no_data(&mut msg);
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0xB1, 0x01]);
    }

    #[test]
    fn take_screenshot_layout() {
        let mut msg = OutputMessage::new();
        send_take_screenshot(&mut msg, 7);
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0xFC, 7]);
    }

    // ── Outfit window helper (OTCR custom) ─────────────────────────────────

    #[test]
    fn outfit_window_custom_otcr_writes_four_zeros() {
        let mut msg = OutputMessage::new();
        send_outfit_window_custom_otcr(&mut msg);
        assert_eq!(msg.as_bytes(), &[0u8, 0, 0, 0]);
    }

    // ── Prey helpers ───────────────────────────────────────────────────────

    #[test]
    fn prey_time_left_layout() {
        let mut msg = OutputMessage::new();
        send_prey_time_left(&mut msg, 2, 600);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xE7);
        assert_eq!(bytes[1], 2);
        let mut cursor = 2;
        assert_eq!(read_u16(bytes, &mut cursor), 600);
    }

    #[test]
    fn prey_prices_layout() {
        let mut msg = OutputMessage::new();
        send_prey_prices(&mut msg, 50_000, 1, 5);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xE9);
        let mut cursor = 1;
        assert_eq!(read_u32(bytes, &mut cursor), 50_000);
        assert_eq!(read_u8(bytes, &mut cursor), 1);
        assert_eq!(read_u8(bytes, &mut cursor), 5);
    }

    #[test]
    fn prey_data_locked_premium_writes_one() {
        let mut msg = OutputMessage::new();
        send_prey_data(&mut msg, 0, 0, None, &[], true, 0, 0, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0xE8);
        assert_eq!(bytes[1], 0); // slot
        assert_eq!(bytes[2], 0); // state = locked
        assert_eq!(bytes[3], 0x01); // premium = true
    }

    #[test]
    fn prey_data_locked_no_premium() {
        let mut msg = OutputMessage::new();
        send_prey_data(&mut msg, 1, 0, None, &[], false, 0, 0, &[]);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[3], 0x00);
    }

    #[test]
    fn prey_data_inactive_state_only_trailing_bytes() {
        // Inactive (state 1): no state-specific data,
        // mas trailing free_reroll_secs (u32) + option (u8) sao sempre escritos.
        let mut msg = OutputMessage::new();
        send_prey_data(&mut msg, 2, 1, None, &[], false, 1234, 7, &[]);
        let bytes = msg.as_bytes();
        // header(1) + slot(1) + state(1) + free_reroll(4) + option(1) = 8
        assert_eq!(bytes.len(), 8);
        assert_eq!(bytes[2], 1); // state
        let mut cursor = 3;
        assert_eq!(read_u32(bytes, &mut cursor), 1234);
        assert_eq!(read_u8(bytes, &mut cursor), 7);
    }

    #[test]
    fn prey_data_list_selection_writes_bestiary_races() {
        // ListSelection (state=5): u16 count + u16[] raceIds.
        let mut msg = OutputMessage::new();
        let races = [10u16, 20, 30];
        send_prey_data(&mut msg, 0, 5, None, &[], false, 0, 0, &races);
        let bytes = msg.as_bytes();
        let mut cursor = 3; // header + slot + state
        assert_eq!(read_u16(bytes, &mut cursor), 3); // count
        assert_eq!(read_u16(bytes, &mut cursor), 10);
        assert_eq!(read_u16(bytes, &mut cursor), 20);
        assert_eq!(read_u16(bytes, &mut cursor), 30);
        // trailing: free_reroll u32 + option u8
        assert_eq!(read_u32(bytes, &mut cursor), 0);
        assert_eq!(read_u8(bytes, &mut cursor), 0);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Team Finder
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn leader_team_finder_reset_writes_two_bytes_only() {
        let mut msg = OutputMessage::new();
        send_leader_team_finder(
            &mut msg,
            true,
            0, 0, 0, 0, 0, 0, 0, &[],
            (0, "", 0, 0, 0),
            &[],
        );
        let bytes = msg.as_bytes();
        assert_eq!(bytes, &[0x2C, 0x01]);
    }

    #[test]
    fn leader_team_finder_full_layout_with_boss_and_one_member() {
        let mut msg = OutputMessage::new();
        // boss_id payload = u16 LE for boss type 1 = 0x0042
        let payload = [0x42u8, 0x00];
        send_leader_team_finder(
            &mut msg,
            false,
            100, // min_level
            999, // max_level
            0xFF, // vocation_ids bitmask
            8, // team_slots
            5, // free_slots
            0xDEAD_BEEF, // timestamp
            1, // team_type = boss
            &payload,
            (0x1111_2222, "Bob", 250, 4 /* knight */, 3),
            &[(0x3333_4444, "Alice", 180, 1 /* sorcerer */, 2)],
        );
        let bytes = msg.as_bytes();
        let mut c = 0usize;
        assert_eq!(read_u8(bytes, &mut c), 0x2C);
        assert_eq!(read_u8(bytes, &mut c), 0x00); // not reset
        assert_eq!(read_u16(bytes, &mut c), 100);
        assert_eq!(read_u16(bytes, &mut c), 999);
        assert_eq!(read_u8(bytes, &mut c), 0xFF);
        assert_eq!(read_u16(bytes, &mut c), 8);
        assert_eq!(read_u16(bytes, &mut c), 5);
        assert_eq!(read_u32(bytes, &mut c), 0xDEAD_BEEF);
        assert_eq!(read_u8(bytes, &mut c), 1); // team_type
        assert_eq!(read_u16(bytes, &mut c), 0x0042); // boss_id from payload
        // total members (leader + 1) = 2
        assert_eq!(read_u16(bytes, &mut c), 2);
        // leader entry
        assert_eq!(read_u32(bytes, &mut c), 0x1111_2222);
        assert_eq!(read_string(bytes, &mut c), "Bob");
        assert_eq!(read_u16(bytes, &mut c), 250);
        assert_eq!(read_u8(bytes, &mut c), 4);
        assert_eq!(read_u8(bytes, &mut c), 3);
        // member count
        assert_eq!(read_u8(bytes, &mut c), 1);
        assert_eq!(read_u32(bytes, &mut c), 0x3333_4444);
        assert_eq!(read_string(bytes, &mut c), "Alice");
        assert_eq!(read_u16(bytes, &mut c), 180);
        assert_eq!(read_u8(bytes, &mut c), 1);
        assert_eq!(read_u8(bytes, &mut c), 2);
        assert_eq!(c, bytes.len());
    }

    #[test]
    fn team_finder_list_empty() {
        let mut msg = OutputMessage::new();
        send_team_finder_list(&mut msg, false, &[]);
        let bytes = msg.as_bytes();
        // header(1) + exceeded(1) + count u16(2) = 4
        assert_eq!(bytes, &[0x2D, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn team_finder_list_with_one_quest_listing() {
        let mut msg = OutputMessage::new();
        let payload = [0x07u8, 0x00]; // quest_id = 7
        send_team_finder_list(
            &mut msg,
            true, // exceeded
            &[TeamFinderListing {
                leader_guid: 0xAABB_CCDD,
                leader_name: "Lead",
                min_level: 50,
                max_level: 100,
                vocation_ids: 0x0F,
                team_slots: 4,
                filled_slots: 2,
                timestamp: 0x0001_0203,
                team_type: 3, // quest
                team_type_payload: &payload,
                my_status: 1,
            }],
        );
        let bytes = msg.as_bytes();
        let mut c = 0usize;
        assert_eq!(read_u8(bytes, &mut c), 0x2D);
        assert_eq!(read_u8(bytes, &mut c), 0x01); // exceeded = true
        assert_eq!(read_u16(bytes, &mut c), 1); // 1 listing
        assert_eq!(read_u32(bytes, &mut c), 0xAABB_CCDD);
        assert_eq!(read_string(bytes, &mut c), "Lead");
        assert_eq!(read_u16(bytes, &mut c), 50);
        assert_eq!(read_u16(bytes, &mut c), 100);
        assert_eq!(read_u8(bytes, &mut c), 0x0F);
        assert_eq!(read_u16(bytes, &mut c), 4);
        assert_eq!(read_u16(bytes, &mut c), 2);
        assert_eq!(read_u32(bytes, &mut c), 0x0001_0203);
        assert_eq!(read_u8(bytes, &mut c), 3); // team_type
        assert_eq!(read_u16(bytes, &mut c), 7); // quest_id from payload
        assert_eq!(read_u8(bytes, &mut c), 1); // my_status
        assert_eq!(c, bytes.len());
    }
}
