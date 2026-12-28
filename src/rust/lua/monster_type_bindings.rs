//! Methods of the Lua class `MonsterType`.
//! C++ `lua/functions/creatures/monster/monster_type_functions.cpp`.
//!
//! The server reads the monster files itself (`extract_monster_types`), so the
//! setters are for the scripts that change a type afterwards. They count for
//! every monster of the type, and what it is born with, for the next ones.

use mlua::prelude::*;

use crate::creatures::monster::monster::{
    change_monster_type, condition_immunity, damage_immunity, get_monster_type, read_skull,
    BossRarity, LootEntry, MonsterType, MonsterVoice, SummonBlock,
};
use crate::creatures::monster::spell::{combat_type, MonsterSpell};
use crate::enums::creature::RaceType;
use crate::game::world_clock;
use crate::items::abilities::COMBAT_COUNT;
use crate::lua::functions::game_functions::parse_outfit;
use crate::lua::functions::loot_functions::{LuaLoot, LuaLootItem};
use crate::lua::creature_bindings::outfit_table;
use crate::lua::monster_bindings::read_spell;
use crate::lua::monster_events;
use crate::lua::refs::{lua_value_to_pos, LuaMonsterTypeRef};
use crate::lua::world_bridge::{with_world, with_world_mut};

const CONDITION_COUNT: u8 = 38;
const RACES: [(&str, RaceType); 8] = [
    ("venom", RaceType::Venom),
    ("blood", RaceType::Blood),
    ("undead", RaceType::Undead),
    ("fire", RaceType::Fire),
    ("energy", RaceType::Energy),
    ("ink", RaceType::Ink),
    ("chocolate", RaceType::Chocolate),
    ("candy", RaceType::Candy),
];

impl LuaMonsterTypeRef {
    fn read<R>(&self, get: impl FnOnce(&MonsterType) -> R) -> Option<R> {
        get_monster_type(&self.0).map(get)
    }

    /// `true`, or nil when there is no such type.
    fn change(&self, set: impl FnOnce(&mut MonsterType)) -> Option<bool> {
        change_monster_type(&self.0, set).then_some(true)
    }
}

/// A method that returns the field, or sets it when it gets a value.
fn field<M, V>(
    methods: &mut M,
    name: &str,
    get: fn(&MonsterType) -> V,
    set: fn(&mut MonsterType, V),
) where
    M: LuaUserDataMethods<LuaMonsterTypeRef>,
    V: IntoLua + FromLua + 'static,
{
    methods.add_method(name, move |lua, this, mut args: LuaMultiValue| match args.pop_front() {
        None => this.read(get).into_lua(lua),
        Some(value) => {
            let value = V::from_lua(value, lua)?;
            this.change(|kind| set(kind, value)).into_lua(lua)
        }
    });
}

macro_rules! fields {
    ($methods:ident, $($name:literal => $($field:ident).+),+ $(,)?) => {
        $(field($methods, $name, |kind| kind.$($field).+.clone(), |kind, value| {
            kind.$($field).+ = value;
        });)+
    };
}

fn numbered<T>(items: &[T], entry: impl Fn(&T) -> LuaResult<LuaTable>) -> LuaResult<Vec<LuaTable>> {
    items.iter().map(entry).collect()
}

fn spell_blocks(lua: &Lua, spells: &[MonsterSpell]) -> LuaResult<Vec<LuaTable>> {
    numbered(spells, |spell| {
        let entry = lua.create_table()?;
        entry.set("chance", spell.chance)?;
        entry.set("isCombatSpell", 1)?;
        entry.set("isMelee", u8::from(spell.is_melee))?;
        entry.set("minCombatValue", spell.min)?;
        entry.set("maxCombatValue", spell.max)?;
        entry.set("range", spell.range)?;
        entry.set("speed", spell.interval_ms)?;
        Ok(entry)
    })
}

/// C++ `createMonsterTypeLootLuaTable`.
fn loot_table(lua: &Lua, loot: &[LootEntry]) -> LuaResult<Vec<LuaTable>> {
    numbered(loot, |loot| {
        let entry = lua.create_table()?;
        entry.set("itemId", loot.item_id)?;
        entry.set("chance", loot.chance)?;
        entry.set("subType", loot.sub_type)?;
        entry.set("maxCount", loot.count_max)?;
        entry.set("minCount", loot.count_min)?;
        entry.set("actionId", loot.action_id)?;
        entry.set("text", loot.text.as_str())?;
        entry.set("unique", loot.unique)?;
        entry.set("childLoot", loot_table(lua, &loot.children)?)?;
        Ok(entry)
    })
}

/// 0 or 1 for each value of the enum, from zero.
fn immunity_table(lua: &Lua, immune: impl Fn(u8) -> bool, count: u8) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;
    for index in 0..count {
        table.raw_set(index, u8::from(immune(index)))?;
    }
    Ok(table)
}

fn add_stats<M: LuaUserDataMethods<LuaMonsterTypeRef>>(methods: &mut M) {
    fields!(methods,
        "name" => name,
        "nameDescription" => name_description,
        "health" => health,
        "maxHealth" => health_max,
        "runHealth" => run_health,
        "experience" => experience,
        "baseSpeed" => speed,
        "armor" => armor,
        "defense" => defense,
        "mitigation" => mitigation,
        "corpseId" => corpse_id,
        "manaCost" => mana_cost,
        "faction" => faction,
        "raceId" => race_id,
        "variant" => variant,
        "isAttackable" => attackable,
        "isBlockable" => is_blockable,
        "isConvinceable" => is_convinceable,
        "isForgeCreature" => is_forge_creature,
        "isHealthHidden" => is_health_hidden,
        "isHostile" => is_hostile,
        "isIllusionable" => is_illusionable,
        "isPreyable" => is_preyable,
        "isPreyExclusive" => is_prey_exclusive,
        "isPushable" => pushable,
        "isRewardBoss" => is_boss,
        "isSummonable" => is_summonable,
        "familiar" => is_familiar,
        "canPushItems" => can_push_items,
        "canPushCreatures" => can_push_creatures,
        "canWalk" => can_walk,
        "canTarget" => can_target,
        "canWalkOnEnergy" => can_walk_on_energy,
        "canWalkOnFire" => can_walk_on_fire,
        "canWalkOnPoison" => can_walk_on_poison,
        "targetPreferPlayer" => target_prefer_player,
        "targetPreferMaster" => target_prefer_master,
        "targetDistance" => target_distance,
        "staticAttackChance" => static_attack_chance,
        "changeTargetChance" => change_target_chance,
        "changeTargetSpeed" => change_target_interval_ms,
        "strategiesTargetNearest" => target_strategy.nearest,
        "strategiesTargetHealth" => target_strategy.health,
        "strategiesTargetDamage" => target_strategy.damage,
        "strategiesTargetRandom" => target_strategy.random,
        "maxSummons" => max_summons,
        "yellChance" => voice_chance,
        "yellSpeedTicks" => voice_interval_ms,
        "respawnTypePeriod" => respawn.period,
        "respawnTypeIsUnderground" => respawn.underground,
        "soundChance" => sounds.chance,
        "soundSpeedTicks" => sounds.interval_ms,
        "deathSound" => sounds.death,
        "Bestiaryclass" => bestiary_class,
        "BestiaryStars" => bestiary_stars,
        "BestiaryOccurrence" => bestiary_occurrence,
        "BestiaryLocations" => bestiary_locations,
        "BestiaryCharmsPoints" => bestiary_charm_points,
        "BestiaryFirstUnlock" => unlocks.first,
        "BestiarySecondUnlock" => unlocks.second,
        "BestiarytoKill" => unlocks.to_kill,
        "Bestiaryrace" => bestiary_race,
    );
    // The setter answers with the chance, not with true.
    methods.add_method("critChance", |_, this, chance: Option<u16>| {
        if let Some(chance) = chance {
            this.change(|kind| kind.crit_chance = chance);
        }
        Ok(this.read(|kind| kind.crit_chance))
    });
    methods.add_method("skull", |lua, this, skull: LuaValue| match skull {
        LuaNil => this.read(|kind| kind.skull as u8).into_lua(lua),
        skull => this.change(|kind| kind.skull = read_skull(&skull)).into_lua(lua),
    });
    methods.add_method("race", |lua, this, race: Option<LuaString>| {
        let Some(name) = race.map(|race| race.to_string_lossy()) else {
            return this.read(|kind| kind.race as u8).into_lua(lua);
        };
        match RACES.iter().find(|(known, _)| *known == name) {
            Some(&(_, race)) => this.change(|kind| kind.race = race).into_lua(lua),
            None => {
                tracing::warn!("MonsterType:race: unknown race {name}");
                Ok(LuaNil)
            }
        }
    });
    methods.add_method("light", |lua, this, (color, level): (Option<u8>, Option<u8>)| {
        let Some(color) = color else {
            return this.read(|kind| (kind.light_level, kind.light_color)).map_or_else(
                || LuaNil.into_lua_multi(lua),
                |light| light.into_lua_multi(lua),
            );
        };
        let changed = this.change(|kind| {
            kind.light_color = color;
            kind.light_level = level.unwrap_or(0);
        });
        changed.into_lua_multi(lua)
    });
    methods.add_method("enemyFactions", |lua, this, faction: Option<u8>| match faction {
        None => this.read(|kind| kind.enemy_factions.clone()).into_lua(lua),
        Some(faction) => this
            .change(|kind| {
                if !kind.enemy_factions.contains(&faction) {
                    kind.enemy_factions.push(faction);
                }
            })
            .into_lua(lua),
    });
    for name in ["outfit", "getOutfit"] {
        methods.add_method(name, |lua, this, outfit: Option<LuaTable>| {
            let key = this.0.to_lowercase();
            let Some(outfit) = outfit else {
                let outfit = with_world(|world| world.monster_outfit(&key)).flatten();
                let outfit = outfit.unwrap_or_default();
                return outfit_table(lua, &outfit).map(LuaValue::Table);
            };
            let outfit = parse_outfit(&outfit);
            let changed = with_world_mut(|world| {
                let data = world.monster_spawn_data.get_mut(&key)?;
                let (health, speed) = (data.7, data.8);
                *data = (
                    outfit.look_type,
                    outfit.look_head,
                    outfit.look_body,
                    outfit.look_legs,
                    outfit.look_feet,
                    outfit.look_addons,
                    outfit.look_type_ex,
                    health,
                    speed,
                );
                Some(true)
            });
            changed.flatten().into_lua(lua)
        });
    }
    methods.add_method("canSpawn", |_, this, position: LuaValue| {
        let position = lua_value_to_pos(&position).unwrap_or_default();
        let by_day = world_clock::is_day();
        Ok(this.read(|kind| kind.respawn.allows(position, by_day)))
    });
}

fn add_lists<M: LuaUserDataMethods<LuaMonsterTypeRef>>(methods: &mut M) {
    methods.add_method("combatImmunities", |lua, this, name: Option<String>| {
        let Some(name) = name else {
            let immunities = this.read(|kind| kind.damage_immunities.clone()).unwrap_or_default();
            let immune = |index| immunities.iter().any(|immunity| *immunity as u8 == index);
            return immunity_table(lua, immune, COMBAT_COUNT as u8)?.into_lua(lua);
        };
        let Some(immunity) = damage_immunity(&name) else {
            tracing::warn!("MonsterType:combatImmunities: unknown immunity {name}");
            return Ok(LuaNil);
        };
        this.change(|kind| _ = kind.damage_immunities.insert(immunity)).into_lua(lua)
    });
    methods.add_method("conditionImmunities", |lua, this, name: Option<String>| {
        let Some(name) = name else {
            let kinds = this.read(|kind| kind.condition_immunities.clone()).unwrap_or_default();
            let immune = |index| kinds.iter().any(|kind| kind.as_legacy() as u8 == index);
            return immunity_table(lua, immune, CONDITION_COUNT)?.into_lua(lua);
        };
        let Some(immunity) = condition_immunity(&name) else {
            tracing::warn!("MonsterType:conditionImmunities: unknown immunity {name}");
            return Ok(LuaNil);
        };
        this.change(|kind| _ = kind.condition_immunities.insert(immunity)).into_lua(lua)
    });

    methods.add_method("getAttackList", |lua, this, ()| {
        this.read(|kind| spell_blocks(lua, &kind.attack_spells)).transpose()
    });
    methods.add_method("getDefenseList", |lua, this, ()| {
        this.read(|kind| spell_blocks(lua, &kind.defense_spells)).transpose()
    });
    methods.add_method("addAttack", |_, this, spell: LuaValue| {
        Ok(read_spell(&spell).and_then(|spell| this.change(|kind| kind.attack_spells.push(spell))))
    });
    methods.add_method("addDefense", |_, this, spell: LuaValue| {
        Ok(read_spell(&spell).and_then(|spell| this.change(|kind| kind.defense_spells.push(spell))))
    });

    methods.add_method("getElementList", |lua, this, ()| {
        let elements = this.read(|kind| kind.elements.clone());
        let elements = elements.map(|elements| {
            elements.into_iter().map(|(element, percent)| (element as u8, percent))
        });
        elements.map(|elements| lua.create_table_from(elements)).transpose()
    });
    methods.add_method("addElement", |_, this, (element, percent): (i64, i16)| {
        Ok(this.change(|kind| _ = kind.elements.insert(combat_type(element), percent)))
    });
    methods.add_method("addReflect", |_, this, (element, percent): (i64, i32)| {
        Ok(this.change(|kind| _ = kind.reflect_map.insert(combat_type(element), percent)))
    });
    methods.add_method("addHealing", |_, this, (element, percent): (i64, i32)| {
        Ok(this.change(|kind| _ = kind.healing_map.insert(combat_type(element), percent)))
    });

    methods.add_method("getVoices", |lua, this, ()| {
        let voices = this.read(|kind| kind.voices.clone()).unwrap_or_default();
        numbered(&voices, |voice| {
            let entry = lua.create_table()?;
            entry.set("text", voice.text.as_str())?;
            entry.set("yellText", voice.yell)?;
            Ok(entry)
        })
    });
    methods.add_method(
        "addVoice",
        |_, this, (text, interval, chance, yell): (String, u32, u8, Option<bool>)| {
            Ok(this.change(|kind| {
                kind.voice_interval_ms = interval;
                kind.voice_chance = chance;
                kind.voices.push(MonsterVoice { text, yell: yell.unwrap_or(false) });
            }))
        },
    );
    methods.add_method("getSounds", |_, this, ()| Ok(this.read(|kind| kind.sounds.ids.clone())));
    methods.add_method("addSound", |_, this, sound: u16| {
        Ok(this.change(|kind| kind.sounds.ids.push(sound)))
    });

    methods.add_method("getSummonList", |lua, this, ()| {
        let summons = this.read(|kind| kind.summon_list.clone()).unwrap_or_default();
        numbered(&summons, |summon| {
            let entry = lua.create_table()?;
            entry.set("name", summon.name.as_str())?;
            entry.set("speed", summon.interval_ms)?;
            entry.set("chance", summon.chance)?;
            Ok(entry)
        })
    });
    methods.add_method(
        "addSummon",
        |_, this, (name, interval_ms, chance, count): (String, u32, u8, Option<u8>)| {
            let max_count = count.unwrap_or(1);
            Ok(this.change(|kind| {
                kind.summon_list.push(SummonBlock { name, interval_ms, chance, max_count });
            }))
        },
    );

    methods.add_method("getLoot", |lua, this, ()| {
        this.read(|kind| loot_table(lua, &kind.loot)).transpose()
    });
    methods.add_method("addLoot", |_, this, loot: LuaValue| {
        let entries: Option<Vec<LootEntry>> = loot
            .as_userdata()
            .and_then(|loot| loot.borrow::<LuaLoot>().ok())
            .map(|loot| loot.items.iter().map(LuaLootItem::to_entry).collect());
        Ok(entries.and_then(|entries| this.change(|kind| kind.loot.extend(entries))))
    });
    methods.add_method("getSurpriseBagLoot", |lua, this, ()| {
        let drops = lua.create_table()?;
        if let Some(kind) = get_monster_type(&this.0) {
            for (item_id, count) in crate::items::surprise_bags::roll(kind) {
                let drop = lua.create_table()?;
                drop.set("count", count)?;
                drops.set(item_id, drop)?;
            }
        }
        Ok(drops)
    });
}

/// The entry of the type in `__monsterTypes`, where its scripts are.
fn script_table(lua: &Lua, name: &str) -> Option<LuaTable> {
    let types = lua.globals().get::<LuaTable>("__monsterTypes").ok()?;
    if let Ok(LuaValue::Table(kind)) = types.raw_get(name) {
        return Some(kind);
    }
    let mut all = types.pairs::<String, LuaTable>().flatten();
    all.find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, kind)| kind)
}

fn add_events<M: LuaUserDataMethods<LuaMonsterTypeRef>>(methods: &mut M) {
    methods.add_method("getCreatureEvents", |_, this, ()| {
        Ok(this.read(|kind| kind.events.clone()))
    });
    // The monsters that are already there run it too.
    methods.add_method("registerEvent", |_, this, name: String| {
        Ok(this.change(|kind| {
            if !kind.events.contains(&name) {
                kind.events.push(name);
            }
        }))
    });
    methods.add_method("eventType", |lua, this, event: usize| {
        let Some(kind) = script_table(lua, &this.0) else {
            return Ok(None);
        };
        kind.raw_set("_eventType", event)?;
        Ok(Some(true))
    });
    // The function goes to the event of `eventType`, whatever the method.
    for name in &monster_events::EVENTS[1..] {
        methods.add_method(*name, |lua, this, script: LuaFunction| {
            let Some(kind) = script_table(lua, &this.0) else {
                return Ok(None);
            };
            let event = kind.raw_get::<Option<usize>>("_eventType")?.unwrap_or(0);
            let Some(event) = monster_events::EVENTS.get(event).filter(|event| !event.is_empty())
            else {
                return Ok(Some(false));
            };
            kind.raw_set(*event, script)?;
            monster_events::types_changed(lua);
            Ok(Some(true))
        });
    }
}

fn add_boss<M: LuaUserDataMethods<LuaMonsterTypeRef>>(methods: &mut M) {
    methods.add_method("bossRace", |lua, this, race: Option<u8>| {
        let Some(race) = race else {
            let name = this.read(|kind| kind.unlocks.boss).flatten().map(|boss| match boss {
                BossRarity::Bane => "Bane",
                BossRarity::Archfoe => "Archfoe",
                BossRarity::Nemesis => "Nemesis",
            });
            return name.into_lua(lua);
        };
        this.change(|kind| {
            kind.unlocks.boss = BossRarity::from_u8(race);
            kind.is_bosstiary = true;
        })
        .into_lua(lua)
    });
    // It reads the rarity but sets the race id, as in C++.
    methods.add_method("bossRaceId", |lua, this, race_id: Option<u16>| match race_id {
        None => {
            this.read(|kind| kind.unlocks.boss.map_or(0, |boss| boss as u8)).into_lua(lua)
        }
        Some(race_id) => this.change(|kind| kind.race_id = race_id).into_lua(lua),
    });
}

impl LuaUserData for LuaMonsterTypeRef {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        add_stats(methods);
        add_lists(methods);
        add_events(methods);
        add_boss(methods);
        for name in ["getName", "getTypeName"] {
            methods.add_method(name, |_, this, ()| Ok(this.read(|kind| kind.name.clone())));
        }
        methods.add_method("getCorpseId", |_, this, ()| Ok(this.read(|kind| kind.corpse_id)));

        methods.add_meta_method(LuaMetaMethod::Index, |lua, this, key: String| {
            if let Ok(class) = lua.globals().get::<LuaTable>("MonsterType") {
                let value = class.raw_get::<LuaValue>(key.as_str())?;
                if !value.is_nil() {
                    return Ok(value);
                }
            }
            // `mtype.onThink = function...` before the type was registered.
            tracing::warn!("MonsterType.{key} does not exist ({})", this.0);
            Ok(LuaNil)
        });
        methods.add_meta_method(
            LuaMetaMethod::NewIndex,
            |lua, this, (key, value): (String, LuaValue)| {
                let is_event = monster_events::EVENTS[1..].contains(&key.as_str());
                match script_table(lua, &this.0).filter(|_| is_event) {
                    Some(kind) => {
                        kind.raw_set(key, value)?;
                        monster_events::types_changed(lua);
                        Ok(())
                    }
                    None => Err(LuaError::runtime(format!("MonsterType.{key} is not an event"))),
                }
            },
        );
    }
}
