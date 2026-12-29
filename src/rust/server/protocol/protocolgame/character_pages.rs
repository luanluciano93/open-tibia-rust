//! Pages of the character in the cyclopedia (0xDA) that show numbers.
//!
//! C++: the `sendCyclopediaCharacter*` family of `protocolgame.cpp`.

use std::collections::BTreeMap;

use crate::creatures::creature::Creature;
use crate::creatures::player::combat_state::{
    SKILL_CRIT_CHANCE, SKILL_CRIT_DAMAGE, SKILL_LIFE_LEECH, SKILL_MANA_LEECH,
};
use crate::creatures::player::stats::{AttackDetail, ShownAttack};
use crate::creatures::player::systems::badges::BADGES;
use crate::creatures::player::systems::titles::TITLES;
use crate::creatures::player::wheel::{WheelAvatarSkill, WheelMajor, WheelStat};
use crate::creatures::player::Player;
use crate::enums::combat::CombatType;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::OutputMessage;

use super::send::{
    add_double, food_seconds, get_level_percent, player_has_infinite_capacity, shown_stamina,
};
use super::skills::{cipbia_element, forge_chance, hundredths};

const NO_ERROR: u8 = 0;
const PRECISION: u8 = 4;

const BLESSINGS: [&str; 8] = [
    "Twist Of Fate",
    "The Wisdom Of Solitude",
    "The Spark Of The Phoenix",
    "The Fire Of The Suns",
    "The Spiritual Shielding",
    "The Embrace Of Tibia",
    "Hearth Of The Mountain",
    "Blood Of The Mountain",
];

/// How many there are of each item and tier.
pub type ItemCounts = BTreeMap<(u16, u8), u32>;

/// A line of the deaths page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentDeath {
    pub time: u32,
    pub cause: String,
}

/// A line of the kills page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentKill {
    pub time: u32,
    pub description: String,
    pub unjustified: bool,
}

/// What was bought in the store, for its page.
#[derive(Debug, Default)]
pub struct StoreSummary<'a> {
    pub daily_boost: u32,
    pub prey_cards: u8,
    pub instant_rewards: u8,
    pub hirelings: u8,
    pub hireling_skills: Vec<u8>,
    /// Item, name and amount.
    pub house_items: Vec<(u16, &'a str, u8)>,
}

fn double(msg: &mut OutputMessage, value: f64) {
    add_double(msg, value, PRECISION);
}

fn short(value: i32) -> u16 {
    value.clamp(0, i32::from(u16::MAX)) as u16
}

pub fn general_stats(msg: &mut OutputMessage, player: &Player, creature: &Creature) {
    let shown = |value: i32| value.clamp(0, i32::from(u16::MAX)) as u32;
    let endless = player_has_infinite_capacity(player);

    msg.write_u8(0xDA);
    msg.write_u8(1);
    msg.write_u8(NO_ERROR);
    msg.write_u64(player.experience);
    msg.write_u16(player.level as u16);
    msg.write_u16(get_level_percent(player));
    msg.write_u16(player.base_xp_gain);
    msg.write_u16(player.displayed_boost(player.grinding_xp_boost));
    msg.write_u16(player.displayed_boost(player.xpboost_value));
    msg.write_u16(player.stamina_xp_boost);
    msg.write_u16(player.xpboost_stamina);
    msg.write_u8((player.xpboost_stamina == 0).into()); // Can buy a boost.
    msg.write_u32(shown(creature.health));
    msg.write_u32(shown(player.get_max_health()));
    msg.write_u32(shown(creature.mana));
    msg.write_u32(shown(player.get_max_mana()));
    msg.write_u8(player.soul.min(255) as u8);
    msg.write_u16(shown_stamina(player));
    msg.write_u16(food_seconds(creature));
    msg.write_u16((player.offline_training_time / 60_000) as u16);
    msg.write_u16(creature.speed);
    msg.write_u16(creature.base_speed);
    msg.write_u32(player.total_capacity());
    msg.write_u32(player.max_capacity);
    msg.write_u32(if endless { 1_000_000 } else { player.get_free_capacity().max(0) as u32 });

    const SKILL_IDS: [u8; 7] = [11, 9, 8, 10, 7, 6, 13];
    msg.write_u8(SKILL_IDS.len() as u8 + 1);
    msg.write_u8(1);
    msg.write_u16(player.total_magic_level() as u16);
    msg.write_u16(player.magic_level as u16);
    msg.write_u16(player.loyalty_magic_level() as u16);
    msg.write_u16(hundredths(player.magic_level_percent));
    for (index, id) in SKILL_IDS.into_iter().enumerate() {
        let skill = &player.skills[index];
        msg.write_u8(id);
        msg.write_u16(short(player.total_skill(index)));
        msg.write_u16(skill.level);
        msg.write_u16(player.loyalty_skill(index));
        msg.write_u16(hundredths(skill.percent));
    }

    let elements: Vec<_> = CombatType::ALL
        .into_iter()
        .map(|element| (cipbia_element(element), player.element_magic_level(element)))
        .filter(|(_, level)| *level > 0)
        .collect();
    msg.write_u8(elements.len() as u8);
    for (element, level) in elements {
        msg.write_u8(element);
        msg.write_u16(short(level));
    }
}

/// Without a line there is no page either.
pub fn recent_deaths(msg: &mut OutputMessage, page: u16, pages: u16, deaths: &[RecentDeath]) {
    let (page, pages) = if deaths.is_empty() { (0, 0) } else { (page, pages) };
    msg.write_u8(0xDA);
    msg.write_u8(3);
    msg.write_u8(NO_ERROR);
    msg.write_u16(page);
    msg.write_u16(pages);
    msg.write_u16(deaths.len() as u16);
    for death in deaths {
        msg.write_u32(death.time);
        msg.write_string(&death.cause);
    }
}

pub fn recent_kills(msg: &mut OutputMessage, page: u16, pages: u16, kills: &[RecentKill]) {
    let (page, pages) = if kills.is_empty() { (0, 0) } else { (page, pages) };
    msg.write_u8(0xDA);
    msg.write_u8(4);
    msg.write_u8(NO_ERROR);
    msg.write_u16(page);
    msg.write_u16(pages);
    msg.write_u16(kills.len() as u16);
    for kill in kills {
        msg.write_u32(kill.time);
        msg.write_string(&kill.description);
        msg.write_u8(kill.unjustified.into());
    }
}

/// An unlocked achievement; only the secret ones go with their texts.
pub struct Unlocked<'a> {
    pub id: u16,
    pub time: u32,
    pub secret: bool,
    pub name: &'a str,
    pub description: &'a str,
    pub grade: u8,
}

pub fn achievements(msg: &mut OutputMessage, points: u16, unlocked: &[Unlocked<'_>]) {
    msg.write_u8(0xDA);
    msg.write_u8(5);
    msg.write_u8(NO_ERROR);
    msg.write_u16(points);
    msg.write_u16(unlocked.iter().filter(|achievement| achievement.secret).count() as u16);
    msg.write_u16(unlocked.len() as u16);
    for achievement in unlocked {
        msg.write_u16(achievement.id);
        msg.write_u32(achievement.time);
        msg.write_u8(achievement.secret.into());
        if achievement.secret {
            msg.write_string(achievement.name);
            msg.write_string(achievement.description);
            msg.write_u8(achievement.grade);
        }
    }
}

/// Counts of what is worn, in the store inbox, the stash, the depot and the
/// inbox, in this order.
pub fn item_summary(msg: &mut OutputMessage, places: [&ItemCounts; 5]) {
    msg.write_u8(0xDA);
    msg.write_u8(6);
    msg.write_u8(NO_ERROR);
    for items in places {
        msg.write_u16(items.len() as u16);
        for (&(id, tier), &count) in items {
            msg.write_u16(id);
            if get_item_type(id).is_some_and(|kind| kind.upgrade_classification > 0) {
                msg.write_u8(tier);
            }
            msg.write_u32(count);
        }
    }
}

pub fn store_summary(msg: &mut OutputMessage, player: &Player, bought: &StoreSummary<'_>) {
    msg.write_u8(0xDA);
    msg.write_u8(8);
    msg.write_u8(NO_ERROR);
    msg.write_u32(player.xpboost_stamina.into());
    msg.write_u32(bought.daily_boost);
    msg.write_u8(BLESSINGS.len() as u8);
    for (id, name) in (1..).zip(BLESSINGS) {
        msg.write_string(name);
        msg.write_u8(player.blessing_count(id));
    }
    msg.write_u8(player.prey.has_third().into());
    msg.write_u8(bought.prey_cards);
    msg.write_u8(0); // Permanent expansion of the weekly tasks.
    msg.write_u8(bought.instant_rewards);
    msg.write_u8(player.bestiary.charm_expansion.into());
    msg.write_u8(bought.hirelings);
    msg.write_u8(bought.hireling_skills.len() as u8);
    for skill in &bought.hireling_skills {
        msg.write_u8(*skill);
    }
    msg.write_u8(0); // Outfits of the hirelings.
    msg.write_u16(bought.house_items.len() as u16);
    for (id, name, amount) in &bought.house_items {
        msg.write_u16(*id);
        msg.write_string(name);
        msg.write_u8(*amount);
    }
}

/// The last badge first, as the C++ set gives them.
pub fn badges(msg: &mut OutputMessage, player: &Player) {
    let owned: Vec<_> = BADGES.iter().rev().filter(|badge| player.has_badge(badge.id)).collect();
    msg.write_u8(0xDA);
    msg.write_u8(10);
    msg.write_u8(NO_ERROR);
    msg.write_u8(1); // The account is shown.
    msg.write_u8(1); // Online.
    msg.write_u8(player.is_premium().into());
    msg.write_string(&player.progress.loyalty_title);
    msg.write_u8(owned.len() as u8);
    for badge in owned {
        msg.write_u32(badge.id.into());
        msg.write_string(badge.name);
    }
}

pub fn titles(msg: &mut OutputMessage, player: &Player) {
    msg.write_u8(0xDA);
    msg.write_u8(11);
    msg.write_u8(NO_ERROR);
    msg.write_u8(player.progress.current_title);
    msg.write_u8(TITLES.len() as u8);
    for title in TITLES.iter().rev() {
        msg.write_u8(title.id);
        msg.write_string(title.name_for(player.sex));
        msg.write_string(title.description);
        msg.write_u8(title.permanent.into());
        msg.write_u8(player.has_title(title.id).into());
    }
}

/// Where a bonus comes from (C++ `addCyclopediaSkills`).
fn skill_sources(msg: &mut OutputMessage, player: &Player, skill: usize) {
    const STRIKE_ENHANCEMENT: u16 = 36_724;
    let perks = &player.weapon_perks;
    let wheel = &player.wheel;
    let (flat, perk, from_wheel) = match skill {
        SKILL_CRIT_CHANCE => (500, perks.crit_chance, 0),
        SKILL_CRIT_DAMAGE => (
            1000,
            perks.crit_damage,
            wheel.get_stat(WheelStat::CriticalDamage)
                + wheel.major_if("Combat Mastery", WheelMajor::CriticalDmg2)
                + wheel.major_if("Ballistic Mastery", WheelMajor::CriticalDmg)
                + player.avatar_skill(WheelAvatarSkill::CriticalDamage),
        ),
        SKILL_LIFE_LEECH => (0, perks.life_leech, wheel.get_stat(WheelStat::LifeLeech)),
        _ => (0, perks.mana_leech, wheel.get_stat(WheelStat::ManaLeech)),
    };
    let critical = flat > 0;
    let boosted =
        skill == SKILL_CRIT_CHANCE && player.progress.concoction_active(STRIKE_ENHANCEMENT);
    let concoction = if boosted { 500 } else { 0 };
    let worn = player.get_inventory_item(Player::SLOT_LEFT).map_or(0, |item| {
        let own = get_item_type(item.type_id)
            .and_then(|kind| kind.abilities.as_ref())
            .map_or(0, |abilities| abilities.skills[skill]);
        own + i32::from(perk)
    });
    let total = player.total_skill(skill);

    let mut share = |value: i32| double(msg, f64::from(value) / 10_000.0);
    share(total);
    if critical {
        share(flat);
    }
    share(worn);
    share(total - concoction - flat - worn - from_wheel); // Imbuements.
    share(from_wheel);
    share(concoction);
}

fn attack_block(msg: &mut OutputMessage, player: &Player, flat: u16) {
    let ShownAttack { total, element, converted, converted_to, detail } = player.shown_attack();
    let weapon = detail.unwrap_or_default();
    let AttackDetail { equipment, skill_id, from_skill, from_mode, .. } = weapon;
    msg.write_u16(total);
    msg.write_u16(if detail.is_some() { flat } else { 0 });
    msg.write_u16(equipment);
    msg.write_u8(skill_id);
    msg.write_u16(from_skill);
    msg.write_u16(from_mode);
    msg.write_u8(element.map_or(0, cipbia_element));
    double(msg, converted);
    msg.write_u8(converted_to.map_or(0, cipbia_element));

    let accuracy =
        if weapon.distance { player.damage_accuracy(weapon.ammunition) } else { Vec::new() };
    msg.write_u8(accuracy.len() as u8);
    for (range, chance) in (1..).zip(accuracy) {
        msg.write_u8(range);
        double(msg, chance / 100.0);
    }
}

pub fn offence_stats(msg: &mut OutputMessage, player: &Player) {
    msg.write_u8(0xDA);
    msg.write_u8(13);
    msg.write_u8(NO_ERROR);
    for skill in [SKILL_CRIT_CHANCE, SKILL_CRIT_DAMAGE, SKILL_LIFE_LEECH, SKILL_MANA_LEECH] {
        skill_sources(msg, player, skill);
    }
    tier_sources(msg, player, Player::SLOT_LEFT);
    double(msg, 0.0);

    double(msg, f64::from(player.worn_sum(|abilities| abilities.cleave_percent.into())) / 100.0);
    for range in 1..=7 {
        msg.write_u16(player.perfect_shot_damage(range) as u16);
    }

    let flat = player.flat_damage_healing();
    msg.write_u16(flat);
    msg.write_u16(flat);
    msg.write_u16(0);
    attack_block(msg, player, flat);

    // Bonuses against kinds of creatures: Crystal has none to show.
    double(msg, 0.0);
    msg.write_u16(0);
    msg.write_u8(0);
    double(msg, 0.0);
    double(msg, 0.0);
    msg.write_u8(0);
    double(msg, 0.0);
    double(msg, 0.0);
    for _ in 0..4 {
        msg.write_u16(0);
    }
    for _ in 0..3 {
        msg.write_u8(0);
    }
    for _ in 0..3 {
        double(msg, 0.0);
    }
    msg.write_u8(0);
}

/// Chance of a tier: all of it, of the item alone and of the boots.
fn tier_sources(msg: &mut OutputMessage, player: &Player, slot: u8) {
    let total = forge_chance(player, slot, true);
    let own = forge_chance(player, slot, false);
    double(msg, total);
    double(msg, own);
    double(msg, total - own);
}

pub fn defence_stats(msg: &mut OutputMessage, player: &Player) {
    const ARMOR: u8 = 4;
    const SHIELDING: usize = 5;
    const SHIELDING_ID: u8 = 6;
    let wheel = &player.wheel;
    let dodge = f64::from(wheel.get_stat(WheelStat::Dodge)) / 10_000.0;
    let (worn, own) = (forge_chance(player, ARMOR, true), forge_chance(player, ARMOR, false));

    msg.write_u8(0xDA);
    msg.write_u8(14);
    msg.write_u8(NO_ERROR);
    double(msg, worn + dodge);
    double(msg, own);
    double(msg, worn - own);
    double(msg, 0.0);
    double(msg, dodge);

    let flat = player.worn_sum(|abilities| abilities.magic_shield_capacity_flat);
    let percent = player.worn_sum(|abilities| abilities.magic_shield_capacity_percent.into());
    msg.write_u32((flat * (1 + percent)) as u32);
    msg.write_u16(flat as u16);
    double(msg, f64::from(percent));

    msg.write_u16(player.physical_reflection());
    msg.write_u16(short(player.total_armor()));
    msg.write_u16(player.mantra_total());

    let shielding = player.total_skill(SHIELDING);
    let equipment = player.defense_equipment();
    msg.write_u16(player.shown_defense());
    msg.write_u16(equipment);
    msg.write_u8(SHIELDING_ID);
    msg.write_u16(short(shielding));
    msg.write_u16(wheel.major_if("Combat Mastery", WheelMajor::Defense) as u16);

    let factor = crate::io::xml::get_vocation(player.vocation as u16)
        .map_or(1.0, |vocation| vocation.mitigation_factor);
    double(msg, player.get_mitigation() / 100.0);
    double(msg, 0.0);
    double(msg, f64::from(equipment) / 10_000.0);
    double(msg, f64::from(shielding) * factor / 10_000.0);
    double(msg, wheel.get_mitigation_multiplier() / 100.0);

    let absorbs = player.absorbs();
    msg.write_u8(absorbs.len() as u8);
    for (element, absorbed) in absorbs {
        msg.write_u8(PRECISION);
        msg.write_u8(cipbia_element(element));
        double(msg, absorbed);
    }
}

pub fn misc_stats(msg: &mut OutputMessage, player: &Player) {
    const HEAD: u8 = 1;
    const LEGS: u8 = 7;
    const FEET: u8 = 8;
    let momentum = player.wheel.momentum;
    let (worn, own) = (forge_chance(player, HEAD, true), forge_chance(player, HEAD, false));

    msg.write_u8(0xDA);
    msg.write_u8(15);
    msg.write_u8(NO_ERROR);
    double(msg, worn + momentum);
    double(msg, own);
    double(msg, worn - own);
    double(msg, momentum);
    double(msg, 0.0);

    let (worn, own) = (forge_chance(player, LEGS, true), forge_chance(player, LEGS, false));
    double(msg, worn);
    // The C++ passes `false` as the precision instead of to the chance.
    add_double(msg, worn, 0);
    double(msg, worn - own);
    double(msg, 0.09);

    let amplification = forge_chance(player, FEET, false);
    double(msg, amplification);
    double(msg, amplification);
    double(msg, 0.0);

    // Twist of Fate does not count.
    msg.write_u8((2..=8).filter(|&id| player.has_blessing(id)).count() as u8);
    msg.write_u8(BLESSINGS.len() as u8 - 1);

    let mut concoctions: Vec<_> =
        player.progress.concoctions.iter().map(|(&item, &left)| (item, left)).collect();
    concoctions.sort_unstable();
    msg.write_u8(concoctions.len() as u8);
    for (item, seconds) in concoctions {
        msg.write_u16(item);
        msg.write_u8(0);
        msg.write_u8(0);
        msg.write_u32(seconds.into());
    }
    for _ in 0..4 {
        msg.write_u8(0);
    }
}

/// Adds an item and everything in it.
pub fn count_items(counts: &mut ItemCounts, item: &Item) {
    let known = get_item_type(item.type_id).is_some_and(|kind| kind.upgrade_classification > 0);
    let tier = if known { item.tier } else { 0 };
    *counts.entry((item.type_id, tier)).or_default() += item.count_by_type(-1);
    for inside in item.container.iter().flat_map(|container| &container.items) {
        count_items(counts, inside);
    }
}
