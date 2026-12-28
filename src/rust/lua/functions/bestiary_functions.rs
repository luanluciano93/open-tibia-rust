//! Lua methods of the bestiary, bosstiary, charms and soul seals.

use crate::creatures::monster::monster::{MonsterType, MONSTER_TYPES};
use crate::creatures::player::bestiary::{boss_loot_bonus, charm_def, race_index, CHARM_COUNT};
use crate::creatures::player::player::Player;
use crate::game::bosstiary::player_boss_level;
use crate::lua::functions::charm_functions::LuaCharm;
use crate::lua::refs::{LuaMonsterTypeRef, LuaPlayerRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use mlua::prelude::*;

fn monster_type(name: &str) -> Option<&'static MonsterType> {
    MONSTER_TYPES.get()?.get(&name.to_lowercase())
}

fn read<R>(this: &LuaPlayerRef, get: impl FnOnce(&Player) -> R) -> Option<R> {
    with_world(|world| world.players.get(&this.0).map(get)).flatten()
}

fn write<R>(this: &LuaPlayerRef, change: impl FnOnce(&mut Player) -> R) -> Option<R> {
    with_world_mut(|world| world.players.get_mut(&this.0).map(change)).flatten()
}

pub fn add_player_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    // ── Bestiary ──
    methods.add_method("addBestiaryKill", |_, this, (name, amount): (String, Option<u32>)| {
        let Some(monster) = monster_type(&name) else { return Ok(None) };
        with_world_mut(|world| world.add_bestiary_kill(this.0, monster, amount.unwrap_or(1)));
        Ok(Some(true))
    });
    methods.add_method("getBestiaryKillCount", |_, this, race_id: u16| {
        Ok(read(this, |player| player.bestiary_kills(race_id)).unwrap_or(0))
    });
    methods.add_method("isMonsterBestiaryUnlocked", |_, this, race_id: u16| {
        let Some(monster) = race_index().creature(race_id) else { return Ok(false) };
        Ok(read(this, |player| player.completed_race(monster)).unwrap_or(false))
    });

    // ── Charms ──
    methods.add_method("addCharmPoints", |_, this, amount: i64| {
        with_world_mut(|world| world.add_charm_points(this.0, amount));
        Ok(true)
    });
    methods.add_method("addMinorCharmEchoes", |_, this, amount: i64| {
        with_world_mut(|world| world.add_minor_charm_echoes(this.0, amount));
        Ok(true)
    });
    methods.add_method("charmExpansion", |_, this, value: Option<bool>| {
        Ok(match value {
            Some(value) => write(this, |player| player.bestiary.charm_expansion = value).is_some(),
            None => read(this, |player| player.bestiary.charm_expansion).unwrap_or(false),
        })
    });
    for name in ["getCharmTier", "getTierByCharmsArray"] {
        methods.add_method(name, |_, this, charm_id: u8| {
            Ok(read(this, |player| player.bestiary.get_charm_tier(charm_id)).unwrap_or(0))
        });
    }
    methods.add_method("getCharmChance", |_, this, charm_id: u8| {
        let Some(charm) = charm_def(charm_id) else { return Ok(0.0) };
        Ok(read(this, |player| player.bestiary.charm_chance(charm.charm_type)).unwrap_or(0.0))
    });
    methods.add_method("getCharmMonsterType", |_, this, charm_id: u8| {
        let race_id = read(this, |player| player.bestiary.active_charms.get(&charm_id).copied());
        Ok(race_id
            .flatten()
            .and_then(|race_id| race_index().creature(race_id))
            .map(|monster| LuaMonsterTypeRef(monster.name.to_lowercase())))
    });
    methods.add_method("resetCharmsBestiary", |_, this, ()| {
        Ok(write(this, |player| player.bestiary.clear_charms()).is_some())
    });
    methods.add_method("unlockAllCharmRunes", |_, this, ()| {
        Ok(write(this, |player| player.bestiary.unlock_all_charms()).is_some())
    });
    methods.add_method("resetOldCharms", |_, this, ()| {
        Ok(write(this, Player::reset_old_charms).is_some())
    });

    // ── Bosstiary ──
    methods.add_method("addBosstiaryKill", |_, this, (name, amount): (String, Option<u32>)| {
        let Some(monster) = monster_type(&name) else { return Ok(None) };
        with_world_mut(|world| world.add_bosstiary_kill(this.0, monster, amount.unwrap_or(1)));
        Ok(Some(true))
    });
    methods.add_method("getBosstiaryLevel", |_, this, name: String| {
        let race_id = monster_type(&name).map(|monster| monster.race_id).filter(|id| *id != 0);
        Ok(race_id.and_then(|race_id| read(this, |player| player_boss_level(player, race_id))))
    });
    methods.add_method("getBosstiaryKills", |_, this, name: String| {
        let race_id = monster_type(&name).map(|monster| monster.race_id).filter(|id| *id != 0);
        Ok(race_id.and_then(|race_id| read(this, |player| player.bestiary_kills(race_id))))
    });
    methods.add_method("setBossPoints", |_, this, points: u32| {
        Ok(write(this, |player| player.boss_points = u64::from(points)).is_some())
    });
    methods.add_method("getBossBonus", |_, this, slot: Option<usize>| {
        let bonus = read(this, |player| {
            let boss = slot.and_then(|slot| player.bestiary.boss_slots.get(slot.checked_sub(1)?));
            let mastered = boss
                .and_then(|boss_id| u16::try_from(*boss_id).ok())
                .is_some_and(|race_id| player_boss_level(player, race_id) == 3);
            let points = player.boss_points.min(u64::from(u32::MAX)) as u32;
            boss_loot_bonus(points) + if mastered { 25 } else { 0 }
        });
        Ok(bonus.unwrap_or(0))
    });
    methods.add_method("sendBosstiaryCooldownTimer", |_, this, ()| {
        with_world(|world| world.send_bosstiary_cooldowns(this.0));
        Ok(true)
    });

    // ── Animus mastery and soul seals ──
    methods.add_method("addAnimusMastery", |_, this, name: String| {
        write(this, |player| player.progress.animus.add(&name));
        Ok(())
    });
    methods.add_method("removeAnimusMastery", |_, this, name: String| {
        write(this, |player| player.progress.animus.remove(&name));
        Ok(())
    });
    methods.add_method("hasAnimusMastery", |_, this, name: String| {
        Ok(read(this, |player| player.progress.animus.has(&name)).unwrap_or(false))
    });
    methods.add_method("getSoulsealsPoints", |_, this, ()| {
        Ok(read(this, |player| player.soulseal_points).unwrap_or(0))
    });
    methods.add_method("addSoulsealsPoints", |_, this, amount: u32| {
        with_world_mut(|world| world.change_soul_seals(this.0, i64::from(amount)));
        Ok(read(this, |player| player.soulseal_points))
    });
    methods.add_method("removeSoulsealsPoints", |_, this, amount: u32| {
        let enough = read(this, |player| player.soulseal_points >= u64::from(amount));
        if enough == Some(true) {
            with_world_mut(|world| world.change_soul_seals(this.0, -i64::from(amount)));
        }
        Ok(enough)
    });
    methods.add_method("sendSoulSealsWindow", |_, this, ()| {
        with_world(|world| world.send_soul_seals_window(this.0));
        Ok(true)
    });
    methods.add_method("updateConcoction", |_, this, (item, seconds): (u16, u16)| {
        Ok(write(this, |player| player.progress.update_concoction(item, seconds)).is_some())
    });
}

/// `Game.getBestiaryList([names[, class or race]])` and the charms.
pub fn register_game_functions(lua: &Lua, game: &LuaTable) -> LuaResult<()> {
    game.set(
        "getBestiaryList",
        lua.create_function(|lua, (names, group): (Option<bool>, LuaValue)| {
            let wanted = |monster: &MonsterType| match &group {
                LuaValue::Nil => true,
                LuaValue::String(class) => class.to_string_lossy() == monster.bestiary_class,
                other => other.as_i64() == Some(i64::from(monster.bestiary_race)),
            };
            let list = lua.create_table()?;
            for monster in race_index().creatures.iter().filter(|monster| wanted(monster)) {
                if names == Some(true) {
                    list.push(monster.name.as_str())?;
                } else {
                    list.push(monster.race_id)?;
                }
            }
            Ok(list)
        })?,
    )?;
    game.set(
        "createBestiaryCharm",
        lua.create_function(|_, id: Option<u8>| {
            Ok(id.and_then(charm_def).map(|charm| LuaCharm(charm.id)))
        })?,
    )?;
    game.set(
        "getBestiaryCharm",
        lua.create_function(|_, ()| Ok((0..CHARM_COUNT).map(LuaCharm).collect::<Vec<_>>()))?,
    )
}
