//! Which script answers for an item or a tile.
//!
//! C++ side: the maps of `Actions` (`lua/creature/actions.cpp`) and of
//! `MoveEvents` (`lua/creature/movement.cpp`). An event is found by the unique
//! id, the action id, the item id or the position of what is used or stepped on.

use mlua::prelude::*;

use crate::utils::definitions::Position;

const INDEX: &str = "__event_index";
/// Moment of the actions; the others are the names of the move events.
pub(crate) const USE: &str = "use";

/// What an item answers for.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Ids {
    pub item: u16,
    pub action: u16,
    pub unique: u16,
}

/// How events are told apart, in the order they are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    Unique,
    Action,
    Item,
    Position,
}

impl By {
    fn keys(self) -> (&'static str, &'static str) {
        match self {
            By::Unique => ("_unique_id", "_unique_ids"),
            By::Action => ("_action_id", "_action_ids"),
            By::Item => ("_item_id", "_item_ids"),
            By::Position => ("_position", "_positions"),
        }
    }

    fn values(self, event: &LuaTable) -> LuaResult<Vec<i64>> {
        let (one, many) = self.keys();
        if self == By::Position {
            let positions: Option<Vec<LuaValue>> = event.raw_get(many)?;
            return Ok(positions.unwrap_or_default().iter().filter_map(position_key).collect());
        }
        if let Some(values) = event.raw_get::<Option<Vec<i64>>>(many)? {
            return Ok(values);
        }
        Ok(event.raw_get::<Option<i64>>(one)?.into_iter().collect())
    }
}

fn key_of(position: Position) -> i64 {
    i64::from(position.x) << 24 | i64::from(position.y) << 8 | i64::from(position.z)
}

fn position_key(value: &LuaValue) -> Option<i64> {
    crate::lua::functions::position_functions::position_from_value(value).ok().map(key_of)
}

fn bucket(lua: &Lua, moment: &str, by: By) -> Option<LuaTable> {
    let index: LuaTable = lua.named_registry_value(INDEX).ok()?;
    let of_moment: LuaTable = index.raw_get(moment).ok()?;
    of_moment.raw_get(by.keys().0).ok()
}

fn bucket_or_new(lua: &Lua, moment: &str, by: By) -> LuaResult<LuaTable> {
    let child = |parent: &LuaTable, name: &str| -> LuaResult<LuaTable> {
        if let Some(table) = parent.raw_get::<Option<LuaTable>>(name)? {
            return Ok(table);
        }
        let table = lua.create_table()?;
        parent.raw_set(name, &table)?;
        Ok(table)
    };
    let index = match lua.named_registry_value::<Option<LuaTable>>(INDEX)? {
        Some(index) => index,
        None => {
            let index = lua.create_table()?;
            lua.set_named_registry_value(INDEX, &index)?;
            index
        }
    };
    child(&child(&index, moment)?, by.keys().0)
}

/// Keep an event under the first kind of filter it has (C++
/// `registerLuaEvent`). The first event of an id wins, except when equipping:
/// there each slot has its own. False when nothing was left to answer for.
pub(crate) fn register(lua: &Lua, moment: &str, event: &LuaTable) -> LuaResult<bool> {
    let slot = |event: &LuaTable| event.raw_get::<Option<String>>("_slot");
    let own_slot = slot(event)?;
    for by in [By::Item, By::Unique, By::Action, By::Position] {
        let mut accepted = false;
        for value in by.values(event)? {
            let bucket = bucket_or_new(lua, moment, by)?;
            let Some(events) = bucket.raw_get::<Option<LuaTable>>(value)? else {
                bucket.raw_set(value, lua.create_sequence_from([event])?)?;
                accepted = true;
                continue;
            };
            let known = events.sequence_values::<LuaTable>().collect::<LuaResult<Vec<_>>>()?;
            let mut taken = false;
            for other in known {
                taken |= slot(&other)? == own_slot;
            }
            if taken {
                tracing::warn!("Duplicate {moment} event for {by:?} {value} in {}", script_of(event));
            }
            events.raw_push(event)?;
            accepted |= !taken;
        }
        if accepted {
            return Ok(true);
        }
    }
    tracing::warn!("{moment} event without a free id, aid, uid or position in {}", script_of(event));
    Ok(false)
}

/// File of the script that handles an event.
pub(crate) fn script_of(event: &LuaTable) -> String {
    let handler = event.raw_get::<LuaFunction>("_handler").ok();
    let source = handler.and_then(|handler| handler.info().source);
    source.map_or_else(|| "?".into(), |source| source.trim_start_matches('@').to_string())
}

/// Every event registered for one id, the one that answers first.
pub(crate) fn events(lua: &Lua, moment: &str, by: By, value: i64) -> Vec<LuaTable> {
    let events = bucket(lua, moment, by).and_then(|bucket| bucket.raw_get::<LuaTable>(value).ok());
    events.map_or_else(Vec::new, |events| {
        events.sequence_values::<LuaTable>().filter_map(Result::ok).collect()
    })
}

fn first(lua: &Lua, moment: &str, by: By, value: i64) -> Option<LuaTable> {
    bucket(lua, moment, by)?.raw_get::<Option<LuaTable>>(value).ok()??.raw_get(1).ok()
}

/// The event that answers for an item.
pub(crate) fn find(lua: &Lua, moment: &str, ids: Ids) -> Option<LuaTable> {
    [(By::Unique, ids.unique), (By::Action, ids.action), (By::Item, ids.item)]
        .into_iter()
        .filter(|(_, id)| *id != 0)
        .find_map(|(by, id)| first(lua, moment, by, id.into()))
}

/// The event that answers for a tile.
pub(crate) fn find_at(lua: &Lua, moment: &str, position: Position) -> Option<LuaTable> {
    first(lua, moment, By::Position, key_of(position))
}

/// The action of an item that lies at `position`.
pub(crate) fn find_action(lua: &Lua, ids: Ids, position: Position) -> Option<LuaTable> {
    let on_map = position.x != 0xFFFF;
    find(lua, USE, ids).or_else(|| find_at(lua, USE, position).filter(|_| on_map))
}

/// The event of an item that goes to or leaves a slot (C++ `getEvent` with a
/// slot, which does not look at the unique id).
pub(crate) fn find_for_slot(lua: &Lua, moment: &str, ids: Ids, slot: usize) -> Option<LuaTable> {
    use crate::items::item_script::{slot_bit, slots_by_name};
    let answers = |event: &LuaTable| match event.raw_get::<Option<String>>("_slot") {
        Ok(Some(name)) => slots_by_name(&name).is_some_and(|slots| slots & slot_bit(slot) != 0),
        _ => true,
    };
    [(By::Action, ids.action), (By::Item, ids.item)]
        .into_iter()
        .filter(|(_, id)| *id != 0)
        .find_map(|(by, id)| events(lua, moment, by, id.into()).into_iter().find(answers))
}

/// Tell of the actions registered by position that never run, because an item
/// of the tile has an id that comes first.
pub(crate) fn report_shadowed(lua: &Lua) {
    const MAX_EXAMPLES: usize = 10;
    let Some(bucket) = bucket(lua, USE, By::Position) else { return };
    let mut shadowed = 0;
    for (key, events) in bucket.pairs::<i64, LuaTable>().filter_map(Result::ok) {
        let position = Position::new((key >> 24) as u16, (key >> 8) as u16, key as u8);
        let items = crate::lua::world_bridge::with_world(|world| {
            let map = world.map.read();
            let ids = |item: &crate::world::tile::TileItem| (item.type_id, item.action_id, item.unique_id);
            map.get_tile(&position).map_or_else(Vec::new, |tile| tile.items.iter().map(ids).collect())
        });
        for (item, action, unique) in items.unwrap_or_default() {
            let taken = [("unique id", By::Unique, unique), ("action id", By::Action, action)]
                .into_iter()
                .find(|(_, by, id)| *id != 0 && first(lua, USE, *by, (*id).into()).is_some());
            let Some((name, _, id)) = taken else { continue };
            shadowed += 1;
            if shadowed <= MAX_EXAMPLES {
                let script = events.raw_get::<LuaTable>(1).map(|event| script_of(&event)).unwrap_or_default();
                tracing::warn!(
                    "The action registered for {position:?} never runs: item {item} there has the {name} \
                     {id}, which comes before the position. Script: {script}"
                );
            }
        }
    }
    if shadowed > MAX_EXAMPLES {
        tracing::warn!("{} more position scripts never run for the same reason", shadowed - MAX_EXAMPLES);
    }
}

/// `:position(...)` of an action or of a move event: one or more positions.
pub(crate) fn add_positions(lua: &Lua, event: &LuaTable, values: &[LuaValue]) -> LuaResult<()> {
    let known: LuaTable = match event.raw_get::<Option<LuaTable>>("_positions")? {
        Some(known) => known,
        None => {
            let table = lua.create_table()?;
            event.raw_set("_positions", &table)?;
            table
        }
    };
    for value in values {
        if position_key(value).is_none() {
            return Err(LuaError::runtime("position expected"));
        }
        known.raw_push(value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(lua: &Lua, code: &str) -> LuaTable {
        lua.load(format!("return {{ {code} }}")).eval().unwrap()
    }

    fn name(event: Option<LuaTable>) -> Option<String> {
        event.map(|event| event.get("name").unwrap())
    }

    #[test]
    fn the_unique_id_comes_before_the_action_id_and_the_item() {
        let lua = Lua::new();
        for code in [
            "name = 'item', _item_id = 10",
            "name = 'action', _action_id = 20, _action_ids = { 20, 21 }",
            "name = 'unique', _unique_id = 30",
        ] {
            assert!(register(&lua, "stepin", &event(&lua, code)).unwrap());
        }
        let find = |item, action, unique| name(find(&lua, "stepin", Ids { item, action, unique }));
        assert_eq!(find(10, 21, 30).as_deref(), Some("unique"));
        assert_eq!(find(10, 21, 0).as_deref(), Some("action"));
        assert_eq!(find(10, 22, 31).as_deref(), Some("item"));
        assert_eq!(find(11, 0, 0), None);
        assert!(super::find(&lua, "stepout", Ids { item: 10, action: 20, unique: 30 }).is_none());
    }

    #[test]
    fn the_first_event_of_an_id_wins_and_other_filters_are_left_out() {
        let lua = Lua::new();
        let first = event(&lua, "name = 'first', _item_id = 10, _action_id = 20");
        assert!(register(&lua, USE, &first).unwrap());
        assert!(!register(&lua, USE, &event(&lua, "name = 'second', _item_id = 10")).unwrap());
        let by = |item, action| name(find(&lua, USE, Ids { item, action, unique: 0 }));
        assert_eq!(by(10, 0).as_deref(), Some("first"));
        assert_eq!(by(0, 20), None, "an event with item ids answers only for them");
        assert_eq!(events(&lua, USE, By::Item, 10).len(), 2);
    }

    #[test]
    fn a_position_answers_only_on_the_map() {
        let lua = Lua::new();
        let lever = event(&lua, "name = 'lever'");
        let at = |code: &str| lua.load(format!("return {code}")).eval::<LuaValue>().unwrap();
        add_positions(&lua, &lever, &[at("{ x = 5, y = 6, z = 7 }"), at("{ x = 8, y = 6, z = 7 }")])
            .unwrap();
        assert!(add_positions(&lua, &lever, &[LuaValue::Nil]).is_err());
        register(&lua, USE, &lever).unwrap();
        let find = |x, y| name(find_action(&lua, Ids::default(), Position::new(x, y, 7)));
        assert_eq!(find(8, 6).as_deref(), Some("lever"));
        assert_eq!(find(9, 6), None);
        assert_eq!(find(0xFFFF, 6), None);
    }

    #[test]
    fn each_slot_has_its_own_equip_event() {
        let lua = Lua::new();
        for code in ["name = 'ring', _item_id = 10, _slot = 'ring'", "name = 'ammo', _item_id = 10, _slot = 'ammo'"] {
            assert!(register(&lua, "equip", &event(&lua, code)).unwrap());
        }
        let find = |slot| name(find_for_slot(&lua, "equip", Ids { item: 10, ..Ids::default() }, slot));
        assert_eq!(find(9).as_deref(), Some("ring"));
        assert_eq!(find(10).as_deref(), Some("ammo"));
        assert_eq!(find(1), None);
    }
}
