//! Experience, skill and magic level gains, and the config multipliers of the
//! monsters.
//!
//! C++ `Player::addExperience`, `addSkillAdvance` and `addManaSpent`. The server
//! rates are applied by the datapack (`Player:onGainExperience` and
//! `Player:onGainSkillTries` in data/events), so every gain has to pass here.
//!
//! The same code serves the engine, which owns the world, and the Lua bindings,
//! which borrow it: Lua only runs between two borrows.

use mlua::prelude::*;

use crate::config::{get_float, get_unsigned};
use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::MonsterType;
use crate::creatures::player::Player;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::stance_system::send_packet;
use crate::io::xml::get_vocation;
use crate::lua::creature_events::{self, creature_value, SKILL_LEVEL, SKILL_MAGLEVEL};
use crate::lua::events_xml;
use crate::lua::world_bridge::with_world_mut;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_EXPERIENCE: u8 = 26;
const MESSAGE_EXPERIENCE_OTHERS: u8 = 29;
const TEXTCOLOR_WHITE_EXP: u8 = 215;
const TEXTCOLOR_RED: u8 = 180;

const FLAG_NOT_GAIN_EXPERIENCE: u64 = 1 << 26;
const FLAG_NOT_GAIN_MANA: u64 = 1 << 27;
const FLAG_NOT_GAIN_SKILL: u64 = 1 << 29;

/// Where the world comes from.
pub trait Host {
    fn with<R>(&mut self, f: impl FnOnce(&mut GameWorld) -> R) -> Option<R>;
    fn lua(&self) -> Option<Lua>;
}

impl Host for &mut GameWorld {
    fn with<R>(&mut self, f: impl FnOnce(&mut GameWorld) -> R) -> Option<R> {
        Some(f(self))
    }

    fn lua(&self) -> Option<Lua> {
        self.lua.as_ref().map(|lua| lua.0.clone())
    }
}

impl<H: Host> Host for &mut H {
    fn with<R>(&mut self, f: impl FnOnce(&mut GameWorld) -> R) -> Option<R> {
        (**self).with(f)
    }

    fn lua(&self) -> Option<Lua> {
        (**self).lua()
    }
}

/// A script that is running.
pub struct Script<'a>(pub &'a Lua);

impl Host for Script<'_> {
    fn with<R>(&mut self, f: impl FnOnce(&mut GameWorld) -> R) -> Option<R> {
        with_world_mut(f)
    }

    fn lua(&self) -> Option<Lua> {
        Some(self.0.clone())
    }
}

fn number(value: LuaValue, default: u64) -> u64 {
    match value {
        LuaValue::Integer(n) => n.max(0) as u64,
        // A float cast saturates and turns NaN into 0.
        LuaValue::Number(n) => n as u64,
        _ => default,
    }
}

fn report(event: &str, error: LuaError) {
    tracing::error!("{event}: {error:?}");
}

fn has_flag(world: &GameWorld, player_id: CreatureId, flag: u64) -> bool {
    world
        .players
        .get(&player_id)
        .is_some_and(|player| player.group_flags & flag != 0)
}

// ── Experience ──────────────────────────────────────────────────────────────

/// Experience for killing `target`: shared with the party when it can be (C++
/// `Player::onGainExperience`).
pub fn gain_experience(
    mut world: &mut GameWorld,
    player_id: CreatureId,
    target: Option<CreatureId>,
    amount: u64,
) {
    if has_flag(world, player_id, FLAG_NOT_GAIN_EXPERIENCE) {
        return;
    }
    let target_is_player = target.is_some_and(|id| world.players.contains_key(&id));
    let party_id = world.players.get(&player_id).and_then(|player| player.party_id);
    if let Some(party_id) = party_id.filter(|_| target.is_some() && !target_is_player) {
        if world.update_party_shared_experience_state(party_id) {
            share_experience(&mut world, party_id, target, amount);
            return;
        }
    }
    gain_own_experience(&mut world, player_id, target, amount);
}

/// C++ `Player::gainExperience`.
fn gain_own_experience(
    host: &mut impl Host,
    player_id: CreatureId,
    target: Option<CreatureId>,
    amount: u64,
) {
    let can_gain = host.with(|world| {
        world.players.get(&player_id).is_some_and(|player| {
            player.stamina != 0 && player.group_flags & FLAG_NOT_GAIN_EXPERIENCE == 0
        })
    });
    if amount != 0 && can_gain == Some(true) {
        add_experience(host, player_id, target, amount, true);
    }
}

/// C++ `Party::shareExperience`: everybody gets the value that
/// `Party:onShareExperience` returns, the leader last.
pub fn share_experience(
    host: &mut impl Host,
    party_id: u32,
    target: Option<CreatureId>,
    amount: u64,
) {
    let members = host.with(|world| {
        let party = world.parties.get(&party_id)?;
        let others = party.members.iter().copied().filter(|id| *id != party.leader);
        Some(others.chain([party.leader]).collect::<Vec<_>>())
    });
    let Some(members) = members.flatten() else {
        return;
    };

    let mut share = amount;
    if let Some(lua) = host.lua() {
        if let Some(event) = events_xml::event(&lua, "Party:onShareExperience") {
            let result = crate::lua::functions::guild_functions::create_party_ref(&lua, party_id)
                .and_then(|party| event.call::<LuaValue>((party, amount)));
            match result {
                Ok(value) => share = number(value, amount),
                Err(e) => report("Party:onShareExperience", e),
            }
        }
    }
    for member in members {
        gain_own_experience(host, member, target, share);
    }
}

fn experience_after_events(
    lua: &Lua,
    player_id: CreatureId,
    target: Option<CreatureId>,
    raw: u64,
) -> u64 {
    let Some(event) = events_xml::event(lua, "Player:onGainExperience") else {
        return raw;
    };
    let args = (creature_value(lua, Some(player_id)), creature_value(lua, target), raw, raw);
    match event.call::<LuaValue>(args) {
        Ok(value) => number(value, raw),
        Err(e) => {
            report("Player:onGainExperience", e);
            raw
        }
    }
}

/// C++ `Player::addExperience`.
pub fn add_experience(
    mut host: impl Host,
    player_id: CreatureId,
    target: Option<CreatureId>,
    raw: u64,
    send_text: bool,
) {
    let lua = host.lua();
    let experience = match &lua {
        Some(lua) => experience_after_events(lua, player_id, target, raw),
        None => raw,
    };
    if experience == 0 {
        return;
    }
    let change = host
        .with(|world| apply_experience(world, player_id, target, experience, send_text))
        .flatten();
    let Some((experience, old_level, new_level)) = change else {
        return;
    };
    if new_level != old_level {
        if let Some(lua) = &lua {
            creature_events::advance(lua, player_id, SKILL_LEVEL, old_level, new_level);
        }
    }
    host.with(|world| {
        if new_level != old_level {
            let text = format!("You advanced from Level {old_level} to Level {new_level}.");
            world.send_text_message(player_id, MESSAGE_EVENT_ADVANCE, &text);
            send_packet(world, player_id, |msg| {
                send::send_screenshot_banner_level(msg, new_level.min(u32::from(u16::MAX)) as u16)
            });
            let magic_level = world.players.get(&player_id).map_or(0, |p| p.magic_level);
            crate::game::stance_system::check_spell_unlocks(
                world,
                player_id,
                (old_level, magic_level),
                (new_level, magic_level),
            );
        }
        crate::game::game::send_stats_update(world, player_id);
        send_packet(world, player_id, |msg| {
            send::send_experience_tracker(msg, raw as i64, experience as i64)
        });
    });
}

/// Returns what was gained in the end, the old and the new level.
fn apply_experience(
    world: &mut GameWorld,
    player_id: CreatureId,
    target: Option<CreatureId>,
    mut experience: u64,
    send_text: bool,
) -> Option<(u64, u32, u32)> {
    let in_hazard = target
        .and_then(|id| world.monsters.get(&id))
        .is_some_and(|monster| monster.hazard);
    let player = world.players.get_mut(&player_id)?;
    let creature = world.creatures.get_mut(&player_id)?;

    let hazard_points = f64::from(player.hazard_system_points());
    let hazard = in_hazard && hazard_points > 0.0;
    if hazard {
        let bonus = 1.75 * hazard_points * get_float("hazardExpBonusMultiplier");
        experience += (experience as f64 * bonus / 100.0) as u64;
    }

    let kind = target.and_then(|id| world.monsters.get(&id)).map(|monster| monster.type_name.as_str());
    let mut animus_bonus = String::new();
    if let Some(name) = kind {
        (experience, animus_bonus) = player.progress.animus.raise_experience(name, experience);
    }

    let old_level = player.level;
    player.add_experience(creature, experience.min(i64::MAX as u64) as i64);
    let new_level = player.level;
    if new_level != old_level {
        let gain = get_vocation(player.vocation as u16).map_or(10, |v| v.capacity_gain);
        player.capacity += gain * (new_level - old_level);
        refill(player, creature);
    }

    if send_text {
        let mut text = format!(
            "{experience} experience point{}.",
            if experience == 1 { "" } else { "s" }
        );
        let vip_bonus = get_unsigned("vipBonusExp").min(100);
        if player.is_vip() && vip_bonus > 0 {
            text += &format!(" (VIP bonus {vip_bonus}%)");
        }
        text += &animus_bonus;
        let name = creature.name.clone();
        let position = creature.position;
        let own = format!("You gained {text}{}", if hazard { " (Hazard)" } else { "" });
        let others = format!("{name} gained {text}");
        send_experience_text(
            world,
            player_id,
            position,
            (experience, TEXTCOLOR_WHITE_EXP),
            &own,
            &others,
        );
    }
    if new_level != old_level {
        after_level_change(world, player_id);
    }
    Some((experience, old_level, new_level))
}

fn refill(player: &mut Player, creature: &mut Creature) {
    creature.health = creature.health_max;
    creature.mana = creature.mana_max;
    player.health = creature.health;
    player.health_max = creature.health_max;
    player.mana = creature.mana;
    player.mana_max = creature.mana_max;
}

fn send_experience_text(
    world: &GameWorld,
    player_id: CreatureId,
    position: Position,
    (value, color): (u64, u8),
    own: &str,
    others: &str,
) {
    send_packet(world, player_id, |msg| {
        send::send_text_message_experience(msg, MESSAGE_EXPERIENCE, own, &position, value, color)
    });
    for spectator in world.nearby_player_ids(&position, 9, 7) {
        if spectator != player_id {
            send_packet(world, spectator, |msg| {
                send::send_text_message_experience(
                    msg,
                    MESSAGE_EXPERIENCE_OTHERS,
                    others,
                    &position,
                    value,
                    color,
                )
            });
        }
    }
}

const PLAYER_MAX_SPEED: u16 = 65_535;

/// `Player::updateBaseSpeed`.
pub fn player_base_speed(player: &Player) -> u16 {
    if player.has_flag(crate::creatures::player::combat_state::FLAG_SET_MAX_SPEED) {
        return PLAYER_MAX_SPEED;
    }
    let of_vocation = get_vocation(player.vocation as u16).map_or(110, |vocation| vocation.base_speed);
    (of_vocation + player.level.saturating_sub(1)).min(u32::from(PLAYER_MAX_SPEED)) as u16
}

/// Speed, health bar and party of who changed level.
fn after_level_change(world: &mut GameWorld, player_id: CreatureId) {
    let Some(player) = world.players.get(&player_id) else {
        return;
    };
    let party_id = player.party_id;
    let level = player.level;
    let base_speed = player_base_speed(player);
    if let Some(creature) = world.creatures.get_mut(&player_id) {
        if creature.base_speed < PLAYER_MAX_SPEED {
            creature.base_speed = base_speed;
        }
        let position = creature.position;
        world.broadcast_in_range(
            &position,
            9,
            7,
            WorldToPlayerMessage::CreatureHealth { creature_id: player_id, percent: 100 },
        );
    }
    world.refresh_creature_speed(player_id);
    if let Some(player) = world.players.get_mut(&player_id) {
        player.weekly_tasks.level_changed(level);
    }
    if let Some(party_id) = party_id {
        world.update_party_shared_experience_state(party_id);
    }
}

/// C++ `Player::removeExperience`.
pub fn remove_experience(
    mut host: impl Host,
    player_id: CreatureId,
    amount: u64,
    send_text: bool,
) {
    let has_experience = host
        .with(|world| world.players.get(&player_id).is_some_and(|p| p.experience > 0))
        .unwrap_or(false);
    if amount == 0 || !has_experience {
        return;
    }
    let mut amount = amount;
    if let Some(lua) = host.lua() {
        if let Some(event) = events_xml::event(&lua, "Player:onLoseExperience") {
            match event.call::<LuaValue>((creature_value(&lua, Some(player_id)), amount)) {
                Ok(value) => amount = number(value, amount),
                Err(e) => report("Player:onLoseExperience", e),
            }
        }
    }
    if amount == 0 {
        return;
    }
    host.with(|world| {
        let (Some(player), Some(creature)) =
            (world.players.get_mut(&player_id), world.creatures.get_mut(&player_id))
        else {
            return;
        };
        let (old_level, old_experience) = (player.level, player.experience);
        player.add_experience(creature, -(amount.min(i64::MAX as u64) as i64));
        let (new_level, lost) = (player.level, old_experience - player.experience);
        if new_level != old_level {
            refill(player, creature);
        }
        if send_text {
            let text =
                format!("You lost {lost} experience point{}.", if lost == 1 { "" } else { "s" });
            let others = format!("{} lost {text}", creature.name);
            let position = creature.position;
            send_experience_text(world, player_id, position, (lost, TEXTCOLOR_RED), &text, &others);
        }
        if new_level != old_level {
            after_level_change(world, player_id);
            let text = format!("You were downgraded from Level {old_level} to Level {new_level}.");
            world.send_text_message(player_id, MESSAGE_EVENT_ADVANCE, &text);
        }
        crate::game::game::send_stats_update(world, player_id);
    });
}

// ── Skills ──────────────────────────────────────────────────────────────────

const SKILL_NAMES: [&str; 7] = [
    "fist fighting",
    "club fighting",
    "sword fighting",
    "axe fighting",
    "distance fighting",
    "shielding",
    "fishing",
];

fn tries_after_events(lua: &Lua, player_id: CreatureId, skill: u8, tries: u64) -> u64 {
    let Some(event) = events_xml::event(lua, "Player:onGainSkillTries") else {
        return tries;
    };
    match event.call::<LuaValue>((creature_value(lua, Some(player_id)), skill, tries)) {
        Ok(value) => number(value, tries),
        Err(e) => {
            report("Player:onGainSkillTries", e);
            tries
        }
    }
}

/// C++ `Player::addSkillAdvance`, from a hit or a block: the rates apply.
pub fn add_skill_advance(host: impl Host, player_id: CreatureId, skill: u8, tries: u64) {
    add_tries(host, player_id, skill, tries);
}

/// C++ `Player::addManaSpent`.
pub fn add_mana_spent(host: impl Host, player_id: CreatureId, mana: u64) {
    add_tries(host, player_id, SKILL_MAGLEVEL, mana);
}

/// `player:addSkillTries` and `player:addManaSpent`. The datapack decides, in
/// its own `Player.addSkillTries`, whether the server rate applies.
pub fn add_script_tries(lua: &Lua, player_id: CreatureId, skill: u8, tries: u64) {
    add_tries(Script(lua), player_id, skill, tries);
}

/// `(level, tries needed for the next one)`, unless the skill is at its maximum.
fn skill_state(player: &Player, skill: u8) -> Option<(u32, u64)> {
    let vocation = get_vocation(player.vocation as u16)?;
    let (level, current, next) = if skill == SKILL_MAGLEVEL {
        let level = player.magic_level;
        (level, vocation.get_req_mana(level), vocation.get_req_mana(level + 1))
    } else {
        let level = u32::from(player.skills.get(usize::from(skill))?.level);
        (
            level,
            vocation.get_req_skill_tries(skill, level as u16),
            vocation.get_req_skill_tries(skill, level as u16 + 1),
        )
    };
    (current < next).then_some((level, next))
}

fn add_tries(mut host: impl Host, player_id: CreatureId, skill: u8, tries: u64) {
    let is_magic = skill == SKILL_MAGLEVEL;
    if !is_magic && usize::from(skill) >= SKILL_NAMES.len() {
        return;
    }
    let ready = host.with(|world| {
        let flag = if is_magic { FLAG_NOT_GAIN_MANA } else { FLAG_NOT_GAIN_SKILL };
        !has_flag(world, player_id, flag)
            && world.players.get(&player_id).is_some_and(|p| skill_state(p, skill).is_some())
    });
    if ready != Some(true) {
        return;
    }
    let lua = host.lua();
    let mut tries = match &lua {
        Some(lua) => tries_after_events(lua, player_id, skill, tries),
        None => tries,
    };

    // One level at a time: each one has its own message and event.
    let mut advanced = false;
    while tries > 0 {
        let step = host
            .with(|world| {
                let player = world.players.get_mut(&player_id)?;
                let (level, next) = skill_state(player, skill)?;
                let done = if is_magic {
                    player.magic_level_tries
                } else {
                    player.skills[usize::from(skill)].tries
                };
                let step = tries.min(next.saturating_sub(done).max(1));
                let before = percent(player, skill);
                if is_magic {
                    player.add_magic_tries(step);
                } else {
                    player.add_skill_tries(usize::from(skill), step);
                }
                let now = if is_magic {
                    player.magic_level
                } else {
                    u32::from(player.skills[usize::from(skill)].level)
                };
                let moved = percent(player, skill) != before;
                Some((step, level, now, moved))
            })
            .flatten();
        let Some((step, old_level, new_level, moved)) = step else {
            break;
        };
        advanced |= moved || new_level != old_level;
        tries -= step;
        if new_level == old_level {
            break;
        }
        host.with(|world| announce_skill(world, player_id, skill, old_level, new_level));
        if let Some(lua) = &lua {
            creature_events::advance(lua, player_id, skill, old_level, new_level);
        }
    }
    if advanced {
        host.with(|world| {
            crate::game::game::send_stats_update(world, player_id);
            world.mark_skills_changed(player_id);
        });
    }
}

fn percent(player: &Player, skill: u8) -> f64 {
    if skill == SKILL_MAGLEVEL {
        player.magic_level_percent
    } else {
        player.skills[usize::from(skill)].percent
    }
}

fn announce_skill(world: &GameWorld, player_id: CreatureId, skill: u8, old_level: u32, level: u32) {
    let (text, banner) = if skill == SKILL_MAGLEVEL {
        (format!("You advanced to magic level {level}."), 1)
    } else {
        // C++ `sendScreenshotAndBannerUpSkill`, in the order of `skills_t`.
        let banner = [5, 3, 2, 4, 6, 7, 8][usize::from(skill)];
        (format!("You advanced to {} level {level}.", SKILL_NAMES[usize::from(skill)]), banner)
    };
    world.send_text_message(player_id, MESSAGE_EVENT_ADVANCE, &text);
    let shown = level.min(u32::from(u16::MAX)) as u16;
    send_packet(world, player_id, |msg| send::send_screenshot_banner_skill(msg, banner, shown));
    if skill == SKILL_MAGLEVEL {
        let player_level = world.players.get(&player_id).map_or(0, |p| p.level);
        crate::game::stance_system::check_spell_unlocks(
            world,
            player_id,
            (player_level, old_level),
            (player_level, level),
        );
    }
}

// ── Monsters ────────────────────────────────────────────────────────────────

/// Seconds until a monster comes back, with `rateSpawn` and the event schedule
/// (C++ `SpawnMonster::startSpawnMonsterCheck`).
/// The creature of the day takes half the time.
pub fn spawn_seconds(name: &str, seconds: u32) -> u32 {
    let schedule = crate::game::events_scheduler::schedule().spawn;
    let boost = if name.eq_ignore_ascii_case(&crate::game::bosstiary::boosted_creature()) { 2 } else { 1 };
    scaled_spawn(seconds, get_unsigned("rateSpawn").max(1) * boost, schedule)
}

fn scaled_spawn(seconds: u32, rate: u64, schedule: u32) -> u32 {
    let speed = rate.max(1) * u64::from(schedule.max(1));
    (u64::from(seconds) * 100 / speed).clamp(1, u64::from(u32::MAX)) as u32
}

/// The `rateMonster*` and `rateBoss*` multipliers of one kind of monster.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonsterRates {
    pub health: f64,
    pub attack: f64,
    pub defense: f64,
}

pub fn monster_rates(monster_type: &MonsterType) -> MonsterRates {
    let kind = if monster_type.is_boss || monster_type.is_bosstiary { "Boss" } else { "Monster" };
    let rate = |name: &str| get_float(&format!("rate{kind}{name}"));
    MonsterRates {
        health: rate("Health"),
        attack: rate("Attack"),
        defense: rate("Defense"),
    }
}

/// Most damage a monster can reflect, in percent.
pub fn max_damage_reflection() -> i32 {
    i32::try_from(get_unsigned("maxDamageReflection")).unwrap_or(i32::MAX)
}

/// What a new monster takes from its type, with the multipliers applied. The
/// attack one is part of `Monster::get_attack_multiplier`.
pub fn apply_monster_type(creature: &mut Creature, monster_type: &MonsterType) {
    let rates = monster_rates(monster_type);
    let scaled = |value: i32, rate: f64| (f64::from(value) * rate) as i32;
    creature.health = scaled(monster_type.health, rates.health).max(1);
    creature.health_max = scaled(monster_type.health_max, rates.health).max(1);
    creature.armor = scaled(i32::from(monster_type.armor), rates.defense).clamp(0, 65_535) as u16;
    creature.defense = scaled(i32::from(monster_type.defense), rates.defense).clamp(0, 65_535) as u16;
    creature.attack_speed = monster_type.attack_speed_ms();
    creature.light.level = monster_type.light_level;
    creature.light.color = monster_type.light_color;
    creature.speed = monster_type.speed;
    creature.base_speed = monster_type.speed;
    creature.skull = monster_type.skull;
    creature.attackable = monster_type.attackable;
    creature.health_hidden = monster_type.is_health_hidden;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spawn_rate_and_the_schedule_shorten_the_wait() {
        assert_eq!(scaled_spawn(60, 1, 100), 60);
        assert_eq!(scaled_spawn(60, 2, 100), 30);
        assert_eq!(scaled_spawn(60, 2, 200), 15);
        assert_eq!(scaled_spawn(60, 0, 100), 60, "an invalid rate changes nothing");
        assert_eq!(scaled_spawn(1, 100, 1000), 1);
    }

    #[test]
    fn a_hit_trains_the_skill_and_tells_the_advance() {
        use crate::enums::creature::VocationType;
        const SWORD: usize = 2;
        crate::io::xml::load_vocations_for_tests();
        let mut world = GameWorld::default();
        let mut player = Player::new(1, 1);
        player.vocation = VocationType::Knight;
        player.skills[SWORD].level = 10;
        let level = 10;
        world.players.insert(1, player);
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(1, sender);
        world.add_skill_tries(1, SWORD, 1);
        assert!(world.players[&1].skills[SWORD].percent > 0.0);
        let (_, needed) = skill_state(&world.players[&1], SWORD as u8).unwrap();
        world.add_skill_tries(1, SWORD, needed - 1);
        assert_eq!(world.players[&1].skills[SWORD].level, level + 1);
        let advance = format!("You advanced to sword fighting level {}.", level + 1);
        let told = std::iter::from_fn(|| receiver.try_recv().ok()).any(|message| {
            matches!(message, WorldToPlayerMessage::TextMessage { text, .. } if text == advance)
        });
        assert!(told);
    }
}
