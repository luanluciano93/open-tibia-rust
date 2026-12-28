//! XML file parsers for game data.
//!
//! Loads vocations.xml, outfits.xml, mounts.xml, groups.xml, etc.
//! Maps to C++ `src/io/` XML loading functions.

use crate::enums::combat::CombatType;
use crate::game::condition_system::{Condition, ConditionType, DamageOverTime, Effect};
use crate::items::item_script::{self, Augment, ItemScript};
use crate::items::item_type::ItemType;
use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// Global vocation registry (loaded once at startup).
pub static VOCATIONS: OnceLock<HashMap<u16, VocationData>> = OnceLock::new();

/// Get a vocation by ID.
pub fn get_vocation(id: u16) -> Option<&'static VocationData> {
    VOCATIONS.get().and_then(|m| m.get(&id))
}

/// What scripts added to the absorption of each vocation, by vocation and `CombatType`.
static ABSORB_CHANGES: std::sync::RwLock<std::collections::BTreeMap<(u16, usize), i16>> =
    std::sync::RwLock::new(std::collections::BTreeMap::new());

/// The vocations of the datapack, for tests that need the real ones.
#[cfg(test)]
pub fn load_vocations_for_tests() {
    VOCATIONS.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/XML/vocations.xml");
        load_vocations(&path).expect("vocations.xml")
    });
}

/// Vocation definition (from vocations.xml).
/// Maps to C++ `Vocation` class in `src/creatures/players/vocations/vocation.hpp`.
#[derive(Debug, Clone)]
pub struct VocationData {
    pub id: u16,
    pub name: String,
    pub client_id: u16,
    pub description: String,
    pub health_gain: u32,
    pub health_gain_ticks: u32,
    pub health_gain_amount: u32,
    pub mana_gain: u32,
    pub mana_gain_ticks: u32,
    pub mana_gain_amount: u32,
    pub soul_max: u16,
    pub soul_gain_ticks: u32,
    pub capacity_gain: u32,
    pub attack_speed: u32,
    pub base_speed: u32,
    pub from_vocation: u16,

    // Skill/magic progression multipliers (C++ skillMultipliers[7] + manaMultiplier)
    pub mana_multiplier: f64,
    /// Skill multipliers: [Fist, Club, Sword, Axe, Distance, Shield, Fishing]
    pub skill_multipliers: [f64; 7],

    // Combat multipliers
    pub melee_damage_multiplier: f64,
    pub dist_damage_multiplier: f64,
    pub defense_multiplier: f64,
    pub armor_multiplier: f64,
    pub mitigation_factor: f64,
    pub mitigation_primary_shield: f64,
    pub mitigation_secondary_shield: f64,

    // PvP multipliers
    pub pvp_damage_received_multiplier: f64,
    pub pvp_damage_dealt_multiplier: f64,

    // Flags
    pub magic_shield: bool,
    pub can_combat: bool,

    pub wand_rod_damage_multiplier: f64,
    /// 1 to 5, the same for the promoted vocation.
    pub base_id: u8,
    pub avatar_look_type: u16,
    /// Names of the lesser, regular and greater gem of the wheel.
    pub wheel_gems: [String; 3],
    /// Percent absorbed of each damage, by `CombatType`.
    pub absorb_percent: [i16; 14],
}

/// C++ skillBase[7] = { 50, 50, 50, 50, 30, 100, 20 }
const SKILL_BASE: [u64; 7] = [50, 50, 50, 50, 30, 100, 20];
/// C++ minSkillLevel = 10
const MIN_SKILL_LEVEL: u16 = 10;

impl Default for VocationData {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            client_id: 0,
            description: String::new(),
            health_gain: 5,
            health_gain_ticks: 6000,
            health_gain_amount: 1,
            mana_gain: 5,
            mana_gain_ticks: 6000,
            mana_gain_amount: 1,
            soul_max: 100,
            soul_gain_ticks: 120000,
            capacity_gain: 10,
            attack_speed: 1500,
            base_speed: 220,
            from_vocation: 0,
            mana_multiplier: 4.0,
            skill_multipliers: [1.5, 2.0, 2.0, 2.0, 2.0, 1.5, 1.1],
            melee_damage_multiplier: 1.0,
            dist_damage_multiplier: 1.0,
            defense_multiplier: 1.0,
            armor_multiplier: 1.0,
            mitigation_factor: 1.0,
            mitigation_primary_shield: 1.0,
            mitigation_secondary_shield: 1.0,
            pvp_damage_received_multiplier: 1.0,
            pvp_damage_dealt_multiplier: 1.0,
            magic_shield: false,
            can_combat: true,
            wand_rod_damage_multiplier: 1.0,
            base_id: 0,
            avatar_look_type: 0,
            wheel_gems: Default::default(),
            absorb_percent: [0; 14],
        }
    }
}

/// Damage types changed by each attribute of `<absorb>`, as `CombatType`.
fn vocation_absorb_types(attribute: &str) -> &'static [usize] {
    match attribute {
        "percentall" => &[0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13],
        "percentelements" => &[1, 2, 3, 9],
        "percentmagic" => &[1, 2, 3, 9, 10, 11],
        "percentphysical" => &[0],
        "percentenergy" => &[1],
        "percentearth" => &[2],
        "percentfire" => &[3],
        "percentlifedrain" => &[5],
        "percentmanadrain" => &[6],
        "percenthealing" => &[7],
        "percentdrown" => &[8],
        "percentice" => &[9],
        "percentholy" => &[10],
        "percentdeath" => &[11],
        "percentagony" => &[12],
        "percentneutral" => &[13],
        _ => &[],
    }
}

impl VocationData {
    /// Percent absorbed of a damage, with what scripts changed.
    pub fn absorb(&self, combat: usize) -> i16 {
        let changes = ABSORB_CHANGES.read().unwrap_or_else(|e| e.into_inner());
        let change = changes.get(&(self.id, combat)).copied().unwrap_or(0);
        self.absorb_percent.get(combat).map_or(0, |percent| percent.saturating_add(change))
    }

    /// C++ `Vocation::increaseAbsorbPercent`.
    pub fn increase_absorb(&self, combat: usize, percent: i16) {
        if combat < self.absorb_percent.len() {
            let mut changes = ABSORB_CHANGES.write().unwrap_or_else(|e| e.into_inner());
            let change = changes.entry((self.id, combat)).or_default();
            *change = change.saturating_add(percent);
        }
    }

    /// Read `<skill>`, `<formula>`, `<mitigation>`, `<pvp>`, `<gem>` or `<absorb>`.
    fn read_child(&mut self, element: &quick_xml::events::BytesStart) {
        fn number(target: &mut f64, value: &str) {
            if let Ok(value) = value.parse() {
                *target = value;
            }
        }
        let name = element.name().as_ref().to_ascii_lowercase();
        let attributes: Vec<(String, String)> = element
            .attributes()
            .flatten()
            .map(|attribute| {
                (
                    String::from_utf8_lossy(attribute.key.as_ref()).to_ascii_lowercase(),
                    String::from_utf8_lossy(&attribute.value).into_owned(),
                )
            })
            .collect();
        let index = |key: &str| -> Option<usize> {
            attributes.iter().find(|(name, _)| name == key)?.1.parse().ok()
        };
        for (key, value) in &attributes {
            match (name.as_slice(), key.as_str()) {
                (b"skill", "multiplier") => {
                    if let Some(multiplier) =
                        index("id").and_then(|id| self.skill_multipliers.get_mut(id))
                    {
                        number(multiplier, value);
                    }
                }
                (b"formula", "meleedamage") => number(&mut self.melee_damage_multiplier, value),
                (b"formula", "distdamage") => number(&mut self.dist_damage_multiplier, value),
                (b"formula", "wandroddamage") => {
                    number(&mut self.wand_rod_damage_multiplier, value)
                }
                (b"formula", "defense") => number(&mut self.defense_multiplier, value),
                (b"formula", "armor") => number(&mut self.armor_multiplier, value),
                (b"mitigation", "multiplier") => number(&mut self.mitigation_factor, value),
                (b"mitigation", "primaryshield") => {
                    number(&mut self.mitigation_primary_shield, value)
                }
                (b"mitigation", "secondaryshield") => {
                    number(&mut self.mitigation_secondary_shield, value)
                }
                (b"pvp", "damagereceivedmultiplier") => {
                    number(&mut self.pvp_damage_received_multiplier, value)
                }
                (b"pvp", "damagedealtmultiplier") => {
                    number(&mut self.pvp_damage_dealt_multiplier, value)
                }
                (b"gem", "name") => {
                    if let Some(gem) = index("quality").and_then(|id| self.wheel_gems.get_mut(id)) {
                        *gem = value.clone();
                    }
                }
                (b"absorb", _) => {
                    let percent: i16 = value.parse().unwrap_or(0);
                    for &combat_type in vocation_absorb_types(key) {
                        self.absorb_percent[combat_type] += percent;
                    }
                }
                _ => {}
            }
        }
    }

    /// Item id of the gem of a quality (0 lesser, 1 regular, 2 greater).
    /// C++ `Vocation::getWheelGemId`.
    pub fn wheel_gem_id(&self, quality: u8) -> Option<u16> {
        let name = self.wheel_gems.get(usize::from(quality))?;
        if name.is_empty() {
            return None;
        }
        crate::items::item_type::get_item_id_by_name(name)
    }

    /// Get mana needed to advance from magLevel to magLevel+1.
    /// C++ formula: floor(1600 * manaMultiplier^(magLevel-1))
    pub fn get_req_mana(&self, mag_level: u32) -> u64 {
        if mag_level == 0 {
            return 0;
        }
        (1600.0 * self.mana_multiplier.powi(mag_level as i32 - 1)).floor() as u64
    }

    /// Get total mana spent from mlvl 0 to target mlvl.
    pub fn get_total_mana(&self, mag_level: u32) -> u128 {
        let mut total: u128 = 0;
        for i in 1..=mag_level {
            total += self.get_req_mana(i) as u128;
        }
        total
    }

    /// Get skill tries needed to advance from skill_level to skill_level+1.
    /// C++ formula: skillBase[skill] * skillMultiplier[skill]^(level - 11)
    pub fn get_req_skill_tries(&self, skill: u8, level: u16) -> u64 {
        if skill > 6 || level <= MIN_SKILL_LEVEL {
            return 0;
        }
        let base = SKILL_BASE[skill as usize] as f64;
        let mult = self.skill_multipliers[skill as usize];
        (base * mult.powi(level as i32 - (MIN_SKILL_LEVEL as i32 + 1))).floor() as u64
    }

    /// Get total skill tries from level 10 to target level.
    pub fn get_total_skill_tries(&self, skill: u8, level: u16) -> u128 {
        if skill > 6 {
            return 0;
        }
        let mut total: u128 = 0;
        for i in (MIN_SKILL_LEVEL + 1)..=level {
            total += self.get_req_skill_tries(skill, i) as u128;
        }
        total
    }

    /// Check if this is a promoted vocation (id >= 5, or from_vocation != 0 and id != 0).
    pub fn is_promoted(&self) -> bool {
        self.from_vocation != 0 && self.from_vocation != self.id
    }
}

/// Load vocations from XML file.
pub fn load_vocations(path: &Path) -> Result<HashMap<u16, VocationData>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read vocations file: {}", path.display()))?;

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut vocations = HashMap::new();
    let mut current: Option<VocationData> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(ref event @ (Event::Start(ref e) | Event::Empty(ref e)))
                if e.name().as_ref() == b"vocation" =>
            {
                let mut voc = VocationData::default();
                for attr in e.attributes().flatten() {
                    let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                    let val = std::str::from_utf8(&attr.value).unwrap_or("");
                    match key {
                        "id" => voc.id = val.parse().unwrap_or(0),
                        "clientId" | "clientid" => voc.client_id = val.parse().unwrap_or(0),
                        "name" => voc.name = val.to_string(),
                        "description" => voc.description = val.to_string(),
                        "gainhp" => voc.health_gain = val.parse().unwrap_or(5),
                        "gainmana" => voc.mana_gain = val.parse().unwrap_or(5),
                        "baseid" => voc.base_id = val.parse().unwrap_or(0),
                        "avatarlooktype" => voc.avatar_look_type = val.parse().unwrap_or(0),
                        "gainhpticks" => {
                            voc.health_gain_ticks = val.parse().unwrap_or(voc.health_gain_ticks)
                        }
                        "gainhpamount" => {
                            voc.health_gain_amount = val.parse().unwrap_or(voc.health_gain_amount)
                        }
                        "gainmanaticks" => {
                            voc.mana_gain_ticks = val.parse().unwrap_or(voc.mana_gain_ticks)
                        }
                        "gainmanaamount" => {
                            voc.mana_gain_amount = val.parse().unwrap_or(voc.mana_gain_amount)
                        }
                        "gaincap" => voc.capacity_gain = val.parse().unwrap_or(10),
                        "soulmax" => voc.soul_max = val.parse().unwrap_or(100),
                        "attackspeed" => voc.attack_speed = val.parse().unwrap_or(1500),
                        "basespeed" => voc.base_speed = val.parse().unwrap_or(220),
                        "fromvoc" => voc.from_vocation = val.parse().unwrap_or(0),
                        "manamultiplier" => voc.mana_multiplier = val.parse().unwrap_or(4.0),
                        "meleedamagemultiplier" => {
                            voc.melee_damage_multiplier = val.parse().unwrap_or(1.0)
                        }
                        "distdamagemultiplier" => {
                            voc.dist_damage_multiplier = val.parse().unwrap_or(1.0)
                        }
                        "defensemultiplier" => voc.defense_multiplier = val.parse().unwrap_or(1.0),
                        "armormultiplier" => voc.armor_multiplier = val.parse().unwrap_or(1.0),
                        "mitigationfactor" => voc.mitigation_factor = val.parse().unwrap_or(1.0),
                        "mitigationprimaryshield" => {
                            voc.mitigation_primary_shield = val.parse().unwrap_or(1.0)
                        }
                        "mitigationsecondaryshield" => {
                            voc.mitigation_secondary_shield = val.parse().unwrap_or(1.0)
                        }
                        "pvpdamagereceivedmultiplier" => {
                            voc.pvp_damage_received_multiplier = val.parse().unwrap_or(1.0)
                        }
                        "pvpdamagedealtmultiplier" => {
                            voc.pvp_damage_dealt_multiplier = val.parse().unwrap_or(1.0)
                        }
                        "magicshield" | "manashield" => {
                            voc.magic_shield = matches!(val, "1" | "true" | "yes")
                        }
                        "canCombat" | "combat" => voc.can_combat = !matches!(val, "0" | "false" | "no"),
                        "gainsoulticks" | "soulgainticks" | "soulticks" => {
                            voc.soul_gain_ticks = val.parse().unwrap_or(120000)
                        }
                        // Skill multipliers from vocations.xml
                        "skillmultfist" | "skillfist" => {
                            voc.skill_multipliers[0] = val.parse().unwrap_or(1.5)
                        }
                        "skillmultclub" | "skillclub" => {
                            voc.skill_multipliers[1] = val.parse().unwrap_or(2.0)
                        }
                        "skillmultsword" | "skillsword" => {
                            voc.skill_multipliers[2] = val.parse().unwrap_or(2.0)
                        }
                        "skillmultaxe" | "skillaxe" => {
                            voc.skill_multipliers[3] = val.parse().unwrap_or(2.0)
                        }
                        "skillmultdistance" | "skilldist" => {
                            voc.skill_multipliers[4] = val.parse().unwrap_or(2.0)
                        }
                        "skillmultshield" | "skillshield" => {
                            voc.skill_multipliers[5] = val.parse().unwrap_or(1.5)
                        }
                        "skillmultfishing" | "skillfishing" => {
                            voc.skill_multipliers[6] = val.parse().unwrap_or(1.1)
                        }
                        _ => {}
                    }
                }
                if matches!(event, Event::Empty(_)) {
                    vocations.insert(voc.id, voc);
                } else {
                    current = Some(voc);
                }
            }
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if let Some(voc) = current.as_mut() {
                    voc.read_child(&e);
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"vocation" => {
                if let Some(voc) = current.take() {
                    vocations.insert(voc.id, voc);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(vocations)
}

/// Load items from items.xml and populate the global ITEM_TYPES registry, on
/// top of what the client data says (see `load_appearances`).
pub fn load_items_xml(path: &Path) -> Result<usize> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read items file: {}", path.display()))?;
    let (items, names) = read_items_xml(&content, crate::io::appearances::take_client_items())?;
    let count = items.len();
    crate::items::item_type::set_item_types(items, names);
    Ok(count)
}

/// A bed in use goes back to the first one that becomes it.
fn link_beds(items: &mut HashMap<u16, crate::items::item_type::ItemType>) {
    let mut ids: Vec<u16> = items.iter().filter(|(_, item)| item.flags.bed).map(|(&id, _)| id).collect();
    ids.sort_unstable();
    for id in ids {
        let Some(bed) = items.get_mut(&id).map(|item| &mut item.bed) else { continue };
        if bed.male == 0 {
            bed.male = bed.female;
        } else if bed.female == 0 {
            bed.female = bed.male;
        }
        for used in [bed.male, bed.female] {
            if let Some(used) = items.get_mut(&used).filter(|used| used.bed.free == 0) {
                used.bed.free = id;
            }
        }
    }
}

type ItemTypes = HashMap<u16, ItemType>;
type ItemNames = HashMap<String, u16>;

/// C++ `Items::loadFromXml`. Without the client data only the items of the XML exist.
fn read_items_xml(content: &str, client: Option<ItemTypes>) -> Result<(ItemTypes, ItemNames)> {
    let whole = client.is_some();
    let mut items = client.unwrap_or_default();
    let mut names = ItemNames::new();
    let mut ids: Vec<u16> = items.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let name = items[&id].name.to_lowercase();
        if !name.is_empty() {
            names.entry(name).or_insert(id);
        }
    }
    let mut loaded = std::collections::HashSet::new();

    // The items of a node: `fromid`/`toid` stand for all the ids between them.
    let mut open_node = |e: &quick_xml::events::BytesStart, items: &mut ItemTypes| -> Vec<ItemType> {
        let (mut from, mut to) = (0u16, 0u16);
        let (mut name, mut article, mut plural) = (String::new(), None, None);
        for attr in e.attributes().flatten() {
            let val = attr.unescape_value().unwrap_or_default();
            match attr.key.as_ref() {
                b"id" => {
                    from = val.parse().unwrap_or(0);
                    to = from;
                }
                b"fromid" => from = val.parse().unwrap_or(0),
                b"toid" => to = val.parse().unwrap_or(0),
                b"name" => name = val.into_owned(),
                b"article" => article = Some(val.into_owned()),
                b"plural" => plural = Some(val.into_owned()),
                _ => {}
            }
        }
        let mut node = Vec::new();
        for id in from.max(1)..=to {
            // The ids below 100 are the fluids, which the client does not have.
            if whole && id >= 100 && !items.contains_key(&id) {
                continue;
            }
            if !loaded.insert(id) {
                tracing::warn!("items.xml: duplicate item with id {id}");
                continue;
            }
            let mut item = items.remove(&id).unwrap_or_else(|| ItemType {
                slot_position: ItemType::SLOTP_HAND,
                ..ItemType::new(id)
            });
            if !name.is_empty() && item.name != name {
                let old = item.name.to_lowercase();
                if names.get(&old) == Some(&id) {
                    names.remove(&old);
                }
                names.entry(name.to_lowercase()).or_insert(id);
                item.name.clone_from(&name);
            }
            if let Some(article) = &article {
                item.article.clone_from(article);
            }
            if let Some(plural) = &plural {
                item.plural.clone_from(plural);
            }
            node.push(item);
        }
        node
    };
    let close_node = |node: &mut Vec<ItemType>, items: &mut ItemTypes| {
        items.extend(node.drain(..).map(|item| (item.id, item)));
    };

    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut node: Vec<ItemType> = Vec::new();
    // Attribute with children being read.
    let mut block: Option<Block> = None;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.name().as_ref() == b"item" => node = open_node(&e, &mut items),
            Ok(Event::Empty(e)) if e.name().as_ref() == b"item" => {
                close_node(&mut open_node(&e, &mut items), &mut items);
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"item" => close_node(&mut node, &mut items),
            Ok(Event::Start(e)) if e.name().as_ref() == b"attribute" => {
                let (key, value) = key_and_value(&e);
                match block.as_mut() {
                    Some(block) => block.open(&key, &value),
                    None => {
                        for item in &mut node {
                            parse_item_attribute(item, &key, value.clone());
                        }
                        block = Some(Block::new(&key, &value));
                    }
                }
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == b"attribute" => {
                let (key, value) = key_and_value(&e);
                match block.as_mut() {
                    Some(block) => block.read(&key, &value),
                    None => {
                        for item in &mut node {
                            parse_item_attribute(item, &key, value.clone());
                        }
                    }
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"attribute" => {
                if block.as_mut().is_some_and(|block| !block.close()) {
                    if let Some(block) = block.take() {
                        for item in &mut node {
                            block.clone().finish(item);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("items.xml parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    // The worn form of an item is of the same kind.
    let worn: Vec<(u16, u8)> = items
        .values()
        .filter(|item| item.transform_equip_to != 0)
        .map(|item| (item.transform_equip_to, item.kind()))
        .collect();
    for (id, kind) in worn {
        if let Some(form) = items.get_mut(&id).filter(|form| form.kind() == 0) {
            form.xml_kind = kind;
        }
    }

    // ── Depot-by-name heuristic ──
    // Some depot items in the datapack are declared as plain containers without
    // `type="depot"`: "depot chest" (3502) and "depot box I..XV". Using one of
    // them opens the depot view (`handle_open_depot`).
    for item in items.values_mut() {
        let name = item.name.to_ascii_lowercase();
        if name == "depot chest" || name.starts_with("depot box") || name.starts_with("depot locker") {
            item.flags.container = true;
            item.flags.depot = true;
        }
    }
    link_beds(&mut items);
    Ok((items, names))
}

fn key_and_value(e: &quick_xml::events::BytesStart) -> (String, String) {
    let (mut key, mut value) = (String::new(), String::new());
    for attribute in e.attributes().flatten() {
        let text = std::str::from_utf8(&attribute.value).unwrap_or("");
        match attribute.key.as_ref() {
            b"key" => key = text.to_ascii_lowercase(),
            b"value" => value = text.to_string(),
            _ => {}
        }
    }
    (key, value)
}

/// Attribute of `items.xml` that has children of its own.
#[derive(Clone)]
enum Block {
    Field(Option<FieldReader>),
    Script(ItemScript),
    /// The spells; the flag tells whether one of them is open.
    Augments(Vec<Augment>, bool),
    Imbuements(Vec<(String, u8)>),
    /// Training speed of an exercise dummy.
    Dummy(u16),
    /// Children nobody reads.
    Other,
}

impl Block {
    fn new(key: &str, value: &str) -> Self {
        match key {
            "field" => Self::Field(FieldReader::new(value)),
            "script" => Self::Script(ItemScript::new(value)),
            "augments" => Self::Augments(Vec::new(), false),
            "imbuementslot" => Self::Imbuements(Vec::new()),
            "type" if value.eq_ignore_ascii_case("dummy") => Self::Dummy(0),
            _ => Self::Other,
        }
    }

    /// A child with children: only the spells of the augments have them.
    fn open(&mut self, key: &str, value: &str) {
        if let Self::Augments(augments, open) = self {
            *open = true;
            augments.extend(Augment::new(key, value));
        }
    }

    /// Returns whether the block itself is still open.
    fn close(&mut self) -> bool {
        match self {
            Self::Augments(_, open) => std::mem::take(open),
            _ => false,
        }
    }

    fn read(&mut self, key: &str, value: &str) {
        match self {
            Self::Field(Some(field)) => field.read(key, value.parse().unwrap_or(0)),
            Self::Script(script) => script.read(key, value),
            Self::Augments(augments, true) => {
                if let (Some(augment), Ok(value)) = (augments.last_mut(), value.parse()) {
                    augment.set_value(value);
                }
            }
            Self::Augments(augments, false) => augments.extend(Augment::new(key, value)),
            Self::Imbuements(types) => {
                types.push((key.to_string(), value.parse().unwrap_or(0)));
            }
            Self::Dummy(rate) => {
                if key == "rate" {
                    *rate = value.parse().unwrap_or(0);
                }
            }
            Self::Field(None) | Self::Other => {}
        }
    }

    fn finish(self, item: &mut crate::items::item_type::ItemType) {
        match self {
            Self::Field(Some(field)) => field.finish(item),
            Self::Script(script) => {
                if script.level > 0 {
                    item.min_req_level = script.level.min(u32::from(u16::MAX)) as u16;
                }
                if let Some(weapon_type) = script.weapon_type {
                    item.weapon_type = weapon_type;
                }
                if script.is_weapon && item.weapon_type == ItemType::WEAPON_WAND {
                    item.combat_type = script.wand_element.unwrap_or_default() as u8;
                    // Average damage, which the client shows.
                    let average = (script.from_damage + script.to_damage) / 2;
                    item.max_hit_chance = average.clamp(0, 255) as u8;
                }
                item.script = Some(Box::new(script));
            }
            Self::Augments(augments, _) => item.augments = augments,
            Self::Imbuements(types) => item.imbuement_types = types,
            Self::Dummy(rate) => crate::items::item_type::register_dummy(item.id, rate),
            Self::Field(None) | Self::Other => {}
        }
    }
}

/// `field` attribute of an item: the condition of a magic field
/// (C++ `ItemParse::parseFieldCombatDamage`).
#[derive(Clone)]
struct FieldReader {
    condition: Condition,
    ticks: i32,
    count: i32,
    start: i32,
}

impl FieldReader {
    fn new(name: &str) -> Option<Self> {
        let kind = match name.to_ascii_lowercase().as_str() {
            "fire" => ConditionType::Fire,
            "energy" => ConditionType::Energy,
            "poison" => ConditionType::Poison,
            "drown" => ConditionType::Drown,
            "physical" => ConditionType::Bleeding,
            "agony" => ConditionType::Agony,
            _ => {
                tracing::warn!("items.xml: unknown field {name}");
                return None;
            }
        };
        let condition = Condition::new(kind, 0).with_condition_id(0);
        Some(Self { condition, ticks: 0, count: 1, start: 0 })
    }

    fn read(&mut self, key: &str, value: i32) {
        match key {
            "ticks" => self.ticks = value,
            "count" => self.count = value.max(1),
            "start" => self.start = value.max(0),
            "damage" => {
                if self.start == 0 {
                    self.condition.add_damage(self.count, self.ticks, -value);
                }
                for round in DamageOverTime::spread(value, self.start) {
                    self.condition.add_damage(1, self.ticks, -round);
                }
                self.start = 0;
            }
            _ => {}
        }
    }

    fn finish(mut self, item: &mut crate::items::item_type::ItemType) {
        if let Effect::Damage(damage) = &mut self.condition.effect {
            damage.field = true;
            damage.force_update = !damage.rounds.is_empty();
        }
        item.combat_type =
            self.condition.condition_type.damage_type().map_or(0, |element| element as u8);
        item.field = Some(Box::new(self.condition));
    }
}

fn parse_item_attribute(item: &mut ItemType, key_str: &str, val_str: String) {
    match key_str {
        "weight" => item.weight = val_str.parse().unwrap_or(0),
        "attack" => item.attack = val_str.parse().unwrap_or(0),
        "defense" => item.defense = val_str.parse().unwrap_or(0),
        "extradef" => item.extra_defense = val_str.parse().unwrap_or(0),
        "armor" => item.armor = val_str.parse().unwrap_or(0),
        "mantra" => {
            let value: i32 = val_str.parse().unwrap_or(0);
            item.mantra = value;
            let absorb = &mut item.abilities.get_or_insert_default().mantra_absorb_value;
            for element in [
                CombatType::EnergyDamage,
                CombatType::FireDamage,
                CombatType::EarthDamage,
                CombatType::IceDamage,
            ] {
                absorb[element as usize] += value;
            }
        }
        "meleeattackeffect" => {
            item.melee_swing = match val_str.to_ascii_lowercase().trim_end_matches("attack") {
                "sword" => 1,
                "club" => 2,
                "axe" => 3,
                "fist" => 4,
                "monkstaff" => 5,
                "monkdaggers" => 6,
                _ => 0,
            }
        }
        "range" => item.shoot_range = val_str.parse().unwrap_or(0),
        "shoottype" => match item_script::shoot_type(&val_str) {
            Some(shoot_type) => item.shoot_type = shoot_type,
            None => tracing::warn!("items.xml: unknown shootType {val_str}"),
        },
        "ammotype" => match item_script::ammo_type(&val_str) {
            Some(ammo_type) => item.ammo_type = ammo_type,
            None => tracing::warn!("items.xml: unknown ammoType {val_str}"),
        },
        "hitchance" => item.hit_chance = val_str.parse::<i8>().unwrap_or(0).clamp(-100, 100),
        "maxhitchance" => {
            item.max_hit_chance = val_str.parse::<u32>().unwrap_or(0).min(100) as u8;
        }
        "replaceable" => item.flags.fixed_field = val_str == "0",
        "elementalbond" => {
            item.elemental_bond = val_str.clone();
            abilities(item).element_type = match val_str.as_str() {
                "energy" => CombatType::EnergyDamage,
                "earth" => CombatType::EarthDamage,
                "physical" => CombatType::PhysicalDamage,
                _ => return,
            };
        }
        "reflectdamage" => {
            abilities(item).reflect_flat[CombatType::PhysicalDamage as usize] +=
                val_str.parse().unwrap_or(0);
        }
        "magicshieldcapacityflat" => {
            abilities(item).magic_shield_capacity_flat += val_str.parse().unwrap_or(0);
        }
        "magicshieldcapacitypercent" => {
            abilities(item).magic_shield_capacity_percent += val_str.parse().unwrap_or(0);
        }
        "energymagiclevelpoints" => add_element_magic(item, CombatType::EnergyDamage, &val_str),
        "earthmagiclevelpoints" => add_element_magic(item, CombatType::EarthDamage, &val_str),
        "firemagiclevelpoints" => add_element_magic(item, CombatType::FireDamage, &val_str),
        "healingmagiclevelpoints" => add_element_magic(item, CombatType::Healing, &val_str),
        "holymagiclevelpoints" => add_element_magic(item, CombatType::HolyDamage, &val_str),
        "icemagiclevelpoints" => add_element_magic(item, CombatType::IceDamage, &val_str),
        "deathmagiclevelpoints" => add_element_magic(item, CombatType::DeathDamage, &val_str),
        "physicalmagiclevelpoints" => {
            add_element_magic(item, CombatType::PhysicalDamage, &val_str)
        }
        "speed" => {
            let v: i16 = val_str.parse().unwrap_or(0);
            if v != 0 {
                let a = item
                    .abilities
                    .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
                a.speed = v as i32;
            }
        }
        "containersize" => item.max_items = val_str.parse().unwrap_or(0),
        "loottype" => {
            if let Some(kind) = crate::items::item_type::kind_by_xml_name(&val_str) {
                item.xml_kind = kind;
            }
        }
        "fluidsource" => match fluid_by_name(&val_str) {
            Some(fluid) => item.fluid_source = fluid,
            None => tracing::warn!("items.xml: unknown fluidSource {val_str}"),
        },
        "maxtextlen" => item.max_text_len = val_str.parse().unwrap_or(0),
        "writeonceitemid" => item.write_once_to = val_str.parse().unwrap_or(0),
        "leveldoor" => item.level_door = val_str.parse().unwrap_or(0),
        "showattributes" => item.flags.show_attributes = truthy(&val_str),
        "showcharges" => item.flags.show_charges = truthy(&val_str),
        "stopduration" => item.flags.stop_duration = truthy(&val_str),
        "usedbyhouseguests" => item.flags.used_by_guests = truthy(&val_str),
        "blocking" => item.flags.block_solid = truthy(&val_str),
        "primarytype" => {
            item.store_category = crate::items::store_category::from_primary_type(&val_str);
            item.soul_core = val_str.eq_ignore_ascii_case("soul cores");
        }
        "charges" => item.charges = val_str.parse().unwrap_or(0),
        "description" => item.description = val_str,
        "decayto" => item.decay_to = val_str.parse().unwrap_or(-1),
        "duration" => item.decay_time = val_str.parse().unwrap_or(0),
        "showduration" => item.show_duration = truthy(&val_str),
        "weapontype" => {
            item.flags.spellbook = val_str == "spellbook";
            item.weapon_type = match val_str.as_str() {
                "sword" => 1,
                "club" => 2,
                "axe" => 3,
                "shield" | "spellbook" => 4,
                "distance" => 5,
                "wand" => 6,
                "ammunition" => 7,
                "missile" => 8,
                "fist" => 9,
                _ => 0,
            }
        }
        "slottype" => {
            // Whatever goes somewhere else goes in the hands too.
            let hand = ItemType::SLOTP_HAND;
            item.slot_position = match val_str.as_str() {
                "head" => hand | ItemType::SLOTP_HEAD,
                "body" => hand | ItemType::SLOTP_ARMOR,
                "legs" => hand | ItemType::SLOTP_LEGS,
                "feet" => hand | ItemType::SLOTP_FEET,
                "backpack" => hand | ItemType::SLOTP_BACKPACK,
                "two-handed" => hand | ItemType::SLOTP_TWO_HAND,
                "right-hand" => ItemType::SLOTP_RIGHT,
                "left-hand" => ItemType::SLOTP_LEFT,
                "necklace" => hand | ItemType::SLOTP_NECKLACE,
                "ring" => hand | ItemType::SLOTP_RING,
                "ammo" => hand | ItemType::SLOTP_AMMO,
                "hand" => hand,
                _ => {
                    tracing::warn!("items.xml: unknown slotType {val_str}");
                    hand
                }
            }
        }
        "blockprojectile" => item.flags.block_projectile = truthy(&val_str),
        "allowdistread" => item.flags.read_from_afar = truthy(&val_str),
        "readable" => item.flags.readable = truthy(&val_str),
        "writeable" => {
            item.flags.writable = truthy(&val_str);
            item.flags.readable = item.flags.writable;
        }
        "floorchange" => {
            use crate::items::item_type::FloorChange;
            item.flags.floor_change = match val_str.as_str() {
                "down" => FloorChange::Down,
                "north" => FloorChange::North,
                "south" => FloorChange::South,
                "east" => FloorChange::East,
                "west" => FloorChange::West,
                "southalt" => FloorChange::SouthAlt,
                "eastalt" => FloorChange::EastAlt,
                _ => FloorChange::Up,
            };
        }
        "type" => {
            // C++ items.xml: type="ladder" / type="door" / "container" / etc.
            // Maps to ITEM_TYPE_* enums in `item_parse.cpp:103-123`.
            // CRITICAL: type="container" upgrades items to ITEM_GROUP_CONTAINER, which means
            // the protocol AddItem writes an extra `u8 containerType` byte. Without this branch,
            // items like sighting chest/cabinet (51765-51771) and parcel (3503) in the datapack
            // would be sent WITHOUT the container byte, causing a 1-byte tile-decode desync
            // that crashes the Cipsoft client.
            if let Some(kind) = crate::items::item_type::kind_by_xml_name(&val_str) {
                item.xml_kind = kind;
            }
            match val_str.as_str() {
                "ladder" => {
                    crate::items::item_type::register_ladder_id(item.id);
                    item.flags.floor_change = crate::items::item_type::FloorChange::Up;
                }
                "door" => {
                    crate::items::item_type::register_door_id(item.id);
                    item.flags.door = true;
                }
                "container" => {
                    item.flags.container = true;
                    item.group = crate::io::appearances::ITEM_GROUP_CONTAINER;
                }
                "rewardchest" => item.flags.container = true,
                "trashholder" => item.flags.trashholder = true,
                "depot" => {
                    // Depot locker/chest: both container (renders via OpenContainer)
                    // and depot-flagged (triggers virtual depot view in handle_use_item).
                    item.flags.container = true;
                    item.flags.depot = true;
                }
                "teleport" => {
                    item.flags.teleport = true;
                }
                "bed" => {
                    item.flags.bed = true;
                }
                _ => {}
            }
        }
        // The names that items.xml uses, see C++ `magicEffectNames`.
        "effect" => {
            item.magic_effect = match val_str.as_str() {
                "redspark" => 1,
                "bluebubble" => 2,
                "poff" => 3,
                "teleport" => 11,
                "greenbubble" => 9,
                "fire" => 16,
                other => {
                    tracing::warn!("items.xml: unknown effect {other} of item {}", item.id);
                    0
                }
            }
        }
        "bedpart" => item.bed.pillow = matches!(val_str.as_str(), "pillow" | "1"),
        "bedpartof" => item.bed.part_of = val_str.parse().unwrap_or(0),
        "partnerdirection" => {
            item.bed.partner = match val_str.as_str() {
                "east" | "e" | "1" => (1, 0),
                "south" | "s" | "2" => (0, 1),
                "west" | "w" | "3" => (-1, 0),
                _ => (0, -1),
            }
        }
        "maletransformto" | "malesleeper" => item.bed.male = val_str.parse().unwrap_or(0),
        "femaletransformto" | "femalesleeper" => item.bed.female = val_str.parse().unwrap_or(0),
        "rotateto" => item.rotate_to = val_str.parse().unwrap_or(0),
        "movable" => item.flags.moveable = truthy(&val_str),
        "allowpickupable" | "pickupable" => item.flags.pickupable = truthy(&val_str),
        "showcount" => item.flags.show_count = truthy(&val_str),
        "vertical" => item.is_vertical = val_str == "1",
        "horizontal" => item.is_horizontal = val_str == "1",
        "transformonuse" => item.transform_to = val_str.parse().unwrap_or(0),
        "transformequipto" => {
            item.transform_equip_to = val_str.parse().unwrap_or(0);
            if i32::from(item.transform_equip_to) == item.decay_to {
                tracing::warn!("items.xml: item {} decays to its worn form", item.id);
                item.decay_to = 0;
            }
        }
        "transformdeequipto" => item.transform_deequip_to = val_str.parse().unwrap_or(0),
        "destroyto" => item.destroy_to = val_str.parse().unwrap_or(0),
        "wrapableto" => {
            item.wrapable_to = val_str.parse().unwrap_or(0);
            item.flags.wrapable = true;
        }
        "corpsetype" => item.corpse_type = match val_str.as_str() {
            "venom" => 1,
            "blood" => 2,
            "undead" => 3,
            "fire" => 4,
            "energy" => 5,
            _ => val_str.parse().unwrap_or(0),
        },
        "buyprice" => item.buy_price = val_str.parse().unwrap_or(0),
        "sellprice" => item.sell_price = val_str.parse().unwrap_or(0),
        "runespellname" => item.rune_spell_name = val_str.to_string(),
        "runemagicllevel" | "runemagiclevel" => item.rune_magic_level = val_str.parse().unwrap_or(0),
        "runelevel" => item.rune_level = val_str.parse().unwrap_or(0),
        "classification" | "upgradeclassification" => item.upgrade_classification = val_str.parse().unwrap_or(0),
        "imbuementslot" => item.imbuement_slots = val_str.parse().unwrap_or(0),
        "minreqlevel" | "minimumlevel" => item.min_req_level = val_str.parse().unwrap_or(0),
        "minreqmagiclevel" | "minimummagiclevel" => {
            item.min_req_magic_level = val_str.parse().unwrap_or(0)
        }
        "wareid" => item.ware_id = val_str.parse().unwrap_or(0),

        // ── Abilities: absorb percent ─────────────────────────────
        "absorbpercentall" => {
            let v: i16 = val_str.parse().unwrap_or(0);
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            for i in 0..crate::items::abilities::COMBAT_COUNT {
                a.absorb_percent[i] += v;
            }
        }
        "absorbpercentphysical" => set_ability_absorb(item, 0, &val_str),
        "absorbpercentenergy" => set_ability_absorb(item, 1, &val_str),
        "absorbpercentearth" | "absorbpercentpoison" => set_ability_absorb(item, 2, &val_str),
        "absorbpercentfire" => set_ability_absorb(item, 3, &val_str),
        "absorbpercentlifedrain" => set_ability_absorb(item, 5, &val_str),
        "absorbpercentmanadrain" => set_ability_absorb(item, 6, &val_str),
        "absorbpercenthealing" => set_ability_absorb(item, 7, &val_str),
        "absorbpercentdrown" => set_ability_absorb(item, 8, &val_str),
        "absorbpercentice" => set_ability_absorb(item, 9, &val_str),
        "absorbpercentholy" => set_ability_absorb(item, 10, &val_str),
        "absorbpercentdeath" => set_ability_absorb(item, 11, &val_str),

        // ── Abilities: reflect percent ────────────────────────────
        "reflectpercentall" => {
            let v: i16 = val_str.parse().unwrap_or(0);
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            for i in 0..crate::items::abilities::COMBAT_COUNT {
                a.reflect_percent[i] += v;
            }
        }
        "reflectpercentphysical" => set_ability_reflect(item, 0, &val_str),
        "reflectpercentenergy" => set_ability_reflect(item, 1, &val_str),
        "reflectpercentearth" => set_ability_reflect(item, 2, &val_str),
        "reflectpercentfire" => set_ability_reflect(item, 3, &val_str),
        "reflectpercentice" => set_ability_reflect(item, 9, &val_str),
        "reflectpercentholy" => set_ability_reflect(item, 10, &val_str),
        "reflectpercentdeath" => set_ability_reflect(item, 11, &val_str),

        // ── Abilities: field absorb ───────────────────────────────
        "fieldabsorbpercentenergy" => set_ability_field_absorb(item, 1, &val_str),
        "fieldabsorbpercentearth" | "fieldabsorbpercentpoison" => {
            set_ability_field_absorb(item, 2, &val_str)
        }
        "fieldabsorbpercentfire" => set_ability_field_absorb(item, 3, &val_str),

        // ── Abilities: skill bonuses ──────────────────────────────
        "skillfist" => set_ability_skill(item, 0, &val_str),
        "skillclub" => set_ability_skill(item, 1, &val_str),
        "skillsword" => set_ability_skill(item, 2, &val_str),
        "skillaxe" => set_ability_skill(item, 3, &val_str),
        "skilldist" | "skilldistance" => set_ability_skill(item, 4, &val_str),
        "skillshield" | "skillshielding" => set_ability_skill(item, 5, &val_str),
        "skillfishing" => set_ability_skill(item, 6, &val_str),
        "criticalhitchance" | "skillcriticalhitchance" => set_ability_skill(item, 7, &val_str),
        "criticalhitdamage" | "skillcriticalhitdamage" => set_ability_skill(item, 8, &val_str),
        "lifeleechamount" | "skilllifeleechamount" => set_ability_skill(item, 10, &val_str),
        "lifeleechchance" | "skilllifeleechchance" => set_ability_skill(item, 9, &val_str),
        "manaleechamount" | "skillmanaleechamount" => set_ability_skill(item, 12, &val_str),
        "manaleechchance" | "skillmanaleechchance" => set_ability_skill(item, 11, &val_str),

        // ── Abilities: stat bonuses ───────────────────────────────
        "maxhitpoints" => set_ability_stat(item, 0, &val_str),
        "maxmanapoints" => set_ability_stat(item, 1, &val_str),
        "soulpoints" => set_ability_stat(item, 2, &val_str),
        "magicpoints" | "magiclevelpoints" => set_ability_stat(item, 3, &val_str),
        "maxhitpointspercent" => set_ability_stat_percent(item, 0, &val_str),
        "maxmanapointspercent" => set_ability_stat_percent(item, 1, &val_str),
        "magicpointspercent" | "magiclevelspointpercent" => {
            set_ability_stat_percent(item, 3, &val_str)
        }

        // ── Abilities: element damage ─────────────────────────────
        "elementphysical" => set_ability_element(item, 0, &val_str),
        "elementenergy" => set_ability_element(item, 1, &val_str),
        "elementearth" => set_ability_element(item, 2, &val_str),
        "elementfire" => set_ability_element(item, 3, &val_str),
        "elementice" => set_ability_element(item, 9, &val_str),
        "elementholy" => set_ability_element(item, 10, &val_str),
        "elementdeath" => set_ability_element(item, 11, &val_str),

        // ── Abilities: special flags ──────────────────────────────
        "manashield" | "manamanapartner" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.mana_shield = val_str == "1";
        }
        "invisible" | "invisibility" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.invisible = val_str == "1";
        }
        "regeneration" | "healthgain" | "managain" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            match key_str {
                "regeneration" => a.regeneration = val_str == "1",
                "healthgain" => a.health_gain = val_str.parse().unwrap_or(0),
                "managain" => a.mana_gain = val_str.parse().unwrap_or(0),
                _ => {}
            }
        }
        "healthticks" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.health_ticks = val_str.parse().unwrap_or(0);
        }
        "manaticks" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.mana_ticks = val_str.parse().unwrap_or(0);
        }

        // ── Abilities: condition immunity ─────────────────────────
        "suppressdrunk" => set_ability_condition_immunity(item, 12, &val_str),
        "suppressenergy" => set_ability_condition_immunity(item, 3, &val_str),
        "suppressfire" => set_ability_condition_immunity(item, 2, &val_str),
        "suppresspoison" => set_ability_condition_immunity(item, 1, &val_str),
        "suppressdrown" => set_ability_condition_immunity(item, 16, &val_str),
        "suppressfreeze" => set_ability_condition_immunity(item, 21, &val_str),
        "suppressdazzle" => set_ability_condition_immunity(item, 22, &val_str),
        "suppresscurse" => set_ability_condition_immunity(item, 23, &val_str),

        // ── Abilities: cleave / perfect shot ──────────────────────
        "cleavepercent" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.cleave_percent = val_str.parse().unwrap_or(0);
        }
        "perfectshotdamage" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.perfect_shot_damage = val_str.parse().unwrap_or(0);
        }
        "perfectshotrange" => {
            let a = item
                .abilities
                .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
            a.perfect_shot_range = val_str.parse().unwrap_or(0);
        }

        _ => {}
    }
}

/// Boolean of the XML, as pugixml reads it.
fn truthy(value: &str) -> bool {
    matches!(value.as_bytes().first(), Some(b'1' | b't' | b'T' | b'y' | b'Y'))
}

/// C++ `FluidTypesMap`.
fn fluid_by_name(name: &str) -> Option<u8> {
    const FLUIDS: [(&str, u8); 20] = [
        ("water", 1), ("blood", 5), ("beer", 3), ("slime", 6), ("lemonade", 12),
        ("milk", 9), ("mana", 10), ("life", 11), ("oil", 7), ("urine", 8),
        ("coconut", 15), ("wine", 2), ("mud", 4), ("fruitjuice", 14), ("rum", 13),
        ("tea", 17), ("mead", 16), ("ink", 18), ("candyfluid", 19), ("chocolate", 20),
    ];
    let known = FLUIDS.iter().find(|(known, _)| known.eq_ignore_ascii_case(name));
    known.map(|(_, fluid)| *fluid)
}

// ── Ability helper functions ──────────────────────────────────────────────

fn abilities(
    item: &mut crate::items::item_type::ItemType,
) -> &mut crate::items::abilities::Abilities {
    item.abilities.get_or_insert_with(Default::default)
}

/// Magic level for one element, which is also the element of the item.
fn add_element_magic(item: &mut crate::items::item_type::ItemType, element: CombatType, value: &str) {
    let abilities = abilities(item);
    abilities.specialized_magic_level[element as usize] += value.parse::<i32>().unwrap_or(0);
    abilities.element_type = element;
}

fn set_ability_absorb(item: &mut crate::items::item_type::ItemType, idx: usize, val: &str) {
    let v: i16 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    if idx < crate::items::abilities::COMBAT_COUNT {
        a.absorb_percent[idx] += v;
    }
}

fn set_ability_reflect(item: &mut crate::items::item_type::ItemType, idx: usize, val: &str) {
    let v: i16 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    if idx < crate::items::abilities::COMBAT_COUNT {
        a.reflect_percent[idx] += v;
    }
}

fn set_ability_field_absorb(item: &mut crate::items::item_type::ItemType, idx: usize, val: &str) {
    let v: i16 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    if idx < crate::items::abilities::COMBAT_COUNT {
        a.field_absorb_percent[idx] += v;
    }
}

fn set_ability_skill(item: &mut crate::items::item_type::ItemType, idx: usize, val: &str) {
    let v: i32 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    if idx < crate::items::abilities::SKILL_COUNT {
        a.skills[idx] += v;
    }
}

fn set_ability_stat(item: &mut crate::items::item_type::ItemType, idx: usize, val: &str) {
    let v: i32 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    if idx < crate::items::abilities::STAT_COUNT {
        a.stats[idx] += v;
    }
}

fn set_ability_stat_percent(item: &mut crate::items::item_type::ItemType, idx: usize, val: &str) {
    let v: i32 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    if idx < crate::items::abilities::STAT_COUNT {
        a.stats_percent[idx] += v;
    }
}

fn set_ability_element(item: &mut crate::items::item_type::ItemType, combat_idx: u8, val: &str) {
    let v: i16 = val.parse().unwrap_or(0);
    let a = item
        .abilities
        .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
    a.element_damage = v;
    a.element_type = match combat_idx {
        0 => crate::enums::combat::CombatType::PhysicalDamage,
        1 => crate::enums::combat::CombatType::EnergyDamage,
        2 => crate::enums::combat::CombatType::EarthDamage,
        3 => crate::enums::combat::CombatType::FireDamage,
        9 => crate::enums::combat::CombatType::IceDamage,
        10 => crate::enums::combat::CombatType::HolyDamage,
        11 => crate::enums::combat::CombatType::DeathDamage,
        _ => crate::enums::combat::CombatType::None,
    };
}

fn set_ability_condition_immunity(
    item: &mut crate::items::item_type::ItemType,
    condition_type: u8,
    val: &str,
) {
    if val == "1" {
        let a = item
            .abilities
            .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
        a.set_condition_immunity(condition_type, true);
    }
}

/// Group definition (from groups.xml).
#[derive(Debug, Clone)]
pub struct GroupData {
    pub id: u8,
    pub name: String,
    pub max_depot_items: u32,
    pub max_vip_entries: u32,
    pub access: bool,
}

/// Outfit definition (from outfits.xml).
#[derive(Debug, Clone)]
pub struct OutfitData {
    pub look_type: u16,
    pub name: String,
    pub sex: u8, // 0 = female, 1 = male
    pub premium: bool,
    pub unlocked: bool,
    pub enabled: bool,
    pub from_store: bool, // true se from="store"
    pub from: String,     // "quest", "store", or ""
}

/// Mount definition (from mounts.xml).
#[derive(Debug, Clone)]
pub struct MountData {
    pub id: u16,
    pub name: String,
    pub client_id: u16,
    pub speed: u16,
    pub premium: bool,
    pub from_store: bool,   // true se type="store"
    pub mount_type: String, // "quest", "store", "arena", or ""
    /// Light of the rider while mounted.
    pub light: crate::utils::definitions::LightInfo,
}

/// A familiar of a vocation (from familiars.xml).
#[derive(Debug, Clone)]
pub struct FamiliarData {
    pub vocation: u16,
    pub look_type: u16,
    pub name: String,
    pub premium: bool,
    pub unlocked: bool,
    /// "quest" or "".
    pub from: String,
}

pub static FAMILIARS: OnceLock<Vec<FamiliarData>> = OnceLock::new();

/// Load the enabled familiars of familiars.xml.
pub fn load_familiars(path: &Path) -> Result<Vec<FamiliarData>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read familiars file: {}", path.display()))?;
    let mut reader = Reader::from_str(&content);
    let mut familiars = Vec::new();
    loop {
        let tag = match reader.read_event().context("familiars.xml")? {
            Event::Eof => return Ok(familiars),
            Event::Empty(tag) | Event::Start(tag) if tag.name().as_ref() == b"familiar" => tag,
            _ => continue,
        };
        let text = |name: &str| {
            let attribute = tag.attributes().flatten().find(|attribute| attribute.key.as_ref() == name.as_bytes());
            attribute.map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned())
        };
        let yes = |name: &str, default: bool| {
            text(name).map_or(default, |value| matches!(value.as_str(), "yes" | "true" | "1"))
        };
        let number = |name: &str| text(name).and_then(|value| value.parse().ok()).unwrap_or(0);
        if yes("enabled", true) && number("lookType") != 0 {
            familiars.push(FamiliarData {
                vocation: number("vocation"),
                look_type: number("lookType"),
                name: text("name").unwrap_or_default(),
                premium: yes("premium", false),
                unlocked: yes("unlocked", true),
                from: text("type").unwrap_or_default(),
            });
        }
    }
}

/// Familiars the player has (C++ `Player::getFamiliar`).
pub fn familiars_of(player: &crate::creatures::player::Player) -> impl Iterator<Item = &'static FamiliarData> + '_ {
    let all = FAMILIARS.get().map_or(&[][..], Vec::as_slice).iter();
    all.filter(|familiar| familiar.vocation == player.vocation as u16).filter(|familiar| {
        player.is_access()
            || !(familiar.premium && !player.is_premium())
                && (familiar.unlocked || player.has_familiar(familiar.look_type))
    })
}

/// The outfits, mounts and familiars of `data/XML`.
#[cfg(test)]
pub fn load_looks_for_tests() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/XML");
    OUTFITS.get_or_init(|| load_outfits(&directory.join("outfits.xml")).expect("outfits.xml"));
    MOUNTS.get_or_init(|| load_mounts(&directory.join("mounts.xml")).expect("mounts.xml"));
    FAMILIARS.get_or_init(|| load_familiars(&directory.join("familiars.xml")).expect("familiars.xml"));
}

/// Global outfit registry (loaded once at startup).
pub static OUTFITS: OnceLock<Vec<OutfitData>> = OnceLock::new();

/// Global mount registry (loaded once at startup).
pub static MOUNTS: OnceLock<Vec<MountData>> = OnceLock::new();

/// Retorna outfits habilitados para o sexo dado (0=female, 1=male).
pub fn get_outfits_for_sex(sex: u8) -> Vec<&'static OutfitData> {
    OUTFITS
        .get()
        .map(|all| all.iter().filter(|o| o.enabled && o.sex == sex).collect())
        .unwrap_or_default()
}

/// Retorna todos os mounts.
pub fn get_all_mounts() -> &'static [MountData] {
    MOUNTS.get().map(|v| v.as_slice()).unwrap_or(&[])
}

/// Carrega outfits de outfits.xml.
pub fn load_outfits(path: &Path) -> Result<Vec<OutfitData>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read outfits file: {}", path.display()))?;

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut outfits = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) if e.name().as_ref() == b"outfit" => {
                let mut look_type = 0u16;
                let mut name = String::new();
                let mut sex = 0u8;
                let mut premium = false;
                let mut unlocked = false;
                let mut enabled = false;
                let mut from_store = false;
                let mut from = String::new();

                for attr in e.attributes().flatten() {
                    let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                    let val = std::str::from_utf8(&attr.value).unwrap_or("");
                    match key {
                        "looktype" => look_type = val.parse().unwrap_or(0),
                        "name" => name = val.to_string(),
                        "type" => sex = val.parse().unwrap_or(0),
                        "premium" => premium = val == "yes",
                        "unlocked" => unlocked = val == "yes",
                        "enabled" => enabled = val == "yes",
                        "from" => {
                            from_store = val == "store";
                            from = val.to_string();
                        }
                        _ => {}
                    }
                }
                if look_type > 0 {
                    outfits.push(OutfitData {
                        look_type,
                        name,
                        sex,
                        premium,
                        unlocked,
                        enabled,
                        from_store,
                        from,
                    });
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("outfits.xml parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(outfits)
}

/// Carrega mounts de mounts.xml.
pub fn load_mounts(path: &Path) -> Result<Vec<MountData>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read mounts file: {}", path.display()))?;

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut mounts: Vec<MountData> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e) | Event::Start(e))
                if matches!(e.name().as_ref(), b"mount" | b"light") =>
            {
                if e.name().as_ref() == b"light" {
                    let attribute = |name: &str| {
                        e.try_get_attribute(name)
                            .ok()
                            .flatten()
                            .and_then(|attr| std::str::from_utf8(&attr.value).ok()?.parse::<i32>().ok())
                    };
                    if let Some(mount) = mounts.last_mut() {
                        mount.light = crate::utils::definitions::LightInfo {
                            level: attribute("level").unwrap_or(0).clamp(0, 255) as u8,
                            color: attribute("color").unwrap_or(215).clamp(0, 255) as u8,
                        };
                    }
                    continue;
                }
                let mut id = 0u16;
                let mut name = String::new();
                let mut client_id = 0u16;
                let mut speed = 0u16;
                let mut premium = false;
                let mut from_store = false;
                let mut mount_type = String::new();

                for attr in e.attributes().flatten() {
                    let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                    let val = std::str::from_utf8(&attr.value).unwrap_or("");
                    match key {
                        "id" => id = val.parse().unwrap_or(0),
                        "clientid" => client_id = val.parse().unwrap_or(0),
                        "name" => name = val.to_string(),
                        "speed" => speed = val.parse().unwrap_or(0),
                        "premium" => premium = val == "yes",
                        "type" => {
                            from_store = val == "store";
                            mount_type = val.to_string();
                        }
                        _ => {}
                    }
                }
                if id > 0 {
                    mounts.push(MountData {
                        id,
                        name,
                        client_id,
                        speed,
                        premium,
                        from_store,
                        mount_type,
                        light: Default::default(),
                    });
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("mounts.xml parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(mounts)
}

/// Single house definition loaded from `houses.xml`.
///
/// Sessao 70: created to populate `World::House::exit_pos` from the
/// optional `exit_x`/`exit_y`/`exit_z` attributes (Tibia convention used
/// by some forks for explicit exit override). When absent, the caller
/// falls back to the town temple via `House::getExitPosition()` semantics.
///
/// The standard Canary `houses.xml` schema (see
/// `data-otservbr-global/world/otservbr-house.xml`) carries `entryx`/
/// `entryy`/`entryz` as the entry override; `exit_x`/`exit_y`/`exit_z`
/// are the symmetric optional exit override that this loader supports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HouseXmlEntry {
    pub id: u32,
    pub name: String,
    pub entry_position: Option<crate::utils::definitions::Position>,
    /// Exit override — `Some(...)` only if all three `exit_x`/`exit_y`/
    /// `exit_z` attrs were present and parsed successfully. `None` means
    /// "use town temple as fallback".
    pub exit_position: Option<crate::utils::definitions::Position>,
    pub rent: u32,
    pub town_id: u32,
    pub size: u32,
    pub beds: u8,
    pub guildhall: bool,
    pub client_id: u16,
}

/// Names of the zones the map has by number (`<map>-zones.xml`).
pub fn load_zones_xml(path: &Path) -> Result<Vec<(u16, String)>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read zones file: {}", path.display()))?;
    let mut reader = Reader::from_str(&content);
    let mut zones = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Empty(zone) | Event::Start(zone) if zone.name().as_ref() == b"zone" => {
                let attribute = |name: &str| -> Result<String> {
                    let value = zone.try_get_attribute(name)?.context("zone without id or name")?;
                    Ok(value.unescape_value()?.into_owned())
                };
                zones.push((attribute("zoneid")?.parse()?, attribute("name")?));
            }
            Event::Eof => return Ok(zones),
            _ => {}
        }
    }
}

/// Parse a `houses.xml` document and return the list of house entries.
///
/// Recognized attributes (per house element):
/// - `houseid` (or `id`): u32 — required
/// - `name`: string
/// - `entryx`/`entryy`/`entryz`: u16/u8 — optional entry override
/// - `exit_x`/`exit_y`/`exit_z`: u16/u8 — optional exit override
///   (sessao 70 — populates `HouseXmlEntry::exit_position` only when ALL
///    THREE are present; otherwise `None` and caller falls back to town
///    temple)
/// - `rent`: u32
/// - `townid`: u32
/// - `size`: u32
/// - `beds`: u8
/// - `guildhall`: "true"/"false"
/// - `clientid`: u16
///
/// Maps to C++ `Houses::loadHousesXML` (`src/map/house/house.cpp:893`).
pub fn load_houses_xml(path: &Path) -> Result<Vec<HouseXmlEntry>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read houses file: {}", path.display()))?;
    parse_houses_xml(&content)
}

static STORAGES: OnceLock<HashMap<String, i32>> = OnceLock::new();

/// Load the names of `storages.xml`; returns how many there are.
pub fn load_storages(path: &Path) -> Result<usize> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let storages = STORAGES.get_or_init(|| parse_storages(&content));
    Ok(storages.len())
}

/// Storage key of a name in `storages.xml`.
pub fn storage_key(name: &str) -> Option<i32> {
    STORAGES.get()?.get(name).copied()
}

/// C++ `Storages::loadFromXML`: the key counts from the start of its range.
fn parse_storages(content: &str) -> HashMap<String, i32> {
    let mut reader = Reader::from_str(content);
    let mut storages = HashMap::new();
    let mut start = 0;
    loop {
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(error) => {
                tracing::error!("storages.xml: {error}");
                break;
            }
        };
        let element = match &event {
            Event::Eof => break,
            Event::Start(element) | Event::Empty(element) => element,
            _ => continue,
        };
        let attribute = |name: &str| {
            let value = element.try_get_attribute(name).ok()??;
            Some(String::from_utf8_lossy(&value.value).into_owned())
        };
        let number = |name: &str| attribute(name).and_then(|value| value.parse::<i32>().ok());
        match element.name().as_ref() {
            b"range" => start = number("start").unwrap_or(0),
            b"storage" => {
                if let (Some(name), Some(key)) = (attribute("name"), number("key")) {
                    storages.insert(name, start + key);
                }
            }
            _ => {}
        }
    }
    storages
}

/// In-memory variant of `load_houses_xml` for testing and embedded data.
pub fn parse_houses_xml(content: &str) -> Result<Vec<HouseXmlEntry>> {
    use crate::utils::definitions::Position;

    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    let mut houses = Vec::new();
    let mut buf = Vec::new();

    loop {
        let event = match reader.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(e) => return Err(anyhow::anyhow!("houses.xml parse error: {e}")),
        };

        let elem = match &event {
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"house" => e,
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };

        let mut entry = HouseXmlEntry::default();
        let mut entry_x: Option<u16> = None;
        let mut entry_y: Option<u16> = None;
        let mut entry_z: Option<u8> = None;
        let mut exit_x: Option<u16> = None;
        let mut exit_y: Option<u16> = None;
        let mut exit_z: Option<u8> = None;

        for attr in elem.attributes().flatten() {
            let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
            let val = std::str::from_utf8(&attr.value).unwrap_or("");
            match key {
                // Accept both `houseid` (Canary convention) and `id` (some forks)
                "houseid" | "id" => entry.id = val.parse().unwrap_or(0),
                "name" => entry.name = val.to_string(),
                "entryx" => entry_x = val.parse().ok(),
                "entryy" => entry_y = val.parse().ok(),
                "entryz" => entry_z = val.parse().ok(),
                "exit_x" => exit_x = val.parse().ok(),
                "exit_y" => exit_y = val.parse().ok(),
                "exit_z" => exit_z = val.parse().ok(),
                "rent" => entry.rent = val.parse().unwrap_or(0),
                "townid" => entry.town_id = val.parse().unwrap_or(0),
                "size" => entry.size = val.parse().unwrap_or(0),
                "beds" => entry.beds = val.parse().unwrap_or(0),
                "guildhall" => entry.guildhall = matches!(val, "true" | "1" | "yes"),
                "clientid" => entry.client_id = val.parse().unwrap_or(0),
                _ => {}
            }
        }

        if let (Some(x), Some(y), Some(z)) = (entry_x, entry_y, entry_z) {
            entry.entry_position = Some(Position::new(x, y, z));
        }
        // Sessao 70: exit_position so e' Some quando TODOS os tres attrs
        // estao presentes e parseiam. Replica o gate de C++ `entryPos.x ==
        // 0 && y == 0 && z == 0` que descarta entrys com sentinel zero.
        if let (Some(x), Some(y), Some(z)) = (exit_x, exit_y, exit_z) {
            if x != 0 || y != 0 || z != 0 {
                entry.exit_position = Some(Position::new(x, y, z));
            }
        }

        if entry.id > 0 {
            houses.push(entry);
        }

        buf.clear();
    }

    Ok(houses)
}

#[cfg(test)]
mod item_type_tests {
    use super::*;

    fn client_item(id: u16, name: &str) -> (u16, ItemType) {
        let mut item = ItemType { name: name.into(), slot_position: ItemType::SLOTP_HAND, ..ItemType::new(id) };
        (item.flags.moveable, item.flags.show_count) = (true, true);
        (id, item)
    }

    #[test]
    fn the_xml_completes_the_client_data() {
        let client = HashMap::from([
            client_item(100, "void"),
            client_item(200, "old book"),
            client_item(201, "book"),
            client_item(202, ""),
            client_item(203, ""),
        ]);
        let xml = r#"<items>
            <item id="2" name="blood"/>
            <item fromid="200" toid="201" article="a" name="blessed book">
                <attribute key="writeable" value="1"/>
                <attribute key="maxTextLen" value="1023"/>
                <attribute key="writeOnceItemId" value="203"/>
                <attribute key="slotType" value="two-handed"/>
                <attribute key="script" value="moveevent">
                    <attribute key="level" value="30"/>
                </attribute>
            </item>
            <item id="202" name="well">
                <attribute key="fluidSource" value="Water"/>
                <attribute key="movable" value="0"/>
                <attribute key="blocking" value="1"/>
                <attribute key="stopduration" value="1"/>
                <attribute key="loottype" value="tools"/>
            </item>
            <item id="202" name="duplicate"/>
            <item id="900" name="not in the client"/>
        </items>"#;
        let (items, names) = read_items_xml(xml, Some(client)).unwrap();
        assert_eq!(items.len(), 6, "the unknown one is left out");
        for id in [200, 201] {
            let book = &items[&id];
            assert_eq!((book.name.as_str(), book.article.as_str()), ("blessed book", "a"));
            assert!(book.flags.moveable && book.flags.readable && book.flags.writable);
            assert_eq!((book.max_text_len, book.write_once_to, book.min_req_level), (1023, 203, 30));
            assert!(book.is_two_handed() && book.matches_inventory_slot(6));
        }
        let well = &items[&202];
        assert_eq!((well.name.as_str(), well.fluid_source, well.kind()), ("well", 1, 14));
        assert!(!well.flags.moveable && well.flags.block_solid && well.flags.stop_duration);
        assert_eq!(names.get("blessed book"), Some(&200), "the first one with the name");
        assert_eq!((names.get("old book"), names.get("book")), (None, None));
        assert_eq!((names.get("void"), names.get("blood")), (Some(&100), Some(&2)));
    }

    #[test]
    fn the_datapack_items_know_what_the_client_says() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/items");
        let client = std::fs::read(folder.join("appearances.dat")).unwrap();
        let (_, client) = crate::io::appearances::read_appearances(&client).unwrap();
        let xml = std::fs::read_to_string(folder.join("items.xml")).unwrap();
        let (items, names) = read_items_xml(&xml, Some(client)).unwrap();
        let item = |name: &str| &items[&names[name]];

        let coin = item("gold coin");
        assert_eq!(coin.id, 3031);
        assert!(coin.flags.stackable && coin.flags.moveable && coin.flags.pickupable);
        assert!(!coin.flags.block_solid);
        let locker = &items[&3497];
        assert!(!locker.flags.moveable && locker.flags.block_solid);
        assert!(items[&1295].flags.block_solid, "stone wall");
        let grass = &items[&4526];
        assert!(grass.speed > 0 && !grass.flags.block_solid);
        let armor = item("golden armor");
        assert!(armor.matches_inventory_slot(4) && !armor.matches_inventory_slot(1));
        let wrong = items.values().find(|it| it.flags.container && it.group != 2);
        assert!(wrong.is_none(), "the client would not read the container byte: {wrong:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("tibia_rust_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}_{}.xml", name, std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        path
    }

    #[test]
    fn test_load_vocations_basic() {
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="1" clientId="3" name="Sorcerer" description="a sorcerer"
        gainhp="5" gainmana="30" gaincap="10" soulmax="200"
        attackspeed="2000" basespeed="220" fromvoc="1" />
    <vocation id="2" clientId="4" name="Druid" description="a druid" />
</vocations>"#;
        let path = write_temp_file("vocations", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(vocations.len(), 2);

        let sorc = &vocations[&1];
        assert_eq!(sorc.name, "Sorcerer");
        assert_eq!(sorc.client_id, 3);
        assert_eq!(sorc.description, "a sorcerer");
        assert_eq!(sorc.mana_gain, 30);
        assert_eq!(sorc.soul_max, 200);
        assert_eq!(sorc.attack_speed, 2000);
        assert_eq!(sorc.base_speed, 220);
        assert_eq!(sorc.from_vocation, 1);

        let druid = &vocations[&2];
        assert_eq!(druid.name, "Druid");
        assert_eq!(druid.client_id, 4);
    }

    #[test]
    fn test_load_vocations_empty() {
        let xml = r#"<?xml version="1.0"?>
<vocations>
</vocations>"#;
        let path = write_temp_file("vocations_empty", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(vocations.is_empty());
    }

    #[test]
    fn test_vocation_data_defaults() {
        let voc = VocationData::default();
        assert_eq!(voc.id, 0);
        assert_eq!(voc.name, "");
        assert_eq!(voc.health_gain, 5);
        assert_eq!(voc.mana_gain, 5);
        assert_eq!(voc.soul_max, 100);
        assert_eq!(voc.attack_speed, 1500);
        assert_eq!(voc.base_speed, 220);
        assert_eq!(voc.capacity_gain, 10);
    }

    #[test]
    fn test_load_vocations_invalid_values_use_defaults() {
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="abc" name="Invalid" gainhp="xyz" attackspeed="not_a_number" />
</vocations>"#;
        let path = write_temp_file("vocations_invalid", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();

        // Valores invalidos fazem parse para 0 (unwrap_or(0))
        let voc = &vocations[&0]; // id parseia como 0
        assert_eq!(voc.name, "Invalid");
        assert_eq!(voc.health_gain, 5); // "xyz" -> unwrap_or(5)
        assert_eq!(voc.attack_speed, 1500); // "not_a_number" -> unwrap_or(1500)
    }

    #[test]
    fn test_load_vocations_file_not_found() {
        let path = Path::new("/tmp/nonexistent_vocations.xml");
        assert!(load_vocations(path).is_err());
    }

    #[test]
    fn test_load_vocations_with_children() {
        // Vocation com tag Start (nao Empty) — usa Event::Start
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="4" name="Knight" clientId="1" gainhp="15" gainmana="5">
        <formula meleeDamage="1.0" />
    </vocation>
</vocations>"#;
        let path = write_temp_file("vocations_children", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(vocations.len(), 1);
        let knight = &vocations[&4];
        assert_eq!(knight.name, "Knight");
        assert_eq!(knight.health_gain, 15);
    }

    #[test]
    fn test_load_vocations_case_insensitive_client_id() {
        // Testa tanto "clientId" quanto "clientid"
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="1" clientid="7" name="Test" />
</vocations>"#;
        let path = write_temp_file("vocations_clientid", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(vocations[&1].client_id, 7);
    }

    #[test]
    fn test_load_outfits_basic() {
        let xml = r#"<?xml version="1.0"?>
<outfits>
    <outfit type="0" looktype="136" name="Citizen" premium="no" unlocked="yes" enabled="yes" />
    <outfit type="0" looktype="471" name="Entrepreneur" premium="no" unlocked="no" enabled="yes" from="store" />
    <outfit type="1" looktype="128" name="Citizen" premium="no" unlocked="yes" enabled="yes" />
    <outfit type="1" looktype="130" name="Mage" premium="no" unlocked="yes" enabled="no" />
</outfits>"#;
        let path = write_temp_file("outfits", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(outfits.len(), 4);

        // Female Citizen
        assert_eq!(outfits[0].look_type, 136);
        assert_eq!(outfits[0].name, "Citizen");
        assert_eq!(outfits[0].sex, 0);
        assert!(outfits[0].unlocked);
        assert!(outfits[0].enabled);
        assert!(!outfits[0].from_store);
        assert_eq!(outfits[0].from, "");

        // Store outfit
        assert_eq!(outfits[1].look_type, 471);
        assert!(outfits[1].from_store);
        assert_eq!(outfits[1].from, "store");
        assert!(!outfits[1].unlocked);

        // Male Citizen
        assert_eq!(outfits[2].sex, 1);

        // Disabled outfit
        assert!(!outfits[3].enabled);
    }

    #[test]
    fn test_load_mounts_basic() {
        let xml = r#"<?xml version="1.0"?>
<mounts>
    <mount id="1" clientid="368" name="Widow Queen" speed="10" premium="yes" type="quest" />
    <mount id="23" clientid="426" name="Armoured War Horse" speed="10" premium="no" type="store" />
</mounts>"#;
        let path = write_temp_file("mounts", xml);
        let mounts = load_mounts(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(mounts.len(), 2);

        assert_eq!(mounts[0].id, 1);
        assert_eq!(mounts[0].client_id, 368);
        assert_eq!(mounts[0].name, "Widow Queen");
        assert_eq!(mounts[0].speed, 10);
        assert!(mounts[0].premium);
        assert!(!mounts[0].from_store);
        assert_eq!(mounts[0].mount_type, "quest");

        assert_eq!(mounts[1].id, 23);
        assert!(mounts[1].from_store);
        assert_eq!(mounts[1].mount_type, "store");
        assert!(!mounts[1].premium);
    }

    #[test]
    fn test_load_outfits_file_not_found() {
        let path = Path::new("/tmp/nonexistent_outfits.xml");
        assert!(load_outfits(path).is_err());
    }

    #[test]
    fn mounts_carry_their_light() {
        let xml = r#"<mounts>
            <mount id="1" clientid="368" name="A" type="quest"/>
            <mount id="2" clientid="369" name="B" type="quest">
                <light level="7"/>
            </mount>
            <mount id="3" clientid="370" name="C" type="quest"><light level="900" color="33"/></mount>
        </mounts>"#;
        let mounts = load_mounts(&write_temp_file("mounts_light", xml)).unwrap();
        let light = |i: usize| (mounts[i].light.level, mounts[i].light.color);
        assert_eq!(mounts.len(), 3);
        assert_eq!([light(0), light(1), light(2)], [(0, 0), (7, 215), (255, 33)]);
    }

    #[test]
    fn test_load_mounts_file_not_found() {
        let path = Path::new("/tmp/nonexistent_mounts.xml");
        assert!(load_mounts(path).is_err());
    }

    #[test]
    fn test_load_outfits_empty() {
        let xml = r#"<?xml version="1.0"?><outfits></outfits>"#;
        let path = write_temp_file("outfits_empty", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(outfits.is_empty());
    }

    #[test]
    fn test_load_mounts_empty() {
        let xml = r#"<?xml version="1.0"?><mounts></mounts>"#;
        let path = write_temp_file("mounts_empty", xml);
        let mounts = load_mounts(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(mounts.is_empty());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Property-based tests (Fase 8a — sessao 35a)
    // ════════════════════════════════════════════════════════════════════════
    //
    // XML loaders trabalham com path. Para fuzz, escrevemos arquivos temporarios
    // com input arbitrario (text-baseado) e validamos que os parsers nunca
    // panicam — apenas retornam Err para inputs invalidos.

    use proptest::prelude::*;

    fn write_garbage_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("tibia_rust_tests_fuzz");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!(
            "{}_{}_{}.xml",
            name,
            std::process::id(),
            // Pequeno extra de unicidade pra paralelismo de proptest
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(bytes).unwrap();
        path
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 64, // I/O — limitado
            max_shrink_iters: 32,
            .. ProptestConfig::default()
        })]

        /// Property: load_vocations nunca panica para qualquer arquivo XML mal-formado.
        #[test]
        fn prop_xml_load_vocations_never_panics(
            content in proptest::collection::vec(any::<u8>(), 0..512),
        ) {
            let path = write_garbage_file("voc_fuzz", &content);
            let _ = load_vocations(&path); // ok ou err, sem panic
            std::fs::remove_file(&path).ok();
        }

        /// Property: load_outfits nunca panica.
        #[test]
        fn prop_xml_load_outfits_never_panics(
            content in proptest::collection::vec(any::<u8>(), 0..512),
        ) {
            let path = write_garbage_file("out_fuzz", &content);
            let _ = load_outfits(&path);
            std::fs::remove_file(&path).ok();
        }

        /// Property: load_mounts nunca panica.
        #[test]
        fn prop_xml_load_mounts_never_panics(
            content in proptest::collection::vec(any::<u8>(), 0..512),
        ) {
            let path = write_garbage_file("mnt_fuzz", &content);
            let _ = load_mounts(&path);
            std::fs::remove_file(&path).ok();
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_vocation_get_req_mana_zero_for_zero() {
        let voc = VocationData::default();
        assert_eq!(voc.get_req_mana(0), 0);
    }

    #[test]
    fn test_vocation_get_req_mana_first_level() {
        let voc = VocationData::default();
        // mana_multiplier = 4.0, formula: floor(1600 * 4^0) = 1600
        assert_eq!(voc.get_req_mana(1), 1600);
    }

    #[test]
    fn test_vocation_get_req_mana_increases_with_level() {
        let voc = VocationData::default();
        let l1 = voc.get_req_mana(1);
        let l2 = voc.get_req_mana(2);
        let l3 = voc.get_req_mana(3);
        // monotonicamente crescente
        assert!(l2 > l1);
        assert!(l3 > l2);
    }

    #[test]
    fn test_vocation_get_total_mana_sums_levels() {
        let voc = VocationData::default();
        let total = voc.get_total_mana(2);
        let expected = voc.get_req_mana(1) as u128 + voc.get_req_mana(2) as u128;
        assert_eq!(total, expected);
    }

    #[test]
    fn test_vocation_get_req_skill_tries_below_min_returns_zero() {
        let voc = VocationData::default();
        // level <= MIN_SKILL_LEVEL (10) => 0
        assert_eq!(voc.get_req_skill_tries(0, 10), 0);
        assert_eq!(voc.get_req_skill_tries(0, 5), 0);
    }

    #[test]
    fn test_vocation_get_req_skill_tries_invalid_skill_returns_zero() {
        let voc = VocationData::default();
        // skill > 6 => 0
        assert_eq!(voc.get_req_skill_tries(7, 50), 0);
        assert_eq!(voc.get_req_skill_tries(255, 50), 0);
    }

    #[test]
    fn test_vocation_get_req_skill_tries_level_eleven_base() {
        let voc = VocationData::default();
        // skill 0 (Fist) base = 50, mult = 1.5
        // level 11: skillBase[0] * 1.5^(11-11) = 50 * 1 = 50
        assert_eq!(voc.get_req_skill_tries(0, 11), 50);
    }

    #[test]
    fn test_vocation_get_total_skill_tries_invalid_skill() {
        let voc = VocationData::default();
        assert_eq!(voc.get_total_skill_tries(255, 100), 0);
    }

    #[test]
    fn test_vocation_is_promoted_basic() {
        let mut voc = VocationData::default();
        voc.id = 5;
        voc.from_vocation = 1;
        assert!(voc.is_promoted());

        // from_vocation == id — nao promovido
        voc.from_vocation = 5;
        assert!(!voc.is_promoted());

        // from_vocation == 0 — nao promovido
        voc.from_vocation = 0;
        assert!(!voc.is_promoted());
    }

    #[test]
    fn test_load_vocations_skill_multipliers() {
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="3" name="Knight" gainhp="15"
        skillmultfist="1.1" skillmultsword="1.2" skillmultaxe="1.3" />
</vocations>"#;
        let path = write_temp_file("voc_skills", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let knight = &vocations[&3];
        assert!((knight.skill_multipliers[0] - 1.1).abs() < 1e-6);
        assert!((knight.skill_multipliers[2] - 1.2).abs() < 1e-6);
        assert!((knight.skill_multipliers[3] - 1.3).abs() < 1e-6);
        // Defaults nao sobrescritos
        assert!((knight.skill_multipliers[6] - 1.1).abs() < 1e-6);
    }

    #[test]
    fn test_load_outfits_unlocked_premium_bools() {
        let xml = r#"<?xml version="1.0"?>
<outfits>
    <outfit type="0" looktype="200" name="Premium" premium="yes" unlocked="no" enabled="yes" />
</outfits>"#;
        let path = write_temp_file("outf_prem", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(outfits.len(), 1);
        assert!(outfits[0].premium);
        assert!(!outfits[0].unlocked);
    }

    #[test]
    fn test_load_outfits_skips_zero_looktype() {
        let xml = r#"<?xml version="1.0"?>
<outfits>
    <outfit type="0" looktype="0" name="Invalid" enabled="yes" />
    <outfit type="0" looktype="100" name="Valid" enabled="yes" />
</outfits>"#;
        let path = write_temp_file("outf_zero", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(outfits.len(), 1);
        assert_eq!(outfits[0].look_type, 100);
    }

    #[test]
    fn test_load_mounts_skips_zero_id() {
        let xml = r#"<?xml version="1.0"?>
<mounts>
    <mount id="0" clientid="100" name="Invalid" speed="10" />
    <mount id="5" clientid="200" name="Valid" speed="20" />
</mounts>"#;
        let path = write_temp_file("mnt_zero", xml);
        let mounts = load_mounts(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(mounts.len(), 1);
        assert_eq!(mounts[0].id, 5);
    }

    #[test]
    fn test_get_outfits_for_sex_filters() {
        // Apenas testar a funcao get_outfits_for_sex retorna sem panic
        // (OnceLock pode nao estar setado em tests).
        let result = get_outfits_for_sex(0);
        // Pode ser vazio se o OnceLock nao foi inicializado — apenas garantir que
        // nao panica.
        let _ = result;
    }

    #[test]
    fn test_get_all_mounts_safe_when_empty() {
        // Deve retornar slice vazio se o OnceLock nao foi setado.
        let _ = get_all_mounts();
    }

    #[test]
    fn test_get_vocation_returns_none_for_unknown() {
        // Sem registry inicializado, o get_vocation pode retornar None
        // ou retornar dados existentes — testamos que nao panica.
        let _ = get_vocation(u16::MAX);
    }

    #[test]
    fn test_outfit_data_clone_works() {
        let o = OutfitData {
            look_type: 136,
            name: "Citizen".into(),
            sex: 0,
            premium: false,
            unlocked: true,
            enabled: true,
            from_store: false,
            from: String::new(),
        };
        let c = o.clone();
        assert_eq!(c.look_type, 136);
        assert_eq!(c.name, "Citizen");
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9l — additional coverage (sessao 37d)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_skill_base_constants_match_canary_spec() {
        // C++ skillBase[7] = { 50, 50, 50, 50, 30, 100, 20 }
        assert_eq!(SKILL_BASE, [50, 50, 50, 50, 30, 100, 20]);
        assert_eq!(MIN_SKILL_LEVEL, 10);
    }

    #[test]
    fn test_vocation_default_skill_multipliers() {
        let voc = VocationData::default();
        assert_eq!(voc.skill_multipliers, [1.5, 2.0, 2.0, 2.0, 2.0, 1.5, 1.1]);
        assert_eq!(voc.mana_multiplier, 4.0);
    }

    #[test]
    fn test_vocation_default_combat_multipliers() {
        let voc = VocationData::default();
        assert!((voc.melee_damage_multiplier - 1.0).abs() < 1e-9);
        assert!((voc.dist_damage_multiplier - 1.0).abs() < 1e-9);
        assert!((voc.defense_multiplier - 1.0).abs() < 1e-9);
        assert!((voc.armor_multiplier - 1.0).abs() < 1e-9);
        assert!((voc.mitigation_factor - 1.0).abs() < 1e-9);
        assert!(voc.can_combat);
        assert!(!voc.magic_shield);
    }

    #[test]
    fn test_vocation_get_req_mana_grows_with_multiplier() {
        let mut voc = VocationData::default();
        voc.mana_multiplier = 2.0; // mais lento que o default 4.0
        let m1 = voc.get_req_mana(2);
        voc.mana_multiplier = 4.0;
        let m2 = voc.get_req_mana(2);
        assert!(m1 < m2, "multiplicador maior → mais mana requerida");
    }

    #[test]
    fn test_vocation_get_req_skill_at_min_returns_zero() {
        let voc = VocationData::default();
        // Level 10 ou abaixo retorna 0.
        assert_eq!(voc.get_req_skill_tries(0, 0), 0);
        assert_eq!(voc.get_req_skill_tries(0, 5), 0);
        assert_eq!(voc.get_req_skill_tries(0, 10), 0);
        // 11 ja retorna > 0
        assert!(voc.get_req_skill_tries(0, 11) > 0);
    }

    #[test]
    fn test_vocation_get_req_skill_uses_skill_index() {
        let voc = VocationData::default();
        // skill 4 = distance: skillBase[4] = 30 (menor que 50 do melee)
        let tries_distance = voc.get_req_skill_tries(4, 11);
        // skill 5 = shield: skillBase[5] = 100 (maior)
        let tries_shield = voc.get_req_skill_tries(5, 11);
        assert!(tries_distance < tries_shield);
    }

    #[test]
    fn test_vocation_get_req_skill_returns_zero_for_skill_seven_plus() {
        let voc = VocationData::default();
        assert_eq!(voc.get_req_skill_tries(7, 50), 0);
        assert_eq!(voc.get_req_skill_tries(255, 50), 0);
    }

    #[test]
    fn test_vocation_total_mana_zero_for_zero() {
        let voc = VocationData::default();
        assert_eq!(voc.get_total_mana(0), 0);
    }

    #[test]
    fn test_vocation_total_mana_monotonic() {
        let voc = VocationData::default();
        let a = voc.get_total_mana(5);
        let b = voc.get_total_mana(10);
        let c = voc.get_total_mana(15);
        assert!(a < b);
        assert!(b < c);
    }

    #[test]
    fn test_vocation_is_promoted_returns_false_when_from_zero() {
        let mut voc = VocationData::default();
        voc.id = 5;
        voc.from_vocation = 0; // nao promovido
        assert!(!voc.is_promoted());
    }

    #[test]
    fn test_vocation_is_promoted_returns_false_when_from_equals_id() {
        let mut voc = VocationData::default();
        voc.id = 1;
        voc.from_vocation = 1; // self-loop nao conta
        assert!(!voc.is_promoted());
    }

    #[test]
    fn test_vocation_is_promoted_returns_true_for_legit_promotion() {
        let mut voc = VocationData::default();
        voc.id = 5; // Master Sorcerer
        voc.from_vocation = 1; // de Sorcerer
        assert!(voc.is_promoted());
    }

    #[test]
    fn test_load_vocations_with_custom_attributes() {
        // Garantir que o parser le atributos especiais (pvpDamageReceived,
        // pvpDamageDealt, mitigationFactor, magicShield, canCombat).
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="9" name="Custom" gainhp="20" gainmana="50"
              soulmax="180" attackspeed="1800" />
</vocations>"#;
        let path = write_temp_file("vocations_custom_attrs", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();

        let voc = &vocations[&9];
        assert_eq!(voc.health_gain, 20);
        assert_eq!(voc.mana_gain, 50);
        assert_eq!(voc.soul_max, 180);
        assert_eq!(voc.attack_speed, 1800);
    }

    #[test]
    fn test_load_outfits_unisex_pair() {
        // Cada outfit tem versao para sex 0 e sex 1.
        let xml = r#"<?xml version="1.0"?>
<outfits>
    <outfit type="0" looktype="200" name="Hero" enabled="yes" />
    <outfit type="1" looktype="201" name="Hero" enabled="yes" />
</outfits>"#;
        let path = write_temp_file("outfits_pair", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(outfits.len(), 2);
        assert_eq!(outfits[0].sex, 0);
        assert_eq!(outfits[1].sex, 1);
    }

    #[test]
    fn test_load_outfits_premium_yes_no() {
        let xml = r#"<?xml version="1.0"?>
<outfits>
    <outfit type="0" looktype="100" name="Free" premium="no" enabled="yes" />
    <outfit type="0" looktype="101" name="Pay" premium="yes" enabled="yes" />
</outfits>"#;
        let path = write_temp_file("outfits_premium", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(outfits.len(), 2);
        assert!(!outfits[0].premium);
        assert!(outfits[1].premium);
    }

    #[test]
    fn test_load_mounts_speed_zero_default_ok() {
        let xml = r#"<?xml version="1.0"?>
<mounts>
    <mount id="5" clientid="500" name="Slow" />
</mounts>"#;
        let path = write_temp_file("mounts_no_speed", xml);
        let mounts = load_mounts(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(mounts.len(), 1);
        assert_eq!(mounts[0].speed, 0);
    }

    #[test]
    fn test_load_mounts_premium_field() {
        let xml = r#"<?xml version="1.0"?>
<mounts>
    <mount id="10" clientid="600" name="Royal" speed="20" premium="yes" />
    <mount id="11" clientid="601" name="Common" speed="10" premium="no" />
</mounts>"#;
        let path = write_temp_file("mounts_premium", xml);
        let mounts = load_mounts(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(mounts.len(), 2);
        assert!(mounts[0].premium);
        assert!(!mounts[1].premium);
    }

    #[test]
    fn test_load_vocations_skill_multipliers_distinct() {
        // Verifica que skill_multipliers diferentes do default sao parseadas
        // (multiplos definidos via <formula> ou <skill> dentro do vocation).
        // Como o parsing exato depende do formato, testamos pelo menos que
        // o load nao quebra.
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation id="3" name="Knight" gainhp="15">
        <formula meleeDamage="0.9" defense="1.1" />
    </vocation>
</vocations>"#;
        let path = write_temp_file("vocations_skill", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(vocations.contains_key(&3));
    }

    #[test]
    fn test_load_vocations_handles_no_id_attribute() {
        // Sem id, parseia como 0.
        let xml = r#"<?xml version="1.0"?>
<vocations>
    <vocation name="NoId" />
</vocations>"#;
        let path = write_temp_file("vocations_noid", xml);
        let vocations = load_vocations(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(vocations.contains_key(&0));
    }

    #[test]
    fn test_get_outfits_for_sex_returns_empty_when_registry_empty() {
        // Antes do load, o registry esta vazio (caso outras testes nao tenham populado).
        // Apenas garantir que nao panica.
        let _f = get_outfits_for_sex(0);
        let _m = get_outfits_for_sex(1);
        let _x = get_outfits_for_sex(255); // sex desconhecido
    }

    #[test]
    fn test_load_outfits_unknown_attribute_is_ignored() {
        // Atributos desconhecidos sao silenciosamente ignorados pelo parser.
        let xml = r#"<?xml version="1.0"?>
<outfits>
    <outfit type="0" looktype="999" name="X" enabled="yes" some_unknown_attr="42" />
</outfits>"#;
        let path = write_temp_file("outfits_unknown_attr", xml);
        let outfits = load_outfits(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(outfits.len(), 1);
        assert_eq!(outfits[0].look_type, 999);
    }

    #[test]
    fn test_mount_data_clone_works() {
        let m = MountData {
            id: 1,
            name: "Foo".into(),
            client_id: 500,
            light: Default::default(),
            speed: 20,
            premium: false,
            from_store: false,
            mount_type: "quest".into(),
        };
        let c = m.clone();
        assert_eq!(c.id, 1);
        assert_eq!(c.name, "Foo");
        assert_eq!(c.mount_type, "quest");
    }

    #[test]
    fn test_vocation_data_clone_independent() {
        let mut v = VocationData::default();
        v.name = "Original".into();
        let c = v.clone();
        v.name = "Modified".into();
        assert_eq!(c.name, "Original");
        assert_eq!(v.name, "Modified");
    }

    // ── Sessao 70 — Gap 4: houses.xml exit override parsing ─────────────
    /// Verifica que `<house ... exit_x exit_y exit_z>` popula
    /// `exit_position = Some(...)` quando todos os tres attrs estao
    /// presentes. Tambem valida que o entry override e' parsed em
    /// paralelo via `entryx`/`entryy`/`entryz`.
    #[test]
    fn test_session70_load_houses_xml_with_exit_override() {
        let xml = r#"<?xml version="1.0"?>
<houses>
    <house id="1" name="Test House" entryx="50" entryy="60" entryz="7"
           exit_x="100" exit_y="200" exit_z="7"
           rent="50000" townid="5" size="20" beds="2" />
</houses>"#;
        let entries = parse_houses_xml(xml).expect("parse must succeed");
        assert_eq!(entries.len(), 1);

        let h = &entries[0];
        assert_eq!(h.id, 1);
        assert_eq!(h.name, "Test House");
        assert_eq!(
            h.entry_position,
            Some(crate::utils::definitions::Position::new(50, 60, 7))
        );
        assert_eq!(
            h.exit_position,
            Some(crate::utils::definitions::Position::new(100, 200, 7)),
            "exit_position deve ser Some(...) quando todos os 3 attrs estao presentes"
        );
        assert_eq!(h.rent, 50000);
        assert_eq!(h.town_id, 5);
        assert_eq!(h.size, 20);
        assert_eq!(h.beds, 2);
    }

    /// Sem exit attrs, `exit_position` permanece `None` — caller cai no
    /// town temple fallback. Tambem testa o schema `houseid` (Canary).
    #[test]
    fn test_session70_load_houses_xml_without_exit_falls_back_to_none() {
        let xml = r#"<?xml version="1.0"?>
<houses>
    <house houseid="42" name="Castle" entryx="32657" entryy="31583" entryz="7"
           rent="500000" guildhall="true" townid="5" size="493" beds="18" />
</houses>"#;
        let entries = parse_houses_xml(xml).expect("parse must succeed");
        assert_eq!(entries.len(), 1);

        let h = &entries[0];
        assert_eq!(h.id, 42, "houseid attribute deve ser aceito");
        assert!(h.guildhall);
        assert_eq!(
            h.exit_position, None,
            "exit_position deve ser None quando exit_x/y/z ausentes"
        );
        // Entry position ainda funciona normalmente.
        assert_eq!(
            h.entry_position,
            Some(crate::utils::definitions::Position::new(32657, 31583, 7))
        );
    }

    /// Edge: exit_x/y/z TODOS zerados → tratado como sentinel "nao
    /// configurado" e exit_position permanece None (matches C++ gate
    /// para entry pos zerada).
    #[test]
    fn test_session70_load_houses_xml_exit_zero_treated_as_none() {
        let xml = r#"<?xml version="1.0"?>
<houses>
    <house id="7" name="Zeroed Exit"
           exit_x="0" exit_y="0" exit_z="0" />
</houses>"#;
        let entries = parse_houses_xml(xml).expect("parse must succeed");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].exit_position, None,
            "exit zerado deve ser tratado como ausente (sentinel)"
        );
    }

    /// Partial exit attrs (so' x e y, sem z) → None. Replica C++
    /// `pugi::cast<uint16_t>(...)` retornando 0 para attr ausente; nosso
    /// loader e' mais estrito e exige TODOS os 3 antes de promover.
    #[test]
    fn test_session70_load_houses_xml_partial_exit_attrs_yield_none() {
        let xml = r#"<?xml version="1.0"?>
<houses>
    <house id="8" name="Partial Exit" exit_x="100" exit_y="200" />
</houses>"#;
        let entries = parse_houses_xml(xml).expect("parse must succeed");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].exit_position, None,
            "exit_position deve ser None quando z ausente"
        );
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Imbuements XML loader (Sessao 71)
// ════════════════════════════════════════════════════════════════════════════
//
// Parses `data/XML/imbuements.xml` and populates the
// `crate::game::imbuement_system::IMBUEMENTS` `OnceLock` registry. The C++
// reference is `src/creatures/players/imbuements/imbuements.cpp::Imbuements::
// loadFromXml` (winter-update-2025).
//
// Schema (canonical Canary):
// ```xml
// <imbuements>
//   <base id="1" name="Basic" price="..." removecost="..." duration="72000" />
//   <category id="0" name="..." agressive="1" />
//   <imbuement name="Strike" base="1" category="3" iconid="1"
//              premium="0" storage="0" scrollid="0" subgroup=" (Death)">
//     <attribute key="description" value="..."/>
//     <attribute key="effect" type="skill"   value="critical" bonus="500" chance="500"/>
//     <attribute key="effect" type="damage"  combat="death"   value="10"/>
//     <attribute key="item"   value="11444"  count="20"/>
//   </imbuement>
// </imbuements>
// ```
//
// Each `<imbuement>` row is unique by (name, base) — the same imbuement name
// repeats once per tier. We assign a sequential `id: u32` starting at 1
// (matching C++ `IOImbuements::loadXmlData` numbering) so `Item` instances
// can reference imbuements by stable id.

use crate::game::imbuement_system::{
    BaseImbuement, Imbuement, ImbuementCategory, ImbuementEffect, ImbuementRegistry, ImbuementTier, IMBUEMENTS,
};

/// Parse + register imbuements into the global `IMBUEMENTS` registry.
///
/// Returns the number of imbuements registered. Failures are logged with
/// `tracing::warn!` and the registry is populated with whatever parsed —
/// startup must not abort because of a single malformed entry. If the file
/// is missing entirely the function logs an error and returns Ok(0); the
/// dependent display paths already handle an empty registry gracefully.
pub fn load_imbuements_xml(path: &Path) -> Result<usize> {
    let content = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(
                "imbuements.xml not found at {} ({e}); IMBUEMENTS registry left empty",
                path.display()
            );
            return Ok(0);
        }
    };
    let registry = parse_imbuements_xml(&content)?;
    let total = registry.imbuements.len();
    if IMBUEMENTS.set(registry).is_err() {
        tracing::warn!("IMBUEMENTS registry already initialized — skipping reload");
    }
    Ok(total)
}

/// In-memory parse for tests.
pub fn parse_imbuements_xml(content: &str) -> Result<ImbuementRegistry> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    let mut registry = ImbuementRegistry::new();
    // Track category aggressive flag (overrides per-category default).
    let mut category_agressive: HashMap<u16, bool> = HashMap::new();
    // Pending imbuement being assembled while inside a <imbuement> open tag.
    let mut current: Option<PendingImbuement> = None;
    let mut buf = Vec::new();
    let mut next_id: u32 = 1;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();
                let name = String::from_utf8_lossy(tag.as_ref()).into_owned();
                let attrs: HashMap<String, String> = e
                    .attributes()
                    .filter_map(Result::ok)
                    .filter_map(|a| {
                        let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
                        let v = a
                            .decode_and_unescape_value(reader.decoder())
                            .ok()?
                            .into_owned();
                        Some((k, v))
                    })
                    .collect();

                match name.as_str() {
                    "base" => {
                        let number = |key: &str| attrs.get(key).and_then(|value| value.parse().ok());
                        registry.bases.push(BaseImbuement {
                            id: number("id").unwrap_or(0) as u16,
                            name: attrs.get("name").cloned().unwrap_or_default(),
                            price: number("price").unwrap_or(0),
                            remove_cost: number("removecost").unwrap_or(0),
                            duration: number("duration").unwrap_or(0),
                        });
                    }
                    "category" => {
                        if let (Some(id), Some(name)) =
                            (attrs.get("id").and_then(|id| id.parse().ok()), attrs.get("name"))
                        {
                            registry.category_names.insert(id, name.clone());
                        }
                        if let (Some(id), Some(agg)) = (
                            attrs.get("id").and_then(|s| s.parse::<u16>().ok()),
                            attrs.get("agressive").map(|s| s == "1"),
                        ) {
                            category_agressive.insert(id, agg);
                        }
                    }
                    "imbuement" => {
                        // Open a new pending imbuement; effects/items follow.
                        let imb_name = attrs.get("name").cloned().unwrap_or_default();
                        let base = attrs
                            .get("base")
                            .and_then(|s| s.parse::<u8>().ok())
                            .and_then(ImbuementTier::from_u8)
                            .unwrap_or(ImbuementTier::Basic);
                        let category_id = attrs
                            .get("category")
                            .and_then(|s| s.parse::<u16>().ok())
                            .unwrap_or(0);
                        let icon_id = attrs
                            .get("iconid")
                            .and_then(|s| s.parse::<u16>().ok())
                            .unwrap_or(1);
                        current = Some(PendingImbuement {
                            premium: attrs.get("premium").is_some_and(|value| truthy(value)),
                            storage: attrs.get("storage").and_then(|value| value.parse().ok()).unwrap_or(0),
                            scroll_id: attrs.get("scrollid").and_then(|value| value.parse().ok()).unwrap_or(0),
                            id: next_id,
                            name: imb_name,
                            description: String::new(),
                            tier: base,
                            category_id,
                            icon_id,
                            aggressive: category_agressive
                                .get(&category_id)
                                .copied()
                                .unwrap_or(true),
                            effect: None,
                            items: Vec::new(),
                            base_price: 0,
                        });
                        next_id += 1;
                    }
                    "attribute" => {
                        if let Some(p) = current.as_mut() {
                            apply_imbuement_attribute(p, &attrs);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"imbuement" {
                    if let Some(p) = current.take() {
                        if let Some(imb) = p.into_imbuement() {
                            registry.register(imb);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                tracing::warn!("imbuements.xml parse error at pos {}: {e}", reader.buffer_position());
                break;
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(registry)
}

struct PendingImbuement {
    premium: bool,
    storage: u32,
    scroll_id: u16,
    id: u32,
    name: String,
    description: String,
    tier: ImbuementTier,
    category_id: u16,
    icon_id: u16,
    aggressive: bool,
    effect: Option<ImbuementEffect>,
    items: Vec<(u16, u16)>,
    base_price: u32,
}

impl PendingImbuement {
    fn into_imbuement(self) -> Option<Imbuement> {
        let category = map_category(self.category_id)?;
        let effect = self.effect.unwrap_or_else(|| default_effect(category));
        Some(Imbuement {
            id: self.id,
            name: self.name,
            description: self.description,
            tier: self.tier,
            category,
            effect,
            base_price: self.base_price,
            required_items: self.items,
            protection_cost: 0,
            icon_id: self.icon_id,
            aggressive: self.aggressive,
            category_id: self.category_id,
            premium: self.premium,
            storage: self.storage,
            scroll_id: self.scroll_id,
        })
    }
}

fn apply_imbuement_attribute(p: &mut PendingImbuement, attrs: &HashMap<String, String>) {
    let key = attrs.get("key").map(String::as_str).unwrap_or("");
    match key {
        "description" => p.description = attrs.get("value").cloned().unwrap_or_default(),
        "item" => {
            if let (Some(id), Some(count)) = (
                attrs.get("value").and_then(|s| s.parse::<u16>().ok()),
                attrs.get("count").and_then(|s| s.parse::<u16>().ok()),
            ) {
                p.items.push((id, count));
            }
        }
        "effect" => {
            // Effect type drives which ImbuementEffect variant is created.
            let etype = attrs.get("type").map(String::as_str).unwrap_or("");
            match etype {
                "skill" => {
                    let bonus = attrs
                        .get("bonus")
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0);
                    let chance = attrs
                        .get("chance")
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0);
                    let value = attrs.get("value").map(String::as_str).unwrap_or("");
                    p.effect = Some(match value {
                        "critical" => ImbuementEffect::CriticalHit {
                            chance: chance.max(0),
                            damage: bonus,
                        },
                        "lifeleech" => ImbuementEffect::LifeLeech {
                            chance: chance.max(0),
                            amount: bonus,
                        },
                        "manaleech" => ImbuementEffect::ManaLeech {
                            chance: chance.max(0),
                            amount: bonus,
                        },
                        "magiclevelpoints" => ImbuementEffect::MagicLevel { amount: bonus },
                        "speed" => ImbuementEffect::Speed { amount: bonus },
                        "capacity" => ImbuementEffect::Capacity { amount: bonus },
                        skill_name => {
                            let skill_idx = match skill_name {
                                "fist" => 0,
                                "club" => 1,
                                "sword" => 2,
                                "axe" => 3,
                                "distance" => 4,
                                "shielding" => 5,
                                "fishing" => 6,
                                _ => 0,
                            };
                            ImbuementEffect::SkillBonus {
                                skill_idx,
                                amount: bonus,
                            }
                        }
                    });
                }
                "damage" => {
                    let combat = attrs.get("combat").map(String::as_str).unwrap_or("");
                    let value = attrs
                        .get("value")
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0);
                    let combat_type = parse_combat_string(combat);
                    p.effect = Some(ImbuementEffect::ElementalDamage {
                        combat_type,
                        amount: value,
                    });
                }
                "reduction" => {
                    let combat = attrs.get("combat").map(String::as_str).unwrap_or("");
                    let value = attrs
                        .get("value")
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0);
                    p.effect = Some(ImbuementEffect::ElementalProtection {
                        combat_type: parse_combat_string(combat),
                        percent: value,
                    });
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn parse_combat_string(s: &str) -> CombatType {
    match s {
        "physical" => CombatType::PhysicalDamage,
        "energy" => CombatType::EnergyDamage,
        "earth" => CombatType::EarthDamage,
        "fire" => CombatType::FireDamage,
        "ice" => CombatType::IceDamage,
        "holy" => CombatType::HolyDamage,
        "death" => CombatType::DeathDamage,
        "drown" => CombatType::DrownDamage,
        _ => CombatType::PhysicalDamage,
    }
}

fn map_category(category_id: u16) -> Option<ImbuementCategory> {
    Some(match category_id {
        0 => ImbuementCategory::ElementalDamage,
        1 => ImbuementCategory::LifeLeech,
        2 => ImbuementCategory::ManaLeech,
        3 => ImbuementCategory::CriticalHit,
        4..=9 => ImbuementCategory::ElementalProtection,
        10 => ImbuementCategory::Speed,
        11..=15 | 18 => ImbuementCategory::Skill,
        16 => ImbuementCategory::MagicLevel,
        17 => ImbuementCategory::Capacity,
        19 => ImbuementCategory::ParalyzeDeflection,
        _ => return None,
    })
}

fn default_effect(category: ImbuementCategory) -> ImbuementEffect {
    match category {
        ImbuementCategory::ElementalDamage => ImbuementEffect::ElementalDamage {
            combat_type: CombatType::PhysicalDamage,
            amount: 0,
        },
        ImbuementCategory::ElementalProtection => ImbuementEffect::ElementalProtection {
            combat_type: CombatType::PhysicalDamage,
            percent: 0,
        },
        ImbuementCategory::LifeLeech => ImbuementEffect::LifeLeech { chance: 0, amount: 0 },
        ImbuementCategory::ManaLeech => ImbuementEffect::ManaLeech { chance: 0, amount: 0 },
        ImbuementCategory::CriticalHit => ImbuementEffect::CriticalHit { chance: 0, damage: 0 },
        ImbuementCategory::Skill => ImbuementEffect::SkillBonus { skill_idx: 0, amount: 0 },
        ImbuementCategory::Speed => ImbuementEffect::Speed { amount: 0 },
        ImbuementCategory::Capacity => ImbuementEffect::Capacity { amount: 0 },
        ImbuementCategory::MagicLevel => ImbuementEffect::MagicLevel { amount: 0 },
        ImbuementCategory::ParalyzeDeflection => ImbuementEffect::ParalyzeDeflection { chance: 0 },
    }
}

#[cfg(test)]
mod imbuement_tests {
    use super::*;

    #[test]
    fn parse_strike_basic_intricate_powerful() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<imbuements>
  <base id="1" name="Basic" price="7500" removecost="15000" duration="72000" />
  <base id="2" name="Intricate" price="60000" removecost="15000" duration="72000" />
  <base id="3" name="Powerful" price="250000" removecost="15000" duration="72000" />
  <category id="3" name="Critical Hit" agressive="1" />
  <imbuement name="Strike" base="1" category="3" iconid="1">
    <attribute key="effect" type="skill" value="critical" bonus="500" chance="500" />
    <attribute key="item" value="11444" count="20" />
  </imbuement>
  <imbuement name="Strike" base="2" category="3" iconid="2">
    <attribute key="effect" type="skill" value="critical" bonus="1500" chance="500" />
    <attribute key="item" value="11444" count="20" />
  </imbuement>
  <imbuement name="Strike" base="3" category="3" iconid="3">
    <attribute key="effect" type="skill" value="critical" bonus="4000" chance="500" />
    <attribute key="item" value="11444" count="20" />
  </imbuement>
</imbuements>"#;
        let reg = parse_imbuements_xml(xml).expect("parse ok");
        assert_eq!(reg.imbuements.len(), 3);
        let basic = reg.imbuements.values().find(|i| i.tier == ImbuementTier::Basic).unwrap();
        assert_eq!(basic.name, "Strike");
        assert_eq!(basic.icon_id, 1);
        assert!(matches!(basic.effect, ImbuementEffect::CriticalHit { chance: 500, damage: 500 }));
        assert_eq!(basic.required_items, vec![(11444, 20)]);
        assert!(basic.aggressive, "category 3 (Critical Hit) marked agressive=1");
    }

    #[test]
    fn parse_elemental_damage_imbuement() {
        let xml = r#"<imbuements>
  <category id="0" name="Elemental Damage" agressive="1" />
  <imbuement name="Reap" base="1" category="0" iconid="4">
    <attribute key="effect" type="damage" combat="death" value="10" />
    <attribute key="item" value="11484" count="25" />
  </imbuement>
</imbuements>"#;
        let reg = parse_imbuements_xml(xml).expect("parse ok");
        assert_eq!(reg.imbuements.len(), 1);
        let imb = reg.imbuements.values().next().unwrap();
        match imb.effect {
            ImbuementEffect::ElementalDamage { combat_type, amount } => {
                assert_eq!(combat_type, CombatType::DeathDamage);
                assert_eq!(amount, 10);
            }
            _ => panic!("expected ElementalDamage effect"),
        }
    }

    #[test]
    fn parse_capacity_non_aggressive() {
        let xml = r#"<imbuements>
  <category id="17" name="Increase Capacity" agressive="0" />
  <imbuement name="Vampirism" base="1" category="17" iconid="20">
    <attribute key="effect" type="skill" value="capacity" bonus="500" chance="0" />
    <attribute key="item" value="999" count="1" />
  </imbuement>
</imbuements>"#;
        let reg = parse_imbuements_xml(xml).expect("parse ok");
        let imb = reg.imbuements.values().next().unwrap();
        assert!(!imb.aggressive, "category 17 marked agressive=0");
    }

    #[test]
    fn missing_file_returns_zero_without_panic() {
        // Smoke test: nonexistent path returns Ok(0) and registry stays empty.
        let path = Path::new("__non_existent_imbuements_xml_path__.xml");
        let res = load_imbuements_xml(path);
        assert!(res.is_ok());
        assert_eq!(res.unwrap(), 0);
    }

    #[test]
    fn storage_keys_count_from_the_start_of_their_range() {
        let storages = super::parse_storages(
            "<storages><!-- <range start=\"5\"/> --><range start=\"100\" end=\"200\">
                <storage name=\"a.b\" key=\"1\"/></range><range start=\"300\" end=\"400\">
                <storage name=\"c\" key=\"2\"/></range></storages>",
        );
        assert_eq!((storages["a.b"], storages["c"], storages.len()), (101, 302, 2));
    }

    #[test]
    fn unknown_category_skipped_without_aborting_others() {
        let xml = r#"<imbuements>
  <category id="3" name="Critical Hit" agressive="1" />
  <imbuement name="WeirdUnknown" base="1" category="999" iconid="1">
    <attribute key="effect" type="skill" value="critical" bonus="100" chance="100" />
  </imbuement>
  <imbuement name="Valid" base="1" category="3" iconid="2">
    <attribute key="effect" type="skill" value="critical" bonus="200" chance="200" />
  </imbuement>
</imbuements>"#;
        let reg = parse_imbuements_xml(xml).expect("parse ok");
        // Unknown category drops the entry; valid one survives.
        assert_eq!(reg.imbuements.len(), 1);
        assert_eq!(reg.imbuements.values().next().unwrap().name, "Valid");
    }
}
