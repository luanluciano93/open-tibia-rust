//! CreatureEvents that carry arguments: advance, prepare death, kill, death.
//!
//! C++ `lua/creature/creatureevent.cpp`. An event only runs for the creatures
//! that registered it (`creature:registerEvent(name)` or the `events` list of
//! the monster type); login, logout and advance run for everybody.

use std::collections::{HashMap, HashSet};

use mlua::prelude::*;

use crate::creatures::monster::monster::get_monster_type;
use crate::game::game::GameWorld;
use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef};
use crate::lua::world_bridge::with_world;
use crate::utils::definitions::CreatureId;

pub const SKILL_MAGLEVEL: u8 = 13;
pub const SKILL_LEVEL: u8 = 14;

const REGISTRY: &str = "__registered_events_by_creature";

/// Buckets of `__creature_events_by_type`, at the index of `CREATURE_EVENT_*`.
const TYPES: [&str; 13] = [
    "",
    "login",
    "logout",
    "think",
    "preparedeath",
    "death",
    "kill",
    "advance",
    "modalwindow",
    "textedit",
    "healthchange",
    "manachange",
    "extendedopcode",
];

pub fn type_name(event_type: u8) -> Option<&'static str> {
    TYPES.get(usize::from(event_type)).copied().filter(|name| !name.is_empty())
}

/// What scripts registered (true) and unregistered (false) on one creature.
pub struct Own(HashMap<String, bool>);

impl Own {
    pub fn of(lua: &Lua, id: CreatureId) -> Self {
        let events = lua
            .named_registry_value::<LuaTable>(REGISTRY)
            .and_then(|registry| registry.raw_get::<Option<LuaTable>>(id.to_string()));
        let events = events.ok().flatten();
        Self(events.map(|own| own.pairs().flatten().collect()).unwrap_or_default())
    }

    /// Whether the creature runs the event: the events of the monster type
    /// count, unless a script took one away.
    pub fn has(&self, world: &GameWorld, id: CreatureId, name: &str) -> bool {
        self.0.get(name).copied().unwrap_or_else(|| {
            world.monsters.get(&id).is_some_and(|monster| {
                monster.registered_events.iter().any(|event| event == name)
                    || get_monster_type(&monster.type_name)
                        .is_some_and(|kind| kind.events.iter().any(|event| event == name))
            })
        })
    }
}

/// Names registered by one creature.
pub fn registered_names(lua: &Lua, creature_id: CreatureId) -> HashSet<String> {
    let own = Own::of(lua, creature_id);
    let mut names: HashSet<String> = with_world(|world| {
        let monster = world.monsters.get(&creature_id)?;
        let kind = get_monster_type(&monster.type_name);
        let of_type = kind.into_iter().flat_map(|kind| kind.events.iter());
        Some(monster.registered_events.iter().chain(of_type).cloned().collect())
    })
    .flatten()
    .unwrap_or_default();
    for (name, on) in own.0 {
        if on {
            names.insert(name);
        } else {
            names.remove(&name);
        }
    }
    names
}

fn exists(lua: &Lua, name: &str) -> bool {
    let Ok(types) = lua.named_registry_value::<LuaTable>("__creature_events_by_type") else {
        return false;
    };
    let mut buckets = types.pairs::<String, LuaTable>().flatten();
    buckets.any(|(_, bucket)| {
        let mut events = bucket.sequence_values::<LuaTable>().flatten();
        events.any(|event| event.raw_get::<String>("_name").is_ok_and(|other| other == name))
    })
}

fn put(lua: &Lua, id: CreatureId, name: &str, on: bool) -> LuaResult<()> {
    let registry = match lua.named_registry_value::<LuaValue>(REGISTRY)? {
        LuaValue::Table(registry) => registry,
        _ => {
            let registry = lua.create_table()?;
            lua.set_named_registry_value(REGISTRY, registry.clone())?;
            registry
        }
    };
    let own = match registry.raw_get::<Option<LuaTable>>(id.to_string())? {
        Some(own) => own,
        None => {
            let own = lua.create_table()?;
            registry.raw_set(id.to_string(), own.clone())?;
            own
        }
    };
    own.raw_set(name, on)
}

/// C++ `Creature::registerCreatureEvent`: false when no script has the name or
/// the creature already registered it. Nil when it left the world.
pub fn register(lua: &Lua, id: CreatureId, name: &str) -> LuaResult<Option<bool>> {
    change(lua, id, name, true)
}

/// C++ `Creature::unregisterCreatureEvent`.
pub fn unregister(lua: &Lua, id: CreatureId, name: &str) -> LuaResult<Option<bool>> {
    change(lua, id, name, false)
}

fn change(lua: &Lua, id: CreatureId, name: &str, on: bool) -> LuaResult<Option<bool>> {
    let own = Own::of(lua, id);
    let has = with_world(|world| {
        world.creatures.contains_key(&id).then(|| own.has(world, id, name))
    });
    let Some(has) = has.flatten() else {
        return Ok(None);
    };
    if has == on || (on && !exists(lua, name)) {
        return Ok(Some(false));
    }
    put(lua, id, name, on)?;
    Ok(Some(true))
}

/// Names of the events of one type, to skip who registered none of them.
pub fn names_of(lua: &Lua, event_type: &str) -> HashSet<String> {
    lua.named_registry_value::<LuaTable>("__creature_events_by_type")
        .and_then(|types| types.get::<Option<LuaTable>>(event_type))
        .ok()
        .flatten()
        .map(|bucket| {
            let events = bucket.sequence_values::<LuaTable>().flatten();
            events.filter_map(|event| event.raw_get::<String>("_name").ok()).collect()
        })
        .unwrap_or_default()
}

/// Whether a creature registered one of `names`.
pub fn has_any(world: &GameWorld, lua: &Lua, id: CreatureId, names: &HashSet<String>) -> bool {
    if names.is_empty() {
        return false;
    }
    let own = Own::of(lua, id);
    names.iter().any(|name| own.has(world, id, name))
}

/// `onThink(creature, interval)`
pub fn think(lua: &Lua, creature: CreatureId, interval: u32) {
    run(lua, creature, "think", (creature_value(lua, Some(creature)), interval));
}

/// The userdata of the creature's own class, or nil.
pub fn creature_value(lua: &Lua, creature_id: Option<CreatureId>) -> LuaValue {
    let Some(id) = creature_id else {
        return LuaNil;
    };
    let kind = with_world(|world| {
        if world.players.contains_key(&id) {
            1
        } else if world.monsters.contains_key(&id) {
            2
        } else if world.npcs.contains_key(&id) {
            3
        } else {
            u8::from(world.creatures.contains_key(&id)) * 4
        }
    });
    let userdata = match kind {
        Some(1) => lua.create_userdata(LuaPlayerRef(id)),
        Some(2) => lua.create_userdata(LuaMonsterRef(id)),
        Some(3) => lua.create_userdata(LuaNpcRef(id)),
        Some(4) => lua.create_userdata(LuaCreatureRef(id)),
        _ => return LuaNil,
    };
    userdata.map_or(LuaNil, LuaValue::UserData)
}

/// Runs the events of one type; the result is false when any returned false.
fn run<A>(lua: &Lua, creature_id: CreatureId, event_type: &str, args: A) -> bool
where
    A: IntoLuaMulti + Clone,
{
    let Some(bucket) = lua
        .named_registry_value::<LuaTable>("__creature_events_by_type")
        .and_then(|types| types.get::<Option<LuaTable>>(event_type))
        .ok()
        .flatten()
    else {
        return true;
    };
    // Snapshot first: a script may register events while it runs.
    let events: Vec<LuaTable> = bucket.sequence_values().flatten().collect();
    let for_all = matches!(event_type, "login" | "logout" | "advance");
    let registered = if for_all { HashSet::new() } else { registered_names(lua, creature_id) };

    let mut result = true;
    for event in events {
        let name = event.raw_get::<String>("_name").unwrap_or_default();
        if !for_all && !registered.contains(&name) {
            continue;
        }
        let Ok(handler) = event.raw_get::<LuaFunction>("_handler") else {
            continue;
        };
        match handler.call::<LuaValue>(args.clone()) {
            Ok(LuaValue::Boolean(false)) => result = false,
            Ok(_) => {}
            Err(e) => {
                tracing::error!("CreatureEvent {name} ({event_type}) of creature {creature_id}: {e:?}");
            }
        }
    }
    result
}

/// `onAdvance(player, skill, oldLevel, newLevel)`
pub fn advance(lua: &Lua, player: CreatureId, skill: u8, old_level: u32, new_level: u32) {
    let creature = creature_value(lua, Some(player));
    run(lua, player, "advance", (creature, skill, old_level, new_level));
}

/// `onPrepareDeath(creature, killer, realDamage)`; the creature lives when one
/// of them returns false.
pub fn prepare_death(lua: &Lua, creature: CreatureId, killer: Option<CreatureId>, damage: i64) -> bool {
    let args = (creature_value(lua, Some(creature)), creature_value(lua, killer), damage);
    run(lua, creature, "preparedeath", args)
}

/// `onKill(creature, target, lastHit)`
pub fn kill(lua: &Lua, creature: CreatureId, target: CreatureId, last_hit: bool) {
    let args = (creature_value(lua, Some(creature)), creature_value(lua, Some(target)), last_hit);
    run(lua, creature, "kill", args);
}

/// `onTextEdit(player, item, text)`; the text stays as it was when one of them
/// returns false.
pub fn text_edit(lua: &Lua, player: CreatureId, item: &LuaTable, text: &str) -> bool {
    run(lua, player, "textedit", (creature_value(lua, Some(player)), item, text))
}

/// `onModalWindow(player, modalWindowId, buttonId, choiceId)`
pub fn modal_window(lua: &Lua, player: CreatureId, window: u32, button: u8, choice: u8) {
    run(lua, player, "modalwindow", (creature_value(lua, Some(player)), window, button, choice));
}

/// Who killed a creature, as `onDeath` receives it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Killers {
    pub last_hit: Option<CreatureId>,
    pub most_damage: Option<CreatureId>,
    pub last_hit_unjustified: bool,
    pub most_damage_unjustified: bool,
}

/// `onDeath(creature, corpse, lasthitkiller, mostdamagekiller,
/// lasthitunjustified, mostdamageunjustified)`
pub fn death(lua: &Lua, creature: CreatureId, corpse: LuaValue, killers: Killers) {
    let args = (
        creature_value(lua, Some(creature)),
        corpse,
        creature_value(lua, killers.last_hit),
        creature_value(lua, killers.most_damage),
        killers.last_hit_unjustified,
        killers.most_damage_unjustified,
    );
    run(lua, creature, "death", args);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::environment::create_lua_state;

    fn lua_with(source: &str) -> Lua {
        let lua = create_lua_state().unwrap();
        lua.load(source).exec().unwrap();
        lua
    }

    #[test]
    fn a_death_event_runs_only_for_who_registered_it() {
        let lua = lua_with(
            r#"
            calls = {}
            for _, name in ipairs({ "First", "Second" }) do
                local event = CreatureEvent(name)
                event:onDeath(function(creature, corpse, killer, mostDamage, unjust, mostUnjust)
                    calls[#calls + 1] = { name = name, unjust = unjust, mostUnjust = mostUnjust }
                    return true
                end)
                event:register()
            end
            "#,
        );
        let registry = lua.create_table().unwrap();
        let events = lua.create_table().unwrap();
        events.set("Second", true).unwrap();
        registry.set("7", events).unwrap();
        lua.set_named_registry_value("__registered_events_by_creature", registry).unwrap();

        let killers = Killers { most_damage_unjustified: true, ..Default::default() };
        death(&lua, 7, LuaNil, killers);
        death(&lua, 8, LuaNil, killers);
        let ok: bool = lua
            .load("return #calls == 1 and calls[1].name == 'Second' and not calls[1].unjust and calls[1].mostUnjust")
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn advance_runs_for_everybody() {
        let lua = lua_with(
            r#"
            local event = CreatureEvent("Any")
            event:onAdvance(function(player, skill, old, new)
                seen = skill * 1000 + old * 10 + new
                return true
            end)
            event:register()
            "#,
        );
        advance(&lua, 7, SKILL_LEVEL, 8, 9);
        assert_eq!(lua.globals().get::<u32>("seen").unwrap(), 14_089);
    }
}
