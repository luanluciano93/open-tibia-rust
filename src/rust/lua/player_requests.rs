//! Events of the scripts that only tell something about a player.

use mlua::prelude::*;

use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch::dispatch_event_callback;
use crate::lua::events_xml;
use crate::lua::functions::position_functions::make_position_table;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Position};

/// Run the method of `events.xml` and then the callbacks.
fn tell(lua: &Lua, method: &str, callback: &str, args: Vec<LuaValue>) {
    if let Some(event) = events_xml::event(lua, method) {
        if let Err(e) = event.call::<()>(LuaMultiValue::from_vec(args.clone())) {
            tracing::error!("{method}: {e:?}");
        }
    }
    dispatch_event_callback(lua, callback, &args);
}

/// C++ `Player::addStorageValue`: the quest log follows the storages.
pub fn set_storage(lua: &Lua, id: CreatureId, key: i32, value: i32) {
    let changed = with_world_mut(|world| {
        let player = world.players.get_mut(&id)?;
        let old = player.get_storage(key);
        player.set_storage(key, value);
        Some((old, world.tick_count))
    });
    let Some((old, now)) = changed.flatten().filter(|_| value != -1) else { return };
    let numbers = [i64::from(key), value.into(), old.into(), now as i64].map(LuaValue::Integer);
    let args = std::iter::once(creature_value(lua, Some(id))).chain(numbers).collect();
    tell(lua, "Player:onStorageUpdate", "playerOnStorageUpdate", args);
}

/// C++ `Game::playerReportBug`.
pub fn report_bug(lua: &Lua, id: CreatureId, category: u8, message: &str, position: Option<Position>) {
    if with_world(|world| world.players.contains_key(&id)) != Some(true) {
        return;
    }
    let args = || -> LuaResult<Vec<LuaValue>> {
        let position = make_position_table(lua, position.unwrap_or_default())?;
        Ok(vec![
            creature_value(lua, Some(id)),
            message.into_lua(lua)?,
            LuaValue::Table(position),
            LuaValue::Integer(category.into()),
        ])
    };
    match args() {
        Ok(args) => tell(lua, "Player:onReportBug", "playerOnReportBug", args),
        Err(e) => tracing::error!("Player:onReportBug: {e:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::game::game::GameWorld;
    use crate::lua::world_bridge::{clear_world, set_world};

    #[test]
    fn a_new_storage_value_reaches_the_scripts() {
        let lua = Lua::new();
        let seen: LuaTable = lua.create_table().expect("table");
        lua.globals().set("seen", &seen).expect("global");
        let handler: LuaFunction = lua
            .load("function(_, key, value, old, time) seen[#seen + 1] = key .. ' ' .. value .. ' ' .. old .. ' ' .. time end")
            .eval()
            .expect("handler");
        let callback = lua.create_table().expect("table");
        callback.set("playerOnStorageUpdate", handler).expect("callback");
        let bucket = lua.create_table().expect("table");
        bucket.push(callback).expect("bucket");
        let by_name = lua.create_table().expect("table");
        by_name.set("playerOnStorageUpdate", bucket).expect("name");
        lua.set_named_registry_value("__event_callbacks_by_name", by_name).expect("registry");

        let mut world = GameWorld::default();
        world.players.insert(1, Player::new(1, 1));
        world.tick_count = 7;
        set_world(&mut world);
        for value in [3, 4, -1] {
            set_storage(&lua, 1, 50, value);
        }
        clear_world();
        assert_eq!(world.players[&1].get_storage(50), -1);
        let seen: Vec<String> = seen.sequence_values().flatten().collect();
        assert_eq!(seen, ["50 3 -1 7", "50 4 3 7"], "erasing one tells nobody");
    }
}
