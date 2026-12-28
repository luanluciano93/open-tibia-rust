//! Achievements of a player (C++ `PlayerAchievement`). Which ones they have and
//! their points are in the key-value store, `player.<guid>.achievements`; what
//! each one is comes from `Game.registerAchievement`.

use mlua::prelude::*;

use super::game_functions::{all_achievements, get_achievement_info_by_id, get_achievement_info_by_name};
use crate::game::kv_store::{self, KvScope, KvValue};
use crate::game::stance_system::send_packet;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const MESSAGE_EVENT_ADVANCE: u8 = 19;

pub struct Achievement {
    pub id: u16,
    pub name: String,
    pub description: String,
    pub secret: bool,
    pub grade: u8,
    pub points: u16,
}

impl FromLua for Achievement {
    fn from_lua(value: LuaValue, lua: &Lua) -> LuaResult<Self> {
        let info = LuaTable::from_lua(value, lua)?;
        Ok(Self {
            id: info.get("id")?,
            name: info.get("name")?,
            description: info.get("description")?,
            secret: info.get("secret")?,
            grade: info.get("grade")?,
            points: info.get("points")?,
        })
    }
}

/// An achievement by id or by name.
fn find(lua: &Lua, value: LuaValue) -> LuaResult<Option<Achievement>> {
    let info = match &value {
        LuaValue::String(name) => get_achievement_info_by_name(lua, &name.to_string_lossy())?,
        LuaValue::Integer(id) => get_achievement_info_by_id(lua, *id as u16)?,
        LuaValue::Number(id) => get_achievement_info_by_id(lua, *id as u16)?,
        _ => None,
    };
    info.map(|info| Achievement::from_lua(LuaValue::Table(info), lua)).transpose()
}

fn scope(guid: u32) -> KvScope {
    kv_store::scoped("player").scoped(&guid.to_string()).scoped("achievements")
}

fn is_unlocked(guid: u32, achievement: &Achievement) -> bool {
    scope(guid).scoped("unlocked").get(&achievement.name).is_some()
}

pub fn points(guid: u32) -> u16 {
    let points = scope(guid).get("points").and_then(|points| points.as_f64());
    points.map_or(0, |points| points as u16)
}

fn set_points(guid: u32, points: u16) {
    scope(guid).set("points", KvValue::Int(i64::from(points)));
}

/// False when the player has it already.
fn unlock(guid: u32, achievement: &Achievement) -> bool {
    if is_unlocked(guid, achievement) {
        return false;
    }
    set_points(guid, points(guid).saturating_add(achievement.points));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_secs() as i64);
    scope(guid).scoped("unlocked").set(&achievement.name, KvValue::Int(now));
    true
}

/// What the player has, with the time of each one.
pub fn unlocked(lua: &Lua, guid: u32) -> LuaResult<Vec<(Achievement, u32)>> {
    let scope = scope(guid).scoped("unlocked");
    let mut unlocked = Vec::new();
    for info in all_achievements(lua)? {
        let achievement = Achievement::from_lua(LuaValue::Table(info), lua)?;
        if let Some(time) = scope.get(&achievement.name).and_then(|time| time.as_f64()) {
            unlocked.push((achievement, time as u32));
        }
    }
    Ok(unlocked)
}

fn guid_of(id: CreatureId) -> Option<u32> {
    with_world(|world| world.players.get(&id).map(|player| player.id)).flatten()
}

pub fn add_player_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("hasAchievement", |lua, this, achievement: LuaValue| {
        let Some(guid) = guid_of(this.0) else { return Ok(None) };
        Ok(Some(find(lua, achievement)?.is_some_and(|achievement| is_unlocked(guid, &achievement))))
    });
    // player:addAchievement(id or name[, sendMessage = true])
    methods.add_method(
        "addAchievement",
        |lua, this, (achievement, message): (LuaValue, Option<bool>)| {
            let Some(guid) = guid_of(this.0) else { return Ok(None) };
            let Some(achievement) = find(lua, achievement)? else { return Ok(Some(false)) };
            if !unlock(guid, &achievement) {
                return Ok(Some(false));
            }
            with_world(|world| {
                if message.unwrap_or(true) {
                    let text =
                        format!("Congratulations! You earned the achievement {}.", achievement.name);
                    world.send_text_message(this.0, MESSAGE_EVENT_ADVANCE, &text);
                }
                send_packet(world, this.0, |msg| {
                    send::send_screenshot_banner_achievement(msg, &achievement.name);
                });
            });
            Ok(Some(true))
        },
    );
    methods.add_method("removeAchievement", |lua, this, achievement: LuaValue| {
        let Some(guid) = guid_of(this.0) else { return Ok(None) };
        let Some(achievement) = find(lua, achievement)? else { return Ok(Some(false)) };
        let removed = scope(guid).scoped("unlocked").remove(&achievement.name).is_some();
        if removed {
            set_points(guid, points(guid).saturating_sub(achievement.points));
        }
        Ok(Some(removed))
    });
    methods.add_method("getAchievementPoints", |_, this, ()| Ok(guid_of(this.0).map(points)));
    methods.add_method("addAchievementPoints", |_, this, amount: u16| {
        Ok(guid_of(this.0).map(|guid| {
            set_points(guid, points(guid).saturating_add(amount));
            true
        }))
    });
    methods.add_method("removeAchievementPoints", |_, this, amount: u16| {
        Ok(guid_of(this.0).map(|guid| {
            set_points(guid, points(guid).saturating_sub(amount));
            true
        }))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::game::game::GameWorld;
    use crate::lua::world_bridge;

    #[test]
    fn an_achievement_brings_its_points_once() {
        const GUID: u32 = 990_001;
        kv_store::init();
        let lua = crate::lua::environment::create_lua_state().unwrap();
        let mut world = GameWorld::default();
        world.players.insert(5, Player::new(GUID, 1));
        world_bridge::set_world(&mut world);
        lua.globals().set("player", LuaPlayerRef(5)).unwrap();
        lua.load(
            "Game.registerAchievement(9001, 'Mr. Test', 'Tested.', true, 2, 5)
             Game.registerAchievement(9002, 'Other', 'Other.', false, 1, 3)
             assert(player:addAchievement('Mr. Test') and not player:addAchievement(9001))
             assert(player:addAchievement(9002, false) and player:hasAchievement(9002))
             assert(player:getAchievementPoints() == 8)
             assert(player:removeAchievement('Other') and not player:removeAchievement('Other'))
             player:addAchievementPoints(10) player:removeAchievementPoints(4)
             assert(player:getAchievementPoints() == 11)
             assert(player:addAchievement('no such thing') == false)",
        )
        .exec()
        .unwrap();
        world_bridge::clear_world();

        let unlocked = unlocked(&lua, GUID).unwrap();
        let names: Vec<_> = unlocked.iter().map(|(achievement, _)| &achievement.name).collect();
        assert_eq!(names, ["Mr. Test"]);
        assert!(unlocked[0].1 > 0);
    }
}
