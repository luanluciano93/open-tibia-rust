//! One hit, from the rolled value to the damage on the target.
//!
//! Maps to C++ `Combat::applyExtensions`, `Combat::CombatHealthFunc` /
//! `CombatManaFunc` (`creatures/combat/combat.cpp`) and to
//! `Game::combatBlockHit`, `combatChangeHealth` and `combatChangeMana`
//! (`game/game.cpp`). Weapons, monster spells, player spells, runes, fields and
//! conditions all end here.
//!
//! C++ carries damage as a negative number; here a [`Hit`] always has positive
//! values and its type tells damage from healing. Only Lua sees the C++ signs.

use crate::combat::{normal_random, uniform_random};
use crate::creatures::monster::monster::{get_monster_type, MonsterType};
use crate::creatures::player::bestiary::{CharmDef, CharmType};
use crate::creatures::player::combat_state::{
    now_ms, Block, SKILL_CRIT_CHANCE, SKILL_CRIT_DAMAGE, SKILL_LIFE_LEECH,
    SKILL_LIFE_LEECH_CHANCE, SKILL_MANA_LEECH, SKILL_MANA_LEECH_CHANCE,
};
use crate::creatures::player::stance::{
    Stance, VOCATION_DRUID, VOCATION_KNIGHT, VOCATION_MONK, VOCATION_PALADIN, VOCATION_SORCERER,
};
use crate::creatures::player::systems::task_board::{TALISMAN_DAMAGE, TALISMAN_LIFE_LEECH};
use crate::creatures::player::systems::weapon_perks::{ELEMENTS, MAGIC_LEVEL_SKILL};
use crate::creatures::player::wheel::{
    WheelConvictionPerk, WheelMajor, WheelRevelationPerk, WheelStat,
};
use crate::creatures::player::Player;
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::enums::creature::{RaceType, Skull};
use crate::items::description::capitalized;
use crate::game::combat_system::send_target_stats_if_player;
use crate::game::combat_validation;
use crate::game::condition_system::{Condition, ConditionType, Effect, SpeedFormula, COMBAT_ID};
use crate::game::death;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

/// Attacker of a hit nobody dealt (C++ `nullptr`).
pub const NOBODY: CreatureId = 0;

const EFFECT_DRAWBLOOD: u16 = 1;
const EFFECT_LOSEENERGY: u16 = 2;
const EFFECT_POFF: u16 = 3;
const EFFECT_BLOCKHIT: u16 = 4;
const EFFECT_GREEN_RINGS: u16 = 9;
const EFFECT_HITAREA: u16 = 10;
const EFFECT_ENERGYHIT: u16 = 12;
const EFFECT_MAGIC_RED: u16 = 14;
const EFFECT_HITBYFIRE: u16 = 16;
const EFFECT_HITBYPOISON: u16 = 17;
const EFFECT_SMALLCLOUDS: u16 = 39;
const EFFECT_HOLYDAMAGE: u16 = 40;
const EFFECT_ICEATTACK: u16 = 44;
const EFFECT_REDSMOKE: u16 = 167;
const EFFECT_CRITICAL: u16 = 173;
const EFFECT_FATAL: u16 = 230;
const EFFECT_DODGE: u16 = 231;
const EFFECT_WATER_DROP: u16 = 243;
const EFFECT_AGONY: u16 = 249;
const EFFECT_SIURP: u16 = 269;
const EFFECT_CACAO: u16 = 270;

const COLOR_BLUE: u8 = 5;
const COLOR_LIGHTGREEN: u8 = 30;
const COLOR_LIGHTBLUE: u8 = 35;
const COLOR_DARKBROWN: u8 = 78;
const COLOR_DARKRED: u8 = 108;
const COLOR_NEUTRAL: u8 = 109;
const COLOR_LIGHTGREY: u8 = 129;
const COLOR_SKYBLUE: u8 = 143;
const COLOR_PURPLE: u8 = 154;
const COLOR_RED: u8 = 180;
const COLOR_PASTELRED: u8 = 194;
const COLOR_ORANGE: u8 = 198;
const COLOR_YELLOW: u8 = 210;
const COLOR_NONE: u8 = 255;

const MESSAGE_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_DAMAGE_DEALT: u8 = 23;
const MESSAGE_DAMAGE_RECEIVED: u8 = 24;
const MESSAGE_HEALED: u8 = 25;
const MESSAGE_DAMAGE_OTHERS: u8 = 27;
const MESSAGE_HEALED_OTHERS: u8 = 28;
const MESSAGE_ATTENTION: u8 = 48;

const SMALL_SPLASH: u16 = 2889;

/// C++ `CombatDamage` plus the `CombatParams` that act on each target.
#[derive(Debug, Clone, Default)]
pub struct Hit {
    pub primary_type: CombatType,
    pub primary: i32,
    pub secondary_type: CombatType,
    pub secondary: i32,
    pub origin: CombatOrigin,
    pub critical: bool,
    pub fatal: bool,
    /// A hit caused by another one: no critical, leech, charm or reflection.
    pub extension: bool,
    /// Text the extension adds to the messages.
    pub label: String,
    /// Targets of the same cast, which share the leech.
    pub affected: usize,
    /// Bonuses of the spell, in hundredths of a percent.
    pub critical_chance: i32,
    pub critical_damage: i32,
    pub life_leech: i32,
    pub life_leech_chance: i32,
    pub mana_leech: i32,
    pub mana_leech_chance: i32,
    /// Percentages of the spell.
    pub healing_multiplier: i32,
    pub damage_multiplier: i32,
    pub damage_reduction: i32,
    /// Share of the healing of an ally that also heals the caster.
    pub healing_link: i32,
    pub instant_spell: String,
    pub rune_spell: String,
    /// The rune belongs to the attack group.
    pub offensive_rune: bool,
    pub blocked_by_shield: bool,
    pub blocked_by_armor: bool,
    /// A mana drain that gives mana instead of taking it.
    pub gives_mana: bool,
    /// Damage of a magic field on the floor.
    pub from_field: bool,
    pub aggressive: bool,
    pub conditions: Vec<Condition>,
    pub dispel: Option<ConditionType>,
}

impl Hit {
    pub fn new(kind: CombatType, value: i32, origin: CombatOrigin) -> Self {
        Self {
            primary_type: kind,
            primary: value.max(0),
            origin,
            affected: 1,
            aggressive: kind != CombatType::Healing,
            ..Default::default()
        }
    }

    pub fn healing(value: i32) -> Self {
        Self::new(CombatType::Healing, value, CombatOrigin::None)
    }

    pub fn total(&self) -> i32 {
        self.primary.saturating_add(self.secondary)
    }

    fn is_healing(&self) -> bool {
        self.primary_type == CombatType::Healing
    }

    fn is_spell(&self) -> bool {
        !self.instant_spell.is_empty() || !self.rune_spell.is_empty()
    }

    fn scale(&mut self, factor: f64) {
        self.primary = scaled(self.primary, factor);
        self.secondary = scaled(self.secondary, factor);
    }

    fn add_label(&mut self, text: &str) {
        if !self.label.is_empty() {
            self.label.push_str(", ");
        }
        self.label.push_str(text);
    }
}

/// `value * factor` the way C++ stores it back in an integer.
fn scaled(value: i32, factor: f64) -> i32 {
    (f64::from(value) * factor) as i32
}

fn percent_of(value: i32, percent: f64) -> i32 {
    (f64::from(value) * percent / 100.0) as i32
}

// ── Who is who ───────────────────────────────────────────────────────────────

fn monster_type(world: &GameWorld, id: CreatureId) -> Option<&'static MonsterType> {
    get_monster_type(&world.monsters.get(&id)?.type_name)
}

fn race_id(world: &GameWorld, id: CreatureId) -> u16 {
    monster_type(world, id).map_or(0, |kind| kind.race_id)
}

fn position_of(world: &GameWorld, id: CreatureId) -> Option<Position> {
    world.creatures.get(&id).map(|creature| creature.position)
}

fn is_alive(world: &GameWorld, id: CreatureId) -> bool {
    world.creatures.get(&id).is_some_and(|creature| creature.health > 0)
}

/// Creature the player has marked to attack.
fn attack_target(world: &GameWorld, id: CreatureId) -> Option<CreatureId> {
    world.creatures.get(&id)?.attack_target
}

fn adjacent(a: Position, b: Position) -> bool {
    a.z == b.z && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

/// Name used in the middle of a sentence (C++ `getNameDescription`).
pub fn name_of(world: &GameWorld, id: CreatureId) -> String {
    let given = world.monsters.get(&id).and_then(|m| m.scripted.name_description.as_ref());
    if let Some(name) = given.filter(|name| !name.is_empty()) {
        return name.clone();
    }
    if let Some(kind) = monster_type(world, id).filter(|kind| !kind.name_description.is_empty()) {
        return kind.name_description.clone();
    }
    world.creatures.get(&id).map_or_else(String::new, |creature| creature.name.clone())
}

/// Possessive and reflexive words of a creature; monsters are "its".
pub fn pronouns(world: &GameWorld, id: CreatureId) -> (String, String) {
    use crate::enums::creature::{PlayerPronoun, PlayerSex};
    let Some(player) = world.players.get(&id) else {
        return ("its".into(), "itself".into());
    };
    let (own, itself) = match player.pronoun {
        PlayerPronoun::They => ("their", "themself"),
        PlayerPronoun::She => ("her", "herself"),
        PlayerPronoun::He => ("his", "himself"),
        PlayerPronoun::Ze => ("zir", "zirself"),
        PlayerPronoun::Name => return (format!("{}'s", player.name), player.name.clone()),
        PlayerPronoun::Unset if player.sex == PlayerSex::Female => ("her", "herself"),
        PlayerPronoun::Unset => ("his", "himself"),
    };
    (own.into(), itself.into())
}

pub fn show_effect(world: &GameWorld, position: Position, effect_id: u16) {
    show_effect_of(world, position, effect_id, NOBODY);
}

/// The client can hide the effects of others, so it is told whose they are.
pub fn show_effect_of(world: &GameWorld, position: Position, effect_id: u16, actor: CreatureId) {
    if effect_id != 0 {
        world.broadcast_in_range(&position, 9, 7, WorldToPlayerMessage::MagicEffect { position, effect_id, actor });
    }
}

fn send_text(world: &GameWorld, player_id: CreatureId, message_type: u8, text: String) {
    world.send_to_player(player_id, WorldToPlayerMessage::TextMessage { text, message_type });
}

/// Players that see `position`, on its floor.
fn spectators(world: &GameWorld, position: Position) -> Vec<CreatureId> {
    world
        .spatial
        .get_in_range(&position, 9, 7)
        .into_iter()
        .filter(|id| world.player_senders.contains_key(id))
        .filter(|id| position_of(world, *id).is_some_and(|other| other.z == position.z))
        .collect()
}

// ── Health and mana ──────────────────────────────────────────────────────────

/// Health lives in the creature and in the player; this changes both.
pub(crate) fn change_health(world: &mut GameWorld, id: CreatureId, delta: i32) -> i32 {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return 0;
    };
    let changed = creature.change_health(delta);
    if let Some(player) = world.players.get_mut(&id) {
        player.health = creature.health;
    } else if let Some(monster) = world.monsters.get_mut(&id).filter(|_| changed < 0) {
        monster.ignores_fields = true;
    }
    changed
}

pub(crate) fn change_mana(world: &mut GameWorld, id: CreatureId, delta: i32) -> i32 {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return 0;
    };
    let changed = creature.change_mana(delta);
    if let Some(player) = world.players.get_mut(&id) {
        player.mana = creature.mana;
    }
    changed
}

pub(crate) fn show_health(world: &GameWorld, id: CreatureId) {
    let Some(creature) = world.creatures.get(&id) else {
        return;
    };
    let (position, percent) = (creature.position, creature.shown_health_percent());
    world.broadcast_in_range(
        &position,
        9,
        7,
        WorldToPlayerMessage::CreatureHealth { creature_id: id, percent },
    );
    send_target_stats_if_player(world, id, creature.health > 0);
}

// ── Entry points ─────────────────────────────────────────────────────────────

/// Deal `hit` to one target (C++ `Combat::doCombatHealth` / `doCombatMana`).
pub fn strike(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: Hit) {
    strike_all(world, attacker, &[target], hit);
}

/// Deal the same `hit` to every target of a cast: criticals are rolled once,
/// but charms and perks decide them again for each creature.
pub fn strike_all(world: &mut GameWorld, attacker: CreatureId, targets: &[CreatureId], mut hit: Hit) {
    hit.affected = hit.affected.max(targets.len()).max(1);
    let hits = with_extensions(world, attacker, targets, hit);
    for (target, hit) in hits {
        deliver(world, attacker, target, hit);
    }
}

/// Deal a hit whose criticals were already decided.
pub(crate) fn deliver(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: Hit) {
    match hit.primary_type {
        CombatType::ManaDrain => mana_hit(world, attacker, target, hit),
        CombatType::None if hit.secondary_type == CombatType::None => {
            after_hit(world, attacker, target, &hit, false);
        }
        _ => health_hit(world, attacker, target, hit),
    }
    finish_death(world, attacker, target);
}

/// Run the death of a target whose health ended, once.
pub(crate) fn finish_death(world: &mut GameWorld, attacker: CreatureId, target: CreatureId) {
    let Some((name, position)) = world
        .creatures
        .get(&target)
        .filter(|creature| creature.health <= 0)
        .map(|creature| (creature.name.clone(), creature.position))
    else {
        return;
    };
    if world.players.get(&target).is_some_and(|player| player.dead) {
        return;
    }
    let killer = if attacker == NOBODY { target } else { attacker };
    crate::game::combat_system::handle_death(world, killer, target, &name, &position);
}

// ── Conditions ───────────────────────────────────────────────────────────────

pub(crate) fn send_stats(world: &GameWorld, id: CreatureId) {
    send_target_stats_if_player(world, id, true);
}

/// Tell everyone near how much a buff healed a player.
pub(crate) fn announce_regeneration(world: &GameWorld, id: CreatureId, gained: i32) {
    let Some(position) = position_of(world, id).filter(|_| world.players.contains_key(&id)) else {
        return;
    };
    let plural = if gained == 1 { "" } else { "s" };
    for viewer in spectators(world, position) {
        let (kind, text) = if viewer == id {
            (MESSAGE_HEALED, format!("You were healed for {gained} hitpoint{plural}."))
        } else {
            let name = name_of(world, id);
            (MESSAGE_HEALED_OTHERS, format!("{name} was healed for {gained} hitpoint{plural}."))
        };
        send_damage_text(
            world,
            viewer,
            kind,
            &text,
            position,
            [gained, 0],
            [COLOR_PASTELRED, COLOR_NONE],
        );
    }
}

/// One round of a damage condition; `value` is negative for damage. Returns
/// whether the condition goes on (C++ `ConditionDamage::doDamage`).
pub(crate) fn condition_damage(
    world: &mut GameWorld,
    owner: CreatureId,
    target: CreatureId,
    kind: ConditionType,
    value: i32,
    field: bool,
) -> bool {
    let Some(element) = kind.damage_type() else {
        return true;
    };
    let suppressed = world.players.get(&target).is_some_and(|player| {
        player.total_abilities.is_condition_suppressed(kind.as_legacy() as u8)
    });
    if suppressed {
        return true;
    }
    let attacker = if world.creatures.contains_key(&owner) { owner } else { NOBODY };
    let mut amount = value.abs();
    if field && world.players.contains_key(&target) && world.players.contains_key(&attacker) {
        amount = scaled(amount, 0.5);
    }

    if combat_validation::can_do_combat_creature(world, attacker, target, true).is_err() {
        let hidden = world.players.get(&target).is_some_and(|player| player.ghost_mode);
        if let Some(position) = position_of(world, target).filter(|_| !hidden) {
            show_effect_of(world, position, EFFECT_POFF, attacker);
        }
        return false;
    }
    let mut hit = Hit::new(element, amount, CombatOrigin::Condition);
    hit.from_field = field;
    if block_hit(world, attacker, target, &mut hit) {
        return false;
    }
    let changed = change_target_health(world, attacker, target, &mut hit);
    finish_death(world, attacker, target);
    changed
}

// ── Critical, Onslaught and monster multipliers ──────────────────────────────

/// C++ `Combat::applyExtensions`.
pub(crate) fn with_extensions(
    world: &GameWorld,
    attacker: CreatureId,
    targets: &[CreatureId],
    mut hit: Hit,
) -> Vec<(CreatureId, Hit)> {
    let same = |hit: Hit| targets.iter().map(|target| (*target, hit.clone())).collect();
    if hit.extension || hit.is_healing() || hit.gives_mana {
        return same(hit);
    }
    if let Some(monster) = world.monsters.get(&attacker) {
        let chance = i32::from(monster.critical_chance) * 100 + hit.critical_chance;
        if chance != 0 && uniform_random(1, 100) * 100 <= chance {
            let extra = i32::from(monster.critical_damage) * 100 + hit.critical_damage;
            hit.critical = true;
            hit.scale(1.0 + f64::from(extra) / 10_000.0);
        }
        hit.scale(f64::from(monster.attack_multiplier()));
        return same(hit);
    }
    let Some(player) = world.players.get(&attacker) else {
        return same(hit);
    };

    let chance = player.total_skill(SKILL_CRIT_CHANCE) + hit.critical_chance;
    let extra = player.total_skill(SKILL_CRIT_DAMAGE) + hit.critical_damage;
    let roll = uniform_random(1, 100) * 100;
    let critical = chance != 0 && roll <= chance;
    let fatal_chance = player.fatal_chance();
    let fatal = fatal_chance > 0.0 && f64::from(uniform_random(1, 100)) < fatal_chance;
    let marked = attack_target(world, attacker);

    targets
        .iter()
        .map(|&target| {
            let mut own = hit.clone();
            let mut critical = critical;
            let mut extra = extra;
            if world.monsters.contains_key(&target) {
                let bonus = CriticalBonus::of(world, player, target, marked == Some(target), &own);
                critical = critical || roll <= chance + bonus.chance;
                if critical {
                    extra += bonus.damage;
                }
            }
            if critical {
                own.critical = true;
                own.scale(1.0 + f64::from(extra) / 10_000.0);
            }
            if fatal {
                own.fatal = true;
                own.primary += (f64::from(own.primary) * 0.6).round() as i32;
                own.secondary += (f64::from(own.secondary) * 0.6).round() as i32;
            }
            (target, own)
        })
        .collect()
}

/// Critical chance and damage that depend on the monster that is hit.
#[derive(Default)]
struct CriticalBonus {
    chance: i32,
    damage: i32,
}

impl CriticalBonus {
    fn of(world: &GameWorld, player: &Player, target: CreatureId, marked: bool, hit: &Hit) -> Self {
        let race = race_id(world, target);
        let perks = &player.weapon_perks;
        let mut bonus = Self::default();
        let charm = |kind| match player.bestiary.has_charm_on(kind, race) {
            true => (player.bestiary.charm_chance(kind) * 100.0) as i32,
            false => 0,
        };
        bonus.chance += charm(CharmType::LowBlow);
        bonus.damage += charm(CharmType::SavageBlow);
        if marked {
            bonus.chance += i32::from(perks.crit_chance_auto_attack);
            bonus.damage += i32::from(perks.crit_damage_auto_attack);
        }
        if hit.is_spell() {
            if hit.offensive_rune {
                bonus.chance += i32::from(perks.crit_chance_runes);
                bonus.damage += i32::from(perks.crit_damage_runes);
            }
            let element = hit.primary_type as usize;
            if element < ELEMENTS {
                bonus.chance += perks.crit_chance_element[element];
                bonus.damage += perks.crit_damage_element[element];
            }
        }
        bonus
    }
}

// ── Health: before and after the change ──────────────────────────────────────

/// C++ `Combat::CombatHealthFunc`.
fn health_hit(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, mut hit: Hit) {
    if !world.creatures.contains_key(&target) {
        return;
    }
    crate::lua::combat_events::on_combat(world, attacker, target, &mut hit);
    if world.players.contains_key(&attacker) {
        player_bonuses(world, attacker, target, &mut hit);
    }
    if block_hit(world, attacker, target, &mut hit) {
        return;
    }

    if let (Some(player), Some(kind)) = (world.players.get(&attacker), monster_type(world, target)) {
        let prey = f64::from(player.prey.damage_bonus(kind.race_id));
        hit.primary += percent_of(hit.primary, prey);
        hit.secondary += percent_of(hit.secondary, prey);
        let talisman = player.bounty_talisman_bonus(kind.race_id, TALISMAN_DAMAGE);
        hit.primary += percent_of(hit.primary, f64::from(talisman) / 100.0);
        hit.secondary += percent_of(hit.secondary, f64::from(talisman) / 100.0);
        crate::lua::combat_events::on_monster_attacked(world, target, attacker);
        proficiency_damage(world, attacker, target, kind, &mut hit);
    }
    if world.monsters.contains_key(&attacker) {
        if let Some(player) = world.players.get(&target) {
            let prey = f64::from(player.prey.damage_reduction(race_id(world, attacker)));
            hit.primary -= percent_of(hit.primary, prey);
            hit.secondary -= percent_of(hit.secondary, prey);
        }
    }

    if !is_alive(world, target) {
        return;
    }
    if change_target_health(world, attacker, target, &mut hit) {
        after_hit(world, attacker, target, &hit, true);
        if hit.aggressive && !hit.is_healing() && hit.total() != 0 {
            crate::game::stance_system::apply_crippling_aura(world, attacker, target);
            fatal_hold(world, attacker, target, hit.affected);
        }
    }
}

/// Everything the attacking player adds before the target defends itself.
fn player_bonuses(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    split_by_imbuement(world, attacker, hit);
    crate::lua::combat_events::on_player_combat(world, attacker, target, hit);
    if let Some(victim) = world.creatures.get(&target).filter(|c| c.is_player()) {
        if victim.skull != Skull::Black {
            if !hit.is_healing() {
                hit.primary /= 2;
            }
            if hit.secondary_type != CombatType::Healing {
                hit.secondary /= 2;
            }
        }
        if hit.is_healing() {
            hit.primary = percent_of(hit.primary, f64::from(victim.get_buff(BUFF_HEALING_RECEIVED)));
        }
    }

    let marked = attack_target(world, attacker) == Some(target);
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    if player.wheel.get_revelation_perk(WheelRevelationPerk::DivineEmpowerment as usize) > 0 {
        hit.damage_multiplier += player.wheel.get_major_stat(WheelMajor::Damage as usize);
    }
    let perks = &player.weapon_perks;
    let bonus = |shares: &[(usize, f32)]| -> i32 {
        shares
            .iter()
            .map(|(skill, share)| {
                let level = match *skill {
                    MAGIC_LEVEL_SKILL => player.total_magic_level() as i32,
                    skill => player.total_skill(skill),
                };
                (f64::from(level) * f64::from(*share)).ceil() as i32
            })
            .sum()
    };
    let mut damage = if marked { bonus(&perks.skill_as_auto_attack_damage) } else { 0 };
    if !hit.instant_spell.is_empty() {
        if hit.is_healing() {
            hit.primary += if hit.primary > 0 { bonus(&perks.skill_as_spell_healing) } else { 0 };
        } else {
            damage += bonus(&perks.skill_as_spell_damage);
        }
    }
    if !hit.is_healing() && damage != 0 {
        hit.primary += if hit.primary > 0 { damage } else { 0 };
        hit.secondary += if hit.secondary > 0 { damage } else { 0 };
    }

    let (life, mana) = (i32::from(perks.life_on_hit), i32::from(perks.mana_on_hit));
    if life > 0 && player.health < player.health_max {
        change_target_health(world, NOBODY, attacker, &mut Hit::healing(life));
    }
    if mana > 0 {
        gain_mana(world, NOBODY, attacker, mana);
    }
}

/// An elemental imbuement turns a share of the physical damage into its element.
fn split_by_imbuement(world: &GameWorld, attacker: CreatureId, hit: &mut Hit) {
    if hit.primary_type != CombatType::PhysicalDamage || hit.secondary_type == CombatType::Healing {
        return;
    }
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let Some(mut item) = player.get_weapon() else {
        return;
    };
    let is_ammo = crate::items::item_type::get_item_type(item.type_id)
        .is_some_and(|it| it.weapon_type == Player::WEAPON_AMMO);
    if is_ammo {
        item = player.get_inventory_item(Player::SLOT_LEFT).unwrap_or(item);
    }
    let element = crate::creatures::player::stats::imbuement_damage(item);
    if let Some((combat_type, percent)) = element {
        hit.secondary_type = combat_type;
        hit.secondary = percent_of(hit.primary, f64::from(percent));
        hit.primary = scaled(hit.primary, 1.0 - f64::from(percent) / 100.0);
    }
}

/// C++ `Combat::applyWeaponProficiencyDamage`.
fn proficiency_damage(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    kind: &MonsterType,
    hit: &mut Hit,
) {
    let (Some(player), Some(creature), Some(monster)) = (
        world.players.get(&attacker),
        world.creatures.get(&target),
        world.monsters.get(&target),
    ) else {
        return;
    };
    if player.get_weapon().is_none() {
        return;
    }
    let perks = &player.weapon_perks;
    let mut add = |share: f32| {
        hit.primary += scaled(hit.primary, f64::from(share));
        hit.secondary += scaled(hit.secondary, f64::from(share));
    };
    if perks.bestiary_race > 0 && perks.bestiary_race == kind.bestiary_race {
        add(perks.bestiary_race_damage);
    }
    if perks.boss_and_sinister_damage > 0.0 && (kind.is_boss || monster.forge_classification > 0) {
        add(perks.boss_and_sinister_damage);
    }
    let left = f64::from(creature.health);
    let full = f64::from(creature.health_max);
    if perks.alpha_strike > 0.0 && left >= (full * 0.95).floor() {
        add(perks.alpha_strike);
    }
    if perks.omega_strike > 0.0 && left <= (full * 0.30).floor() {
        add(perks.omega_strike);
    }
}

/// Conditions and dispel that go with the hit (C++ `CombatConditionFunc` and
/// `CombatDispelFunc`). A melee hit that did no damage applies nothing.
fn after_hit(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    hit: &Hit,
    has_damage: bool,
) {
    let no_blood = has_damage && hit.origin == CombatOrigin::Melee && hit.total() == 0;
    if !no_blood && !hit.conditions.is_empty() && !cleansed(world, attacker, target) {
        for condition in &hit.conditions {
            if !apply_condition(world, attacker, target, condition.clone()) {
                break;
            }
        }
    }
    if let Some(kind) = hit.dispel {
        world.remove_condition(target, kind);
    }
}

/// Put a condition of a combat on the target. Returns whether the next one of
/// the same combat still applies.
pub fn apply_condition(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    mut condition: Condition,
) -> bool {
    let kind = condition.condition_type;
    if let Some(player) = world.players.get(&target) {
        let immune = player.combat.cleansed.get(&kind).is_some_and(|until| *until > now_ms());
        if kind != ConditionType::Feared && immune {
            return false;
        }
        if kind == ConditionType::Feared && !can_be_feared(world, target) {
            return false;
        }
    }
    if attacker != target && is_immune_to_condition(world, target, kind) {
        return true;
    }
    condition.owner = attacker;
    crate::game::condition_system::add_from_combat(world, target, condition);
    true
}

/// C++ `Creature::isImmune(ConditionType_t)` of players and monsters.
pub fn is_immune_to_condition(world: &GameWorld, target: CreatureId, kind: ConditionType) -> bool {
    if let Some(player) = world.players.get(&target) {
        return player.is_condition_immune(kind.as_legacy() as u8);
    }
    is_made_immune(world, target)
        || monster_type(world, target)
            .is_some_and(|monster| monster.condition_immunities.contains(&kind))
}

/// A script made the monster immune to everything (`monster:immune(true)`).
fn is_made_immune(world: &GameWorld, target: CreatureId) -> bool {
    world.monsters.get(&target).is_some_and(|monster| monster.scripted.immune)
}

/// One member in five of a party can be feared at the same time.
fn can_be_feared(world: &GameWorld, target: CreatureId) -> bool {
    let feared = |id: &CreatureId| {
        world
            .creatures
            .get(id)
            .is_some_and(|creature| creature.has_active_condition(ConditionType::Feared))
    };
    let rested = world
        .players
        .get(&target)
        .is_none_or(|player| player.combat.no_fear_until_ms <= now_ms());
    if feared(&target) || !rested {
        return false;
    }
    let party = world.players.get(&target).and_then(|player| world.parties.get(&player.party_id?));
    party.is_none_or(|party| {
        let limit = (party.members.len() + 5) / 5;
        party.members.iter().filter(|id| feared(id)).count() < limit
    })
}

/// Cleanse charm: a monster that applies a condition removes another one and
/// leaves the player immune to it for a while.
fn cleansed(world: &mut GameWorld, attacker: CreatureId, target: CreatureId) -> bool {
    const IMMUNITY_MS: i64 = 10_000;
    const CLEANSABLE: [ConditionType; 9] = [
        ConditionType::Poison,
        ConditionType::Fire,
        ConditionType::Energy,
        ConditionType::Freeze,
        ConditionType::Cursed,
        ConditionType::Dazzled,
        ConditionType::Bleeding,
        ConditionType::Paralyze,
        ConditionType::Rooted,
    ];
    if !world.monsters.contains_key(&attacker) {
        return false;
    }
    let race = race_id(world, attacker);
    let Some(player) = world.players.get(&target) else {
        return false;
    };
    if !player.bestiary.has_charm_on(CharmType::Cleanse, race) {
        return false;
    }
    let chance = player.bestiary.charm_chance(CharmType::Cleanse);
    let active: Vec<ConditionType> = world.creatures.get(&target).map_or_else(Vec::new, |creature| {
        CLEANSABLE.into_iter().filter(|kind| creature.has_active_condition(*kind)).collect()
    });
    if active.is_empty() || chance < f64::from(uniform_random(1, 100)) {
        return false;
    }
    let kind = active[uniform_random(0, active.len() as i32 - 1) as usize];
    world.remove_condition(target, kind);
    if let Some(player) = world.players.get_mut(&target) {
        player.combat.cleansed.insert(kind, now_ms() + IMMUNITY_MS);
    }
    send_text(world, target, MESSAGE_FAILURE, "You resisted a condition. (cleanse charm)".into());
    true
}

/// Fatal Hold charm: the monster does not flee for 30 seconds.
fn fatal_hold(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, affected: usize) {
    const NO_FLEE_MS: i64 = 30_000;
    let race = race_id(world, target);
    let marked = attack_target(world, attacker);
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let collateral = affected > 1 && marked.is_some_and(|marked| marked != target);
    if collateral
        || !player.bestiary.has_charm_on(CharmType::FatalHold, race)
        || player.bestiary.charm_chance(CharmType::FatalHold) < f64::from(uniform_random(1, 100))
    {
        return;
    }
    if let Some(monster) = world.monsters.get_mut(&target) {
        monster.no_flee_until_ms = now_ms() + NO_FLEE_MS;
    }
}

// ── Defending ────────────────────────────────────────────────────────────────

/// C++ `Game::combatBlockHit`. Returns whether nothing of the hit is left.
fn block_hit(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) -> bool {
    if hit.is_healing() || hit.primary_type == CombatType::AgonyDamage {
        return false;
    }
    let Some(position) = position_of(world, target) else {
        return true;
    };
    if let Some(player) = world.players.get(&target) {
        if player.ghost_mode {
            return true;
        }
        let from = position_of(world, attacker);
        let chance = player.get_dodge_chance();
        let defies = player.stance == Stance::DivineDefiance
            && from.is_some_and(|from| !adjacent(from, position));
        if (chance > 0 && uniform_random(0, 10_000) < chance)
            || (defies && uniform_random(0, 10_000) < 1500)
        {
            show_effect_of(world, position, EFFECT_DODGE, attacker);
            send_text(world, target, MESSAGE_ATTENTION, "You dodged an attack.".into());
            return true;
        }
    }

    // Part of the damage may heal the monster that takes it.
    let mut healed = 0;
    if attacker != NOBODY {
        if let Some(kind) = monster_type(world, target) {
            let share = |element, value: i32| {
                let percent = kind.healing_map.get(&element).copied().unwrap_or(0);
                (f64::from(value) * f64::from(percent.max(0)) / 100.0).ceil() as i32
            };
            healed = share(hit.primary_type, hit.primary) + share(hit.secondary_type, hit.secondary);
        }
    }

    let amplified = world.players.contains_key(&attacker)
        && world.creatures.get(&attacker).is_some_and(|creature| {
            creature.get_increase_percent(hit.primary_type) != 0
                || creature.get_increase_percent(hit.secondary_type) != 0
        });
    let resilient = world.players.contains_key(&target)
        && world
            .creatures
            .get(&attacker)
            .is_some_and(|creature| creature.get_absorb_percent(hit.primary_type) != 0);

    let mut reflected = Hit::default();
    let (shield, armor) = (hit.blocked_by_shield, hit.blocked_by_armor);
    let mut primary_block = Block::None;
    if hit.primary_type != CombatType::None {
        let (kind, value) = (hit.primary_type, hit.primary);
        let (left, block) = defend(world, attacker, target, kind, value, shield, armor, hit.from_field);
        hit.primary = left;
        primary_block = block;
        show_block(world, attacker, position, block, kind);
        if !hit.extension && attacker != NOBODY {
            reflected.primary = reflection(world, attacker, target, kind, left);
            reflected.primary_type = if world.players.contains_key(&target) {
                CombatType::NeutralDamage
            } else {
                kind
            };
        }
    }
    let mut secondary_block = Block::None;
    if hit.secondary_type != CombatType::None {
        let (kind, value) = (hit.secondary_type, hit.secondary);
        let (left, block) = defend(world, attacker, target, kind, value, false, false, hit.from_field);
        hit.secondary = left;
        secondary_block = block;
        show_block(world, attacker, position, block, kind);
        if !hit.extension && attacker != NOBODY {
            let value = reflection(world, attacker, target, kind, left);
            if reflected.primary > 0 {
                reflected.secondary = value;
                reflected.secondary_type = kind;
            } else {
                reflected.primary = value;
                reflected.primary_type = kind;
            }
        }
    }

    if resilient {
        hit.add_label("active elemental resilience");
    }
    if amplified {
        hit.add_label("active elemental amplification");
    }
    if reflected.total() > 0 {
        reflected.extension = true;
        reflected.aggressive = true;
        reflected.affected = 1;
        reflected.label = "(damage reflection)".into();
        deliver(world, target, attacker, reflected);
    }
    if healed > 0 {
        change_target_health(world, NOBODY, target, &mut Hit::healing(healed));
    }
    primary_block != Block::None && secondary_block != Block::None
        || primary_block != Block::None && hit.secondary_type == CombatType::None && hit.primary == 0
}

/// Damage sent back to the attacker for `value` that got through.
fn reflection(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    kind: CombatType,
    value: i32,
) -> i32 {
    let (Some(creature), Some(source)) = (world.creatures.get(&target), world.creatures.get(&attacker))
    else {
        return 0;
    };
    let index = kind as usize;
    let mut percent = f64::from(creature.get_reflect_percent(kind));
    let mut flat = creature.get_reflect_flat(kind);
    let player = world.players.get(&target);
    if let Some(player) = player {
        percent += f64::from(player.get_reflect_percent(index));
        flat += player.total_abilities.reflect_flat.get(index).copied().unwrap_or(0);
    } else if let Some(monster) = monster_type(world, target) {
        percent += f64::from(monster.reflect_map.get(&kind).copied().unwrap_or(0));
    }
    if percent <= 0.0 && flat <= 0 {
        return 0;
    }
    // Flat physical reflection only reaches who is next to the player.
    let distance = creature.position.distance_to(&source.position);
    let out_of_reach = player.is_some()
        && kind == CombatType::PhysicalDamage
        && percent <= 0.0
        && distance >= 2;
    if out_of_reach {
        return 0;
    }
    let limit = (f64::from(source.health_max) * 0.01).ceil() as i32;
    (flat + percent_of(value, percent)).min(limit)
}

fn show_block(world: &GameWorld, attacker: CreatureId, position: Position, block: Block, kind: CombatType) {
    let effect = match block {
        Block::None => return,
        Block::Defense => EFFECT_POFF,
        Block::Armor => EFFECT_BLOCKHIT,
        Block::Immunity => match kind {
            CombatType::UndefinedDamage => return,
            CombatType::EnergyDamage
            | CombatType::FireDamage
            | CombatType::PhysicalDamage
            | CombatType::IceDamage
            | CombatType::DeathDamage => EFFECT_BLOCKHIT,
            CombatType::EarthDamage => EFFECT_GREEN_RINGS,
            CombatType::HolyDamage => EFFECT_HOLYDAMAGE,
            _ => EFFECT_POFF,
        },
    };
    show_effect_of(world, position, effect, attacker);
}

/// Slots of `Creature::var_buffs` (C++ `buffs_t`), in percent.
pub const BUFF_DAMAGE_DEALT: usize = 0;
pub const BUFF_DAMAGE_RECEIVED: usize = 1;
pub const BUFF_HEALING_RECEIVED: usize = 2;

/// C++ `blockHit` of creatures, players and monsters: what is left of `value`
/// and what stopped it.
#[allow(clippy::too_many_arguments)]
fn defend(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    kind: CombatType,
    value: i32,
    mut check_defense: bool,
    mut check_armor: bool,
    from_field: bool,
) -> (i32, Block) {
    let mut damage = value;
    let (mut increase, mut penetration) = (0, 0.0);
    if let Some(source) = world.creatures.get(&attacker) {
        damage = percent_of(damage, f64::from(source.get_buff(BUFF_DAMAGE_DEALT)));
        increase = source.get_increase_percent(kind);
    }
    if let Some(player) = world.players.get(&attacker) {
        increase += i32::from(player.get_increase_percent(kind as usize));
        penetration = player.weapon_perks.armor_penetration;
    }
    let is_monster = world.monsters.contains_key(&target);
    let armorless = is_monster && crate::config::get_boolean("disableMonsterArmor");
    if armorless {
        check_defense = false;
        check_armor = false;
    }
    let (armor, defense) = protection(world, target);
    let mitigation = mitigation(world, target, armorless);
    let immune = is_immune_to_damage(world, target, kind);

    let Some(creature) = world.creatures.get_mut(&target) else {
        return (0, Block::Immunity);
    };
    damage = percent_of(damage, f64::from(creature.get_buff(BUFF_DAMAGE_RECEIVED)));
    creature.apply_absorb_damage_modifications(&mut damage, kind, increase);

    let mut block = Block::None;
    let mut trains_shield = false;
    if immune {
        damage = 0;
        block = Block::Immunity;
    } else if check_defense || check_armor {
        let ready = creature.block_count > 0;
        creature.block_count = creature.block_count.saturating_sub(1);
        if check_defense && ready && creature.can_use_defense {
            damage -= uniform_random(defense / 2, defense);
            if damage <= 0 {
                damage = 0;
                block = Block::Defense;
                check_armor = false;
            }
        }
        if check_armor {
            let armor = armor - (armor as f32 * penetration) as i32;
            if armor > 3 {
                damage -= uniform_random(armor / 2, armor - (armor % 2 + 1));
            } else if armor > 0 {
                damage -= 1;
            }
            if damage <= 0 {
                damage = 0;
                block = Block::Armor;
            }
        }
        trains_shield = ready && block != Block::None;
    }

    if trains_shield {
        train_shield(world, target);
    }
    if attacker != NOBODY {
        crate::game::combat_validation::on_attack(world, attacker, target);
        if let Some(player) = world.players.get_mut(&attacker) {
            player.combat.on_hit(block);
        }
    }
    let unmitigated =
        matches!(kind, CombatType::ManaDrain | CombatType::LifeDrain | CombatType::AgonyDamage);
    if damage != 0 && !unmitigated {
        damage -= percent_of(damage, mitigation);
        if damage <= 0 {
            damage = 0;
            block = Block::Armor;
        }
    }
    crate::game::combat_validation::on_attacked(world, target);

    if damage == 0 {
        return (0, block);
    }
    if is_monster {
        let left = element_damage(world, attacker, target, kind, damage);
        return (left, if left == 0 { Block::Armor } else { block });
    }
    if world.players.contains_key(&target) {
        if attacker != NOBODY {
            world.send_to_player(
                target,
                WorldToPlayerMessage::CreatureSquare { creature_id: attacker, color: 0 },
            );
        }
        if block == Block::None {
            damage = worn_protection(world, target, kind, damage, from_field);
            if damage <= 0 {
                return (0, Block::Armor);
            }
        }
    }
    (damage, block)
}

fn is_immune_to_damage(world: &GameWorld, target: CreatureId, kind: CombatType) -> bool {
    use crate::creatures::player::combat_state::FLAG_CANNOT_BE_ATTACKED;
    if let Some(player) = world.players.get(&target) {
        return player.has_flag(FLAG_CANNOT_BE_ATTACKED);
    }
    is_made_immune(world, target)
        || monster_type(world, target).is_some_and(|monster| monster.damage_immunities.contains(&kind))
}

/// C++ `Monster::getDefense`: the type, the scripts and the rates.
pub fn monster_defense(world: &GameWorld, id: CreatureId) -> i32 {
    let (Some(kind), Some(monster)) = (monster_type(world, id), world.monsters.get(&id)) else {
        return 0;
    };
    let defense = i32::from(kind.defense).saturating_add(monster.scripted.defense);
    scaled(defense, f64::from(monster.defense_multiplier()))
}

/// Armor and defense of the target.
fn protection(world: &GameWorld, target: CreatureId) -> (i32, i32) {
    if let Some(player) = world.players.get(&target) {
        return (player.total_armor(), player.total_defense(world.tick_count));
    }
    let Some(kind) = monster_type(world, target) else {
        return (0, 0);
    };
    let factor = world
        .monsters
        .get(&target)
        .map_or(1.0, |monster| f64::from(monster.defense_multiplier()));
    (
        scaled(i32::from(kind.armor), factor),
        monster_defense(world, target),
    )
}

/// Share of the damage the target ignores, in percent.
fn mitigation(world: &GameWorld, target: CreatureId, armorless: bool) -> f64 {
    const LIMIT: f64 = 45.0;
    if let Some(player) = world.players.get(&target) {
        return player.get_mitigation();
    }
    let (Some(kind), Some(monster)) = (monster_type(world, target), world.monsters.get(&target))
    else {
        return 0.0;
    };
    let factor = f64::from(monster.defense_multiplier());
    let mut percent = f64::from(kind.mitigation) * factor * 1.5;
    if armorless {
        let hidden = f64::from(monster_defense(world, target) + i32::from(kind.armor)) / 100.0;
        percent += hidden.ceil() * factor * 2.0;
    }
    percent.min(LIMIT)
}

/// Weakness or resistance of a monster to the element.
fn element_damage(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    kind: CombatType,
    damage: i32,
) -> i32 {
    let Some(monster) = monster_type(world, target) else {
        return damage;
    };
    let mut percent = monster.elements.get(&kind).copied().map_or(0, i32::from);
    if let Some(player) = world.players.get(&attacker) {
        percent -= player.wheel.check_element_sensitive_reduction(kind as usize);
        let pierce = player.weapon_perks.elemental_pierce.get(kind as usize).copied().unwrap_or(0.0);
        if percent > 0 && pierce > 0.0 {
            percent = (percent - (percent as f32 * pierce) as i32).max(0);
        }
    }
    (f64::from(damage) * f64::from(100 - percent) / 100.0).round().max(0.0) as i32
}

/// Elemental protection of what the player wears, the wheel and the avatar.
fn worn_protection(
    world: &mut GameWorld,
    target: CreatureId,
    kind: CombatType,
    mut damage: i32,
    from_field: bool,
) -> i32 {
    let mantra = mantra_limit(world, target);
    let Some(player) = world.players.get_mut(&target) else {
        return damage;
    };
    let index = kind as usize;
    let worn = &player.total_abilities;
    let mut percent = i32::from(worn.absorb_percent.get(index).copied().unwrap_or(0));
    percent += worn.mantra_absorb_value.get(index).copied().unwrap_or(0).min(mantra);
    if from_field {
        percent += i32::from(worn.field_absorb_percent.get(index).copied().unwrap_or(0));
    }
    if percent != 0 {
        damage -= (f64::from(damage) * f64::from(percent.min(100)) / 100.0).round() as i32;
        spend_protection_charge(player, index);
    }
    let vocation = crate::io::xml::get_vocation(player.vocation as u16);
    let absorbed = vocation.map_or(0, |vocation| i32::from(vocation.absorb(index)));
    if absorbed > 0 {
        damage -= (i64::from(damage) * i64::from(absorbed) / 100) as i32;
    }
    player.wheel.adjust_damage(&mut damage, index);
    let avatar = player.avatar_skill(crate::creatures::player::wheel::WheelAvatarSkill::DamageReduction);
    damage - (f64::from(damage) * f64::from(avatar) / 100.0).ceil() as i32
}

/// Guiding Presence limits the mantra of the party to the one of the monk.
fn mantra_limit(world: &GameWorld, target: CreatureId) -> i32 {
    let party = world.players.get(&target).and_then(|player| world.parties.get(&player.party_id?));
    party
        .into_iter()
        .flat_map(|party| &party.members)
        .filter_map(|id| world.players.get(id))
        .filter(|member| {
            member.wheel.has_conviction_perk(WheelConvictionPerk::GuidingPresence as usize)
        })
        .map(|member| i32::from(member.mantra_total()))
        .min()
        .unwrap_or(i32::MAX)
}

/// Rings and amulets with charges lose one for each element they absorb.
fn spend_protection_charge(player: &mut Player, index: usize) {
    let mut ended = false;
    for slot in player.inventory.iter_mut().skip(1).take(10) {
        let Some(item) = slot.as_mut().filter(|item| item.charges > 0) else {
            continue;
        };
        let absorbs = crate::items::item_type::get_item_type(item.type_id)
            .and_then(|it| it.abilities.as_ref())
            .is_some_and(|abilities| {
                abilities.absorb_percent[index] != 0 || abilities.mantra_absorb_value[index] != 0
            });
        if absorbs {
            item.charges -= 1;
            if item.charges == 0 {
                *slot = None;
                ended = true;
            }
        }
    }
    if ended {
        player.recalculate_abilities();
    }
}

/// Blocking with a shield trains it while the player is being hurt.
fn train_shield(world: &mut GameWorld, target: CreatureId) {
    const SHIELD: usize = 5;
    let Some(player) = world.players.get_mut(&target) else {
        return;
    };
    if player.combat.shield_blocks == 0 {
        return;
    }
    player.combat.shield_blocks -= 1;
    if player.has_shield() {
        world.add_skill_tries(target, SHIELD, 1);
    }
}

// ── Changing the health ──────────────────────────────────────────────────────

/// C++ `Game::combatChangeHealth`. Returns whether the hit took place, even
/// when nothing was lost.
pub fn change_target_health(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    hit: &mut Hit,
) -> bool {
    if !is_alive(world, target) || crate::game::combat_validation::is_black_skull_against_innocent(world, attacker, target)
    {
        return false;
    }
    let attackable = world.creatures.get(&target).is_some_and(|creature| creature.is_attackable());
    if !hit.is_healing() && !attackable {
        if let Some(position) = position_of(world, target) {
            show_effect_of(world, position, EFFECT_POFF, attacker);
        }
        return true;
    }
    if hit.origin != CombatOrigin::None
        && crate::lua::combat_events::on_health_change(world, target, attacker, hit)
    {
        hit.origin = CombatOrigin::None;
        if !is_alive(world, target) {
            return false;
        }
    }
    if hit.is_healing() {
        heal(world, attacker, target, hit);
        true
    } else {
        hurt(world, attacker, target, hit)
    }
}

fn heal(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    wheel_healing(world, attacker, target, hit);
    let healed = change_health(world, target, hit.primary);
    let hidden = world.players.get(&target).is_some_and(|player| player.ghost_mode);
    let Some(position) = position_of(world, target) else {
        return;
    };
    if healed <= 0 {
        return;
    }
    show_health(world, target);
    if hidden {
        return;
    }
    if hit.critical {
        show_effect_of(world, position, EFFECT_CRITICAL, attacker);
    }
    crate::game::analyzers::healed(world, attacker, healed);

    let amount = if healed == 1 { "1 hitpoint.".into() } else { format!("{healed} hitpoints.") };
    let target_name = name_of(world, target);
    let healer = name_of(world, attacker);
    for viewer in spectators(world, position) {
        let (kind, text) = if viewer == attacker && attacker != target {
            (MESSAGE_HEALED, format!("You heal {target_name} for {amount}"))
        } else if viewer == target {
            let text = match attacker {
                NOBODY => format!("You were healed for {amount}"),
                id if id == target => format!("You heal yourself for {amount}"),
                _ => format!("You were healed by {healer} for {amount}"),
            };
            (MESSAGE_HEALED, text)
        } else {
            let text = match attacker {
                NOBODY => format!("{} was healed for {amount}", capitalized(&target_name)),
                id if id == target => {
                    let own = pronouns(world, target).1;
                    format!("{} healed {own} for {amount}", capitalized(&healer))
                }
                _ => format!("{} healed {target_name} for {amount}", capitalized(&healer)),
            };
            (MESSAGE_HEALED_OTHERS, text)
        };
        let mut packet = OutputMessage::new();
        send::send_text_message_healed(
            &mut packet,
            kind,
            &text,
            &position,
            healed as u32,
            COLOR_PASTELRED,
        );
        send_raw(world, viewer, &packet);
    }
}

fn send_raw(world: &GameWorld, player_id: CreatureId, packet: &OutputMessage) {
    world.send_to_player(
        player_id,
        WorldToPlayerMessage::RawMessage { data: packet.to_raw() },
    );
}

/// C++ `applyWheelOfDestinyHealing` and `applyImproveMonkHealing`.
fn wheel_healing(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    hit.primary += percent_of(hit.primary, f64::from(hit.healing_multiplier));
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let wheel = &player.wheel;
    hit.primary += wheel.get_stat(WheelStat::Healing);
    let battle = hit.is_spell() && wheel.has_conviction_perk(WheelConvictionPerk::BattleHealing as usize);
    if battle {
        let factor = if player.has_real_shield() { 1.30 } else { 1.10 };
        hit.primary = (f64::from(hit.primary) * factor).round() as i32;
    }
    let echo = hit.primary * hit.healing_link / 100;
    if echo > 0 {
        change_target_health(world, attacker, attacker, &mut Hit::healing(echo));
    }
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let wheel = &player.wheel;
    if wheel.get_revelation_perk(WheelRevelationPerk::BlessingOfTheGrove as usize) > 0 {
        let left = world.creatures.get(&target).map_or(100, |c| i32::from(c.health_percent()));
        let bonus = wheel.check_blessing_grove_healing(attacker == target, left);
        hit.primary += percent_of(hit.primary, bonus);
        if hit.origin == CombatOrigin::Spell {
            let chance = player.total_skill(SKILL_CRIT_CHANCE);
            if chance != 0 && uniform_random(1, 100) * 100 <= chance {
                let extra = f64::from(player.total_skill(SKILL_CRIT_DAMAGE));
                hit.primary = scaled(hit.primary, 1.0 + extra / 10_000.0);
                hit.critical = true;
            }
        }
    }
    if wheel.has_conviction_perk(WheelConvictionPerk::Sanctuary as usize) {
        let mut factor = f64::from(player.sanctuary_factor());
        if attacker != target && are_adjacent(world, attacker, target) {
            factor *= 1.10;
        }
        hit.primary = (f64::from(hit.primary) * factor).round() as i32;
    }
    // Virtue of Sustain.
    if player.virtue == 3 && !hit.instant_spell.is_empty() {
        hit.primary = scaled(hit.primary, if player.combat.serene { 1.70 } else { 1.35 });
    }
    if player.combat.monk_aura & (1 << VOCATION_DRUID) != 0 && hit.is_spell() {
        hit.primary = scaled(hit.primary, 1.12);
    }
}

fn are_adjacent(world: &GameWorld, a: CreatureId, b: CreatureId) -> bool {
    match (position_of(world, a), position_of(world, b)) {
        (Some(a), Some(b)) => adjacent(a, b),
        _ => false,
    }
}

fn hurt(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) -> bool {
    wheel_damage(world, attacker, target, hit);
    perfect_shot(world, attacker, target, hit);
    crate::lua::combat_events::on_drain_health(world, target, attacker, hit);
    if hit.origin != CombatOrigin::None {
        creature_modifiers(world, attacker, target, hit);
    }
    if hit.total() == 0 {
        return true;
    }
    let Some(position) = position_of(world, target) else {
        return false;
    };
    if hazard(world, attacker, target, hit) {
        hazard_dodged(world, attacker, target, position);
        return true;
    }
    if hit.fatal {
        show_effect_of(world, position, EFFECT_FATAL, attacker);
    } else if hit.critical {
        show_effect_of(world, position, EFFECT_CRITICAL, attacker);
    }
    if !hit.extension && defensive_charms(world, attacker, target, hit.total()) {
        return true;
    }
    if hit.primary_type != CombatType::UndefinedDamage && mana_shield(world, attacker, target, hit) {
        return true;
    }
    if hit.total() == 0 {
        return true;
    }
    if world.players.contains_key(&attacker) && world.players.contains_key(&target) {
        let factor = pvp_factor(world, attacker, target);
        hit.primary = (f64::from(hit.primary) * factor).round() as i32;
        hit.secondary = (f64::from(hit.secondary) * factor).round() as i32;
    }
    let Some(health) = world.creatures.get(&target).map(|creature| creature.health) else {
        return false;
    };
    let mut damage = health.min(hit.total());
    if damage == 0 {
        return true;
    }
    if damage >= health {
        let killer = if attacker == NOBODY { target } else { attacker };
        if !death::may_die(world, killer, target, damage) {
            return false;
        }
        if let Some(left) = survive(world, target, hit.total()) {
            damage = left;
        }
    }
    let Some(health) = world.creatures.get(&target).map(|creature| creature.health) else {
        return false;
    };
    hit.primary = hit.primary.min(health);
    hit.secondary = hit.secondary.min(health - hit.primary);

    let tick = world.tick_count;
    let damage = damage.min(health);
    if let Some(creature) = world.creatures.get_mut(&target) {
        creature.drain_health(None, damage, tick);
    }
    change_health(world, target, 0);
    if attacker != NOBODY {
        death::record_damage(world, attacker, target, damage);
    }

    if world.monsters.contains_key(&target) {
        // The C++ counts the second part here and with the texts.
        crate::game::analyzers::show_dealt(world, attacker, hit.secondary_type, hit.secondary);
    }
    show_health(world, target);
    show_damage(world, attacker, target, position, hit, damage);
    if world.players.contains_key(&attacker) && !hit.extension && hit.origin != CombatOrigin::Condition {
        offensive_charms(world, attacker, target);
        life_leech(world, attacker, target, hit, damage);
        mana_leech(world, attacker, target, hit, damage);
    }
    true
}

/// C++ `applyWheelOfDestinyEffectsToDamage`.
fn wheel_damage(world: &GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    if hit.total() == 0 {
        return;
    }
    if hit.damage_multiplier > 0 {
        hit.scale(1.0 + f64::from(hit.damage_multiplier) / 100.0);
    }
    if hit.damage_reduction > 0 {
        hit.primary -= hit.primary * hit.damage_reduction / 100;
        hit.secondary -= hit.secondary * hit.damage_reduction / 100;
    }
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let wheel = &player.wheel;
    let mut flat = wheel.get_stat(WheelStat::Damage);
    let left = world.creatures.get(&target).map_or(100, |c| i32::from(c.health_percent()));
    let own = attacker == target;
    let percent = match hit.instant_spell.as_str() {
        "Ice Burst" | "Terra Burst" => wheel.check_twin_burst(own, left),
        "Executioner's Throw" => wheel.check_executioners_throw(own, left),
        "Divine Grenade" => wheel.check_divine_grenade(own),
        _ => 0,
    };
    let add = |hit: &mut Hit, value: i32| {
        hit.primary += value;
        if hit.secondary != 0 {
            hit.secondary += value;
        }
    };
    add(hit, flat);
    hit.primary += percent_of(hit.primary, f64::from(percent));
    hit.secondary += percent_of(hit.secondary, f64::from(percent));
    flat = i32::from(wheel.get_revelation_perk(WheelRevelationPerk::Ascetic as usize).min(3))
        * i32::from(player.mantra_total());
    add(hit, flat);
    if wheel.has_conviction_perk(WheelConvictionPerk::Sanctuary as usize) {
        let mut factor = f64::from(player.sanctuary_factor());
        if !own && are_adjacent(world, attacker, target) {
            factor *= 1.10;
        }
        hit.primary = (f64::from(hit.primary) * factor).round() as i32;
        hit.secondary = (f64::from(hit.secondary) * factor).round() as i32;
    }
}

fn perfect_shot(world: &GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    if hit.extension
        || hit.origin != CombatOrigin::Ranged
        || attack_target(world, attacker) != Some(target)
    {
        return;
    }
    let (Some(player), Some(from), Some(to)) =
        (world.players.get(&attacker), position_of(world, attacker), position_of(world, target))
    else {
        return;
    };
    if from.z != to.z {
        return;
    }
    let (x, y) = (from.x.abs_diff(to.x) as u8, from.y.abs_diff(to.y) as u8);
    let mut bonus = player.perfect_shot_damage(x);
    if x != y {
        bonus += player.perfect_shot_damage(y);
    }
    if bonus != 0 {
        hit.primary += bonus;
        hit.add_label("perfect shot");
    }
}

/// Buffs, Combat Mastery and the monk auras.
fn creature_modifiers(world: &GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    let Some(victim) = world.creatures.get(&target) else {
        return;
    };
    if let Some(source) = world.creatures.get(&attacker) {
        hit.scale(f64::from(source.get_buff(BUFF_DAMAGE_DEALT)) / 100.0);
    }
    hit.scale(f64::from(victim.get_buff(BUFF_DAMAGE_RECEIVED)) / 100.0);

    let attacking = world.players.get(&attacker);
    let defending = world.players.get(&target);
    if let Some(player) = attacking {
        let bonus =
            player.wheel.combat_mastery_percent(victim.health, victim.health_max, player.wields_two_handed());
        hit.scale(1.0 + f64::from(bonus) / 100.0);
    }
    if let Some(player) = defending {
        let less = player
            .wheel
            .combat_mastery_percent(victim.health, victim.health_max, player.has_real_shield())
            .min(50);
        hit.scale(1.0 - f64::from(less) / 100.0);
        if player.combat.monk_aura & (1 << VOCATION_KNIGHT) != 0 {
            hit.scale(0.97);
        }
        if hit.origin == CombatOrigin::Melee && player.base_vocation() == VOCATION_MONK {
            let shrines = crate::game::stance_system::monk_shrines(player);
            hit.scale(1.0 - f64::from((shrines * 2).min(20)) / 100.0);
        }
    }
    if let Some(player) = attacking {
        let aura = player.combat.monk_aura;
        let weapon = matches!(hit.origin, CombatOrigin::Melee | CombatOrigin::Ranged);
        let paladin = aura & (1 << VOCATION_PALADIN) != 0 && weapon;
        let sorcerer = aura & (1 << VOCATION_SORCERER) != 0 && hit.origin == CombatOrigin::Spell;
        if paladin || sorcerer {
            hit.scale(1.06);
        }
    }
}

// ── Hazard ───────────────────────────────────────────────────────────────────

/// Lowest hazard level of the party, which is the one that counts.
fn hazard_points(world: &GameWorld, player: &Player) -> i32 {
    let own = i32::from(player.hazard_system_points());
    let party = player.party_id.and_then(|id| world.parties.get(&id));
    party
        .into_iter()
        .flat_map(|party| &party.members)
        .filter_map(|id| world.players.get(id))
        .map(|member| i32::from(member.hazard_system_points()))
        .fold(own, i32::min)
}

/// Hazard rules on the hit. Returns whether the monster dodged it.
fn hazard(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) -> bool {
    let rate = |key: &str| crate::config::get_integer(key) as i32;
    if hit.primary == 0 || !crate::config::get_boolean("toogleHazardSystem") {
        return false;
    }
    let add = |hit: &mut Hit, rate: i32| {
        let extra = |value: i32| (f64::from(value) * f64::from(rate) / 10_000.0).ceil() as i32;
        hit.primary += extra(hit.primary);
        hit.secondary += extra(hit.secondary);
    };

    if let (Some(player), Some(monster)) = (world.players.get(&attacker), world.monsters.get(&target)) {
        let points = hazard_points(world, player);
        if !monster.hazard || points == 0 {
            return false;
        }
        if monster.hazard_dodge
            && normal_random(1, 10_000) <= points * rate("hazardDodgeMultiplier")
        {
            return true;
        }
        let less = points * rate("hazardDefenseMultiplier");
        if monster.hazard_defense_boost && less != 0 {
            hit.label = format!("(hazard -{}%)", f64::from(less) / 100.0);
            add(hit, -less);
        }
        return false;
    }

    let (Some(player), Some(monster)) = (world.players.get(&target), world.monsters.get(&attacker))
    else {
        return false;
    };
    let points = hazard_points(world, player);
    if !monster.hazard || points == 0 {
        return false;
    }
    let (criticals, boosts) = (monster.hazard_crit, monster.hazard_damage_boost);
    let ready = player.combat.last_hazard_critical_ms
        + crate::config::get_integer("hazardCriticalInterval")
        <= now_ms();
    if criticals && ready && !hit.critical && normal_random(1, 10_000) <= rate("hazardCriticalChance") {
        hit.critical = true;
        hit.extension = true;
        hit.label = "(Hazard)".into();
        add(hit, 5000 + (points - 1) * rate("hazardCriticalMultiplier"));
        if let Some(player) = world.players.get_mut(&target) {
            player.combat.last_hazard_critical_ms = now_ms();
        }
    }
    let more = points * rate("hazardDamageMultiplier");
    if boosts && more != 0 {
        hit.extension = true;
        hit.label = if hit.critical {
            format!("(Hazard +{}% critical)", f64::from(more) / 100.0)
        } else {
            format!("(Hazard +{}%)", f64::from(more) / 100.0)
        };
        add(hit, more);
    }
    false
}

fn hazard_dodged(world: &GameWorld, attacker: CreatureId, target: CreatureId, position: Position) {
    let monster = capitalized(&name_of(world, target));
    for viewer in spectators(world, position) {
        let text = if viewer == attacker {
            send_text(world, viewer, MESSAGE_FAILURE, format!("{monster} has dodged your attack."));
            format!("{monster} has dodged your attack. (Hazard)")
        } else {
            format!("{monster} has dodged an attack by {}. (Hazard)", name_of(world, attacker))
        };
        send_text(world, viewer, MESSAGE_DAMAGE_OTHERS, text);
    }
    show_effect_of(world, position, EFFECT_DODGE, attacker);
}

// ── Mana shield and surviving ────────────────────────────────────────────────

/// Mana that takes the damage first. Returns whether scripts cancelled the hit.
fn mana_shield(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) -> bool {
    let ring = world
        .players
        .get(&target)
        .is_some_and(|player| player.total_abilities.mana_shield);
    let Some(creature) = world.creatures.get_mut(&target) else {
        return true;
    };
    let spell = creature.has_active_condition(ConditionType::ManaShield);
    if !spell && !ring {
        return false;
    }
    // The spell pays 1 mana per point out of its capacity, the ring pays 2.
    let capacity = if spell { creature.mana_shield as i32 } else { 0 };
    let cost = if capacity == 0 { 2 } else { 1 };
    let mut absorbed = (creature.mana / cost).min(hit.total());
    let mut ended = false;
    if capacity > 0 {
        if capacity > absorbed {
            creature.mana_shield -= absorbed as u32;
        } else {
            absorbed = capacity;
            creature.mana_shield = 0;
            ended = true;
        }
    }
    if ended {
        world.remove_condition(target, ConditionType::ManaShield);
    }
    if absorbed == 0 {
        return false;
    }
    if hit.origin != CombatOrigin::None
        && crate::lua::combat_events::on_mana_change(world, target, attacker, hit)
    {
        if hit.total() == 0 {
            return true;
        }
        let mana = world.creatures.get(&target).map_or(0, |creature| creature.mana);
        absorbed = (mana / cost).min(hit.total());
    }
    let spent = absorbed * cost;
    change_mana(world, target, -spent);
    let empty = world.creatures.get(&target).is_some_and(|creature| creature.mana == 0);
    if empty && !ended && capacity > 0 {
        world.remove_condition(target, ConditionType::ManaShield);
    }

    let Some(position) = position_of(world, target) else {
        return true;
    };
    show_effect_of(world, position, EFFECT_LOSEENERGY, attacker);
    show_mana_loss(world, attacker, target, position, hit, spent);
    send_target_stats_if_player(world, target, true);

    let first = absorbed.min(hit.primary);
    for (kind, amount) in [(hit.primary_type, first), (hit.secondary_type, absorbed - first)] {
        if amount > 0 {
            crate::game::analyzers::damage(world, attacker, target, kind, amount);
        }
    }
    hit.primary -= first;
    hit.secondary = (hit.secondary - (absorbed - first)).max(0);
    false
}

/// Gift of Life and Mana Buffer: damage that still applies when the player
/// survives a lethal hit, `None` when nothing saves them.
fn survive(world: &mut GameWorld, target: CreatureId, damage: i32) -> Option<i32> {
    let health = world.creatures.get(&target)?.health;
    let player = world.players.get_mut(&target)?;
    if player.wheel.has_gift_of_life(now_ms()) {
        let percent = player.wheel.get_gift_of_life_value() as i32;
        let overkill = (i64::from(damage - health) * 100 / i64::from(player.health_max.max(1))) as i32;
        if overkill <= percent {
            let life = player.wheel.trigger_gift_of_life(player.health_max, now_ms());
            let mana = (i64::from(player.mana_max) * i64::from(percent) / 100) as i32;
            world.send_gift_of_life_cooldown(target);
            gift_of_life(world, target, life, mana);
        }
    }
    let health = world.creatures.get(&target)?.health;
    if damage < health {
        return Some(damage);
    }
    let tick = world.tick_count;
    crate::game::stance_system::pay_mana_buffer(world, target, damage - health + 1, tick)
        .then(|| (health - 1).max(0))
}

fn gift_of_life(world: &mut GameWorld, target: CreatureId, life: i32, mana: i32) {
    const COOLDOWN_CUT_MS: u64 = 60_000;
    send_text(
        world,
        target,
        MESSAGE_ADVANCE,
        "That was close! Fortunately, your were saved by the Gift of Life.".into(),
    );
    if let Some(position) = position_of(world, target) {
        show_effect(world, position, EFFECT_WATER_DROP);
    }
    change_target_health(world, target, target, &mut Hit::healing(life));
    gain_mana(world, target, target, mana);
    world.reduce_spell_cooldowns(target, COOLDOWN_CUT_MS);
}

fn pvp_factor(world: &GameWorld, attacker: CreatureId, target: CreatureId) -> f64 {
    let (Some(from), Some(to)) = (world.players.get(&attacker), world.players.get(&target)) else {
        return 1.0;
    };
    let vocation = |player: &Player| crate::io::xml::get_vocation(player.vocation as u16);
    let received = vocation(to).map_or(1.0, |vocation| vocation.pvp_damage_received_multiplier);
    let dealt = vocation(from).map_or(1.0, |vocation| vocation.pvp_damage_dealt_multiplier);
    received * dealt * level_factor(from.level, to.level)
}

/// Weaker targets take more damage and stronger ones less.
fn level_factor(attacker: u32, target: u32) -> f64 {
    let limit = crate::config::get_unsigned("pvpMaxLevelDifference") as u32;
    let difference = f64::from(attacker.abs_diff(target).min(limit));
    if target < attacker {
        1.0 + difference * crate::config::get_float("pvpRateDamageTakenPerLevel") / 100.0
    } else {
        1.0 - difference * crate::config::get_float("pvpRateDamageReductionPerLevel") / 100.0
    }
}

// ── Showing it ───────────────────────────────────────────────────────────────

/// Colour of the number, effect and blood of a damage type.
pub fn type_info(world: &GameWorld, target: CreatureId, kind: CombatType) -> (u8, u16, Option<u8>) {
    const FLUID_BLOOD: u8 = 5;
    const FLUID_SLIME: u8 = 6;
    const FLUID_INK: u8 = 18;
    const FLUID_CHOCOLATE: u8 = 20;
    const FLUID_CANDY: u8 = 19;
    match kind {
        CombatType::PhysicalDamage => {
            let race = monster_type(world, target).map_or(RaceType::Blood, |monster| monster.race);
            match race {
                RaceType::Venom => (COLOR_LIGHTGREEN, EFFECT_HITBYPOISON, Some(FLUID_SLIME)),
                RaceType::Blood => (COLOR_RED, EFFECT_DRAWBLOOD, Some(FLUID_BLOOD)),
                RaceType::Chocolate => (COLOR_LIGHTGREY, EFFECT_CACAO, Some(FLUID_CHOCOLATE)),
                RaceType::Candy => (COLOR_DARKRED, EFFECT_SIURP, Some(FLUID_CANDY)),
                RaceType::Ink => (COLOR_LIGHTGREY, EFFECT_HITAREA, Some(FLUID_INK)),
                RaceType::Undead => (COLOR_LIGHTGREY, EFFECT_HITAREA, None),
                RaceType::Fire => (COLOR_ORANGE, EFFECT_DRAWBLOOD, None),
                RaceType::Energy => (COLOR_PURPLE, EFFECT_ENERGYHIT, None),
                RaceType::None => (COLOR_NONE, 0, None),
            }
        }
        CombatType::EnergyDamage => (COLOR_PURPLE, EFFECT_ENERGYHIT, None),
        CombatType::EarthDamage => (COLOR_LIGHTGREEN, EFFECT_GREEN_RINGS, None),
        CombatType::DrownDamage => (COLOR_LIGHTBLUE, EFFECT_LOSEENERGY, None),
        CombatType::FireDamage => (COLOR_ORANGE, EFFECT_HITBYFIRE, None),
        CombatType::IceDamage => (COLOR_SKYBLUE, EFFECT_ICEATTACK, None),
        CombatType::HolyDamage => (COLOR_YELLOW, EFFECT_HOLYDAMAGE, None),
        CombatType::DeathDamage => (COLOR_DARKRED, EFFECT_SMALLCLOUDS, None),
        CombatType::LifeDrain => (COLOR_RED, EFFECT_MAGIC_RED, None),
        CombatType::AgonyDamage => (COLOR_DARKBROWN, EFFECT_AGONY, None),
        CombatType::NeutralDamage => (COLOR_NEUTRAL, EFFECT_REDSMOKE, None),
        _ => (COLOR_NONE, 0, None),
    }
}

fn show_damage(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    position: Position,
    hit: &Hit,
    damage: i32,
) {
    let mut colors = [COLOR_NONE; 2];
    let parts = [(hit.primary_type, hit.primary), (hit.secondary_type, hit.secondary)];
    for (color, (kind, value)) in colors.iter_mut().zip(parts) {
        if value > 0 {
            let (own, effect, fluid) = type_info(world, target, kind);
            *color = own;
            show_effect_of(world, position, effect, attacker);
            let protected =
                || world.map.read().get_tile(&position).is_some_and(|tile| tile.flags.protection_zone);
            if let Some(fluid) = fluid.filter(|_| !protected()) {
                world.drop_splash(position, SMALL_SPLASH, fluid);
            }
        }
    }
    if colors == [COLOR_NONE; 2] {
        return;
    }
    for (kind, value) in parts {
        crate::game::analyzers::damage(world, attacker, target, kind, value);
    }

    let amount = if damage == 1 { "1 hitpoint".into() } else { format!("{damage} hitpoints") };
    let label = if hit.extension { format!(" {}", hit.label) } else { String::new() };
    let critical = if hit.critical { "critical " } else { "" };
    let article = if hit.critical { "a" } else { "an" };
    let victim = capitalized(&name_of(world, target));
    let source = name_of(world, attacker);
    for viewer in spectators(world, position) {
        let (kind, text) = if viewer == attacker && attacker != target {
            let mut text = format!("{victim} loses {amount} due to your {}attack.", if hit.critical { "critical " } else { " " });
            text.push_str(critical_charm_label(world, attacker, target, hit));
            text.push_str(&label);
            if hit.fatal {
                text.push_str(onslaught_label(world, attacker));
            }
            (MESSAGE_DAMAGE_DEALT, text)
        } else if viewer == target {
            (MESSAGE_DAMAGE_RECEIVED, received_text(world, attacker, target, hit, &amount) + &label)
        } else {
            let cause = match attacker {
                NOBODY => String::new(),
                id if id == target => {
                    format!(" due to {} own {critical}attack", pronouns(world, target).0)
                }
                _ => format!(" due to {article} {critical}attack by {source}"),
            };
            (MESSAGE_DAMAGE_OTHERS, format!("{victim} loses {amount}{cause}.{label}"))
        };
        send_damage_text(world, viewer, kind, &text, position, parts.map(|part| part.1), colors);
    }
}

fn received_text(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    hit: &Hit,
    amount: &str,
) -> String {
    let soul_pit = hit.critical
        && world
            .monsters
            .get(&attacker)
            .is_some_and(|monster| monster.soul_pit && monster.forge_stack == 40);
    let (article, critical) = if hit.critical && !soul_pit { ("a", "critical ") } else { ("an", "") };
    let mut text = match attacker {
        NOBODY => format!("You lose {amount}."),
        id if id == target => format!("You lose {amount} due to your own {critical}attack."),
        _ => {
            let source = name_of(world, attacker);
            format!("You lose {amount} due to {article} {critical}attack by {source}.")
        }
    };
    if soul_pit {
        text.push_str(" (Soulpit Crit)");
    }
    text
}

fn critical_charm_label(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    hit: &Hit,
) -> &'static str {
    let race = race_id(world, target);
    let Some(player) = world.players.get(&attacker).filter(|_| hit.critical) else {
        return "";
    };
    if player.bestiary.has_charm_on(CharmType::LowBlow, race) {
        " (low blow charm)"
    } else if player.bestiary.has_charm_on(CharmType::SavageBlow, race) {
        " (savage blow charm)"
    } else {
        ""
    }
}

fn onslaught_label(world: &GameWorld, attacker: CreatureId) -> &'static str {
    const FEET: u8 = 8;
    let amplified = world
        .players
        .get(&attacker)
        .and_then(|player| player.get_inventory_item(FEET))
        .is_some_and(|boots| boots.tier > 0);
    if amplified {
        " (Amplified Onslaught)"
    } else {
        " (Onslaught)"
    }
}

fn send_damage_text(
    world: &GameWorld,
    viewer: CreatureId,
    kind: u8,
    text: &str,
    position: Position,
    values: [i32; 2],
    colors: [u8; 2],
) {
    let mut packet = OutputMessage::new();
    send::send_text_message_damage(
        &mut packet,
        kind,
        text,
        &position,
        values[0].max(0) as u32,
        colors[0],
        values[1].max(0) as u32,
        colors[1],
    );
    send_raw(world, viewer, &packet);
}

/// Text and blue number of mana lost to an attack.
fn show_mana_loss(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    position: Position,
    hit: &Hit,
    amount: i32,
) {
    let attack = if hit.critical { "critical attack" } else { "attack" };
    let victim = capitalized(&name_of(world, target));
    let source = name_of(world, attacker);
    for viewer in spectators(world, position) {
        let (kind, text) = if viewer == attacker && attacker != target {
            let label = if hit.label.is_empty() { String::new() } else { format!(" ({})", hit.label) };
            (MESSAGE_DAMAGE_DEALT, format!("{victim} loses {amount} mana due to your {attack}.{label}"))
        } else if viewer == target {
            let text = match attacker {
                NOBODY => format!("You lose {amount} mana."),
                id if id == target => format!("You lose {amount} mana due to your own {attack}."),
                _ => format!("You lose {amount} mana due to an {attack} by {source}."),
            };
            (MESSAGE_DAMAGE_RECEIVED, text)
        } else {
            let cause = match attacker {
                NOBODY => String::new(),
                id if id == target => format!(" due to {} own attack", pronouns(world, target).0),
                _ => format!(" due to an {attack} by {source}"),
            };
            (MESSAGE_DAMAGE_OTHERS, format!("{victim} loses {amount} mana{cause}."))
        };
        send_damage_text(world, viewer, kind, &text, position, [amount, 0], [COLOR_BLUE, COLOR_NONE]);
    }
}

// ── Charms ───────────────────────────────────────────────────────────────────

/// Slow a creature to a standstill, or speed a player up, for ten seconds.
fn charm_speed(world: &mut GameWorld, id: CreatureId, kind: ConditionType) {
    const TEN_SECONDS: u32 = 200;
    let (a, b) = if kind == ConditionType::Haste { (2.5, 40.0) } else { (-1.0, 0.0) };
    let formula = SpeedFormula { min_a: a, min_b: b, max_a: a, max_b: b };
    let condition = Condition::new(kind, TEN_SECONDS)
        .with_condition_id(COMBAT_ID)
        .with_effect(Effect::Speed(formula));
    world.add_condition(id, condition);
}

/// Charms of a player that a monster hits. Returns whether the hit was dodged.
fn defensive_charms(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, damage: i32) -> bool {
    let race = race_id(world, attacker);
    let Some(player) = world.players.get(&target).filter(|_| race != 0) else {
        return false;
    };
    let (major, minor) = player.bestiary.charms_for_race(race);
    let ready = |charm: Option<&'static CharmDef>, kinds: &[CharmType]| {
        charm.filter(|charm| {
            kinds.contains(&charm.charm_type)
                && player.bestiary.charm_chance(charm.charm_type) >= f64::from(uniform_random(1, 100))
        })
    };
    let major = ready(major, &[CharmType::Parry, CharmType::Dodge]);
    let minor = ready(minor, &[CharmType::Adrenaline, CharmType::Numb]);

    if let Some(charm) = major {
        announce(world, target, charm);
        if charm.charm_type == CharmType::Dodge {
            if let Some(position) = position_of(world, target) {
                show_effect(world, position, charm.effect);
            }
            return true;
        }
        let mut parry = Hit::new(CombatType::NeutralDamage, damage, CombatOrigin::None);
        parry.extension = true;
        parry.label = "(parry charm)".into();
        deliver(world, target, attacker, parry);
    }
    if let Some(charm) = minor {
        announce(world, target, charm);
        match charm.charm_type {
            CharmType::Adrenaline => charm_speed(world, target, ConditionType::Haste),
            _ => charm_speed(world, attacker, ConditionType::Paralyze),
        }
    }
    false
}

fn announce(world: &GameWorld, player_id: CreatureId, charm: &CharmDef) {
    if !charm.cancel_message.is_empty() {
        send_text(world, player_id, MESSAGE_FAILURE, charm.cancel_message.into());
    }
}

/// Offensive charms of a player that hit a monster, only on the marked target.
fn offensive_charms(world: &mut GameWorld, attacker: CreatureId, target: CreatureId) {
    use crate::creatures::player::bestiary::CharmCategory;
    let race = race_id(world, target);
    if race == 0 || attack_target(world, attacker).is_some_and(|marked| marked != target) {
        return;
    }
    let modifier = world
        .creatures
        .get(&attacker)
        .map_or(0.0, |creature| f64::from(creature.get_charm_chance_modifier()));
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let (major, minor) = player.bestiary.charms_for_race(race);
    let ready: Vec<&'static CharmDef> = [major, minor]
        .into_iter()
        .flatten()
        .filter(|charm| charm.category == CharmCategory::Offensive)
        .filter(|charm| {
            let extra = if charm.charm_type == CharmType::Cripple { 0.0 } else { modifier };
            let chance = player.bestiary.charm_chance(charm.charm_type) + extra;
            chance > f64::from(uniform_random(1, 100))
        })
        .collect();
    for charm in ready {
        offensive_charm(world, attacker, target, charm);
    }
}

fn offensive_charm(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, charm: &CharmDef) {
    let (Some(player), Some(creature)) = (world.players.get(&attacker), world.creatures.get(&target))
    else {
        return;
    };
    let share = |value: i32, percent: f64| (f64::from(value) * percent / 100.0).ceil() as i32;
    let level = player.level as i32;
    let health = creature.health_max;
    let position = creature.position;
    let value = match charm.charm_type {
        CharmType::Cripple => {
            charm_speed(world, target, ConditionType::Paralyze);
            announce(world, attacker, charm);
            return;
        }
        CharmType::CarnageMajor => {
            if creature.health <= 0 {
                carnage(world, attacker, position, share(health, charm.percent).min(level * 6), charm);
                announce(world, attacker, charm);
            }
            return;
        }
        CharmType::Overpower => share(health, 8.0).min(share(player.health_max, charm.percent)),
        CharmType::Overflux => share(health, 8.0).min(share(player.mana_max, charm.percent)),
        _ => share(health, charm.percent).min(level * 2),
    };
    let kind = charm.damage_type;
    announce(world, attacker, charm);
    charm_damage(world, attacker, target, charm, kind, value);
}

fn charm_damage(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    charm: &CharmDef,
    kind: CombatType,
    value: i32,
) {
    let mut hit = Hit::new(kind, value, CombatOrigin::None);
    hit.extension = true;
    if charm.log_message {
        hit.label = format!("({} charm)", charm.name.to_lowercase());
    }
    if let Some(position) = position_of(world, target) {
        show_effect(world, position, charm.effect);
    }
    deliver(world, attacker, target, hit);
}

/// The monster bursts and hurts the ones on its four sides.
fn carnage(world: &mut GameWorld, attacker: CreatureId, from: Position, value: i32, charm: &CharmDef) {
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        let position = Position::new(
            (i32::from(from.x) + dx) as u16,
            (i32::from(from.y) + dy) as u16,
            from.z,
        );
        let exists = world.map.read().get_tile(&position).is_some();
        if !exists {
            continue;
        }
        show_effect(world, position, EFFECT_DRAWBLOOD);
        let monster = world
            .spatial
            .get_in_range(&position, 0, 0)
            .into_iter()
            .find(|id| world.monsters.contains_key(id) && position_of(world, *id) == Some(position));
        if let Some(monster) = monster {
            charm_damage(world, attacker, monster, charm, charm.damage_type, value);
        }
    }
}

// ── Leech ────────────────────────────────────────────────────────────────────

/// C++ `Game::calculateLeechAmount`: an area hit steals less from each target.
fn leech_amount(damage: i32, skill: i32, affected: usize) -> i32 {
    let affected = affected.max(1) as f64;
    let stolen = f64::from(damage) * (f64::from(skill) / 10_000.0) * (0.1 * affected + 0.9) / affected;
    (stolen.round() as i32).clamp(0, damage.max(0))
}

fn life_leech(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &Hit, damage: i32) {
    let race = race_id(world, target);
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let chance = player.total_skill(SKILL_LIFE_LEECH_CHANCE) + hit.life_leech_chance;
    if player.health >= player.health_max || normal_random(0, 100) >= chance {
        return;
    }
    let mut skill = player.total_skill(SKILL_LIFE_LEECH) + hit.life_leech;
    if player.bestiary.has_charm_on(CharmType::VoidsBane, race) {
        skill += player.bestiary.charm_chance(CharmType::VoidsBane) as i32;
    }
    let mut amount = leech_amount(damage, skill, hit.affected);
    let talisman = player.bounty_talisman_bonus(race, TALISMAN_LIFE_LEECH);
    amount += (f64::from(damage) * f64::from(talisman) / 10_000.0).ceil() as i32;
    if amount > 0 {
        let heal = Hit::new(CombatType::Healing, amount, CombatOrigin::Spell);
        health_hit(world, NOBODY, attacker, heal);
    }
}

fn mana_leech(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &Hit, damage: i32) {
    let race = race_id(world, target);
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let chance = player.total_skill(SKILL_MANA_LEECH_CHANCE) + hit.mana_leech_chance;
    if player.mana >= player.mana_max || normal_random(0, 100) >= chance {
        return;
    }
    let mut skill = player.total_skill(SKILL_MANA_LEECH) + hit.mana_leech;
    if player.bestiary.has_charm_on(CharmType::Carnage, race) {
        skill += percent_of(skill, player.bestiary.charm_chance(CharmType::Carnage));
    }
    gain_mana(world, NOBODY, attacker, leech_amount(damage, skill, hit.affected));
}

// ── Mana ─────────────────────────────────────────────────────────────────────

fn mana_hit(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, mut hit: Hit) {
    if hit.gives_mana {
        gain_mana(world, attacker, target, hit.primary);
        after_hit(world, attacker, target, &hit, false);
        return;
    }
    let protected = world
        .creatures
        .get(&target)
        .is_some_and(|creature| creature.is_player() && creature.skull != Skull::Black);
    if world.players.contains_key(&attacker) && protected {
        hit.primary /= 2;
    }
    if drain_mana(world, attacker, target, &mut hit) {
        after_hit(world, attacker, target, &hit, false);
    }
}

/// Mana given to a creature (positive side of C++ `Game::combatChangeMana`).
pub fn gain_mana(world: &mut GameWorld, source: CreatureId, target: CreatureId, amount: i32) {
    if crate::game::combat_validation::is_black_skull_against_innocent(world, source, target) {
        return;
    }
    let gained = if amount > 0 { change_mana(world, target, amount) } else { 0 };
    if gained <= 0 {
        return;
    }
    send_target_stats_if_player(world, target, true);
    let Some(position) = position_of(world, target) else {
        return;
    };
    let name = name_of(world, target);
    let giver = name_of(world, source);
    for viewer in spectators(world, position) {
        let (kind, text) = if viewer == source && source != target {
            (MESSAGE_HEALED, format!("You restored {name} for {gained} mana."))
        } else if viewer == target {
            let text = match source {
                NOBODY => format!("You were restored for {gained} mana."),
                id if id == target => format!("You restore yourself for {gained} mana."),
                _ => format!("You were restored by {giver} for {gained} mana."),
            };
            (MESSAGE_HEALED, text)
        } else {
            let text = match source {
                NOBODY => format!("{} was restored for {gained} mana.", capitalized(&name)),
                id if id == target => {
                    let own = pronouns(world, target).1;
                    format!("{} restored {own} for {gained} mana.", capitalized(&giver))
                }
                _ => format!("{} restored {name} for {gained} mana.", capitalized(&giver)),
            };
            (MESSAGE_HEALED_OTHERS, text)
        };
        let mut packet = OutputMessage::new();
        send::send_text_message_healed(&mut packet, kind, &text, &position, gained as u32, COLOR_BLUE);
        send_raw(world, viewer, &packet);
    }
}

/// Negative side of C++ `Game::combatChangeMana`.
fn drain_mana(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) -> bool {
    let Some((position, attackable)) = world
        .creatures
        .get(&target)
        .map(|creature| (creature.position, creature.is_attackable()))
    else {
        return false;
    };
    if !attackable {
        show_effect_of(world, position, EFFECT_POFF, attacker);
        return false;
    }
    if crate::game::combat_validation::is_black_skull_against_innocent(world, attacker, target) {
        return false;
    }
    if void_inversion(world, attacker, target) {
        gain_mana(world, NOBODY, target, hit.primary);
        return true;
    }
    let (left, block) = defend(
        world,
        attacker,
        target,
        CombatType::ManaDrain,
        hit.primary,
        hit.blocked_by_shield,
        hit.blocked_by_armor,
        false,
    );
    hit.primary = left;
    let mana = world.creatures.get(&target).map_or(0, |creature| creature.mana);
    let mut loss = mana.min(left);
    if loss > 0
        && hit.origin != CombatOrigin::None
        && crate::lua::combat_events::on_mana_change(world, target, attacker, hit)
    {
        hit.origin = CombatOrigin::None;
        let mana = world.creatures.get(&target).map_or(0, |creature| creature.mana);
        loss = mana.min(hit.primary);
    }
    if block == Block::Armor && loss == 0 {
        show_effect_of(world, position, EFFECT_POFF, attacker);
        return false;
    }
    if loss <= 0 {
        return true;
    }
    if !hit.extension && defensive_charms(world, attacker, target, loss) {
        return false;
    }
    change_mana(world, target, -loss);
    hit.primary = loss;
    show_mana_loss(world, attacker, target, position, hit, loss);
    crate::game::analyzers::damage(world, attacker, target, CombatType::ManaDrain, loss);
    send_target_stats_if_player(world, target, true);
    true
}

/// Void Inversion charm: mana drain of the monster fills the mana instead.
fn void_inversion(world: &GameWorld, attacker: CreatureId, target: CreatureId) -> bool {
    let race = race_id(world, attacker);
    world.players.get(&target).is_some_and(|player| {
        player.bestiary.has_charm_on(CharmType::VoidInversion, race)
            && player.bestiary.charm_chance(CharmType::VoidInversion) > f64::from(uniform_random(0, 100))
    })
}
