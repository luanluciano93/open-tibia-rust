//! Skill window (0xA1).

use crate::creatures::player::combat_state::FLAG_INFINITE_CAPACITY;
use crate::creatures::player::Player;
use crate::enums::combat::CombatType;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::OutputMessage;

use super::send::add_double;

/// `Cipbia_Elementals_t` of a damage type (C++ `getCipbiaElement`).
pub fn cipbia_element(combat_type: CombatType) -> u8 {
    match combat_type {
        CombatType::FireDamage => 1,
        CombatType::EarthDamage => 2,
        CombatType::EnergyDamage => 3,
        CombatType::IceDamage => 4,
        CombatType::HolyDamage => 5,
        CombatType::DeathDamage => 6,
        CombatType::Healing => 7,
        CombatType::DrownDamage => 8,
        CombatType::LifeDrain => 9,
        CombatType::ManaDrain => 10,
        CombatType::AgonyDamage | CombatType::NeutralDamage => 11,
        CombatType::PhysicalDamage | CombatType::UndefinedDamage | CombatType::None => 0,
    }
}

/// Chance the tier of a worn item gives, as a fraction, with what the boots
/// add to it when `amplified` (C++ `getForgeSkillStat`).
pub(super) fn forge_chance(player: &Player, slot: u8, amplified: bool) -> f64 {
    const FEET: u8 = 8;
    let Some(item) = player.get_inventory_item(slot) else {
        return 0.0;
    };
    let Some(item_type) = get_item_type(item.type_id) else {
        return 0.0;
    };
    let mut chance = 0.0;
    if item_type.is_weapon() {
        chance = item.get_fatal_chance();
    }
    if item_type.is_armor() {
        chance = item.get_dodge_chance();
    }
    if item_type.is_helmet() {
        chance = item.get_momentum_chance();
    }
    if item_type.is_legs() {
        chance = item.get_transcendence_chance();
    }
    if item_type.is_boots() {
        chance = item.get_amplification_chance();
    }
    if amplified && slot != FEET {
        let boots = player.get_inventory_item(FEET);
        chance *= 1.0 + boots.map_or(0.0, Item::get_amplification_chance) / 100.0;
    }
    chance / 100.0
}

/// A percentage with its two decimals, cut like in C++.
pub(super) fn hundredths(percent: f64) -> u16 {
    (percent * 100.0) as u16
}

/// 0xA1 — C++ `ProtocolGame::AddPlayerSkills`.
pub fn send_player_skills(msg: &mut OutputMessage, player: &Player) {
    let short = |value: i32| value.clamp(0, i32::from(u16::MAX)) as u16;

    msg.write_u8(0xA1);
    msg.write_u16(short(player.total_magic_level() as i32));
    msg.write_u16(short(player.magic_level as i32));
    msg.write_u16(short(player.loyalty_magic_level() as i32));
    msg.write_u16(hundredths(player.magic_level_percent));
    for (index, skill) in player.skills.iter().enumerate().take(7) {
        msg.write_u16(short(player.total_skill(index)));
        msg.write_u16(skill.level);
        msg.write_u16(player.loyalty_skill(index));
        msg.write_u16(hundredths(skill.percent));
    }
    msg.write_u8(0);

    if player.has_flag(FLAG_INFINITE_CAPACITY) {
        msg.write_u32(u32::MAX);
        msg.write_u32(u32::MAX);
    } else {
        msg.write_u32(player.total_capacity());
        msg.write_u32(player.max_capacity);
    }

    let attack = player.shown_attack();
    msg.write_u16(player.flat_damage_healing());
    msg.write_u16(attack.total);
    msg.write_u8(attack.element.map_or(0, cipbia_element));
    add_double(msg, attack.converted, 4);
    msg.write_u8(attack.converted_to.map_or(0, cipbia_element));

    const LIFE_LEECH: usize = 10;
    const MANA_LEECH: usize = 12;
    const CRITICAL_CHANCE: usize = 7;
    const CRITICAL_DAMAGE: usize = 8;
    for skill in [LIFE_LEECH, MANA_LEECH, CRITICAL_CHANCE, CRITICAL_DAMAGE] {
        add_double(msg, f64::from(player.total_skill(skill)) / 10_000.0, 4);
    }
    add_double(msg, forge_chance(player, Player::SLOT_LEFT, true), 4);

    msg.write_u16(player.shown_defense());
    msg.write_u16(short(player.total_armor()));
    msg.write_u16(player.mantra_total());
    add_double(msg, player.get_mitigation() / 100.0, 4);
    add_double(msg, forge_chance(player, 4, true), 4);
    msg.write_u16(player.physical_reflection());

    let absorbs = player.absorbs();
    msg.write_u8(absorbs.len() as u8);
    for (element, absorbed) in absorbs {
        msg.write_u8(cipbia_element(element));
        add_double(msg, absorbed, 4);
    }

    for slot in [1, 7, 8] {
        add_double(msg, forge_chance(player, slot, true), 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_naked_player_gets_the_base_critical_and_no_absorbs() {
        let player = Player::new(1, 1);
        let mut msg = OutputMessage::new();
        send_player_skills(&mut msg, &player);
        let bytes = msg.as_bytes();
        // Opcode, 8 levels of 8 bytes, list, capacities, attack with 2
        // elements, 5 doubles, defenses, 2 doubles, absorbs and 3 doubles.
        assert_eq!(bytes.len(), 1 + 64 + 1 + 8 + 2 + 2 + 1 + 5 + 1 + 25 + 6 + 10 + 2 + 1 + 15);
        let critical = 1 + 64 + 1 + 8 + 2 + 2 + 1 + 5 + 1 + 10;
        let read = |at: usize| {
            i64::from(u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]))
                - 0x7FFF_FFFF
        };
        assert_eq!(read(critical + 1), 500);
        assert_eq!(read(critical + 6), 1000);
    }
}
