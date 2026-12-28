//! Lua bindings for House/Town using world_bridge lookups.

use crate::game::game::GameWorld;
use crate::game::house_system::{House, HouseAccessLevel, GUEST_LIST, SUBOWNER_LIST};
use crate::items::item_type::get_item_type;
use crate::lua::functions::item_functions::push_item_ref;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::Position;
use mlua::prelude::*;

fn position_from_lua_value(val: &LuaValue) -> LuaResult<Position> {
    match val {
        LuaValue::Table(table) => Ok(Position::new(
            table.get::<u16>("x").unwrap_or(0),
            table.get::<u16>("y").unwrap_or(0),
            table.get::<u8>("z").unwrap_or(7),
        )),
        LuaValue::UserData(ud) => {
            let x: u16 = ud.get("x")?;
            let y: u16 = ud.get("y")?;
            let z: u8 = ud.get("z")?;
            Ok(Position::new(x, y, z))
        }
        _ => Ok(Position::new(0, 0, 7)),
    }
}


fn creature_id(value: &LuaValue) -> Option<u32> {
    value.as_userdata()?.borrow::<LuaPlayerRef>().ok().map(|player| player.0)
}

/// The level of who is online counts their account and group.
fn level_in(world: &GameWorld, house: &House, guid: u32, name: &str) -> HouseAccessLevel {
    let online = world.guid_to_cid.get(&guid).and_then(|id| world.players.get(id));
    online.map_or_else(|| house.get_access_level(guid, name), |player| house.level_of(player))
}

fn player_identity(value: LuaValue) -> Option<(u32, String)> {
    match &value {
        // UserData ref (new pattern)
        LuaValue::UserData(ud) => {
            let player_ref = ud.borrow::<LuaPlayerRef>().ok()?;
            let cid = player_ref.0;
            with_world(|world| {
                let guid = world.players.get(&cid)?.id;
                let name = world.creatures.get(&cid)?.name.clone();
                Some((guid, name))
            })
            .flatten()
        }
        // Legacy table ref (backward compat)
        LuaValue::Table(table) => {
            let cid = table.get::<u32>("_cid").ok()?;
            with_world(|world| {
                let guid = world.players.get(&cid)?.id;
                let name = world.creatures.get(&cid)?.name.clone();
                Some((guid, name))
            })
            .flatten()
        }
        _ => None,
    }
}

fn lookup_house_id(value: LuaValue) -> Option<u32> {
    match value {
        LuaValue::Integer(id) if id > 0 => Some(id as u32),
        LuaValue::Number(id) if id > 0.0 => Some(id as u32),
        LuaValue::String(name) => {
            let name = name.to_string_lossy();
            with_world(|world| {
                world
                    .house_system
                    .get_house_by_name(&name)
                    .map(|house| house.id)
            })
            .flatten()
        }
        _ => None,
    }
}

fn lookup_town_id(value: LuaValue) -> Option<u32> {
    match value {
        LuaValue::Integer(id) if id > 0 => Some(id as u32),
        LuaValue::Number(id) if id > 0.0 => Some(id as u32),
        LuaValue::String(name) => {
            let name = name.to_string_lossy();
            with_world(|world| {
                world
                    .house_system
                    .get_town_by_name(&name)
                    .map(|town| town.id)
            })
            .flatten()
        }
        _ => None,
    }
}

pub(crate) fn push_house_ref(lua: &Lua, house_id: u32) -> LuaResult<LuaValue> {
    let exists =
        with_world(|world| world.house_system.get_house(house_id).is_some()).unwrap_or(false);
    if !exists {
        return Ok(LuaNil);
    }

    let house = lua.create_table()?;
    house.set("_id", house_id)?;
    house.set("_type", "House")?;
    if let Ok(mt) = lua.named_registry_value::<LuaTable>("__house_mt") {
        house.set_metatable(Some(mt));
    }
    Ok(LuaValue::Table(house))
}

pub(crate) fn push_town_ref(lua: &Lua, town_id: u32) -> LuaResult<LuaValue> {
    let exists =
        with_world(|world| world.house_system.get_town(town_id).is_some()).unwrap_or(false);
    if !exists {
        return Ok(LuaNil);
    }

    let town = lua.create_table()?;
    town.set("_id", town_id)?;
    town.set("_type", "Town")?;
    if let Ok(mt) = lua.named_registry_value::<LuaTable>("__town_mt") {
        town.set_metatable(Some(mt));
    }
    Ok(LuaValue::Table(town))
}

/// The items of the house that pass the filter; nil without the house.
fn house_items(
    lua: &Lua,
    house_id: u32,
    filter: fn(&crate::world::tile::TileItem) -> bool,
) -> LuaResult<Option<LuaTable>> {
    let found = with_world(|world| {
        world.house_system.get_house(house_id)?;
        let positions = world.house_positions(house_id);
        let map = world.map.read();
        let mut found = Vec::new();
        for position in positions {
            let items = map.get_tile(&position).map_or(&[][..], |tile| &tile.items);
            for (index, item) in items.iter().enumerate().filter(|(_, item)| filter(item)) {
                found.push((item.type_id, position, index));
            }
        }
        Some(found)
    });
    let Some(found) = found.flatten() else {
        return Ok(None);
    };
    let table = lua.create_table()?;
    for (type_id, position, index) in found {
        table.push(push_item_ref(lua, None, type_id, Some(position), Some(index), 1)?)?;
    }
    Ok(Some(table))
}

fn register_house_metatable(lua: &Lua) -> LuaResult<()> {
    let house_mt = lua.create_table()?;
    let house_index =
        lua.create_function(
            |lua, (_table, key): (LuaTable, String)| match key.as_str() {
                "getId" => lua
                    .create_function(|_, house: LuaTable| house.get::<u32>("_id"))?
                    .into_lua(lua),
                "getName" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world
                                .house_system
                                .get_house(id)
                                .map(|house| house.name.clone())
                        })
                        .flatten()
                        .unwrap_or_default())
                    })?
                    .into_lua(lua),
                "getOwnerGuid" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world
                                .house_system
                                .get_house(id)
                                .map(|house| house.owner_guid)
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getRent" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world.house_system.get_house(id).map(|house| house.rent)
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getSize" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world.house_system.get_house(id).map(|house| house.size)
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getBedCount" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world
                                .house_system
                                .get_house(id)
                                .map(|_| crate::game::beds::count(world, id))
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getTownId" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world.house_system.get_house(id).map(|house| house.town_id)
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getTown" => lua
                    .create_function(|lua, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        let town_id = with_world(|world| {
                            world.house_system.get_house(id).map(|house| house.town_id)
                        })
                        .flatten()
                        .unwrap_or(0);
                        push_town_ref(lua, town_id)
                    })?
                    .into_lua(lua),
                "getEntryPosition" => lua
                    .create_function(|lua, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        let position = with_world(|world| {
                            world
                                .house_system
                                .get_house(id)
                                .map(|house| house.entry_pos)
                        })
                        .flatten();

                        match position {
                            Some(position) => {
                                let table = lua.create_table()?;
                                table.set("x", position.x)?;
                                table.set("y", position.y)?;
                                table.set("z", position.z)?;
                                Ok(LuaValue::Table(table))
                            }
                            None => Ok(LuaNil),
                        }
                    })?
                    .into_lua(lua),
                "getDoorIdByPosition" => lua
                    .create_function(|_, (house, position): (LuaTable, LuaValue)| {
                        let id = house.get::<u32>("_id")?;
                        let position = position_from_lua_value(&position)?;
                        Ok(with_world(|world| {
                            world.house_system.get_door_id_by_position(id, position)
                        })
                        .flatten()
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "canEditAccessList" => lua
                    .create_function(|_, (house, list_id, player): (LuaTable, u32, LuaValue)| {
                        let id = house.get::<u32>("_id")?;
                        let Some((guid, name)) = player_identity(player) else {
                            return Ok(false);
                        };

                        Ok(with_world(|world| {
                            let house = world.house_system.get_house(id);
                            house.is_some_and(|house| {
                                level_in(world, house, guid, &name) == HouseAccessLevel::Owner
                                    || house.can_edit_access_list(list_id, guid, &name)
                            })
                        })
                        .unwrap_or(false))
                    })?
                    .into_lua(lua),
                "isInvited" => lua
                    .create_function(|_, (house, player): (LuaTable, LuaValue)| {
                        let id = house.get::<u32>("_id")?;
                        let Some((guid, name)) = player_identity(player) else {
                            return Ok(false);
                        };

                        Ok(with_world(|world| {
                            world
                                .house_system
                                .get_house(id)
                                .map(|house| level_in(world, house, guid, &name) != HouseAccessLevel::NotInvited)
                        })
                        .flatten()
                        .unwrap_or(false))
                    })?
                    .into_lua(lua),
                "getAccessList" => lua
                    .create_function(|lua, (house, list_id): (LuaTable, u32)| {
                        let id = house.get::<u32>("_id")?;
                        match with_world(|world| world.house_system.get_access_list(id, list_id))
                            .flatten()
                        {
                            Some(text) => Ok(LuaValue::String(lua.create_string(&text)?)),
                            None => Ok(LuaValue::Boolean(false)),
                        }
                    })?
                    .into_lua(lua),
                "setAccessList" => lua
                    .create_function(|_, (house, list_id, text): (LuaTable, u32, String)| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world_mut(|world| {
                            world.house_system.set_access_list(id, list_id, text)
                        })
                        .unwrap_or(false))
                    })?
                    .into_lua(lua),
                "getExitPosition" => lua
                    .create_function(|lua, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        let position = with_world(|world| {
                            let house = world.house_system.get_house(id)?;
                            Some(house.exit_pos.unwrap_or(house.entry_pos))
                        })
                        .flatten();

                        match position {
                            Some(position) => {
                                let table = lua.create_table()?;
                                table.set("x", position.x)?;
                                table.set("y", position.y)?;
                                table.set("z", position.z)?;
                                Ok(LuaValue::Table(table))
                            }
                            None => Ok(LuaNil),
                        }
                    })?
                    .into_lua(lua),
                "setHouseOwner" => lua
                    .create_function(|_, (house, owner_guid): (LuaTable, u32)| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world_mut(|world| {
                            world.set_house_owner(id, owner_guid);
                        })
                        .is_some())
                    })?
                    .into_lua(lua),
                "hasItemOnTile" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_has_items(id)).unwrap_or(false))
                    })?
                    .into_lua(lua),
                "getPrice" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_system.get_house(id).map(|house| house.price()))
                            .flatten()
                            .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "isGuildhall" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_system.get_house(id).map(|house| house.guildhall))
                            .flatten()
                            .unwrap_or(false))
                    })?
                    .into_lua(lua),
                "getOwnerName" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_system.get_house(id).map(|house| house.owner_name.clone()))
                            .flatten()
                            .unwrap_or_default())
                    })?
                    .into_lua(lua),
                "getOwnerAccountId" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_system.get_house(id).map(|house| house.owner_account))
                            .flatten()
                            .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getDoorCount" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_system.get_house(id).map(|house| house.doors.len() as u32))
                            .flatten()
                            .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "getDoors" => lua
                    .create_function(|lua, house: LuaTable| {
                        house_items(lua, house.get("_id")?, |item| item.house_door_id.is_some())
                    })?
                    .into_lua(lua),
                "getBeds" => lua
                    .create_function(|lua, house: LuaTable| {
                        house_items(lua, house.get("_id")?, |item| {
                            get_item_type(item.type_id).is_some_and(|kind| kind.is_bed())
                        })
                    })?
                    .into_lua(lua),
                "getTiles" => lua
                    .create_function(|lua, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        let tiles = with_world(|world| world.house_positions(id))
                        .unwrap_or_default();

                        let table = lua.create_table()?;
                        for (i, pos) in tiles.iter().enumerate() {
                            let tile_ref = crate::lua::refs::LuaTileRef {
                                x: pos.x,
                                y: pos.y,
                                z: pos.z,
                            };
                            table.set(i + 1, lua.create_userdata(tile_ref)?)?;
                        }
                        Ok(table)
                    })?
                    .into_lua(lua),
                "getTileCount" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_positions(id).len() as u32)
                        .unwrap_or(0))
                    })?
                    .into_lua(lua),
                "setNewOwnerGuid" => lua
                    .create_function(|_, (house, guid): (LuaTable, Option<u32>)| {
                        let id = house.get::<u32>("_id")?;
                        let done = with_world_mut(|world| world.schedule_house_owner(id, guid.unwrap_or(0)));
                        Ok(done.unwrap_or(false).then_some(true))
                    })?
                    .into_lua(lua),
                "startTrade" => lua
                    .create_function(|_, (house, player, partner): (LuaTable, LuaValue, LuaValue)| {
                        let id = house.get::<u32>("_id")?;
                        let (Some(player), Some(partner)) = (creature_id(&player), creature_id(&partner)) else {
                            return Ok(None);
                        };
                        Ok(with_world_mut(|world| world.start_house_trade(id, player, partner)))
                    })?
                    .into_lua(lua),
                "kickPlayer" => lua
                    .create_function(|_, (house, player, target): (LuaTable, LuaValue, LuaValue)| {
                        let id = house.get::<u32>("_id")?;
                        let (Some(player), Some(target)) = (creature_id(&player), creature_id(&target)) else {
                            return Ok(false);
                        };
                        Ok(with_world_mut(|world| world.kick_from_house(id, Some(player), target)).unwrap_or(false))
                    })?
                    .into_lua(lua),
                "getAccessLevel" => lua
                    .create_function(|_, (house, player): (LuaTable, LuaValue)| {
                        let id = house.get::<u32>("_id")?;
                        let Some((guid, name)) = player_identity(player) else { return Ok(None) };
                        Ok(with_world(|world| {
                            let house = world.house_system.get_house(id)?;
                            Some(level_in(world, house, guid, &name) as u8)
                        })
                        .flatten())
                    })?
                    .into_lua(lua),
                "isInAccessList" => lua
                    .create_function(|_, (house, player, list_id): (LuaTable, LuaValue, u32)| {
                        let id = house.get::<u32>("_id")?;
                        let Some((guid, name)) = player_identity(player) else { return Ok(false) };
                        Ok(with_world(|world| {
                            let house = world.house_system.get_house(id)?;
                            Some(house.is_in_access_list(list_id, guid, &name))
                        })
                        .flatten()
                        .unwrap_or(false))
                    })?
                    .into_lua(lua),
                "hasNewOwnership" => lua
                    .create_function(|_, house: LuaTable| {
                        let id = house.get::<u32>("_id")?;
                        Ok(with_world(|world| world.house_system.get_house(id).map(|house| house.new_owner >= 0 && crate::config::get_boolean("togglehouseTransferOnRestart")))
                            .flatten()
                            .unwrap_or(false))
                    })?
                    .into_lua(lua),
                _ => lua
                    .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                    .into_lua(lua),
            },
        )?;

    house_mt.set("__index", house_index)?;
    lua.set_named_registry_value("__house_mt", house_mt.clone())?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("House", house_mt)?;
    Ok(())
}

fn register_town_metatable(lua: &Lua) -> LuaResult<()> {
    let town_mt = lua.create_table()?;
    let town_index =
        lua.create_function(
            |lua, (_table, key): (LuaTable, String)| match key.as_str() {
                "getId" => lua
                    .create_function(|_, town: LuaTable| town.get::<u32>("_id"))?
                    .into_lua(lua),
                "getName" => lua
                    .create_function(|_, town: LuaTable| {
                        let id = town.get::<u32>("_id")?;
                        Ok(with_world(|world| {
                            world
                                .house_system
                                .get_town(id)
                                .map(|town| town.name.clone())
                        })
                        .flatten()
                        .unwrap_or_default())
                    })?
                    .into_lua(lua),
                "getTemplePosition" => lua
                    .create_function(|lua, town: LuaTable| {
                        let id = town.get::<u32>("_id")?;
                        let position = with_world(|world| {
                            world
                                .house_system
                                .get_town(id)
                                .map(|town| town.temple_position)
                        })
                        .flatten();

                        match position {
                            Some(position) => {
                                let table = lua.create_table()?;
                                table.set("x", position.x)?;
                                table.set("y", position.y)?;
                                table.set("z", position.z)?;
                                Ok(LuaValue::Table(table))
                            }
                            None => Ok(LuaNil),
                        }
                    })?
                    .into_lua(lua),
                "addChildKeywordNode" => lua
                    .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?
                    .into_lua(lua),
                _ => lua
                    .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                    .into_lua(lua),
            },
        )?;

    town_mt.set("__index", town_index)?;
    lua.set_named_registry_value("__town_mt", town_mt.clone())?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Town", town_mt)?;
    Ok(())
}

pub fn register_house(lua: &Lua) -> LuaResult<()> {
    register_house_metatable(lua)?;
    register_town_metatable(lua)?;

    let house_meta = lua.create_table()?;
    house_meta.set(
        "__call",
        lua.create_function(|lua, (_self, value): (LuaValue, LuaValue)| {
            match lookup_house_id(value) {
                Some(id) => push_house_ref(lua, id),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    let house_table = lua.create_table()?;
    house_table.set(
        "getById",
        lua.create_function(|lua, id: u32| push_house_ref(lua, id))?,
    )?;
    house_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            match with_world(|world| {
                world
                    .house_system
                    .get_house_by_name(&name)
                    .map(|house| house.id)
            })
            .flatten()
            {
                Some(id) => push_house_ref(lua, id),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    house_table.set_metatable(Some(house_meta));
    lua.globals().set("House", house_table)?;

    let town_meta = lua.create_table()?;
    town_meta.set(
        "__call",
        lua.create_function(|lua, (_self, value): (LuaValue, LuaValue)| {
            match lookup_town_id(value) {
                Some(id) => push_town_ref(lua, id),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    let town_table = lua.create_table()?;
    town_table.set(
        "getById",
        lua.create_function(|lua, id: u32| push_town_ref(lua, id))?,
    )?;
    town_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            match with_world(|world| {
                world
                    .house_system
                    .get_town_by_name(&name)
                    .map(|town| town.id)
            })
            .flatten()
            {
                Some(id) => push_town_ref(lua, id),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    town_table.set_metatable(Some(town_meta));
    lua.globals().set("Town", town_table)?;

    lua.globals().set("GUEST_LIST", GUEST_LIST)?;
    lua.globals().set("SUBOWNER_LIST", SUBOWNER_LIST)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9f: unit tests House/Town bindings (no GameWorld populated)
//
// `with_world(...)` returns None when no world ptr is set, so all bindings
// that depend on `world.house_system` gracefully return their fallback
// values (0, "", false, nil). These tests cover the metatable wiring,
// constructor dispatch, and fallback behaviour in pure mlua VM.
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_lua() -> Lua {
        let lua = Lua::new();
        // Class metatable registry (required by register_house)
        let class_mt = lua
            .create_table()
            .expect("create class mt registry");
        lua.set_named_registry_value("__class_metatables", class_mt)
            .expect("set class mt registry");
        register_house(&lua).expect("register House class");
        lua
    }

    // ─── globals registration ───────────────────────────────────────────────

    #[test]
    fn house_global_table_is_registered() {
        let lua = setup_lua();
        let exists: bool = lua
            .load("return type(House) == 'table'")
            .eval()
            .unwrap();
        assert!(exists);
    }

    #[test]
    fn town_global_table_is_registered() {
        let lua = setup_lua();
        let exists: bool = lua
            .load("return type(Town) == 'table'")
            .eval()
            .unwrap();
        assert!(exists);
    }

    #[test]
    fn guest_list_constant_registered() {
        let lua = setup_lua();
        let v: u32 = lua.load("return GUEST_LIST").eval().unwrap();
        assert_eq!(v, GUEST_LIST);
        assert_eq!(v, 0x100);
    }

    #[test]
    fn subowner_list_constant_registered() {
        let lua = setup_lua();
        let v: u32 = lua.load("return SUBOWNER_LIST").eval().unwrap();
        assert_eq!(v, SUBOWNER_LIST);
        assert_eq!(v, 0x101);
    }

    #[test]
    fn guest_list_differs_from_subowner_list() {
        assert_ne!(GUEST_LIST, SUBOWNER_LIST);
    }

    #[test]
    fn class_metatables_registry_holds_house() {
        let lua = setup_lua();
        // Direct named registry lookup (mlua API) — debug stdlib not loaded
        // in minimal VM, so we go straight to mlua's registry bridge.
        let house_mt: LuaTable = lua
            .named_registry_value("__house_mt")
            .expect("__house_mt should exist");
        // The metatable must define __index
        let has_index: bool = house_mt.contains_key("__index").unwrap();
        assert!(has_index);
    }

    #[test]
    fn class_metatables_registry_holds_town() {
        let lua = setup_lua();
        let town_mt: LuaTable = lua
            .named_registry_value("__town_mt")
            .expect("__town_mt should exist");
        let has_index: bool = town_mt.contains_key("__index").unwrap();
        assert!(has_index);
    }

    // ─── House constructor (no world → returns nil) ─────────────────────────

    #[test]
    fn house_call_with_int_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return House(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_call_with_zero_id_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return House(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_call_with_negative_id_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return House(-5) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_call_with_string_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return House('Sun Street 1') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_call_with_nil_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return House(nil) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_call_with_bool_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return House(true) == nil").eval().unwrap();
        assert!(is_nil);
    }

    // ─── House static methods ───────────────────────────────────────────────

    #[test]
    fn house_get_by_id_static_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return House.getById(42) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_get_by_name_static_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return House.getByName('Castle') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_get_by_id_is_function() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return type(House.getById) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn house_get_by_name_is_function() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return type(House.getByName) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ─── Town constructor / static (no world → nil) ─────────────────────────

    #[test]
    fn town_call_with_int_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Town(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_call_with_zero_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Town(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_call_with_string_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Town('Thais') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_call_with_nil_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Town(nil) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_get_by_id_static_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Town.getById(7) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_get_by_name_static_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Town.getByName('Carlin') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_get_by_id_is_function() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return type(Town.getById) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ─── push_house_ref / push_town_ref direct (no world → LuaNil) ──────────
    //
    // We can't construct a real house ref without world, but we can verify
    // the helpers return LuaNil cleanly for any id.

    #[test]
    fn push_house_ref_no_world_returns_nil_value() {
        let lua = setup_lua();
        let val = push_house_ref(&lua, 1).expect("call ok");
        assert!(matches!(val, LuaNil));
    }

    #[test]
    fn push_house_ref_no_world_returns_nil_for_zero() {
        let lua = setup_lua();
        let val = push_house_ref(&lua, 0).expect("call ok");
        assert!(matches!(val, LuaNil));
    }

    #[test]
    fn push_town_ref_no_world_returns_nil_value() {
        let lua = setup_lua();
        let val = push_town_ref(&lua, 1).expect("call ok");
        assert!(matches!(val, LuaNil));
    }

    #[test]
    fn push_town_ref_no_world_returns_nil_for_large_id() {
        let lua = setup_lua();
        let val = push_town_ref(&lua, u32::MAX).expect("call ok");
        assert!(matches!(val, LuaNil));
    }

    // ─── House metatable methods (manual ref bypass) ────────────────────────
    //
    // Build a fake house ref table with the metatable applied. The metatable
    // dispatch reads `_id` and queries world; with no world, fallback values
    // come back. This exercises the __index dispatcher path itself.

    fn make_fake_house(lua: &Lua, id: u32) -> LuaTable {
        let house = lua.create_table().unwrap();
        house.set("_id", id).unwrap();
        house.set("_type", "House").unwrap();
        let mt: LuaTable = lua.named_registry_value("__house_mt").unwrap();
        house.set_metatable(Some(mt));
        house
    }

    fn make_fake_town(lua: &Lua, id: u32) -> LuaTable {
        let town = lua.create_table().unwrap();
        town.set("_id", id).unwrap();
        town.set("_type", "Town").unwrap();
        let mt: LuaTable = lua.named_registry_value("__town_mt").unwrap();
        town.set_metatable(Some(mt));
        town
    }

    #[test]
    fn fake_house_get_id_returns_stored_id() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 42);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getId()").eval().unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn fake_house_get_name_no_world_returns_empty_string() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: String = lua.load("return h:getName()").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn fake_house_get_owner_guid_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getOwnerGuid()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_set_owner_guid_no_world_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua.load("return h:setOwnerGuid(99)").eval().unwrap();
        assert!(!v, "no world → with_world_mut returns None → false");
    }

    #[test]
    fn fake_house_set_house_owner_no_world_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua.load("return h:setHouseOwner(7)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn fake_house_get_rent_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getRent()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_get_size_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getSize()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_get_bed_count_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getBedCount()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_get_town_id_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getTownId()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_get_town_no_world_returns_nil() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua.load("return h:getTown() == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_get_entry_position_no_world_returns_nil() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua
            .load("return h:getEntryPosition() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_get_exit_position_no_world_returns_nil() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua
            .load("return h:getExitPosition() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_get_door_id_by_position_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua
            .load("return h:getDoorIdByPosition({x=100,y=200,z=7})")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_can_edit_access_list_invalid_player_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        // player_identity returns None for plain integer → false branch
        let v: bool = lua
            .load("return h:canEditAccessList(GUEST_LIST, 12345)")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn fake_house_is_invited_invalid_player_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua
            .load("return h:isInvited(99999)")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn fake_house_get_access_list_no_world_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        // Falls into None branch → returns LuaValue::Boolean(false)
        let v: bool = lua
            .load("return h:getAccessList(GUEST_LIST) == false")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_set_access_list_no_world_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua
            .load("return h:setAccessList(GUEST_LIST, 'foo')")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn fake_house_has_item_on_tile_no_world_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua
            .load("return h:hasItemOnTile({x=100,y=100,z=7})")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn fake_house_get_price_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getPrice()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_get_tiles_no_world_returns_empty_table() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return #h:getTiles()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_get_tile_count_no_world_returns_zero() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getTileCount()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn fake_house_set_new_owner_guid_needs_the_house() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua.load("return h:setNewOwnerGuid(7) == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_set_new_owner_guid_with_nil_needs_the_house() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua.load("return h:setNewOwnerGuid(nil) == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_has_new_ownership_no_world_returns_false() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua.load("return h:hasNewOwnership()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn fake_house_unknown_method_returns_nil() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        let v: bool = lua
            .load("return h:bogusUnknownMethod() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_house_get_id_with_max_u32() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, u32::MAX);
        lua.globals().set("h", house).unwrap();
        let v: u32 = lua.load("return h:getId()").eval().unwrap();
        assert_eq!(v, u32::MAX);
    }

    // ─── Town metatable methods ─────────────────────────────────────────────

    #[test]
    fn fake_town_get_id_returns_stored_id() {
        let lua = setup_lua();
        let town = make_fake_town(&lua, 5);
        lua.globals().set("t", town).unwrap();
        let v: u32 = lua.load("return t:getId()").eval().unwrap();
        assert_eq!(v, 5);
    }

    #[test]
    fn fake_town_get_name_no_world_returns_empty_string() {
        let lua = setup_lua();
        let town = make_fake_town(&lua, 1);
        lua.globals().set("t", town).unwrap();
        let v: String = lua.load("return t:getName()").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn fake_town_get_temple_position_no_world_returns_nil() {
        let lua = setup_lua();
        let town = make_fake_town(&lua, 1);
        lua.globals().set("t", town).unwrap();
        let v: bool = lua
            .load("return t:getTemplePosition() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_town_add_child_keyword_node_returns_true() {
        let lua = setup_lua();
        let town = make_fake_town(&lua, 1);
        lua.globals().set("t", town).unwrap();
        // Method always returns true
        let v: bool = lua
            .load("return t:addChildKeywordNode('hello')")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_town_unknown_method_returns_nil() {
        let lua = setup_lua();
        let town = make_fake_town(&lua, 1);
        lua.globals().set("t", town).unwrap();
        let v: bool = lua
            .load("return t:nonexistentMethod() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fake_town_id_zero_round_trip() {
        let lua = setup_lua();
        let town = make_fake_town(&lua, 0);
        lua.globals().set("t", town).unwrap();
        let v: u32 = lua.load("return t:getId()").eval().unwrap();
        assert_eq!(v, 0);
    }

    // ─── helper coverage: position_from_lua_value via getDoorIdByPosition ───

    #[test]
    fn position_from_lua_value_table_default_z() {
        // table without z → defaults to 7 (verified indirectly: no error path)
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        // {x,y} only — z defaults to 7. No panic = pass.
        let v: u32 = lua
            .load("return h:getDoorIdByPosition({x=10,y=20})")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn position_from_lua_value_table_partial_x() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        // empty table → x=0, y=0, z=7
        let v: u32 = lua
            .load("return h:getDoorIdByPosition({})")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn position_from_lua_value_non_table_falls_back() {
        let lua = setup_lua();
        let house = make_fake_house(&lua, 1);
        lua.globals().set("h", house).unwrap();
        // number arg → falls into _ branch → Position(0,0,7); no error
        let v: u32 = lua
            .load("return h:hasItemOnTile(42) and 1 or 0")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    // ─── lookup_house_id / lookup_town_id float coercion ────────────────────

    #[test]
    fn house_call_with_float_no_world_returns_nil() {
        let lua = setup_lua();
        // float > 0 takes the LuaValue::Number branch → with_world fails → nil
        let is_nil: bool = lua.load("return House(2.5) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn town_call_with_float_no_world_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Town(3.14) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn house_call_with_negative_float_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return House(-1.5) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn a_house_lists_its_doors() {
        use crate::utils::definitions::Position;
        use crate::world::tile::TileItem;

        let lua = crate::lua::environment::create_lua_state().unwrap();
        let mut world = crate::game::game::GameWorld::default();
        let house = crate::game::house_system::House { id: 5, ..Default::default() };
        world.house_system.insert_house(house);
        for (x, door) in [(100, Some(3)), (101, None)] {
            let mut map = world.map.write();
            let tile = map.get_or_create_tile(Position::new(x, 100, 7));
            tile.house_id = Some(5);
            tile.items.push(TileItem {
                slot: 0,
                type_id: 1628,
                subtype: 1,
                action_id: 0,
                unique_id: 0,
                house_door_id: door,
                text: None,
            });
        }
        crate::lua::world_bridge::set_world(&mut world);
        let result = lua
            .load(
                "local doors = House(5):getDoors()
                assert(#doors == 1 and doors[1]:getId() == 1628)
                assert(doors[1]:getPosition().x == 100)
                assert(#House(5):getBeds() == 0)",
            )
            .exec();
        crate::lua::world_bridge::clear_world();
        result.unwrap();
    }
}
