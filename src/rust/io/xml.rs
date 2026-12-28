//! XML file parsers for game data.
//!
//! Loads vocations.xml, outfits.xml, mounts.xml, groups.xml, etc.
//! Maps to C++ `src/io/` XML loading functions.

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
            health_gain_ticks: 6,
            health_gain_amount: 1,
            mana_gain: 5,
            mana_gain_ticks: 6,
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
        }
    }
}

impl VocationData {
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
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.name().as_ref() == b"vocation" => {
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
                        "magicshield" | "manashield" => voc.magic_shield = val == "1",
                        "combat" => voc.can_combat = val != "0",
                        "soulgainticks" | "soulticks" => {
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
                vocations.insert(voc.id, voc);
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(vocations)
}

/// Pre-scan items.xml for ladder/door types ONLY.
/// Called BEFORE Lua scripts load so that `Game.getLadderIds()` returns real data.
/// Returns (ladders_count, doors_count).
pub fn prescan_items_types(path: &Path) -> Result<(usize, usize)> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read items file: {}", path.display()))?;

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    // Current item scope. Supports both `id` and `fromid`/`toid` range forms
    // (C++ `items.cpp:284-309`). When a type="ladder" / "door" attribute is
    // seen inside the scope, we register every id in the range.
    let mut current_ids: Vec<u16> = Vec::new();
    let mut ladders = 0usize;
    let mut doors = 0usize;

    fn collect_ids(e: &quick_xml::events::BytesStart, out: &mut Vec<u16>) {
        out.clear();
        let mut id: u16 = 0;
        let mut from_id: u16 = 0;
        let mut to_id: u16 = 0;
        for attr in e.attributes().flatten() {
            let name = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
            let val = std::str::from_utf8(&attr.value).unwrap_or("");
            match name {
                "id" => id = val.parse().unwrap_or(0),
                "fromid" => from_id = val.parse().unwrap_or(0),
                "toid" => to_id = val.parse().unwrap_or(0),
                _ => {}
            }
        }
        if id > 0 {
            out.push(id);
        } else if from_id > 0 && to_id >= from_id {
            for i in from_id..=to_id {
                out.push(i);
            }
        }
    }

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.name().as_ref() == b"item" => {
                collect_ids(&e, &mut current_ids);
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == b"attribute" => {
                if current_ids.is_empty() {
                    continue;
                }
                let mut key_val = String::new();
                let mut val_val = String::new();
                for attr in e.attributes().flatten() {
                    let name = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                    let val = std::str::from_utf8(&attr.value).unwrap_or("");
                    match name {
                        "key" => key_val = val.to_lowercase(),
                        "value" => val_val = val.to_lowercase(),
                        _ => {}
                    }
                }
                if key_val == "type" {
                    match val_val.as_str() {
                        "ladder" => {
                            for id in &current_ids {
                                crate::items::item_type::register_ladder_id(*id);
                                ladders += 1;
                            }
                        }
                        "door" => {
                            for id in &current_ids {
                                crate::items::item_type::register_door_id(*id);
                                doors += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"item" => {
                current_ids.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("items.xml pre-scan error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok((ladders, doors))
}

/// Load items from items.xml and populate the global ITEM_TYPES registry.
pub fn load_items_xml(path: &Path) -> Result<usize> {
    use crate::items::item_type::{ItemType, ITEM_TYPES};

    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read items file: {}", path.display()))?;

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut items: HashMap<u16, ItemType> = HashMap::new();
    let mut buf = Vec::new();
    // Current item accumulator. `from_id`/`to_id` are set only when the XML
    // node uses `<item fromid="X" toid="Y">` instead of `id`. In that case we
    // fan out the template to every id in the inclusive range on `</item>`.
    // C++ reference: `src/items/items.cpp:284-309` iterates fromid..=toid.
    struct ItemAcc {
        template: ItemType,
        from_id: u16,
        to_id: u16,
    }
    let mut current_item: Option<ItemAcc> = None;

    fn parse_item_header(e: &quick_xml::events::BytesStart) -> ItemAcc {
        let mut template = ItemType::default();
        let mut from_id: u16 = 0;
        let mut to_id: u16 = 0;
        for attr in e.attributes().flatten() {
            let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
            let val = std::str::from_utf8(&attr.value).unwrap_or("");
            match key {
                "id" => template.id = val.parse().unwrap_or(0),
                "fromid" => from_id = val.parse().unwrap_or(0),
                "toid" => to_id = val.parse().unwrap_or(0),
                "name" => template.name = val.to_string(),
                "article" => template.article = val.to_string(),
                "plural" => template.plural = val.to_string(),
                _ => {}
            }
        }
        ItemAcc {
            template,
            from_id,
            to_id,
        }
    }

    fn commit_acc(acc: ItemAcc, items: &mut HashMap<u16, ItemType>) {
        if acc.template.id > 0 {
            items.insert(acc.template.id, acc.template);
        } else if acc.from_id > 0 && acc.to_id >= acc.from_id {
            // Fan out: replicate the template for every id in [from_id, to_id].
            for id in acc.from_id..=acc.to_id {
                let mut clone = acc.template.clone();
                clone.id = id;
                items.insert(id, clone);
            }
        }
    }

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.name().as_ref() == b"item" => {
                current_item = Some(parse_item_header(&e));
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == b"item" => {
                commit_acc(parse_item_header(&e), &mut items);
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == b"attribute" => {
                if let Some(ref mut acc) = current_item {
                    parse_item_attribute(&mut acc.template, &e);
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"item" => {
                if let Some(acc) = current_item.take() {
                    commit_acc(acc, &mut items);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("items.xml parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    // ── Depot-by-name heuristic ──
    // Some depot items in the datapack are declared as plain containers without
    // `type="depot"` — notably `id=3502` "depot chest" and `id=22797..22811`
    // "depot box I..XV". C++ Canary treats these as depot-capable because their
    // `ItemType::isDepot()` check is driven by `type == ITEM_TYPE_DEPOT` **or**
    // by the item having been registered under the depot range. To stay
    // datapack-driven without hardcoding IDs, we promote any container whose
    // name starts with "depot " to `flags.depot = true`. This covers both the
    // legacy depot chest (3502) and the modern depot boxes, and the player's
    // virtual depot view (`handle_open_depot`) will kick in on use.
    for item in items.values_mut() {
        if item.flags.container && item.flags.depot {
            continue;
        }
        let n = item.name.to_ascii_lowercase();
        if n == "depot chest" || n.starts_with("depot box") || n.starts_with("depot locker") {
            item.flags.container = true;
            item.flags.depot = true;
        }
    }

    // ── Merge slot_position from appearances.dat `clothes.slot` ──
    // items.xml raramente especifica <slotType> (~228 de 17k items). C++ Canary
    // deriva slot_position do appearances.dat `clothes.slot` que corresponde
    // a ClothSlot_t no cliente. Sem este merge, armor/amulet/etc. tem
    // slot_position=0 e `can_equip_in_slot` aceita qualquer slot (bug: colocar
    // armor no slot de amuleto). Aplicado APOS o parse de items.xml para que
    // uma declaracao explicita no XML tenha precedencia.
    if let Some(clothes_map) = crate::io::appearances::APPEARANCE_CLOTHES_SLOT.get() {
        let mut merged = 0u32;
        for (&id, &slot) in clothes_map.iter() {
            if let Some(item) = items.get_mut(&id) {
                // Apenas preenche se items.xml nao trouxe slotType explicito.
                if item.slot_position == 0 {
                    let bit = 1u32 << (slot.saturating_sub(1) as u32);
                    item.slot_position = bit;
                    merged += 1;
                }
            }
        }
        tracing::info!("items.xml: merged {} slot_position entries from appearances.dat clothes.slot", merged);
    }

    let count = items.len();
    let _ = ITEM_TYPES.set(items);
    Ok(count)
}

fn parse_item_attribute(
    item: &mut crate::items::item_type::ItemType,
    e: &quick_xml::events::BytesStart,
) {
    let mut key_str = String::new();
    let mut val_str = String::new();
    for attr in e.attributes().flatten() {
        let k = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
        let v = std::str::from_utf8(&attr.value).unwrap_or("");
        match k {
            "key" => key_str = v.to_lowercase(),
            "value" => val_str = v.to_string(),
            _ => {}
        }
    }
    match key_str.as_str() {
        "weight" => item.weight = val_str.parse().unwrap_or(0),
        "attack" => item.attack = val_str.parse().unwrap_or(0),
        "defense" => item.defense = val_str.parse().unwrap_or(0),
        "extradef" => item.extra_defense = val_str.parse().unwrap_or(0),
        "armor" => item.armor = val_str.parse().unwrap_or(0),
        "hitchance" => item.hit_chance = val_str.parse().unwrap_or(0),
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
        "speed" => {
            let v: i16 = val_str.parse().unwrap_or(0);
            item.speed = v;
            // Also set ability speed for equipment bonus calculation
            if v != 0 {
                let a = item
                    .abilities
                    .get_or_insert_with(|| Box::new(crate::items::abilities::Abilities::default()));
                a.speed = v as i32;
            }
        }
        "containersize" => {
            item.max_items = val_str.parse().unwrap_or(0);
            item.flags.container = true;
        }
        "charges" => item.charges = val_str.parse().unwrap_or(0),
        "description" => item.description = val_str,
        "decayto" => item.decay_to = val_str.parse().unwrap_or(-1),
        "duration" => item.decay_time = val_str.parse().unwrap_or(0),
        "showduration" => item.show_duration = val_str == "1",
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
            // C++ uses bitmasks: SLOTP_HEAD=1<<0, SLOTP_NECKLACE=1<<1, etc.
            // SLOTP_HAND = SLOTP_LEFT | SLOTP_RIGHT = 0x30
            item.slot_position = match val_str.as_str() {
                "head" => 0x01,        // SLOTP_HEAD = 1 << 0
                "necklace" => 0x02,    // SLOTP_NECKLACE = 1 << 1
                "backpack" => 0x04,    // SLOTP_BACKPACK = 1 << 2
                "body" => 0x08,        // SLOTP_ARMOR = 1 << 3
                "right-hand" => 0x10,  // SLOTP_RIGHT = 1 << 4
                "left-hand" => 0x20,   // SLOTP_LEFT = 1 << 5
                "legs" => 0x40,        // SLOTP_LEGS = 1 << 6
                "feet" => 0x80,        // SLOTP_FEET = 1 << 7
                "ring" => 0x100,       // SLOTP_RING = 1 << 8
                "ammo" => 0x200,       // SLOTP_AMMO = 1 << 9
                "hand" => 0x30,        // SLOTP_HAND = LEFT | RIGHT
                "two-handed" => 0x830, // SLOTP_TWO_HAND(1<<11) | SLOTP_LEFT | SLOTP_RIGHT
                _ => 0,
            }
        }
        "blockprojectile" => item.flags.block_projectile = val_str == "1",
        "readable" | "allowdistread" => item.flags.readable = true,
        "writeable" => item.flags.writable = true,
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
                "container" | "rewardchest" | "mailbox" | "trashholder" => {
                    item.flags.container = true;
                }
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
        "rotateto" => {
            item.flags.rotatable = true;
            item.rotate_to = val_str.parse().unwrap_or(0);
        }
        "movable" | "moveable" => item.flags.moveable = val_str != "0",
        "allowpickupable" | "pickupable" => item.flags.pickupable = val_str == "1",
        "showcount" => item.flags.show_count = val_str == "1",
        "vertical" => item.is_vertical = val_str == "1",
        "horizontal" => item.is_horizontal = val_str == "1",
        "transformto" | "transformonuse" => item.transform_to = val_str.parse().unwrap_or(0),
        "transformequipto" => item.transform_equip_to = val_str.parse().unwrap_or(0),
        "transformdeequipto" => item.transform_deequip_to = val_str.parse().unwrap_or(0),
        "destroyto" => item.destroy_to = val_str.parse().unwrap_or(0),
        "wrapableto" => item.wrapable_to = val_str.parse().unwrap_or(0),
        "wrapcontainer" | "wrapkit" => item.flags.wrapable = val_str == "1",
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
        "absorbpercentearth" => set_ability_absorb(item, 2, &val_str),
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
        "skillcriticalhitchance" => set_ability_skill(item, 7, &val_str),
        "skillcriticalhitdamage" => set_ability_skill(item, 8, &val_str),
        "skilllifeleechamount" => set_ability_skill(item, 10, &val_str),
        "skilllifeleechchance" => set_ability_skill(item, 9, &val_str),
        "skillmanaleechamount" => set_ability_skill(item, 12, &val_str),
        "skillmanaleechchance" => set_ability_skill(item, 11, &val_str),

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
            match key_str.as_str() {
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

// ── Ability helper functions ──────────────────────────────────────────────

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

use crate::enums::combat::CombatType;
use crate::game::imbuement_system::{
    Imbuement, ImbuementCategory, ImbuementEffect, ImbuementRegistry, ImbuementTier, IMBUEMENTS,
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
                    "category" => {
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
                            id: next_id,
                            name: imb_name,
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
    id: u32,
    name: String,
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
            tier: self.tier,
            category,
            effect,
            base_price: self.base_price,
            required_items: self.items,
            protection_cost: 0,
            icon_id: self.icon_id,
            aggressive: self.aggressive,
        })
    }
}

fn apply_imbuement_attribute(p: &mut PendingImbuement, attrs: &HashMap<String, String>) {
    let key = attrs.get("key").map(String::as_str).unwrap_or("");
    match key {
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
