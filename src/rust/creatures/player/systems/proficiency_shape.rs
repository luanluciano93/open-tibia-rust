//! Weapon proficiency "Perk Shaping" (protocol 15.30).
//!
//! A slot of the proficiency tree can be replaced by a perk rolled from the
//! vocation's own list. C++ `Proficiencies::decodeShapeIndex` and the
//! `Player::*WeaponProficiencySlot` functions.
//!
//! The effects of the perks in combat are not here: the server does not apply
//! any weapon proficiency perk yet (see `docs/CRYSTAL_PORT.md`).

use crate::creatures::player::player::{Player, WeaponProficiencyEntry};
use crate::enums::creature::VocationType;
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::HashMap;

/// Item spent to bring a shaped perk to the last rank.
pub const ITEM_LUNAR_ASCENSION_ORB: u16 = 53695;

pub const MAX_RANK: u8 = 10;
pub const MAX_SHAPED_SLOTS: usize = 2;
const MODIFY_COSTS: [u64; MAX_SHAPED_SLOTS] = [250, 1000];
const RESHAPE_COST: u64 = 250;
const RESHAPE_OFFERS: usize = 3;

const REGION_SIZE: u16 = 50;
const AUGMENT_ROWS: u16 = 5;
const SPELLS_PER_REGION: u16 = 6;

/// Client spell ids of the shapeable spells of each vocation region.
const SPELLS: [[u16; SPELLS_PER_REGION as usize]; 5] = [
    [80, 105, 106, 59, 316, 261],   // knight
    [124, 302, 303, 258, 57, 122],  // paladin
    [13, 24, 240, 260, 310, 23],    // sorcerer
    [43, 120, 263, 262, 317, 318],  // druid
    [289, 288, 294, 287, 301, 290], // monk
];

/// Perks every vocation can roll: damage against a bestiary class, criticals,
/// gains on hit and on kill, combat skill percentages, strikes and armor.
const GENERAL: [std::ops::RangeInclusive<u16>; 4] = [251..=271, 281..=287, 291..=293, 321..=323];

/// A slot whose perk was replaced. `level` and `position` are 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapedSlot {
    pub level: u8,
    pub position: u8,
    /// Index in the client's catalogue, 1..=323 (not a perk type).
    pub perk: u16,
    /// 0..=10
    pub rank: u8,
}

/// Offers of a reshape, waiting for the player to pick one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReshape {
    pub level: u8,
    pub position: u8,
    pub offers: Vec<u16>,
}

/// What a catalogue index stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapePerk {
    /// `kind` is the C++ `WeaponProficiencyPerkAugmentType_t`.
    SpellAugment {
        region: u8,
        kind: u8,
        spell_id: u16,
    },
    BestiaryDamage {
        class: u8,
    },
    /// Value of the C++ `WeaponProficiencyPerkType_t`.
    Other(u8),
}

/// Decoded catalogue entry with its rank curve (fractions for percentages,
/// whole points for the gains on hit and on kill).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeEntry {
    pub perk: ShapePerk,
    pub rank0: f32,
    pub per_rank: f32,
}

impl ShapeEntry {
    pub fn value_at_rank(&self, rank: u8) -> f32 {
        self.rank0 + self.per_rank * f32::from(rank.min(MAX_RANK))
    }
}

/// Decode a catalogue index the way the client does. `None` for the holes.
pub fn decode_shape_index(index: u16) -> Option<ShapeEntry> {
    let entry = |perk, rank0, per_rank| {
        Some(ShapeEntry {
            perk,
            rank0,
            per_rank,
        })
    };
    let other = |kind, rank0, per_rank| entry(ShapePerk::Other(kind), rank0, per_rank);
    match index {
        1..=250 => {
            let (region, offset) = ((index - 1) / REGION_SIZE, (index - 1) % REGION_SIZE);
            let (row, column) = (offset / 10, offset % 10);
            if column >= SPELLS_PER_REGION {
                return None;
            }
            let (kind, rank0, per_rank) = match row {
                0 => (17, 0.01, 0.002), // critical hit chance
                1 => (16, 0.05, 0.015), // critical extra damage
                2 => (2, 0.01, 0.002),  // base damage
                3 => (15, 0.01, 0.005), // mana leech
                _ => (14, 0.01, 0.011), // life leech
            };
            let spell_id = SPELLS[usize::from(region)][usize::from(column)];
            entry(
                ShapePerk::SpellAugment {
                    region: region as u8,
                    kind,
                    spell_id,
                },
                rank0,
                per_rank,
            )
        }
        251..=271 => entry(
            ShapePerk::BestiaryDamage {
                class: (index - 250) as u8,
            },
            0.005,
            0.002,
        ),
        281 => other(10, 0.005, 0.001), // critical chance of runes
        282 => other(11, 0.005, 0.002), // critical chance of auto-attacks
        283 => other(14, 0.02, 0.013),  // critical damage of runes
        284 => other(15, 0.03, 0.017),  // critical damage of auto-attacks
        285 => other(19, 2.0, 1.0),     // life on hit
        286 => other(20, 4.0, 2.0),     // mana on kill
        287 => other(21, 10.0, 4.0),    // life on kill
        291 => other(33, 0.02, 0.008),  // combat skill as auto-attack damage
        292 => other(34, 0.01, 0.007),  // combat skill as spell damage
        293 => other(35, 0.02, 0.008),  // combat skill as healing
        321 => other(28, 0.02, 0.008),  // alpha strike
        322 => other(29, 0.005, 0.002), // omega strike
        323 => other(30, 0.04, 0.006),  // armor penetration
        _ => None,
    }
}

fn vocation_region(vocation: VocationType) -> Option<u8> {
    match vocation {
        VocationType::Knight | VocationType::EliteKnight => Some(0),
        VocationType::Paladin | VocationType::RoyalPaladin => Some(1),
        VocationType::Sorcerer | VocationType::MasterSorcerer => Some(2),
        VocationType::Druid | VocationType::ElderDruid => Some(3),
        VocationType::Monk | VocationType::ExaltedMonk => Some(4),
        _ => None,
    }
}

/// Whether the client offers this perk to the vocation.
pub fn is_shape_allowed(index: u16, vocation: VocationType) -> bool {
    match decode_shape_index(index) {
        Some(ShapeEntry {
            perk: ShapePerk::SpellAugment { region, .. },
            ..
        }) => vocation_region(vocation) == Some(region),
        Some(_) => true,
        None => false,
    }
}

/// Every perk the vocation can roll: the general ones and its own augments.
pub fn shapeable_perks(vocation: VocationType) -> Vec<u16> {
    let mut perks: Vec<u16> = GENERAL.iter().cloned().flatten().collect();
    if let Some(region) = vocation_region(vocation) {
        let base = u16::from(region) * REGION_SIZE;
        for row in 0..AUGMENT_ROWS {
            perks.extend((1..=SPELLS_PER_REGION).map(|column| base + row * 10 + column));
        }
    }
    perks
}

/// Up to `count` different perks of the vocation, none of them in `excluded`.
fn roll_perks(
    vocation: VocationType,
    count: usize,
    excluded: &[u16],
    rng: &mut impl Rng,
) -> Vec<u16> {
    let mut perks = shapeable_perks(vocation);
    perks.retain(|perk| !excluded.contains(perk));
    perks.choose_multiple(rng, count).copied().collect()
}

/// Request of the 0xB3 packet over one slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeAction {
    Modify,
    Refine,
    Maximise,
    Reshape,
    Clear,
}

/// What the client has to receive after a request that worked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeReply {
    Info,
    Offers,
    /// Info and the new balance of lunar ascension orbs.
    InfoAndOrbs,
}

fn slot_mut(
    entry: &mut WeaponProficiencyEntry,
    level: u8,
    position: u8,
) -> Result<&mut ShapedSlot, String> {
    entry
        .shaped
        .iter_mut()
        .find(|slot| slot.level == level && slot.position == position)
        .ok_or_else(|| "That slot has not been modified yet.".to_string())
}

fn check_dust(player: &Player, cost: u64, action: &str) -> Result<(), String> {
    if player.forge.dust < cost {
        return Err(format!(
            "You need {cost} dust to {action} this perk (you currently have {}).",
            player.forge.dust
        ));
    }
    Ok(())
}

impl Player {
    /// Run a shaping request. `level` and `position` come 0-based from the
    /// client. The error is the message to show.
    pub fn shape_weapon_proficiency(
        &mut self,
        item_id: u16,
        action: ShapeAction,
        level: u8,
        position: u8,
        in_protection_zone: bool,
    ) -> Result<ShapeReply, String> {
        let mut entry = self
            .weapon_proficiencies
            .get(&item_id)
            .cloned()
            .ok_or("You have no proficiency progress on this weapon.")?;
        if !in_protection_zone {
            let verb = match action {
                ShapeAction::Modify => "modify",
                ShapeAction::Refine => "refine",
                _ => "shape",
            };
            return Err(format!(
                "You can only {verb} proficiency slots inside a protection zone."
            ));
        }
        let (level, position) = (level.saturating_add(1), position.saturating_add(1));
        let rng = &mut rand::thread_rng();

        // The entry is a copy: it only replaces the real one when all went well.
        let reply = match action {
            ShapeAction::Modify => {
                if slot_mut(&mut entry, level, position).is_ok() {
                    return Err(
                        "This slot is already shaped. Use Reshape to change its perk.".into(),
                    );
                }
                let Some(&cost) = MODIFY_COSTS.get(entry.shaped.len()) else {
                    return Err("You cannot shape more than two perks on the same weapon.".into());
                };
                check_dust(self, cost, "shape")?;
                let perk = *roll_perks(self.vocation, 1, &[], rng)
                    .first()
                    .ok_or("There is no perk available to shape for your vocation.")?;
                self.forge.dust -= cost;
                entry.shaped.push(ShapedSlot {
                    level,
                    position,
                    perk,
                    rank: 0,
                });
                ShapeReply::Info
            }
            ShapeAction::Refine | ShapeAction::Maximise => {
                let slot = slot_mut(&mut entry, level, position)?;
                if slot.rank >= MAX_RANK {
                    return Err("This perk is already at its maximum rank.".into());
                }
                if action == ShapeAction::Refine {
                    let cost = 125 + 75 * u64::from(slot.rank);
                    check_dust(self, cost, "refine")?;
                    self.forge.dust -= cost;
                    slot.rank += 1;
                    ShapeReply::Info
                } else {
                    if !self.remove_carried_items(ITEM_LUNAR_ASCENSION_ORB, 1) {
                        return Err("You need a lunar ascension orb to maximise this perk.".into());
                    }
                    slot.rank = MAX_RANK;
                    ShapeReply::InfoAndOrbs
                }
            }
            ShapeAction::Reshape => {
                let current = slot_mut(&mut entry, level, position)?.perk;
                check_dust(self, RESHAPE_COST, "reshape")?;
                self.forge.dust -= RESHAPE_COST;
                entry.reshape = Some(PendingReshape {
                    level,
                    position,
                    offers: roll_perks(self.vocation, RESHAPE_OFFERS, &[current], rng),
                });
                ShapeReply::Offers
            }
            ShapeAction::Clear => {
                slot_mut(&mut entry, level, position)
                    .map_err(|_| "That slot has not been modified.")?;
                entry
                    .shaped
                    .retain(|slot| slot.level != level || slot.position != position);
                ShapeReply::Info
            }
        };
        self.weapon_proficiencies.insert(item_id, entry);
        Ok(reply)
    }

    /// Take the `offer`-th perk of the pending reshape. False when there was
    /// nothing to pick.
    pub fn pick_reshape_offer(&mut self, item_id: u16, offer: u8) -> bool {
        let Some(entry) = self.weapon_proficiencies.get_mut(&item_id) else {
            return false;
        };
        let Some(pending) = entry.reshape.clone() else {
            return false;
        };
        let Some(&perk) = pending.offers.get(usize::from(offer)) else {
            return false;
        };
        entry.reshape = None;
        match slot_mut(entry, pending.level, pending.position) {
            Ok(slot) => {
                slot.perk = perk;
                true
            }
            Err(_) => false,
        }
    }

    /// Roll again the shaped perks the client does not offer to the player's
    /// vocation (after a vocation change), keeping the rank.
    pub fn sanitize_shaped_slots(&mut self, item_id: u16) {
        let vocation = self.vocation;
        let Some(entry) = self.weapon_proficiencies.get_mut(&item_id) else {
            return;
        };
        for slot in &mut entry.shaped {
            if !is_shape_allowed(slot.perk, vocation) {
                if let Some(&perk) = roll_perks(vocation, 1, &[], &mut rand::thread_rng()).first() {
                    slot.perk = perk;
                }
            }
        }
    }
}

/// `players.weapon_proficiencies`, in the C++ layout: the experience and active
/// perks of each weapon, then a section with the shaped slots. Databases from
/// before 15.30 do not have the second section.
pub fn proficiencies_to_blob(entries: &HashMap<u16, WeaponProficiencyEntry>) -> Vec<u8> {
    let mut items: Vec<_> = entries.iter().collect();
    items.sort_unstable_by_key(|(&item_id, _)| item_id);
    items.truncate(usize::from(u16::MAX));

    let mut blob = Vec::new();
    blob.extend_from_slice(&(items.len() as u16).to_le_bytes());
    for (item_id, entry) in &items {
        blob.extend_from_slice(&item_id.to_le_bytes());
        blob.extend_from_slice(&entry.experience.to_le_bytes());
        let perks = &entry.active_perks[..entry.active_perks.len().min(usize::from(u8::MAX))];
        blob.push(perks.len() as u8);
        for &(level, position) in perks {
            blob.extend_from_slice(&[level, position]);
        }
    }

    items.retain(|(_, entry)| !entry.shaped.is_empty());
    blob.extend_from_slice(&(items.len() as u16).to_le_bytes());
    for (item_id, entry) in items {
        blob.extend_from_slice(&item_id.to_le_bytes());
        let slots = &entry.shaped[..entry.shaped.len().min(usize::from(u8::MAX))];
        blob.push(slots.len() as u8);
        for slot in slots {
            blob.extend_from_slice(&[slot.level, slot.position]);
            blob.extend_from_slice(&slot.perk.to_le_bytes());
            blob.push(slot.rank);
        }
    }
    blob
}

/// Read what [`proficiencies_to_blob`] wrote. A cut blob keeps what came whole.
pub fn proficiencies_from_blob(blob: &[u8]) -> HashMap<u16, WeaponProficiencyEntry> {
    fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
        let (head, tail) = rest.split_first_chunk::<N>()?;
        *rest = tail;
        Some(*head)
    }

    let mut entries: HashMap<u16, WeaponProficiencyEntry> = HashMap::new();
    let mut rest = blob;
    let mut read = || -> Option<()> {
        for _ in 0..u16::from_le_bytes(take(&mut rest)?) {
            let item_id = u16::from_le_bytes(take(&mut rest)?);
            let experience = u32::from_le_bytes(take(&mut rest)?);
            let [count] = take(&mut rest)?;
            let mut active_perks = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                let [level, position] = take(&mut rest)?;
                active_perks.push((level, position));
            }
            entries.insert(
                item_id,
                WeaponProficiencyEntry {
                    experience,
                    active_perks,
                    ..Default::default()
                },
            );
        }
        for _ in 0..u16::from_le_bytes(take(&mut rest)?) {
            let item_id = u16::from_le_bytes(take(&mut rest)?);
            let [count] = take(&mut rest)?;
            for _ in 0..count {
                let [level, position, low, high, rank] = take(&mut rest)?;
                if let Some(entry) = entries.get_mut(&item_id) {
                    let perk = u16::from_le_bytes([low, high]);
                    entry.shaped.push(ShapedSlot {
                        level,
                        position,
                        perk,
                        rank,
                    });
                }
            }
        }
        Some(())
    };
    let _ = read();
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEAPON: u16 = 3288;

    fn knight(dust: u64) -> Player {
        let mut player = Player::new(1, 1);
        player.vocation = VocationType::EliteKnight;
        player.forge.dust = dust;
        player.weapon_proficiencies.insert(
            WEAPON,
            WeaponProficiencyEntry {
                experience: 500,
                ..Default::default()
            },
        );
        player
    }

    fn shape(player: &mut Player, action: ShapeAction, position: u8) -> Result<ShapeReply, String> {
        player.shape_weapon_proficiency(WEAPON, action, 0, position, true)
    }

    #[test]
    fn catalogue_matches_the_client() {
        let augment = decode_shape_index(1).unwrap();
        assert_eq!(
            augment.perk,
            ShapePerk::SpellAugment {
                region: 0,
                kind: 17,
                spell_id: 80
            }
        );
        // Monk, life leech, sixth spell: the last augment.
        let last = decode_shape_index(246).unwrap();
        assert_eq!(
            last.perk,
            ShapePerk::SpellAugment {
                region: 4,
                kind: 14,
                spell_id: 290
            }
        );
        assert!((last.value_at_rank(10) - 0.12).abs() < 1e-6);
        assert_eq!(
            decode_shape_index(271).unwrap().perk,
            ShapePerk::BestiaryDamage { class: 21 }
        );
        assert_eq!(decode_shape_index(287).unwrap().value_at_rank(200), 50.0);
        for hole in [0, 7, 10, 250, 272, 280, 288, 294, 320, 324, u16::MAX] {
            assert_eq!(decode_shape_index(hole), None, "{hole}");
        }
    }

    #[test]
    fn each_vocation_gets_64_perks() {
        for vocation in [
            VocationType::Knight,
            VocationType::RoyalPaladin,
            VocationType::Sorcerer,
            VocationType::ElderDruid,
            VocationType::Monk,
        ] {
            let perks = shapeable_perks(vocation);
            assert_eq!(perks.len(), 64);
            assert!(perks.iter().all(|&perk| is_shape_allowed(perk, vocation)));
        }
        assert_eq!(shapeable_perks(VocationType::None).len(), 34);
        assert!(!is_shape_allowed(1, VocationType::Druid));
        assert!(!is_shape_allowed(7, VocationType::Knight));
    }

    #[test]
    fn modify_costs_250_then_1000_and_stops_at_two() {
        let mut player = knight(1300);
        assert_eq!(
            shape(&mut player, ShapeAction::Modify, 0),
            Ok(ShapeReply::Info)
        );
        assert_eq!(player.forge.dust, 1050);
        assert!(shape(&mut player, ShapeAction::Modify, 0)
            .unwrap_err()
            .contains("already"));
        assert_eq!(
            shape(&mut player, ShapeAction::Modify, 1),
            Ok(ShapeReply::Info)
        );
        assert_eq!(player.forge.dust, 50);
        assert!(shape(&mut player, ShapeAction::Modify, 2)
            .unwrap_err()
            .contains("two perks"));
        assert_eq!(player.weapon_proficiencies[&WEAPON].shaped.len(), 2);
    }

    #[test]
    fn a_refused_request_costs_nothing() {
        let mut player = knight(249);
        assert!(shape(&mut player, ShapeAction::Modify, 0)
            .unwrap_err()
            .contains("250 dust"));
        player.forge.dust = 5000;
        assert!(player
            .shape_weapon_proficiency(WEAPON, ShapeAction::Modify, 0, 0, false)
            .unwrap_err()
            .contains("protection zone"));
        assert!(player
            .shape_weapon_proficiency(1, ShapeAction::Modify, 0, 0, true)
            .is_err());
        assert!(shape(&mut player, ShapeAction::Refine, 0).is_err());
        assert!(shape(&mut player, ShapeAction::Reshape, 0).is_err());
        assert!(shape(&mut player, ShapeAction::Clear, 0).is_err());
        assert_eq!(player.forge.dust, 5000);
        assert!(player.weapon_proficiencies[&WEAPON].shaped.is_empty());
    }

    #[test]
    fn refine_gets_dearer_until_rank_ten() {
        let mut player = knight(250 + 4625);
        shape(&mut player, ShapeAction::Modify, 0).unwrap();
        for _ in 0..10 {
            shape(&mut player, ShapeAction::Refine, 0).unwrap();
        }
        assert_eq!(player.forge.dust, 0); // 125 + 200 + ... + 800
        assert_eq!(
            player.weapon_proficiencies[&WEAPON].shaped[0].rank,
            MAX_RANK
        );
        player.forge.dust = 9999;
        assert!(shape(&mut player, ShapeAction::Refine, 0).is_err());
        assert_eq!(player.forge.dust, 9999);
    }

    #[test]
    fn maximise_spends_an_orb() {
        let mut player = knight(250);
        shape(&mut player, ShapeAction::Modify, 0).unwrap();
        assert!(shape(&mut player, ShapeAction::Maximise, 0)
            .unwrap_err()
            .contains("orb"));
        player.inventory[3] = Some(crate::items::item::Item::from_type_with_id(
            0,
            ITEM_LUNAR_ASCENSION_ORB,
            1,
        ));
        assert_eq!(
            shape(&mut player, ShapeAction::Maximise, 0),
            Ok(ShapeReply::InfoAndOrbs)
        );
        assert_eq!(
            player.weapon_proficiencies[&WEAPON].shaped[0].rank,
            MAX_RANK
        );
        assert_eq!(player.carried_item_count(ITEM_LUNAR_ASCENSION_ORB), 0);
    }

    #[test]
    fn reshape_keeps_the_rank_and_never_repeats_the_perk() {
        let mut player = knight(250 + 125 + 250);
        shape(&mut player, ShapeAction::Modify, 0).unwrap();
        shape(&mut player, ShapeAction::Refine, 0).unwrap();
        let before = player.weapon_proficiencies[&WEAPON].shaped[0].perk;
        assert_eq!(
            shape(&mut player, ShapeAction::Reshape, 0),
            Ok(ShapeReply::Offers)
        );
        let offers = player.weapon_proficiencies[&WEAPON]
            .reshape
            .clone()
            .unwrap()
            .offers;
        assert_eq!(offers.len(), 3);
        assert!(!offers.contains(&before));
        assert!(!player.pick_reshape_offer(WEAPON, 3));
        assert!(player.pick_reshape_offer(WEAPON, 2));
        let slot = player.weapon_proficiencies[&WEAPON].shaped[0];
        assert_eq!((slot.perk, slot.rank), (offers[2], 1));
        assert!(!player.pick_reshape_offer(WEAPON, 0), "the offer is spent");
    }

    #[test]
    fn changing_vocation_rolls_again_only_what_it_lost() {
        let mut player = knight(0);
        let entry = player.weapon_proficiencies.get_mut(&WEAPON).unwrap();
        entry.shaped = vec![
            ShapedSlot {
                level: 1,
                position: 1,
                perk: 1,
                rank: 4,
            },
            ShapedSlot {
                level: 2,
                position: 1,
                perk: 281,
                rank: 2,
            },
        ];
        player.vocation = VocationType::Druid;
        player.sanitize_shaped_slots(WEAPON);
        let shaped = &player.weapon_proficiencies[&WEAPON].shaped;
        assert!(is_shape_allowed(shaped[0].perk, VocationType::Druid));
        assert_eq!(shaped[0].rank, 4);
        assert_eq!(shaped[1].perk, 281);
    }

    #[test]
    fn blob_round_trips_and_reads_old_databases() {
        let mut entries = HashMap::new();
        entries.insert(
            5u16,
            WeaponProficiencyEntry {
                experience: 7,
                active_perks: vec![(1, 2)],
                shaped: vec![ShapedSlot {
                    level: 3,
                    position: 1,
                    perk: 0x0123,
                    rank: 9,
                }],
                reshape: None,
            },
        );
        entries.insert(
            6,
            WeaponProficiencyEntry {
                experience: 1,
                ..Default::default()
            },
        );
        let blob = proficiencies_to_blob(&entries);
        assert_eq!(
            blob,
            [
                2, 0, 5, 0, 7, 0, 0, 0, 1, 1, 2, 6, 0, 1, 0, 0, 0, 0, // weapons
                1, 0, 5, 0, 1, 3, 1, 0x23, 0x01, 9, // shaped slots
            ]
        );
        assert_eq!(proficiencies_from_blob(&blob), entries);

        // Before 15.30 the blob ended after the weapons.
        let old = proficiencies_from_blob(&blob[..18]);
        assert_eq!(old[&5].active_perks, vec![(1, 2)]);
        assert!(old[&5].shaped.is_empty());
        for cut in 0..blob.len() {
            let _ = proficiencies_from_blob(&blob[..cut]);
        }
        assert!(proficiencies_from_blob(&[]).is_empty());
    }
}
