//! The hit a player makes with the weapon in the hands.
//!
//! Maps to C++ `Player::doAttacking` and `items/weapons/weapons.cpp`.

use std::rc::Rc;

use mlua::prelude::*;
use rand::seq::SliceRandom;

use crate::combat::area::CombatArea;
use crate::combat::{normal_random, uniform_random};
use crate::config::{get_boolean, get_float, get_unsigned};
use crate::creatures::player::combat_state::{
    Block, FLAG_IGNORE_WEAPON_CHECK, FLAG_INFINITE_SOUL, FLAG_NOT_GAIN_MANA, FLAG_NOT_GAIN_SKILL,
};
use crate::creatures::player::stats::{attack_of, WeaponPlace};
use crate::creatures::player::Player;
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::game::cast::{self, Aim, Cast, Chain, ChainLimits, CombatSpec, Factors, Formula};
use crate::game::combat_validation::can_do_combat_creature;
use crate::game::condition_system::ConditionType;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit::{self, Hit};
use crate::game::rates;
use crate::game::stance_system::send_packet;
use crate::items::item::Item;
use crate::items::item_script::{scripted_weapon, ItemScript, WeaponAction};
use crate::items::item_type::{get_item_type, ItemType};
use crate::lua::event_dispatch::make_player_ref_pub;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const SWORD: u8 = ItemType::WEAPON_SWORD;
const CLUB: u8 = ItemType::WEAPON_CLUB;
const AXE: u8 = ItemType::WEAPON_AXE;
const DISTANCE: u8 = ItemType::WEAPON_DISTANCE;
const WAND: u8 = ItemType::WEAPON_WAND;
const AMMO: u8 = ItemType::WEAPON_AMMO;
const MISSILE: u8 = Player::WEAPON_MISSILE;
const FIST: u8 = Player::WEAPON_FIST;

const SKILL_FIST: usize = 0;
const SKILL_CLUB: usize = 1;
const SKILL_SWORD: usize = 2;
const SKILL_AXE: usize = 3;
const SKILL_DISTANCE: usize = 4;

const FIST_ATTACK: i32 = 7;
const AMMO_BOLT: u8 = 1;
const AMMO_ARROW: u8 = 2;

mod sound {
    pub const FIST: u16 = 1;
    pub const SWORD: u16 = 3;
    pub const CLUB: u16 = 4;
    pub const AXE: u16 = 5;
    pub const BOW: u16 = 6;
    pub const CROSSBOW: u16 = 7;
    pub const THROW: u16 = 8;
    pub const MAGIC: u16 = 9;
    pub const MISS: u16 = 12;
    pub const BOW_SHOT: u16 = 13;
    pub const CROSSBOW_SHOT: u16 = 14;
    pub const THROW_SHOT: u16 = 15;
    pub const WAND_SHOT: u16 = 17;
    pub const BURST_ARROW: u16 = 18;
    pub const DIAMOND_ARROW: u16 = 19;
}

// ── The weapon ───────────────────────────────────────────────────────────────

/// Item that hits, with what `items.xml` and the scripts say about it.
struct Weapon {
    place: WeaponPlace,
    item_id: u16,
    kind: u8,
    script: ItemScript,
    /// A Lua script makes the hit.
    scripted: bool,
    attack: i32,
    element: CombatType,
    element_attack: i32,
    shoot_type: u8,
    hit_chance: i32,
    /// `None` when the item does not say.
    max_hit_chance: Option<u32>,
    ammo_type: u8,
    swing: u8,
}

impl Weapon {
    /// `None` for items that are not registered as a weapon.
    fn of(item: &Item, place: WeaponPlace) -> Option<Self> {
        let kind = get_item_type(item.type_id)?;
        let own = scripted_weapon(item.type_id);
        let script = match &own {
            Some(weapon) => weapon.script.clone(),
            None => kind.script.as_deref().filter(|script| script.is_weapon)?.clone(),
        };
        let own = own.as_deref();
        let bond = kind.abilities.as_deref();
        let is_wand = own.map_or(kind.weapon_type, |weapon| weapon.weapon_type) == WAND;
        Some(Self {
            place,
            item_id: item.type_id,
            kind: own.map_or(kind.weapon_type, |weapon| weapon.weapon_type),
            scripted: own.is_some(),
            attack: own.and_then(|weapon| weapon.attack).unwrap_or_else(|| attack_of(item, kind)),
            element: if is_wand {
                script.wand_element.unwrap_or(CombatType::None)
            } else {
                bond.map_or(CombatType::None, |abilities| abilities.element_type)
            },
            element_attack: bond
                .filter(|_| !is_wand)
                .map_or(0, |abilities| i32::from(abilities.element_damage).max(0)),
            shoot_type: own.and_then(|weapon| weapon.shoot_type).unwrap_or(kind.shoot_type),
            hit_chance: i32::from(own.and_then(|w| w.hit_chance).unwrap_or(kind.hit_chance)),
            max_hit_chance: Some(own.and_then(|w| w.max_hit_chance).unwrap_or(kind.max_hit_chance))
                .filter(|chance| *chance > 0)
                .map(u32::from),
            ammo_type: kind.ammo_type,
            swing: kind.melee_swing,
            script,
        })
    }

    fn hitting(player: &Player) -> Option<Self> {
        let place = player.hitting_place()?;
        Self::of(player.item_in(place)?, place)
    }

    fn is_melee(&self) -> bool {
        matches!(self.kind, SWORD | CLUB | AXE | FIST)
    }

    fn is_distance(&self) -> bool {
        matches!(self.kind, DISTANCE | AMMO | MISSILE)
    }

    /// Highest hit against a creature nobody knows (C++ `getWeaponDamage` with
    /// `maxDamage`).
    fn highest(&self, player: &Player) -> i32 {
        if self.kind == WAND {
            self.script.to_damage
        } else if self.is_distance() {
            distance_range(player, self).1
        } else {
            melee_range(player, self).1
        }
    }

    /// Damage of one hit, before its weakness for a low level.
    fn roll(&self, player: &Player, against_player: bool) -> i32 {
        if self.kind == WAND {
            return normal_random(self.script.from_damage, self.script.to_damage);
        }
        if self.is_melee() {
            let (min, max) = melee_range(player, self);
            return normal_random(min, max);
        }
        let (mut min, mut max) = distance_range(player, self);
        let mixed = self.kind == AMMO && self.element_attack != 0;
        match (against_player, mixed) {
            (true, true) => min /= 4,
            (true, false) => min /= 2,
            (false, true) => {
                min /= 2;
                max /= 2;
            }
            (false, false) => {}
        }
        // C++ drops the fraction of the vocation multiplier.
        normal_random(min, max * vocation(player, |vocation| vocation.dist_damage_multiplier) as i32)
    }

    /// Elemental part a spell adds to the hit of the weapon.
    fn roll_element(&self, player: &Player, target: Option<bool>) -> i32 {
        if self.kind == WAND || self.element == CombatType::None {
            return 0;
        }
        let mut min = player.level as i32 / 5;
        if self.is_melee() {
            let skill = player.weapon_skill_total();
            let max =
                max_damage(player.level, skill, self.element_attack, player.attack_factor(), true);
            let multiplier = vocation(player, |vocation| vocation.melee_damage_multiplier);
            return normal_random(min, (f64::from(max) * multiplier) as i32);
        }
        let attack = self.element_attack
            + if self.kind == AMMO { self.attack + bow_attack(player) } else { 0 };
        let skill = player.total_skill(SKILL_DISTANCE);
        let max = max_damage(player.level, skill, attack, player.attack_factor(), false) / 2;
        match target {
            Some(true) => min /= 4,
            Some(false) => min /= 2,
            None => {}
        }
        let multiplier = vocation(player, |vocation| vocation.dist_damage_multiplier);
        normal_random(min, (f64::from(max) * multiplier) as i32)
    }
}

fn vocation(player: &Player, value: impl Fn(&crate::io::xml::VocationData) -> f64) -> f64 {
    crate::io::xml::get_vocation(player.vocation as u16).map_or(1.0, value)
}

/// C++ `Weapons::getMaxWeaponDamage`.
fn max_damage(level: u32, skill: i32, attack: i32, factor: f32, melee: bool) -> i32 {
    if melee && attack <= 0 {
        return 0;
    }
    let share = if melee { 0.085 } else { 0.09 };
    let base = share * f64::from(factor) * f64::from(attack) * f64::from(skill);
    (base + f64::from(level / 5)).round() as i32
}

/// Highest melee hit of a monster (C++ `Weapons::getMaxMeleeDamage`).
pub fn monster_melee_damage(skill: i32, attack: i32) -> i32 {
    (f64::from(skill) * f64::from(attack) * 0.05 + f64::from(attack) * 0.5).ceil() as i32
}

fn melee_range(player: &Player, weapon: &Weapon) -> (i32, i32) {
    let physical = weapon.attack.max(0) + i32::from(player.weapon_perks.attack);
    let attack = physical + weapon.element_attack;
    let max =
        max_damage(player.level, player.weapon_skill_total(), attack, player.attack_factor(), true);
    let multiplier = vocation(player, |vocation| vocation.melee_damage_multiplier);
    let min = if physical > 0 { player.level as i32 / 5 } else { 0 };
    (min, (f64::from(max) * multiplier) as i32)
}

fn distance_range(player: &Player, weapon: &Weapon) -> (i32, i32) {
    let mut attack = weapon.attack + i32::from(player.weapon_perks.attack);
    if weapon.kind == AMMO {
        attack += weapon.element_attack + bow_attack(player);
    }
    let skill = player.total_skill(SKILL_DISTANCE);
    let max = max_damage(player.level, skill, attack, player.attack_factor(), false);
    (player.level as i32 / 5, max)
}

fn bow_attack(player: &Player) -> i32 {
    player
        .held_weapon()
        .and_then(|bow| Some(attack_of(bow, get_item_type(bow.type_id)?)))
        .unwrap_or(0)
}

/// Distance effect of the weapon in the hands, for spells thrown with it.
pub fn shot_of(player: &Player) -> u16 {
    const WHIRLWIND_SWORD: u16 = 25;
    const WHIRLWIND_AXE: u16 = 26;
    const WHIRLWIND_CLUB: u16 = 27;
    let held = player.held_weapon().and_then(|item| get_item_type(item.type_id));
    match held.map(|kind| kind.weapon_type) {
        Some(AXE) => WHIRLWIND_AXE,
        Some(SWORD) => WHIRLWIND_SWORD,
        Some(CLUB) => WHIRLWIND_CLUB,
        Some(DISTANCE | MISSILE) => {
            let ammunition = player.hitting_weapon().and_then(|item| get_item_type(item.type_id));
            let own = held.map_or(0, |kind| kind.shoot_type);
            ammunition.map(|kind| kind.shoot_type).filter(|shot| *shot != 0).unwrap_or(own).into()
        }
        _ => 0,
    }
}

// ── What spells take from the weapon ─────────────────────────────────────────

/// Values the skill formula of a script gets (C++ `calculateSkillFormula`).
pub struct SkillFormula {
    pub skill: i32,
    pub attack: i32,
    pub factor: f32,
    pub element_attack: Option<i32>,
}

pub fn skill_formula(
    world: &mut GameWorld,
    caster: CreatureId,
    hit: &mut Hit,
    use_charges: bool,
) -> SkillFormula {
    let none = SkillFormula { skill: 0, attack: FIST_ATTACK, factor: 0.0, element_attack: None };
    let Some(player) = world.players.get(&caster) else {
        return none;
    };
    let Some(weapon) = Weapon::hitting(player) else {
        return none;
    };
    let element_attack =
        (weapon.element != CombatType::None).then_some(weapon.element_attack);
    let bow = if weapon.kind == AMMO { bow_attack(player) } else { 0 };
    let formula = SkillFormula {
        skill: player.weapon_skill_total(),
        attack: weapon.attack + bow + element_attack.unwrap_or(0),
        factor: player.attack_factor(),
        element_attack,
    };
    hit.secondary_type = weapon.element;
    if use_charges {
        spend_charge(world, caster, weapon.place);
    }
    formula
}

/// Highest hit of the weapon for `COMBAT_FORMULA_SKILL`; the elemental part
/// goes straight to the hit. `None` without a weapon.
pub fn spell_damage(
    world: &mut GameWorld,
    caster: CreatureId,
    target: Option<CreatureId>,
    hit: &mut Hit,
    use_charges: bool,
) -> Option<i32> {
    let target = target.map(|target| world.players.contains_key(&target));
    let player = world.players.get(&caster)?;
    let weapon = Weapon::hitting(player)?;
    let highest = weapon.highest(player);
    hit.secondary_type = weapon.element;
    hit.secondary = weapon.roll_element(player, target);
    if use_charges {
        spend_charge(world, caster, weapon.place);
    }
    Some(highest)
}

// ── The attack ───────────────────────────────────────────────────────────────

/// Hit the target when it is time to (C++ `Player::doAttacking`).
pub fn attack(world: &mut GameWorld, id: CreatureId, target: CreatureId) {
    let now = world.tick_count;
    let (Some(player), Some(creature)) = (world.players.get(&id), world.creatures.get(&id)) else {
        return;
    };
    let interval = u64::from(player.get_attack_speed().div_ceil(50));
    if now < creature.last_attack_tick.saturating_add(interval)
        || creature.has_active_condition(ConditionType::Pacified)
    {
        return;
    }
    let weapon = Weapon::hitting(player);
    let hit = match &weapon {
        Some(weapon) => {
            let waits = weapon.is_distance() && !get_boolean("classicAttackSpeed");
            if waits && player.next_action_time > now {
                return;
            }
            use_weapon(world, id, weapon, target)
        }
        None if holds_distance_weapon(player) => return,
        None => use_fists(world, id, target),
    };
    if hit {
        crate::game::push::interrupt(world, id);
        if let Some(creature) = world.creatures.get_mut(&id) {
            creature.last_attack_tick = now;
        }
        if let Some(player) = world.players.get_mut(&id) {
            player.combat.last_aggressive_ms = crate::creatures::player::combat_state::now_ms();
        }
        cast::process_script_casts(world);
    }
}

fn holds_distance_weapon(player: &Player) -> bool {
    player
        .get_inventory_item(Player::SLOT_LEFT)
        .and_then(|item| get_item_type(item.type_id))
        .is_some_and(|kind| kind.weapon_type == DISTANCE)
}

fn position_of(world: &GameWorld, id: CreatureId) -> Option<Position> {
    world.creatures.get(&id).map(|creature| creature.position)
}

fn within(a: Position, b: Position, range: u16) -> bool {
    a.z == b.z && a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= range
}

fn use_fists(world: &mut GameWorld, id: CreatureId, target: CreatureId) -> bool {
    let (Some(from), Some(to)) = (position_of(world, id), position_of(world, target)) else {
        return false;
    };
    let Some(player) = world.players.get(&id).filter(|_| within(from, to, 1)) else {
        return false;
    };
    let max = max_damage(
        player.level,
        player.total_skill(SKILL_FIST),
        FIST_ATTACK,
        player.attack_factor(),
        true,
    );
    let mut hit = Hit::new(CombatType::PhysicalDamage, normal_random(0, max), CombatOrigin::Melee);
    hit.blocked_by_armor = true;
    hit.blocked_by_shield = true;
    show_swing(world, id, target, FIST);
    if can_do_combat_creature(world, id, target, true).is_ok() {
        hit::strike(world, id, target, hit);
        cast::play_sounds(world, id, to, 0, sound::FIST);
    }
    let trains = world.players.get(&id).is_some_and(|player| {
        player.combat.trains_skill && !player.has_flag(FLAG_NOT_GAIN_SKILL)
    });
    if trains {
        world.add_skill_tries(id, SKILL_FIST, 1);
    }
    true
}

/// Percentage of the damage the player may deal with the weapon, zero when it
/// cannot be used now (C++ `Weapon::playerWeaponCheck`).
fn usable(player: &Player, script: &ItemScript) -> i32 {
    if player.has_flag(FLAG_IGNORE_WEAPON_CHECK) {
        return 100;
    }
    let lacks = i64::from(player.mana) < i64::from(mana_cost(player, script))
        || i64::from(player.health) < i64::from(health_cost(player, script))
        || i64::from(player.soul) < i64::from(script.soul)
        || (script.premium && !player.is_premium())
        || !script.accepts_vocation(player.vocation_name());
    if lacks {
        return 0;
    }
    let mut percent = 100;
    for short in
        [player.level < script.level, player.total_magic_level() < script.magic_level]
    {
        if short {
            percent = if script.unproperly { percent / 2 } else { 0 };
        }
    }
    percent
}

fn mana_cost(player: &Player, script: &ItemScript) -> u32 {
    if script.mana != 0 {
        return script.mana;
    }
    player.mana_max.max(0) as u32 * script.mana_percent / 100
}

fn health_cost(player: &Player, script: &ItemScript) -> u32 {
    if script.health != 0 {
        return script.health;
    }
    player.health_max.max(0) as u32 * script.health_percent / 100
}

fn use_weapon(world: &mut GameWorld, id: CreatureId, weapon: &Weapon, target: CreatureId) -> bool {
    let (Some(from), Some(to)) = (position_of(world, id), position_of(world, target)) else {
        return false;
    };
    let Some(player) = world.players.get(&id) else {
        return false;
    };
    // Range and requirements are those of the bow, not of the arrow.
    let held = player.held_weapon();
    let range = held.map_or(1, |item| {
        let scripted = scripted_weapon(item.type_id).and_then(|weapon| weapon.shoot_range);
        scripted.unwrap_or_else(|| get_item_type(item.type_id).map_or(1, |kind| kind.shoot_range))
    });
    let reach = u16::from(range.max(1)) + u16::from(player.weapon_perks.attack_range);
    if !within(from, to, reach) {
        return false;
    }
    let bow = held.filter(|_| weapon.kind == AMMO).and_then(|item| Weapon::of(item, weapon.place));
    let percent = usable(player, bow.as_ref().map_or(&weapon.script, |bow| &bow.script));
    if percent == 0 {
        return false;
    }
    if weapon.is_melee() {
        cleave(world, id, weapon, from, to, percent);
    } else if weapon.is_distance() {
        let chance = hit_chance(player, weapon, from, to);
        if chance < uniform_random(1, 100) {
            miss(world, id, weapon, from, to);
            return true;
        }
    }
    hit_target(world, id, weapon, target, percent, None);
    true
}

/// Hit whoever is at the sides of the target.
fn cleave(
    world: &mut GameWorld,
    id: CreatureId,
    weapon: &Weapon,
    from: Position,
    to: Position,
    percent: i32,
) {
    let Some(player) = world.players.get(&id) else {
        return;
    };
    let share = i32::from(player.total_abilities.cleave_percent);
    if share <= 0 || from == to {
        return;
    }
    let secure = player.secure_mode;
    for side in sides_of(from, to) {
        let ids = world.positions.get(&(side.x, side.y, side.z)).cloned().unwrap_or_default();
        for other in ids {
            let alive = world.creatures.get(&other).is_some_and(|creature| creature.is_alive());
            let fair = world.monsters.contains_key(&other)
                || (world.players.contains_key(&other) && !secure);
            if alive && fair {
                hit_target(world, id, weapon, other, percent, Some(share));
            }
        }
    }
}

/// The two tiles beside the target that the attacker also reaches.
fn sides_of(from: Position, to: Position) -> [Position; 2] {
    let moved = |dx: i32, dy: i32| {
        let axis = |value: u16, by: i32| (i32::from(value) + by).clamp(0, i32::from(u16::MAX)) as u16;
        Position { x: axis(to.x, dx), y: axis(to.y, dy), z: to.z }
    };
    if to.x == from.x {
        return [moved(1, 0), moved(-1, 0)];
    }
    if to.y == from.y {
        return [moved(0, 1), moved(0, -1)];
    }
    let back = |own: u16, other: u16| if own > other { -1 } else { 1 };
    [moved(back(to.x, from.x), 0), moved(0, back(to.y, from.y))]
}

/// Chance of a distance weapon to hit, in percent.
fn hit_chance(player: &Player, weapon: &Weapon, from: Position, to: Position) -> i32 {
    let (dx, dy) = (from.x.abs_diff(to.x) as u8, from.y.abs_diff(to.y) as u8);
    let mut perfect = [player.perfect_shot_damage(dx), player.perfect_shot_damage(dy)];
    if weapon.kind == DISTANCE {
        // The quiver of a weapon that uses none does not help it.
        let quiver = player
            .get_inventory_item(Player::SLOT_RIGHT)
            .and_then(|item| get_item_type(item.type_id))
            .filter(|kind| kind.weapon_type != 0)
            .and_then(|kind| kind.abilities.as_deref());
        if let Some(quiver) = quiver {
            if quiver.perfect_shot_range == dx {
                perfect[0] -= quiver.perfect_shot_damage;
            } else if quiver.perfect_shot_range == dy {
                perfect[1] -= quiver.perfect_shot_damage;
            }
        }
    }
    let mut chance = if perfect != [0, 0] {
        100
    } else {
        let bow = held_hit_chance(player).filter(|_| weapon.kind == AMMO).unwrap_or(0);
        let own = if weapon.hit_chance != 0 {
            weapon.hit_chance
        } else {
            let limit = weapon.max_hit_chance.unwrap_or(if weapon.ammo_type != 0 { 90 } else { 75 });
            let skill = player.total_skill(SKILL_DISTANCE).max(0) as u32;
            chance_by_skill(limit, skill, dx.max(dy))
        };
        own + bow
    };
    if player.level < 20 {
        chance += 50;
    }
    let perk = player.weapon_perks.ranged_hit_chance;
    if perk > 0.0 {
        chance += (chance as f32 * perk).ceil() as i32;
    }
    chance
}

fn held_hit_chance(player: &Player) -> Option<i32> {
    get_item_type(player.held_weapon()?.type_id).map(|kind| i32::from(kind.hit_chance))
}

/// Chance by the skill and the distance. `limit` is 75 for thrown weapons, 90
/// for bows and 100 for the best ammunition; others are the chance itself.
fn chance_by_skill(limit: u32, skill: u32, distance: u8) -> i32 {
    /// Highest skill that counts, factor and constant, for distances 1 to 7.
    type Row = [(u32, f32, i32); 7];
    const THROWN: Row = [
        (74, 1.0, 1),
        (28, 2.40, 8),
        (45, 1.55, 6),
        (58, 1.25, 3),
        (74, 1.0, 1),
        (90, 0.80, 3),
        (104, 0.70, 2),
    ];
    const BOW: Row = [
        (74, 1.20, 1),
        (28, 3.20, 0),
        (45, 2.0, 0),
        (58, 1.55, 0),
        (74, 1.20, 1),
        (90, 1.0, 0),
        (90, 1.0, 0),
    ];
    const BEST: Row = [
        (73, 1.35, 1),
        (30, 3.20, 4),
        (48, 2.05, 2),
        (65, 1.50, 2),
        (73, 1.35, 1),
        (87, 1.20, -4),
        (90, 1.10, 1),
    ];
    let table = match limit {
        75 => THROWN,
        90 => BOW,
        100 => BEST,
        _ => return limit as i32,
    };
    let row = usize::from(distance).checked_sub(1).and_then(|index| table.get(index));
    row.map_or(0, |&(cap, factor, constant)| (skill.min(cap) as f32 * factor) as i32 + constant)
}

/// The shot lands beside the target.
fn miss(world: &mut GameWorld, id: CreatureId, weapon: &Weapon, from: Position, to: Position) {
    let mut landing = to;
    if !within(from, to, 1) {
        let mut around: Vec<Position> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
            .filter_map(|(dx, dy)| {
                Some(Position {
                    x: to.x.checked_add_signed(dx)?,
                    y: to.y.checked_add_signed(dy)?,
                    z: to.z,
                })
            })
            .collect();
        around.shuffle(&mut rand::thread_rng());
        let map = world.map.read();
        let free = around.into_iter().find(|position| {
            map.get_tile(position)
                .is_some_and(|tile| tile.ground.is_some() && !tile.flags.immovable_block_solid)
        });
        landing = free.unwrap_or(to);
    }
    if weapon.scripted && run_script(world, id, weapon, VariantTarget::Position(landing)) {
        cast::process_script_casts(world);
    } else {
        cast::show_shot(world, id, from, landing, weapon.shoot_type.into());
        hit::show_effect(world, landing, cast::EFFECT_POFF);
        cast::play_sounds(world, id, landing, sound::MISS, 0);
    }
    after_use(world, id, weapon, landing);
}

/// C++ `Weapon::internalUseWeapon`. `cleaved` is the share of the damage a
/// creature beside the target takes.
fn hit_target(
    world: &mut GameWorld,
    id: CreatureId,
    weapon: &Weapon,
    target: CreatureId,
    percent: i32,
    cleaved: Option<i32>,
) {
    let (Some(from), Some(to)) = (position_of(world, id), position_of(world, target)) else {
        return;
    };
    if let Some(sounds) = world.players.get(&id).map(|_| sounds_of(weapon)) {
        cast::play_sounds(world, id, from, sounds.0, sounds.1);
    }
    if cleaved.is_none() && weapon.is_melee() {
        let swing = if weapon.swing != 0 { weapon.swing } else { swing_of(weapon.kind) };
        show_swing(world, id, target, swing);
    }

    if weapon.scripted && has_script(world, weapon.item_id) {
        if cleaved.is_some() {
            return;
        }
        run_script(world, id, weapon, VariantTarget::Creature(target));
        cast::process_script_casts(world);
    } else {
        let Some(hit) = weapon_hit(world, id, weapon, target, percent, cleaved) else {
            return;
        };
        if can_do_combat_creature(world, id, target, true).is_ok() {
            cast::show_shot(world, id, from, to, weapon.shoot_type.into());
            hit::strike(world, id, target, hit);
        }
        if world.players.get(&id).is_some_and(uses_chain) {
            if let Some(spec) = chain_of(weapon) {
                let cast = Cast::new(world, id, Aim::Creature(target), Rc::new(spec));
                cast::queue_chain(world, &cast, target, true);
            }
        }
    }
    homing_missile(world, id, target);
    after_use(world, id, weapon, to);
}

/// Damage of the hit, shared between the two kinds of attack of the weapon.
fn weapon_hit(
    world: &GameWorld,
    id: CreatureId,
    weapon: &Weapon,
    target: CreatureId,
    percent: i32,
    cleaved: Option<i32>,
) -> Option<Hit> {
    let player = world.players.get(&id)?;
    let total = weapon.roll(player, world.players.contains_key(&target)) * percent / 100;
    let (kind, origin) = match weapon.kind {
        WAND => (weapon.element, CombatOrigin::Melee),
        _ if weapon.is_distance() => (CombatType::PhysicalDamage, CombatOrigin::Ranged),
        _ => (CombatType::PhysicalDamage, CombatOrigin::Melee),
    };
    let mut hit = Hit::new(kind, total, origin);
    hit.secondary_type = weapon.element;
    hit.blocked_by_armor = weapon.kind != WAND;
    hit.blocked_by_shield = weapon.is_melee();
    if weapon.element_attack > 0 {
        let physical = weapon.attack + i32::from(player.weapon_perks.attack);
        let whole = (physical + weapon.element_attack) as f32;
        hit.primary = (total as f32 * (physical as f32 / whole)) as i32;
        hit.secondary = (total as f32 * (weapon.element_attack as f32 / whole)) as i32;
    }
    if let Some(share) = cleaved {
        hit.extension = true;
        hit.label = "cleave damage".into();
        hit.primary = hit.primary * share / 100;
        hit.secondary = hit.secondary * share / 100;
    }
    Some(hit)
}

/// Weapon type of the swing; the fists when it has none.
fn swing_of(kind: u8) -> u8 {
    const BARE_HANDS: u8 = 4;
    match kind {
        SWORD | CLUB | AXE => kind,
        _ => BARE_HANDS,
    }
}

/// The client draws the swing towards the marked creature.
fn show_swing(world: &GameWorld, id: CreatureId, target: CreatureId, swing: u8) {
    const MARK_ATTACKED: u8 = 3;
    let swing = if swing == FIST { swing_of(FIST) } else { swing };
    send_packet(world, id, |msg| {
        send::send_creature_mark(msg, target, MARK_ATTACKED, Some(swing));
    });
}

/// Sounds of the hit and of the attack.
fn sounds_of(weapon: &Weapon) -> (u16, u16) {
    const SHOT_BURST_ARROW: u8 = 7;
    const SHOT_DIAMOND_ARROW: u8 = 57;
    let attack = match weapon.kind {
        SWORD => sound::SWORD,
        CLUB => sound::CLUB,
        AXE => sound::AXE,
        FIST => sound::FIST,
        WAND => sound::MAGIC,
        AMMO | DISTANCE => match weapon.ammo_type {
            AMMO_BOLT => sound::CROSSBOW,
            AMMO_ARROW => sound::BOW,
            _ => sound::THROW,
        },
        _ => 0,
    };
    let hit = match (weapon.kind, weapon.ammo_type) {
        (AMMO, AMMO_ARROW) if weapon.shoot_type == SHOT_BURST_ARROW => sound::BURST_ARROW,
        (AMMO, AMMO_ARROW) if weapon.shoot_type == SHOT_DIAMOND_ARROW => sound::DIAMOND_ARROW,
        (AMMO | DISTANCE, AMMO_BOLT) => sound::CROSSBOW_SHOT,
        (AMMO | DISTANCE, AMMO_ARROW) => sound::BOW_SHOT,
        (AMMO | DISTANCE, _) => sound::THROW_SHOT,
        (WAND, _) => sound::WAND_SHOT,
        _ => 0,
    };
    // The sound of the attack is the only one of a melee weapon.
    if hit == 0 {
        (attack, 0)
    } else {
        (hit, attack)
    }
}

// ── Scripts ──────────────────────────────────────────────────────────────────

enum VariantTarget {
    Creature(CreatureId),
    Position(Position),
}

fn script_of(world: &GameWorld, item_id: u16) -> Option<(Lua, LuaFunction)> {
    let lua = world.lua.as_ref()?.0.clone();
    let weapons: LuaTable = lua.globals().get(crate::lua::functions::weapon_functions::WEAPONS).ok()?;
    let weapon: LuaTable = weapons.get(item_id).ok()?;
    let function = weapon.raw_get("onUseWeapon").ok()?;
    Some((lua, function))
}

fn has_script(world: &GameWorld, item_id: u16) -> bool {
    script_of(world, item_id).is_some()
}

fn run_script(world: &GameWorld, id: CreatureId, weapon: &Weapon, target: VariantTarget) -> bool {
    use crate::game::spell_cast::{create_variant, SpellTarget};
    let Some((lua, function)) = script_of(world, weapon.item_id) else {
        return false;
    };
    let target = match target {
        VariantTarget::Creature(id) => SpellTarget::Creature(id),
        VariantTarget::Position(position) => SpellTarget::TargetPosition(position),
    };
    let result = create_variant(&lua, &target, None).and_then(|variant| {
        function.call::<LuaValue>((make_player_ref_pub(&lua, id), variant))
    });
    if let Err(e) = result {
        tracing::error!("weapon {} onUseWeapon Lua error: {e:?}", weapon.item_id);
    }
    true
}

// ── What a use costs ─────────────────────────────────────────────────────────

/// C++ `Weapon::onUsedWeapon`.
fn after_use(world: &mut GameWorld, id: CreatureId, weapon: &Weapon, landing: Position) {
    let Some(player) = world.players.get(&id) else {
        return;
    };
    let script = &weapon.script;
    if !player.has_flag(FLAG_NOT_GAIN_SKILL) {
        let trained = trained_skill(weapon, player);
        if let Some((skill, tries)) = trained {
            world.add_skill_tries(id, skill, tries);
        }
    }
    spend_costs(world, id, script);

    let Some(name) = get_item_type(weapon.item_id).map(|kind| kind.name.as_str()) else {
        return;
    };
    let kept = matches!(name, "arrow" | "bolt" | "spear")
        && !get_boolean("removeBeginningWeaponAmmunition");
    if !kept && script.break_chance != 0 && uniform_random(1, 100) <= i32::from(script.break_chance)
    {
        take_one(world, id, weapon.place);
        track_supply(world, id, weapon.item_id);
        return;
    }
    match script.action {
        WeaponAction::RemoveCount if !kept && get_boolean("removeWeaponAmmunition") => {
            take_one(world, id, weapon.place);
            track_supply(world, id, weapon.item_id);
        }
        WeaponAction::RemoveCharge if get_boolean("removeWeaponCharges") => {
            spend_charge(world, id, weapon.place);
        }
        WeaponAction::Move => {
            if take_one(world, id, weapon.place) {
                world.drop_created_item(landing, weapon.item_id);
            }
        }
        _ => {}
    }
}

/// Skill the hit trains, and how much.
fn trained_skill(weapon: &Weapon, player: &Player) -> Option<(usize, u64)> {
    let block = player.combat.last_block;
    let trains = player.combat.trains_skill;
    if weapon.is_distance() {
        let tries = match block {
            _ if !trains => 0,
            Block::None => 2,
            Block::Defense | Block::Armor => 1,
            Block::Immunity => 0,
        };
        return Some((SKILL_DISTANCE, tries));
    }
    let skill = match weapon.kind {
        SWORD => SKILL_SWORD,
        CLUB => SKILL_CLUB,
        AXE => SKILL_AXE,
        FIST => SKILL_FIST,
        _ => return None,
    };
    Some((skill, u64::from(trains && block != Block::Immunity)))
}

/// Wands and rods give the mana they ask for instead of spending it.
fn spend_costs(world: &mut GameWorld, id: CreatureId, script: &ItemScript) {
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    let (mana, health) = (mana_cost(player, script), health_cost(player, script));
    let soul = if player.has_flag(FLAG_INFINITE_SOUL) { 0 } else { script.soul };
    if mana == 0 && health == 0 && soul == 0 {
        return;
    }
    let trains = mana != 0 && !player.has_flag(FLAG_NOT_GAIN_MANA);
    if mana != 0 {
        player.mana = (player.mana + mana as i32).min(player.mana_max);
    }
    player.soul = player.soul.saturating_sub(soul);
    player.health -= health as i32;
    let left = player.health;
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.health = left;
    }
    if trains {
        rates::add_mana_spent(&mut *world, id, u64::from(mana));
    }
    hit::send_stats(world, id);
}

/// Change the item of a hit; `change` tells whether something is left of it.
fn change_item(
    world: &mut GameWorld,
    id: CreatureId,
    place: WeaponPlace,
    change: impl FnOnce(&mut Item) -> bool,
) -> bool {
    let Some(player) = world.players.get_mut(&id) else {
        return false;
    };
    let Some(slot) = player.inventory.get_mut(usize::from(place.slot)) else {
        return false;
    };
    let Some(worn) = slot.as_mut() else {
        return false;
    };
    match place.inside {
        Some(index) => {
            let Some(quiver) = worn.container.as_mut() else {
                return false;
            };
            let Some(item) = quiver.items.get_mut(index) else {
                return false;
            };
            if !change(item) {
                quiver.items.remove(index);
            }
            world.refresh_held_windows(id);
        }
        None => {
            if !change(worn) {
                *slot = None;
                player.recalculate_abilities();
            }
            let item = player.inventory[usize::from(place.slot)].clone();
            world.send_to_player(id, WorldToPlayerMessage::InventoryUpdate { slot: place.slot, item });
        }
    }
    true
}

fn take_one(world: &mut GameWorld, id: CreatureId, place: WeaponPlace) -> bool {
    change_item(world, id, place, |item| {
        item.count = item.count.saturating_sub(1);
        item.count > 0
    })
}

fn spend_charge(world: &mut GameWorld, id: CreatureId, place: WeaponPlace) {
    let charged = world
        .players
        .get(&id)
        .and_then(|player| player.item_in(place))
        .is_some_and(|item| item.charges > 0);
    if charged {
        change_item(world, id, place, |item| {
            item.charges -= 1;
            item.charges > 0
        });
    }
}

/// Count an item used in the hunt (C++ `updateSupplyTracker`).
pub fn track_supply(world: &mut GameWorld, id: CreatureId, item_id: u16) {
    if let Some(player) = world.players.get_mut(&id) {
        *player.supply_usage.entry(item_id).or_insert(0) += 1;
    }
    send_packet(world, id, |msg| send::send_update_supply_tracker(msg, item_id));
    crate::game::party_analyzer::note(world, id, crate::game::party_analyzer::Event::Supply(item_id));
}

// ── Extra hits ───────────────────────────────────────────────────────────────

/// Shot some weapon perks add to a hit.
fn homing_missile(world: &mut GameWorld, id: CreatureId, target: CreatureId) {
    let alive = world.creatures.get(&target).is_some_and(|creature| creature.is_alive());
    let shot = world.players.get(&id).filter(|_| alive).and_then(Player::roll_homing_missile);
    let (Some(shot), Some(from), Some(to)) =
        (shot, position_of(world, id), position_of(world, target))
    else {
        return;
    };
    cast::show_shot(world, id, from, to, shot.missile);
    hit::show_effect(world, to, shot.effect);
    let mut hit = Hit::new(shot.combat_type, shot.damage, CombatOrigin::Spell);
    hit::change_target_health(world, id, target, &mut hit);
    hit::finish_death(world, id, target);
}

/// Whether the hits of the player jump to other creatures.
fn uses_chain(player: &Player) -> bool {
    if !get_boolean("toggleChainSystem") {
        return false;
    }
    let vip_only = get_boolean("vipSystemEnabled") && get_boolean("chainSystemVipOnly");
    if vip_only && !player.is_vip() {
        return false;
    }
    crate::game::kv_store::scoped("player")
        .scoped(&player.id.to_string())
        .scoped("features")
        .get("chainSystem")
        == Some(crate::game::kv_store::KvValue::Bool(true))
}

/// C++ `Combat::setupChain`.
fn chain_of(weapon: &Weapon) -> Option<CombatSpec> {
    const EFFECT_HITAREA: u16 = 10;
    const EFFECT_SLASH: u16 = 216;
    const EFFECT_BLACK_BLOOD: u16 = 202;
    const SHOT_BY_WEAPON: u16 = 254;
    if weapon.script.chain_disabled {
        return None;
    }
    let mut spec = CombatSpec {
        kind: if weapon.kind == WAND { weapon.element } else { CombatType::PhysicalDamage },
        blocked_by_armor: weapon.kind != WAND,
        area: Some(CombatArea::circle(3)),
        chain: Some(Chain::Fixed(ChainLimits {
            targets: get_unsigned("combatChainTargets").min(u64::from(u8::MAX)) as u8,
            distance: 1,
            backtracking: true,
        })),
        ..CombatSpec::default()
    };
    if weapon.kind == WAND {
        let (effect, chain_effect) = match weapon.element {
            CombatType::DeathDamage => (18, EFFECT_BLACK_BLOOD),
            CombatType::EnergyDamage => (38, 179),
            CombatType::FireDamage => (37, 37),
            CombatType::IceDamage => (44, 44),
            CombatType::EarthDamage => (45, 21),
            _ => return Some(spec),
        };
        let max_a = get_float("combatChainSkillFormulaWandsAndRods");
        spec.formula = Formula::LevelMagic(Factors { max_a, ..Factors::default() });
        spec.effect = effect;
        spec.chain_effect = chain_effect;
        return Some(spec);
    }
    let (key, impact_sound, effect) = match weapon.kind {
        FIST => ("combatChainSkillFormulaFist", sound::FIST, EFFECT_HITAREA),
        SWORD => ("combatChainSkillFormulaSword", sound::SWORD, EFFECT_SLASH),
        CLUB => ("combatChainSkillFormulaClub", sound::CLUB, EFFECT_BLACK_BLOOD),
        AXE => ("combatChainSkillFormulaAxe", sound::AXE, 26),
        MISSILE => ("combatChainSkillFormulaMissile", sound::BOW, 31),
        _ => ("combatChainSkillFormulaDistance", sound::BOW, 31),
    };
    let max_a = weapon.script.chain_factor.unwrap_or_else(|| get_float(key));
    spec.formula = Formula::Skill(Factors { max_a, ..Factors::default() });
    spec.impact_sound = impact_sound;
    spec.effect = effect;
    if weapon.is_distance() {
        spec.distance_effect = SHOT_BY_WEAPON;
    }
    Some(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_hits_follow_the_formulas_of_the_cpp() {
        // 0.085 * 1.0 * 50 * 100 + 100 / 5
        assert_eq!(max_damage(100, 100, 50, 1.0, true), 445);
        // 0.09 * 1.0 * 50 * 100 + 100 / 5
        assert_eq!(max_damage(100, 100, 50, 1.0, false), 470);
        assert_eq!(max_damage(100, 100, 0, 1.0, true), 0, "no attack, no melee hit");
        // 40 * 30 * 0.05 + 30 * 0.5
        assert_eq!(monster_melee_damage(40, 30), 75);
    }
}
