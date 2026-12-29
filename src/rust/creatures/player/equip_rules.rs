//! Who may wear what, and where.
//!
//! C++ side: `Player::queryAdd` for the slots and `MoveEvent::EquipItem` for the
//! level, the magic level, the premium time and the vocation. A refusal is the
//! `RETURNVALUE_*` that the player reads.

use crate::creatures::player::combat_state::FLAG_IGNORE_WEAPON_CHECK;
use crate::creatures::player::Player;
use crate::items::item::Item;
use crate::items::item_script::{equip_allows, slot_bit};
use crate::items::item_type::{get_item_type, ItemType};

const SLOT_RIGHT: usize = 5;
const SLOT_LEFT: usize = 6;
const SLOT_AMMO: usize = 10;
const WEAPON_FIST: u8 = 9;

pub const NOT_ENOUGH_ROOM: u16 = 5;
const DROP_TWO_HANDED: u16 = 13;
const BOTH_HANDS_FREE: u16 = 14;
const ONLY_ONE_WEAPON: u16 = 15;
pub const CANNOT_DRESS: u16 = 17;
const IN_BOTH_HANDS: u16 = 19;
const ONLY_ONE_SHIELD: u16 = 66;

fn worn(inventory: &[Option<Item>], slot: usize) -> Option<&'static ItemType> {
    get_item_type(inventory[slot].as_ref()?.type_id)
}

/// Whether `slot` takes an item of this type, with what is already worn.
pub fn slot_check(inventory: &[Option<Item>], slot: usize, it: &ItemType) -> Result<(), u16> {
    match slot {
        SLOT_RIGHT => right_check(it, worn(inventory, SLOT_LEFT)),
        SLOT_LEFT => left_check(it, worn(inventory, SLOT_RIGHT)),
        SLOT_AMMO if crate::config::get_boolean("enablePlayerPutItemInAmmoSlot") => Ok(()),
        _ if it.slot_position & slot_bit(slot) != 0 => Ok(()),
        _ => Err(elsewhere(it)),
    }
}

/// Refusal of a slot that is not the one of the item.
fn elsewhere(it: &ItemType) -> u16 {
    const BODY: u32 = ItemType::SLOTP_HEAD
        | ItemType::SLOTP_NECKLACE
        | ItemType::SLOTP_BACKPACK
        | ItemType::SLOTP_ARMOR
        | ItemType::SLOTP_LEGS
        | ItemType::SLOTP_FEET
        | ItemType::SLOTP_RING;
    if it.slot_position & BODY == 0 && it.is_two_handed() { IN_BOTH_HANDS } else { CANNOT_DRESS }
}

/// The hands an item is made for; the ones for no hand count as for both.
fn hands(it: &ItemType) -> u32 {
    it.slot_position & ItemType::SLOTP_HAND
}

fn right_check(it: &ItemType, left: Option<&ItemType>) -> Result<(), u16> {
    let with_bow =
        it.is_quiver() && left.is_some_and(|left| left.weapon_type == ItemType::WEAPON_DISTANCE);
    if hands(it) != ItemType::SLOTP_LEFT {
        if !it.is_shield() && !it.is_quiver() {
            return Err(CANNOT_DRESS);
        }
        if !with_bow && left.is_some_and(|left| left.is_two_handed() || it.is_two_handed()) {
            return Err(BOTH_HANDS_FREE);
        }
    } else if it.is_two_handed() {
        return Err(CANNOT_DRESS);
    } else if let Some(left) = left.filter(|_| !with_bow) {
        other_hand_check(it, left)?;
    }
    fist_check(it, left)
}

fn left_check(it: &ItemType, right: Option<&ItemType>) -> Result<(), u16> {
    if it.is_quiver() {
        return Err(CANNOT_DRESS);
    }
    if it.is_two_handed() {
        let with_quiver = it.weapon_type == ItemType::WEAPON_DISTANCE;
        if right.is_some_and(|right| !(with_quiver && right.is_quiver())) {
            return Err(BOTH_HANDS_FREE);
        }
    } else if hands(it) != ItemType::SLOTP_RIGHT {
        if !it.is_weapon() {
            return Err(CANNOT_DRESS);
        }
    } else if let Some(right) = right {
        other_hand_check(it, right)?;
    }
    fist_check(it, right)
}

/// An item made for one hand only, in the other one.
fn other_hand_check(it: &ItemType, other: &ItemType) -> Result<(), u16> {
    if other.is_two_handed() {
        Err(DROP_TWO_HANDED)
    } else if it.is_shield() && other.is_shield() {
        Err(ONLY_ONE_SHIELD)
    } else if it.is_weapon() && other.is_weapon() {
        Err(ONLY_ONE_WEAPON)
    } else {
        Ok(())
    }
}

/// Fists do not go with a shield.
fn fist_check(it: &ItemType, other: Option<&ItemType>) -> Result<(), u16> {
    let clash = other.is_some_and(|other| {
        (it.is_shield() && other.weapon_type == WEAPON_FIST)
            || (it.weapon_type == WEAPON_FIST && other.is_shield())
    });
    if clash { Err(CANNOT_DRESS) } else { Ok(()) }
}

impl Player {
    /// Whether the player may wear an item of this type in `slot` now.
    pub fn equip_check(&self, slot: usize, it: &ItemType) -> Result<(), u16> {
        slot_check(&self.inventory, slot, it)?;
        if self.meets_equip(slot, it) { Ok(()) } else { Err(CANNOT_DRESS) }
    }

    /// Whether the player meets what the equip event of the item asks.
    pub(crate) fn meets_equip(&self, slot: usize, it: &ItemType) -> bool {
        self.has_flag(FLAG_IGNORE_WEAPON_CHECK)
            || equip_allows(it, slot, |script| {
                self.level >= script.level
                    && self.total_magic_level() >= script.magic_level
                    && (!script.premium || self.is_premium())
                    && script.accepts_vocation(self.vocation_name())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::creature::{CreatureType, VocationType};
    use crate::items::container::Container;
    use crate::items::item_script::ItemScript;
    use crate::items::item_type::use_item_types;

    const SWORD: u16 = 100;
    const SHIELD: u16 = 101;
    const BOW: u16 = 102;
    const AXE: u16 = 103;
    const QUIVER: u16 = 104;
    const FISTS: u16 = 105;
    const HELMET: u16 = 106;
    const BACKPACK: u16 = 107;

    fn kind(id: u16, slot: u32, weapon: u8) -> ItemType {
        let mut it = ItemType::new(id);
        it.slot_position = ItemType::SLOTP_HAND | slot;
        it.weapon_type = weapon;
        it.flags.pickupable = true;
        it.flags.moveable = true;
        it
    }

    fn with_script(mut it: ItemType, lines: &[(&str, &str)]) -> ItemType {
        let mut script = ItemScript::new("moveevent;weapon");
        lines.iter().for_each(|(key, value)| script.read(key, value));
        it.script = Some(Box::new(script));
        it
    }

    fn types() {
        let mut quiver = kind(QUIVER, 0, 0);
        quiver.slot_position = ItemType::SLOTP_RIGHT | ItemType::SLOTP_AMMO;
        quiver.flags.container = true;
        let helmet = kind(HELMET, ItemType::SLOTP_HEAD, 0);
        let mut backpack = kind(BACKPACK, ItemType::SLOTP_BACKPACK, 0);
        backpack.flags.container = true;
        use_item_types([
            kind(SWORD, 0, ItemType::WEAPON_SWORD),
            kind(SHIELD, 0, ItemType::WEAPON_SHIELD),
            kind(BOW, ItemType::SLOTP_TWO_HAND, ItemType::WEAPON_DISTANCE),
            kind(AXE, ItemType::SLOTP_TWO_HAND, ItemType::WEAPON_AXE),
            quiver,
            kind(FISTS, 0, WEAPON_FIST),
            with_script(helmet, &[("slot", "head"), ("level", "30"), ("vocation", "Knight;true, Elite Knight")]),
            backpack,
        ]);
    }

    /// A knight of level 30.
    fn knight(worn: &[(usize, u16)]) -> Player {
        types();
        let mut player = Player::new(1, 1);
        player.vocation = VocationType::Knight;
        player.level = 30;
        for &(slot, id) in worn {
            player.inventory[slot] = Some(Item::from_type_with_id(0, id, 1));
        }
        player
    }

    fn check(worn: &[(usize, u16)], slot: usize, id: u16) -> Result<(), u16> {
        knight(worn).equip_check(slot, get_item_type(id).unwrap())
    }

    #[test]
    fn each_hand_takes_its_own() {
        assert_eq!(check(&[], SLOT_LEFT, SWORD), Ok(()));
        assert_eq!(check(&[], SLOT_RIGHT, SWORD), Err(CANNOT_DRESS));
        assert_eq!(check(&[], SLOT_LEFT, SHIELD), Err(CANNOT_DRESS));
        assert_eq!(check(&[(SLOT_LEFT, SWORD)], SLOT_RIGHT, SHIELD), Ok(()));
        assert_eq!(check(&[], SLOT_LEFT, HELMET), Err(CANNOT_DRESS), "fits every hand by its bits");
        assert_eq!(check(&[], 1, AXE), Err(IN_BOTH_HANDS));
    }

    #[test]
    fn two_hands_only_go_with_a_bow_and_its_quiver() {
        assert_eq!(check(&[(SLOT_RIGHT, SHIELD)], SLOT_LEFT, AXE), Err(BOTH_HANDS_FREE));
        assert_eq!(check(&[(SLOT_LEFT, AXE)], SLOT_RIGHT, SHIELD), Err(BOTH_HANDS_FREE));
        assert_eq!(check(&[(SLOT_RIGHT, QUIVER)], SLOT_LEFT, BOW), Ok(()));
        assert_eq!(check(&[(SLOT_LEFT, BOW)], SLOT_RIGHT, QUIVER), Ok(()));
        assert_eq!(check(&[(SLOT_RIGHT, QUIVER)], SLOT_LEFT, AXE), Err(BOTH_HANDS_FREE));
        assert_eq!(check(&[(SLOT_LEFT, FISTS)], SLOT_RIGHT, SHIELD), Err(CANNOT_DRESS));
        assert_eq!(check(&[(SLOT_RIGHT, SHIELD)], SLOT_LEFT, FISTS), Err(CANNOT_DRESS));
    }

    #[test]
    fn the_equip_event_asks_for_level_and_vocation() {
        let helmet = |change: fn(&mut Player)| {
            let mut player = knight(&[]);
            change(&mut player);
            player.equip_check(1, get_item_type(HELMET).unwrap())
        };
        assert_eq!(helmet(|_| ()), Ok(()));
        assert_eq!(helmet(|player| player.level = 29), Err(CANNOT_DRESS));
        assert_eq!(helmet(|player| player.vocation = VocationType::Sorcerer), Err(CANNOT_DRESS));
        let gamemaster = |player: &mut Player| {
            player.level = 1;
            player.group_flags = FLAG_IGNORE_WEAPON_CHECK;
        };
        assert_eq!(helmet(gamemaster), Ok(()));
    }

    #[test]
    fn events_for_another_slot_and_plain_weapons_do_not_ask() {
        let mut player = knight(&[]);
        player.level = 1;
        let ask = [("level", "30")];
        let sword = || kind(SWORD, 0, ItemType::WEAPON_SWORD);
        assert_eq!(player.equip_check(SLOT_LEFT, &with_script(sword(), &ask)), Err(CANNOT_DRESS));
        let other = with_script(sword(), &[("level", "30"), ("slot", "right-hand")]);
        assert_eq!(player.equip_check(SLOT_LEFT, &other), Ok(()));
        // Below the level the weapon is only weaker.
        let mut weapon = with_script(sword(), &ask);
        weapon.script.as_mut().unwrap().equips = false;
        assert_eq!(player.equip_check(SLOT_LEFT, &weapon), Ok(()));
    }

    #[test]
    fn what_cannot_be_worn_goes_to_the_backpack() {
        for (level, slot) in [(29, 3), (30, 1)] {
            let mut player = knight(&[]);
            player.level = level;
            player.capacity = 100_000;
            let mut backpack = Item::from_type_with_id(0, BACKPACK, 1);
            backpack.container = Some(Box::new(Container::new(BACKPACK.into(), 8)));
            player.inventory[3] = Some(backpack);
            player.add_carried_item(Item::from_type_with_id(0, HELMET, 1)).unwrap();
            let inside = player.inventory[3].as_ref().unwrap().container.as_ref().unwrap();
            assert_eq!(player.inventory[1].is_some(), slot == 1, "level {level}");
            assert_eq!(inside.items.len(), usize::from(slot == 3), "level {level}");

            // The key puts it on under the same rule.
            player.inventory[1] = None;
            player.inventory[3].as_mut().unwrap().container.as_mut().unwrap().items =
                vec![Item::from_type_with_id(0, HELMET, 1)];
            let equipped = player.equip_by_hotkey(get_item_type(HELMET).unwrap(), None);
            assert_eq!(equipped.is_ok(), slot == 1, "level {level}");
            assert_eq!(player.inventory[1].is_some(), slot == 1, "level {level}");
        }
    }

    #[test]
    fn dragging_to_a_slot_follows_the_rule() {
        use crate::creatures::creature::Creature;
        use crate::game::game::{GameWorld, WorldToPlayerMessage};
        use crate::game::item_system::handle_throw_item;
        use crate::utils::definitions::Position;

        let floor = Position::new(100, 100, 7);
        for (level, chosen, worn) in [(29, 1, false), (29, 0, false), (30, 4, false), (30, 1, true), (30, 0, true)] {
            let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
            world.map.write().get_or_create_tile(floor).items.push(crate::world::tile::TileItem::new(HELMET));
            let mut creature = Creature::new(1, "knight".into(), CreatureType::Player);
            creature.position = floor;
            world.add_creature(creature);
            let mut player = knight(&[]);
            player.level = level;
            player.capacity = 100_000;
            world.players.insert(1, player);
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(1, sender);

            handle_throw_item(&mut world, 1, floor, HELMET, 0, None, Position::new(0xFFFF, chosen, 0), 1);
            let case = format!("level {level}, slot {chosen}");
            assert_eq!(world.players[&1].inventory[1].is_some(), worn, "{case}");
            assert_eq!(world.map.read().get_tile(&floor).unwrap().items.is_empty(), worn, "{case}");
            let refused = std::iter::from_fn(|| receiver.try_recv().ok()).find_map(|message| match message {
                WorldToPlayerMessage::TextMessage { text, .. } => Some(text),
                _ => None,
            });
            let expected = match (worn, chosen) {
                (true, _) => None,
                (_, 0) => Some("There is not enough room."),
                _ => Some("You cannot dress this object there."),
            };
            assert_eq!(refused.as_deref(), expected, "{case}");
        }
    }
}
