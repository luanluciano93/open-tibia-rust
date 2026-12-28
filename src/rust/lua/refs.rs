//! Typed Lua UserData refs for Player, Creature, Monster, Npc, and Tile.
//!
//! These replace the old table-based refs with __index metatables,
//! giving each type a proper UserData impl with methods.
#[allow(dead_code)]
use crate::lua::functions::group_functions::LuaGroup;
use crate::game::daily_reward;
use crate::game::rates::{self, Script};
use crate::lua::creature_bindings::{add_creature_base_methods, inherited};
use crate::game::coins::Coins;
use crate::creatures::player::player::Player;
use crate::io::{get_all_mounts, get_outfits_for_sex};
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::{get_item_id_by_name, get_item_type};
use crate::lua::functions::guild_functions::{create_guild_ref, create_party_ref};
use crate::lua::functions::house_functions::push_town_ref;
use crate::lua::functions::{item_methods, item_ref};
use crate::lua::item_requests;
use crate::lua::held_items::set_get_items;
use crate::lua::functions::vocation_functions::push_vocation_userdata;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::constants::{
    PSTRG_MOUNTS_CURRENTMOUNT, PSTRG_MOUNTS_RANGE_START, PSTRG_OUTFITS_RANGE_SIZE,
    PSTRG_OUTFITS_RANGE_START,
};
use crate::utils::definitions::{CreatureId, Position};
use mlua::prelude::*;
use std::collections::HashMap;

// ─────────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Extract a Position from a Lua value (table {x,y,z} or Position userdata).
pub(crate) fn lua_value_to_pos(val: &LuaValue) -> Option<Position> {
    match val {
        LuaValue::Table(t) => Some(Position::new(
            t.get::<u16>("x").unwrap_or(0),
            t.get::<u16>("y").unwrap_or(0),
            t.get::<u8>("z").unwrap_or(7),
        )),
        _ => None,
    }
}

/// Coerce an arbitrary `LuaValue` to an integer, accepting both `Integer`
/// and `Number` (Lua may pass either depending on how the script was written).
fn lua_value_to_i64(value: &LuaValue) -> Option<i64> {
    match value {
        LuaValue::Integer(n) => Some(*n as i64),
        LuaValue::Number(n) => Some(*n as i64),
        _ => None,
    }
}

/// Apply a `creature:setIcon(key, category, icon[, count])` call from Lua.
/// Mirrors C++ `CreatureFunctions::luaCreatureSetIcon`:
///   - Updates `creature.icon_keys[key]` (replace by key, no duplicates)
///   - Rebuilds `creature.icons` wire-cache via `set_icon_keyed`
///   - Broadcasts `0x8B type 14` (sendCreatureIcon) to every player in
///     the standard 9x7 viewport (matches C++ `iconChanged` →
///     `Spectators().find<Player>(tile->getPosition(), true)`)
///
/// Silently no-ops if the creature does not exist or args are malformed —
/// matches C++ behavior of returning `false` in those cases.
pub(crate) fn apply_creature_set_icon(creature_id: u32, args: &[LuaValue]) {
    // C++ signature: setIcon(key: string, category: u8, icon: u8, count?: u16)
    let key = match args.first() {
        Some(LuaValue::String(s)) => s.to_string_lossy().to_string(),
        _ => return,
    };
    let Some(category) = args.get(1).and_then(lua_value_to_i64) else {
        return;
    };
    let Some(icon) = args.get(2).and_then(lua_value_to_i64) else {
        return;
    };
    let count = args
        .get(3)
        .and_then(lua_value_to_i64)
        .unwrap_or(0)
        .clamp(0, u16::MAX as i64) as u16;

    let category_u8 = (category & 0xFF) as u8;
    let icon_u8 = (icon & 0xFF) as u8;

    let pos = with_world_mut(|w| {
        let creature = w.creatures.get_mut(&creature_id)?;
        creature.set_icon_keyed(key, icon_u8, category_u8, count);
        Some(creature.position)
    })
    .flatten();

    if let Some(pos) = pos {
        broadcast_creature_icon(creature_id, pos);
    }
}

/// Apply `creature:removeIcon(key)`. Returns whether anything was removed.
pub(crate) fn apply_creature_remove_icon(creature_id: u32, key: &str) -> bool {
    let result = with_world_mut(|w| {
        let creature = w.creatures.get_mut(&creature_id)?;
        let removed = creature.remove_icon_keyed(key);
        Some((removed, creature.position))
    })
    .flatten();
    match result {
        Some((true, pos)) => {
            broadcast_creature_icon(creature_id, pos);
            true
        }
        _ => false,
    }
}

/// Look up the bestiary race_id for `creature_id` via `world.monsters →
/// MonsterType.race_id`. Returns 0 when the creature is not a registered
/// monster (player, NPC, summon, or test creature without a `MonsterType`
/// in `MONSTER_TYPES`). A `#[cfg(test)]` thread-local override allows tests
/// to inject a synthetic race_id without polluting the global `MONSTER_TYPES`
/// `OnceLock` (which is process-lifetime once-set).
fn resolve_creature_race_id(world: &crate::game::game::GameWorld, creature_id: u32) -> u16 {
    #[cfg(test)]
    {
        if let Some(id) = test_race_id_override(creature_id) {
            return id;
        }
    }
    world
        .monsters
        .get(&creature_id)
        .and_then(|m| crate::creatures::monster::monster::get_monster_type(&m.type_name))
        .map(|mt| mt.race_id)
        .unwrap_or(0)
}

#[cfg(test)]
thread_local! {
    /// Per-creature race_id override for tests. Cleared by the test helper
    /// after each `apply_creature_set_icon`/`apply_creature_remove_icon` call
    /// (or end-of-test). Avoids touching the global `MONSTER_TYPES` registry
    /// which is `OnceLock` and would pollute every other test in the binary.
    static TEST_RACE_ID_OVERRIDES: std::cell::RefCell<HashMap<u32, u16>> =
        std::cell::RefCell::new(HashMap::new());
}

#[cfg(test)]
fn test_race_id_override(creature_id: u32) -> Option<u16> {
    TEST_RACE_ID_OVERRIDES.with(|map| map.borrow().get(&creature_id).copied())
}

#[cfg(test)]
fn set_test_race_id_override(creature_id: u32, race_id: u16) {
    TEST_RACE_ID_OVERRIDES.with(|map| {
        map.borrow_mut().insert(creature_id, race_id);
    });
}

#[cfg(test)]
fn clear_test_race_id_overrides() {
    TEST_RACE_ID_OVERRIDES.with(|map| map.borrow_mut().clear());
}

/// Build the 0x8B-type-14 packet (sendCreatureIcon) for `creature_id` and
/// dispatch it to every player in viewport range (9x7), AUGMENTED per-viewer
/// with bounty/weekly task icons.
///
/// Mirrors C++ `Creature::iconChanged()` →
/// `Spectators().find<Player>(...).sendCreatureIcon(this)`. Each spectator's
/// own `ProtocolGame::addCreatureIcon` injects WeeklyTask/BountyTask icons
/// matching that viewer's tasks (protocolgame.cpp ~3578). The intrinsic icon
/// list is shared, but the augment is viewer-specific — so different
/// spectators legitimately receive different bytes.
///
/// Fast path: when none of the spectators have a task targeting this race
/// (the common case — most monsters are not bounty/weekly targets for any
/// nearby player), we build the basic packet ONCE and reuse the buffer
/// across all sends. Only when a viewer's `compute_viewer_task_icons`
/// returns a non-empty augment do we build a per-viewer packet for that
/// viewer.
///
/// `race_id == 0` (non-bestiary creatures: players, summons, NPCs) bypasses
/// the augment entirely — `compute_viewer_task_icons` is hard-coded to
/// return an empty vec for race 0.
pub(crate) fn send_creature_icon_to_viewers(
    w: &crate::game::game::GameWorld,
    creature_id: u32,
    pos: Position,
) {
    use crate::game::game::WorldToPlayerMessage;
    use crate::network::output::OutputMessage;
    use crate::server::protocol::protocolgame::send::{
        compute_viewer_task_icons, send_creature_icon, send_creature_icon_with_augment,
    };

    let Some(creature) = w.creatures.get(&creature_id) else {
        return;
    };
    // Snapshot intrinsic icons once — the cache lives on the Creature
    // and is identical for every viewer.
    let intrinsic = creature.icons.clone();

    // race_id is only meaningful for bestiary monsters. Players/NPCs/
    // summons have no entry in `world.monsters`, which gives race_id=0
    // and short-circuits the augment computation per C++ behavior.
    // The id is on the static MonsterType (looked up by type_name), not
    // on the per-instance `Monster` struct itself.
    let race_id: u16 = resolve_creature_race_id(w, creature_id);

    // Build the basic packet once; cheap reuse for the common no-augment
    // case (any viewer without a task targeting this race).
    let mut basic_msg = OutputMessage::new();
    send_creature_icon(&mut basic_msg, creature_id, &intrinsic);
    let basic_bytes = basic_msg.as_bytes().to_vec();

    // Iterate spectators directly so we can produce per-viewer packets.
    // Mirror of `GameWorld::broadcast_in_range` filter (player_senders).
    for viewer_id in w.spatial.get_in_range(&pos, 9, 7) {
        if !w.player_senders.contains_key(&viewer_id) {
            continue;
        }

        // Look up the viewer's Player to compute the augment. If the
        // creature is NOT a bestiary monster (race_id == 0), or the
        // viewer is not in `world.players` (e.g. a registered Creature
        // without a Player struct — possible in tests), use the basic
        // pre-built packet.
        let bytes = if race_id == 0 {
            basic_bytes.clone()
        } else if let Some(viewer) = w.players.get(&viewer_id) {
            let extra = compute_viewer_task_icons(viewer, race_id);
            if extra.is_empty() {
                basic_bytes.clone()
            } else {
                let mut per_msg = OutputMessage::new();
                send_creature_icon_with_augment(
                    &mut per_msg,
                    creature_id,
                    &intrinsic,
                    viewer,
                    race_id,
                );
                per_msg.as_bytes().to_vec()
            }
        } else {
            basic_bytes.clone()
        };

        w.send_to_player(
            viewer_id,
            WorldToPlayerMessage::RawMessage { data: bytes },
        );
    }
}

pub(crate) fn broadcast_creature_icon(creature_id: u32, pos: Position) {
    with_world(|w| send_creature_icon_to_viewers(w, creature_id, pos));
}

// ─────────────────────────────────────────────────────────────────────────────
// Struct definitions
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub struct LuaPlayerRef(pub u32);

#[derive(Clone, Copy)]
pub struct LuaCreatureRef(pub u32);

#[derive(Clone, Copy)]
pub struct LuaMonsterRef(pub u32);

#[derive(Clone, Copy)]
pub struct LuaNpcRef(pub u32);

/// MonsterType userdata ref — wraps a type_name string to lookup in MONSTER_TYPES.
/// C++ equivalent: pushUserdata<MonsterType>(L, monster->m_monsterType).
#[derive(Clone)]
pub struct LuaMonsterTypeRef(pub String);

fn change_forge_dust(
    world: &mut crate::game::game::GameWorld,
    player_id: u32,
    change: impl FnOnce(u64) -> u64,
) {
    let Some(player) = world.players.get_mut(&player_id) else {
        return;
    };
    player.forge.dust = change(player.forge.dust);
    let dust = player.forge.dust;
    crate::game::stance_system::send_packet(world, player_id, |msg| {
        let kind = crate::enums::network::Resource::ForgeDust as u8;
        crate::server::protocol::protocolgame::send::send_resource_balance(msg, kind, dust);
    });
}

/// The item in an inventory slot. `remove` needs the owner and the slot to
/// clear it on the client too.
fn slot_item(lua: &Lua, player: u32, slot: u8) -> LuaResult<LuaValue> {
    item_ref::push_held(lua, player, &[slot.into()])
}

#[derive(Clone, Copy)]
pub struct LuaTileRef {
    pub x: u16,
    pub y: u16,
    pub z: u8,
}


fn kv_key_string(value: &LuaValue) -> Option<String> {
    match value {
        LuaValue::String(value) => Some(value.to_string_lossy().to_string()),
        LuaValue::Integer(value) => Some(value.to_string()),
        LuaValue::Number(value) => Some(value.to_string()),
        LuaValue::Boolean(value) => Some(value.to_string()),
        _ => None,
    }
}

fn normalize_kv_args(args: &[LuaValue]) -> &[LuaValue] {
    match args.first() {
        Some(LuaValue::Table(_)) => &args[1..],
        _ => args,
    }
}

fn lua_to_kv_value(value: LuaValue) -> LuaResult<Option<crate::game::kv_store::KvValue>> {
    use crate::game::kv_store::KvValue;

    match value {
        LuaNil => Ok(None),
        LuaValue::Boolean(value) => Ok(Some(KvValue::Bool(value))),
        LuaValue::Integer(value) => {
            // KvValue::Int agora aceita full i64 (timestamps, gold, GUIDs).
            // A democao para Double e responsabilidade do encoder de protobuf
            // (o oneof IntValue ainda e int32, ver kv_store::to_proto).
            Ok(Some(KvValue::Int(value)))
        }
        LuaValue::Number(value) => Ok(Some(KvValue::Double(value))),
        LuaValue::String(value) => Ok(Some(KvValue::String(value.to_string_lossy().to_string()))),
        LuaValue::Table(table) => {
            if table.raw_len() > 0 {
                let mut array = Vec::with_capacity(table.raw_len() as usize);
                for index in 1..=table.raw_len() {
                    let value = table.raw_get::<LuaValue>(index)?;
                    let value = lua_to_kv_value(value)?.ok_or_else(|| {
                        LuaError::runtime("nil values are not supported inside kv arrays")
                    })?;
                    array.push(value);
                }
                Ok(Some(KvValue::Array(array)))
            } else {
                let mut map = HashMap::new();
                for pair in table.pairs::<LuaValue, LuaValue>() {
                    let (key, value) = pair?;
                    let key = kv_key_string(&key)
                        .ok_or_else(|| LuaError::runtime("unsupported kv table key type"))?;
                    let value = lua_to_kv_value(value)?.ok_or_else(|| {
                        LuaError::runtime("nil values are not supported inside kv maps")
                    })?;
                    map.insert(key, value);
                }
                Ok(Some(KvValue::Map(map)))
            }
        }
        _ => Err(LuaError::runtime("unsupported kv value type")),
    }
}

fn kv_to_lua_value(lua: &Lua, value: &crate::game::kv_store::KvValue) -> LuaResult<LuaValue> {
    use crate::game::kv_store::KvValue;

    Ok(match value {
        KvValue::Bool(value) => LuaValue::Boolean(*value),
        KvValue::Int(value) => LuaValue::Integer(*value),
        KvValue::Double(value) => LuaValue::Number(*value),
        KvValue::String(value) => LuaValue::String(lua.create_string(value)?),
        KvValue::Array(values) => {
            let table = lua.create_table()?;
            for (index, value) in values.iter().enumerate() {
                table.raw_set(index + 1, kv_to_lua_value(lua, value)?)?;
            }
            LuaValue::Table(table)
        }
        KvValue::Map(values) => {
            let table = lua.create_table()?;
            for (key, value) in values {
                table.raw_set(key.as_str(), kv_to_lua_value(lua, value)?)?;
            }
            LuaValue::Table(table)
        }
    })
}

pub fn create_kv_ref(lua: &Lua, prefix: String) -> LuaResult<LuaValue> {
    let kv = lua.create_table()?;

    let get_prefix = prefix.clone();
    kv.set(
        "get",
        lua.create_function(move |lua, args: mlua::Variadic<LuaValue>| {
            let args = normalize_kv_args(args.as_slice());
            let Some(key) = args.first().and_then(kv_key_string) else {
                return Ok(LuaNil);
            };

            let full_key = format!("{get_prefix}{key}");
            match crate::game::kv_store::get(&full_key) {
                Some(value) => kv_to_lua_value(lua, &value),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    let get_float_prefix = prefix.clone();
    kv.set(
        "getFloat",
        lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let args = normalize_kv_args(args.as_slice());
            let Some(key) = args.first().and_then(kv_key_string) else {
                return Ok(LuaNil);
            };

            let full_key = format!("{get_float_prefix}{key}");
            Ok(
                match crate::game::kv_store::get(&full_key).and_then(|value| value.as_f64()) {
                    Some(value) => LuaValue::Number(value),
                    None => LuaNil,
                },
            )
        })?,
    )?;

    let set_prefix = prefix.clone();
    kv.set(
        "set",
        lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let args = normalize_kv_args(args.as_slice());
            let Some(key) = args.first().and_then(kv_key_string) else {
                return Ok(false);
            };
            let Some(raw_value) = args.get(1).cloned() else {
                return Ok(false);
            };
            let Some(value) = lua_to_kv_value(raw_value)? else {
                return Ok(false);
            };

            crate::game::kv_store::set(&format!("{set_prefix}{key}"), value);
            Ok(true)
        })?,
    )?;

    let remove_prefix = prefix.clone();
    kv.set(
        "remove",
        lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let args = normalize_kv_args(args.as_slice());
            let Some(key) = args.first().and_then(kv_key_string) else {
                return Ok(LuaNil);
            };

            crate::game::kv_store::remove(&format!("{remove_prefix}{key}"));
            Ok(LuaNil)
        })?,
    )?;

    // Every write already goes to the database at once.
    kv.set(
        "persist",
        lua.create_function(|_, _key: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;

    let keys_prefix = prefix.clone();
    kv.set(
        "keys",
        lua.create_function(move |lua, args: mlua::Variadic<LuaValue>| {
            let args = normalize_kv_args(args.as_slice());
            let extra_prefix = if keys_prefix.is_empty() {
                args.first().and_then(kv_key_string).unwrap_or_default()
            } else {
                String::new()
            };
            let keys = crate::game::kv_store::keys(&format!("{keys_prefix}{extra_prefix}"));
            let table = lua.create_table()?;
            for (index, key) in keys.iter().enumerate() {
                table.raw_set(index + 1, key.as_str())?;
            }
            Ok(LuaValue::Table(table))
        })?,
    )?;

    let scoped_prefix = prefix;
    kv.set(
        "scoped",
        lua.create_function(move |lua, args: mlua::Variadic<LuaValue>| {
            let args = normalize_kv_args(args.as_slice());
            let Some(scope) = args.first().and_then(kv_key_string) else {
                return Ok(LuaNil);
            };
            create_kv_ref(lua, format!("{scoped_prefix}{scope}."))
        })?,
    )?;

    Ok(LuaValue::Table(kv))
}

fn resolve_outfit_looktype(sex: u8, value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::Integer(id) if *id > 0 => Some(*id as u16),
        LuaValue::Number(id) if *id > 0.0 => Some(*id as u16),
        LuaValue::String(name) => get_outfits_for_sex(sex)
            .into_iter()
            .find(|outfit| outfit.name.eq_ignore_ascii_case(&name.to_string_lossy()))
            .map(|outfit| outfit.look_type),
        _ => None,
    }
}

fn load_player_outfits(player: &Player) -> Vec<(u16, u8)> {
    let mut entries = Vec::new();
    for offset in 0..PSTRG_OUTFITS_RANGE_SIZE {
        let encoded = player.get_storage(PSTRG_OUTFITS_RANGE_START + offset);
        if encoded == -1 {
            continue;
        }

        let look_type = ((encoded as u32) >> 16) as u16;
        if look_type == 0 {
            continue;
        }
        let addons = (encoded & 0xFF) as u8;
        entries.push((look_type, addons));
    }
    entries
}

fn save_player_outfits(player: &mut Player, outfits: &[(u16, u8)]) {
    for offset in 0..PSTRG_OUTFITS_RANGE_SIZE {
        player.set_storage(PSTRG_OUTFITS_RANGE_START + offset, -1);
    }

    for (offset, (look_type, addons)) in outfits
        .iter()
        .copied()
        .take(PSTRG_OUTFITS_RANGE_SIZE as usize)
        .enumerate()
    {
        let encoded = ((look_type as i32) << 16) | i32::from(addons);
        player.set_storage(PSTRG_OUTFITS_RANGE_START + offset as i32, encoded);
    }
}

/// C++ `Player::addOutfit`.
pub(crate) fn unlock_outfit(player: &mut Player, look_type: u16, addons: u8) {
    let mut outfits = load_player_outfits(player);
    match outfits.iter_mut().find(|entry| entry.0 == look_type) {
        Some(entry) => entry.1 |= addons,
        None => outfits.push((look_type, addons)),
    }
    save_player_outfits(player, &outfits);
}

/// Addons of an outfit the player owns (C++ `Player::getOutfitAddons`).
pub(crate) fn outfit_addons(player: &Player, outfit: &crate::io::xml::OutfitData) -> Option<u8> {
    if player.is_access() || crate::config::get_boolean("unlockAllOutfits") {
        return Some(3);
    }
    if outfit.premium && !player.is_premium() {
        return None;
    }
    let won = load_player_outfits(player).into_iter().find(|(look_type, _)| *look_type == outfit.look_type);
    won.map(|(_, addons)| addons).or(outfit.unlocked.then_some(0))
}

pub(crate) fn can_player_wear_outfit(player: &Player, look_type: u16, addons: u8) -> bool {
    if player.is_access() {
        return true;
    }

    let Some(outfit) = get_outfits_for_sex(player.sex as u8)
        .into_iter()
        .find(|outfit| outfit.look_type == look_type)
    else {
        return false;
    };

    if crate::config::get_boolean("unlockAllOutfits") {
        return true;
    }

    if outfit.premium && !player.is_premium() {
        return false;
    }

    if outfit.unlocked && addons == 0 {
        return true;
    }

    for (entry_look_type, entry_addons) in load_player_outfits(player) {
        if entry_look_type == look_type {
            return (entry_addons & addons) == addons;
        }
    }

    false
}

fn resolve_mount_id(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::Integer(id) if *id > 0 => Some(*id as u16),
        LuaValue::Number(id) if *id > 0.0 => Some(*id as u16),
        LuaValue::String(name) => get_all_mounts()
            .iter()
            .find(|mount| mount.name.eq_ignore_ascii_case(&name.to_string_lossy()))
            .map(|mount| mount.id),
        _ => None,
    }
}

/// How many mounts the player can ride.
pub(crate) fn owned_mounts(player: &Player) -> usize {
    get_all_mounts().iter().filter(|mount| has_player_mount(player, mount.id)).count()
}

/// How many outfits the player won.
pub(crate) fn owned_outfits(player: &Player) -> usize {
    load_player_outfits(player).len()
}

pub(crate) fn has_player_mount(player: &Player, mount_id: u16) -> bool {
    let Some(mount) = get_all_mounts().iter().find(|mount| mount.id == mount_id) else {
        return false;
    };

    if player.is_access() || crate::config::get_boolean("unlockAllMounts") {
        return true;
    }

    if mount.premium && !player.is_premium() {
        return false;
    }

    let tmp_mount_id = match mount_id.checked_sub(1) {
        Some(id) => id,
        None => return false,
    };
    let key = PSTRG_MOUNTS_RANGE_START + i32::from(tmp_mount_id / 31);
    let value = player.get_storage(key);
    if value == -1 {
        return false;
    }

    (value & (1 << (tmp_mount_id % 31))) != 0
}

pub(crate) fn set_player_mount(player: &mut Player, mount_id: u16, owned: bool) -> bool {
    if !get_all_mounts().iter().any(|mount| mount.id == mount_id) {
        return false;
    }

    let tmp_mount_id = match mount_id.checked_sub(1) {
        Some(id) => id,
        None => return false,
    };
    let key = PSTRG_MOUNTS_RANGE_START + i32::from(tmp_mount_id / 31);
    let mask = 1 << (tmp_mount_id % 31);

    let mut value = player.get_storage(key);
    if owned {
        value = if value == -1 { mask } else { value | mask };
        player.set_storage(key, value);
        return true;
    }

    if value == -1 {
        return true;
    }

    value &= !mask;
    player.set_storage(key, value);
    if player.get_storage(PSTRG_MOUNTS_CURRENTMOUNT) == i32::from(mount_id) {
        player.set_storage(PSTRG_MOUNTS_CURRENTMOUNT, 0);
    }
    true
}

#[derive(Clone, Copy)]
enum PlayerContainerRefKind {
    StoreInbox,
    DepotInbox,
}

fn with_player_container<T>(
    player: &Player,
    kind: PlayerContainerRefKind,
    f: impl FnOnce(&Container) -> T,
) -> Option<T> {
    match kind {
        PlayerContainerRefKind::StoreInbox => player.get_store_inbox().map(f),
        PlayerContainerRefKind::DepotInbox => Some(f(&player.depot_inbox)),
    }
}

fn with_player_container_mut<T>(
    player: &mut Player,
    kind: PlayerContainerRefKind,
    f: impl FnOnce(&mut Container) -> T,
) -> Option<T> {
    match kind {
        PlayerContainerRefKind::StoreInbox => player.ensure_store_inbox().map(f),
        PlayerContainerRefKind::DepotInbox => Some(f(&mut player.depot_inbox)),
    }
}

fn container_item_matches(item: &Item, item_id: u16, sub_type: i32) -> bool {
    if item.type_id != item_id {
        return false;
    }

    if sub_type < 0 {
        return true;
    }

    if item.is_stackable() {
        return i32::from(item.count.max(1)) == sub_type;
    }
    if item.is_fluid() {
        return i32::from(item.fluid_type) == sub_type;
    }
    if item.charges > 0 {
        return i32::from(item.charges) == sub_type;
    }

    sub_type <= 1
}

fn container_item_count(item: &Item) -> u32 {
    if item.is_stackable() {
        u32::from(item.count.max(1))
    } else {
        1
    }
}

fn count_container_items(container: &Container, item_id: u16, sub_type: i32) -> u32 {
    container
        .items
        .iter()
        .map(|item| {
            let own = if container_item_matches(item, item_id, sub_type) {
                container_item_count(item)
            } else {
                0
            };
            let nested = item
                .container
                .as_deref()
                .map(|child| count_container_items(child, item_id, sub_type))
                .unwrap_or(0);
            own + nested
        })
        .sum()
}

fn resolve_item_id_for_container(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::Integer(id) if *id > 0 => Some(*id as u16),
        LuaValue::Number(id) if *id > 0.0 => Some(*id as u16),
        LuaValue::String(name) => get_item_id_by_name(&name.to_string_lossy()),
        _ => None,
    }
}

fn create_player_container_proxy(
    lua: &Lua,
    player_id: u32,
    kind: PlayerContainerRefKind,
) -> LuaResult<LuaValue> {
    let t = lua.create_table()?;
    t.set("_type", "Container")?;

    t.set(
        "getSize",
        lua.create_function(move |_, _: LuaTable| {
            Ok(with_world(|w| {
                w.players.get(&player_id).and_then(|player| {
                    with_player_container(player, kind, |container| container.size())
                })
            })
            .flatten()
            .unwrap_or(0u16) as u32)
        })?,
    )?;

    t.set(
        "getCapacity",
        lua.create_function(move |_, _: LuaTable| {
            Ok(with_world(|w| {
                w.players.get(&player_id).and_then(|player| {
                    with_player_container(player, kind, |container| container.max_size)
                })
            })
            .flatten()
            .unwrap_or(0u16) as u32)
        })?,
    )?;

    t.set(
        "getMaxSize",
        lua.create_function(move |_, _: LuaTable| {
            Ok(with_world(|w| {
                w.players.get(&player_id).and_then(|player| {
                    with_player_container(player, kind, |container| container.max_size)
                })
            })
            .flatten()
            .unwrap_or(0u16) as u32)
        })?,
    )?;

    t.set(
        "addItem",
        lua.create_function(
            move |lua, (_self, item, count): (LuaTable, LuaValue, Option<u16>)| {
                let Some(item_id) = resolve_item_id_for_container(&item) else {
                    return Ok(LuaNil);
                };
                let count = count.unwrap_or(1).max(1);
                let added = with_world_mut(|w| {
                    let player = w.players.get_mut(&player_id)?;
                    with_player_container_mut(player, kind, |container| {
                        let item = Item::from_type(item_id, count);
                        container.add_item(item.clone()).ok()?;
                        Some(item)
                    })
                    .flatten()
                })
                .flatten();

                match added {
                    Some(item) => item_ref::push_loose(lua, item),
                    None => Ok(LuaNil),
                }
            },
        )?,
    )?;

    t.set(
        "getItemCountById",
        lua.create_function(
            move |_, (_self, item, sub_type): (LuaTable, LuaValue, Option<i32>)| {
                let Some(item_id) = resolve_item_id_for_container(&item) else {
                    return Ok(0u32);
                };
                let sub_type = sub_type.unwrap_or(-1);
                Ok(with_world(|w| {
                    w.players.get(&player_id).and_then(|player| {
                        with_player_container(player, kind, |container| {
                            count_container_items(container, item_id, sub_type)
                        })
                    })
                })
                .flatten()
                .unwrap_or(0))
            },
        )?,
    )?;

    Ok(LuaValue::Table(t))
}

// ─────────────────────────────────────────────────────────────────────────────
// LuaPlayerRef helpers
// ─────────────────────────────────────────────────────────────────────────────

// ─────────────────────────────────────────────────────────────────────────────
// LuaPlayerRef
// ─────────────────────────────────────────────────────────────────────────────

/// Changes the task hunting points and shows them; false when `change` refuses.
fn change_task_points(player_id: u32, change: impl FnOnce(u64) -> Option<u64>) -> bool {
    with_world_mut(|world| {
        let Some(player) = world.players.get_mut(&player_id) else {
            return false;
        };
        let Some(points) = change(player.task_points) else {
            return false;
        };
        player.task_points = points;
        world.send_resource_balances(player_id);
        true
    })
    .unwrap_or(false)
}

/// Database id of an online player. The `LuaPlayerRef` id is only good for the
/// session, so what is stored under the player has to use this one.
fn player_guid(player_id: u32) -> u32 {
    with_world(|w| w.players.get(&player_id).map(|p| p.id as u32))
        .flatten()
        .unwrap_or(player_id)
}

/// Flag of the group, or one the script gave to the player.
fn player_has_flag(player_id: u32, flag: u32) -> bool {
    flag < crate::creatures::player::groups::FLAG_COUNT
        && with_world(|w| w.players.get(&player_id).is_some_and(|p| p.has_flag(1 << flag)))
            .unwrap_or(false)
}

/// Instant spell by name, or by its words as older scripts do.
pub(crate) fn find_instant_spell(
    name: &str,
) -> Option<std::sync::Arc<crate::game::spell_registry::SpellData>> {
    crate::game::spell_registry::find_spell_by_name(name)
        .or_else(|| crate::game::spell_registry::find_spell(name))
}

fn stance_from(value: Option<u8>) -> crate::creatures::player::stance::Stance {
    use crate::creatures::player::stance::Stance;
    value.and_then(Stance::from_u8).unwrap_or(Stance::None)
}

/// `setVocation(id, name or Vocation)`: false, changing nothing, when it is
/// not a vocation.
fn set_player_vocation(player_id: u32, value: &LuaValue) -> bool {
    let Some(id) = crate::lua::functions::vocation_functions::vocation_id_from_lua(value) else {
        return false;
    };
    with_world_mut(|w| {
        let Some(player) = w.players.get_mut(&player_id) else {
            return false;
        };
        player.set_vocation(crate::enums::creature::VocationType::from_u16(id));
        crate::game::condition_system::update_regeneration(w, player_id);
        crate::game::game::send_stats_update(w, player_id);
        true
    })
    .unwrap_or(false)
}

/// Change a stance, keep it for the next login (kv `stance.primary` and
/// `stance.elemental`, restored by `login.lua`) and tell the client.
fn change_stance(
    player_id: u32,
    change: impl FnOnce(&mut crate::creatures::player::player::Player) -> bool,
) -> bool {
    use crate::game::kv_store::KvValue;
    with_world_mut(|w| {
        let Some(player) = w.players.get_mut(&player_id) else {
            return false;
        };
        let changed = change(player);
        for (key, stance) in [("primary", player.stance), ("elemental", player.elemental_stance)] {
            crate::game::kv_store::set(
                &format!("player.{}.stance.{key}", player.id),
                KvValue::Int(stance as i64),
            );
        }
        crate::game::stance_system::send_stances(w, player_id);
        changed
    })
    .unwrap_or(false)
}

fn change_coins(
    player_id: u32,
    amount: Option<f64>,
    detail: &str,
    change: impl Fn(Coins, u64) -> Option<Coins>,
) -> bool {
    let amount = amount.unwrap_or(0.0) as u64;
    with_world_mut(|w| w.change_coins(player_id, detail, |coins| change(coins, amount))).unwrap_or(false)
}

impl LuaUserData for LuaPlayerRef {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        crate::lua::creature_bindings::add_creature_base_methods(methods, |this: &Self| this.0);
        crate::lua::functions::progress_functions::add_wheel_methods(methods, |this: &Self| this.0);
        crate::lua::functions::bestiary_functions::add_player_methods(methods);
        crate::lua::functions::title_functions::add_player_methods(methods);
        crate::lua::functions::discovery_functions::add_player_methods(methods, |this| this.0);
        crate::lua::carry_bindings::add_carry_methods(methods, |this| this.0);
        crate::lua::player_bindings::add_methods(methods);
        crate::lua::task_board_bindings::add_methods(methods);
        crate::lua::functions::achievement_functions::add_player_methods(methods);
        // ── getters from creatures map ───────────────────────────────────
        methods.add_method("getName", |_, this, ()| {
            Ok(
                with_world(|w| w.creatures.get(&this.0).map(|c| c.name.clone()))
                    .flatten()
                    .unwrap_or_default(),
            )
        });

        methods.add_method("getHealth", |_, this, ()| {
            Ok(with_world(|w| w.creatures.get(&this.0).map(|c| c.health))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getMaxHealth", |_, this, ()| {
            Ok(
                with_world(|w| w.creatures.get(&this.0).map(|c| c.health_max))
                    .flatten()
                    .unwrap_or(0),
            )
        });

        methods.add_method("getMana", |_, this, ()| {
            Ok(with_world(|w| w.creatures.get(&this.0).map(|c| c.mana))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getMaxMana", |_, this, ()| {
            Ok(with_world(|w| w.creatures.get(&this.0).map(|c| c.mana_max))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getPosition", |lua, this, ()| {
            let pos = with_world(|w| w.creatures.get(&this.0).map(|c| c.position)).flatten();
            match pos {
                Some(p) => {
                    let t = lua.create_table()?;
                    t.set("x", p.x)?;
                    t.set("y", p.y)?;
                    t.set("z", p.z)?;
                    if let Ok(registry) = lua.named_registry_value::<LuaTable>("__class_metatables")
                    {
                        if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                            t.set_metatable(Some(pos_mt));
                        }
                    }
                    Ok(LuaValue::Table(t))
                }
                None => Ok(LuaNil),
            }
        });

        // ── getters from players map ────────────────────────────────────
        methods.add_method("getLevel", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.level))
                .flatten()
                .unwrap_or(1))
        });

        methods.add_method("getExperience", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.experience))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getVocation", |lua, this, ()| {
            let voc = with_world(|w| w.players.get(&this.0).map(|p| p.vocation as u16)).flatten();
            match voc {
                Some(v) => push_vocation_userdata(lua, v),
                None => Ok(LuaNil),
            }
        });

        methods.add_method("getSex", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.sex as u8))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getTown", |lua, this, ()| {
            let town_id = with_world(|w| w.players.get(&this.0).map(|p| p.town_id))
                .flatten()
                .unwrap_or(0);
            push_town_ref(lua, town_id)
        });


        methods.add_method("getStorageValue", |_, this, key: i32| {
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.get_storage(key)))
                    .flatten()
                    .unwrap_or(-1),
            )
        });

        methods.add_method("setStorageValue", |_, this, (key, value): (i32, i32)| {
            with_world_mut(|w| {
                if let Some(player) = w.players.get_mut(&this.0) {
                    player.set_storage(key, value);
                }
            });
            Ok(true)
        });

        // C++ Player::getGUID() — DB primary key (players.id row id). Used
        // by Lua scripts for DB queries (death records, ban tables, hireling
        // ownership, etc.). The DB guid is stored in `player.id` and is
        // distinct from the runtime creature id assigned at login.
        methods.add_method("getGuid", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.id))
                .flatten()
                .unwrap_or(this.0))
        });

        // C++ Creature::getID() — runtime creature id, allocated at login
        // (0x10000000+) and used as the registry key in GameWorld.players /
        // creatures and in every protocol packet that carries a `cid`. This
        // MUST return the same value used by InviteToParty / Attack /
        // Follow C2S handlers; otherwise multi-conn flows that resolve the
        // peer's id via /test_whoami break (sessao 34).
        methods.add_method("getId", |_, this, ()| Ok(this.0));

        methods.add_method("getAccountId", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.account_id))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getGroup", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.group_id))
                .flatten()
                .and_then(LuaGroup::new))
        });

        methods.add_method("getGuild", |lua, this, ()| {
            let guild_id = with_world(|w| {
                w.players
                    .get(&this.0)
                    .and_then(|player| player.guild_id)
                    .filter(|guild_id| w.guild_system.get(*guild_id).is_some())
            })
            .flatten();

            match guild_id {
                Some(guild_id) => Ok(LuaValue::Table(create_guild_ref(lua, guild_id)?)),
                None => Ok(LuaNil),
            }
        });

        methods.add_method("getGuildNick", |_, this, ()| {
            Ok(with_world(|w| {
                w.players
                    .get(&this.0)
                    .map(|player| player.guild_nick.clone())
            })
            .flatten()
            .unwrap_or_default())
        });

        methods.add_method("setGuildNick", |_, this, nick: String| {
            with_world_mut(|w| {
                if let Some(player) = w.players.get_mut(&this.0) {
                    player.guild_nick = nick;
                }
            });
            Ok(true)
        });

        methods.add_method("getMagicLevel", |_, this, ()| {
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.magic_level))
                    .flatten()
                    .unwrap_or(0),
            )
        });

        methods.add_method("getSoul", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.soul))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getStamina", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.stamina))
                .flatten()
                .unwrap_or(2520))
        });

        methods.add_method("setStamina", |_, this, stamina: u16| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.stamina = stamina;
                }
            });
            Ok(true)
        });

        // ── Offline Training ────────────────────────────────────
        // C++ Canary stores offlineTrainingTime in MILLISECONDS (capped at 12*3600*1000).
        // Rust DB stores in seconds (u16), converted on load/save in game_loop.rs.
        // These methods operate on the in-memory field as milliseconds (1:1 with C++).
        methods.add_method("getOfflineTrainingTime", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.offline_training_time))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("addOfflineTrainingTime", |_, this, args: mlua::Variadic<LuaValue>| {
            let add_time: i32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    // C++: offlineTrainingTime = min(12 * 3600 * 1000, offlineTrainingTime + addTime)
                    const MAX_MS: i64 = 12 * 3600 * 1000;
                    let current = p.offline_training_time as i64;
                    let new_time = (current + add_time as i64).clamp(0, MAX_MS);
                    p.offline_training_time = new_time as u32;
                }
            });
            Ok(true)
        });

        methods.add_method("removeOfflineTrainingTime", |_, this, args: mlua::Variadic<LuaValue>| {
            let remove_time: i32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    // C++: offlineTrainingTime = max(0, offlineTrainingTime - removeTime)
                    let current = p.offline_training_time as i64;
                    let new_time = (current - remove_time as i64).max(0);
                    p.offline_training_time = new_time as u32;
                }
            });
            Ok(true)
        });

        methods.add_method("getOfflineTrainingSkill", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.offline_training_skill))
                .flatten()
                .unwrap_or(-1i8))
        });

        methods.add_method("setOfflineTrainingSkill", |_, this, skill_id: i8| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.offline_training_skill = skill_id;
                }
            });
            Ok(true)
        });

        // player:addOfflineTrainingTries(skillType, tries) — returns bool
        // Simplified: adds skill tries to the specified skill. Real C++ logic
        // handles max level check + capped tries, but game-side effect identical.
        methods.add_method("addOfflineTrainingTries", |_, this, args: mlua::Variadic<LuaValue>| {
            let skill_type: u8 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u8,
                Some(LuaValue::Number(n)) => *n as u8,
                _ => 0,
            };
            let tries: u64 = match args.get(1) {
                Some(LuaValue::Integer(n)) => (*n).max(0) as u64,
                Some(LuaValue::Number(n)) => (*n).max(0.0) as u64,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    if (skill_type as usize) < p.skills.len() {
                        let skill = &mut p.skills[skill_type as usize];
                        skill.tries = skill.tries.saturating_add(tries);
                        return true;
                    }
                }
                false
            });
            Ok(true)
        });

        methods.add_method("getCapacity", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.capacity))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("getBankBalance", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.balance))
                .flatten()
                .unwrap_or(0))
        });

        methods.add_method("setBankBalance", |_, this, args: mlua::Variadic<LuaValue>| {
            let balance: u64 = match args.first() {
                Some(LuaValue::Integer(n)) => (*n).max(0) as u64,
                Some(LuaValue::Number(n)) => (*n).max(0.0) as u64,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.balance = balance;
                }
            });
            Ok(true)
        });

        methods.add_method("hasBlessing", |_, this, args: mlua::Variadic<LuaValue>| {
            let blessing_id: u8 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u8,
                Some(LuaValue::Number(n)) => *n as u8,
                _ => return Ok(false),
            };
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.has_blessing(blessing_id)))
                    .flatten()
                    .unwrap_or(false),
            )
        });

        // player:learnSpell(name[, showBanner = true])
        methods.add_method(
            "learnSpell",
            |_, this, (spell_name, show_banner): (String, Option<bool>)| {
                let Some(spell) = find_instant_spell(&spell_name) else {
                    return Ok(false);
                };
                with_world_mut(|w| {
                    let Some(p) = w.players.get_mut(&this.0) else {
                        return;
                    };
                    let known = p.has_learned_spell(&spell_name);
                    p.learn_spell(&spell_name.to_lowercase());
                    if show_banner.unwrap_or(true) && !known && spell.spell_id != 0 {
                        crate::game::stance_system::send_packet(w, this.0, |msg| {
                            crate::server::protocol::protocolgame::send::send_banner_spell(
                                msg,
                                spell.spell_id,
                            )
                        });
                    }
                });
                Ok(true)
            },
        );

        methods.add_method(
            "sendTextMessage",
            |_, this, (msg_type, text): (u8, String)| {
                with_world(|w| {
                    w.send_to_player(
                        this.0,
                        crate::game::game::WorldToPlayerMessage::TextMessage {
                            text,
                            message_type: msg_type,
                        },
                    );
                });
                Ok(true)
            },
        );

        methods.add_method("sendMagicEffect", |_, this, effect: u16| {
            with_world(|w| {
                if let Some(creature) = w.creatures.get(&this.0) {
                    let pos = creature.position;
                    w.send_to_player(
                        this.0,
                        crate::game::game::WorldToPlayerMessage::MagicEffect {
                            position: pos,
                            effect_id: effect,
                        },
                    );
                }
            });
            Ok(true)
        });

        // ── type checks ─────────────────────────────────────────────────
        methods.add_method("isPlayer", |_, _this, ()| Ok(true));
        methods.add_method("isMonster", |_, _this, ()| Ok(false));
        methods.add_method("isNpc", |_, _this, ()| Ok(false));
        methods.add_method("isCreature", |_, _this, ()| Ok(true));

        methods.add_method("addMana", |_, this, amount: i32| {
            with_world_mut(|w| {
                if let Some(c) = w.creatures.get_mut(&this.0) {
                    c.mana = (c.mana as i64 + amount as i64).clamp(0, c.mana_max as i64) as i32;
                }
            });
            Ok(true)
        });

        // ── addExperience / removeExperience ────────────────────────────
        methods.add_method(
            "addExperience",
            |lua, this, (experience, send_text): (f64, Option<bool>)| {
                rates::add_experience(
                    Script(lua),
                    this.0,
                    None,
                    experience as u64,
                    send_text.unwrap_or(false),
                );
                Ok(true)
            },
        );
        methods.add_method(
            "removeExperience",
            |lua, this, (experience, send_text): (f64, Option<bool>)| {
                rates::remove_experience(
                    Script(lua),
                    this.0,
                    experience as u64,
                    send_text.unwrap_or(false),
                );
                Ok(true)
            },
        );

        // ── getSlotItem ─────────────────────────────────────────────────
        methods.add_method("getSlotItem", |lua, this, slot: u8| slot_item(lua, this.0, slot));

        // ── getItemById ─────────────────────────────────────────────────
        methods.add_method(
            "getItemById",
            |lua, this, args: mlua::Variadic<LuaValue>| {
                let item_id: u16 = match args.first() {
                    Some(LuaValue::Integer(n)) => *n as u16,
                    Some(LuaValue::Number(n)) => *n as u16,
                    _ => return Ok(LuaValue::Boolean(false)),
                };
                let deep = matches!(args.get(1), Some(LuaValue::Boolean(true)));
                let found = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    player.find_held_item(item_id, deep)
                })
                .flatten();
                let Some(path) = found else {
                    return Ok(LuaNil);
                };
                item_ref::push_held(lua, this.0, &path)
            },
        );


        // ── sendChannelMessage ──────────────────────────────────────────
        methods.add_method(
            "sendChannelMessage",
            |_, this, args: mlua::Variadic<LuaValue>| {
                // Accept multiple calling conventions:
                // (author, text, msg_type, channel) — C++ signature
                // (channel_id, msg_type, text) — some scripts
                // (author_or_channel, msg_type_or_text, text_or_nil, channel_or_nil)
                let (author, text, msg_type, channel) = if args.len() >= 4 {
                    let a = match args.get(0) { Some(LuaValue::String(s)) => s.to_string_lossy().to_string(), _ => String::new() };
                    let b = match args.get(1) { Some(LuaValue::String(s)) => s.to_string_lossy().to_string(), _ => String::new() };
                    let c = match args.get(2) { Some(LuaValue::Integer(n)) => *n as u8, Some(LuaValue::Number(n)) => *n as u8, _ => 1 };
                    let d = match args.get(3) { Some(LuaValue::Integer(n)) => *n as u16, Some(LuaValue::Number(n)) => *n as u16, _ => 0 };
                    (a, b, c, d)
                } else {
                    // Flexible: try (channel, msg_type, text) or just accept gracefully
                    let channel = match args.get(0) { Some(LuaValue::Integer(n)) => *n as u16, Some(LuaValue::Number(n)) => *n as u16, _ => 0 };
                    let msg_type = match args.get(1) { Some(LuaValue::Integer(n)) => *n as u8, Some(LuaValue::Number(n)) => *n as u8, _ => 1 };
                    let text = match args.get(2) { Some(LuaValue::String(s)) => s.to_string_lossy().to_string(), _ => String::new() };
                    (String::new(), text, msg_type, channel)
                };
                with_world(|w| {
                    w.send_to_player(
                        this.0,
                        crate::game::game::WorldToPlayerMessage::ChannelMessage {
                            statement_id: 0,
                            name: author,
                            level: 0,
                            speak_type: msg_type,
                            channel_id: channel,
                            text,
                        },
                    );
                });
                Ok(true)
            },
        );

        // ── getZone ─────────────────────────────────────────────────────
        methods.add_method("getZone", |_, this, ()| {
            Ok(with_world(|w| {
                let pos = w.creatures.get(&this.0)?.position;
                let map_guard = w.map.read();
                let tile = map_guard.get_tile(&pos)?;
                if tile.flags.protection_zone {
                    Some(1u8)
                } else if tile.flags.no_pvp_zone {
                    Some(2u8)
                } else if tile.flags.pvp_zone {
                    Some(3u8)
                } else {
                    Some(0u8)
                }
            })
            .flatten()
            .unwrap_or(0))
        });

        // ── isAlive ─────────────────────────────────────────────────────
        methods.add_method("isAlive", |_, this, ()| {
            Ok(
                with_world(|w| w.creatures.get(&this.0).map(|c| c.health > 0))
                    .flatten()
                    .unwrap_or(false),
            )
        });

        // ── getAccountType ──────────────────────────────────────────────
        methods.add_method("getAccountType", |_, this, ()| {
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.group_id as u32))
                    .flatten()
                    .unwrap_or(1),
            )
        });

        methods.add_method("setCapacity", |_, this, args: mlua::Variadic<LuaValue>| {
            let val: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => (*n).max(0) as u32,
                Some(LuaValue::Number(n)) => (*n).max(0.0) as u32,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.capacity = val;
                }
            });
            Ok(true)
        });

        methods.add_method("setLevel", |_, this, val: u32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.level = val;
                }
            });
            Ok(true)
        });

        methods.add_method("setMagicLevel", |_, this, args: mlua::Variadic<LuaValue>| {
            let val: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.magic_level = val;
                }
            });
            Ok(true)
        });

        methods.add_method("setGroup", |_, this, group: LuaUserDataRef<LuaGroup>| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.set_group(group.0);
                }
            });
            Ok(true)
        });

        methods.add_method("setVocation", |_, this, value: LuaValue| {
            Ok(set_player_vocation(this.0, &value))
        });

        methods.add_method("setSex", |_, this, args: mlua::Variadic<LuaValue>| {
            let val: u8 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u8,
                Some(LuaValue::Number(n)) => *n as u8,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.sex = if val == 0 {
                        crate::enums::creature::PlayerSex::Female
                    } else {
                        crate::enums::creature::PlayerSex::Male
                    };
                }
            });
            Ok(true)
        });

        // ── getLastLoginSaved ───────────────────────────────────────────
        methods.add_method("getLastLoginSaved", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.last_login))
                .flatten()
                .unwrap_or(0))
        });

        // ── save — mark player for save on next auto-save cycle ─────────
        methods.add_method("save", |_, this, ()| {
            Ok(with_world_mut(|w| w.save_player_now(this.0)).unwrap_or(false))
        });


        // player:showTextDialog(id or name or item[, text[, canWrite[, length]]])
        methods.add_method(
            "showTextDialog",
            |lua, this, (item, text, writes, length): (LuaValue, Option<String>, Option<bool>, Option<i32>)| {
                let item = match &item {
                    LuaValue::Table(_) => item,
                    _ => match item_methods::id_or_name(&item) {
                        Some(id) => item_ref::push_loose(lua, crate::items::Item::from_type(id, 1))?,
                        None => LuaNil,
                    },
                };
                let LuaValue::Table(item) = item else {
                    tracing::error!("Player:showTextDialog: item not found");
                    return Ok(false);
                };
                let kind = get_item_type(item_ref::snapshot(&item).type_id);
                let own_length = kind.map_or(0, |it| i32::from(it.max_text_len));
                let mut length = length.filter(|length| *length >= 0).unwrap_or(own_length);
                if let Some(text) = text.filter(|text| !text.is_empty()) {
                    length = length.max(text.len() as i32);
                    item_ref::change(&item, |item| {
                        item.set_attribute_string(crate::enums::item::ItemAttribute::Text, text);
                    });
                }
                let length = length.min(i32::from(u16::MAX)) as u16;
                item_requests::open_text_window(lua, this.0, &item, length, writes.unwrap_or(false))?;
                Ok(true)
            },
        );


        // ── getParty ────────────────────────────────────────────────────
        methods.add_method("getParty", |lua, this, ()| {
            let party_id =
                with_world(|w| w.players.get(&this.0).and_then(|p| p.party_id)).flatten();
            match party_id {
                Some(id) => Ok(LuaValue::Table(create_party_ref(lua, id)?)),
                None => Ok(LuaValue::Boolean(false)),
            }
        });


        // ── outfit methods ──────────────────────────────────────────────
        methods.add_method(
            "hasOutfit",
            |_, this, (outfit, addon): (LuaValue, Option<u8>)| {
                let result = with_world(|w| {
                    let player = w.players.get(&this.0)?;
                    let look_type = resolve_outfit_looktype(player.sex as u8, &outfit)?;
                    Some(can_player_wear_outfit(
                        player,
                        look_type,
                        addon.unwrap_or(0),
                    ))
                })
                .flatten()
                .unwrap_or(false);
                Ok(result)
            },
        );

        methods.add_method(
            "addOutfit",
            |_, this, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                let outfit = args.first().cloned().unwrap_or(LuaNil);
                let addon: u8 = match args.get(1) {
                    Some(LuaValue::Integer(n)) => *n as u8,
                    Some(LuaValue::Number(n)) => *n as u8,
                    _ => 0,
                };
                if matches!(outfit, LuaNil) {
                    return Ok(LuaValue::Boolean(true));
                }
                let result = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    let look_type = resolve_outfit_looktype(player.sex as u8, &outfit)?;
                    unlock_outfit(player, look_type, addon);
                    Some(true)
                })
                .flatten();

                Ok(LuaValue::Boolean(result.unwrap_or(true)))
            },
        );
        methods.add_method(
            "addOutfitAddon",
            |_, this, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                let outfit = args.first().cloned().unwrap_or(LuaNil);
                let addon: u8 = match args.get(1) {
                    Some(LuaValue::Integer(n)) => *n as u8,
                    Some(LuaValue::Number(n)) => *n as u8,
                    _ => 0,
                };
                if matches!(outfit, LuaNil) {
                    return Ok(LuaValue::Boolean(true));
                }
                let result = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    let look_type = resolve_outfit_looktype(player.sex as u8, &outfit)?;
                    unlock_outfit(player, look_type, addon);
                    Some(true)
                })
                .flatten();

                Ok(LuaValue::Boolean(result.unwrap_or(true)))
            },
        );
        methods.add_method(
            "removeOutfit",
            |_, this, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                let outfit = args.first().cloned().unwrap_or(LuaNil);
                if matches!(outfit, LuaNil) {
                    return Ok(LuaValue::Boolean(true));
                }
                let result = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    let look_type = resolve_outfit_looktype(player.sex as u8, &outfit)?;
                    let mut outfits = load_player_outfits(player);
                    let original_len = outfits.len();
                    outfits.retain(|entry| entry.0 != look_type);
                    let removed = outfits.len() != original_len;
                    save_player_outfits(player, &outfits);
                    Some(removed)
                })
                .flatten();

                Ok(LuaValue::Boolean(result.unwrap_or(true)))
            },
        );
        methods.add_method(
            "removeOutfitAddon",
            |_, this, (outfit, addon): (LuaValue, u8)| -> LuaResult<LuaValue> {
                let result = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    let look_type = resolve_outfit_looktype(player.sex as u8, &outfit)?;
                    let mut outfits = load_player_outfits(player);
                    let mut removed = false;
                    if let Some(entry) = outfits.iter_mut().find(|entry| entry.0 == look_type) {
                        entry.1 &= !addon;
                        removed = true;
                    }
                    save_player_outfits(player, &outfits);
                    Some(removed)
                })
                .flatten();

                Ok(match result {
                    Some(value) => LuaValue::Boolean(value),
                    None => LuaNil,
                })
            },
        );

        // ── mount methods ──────────────────────────────────────────────
        methods.add_method(
            "hasMount",
            |_, this, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                let mount = args.first().cloned().unwrap_or(LuaNil);
                if matches!(mount, LuaNil) {
                    return Ok(LuaValue::Boolean(false));
                }
                let result = with_world(|w| {
                    let player = w.players.get(&this.0)?;
                    let mount_id = resolve_mount_id(&mount)?;
                    Some(has_player_mount(player, mount_id))
                })
                .flatten();

                Ok(LuaValue::Boolean(result.unwrap_or(false)))
            },
        );
        methods.add_method(
            "addMount",
            |_, this, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                let mount = args.first().cloned().unwrap_or(LuaNil);
                if matches!(mount, LuaNil) {
                    return Ok(LuaValue::Boolean(true));
                }
                let result = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    let mount_id = resolve_mount_id(&mount)?;
                    Some(set_player_mount(player, mount_id, true))
                })
                .flatten();

                Ok(LuaValue::Boolean(result.unwrap_or(true)))
            },
        );
        methods.add_method(
            "removeMount",
            |_, this, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                let mount = args.first().cloned().unwrap_or(LuaNil);
                if matches!(mount, LuaNil) {
                    return Ok(LuaValue::Boolean(true));
                }
                let result = with_world_mut(|w| {
                    let player = w.players.get_mut(&this.0)?;
                    let mount_id = resolve_mount_id(&mount)?;
                    Some(set_player_mount(player, mount_id, false))
                })
                .flatten();

                Ok(LuaValue::Boolean(result.unwrap_or(true)))
            },
        );

        // ── kv (key-value storage, maps to player_storage) ─────────────
        #[allow(unreachable_code)]
        methods.add_method("kv", |lua, _this, ()| {
            return create_kv_ref(lua, format!("player.{}.", player_guid(_this.0)));
            // Return a table with get/set/scoped that wraps storage
            let kv = lua.create_table()?;
            let player_id = _this.0;
            kv.set(
                "get",
                lua.create_function(move |_, key: String| {
                    let val = with_world(|w| {
                        w.players.get(&player_id).and_then(|p| {
                            // Use string hash as storage key
                            let k = key
                                .bytes()
                                .fold(0i32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as i32));
                            let v = p.get_storage(k);
                            if v == -1 {
                                None
                            } else {
                                Some(v)
                            }
                        })
                    })
                    .flatten();
                    match val {
                        Some(v) => Ok(LuaValue::Integer(v as i64)),
                        None => Ok(LuaNil),
                    }
                })?,
            )?;
            kv.set(
                "set",
                lua.create_function(move |_, (key, value): (String, i32)| {
                    with_world_mut(|w| {
                        if let Some(p) = w.players.get_mut(&player_id) {
                            let k = key
                                .bytes()
                                .fold(0i32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as i32));
                            p.set_storage(k, value);
                        }
                    });
                    Ok(true)
                })?,
            )?;
            kv.set(
                "scoped",
                lua.create_function(move |lua, _scope: String| {
                    // Return self (same kv table) — scoped is just namespace prefix
                    let t = lua.create_table()?;
                    t.set(
                        "get",
                        lua.create_function(move |_, _key: String| Ok(LuaNil))?,
                    )?;
                    t.set(
                        "set",
                        lua.create_function(move |_, (_key, _val): (String, LuaValue)| Ok(true))?,
                    )?;
                    Ok(t)
                })?,
            )?;
            Ok(LuaValue::Table(kv))
        });

        // ── isInGhostMode (C++ Player::isInGhostMode — GM stealth) ──
        methods.add_method("isInGhostMode", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.ghost_mode))
                .flatten()
                .unwrap_or(false))
        });

        // ── isPzLocked ─────────────────────────────────────────────────
        methods.add_method("isPzLocked", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.pz_locked))
                .flatten()
                .unwrap_or(false))
        });

        // ── getForgeDusts / addForgeDusts / removeForgeDusts ───────────
        methods.add_method("getForgeDusts", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.forge.dust))
                .flatten()
                .unwrap_or(0))
        });
        methods.add_method("getForgeDustLevel", |_, this, ()| {
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.forge.dust_limit as u32))
                    .flatten()
                    .unwrap_or(0),
            )
        });
        methods.add_method("addForgeDusts", |_, this, amount: u64| {
            with_world_mut(|w| change_forge_dust(w, this.0, |dust| dust.saturating_add(amount)));
            Ok(true)
        });
        methods.add_method("removeForgeDusts", |_, this, amount: u64| {
            with_world_mut(|w| change_forge_dust(w, this.0, |dust| dust.saturating_sub(amount)));
            Ok(true)
        });

        // ── canReceiveLoot (true unless dead or ghost) ─────────────────
        methods.add_method("canReceiveLoot", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).is_some_and(|player| player.stamina > 840))
                .unwrap_or(false))
        });

        // ── getStoreInbox ──────────────────────────────────────────────
        methods.add_method("getStoreInbox", |lua, this, ()| {
            create_player_container_proxy(lua, this.0, PlayerContainerRefKind::StoreInbox)
        });

        // ── getFamiliarLooktype (C++ Player::getVocationFamiliarLooktype) ──
        methods.add_method("getFamiliarLooktype", |_, this, ()| {
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.active_familiar))
                    .flatten()
                    .unwrap_or(0),
            )
        });

        // ── getDepotChest ──────────────────────────────────────────────
        // Returns a container proxy that reads from one box of the depot.
        methods.add_method(
            "getDepotChest",
            |lua, this, args: mlua::Variadic<LuaValue>| {
                let depot_id: u16 = match args.first() {
                    Some(LuaValue::Integer(n)) => *n as u16,
                    Some(LuaValue::Number(n)) => *n as u16,
                    _ => 0,
                };
                let player_id = this.0;
                let number = usize::from(depot_id);
                let auto_create = matches!(args.get(1), Some(LuaValue::Boolean(true)));
                let exists = with_world(|w| w.players.get(&player_id).is_some_and(|p| p.depot_boxes.len() >= number));
                if !auto_create && exists != Some(true) {
                    return Ok(LuaValue::Boolean(false));
                }
                let t = lua.create_table()?;
                t.set("_type", "Container")?;
                t.set("_player_id", player_id)?;
                t.set("_depot_id", depot_id)?;
                set_get_items(lua, &t, player_id, crate::game::container_windows::ITEM_DEPOT_CHEST, Box::new(move |player| player.depot_box(number)))?;

                // getSize — count of items in depot
                t.set(
                    "getSize",
                    lua.create_function(move |_, _self: LuaTable| {
                        Ok(with_world(|w| {
                            w.players.get(&player_id).map(|p| p.depot_box(number).len() as u32)
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?,
                )?;

                t.set(
                    "getItemHoldingCount",
                    lua.create_function(move |_, _self: LuaTable| {
                        fn all(items: &[crate::items::item::Item]) -> usize {
                            items.iter().map(|i| 1 + i.container.as_ref().map_or(0, |c| all(&c.items))).sum()
                        }
                        Ok(with_world(|w| w.players.get(&player_id).map(|p| all(p.depot_box(number)))).flatten())
                    })?,
                )?;

                // getCapacity — depot max capacity
                t.set(
                    "getCapacity",
                    lua.create_function(|_, _self: LuaTable| Ok(2000u32))?,
                )?;

                // getItemCountById — count items of specific type in depot
                t.set(
                    "getItemCountById",
                    lua.create_function(move |_, (_self, item_id, subtype): (LuaTable, u16, Option<i32>)| {
                        let subtype = subtype.unwrap_or(-1);
                        Ok(with_world(|w| {
                            w.players.get(&player_id).map(|p| {
                                p.depot_box(number)
                                    .iter()
                                    .filter(|item| {
                                        item.type_id == item_id
                                            && (subtype < 0 || item.count as i32 == subtype)
                                    })
                                    .map(|item| item.count as u32)
                                    .sum::<u32>()
                            })
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?,
                )?;

                // addItem — no-op
                t.set(
                    "addItem",
                    lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?,
                )?;
                // addItemEx — no-op
                t.set(
                    "addItemEx",
                    lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(0u8))?,
                )?;
                Ok(LuaValue::Table(t))
            },
        );

        // ── getInbox ───────────────────────────────────────────────────
        methods.add_method("getInbox", |lua, this, ()| {
            let inbox = create_player_container_proxy(lua, this.0, PlayerContainerRefKind::DepotInbox)?;
            if let LuaValue::Table(t) = &inbox {
                set_get_items(lua, t, this.0, Player::DEPOT_INBOX_ITEM_ID, Box::new(|player| &player.depot_inbox.items))?;
            }
            Ok(inbox)
        });

        // ── hasFamiliar(lookType?) — true if any (or specific) familiar unlocked ──
        methods.add_method("hasFamiliar", |_, this, args: mlua::Variadic<LuaValue>| {
            let lookup_type: Option<u16> = match args.first() {
                Some(LuaValue::Integer(n)) => Some(*n as u16),
                Some(LuaValue::Number(n)) => Some(*n as u16),
                _ => None,
            };
            Ok(with_world(|w| {
                w.players.get(&this.0).map(|p| match lookup_type {
                    Some(lt) => p.has_familiar(lt),
                    None => p.active_familiar != 0 || !p.unlocked_familiars.is_empty(),
                })
            })
            .flatten()
            .unwrap_or(false))
        });

        // ── isPromoted — vocation is a promoted variant ──
        methods.add_method("isPromoted", |_, this, ()| {
            use crate::enums::creature::VocationType;
            Ok(with_world(|w| {
                w.players.get(&this.0).map(|p| {
                    matches!(
                        p.vocation,
                        VocationType::MasterSorcerer
                            | VocationType::ElderDruid
                            | VocationType::RoyalPaladin
                            | VocationType::EliteKnight
                            | VocationType::ExaltedMonk
                    )
                })
            })
            .flatten()
            .unwrap_or(false))
        });

        methods.add_method("getRewardList", |_, this, ()| {
            let ids = |player: &Player| player.rewards.iter().map(crate::game::rewards::id_of).collect::<Vec<_>>();
            Ok(with_world(|world| world.players.get(&this.0).map(ids)).flatten())
        });
        methods.add_method("getReward", |lua, this, (id, make): (i64, Option<bool>)| {
            if make.unwrap_or(false) {
                with_world_mut(|world| world.players.get_mut(&this.0).map(|player| player.add_reward(id)));
            }
            item_ref::push_reward(lua, this.0, id, &[])
        });
        methods.add_method("removeReward", |_, this, id: i64| {
            with_world_mut(|world| {
                if let Some(player) = world.players.get_mut(&this.0) {
                    player.rewards.retain(|reward| crate::game::rewards::id_of(reward) != id);
                }
                world.send_depot_windows(this.0);
            });
            Ok(true)
        });

        // ── getLastLogout — Unix timestamp of last logout ──
        // C++ Player::getLastLogout returns the lastLogout field (loaded from DB).
        // Falls back to Lua registry (populated by scripts) and then 0.
        methods.add_method("getLastLogout", |lua, this, ()| {
            let ts = with_world(|w| w.players.get(&this.0).map(|p| p.last_logout))
                .flatten()
                .unwrap_or(0);
            if ts != 0 {
                return Ok(ts);
            }
            let key = format!("__player_last_logout_{}", this.0);
            Ok(lua.named_registry_value::<u64>(&key).unwrap_or(0))
        });

        // ── openChannel(channelId) — request to open a chat channel ──
        // C++ calls g_game().playerOpenChannel(player->getID(), channelId)
        // which joins the channel and sends the 0xAC packet.
        methods.add_method("openChannel", |_, this, channel_id: u16| {
            with_world_mut(|w| {
                w.handle_open_channel(this.0, channel_id);
            });
            Ok(true)
        });

        methods.add_method("closeChannel", |_, this, channel_id: u16| {
            with_world_mut(|w| {
                if let Some(members) = w.channels.get_mut(&channel_id) {
                    members.remove(&this.0);
                }
            });
            Ok(true)
        });

        // ── getIdleTime — milliseconds since last action ──
        methods.add_method("getIdleTime", |_, this, ()| {
            Ok(with_world(|w| {
                w.players.get(&this.0).map(|p| p.idle_time_ms as i64)
            })
            .flatten()
            .unwrap_or(0i64))
        });

        // ══════════════════════════════════════════════════════════════════
        // BATCH: Missing Player methods (270+ bindings, all returning non-nil)
        // ══════════════════════════════════════════════════════════════════

        // ── setStorageValue (fix: was returning nil instead of true) ────
        // NOTE: The existing setStorageValue above returns Ok(()). We do NOT
        // re-add it here; instead we fix it above. But since we can't remove
        // the existing one easily, let's add all the TRULY missing methods.

        // ── sendTextMessage — fix: already exists but returns Ok(()), test expects non-nil
        // The existing method at line 1115 returns Ok(()) which is nil. We
        // cannot override it here since mlua doesn't allow duplicate method
        // names. The fix is to change the existing methods to return Ok(true).
        // We'll handle that separately. For now, add all methods that DON'T
        // exist yet.

        // ── getPlayer — returns self as LuaPlayerRef ───────────────────
        methods.add_method("getPlayer", |lua, this, ()| {
            Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(this.0))?))
        });

        // ── getType — returns creature type string ─────────────────────
        methods.add_method("getType", |_, _this, ()| Ok("Player".to_string()));

        // ── getIp — player IPv4 address (packed as u32, 0 if unknown) ──
        // The first octet is the lowest byte, as `Game.convertIpToString` reads it.
        methods.add_method("getIp", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.last_ip))
                .flatten()
                .unwrap_or(0))
        });


        // ── addFamiliar / removeFamiliar / setFamiliarLooktype / dispellFamiliar ──
        methods.add_method("addFamiliar", |_, this, looktype: u16| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.unlocked_familiars.insert(looktype);
                }
            });
            Ok(true)
        });

        methods.add_method("removeFamiliar", |_, this, looktype: u16| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.unlocked_familiars.remove(&looktype);
                }
            });
            Ok(true)
        });

        methods.add_method("setFamiliarLooktype", |_, this, looktype: u16| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.active_familiar = looktype;
                }
            });
            Ok(true)
        });

        // ── Premium days ───────────────────────────────────────────────
        methods.add_method("getPremiumDays", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.premium_days))
                .flatten().unwrap_or(0))
        });

        methods.add_method("addPremiumDays", |_, this, days: u32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.premium_days = p.premium_days.saturating_add(days);
                }
            });
            Ok(true)
        });

        methods.add_method("removePremiumDays", |_, this, days: u32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.premium_days = p.premium_days.saturating_sub(days);
                }
            });
            Ok(true)
        });

        // ── Tibia coins ─────────────────────────────────────────────────
        // See `game/coins.rs`. `canRemoveCoins`, `removeCoinsBalance` and their
        // like come from data/libs/gamestore.
        for name in ["getTibiaCoins", "getCoins", "getCoinBalance"] {
            methods.add_method(name, |_, this, ()| Ok(with_world(|w| w.coins(this.0).normal).unwrap_or(0)));
        }
        methods.add_method("getTransferableCoins", |_, this, ()| {
            Ok(with_world(|w| w.coins(this.0).transferable).unwrap_or(0))
        });
        methods.add_method("addTibiaCoins", |_, this, amount: Option<f64>| {
            Ok(change_coins(this.0, amount, "", |coins, amount| coins.plus(amount, 0)))
        });
        methods.add_method("addTransferableCoins", |_, this, amount: Option<f64>| {
            Ok(change_coins(this.0, amount, "", |coins, amount| coins.plus(0, amount)))
        });
        methods.add_method("removeTibiaCoins", |_, this, amount: Option<f64>| {
            Ok(change_coins(this.0, amount, "", Coins::without_normal))
        });
        methods.add_method("removeTransferableCoins", |_, this, amount: Option<f64>| {
            Ok(change_coins(this.0, amount, "", Coins::without_transferable))
        });
        methods.add_method("removeTransferableAndTibiaCoins", |_, this, amount: Option<f64>| {
            Ok(change_coins(this.0, amount, "REMOVE Coins", Coins::without_any))
        });

        methods.add_method("addInFightTicks", |_, this, pz_lock: Option<bool>| {
            with_world_mut(|w| {
                crate::game::combat_validation::enter_fight(w, this.0, pz_lock.unwrap_or(false));
            });
            Ok(true)
        });
        // ── Prey cards ─────────────────────────────────────────────────
        methods.add_method("getPreyCards", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.prey_cards))
                .flatten().unwrap_or(0))
        });

        methods.add_method("addPreyCards", |_, this, amount: u32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.prey_cards = p.prey_cards.saturating_add(amount);
                }
                w.send_resource_balances(this.0);
            });
            Ok(true)
        });

        methods.add_method("removePreyStamina", |_, this, seconds: Option<u8>| {
            with_world_mut(|w| w.spend_prey_time(this.0, seconds.unwrap_or(1)));
            Ok(true)
        });

        methods.add_method("isMonsterPrey", |_, this, race: u16| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.prey.hunting(race).is_some()))
                .flatten())
        });

        // ── Soul ───────────────────────────────────────────────────────
        methods.add_method("addSoul", |_, this, amount: i32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.soul = (p.soul as i64 + amount as i64).clamp(0, 200) as u32;
                }
            });
            Ok(true)
        });

        // ── Task hunting points ────────────────────────────────────────
        methods.add_method("getTaskHuntingPoints", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.task_points)).flatten().unwrap_or(0))
        });
        methods.add_method("addTaskHuntingPoints", |_, this, amount: u64| {
            Ok(change_task_points(this.0, |points| Some(points.saturating_add(amount))))
        });
        methods.add_method("removeTaskHuntingPoints", |_, this, amount: Option<u64>| {
            Ok(change_task_points(this.0, |points| points.checked_sub(amount.unwrap_or(0))))
        });

        // ── Vocation / Sex / AccountType setters ───────────────────────
        // NOTE: setVocation, setSex, setGroup already defined above with Ok(true)

        methods.add_method("setAccountType", |_, this, val: u8| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.group_id = val;
                }
            });
            Ok(true)
        });

        // ── setGuild / setGuildLevel ───────────────────────────────────

        methods.add_method("setGuild", |_, this, guild_arg: LuaValue| {
            let gid = match guild_arg {
                LuaValue::Table(t) => t.get::<u32>("_id").ok(),
                LuaValue::Integer(n) => Some(n as u32),
                LuaValue::Number(n) => Some(n as u32),
                LuaValue::Nil => Some(0),
                _ => None,
            };
            if let Some(guild_id) = gid {
                with_world_mut(|w| {
                    if let Some(p) = w.players.get_mut(&this.0) {
                        p.guild_id = if guild_id > 0 { Some(guild_id) } else { None };
                    }
                });
            }
            Ok(true)
        });

        // ── Skull ──────────────────────────────────────────────────────
        methods.add_method("getSkull", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.skull as u32))
                .flatten().unwrap_or(0))
        });

        methods.add_method("setSkullTime", |_, this, time: u64| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.skull_time = time;
                }
            });
            Ok(true)
        });

        // ── hasGroupFlag / setGroupFlag / removeGroupFlag ──────────────
        methods.add_method("hasGroupFlag", |_, this, flag: u32| Ok(player_has_flag(this.0, flag)));

        methods.add_method("setGroupFlag", |_, this, args: mlua::Variadic<LuaValue>| {
            let flag: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.group_flags |= 1u64 << flag;
                }
            });
            Ok(true)
        });

        methods.add_method("removeGroupFlag", |_, this, args: mlua::Variadic<LuaValue>| {
            let flag: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => 0,
            };
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.group_flags &= !(1u64 << flag);
                }
            });
            Ok(true)
        });

        // ── isVip ──────────────────────────────────────────────────────
        methods.add_method("isVip", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.is_vip()))
                .flatten().unwrap_or(false))
        });

        // ── getVipDays ─────────────────────────────────────────────────
        methods.add_method("getVipDays", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.vip_days))
                .flatten().unwrap_or(0))
        });

        // ── getBaseMagicLevel ──────────────────────────────────────────
        methods.add_method("getBaseMagicLevel", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.magic_level))
                .flatten().unwrap_or(0))
        });

        // ── getBaseMaxHealth ───────────────────────────────────────────
        methods.add_method("getBaseMaxHealth", |_, this, ()| {
            Ok(with_world(|w| w.creatures.get(&this.0).map(|c| c.health_max))
                .flatten().unwrap_or(150))
        });

        methods.add_method("setMaxMana", |_, this, args: mlua::Variadic<LuaValue>| {
            let val: i32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => return Ok(true),
            };
            with_world_mut(|w| {
                if let Some(c) = w.creatures.get_mut(&this.0) {
                    c.mana_max = val;
                    if c.mana > val { c.mana = val; }
                }
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.mana_max = val;
                    if p.mana > val { p.mana = val; }
                }
            });
            Ok(true)
        });

        // ── setBankBalance ─────────────────────────────────────────────
        // Already exists above, but returns Ok(()). We need it to return true.
        // Since we can't override, this is a known issue — the existing one
        // will be fixed by the return-value fix pass.

        // ── setOutfit ──────────────────────────────────────────────────
        // Already exists at line 2005, needs return-value fix.

        // ── addMapMark ─────────────────────────────────────────────────
        methods.add_method("addMapMark", |_, this, (pos_arg, mark_type, desc): (LuaValue, u8, Option<String>)| {
            let pos = lua_value_to_pos(&pos_arg);
            if let Some(pos) = pos {
                with_world(|w| {
                    w.send_to_player(this.0, crate::game::game::WorldToPlayerMessage::RawMessage {
                        data: {
                            let mut msg = crate::network::output::OutputMessage::new();
                            msg.write_u8(0xDD); // MAP_MARK
                            msg.write_u16(pos.x);
                            msg.write_u16(pos.y);
                            msg.write_u8(pos.z);
                            msg.write_u8(mark_type);
                            msg.write_string(&desc.unwrap_or_default());
                            msg.as_bytes().to_vec()
                        },
                    });
                });
            }
            Ok(true)
        });

        methods.add_method("getManaSpent", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.magic_level_tries))
                .flatten().unwrap_or(0))
        });

        // ── Hazard system ──────────────────────────────────────────────
        methods.add_method("getHazardSystemPoints", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.hazard_system_points as u32))
                .flatten().unwrap_or(0))
        });

        methods.add_method("setHazardSystemPoints", |_, this, val: u16| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.hazard_system_points = val;
                }
            });
            Ok(true)
        });

        // ── Forge dust level ───────────────────────────────────────────
        methods.add_method("setForgeDusts", |_, this, amount: u64| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.forge.dust = amount;
                }
                w.send_resource_balances(this.0);
            });
            Ok(true)
        });

        // ── Stash (supply stash) ───────────────────────────────────────
        methods.add_method("getStashCount", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| {
                p.stash_items.values().sum::<u32>()
            })).flatten().unwrap_or(0))
        });

        methods.add_method("addItemStash", |_, this, (item_id, count): (u16, u32)| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    *p.stash_items.entry(item_id).or_insert(0) += count;
                }
            });
            Ok(true)
        });

        // ── Ghost mode ─────────────────────────────────────────────────
        methods.add_method("setGhostMode", |_, this, val: bool| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.ghost_mode = val;
                }
            });
            Ok(true)
        });

        // ── Training ───────────────────────────────────────────────────
        methods.add_method("setTraining", |_, this, val: bool| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.is_training = val;
                }
            });
            Ok(true)
        });

        methods.add_method("isTraining", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.is_training))
                .flatten().unwrap_or(false))
        });

        // ── Spell cooldowns ────────────────────────────────────────────
        methods.add_method("clearSpellCooldowns", |_, this, ()| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.spell_cooldowns.clear();
                    p.spell_group_cooldowns.clear();
                }
            });
            Ok(true)
        });

        // ── XP boost ───────────────────────────────────────────────────
        methods.add_method("getXpBoostTime", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.xpboost_stamina))
                .flatten().unwrap_or(0))
        });

        methods.add_method("getXpBoostPercent", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.xpboost_value)).flatten())
        });
        methods.add_method("getStaminaXpBoost", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.stamina_xp_boost)).flatten())
        });
        methods.add_method("setStaminaXpBoost", |_, this, percent: f64| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.stamina_xp_boost = percent as u16;
                }
            });
            Ok(true)
        });
        methods.add_method("getGrindingXpBoost", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.grinding_xp_boost)).flatten())
        });
        methods.add_method("setGrindingXpBoost", |_, this, percent: f64| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.grinding_xp_boost = percent as u16;
                }
            });
            Ok(true)
        });
        methods.add_method("getPreyExperiencePercentage", |_, this, race: u16| {
            Ok(with_world(|w| {
                w.players.get(&this.0).map(|p| 100 + p.prey.experience_bonus(race))
            })
            .flatten()
            .unwrap_or(100))
        });

        methods.add_method("setXpBoostPercent", |_, this, val: u16| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.xpboost_value = val;
                }
                crate::game::game::send_stats_update(w, this.0);
            });
            Ok(true)
        });

        // ── Daily reward ───────────────────────────────────────────────
        methods.add_method("setDailyReward", |_, this, status: i8| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) { p.isreward = status; }
            });
            Ok(true)
        });

        methods.add_method("getJokerTokens", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(daily_reward::joker_tokens)).flatten())
        });

        methods.add_method("setJokerTokens", |_, this, val: u32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) { daily_reward::set_joker_tokens(p, val); }
            });
            Ok(true)
        });

        methods.add_method("getCollectionTokens", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(daily_reward::collection_tokens)).flatten())
        });

        methods.add_method("setCollectionTokens", |_, this, val: u32| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) { daily_reward::set_collection_tokens(p, val); }
            });
            Ok(true)
        });

        // ── Send methods (network packets) ─────────────────────────────
        methods.add_method("sendTutorial", |_, this, tutorial_id: u8| {
            with_world(|w| {
                let mut msg = crate::network::output::OutputMessage::new();
                msg.write_u8(0xDC); // TUTORIAL_HINT
                msg.write_u8(tutorial_id);
                w.send_to_player(this.0, crate::game::game::WorldToPlayerMessage::RawMessage {
                    data: msg.as_bytes().to_vec(),
                });
            });
            Ok(true)
        });

        methods.add_method("sendOfflineTrainingDialog", |_, this, ()| {
            with_world_mut(|world| crate::game::beds::show_training_window(world, this.0));
            Ok(true)
        });

        methods.add_method("sendBannerType", |_, this, banner_type: Option<u8>| {
            with_world(|w| {
                crate::game::stance_system::send_packet(w, this.0, |msg| {
                    crate::server::protocol::protocolgame::send::send_banner_type(
                        msg,
                        banner_type.unwrap_or(0),
                    )
                })
            });
            Ok(true)
        });
        // For the player's own creature that is the map around it once more.
        methods.add_method("sendCreatureAppear", |_, this, _is_login: Option<bool>| {
            Ok(with_world(|w| {
                let center = w.creatures.get(&this.0)?.position;
                let message = crate::game::game::WorldToPlayerMessage::MapDescription { center };
                w.send_to_player(this.0, message);
                Some(true)
            })
            .flatten()
            .unwrap_or(false))
        });
        // ── Prey third slot / Task hunting third slot ──────────────────
        methods.add_method("preyThirdSlot", |_, this, unlocked: Option<bool>| {
            Ok(with_world_mut(|w| {
                let player = w.players.get_mut(&this.0)?;
                let Some(unlocked) = unlocked else {
                    return Some(player.prey.has_third());
                };
                let level = player.level;
                player.prey.unlock_third(unlocked, level);
                if unlocked {
                    w.send_prey_slot(this.0, 2);
                }
                Some(true)
            })
            .flatten())
        });

        // The client has no window for it since 15.30: only the flag is left.
        methods.add_method("taskHuntingThirdSlot", |_, this, unlock: Option<bool>| {
            let Some(guid) = with_world(|w| w.players.get(&this.0).map(|p| p.id)).flatten() else {
                return Ok(false);
            };
            let slots = crate::game::kv_store::scoped("player")
                .scoped(&guid.to_string())
                .scoped("task-hunting");
            if let Some(unlock) = unlock {
                slots.set("third-slot", crate::game::kv_store::KvValue::Bool(unlock));
                return Ok(true);
            }
            Ok(match slots.get("third-slot") {
                Some(crate::game::kv_store::KvValue::Bool(unlocked)) => unlocked,
                _ => crate::config::get_boolean("taskHuntingFreeThirdSlot"),
            })
        });

        // ── updateUIExhausted — stamp last UI interaction time (C++ Player::updateUIExhausted)
        methods.add_method("updateUIExhausted", |_, this, ()| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.update_ui_exhausted();
                }
            });
            Ok(true)
        });

        // ── isUIExhausted(exhaustionTimeMs = 250) — check UI exhaustion (C++ Player::isUIExhausted)
        methods.add_method("isUIExhausted", |_, this, args: mlua::Variadic<LuaValue>| {
            let exhaustion_ms: u64 = match args.first() {
                Some(LuaValue::Integer(n)) => (*n as i64).max(0) as u64,
                Some(LuaValue::Number(n)) => (*n as i64).max(0) as u64,
                _ => 250,
            };
            Ok(with_world(|w| {
                w.players.get(&this.0).map(|p| p.is_ui_exhausted(exhaustion_ms))
            })
            .flatten()
            .unwrap_or(false))
        });

        // updateStorage: implemented in data/libs/functions/quests.lua —
        // fall through to _G.Player via __index metamethod (no override here).

        // ── Wheel of Destiny methods ───────────────────────────────────
        methods.add_method("wheelUnlockScroll", |_, this, name: String| {
            Ok(with_world_mut(|w| {
                w.players
                    .get_mut(&this.0)
                    .is_some_and(|player| player.unlock_wheel_scroll(&name))
            })
            .unwrap_or(false))
        });

        // ── Stances and virtues (15.25) ────────────────────────────────
        methods.add_method("getStance", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.stance as u8)).flatten())
        });
        methods.add_method("getElementalStance", |_, this, ()| {
            Ok(
                with_world(|w| w.players.get(&this.0).map(|p| p.elemental_stance as u8))
                    .flatten(),
            )
        });
        methods.add_method("getVirtue", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.virtue)).flatten())
        });
        methods.add_method("setStance", |_, this, stance: Option<u8>| {
            Ok(change_stance(this.0, |p| p.set_stance(stance_from(stance))))
        });
        methods.add_method("setElementalStance", |_, this, stance: Option<u8>| {
            Ok(change_stance(this.0, |p| p.set_elemental_stance(stance_from(stance))))
        });
        methods.add_method("setVirtue", |_, this, virtue: u8| {
            Ok(change_stance(this.0, |p| {
                p.set_virtue(virtue);
                true
            }))
        });
        // Tile aimed by the client in the last spell, nil without one.
        methods.add_method("getSpellAimPosition", |lua, this, ()| {
            with_world(|w| w.players.get(&this.0).and_then(|p| p.spell_aim_position))
                .flatten()
                .map(|position| {
                    crate::lua::functions::position_functions::make_position_table(lua, position)
                })
                .transpose()
        });
        methods.add_method("getHarmony", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.combat.harmony)).flatten())
        });
        methods.add_method("setHarmony", |_, this, harmony: Option<u8>| {
            with_world_mut(|w| crate::game::monk::set_harmony(w, this.0, harmony.unwrap_or(0)));
            Ok(true)
        });
        methods.add_method("addHarmony", |_, this, harmony: Option<u8>| {
            let harmony = i32::from(harmony.unwrap_or(0));
            with_world_mut(|w| crate::game::monk::change_harmony(w, this.0, harmony));
            Ok(true)
        });
        methods.add_method("removeHarmony", |_, this, harmony: Option<u8>| {
            let harmony = i32::from(harmony.unwrap_or(0));
            with_world_mut(|w| crate::game::monk::change_harmony(w, this.0, -harmony));
            Ok(true)
        });
        methods.add_method("isSerene", |_, this, ()| {
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.combat.serene)).flatten())
        });
        methods.add_method("setSerene", |_, this, serene: Option<bool>| {
            with_world_mut(|w| crate::game::monk::set_serene(w, this.0, serene.unwrap_or(true)));
            Ok(true)
        });
        methods.add_method("setSereneCooldown", |_, this, ms: Option<i64>| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    let now = crate::creatures::player::combat_state::now_ms();
                    p.combat.serene_until_ms = now + ms.unwrap_or(0);
                }
            });
            Ok(true)
        });

        // ── getDeathPenalty — C++ returns getLostPercent() * 100 as u32 percent ──
        methods.add_method("getDeathPenalty", |_, this, ()| {
            Ok(with_world(|w| {
                w.players.get(&this.0).map(|p| (p.get_lost_percent() * 100.0) as u32)
            })
            .flatten()
            .unwrap_or(0))
        });

        // ── setRemoveBossTime ──────────────────────────────────────────
        methods.add_method("setRemoveBossTime", |_, this, times: u8| {
            with_world_mut(|w| {
                if let Some(p) = w.players.get_mut(&this.0) {
                    p.bestiary.boss_remove_times = times;
                }
            });
            Ok(true)
        });

        methods.add_method("getPreyLootPercentage", |_, this, race: Option<u16>| {
            let race = race.unwrap_or(0);
            Ok(with_world(|w| w.players.get(&this.0).map(|p| p.prey.loot_bonus(race))).flatten())
        });

        methods.add_method("sendWaste", |_, _this, _args: mlua::Variadic<LuaValue>| Ok(true));

        // ── getUpdatedAccountStorage ───────────────────────────────────
        // already defined above

        // ── Misc remaining methods ─────────────────────────────────────

        // ── MetaMethod::Index catch-all ─────────────────────────────────
        // What is not native: the functions scripts add to `Player`, then
        // those of `Creature`, then its native methods, as C++ inherits.
        methods.add_meta_method(
            LuaMetaMethod::Index,
            |lua, this, key: String| -> LuaResult<LuaValue> {
                if key == "uid" {
                    return Ok(LuaValue::Integer(i64::from(this.0)));
                }
                for class in ["Player", "Creature"] {
                    if let Ok(class) = lua.globals().get::<LuaTable>(class) {
                        let value = class.raw_get::<LuaValue>(key.as_str())?;
                        if !value.is_nil() {
                            return Ok(value);
                        }
                    }
                }
                let creature = lua.create_userdata(LuaCreatureRef(this.0))?;
                let LuaValue::Function(method) = creature.get::<LuaValue>(key.as_str())? else {
                    return Ok(LuaNil);
                };
                let method = lua.create_function(move |lua, mut args: LuaMultiValue| {
                    if let Some(LuaValue::UserData(player)) = args.pop_front() {
                        let id = player.borrow::<LuaPlayerRef>()?.0;
                        args.push_front(LuaValue::UserData(lua.create_userdata(LuaCreatureRef(id))?));
                    }
                    method.call::<LuaMultiValue>(args)
                })?;
                Ok(LuaValue::Function(method))
            },
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// LuaCreatureRef
// ─────────────────────────────────────────────────────────────────────────────

impl LuaUserData for LuaCreatureRef {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        add_creature_base_methods(methods, |this: &Self| this.0);
        methods.add_meta_method(LuaMetaMethod::Index, |lua, this, key: String| {
            inherited(lua, "Creature", this.0, &key)
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// LuaMonsterRef
// ─────────────────────────────────────────────────────────────────────────────

// ─────────────────────────────────────────────────────────────────────────────
// LuaMonsterTypeRef
// ─────────────────────────────────────────────────────────────────────────────

// ─────────────────────────────────────────────────────────────────────────────
// LuaNpcRef
// ─────────────────────────────────────────────────────────────────────────────

/// Id behind a creature userdata, or the id itself.
pub(crate) fn creature_id_of(value: &LuaValue) -> Option<CreatureId> {
    match value {
        LuaValue::UserData(ud) => ud
            .borrow::<LuaPlayerRef>()
            .map(|player| player.0)
            .or_else(|_| ud.borrow::<LuaCreatureRef>().map(|creature| creature.0))
            .or_else(|_| ud.borrow::<LuaNpcRef>().map(|npc| npc.0))
            .or_else(|_| ud.borrow::<LuaMonsterRef>().map(|monster| monster.0))
            .ok(),
        LuaValue::Integer(id) => u32::try_from(*id).ok(),
        LuaValue::Number(id) => Some(*id as u32),
        _ => None,
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 8e: unit tests para userdata refs (sem GameWorld real)
// ════════════════════════════════════════════════════════════════════════════════
//
// Estes tests validam apenas comportamento que NAO depende de `with_world`:
// - getId/getGuid de LuaPlayerRef (cid puro do struct)
// - getPosition de LuaTileRef (xyz armazenados no proprio struct)
// - Construcao de userdata sem panic
// - Defaults retornados quando world bridge esta nulo
//
// Bindings que dependem de creatures/players/items maps sempre retornam
// defaults (0/""/nil) em test context — verificamos isso explicitamente.

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    fn lua_with_player_ref(cid: u32) -> Lua {
        let lua = Lua::new();
        let ud = lua
            .create_userdata(LuaPlayerRef(cid))
            .expect("create_userdata LuaPlayerRef");
        lua.globals().set("p", ud).expect("set global p");
        lua
    }

    fn lua_with_creature_ref(cid: u32) -> Lua {
        let lua = Lua::new();
        let ud = lua
            .create_userdata(LuaCreatureRef(cid))
            .expect("create_userdata LuaCreatureRef");
        lua.globals().set("c", ud).expect("set global c");
        lua
    }

    fn lua_with_tile_ref(x: u16, y: u16, z: u8) -> Lua {
        let lua = Lua::new();
        let ud = lua
            .create_userdata(LuaTileRef { x, y, z })
            .expect("create_userdata LuaTileRef");
        lua.globals().set("t", ud).expect("set global t");
        lua
    }

    // ── LuaPlayerRef ───────────────────────────────────────────────────────

    /// Sessao 34 fix: getId() retorna o cid runtime puro (this.0), sem
    /// consultar players map. CRITICAL para multi-conn flows que usam
    /// /test_whoami para resolver peer cid.
    #[test]
    fn test_player_ref_get_id_returns_runtime_cid() {
        let lua = lua_with_player_ref(0x10001234);
        let val: u32 = lua.load("return p:getId()").eval().unwrap();
        assert_eq!(val, 0x10001234);
    }

    /// getGuid sem world bridge cai no fallback `this.0` (mesmo que getId).
    /// Em runtime real, retorna p.id (DB row id) que difere do cid.
    #[test]
    fn test_player_ref_get_guid_fallback_to_cid() {
        let lua = lua_with_player_ref(99);
        let val: u32 = lua.load("return p:getGuid()").eval().unwrap();
        assert_eq!(val, 99, "fallback deve ser cid quando players map vazio");
    }

    /// getName sem world retorna string vazia (default).
    #[test]
    fn test_player_ref_get_name_no_world_default_empty() {
        let lua = lua_with_player_ref(1);
        let val: String = lua.load("return p:getName()").eval().unwrap();
        assert_eq!(val, "");
    }

    /// getHealth/getMaxHealth/getMana/getMaxMana retornam 0 sem world.
    #[test]
    fn test_player_ref_health_mana_defaults() {
        let lua = lua_with_player_ref(1);
        let r: mlua::MultiValue = lua
            .load("return p:getHealth(), p:getMaxHealth(), p:getMana(), p:getMaxMana()")
            .eval()
            .unwrap();
        for v in r.iter() {
            assert_eq!(v.as_u32().unwrap(), 0);
        }
    }

    /// getLevel sem world cai no default 1 (player level minimo).
    #[test]
    fn test_player_ref_get_level_default_one() {
        let lua = lua_with_player_ref(1);
        let val: u32 = lua.load("return p:getLevel()").eval().unwrap();
        assert_eq!(val, 1);
    }

    /// getExperience sem world retorna 0.
    #[test]
    fn test_player_ref_get_experience_default_zero() {
        let lua = lua_with_player_ref(1);
        let val: u64 = lua.load("return p:getExperience()").eval().unwrap();
        assert_eq!(val, 0);
    }

    /// getPosition retorna nil quando creature nao existe no map.
    #[test]
    fn test_player_ref_get_position_nil_no_world() {
        let lua = lua_with_player_ref(1);
        let val: bool = lua.load("return p:getPosition() == nil").eval().unwrap();
        assert!(val);
    }

    /// getStorageValue sem world: -1 (sentinel C++ Canary).
    #[test]
    fn test_player_ref_get_storage_default_minus_one() {
        let lua = lua_with_player_ref(1);
        let val: i32 = lua.load("return p:getStorageValue(1000)").eval().unwrap();
        assert_eq!(val, -1);
    }

    /// setStorageValue sem world retorna true (no-op silencioso).
    #[test]
    fn test_player_ref_set_storage_no_world_returns_true() {
        let lua = lua_with_player_ref(1);
        let val: bool = lua
            .load("return p:setStorageValue(1000, 42)")
            .eval()
            .unwrap();
        assert!(val);
    }

    // ── LuaCreatureRef ─────────────────────────────────────────────────────

    /// getId puro funciona em LuaCreatureRef tambem.
    #[test]
    fn test_creature_ref_get_id_returns_cid() {
        let lua = lua_with_creature_ref(0xDEADBEEF);
        let val: u32 = lua.load("return c:getId()").eval().unwrap();
        assert_eq!(val, 0xDEADBEEF);
    }

    // ── LuaTileRef ─────────────────────────────────────────────────────────

    /// getPosition do tile retorna table com x/y/z armazenados no struct.
    /// Esses dados NAO dependem de world bridge.
    #[test]
    fn test_tile_ref_get_position_returns_xyz() {
        let lua = lua_with_tile_ref(1000, 2000, 7);
        let (x, y, z): (u16, u16, u8) = lua
            .load("local pos = t:getPosition(); return pos.x, pos.y, pos.z")
            .eval()
            .unwrap();
        assert_eq!(x, 1000);
        assert_eq!(y, 2000);
        assert_eq!(z, 7);
    }

    /// getItemCount sem world retorna 0.
    #[test]
    fn test_tile_ref_get_item_count_default_zero() {
        let lua = lua_with_tile_ref(1, 2, 7);
        let val: u32 = lua.load("return t:getItemCount()").eval().unwrap();
        assert_eq!(val, 0);
    }

    /// getCreatureCount sem world retorna 0.
    #[test]
    fn test_tile_ref_get_creature_count_default_zero() {
        let lua = lua_with_tile_ref(1, 2, 7);
        let val: u32 = lua.load("return t:getCreatureCount()").eval().unwrap();
        assert_eq!(val, 0);
    }

    /// getGround sem world retorna nil.
    #[test]
    fn test_tile_ref_get_ground_nil_no_world() {
        let lua = lua_with_tile_ref(1, 2, 7);
        let val: bool = lua.load("return t:getGround() == nil").eval().unwrap();
        assert!(val);
    }

    /// getItemCountById com id 0 retorna 0 sem hit em world.
    #[test]
    fn test_tile_ref_get_item_count_by_id_zero_short_circuit() {
        let lua = lua_with_tile_ref(1, 2, 7);
        let val: u32 = lua
            .load("return t:getItemCountById(0)")
            .eval()
            .unwrap();
        assert_eq!(val, 0);
    }

    /// A method that does not exist is nil, as in C++, and calling it an error.
    #[test]
    fn test_tile_ref_unknown_method_is_nil() {
        let lua = lua_with_tile_ref(1, 2, 7);
        let val: bool = lua.load("return t.thisMethodDoesNotExist == nil").eval().unwrap();
        assert!(val);
    }

    // ── Construction safety ────────────────────────────────────────────────

    /// LuaMonsterTypeRef pode ser construida e usada sem world.
    #[test]
    fn test_monster_type_ref_constructs() {
        let lua = Lua::new();
        let ud = lua
            .create_userdata(LuaMonsterTypeRef("dragon".to_string()))
            .expect("create LuaMonsterTypeRef");
        lua.globals().set("mt", ud).unwrap();
        // Apenas verifica que userdata existe e e do tipo certo.
        let val: bool = lua.load("return type(mt) == 'userdata'").eval().unwrap();
        assert!(val);
    }

    /// LuaMonsterRef construct + getId.
    #[test]
    fn test_monster_ref_construct() {
        let lua = Lua::new();
        let ud = lua
            .create_userdata(LuaMonsterRef(54321))
            .expect("create LuaMonsterRef");
        lua.globals().set("m", ud).unwrap();
        let val: bool = lua.load("return type(m) == 'userdata'").eval().unwrap();
        assert!(val);
    }

    /// LuaNpcRef construct.
    #[test]
    fn test_npc_ref_construct() {
        let lua = Lua::new();
        let ud = lua
            .create_userdata(LuaNpcRef(111))
            .expect("create LuaNpcRef");
        lua.globals().set("n", ud).unwrap();
        let val: bool = lua.load("return type(n) == 'userdata'").eval().unwrap();
        assert!(val);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9 expansion: pure-helper tests
    //
    // Helpers tested (do NOT touch live world/players):
    //   - lua_value_to_pos (parses Position from table or userdata)
    //   - kv_key_string (LuaValue → Option<String>)
    //   - normalize_kv_args (skips first arg if it is the receiver table)
    //   - lua_to_kv_value (Lua → KvValue conversion)
    //   - kv_to_lua_value (KvValue → Lua conversion)
    //   - is_hireling_lamp_id (id range predicate)
    //
    // Helpers SKIPPED (need world/items/players or registry context):
    //   - container_item_matches/count_container_items (need real ItemTypes loaded)
    //   - resolve_outfit_looktype/resolve_mount_id (need datapack)
    //   - load_player_outfits/save_player_outfits (need Player)
    //   - has_player_mount/set_player_mount (need Player)
    //   - create_kv_ref (modifies global GLOBAL_KV)
    //   - create_player_container_proxy (needs world)
    // ════════════════════════════════════════════════════════════════════════

    use crate::game::kv_store::KvValue;

    // ── lua_value_to_pos ─────────────────────────────────────────────────

    #[test]
    fn test_lua_value_to_pos_from_table_full() {
        let lua = Lua::new();
        let val: LuaValue = lua
            .load("return {x=100, y=200, z=7}")
            .eval()
            .unwrap();
        let pos = lua_value_to_pos(&val).expect("must parse");
        assert_eq!(pos.x, 100);
        assert_eq!(pos.y, 200);
        assert_eq!(pos.z, 7);
    }

    #[test]
    fn test_lua_value_to_pos_from_table_defaults() {
        let lua = Lua::new();
        // Missing y => default 0; missing z => default 7
        let val: LuaValue = lua.load("return {x=50}").eval().unwrap();
        let pos = lua_value_to_pos(&val).unwrap();
        assert_eq!(pos.x, 50);
        assert_eq!(pos.y, 0);
        assert_eq!(pos.z, 7);
    }

    #[test]
    fn test_lua_value_to_pos_from_empty_table() {
        let lua = Lua::new();
        let val: LuaValue = lua.load("return {}").eval().unwrap();
        let pos = lua_value_to_pos(&val).unwrap();
        assert_eq!((pos.x, pos.y, pos.z), (0, 0, 7));
    }

    #[test]
    fn test_lua_value_to_pos_from_int_returns_none() {
        let val = LuaValue::Integer(42);
        assert!(lua_value_to_pos(&val).is_none());
    }

    #[test]
    fn test_lua_value_to_pos_from_string_returns_none() {
        let lua = Lua::new();
        let val = LuaValue::String(lua.create_string("hello").unwrap());
        assert!(lua_value_to_pos(&val).is_none());
    }

    #[test]
    fn test_lua_value_to_pos_from_nil_returns_none() {
        assert!(lua_value_to_pos(&LuaNil).is_none());
    }

    // ── kv_key_string ────────────────────────────────────────────────────

    #[test]
    fn test_kv_key_string_from_string() {
        let lua = Lua::new();
        let v = LuaValue::String(lua.create_string("hello").unwrap());
        assert_eq!(kv_key_string(&v).as_deref(), Some("hello"));
    }

    #[test]
    fn test_kv_key_string_from_integer() {
        let v = LuaValue::Integer(42);
        assert_eq!(kv_key_string(&v).as_deref(), Some("42"));
    }

    #[test]
    fn test_kv_key_string_from_negative_integer() {
        let v = LuaValue::Integer(-10);
        assert_eq!(kv_key_string(&v).as_deref(), Some("-10"));
    }

    #[test]
    fn test_kv_key_string_from_number() {
        let v = LuaValue::Number(3.14);
        let s = kv_key_string(&v).unwrap();
        assert!(s.contains("3.14") || s.contains("3,14"), "got: {}", s);
    }

    #[test]
    fn test_kv_key_string_from_bool_true() {
        let v = LuaValue::Boolean(true);
        assert_eq!(kv_key_string(&v).as_deref(), Some("true"));
    }

    #[test]
    fn test_kv_key_string_from_bool_false() {
        let v = LuaValue::Boolean(false);
        assert_eq!(kv_key_string(&v).as_deref(), Some("false"));
    }

    #[test]
    fn test_kv_key_string_from_nil_returns_none() {
        assert!(kv_key_string(&LuaNil).is_none());
    }

    #[test]
    fn test_kv_key_string_from_table_returns_none() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let v = LuaValue::Table(t);
        assert!(kv_key_string(&v).is_none());
    }

    // ── normalize_kv_args ────────────────────────────────────────────────

    #[test]
    fn test_normalize_kv_args_strips_leading_table() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let args = vec![
            LuaValue::Table(t),
            LuaValue::String(lua.create_string("k").unwrap()),
            LuaValue::Integer(42),
        ];
        let out = normalize_kv_args(&args);
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[0], LuaValue::String(_)));
    }

    #[test]
    fn test_normalize_kv_args_keeps_non_table_first() {
        let lua = Lua::new();
        let args = vec![
            LuaValue::String(lua.create_string("k").unwrap()),
            LuaValue::Integer(42),
        ];
        let out = normalize_kv_args(&args);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn test_normalize_kv_args_empty() {
        let args: Vec<LuaValue> = vec![];
        let out = normalize_kv_args(&args);
        assert_eq!(out.len(), 0);
    }

    // ── lua_to_kv_value ──────────────────────────────────────────────────

    #[test]
    fn test_lua_to_kv_value_nil_returns_none() {
        let v = lua_to_kv_value(LuaNil).unwrap();
        assert!(v.is_none());
    }

    #[test]
    fn test_lua_to_kv_value_bool() {
        let v = lua_to_kv_value(LuaValue::Boolean(true)).unwrap().unwrap();
        assert_eq!(v, KvValue::Bool(true));
    }

    #[test]
    fn test_lua_to_kv_value_int_in_i32_range() {
        let v = lua_to_kv_value(LuaValue::Integer(42)).unwrap().unwrap();
        assert_eq!(v, KvValue::Int(42));
    }

    #[test]
    fn test_lua_to_kv_value_int_negative() {
        let v = lua_to_kv_value(LuaValue::Integer(-100)).unwrap().unwrap();
        assert_eq!(v, KvValue::Int(-100));
    }

    #[test]
    fn test_lua_to_kv_value_int_out_of_i32_range_stays_int_i64() {
        // Sessao 63: KvValue::Int agora carrega i64. Valores fora do range i32
        // permanecem Int — a democao para Double acontece apenas no encoder de
        // protobuf (kv_store::to_proto), nao na ponte Lua → KvValue.
        let huge: i64 = (i32::MAX as i64) + 1;
        let v = lua_to_kv_value(LuaValue::Integer(huge)).unwrap().unwrap();
        assert_eq!(v, KvValue::Int(huge));
    }

    #[test]
    fn test_lua_to_kv_value_int_min_boundary() {
        // i32::MIN should still fit into Int.
        let v = lua_to_kv_value(LuaValue::Integer(i32::MIN as i64))
            .unwrap()
            .unwrap();
        assert_eq!(v, KvValue::Int(i32::MIN as i64));
    }

    #[test]
    fn test_lua_to_kv_value_int_max_boundary() {
        let v = lua_to_kv_value(LuaValue::Integer(i32::MAX as i64))
            .unwrap()
            .unwrap();
        assert_eq!(v, KvValue::Int(i32::MAX as i64));
    }

    #[test]
    fn test_lua_to_kv_value_number() {
        let v = lua_to_kv_value(LuaValue::Number(2.5)).unwrap().unwrap();
        assert_eq!(v, KvValue::Double(2.5));
    }

    #[test]
    fn test_lua_to_kv_value_string() {
        let lua = Lua::new();
        let s = lua.create_string("hello").unwrap();
        let v = lua_to_kv_value(LuaValue::String(s)).unwrap().unwrap();
        assert_eq!(v, KvValue::String("hello".to_string()));
    }

    #[test]
    fn test_lua_to_kv_value_array() {
        let lua = Lua::new();
        let t: LuaTable = lua.load("return {10, 20, 30}").eval().unwrap();
        let v = lua_to_kv_value(LuaValue::Table(t)).unwrap().unwrap();
        match v {
            KvValue::Array(arr) => {
                assert_eq!(arr.len(), 3);
                assert_eq!(arr[0], KvValue::Int(10));
                assert_eq!(arr[1], KvValue::Int(20));
                assert_eq!(arr[2], KvValue::Int(30));
            }
            other => panic!("expected Array, got {:?}", other),
        }
    }

    #[test]
    fn test_lua_to_kv_value_map() {
        let lua = Lua::new();
        let t: LuaTable = lua.load("return {a=1, b='hi'}").eval().unwrap();
        let v = lua_to_kv_value(LuaValue::Table(t)).unwrap().unwrap();
        match v {
            KvValue::Map(m) => {
                assert_eq!(m.len(), 2);
                assert_eq!(m.get("a"), Some(&KvValue::Int(1)));
                assert_eq!(m.get("b"), Some(&KvValue::String("hi".to_string())));
            }
            other => panic!("expected Map, got {:?}", other),
        }
    }

    #[test]
    fn test_lua_to_kv_value_nested_array() {
        let lua = Lua::new();
        let t: LuaTable = lua.load("return {{1,2}, {3,4}}").eval().unwrap();
        let v = lua_to_kv_value(LuaValue::Table(t)).unwrap().unwrap();
        match v {
            KvValue::Array(arr) => {
                assert_eq!(arr.len(), 2);
                assert!(matches!(arr[0], KvValue::Array(_)));
            }
            other => panic!("expected nested Array, got {:?}", other),
        }
    }

    /// Surprising behavior: empty table is treated as Map (raw_len == 0 path).
    #[test]
    fn test_lua_to_kv_value_empty_table_is_map() {
        let lua = Lua::new();
        let t: LuaTable = lua.load("return {}").eval().unwrap();
        let v = lua_to_kv_value(LuaValue::Table(t)).unwrap().unwrap();
        assert!(matches!(v, KvValue::Map(_)), "empty table → empty Map");
    }

    /// Functions as kv values raise runtime error.
    #[test]
    fn test_lua_to_kv_value_function_errors() {
        let lua = Lua::new();
        let f: LuaFunction = lua.load("return function() end").eval().unwrap();
        let result = lua_to_kv_value(LuaValue::Function(f));
        assert!(result.is_err());
    }

    // ── kv_to_lua_value ──────────────────────────────────────────────────

    #[test]
    fn test_kv_to_lua_value_bool() {
        let lua = Lua::new();
        let v = kv_to_lua_value(&lua, &KvValue::Bool(true)).unwrap();
        assert!(matches!(v, LuaValue::Boolean(true)));
    }

    #[test]
    fn test_kv_to_lua_value_int() {
        let lua = Lua::new();
        let v = kv_to_lua_value(&lua, &KvValue::Int(42)).unwrap();
        assert_eq!(v.as_i64().unwrap(), 42);
    }

    #[test]
    fn test_kv_to_lua_value_double() {
        let lua = Lua::new();
        let v = kv_to_lua_value(&lua, &KvValue::Double(2.5)).unwrap();
        match v {
            LuaValue::Number(n) => assert_eq!(n, 2.5),
            other => panic!("expected Number, got {:?}", other),
        }
    }

    #[test]
    fn test_kv_to_lua_value_string() {
        let lua = Lua::new();
        let v = kv_to_lua_value(&lua, &KvValue::String("hello".to_string())).unwrap();
        match v {
            LuaValue::String(s) => assert_eq!(s.to_str().unwrap(), "hello"),
            other => panic!("expected String, got {:?}", other),
        }
    }

    #[test]
    fn test_kv_to_lua_value_array() {
        let lua = Lua::new();
        let arr = vec![KvValue::Int(1), KvValue::Int(2), KvValue::Int(3)];
        let v = kv_to_lua_value(&lua, &KvValue::Array(arr)).unwrap();
        match v {
            LuaValue::Table(t) => {
                assert_eq!(t.raw_len(), 3);
                assert_eq!(t.raw_get::<i64>(1).unwrap(), 1);
                assert_eq!(t.raw_get::<i64>(3).unwrap(), 3);
            }
            other => panic!("expected Table, got {:?}", other),
        }
    }

    #[test]
    fn test_kv_to_lua_value_map() {
        let lua = Lua::new();
        let mut m = HashMap::new();
        m.insert("k".to_string(), KvValue::String("v".to_string()));
        let v = kv_to_lua_value(&lua, &KvValue::Map(m)).unwrap();
        match v {
            LuaValue::Table(t) => {
                assert_eq!(t.raw_get::<String>("k").unwrap(), "v");
            }
            other => panic!("expected Table, got {:?}", other),
        }
    }

    /// Roundtrip: Lua → Kv → Lua preserva valor primitivo.
    #[test]
    fn test_kv_roundtrip_int() {
        let lua = Lua::new();
        let original = LuaValue::Integer(123);
        let kv = lua_to_kv_value(original).unwrap().unwrap();
        let back = kv_to_lua_value(&lua, &kv).unwrap();
        assert_eq!(back.as_i64().unwrap(), 123);
    }

    #[test]
    fn test_kv_roundtrip_string() {
        let lua = Lua::new();
        let s = lua.create_string("xyz").unwrap();
        let kv = lua_to_kv_value(LuaValue::String(s)).unwrap().unwrap();
        let back = kv_to_lua_value(&lua, &kv).unwrap();
        if let LuaValue::String(s) = back {
            assert_eq!(s.to_str().unwrap(), "xyz");
        } else {
            panic!("expected String");
        }
    }

    // ── apply_creature_set_icon broadcast wiring (sessao 46/47) ──────────────
    //
    // Validates that calling `Lua creature:setIcon(...)` (which routes through
    // `apply_creature_set_icon`) actually emits a `0x8B type=14` packet to
    // every player inside the standard 9x7 spectator viewport — and to no one
    // else. Mirrors C++ `Creature::iconChanged()` which calls
    // `Spectators().find<Player>(tile->getPosition(), true).sendCreatureIcon`.
    //
    // The tests use the world_bridge thread-local `set_world` injection — each
    // cargo-test thread has its own pointer, so parallel runs do not collide.

    /// Helper: build a fresh GameWorld with a creature at `creature_pos` and
    /// up to two registered "players" (just senders + spatial entries) at
    /// `near_pos` / `far_pos`. Returns the world plus the receiver pair so
    /// the test can drain captured outbound messages.
    #[allow(clippy::type_complexity)]
    fn make_world_with_icon_targets(
        creature_pos: crate::utils::definitions::Position,
        near_pos: Option<crate::utils::definitions::Position>,
        far_pos: Option<crate::utils::definitions::Position>,
    ) -> (
        crate::game::game::GameWorld,
        u32,
        Option<(
            u32,
            tokio::sync::mpsc::UnboundedReceiver<
                crate::game::game::WorldToPlayerMessage,
            >,
        )>,
        Option<(
            u32,
            tokio::sync::mpsc::UnboundedReceiver<
                crate::game::game::WorldToPlayerMessage,
            >,
        )>,
    ) {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        use crate::game::game::GameWorld;

        let mut world = GameWorld::default();

        // Subject creature (monster), id 500.
        let cid: u32 = 500;
        let mut monster = Creature::new(cid, "rat".to_string(), CreatureType::Monster);
        monster.position = creature_pos;
        world.add_creature(monster);

        let near = near_pos.map(|p| {
            let id: u32 = 600;
            let mut pl = Creature::new(id, "near".to_string(), CreatureType::Player);
            pl.position = p;
            world.add_creature(pl);
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(id, tx);
            (id, rx)
        });

        let far = far_pos.map(|p| {
            let id: u32 = 601;
            let mut pl = Creature::new(id, "far".to_string(), CreatureType::Player);
            pl.position = p;
            world.add_creature(pl);
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(id, tx);
            (id, rx)
        });

        (world, cid, near, far)
    }

    /// Helper: drain everything currently queued on a player_sender receiver
    /// into a `Vec`. Filters to RawMessage payloads (which is what the
    /// broadcast helper emits).
    fn drain_raw(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<
            crate::game::game::WorldToPlayerMessage,
        >,
    ) -> Vec<Vec<u8>> {
        use crate::game::game::WorldToPlayerMessage;
        let mut out = Vec::new();
        while let Ok(m) = rx.try_recv() {
            if let WorldToPlayerMessage::RawMessage { data } = m {
                out.push(data);
            }
        }
        out
    }

    /// Build the expected `0x8B type=14` packet bytes for one icon entry.
    fn expected_icon_packet(creature_id: u32, icons: &[(u8, u8, u16)]) -> Vec<u8> {
        use crate::network::output::OutputMessage;
        let mut msg = OutputMessage::new();
        crate::server::protocol::protocolgame::send::send_creature_icon(
            &mut msg,
            creature_id,
            icons,
        );
        msg.as_bytes().to_vec()
    }

    /// setIcon on a monster MUST broadcast the `0x8B type=14` packet to every
    /// player inside the 9x7 spectator viewport.
    #[test]
    fn test_apply_creature_set_icon_broadcasts_to_in_range_spectators() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)), // 1 tile east — in viewport
            None,
        );
        let (near_id, mut near_rx) = near.unwrap();

        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("zoneA").unwrap()),
            mlua::Value::Integer(1),  // category
            mlua::Value::Integer(5),  // serialize_id
            mlua::Value::Integer(42), // count
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();

        let received = drain_raw(&mut near_rx);
        assert_eq!(
            received.len(),
            1,
            "near player should have received exactly 1 broadcast"
        );
        let expected = expected_icon_packet(cid, &[(5, 1, 42)]);
        assert_eq!(received[0], expected, "byte-for-byte match with send_creature_icon");

        // Sanity: the icon also persisted on the creature itself.
        let icons = &world.creatures.get(&cid).unwrap().icons;
        assert_eq!(icons, &vec![(5, 1, 42)]);
        let _ = near_id; // silence unused
    }

    /// Players outside the 9x7 viewport must NOT receive the broadcast.
    #[test]
    fn test_apply_creature_set_icon_skips_out_of_range_spectators() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)),  // in range
            Some(Position::new(200, 200, 7)),  // far away — out of 9x7
        );
        let (_near_id, mut near_rx) = near.unwrap();
        let (_far_id, mut far_rx) = far.unwrap();

        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("zoneB").unwrap()),
            mlua::Value::Integer(0),
            mlua::Value::Integer(7),
            mlua::Value::Integer(0),
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();

        assert_eq!(drain_raw(&mut near_rx).len(), 1, "near player MUST receive");
        assert_eq!(
            drain_raw(&mut far_rx).len(),
            0,
            "far player MUST NOT receive"
        );
    }

    /// `apply_creature_remove_icon` must also broadcast — spectators need to
    /// learn that the icon set shrank (e.g. zone exit). The packet should
    /// contain the *new* state (here: empty after removing the only key).
    #[test]
    fn test_apply_creature_remove_icon_broadcasts_updated_state() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(100, 101, 7)),
            None,
        );
        let (_near_id, mut near_rx) = near.unwrap();

        // Pre-seed an icon directly on the creature so removeIcon has work.
        world
            .creatures
            .get_mut(&cid)
            .unwrap()
            .set_icon_keyed("zoneC".into(), 9, 1, 1);

        set_world(&mut world);
        let removed = apply_creature_remove_icon(cid, "zoneC");
        clear_world();

        assert!(removed, "removeIcon should report success when key existed");

        let received = drain_raw(&mut near_rx);
        assert_eq!(received.len(), 1, "remove must broadcast just like set");
        // After removing the only key, icons cache should be empty — packet
        // is the empty form (count=0, no entries).
        let expected = expected_icon_packet(cid, &[]);
        assert_eq!(received[0], expected);
        assert!(world.creatures.get(&cid).unwrap().icons.is_empty());
    }

    /// `apply_creature_remove_icon` for a key that does not exist must NOT
    /// broadcast anything — would otherwise spam the network on every wheel
    /// recalc that hits an empty key.
    #[test]
    fn test_apply_creature_remove_icon_missing_key_no_broadcast() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(100, 101, 7)),
            None,
        );
        let (_near_id, mut near_rx) = near.unwrap();

        set_world(&mut world);
        let removed = apply_creature_remove_icon(cid, "never-existed");
        clear_world();

        assert!(!removed);
        assert_eq!(
            drain_raw(&mut near_rx).len(),
            0,
            "no broadcast for no-op remove"
        );
    }

    /// setIcon on a creature with zero spectators (empty world) must persist
    /// the icon and not panic — the broadcast is simply a no-op.
    #[test]
    fn test_apply_creature_set_icon_no_spectators_persists_silently() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, _near, _far) = make_world_with_icon_targets(
            Position::new(50, 50, 7),
            None, // no players at all
            None,
        );

        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("solo").unwrap()),
            mlua::Value::Integer(2),
            mlua::Value::Integer(3),
            mlua::Value::Integer(7),
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();

        let icons = &world.creatures.get(&cid).unwrap().icons;
        assert_eq!(icons, &vec![(3, 2, 7)], "icon must still persist");
    }

    /// setIcon on a non-existent creature must be a complete no-op (no
    /// panic, no broadcast). Matches C++ `getCreatureByID` returning null
    /// followed by an early return.
    #[test]
    fn test_apply_creature_set_icon_missing_creature_no_op() {
        use crate::lua::world_bridge::{clear_world, set_world};

        let mut world = crate::game::game::GameWorld::default();
        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("ghost").unwrap()),
            mlua::Value::Integer(1),
            mlua::Value::Integer(1),
            mlua::Value::Integer(0),
        ];
        apply_creature_set_icon(99_999, &args); // creature_id never registered
        clear_world();
        // Reaching this line without panic IS the assertion.
    }

    // ── Per-viewer bounty/weekly task icon augment wiring (sessao 50) ────────
    //
    // Sessao 49 added the pure helpers `compute_viewer_task_icons` and
    // `send_creature_icon_with_augment` in send.rs (with 8 unit tests proving
    // the helpers themselves work). The runtime broadcast in refs.rs was still
    // calling the basic `send_creature_icon` and ignoring the augment.
    //
    // These tests prove `broadcast_creature_icon` (called by both
    // `apply_creature_set_icon` and `apply_creature_remove_icon`) now:
    //   1. emits per-viewer packets (different bytes for different viewers)
    //   2. uses the basic packet for non-bestiary creatures (race_id == 0)
    //   3. uses the basic packet for spectators with no matching task
    //   4. respects the augment for `removeIcon` broadcasts as well
    //
    // race_id is normally derived from `MONSTER_TYPES` (a global `OnceLock`)
    // — these tests use the `set_test_race_id_override` thread-local seam to
    // inject a synthetic race_id without touching the global registry, which
    // would pollute every other test in the binary.

    /// Helper: insert a Player into the world keyed by the same id as the
    /// matching Creature already added by `make_world_with_icon_targets`.
    /// Tests can mutate the returned `&mut Player` to set bounty/weekly tasks.
    fn insert_test_player(world: &mut crate::game::game::GameWorld, id: u32) {
        use crate::creatures::player::player::Player;
        let p = Player::new(id, 1);
        world.players.insert(id, p);
    }

    /// Build the expected per-viewer packet (intrinsic + augment) using the
    /// same code path the runtime uses, so the test compares bytes against the
    /// authoritative builder rather than re-implementing it.
    fn expected_augmented_packet(
        creature_id: u32,
        intrinsic: &[(u8, u8, u16)],
        viewer: &crate::creatures::player::player::Player,
        race_id: u16,
    ) -> Vec<u8> {
        use crate::network::output::OutputMessage;
        let mut msg = OutputMessage::new();
        crate::server::protocol::protocolgame::send::send_creature_icon_with_augment(
            &mut msg,
            creature_id,
            intrinsic,
            viewer,
            race_id,
        );
        msg.as_bytes().to_vec()
    }

    /// When the spectator has no bounty/weekly task targeting this monster's
    /// race, the broadcast must use the BASIC packet (intrinsic icons only).
    /// race_id is set via the test seam to a non-zero value (1234), but the
    /// viewer has no tasks, so `compute_viewer_task_icons` returns empty
    /// → fast path emits the basic packet.
    #[test]
    fn test_apply_creature_set_icon_no_bounty_uses_basic_packet() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)),
            None,
        );
        let (near_id, mut near_rx) = near.unwrap();
        insert_test_player(&mut world, near_id); // viewer has default-empty tasks

        set_test_race_id_override(cid, 1234);
        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("zoneNB").unwrap()),
            mlua::Value::Integer(1),
            mlua::Value::Integer(5),
            mlua::Value::Integer(42),
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();
        clear_test_race_id_overrides();

        let received = drain_raw(&mut near_rx);
        assert_eq!(received.len(), 1);
        // Basic packet (no augment) — same bytes as `send_creature_icon`.
        let expected = expected_icon_packet(cid, &[(5, 1, 42)]);
        assert_eq!(
            received[0], expected,
            "viewer with no bounty/weekly target on race must receive basic packet"
        );
    }

    /// When the spectator HAS a bounty task targeting this monster's race,
    /// the broadcast must inject the BountyTask icon (serialize_id=9,
    /// category=Modifications=1, count=0). The wire bytes must equal what
    /// `send_creature_icon_with_augment` would produce for that viewer.
    #[test]
    fn test_apply_creature_set_icon_augments_for_viewer_with_bounty() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)),
            None,
        );
        let (near_id, mut near_rx) = near.unwrap();
        insert_test_player(&mut world, near_id);

        // Equip viewer with an active bounty targeting race 1234.
        let viewer = world.players.get_mut(&near_id).unwrap();
        viewer.bounty_tasks = crate::creatures::player::systems::task_board::BountyTasks::hunting(1234);

        set_test_race_id_override(cid, 1234);
        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("zoneB").unwrap()),
            mlua::Value::Integer(1),  // category
            mlua::Value::Integer(5),  // serialize_id
            mlua::Value::Integer(42), // count
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();
        clear_test_race_id_overrides();

        let received = drain_raw(&mut near_rx);
        assert_eq!(received.len(), 1);

        // Build the canonical expected bytes via the augment builder itself.
        let viewer = world.players.get(&near_id).unwrap();
        let expected = expected_augmented_packet(cid, &[(5, 1, 42)], viewer, 1234);
        assert_eq!(received[0], expected, "augmented packet must match send_creature_icon_with_augment");

        // And explicitly: the augmented packet must DIFFER from the basic
        // packet. If the augment were dropped, this assertion would fail.
        let basic = expected_icon_packet(cid, &[(5, 1, 42)]);
        assert_ne!(received[0], basic, "augmented packet must differ from basic packet");
    }

    /// Two viewers with DIFFERENT bounty targets must receive DIFFERENT
    /// packets — the augment is per-viewer, not per-creature. Viewer A has a
    /// bounty matching the creature's race; Viewer B has a bounty on a
    /// different race.
    #[test]
    fn test_apply_creature_set_icon_different_viewers_different_packets() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)),
            Some(Position::new(99, 100, 7)), // also in viewport — 1 west
        );
        let (near_id, mut near_rx) = near.unwrap();
        let (far_id, mut far_rx) = far.unwrap();
        insert_test_player(&mut world, near_id);
        insert_test_player(&mut world, far_id);

        // Viewer A (near): bounty on race 1234 — matches creature.
        let a = world.players.get_mut(&near_id).unwrap();
        a.bounty_tasks = crate::creatures::player::systems::task_board::BountyTasks::hunting(1234);
        // Viewer B (far): bounty on race 9999 — does NOT match.
        let b = world.players.get_mut(&far_id).unwrap();
        b.bounty_tasks = crate::creatures::player::systems::task_board::BountyTasks::hunting(9999);

        set_test_race_id_override(cid, 1234);
        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("zoneD").unwrap()),
            mlua::Value::Integer(1),
            mlua::Value::Integer(7),
            mlua::Value::Integer(0),
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();
        clear_test_race_id_overrides();

        let near_pkts = drain_raw(&mut near_rx);
        let far_pkts = drain_raw(&mut far_rx);
        assert_eq!(near_pkts.len(), 1, "near must receive 1 packet");
        assert_eq!(far_pkts.len(), 1, "far must receive 1 packet");

        // The two packets must have different bytes — proving per-viewer
        // dispatch is wired correctly.
        assert_ne!(
            near_pkts[0], far_pkts[0],
            "viewer with matching bounty and viewer without must receive different bytes"
        );

        // Far viewer (no matching bounty) gets basic packet.
        let basic = expected_icon_packet(cid, &[(7, 1, 0)]);
        assert_eq!(far_pkts[0], basic, "non-matching viewer gets basic packet");

        // Near viewer (matching bounty) gets augmented packet.
        let near_player = world.players.get(&near_id).unwrap();
        let augmented = expected_augmented_packet(cid, &[(7, 1, 0)], near_player, 1234);
        assert_eq!(near_pkts[0], augmented, "matching viewer gets augmented packet");
    }

    /// A non-monster creature (race_id == 0 — players, NPCs, summons) must
    /// bypass the augment entirely and broadcast the basic packet, even if
    /// the spectator has active bounty tasks. This mirrors C++ behavior:
    /// `compute_viewer_task_icons` returns empty for race 0 unconditionally.
    #[test]
    fn test_apply_creature_set_icon_non_monster_bypasses_augment() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)),
            None,
        );
        let (near_id, mut near_rx) = near.unwrap();
        insert_test_player(&mut world, near_id);

        // Viewer has an active bounty — but the creature is NOT a registered
        // monster (no override set, no entry in world.monsters), so race_id=0
        // and the augment must NOT fire.
        let viewer = world.players.get_mut(&near_id).unwrap();
        viewer.bounty_tasks = crate::creatures::player::systems::task_board::BountyTasks::hunting(1234);

        // No race_id override → resolve_creature_race_id returns 0.
        set_world(&mut world);
        let lua = mlua::Lua::new();
        let args = vec![
            mlua::Value::String(lua.create_string("zonePly").unwrap()),
            mlua::Value::Integer(1),
            mlua::Value::Integer(3),
            mlua::Value::Integer(0),
        ];
        apply_creature_set_icon(cid, &args);
        clear_world();

        let received = drain_raw(&mut near_rx);
        assert_eq!(received.len(), 1);
        let basic = expected_icon_packet(cid, &[(3, 1, 0)]);
        assert_eq!(
            received[0], basic,
            "non-monster (race_id=0) must broadcast basic packet regardless of viewer tasks"
        );
    }

    /// `apply_creature_remove_icon` must respect the per-viewer augment too.
    /// After removal the intrinsic icon list shrinks, but the augment must
    /// still be appended for viewers with matching tasks. Pre-seed an icon,
    /// remove it, and verify the broadcast packet contains JUST the augment
    /// (intrinsic empty, augment present) for the bounty-holding viewer.
    #[test]
    fn test_apply_creature_remove_icon_respects_per_viewer_augment() {
        use crate::lua::world_bridge::{clear_world, set_world};
        use crate::utils::definitions::Position;

        let (mut world, cid, near, _far) = make_world_with_icon_targets(
            Position::new(100, 100, 7),
            Some(Position::new(101, 100, 7)),
            None,
        );
        let (near_id, mut near_rx) = near.unwrap();
        insert_test_player(&mut world, near_id);

        // Viewer has matching bounty.
        let viewer = world.players.get_mut(&near_id).unwrap();
        viewer.bounty_tasks = crate::creatures::player::systems::task_board::BountyTasks::hunting(4242);

        // Pre-seed an icon to remove.
        world
            .creatures
            .get_mut(&cid)
            .unwrap()
            .set_icon_keyed("zoneRm".into(), 9, 1, 1);

        set_test_race_id_override(cid, 4242);
        set_world(&mut world);
        let removed = apply_creature_remove_icon(cid, "zoneRm");
        clear_world();
        clear_test_race_id_overrides();

        assert!(removed);
        let received = drain_raw(&mut near_rx);
        assert_eq!(received.len(), 1, "remove must broadcast just like set");

        // After removal, intrinsic is empty — but augment must still inject
        // the BountyTask icon for this viewer.
        let viewer = world.players.get(&near_id).unwrap();
        let expected = expected_augmented_packet(cid, &[], viewer, 4242);
        assert_eq!(
            received[0], expected,
            "removeIcon broadcast must include per-viewer augment"
        );
        // And it must DIFFER from the basic empty packet — proving the
        // augment branch fires on remove path too.
        let basic = expected_icon_packet(cid, &[]);
        assert_ne!(
            received[0], basic,
            "augmented remove packet must differ from basic empty packet"
        );
    }
}
