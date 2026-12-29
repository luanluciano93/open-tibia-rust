//! Lua bindings for Position class.
//!
//! Maps to C++ `src/lua/functions/map/position_functions.cpp`. A position is a
//! table with the class as metatable; `data/libs/functions/position.lua` adds
//! the rest of the methods.

use mlua::prelude::*;

use super::game_functions::push_tile_ref;
use super::item_methods::{number, unsigned};
use super::zone_functions::zones_of_tile;
use crate::game::cast;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit::NOBODY;
use crate::io::appearances::is_registered_effect;
use crate::items::item_type::get_item_type;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::send_remove_magic_effect;
use crate::utils::definitions::Position;
use crate::world::pathfinding::path_to_range;

impl IntoLua for Position {
    fn into_lua(self, lua: &Lua) -> LuaResult<LuaValue> {
        make_position_table(lua, self).map(LuaValue::Table)
    }
}

impl FromLua for Position {
    fn from_lua(value: LuaValue, _: &Lua) -> LuaResult<Self> {
        position_from_value(&value)
    }
}

/// The table of a position (C++ `Lua::pushPosition`).
pub fn make_position_table(lua: &Lua, position: Position) -> LuaResult<LuaTable> {
    let table = lua.create_table_with_capacity(0, 4)?;
    table.raw_set("x", position.x)?;
    table.raw_set("y", position.y)?;
    table.raw_set("z", position.z)?;
    table.raw_set("stackpos", 0)?;
    if let Ok(registry) = lua.named_registry_value::<LuaTable>("__class_metatables") {
        table.set_metatable(registry.get::<Option<LuaTable>>("Position")?);
    }
    Ok(table)
}

/// C++ `Lua::getPosition`: what is missing counts as 0.
pub(crate) fn position_from_value(value: &LuaValue) -> LuaResult<Position> {
    let LuaValue::Table(table) = value else {
        return Err(LuaError::runtime(format!("position expected, got {}", value.type_name())));
    };
    let field = |name, max| -> LuaResult<u64> { Ok(unsigned(&table.get(name)?, max)) };
    Ok(Position::new(field("x", 0xFFFF)? as u16, field("y", 0xFFFF)? as u16, field("z", 0xFF)? as u8))
}

fn tile_blocks_projectile(map: &crate::world::map::Map, pos: Position) -> bool {
    let Some(tile) = map.get_tile(&pos) else {
        return false;
    };

    tile.ground
        .and_then(|ground_id| get_item_type(ground_id as u16))
        .is_some_and(|item_type| item_type.flags.block_projectile)
        || tile.items.iter().any(|item| {
            get_item_type(item.type_id).is_some_and(|item_type| item_type.flags.block_projectile)
        })
}

fn tile_has_ground_or_blocks_projectile(map: &crate::world::map::Map, pos: Position) -> bool {
    map.get_tile(&pos)
        .is_some_and(|tile| tile.ground.is_some() || tile_blocks_projectile(map, pos))
}

fn positions_are_adjacent(from: Position, to: Position) -> bool {
    (from.x as i32 - to.x as i32).abs() <= 1 && (from.y as i32 - to.y as i32).abs() <= 1
}

fn check_sight_line<F>(start: Position, destination: Position, blocks_projectile: &mut F) -> bool
where
    F: FnMut(Position) -> bool,
{
    if start.x == destination.x && start.y == destination.y {
        return true;
    }

    let mut x = start.x as i32;
    let mut y = start.y as i32;
    let target_x = destination.x as i32;
    let target_y = destination.y as i32;

    let delta_x = (target_x - x).abs();
    let step_x = if x < target_x { 1 } else { -1 };
    let delta_y = -(target_y - y).abs();
    let step_y = if y < target_y { 1 } else { -1 };
    let mut error = delta_x + delta_y;

    loop {
        let double_error = error * 2;
        if double_error >= delta_y {
            error += delta_y;
            x += step_x;
        }
        if double_error <= delta_x {
            error += delta_x;
            y += step_y;
        }

        if x == target_x && y == target_y {
            return true;
        }

        if blocks_projectile(Position::new(x as u16, y as u16, start.z)) {
            return false;
        }
    }
}

fn is_sight_clear_with<F, G>(
    from: Position,
    to: Position,
    same_floor: bool,
    blocks_projectile: &mut F,
    has_ground_or_blocks: &mut G,
) -> bool
where
    F: FnMut(Position) -> bool,
    G: FnMut(Position) -> bool,
{
    if same_floor && from.z != to.z {
        return false;
    }

    if from.z == to.z && (positions_are_adjacent(from, to) || (!same_floor && from.z == 0)) {
        return true;
    }

    if from.z > to.z && from.z - to.z > 1 {
        return false;
    }

    let sight_clear = check_sight_line(from, to, blocks_projectile);
    if same_floor || (from.z == to.z && sight_clear) {
        return sight_clear;
    }

    let mut start_z = if sight_clear && from.z <= to.z {
        from.z
    } else {
        if from.z == 0 {
            return false;
        }

        let raised_from = Position::new(from.x, from.y, from.z - 1);
        let raised_to = Position::new(to.x, to.y, to.z.saturating_sub(1));
        if has_ground_or_blocks(raised_from)
            || !check_sight_line(raised_from, raised_to, blocks_projectile)
        {
            return false;
        }

        if from.z > to.z {
            return true;
        }

        from.z - 1
    };

    while start_z != to.z {
        if has_ground_or_blocks(Position::new(to.x, to.y, start_z)) {
            return false;
        }
        start_z += 1;
    }

    true
}

/// C++ `Game::isSightClear`.
fn is_sight_clear(world: &GameWorld, from: Position, to: Position, same_floor: bool) -> bool {
    let map = world.map.read();
    is_sight_clear_with(
        from,
        to,
        same_floor,
        &mut |position| tile_blocks_projectile(&map, position),
        &mut |position| tile_has_ground_or_blocks_projectile(&map, position),
    )
}

/// Send to the player of the last argument, or to everybody near `center` when
/// the script did not pass that argument. `None` when it is not a player.
fn show(center: Position, player: Option<LuaValue>, message: WorldToPlayerMessage) -> Option<()> {
    let Some(player) = player else {
        return with_world(|world| world.broadcast_in_range(&center, 9, 7, message));
    };
    let id = player.as_userdata().and_then(|player| Some(player.borrow::<LuaPlayerRef>().ok()?.0));
    let sent = with_world(|world| {
        let id = id.filter(|id| world.players.contains_key(id))?;
        world.send_to_player(id, message);
        Some(())
    });
    if sent.flatten().is_none() {
        tracing::error!("Position effect: player not found");
    }
    sent.flatten()
}

/// C++ keeps the scripts from sending what the client does not know.
fn is_blocked(effect: u16, distance: bool) -> bool {
    let blocked = crate::config::get_boolean("warnUnsafeScripts") && !is_registered_effect(effect, distance);
    if blocked {
        let kind = if distance { "distance" } else { "magic" };
        tracing::warn!("An unregistered {kind} effect with id {effect} was blocked to prevent a client crash");
    }
    blocked
}

/// The last argument of an effect: absent, or what the script passed.
fn last(arguments: LuaMultiValue) -> Option<LuaValue> {
    arguments.into_iter().next()
}

fn magic_effect(position: Position, effect: &LuaValue, player: Option<LuaValue>, remove: bool) -> Option<bool> {
    let effect_id = unsigned(effect, 0xFFFF) as u16;
    if is_blocked(effect_id, false) {
        return Some(false);
    }
    let message = if remove {
        let mut packet = OutputMessage::new();
        send_remove_magic_effect(&mut packet, &position, effect_id);
        WorldToPlayerMessage::RawMessage { data: packet.to_raw() }
    } else {
        WorldToPlayerMessage::MagicEffect { position, effect_id, actor: 0 }
    };
    show(position, player, message).map(|()| true)
}

/// Sounds, as heard from the creature that makes them.
fn play(position: Position, sounds: [&LuaValue; 2], actor: &LuaValue) {
    let [main, secondary] = sounds.map(|sound| unsigned(sound, 0xFFFF) as u16);
    let actor = super::combat_functions::extract_creature_id(actor).unwrap_or(NOBODY);
    with_world(|world| cast::play_sounds(world, actor, position, main, secondary));
}

/// `position + other` and `position - other`.
fn combined(lua: &Lua, (a, b): (LuaTable, LuaTable), sign: i32) -> LuaResult<LuaTable> {
    let (left, right) = (position_from_value(&LuaValue::Table(a.clone()))?, position_from_value(&LuaValue::Table(b.clone()))?);
    let add = |left: i32, right: i32| left + sign * right;
    let table = make_position_table(
        lua,
        Position::new(
            add(left.x.into(), right.x.into()) as u16,
            add(left.y.into(), right.y.into()) as u16,
            add(left.z.into(), right.z.into()) as u8,
        ),
    )?;
    let stackpos = |table: &LuaTable| -> LuaResult<i64> { Ok(number(&table.get("stackpos")?).unwrap_or(0)) };
    let own = stackpos(&a)?;
    table.raw_set("stackpos", if own == 0 { stackpos(&b)? } else { own })?;
    Ok(table)
}

type PathArgs = (Position, Position, Option<i32>, Option<i32>, Option<bool>, Option<bool>, Option<i32>);

/// position:getPathTo(pos[, min = 0[, max = 1[, fullPathSearch = true[, clearSight = true[, maxSearchDist = 0]]]]])
fn path_to(lua: &Lua, (from, to, min, max, full, clear, _): PathArgs) -> LuaResult<LuaValue> {
    let (min, max) = (min.unwrap_or(0), max.unwrap_or(1));
    let path = with_world(|world| {
        // Without the full search it stays on its side of the target.
        let side = |from: u16, at: u16, to: u16| {
            full.unwrap_or(true) || (i32::from(at) - i32::from(to)) * (i32::from(from) - i32::from(to)) >= 0
        };
        let sees = |at| !clear.unwrap_or(true) || is_sight_clear(world, at, to, true);
        let accepts = |at: Position| side(from.x, at.x, to.x) && side(from.y, at.y, to.y) && sees(at);
        path_to_range(from, to, (min, max), &world.map.read(), accepts)
    });
    match path.flatten() {
        Some(path) => lua.create_sequence_from(path.into_iter().map(|step| step as u8)).map(LuaValue::Table),
        None => Ok(LuaValue::Boolean(false)),
    }
}

pub fn register_position(lua: &Lua) -> LuaResult<()> {
    // The class and the metatable of its objects are the same table, so what the
    // datapack defines in `Position` takes the place of what is here.
    let class = lua.create_table()?;
    class.set("__index", &class)?;
    class.set("__add", lua.create_function(|lua, sides| combined(lua, sides, 1))?)?;
    class.set("__sub", lua.create_function(|lua, sides| combined(lua, sides, -1))?)?;
    class.set("__eq", lua.create_function(|_, (a, b): (Position, Position)| Ok(a == b))?)?;

    class.set(
        "getDistance",
        lua.create_function(|_, (a, b): (Position, Position)| {
            Ok(a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)).max(a.z.abs_diff(b.z).into()))
        })?,
    )?;
    class.set("getPathTo", lua.create_function(path_to)?)?;
    // position:isSightClear(positionEx[, sameFloor = true])
    class.set(
        "isSightClear",
        lua.create_function(|_, (from, to, same_floor): (Position, Position, Option<bool>)| {
            let clear = with_world(|world| is_sight_clear(world, from, to, same_floor.unwrap_or(true)));
            Ok(clear.unwrap_or(false))
        })?,
    )?;
    class.set("getTile", lua.create_function(push_tile_ref)?)?;
    class.set("getZones", lua.create_function(|_, position: Position| Ok(zones_of_tile(position)))?)?;

    // position:sendMagicEffect(magicEffect[, player]), position:removeMagicEffect(...)
    for (name, remove) in [("sendMagicEffect", false), ("removeMagicEffect", true)] {
        class.set(
            name,
            lua.create_function(move |_, (position, effect, player): (Position, LuaValue, LuaMultiValue)| {
                Ok(magic_effect(position, &effect, last(player), remove))
            })?,
        )?;
    }
    // position:sendDistanceEffect(positionEx, distanceEffect[, player])
    class.set(
        "sendDistanceEffect",
        lua.create_function(
            |_, (from, to, effect, player): (Position, Position, LuaValue, LuaMultiValue)| {
                let effect_type = unsigned(&effect, 0xFFFF) as u16;
                if is_blocked(effect_type, true) {
                    return Ok(None);
                }
                let message = WorldToPlayerMessage::DistanceShoot { from, to, effect_type, actor: 0 };
                Ok(show(from, last(player), message).map(|()| true))
            },
        )?,
    )?;
    // position:sendSingleSoundEffect(soundId[, actor])
    class.set(
        "sendSingleSoundEffect",
        lua.create_function(|_, (position, sound, actor): (Position, LuaValue, LuaValue)| {
            play(position, [&sound, &LuaNil], &actor);
            Ok(true)
        })?,
    )?;
    // position:sendDoubleSoundEffect(mainSoundId, secondarySoundId[, actor])
    class.set(
        "sendDoubleSoundEffect",
        lua.create_function(
            |_, (position, main, secondary, actor): (Position, LuaValue, LuaValue, LuaValue)| {
                play(position, [&main, &secondary], &actor);
                Ok(true)
            },
        )?,
    )?;
    class.set(
        "toString",
        lua.create_function(|_, Position { x, y, z }: Position| Ok(format!("( {x}, {y}, {z} )")))?,
    )?;

    // Position([x = 0[, y = 0[, z = 0[, stackpos = 0]]]]), Position(position)
    let meta = lua.create_table()?;
    meta.set(
        "__call",
        lua.create_function(|lua, (_, x, y, z, stackpos): (LuaValue, LuaValue, LuaValue, LuaValue, LuaValue)| {
            let (position, stackpos) = match &x {
                LuaValue::Table(table) => (position_from_value(&x)?, table.get("stackpos")?),
                _ => {
                    let [x, y] = [&x, &y].map(|value| unsigned(value, 0xFFFF) as u16);
                    (Position::new(x, y, unsigned(&z, 0xFF) as u8), stackpos)
                }
            };
            let table = make_position_table(lua, position)?;
            table.raw_set("stackpos", number(&stackpos).unwrap_or(0))?;
            Ok(table)
        })?,
    )?;
    class.set_metatable(Some(meta));

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Position", &class)?;
    lua.globals().set("Position", class)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::functions::item_methods::tests::{run, with_script, PLAYER};
    use crate::world::tile::Tile;

    #[test]
    fn a_position_is_a_table_the_datapack_completes() {
        with_script(|lua, _| {
            run(
                lua,
                r#"
                local here = Position(100, 100, 7)
                assert(here == Position({ x = 100, y = 100, z = 7 }) and here ~= Position())
                assert(here.stackpos == 0 and Position(1, 2, 3, 4).stackpos == 4 and Position(5, 5).z == 0)
                here.x = here.x + 1
                assert(here + Position(1, 2, 1, 3) == Position(102, 102, 8))
                assert((here + Position(1, 2, 1, 3)).stackpos == 3)
                assert(here - Position(1, 0, 0) == Position(100, 100, 7))
                assert(here:getDistance(Position(103, 101, 11)) == 4, "the floors count")
                assert(here:toString() == "( 101, 100, 7 )" and here.nothing == nil)
                assert(Position(100.7, "20", -1) == Position(100, 20, 0))
                function Position:getTile() return "datapack" end
                assert(here:getTile() == "datapack")
                "#,
            );
        });
    }

    #[test]
    fn a_path_goes_around_the_missing_tiles() {
        with_script(|lua, world| {
            for (x, y) in [(101, 100), (102, 100), (102, 101), (102, 102), (101, 102), (100, 102)] {
                world.map.write().set_tile(Tile::new(Position::new(x, y, 7)));
            }
            run(
                lua,
                r#"
                local from, to = Position(100, 100, 7), Position(100, 102, 7)
                local at = Position(100, 100, 7)
                local steps = { [0] = { 0, -1 }, { 1, 0 }, { 0, 1 }, { -1, 0 }, { -1, 1 }, { 1, 1 }, { -1, -1 }, { 1, -1 } }
                for _, direction in ipairs(from:getPathTo(to, 0, 0)) do
                    at.x, at.y = at.x + steps[direction][1], at.y + steps[direction][2]
                    assert(Tile(at), "on the map")
                end
                assert(at == to)
                assert(#from:getPathTo(Position(101, 101, 7)) == 0, "beside it already")
                assert(from:getPathTo(Position(100, 200, 7)) == false)
                assert(from:isSightClear(to) and not from:isSightClear(Position(100, 102, 8)))
                "#,
            );
        });
    }

    #[test]
    fn effects_and_sounds_reach_who_they_should() {
        with_script(|lua, world| {
            world.spatial.insert(PLAYER, &Position::new(100, 100, 7));
            let (sender, mut sent) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(PLAYER, sender);
            let mut last = |script: &str| {
                run(lua, script);
                let data = match sent.try_recv().unwrap() {
                    WorldToPlayerMessage::RawMessage { data } => data.to_vec(),
                    WorldToPlayerMessage::MagicEffect { effect_id, .. } => vec![effect_id as u8],
                    _ => panic!("not an effect"),
                };
                assert!(sent.try_recv().is_err());
                data
            };
            run(lua, "configManager = nil here = Position(100, 100, 7)");
            assert_eq!(last("assert(here:sendMagicEffect(3, player))"), [3]);
            assert_eq!(last("assert(here:sendMagicEffect(4)) assert(here:sendMagicEffect(4, nil) == nil)"), [4]);
            assert_eq!(last("here:removeMagicEffect(4)"), [0x84, 100, 0, 100, 0, 7, 4, 0]);
            let own = [0x83, 100, 0, 100, 0, 7, 6, 1, 0xE8, 3];
            assert_eq!(last("here:sendSingleSoundEffect(1000, player)"), [&own[..], &[0]].concat());
            let second = [7, 1, 1, 0xE9, 3, 0];
            assert_eq!(last("here:sendDoubleSoundEffect(1000, 1001, player)"), [&own[..], &second].concat());
            run(lua, "assert(here:sendSingleSoundEffect(0, player))");
        });
    }
}
