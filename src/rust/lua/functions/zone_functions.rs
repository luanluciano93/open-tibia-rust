//! Lua bindings for Zone class.
//!
//! Maps to C++ `src/lua/functions/core/game/zone_functions.cpp`. A zone is its
//! name; the tiles are in `Map::zones`. The scripts are loaded before the map,
//! so what they declare waits in the Lua state for [`apply_declared`]. The rest
//! of the class is in `data/libs/systems/zones.lua`.

use std::collections::{HashMap, HashSet};

use mlua::prelude::*;

use super::position_functions::make_position_table;
use crate::game::game::GameWorld;
use crate::lua::creature_events::creature_value;
use crate::lua::functions::item_ref;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Position};
use crate::world::map::Map;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaZone {
    pub name: String,
}

/// Zones of the scripts, kept in the Lua state.
#[derive(Default)]
struct Zones {
    /// In the order the scripts made them, until there is a map.
    declared: Vec<Declared>,
    remove_destination: HashMap<String, Position>,
}

struct Declared {
    zone: String,
    area: Option<Area>,
}

/// Two corners, in any order, and whether the tiles between them are added.
#[derive(Clone, Copy)]
struct Area {
    from: Position,
    to: Position,
    add: bool,
}

impl Area {
    fn apply(self, map: &mut Map, zone: &str) {
        let Self { from, to, add } = self;
        let id = map.get_or_create_zone_id(zone);
        for z in from.z.min(to.z)..=from.z.max(to.z) {
            for y in from.y.min(to.y)..=from.y.max(to.y) {
                for x in from.x.min(to.x)..=from.x.max(to.x) {
                    let position = Position { x, y, z };
                    if add {
                        map.add_tile_to_zone(id, position);
                    } else {
                        map.remove_tile_from_zone(id, position);
                    }
                }
            }
        }
    }
}

fn zones<T>(lua: &Lua, act: impl FnOnce(&mut Zones) -> T) -> T {
    if lua.app_data_ref::<Zones>().is_none() {
        lua.set_app_data(Zones::default());
    }
    let mut zones = lua.app_data_mut::<Zones>().expect("set above");
    act(&mut zones)
}

/// Declare a zone or change its area, now or when the map is there.
fn declare(lua: &Lua, zone: &str, area: Option<Area>) {
    let done = with_world(|world| {
        let mut map = world.map.write();
        match area {
            Some(area) => area.apply(&mut map, zone),
            None => {
                map.get_or_create_zone_id(zone);
            }
        }
    });
    if done.is_none() {
        zones(lua, |zones| zones.declared.push(Declared { zone: zone.into(), area }));
    }
}

/// Give the map the zones of the scripts that were loaded before it.
pub fn apply_declared(lua: &Lua, world: &GameWorld) {
    let mut map = world.map.write();
    for Declared { zone, area } in zones(lua, |zones| std::mem::take(&mut zones.declared)) {
        match area {
            Some(area) => area.apply(&mut map, &zone),
            None => {
                map.get_or_create_zone_id(&zone);
            }
        }
    }
}

/// Names of the zones of a tile.
pub(super) fn zones_at(world: &GameWorld, position: Position) -> Vec<LuaZone> {
    let map = world.map.read();
    let names = map.zones_for_tile(&position).iter().filter_map(|id| map.get_zone_name(*id));
    names.map(|name| LuaZone { name: name.into() }).collect()
}

impl LuaZone {
    fn positions(&self) -> Vec<Position> {
        with_world(|world| self.positions_in(world)).unwrap_or_default()
    }

    fn positions_in(&self, world: &GameWorld) -> Vec<Position> {
        let map = world.map.read();
        let tiles = map.get_zone_id(&self.name).and_then(|id| map.zones.get(&id));
        let mut tiles: Vec<_> = tiles.into_iter().flatten().copied().collect();
        tiles.sort_unstable();
        tiles.into_iter().map(|(x, y, z)| Position { x, y, z }).collect()
    }

    /// The creatures in the zone that are what `keep` says.
    fn creatures(&self, keep: impl Fn(&GameWorld, CreatureId) -> bool) -> Vec<CreatureId> {
        with_world(|world| {
            let tiles = self.positions_in(world).into_iter();
            tiles
                .filter_map(|Position { x, y, z }| world.positions.get(&(x, y, z)))
                .flatten()
                .copied()
                .filter(|id| keep(world, *id))
                .collect()
        })
        .unwrap_or_default()
    }

    /// C++ `Zone::removePlayers`: to the destination of the zone, or home.
    fn remove_players(&self, lua: &Lua) {
        let destination = zones(lua, |zones| zones.remove_destination.get(&self.name).copied());
        for id in self.creatures(is_player) {
            with_world_mut(|world| {
                let town = world.players.get(&id).map(|player| player.town_id);
                let temple = town.and_then(|town| world.house_system.get_town(town));
                if let Some(to) = destination.or(temple.map(|town| town.temple_position)) {
                    world.teleport_player(id, to);
                }
            });
        }
    }
}

fn is_player(world: &GameWorld, id: CreatureId) -> bool {
    world.players.contains_key(&id)
}

fn is_monster(world: &GameWorld, id: CreatureId) -> bool {
    world.monsters.contains_key(&id)
}

fn is_npc(world: &GameWorld, id: CreatureId) -> bool {
    world.npcs.contains_key(&id)
}

impl mlua::UserData for LuaZone {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getName", |_, zone, ()| Ok(zone.name.clone()));
        for (name, add) in [("addArea", true), ("subtractArea", false)] {
            methods.add_method(name, move |lua, zone, (from, to): (Position, Position)| {
                declare(lua, &zone.name, Some(Area { from, to, add }));
                Ok(true)
            });
        }
        methods.add_method("getPositions", |_, zone, ()| Ok(zone.positions()));

        for (name, keep) in [
            ("getCreatures", (|_, _| true) as fn(&GameWorld, CreatureId) -> bool),
            ("getPlayers", is_player),
            ("getMonsters", is_monster),
            ("getNpcs", is_npc),
        ] {
            methods.add_method(name, move |lua, zone, ()| {
                let creatures = zone.creatures(keep).into_iter();
                lua.create_sequence_from(creatures.map(|id| creature_value(lua, Some(id))))
            });
        }
        // Everything on the tiles but their ground.
        methods.add_method("getItems", |lua, zone, ()| {
            let places: Vec<(Position, usize)> = with_world(|world| {
                let map = world.map.read();
                let positions = zone.positions_in(world).into_iter();
                positions
                    .filter_map(|position| Some((position, map.get_tile(&position)?.items.len())))
                    .flat_map(|(position, count)| (0..count).map(move |index| (position, index)))
                    .collect()
            })
            .unwrap_or_default();
            let table = lua.create_table()?;
            for (position, index) in places {
                table.push(item_ref::push_ground(lua, position, index)?)?;
            }
            Ok(table)
        });

        methods.add_method("removePlayers", |lua, zone, ()| {
            zone.remove_players(lua);
            Ok(())
        });
        for (name, keep) in [
            ("removeMonsters", is_monster as fn(&GameWorld, CreatureId) -> bool),
            ("removeNpcs", is_npc),
        ] {
            methods.add_method(name, move |lua, zone, ()| {
                for id in zone.creatures(keep) {
                    crate::lua::creature_bindings::remove(lua, id);
                }
                Ok(())
            });
        }
        methods.add_method("setRemoveDestination", |lua, zone, to: Position| {
            zones(lua, |zones| zones.remove_destination.insert(zone.name.clone(), to));
            Ok(())
        });
        // C++ asks without saying for whom, and then there is no destination.
        methods.add_method("getRemoveDestination", |lua, _, ()| {
            make_position_table(lua, Position::new(0, 0, 0))
        });
        methods.add_method("setMonsterVariant", |lua, zone, variant: Option<String>| {
            let Some(variant) = variant.filter(|variant| !variant.is_empty()) else { return Ok(false) };
            for id in zone.creatures(is_monster) {
                crate::lua::creature_bindings::remove(lua, id);
            }
            with_world_mut(|world| {
                let positions: HashSet<Position> = zone.positions_in(world).into_iter().collect();
                world.vary_respawns(&positions, &variant);
            });
            Ok(true)
        });
        // The tiles of the map always know their zones.
        methods.add_method("refresh", |_, _, ()| Ok(()));

        methods.add_meta_method(LuaMetaMethod::Eq, |_, zone, other: LuaAnyUserData| {
            Ok(other.borrow::<LuaZone>().is_ok_and(|other| *zone == *other))
        });
        // What the datapack adds to the class.
        methods.add_meta_method(LuaMetaMethod::Index, |lua, _, key: LuaValue| {
            match lua.globals().get::<LuaValue>("Zone")? {
                LuaValue::Table(class) => class.raw_get::<LuaValue>(key),
                _ => Ok(LuaNil),
            }
        });
    }
}

/// The names in use.
fn names(lua: &Lua) -> Vec<String> {
    let known = with_world(|world| world.map.read().zones_by_name.keys().cloned().collect());
    let mut names: Vec<String> = known.unwrap_or_else(|| {
        zones(lua, |zones| zones.declared.iter().map(|declared| declared.zone.clone()).collect())
    });
    names.sort();
    names.dedup();
    names
}

pub fn register_zone(lua: &Lua) -> LuaResult<()> {
    let class = lua.create_table()?;
    class.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            Ok(names(lua).binary_search(&name).is_ok().then_some(LuaZone { name }))
        })?,
    )?;
    // Zone.getByPosition(position), nil without a tile
    class.set(
        "getByPosition",
        lua.create_function(|_, position: Position| Ok(zones_of_tile(position)))?,
    )?;
    class.set(
        "getAll",
        lua.create_function(|lua, ()| {
            Ok(names(lua).into_iter().map(|name| LuaZone { name }).collect::<Vec<_>>())
        })?,
    )?;
    // Zone(name)
    let meta = lua.create_table()?;
    meta.set(
        "__call",
        lua.create_function(|lua, (_, name): (LuaValue, String)| {
            if name == "default" {
                tracing::error!("Zone name {name} is reserved");
                return Ok(None);
            }
            declare(lua, &name, None);
            Ok(Some(LuaZone { name }))
        })?,
    )?;
    class.set_metatable(Some(meta));
    lua.globals().set("Zone", class)
}

/// The zones of a tile, `None` when there is no tile.
pub(super) fn zones_of_tile(position: Position) -> Option<Vec<LuaZone>> {
    with_world(|world| {
        let exists = world.map.read().get_tile(&position).is_some();
        exists.then(|| zones_at(world, position))
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::functions::item_methods::tests::{run, with_script, PLAYER};

    #[test]
    fn a_zone_declared_before_the_map_has_its_tiles_and_events() {
        with_script(|lua, world| {
            crate::lua::world_bridge::clear_world();
            for file in ["data/libs/functions/revscriptsys.lua", "data/libs/systems/zones.lua"] {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
                run(lua, &std::fs::read_to_string(path).unwrap());
            }
            run(
                lua,
                r#"
                room = Zone("room")
                room:addArea(Position(102, 101, 7), Position(100, 100, 7))
                room:subtractArea(Position(101, 100, 7), Position(101, 100, 7))
                room:setRemoveDestination(Position(101, 100, 7))
                assert(Zone.getByName("room") == room and Zone.getByName("Room") == nil)
                local event = ZoneEvent(room)
                function event.afterLeave(zone, creature) left = zone:getName() end
                event:register()
                "#,
            );
            apply_declared(lua, world);
            let tile = |x| crate::world::tile::Tile::new(Position::new(x, 100, 7));
            world.map.write().set_tile(tile(101));
            world.position_add(PLAYER, &Position::new(100, 100, 7));
            crate::lua::world_bridge::set_world(world);
            run(
                lua,
                r#"
                assert(#room:getPositions() == 5 and room:getPositions()[1]:toString() == "( 100, 100, 7 )")
                assert(room:countPlayers() == 1 and #room:getMonsters() == 0)
                assert(room:isInZone(player:getPosition()) and not room:isInZone(Position(101, 100, 7)))
                local here = Zone.getByPosition(Position(100, 100, 7))
                assert(#here == 1 and here[1] == room and here[1] ~= Zone("other"))
                assert(Zone.getByPosition(Position(102, 100, 7)) == nil, "there is no tile")
                assert(#Zone.getAll() == 2)
                room:removePlayers()
                assert(room:countPlayers() == 0 and left == "room")
                "#,
            );
        });
    }
}
