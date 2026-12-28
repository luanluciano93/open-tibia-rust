//! Lua bindings for Game global functions.
//!
//! ~50 methods matching C++ `src/lua/functions/core/game/game_functions.cpp`.

use std::path::Path;

use crate::game::{forge_monsters, game_state, map_load, monster_creation};
use crate::game::offline_players::{self, Wanted};
use crate::game::return_message::return_message;
use crate::game::world_clock::{self, ForcedLight};
use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::{get_monster_type, monster_types, BossRarity, MonsterType};
use crate::creatures::npc::npc::Npc;
use crate::creatures::player::player::Player;
use crate::enums::creature::CreatureType;
use crate::game::game::{GameWorld};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::functions::house_functions::{push_house_ref, push_town_ref};
use crate::lua::event_index;
use crate::lua::monster_events;
use crate::items::container::Container;
use crate::items::item_type::{ItemType, ITEM_TYPES};
use crate::lua::event_dispatch::dispatch_event_callback;
use crate::lua::functions::item_methods::{id_or_name, unsigned};
use crate::lua::functions::itemtype_functions::LuaItemType;
use crate::lua::functions::item_ref;
use crate::lua::refs::{creature_id_of, LuaMonsterRef, LuaMonsterTypeRef, LuaNpcRef, LuaPlayerRef, LuaTileRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::constants::CLIENT_VERSION;
use crate::utils::definitions::{CreatureId, Outfit, Position};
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

/// The position of a table, if it is one.
pub(crate) fn position_from_lua(val: &LuaValue) -> LuaResult<Option<Position>> {
    val.as_table().map(position_from_table).transpose()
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
    Ok(crate::lua::creature_events::creature_value(lua, Some(cid)))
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

/// Every registered achievement, by id.
pub(crate) fn all_achievements(lua: &Lua) -> LuaResult<Vec<LuaTable>> {
    let by_id = ensure_registry_table(lua, ACHIEVEMENTS_BY_ID_REGISTRY)?;
    let mut achievements = by_id.pairs::<u16, LuaTable>().collect::<LuaResult<Vec<_>>>()?;
    achievements.sort_by_key(|(id, _)| *id);
    Ok(achievements.into_iter().map(|(_, info)| info).collect())
}

fn collect_achievements(lua: &Lua, filter: impl Fn(&LuaTable) -> bool) -> LuaResult<LuaTable> {
    lua.create_sequence_from(all_achievements(lua)?.into_iter().filter(filter))
}

pub fn parse_outfit(table: &LuaTable) -> Outfit {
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
struct NpcSpec {
    display_name: String,
    health: i32,
    speed: u16,
    outfit: Outfit,
}

/// The subtype of each item that `Game.createItem(id, count)` makes: whole
/// stacks, one fluid or charged item, or `count` plain ones.
fn created_sub_types(kind: &ItemType, count: i32) -> Vec<u16> {
    let units = count.clamp(0, u16::MAX.into()) as u16;
    if kind.is_stackable() {
        let size = kind.max_stack_size().max(1);
        let stacks = units.div_ceil(size);
        return (0..stacks).map(|index| (units - index * size).min(size)).collect();
    }
    if kind.is_fluid() || kind.charges != 0 {
        return vec![units];
    }
    vec![1; usize::from(units.max(1))]
}

/// Put a new item on a tile, or nowhere. Nil when there is no such tile.
fn push_created(lua: &Lua, item: Item, position: Option<Position>) -> LuaResult<LuaValue> {
    let Some(position) = position.filter(|position| position.x != 0) else {
        return item_ref::push_loose(lua, item);
    };
    let exists = with_world(|world| world.map.read().get_tile(&position).is_some());
    if exists != Some(true) {
        return Ok(LuaNil);
    }
    let table = item_ref::new_table(lua, item.type_id, item.count)?;
    item_ref::drop_on(&table, position, &item)?;
    Ok(LuaValue::Table(table))
}

fn new_item(kind: &ItemType, sub_type: u16) -> Item {
    let id = with_world(|world| world.next_item_id()).unwrap_or(0);
    let mut item = Item::from_type_with_id(id, kind.id, sub_type);
    if !kind.is_stackable() && sub_type != 0 && (kind.is_fluid() || kind.charges != 0) {
        item.set_sub_type(sub_type);
    }
    item
}

/// Game.createItem(itemId | name[, count = 1[, position]]): a table when it
/// makes more than one item.
fn create_item(
    lua: &Lua,
    (item, count, position): (LuaValue, Option<f64>, Option<LuaValue>),
) -> LuaResult<LuaValue> {
    let Some(kind) = id_or_name(&item).and_then(get_item_type) else {
        return Ok(LuaNil);
    };
    let position = position.map_or(Ok(None), |position| position_from_lua(&position))?;
    let sub_types = created_sub_types(kind, count.unwrap_or(1.0) as i32);
    if let [sub_type] = sub_types[..] {
        return push_created(lua, new_item(kind, sub_type), position);
    }
    let created = lua.create_table()?;
    for &sub_type in &sub_types {
        created.push(push_created(lua, new_item(kind, sub_type), position)?)?;
    }
    Ok(if sub_types.is_empty() { LuaNil } else { LuaValue::Table(created) })
}

/// Game.createContainer(itemId | name, size[, position])
fn create_container(
    lua: &Lua,
    (item, size, position): (LuaValue, f64, Option<LuaValue>),
) -> LuaResult<LuaValue> {
    let Some(kind) = id_or_name(&item).and_then(get_item_type) else {
        return Ok(LuaNil);
    };
    let position = position.map_or(Ok(None), |position| position_from_lua(&position))?;
    let mut container = new_item(kind, 1);
    container.container = Some(Box::new(Container::new(container.id, size as u16)));
    push_created(lua, container, position)
}

type MonsterArgs = (String, LuaValue, Option<bool>, Option<bool>, LuaValue);
type SoulPitArgs = (String, LuaValue, Option<u8>, Option<bool>, Option<bool>, LuaValue);

/// A monster of an unknown type, or without a free place, is nil.
fn create_monster(lua: &Lua, args: MonsterArgs, soul_pit: Option<u8>) -> LuaResult<LuaValue> {
    let (name, place, extended, force, master) = args;
    let Some(center) = position_from_lua(&place)? else { return Ok(LuaNil) };
    let placing = monster_creation::Placing {
        extended: extended.unwrap_or(false),
        force: force.unwrap_or(false),
        master: creature_id_of(&master),
    };
    let id = with_world_mut(|world| {
        let id = monster_creation::create_near(world, &name, center, placing)?;
        if let Some(stack) = soul_pit {
            monster_creation::enter_soul_pit(world, id, stack, false);
        }
        let kind = get_monster_type(&name)?;
        if soul_pit.is_none() && kind.race_id != 0 && kind.unlocks.boss == Some(BossRarity::Archfoe) {
            let ids = world.spatial.get_in_range_multifloor(&center, 9, 7);
            for player in ids.into_iter().filter(|id| world.players.contains_key(id)) {
                world.send_bosstiary_cooldowns(player);
            }
        }
        Some(id)
    });
    let Some(id) = id.flatten() else { return Ok(LuaNil) };
    monster_events::spawned(lua, id);
    push_monster_ref(lua, id)
}

/// Create an NPC of a type some script made, out of the map.
fn generate_npc(lua: &Lua, name: &str) -> LuaResult<Option<CreatureId>> {
    if find_named_table(lua, "__npcTypes", name)?.is_none() {
        return Ok(None);
    }
    let spec = resolve_npc_spec(lua, name)?;
    let kind = crate::creatures::npc::NpcType::find(lua, name);
    Ok(with_world_mut(|world| {
        let id = world.next_creature_id();
        let mut creature = Creature::new(id, spec.display_name, CreatureType::Npc);
        let rate = crate::config::get_float("rateNpcHealth");
        let health = ((f64::from(spec.health) * rate) as i32).max(1);
        creature.outfit = spec.outfit;
        creature.default_outfit = spec.outfit;
        creature.health = health;
        creature.health_max = health;
        creature.speed = spec.speed;
        creature.base_speed = spec.speed;
        creature.speech_bubble = kind.speech_bubble;
        world.creatures.insert(id, creature);
        world.insert_npc(Npc::new(id, kind));
        id
    }))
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

/// `Game.*Guild*`: the functions behind `talkactions/player/guild.lua`.
fn register_guild_management(lua: &Lua, game: &LuaTable) -> LuaResult<()> {
    use crate::game::guild_management as guilds;
    game.set(
        "getNormalizedGuildName",
        lua.create_function(|_, name: String| {
            Ok(with_world(|w| w.guild_system.find_by_name(&name).map(|guild| guild.name.clone())).flatten())
        })?,
    )?;
    game.set(
        "setGuildMotd",
        lua.create_function(|_, (guild_id, motd): (u32, String)| {
            with_world_mut(|w| guilds::set_motd(w, guild_id, &motd));
            Ok(true)
        })?,
    )?;
    game.set(
        "disbandGuild",
        lua.create_function(|_, guild_id: u32| {
            with_world_mut(|w| guilds::disband(w, guild_id));
            Ok(true)
        })?,
    )?;
    game.set(
        "invitePlayerToGuild",
        lua.create_function(|_, (guild_id, name): (u32, String)| {
            guilds::invite(guild_id, &name);
            Ok(true)
        })?,
    )?;
    game.set(
        "removePlayerFromGuild",
        lua.create_function(|_, (guild_id, name): (u32, String)| {
            Ok(with_world_mut(|w| guilds::remove_player(w, guild_id, &name)).unwrap_or(false))
        })?,
    )?;
    game.set(
        "promotePlayer",
        lua.create_function(|_, (guild_id, name): (u32, String)| {
            Ok(with_world_mut(|w| guilds::promote(w, guild_id, &name)).unwrap_or(false))
        })?,
    )?;
    game.set(
        "demotePlayer",
        lua.create_function(|_, (guild_id, name): (u32, String)| {
            Ok(with_world_mut(|w| guilds::demote(w, guild_id, &name)).unwrap_or(false))
        })?,
    )?;
    game.set(
        "passLeadership",
        lua.create_function(|_, (guild_id, name): (u32, String)| {
            Ok(with_world_mut(|w| guilds::pass_leadership(w, guild_id, &name)).unwrap_or(false))
        })?,
    )?;
    game.set(
        "setPlayerGuildNick",
        lua.create_function(|_, (guild_id, name, nick): (u32, String, String)| {
            with_world_mut(|w| guilds::set_nick(w, guild_id, &name, &nick));
            Ok(true)
        })?,
    )?;
    game.set(
        "setRankName",
        lua.create_function(|_, (guild_id, level, name): (u32, u32, String)| {
            with_world_mut(|w| guilds::set_rank_name(w, guild_id, level, &name));
            Ok(true)
        })?,
    )?;
    game.set(
        "createGuild",
        lua.create_function(|_, (name, leader): (String, String)| {
            Ok(with_world_mut(|w| guilds::create(w, &name, &leader)).unwrap_or(0))
        })?,
    )?;
    game.set(
        "joinGuild",
        lua.create_function(|_, (name, player): (String, String)| {
            Ok(with_world_mut(|w| guilds::join(w, &name, &player)).unwrap_or(false))
        })?,
    )
}

/// The name of a character as the database has it.
fn stored_name(name: &str) -> Option<String> {
    let (pool, handle) = GameWorld::db_context().filter(|_| !name.is_empty())?;
    let query = sqlx::query_scalar("SELECT `name` FROM `players` WHERE `name` = ?").bind(name);
    handle.block_on(query.fetch_optional(pool)).unwrap_or_else(|e| {
        tracing::error!("Failed to look for the player {name}: {e}");
        None
    })
}

fn load_map(lua: &Lua, path: &str, offset: Position) {
    match with_world_mut(|world| map_load::load(world, Path::new(path), offset)) {
        Some(Ok(area)) => {
            if let Ok(path) = lua.create_string(path) {
                dispatch_event_callback(lua, "mapOnLoad", &[LuaValue::String(path)]);
            }
            if let Some(area) = area {
                with_world(|world| map_load::show(world, area));
            }
        }
        Some(Err(e)) => tracing::error!("Failed to load the map {path}: {e:#}"),
        None => tracing::error!("Game.loadMap({path}): there is no world"),
    }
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
    game.set("getGameState", lua.create_function(|_, ()| Ok(game_state::current()))?)?;
    game.set(
        "setGameState",
        lua.create_function(|lua, state: u8| {
            game_state::set(lua, state);
            Ok(true)
        })?,
    )?;
    // ── World type, C++ `WorldType_t` ───────────────────────────────
    game.set(
        "getWorldType",
        lua.create_function(|_, ()| {
            use crate::config::config_manager;
            let wt = config_manager::current_config()
                .and_then(|c| c.get_string("worldType").map(|s| s.to_string()))
                .and_then(|v| match v.to_lowercase().as_str() {
                    "pvp" | "open" | "open-pvp" => Some(0u8),
                    "no-pvp" | "non-pvp" | "nopvp" | "optional" => Some(1u8),
                    "pvp-enforced" | "pvpenforced" | "hardcore" => Some(2u8),
                    "retro-pvp" | "retropvp" => Some(3u8),
                    "retro-pvp-enforced" | "retrohardcore" | "retro-hardcore" => Some(4u8),
                    _ => v.parse::<u8>().ok(),
                })
                .unwrap_or(0); // default PvP
            Ok(wt)
        })?,
    )?;
    game.set(
        "getReturnMessage",
        lua.create_function(|_, code: LuaValue| Ok(return_message(unsigned(&code, 0xFFFF) as u16)))?,
    )?;

    game.set(
        "getExperienceForLevel",
        lua.create_function(|_, level: i64| {
            if level <= 0 {
                tracing::error!("Game.getExperienceForLevel: level must be greater than 0");
                return Ok(None);
            }
            Ok(Some((50 * level * level * level - 150 * level * level + 400 * level) / 3))
        })?,
    )?;

    // Entity creation
    game.set("createItem", lua.create_function(create_item)?)?;
    game.set("createContainer", lua.create_function(create_container)?)?;
    // Game.createMonster(name, position[, extended[, force[, master]]])
    game.set(
        "createMonster",
        lua.create_function(
            |lua, (name, place, extended, force, master): MonsterArgs| {
                create_monster(lua, (name, place, extended, force, master), None)
            },
        )?,
    )?;
    // Game.createSoulPitMonster(name, position[, stack[, extended[, force[, master]]]])
    game.set(
        "createSoulPitMonster",
        lua.create_function(
            |lua, (name, place, stack, extended, force, master): SoulPitArgs| {
                create_monster(lua, (name, place, extended, force, master), Some(stack.unwrap_or(1)))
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
            if with_world(|world| world.map.read().get_tile(&position).is_none()) != Some(false) {
                return Ok(LuaNil);
            }
            let Some(id) = generate_npc(lua, &name)? else {
                return Ok(LuaNil);
            };
            with_world_mut(|world| world.place_npc(id, position, true));
            push_npc_ref(lua, id)
        })?,
    )?;
    // An NPC that is nowhere until `npc:place`.
    game.set(
        "generateNpc",
        lua.create_function(|lua, name: String| match generate_npc(lua, &name)? {
            Some(id) => push_npc_ref(lua, id),
            None => Ok(LuaNil),
        })?,
    )?;

    game.set(
        "getCreatureById",
        lua.create_function(|lua, cid: u32| push_creature_ref(lua, cid))?,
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

    // Called as Game:getHouseCountByAccount(accountId)
    game.set(
        "getHouseCountByAccount",
        lua.create_function(|_, (_game, account): (LuaValue, u32)| {
            Ok(with_world(|world| world.house_system.count_by_account(account)).unwrap_or(0))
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

    // Classification/Bestiary/Achievements
    game.set(
        "createItemClassification",
        lua.create_function(|lua, id: u8| {
            let class = lua.create_table()?;
            // addTier(id, core, regularPrice, convergenceFusionPrice, convergenceTransferPrice)
            class.set(
                "addTier",
                lua.create_function(
                    move |_,
                          (_this, tier, cores, regular, fusion, transfer): (
                        LuaTable,
                        u8,
                        Option<u8>,
                        Option<u64>,
                        Option<u64>,
                        Option<u64>,
                    )| {
                        let prices = crate::items::classification::TierPrices {
                            cores: cores.unwrap_or(0),
                            regular: regular.unwrap_or(0),
                            convergence_fusion: fusion.unwrap_or(0),
                            convergence_transfer: transfer.unwrap_or(0),
                        };
                        crate::items::classification::set_tier(id, tier, prices);
                        Ok(true)
                    },
                )?,
            )?;
            // `register` comes from register_item_tier.lua.
            let meta = lua.create_table()?;
            meta.set("__index", lua.globals().get::<LuaValue>("ItemClassification")?)?;
            class.set_metatable(Some(meta));
            Ok(class)
        })?,
    )?;
    crate::lua::functions::bestiary_functions::register_game_functions(lua, &game)?;
    crate::lua::functions::title_functions::register_game_functions(lua, &game)?;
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
        lua.create_function(|lua, ()| {
            lua.create_table_from(crate::items::item_type::dummies())
        })?,
    )?;
    game.set(
        "getSoulCoreItems",
        lua.create_function(|lua, ()| {
            const SOUL_CORES: u8 = 26;
            let mut ids: Vec<u16> = ITEM_TYPES.get().map_or_else(Vec::new, |types| {
                let cores = types.values().filter(|kind| {
                    kind.soul_core || kind.kind() == SOUL_CORES
                });
                cores.map(|kind| kind.id).collect()
            });
            ids.sort_unstable();
            lua.create_sequence_from(ids.into_iter().map(LuaItemType::new))
        })?,
    )?;
    game.set(
        "reportShadowedScripts",
        lua.create_function(|lua, ()| {
            event_index::report_shadowed(lua);
            Ok(())
        })?,
    )?;
    game.set("getBoostedCreature", lua.create_function(|_, ()| Ok(crate::game::bosstiary::boosted_creature()))?)?;
    game.set(
        "getBoostedBoss",
        lua.create_function(|_, ()| {
            let id = crate::game::bosstiary::boosted_boss_id();
            let boss = monster_types().find(|(_, kind)| id != 0 && kind.is_boss && kind.race_id == id);
            Ok(boss.map_or_else(String::new, |(_, kind)| kind.name.clone()))
        })?,
    )?;
    game.set(
        "addInfluencedMonster",
        lua.create_function(|_, monster: LuaValue| {
            let id = super::combat_functions::extract_creature_id(&monster);
            Ok(id.and_then(|id| with_world_mut(|w| forge_monsters::add_influenced(w, id))).unwrap_or(false))
        })?,
    )?;
    game.set(
        "getInfluencedMonsters",
        lua.create_function(|_, ()| {
            Ok(with_world(|w| w.forge_monsters.influenced.clone()).unwrap_or_default())
        })?,
    )?;
    game.set(
        "getFiendishMonsters",
        lua.create_function(|_, ()| {
            Ok(with_world(|w| w.forge_monsters.fiendish.clone()).unwrap_or_default())
        })?,
    )?;

    // Game.reload(reloadType)
    game.set(
        "reload",
        lua.create_function(|lua, kind: u8| {
            let reloaded = crate::lua::reload::reload(lua, kind);
            if reloaded.is_none() {
                tracing::error!("Game.reload: there is no reload type {kind}");
            }
            lua.gc_collect()?;
            Ok(reloaded)
        })?,
    )?;
    super::discovery_functions::register_game_functions(lua, &game)?;
    // Game.loadMap(path)
    game.set(
        "loadMap",
        lua.create_function(|lua, path: String| {
            load_map(lua, &path, Position::new(0, 0, 0));
            Ok(())
        })?,
    )?;
    // Game.loadMapChunk(path, position)
    game.set(
        "loadMapChunk",
        lua.create_function(|lua, (path, offset): (String, Position)| {
            load_map(lua, &path, offset);
            Ok(())
        })?,
    )?;
    // Game.createTile(x, y, z[, isDynamic = false]), Game.createTile(position[, isDynamic = false])
    game.set(
        "createTile",
        lua.create_function(|lua, (place, y, z): (LuaValue, LuaValue, LuaValue)| {
            let position = match &place {
                LuaValue::Table(_) => super::position_functions::position_from_value(&place)?,
                _ => {
                    let [x, y] = [&place, &y].map(|value| unsigned(value, 0xFFFF) as u16);
                    Position::new(x, y, unsigned(&z, 0xFF) as u8)
                }
            };
            with_world(|world| {
                world.map.write().get_or_create_tile(position);
            });
            push_tile_ref(lua, position)
        })?,
    )?;
    game.set(
        "getClientVersion",
        lua.create_function(|lua, ()| {
            let version = lua.create_table()?;
            version.set("min", CLIENT_VERSION)?;
            version.set("max", CLIENT_VERSION)?;
            version.set("string", format!("{}.{}", CLIENT_VERSION / 100, CLIENT_VERSION % 100))?;
            Ok(version)
        })?,
    )?;
    // The effects that the server has names for.
    for (name, count) in [("hasEffect", 310), ("hasDistanceEffect", 83)] {
        game.set(
            name,
            lua.create_function(move |_, effect: LuaValue| Ok(unsigned(&effect, 0xFFFF) < count))?,
        )?;
    }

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
                    monster_events::types_changed(lua);
                    Ok(true)
                },
            )?;
            mtype.set("register", reg_fn)?;
            let _ = registry.set(name.clone(), mtype.clone());
            monster_events::types_changed(lua);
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

    // Game.getOfflinePlayer(name or id). Only who is online has an object here.
    game.set(
        "getOfflinePlayer",
        lua.create_function(|lua, who: LuaValue| {
            let name = who.as_string().map(|name| name.to_string_lossy());
            let id = name.is_none().then(|| unsigned(&who, u32::MAX.into()) as u32);
            let found = with_world(|world| {
                let is_wanted = |(cid, player): &(&u32, &Player)| match (&name, id) {
                    (Some(name), _) => player.name.eq_ignore_ascii_case(name),
                    (_, id) => id == Some(**cid) || id == Some(player.id),
                };
                world.players.iter().find(is_wanted).map(|(cid, _)| *cid)
            });
            let found = found.flatten().or_else(|| {
                let wanted = name.map_or_else(|| Wanted::Guid(id.unwrap_or(0)), Wanted::Name);
                with_world_mut(|world| offline_players::load(world, &wanted)).flatten()
            });
            found.map_or(Ok(LuaNil), |id| push_player_ref(lua, id))
        })?,
    )?;


    // Game.getNormalizedPlayerName(name[, isNewName = false])
    game.set(
        "getNormalizedPlayerName",
        lua.create_function(|_, name: String| {
            let online = with_world(|world| {
                let mut players = world.players.values();
                let player = players.find(|player| player.name.eq_ignore_ascii_case(&name));
                player.map(|player| player.name.clone())
            });
            Ok(online.flatten().or_else(|| stored_name(&name)))
        })?,
    )?;

    // getMonsterTypes — return table of all registered monster types
    game.set(
        "getMonsterTypes",
        lua.create_function(|lua, ()| {
            let table = lua.create_table()?;
            for (name, _) in monster_types() {
                table.set(name.as_str(), LuaMonsterTypeRef(name.clone()))?;
            }
            Ok(table)
        })?,
    )?;

    register_guild_management(lua, &game)?;

    // updateDailyRewardLastServerSave([timestamp])
    game.set(
        "updateDailyRewardLastServerSave",
        lua.create_function(|_, timestamp: Option<u64>| {
            let timestamp = timestamp.unwrap_or_else(crate::game::kv_store::now_seconds);
            with_world_mut(|w| crate::game::daily_reward::update_last_server_save(w, timestamp));
            Ok(true)
        })?,
    )?;

    // startRaid(name): a ReturnValue
    game.set(
        "startRaid",
        lua.create_function(|_, name: String| Ok(with_world_mut(|w| crate::game::raids::start(w, &name))))?,
    )?;

    // getMonsterTypeByName — lookup in MONSTER_TYPES or __monsterTypes
    game.set(
        "getMonsterTypeByName",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let name = match args.first() {
                Some(LuaValue::String(s)) => s.to_string_lossy().to_string(),
                _ => return Ok(LuaValue::Boolean(false)),
            };
            if let Some(monster_type) = get_monster_type(&name) {
                let mt_ref = LuaMonsterTypeRef(monster_type.name.clone());
                return Ok(LuaValue::UserData(lua.create_userdata(mt_ref)?));
            }
            if let Some(table) = find_named_table(lua, "__monsterTypes", &name)? {
                return Ok(LuaValue::Table(table));
            }
            Ok(LuaValue::Boolean(false))
        })?,
    )?;

    game.set(
        "getTalkActions",
        lua.create_function(|lua, ()| {
            let registered: LuaTable = lua.named_registry_value("__registered_talkactions")?;
            let by_words = lua.create_table()?;
            for talkaction in registered.sequence_values::<LuaTable>() {
                let talkaction = talkaction?;
                if let Some(words) = talkaction.get::<Option<String>>("_words")? {
                    by_words.set(words, talkaction)?;
                }
            }
            Ok(by_words)
        })?,
    )?;


    // Game.getMonstersByRace(race), Game.getMonstersByBestiaryStars(stars)
    for (name, value_of) in [
        ("getMonstersByRace", (|kind| kind.bestiary_race) as fn(&MonsterType) -> u8),
        ("getMonstersByBestiaryStars", |kind| kind.bestiary_stars),
    ] {
        game.set(
            name,
            lua.create_function(move |lua, wanted: LuaValue| {
                let wanted = unsigned(&wanted, 0xFF) as u8;
                // Only what has a race is in the bestiary.
                let mut found: Vec<_> = monster_types()
                    .filter(|(_, kind)| kind.race_id != 0 && !kind.is_boss && value_of(kind) == wanted)
                    .map(|(name, kind)| (kind.race_id, name.clone()))
                    .collect();
                found.sort_unstable();
                lua.create_sequence_from(found.into_iter().map(|(_, name)| LuaMonsterTypeRef(name)))
            })?,
        )?;
    }

    // The two removals always return 0, as in C++.
    game.set(
        "removeInfluencedMonster",
        lua.create_function(|_, (id, create): (u32, Option<bool>)| {
            with_world_mut(|w| forge_monsters::remove_influenced(w, id, create.unwrap_or(false)));
            Ok(0)
        })?,
    )?;
    game.set(
        "removeFiendishMonster",
        lua.create_function(|_, (id, create): (u32, Option<bool>)| {
            with_world_mut(|w| forge_monsters::remove_fiendish(w, id, create.unwrap_or(false)));
            Ok(0)
        })?,
    )?;
    game.set(
        "makeFiendishMonster",
        lua.create_function(|_, (id, replace): (Option<u32>, Option<bool>)| {
            let wanted = id.filter(|&id| id != 0);
            Ok(with_world_mut(|w| {
                forge_monsters::make_fiendish(w, wanted, replace.unwrap_or(false))
            })
            .flatten()
            .unwrap_or(0))
        })?,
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
                "creatureOnCombat",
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
                "playerOnChangeZone",
                "playerOnChangeHazard",
                "playerOnWalk",
                "playerOnThink",
                "mapOnLoad",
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
            .load("return Game.getReturnMessage(20)")
            .eval()
            .unwrap();
        assert_eq!(s, "Too far away.");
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
