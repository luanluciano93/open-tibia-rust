//! Scripts of the monster types (`mType.onThink`, `onAppear`, `onMove`...) and
//! the `think` event of the creatures. C++ `Monster::onCreatureAppear` and
//! company, and `Creature::onThink`.
//!
//! Most types have no script. Only the monsters of those that do watch the
//! creatures around, so a step costs nothing where nobody is watching.

use std::collections::{HashMap, HashSet};

use fxhash::FxHashSet;
use mlua::prelude::*;

use crate::game::chat_constants::TALKTYPE_YELL;
use crate::game::npc_events::TALKTYPE_MONSTER_YELL;
use crate::game::creature_control::position_in_view;
use crate::game::game::GameWorld;
use crate::game::npc_events::position_to_lua;
use crate::lua::creature_events::{self, creature_value};
use crate::lua::world_bridge::with_world;
use crate::utils::definitions::{CreatureId, Position};

pub const THINK_INTERVAL_MS: u32 = 1000;

/// Script fields of a monster type, at the index of their `MONSTERS_EVENT_*`.
pub const EVENTS: [&str; 8] = [
    "",
    "onThink",
    "onAppear",
    "onDisappear",
    "onMove",
    "onSay",
    "onPlayerAttack",
    "onSpawn",
];
const WATCHING: [&str; 4] = ["onAppear", "onDisappear", "onMove", "onSay"];

/// What a creature did, for the scripts that run after it.
#[derive(Debug, Clone)]
pub enum Witnessed {
    Appear { id: CreatureId, at: Position },
    Spawn { id: CreatureId },
    Step { id: CreatureId, from: Position, to: Position },
    Speech { id: CreatureId, kind: u8, text: String, listener: Option<CreatureId> },
}

// ── Which types have scripts ─────────────────────────────────────────────────

struct Scripted {
    /// Key of the type in `__monsterTypes`, which keeps the case of the file.
    key: String,
    events: HashSet<&'static str>,
}

/// Types with some script, by lowercase name.
struct ScriptedTypes(HashMap<String, Scripted>);

fn read_types(lua: &Lua) -> ScriptedTypes {
    let mut found = HashMap::new();
    if let Ok(types) = lua.globals().get::<LuaTable>("__monsterTypes") {
        for (key, kind) in types.pairs::<String, LuaTable>().flatten() {
            let has = |event: &&str| matches!(kind.raw_get(*event), Ok(LuaValue::Function(_)));
            let events: HashSet<&'static str> = EVENTS[1..].iter().copied().filter(has).collect();
            if !events.is_empty() {
                found.insert(key.to_lowercase(), Scripted { key, events });
            }
        }
    }
    ScriptedTypes(found)
}

/// Look the types up again: one of them was created or got a script.
pub fn types_changed(lua: &Lua) {
    lua.remove_app_data::<ScriptedTypes>();
}

fn with_type<R>(lua: &Lua, type_name: &str, read: impl FnOnce(&Scripted) -> R) -> Option<R> {
    if lua.app_data_ref::<ScriptedTypes>().is_none() {
        lua.set_app_data(read_types(lua));
    }
    let types = lua.app_data_ref::<ScriptedTypes>()?;
    types.0.get(&type_name.to_lowercase()).map(read)
}

/// Function a monster file assigned to its type, such as `mType.onThink`.
pub fn handler(lua: &Lua, type_name: &str, event: &str) -> Option<LuaFunction> {
    let key = with_type(lua, type_name, |kind| {
        kind.events.contains(event).then(|| kind.key.clone())
    })??;
    lua.globals()
        .get::<LuaTable>("__monsterTypes")
        .and_then(|types| types.raw_get::<LuaTable>(key))
        .and_then(|kind| kind.raw_get::<Option<LuaFunction>>(event))
        .ok()?
}

fn type_name_of(id: CreatureId) -> Option<String> {
    with_world(|world| world.monsters.get(&id).map(|monster| monster.type_name.clone())).flatten()
}

/// Run one script of a monster. Whether it returned true.
fn call(
    lua: &Lua,
    id: CreatureId,
    event: &str,
    args: impl FnOnce(&Lua) -> LuaResult<Vec<LuaValue>>,
) -> bool {
    let Some(function) = type_name_of(id).and_then(|name| handler(lua, &name, event)) else {
        return false;
    };
    let result = args(lua).and_then(|args| {
        let mut all = LuaMultiValue::from_vec(args);
        all.push_front(creature_value(lua, Some(id)));
        function.call::<LuaValue>(all)
    });
    match result {
        Ok(value) => value == LuaValue::Boolean(true),
        Err(error) => {
            let name = type_name_of(id).unwrap_or_default();
            tracing::error!("Monster {name} {event}: {error:?}");
            false
        }
    }
}

// ── Taking note ──────────────────────────────────────────────────────────────

impl GameWorld {
    pub(crate) fn note_appear(&mut self, id: CreatureId, at: Position) {
        self.witnessed.push(Witnessed::Appear { id, at });
    }

    /// A monster came from its spawn or from a raid.
    pub fn note_spawn(&mut self, id: CreatureId) {
        self.witnessed.push(Witnessed::Spawn { id });
    }

    pub(crate) fn note_step(&mut self, id: CreatureId, from: Position, to: Position) {
        if !self.witnesses.is_empty() {
            self.witnessed.push(Witnessed::Step { id, from, to });
        }
    }

    /// What was said reaches the monsters around; with `listener` only it hears.
    pub(crate) fn note_speech(
        &mut self,
        id: CreatureId,
        kind: u8,
        text: &str,
        listener: Option<CreatureId>,
    ) {
        if !self.witnesses.is_empty() {
            self.witnessed.push(Witnessed::Speech { id, kind, text: text.to_string(), listener });
        }
    }

    /// Whether a script of the type looks at who is around.
    fn watches(&self, lua: &Lua, id: CreatureId) -> bool {
        self.monsters.get(&id).is_some_and(|monster| {
            with_type(lua, &monster.type_name, |kind| {
                WATCHING.iter().any(|event| kind.events.contains(event))
            })
            .unwrap_or(false)
        })
    }

    fn witnesses_where(&self, sees: impl Fn(Position) -> bool) -> Vec<CreatureId> {
        let position = |id: &CreatureId| self.creatures.get(id).map(|creature| creature.position);
        let mut found: Vec<CreatureId> =
            self.witnesses.iter().copied().filter(|id| position(id).is_some_and(&sees)).collect();
        found.sort_unstable();
        found
    }

    /// Show the scripts what happened since the last tick: it may have been
    /// another script, and scripts do not nest.
    pub fn process_monster_witnesses(&mut self) {
        let all = std::mem::take(&mut self.witnessed);
        let Some(lua) = self.lua.as_ref().map(|lua| lua.0.clone()) else {
            return;
        };
        for seen in all {
            match seen {
                Witnessed::Appear { id, at } => {
                    if self.watches(&lua, id) {
                        self.witnesses.insert(id);
                    }
                    for monster in self.witnesses_where(|from| position_in_view(from, at)) {
                        if self.creatures.contains_key(&id) {
                            call(&lua, monster, "onAppear", |lua| {
                                Ok(vec![creature_value(lua, Some(id))])
                            });
                        }
                    }
                }
                Witnessed::Spawn { id } => spawned(&lua, id),
                Witnessed::Step { id, from, to } => {
                    let sees = |at| position_in_view(at, from) || position_in_view(at, to);
                    for monster in self.witnesses_where(sees) {
                        if self.creatures.contains_key(&id) {
                            call(&lua, monster, "onMove", |lua| {
                                Ok(vec![
                                    creature_value(lua, Some(id)),
                                    position_to_lua(lua, from)?,
                                    position_to_lua(lua, to)?,
                                ])
                            });
                        }
                    }
                }
                Witnessed::Speech { id, kind, text, listener } => {
                    for monster in self.who_hears(id, kind, listener) {
                        call(&lua, monster, "onSay", |lua| {
                            Ok(vec![
                                creature_value(lua, Some(id)),
                                LuaValue::Integer(i64::from(kind)),
                                LuaValue::String(lua.create_string(&text)?),
                            ])
                        });
                    }
                }
            }
        }
    }

    fn who_hears(&self, id: CreatureId, kind: u8, listener: Option<CreatureId>) -> Vec<CreatureId> {
        if let Some(listener) = listener {
            return vec![listener];
        }
        let Some(at) = self.creatures.get(&id).map(|creature| creature.position) else {
            return Vec::new();
        };
        let yells = matches!(kind, TALKTYPE_YELL | TALKTYPE_MONSTER_YELL);
        let (range_x, range_y) = if yells { (18, 14) } else { (8, 6) };
        self.witnesses_where(|from| {
            (yells || from.z == at.z)
                && (i32::from(from.x) - i32::from(at.x)).abs() <= range_x
                && (i32::from(from.y) - i32::from(at.y)).abs() <= range_y
        })
    }
}

// ── At once ──────────────────────────────────────────────────────────────────

/// `onDisappear(monster, creature)`, while the creature is still there. Never
/// from inside `with_world_mut`, where scripts cannot run.
pub fn disappear(lua: &Lua, id: CreatureId) {
    let watching = with_world(|world| {
        let at = world.creatures.get(&id)?.position;
        Some(world.witnesses_where(|from| position_in_view(from, at)))
    })
    .flatten();
    for monster in watching.unwrap_or_default() {
        call(lua, monster, "onDisappear", |lua| Ok(vec![creature_value(lua, Some(id))]));
    }
}

/// `onSpawn(monster, position)`: spawns, raids and `Game.createMonster`, but
/// not summons. Same limit as [`disappear`].
pub fn spawned(lua: &Lua, id: CreatureId) {
    let position =
        with_world(|world| world.creatures.get(&id).map(|creature| creature.position)).flatten();
    let Some(position) = position else {
        return;
    };
    let own = type_name_of(id).is_some_and(|name| handler(lua, &name, "onSpawn").is_some());
    if own {
        call(lua, id, "onSpawn", |lua| Ok(vec![position_to_lua(lua, position)?]));
        return;
    }
    // `register_monster_type.lua` gives this one to every type, but the types
    // here are read without it. It only looks at the zones of the place.
    let in_zone =
        with_world(|world| !world.map.read().zones_for_tile(&position).is_empty()).unwrap_or(false);
    let default = lua.globals().get::<LuaTable>("HazardMonster");
    if let Some(on_spawn) = default
        .ok()
        .filter(|_| in_zone)
        .and_then(|hazard| hazard.get::<Option<LuaFunction>>("onSpawn").ok().flatten())
    {
        let called = position_to_lua(lua, position)
            .and_then(|position| on_spawn.call::<()>((creature_value(lua, Some(id)), position)));
        if let Err(error) = called {
            tracing::error!("HazardMonster.onSpawn: {error:?}");
        }
    }
}

/// `onPlayerAttack(monster, player)`
pub fn attacked(lua: &Lua, id: CreatureId, attacker: CreatureId) {
    call(lua, id, "onPlayerAttack", |lua| Ok(vec![creature_value(lua, Some(attacker))]));
}

// ── Thinking ─────────────────────────────────────────────────────────────────

/// Creatures some player can see: the only ones that think in C++.
fn awake(world: &GameWorld) -> Vec<CreatureId> {
    let mut found = FxHashSet::default();
    for id in world.players.keys() {
        let Some(at) = world.creatures.get(id).map(|creature| creature.position) else {
            continue;
        };
        found.insert(*id);
        found.extend(world.spatial.get_in_range(&at, 11, 11).into_iter().filter(|other| {
            world.creatures.get(other).is_some_and(|creature| position_in_view(creature.position, at))
        }));
    }
    let mut found: Vec<CreatureId> = found.into_iter().collect();
    found.sort_unstable();
    found
}

/// Once a second: the `think` event of who registered one, then the `onThink`
/// of the monster type.
pub fn process_think(world: &mut GameWorld) {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return;
    };
    let names = creature_events::names_of(&lua, "think");
    for id in awake(world) {
        let alive = world.creatures.get(&id).is_some_and(|creature| creature.health > 0);
        if alive && creature_events::has_any(world, &lua, id, &names) {
            creature_events::think(&lua, id, THINK_INTERVAL_MS);
        }
        if alive && world.monsters.contains_key(&id) {
            call(&lua, id, "onThink", |_| {
                Ok(vec![LuaValue::Integer(i64::from(THINK_INTERVAL_MS))])
            });
        }
    }
}
