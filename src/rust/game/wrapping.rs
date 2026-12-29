//! Furniture of a house: into a decoration kit and back.
//!
//! C++ side: `Game::playerWrapableItem`, `wrapItem` and `unwrapItem`.

use crate::game::house_system::HouseAccessLevel;
use crate::enums::item::ItemAttribute;
use crate::game::game::{GameWorld, PlayerToWorldMessage};
use crate::game::hit::show_effect;
use crate::game::npc_shop::ITEM_DECORATION_KIT;
use crate::game::use_target::{house_refuses, walk_and_then};
use crate::game::{beds, floor_takers};
use crate::items::item::{AttributeValue, Item};
use crate::items::item_type::{get_item_type, ItemType};
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_FAILURE: u8 = 21;
const EFFECT_POFF: u16 = 3;
const FILLED_BATH_TUBE: u16 = 26077;
const UNWRAP_ID: &str = "unWrapId";

const HOUSE_ONLY: &str = "You may construct this only inside a house.";
const NOT_ALLOWED: &str = "You are not allowed to construct this here.";
const NOT_POSSIBLE: &str = "Sorry, not possible.";
const NOT_YOURS: &str = "This item is not yours.";
const CANNOT_USE: &str = "You cannot use this object.";
const FLOOR_ONLY: &str = "You can only wrap/unwrap on the floor.";
const NO_MORE_BEDS: &str = "You reached the maximum beds in this house";

/// Casks of health, mana and spirit potions: a kit remembers what is left.
fn is_cask(id: u16) -> bool {
    matches!(id, 25879..=25883 | 25889..=25893 | 25899..=25902)
}

/// What a kit becomes.
fn unwrap_id(kit: &Item) -> Option<u16> {
    let kept = match kit.custom_attributes.get(UNWRAP_ID) {
        Some(AttributeValue::Int(id)) => u16::try_from(*id).ok(),
        _ => None,
    };
    // Kits of the first versions of this server only have the action id.
    kept.or(Some(kit.action_id)).filter(|id| *id != 0)
}

pub fn handle(world: &mut GameWorld, id: CreatureId, position: Position, item_id: u16, stack_pos: u8) {
    match change(world, id, position, item_id, stack_pos) {
        Ok(true) => show_effect(world, position, EFFECT_POFF),
        Ok(false) => {}
        Err(refusal) => world.send_text_message(id, MESSAGE_FAILURE, refusal),
    }
}

/// Whether something changed.
fn change(
    world: &mut GameWorld,
    id: CreatureId,
    position: Position,
    item_id: u16,
    stack_pos: u8,
) -> Result<bool, &'static str> {
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else { return Ok(false) };
    let Some(player) = world.players.get(&id) else { return Ok(false) };
    if position.x == u16::MAX {
        // What is carried counts as being where the player is.
        let house = world.map.read().get_tile(&at).and_then(|tile| tile.house_id);
        let house = house.and_then(|house| world.house_system.get_house(house)).ok_or(HOUSE_ONLY)?;
        let is_owner = house.level_of(player) == HouseAccessLevel::Owner;
        return Err(if is_owner { FLOOR_ONLY } else { NOT_ALLOWED });
    }
    let (house_id, mut items) = {
        let map = world.map.read();
        let Some(tile) = map.get_tile(&position) else { return Ok(false) };
        let items: Vec<Item> = tile.items.iter().map(|entry| map.full_item(&position, entry)).collect();
        (tile.house_id, items)
    };
    let Some(index) = items.iter().position(|item| item.type_id == item_id) else { return Ok(false) };
    let house = house_id.and_then(|house| world.house_system.get_house(house)).ok_or(HOUSE_ONLY)?;
    if house.level_of(player) != HouseAccessLevel::Owner {
        return Err(NOT_ALLOWED);
    }
    let (house_id, most_beds) = (house.id, house.bed_count);
    let item = &items[index];
    let kind = get_item_type(item_id).ok_or(NOT_POSSIBLE)?;
    let is_kit = item_id == ITEM_DECORATION_KIT;
    if item.unique_id != 0 || !(is_kit || kind.is_wrapable()) {
        return Err(NOT_POSSIBLE);
    }
    if item.has_owner() && !item.is_owner(player.id) {
        return Err(NOT_YOURS);
    }
    if house_refuses(world, id, position, item_id) {
        return Err(CANNOT_USE);
    }
    if at.z != position.z || at.distance_to(&position) > 1 {
        let again = PlayerToWorldMessage::WrapableItem { player_id: id, pos: position, sprite_id: item_id, stack_pos };
        walk_and_then(world, id, position, again);
        return Ok(false);
    }
    if item.container.as_ref().is_some_and(|container| !container.items.is_empty()) || item_id == FILLED_BATH_TUBE {
        return Err(NOT_POSSIBLE);
    }
    let stays_solid = kind.flags.block_solid && !item.can_be_moved();
    if !stays_solid && items.iter().any(|item| get_item_type(item.type_id).is_some_and(takes_carpets)) {
        return Err(FLOOR_ONLY);
    }

    if is_kit {
        let Some(becomes) = unwrap_id(item) else { return Ok(true) };
        let becomes = get_item_type(becomes).ok_or(NOT_POSSIBLE)?;
        if becomes.is_bed() && beds::count(world, house_id) >= most_beds {
            return Err(NO_MORE_BEDS);
        }
        items[index] = unwrapped(item, becomes);
    } else {
        if kind.is_bed() {
            beds::wake(world, position, None);
        }
        items[index] = wrapped(item, kind);
    }
    floor_takers::settle(world, position, &items);
    Ok(true)
}

/// C++ `Item::canReceiveAutoCarpet`: walls and the like.
fn takes_carpets(kind: &ItemType) -> bool {
    let flags = kind.appearance_flags();
    kind.flags.block_solid && (flags.top || flags.clip || flags.bottom) && !kind.flags.has_height
}

/// Who owns it and the mark of the store stay with the item.
fn keep_marks(from: &Item, to: &mut Item) {
    to.ground_slot = from.ground_slot;
    for mark in [ItemAttribute::Owner, ItemAttribute::Store] {
        if let Some(value) = from.get_attribute_int(mark).filter(|value| *value > 0) {
            to.set_attribute_int(mark, value);
        }
    }
}

fn wrapped(item: &Item, kind: &ItemType) -> Item {
    let mut kit = Item::from_type(ITEM_DECORATION_KIT, 1);
    keep_marks(item, &mut kit);
    kit.set_custom_attribute(UNWRAP_ID.into(), AttributeValue::Int(i64::from(kind.id)));
    let text = format!("Unwrap it in your own house to create a <{}>.", kind.name);
    kit.set_attribute_string(ItemAttribute::Description, text);
    if is_cask(kind.id) && item.get_sub_type() > 0 {
        kit.set_attribute_int(ItemAttribute::Date, item.get_sub_type().into());
    }
    if item.count > 0 {
        kit.set_attribute_int(ItemAttribute::Amount, item.count.into());
    }
    kit
}

fn unwrapped(kit: &Item, kind: &ItemType) -> Item {
    let number = |attribute| {
        kit.get_attribute_int(attribute).and_then(|value| u16::try_from(value).ok()).filter(|value| *value > 0)
    };
    let mut item = Item::from_type(kind.id, number(ItemAttribute::Amount).unwrap_or(1));
    keep_marks(kit, &mut item);
    if let Some(charges) = number(ItemAttribute::Date).filter(|_| is_cask(kind.id)) {
        item.set_sub_type(charges);
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::game::WorldToPlayerMessage;
    use crate::game::house_system::House;
    use crate::items::item_type::use_item_types;
    use crate::world::tile::Tile;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    const ID: CreatureId = 0x1000_0001;
    const GUID: u32 = 5;
    const CHAIR: u16 = 100;
    const STONE: u16 = 101;
    const BED: u16 = 102;
    const CASK: u16 = 25880;
    const HERE: Position = Position { x: 100, y: 100, z: 7 };

    fn world(owner_guid: u32, item: Item) -> (GameWorld, UnboundedReceiver<WorldToPlayerMessage>) {
        let furniture = |id: u16, name: &str| {
            let mut kind = ItemType { id, name: name.into(), ..ItemType::default() };
            (kind.flags.wrapable, kind.flags.moveable) = (true, true);
            kind
        };
        let mut bed = furniture(BED, "bed");
        bed.flags.bed = true;
        let cask = ItemType { charges: 1000, ..furniture(CASK, "health cask") };
        let mut kit = ItemType::new(ITEM_DECORATION_KIT);
        kit.flags.moveable = true;
        use_item_types([furniture(CHAIR, "chair"), ItemType::new(STONE), bed, cask, kit]);
        let mut world = GameWorld::default();
        let mut tile = Tile::new(HERE);
        tile.house_id = Some(1);
        world.map.write().set_tile(tile);
        world.map.write().set_ground(&HERE, &[item]);
        world.house_system.insert_house(House { id: 1, owner_guid, new_owner: -1, ..House::default() });
        let mut player = Player::new(GUID, 1);
        player.creature_id = ID;
        world.players.insert(ID, player);
        let mut creature = Creature::new(ID, "Owner".into(), CreatureType::Player);
        creature.position = HERE;
        world.creatures.insert(ID, creature);
        let (sender, receiver) = unbounded_channel();
        world.player_senders.insert(ID, sender);
        (world, receiver)
    }

    fn there(world: &GameWorld) -> Item {
        let map = world.map.read();
        map.full_item(&HERE, &map.get_tile(&HERE).unwrap().items[0])
    }

    /// The item afterwards and what the player reads.
    fn wrap(world: &mut GameWorld, receiver: &mut UnboundedReceiver<WorldToPlayerMessage>) -> (Item, Vec<String>) {
        let sprite_id = there(world).type_id;
        world.handle_message(PlayerToWorldMessage::WrapableItem { player_id: ID, pos: HERE, sprite_id, stack_pos: 1 });
        let texts = std::iter::from_fn(|| receiver.try_recv().ok()).filter_map(|message| match message {
            WorldToPlayerMessage::TextMessage { text, .. } => Some(text),
            _ => None,
        });
        let texts = texts.collect();
        (there(world), texts)
    }

    #[test]
    fn a_kit_gives_the_same_item_back() {
        let mut cask = Item::from_type(CASK, 1);
        cask.set_sub_type(7);
        cask.set_attribute_int(ItemAttribute::Store, 99);
        cask.set_owner(GUID);
        let (mut world, mut receiver) = world(GUID, cask);
        let (kit, texts) = wrap(&mut world, &mut receiver);
        assert_eq!((kit.type_id, texts), (ITEM_DECORATION_KIT, vec![]));
        let text = kit.get_attribute_string(ItemAttribute::Description);
        assert_eq!(text.as_deref(), Some("Unwrap it in your own house to create a <health cask>."));
        assert_eq!(kit.get_attribute_int(ItemAttribute::Store), Some(99));
        let (cask, _) = wrap(&mut world, &mut receiver);
        assert_eq!((cask.type_id, cask.get_sub_type(), cask.get_owner_id()), (CASK, 7, GUID));
        assert_eq!(cask.get_attribute_int(ItemAttribute::Store), Some(99));
        assert!(cask.custom_attributes.is_empty());
    }

    #[test]
    fn what_cannot_be_wrapped() {
        let refusal = |owner, item| {
            let (mut world, mut receiver) = world(owner, item);
            let before = there(&world).type_id;
            let (item, texts) = wrap(&mut world, &mut receiver);
            assert_eq!(item.type_id, before);
            texts
        };
        assert_eq!(refusal(9, Item::from_type(CHAIR, 1)), [NOT_ALLOWED]);
        assert_eq!(refusal(GUID, Item::from_type(STONE, 1)), [NOT_POSSIBLE]);
        let mut of_another = Item::from_type(CHAIR, 1);
        of_another.set_owner(9);
        assert_eq!(refusal(GUID, of_another), [NOT_YOURS]);
        // A house without room for beds.
        let bed = get_item_type(BED).unwrap();
        assert_eq!(refusal(GUID, wrapped(&Item::from_type(BED, 1), bed)), [NO_MORE_BEDS]);
    }

    #[test]
    fn old_kits_still_open() {
        let mut kit = Item::from_type(ITEM_DECORATION_KIT, 1);
        kit.action_id = CHAIR;
        let (mut world, mut receiver) = world(GUID, kit);
        let (chair, _) = wrap(&mut world, &mut receiver);
        assert_eq!((chair.type_id, chair.action_id), (CHAIR, 0));
    }
}
