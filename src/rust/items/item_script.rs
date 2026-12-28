//! `script` and `augments` blocks of `items.xml`.
//!
//! C++ turns the first into `Weapon` and `MoveEvent` objects
//! (`ItemParse::createAndRegisterScript`); here the item type keeps the values
//! and combat reads them from it.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use parking_lot::RwLock;

use crate::enums::combat::CombatType;
use crate::items::item_type::ItemType;

/// Distance effects by the name used in `shootType` (C++ `getShootType`).
const SHOOT_TYPES: &[(&str, u8)] = &[
    ("arrow", 3), ("bolt", 2), ("burstarrow", 7), ("cake", 42), ("crystallinearrow", 49),
    ("drillbolt", 50), ("death", 11), ("energy", 5), ("enchantedspear", 18), ("etherealspear", 28),
    ("eartharrow", 40), ("explosion", 41), ("earth", 30), ("energyball", 36),
    ("envenomedarrow", 51), ("fire", 4), ("flasharrow", 33), ("flammingarrow", 34),
    ("greenstar", 20), ("gloothspear", 53), ("huntingspear", 17), ("holy", 31),
    ("infernalbolt", 16), ("ice", 29), ("largerock", 12), ("leafstar", 56), ("onyxarrow", 23),
    ("redstar", 19), ("royalspear", 21), ("spear", 1), ("sniperarrow", 22), ("smallstone", 10),
    ("smallice", 37), ("smallholy", 38), ("smallearth", 39), ("snowball", 13), ("suddendeath", 32),
    ("shiverarrow", 35), ("simplearrow", 54), ("poisonarrow", 6), ("powerbolt", 14), ("poison", 15),
    ("prismaticbolt", 48), ("piercingbolt", 24), ("throwingstar", 8), ("vortexbolt", 45),
    ("throwingknife", 9), ("tarsalarrow", 44), ("whirlwindsword", 25), ("whirlwindaxe", 26),
    ("whirlwindclub", 27), ("diamondarrow", 57), ("spectralbolt", 58), ("royalstar", 59),
    ("shatterstormarrow", 64), ("firestormarrow", 65), ("terrastormarrow", 66),
    ("froststormarrow", 67), ("thunderstormarrow", 68), ("homingphysical", 69), ("homingfire", 70),
    ("homingearth", 71), ("homingenergy", 72), ("homingice", 73), ("homingholy", 74),
    ("homingdeath", 75), ("homingstellarphysical", 76), ("homingstellarfire", 77),
    ("homingstellarearth", 78), ("homingstellarenergy", 79), ("homingstellarice", 80),
    ("homingstellarholy", 81), ("homingstellardeath", 82),
];

/// C++ `getAmmoType`.
const AMMO_TYPES: &[(&str, u8)] = &[
    ("arrow", 2), ("bolt", 1), ("poisonarrow", 2), ("burstarrow", 2), ("enchantedspear", 3),
    ("etherealspear", 3), ("eartharrow", 2), ("flasharrow", 2), ("flammingarrow", 2),
    ("huntingspear", 3), ("infernalbolt", 1), ("largerock", 6), ("onyxarrow", 2), ("powerbolt", 1),
    ("piercingbolt", 1), ("royalspear", 3), ("snowball", 7), ("smallstone", 6), ("spear", 3),
    ("sniperarrow", 2), ("shiverarrow", 2), ("throwingstar", 4), ("throwingknife", 5),
    ("diamondarrow", 2), ("spectralbolt", 1),
];

fn named(table: &[(&str, u8)], name: &str) -> Option<u8> {
    table.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| *value)
}

pub fn shoot_type(name: &str) -> Option<u8> {
    named(SHOOT_TYPES, name)
}

pub fn ammo_type(name: &str) -> Option<u8> {
    named(AMMO_TYPES, name)
}

/// What a shot does to the weapon it was made with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WeaponAction {
    #[default]
    None,
    RemoveCount,
    RemoveCharge,
    /// The weapon lands under the target.
    Move,
}

/// Weapon a script registered, which replaces the one of `items.xml`.
#[derive(Debug, Clone, Default)]
pub struct ScriptedWeapon {
    pub weapon_type: u8,
    pub attack: Option<i32>,
    pub shoot_range: Option<u8>,
    pub shoot_type: Option<u8>,
    pub hit_chance: Option<i8>,
    pub max_hit_chance: Option<u8>,
    pub script: ItemScript,
}

static SCRIPTED: LazyLock<RwLock<HashMap<u16, Arc<ScriptedWeapon>>>> = LazyLock::new(Default::default);

pub fn register_weapon(item_id: u16, weapon: ScriptedWeapon) {
    SCRIPTED.write().insert(item_id, Arc::new(weapon));
}

/// Equip events of the scripts (C++ `MoveEvents::itemIdMap`).
static EQUIPS: LazyLock<RwLock<HashMap<u16, Vec<Arc<ItemScript>>>>> = LazyLock::new(Default::default);

pub fn register_equip(item_id: u16, script: Arc<ItemScript>) {
    EQUIPS.write().entry(item_id).or_default().push(script);
}

/// Whether the player meets what the first equip event of the item for this
/// slot asks. The one of `items.xml` was there before those of the scripts.
pub fn equip_allows(it: &ItemType, slot: usize, meets: impl Fn(&ItemScript) -> bool) -> bool {
    let answers = |script: &ItemScript| script.equips && script.slots & slot_bit(slot) != 0;
    if let Some(script) = it.script.as_deref().filter(|script| answers(script)) {
        return meets(script);
    }
    let equips = EQUIPS.read();
    let mut scripts = equips.get(&it.id).into_iter().flatten();
    scripts.find(|script| answers(script)).is_none_or(|script| meets(script))
}

/// `SLOTP_*` of a slot of the inventory.
pub fn slot_bit(slot: usize) -> u32 {
    match slot {
        1 => ItemType::SLOTP_HEAD,
        2 => ItemType::SLOTP_NECKLACE,
        3 => ItemType::SLOTP_BACKPACK,
        4 => ItemType::SLOTP_ARMOR,
        5 => ItemType::SLOTP_RIGHT,
        6 => ItemType::SLOTP_LEFT,
        7 => ItemType::SLOTP_LEGS,
        8 => ItemType::SLOTP_FEET,
        9 => ItemType::SLOTP_RING,
        10 => ItemType::SLOTP_AMMO,
        _ => 0,
    }
}

/// `SLOTP_*` by the name of the slot in an equip event.
pub fn slots_by_name(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "head" => ItemType::SLOTP_HEAD,
        "necklace" => ItemType::SLOTP_NECKLACE,
        "backpack" => ItemType::SLOTP_BACKPACK,
        "armor" | "body" => ItemType::SLOTP_ARMOR,
        "right-hand" => ItemType::SLOTP_RIGHT,
        "left-hand" => ItemType::SLOTP_LEFT,
        "hand" | "shield" => ItemType::SLOTP_HAND,
        "legs" => ItemType::SLOTP_LEGS,
        "feet" => ItemType::SLOTP_FEET,
        "ring" => ItemType::SLOTP_RING,
        "ammo" => ItemType::SLOTP_AMMO,
        "two-handed" => ItemType::SLOTP_TWO_HAND,
        _ => return None,
    })
}

pub fn scripted_weapon(item_id: u16) -> Option<Arc<ScriptedWeapon>> {
    SCRIPTED.read().get(&item_id).cloned()
}

/// Level a player needs for the item (C++ `minReqLevel`).
pub fn required_level(item_type: &ItemType) -> u32 {
    let scripted = scripted_weapon(item_type.id).map_or(0, |weapon| weapon.script.level);
    scripted.max(u32::from(item_type.min_req_level))
}

impl WeaponAction {
    pub fn by_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "removecount" => Self::RemoveCount,
            "removecharge" => Self::RemoveCharge,
            "move" => Self::Move,
            _ => Self::None,
        }
    }
}

/// Requirements to wear an item and, for weapons, how it hits.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemScript {
    pub is_weapon: bool,
    /// It has an equip event, which decides who may wear it.
    pub equips: bool,
    /// `SLOTP_*` the equip event is for.
    pub slots: u32,
    /// Replaces the `weaponType` of the item.
    pub weapon_type: Option<u8>,
    pub level: u32,
    pub magic_level: u32,
    /// Names of the vocations that may wear it; empty is everyone.
    pub vocations: Vec<String>,
    /// Vocations shown when looking at the item, such as "knights and monks".
    pub vocation_text: String,
    /// Weaker, but usable, below the level.
    pub unproperly: bool,
    pub premium: bool,
    pub mana: u32,
    pub mana_percent: u32,
    pub health: u32,
    pub health_percent: u32,
    pub soul: u32,
    pub break_chance: u8,
    pub action: WeaponAction,
    pub from_damage: i32,
    pub to_damage: i32,
    pub wand_element: Option<CombatType>,
    /// Damage factor of the hits that jump to other targets.
    pub chain_factor: Option<f64>,
    pub chain_disabled: bool,
}

impl ItemScript {
    /// `kinds` is the value of the attribute, such as `moveevent;weapon`. Only
    /// what a player wears matters: the step events of the fields come from
    /// the `field` attribute.
    pub fn new(kinds: &str) -> Self {
        let is = |wanted| kinds.split(';').any(|kind| kind == wanted);
        Self {
            is_weapon: is("weapon"),
            equips: is("moveevent"),
            slots: u32::MAX,
            ..Self::default()
        }
    }

    pub fn read(&mut self, key: &str, value: &str) {
        let number = || value.parse().unwrap_or(0);
        match key {
            "weapontype" => self.weapon_type = weapon_type(value),
            "eventtype" => self.equips = self.equips && value.eq_ignore_ascii_case("equip"),
            "slot" => match slots_by_name(value) {
                Some(slots) => self.slots = slots,
                None => tracing::warn!("items.xml: unknown slot {value} in a script"),
            },
            "level" => self.level = number(),
            "vocation" => self.read_vocations(value),
            "unproperly" => self.unproperly = matches!(value, "1" | "true" | "yes"),
            "mana" => self.mana = number(),
            "breakchance" => self.break_chance = number().min(100) as u8,
            "action" => self.action = WeaponAction::by_name(value),
            "fromdamage" => self.from_damage = number() as i32,
            "todamage" => self.to_damage = number() as i32,
            "wandtype" => self.wand_element = element(value),
            "chain" => {
                let factor: f64 = value.parse().unwrap_or(0.0);
                self.chain_factor = (factor > 0.0).then_some(factor);
                self.chain_disabled = factor < 0.1;
            }
            _ => {}
        }
    }

    /// `Knight;true, Elite Knight`: the ones marked `true` are shown.
    fn read_vocations(&mut self, value: &str) {
        let mut shown = Vec::new();
        for entry in value.split(',') {
            let (name, show) = entry.split_once(';').unwrap_or((entry, ""));
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            self.vocations.push(name.to_string());
            if show.trim() == "true" {
                shown.push(format!("{}s", name.to_lowercase()));
            }
        }
        self.vocation_text = match shown.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            Some((last, _)) => last.clone(),
            None => String::new(),
        };
    }

    pub fn accepts_vocation(&self, name: &str) -> bool {
        self.vocations.is_empty() || self.vocations.iter().any(|own| own.eq_ignore_ascii_case(name))
    }
}

fn weapon_type(name: &str) -> Option<u8> {
    Some(match name.to_ascii_lowercase().as_str() {
        "sword" => 1,
        "club" => 2,
        "axe" => 3,
        "shield" | "spellbook" => 4,
        "distance" => 5,
        "wand" => 6,
        "ammo" | "ammunition" => 7,
        "missile" => 8,
        "fist" => 9,
        _ => return None,
    })
}

/// Element by the name used in the scripts of the wands.
pub fn element(name: &str) -> Option<CombatType> {
    Some(match name.to_ascii_lowercase().as_str() {
        "earth" => CombatType::EarthDamage,
        "ice" => CombatType::IceDamage,
        "energy" => CombatType::EnergyDamage,
        "fire" => CombatType::FireDamage,
        "death" => CombatType::DeathDamage,
        "holy" => CombatType::HolyDamage,
        _ => {
            tracing::warn!("items.xml: unknown wandtype {name}");
            return None;
        }
    })
}

/// What an item adds to one spell (C++ `Augment_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AugmentKind {
    Base,
    PowerfulImpact,
    StrongImpact,
    IncreasedDamage,
    Cooldown,
    CriticalExtraDamage,
    CriticalHitChance,
    LifeLeech,
    ManaLeech,
}

impl AugmentKind {
    fn by_name(name: &str) -> Option<Self> {
        // C++ `toPascalCase` joins the words: "mana leech" and "ManaLeech" are the same.
        Some(match name.to_ascii_lowercase().replace([' ', '_', '-'], "").as_str() {
            "base" => Self::Base,
            "powerfulimpact" => Self::PowerfulImpact,
            "strongimpact" => Self::StrongImpact,
            "increaseddamage" => Self::IncreasedDamage,
            "cooldown" => Self::Cooldown,
            "criticalextradamage" => Self::CriticalExtraDamage,
            "criticalhitchance" => Self::CriticalHitChance,
            "lifeleech" => Self::LifeLeech,
            "manaleech" => Self::ManaLeech,
            _ => return None,
        })
    }

    /// Value of the kinds the file may leave out.
    fn default_value(self) -> i32 {
        let key = match self {
            Self::IncreasedDamage => "augmentIncreasedDamagePercent",
            Self::PowerfulImpact => "augmentPowerfulImpactPercent",
            Self::StrongImpact => "augmentStrongImpactPercent",
            _ => return 0,
        };
        crate::config::get_integer(key) as i32
    }

    /// Raises the damage or the healing of the spell.
    pub fn is_damage(self) -> bool {
        matches!(
            self,
            Self::Base | Self::PowerfulImpact | Self::StrongImpact | Self::IncreasedDamage
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Augment {
    /// Lower case name of the spell.
    pub spell: String,
    pub kind: AugmentKind,
    value: Option<i32>,
}

impl Augment {
    pub fn new(spell: &str, kind: &str) -> Option<Self> {
        let Some(kind) = AugmentKind::by_name(kind) else {
            tracing::warn!("items.xml: unknown augment {kind}");
            return None;
        };
        Some(Self { spell: spell.to_lowercase(), kind, value: None })
    }

    pub fn set_value(&mut self, value: i32) {
        self.value = Some(value);
    }

    pub fn value(&self) -> i32 {
        self.value.unwrap_or_else(|| self.kind.default_value())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocations_marked_true_are_shown() {
        let mut script = ItemScript::new("moveevent;weapon");
        script.read("vocation", "Knight;true, Elite Knight,Paladin;true, Royal Paladin");
        assert!(script.is_weapon);
        assert_eq!(script.vocation_text, "knights and paladins");
        assert!(script.accepts_vocation("elite knight"));
        assert!(!script.accepts_vocation("Druid"));
    }

    #[test]
    fn chain_zero_turns_the_chain_off() {
        let mut script = ItemScript::new("weapon");
        script.read("chain", "0");
        assert!(script.chain_disabled && script.chain_factor.is_none());
        script.read("chain", "1.3");
        assert_eq!((script.chain_disabled, script.chain_factor), (false, Some(1.3)));
    }

    #[test]
    fn names_of_shots_and_ammunition() {
        assert_eq!(shoot_type("BurstArrow"), Some(7));
        assert_eq!(ammo_type("spectralbolt"), Some(1));
        assert_eq!(shoot_type("nothing"), None);
    }

    #[test]
    fn augment_names_have_spaces() {
        let mut augment = Augment::new("Avatar of Steel", "critical extra damage").expect("kind");
        augment.set_value(800);
        assert_eq!((augment.spell.as_str(), augment.value()), ("avatar of steel", 800));
        assert!(Augment::new("x", "unknown").is_none());
    }
}
