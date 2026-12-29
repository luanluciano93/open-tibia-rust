//! What the player reads when looking at an item and in the inspection window.
//! C++ `Item::getDescription` and `Item::getDescriptions`.

use crate::enums::combat::CombatType;
use crate::enums::item::{ItemAttribute, ObjectCategory};
use crate::game::imbuement_system::get_imbuement;
use crate::game::spell_registry::{find_rune, find_spell_by_name};
use crate::io::xml::VOCATIONS;
use crate::items::abilities::{Abilities, COMBAT_COUNT};
use crate::items::item::Item;
use crate::items::item_script::{required_level, scripted_weapon, Augment, AugmentKind, ItemScript};
use crate::items::item_type::{get_item_type, ItemType};

const WEAPON_SHIELD: u8 = 4;
const WEAPON_DISTANCE: u8 = 5;
const WEAPON_AMMO: u8 = 7;
const WEAPON_MISSILE: u8 = 8;
/// Signs that show their text below the name instead of being read.
const PLAQUES: std::ops::RangeInclusive<u16> = 7369..=7371;
const KIND_KEY: u8 = 35;
const STAT_MAGIC: usize = 3;
const SKILL_FISHING: usize = 6;
const SKILL_CRITICAL_CHANCE: usize = 7;
const CONDITION_DRUNK: u32 = 13;

const ELEMENTS: [&str; COMBAT_COUNT] = [
    "physical", "energy", "earth", "fire", "undefined", "lifedrain", "manadrain", "healing",
    "drown", "ice", "holy", "death", "agony", "neutral",
];

const SKILLS: [&str; 13] = [
    "fist fighting", "club fighting", "sword fighting", "axe fighting", "distance fighting",
    "shielding", "fishing", "critical hit chance", "critical extra damage", "life leech chance",
    "life leech", "mana leech chance", "mana leech",
];

/// The item looked at: a type alone (shops, cyclopedia) or a real item of it.
#[derive(Clone, Copy)]
struct Subject<'a> {
    it: &'a ItemType,
    item: Option<&'a Item>,
}

/// Requirements to wield an item, from `items.xml` or from its script.
struct Wield {
    level: u32,
    magic_level: u32,
    premium: bool,
    vocations: String,
    restricted: bool,
}

impl Wield {
    fn of(it: &ItemType) -> Self {
        let scripted = scripted_weapon(it.id);
        let script: Option<&ItemScript> =
            scripted.as_deref().map(|weapon| &weapon.script).or(it.script.as_deref());
        let level = required_level(it).max(script.map_or(0, |script| script.level));
        let magic_level =
            script.map_or(0, |script| script.magic_level).max(it.min_req_magic_level.into());
        let premium = script.is_some_and(|script| script.premium);
        let limited = script.is_some_and(|script| !script.vocations.is_empty());
        Self {
            level,
            magic_level,
            premium,
            vocations: script.map_or_else(String::new, |script| script.vocation_text.clone()),
            restricted: limited || premium || level > 0 || magic_level > 0,
        }
    }

    fn text(&self) -> String {
        if !self.restricted {
            return String::new();
        }
        let mut text = "\nIt can only be wielded properly by ".to_string();
        if self.premium {
            text += "premium ";
        }
        text += if self.vocations.is_empty() { "players" } else { &self.vocations };
        if self.level > 0 {
            text += &format!(" of level {} or higher", self.level);
        }
        if self.magic_level > 0 {
            let link = if self.level > 0 { "and" } else { "of" };
            text += &format!(" {link} magic level {} or higher", self.magic_level);
        }
        text + "."
    }
}

fn plural(amount: u32, unit: &str) -> String {
    format!("{amount} {unit}{}", if amount == 1 { "" } else { "s" })
}

pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn ounces(weight: u32) -> String {
    format!("{}.{:02} oz", weight / 100, weight % 100)
}

/// `YYYY-MM-DD HH:MM:SS` in UTC.
pub(crate) fn date_text(unix: i64) -> String {
    let (days, seconds) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    // Days to a civil date, with the years starting in March.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (hours, minutes) = (seconds / 3600, seconds % 3600 / 60);
    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}:{:02}", seconds % 60)
}

fn fluid_name(sub_type: u16) -> Option<&'static str> {
    get_item_type(sub_type).map(|it| it.name.as_str()).filter(|name| sub_type > 0 && !name.is_empty())
}

fn percent(value: i32) -> f64 {
    f64::from(value) / 100.0
}

impl Augment {
    /// C++ `ItemType::getFormattedAugmentDescription`.
    fn text(&self) -> String {
        let spell: Vec<String> = self
            .spell
            .split(' ')
            .map(|word| if word == "of" { word.to_string() } else { capitalized(word) })
            .collect();
        let spell = spell.join(" ");
        let value = self.value();
        let name = match self.kind {
            AugmentKind::PowerfulImpact => return format!("{spell} -> Powerful Impact"),
            AugmentKind::StrongImpact => return format!("{spell} -> Strong Impact"),
            AugmentKind::IncreasedDamage => return format!("{spell} -> Increased Damage"),
            AugmentKind::Cooldown => {
                let sign = if value > 0 { '-' } else { '+' };
                return format!("{spell} -> {sign}{}s cooldown", value / 1000);
            }
            AugmentKind::Base => match find_spell_by_name(&self.spell) {
                Some(cast) if cast.group == 2 => "base healing",
                Some(_) => "base damage",
                None => "base unknown",
            },
            AugmentKind::CriticalExtraDamage => "critical extra damage",
            AugmentKind::CriticalHitChance => "critical hit chance",
            AugmentKind::LifeLeech => "life leech",
            AugmentKind::ManaLeech => "mana leech",
        };
        format!("{spell} -> {:+}% {name}", percent(value))
    }
}

fn augments(it: &ItemType) -> Option<String> {
    let texts: Vec<String> = it.augments.iter().map(Augment::text).collect();
    (!texts.is_empty()).then(|| texts.join(", "))
}

/// One of the numbers a kind of attribute gives to each element.
fn per_element<T: Copy + Into<i32>>(values: &[T]) -> impl Iterator<Item = (usize, i32)> + '_ {
    values.iter().map(|&value| value.into()).enumerate().filter(|(_, value)| *value != 0)
}

/// The abilities as they are listed between the parentheses of a look.
fn abilities_text(abilities: &Abilities, is_weapon: bool, parts: &mut Vec<String>) {
    let skill = |range: std::ops::RangeInclusive<usize>| {
        range.map(|index| (index, abilities.skills[index])).filter(|(_, value)| *value != 0)
    };
    parts.extend(skill(0..=SKILL_FISHING).map(|(index, v)| format!("{} {v:+}", SKILLS[index])));
    if is_weapon && abilities.regeneration {
        parts.push("faster regeneration".into());
    }
    parts.extend(skill(SKILL_CRITICAL_CHANCE..=SKILLS.len() - 1).map(rate_text));
    if abilities.stats[STAT_MAGIC] != 0 {
        parts.push(format!("magic level {:+}", abilities.stats[STAT_MAGIC]));
    }
    parts.extend(
        per_element(&abilities.specialized_magic_level)
            .filter(|(element, _)| (1..=11).contains(element))
            .map(|(element, value)| format!("{} magic level {value:+}", ELEMENTS[element])),
    );
    let (flat, share) = (abilities.magic_shield_capacity_flat, abilities.magic_shield_capacity_percent);
    if flat != 0 || share != 0 {
        parts.push(format!("magic shield capacity {flat:+} and {share}%"));
    }
    if abilities.perfect_shot_range != 0 {
        let (damage, range) = (abilities.perfect_shot_damage, abilities.perfect_shot_range);
        parts.push(format!("perfect shot {damage:+} at range {range}"));
    }
    let reflected = abilities.reflect_flat[CombatType::PhysicalDamage as usize];
    if reflected != 0 {
        parts.push(format!("damage reflection {reflected:+}"));
    }
    protection(&abilities.absorb_percent, "", "all", parts);
    protection(&abilities.field_absorb_percent, " field", "all fields", parts);
    if abilities.speed != 0 {
        parts.push(format!("speed {:+}", abilities.speed));
    }
    if abilities.cleave_percent != 0 {
        parts.push(format!("cleave {:+}%", abilities.cleave_percent));
    }
}

/// Critical and leech, kept in hundredths of a percent.
fn rate_text((index, value): (usize, i32)) -> String {
    match index {
        SKILL_CRITICAL_CHANCE => format!("{} {}%", SKILLS[index], percent(value)),
        _ => format!("{} {:+}%", SKILLS[index], percent(value)),
    }
}

fn protection(values: &[i16; COMBAT_COUNT], suffix: &str, all: &str, parts: &mut Vec<String>) {
    if values[0] != 0 && values.iter().all(|value| *value == values[0]) {
        parts.push(format!("protection {all} {:+}%", values[0]));
        return;
    }
    let each: Vec<String> = per_element(values)
        .map(|(element, value)| format!("{}{suffix} {value:+}%", ELEMENTS[element]))
        .collect();
    if !each.is_empty() {
        parts.push(format!("protection {}", each.join(", ")));
    }
}

fn in_parentheses(parts: &[String]) -> String {
    if parts.is_empty() { String::new() } else { format!(" ({})", parts.join(", ")) }
}

impl<'a> Subject<'a> {
    fn number(self, attribute: ItemAttribute, default: impl Into<i32>) -> i32 {
        let own = self.item.and_then(|item| item.get_attribute_int(attribute));
        own.map_or_else(|| default.into(), |value| value as i32)
    }

    fn text(self, attribute: ItemAttribute) -> Option<&'a str> {
        self.item?.get_attribute_string(attribute).filter(|text| !text.is_empty())
    }

    fn attack(self) -> i32 {
        self.number(ItemAttribute::Attack, self.it.attack)
    }

    fn defense(self) -> (i32, i32) {
        (
            self.number(ItemAttribute::Defense, self.it.defense),
            self.number(ItemAttribute::ExtraDefense, self.it.extra_defense),
        )
    }

    fn armor(self) -> i32 {
        self.number(ItemAttribute::Armor, self.it.armor)
    }

    fn hit_chance(self) -> i32 {
        self.number(ItemAttribute::HitChance, self.it.hit_chance)
    }

    fn shoot_range(self) -> i32 {
        self.number(ItemAttribute::ShootRange, self.it.shoot_range)
    }

    fn is_missile(self) -> bool {
        self.it.weapon_type == WEAPON_MISSILE
    }

    /// Damage of its element: `30 fire`.
    fn element(self) -> Option<String> {
        let abilities = self.it.abilities.as_deref()?;
        let name = ELEMENTS.get(abilities.element_type as usize)?;
        (abilities.element_damage != 0).then(|| format!("{} {name}", abilities.element_damage))
    }

    /// Room inside, hidden in the containers with a unique id.
    fn volume(self) -> Option<u32> {
        let inside = self.item.and_then(|item| item.container.as_deref());
        if !self.it.is_container() && inside.is_none()
            || self.item.is_some_and(|item| item.unique_id != 0)
        {
            return None;
        }
        let room = match inside {
            Some(container) if !self.it.is_container() => container.page_size().into(),
            _ => self.it.max_items.into(),
        };
        (room != 0).then_some(room)
    }

    fn name(self, sub_type: u16, article: bool) -> String {
        let name = self.text(ItemAttribute::Name).unwrap_or(&self.it.name);
        if name.is_empty() {
            return format!("an item of type {}", self.it.id);
        }
        if self.it.is_stackable() && sub_type > 1 {
            let named = match self.text(ItemAttribute::PluralName) {
                Some(plural) => plural.to_string(),
                None => self.it.plural_name(),
            };
            return if self.it.flags.show_count { format!("{sub_type} {named}") } else { named };
        }
        let own = self.text(ItemAttribute::Article).unwrap_or(&self.it.article);
        if article && !own.is_empty() { format!("{own} {name}") } else { name.to_string() }
    }

    /// Who can use a rune.
    fn rune(self, sub_type: u16) -> String {
        let it = self.it;
        let (level, magic_level) = (it.rune_level, it.rune_magic_level);
        let Some(rune) = find_rune(it.id).filter(|_| level > 0 || magic_level > 0) else {
            return String::new();
        };
        let mut vocations: Vec<(u16, String)> = VOCATIONS
            .get()
            .into_iter()
            .flat_map(|all| all.values())
            .filter(|voc| rune.listed_for.iter().any(|name| name.eq_ignore_ascii_case(&voc.name)))
            .map(|vocation| (vocation.id, format!("{}s", vocation.name.to_lowercase())))
            .collect();
        vocations.sort_unstable();
        let names: Vec<String> = vocations.into_iter().map(|(_, name)| name).collect();
        let users = match names.split_last() {
            None => "players".to_string(),
            Some((only, [])) => only.clone(),
            Some((last, others)) => format!("{} and {last}", others.join(", ")),
        };
        let mut needs = Vec::new();
        if level > 0 {
            needs.push(format!("level {level}"));
        }
        if magic_level > 0 {
            needs.push(format!("magic level {magic_level}"));
        }
        format!(
            " (\"{}\"). {} can only be used by {users} with {} or higher",
            it.rune_spell_name,
            if it.is_stackable() && sub_type > 1 { "They" } else { "It" },
            needs.join(" and "),
        )
    }

    fn weapon(self) -> String {
        let it = self.it;
        let mut parts = Vec::new();
        if it.weapon_type == WEAPON_AMMO {
            return String::new();
        }
        let (attack, hit_chance) = (self.attack(), self.hit_chance());
        if it.weapon_type == WEAPON_DISTANCE && it.ammo_type != 0 {
            parts.push(format!("Range: {}", self.shoot_range()));
            if attack != 0 {
                parts.push(format!("Atk {attack:+}"));
            }
            if hit_chance != 0 {
                parts.push(format!("Hit% {hit_chance:+}"));
            }
        } else {
            parts.extend(self.volume().map(|volume| format!("Vol:{volume}")));
            match (attack, self.element()) {
                (0, None) => {}
                (0, Some(element)) => parts.push(element),
                (attack, None) => parts.push(format!("Atk:{attack}")),
                (attack, Some(element)) => {
                    parts.push(format!("Atk:{attack} physical + {element}"));
                }
            }
            let (defense, extra) = self.defense();
            if extra != 0 {
                parts.push(format!("Def:{defense} {extra:+}"));
            } else if defense != 0 || self.is_missile() {
                parts.push(format!("Def:{defense}"));
            }
        }
        if let Some(abilities) = it.abilities.as_deref() {
            abilities_text(abilities, true, &mut parts);
        }
        in_parentheses(&parts)
    }

    /// Armor and the abilities of what is not a weapon.
    fn attributes(self, mut parts: Vec<String>) -> String {
        let equipped = get_item_type(self.it.transform_equip_to);
        let it = equipped.unwrap_or(self.it);
        let armor = self.number(ItemAttribute::Armor, it.armor);
        if armor != 0 || it.flags.show_attributes {
            if armor != 0 {
                parts.push(format!("Arm:{armor}"));
            }
            if it.mantra != 0 {
                parts.push(format!("Mantra:{}", it.mantra));
            }
            if let Some(abilities) = it.abilities.as_deref() {
                abilities_text(abilities, false, &mut parts);
            }
        }
        in_parentheses(&parts)
    }

    fn ring(self) -> Option<String> {
        let abilities = self.it.abilities.as_deref().filter(|_| self.it.is_ring())?;
        Some(if abilities.speed > 0 {
            format!(" (speed {:+}){}", abilities.speed, self.duration())
        } else if abilities.condition_suppressions & (1 << CONDITION_DRUNK) != 0 {
            " (hard drinking)".into()
        } else if abilities.invisible {
            " (invisibility)".into()
        } else if abilities.regeneration {
            " (faster regeneration)".into()
        } else if abilities.mana_shield {
            " (mana shield)".into()
        } else {
            return None;
        })
    }

    fn duration(self) -> String {
        let Some(item) = self.item else {
            return String::new();
        };
        let left = item.duration.max(0) as u32;
        let brand_new = left == 0
            || item.decay_state == crate::enums::item::ItemDecayState::False
                && left >= self.it.decay_time;
        if brand_new {
            return " that is brand-new".into();
        }
        let (whole, rest) = match left {
            86_400.. => (plural(left / 86_400, "day"), (left % 86_400 / 3600, "hour")),
            3600.. => (plural(left / 3600, "hour"), (left % 3600 / 60, "minute")),
            60.. => (plural(left / 60, "minute"), (left % 60, "second")),
            _ => (plural(left, "second"), (0, "")),
        };
        match rest {
            (0, _) => format!(" that will expire in {whole}"),
            (amount, unit) => format!(" that will expire in {whole} and {}", plural(amount, unit)),
        }
    }

    fn written(self, distance: i32) -> String {
        if distance > 4 {
            return ".\nYou are too far away to read it".into();
        }
        let Some(text) = self.text(ItemAttribute::Text) else {
            return ".\nNothing is written on it".into();
        };
        let Some(writer) = self.text(ItemAttribute::Writer) else {
            return format!(".\nYou read: {text}");
        };
        let date = self.number_64(ItemAttribute::Date);
        let when = if date == 0 { String::new() } else { format!(" on {}", date_text(date)) };
        format!(".\n{writer} wrote{when}: {text}")
    }

    fn number_64(self, attribute: ItemAttribute) -> i64 {
        self.item.and_then(|item| item.get_attribute_int(attribute)).unwrap_or(0)
    }

    fn action_id(self) -> u16 {
        self.item.map_or(0, |item| item.action_id)
    }

    /// What identifies an item with nothing to compare: a key, a drink, a sign.
    fn use_text(self, sub_type: u16, distance: i32) -> String {
        let it = self.it;
        if it.kind() == KIND_KEY {
            format!(" (Key:{:04})", self.action_id())
        } else if it.is_fluid_container() {
            match sub_type {
                0 => ". It is empty".into(),
                _ => format!(" of {}", fluid_name(sub_type).unwrap_or("unknown")),
            }
        } else if it.is_splash() {
            format!(" of {}", fluid_name(sub_type).unwrap_or("unknown"))
        } else if it.flags.readable && !PLAQUES.contains(&it.id) {
            self.written(distance)
        } else if it.level_door != 0 && self.action_id() >= it.level_door {
            format!(" for level {}", self.action_id() - it.level_door)
        } else {
            String::new()
        }
    }

    fn imbuements(self) -> String {
        let slots = self.item.map_or(0, Item::imbuement_slot_count);
        if slots == 0 {
            return String::new();
        }
        let each: Vec<String> = (0..slots)
            .map(|slot| match self.imbuement(slot) {
                Some((name, _, time)) => format!("{name} {time}"),
                None => "Empty Slot".into(),
            })
            .collect();
        format!("\nImbuements: ({}).", each.join(", "))
    }

    /// Name, description and time left (`HH:MMh`) of what is in a slot.
    fn imbuement(self, slot: u8) -> Option<(String, &'static str, String)> {
        let (id, seconds) = self.item?.get_imbuement(slot).filter(|(id, _)| *id != 0)?;
        let imbuement = get_imbuement(id.into())?;
        let time = format!("{:02}:{:02}h", seconds / 3600, seconds % 3600 / 60);
        Some((imbuement.full_name(), &imbuement.description, time))
    }

    /// Tier with the chance it gives (C++ `getTierEffectDescription`).
    fn tier(self, item: &Item) -> String {
        if item.tier == 0 {
            return "0".into();
        }
        let (chance, name) = match self.it.object_category() {
            _ if self.it.weapon_type != 0 => (item.get_fatal_chance(), "Onslaught"),
            ObjectCategory::Helmets => (item.get_momentum_chance(), "Momentum"),
            ObjectCategory::Armors => (item.get_dodge_chance(), "Ruse"),
            ObjectCategory::Legs => (item.get_transcendence_chance(), "Transcendence"),
            ObjectCategory::Boots => (item.get_amplification_chance(), "Amplification"),
            _ => return item.tier.to_string(),
        };
        format!("{} ({chance:.2}% {name})", item.tier)
    }

    /// C++ `Item::getWeightDescription`.
    fn weight_text(self) -> String {
        let counted = self.it.is_stackable() && self.it.flags.show_count;
        let many = counted && self.item.is_some_and(|item| item.count > 1);
        format!("{} {}.", if many { "They weigh" } else { "It weighs" }, ounces(self.weight()))
    }

    fn weight(self) -> u32 {
        self.item.map_or(self.it.weight, Item::total_weight)
    }

    fn look(self, distance: i32, sub_type: Option<u16>, article: bool) -> String {
        let it = self.it;
        let sub_type = self.item.map(Item::get_sub_type).or(sub_type).unwrap_or(0);
        let mut text = self.name(sub_type, article);
        let mut parts = Vec::new();
        if it.is_rune() {
            text += &self.rune(sub_type);
        } else if it.weapon_type != 0 {
            text += &self.weapon();
        } else if it.is_container() || self.item.is_some_and(|item| item.container.is_some()) {
            let volume = self.volume().map(|volume| format!("Vol:{volume}"));
            if it.is_quiver() {
                parts.extend(volume);
            } else {
                text += &in_parentheses(&Vec::from_iter(volume));
            }
        } else {
            text += &self.ring().unwrap_or_else(|| self.use_text(sub_type, distance));
        }
        text += &self.attributes(parts);
        if it.flags.show_charges {
            let left = if sub_type == 0 { it.charges } else { sub_type };
            // With none noted the C++ always says "charges".
            let unit = if sub_type == 1 { "charge" } else { "charges" };
            text += &format!(" that has {left} {unit} left");
        }
        if it.show_duration {
            text += &self.duration();
        }
        let written = self.text(ItemAttribute::Text).filter(|_| it.flags.readable);
        if written.is_none() || PLAQUES.contains(&it.id) {
            text.push('.');
        }
        text += &Wield::of(it).text();
        if let Some(item) = self.item {
            text += &augments(it).map_or_else(String::new, |all| format!("\nAugments: ({all})."));
            text += &self.imbuements();
            if it.upgrade_classification > 0 {
                let class = it.upgrade_classification;
                text += &format!("\nClassification: {class} Tier: {}", self.tier(item));
            }
        }
        if distance <= 1 && self.weight() != 0 && it.flags.pickupable {
            text += &format!("\n{}", self.weight_text());
        }
        if !it.elemental_bond.is_empty() && ![0, WEAPON_SHIELD, WEAPON_AMMO].contains(&it.weapon_type) {
            text += &format!("\nElemental Bond: {}", capitalized(&it.elemental_bond));
        }
        if let Some(special) = self.text(ItemAttribute::Description) {
            text += &format!("\n{special}");
        } else if distance <= 1 && !it.description.is_empty() {
            text += &format!("\n{}", it.description);
        }
        if let Some(written) = written.filter(|_| PLAQUES.contains(&it.id)) {
            text += &format!("\n{written}");
        }
        text
    }

    /// Lines of the inspection window.
    fn inspect(self) -> Vec<(String, String)> {
        let it = self.it;
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut add = |name: &str, value: String| lines.push((name.to_string(), value));

        let description = self.text(ItemAttribute::Description).unwrap_or(&it.description);
        if !description.is_empty() {
            add("Description", description.to_string());
        }
        match self.item {
            Some(item) => {
                if let Some(container) = item.container.as_deref() {
                    add("Capacity", container.page_size().to_string());
                }
                if it.flags.show_charges && item.charges != 0 {
                    add("Charges", item.charges.to_string());
                }
            }
            None if it.is_container() => add("Capacity", it.max_items.to_string()),
            None => {}
        }
        let (attack, hit_chance) = (self.attack(), self.hit_chance());
        if it.is_ranged() {
            let mut parts = Vec::new();
            if attack != 0 {
                parts.push(format!("attack +{attack}"));
            }
            if hit_chance != 0 {
                parts.push(format!("chance to hit +{hit_chance}%"));
            }
            if self.shoot_range() != 0 {
                parts.push(format!("{} fields", self.shoot_range()));
            }
            add("Attack", parts.join(", "));
        } else {
            match (attack, self.element()) {
                (0, None) => {}
                (0, Some(element)) => add("Attack", element),
                (attack, None) => add("Attack", attack.to_string()),
                (attack, Some(element)) => add("Attack", format!("{attack} physical + {element}")),
            }
        }
        if self.item.is_some() && hit_chance != 0 {
            add("HitChance", hit_chance.to_string());
        }
        let (defense, extra) = self.defense();
        if extra != 0 {
            add("Defence", format!("{defense} {extra:+}"));
        } else if defense != 0 || self.is_missile() {
            add("Defence", defense.to_string());
        }
        if self.armor() != 0 {
            add("Armor", self.armor().to_string());
        }
        if let Some(abilities) = it.abilities.as_deref() {
            self.inspect_abilities(abilities, &mut add);
        }

        let mut tradeable = true;
        match self.item {
            Some(item) => {
                if it.upgrade_classification > 0 {
                    add("Tier", self.tier(item));
                }
                for slot in 0..item.imbuement_slot_count() {
                    let content = match self.imbuement(slot) {
                        Some((name, effect, time)) => {
                            tradeable = false;
                            format!("{name} ({effect}), lasts {time} while fighting.")
                        }
                        None => "empty".into(),
                    };
                    add(&format!("Imbuement Slot {}", slot + 1), content);
                }
            }
            None if it.imbuement_slots > 0 => add("Imbuement Slots", it.imbuement_slots.to_string()),
            None => {}
        }
        if let Some(all) = augments(it) {
            add("Augments", format!("{all}."));
        }
        if it.kind() == KIND_KEY {
            add("Key", format!("{:04}", self.action_id()));
        }
        if it.is_fluid_container() {
            add("Contain", "Nothing".into());
        }
        if it.is_rune() {
            add("Rune Spell Name", it.rune_spell_name.clone());
        }
        let charges = self.item.map_or(it.charges, |item| item.charges);
        if it.flags.show_charges && charges != 0 {
            add("Charges", format!("{charges}/{charges}"));
        }
        if it.show_duration {
            let name = if self.item.is_some() { "Expires" } else { "Total Expire Time" };
            add(name, "brand-new".into());
        }
        if self.weight() != 0 {
            let full = self.item.is_some_and(|item| item.container.is_some());
            add(if full { "Total Weight" } else { "Weight" }, ounces(self.weight()));
        }
        let wield = Wield::of(it);
        if wield.premium {
            add("Required", "Premium".into());
        }
        if wield.level != 0 {
            add("Required Level", wield.level.to_string());
        }
        if wield.magic_level != 0 {
            add("Required Magic Level", wield.magic_level.to_string());
        }
        if !wield.vocations.is_empty() {
            add("Professions", wield.vocations);
        }
        if tradeable {
            let name = if self.item.is_some() { "Tradeable" } else { "Tradeable In Market" };
            add(name, "yes".into());
        }
        let hands = it.is_two_handed().then_some("two-handed");
        let kind: Vec<&str> = weapon_name(it.weapon_type).into_iter().chain(hands).collect();
        if !kind.is_empty() {
            add("Weapon Type", kind.join(", "));
        }
        if let Some(position) = body_position(it) {
            add("Body Position", position.into());
        }
        if it.upgrade_classification > 0 {
            add("Classification", it.upgrade_classification.to_string());
        }
        if self.item.is_none() {
            if !it.elemental_bond.is_empty() {
                add("Elemental Bond", it.elemental_bond.clone());
            }
            if it.mantra > 0 {
                add("Mantra", it.mantra.to_string());
            }
        }
        lines
    }

    fn inspect_abilities(self, abilities: &Abilities, add: &mut impl FnMut(&str, String)) {
        let real = self.item.is_some();
        let protection: Vec<String> = per_element(&abilities.absorb_percent)
            .map(|(element, value)| format!("{} {value:+}%", ELEMENTS[element]))
            .collect();
        if !protection.is_empty() {
            add("Protection", protection.join(", "));
        }

        let mut boosts = Vec::new();
        if abilities.speed != 0 {
            // The C++ halves the speed of a real item, and only here.
            let speed = if real { abilities.speed >> 1 } else { abilities.speed };
            boosts.push(format!("speed {speed:+}"));
        }
        let skills = abilities.skills.iter().copied().enumerate().filter(|(_, value)| *value != 0);
        boosts.extend(
            skills
                .clone()
                .filter(|(index, _)| *index <= SKILL_FISHING)
                .map(|(index, value)| format!("{} {value:+}", SKILLS[index])),
        );
        if real && abilities.regeneration {
            boosts.push("faster regeneration".into());
        }
        let magic_level = abilities.stats[STAT_MAGIC];
        if magic_level != 0 {
            boosts.push(format!("magic level {magic_level:+}"));
        }
        boosts.extend(skills.filter(|(index, _)| *index >= SKILL_CRITICAL_CHANCE).map(rate_text));
        if !boosts.is_empty() {
            add("Skill Boost", boosts.join(", "));
        }

        if real && magic_level != 0 {
            add("Magic Level", format!("{magic_level:+}"));
        }
        for (element, value) in per_element(&abilities.specialized_magic_level) {
            if (1..=11).contains(&element) {
                add(&format!("{} Magic Level", capitalized(ELEMENTS[element])), format!("{value:+}"));
            }
        }
        let (flat, share) =
            (abilities.magic_shield_capacity_flat, abilities.magic_shield_capacity_percent);
        if flat != 0 || share != 0 {
            add("Magic Shield Capacity", format!("{flat:+} and {share}%"));
        }
        if abilities.perfect_shot_range != 0 {
            let (damage, range) = (abilities.perfect_shot_damage, abilities.perfect_shot_range);
            add("Perfect Shot", format!("{damage:+} at range {range}"));
        }
        let reflected = abilities.reflect_flat[CombatType::PhysicalDamage as usize];
        if reflected != 0 {
            add("Damage Reflection", reflected.to_string());
        }
        if real && abilities.speed != 0 {
            add("Speed", format!("{:+}", abilities.speed));
        }
        if abilities.cleave_percent != 0 {
            add("Cleave", format!("{:+}%", abilities.cleave_percent));
        }

        let sober = abilities.condition_suppressions & (1 << CONDITION_DRUNK) != 0;
        let effects = [
            (sober, "Hard Drinking"),
            (abilities.invisible, "Invisibility"),
            (abilities.regeneration, "Faster Regeneration"),
            (abilities.mana_shield, "Mana Shield"),
        ];
        for (_, name) in effects.iter().filter(|(has, _)| *has) {
            add("Effect", name.to_string());
        }
        for (element, value) in per_element(&abilities.field_absorb_percent) {
            add("Field Protection", format!("{} {value:+}%", ELEMENTS[element]));
        }
        for (_, name) in effects.iter().filter(|(has, _)| *has) {
            add("Skill Boost", name.to_string());
        }
    }
}

fn weapon_name(weapon_type: u8) -> Option<&'static str> {
    Some(match weapon_type {
        1 => "sword",
        2 => "club",
        3 => "axe",
        WEAPON_DISTANCE => "distance",
        6 => "wand",
        WEAPON_AMMO => "ammunition",
        WEAPON_MISSILE => "missile",
        9 => "fist",
        _ => return None,
    })
}

fn body_position(it: &ItemType) -> Option<&'static str> {
    let slots = [
        (ItemType::SLOTP_BACKPACK, "container"),
        (ItemType::SLOTP_HEAD, "head"),
        (ItemType::SLOTP_ARMOR, "body"),
        (ItemType::SLOTP_LEGS, "legs"),
        (ItemType::SLOTP_FEET, "feet"),
        (ItemType::SLOTP_NECKLACE, "neck"),
        (ItemType::SLOTP_RING, "finger"),
        (ItemType::SLOTP_AMMO, "extra slot"),
        (ItemType::SLOTP_TWO_HAND, "both hands"),
        (ItemType::SLOTP_LEFT, "weapon hand"),
        (ItemType::SLOTP_RIGHT, "shield hand"),
    ];
    slots
        .into_iter()
        .filter(|(slot, _)| *slot != ItemType::SLOTP_LEFT || it.weapon_type != WEAPON_SHIELD)
        .find(|(slot, _)| it.slot_position & slot != 0)
        .map(|(_, name)| name)
}

/// What follows "You see ".
pub fn look_at(item: &Item, distance: i32) -> String {
    match get_item_type(item.type_id) {
        Some(it) => Subject { it, item: Some(item) }.look(distance, None, true),
        None => format!("an item of type {}.", item.type_id),
    }
}

/// The same for a type, as in the shops. `sub_type` is the count, the fluid or
/// the charges.
pub fn look_at_type(it: &ItemType, distance: i32, sub_type: Option<u16>) -> String {
    Subject { it, item: None }.look(distance, sub_type, true)
}

/// "It weighs 23.05 oz."
pub fn weight_text(item: &Item) -> String {
    get_item_type(item.type_id).map(|it| Subject { it, item: Some(item) }.weight_text()).unwrap_or_default()
}

pub fn inspect(item: &Item) -> Vec<(String, String)> {
    get_item_type(item.type_id).map(|it| Subject { it, item: Some(item) }.inspect()).unwrap_or_default()
}

pub fn inspect_type(it: &ItemType) -> Vec<(String, String)> {
    Subject { it, item: None }.inspect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sword() -> ItemType {
        let mut it = ItemType::new(50_001);
        it.name = "fire sword".into();
        it.article = "a".into();
        it.weapon_type = 1;
        it.attack = 24;
        it.defense = 20;
        it.extra_defense = 1;
        it.weight = 2305;
        it.flags.pickupable = true;
        it.upgrade_classification = 1;
        it.slot_position = ItemType::SLOTP_HAND;
        let mut script = ItemScript::new("weapon");
        script.read("level", "30");
        script.read("vocation", "Knight;true, Elite Knight");
        it.script = Some(Box::new(script));
        let mut abilities = Abilities::default();
        abilities.element_type = CombatType::FireDamage;
        abilities.element_damage = 11;
        abilities.skills[2] = 2;
        abilities.skills[SKILL_CRITICAL_CHANCE] = 1000;
        abilities.skills[8] = 1550;
        it.abilities = Some(Box::new(abilities));
        it
    }

    #[test]
    fn a_weapon_tells_its_numbers_and_who_wields_it() {
        assert_eq!(
            look_at_type(&sword(), 1, None),
            "a fire sword (Atk:24 physical + 11 fire, Def:20 +1, sword fighting +2, critical hit \
             chance 10%, critical extra damage +15.5%).\nIt can only be wielded properly by \
             knights of level 30 or higher.\nIt weighs 23.05 oz."
        );
        assert!(!look_at_type(&sword(), 2, None).contains("weighs"), "only from up close");
    }

    #[test]
    fn armor_lists_the_protections_once() {
        let mut it = ItemType::new(50_002);
        it.name = "robe".into();
        it.armor = 12;
        let mut abilities = Abilities::default();
        abilities.absorb_percent[3] = 8;
        abilities.absorb_percent[9] = -4;
        it.abilities = Some(Box::new(abilities));
        assert_eq!(
            look_at_type(&it, 5, None),
            "robe (Arm:12, protection fire +8%, ice -4%)."
        );
        it.abilities.as_mut().unwrap().absorb_percent = [5; COMBAT_COUNT];
        assert_eq!(look_at_type(&it, 5, None), "robe (Arm:12, protection all +5%).");
    }

    #[test]
    fn a_stack_uses_the_plural_and_the_time_left_is_told() {
        let mut coin = ItemType::new(50_003);
        coin.name = "gold coin".into();
        coin.article = "a".into();
        coin.flags.stackable = true;
        assert_eq!(look_at_type(&coin, 5, Some(1)), "a gold coin.");
        assert_eq!(look_at_type(&coin, 5, Some(7)), "7 gold coins.");

        let mut ring = ItemType::new(50_004);
        ring.name = "ring".into();
        ring.show_duration = true;
        ring.decay_time = 7200;
        let mut item = Item::from_type(50_004, 1);
        item.duration = 7200;
        let look = |item: &Item| Subject { it: &ring, item: Some(item) }.look(5, None, true);
        assert_eq!(look(&item), "ring that is brand-new.");
        item.duration = 3661;
        assert_eq!(look(&item), "ring that will expire in 1 hour and 1 minute.");
    }

    #[test]
    fn a_letter_is_read_only_from_near() {
        let mut it = ItemType::new(50_005);
        it.name = "letter".into();
        it.article = "a".into();
        it.flags.readable = true;
        let mut item = Item::from_type(50_005, 1);
        let look = |item: &Item, distance| {
            Subject { it: &it, item: Some(item) }.look(distance, None, true)
        };
        assert_eq!(look(&item, 1), "a letter.\nNothing is written on it.");
        item.set_attribute_string(ItemAttribute::Text, "Hi!".into());
        item.set_attribute_string(ItemAttribute::Writer, "Ana".into());
        item.set_attribute_int(ItemAttribute::Date, 951_827_696);
        assert_eq!(look(&item, 1), "a letter.\nAna wrote on 2000-02-29 12:34:56: Hi!");
        assert_eq!(look(&item, 5), "a letter.\nYou are too far away to read it");
    }

    #[test]
    fn the_inspection_lists_one_fact_per_line() {
        let lines = inspect_type(&sword());
        let value = |name: &str| {
            lines.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
        };
        assert_eq!(value("Attack"), Some("24 physical + 11 fire"));
        assert_eq!(value("Defence"), Some("20 +1"));
        assert_eq!(value("Weight"), Some("23.05 oz"));
        assert_eq!(value("Professions"), Some("knights"));
        assert_eq!(value("Body Position"), Some("weapon hand"));
        assert_eq!(value("Weapon Type"), Some("sword"));
        assert_eq!(value("Tradeable In Market"), Some("yes"));
        assert_eq!(value("Tier"), None, "only a real item has one");
    }
}
