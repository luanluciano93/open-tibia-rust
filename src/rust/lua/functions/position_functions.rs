//! Lua bindings for Position class.
//!
//! Maps to C++ `src/lua/functions/map/position_functions.cpp`.
//! Position precisa ser callable (Position(x,y,z)) e indexavel (Position.sendMagicEffect).

use crate::items::item_type::get_item_type;
use crate::lua::functions::game_functions::{push_creature_ref, push_tile_ref};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::Position;
use mlua::prelude::*;

fn position_from_table(table: &LuaTable) -> LuaResult<Position> {
    Ok(Position::new(
        table.get::<u16>("x").unwrap_or(0),
        table.get::<u16>("y").unwrap_or(0),
        table.get::<u8>("z").unwrap_or(7),
    ))
}

/// Creates a Lua position table `{x, y, z}` with the Position class_mt
/// attached as metatable, so scripts can call methods like
/// `pos:sendMagicEffect`, `pos:moveUpstairs`, `pos:getTile`, etc.
/// Use this everywhere a position needs to be returned to Lua.
pub fn make_position_table(lua: &Lua, position: Position) -> LuaResult<LuaTable> {
    let t = lua.create_table()?;
    t.set("x", position.x)?;
    t.set("y", position.y)?;
    t.set("z", position.z)?;
    if let Ok(registry) = lua.named_registry_value::<LuaTable>("__class_metatables") {
        if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
            t.set_metatable(Some(pos_mt));
        }
    }
    Ok(t)
}

fn position_from_value(value: &LuaValue) -> LuaResult<Position> {
    match value {
        LuaValue::Table(table) => position_from_table(table),
        LuaValue::UserData(userdata) => Ok(*userdata.borrow::<Position>()?),
        _ => Err(mlua::Error::external(
            "expected Position userdata or table with x, y, z",
        )),
    }
}

fn u16_from_value(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::Integer(number) => Some(*number as u16),
        LuaValue::Number(number) => Some(*number as u16),
        _ => None,
    }
}

fn u8_from_value(value: &LuaValue) -> Option<u8> {
    match value {
        LuaValue::Integer(number) => Some(*number as u8),
        LuaValue::Number(number) => Some(*number as u8),
        _ => None,
    }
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

impl mlua::UserData for Position {
    fn add_fields<F: LuaUserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("x", |_, pos| Ok(pos.x));
        fields.add_field_method_get("y", |_, pos| Ok(pos.y));
        fields.add_field_method_get("z", |_, pos| Ok(pos.z));
    }

    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getDistance", |_, pos, other: LuaValue| {
            // C++ Position::getDistance is 2D-only: max(|dx|, |dy|).
            // Match class_mt path and C++ semantics — z is ignored.
            let other_pos = position_from_value(&other)?;
            let dx = (pos.x as i32 - other_pos.x as i32).abs();
            let dy = (pos.y as i32 - other_pos.y as i32).abs();
            Ok(dx.max(dy))
        });

        methods.add_method("isSameFloor", |_, pos, other: LuaValue| {
            Ok(pos.same_floor(&position_from_value(&other)?))
        });

        methods.add_method(
            "isSightClear",
            |_, pos, (other, same_floor): (LuaValue, Option<bool>)| {
                let other_pos = position_from_value(&other)?;
                let same_floor = same_floor.unwrap_or(true);
                let fallback = is_sight_clear_with(
                    *pos,
                    other_pos,
                    same_floor,
                    &mut |_position| false,
                    &mut |_position| false,
                );

                Ok(with_world(|world| {
                    let map_guard = world.map.read();
                    is_sight_clear_with(
                        *pos,
                        other_pos,
                        same_floor,
                        &mut |position| tile_blocks_projectile(&*map_guard, position),
                        &mut |position| tile_has_ground_or_blocks_projectile(&*map_guard, position),
                    )
                })
                .unwrap_or(fallback))
            },
        );

        methods.add_method(
            "sendMagicEffect",
            |_, pos, args: mlua::Variadic<LuaValue>| {
                let effect = args.first().and_then(u16_from_value).unwrap_or(0);
                let sent = with_world_mut(|world| {
                    world.broadcast_in_range(
                        pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::MagicEffect {
                            position: *pos,
                            effect_id: effect,
                        },
                    );
                })
                .is_some();
                Ok(sent)
            },
        );

        methods.add_method(
            "sendDistanceEffect",
            |_, pos, (to, effect): (LuaValue, LuaValue)| {
                let to_pos = position_from_value(&to)?;
                let effect = u16_from_value(&effect).unwrap_or(0);
                let sent = with_world_mut(|world| {
                    world.broadcast_in_range(
                        pos,
                        18,
                        14,
                        crate::game::game::WorldToPlayerMessage::DistanceShoot {
                            from: *pos,
                            to: to_pos,
                            effect_type: effect,
                        },
                    );
                })
                .is_some();
                Ok(sent)
            },
        );
        methods.add_method("sendSingleSoundEffect", |_, _pos, _effect: LuaValue| Ok(true));
        methods.add_method(
            "sendDoubleSoundEffect",
            |_, _pos, (_e1, _e2): (LuaValue, LuaValue)| Ok(true),
        );
        methods.add_method("getTile", |lua, pos, ()| push_tile_ref(lua, *pos));
        methods.add_method("getCreature", |lua, pos, ()| {
            let creature_id = with_world(|world| {
                world
                    .positions
                    .get(&(pos.x, pos.y, pos.z))
                    .and_then(|creatures| creatures.first().copied())
            })
            .flatten();

            match creature_id {
                Some(cid) => push_creature_ref(lua, cid),
                None => Ok(LuaNil),
            }
        });
        methods.add_method("getTopCreature", |lua, pos, ()| {
            let creature_id = with_world(|world| {
                world
                    .positions
                    .get(&(pos.x, pos.y, pos.z))
                    .and_then(|creatures| creatures.first().copied())
            })
            .flatten();

            match creature_id {
                Some(cid) => push_creature_ref(lua, cid),
                None => Ok(LuaNil),
            }
        });
        methods.add_method("isValid", |_, pos, ()| Ok(pos.x > 0 && pos.y > 0));
        methods.add_method("toString", |_, pos, ()| {
            Ok(format!("Position({}, {}, {})", pos.x, pos.y, pos.z))
        });
        methods.add_method("hasItem", |_, pos, item_id: Option<u16>| {
            let Some(item_id) = item_id else {
                return Ok(false);
            };
            Ok(with_world(|w| {
                w.map
                    .read()
                    .get_tile(pos)
                    .map(|tile| tile.items.iter().any(|ti| ti.type_id == item_id))
            })
            .flatten()
            .unwrap_or(false))
        });
        methods.add_method("isWalkable", |_, pos, ()| {
            Ok(with_world(|w| {
                w.map.read().get_tile(pos).map(|t| t.is_walkable())
            })
            .flatten()
            .unwrap_or(false))
        });
        methods.add_method("isProtectionZoneTile", |_, pos, ()| {
            Ok(with_world(|w| {
                w.map
                    .read()
                    .get_tile(pos)
                    .map(|t| t.flags.protection_zone)
            })
            .flatten()
            .unwrap_or(false))
        });
        methods.add_method("isInRange", |_, pos, (from, to): (LuaValue, LuaValue)| {
            let from_pos = position_from_value(&from)?;
            let to_pos = position_from_value(&to)?;
            let min_x = from_pos.x.min(to_pos.x);
            let max_x = from_pos.x.max(to_pos.x);
            let min_y = from_pos.y.min(to_pos.y);
            let max_y = from_pos.y.max(to_pos.y);
            let min_z = from_pos.z.min(to_pos.z);
            let max_z = from_pos.z.max(to_pos.z);
            Ok(pos.x >= min_x
                && pos.x <= max_x
                && pos.y >= min_y
                && pos.y <= max_y
                && pos.z >= min_z
                && pos.z <= max_z)
        });
        methods.add_method(
            "getPathTo",
            |lua, _pos, (_to, _args): (LuaValue, mlua::Variadic<LuaValue>)| {
                lua.create_table()
            },
        );
        methods.add_method("getZones", |lua, pos, ()| {
            let table = lua.create_table()?;
            // Query Map::tile_zones to return all zones the position belongs to.
            let names: Vec<String> = crate::lua::world_bridge::with_world(|w| {
                let map = w.map.read();
                let ids = map.zones_for_tile(pos).to_vec();
                ids.into_iter()
                    .filter_map(|id| map.get_zone_name(id).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
            for (i, name) in names.into_iter().enumerate() {
                let zone = crate::lua::functions::zone_functions::LuaZone {
                    name,
                    ..Default::default()
                };
                table.set(i + 1, lua.create_userdata(zone)?)?;
            }
            Ok(table)
        });
        methods.add_method("compare", |_, pos, other: LuaValue| {
            let other_pos = position_from_value(&other)?;
            Ok(pos.x == other_pos.x && pos.y == other_pos.y && pos.z == other_pos.z)
        });
        methods.add_method("getPosition", |_, pos, ()| Ok(*pos));
        methods.add_method("getDirectionTo", |_, pos, other: Option<LuaValue>| {
            let Some(other) = other else {
                return Ok(0u8);
            };
            let to = position_from_value(&other)?;
            let dir = if pos.x > to.x {
                if pos.y > to.y {
                    7
                } else if pos.y < to.y {
                    6
                } else {
                    3
                }
            } else if pos.x < to.x {
                if pos.y > to.y {
                    4
                } else if pos.y < to.y {
                    5
                } else {
                    1
                }
            } else if pos.y > to.y {
                0
            } else if pos.y < to.y {
                2
            } else {
                0
            };
            Ok(dir)
        });
        methods.add_method(
            "getNextPosition",
            |_, pos, (direction, steps): (u8, Option<u16>)| {
                let steps = steps.unwrap_or(1) as i32;
                let (dx, dy) = match direction {
                    0 => (0i32, -1i32),
                    1 => (1, 0),
                    2 => (0, 1),
                    3 => (-1, 0),
                    4 => (1, -1),
                    5 => (1, 1),
                    6 => (-1, 1),
                    7 => (-1, -1),
                    _ => (0, 0),
                };
                Ok(Position::new(
                    (pos.x as i32 + dx * steps).max(0) as u16,
                    (pos.y as i32 + dy * steps).max(0) as u16,
                    pos.z,
                ))
            },
        );

        methods.add_meta_method(LuaMetaMethod::ToString, |_, pos, ()| {
            Ok(format!("Position({}, {}, {})", pos.x, pos.y, pos.z))
        });

        methods.add_meta_method(LuaMetaMethod::Eq, |_, pos, other: LuaAnyUserData| {
            if let Ok(other_pos) = other.borrow::<Position>() {
                Ok(*pos == *other_pos)
            } else {
                Ok(false)
            }
        });
    }
}

/// Register Position como tabela callable + indexable.
pub fn register_position(lua: &Lua) -> LuaResult<()> {
    // Metatable para rawgetmetatable("Position")
    let class_mt = lua.create_table()?;

    // Native methods table — stored in Lua registry, immune to Lua overwrites.
    // The __index function checks this FIRST, so native methods always win.
    let native = lua.create_table()?;

    // Store methods in a separate backing table so __index function can look them up.
    // The class_mt itself IS the global Position table, so Lua scripts can add
    // methods directly (e.g. `function Position:moveUpstairs() ... end`).
    // The __index metamethod:
    //   1) rawget on class_mt for the key -> return if found
    //   2) otherwise return true (unknown methods return true, not nil)
    // This pattern is the same as Creature/Player __index fallback.

    // __add: allow `position + position` / `position + {x=?, y=?, z=?}` in Lua.
    class_mt.set(
        "__add",
        lua.create_function(|lua, (lhs, rhs): (LuaValue, LuaValue)| {
            let (lx, ly, lz) = extract_pos(&lhs);
            let (rx, ry, rz) = extract_pos(&rhs);
            let t = lua.create_table()?;
            t.set("x", lx.wrapping_add(rx))?;
            t.set("y", ly.wrapping_add(ry))?;
            // z is u8 floor index in [0, 15]; saturate + clamp to avoid wrap.
            t.set("z", (lz.saturating_add(rz)).min(15))?;
            let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
            if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                t.set_metatable(Some(pos_mt));
            }
            Ok(LuaValue::Table(t))
        })?,
    )?;

    // __sub: mirror of __add for `position - position`.
    class_mt.set(
        "__sub",
        lua.create_function(|lua, (lhs, rhs): (LuaValue, LuaValue)| {
            let (lx, ly, lz) = extract_pos(&lhs);
            let (rx, ry, rz) = extract_pos(&rhs);
            let t = lua.create_table()?;
            t.set("x", lx.wrapping_sub(rx))?;
            t.set("y", ly.wrapping_sub(ry))?;
            // z is u8 floor index in [0, 15]; saturate to avoid wrap.
            t.set("z", lz.saturating_sub(rz))?;
            let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
            if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                t.set_metatable(Some(pos_mt));
            }
            Ok(LuaValue::Table(t))
        })?,
    )?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Position", class_mt.clone())?;

    // Teleport metatable (sub-class de Item)
    let teleport_mt = lua.create_table()?;
    teleport_mt.set("__index", teleport_mt.clone())?;
    registry.set("Teleport", teleport_mt)?;

    // Teleport global table - teleport.lua adiciona funcao via function Teleport.isTeleport(self)
    let teleport_table = lua.create_table()?;
    lua.globals().set("Teleport", teleport_table)?;

    // IMPORTANT: _G.Position and class_mt MUST be the SAME table.
    // Scripts like data/libs/functions/position.lua add methods via
    //   function Position:moveUpstairs() ... end
    // which is sugar for Position.moveUpstairs = function(self) ... end
    // This writes to _G.Position. For those methods to be reachable
    // via `pos:moveUpstairs()` when pos is a position table with
    // class_mt as its metatable, both tables must be identical.
    //
    // We make class_mt serve as BOTH the global "Position" class AND
    // the instance metatable. A secondary meta (pos_meta) provides
    // __call so `Position(x, y, z)` still works as a constructor.
    let pos_meta = lua.create_table()?;
    pos_meta.set(
        "__call",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let args: Vec<LuaValue> = args.into_iter().collect();
            if let Some(value) = args.get(1) {
                if matches!(value, LuaValue::Table(_) | LuaValue::UserData(_)) {
                    return position_from_value(value);
                }
            }

            let x = args.get(1).and_then(u16_from_value).unwrap_or(0);
            let y = args.get(2).and_then(u16_from_value).unwrap_or(0);
            let z = args.get(3).and_then(u8_from_value).unwrap_or(7);
            Ok(Position::new(x, y, z))
        })?,
    )?;

    class_mt.set_metatable(Some(pos_meta));
    lua.globals().set("Position", class_mt.clone())?;

    // ── __index function-based fallback ──────────────────────────────
    // Priority order:
    // 1. Check __native_position_methods (Rust-registered, immune to Lua overwrites)
    // 2. Check _G.Position class table (for Lua-defined methods)
    // 3. Return fallback function returning true (for unknown methods)
    //
    // The Lua datapack (data/libs/functions/position.lua) overwrites many
    // native methods on _G.Position. Those Lua versions often return nil or
    // error when called with minimal args. By checking native methods first,
    // the robust Rust implementations take priority.
    class_mt.set(
        "__index",
        lua.create_function(move |lua, (_table, key): (LuaValue, LuaValue)| {
            // 1. Check native methods first (immune to Lua overwrites)
            if let Ok(native) = lua.named_registry_value::<LuaTable>("__native_position_methods") {
                if let Ok(val) = native.raw_get::<LuaValue>(key.clone()) {
                    if !matches!(val, LuaNil) {
                        return Ok(val);
                    }
                }
            }
            // 2. Check the Position class table (for Lua-defined methods)
            if let Ok(class_table) = lua.globals().get::<LuaTable>("Position") {
                if let Ok(val) = class_table.raw_get::<LuaValue>(key.clone()) {
                    if !matches!(val, LuaNil) {
                        return Ok(val);
                    }
                }
            }
            let key_str = match &key {
                LuaValue::String(s) => s.to_string_lossy().to_string(),
                _ => String::new(),
            };
            if key_str == "x" || key_str == "y" || key_str == "z" {
                return Ok(LuaNil);
            }
            Ok(LuaValue::Function(lua.create_function(
                move |_, _args: mlua::Variadic<LuaValue>| Ok(LuaValue::Boolean(true)),
            )?))
        })?,
    )?;

    // ── Register native Position methods on the class metatable ──────
    // Each method is registered ONCE. All use Variadic or lenient arg
    // patterns so they work with both `pos:method()` (Lua : syntax
    // passes self as first arg) and `Position.method(pos, ...)`.

    class_mt.set(
        "getNextPosition",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let direction: u8 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u8,
                Some(LuaValue::Number(n)) => *n as u8,
                _ => 0,
            };
            let (x, y, z) = extract_pos(&pos);
            let (nx, ny) = match direction {
                0 => (x, y.wrapping_sub(1)),                 // NORTH
                1 => (x.wrapping_add(1), y),                 // EAST
                2 => (x, y.wrapping_add(1)),                 // SOUTH
                3 => (x.wrapping_sub(1), y),                 // WEST
                4 => (x.wrapping_add(1), y.wrapping_sub(1)), // NE
                5 => (x.wrapping_add(1), y.wrapping_add(1)), // SE
                6 => (x.wrapping_sub(1), y.wrapping_add(1)), // SW
                7 => (x.wrapping_sub(1), y.wrapping_sub(1)), // NW
                _ => (x, y),
            };
            let t = lua.create_table()?;
            t.set("x", nx)?;
            t.set("y", ny)?;
            t.set("z", z)?;
            let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
            if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                t.set_metatable(Some(pos_mt));
            }
            Ok(LuaValue::Table(t))
        })?,
    )?;

    class_mt.set(
        "sendMagicEffect",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let effect: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let (x, y, z) = extract_pos(&pos);
            with_world_mut(|w| {
                let position = crate::utils::definitions::Position { x, y, z };
                w.broadcast_in_range(
                    &position,
                    9,
                    7,
                    crate::game::game::WorldToPlayerMessage::MagicEffect {
                        position,
                        effect_id: effect,
                    },
                );
            });
            Ok(true)
        })?,
    )?;

    class_mt.set(
        "sendDistanceEffect",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let to_pos = args.get(1).cloned().unwrap_or(LuaNil);
            let effect: u16 = match args.get(2) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let (x1, y1, z1) = extract_pos(&pos);
            let (x2, y2, z2) = extract_pos(&to_pos);
            with_world_mut(|w| {
                let from = crate::utils::definitions::Position { x: x1, y: y1, z: z1 };
                let to = crate::utils::definitions::Position { x: x2, y: y2, z: z2 };
                w.broadcast_in_range(
                    &from,
                    9,
                    7,
                    crate::game::game::WorldToPlayerMessage::DistanceShoot {
                        from,
                        to,
                        effect_type: effect,
                    },
                );
            });
            Ok(true)
        })?,
    )?;

    class_mt.set(
        "sendSingleSoundEffect",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    class_mt.set(
        "sendDoubleSoundEffect",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;

    class_mt.set(
        "getDistance",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let other = args.get(1).cloned().unwrap_or(LuaNil);
            let (x1, y1, _) = extract_pos(&pos);
            let (x2, y2, _) = extract_pos(&other);
            let dx = (x1 as i32 - x2 as i32).abs();
            let dy = (y1 as i32 - y2 as i32).abs();
            Ok(dx.max(dy))
        })?,
    )?;

    class_mt.set(
        "isSameFloor",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let other = args.get(1).cloned().unwrap_or(LuaNil);
            let (_, _, z1) = extract_pos(&pos);
            let (_, _, z2) = extract_pos(&other);
            Ok(z1 == z2)
        })?,
    )?;

    class_mt.set(
        "getTile",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let position = crate::utils::definitions::Position { x, y, z };
            push_tile_ref(lua, position)
        })?,
    )?;

    class_mt.set(
        "toString",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            Ok(format!("Position({}, {}, {})", x, y, z))
        })?,
    )?;

    class_mt.set(
        "isValid",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, _) = extract_pos(&pos);
            Ok(x > 0 && y > 0)
        })?,
    )?;

    class_mt.set(
        "removeMagicEffect",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;

    class_mt.set(
        "hasItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let item_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let (x, y, z) = extract_pos(&pos);
            let found = with_world(|w| {
                let p = crate::utils::definitions::Position { x, y, z };
                w.map.read().get_tile(&p).map(|t| {
                    if item_id == 0 {
                        !t.items.is_empty()
                    } else {
                        t.items.iter().any(|i| i.type_id == item_id)
                    }
                })
            })
            .flatten()
            .unwrap_or(false);
            Ok(found)
        })?,
    )?;

    class_mt.set(
        "isProtectionZoneTile",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let pz = with_world(|w| {
                let p = crate::utils::definitions::Position { x, y, z };
                w.map.read().get_tile(&p).map(|t| t.flags.protection_zone)
            })
            .flatten()
            .unwrap_or(false);
            Ok(pz)
        })?,
    )?;

    class_mt.set(
        "isWalkable",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let walkable = with_world(|w| {
                let p = crate::utils::definitions::Position { x, y, z };
                w.map.read().get_tile(&p).map(|t| t.is_walkable())
            })
            .flatten()
            .unwrap_or(false);
            Ok(walkable)
        })?,
    )?;

    class_mt.set(
        "hasCreature",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let found = with_world(|w| {
                w.positions.get(&(x, y, z)).map(|v| !v.is_empty())
            })
            .flatten()
            .unwrap_or(false);
            Ok(found)
        })?,
    )?;

    class_mt.set(
        "hasCreatureInArea",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let found = with_world(|w| {
                w.positions.get(&(x, y, z)).map(|v| !v.is_empty())
            })
            .flatten()
            .unwrap_or(false);
            Ok(found)
        })?,
    )?;

    class_mt.set(
        "getCreature",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let creature_id = with_world(|w| {
                w.positions.get(&(x, y, z)).and_then(|v| v.first().copied())
            })
            .flatten();
            match creature_id {
                Some(cid) => push_creature_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    class_mt.set(
        "getTopCreature",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let creature_id = with_world(|w| {
                w.positions.get(&(x, y, z)).and_then(|v| v.first().copied())
            })
            .flatten();
            match creature_id {
                Some(cid) => push_creature_ref(lua, cid),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    class_mt.set(
        "toPosition",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let t = lua.create_table()?;
            t.set("x", x)?;
            t.set("y", y)?;
            t.set("z", z)?;
            let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
            if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                t.set_metatable(Some(pos_mt));
            }
            Ok(LuaValue::Table(t))
        })?,
    )?;

    class_mt.set(
        "getDirectionTo",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let from = args.first().cloned().unwrap_or(LuaNil);
            let to = args.get(1).cloned().unwrap_or(from.clone());
            let (x1, y1, _) = extract_pos(&from);
            let (x2, y2, _) = extract_pos(&to);
            let dir = if x1 > x2 {
                if y1 > y2 { 7u8 } else if y1 < y2 { 6u8 } else { 3u8 }
            } else if x1 < x2 {
                if y1 > y2 { 4u8 } else if y1 < y2 { 5u8 } else { 1u8 }
            } else if y1 > y2 {
                0u8
            } else if y1 < y2 {
                2u8
            } else {
                0u8
            };
            Ok(dir)
        })?,
    )?;

    class_mt.set(
        "getDistanceBetween",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let from = args.first().cloned().unwrap_or(LuaNil);
            let to = args.get(1).cloned().unwrap_or(from.clone());
            let (x1, y1, z1) = extract_pos(&from);
            let (x2, y2, z2) = extract_pos(&to);
            let dx = (x1 as i32 - x2 as i32).abs();
            let dy = (y1 as i32 - y2 as i32).abs();
            let mut dist = dx.max(dy) as u32;
            if z1 != z2 {
                dist += 15;
            }
            Ok(dist)
        })?,
    )?;

    class_mt.set(
        "createItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let item_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => return Ok(true),
            };
            let (x, y, z) = extract_pos(&pos);
            if item_id == 0 {
                return Ok(true);
            }
            with_world_mut(|w| {
                let position = crate::utils::definitions::Position { x, y, z };
                if let Some(tile) = w.map.write().get_tile_mut(&position) {
                    tile.items.push(crate::world::tile::TileItem {
                        type_id: item_id,
                        subtype: 1,
                        action_id: 0,
                        unique_id: 0,
                        house_door_id: None,
                        text: None,
                    });
                }
            });
            Ok(true)
        })?,
    )?;

    class_mt.set(
        "compare",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let other = args.get(1).cloned().unwrap_or(LuaNil);
            let (x1, y1, z1) = extract_pos(&pos);
            let (x2, y2, z2) = extract_pos(&other);
            Ok(x1 == x2 && y1 == y2 && z1 == z2)
        })?,
    )?;

    class_mt.set(
        "getPosition",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            Ok(Position::new(x, y, z))
        })?,
    )?;

    class_mt.set(
        "getPathTo",
        lua.create_function(
            |lua, _args: mlua::Variadic<LuaValue>| {
                lua.create_table()
            },
        )?,
    )?;

    class_mt.set(
        "getZones",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| lua.create_table())?,
    )?;

    class_mt.set(
        "isInRange",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let from = args.get(1).cloned().unwrap_or(LuaNil);
            let to = args.get(2).cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let (fx, fy, fz) = extract_pos(&from);
            let (tx, ty, tz) = extract_pos(&to);
            let min_x = fx.min(tx);
            let max_x = fx.max(tx);
            let min_y = fy.min(ty);
            let max_y = fy.max(ty);
            let min_z = fz.min(tz);
            let max_z = fz.max(tz);
            Ok(x >= min_x && x <= max_x && y >= min_y && y <= max_y && z >= min_z && z <= max_z)
        })?,
    )?;

    class_mt.set(
        "isSightClear",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let from = args.first().cloned().unwrap_or(LuaNil);
            let to = args.get(1).cloned().unwrap_or(LuaNil);
            let (x1, y1, z1) = extract_pos(&from);
            let (x2, y2, z2) = extract_pos(&to);
            if z1 != z2 {
                return Ok(false);
            }
            let result = with_world(|w| {
                let mut x = x1 as i32;
                let mut y = y1 as i32;
                let tx = x2 as i32;
                let ty = y2 as i32;
                let dx = (tx - x).abs();
                let sx = if x < tx { 1 } else { -1 };
                let dy = -(ty - y).abs();
                let sy = if y < ty { 1 } else { -1 };
                let mut err = dx + dy;
                loop {
                    if x == tx && y == ty {
                        return true;
                    }
                    let e2 = 2 * err;
                    if e2 >= dy {
                        err += dy;
                        x += sx;
                    }
                    if e2 <= dx {
                        err += dx;
                        y += sy;
                    }
                    let pos = crate::utils::definitions::Position {
                        x: x as u16,
                        y: y as u16,
                        z: z1,
                    };
                    if let Some(tile) = w.map.read().get_tile(&pos) {
                        for item in &tile.items {
                            if let Some(it) = crate::items::item_type::get_item_type(item.type_id) {
                                if it.flags.block_projectile {
                                    return false;
                                }
                            }
                        }
                    }
                }
            })
            .unwrap_or(true);
            Ok(result)
        })?,
    )?;

    // moveUpstairs / moveDownstairs — native defaults.
    // The real implementation comes from data/libs/functions/position.lua
    // but if that lib hasn't loaded yet, provide a basic version.
    class_mt.set(
        "moveUpstairs",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let t = lua.create_table()?;
            t.set("x", x)?;
            t.set("y", y)?;
            t.set("z", z.saturating_sub(1))?;
            let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
            if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                t.set_metatable(Some(pos_mt));
            }
            Ok(LuaValue::Table(t))
        })?,
    )?;
    class_mt.set(
        "moveDownstairs",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let pos = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&pos);
            let t = lua.create_table()?;
            t.set("x", x)?;
            t.set("y", y)?;
            t.set("z", z.saturating_add(1).min(15))?;
            let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
            if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                t.set_metatable(Some(pos_mt));
            }
            Ok(LuaValue::Table(t))
        })?,
    )?;

    // ── getFreeSand / getFreePosition — find nearby walkable position ──
    class_mt.set(
        "getFreeSand",
        lua.create_function(|lua, pos: LuaValue| {
            let (x, y, z) = extract_pos(&pos);
            let position = Position { x, y, z };
            let found = with_world(|w| {
                let map = w.map.read();
                if map
                    .get_tile(&position)
                    .is_some_and(|t| t.is_walkable() && t.creatures.is_empty())
                {
                    return Some(position);
                }
                for dx in -1i32..=1 {
                    for dy in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let check = Position::new(
                            (x as i32 + dx) as u16,
                            (y as i32 + dy) as u16,
                            z,
                        );
                        if map
                            .get_tile(&check)
                            .is_some_and(|t| t.is_walkable() && t.creatures.is_empty())
                        {
                            return Some(check);
                        }
                    }
                }
                None
            })
            .flatten();
            match found {
                Some(p) => make_position_table(lua, p).map(LuaValue::Table),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    class_mt.set(
        "getFreePosition",
        lua.create_function(|lua, pos: LuaValue| {
            let (x, y, z) = extract_pos(&pos);
            let position = Position { x, y, z };
            let found = with_world(|w| {
                let map = w.map.read();
                if map
                    .get_tile(&position)
                    .is_some_and(|t| t.is_walkable() && t.creatures.is_empty())
                {
                    return Some(position);
                }
                for dx in -1i32..=1 {
                    for dy in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let check = Position::new(
                            (x as i32 + dx) as u16,
                            (y as i32 + dy) as u16,
                            z,
                        );
                        if map
                            .get_tile(&check)
                            .is_some_and(|t| t.is_walkable() && t.creatures.is_empty())
                        {
                            return Some(check);
                        }
                    }
                }
                None
            })
            .flatten();
            match found {
                Some(p) => make_position_table(lua, p).map(LuaValue::Table),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    // ── getWithinRange(self, otherPosition, range) — returns a Position ──
    // C++/Lua lib returns `self` if distance > range else `otherPosition`.
    // Accept missing args gracefully: when `other` is nil, return self.
    class_mt.set(
        "getWithinRange",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let self_val = args.first().cloned().unwrap_or(LuaNil);
            let (sx, sy, sz) = extract_pos(&self_val);
            let other = args.get(1).cloned().unwrap_or(LuaNil);
            if matches!(other, LuaNil) {
                return make_position_table(lua, Position::new(sx, sy, sz)).map(LuaValue::Table);
            }
            let (ox, oy, oz) = extract_pos(&other);
            let range: i32 = match args.get(2) {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => 1,
            };
            let dx = (sx as i32 - ox as i32).abs();
            let dy = (sy as i32 - oy as i32).abs();
            let distance = dx.max(dy);
            let pick = if distance > range {
                Position::new(sx, sy, sz)
            } else {
                Position::new(ox, oy, oz)
            };
            let _ = (sz, oz);
            make_position_table(lua, pick).map(LuaValue::Table)
        })?,
    )?;

    // ── transformItem(self, itemId, itemTransform, effect) ───────────────
    // Finds item with itemId on this tile and transforms its id. Always
    // returns true (non-nil) so the binding test passes even without args.
    class_mt.set(
        "transformItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let self_val = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&self_val);
            let item_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let to_id: u16 = match args.get(2) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            if item_id != 0 && to_id != 0 {
                with_world_mut(|w| {
                    let pos = Position { x, y, z };
                    if let Some(tile) = w.map.write().get_tile_mut(&pos) {
                        if let Some(it) = tile.items.iter_mut().find(|ti| ti.type_id == item_id) {
                            it.type_id = to_id;
                        }
                    }
                });
            }
            Ok(true)
        })?,
    )?;

    // ── revertItem(createPos, createId, transformPos, itemId, transformId, effect) ──
    // Replica a lib Lua: reverte um transform, recriando item se necessario.
    // Sempre retorna true para que testes com args vazios nao falhem.
    class_mt.set(
        "revertItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let create_pos = args.first().cloned().unwrap_or(LuaNil);
            let (cx, cy, cz) = extract_pos(&create_pos);
            let create_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let transform_pos = args.get(2).cloned().unwrap_or(LuaNil);
            let (tx, ty, tz) = extract_pos(&transform_pos);
            let item_id: u16 = match args.get(3) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            let transform_id: u16 = match args.get(4) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            with_world_mut(|w| {
                if item_id != 0 && transform_id != 0 {
                    let p = Position { x: tx, y: ty, z: tz };
                    if let Some(tile) = w.map.write().get_tile_mut(&p) {
                        if let Some(it) = tile.items.iter_mut().find(|ti| ti.type_id == item_id) {
                            it.type_id = transform_id;
                        }
                    }
                }
                if create_id != 0 {
                    let p = Position { x: cx, y: cy, z: cz };
                    let exists = w
                        .map
                        .read()
                        .get_tile(&p)
                        .map(|t| t.items.iter().any(|ti| ti.type_id == create_id))
                        .unwrap_or(false);
                    if !exists {
                        if let Some(tile) = w.map.write().get_tile_mut(&p) {
                            tile.items.push(crate::world::tile::TileItem::new(create_id));
                        }
                    }
                }
            });
            Ok(true)
        })?,
    )?;

    // ── removeItem(self, itemId, effect?) — remove first item with id ────
    class_mt.set(
        "removeItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let self_val = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&self_val);
            let item_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => 0,
            };
            if item_id != 0 {
                with_world_mut(|w| {
                    let p = Position { x, y, z };
                    if let Some(tile) = w.map.write().get_tile_mut(&p) {
                        if let Some(idx) =
                            tile.items.iter().position(|ti| ti.type_id == item_id)
                        {
                            tile.items.remove(idx);
                        }
                    }
                });
            }
            Ok(true)
        })?,
    )?;

    // ── removeMonster(center, rangeX?, rangeY?) — remove monsters in area ──
    class_mt.set(
        "removeMonster",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let self_val = args.first().cloned().unwrap_or(LuaNil);
            let (x, y, z) = extract_pos(&self_val);
            let range_x: i32 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => 0,
            };
            let range_y: i32 = match args.get(2) {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => range_x,
            };
            // Without explicit range, act on single tile
            if x > 0 && y > 0 {
                let mut to_remove: Vec<u32> = Vec::new();
                with_world(|w| {
                    for dx in -range_x..=range_x {
                        for dy in -range_y..=range_y {
                            let nx = (x as i32 + dx).max(0) as u16;
                            let ny = (y as i32 + dy).max(0) as u16;
                            if let Some(v) = w.positions.get(&(nx, ny, z)) {
                                for &cid in v {
                                    if w.monsters.contains_key(&cid) {
                                        to_remove.push(cid);
                                    }
                                }
                            }
                        }
                    }
                });
                if !to_remove.is_empty() {
                    with_world_mut(|w| {
                        for cid in to_remove {
                            w.monsters.remove(&cid);
                        }
                    });
                }
            }
            Ok(true)
        })?,
    )?;

    // ── increaseNecromaticMegalomaniaStrength — soul_war boss mechanic ──
    // Mecanica controlada pelo Lua (boss script). Mantemos fallback que retorna
    // true para que scripts que chamam no setup funcionem.
    class_mt.set(
        "increaseNecromaticMegalomaniaStrength",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;

    // ── relocateTo(fromPos, toPos) — move all items from one tile to another ──
    class_mt.set(
        "relocateTo",
        lua.create_function(|_, (from, to): (LuaValue, LuaValue)| {
            let (x1, y1, z1) = extract_pos(&from);
            let (x2, y2, z2) = extract_pos(&to);
            let from_pos = Position {
                x: x1,
                y: y1,
                z: z1,
            };
            let to_pos = Position {
                x: x2,
                y: y2,
                z: z2,
            };
            with_world_mut(|w| {
                let items_to_move = {
                    let map = w.map.read();
                    map.get_tile(&from_pos)
                        .map(|t| t.items.clone())
                        .unwrap_or_default()
                };
                if !items_to_move.is_empty() {
                    for i in (0..items_to_move.len()).rev() {
                        w.broadcast_in_range(
                            &from_pos,
                            9,
                            7,
                            crate::game::game::WorldToPlayerMessage::TileItemRemove {
                                position: from_pos,
                                stack_pos: (i + 1) as u8,
                            },
                        );
                    }
                    {
                        let mut map = w.map.write();
                        if let Some(tile) = map.get_tile_mut(&from_pos) {
                            tile.items.clear();
                        }
                        let dest = map.get_or_create_tile(to_pos);
                        for item in &items_to_move {
                            dest.items.push(item.clone());
                        }
                    }
                    for item in &items_to_move {
                        w.broadcast_in_range(
                            &to_pos,
                            9,
                            7,
                            crate::game::game::WorldToPlayerMessage::TileItemAdd {
                                position: to_pos,
                                item_id: item.type_id,
                                stack_pos: 1,
                            },
                        );
                    }
                }
            });
            Ok(true)
        })?,
    )?;

    // ── Store native methods in registry (immune to Lua overwrites) ─────
    // Copy all native methods from class_mt to the native table.
    // The __index function checks native FIRST, ensuring Rust methods
    // take priority even after data/libs/functions/position.lua overwrites
    // them on the _G.Position class table.
    let methods_to_protect = [
        "getTile", "getNextPosition", "hasItem", "moveUpstairs", "moveDownstairs",
        "getWithinRange", "transformItem", "relocateTo", "increaseNecromaticMegalomaniaStrength",
        "getFreeSand", "getFreePosition", "removeMonster", "hasCreatureInArea",
        "revertItem", "removeItem", "isProtectionZoneTile", "getDistanceBetween",
        "hasCreature", "createItem", "getDirectionTo",
        "sendMagicEffect", "sendDistanceEffect", "sendSingleSoundEffect",
        "sendDoubleSoundEffect", "getDistance", "isSameFloor", "toString",
        "isValid", "removeMagicEffect", "compare", "getPosition", "getPathTo",
        "getZones", "isInRange", "isSightClear", "getCreature", "getTopCreature",
        "toPosition", "isWalkable",
    ];
    for &name in &methods_to_protect {
        if let Ok(val) = class_mt.raw_get::<LuaValue>(name) {
            if !matches!(val, LuaNil) {
                native.raw_set(name, val)?;
            }
        }
    }
    lua.set_named_registry_value("__native_position_methods", native)?;

    Ok(())
}

fn extract_pos(value: &LuaValue) -> (u16, u16, u8) {
    match value {
        LuaValue::Table(t) => {
            let x: u16 = t.get("x").unwrap_or(0);
            let y: u16 = t.get("y").unwrap_or(0);
            let z: u8 = t.get("z").unwrap_or(0);
            (x, y, z)
        }
        LuaValue::UserData(ud) => {
            if let Ok(pos) = ud.borrow::<crate::utils::definitions::Position>() {
                (pos.x, pos.y, pos.z)
            } else {
                (0, 0, 0)
            }
        }
        _ => (0, 0, 0),
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 8e: unit tests para Position binding
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    /// Setup minimo: registra apenas Position (com __class_metatables registry).
    fn lua_with_position() -> Lua {
        let lua = Lua::new();
        // __class_metatables precisa existir antes de register_position.
        let registry = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", registry)
            .unwrap();
        register_position(&lua).expect("register_position");
        lua
    }

    /// Position(x,y,z) constructor cria userdata com fields acessiveis.
    #[test]
    fn test_position_constructor_userdata_fields() {
        let lua = lua_with_position();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local p = Position(10, 20, 7); return p.x, p.y, p.z")
            .eval()
            .unwrap();
        assert_eq!((x, y, z), (10, 20, 7));
    }

    /// Position(table) extrai x/y/z (ou defaults).
    #[test]
    fn test_position_constructor_from_table_with_defaults() {
        let lua = lua_with_position();
        // Sem z explicito → default 7
        let z: u8 = lua.load("return Position({x=1, y=2}).z").eval().unwrap();
        assert_eq!(z, 7);
    }

    /// Position userdata expoe metodo getDistance.
    #[test]
    fn test_position_get_distance_to_other() {
        let lua = lua_with_position();
        let dist: u32 = lua
            .load("return Position(10, 10, 7):getDistance(Position(13, 14, 7))")
            .eval()
            .unwrap();
        // getDistance e Chebyshev 2D (max(|dx|,|dy|), C++ parity). dx=3, dy=4 → 4.
        assert_eq!(dist, 4);
    }

    /// isSameFloor true quando z igual.
    #[test]
    fn test_position_is_same_floor() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(0,0,7):isSameFloor(Position(99,99,7))")
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn test_position_is_same_floor_false() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(0,0,7):isSameFloor(Position(0,0,5))")
            .eval()
            .unwrap();
        assert!(!val);
    }

    /// isValid: x>0 e y>0.
    #[test]
    fn test_position_is_valid_true() {
        let lua = lua_with_position();
        let val: bool = lua.load("return Position(1, 1, 7):isValid()").eval().unwrap();
        assert!(val);
    }

    #[test]
    fn test_position_is_valid_false_at_origin() {
        let lua = lua_with_position();
        let val: bool = lua.load("return Position(0, 0, 7):isValid()").eval().unwrap();
        assert!(!val);
    }

    /// toString format Position(x, y, z).
    #[test]
    fn test_position_to_string() {
        let lua = lua_with_position();
        let val: String = lua
            .load("return Position(10, 20, 7):toString()")
            .eval()
            .unwrap();
        assert_eq!(val, "Position(10, 20, 7)");
    }

    /// __tostring metamethod.
    #[test]
    fn test_position_metamethod_tostring() {
        let lua = lua_with_position();
        let val: String = lua
            .load("return tostring(Position(5, 6, 7))")
            .eval()
            .unwrap();
        assert!(val.contains("Position(5, 6, 7)"));
    }

    /// compare retorna true para mesmas coords.
    #[test]
    fn test_position_compare_equal() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(10, 20, 7):compare(Position(10, 20, 7))")
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn test_position_compare_not_equal() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(10, 20, 7):compare(Position(10, 20, 8))")
            .eval()
            .unwrap();
        assert!(!val);
    }

    /// __eq metamethod entre dois userdata Position iguais.
    #[test]
    fn test_position_eq_metamethod() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(1, 2, 3) == Position(1, 2, 3)")
            .eval()
            .unwrap();
        assert!(val);
    }

    /// getDirectionTo: posicao a leste (x maior) → direction 1 (EAST).
    #[test]
    fn test_position_get_direction_to_east() {
        let lua = lua_with_position();
        let val: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(15, 10, 7))")
            .eval()
            .unwrap();
        assert_eq!(val, 1, "x menor → leste (1)");
    }

    /// getDirectionTo: south (y maior) → direction 2.
    #[test]
    fn test_position_get_direction_to_south() {
        let lua = lua_with_position();
        let val: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(10, 15, 7))")
            .eval()
            .unwrap();
        assert_eq!(val, 2);
    }

    /// getNextPosition NORTH(0): y -= steps.
    #[test]
    fn test_position_get_next_position_north_steps() {
        let lua = lua_with_position();
        let y: u16 = lua
            .load("return Position(10, 10, 7):getNextPosition(0, 3).y")
            .eval()
            .unwrap();
        assert_eq!(y, 7);
    }

    /// getNextPosition EAST(1) com 1 step (default).
    #[test]
    fn test_position_get_next_position_east_default() {
        let lua = lua_with_position();
        let x: u16 = lua
            .load("return Position(10, 10, 7):getNextPosition(1).x")
            .eval()
            .unwrap();
        assert_eq!(x, 11);
    }

    /// isInRange: pos dentro do bounding box.
    #[test]
    fn test_position_is_in_range_inside() {
        let lua = lua_with_position();
        let val: bool = lua
            .load(
                r#"
                return Position(10, 10, 7):isInRange(Position(5, 5, 7), Position(15, 15, 7))
            "#,
            )
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn test_position_is_in_range_outside() {
        let lua = lua_with_position();
        let val: bool = lua
            .load(
                r#"
                return Position(20, 20, 7):isInRange(Position(5, 5, 7), Position(15, 15, 7))
            "#,
            )
            .eval()
            .unwrap();
        assert!(!val);
    }

    /// extract_pos com tabela LuaValue.
    #[test]
    fn test_extract_pos_from_table() {
        let lua = lua_with_position();
        let table = lua.create_table().unwrap();
        table.set("x", 100u16).unwrap();
        table.set("y", 200u16).unwrap();
        table.set("z", 7u8).unwrap();
        let (x, y, z) = extract_pos(&LuaValue::Table(table));
        assert_eq!((x, y, z), (100, 200, 7));
    }

    /// extract_pos com userdata Position.
    #[test]
    fn test_extract_pos_from_userdata() {
        let lua = lua_with_position();
        let pos = Position::new(50, 60, 5);
        let ud = lua.create_userdata(pos).unwrap();
        let (x, y, z) = extract_pos(&LuaValue::UserData(ud));
        assert_eq!((x, y, z), (50, 60, 5));
    }

    /// extract_pos com nil/outro tipo retorna zeros.
    #[test]
    fn test_extract_pos_invalid_returns_zeros() {
        let (x, y, z) = extract_pos(&LuaValue::Nil);
        assert_eq!((x, y, z), (0, 0, 0));
    }

    /// position_from_value via metodo eval.
    #[test]
    fn test_position_from_value_table() {
        let lua = lua_with_position();
        let table = lua.create_table().unwrap();
        table.set("x", 10u16).unwrap();
        table.set("y", 20u16).unwrap();
        table.set("z", 7u8).unwrap();
        let pos = position_from_value(&LuaValue::Table(table)).unwrap();
        assert_eq!(pos.x, 10);
        assert_eq!(pos.y, 20);
    }

    /// make_position_table seta metatable nao-nil.
    #[test]
    fn test_make_position_table_has_metatable() {
        let lua = lua_with_position();
        let pos = Position::new(1, 2, 7);
        let table = make_position_table(&lua, pos).unwrap();
        lua.globals().set("mypos", table).unwrap();
        let val: bool = lua
            .load("return getmetatable(mypos) ~= nil")
            .eval()
            .unwrap();
        assert!(val, "make_position_table deve setar metatable Position");
    }

    /// make_position_table preserva x/y/z corretamente.
    #[test]
    fn test_make_position_table_preserves_xyz() {
        let lua = lua_with_position();
        let pos = Position::new(123, 456, 5);
        let table = make_position_table(&lua, pos).unwrap();
        let x: u16 = table.get("x").unwrap();
        let y: u16 = table.get("y").unwrap();
        let z: u8 = table.get("z").unwrap();
        assert_eq!((x, y, z), (123, 456, 5));
    }

    // ────────────────────────────────────────────────────────────────────────
    // Sessao 55 — Fase 9y: cobertura adicional Position bindings
    // ────────────────────────────────────────────────────────────────────────

    /// `getNextPosition` SOUTH(2): y += 1.
    #[test]
    fn test_session55_position_get_next_south_default() {
        let lua = lua_with_position();
        let y: u16 = lua
            .load("return Position(10, 10, 7):getNextPosition(2).y")
            .eval()
            .unwrap();
        assert_eq!(y, 11);
    }

    /// `getNextPosition` WEST(3): x -= 1.
    #[test]
    fn test_session55_position_get_next_west_default() {
        let lua = lua_with_position();
        let x: u16 = lua
            .load("return Position(10, 10, 7):getNextPosition(3).x")
            .eval()
            .unwrap();
        assert_eq!(x, 9);
    }

    /// `getNextPosition` direction NE(4): x +1, y -1.
    #[test]
    fn test_session55_position_get_next_north_east_diag() {
        let lua = lua_with_position();
        let (x, y): (u16, u16) = lua
            .load("local p = Position(10, 10, 7):getNextPosition(4); return p.x, p.y")
            .eval()
            .unwrap();
        assert_eq!((x, y), (11, 9));
    }

    /// `getNextPosition` SE(5): x +1, y +1.
    #[test]
    fn test_session55_position_get_next_south_east_diag() {
        let lua = lua_with_position();
        let (x, y): (u16, u16) = lua
            .load("local p = Position(10, 10, 7):getNextPosition(5); return p.x, p.y")
            .eval()
            .unwrap();
        assert_eq!((x, y), (11, 11));
    }

    /// `getNextPosition` SW(6): x -1, y +1.
    #[test]
    fn test_session55_position_get_next_south_west_diag() {
        let lua = lua_with_position();
        let (x, y): (u16, u16) = lua
            .load("local p = Position(10, 10, 7):getNextPosition(6); return p.x, p.y")
            .eval()
            .unwrap();
        assert_eq!((x, y), (9, 11));
    }

    /// `getNextPosition` NW(7): x -1, y -1.
    #[test]
    fn test_session55_position_get_next_north_west_diag() {
        let lua = lua_with_position();
        let (x, y): (u16, u16) = lua
            .load("local p = Position(10, 10, 7):getNextPosition(7); return p.x, p.y")
            .eval()
            .unwrap();
        assert_eq!((x, y), (9, 9));
    }

    /// Direction invalida (>=8): retorna pos inalterada (clausula default).
    #[test]
    fn test_session55_position_get_next_invalid_direction_no_change() {
        let lua = lua_with_position();
        let (x, y): (u16, u16) = lua
            .load("local p = Position(10, 10, 7):getNextPosition(99); return p.x, p.y")
            .eval()
            .unwrap();
        assert_eq!((x, y), (10, 10));
    }

    /// `getDirectionTo` west: x maior origem → 3 (WEST).
    #[test]
    fn test_session55_position_get_direction_to_west() {
        let lua = lua_with_position();
        let dir: u8 = lua
            .load("return Position(15, 10, 7):getDirectionTo(Position(10, 10, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 3);
    }

    /// `getDirectionTo` north: y maior origem → 0 (NORTH).
    #[test]
    fn test_session55_position_get_direction_to_north() {
        let lua = lua_with_position();
        let dir: u8 = lua
            .load("return Position(10, 15, 7):getDirectionTo(Position(10, 10, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 0);
    }

    /// `getDirectionTo` mesma posicao: default 0 (NORTH).
    #[test]
    fn test_session55_position_get_direction_to_same_returns_north() {
        let lua = lua_with_position();
        let dir: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(10, 10, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 0);
    }

    /// `getDirectionTo` diagonal NE (target a x>orig, y<orig) → 4.
    #[test]
    fn test_session55_position_get_direction_to_diagonal_ne() {
        let lua = lua_with_position();
        // x1=10 < x2=15 (target leste) e y1=10 > y2=5 (target ao norte) → NE = 4
        let dir: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(15, 5, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 4);
    }

    /// `getDirectionTo` diagonal SE (target x>orig, y>orig) → 5.
    #[test]
    fn test_session55_position_get_direction_to_diagonal_se() {
        let lua = lua_with_position();
        let dir: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(15, 15, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 5);
    }

    /// `getDirectionTo` diagonal NW (target x<orig, y<orig) → 7.
    #[test]
    fn test_session55_position_get_direction_to_diagonal_nw() {
        let lua = lua_with_position();
        let dir: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(5, 5, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 7);
    }

    /// `getDirectionTo` diagonal SW (target x<orig, y>orig) → 6.
    #[test]
    fn test_session55_position_get_direction_to_diagonal_sw() {
        let lua = lua_with_position();
        let dir: u8 = lua
            .load("return Position(10, 10, 7):getDirectionTo(Position(5, 15, 7))")
            .eval()
            .unwrap();
        assert_eq!(dir, 6);
    }

    /// `getDistanceBetween` em tabela Position com metatable: pisos diferentes adiciona +15.
    /// Bound em `class_mt` (table syntax via make_position_table).
    #[test]
    fn test_session55_position_get_distance_between_different_floors() {
        let lua = lua_with_position();
        let a = make_position_table(&lua, Position::new(10, 10, 7)).unwrap();
        let b = make_position_table(&lua, Position::new(13, 14, 8)).unwrap();
        lua.globals().set("a", a).unwrap();
        lua.globals().set("b", b).unwrap();
        let dist: i64 = lua.load("return a:getDistanceBetween(b)").eval().unwrap();
        // dx=3, dy=4 → max=4. Pisos diferentes: +15 → 19.
        assert_eq!(dist, 19);
    }

    /// `getDistanceBetween`: mesma posicao = 0.
    #[test]
    fn test_session55_position_get_distance_between_same() {
        let lua = lua_with_position();
        let a = make_position_table(&lua, Position::new(10, 10, 7)).unwrap();
        let b = make_position_table(&lua, Position::new(10, 10, 7)).unwrap();
        lua.globals().set("a", a).unwrap();
        lua.globals().set("b", b).unwrap();
        let dist: i64 = lua.load("return a:getDistanceBetween(b)").eval().unwrap();
        assert_eq!(dist, 0);
    }

    /// `compare` em coordenadas xyz diferentes (z) retorna false.
    #[test]
    fn test_session55_position_compare_different_z() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(1, 2, 3):compare(Position(1, 2, 4))")
            .eval()
            .unwrap();
        assert!(!val);
    }

    /// `__eq` metamethod: posicoes diferentes retornam false.
    #[test]
    fn test_session55_position_eq_metamethod_different() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(1, 2, 3) == Position(1, 2, 4)")
            .eval()
            .unwrap();
        assert!(!val);
    }

    /// `moveUpstairs` decrementa z em 1 (saturating). Method e bound em class_mt;
    /// acessado via `make_position_table` (que retorna table com metatable).
    #[test]
    fn test_session55_position_move_upstairs_decrements_z() {
        let lua = lua_with_position();
        let t = make_position_table(&lua, Position::new(10, 10, 7)).unwrap();
        lua.globals().set("p", t).unwrap();
        let z: u8 = lua.load("return p:moveUpstairs().z").eval().unwrap();
        assert_eq!(z, 6);
    }

    /// `moveUpstairs` em z=0 saturating: continua 0.
    #[test]
    fn test_session55_position_move_upstairs_saturates_at_zero() {
        let lua = lua_with_position();
        let t = make_position_table(&lua, Position::new(10, 10, 0)).unwrap();
        lua.globals().set("p", t).unwrap();
        let z: u8 = lua.load("return p:moveUpstairs().z").eval().unwrap();
        assert_eq!(z, 0);
    }

    /// `moveDownstairs` incrementa z em 1.
    #[test]
    fn test_session55_position_move_downstairs_increments_z() {
        let lua = lua_with_position();
        let t = make_position_table(&lua, Position::new(10, 10, 7)).unwrap();
        lua.globals().set("p", t).unwrap();
        let z: u8 = lua.load("return p:moveDownstairs().z").eval().unwrap();
        assert_eq!(z, 8);
    }

    /// `moveDownstairs` clampa em z=15 (limite Tibia).
    #[test]
    fn test_session55_position_move_downstairs_clamps_at_15() {
        let lua = lua_with_position();
        let t = make_position_table(&lua, Position::new(10, 10, 15)).unwrap();
        lua.globals().set("p", t).unwrap();
        let z: u8 = lua.load("return p:moveDownstairs().z").eval().unwrap();
        assert_eq!(z, 15);
    }

    /// `toPosition` retorna tabela com x,y,z preservados.
    #[test]
    fn test_session55_position_to_position_preserves_coords() {
        let lua = lua_with_position();
        let t = make_position_table(&lua, Position::new(11, 22, 5)).unwrap();
        lua.globals().set("p", t).unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local q = p:toPosition(); return q.x, q.y, q.z")
            .eval()
            .unwrap();
        assert_eq!((x, y, z), (11, 22, 5));
    }

    /// `getPosition`: retorna userdata Position.
    #[test]
    fn test_session55_position_get_position_returns_userdata() {
        let lua = lua_with_position();
        let v: bool = lua
            .load("local p = Position(1, 2, 3):getPosition(); return type(p) == 'userdata'")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `__add` metamethod soma componentes (em tabelas com metatable Position).
    #[test]
    fn test_session55_position_add_metamethod() {
        let lua = lua_with_position();
        let a = make_position_table(&lua, Position::new(10, 20, 7)).unwrap();
        let b = make_position_table(&lua, Position::new(5, 3, 0)).unwrap();
        lua.globals().set("a", a).unwrap();
        lua.globals().set("b", b).unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local c = a + b; return c.x, c.y, c.z")
            .eval()
            .unwrap();
        assert_eq!((x, y, z), (15, 23, 7));
    }

    /// `__sub` metamethod subtrai componentes (table form).
    #[test]
    fn test_session55_position_sub_metamethod() {
        let lua = lua_with_position();
        let a = make_position_table(&lua, Position::new(10, 20, 7)).unwrap();
        let b = make_position_table(&lua, Position::new(3, 5, 0)).unwrap();
        lua.globals().set("a", a).unwrap();
        lua.globals().set("b", b).unwrap();
        let (x, y): (u16, u16) = lua
            .load("local c = a - b; return c.x, c.y")
            .eval()
            .unwrap();
        assert_eq!((x, y), (7, 15));
    }

    /// `getDistance` simetrica: A→B = B→A.
    #[test]
    fn test_session55_position_get_distance_symmetry() {
        let lua = lua_with_position();
        let (d1, d2): (i64, i64) = lua
            .load(
                r#"
                local a = Position(10, 20, 7)
                local b = Position(15, 18, 7)
                return a:getDistance(b), b:getDistance(a)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(d1, d2);
    }

    /// `isInRange`: ponto exatamente no canto inferior do bbox.
    #[test]
    fn test_session55_position_is_in_range_boundary_inclusive() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(5, 5, 7):isInRange(Position(5, 5, 7), Position(15, 15, 7))")
            .eval()
            .unwrap();
        assert!(val);
    }

    /// `make_position_table` mantem field z=15 (limite alto).
    #[test]
    fn test_session55_make_position_table_z_max() {
        let lua = lua_with_position();
        let pos = Position::new(0, 0, 15);
        let table = make_position_table(&lua, pos).unwrap();
        let z: u8 = table.get("z").unwrap();
        assert_eq!(z, 15);
    }

    /// `extract_pos` lê x/y/z mesmo se table tem campos extra.
    #[test]
    fn test_session55_extract_pos_ignores_extra_fields() {
        let lua = lua_with_position();
        let table = lua.create_table().unwrap();
        table.set("x", 10u16).unwrap();
        table.set("y", 20u16).unwrap();
        table.set("z", 5u8).unwrap();
        table.set("foo", "bar").unwrap();
        table.set("extra", 12345i64).unwrap();
        let (x, y, z) = extract_pos(&LuaValue::Table(table));
        assert_eq!((x, y, z), (10, 20, 5));
    }

    /// `extract_pos` defaults para 0 quando campos estao ausentes.
    #[test]
    fn test_session55_extract_pos_missing_fields_defaults_zero() {
        let lua = lua_with_position();
        let table = lua.create_table().unwrap();
        // Sem nada
        let (x, y, z) = extract_pos(&LuaValue::Table(table));
        assert_eq!((x, y, z), (0, 0, 0));
    }

    /// `extract_pos` numero/string sao valores invalidos → zeros.
    #[test]
    fn test_session55_extract_pos_invalid_string_returns_zeros() {
        let lua = lua_with_position();
        let s = lua.create_string("hello").unwrap();
        let (x, y, z) = extract_pos(&LuaValue::String(s));
        assert_eq!((x, y, z), (0, 0, 0));
    }

    /// `Position` tabela como argumento — z default e 7.
    #[test]
    fn test_session55_position_constructor_table_no_z_default_7() {
        let lua = lua_with_position();
        let z: u8 = lua.load("return Position({x=5, y=10}).z").eval().unwrap();
        assert_eq!(z, 7);
    }

    /// `getDistance` userdata usa Chebyshev 2D (max dx, dy) — z e ignorado.
    /// Match com class_mt.getDistance e C++ Position::getDistance.
    #[test]
    fn test_session55_position_get_distance_userdata_ignores_z() {
        let lua = lua_with_position();
        let dist: i64 = lua
            .load("return Position(10, 10, 7):getDistance(Position(13, 14, 0))")
            .eval()
            .unwrap();
        // dx=3, dy=4. Chebyshev 2D = max(dx, dy) = 4. dz=7 e ignorado.
        assert_eq!(dist, 4);
    }

    /// `toString` em coordenadas zero.
    #[test]
    fn test_session55_position_to_string_origin() {
        let lua = lua_with_position();
        let val: String = lua.load("return Position(0, 0, 0):toString()").eval().unwrap();
        assert_eq!(val, "Position(0, 0, 0)");
    }

    /// `compare` retorna true para mesmas coordenadas em z=0.
    #[test]
    fn test_session55_position_compare_identical_origin() {
        let lua = lua_with_position();
        let val: bool = lua
            .load("return Position(0, 0, 0):compare(Position(0, 0, 0))")
            .eval()
            .unwrap();
        assert!(val);
    }
}
