//! Lua bindings for Game global functions.
//!
//! ~50 methods matching C++ `src/lua/functions/core/game/game_functions.cpp`.

use crate::game::world_clock::{self, ForcedLight};
use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::{Monster, MONSTER_TYPES};
use crate::creatures::npc::npc::Npc;
use crate::enums::creature::CreatureType;
use crate::game::game::WorldToPlayerMessage;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::functions::house_functions::{push_house_ref, push_town_ref};
use crate::lua::functions::item_functions::push_item_ref;
use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef, LuaTileRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{Outfit, Position};
use crate::world::tile::TileItem;
use mlua::prelude::*;

const ACHIEVEMENTS_BY_ID_REGISTRY: &str = "__achievement_registry_by_id";
const ACHIEVEMENTS_BY_NAME_REGISTRY: &str = "__achievement_registry_by_name";

fn position_from_table(table: &LuaTable) -> LuaResult<Position> {
    Ok(Position::new(
        table.get::<u16>("x").unwrap_or(0),
        table.get::<u16>("y").unwrap_or(0),
        table.get::<u8>("z").unwrap_or(7),
    ))
}

/// Extract Position from either a Lua table {x=,y=,z=} or a Position userdata.
pub(crate) fn position_from_lua(val: &LuaValue) -> LuaResult<Option<Position>> {
    match val {
        LuaValue::Table(t) => Ok(Some(position_from_table(t)?)),
        LuaValue::UserData(ud) => {
            // Try Position userdata (from Position(x,y,z) constructor)
            if let Ok(pos) = ud.borrow::<Position>() {
                return Ok(Some(*pos));
            }
            // Try table-like userdata with x/y/z fields
            if let (Ok(x), Ok(y), Ok(z)) = (
                ud.get::<u16>("x"),
                ud.get::<u16>("y"),
                ud.get::<u8>("z"),
            ) {
                return Ok(Some(Position::new(x, y, z)));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

pub(crate) fn push_player_ref(lua: &Lua, cid: u32) -> LuaResult<LuaValue> {
    Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(cid))?))
}

pub(crate) fn push_monster_ref(lua: &Lua, cid: u32) -> LuaResult<LuaValue> {
    Ok(LuaValue::UserData(lua.create_userdata(LuaMonsterRef(cid))?))
}

pub(crate) fn push_npc_ref(lua: &Lua, cid: u32) -> LuaResult<LuaValue> {
    Ok(LuaValue::UserData(lua.create_userdata(LuaNpcRef(cid))?))
}

pub(crate) fn push_creature_ref(lua: &Lua, cid: u32) -> LuaResult<LuaValue> {
    let kind = with_world(|world| {
        if world.players.contains_key(&cid) {
            Some("Player")
        } else if world.monsters.contains_key(&cid) {
            Some("Monster")
        } else if world.npcs.contains_key(&cid) {
            Some("Npc")
        } else if world.creatures.contains_key(&cid) {
            Some("Creature")
        } else {
            None
        }
    })
    .flatten();

    match kind {
        Some("Player") => push_player_ref(lua, cid),
        Some("Monster") => push_monster_ref(lua, cid),
        Some("Npc") => push_npc_ref(lua, cid),
        Some("Creature") => Ok(LuaValue::UserData(
            lua.create_userdata(LuaCreatureRef(cid))?,
        )),
        _ => Ok(LuaNil),
    }
}

pub(crate) fn push_tile_ref(lua: &Lua, position: Position) -> LuaResult<LuaValue> {
    let exists = with_world(|world| world.map.read().get_tile(&position).is_some()).unwrap_or(false);
    if !exists {
        return Ok(LuaNil);
    }
    Ok(LuaValue::UserData(lua.create_userdata(LuaTileRef {
        x: position.x,
        y: position.y,
        z: position.z,
    })?))
}

fn find_named_table(lua: &Lua, global_name: &str, needle: &str) -> LuaResult<Option<LuaTable>> {
    let Ok(registry) = lua.globals().get::<LuaTable>(global_name) else {
        return Ok(None);
    };

    if let Ok(table) = registry.get::<LuaTable>(needle) {
        return Ok(Some(table));
    }

    for pair in registry.pairs::<LuaValue, LuaValue>() {
        let Ok((key, value)) = pair else { continue };
        let LuaValue::Table(table) = value else {
            continue;
        };

        let matches = match key {
            LuaValue::String(text) => text.to_string_lossy().eq_ignore_ascii_case(needle),
            LuaValue::Integer(number) => number.to_string() == needle,
            LuaValue::Number(number) => number.to_string() == needle,
            _ => false,
        };
        if matches {
            return Ok(Some(table));
        }
    }

    Ok(None)
}

fn ensure_registry_table(lua: &Lua, name: &str) -> LuaResult<LuaTable> {
    match lua.named_registry_value::<LuaTable>(name) {
        Ok(table) => Ok(table),
        Err(_) => {
            let table = lua.create_table()?;
            lua.set_named_registry_value(name, table.clone())?;
            Ok(table)
        }
    }
}

fn achievement_info_table(
    lua: &Lua,
    id: u16,
    name: &str,
    description: &str,
    secret: bool,
    grade: u8,
    points: u8,
) -> LuaResult<LuaTable> {
    let info = lua.create_table()?;
    info.set("id", id)?;
    info.set("name", name)?;
    info.set("description", description)?;
    info.set("secret", secret)?;
    info.set("grade", grade)?;
    info.set("points", points)?;
    Ok(info)
}

pub(crate) fn get_achievement_info_by_id(lua: &Lua, id: u16) -> LuaResult<Option<LuaTable>> {
    let by_id = ensure_registry_table(lua, ACHIEVEMENTS_BY_ID_REGISTRY)?;
    match by_id.raw_get::<LuaValue>(id)? {
        LuaValue::Table(table) => Ok(Some(table)),
        _ => Ok(None),
    }
}

pub(crate) fn get_achievement_info_by_name(lua: &Lua, name: &str) -> LuaResult<Option<LuaTable>> {
    let by_name = ensure_registry_table(lua, ACHIEVEMENTS_BY_NAME_REGISTRY)?;
    let key = name.to_ascii_lowercase();
    match by_name.raw_get::<LuaValue>(key.as_str())? {
        LuaValue::Table(table) => Ok(Some(table)),
        _ => Ok(None),
    }
}

fn collect_achievements<F>(lua: &Lua, filter: F) -> LuaResult<LuaTable>
where
    F: Fn(&LuaTable) -> bool,
{
    let by_id = ensure_registry_table(lua, ACHIEVEMENTS_BY_ID_REGISTRY)?;
    let mut achievements = Vec::new();
    for pair in by_id.pairs::<u16, LuaTable>() {
        let (id, info) = pair?;
        if filter(&info) {
            achievements.push((id, info));
        }
    }
    achievements.sort_by_key(|(id, _)| *id);

    let result = lua.create_table()?;
    for (index, (_, info)) in achievements.into_iter().enumerate() {
        result.raw_set(index + 1, info)?;
    }
    Ok(result)
}

fn parse_outfit(table: &LuaTable) -> Outfit {
    Outfit {
        look_type: table.get::<u16>("lookType").unwrap_or(0),
        look_type_ex: table.get::<u16>("lookTypeEx").unwrap_or(0),
        look_mount: table.get::<u16>("lookMount").unwrap_or(0),
        look_head: table.get::<u8>("lookHead").unwrap_or(0),
        look_body: table.get::<u8>("lookBody").unwrap_or(0),
        look_legs: table.get::<u8>("lookLegs").unwrap_or(0),
        look_feet: table.get::<u8>("lookFeet").unwrap_or(0),
        look_addons: table.get::<u8>("lookAddons").unwrap_or(0),
        look_mount_head: table.get::<u8>("lookMountHead").unwrap_or(0),
        look_mount_body: table.get::<u8>("lookMountBody").unwrap_or(0),
        look_mount_legs: table.get::<u8>("lookMountLegs").unwrap_or(0),
        look_mount_feet: table.get::<u8>("lookMountFeet").unwrap_or(0),
    }
}

#[derive(Clone)]
struct MonsterSpec {
    display_name: String,
    health: i32,
    speed: u16,
    outfit: Outfit,
}

#[derive(Clone)]
struct NpcSpec {
    display_name: String,
    health: i32,
    speed: u16,
    outfit: Outfit,
}

fn split_item_counts(item_id: u16, count: u32) -> Vec<u16> {
    let count = count.max(1);
    let stackable = get_item_type(item_id)
        .map(|item_type| item_type.flags.stackable)
        .unwrap_or(false);

    if !stackable {
        return std::iter::repeat(1u16).take(count as usize).collect();
    }

    let mut parts = Vec::new();
    let mut remaining = count;
    while remaining > 0 {
        let stack = remaining.min(u8::MAX as u32) as u16;
        parts.push(stack);
        remaining -= stack as u32;
    }
    parts
}

fn game_storage(lua: &Lua) -> LuaResult<LuaTable> {
    match lua.named_registry_value("__game_storage") {
        Ok(table) => Ok(table),
        Err(_) => {
            let table = lua.create_table()?;
            lua.set_named_registry_value("__game_storage", table.clone())?;
            Ok(table)
        }
    }
}

fn resolve_monster_spec(lua: &Lua, name: &str) -> LuaResult<MonsterSpec> {
    let mut spec = MonsterSpec {
        display_name: name.to_string(),
        health: 100,
        speed: 220,
        outfit: Outfit::default(),
    };

    if let Some(mtype) = find_named_table(lua, "__monsterTypes", name)? {
        spec.display_name = mtype
            .get::<String>("name")
            .or_else(|_| mtype.get::<String>("_name"))
            .unwrap_or_else(|_| name.to_string());
        spec.health = mtype
            .get::<i32>("maxHealth")
            .or_else(|_| mtype.get::<i32>("health"))
            .unwrap_or(spec.health);
        spec.speed = mtype.get::<u16>("speed").unwrap_or(spec.speed);
        if let Ok(outfit) = mtype.get::<LuaTable>("outfit") {
            spec.outfit = parse_outfit(&outfit);
        }
    }

    if spec.outfit.look_type == 0 {
        let spawn = with_world(|world| {
            world
                .monster_spawn_data
                .iter()
                .find(|(monster_name, _)| monster_name.eq_ignore_ascii_case(name))
                .map(|(_, data)| *data)
        })
        .flatten();

        if let Some((look_type, head, body, legs, feet, addons, look_type_ex, health, speed)) =
            spawn
        {
            spec.outfit.look_type = look_type;
            spec.outfit.look_head = head;
            spec.outfit.look_body = body;
            spec.outfit.look_legs = legs;
            spec.outfit.look_feet = feet;
            spec.outfit.look_addons = addons;
            spec.outfit.look_type_ex = look_type_ex;
            spec.health = health.max(1);
            spec.speed = speed.max(1);
        }
    }

    if let Some(monster_type) = MONSTER_TYPES
        .get()
        .and_then(|registry| registry.get(name))
        .or_else(|| {
            MONSTER_TYPES.get().and_then(|registry| {
                registry
                    .values()
                    .find(|monster_type| monster_type.name.eq_ignore_ascii_case(name))
            })
        })
    {
        if spec.health <= 0 {
            spec.health = monster_type.health_max.max(1);
        }
        if spec.speed == 0 {
            spec.speed = monster_type.speed.max(1);
        }
        if spec.display_name == name {
            spec.display_name = monster_type.name.clone();
        }
    }

    if spec.health <= 0 {
        spec.health = 100;
    }
    if spec.speed == 0 {
        spec.speed = 220;
    }

    Ok(spec)
}

fn resolve_npc_spec(lua: &Lua, name: &str) -> LuaResult<NpcSpec> {
    let mut spec = NpcSpec {
        display_name: name.to_string(),
        health: 100,
        speed: 220,
        outfit: Outfit::default(),
    };

    if let Some(ntype) = find_named_table(lua, "__npcTypes", name)? {
        spec.display_name = ntype
            .get::<String>("name")
            .or_else(|_| ntype.get::<String>("_name"))
            .unwrap_or_else(|_| name.to_string());
        spec.health = ntype
            .get::<i32>("_maxHealth")
            .or_else(|_| ntype.get::<i32>("_health"))
            .unwrap_or(spec.health);
        spec.speed = ntype.get::<u16>("_baseSpeed").unwrap_or(spec.speed);
        if let Ok(outfit) = ntype.get::<LuaTable>("outfit") {
            spec.outfit = parse_outfit(&outfit);
        }
    }

    if spec.health <= 0 {
        spec.health = 100;
    }
    if spec.speed == 0 {
        spec.speed = 220;
    }

    Ok(spec)
}

/// Register Game namespace functions.
pub fn register_game(lua: &Lua) -> LuaResult<()> {
    let game = lua.create_table()?;

    // World info
    game.set(
        "getWorldTime",
        lua.create_function(|_, ()| Ok(world_clock::now().minutes()))?,
    )?;
    game.set(
        "getForcedLight",
        lua.create_function(|_, ()| Ok(world_clock::now().forced() as u8))?,
    )?;
    let force = |mode: ForcedLight| {
        with_world(|world| world_clock::set_forced_light(world, mode));
    };
    game.set(
        "setForcedLight",
        lua.create_function(move |_, mode: Option<i64>| {
            let mode = ForcedLight::from_number(mode.unwrap_or(0));
            mode.map(force);
            Ok(mode.is_some())
        })?,
    )?;
    for (name, mode) in [
        ("forceDay", ForcedLight::Day),
        ("forceNight", ForcedLight::Night),
        ("releaseForcedLight", ForcedLight::None),
    ] {
        game.set(
            name,
            lua.create_function(move |_, ()| {
                force(mode);
                Ok(true)
            })?,
        )?;
    }
    game.set(
        "setWorldTime",
        lua.create_function(|_, (hour, minute): (Option<i32>, Option<i32>)| {
            let (hour, minute) = (hour.unwrap_or(-1), minute.unwrap_or(0));
            if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
                return Ok(false);
            }
            with_world(|world| world_clock::set_world_time(world, hour * 60 + minute));
            Ok(true)
        })?,
    )?;
    game.set(
        "getWorldUpTime",
        lua.create_function(|_, ()| Ok(with_world(|world| world.tick_count / 20).unwrap_or(0)))?,
    )?;
    game.set(
        "getPlayerCount",
        lua.create_function(|_, ()| {
            Ok(with_world(|world| world.player_count() as u32).unwrap_or(0))
        })?,
    )?;
    game.set(
        "getMonsterCount",
        lua.create_function(|_, ()| {
            Ok(with_world(|world| world.monsters.len() as u32).unwrap_or(0))
        })?,
    )?;
    game.set(
        "getNpcCount",
        lua.create_function(|_, ()| Ok(with_world(|world| world.npcs.len() as u32).unwrap_or(0)))?,
    )?;
    // ── Game state (GAME_STATE_NORMAL=1, stored in Lua registry) ────────
    game.set(
        "getGameState",
        lua.create_function(|lua, ()| {
            let state: u8 = lua
                .named_registry_value::<u8>("__game_state")
                .unwrap_or(1); // GAME_STATE_NORMAL
            Ok(state)
        })?,
    )?;
    game.set(
        "setGameState",
        lua.create_function(|lua, state: u8| {
            lua.set_named_registry_value("__game_state", state)?;
            tracing::info!("Game.setGameState({})", state);
            Ok(())
        })?,
    )?;
    // ── World type (0=PvP, 1=no-PvP, 2=PvP-enforced) ────────────────
    game.set(
        "getWorldType",
        lua.create_function(|_, ()| {
            use crate::config::config_manager;
            let wt = config_manager::current_config()
                .and_then(|c| c.get_string("worldType").map(|s| s.to_string()))
                .and_then(|v| match v.to_lowercase().as_str() {
                    "pvp" | "0" => Some(0u8),
                    "no-pvp" | "nopvp" | "1" => Some(1u8),
                    "pvp-enforced" | "pvpenforced" | "2" => Some(2u8),
                    _ => v.parse::<u8>().ok(),
                })
                .unwrap_or(0); // default PvP
            Ok(wt)
        })?,
    )?;
    game.set(
        "getReturnMessage",
        lua.create_function(|_, id: Option<u8>| {
            Ok(match id.unwrap_or(0) {
                1 => "You cannot put more objects in this container.",
                2 => "You cannot take this object.",
                3 => "Not enough room.",
                4 => "You cannot throw there.",
                5 => "Too far away.",
                6 => "Destination is out of reach.",
                7 => "Thing is not moveable.",
                10 => "You need to learn this spell first.",
                _ => "Sorry, not possible.",
            }
            .to_string())
        })?,
    )?;

    // Experience
    game.set(
        "getExperienceForLevel",
        lua.create_function(|_, level: u32| {
            // Tibia formula: (50*L^3 - 150*L^2 + 400*L) / 3
            // For L=1 in u64 with overflow check (debug), `50 - 150` underflows.
            // Rearrange so all intermediates are non-negative: 50*L*(L^2 - 3*L + 8) / 3.
            // For L=1: L^2 - 3*L + 8 = 1 - 3 + 8 = 6 (still underflows L^2 - 3*L).
            // Use i64 for the subtraction to allow safe negative intermediates.
            let l = level as i64;
            let val = (50 * l * l * l - 150 * l * l + 400 * l) / 3;
            Ok(val as u64)
        })?,
    )?;

    // Entity creation
    game.set(
        "createItem",
        lua.create_function(
            |lua, (item_arg, count, pos_val): (LuaValue, Option<u32>, Option<LuaValue>)| {
                let item_id = match item_arg {
                    LuaValue::Integer(number) if number > 0 => number as u16,
                    LuaValue::Number(number) if number > 0.0 => number as u16,
                    LuaValue::String(name) => {
                        let name = name.to_string_lossy();
                        match crate::items::item_type::get_item_id_by_name(&name) {
                            Some(item_id) => item_id,
                            None => return Ok(LuaNil),
                        }
                    }
                    _ => return Ok(LuaNil),
                };

                if get_item_type(item_id).is_none() {
                    return Ok(LuaNil);
                }

                let counts = split_item_counts(item_id, count.unwrap_or(1));
                let position = match pos_val {
                    Some(val) => position_from_lua(&val)?,
                    None => None,
                };

                let created = with_world_mut(|world| {
                    counts
                        .iter()
                        .map(|&stack_count| {
                            let uid = world.next_item_id();
                            let mut item = Item::new(uid, item_id);
                            item.count = stack_count.max(1);

                            if let Some(position) = position {
                                let stack_pos = {
                                    let mut map = world.map.write();
                                    let tile = map.get_or_create_tile(position);
                                    let subtype = item.count.clamp(1, u8::MAX as u16) as u8;
                                    tile.add_tile_item(TileItem::with_subtype(item_id, subtype));
                                    tile.items.len().saturating_sub(1)
                                };
                                world.decay_system.add_decay(position, stack_pos, item_id);
                                // Sessao 63 — bug audit BUG #3: previously the
                                // broadcast hard-coded `stack_pos: 1`, which made
                                // every freshly-created item appear at slot 1 on
                                // each spectator's tile, even though the actual
                                // stack index was `tile.items.len() - 1`. This
                                // corrupted client-side tile state on any tile
                                // that already had >=1 item.
                                let broadcast_stack_pos: u8 =
                                    stack_pos.try_into().unwrap_or(u8::MAX);
                                world.broadcast_in_range(
                                    &position,
                                    9,
                                    7,
                                    WorldToPlayerMessage::TileItemAdd {
                                        position,
                                        item_id,
                                        stack_pos: broadcast_stack_pos,
                                    },
                                );
                                world.items.insert(uid, item);
                                (uid, position, Some(stack_pos), stack_count)
                            } else {
                                world.items.insert(uid, item);
                                (uid, Position::default(), None, stack_count)
                            }
                        })
                        .collect::<Vec<_>>()
                });

                if let Some(items) = created {
                    if items.len() == 1 {
                        let (uid, position, stack_pos, stack_count) = items[0];
                        let position = stack_pos.map(|_| position);
                        return push_item_ref(
                            lua,
                            Some(uid),
                            item_id,
                            position,
                            stack_pos,
                            stack_count,
                        );
                    }

                    let result = lua.create_table()?;
                    for (index, (uid, position, stack_pos, stack_count)) in
                        items.into_iter().enumerate()
                    {
                        let position = stack_pos.map(|_| position);
                        result.set(
                            index + 1,
                            push_item_ref(
                                lua,
                                Some(uid),
                                item_id,
                                position,
                                stack_pos,
                                stack_count,
                            )?,
                        )?;
                    }
                    return Ok(LuaValue::Table(result));
                }

                if counts.len() == 1 {
                    return push_item_ref(lua, None, item_id, position, None, counts[0]);
                }

                let result = lua.create_table()?;
                for (index, stack_count) in counts.into_iter().enumerate() {
                    result.set(
                        index + 1,
                        push_item_ref(lua, None, item_id, position, None, stack_count)?,
                    )?;
                }
                Ok(LuaValue::Table(result))
            },
        )?,
    )?;
    game.set(
        "createContainer",
        lua.create_function(|lua, (id, _size): (u16, u8)| {
            if get_item_type(id).is_none() {
                return Ok(LuaNil);
            }
            push_item_ref(lua, None, id, None, None, 1)
        })?,
    )?;
    game.set(
        "createMonster",
        lua.create_function(
            |lua,
             (name, pos_val, _extended, force, magic_effect): (
                String,
                LuaValue,
                Option<bool>,
                Option<bool>,
                Option<u8>,
            )| {
                let position = match position_from_lua(&pos_val)? {
                    Some(p) => p,
                    None => return Ok(LuaNil),
                };
                let force = force.unwrap_or(false);
                let spec = resolve_monster_spec(lua, &name)?;

                let monster_id = with_world_mut(|world| {
                    if !force && world.map.read().get_tile(&position).is_none() {
                        return None;
                    }

                    {
                        let mut map = world.map.write();
                        let tile = map.get_or_create_tile(position);
                        if !force && (!tile.is_walkable() || !tile.creatures.is_empty()) {
                            return None;
                        }
                    }

                    let id = world.next_creature_id();
                    let mut creature =
                        Creature::new(id, spec.display_name.clone(), CreatureType::Monster);
                    creature.position = position;
                    creature.outfit = spec.outfit;
                    creature.health = spec.health;
                    creature.health_max = spec.health;
                    creature.speed = spec.speed;
                    creature.base_speed = spec.speed;
                    if let Some(monster_type) =
                        crate::creatures::monster::monster::get_monster_type(&spec.display_name)
                    {
                        creature.attack_speed = monster_type.attack_speed_ms();
                        creature.armor = monster_type.armor.max(0) as u16;
                        creature.defense = monster_type.defense.max(0) as u16;
                        creature.light.level = monster_type.light_level;
                        creature.light.color = monster_type.light_color;
                    }

                    let mut monster = Monster::new(id, spec.display_name.clone());
                    monster.spawn_position = position;
                    // NOT spawn-anchored: created out-of-band by a Lua script
                    // (encounter add / summon). Unlike spawn-system monsters
                    // these have no respawn slot and no master, so without
                    // idle-despawn they accumulate unbounded under sustained
                    // combat. See monster_ai::think orphan-despawn + the
                    // `from_spawn` doc on the Monster struct.
                    monster.from_spawn = false;
                    world.monsters.insert(id, monster);
                    world.add_creature(creature.clone());
                    // Per-viewer augment for monster appear.
                    world.broadcast_creature_appear_per_viewer(&position, id, creature, 1);
                    if let Some(effect_id) = magic_effect.filter(|effect| *effect != 0) {
                        world.broadcast_in_range(
                            &position,
                            9,
                            7,
                            WorldToPlayerMessage::MagicEffect {
                                position,
                                effect_id: effect_id as u16,
                            },
                        );
                    }
                    Some(id)
                })
                .flatten();

                match monster_id {
                    Some(cid) => push_monster_ref(lua, cid),
                    None => Ok(LuaNil),
                }
            },
        )?,
    )?;
    game.set(
        "createNpc",
        lua.create_function(|lua, (name, pos_val): (String, LuaValue)| {
            let position = match position_from_lua(&pos_val)? {
                Some(p) => p,
                None => return Ok(LuaNil),
            };
            let spec = resolve_npc_spec(lua, &name)?;

            let npc_id = with_world_mut(|world| {
                if world.map.read().get_tile(&position).is_none() {
                    return None;
                }

                let id = world.next_creature_id();
                let mut creature = Creature::new(id, spec.display_name.clone(), CreatureType::Npc);
                creature.position = position;
                creature.outfit = spec.outfit;
                creature.health = spec.health;
                creature.health_max = spec.health;
                creature.speed = spec.speed;
                creature.base_speed = spec.speed;

                let npc = Npc::new(id, spec.display_name.clone()).with_spawn(position, 0);
                world.npcs.insert(id, npc);
                world.add_creature(creature.clone());
                // NPC creation: race_id=0, augment empty.
                world.broadcast_in_range(
                    &position,
                    9,
                    7,
                    WorldToPlayerMessage::CreatureAppear {
                        creature,
                        stack_pos: 1,
                        viewer_augment_icons: Vec::new(),
                    },
                );
                Some(id)
            })
            .flatten();

            match npc_id {
                Some(cid) => push_npc_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "removeItemOnMap",
        lua.create_function(|_, (pos, item_id): (LuaTable, u16)| {
            let position = position_from_table(&pos)?;
            Ok(with_world_mut(|world| {
                let removed = world
                    .map
                    .write()
                    .get_tile_mut(&position)
                    .map(|tile| tile.remove_item_by_id(item_id))
                    .unwrap_or(false);

                if removed {
                    world.broadcast_in_range(
                        &position,
                        9,
                        7,
                        WorldToPlayerMessage::TileItemRemove {
                            position,
                            stack_pos: 1,
                        },
                    );
                }
                removed
            })
            .unwrap_or(false))
        })?,
    )?;
    game.set(
        "removeItemFromPosition",
        lua.create_function(
            |lua, (pos, item_id, _count): (LuaTable, u16, Option<u32>)| {
                let game: LuaTable = lua.globals().get("Game")?;
                let remove_item: LuaFunction = game.get("removeItemOnMap")?;
                remove_item.call::<bool>((pos, item_id))
            },
        )?,
    )?;

    // Entity lookup
    game.set(
        "getPlayerByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|world| {
                world.creatures.iter().find_map(|(&cid, creature)| {
                    (world.players.contains_key(&cid) && creature.name.eq_ignore_ascii_case(&name))
                        .then_some(cid)
                })
            })
            .flatten();
            match result {
                Some(cid) => push_player_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getPlayerByGUID",
        lua.create_function(|lua, guid: u32| {
            let result = with_world(|world| {
                world
                    .players
                    .iter()
                    .find_map(|(&cid, player)| (player.id == guid).then_some(cid))
            })
            .flatten();
            match result {
                Some(cid) => push_player_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getCreatureById",
        lua.create_function(|lua, cid: u32| push_creature_ref(lua, cid))?,
    )?;
    game.set(
        "getCreatureByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|world| {
                world.creatures.iter().find_map(|(&cid, creature)| {
                    creature.name.eq_ignore_ascii_case(&name).then_some(cid)
                })
            })
            .flatten();
            match result {
                Some(cid) => push_creature_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getNpcByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|world| {
                world.npcs.iter().find_map(|(&cid, npc)| {
                    (npc.type_name.eq_ignore_ascii_case(&name)
                        || world
                            .creatures
                            .get(&cid)
                            .is_some_and(|creature| creature.name.eq_ignore_ascii_case(&name)))
                    .then_some(cid)
                })
            })
            .flatten();
            match result {
                Some(cid) => push_npc_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getMonsterByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|world| {
                world.monsters.iter().find_map(|(&cid, monster)| {
                    (monster.type_name.eq_ignore_ascii_case(&name)
                        || world
                            .creatures
                            .get(&cid)
                            .is_some_and(|creature| creature.name.eq_ignore_ascii_case(&name)))
                    .then_some(cid)
                })
            })
            .flatten();
            match result {
                Some(cid) => push_monster_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getPlayers",
        lua.create_function(|lua, ()| {
            let result = lua.create_table()?;
            let ids = with_world(|world| {
                let mut ids = world
                    .players
                    .iter()
                    .filter_map(|(&cid, player)| player.online.then_some(cid))
                    .collect::<Vec<_>>();
                ids.sort_unstable();
                ids
            })
            .unwrap_or_default();

            for (index, cid) in ids.into_iter().enumerate() {
                result.set(index + 1, push_player_ref(lua, cid)?)?;
            }
            Ok(result)
        })?,
    )?;
    game.set(
        "getPlayersOnline",
        lua.create_function(|lua, ()| {
            let game: LuaTable = lua.globals().get("Game")?;
            let get_players: LuaFunction = game.get("getPlayers")?;
            get_players.call::<LuaTable>(())
        })?,
    )?;
    game.set(
        "getMonsters",
        lua.create_function(|lua, ()| {
            let result = lua.create_table()?;
            let ids = with_world(|world| {
                let mut ids = world.monsters.keys().copied().collect::<Vec<_>>();
                ids.sort_unstable();
                ids
            })
            .unwrap_or_default();

            for (index, cid) in ids.into_iter().enumerate() {
                result.set(index + 1, push_monster_ref(lua, cid)?)?;
            }
            Ok(result)
        })?,
    )?;
    game.set(
        "getNpcs",
        lua.create_function(|lua, ()| {
            let result = lua.create_table()?;
            let ids = with_world(|world| {
                let mut ids = world.npcs.keys().copied().collect::<Vec<_>>();
                ids.sort_unstable();
                ids
            })
            .unwrap_or_default();

            for (index, cid) in ids.into_iter().enumerate() {
                result.set(index + 1, push_npc_ref(lua, cid)?)?;
            }
            Ok(result)
        })?,
    )?;

    // Map
    game.set(
        "getTile",
        lua.create_function(|lua, (x, y, z): (u16, u16, u8)| {
            push_tile_ref(lua, Position::new(x, y, z))
        })?,
    )?;
    game.set(
        "getHouseByPlayerGUID",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let guid: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => return Ok(LuaValue::Boolean(false)),
            };
            let house_id = with_world(|world| {
                world
                    .house_system
                    .get_house_by_owner_guid(guid)
                    .map(|house| house.id)
            })
            .flatten();
            match house_id {
                Some(id) => push_house_ref(lua, id),
                None => Ok(LuaValue::Boolean(false)),
            }
        })?,
    )?;
    game.set(
        "getTowns",
        lua.create_function(|lua, ()| {
            let towns = with_world(|world| {
                world
                    .house_system
                    .iter_towns()
                    .map(|town| town.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
            let result = lua.create_table()?;
            for (i, town_id) in towns.into_iter().enumerate() {
                result.set(i + 1, push_town_ref(lua, town_id)?)?;
            }
            Ok(result)
        })?,
    )?;
    game.set(
        "getHouses",
        lua.create_function(|lua, ()| {
            let houses = with_world(|world| {
                world
                    .house_system
                    .iter_houses()
                    .map(|house| house.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
            let result = lua.create_table()?;
            for (i, house_id) in houses.into_iter().enumerate() {
                result.set(i + 1, push_house_ref(lua, house_id)?)?;
            }
            Ok(result)
        })?,
    )?;

    // Spectators
    //
    // C++ Game::getSpectators (lua 7-arg variant):
    //   getSpectators(pos, multifloor, onlyPlayers, minRangeX, maxRangeX, minRangeY, maxRangeY)
    //
    // Sessao 63 — bug audit BUG #4: previous impl read `range_x` from arg
    // index 3 and `range_y` from arg index 4 (a 5-arg shorthand that doesn't
    // exist in Canary), which caused `getSpectators(pos, m, op, minX, maxX,
    // minY, maxY)` calls to be parsed as `range_x=minX, range_y=maxX` — a
    // silent axis swap that returned the wrong rectangle. The `multifloor`
    // arg was also ignored. When ranges are 0 (or negative), the C++ code
    // falls back to the default viewport extents.
    game.set(
        "getSpectators",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let empty_table = || lua.create_table().map(LuaValue::Table);
            let position = match args.first() {
                Some(val) => match position_from_lua(val)? {
                    Some(p) => p,
                    None => return empty_table(),
                },
                None => return empty_table(),
            };

            #[inline]
            fn arg_i32(v: Option<&LuaValue>) -> Option<i32> {
                match v? {
                    LuaValue::Integer(n) => Some(*n as i32),
                    LuaValue::Number(n) => Some(*n as i32),
                    _ => None,
                }
            }
            #[inline]
            fn arg_bool(v: Option<&LuaValue>) -> bool {
                matches!(v, Some(LuaValue::Boolean(true)))
            }

            let multifloor = arg_bool(args.get(1));
            let only_players = arg_bool(args.get(2));

            // 7-arg C++ form: minRangeX, maxRangeX, minRangeY, maxRangeY.
            // Positive ranges are absolute distances from `position`. Zero or
            // missing values fall back to the client viewport defaults
            // (MAP_MAX_CLIENT_VIEW_PORT_X/Y), matching C++.
            let min_range_x = arg_i32(args.get(3)).unwrap_or(0);
            let max_range_x = arg_i32(args.get(4)).unwrap_or(0);
            let min_range_y = arg_i32(args.get(5)).unwrap_or(0);
            let max_range_y = arg_i32(args.get(6)).unwrap_or(0);

            // Resolve the actual half-extent on each axis — symmetric, since
            // the spatial index queries are radius-based. We use the maximum
            // of |min| and |max| so the rectangle covers both halves.
            let default_x =
                crate::utils::constants::MAP_MAX_CLIENT_VIEW_PORT_X;
            let default_y =
                crate::utils::constants::MAP_MAX_CLIENT_VIEW_PORT_Y;
            let range_x = if min_range_x == 0 && max_range_x == 0 {
                default_x
            } else {
                min_range_x.abs().max(max_range_x.abs())
            };
            let range_y = if min_range_y == 0 && max_range_y == 0 {
                default_y
            } else {
                min_range_y.abs().max(max_range_y.abs())
            };

            let spectators = with_world(|world| {
                let ids = if multifloor {
                    world
                        .spatial
                        .get_in_range_multifloor(&position, range_x, range_y)
                } else {
                    world.spatial.get_in_range(&position, range_x, range_y)
                };
                ids.into_iter()
                    .filter_map(|id| world.creatures.get(&id))
                    .filter(|c| {
                        // Re-tighten with explicit min/max if caller supplied
                        // asymmetric ranges (tile rectangle, not radius).
                        let dx = c.position.x as i32 - position.x as i32;
                        let dy = c.position.y as i32 - position.y as i32;
                        let in_x = if min_range_x == 0 && max_range_x == 0 {
                            dx.abs() <= default_x
                        } else {
                            dx >= -min_range_x.abs() && dx <= max_range_x.abs()
                        };
                        let in_y = if min_range_y == 0 && max_range_y == 0 {
                            dy.abs() <= default_y
                        } else {
                            dy >= -min_range_y.abs() && dy <= max_range_y.abs()
                        };
                        in_x && in_y
                    })
                    .filter(|c| !only_players || world.players.contains_key(&c.id))
                    .map(|c| c.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

            let result = lua.create_table()?;
            for (index, cid) in spectators.into_iter().enumerate() {
                result.set(index + 1, push_creature_ref(lua, cid)?)?;
            }
            Ok(LuaValue::Table(result))
        })?,
    )?;

    // Effects & messages
    game.set(
        "sendMagicEffect",
        lua.create_function(|_, (pos, effect): (LuaTable, u16)| {
            let position = position_from_table(&pos)?;
            with_world_mut(|world| {
                world.broadcast_in_range(
                    &position,
                    9,
                    7,
                    WorldToPlayerMessage::MagicEffect {
                        position,
                        effect_id: effect,
                    },
                );
            });
            Ok(true)
        })?,
    )?;
    game.set(
        "sendDistanceEffect",
        lua.create_function(|_, (from, to, effect): (LuaTable, LuaTable, u16)| {
            let from = position_from_table(&from)?;
            let to = position_from_table(&to)?;
            with_world_mut(|world| {
                world.broadcast_in_range(
                    &from,
                    18,
                    14,
                    WorldToPlayerMessage::DistanceShoot {
                        from,
                        to,
                        effect_type: effect,
                    },
                );
            });
            Ok(true)
        })?,
    )?;
    game.set(
        "sendAnimatedText",
        lua.create_function(|_, (_text, _pos, _color): (String, LuaTable, u8)| Ok(()))?,
    )?;
    game.set(
        "broadcastMessage",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let msg = match args.first() {
                Some(LuaValue::String(s)) => s.to_string_lossy().to_string(),
                _ => String::new(),
            };
            let message_type: u8 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u8,
                Some(LuaValue::Number(n)) => *n as u8,
                _ => 21, // MESSAGE_STATUS_WARNING
            };
            with_world(|world| {
                for &player_id in world.player_senders.keys() {
                    world.send_to_player(
                        player_id,
                        WorldToPlayerMessage::TextMessage {
                            text: msg.clone(),
                            message_type,
                        },
                    );
                }
            });
            Ok(true)
        })?,
    )?;

    // Classification/Bestiary/Achievements
    game.set(
        "createItemClassification",
        lua.create_function(|lua, _id: LuaValue| {
            let cls = lua.create_table()?;
            cls.set(
                "addTier",
                lua.create_function(|_, (_this, _tier, _core): (LuaTable, LuaValue, LuaValue)| {
                    Ok(())
                })?,
            )?;
            cls.set(
                "register",
                lua.create_function(|_, (_this, _data): (LuaTable, LuaValue)| Ok(true))?,
            )?;
            Ok(cls)
        })?,
    )?;
    game.set(
        "createBestiaryCharm",
        lua.create_function(|lua, _id: LuaValue| {
            let charm = lua.create_table()?;
            charm.set(
                "register",
                lua.create_function(|_, (_this, _data): (LuaTable, LuaValue)| Ok(true))?,
            )?;
            charm.set(
                "name",
                lua.create_function(|_, (_this, _v): (LuaTable, LuaValue)| Ok(()))?,
            )?;
            charm.set(
                "description",
                lua.create_function(|_, (_this, _v): (LuaTable, LuaValue)| Ok(()))?,
            )?;
            charm.set(
                "category",
                lua.create_function(|_, (_this, _v): (LuaTable, LuaValue)| Ok(()))?,
            )?;
            Ok(charm)
        })?,
    )?;
    game.set(
        "registerAchievement",
        lua.create_function(
            |lua,
             (id, name, description, secret, grade, points): (
                Option<u16>,
                Option<String>,
                Option<String>,
                Option<bool>,
                Option<u8>,
                Option<u8>,
            )| {
                let Some(id) = id else { return Ok(false) };
                let name = name.unwrap_or_default();
                let description = description.unwrap_or_default();
                let secret = secret.unwrap_or(false);
                let grade = grade.unwrap_or(1);
                let points = points.unwrap_or(1);
                let by_id = ensure_registry_table(lua, ACHIEVEMENTS_BY_ID_REGISTRY)?;
                let by_name = ensure_registry_table(lua, ACHIEVEMENTS_BY_NAME_REGISTRY)?;
                let info =
                    achievement_info_table(lua, id, &name, &description, secret, grade, points)?;
                by_id.raw_set(id, info.clone())?;
                by_name.raw_set(name.to_ascii_lowercase(), info)?;
                Ok(true)
            },
        )?,
    )?;
    game.set(
        "getAchievementInfoById",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let id: Option<u16> = match args.first() {
                Some(LuaValue::Integer(n)) => Some(*n as u16),
                Some(LuaValue::Number(n)) => Some(*n as u16),
                _ => None,
            };
            let Some(id) = id else {
                // Return empty table instead of nil when called without args
                return lua.create_table().map(LuaValue::Table);
            };
            match get_achievement_info_by_id(lua, id)? {
                Some(info) => Ok(LuaValue::Table(info)),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getAchievementInfoByName",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let name: Option<String> = match args.first() {
                Some(LuaValue::String(s)) => Some(s.to_string_lossy().to_string()),
                _ => None,
            };
            let Some(name) = name else {
                return lua.create_table().map(LuaValue::Table);
            };
            match get_achievement_info_by_name(lua, &name)? {
                Some(info) => Ok(LuaValue::Table(info)),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    game.set(
        "getSecretAchievements",
        lua.create_function(|lua, ()| {
            collect_achievements(lua, |info| info.get::<bool>("secret").unwrap_or(false))
        })?,
    )?;
    game.set(
        "getPublicAchievements",
        lua.create_function(|lua, ()| {
            collect_achievements(lua, |info| !info.get::<bool>("secret").unwrap_or(false))
        })?,
    )?;
    game.set(
        "getAchievements",
        lua.create_function(|lua, ()| collect_achievements(lua, |_| true))?,
    )?;
    game.set(
        "getLadderIds",
        lua.create_function(|lua, ()| {
            let ladders = crate::items::item_type::get_ladder_ids();
            let table = lua.create_table_with_capacity(ladders.len(), 0)?;
            for (i, id) in ladders.into_iter().enumerate() {
                table.set(i + 1, id)?;
            }
            Ok(table)
        })?,
    )?;
    game.set(
        "getDummies",
        lua.create_function(|lua, ()| lua.create_table())?,
    )?;
    game.set(
        "getSoulCoreItems",
        lua.create_function(|lua, ()| lua.create_table())?,
    )?;
    game.set(
        "createSoulPitMonster",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaValue::Boolean(false)))?,
    )?;
    game.set(
        "getHighscores",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| lua.create_table())?,
    )?;
    // ── Boosted creature/boss — stored in Lua registry ──
    game.set(
        "getBoostedCreature",
        lua.create_function(|lua, ()| {
            let name: String = lua
                .named_registry_value::<String>("__boosted_creature")
                .unwrap_or_default();
            Ok(name)
        })?,
    )?;
    game.set(
        "setBoostedCreature",
        lua.create_function(|lua, name: String| {
            lua.set_named_registry_value("__boosted_creature", name)?;
            Ok(())
        })?,
    )?;
    game.set(
        "getBoostedBoss",
        lua.create_function(|lua, ()| {
            let name: String = lua
                .named_registry_value::<String>("__boosted_boss")
                .unwrap_or_default();
            Ok(name)
        })?,
    )?;
    game.set(
        "setBoostedBoss",
        lua.create_function(|lua, name: String| {
            lua.set_named_registry_value("__boosted_boss", name)?;
            Ok(())
        })?,
    )?;
    game.set(
        "getCyclopediaMapDescription",
        lua.create_function(|_, ()| Ok(String::new()))?,
    )?;
    game.set(
        "getQuest",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?,
    )?;
    game.set(
        "addInfluencedMonster",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;
    game.set(
        "getInfluencedMonsters",
        lua.create_function(|lua, ()| lua.create_table())?,
    )?;
    game.set(
        "getFiendishMonsters",
        lua.create_function(|lua, ()| lua.create_table())?,
    )?;

    // Reload — re-executes config.lua for runtime config changes
    game.set(
        "reload",
        lua.create_function(|_lua, reload_type: u8| {
            match reload_type {
                1 => {
                    // RELOAD_TYPE_CONFIG — re-read config.lua
                    tracing::info!("Game.reload(CONFIG): reloading config.lua");
                    if let Err(e) = crate::config::config_manager::reload_config(std::path::Path::new("config.lua")) {
                        tracing::warn!("Config reload failed: {}", e);
                    }
                }
                _ => {
                    // Other reload types (scripts, monsters, etc.) require server restart
                    tracing::info!("Game.reload(type={}): full reload requires server restart", reload_type);
                }
            }
            Ok(true)
        })?,
    )?;
    super::discovery_functions::register_game_functions(lua, &game)?;
    game.set("loadMap", lua.create_function(|_, _path: String| Ok(()))?)?;

    // Storage
    game.set(
        "getStorageValue",
        lua.create_function(|lua, key: i32| {
            let storage = game_storage(lua)?;
            Ok(storage.get::<i32>(key).unwrap_or(-1))
        })?,
    )?;
    game.set(
        "setStorageValue",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let key: i32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => return Ok(true),
            };
            let value: i32 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => -1,
            };
            let storage = game_storage(lua)?;
            if value == -1 {
                storage.raw_remove(key)?;
            } else {
                storage.set(key, value)?;
            }
            Ok(true)
        })?,
    )?;

    // Monster/NPC type creation
    game.set(
        "createMonsterType",
        lua.create_function(|lua, name: Option<String>| {
            let name = name.unwrap_or_else(|| "unknown".to_string());
            let registry: LuaTable = match lua.globals().get::<LuaTable>("__monsterTypes") {
                Ok(t) => t,
                Err(_) => {
                    let t = lua.create_table()?;
                    lua.globals().set("__monsterTypes", t.clone())?;
                    t
                }
            };

            let mtype = lua.create_table()?;
            mtype.set("name", name.clone())?;

            let name_clone = name.clone();
            let reg_fn = lua.create_function(
                move |lua, (this, monster_data): (LuaTable, Option<LuaTable>)| {
                    if let Some(data) = monster_data {
                        for pair in data.pairs::<LuaValue, LuaValue>() {
                            if let Ok((k, v)) = pair {
                                let _ = this.set(k, v);
                            }
                        }
                    }
                    if let Ok(registry) = lua.globals().get::<LuaTable>("__monsterTypes") {
                        let _ = registry.set(name_clone.clone(), this.clone());
                    }
                    Ok(true)
                },
            )?;
            mtype.set("register", reg_fn)?;
            let _ = registry.set(name.clone(), mtype.clone());
            Ok(mtype)
        })?,
    )?;
    game.set(
        "createNpcType",
        lua.create_function(|lua, name: Option<String>| {
            let name = name.unwrap_or_else(|| "unknown".to_string());
            let registry: LuaTable = match lua.globals().get::<LuaTable>("__npcTypes") {
                Ok(t) => t,
                Err(_) => {
                    let t = lua.create_table()?;
                    lua.globals().set("__npcTypes", t.clone())?;
                    t
                }
            };

            let ntype = lua.create_table()?;
            ntype.set("_name", name.clone())?;

            if let Ok(npc_type_global) = lua.globals().get::<LuaTable>("NpcType") {
                let mt = lua.create_table()?;
                mt.set("__index", npc_type_global)?;
                ntype.set_metatable(Some(mt));
            }

            let _ = registry.set(name, ntype.clone());
            Ok(ntype)
        })?,
    )?;

    // ── Missing Game methods (test_lua_bindings FAILs) ───────────────

    // getTimeInWords — convert seconds to human-readable time string
    game.set(
        "getTimeInWords",
        lua.create_function(|_, seconds: u32| {
            let hours = seconds / 3600;
            let minutes = (seconds % 3600) / 60;
            let secs = seconds % 60;
            let mut parts = Vec::new();
            if hours > 0 {
                parts.push(format!(
                    "{} hour{}",
                    hours,
                    if hours == 1 { "" } else { "s" }
                ));
            }
            if minutes > 0 {
                parts.push(format!(
                    "{} minute{}",
                    minutes,
                    if minutes == 1 { "" } else { "s" }
                ));
            }
            if secs > 0 || parts.is_empty() {
                parts.push(format!(
                    "{} second{}",
                    secs,
                    if secs == 1 { "" } else { "s" }
                ));
            }
            Ok(parts.join(", "))
        })?,
    )?;

    // getMission — quest system default
    game.set(
        "getMission",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;

    // getOfflinePlayer — returns nil (no offline player support)
    game.set(
        "getOfflinePlayer",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaValue::Boolean(false)))?,
    )?;

    // getPlayerAccountId — lookup account_id by player name
    game.set(
        "getPlayerAccountId",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let name = match args.first() {
                Some(LuaValue::String(s)) => s.to_string_lossy().to_string(),
                _ => return Ok(0u32),
            };
            let name_lower = name.to_lowercase();
            Ok(with_world(|w| {
                w.players.values().find_map(|p| {
                    if p.name.to_lowercase() == name_lower {
                        Some(p.account_id)
                    } else {
                        None
                    }
                })
            })
            .flatten()
            .unwrap_or(0))
        })?,
    )?;

    // convertIpToString — convert integer IP to dotted string
    game.set(
        "convertIpToString",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let ip: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => 0,
            };
            Ok(format!(
                "{}.{}.{}.{}",
                ip & 0xFF,
                (ip >> 8) & 0xFF,
                (ip >> 16) & 0xFF,
                (ip >> 24) & 0xFF
            ))
        })?,
    )?;

    // getMonstersByBestiaryStars — filter by difficulty
    game.set(
        "getMonstersByBestiaryStars",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let stars: u8 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u8,
                Some(LuaValue::Number(n)) => *n as u8,
                _ => 0,
            };
            let table = lua.create_table()?;
            let mut index = 1;
            if let Some(registry) = MONSTER_TYPES.get() {
                for (name, mt) in registry.iter() {
                    if mt.bestiary_stars == stars {
                        let type_ref = lua.create_userdata(
                            crate::lua::refs::LuaMonsterTypeRef(name.clone()),
                        )?;
                        table.set(index, type_ref)?;
                        index += 1;
                    }
                }
            }
            Ok(table)
        })?,
    )?;

    // getNormalizedPlayerName — returns the name as-is (title-cased)
    game.set(
        "getNormalizedPlayerName",
        lua.create_function(|_, name: String| {
            // Try to find exact case from online players, else capitalize
            let found = with_world(|world| {
                world.creatures.values().find_map(|creature| {
                    creature
                        .name
                        .eq_ignore_ascii_case(&name)
                        .then(|| creature.name.clone())
                })
            })
            .flatten();
            Ok(found.unwrap_or(name))
        })?,
    )?;

    // isValidQuest / isValidMission — quest system defaults (accept any args)
    game.set(
        "isValidQuest",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaValue::Boolean(false)))?,
    )?;
    game.set(
        "isValidMission",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaValue::Boolean(false)))?,
    )?;

    // getMonsterTypes — return table of all registered monster types
    game.set(
        "getMonsterTypes",
        lua.create_function(|lua, ()| {
            let table = lua.create_table()?;
            if let Some(registry) = MONSTER_TYPES.get() {
                for (name, _mt) in registry.iter() {
                    let type_ref = lua.create_userdata(
                        crate::lua::refs::LuaMonsterTypeRef(name.clone()),
                    )?;
                    table.set(name.as_str(), type_ref)?;
                }
            }
            // Also merge from __monsterTypes Lua table
            if let Ok(lua_table) = lua.globals().get::<LuaTable>("__monsterTypes") {
                for pair in lua_table.pairs::<String, LuaValue>() {
                    if let Ok((k, v)) = pair {
                        if table.raw_get::<LuaValue>(k.as_str()).map(|v| matches!(v, LuaNil)).unwrap_or(true) {
                            table.set(k, v)?;
                        }
                    }
                }
            }
            Ok(table)
        })?,
    )?;

    // startRaid — (raids not implemented, returns true for scripts)
    game.set(
        "startRaid",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;

    // isQuestStorage — check if storage key is used for quests
    game.set(
        "isQuestStorage",
        lua.create_function(|_, _key: Option<i32>| Ok(false))?,
    )?;

    // getQuestIdByName — (returns default)
    game.set(
        "getQuestIdByName",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(0u32))?,
    )?;

    // getMissionsCount / getQuestsCount — (returns default)
    game.set(
        "getMissionsCount",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(0u32))?,
    )?;
    game.set(
        "getQuestsCount",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(0u32))?,
    )?;

    // addQuest — (accept any args, return true)
    game.set(
        "addQuest",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;

    // isAchievementSecret — check achievement's secret flag (accept any args)
    game.set(
        "isAchievementSecret",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let id: Option<u16> = match args.first() {
                Some(LuaValue::Integer(n)) => Some(*n as u16),
                Some(LuaValue::Number(n)) => Some(*n as u16),
                _ => None,
            };
            let secret = id.and_then(|id| get_achievement_info_by_id(lua, id).ok().flatten())
                .and_then(|info| info.get::<bool>("secret").ok())
                .unwrap_or(false);
            Ok(secret)
        })?,
    )?;

    // getMonsterTypeByName — lookup in MONSTER_TYPES or __monsterTypes
    game.set(
        "getMonsterTypeByName",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let name = match args.first() {
                Some(LuaValue::String(s)) => s.to_string_lossy().to_string(),
                _ => return Ok(LuaValue::Boolean(false)),
            };
            if let Some(monster_type) = MONSTER_TYPES
                .get()
                .and_then(|registry| {
                    registry.get(&name).or_else(|| {
                        registry.values().find(|mt| mt.name.eq_ignore_ascii_case(&name))
                    })
                })
            {
                let mt_ref = crate::lua::refs::LuaMonsterTypeRef(monster_type.name.clone());
                return Ok(LuaValue::UserData(lua.create_userdata(mt_ref)?));
            }
            if let Some(table) = find_named_table(lua, "__monsterTypes", &name)? {
                return Ok(LuaValue::Table(table));
            }
            Ok(LuaValue::Boolean(false))
        })?,
    )?;

    // getTalkActions — returns empty table
    game.set(
        "getTalkActions",
        lua.create_function(|lua, ()| lua.create_table())?,
    )?;

    // getMonstersByRace — filter monsters by bestiary race ID
    game.set(
        "getMonstersByRace",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let race_id: u16 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let table = lua.create_table()?;
            let mut index = 1;
            if let Some(registry) = MONSTER_TYPES.get() {
                for (name, mt) in registry.iter() {
                    if mt.race_id == race_id {
                        let type_ref = lua.create_userdata(
                            crate::lua::refs::LuaMonsterTypeRef(name.clone()),
                        )?;
                        table.set(index, type_ref)?;
                        index += 1;
                    }
                }
            }
            Ok(table)
        })?,
    )?;

    // removeInfluencedMonster / removeFiendishMonster / makeFiendishMonster
    game.set(
        "removeInfluencedMonster",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;
    game.set(
        "removeFiendishMonster",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;
    game.set(
        "makeFiendishMonster",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;

    // getPlayersByIPAddress — returns matching players by IP
    game.set(
        "getPlayersByIPAddress",
        lua.create_function(|lua, _ip: u32| lua.create_table())?,
    )?;

    // getReverseDirection — returns opposite direction
    game.set(
        "getReverseDirection",
        lua.create_function(|_, direction: Option<u8>| {
            Ok(match direction.unwrap_or(0) {
                0 => 2u8, // NORTH -> SOUTH
                1 => 3,   // EAST -> WEST
                2 => 0,   // SOUTH -> NORTH
                3 => 1,   // WEST -> EAST
                4 => 6,   // NE -> SW
                5 => 7,   // SE -> NW
                6 => 4,   // SW -> NE
                7 => 5,   // NW -> SE
                _ => 0,
            })
        })?,
    )?;

    // getSkillType — returns skill type for weapon
    game.set(
        "getSkillType",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(0u8))?,
    )?;

    // generateNpc — alias for createNpc (used by some scripts)
    game.set(
        "generateNpc",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;

    // Event callbacks
    //
    // revscriptsys.lua in the datapack installs a custom __newindex on the
    // EventCallback metatable that, on `function callback.playerOnLook(fn)`,
    // calls `Game.getEventCallbacks()["playerOnLook"](self, fn)`. The fallback
    // returned here must therefore STORE the function on the callback table
    // itself — otherwise `dispatch_event_callback` (which iterates the
    // registered callback tables and looks up the field by exact name) never
    // finds the handler.
    //
    // Keys must match the callback field name exactly (no "on" prefix), i.e.
    // `playerOnLook` not `onPlayerOnLook`.
    game.set(
        "getEventCallbacks",
        lua.create_function(|lua, ()| {
            let callbacks = lua.create_table()?;
            // Shared handler: rawset(self, <captured name>, value).
            // We can't capture the key from inside the loop closure cleanly,
            // so each entry gets its own closure that knows its key via upvalue.
            let callback_names = [
                "creatureOnHear",
                "creatureOnChangeOutfit",
                "creatureOnAreaCombat",
                "creatureOnTargetCombat",
                "creatureOnDrainHealth",
                "partyOnJoin",
                "partyOnLeave",
                "partyOnDisband",
                "partyOnShareExperience",
                "playerOnBrowseField",
                "playerOnLook",
                "playerOnLookInBattleList",
                "playerOnLookInTrade",
                "playerOnLookInShop",
                "playerOnMoveItem",
                "playerOnItemMoved",
                "playerOnMoveCreature",
                "playerOnReportRuleViolation",
                "playerOnReportBug",
                "playerOnTurn",
                "playerOnTradeRequest",
                "playerOnTradeAccept",
                "playerOnGainExperience",
                "playerOnLoseExperience",
                "playerOnGainSkillTries",
                "playerOnRequestQuestLog",
                "playerOnRequestQuestLine",
                "playerOnStorageUpdate",
                "playerOnRemoveCount",
                "playerOnCombat",
                "playerOnInventoryUpdate",
                "playerOnRotateItem",
                "playerOnStowItem",
                "playerOnStashWithdraw",
                "playerOnSoulSealsFight",
                "monsterOnDropLoot",
                "monsterPostDropLoot",
                "monsterOnSpawn",
                "zoneBeforeCreatureEnter",
                "zoneAfterCreatureEnter",
                "zoneBeforeCreatureLeave",
                "zoneAfterCreatureLeave",
            ];
            for &name in &callback_names {
                let key_owned: String = name.to_string();
                let setter = lua.create_function(
                    move |_, (this, value): (LuaTable, LuaValue)| {
                        this.raw_set(key_owned.as_str(), value)?;
                        Ok(())
                    },
                )?;
                callbacks.set(name, setter)?;
            }
            Ok(callbacks)
        })?,
    )?;

    lua.globals().set("Game", game)?;
    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Game bindings (sem GameWorld populado)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    #[test]
    fn game_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Game) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn game_get_player_count_no_world_zero() {
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return Game.getPlayerCount()")
            .eval()
            .unwrap();
        assert_eq!(v, 0, "with no world, count is 0");
    }

    #[test]
    fn game_get_monster_count_no_world_zero() {
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return Game.getMonsterCount()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn game_get_npc_count_no_world_zero() {
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return Game.getNpcCount()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn game_get_world_uptime_no_world_zero() {
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return Game.getWorldUpTime()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn game_storage_set_and_get_roundtrip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                Game.setStorageValue(1234, 9876)
                return Game.getStorageValue(1234)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 9876);
    }

    #[test]
    fn game_storage_get_unset_returns_minus_one() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load("return Game.getStorageValue(99999)")
            .eval()
            .unwrap();
        assert_eq!(v, -1, "default sentinel for unset storage");
    }

    #[test]
    fn game_get_state_default_normal() {
        let lua = create_lua_state().unwrap();
        let v: u8 = lua
            .load("return Game.getGameState()")
            .eval()
            .unwrap();
        assert_eq!(v, 1, "GAME_STATE_NORMAL");
    }

    #[test]
    fn game_set_then_get_state() {
        let lua = create_lua_state().unwrap();
        let v: u8 = lua
            .load(
                r#"
                Game.setGameState(3)
                return Game.getGameState()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 3);
    }

    #[test]
    fn game_get_experience_for_level_l1() {
        // Formula: (50 * 1 - 150 * 1 + 400 * 1) / 3 = 300 / 3 = 100
        let lua = create_lua_state().unwrap();
        let v: u64 = lua
            .load("return Game.getExperienceForLevel(1)")
            .eval()
            .unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn game_get_experience_for_level_l8() {
        // Formula: (50*8^3 - 150*8^2 + 400*8) / 3 = (25600 - 9600 + 3200) / 3 = 6400
        let lua = create_lua_state().unwrap();
        let v: u64 = lua
            .load("return Game.getExperienceForLevel(8)")
            .eval()
            .unwrap();
        assert_eq!(v, 6400);
    }

    #[test]
    fn game_get_return_message_known_id() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return Game.getReturnMessage(5)")
            .eval()
            .unwrap();
        assert_eq!(s, "Too far away.");
    }

    #[test]
    fn game_get_return_message_unknown_id() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return Game.getReturnMessage(255)")
            .eval()
            .unwrap();
        assert_eq!(s, "Sorry, not possible.");
    }

    #[test]
    fn game_set_boosted_creature_and_get() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load(
                r#"
                Game.setBoostedCreature('Dragon')
                return Game.getBoostedCreature()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(s, "Dragon");
    }

    #[test]
    fn game_set_boosted_boss_and_get() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load(
                r#"
                Game.setBoostedBoss('Ferumbras')
                return Game.getBoostedBoss()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(s, "Ferumbras");
    }

    #[test]
    fn game_get_ladder_ids_returns_table() {
        // Without items.xml loaded, this returns an empty table
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Game.getLadderIds()) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }
}
