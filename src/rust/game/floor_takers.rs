//! Floor items that take what is put on them: teleports, trash holders (water,
//! lava, dustbins) and mailboxes.
//!
//! C++ `Tile::postAddNotification`, `Teleport`, `TrashHolder` and `Mailbox`.

use crate::database::queries;
use crate::game::game::GameWorld;
use crate::game::hit::show_effect;
use crate::game::{ground_containers, npc_shop};
use crate::items::item::{Item, ItemAttribute};
use crate::items::item_type::{get_item_type, ItemType};
use crate::utils::definitions::Position;
use crate::world::tile::{Tile, ZoneType};

const KIND_MAILBOX: u8 = 29;
const KIND_TRASH_HOLDER: u8 = 30;
const KIND_CARPET: u8 = 38;

const PARCEL: u16 = 3503;
const LETTER: u16 = 3505;
const LABEL: u16 = 3507;
const DECORATION_KIT: u16 = 23398;
const WATER_BALL: u16 = 893;
const WATER_BALL_SPLASH: u16 = 619;
/// `CONST_ME_LOSEENERGY`, the bubbles of the water.
const BUBBLES: u16 = 2;

enum Taker {
    Teleport { to: Position, effect: u16 },
    Trash { effect: u16, is_ground: bool },
    Mailbox,
}

/// An item of this type was put on the floor. It may move on from there.
pub fn landed(world: &mut GameWorld, position: Position, item_id: u16) {
    if let Some(taker) = taker_at(world, position) {
        take_over(world, position, item_id, taker);
    }
    if let Some(index) = index_of(world, position, item_id) {
        world.tiles_to_clean.insert(position);
        crate::game::steps::item_added(world, position, index);
    }
}

/// Remove what was left on the floor (C++ `Map::clean`). Houses keep their
/// things, and so do the protection zones unless the configuration says
/// otherwise. Returns how many items went.
pub fn clean(world: &mut GameWorld) -> u32 {
    let in_protection_zones = crate::config::get_boolean("cleanProtectionZones");
    let mut positions: Vec<Position> = world.tiles_to_clean.drain().collect();
    positions.sort_by_key(|position| (position.z, position.y, position.x));
    let mut removed = 0;
    for position in &positions {
        removed += clean_tile(world, *position, in_protection_zones);
    }
    tracing::info!("CLEAN: Removed {removed} items from {} tiles", positions.len());
    removed
}

fn clean_tile(world: &mut GameWorld, position: Position, in_protection_zones: bool) -> u32 {
    let (kept, removed) = {
        let map = world.map.read();
        let Some(tile) = map.get_tile(&position) else { return 0 };
        let protected = tile.get_zone_type() == ZoneType::Protection && !in_protection_zones;
        if protected || tile.house_id.is_some() {
            return 0;
        }
        let items = tile.items.iter().map(|entry| map.full_item(&position, entry));
        let (removed, kept): (Vec<Item>, Vec<Item>) =
            items.partition(|item| item.is_pickupable() && item.can_be_moved() && item.action_id == 0);
        (kept, removed.len() as u32)
    };
    if removed != 0 {
        settle(world, position, &kept);
    }
    removed
}

/// Give a tile its new items and show it.
pub(crate) fn settle(world: &mut GameWorld, position: Position, items: &[Item]) {
    let before = world.tile_look(position);
    world.map.write().set_ground(&position, items);
    world.decay_system.resync_position(position, items);
    ground_containers::refresh_windows(world, position);
    world.show_tile_changes(position, &before);
}

fn take_over(world: &mut GameWorld, position: Position, item_id: u16, taker: Taker) {
    let Some(index) = index_of(world, position, item_id) else { return };
    match taker {
        Taker::Teleport { to, effect } => {
            let arrives = world.map.read().get_tile(&to).is_some();
            // Two teleports that lead to each other.
            if to == position || !arrives || matches!(taker_at(world, to), Some(Taker::Teleport { .. })) {
                return;
            }
            let Some(item) = take(world, position, index) else { return };
            show_effect(world, to, effect);
            show_effect(world, position, effect);
            world.put_on_floor(to, vec![item]);
        }
        Taker::Trash { effect, is_ground } => throw_away(world, position, index, item_id, effect, is_ground),
        Taker::Mailbox => post(world, position, index),
    }
}

/// Whether what is thrown on the tile sinks (C++ `Game::isSwimmingPool`).
pub(crate) fn is_water(tile: &Tile) -> bool {
    let ids = tile.ground.map(|id| id as u16).into_iter().chain(tile.items.iter().map(|item| item.type_id));
    let trash = ids.filter_map(get_item_type).find(|kind| kind.kind() == KIND_TRASH_HOLDER);
    trash.is_some_and(|kind| kind.magic_effect == BUBBLES)
}

fn taker_at(world: &GameWorld, position: Position) -> Option<Taker> {
    let map = world.map.read();
    let tile = map.get_tile(&position)?;
    let ground = tile.ground.and_then(|id| get_item_type(id as u16));
    let items = || tile.items.iter().filter_map(|item| Some((item, get_item_type(item.type_id)?)));
    if let Some((_, portal)) = items().find(|(_, kind)| kind.flags.teleport) {
        let to = (0..tile.items.len()).find_map(|index| {
            map.teleport_destination(&position, index)
        })?;
        return Some(Taker::Teleport { to, effect: portal.magic_effect });
    }
    let trash = |kind: &ItemType| kind.kind() == KIND_TRASH_HOLDER;
    if let Some(ground) = ground.filter(|kind| trash(kind)) {
        return Some(Taker::Trash { effect: ground.magic_effect, is_ground: true });
    }
    if let Some((_, bin)) = items().find(|(_, kind)| trash(kind)) {
        return Some(Taker::Trash { effect: bin.magic_effect, is_ground: false });
    }
    items().any(|(_, kind)| kind.kind() == KIND_MAILBOX).then_some(Taker::Mailbox)
}

fn index_of(world: &GameWorld, position: Position, item_id: u16) -> Option<usize> {
    let map = world.map.read();
    map.get_tile(&position)?.items.iter().position(|item| item.type_id == item_id)
}

/// Take an item off the floor.
fn take(world: &mut GameWorld, position: Position, index: usize) -> Option<Item> {
    let mut items: Vec<Item> = {
        let map = world.map.read();
        let entries = map.get_tile(&position)?.items.iter();
        entries.map(|entry| map.full_item(&position, entry)).collect()
    };
    if index >= items.len() {
        return None;
    }
    let taken = items.remove(index);
    settle(world, position, &items);
    Some(Item { ground_slot: 0, ..taken })
}

fn throw_away(
    world: &mut GameWorld,
    position: Position,
    index: usize,
    item_id: u16,
    effect: u16,
    is_ground: bool,
) {
    let Some(kind) = get_item_type(item_id).filter(|kind| kind.flags.moveable) else { return };
    let (zone, holds_wall_items) = {
        let map = world.map.read();
        let Some(tile) = map.get_tile(&position) else { return };
        let mut others = tile.items.iter().filter_map(|item| get_item_type(item.type_id));
        (tile.get_zone_type(), others.any(|other| other.is_horizontal || other.is_vertical))
    };
    if is_ground && kind.flags.hangable && holds_wall_items {
        return;
    }
    if kind.kind() == KIND_CARPET || item_id == DECORATION_KIT {
        return;
    }
    let is_pool = effect == BUBBLES && matches!(zone, ZoneType::Protection | ZoneType::NoPvp);
    if is_pool && item_id == WATER_BALL_SPLASH {
        return;
    }
    if take(world, position, index).is_none() {
        return;
    }
    if is_pool && item_id == WATER_BALL {
        world.drop_created_item(position, WATER_BALL_SPLASH);
        return;
    }
    show_effect(world, position, effect);
}

/// Send a letter or a parcel to the inbox of who is written on it.
fn post(world: &mut GameWorld, position: Position, index: usize) {
    let mail = {
        let map = world.map.read();
        let entry = map.get_tile(&position).and_then(|tile| tile.items.get(index));
        entry.map(|entry| map.full_item(&position, entry))
    };
    let Some(mail) = mail.filter(can_send) else { return };
    let Some(name) = receiver(&mail) else { return };
    let Some(guid) = guid_of(world, &name) else { return };
    let Some(mail) = take(world, position, index) else { return };
    let stamped = Item { type_id: mail.type_id + 1, ..mail.clone() };
    if !world.send_to_inbox(guid, vec![stamped]) {
        world.put_back(position, mail);
        return;
    }
    if let Some(id) = world.guid_to_cid.get(&guid).copied().filter(|id| world.is_near_depot_box(*id)) {
        world.send_text_message(id, npc_shop::MESSAGE_EVENT_ADVANCE, "New mail has arrived.");
    }
}

fn can_send(item: &Item) -> bool {
    matches!(item.type_id, PARCEL | LETTER) && item.get_attribute_int(ItemAttribute::Owner).unwrap_or(0) == 0
}

/// First line of the letter, or of a label in the parcel.
fn receiver(item: &Item) -> Option<String> {
    if let Some(container) = &item.container {
        return container.items.iter().filter(|item| item.type_id == LABEL).find_map(receiver);
    }
    let text = item.get_attribute_string(ItemAttribute::Text)?;
    let name = text.lines().next().unwrap_or_default().trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn guid_of(world: &GameWorld, name: &str) -> Option<u32> {
    let online = world.players.values().find(|player| player.name.eq_ignore_ascii_case(name));
    if let Some(player) = online {
        return Some(player.id);
    }
    let (pool, handle) = GameWorld::db_context()?;
    let found = handle.block_on(queries::find_player_id(pool, name));
    found.inspect_err(|error| tracing::error!("Mail to {name}: {error}")).ok().flatten()
}

impl GameWorld {
    /// Back on the floor, without being taken again.
    fn put_back(&mut self, position: Position, item: Item) {
        crate::game::monster_death::place_on_ground(self, position, &item);
        crate::game::monster_death::show_tile(self, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::items::container::Container;
    use crate::items::item_type::use_item_types;
    use crate::world::tile::{Tile, TileItem};

    const HERE: Position = Position { x: 100, y: 100, z: 7 };
    const ID: u32 = 0x1000_0001;
    const GUID: u32 = 7;
    const WATER: u16 = 629;
    const MAILBOX: u16 = 3501;
    const SWORD: u16 = 3264;

    fn world(ground: u16, thing: Option<u16>) -> GameWorld {
        let kind = |id, xml_kind, magic_effect| {
            let mut kind = ItemType { id, xml_kind, magic_effect, ..Default::default() };
            kind.flags.moveable = true;
            kind.flags.container = id == PARCEL;
            kind
        };
        use_item_types([
            kind(WATER, KIND_TRASH_HOLDER, BUBBLES),
            kind(MAILBOX, KIND_MAILBOX, 0),
            kind(SWORD, 0, 0),
            kind(PARCEL, 0, 0),
            kind(LETTER, 0, 0),
            kind(LABEL, 0, 0),
        ]);
        let mut world = GameWorld::default();
        let mut tile = Tile::new(HERE);
        tile.ground = Some(ground.into());
        tile.items.extend(thing.map(TileItem::new));
        world.map.write().set_tile(tile);
        let mut player = Player::new(GUID, 1);
        player.creature_id = ID;
        player.name = "Bia".into();
        world.players.insert(ID, player);
        world.guid_to_cid.insert(GUID, ID);
        world
    }

    fn floor(world: &GameWorld) -> Vec<u16> {
        world.map.read().get_tile(&HERE).expect("tile").items.iter().map(|item| item.type_id).collect()
    }

    fn written(id: u16, text: &str) -> Item {
        let mut item = Item::from_type(id, 1);
        item.set_attribute_string(ItemAttribute::Text, text.into());
        item
    }

    #[test]
    fn the_water_swallows_what_is_thrown_in() {
        let mut world = world(WATER, None);
        world.put_on_floor(HERE, vec![Item::from_type(SWORD, 1)]);
        assert!(floor(&world).is_empty());
    }

    #[test]
    fn a_letter_goes_to_the_inbox_with_its_text() {
        let mut world = world(1, Some(MAILBOX));
        world.put_on_floor(HERE, vec![written(LETTER, "bia\nHello")]);
        assert_eq!(floor(&world), [MAILBOX]);
        let inbox = &world.players[&ID].depot_inbox.items;
        assert_eq!(inbox[0].type_id, LETTER + 1);
        assert_eq!(inbox[0].get_attribute_string(ItemAttribute::Text), Some("bia\nHello"));
    }

    #[test]
    fn a_parcel_needs_a_label_with_a_name() {
        let mut world = world(1, Some(MAILBOX));
        let parcel = |label: Option<Item>| {
            let mut parcel = Item::from_type(PARCEL, 1);
            let content = &mut parcel.container.get_or_insert_with(|| Box::new(Container::new(PARCEL.into(), 20))).items;
            content.push(Item::from_type(SWORD, 1));
            content.extend(label);
            parcel
        };
        world.put_on_floor(HERE, vec![parcel(None)]);
        assert_eq!(floor(&world), [PARCEL, MAILBOX]);
        world.put_on_floor(HERE, vec![parcel(Some(written(LABEL, " Bia ")))]);
        assert_eq!(floor(&world), [PARCEL, MAILBOX]);
        let inbox = &world.players[&ID].depot_inbox.items;
        assert_eq!((inbox.len(), inbox[0].type_id), (1, PARCEL + 1));
        assert_eq!(inbox[0].container.as_ref().map(|content| content.items.len()), Some(2));
    }

    #[test]
    fn cleaning_takes_only_what_may_be_carried_away() {
        const GRASS: u16 = 100;
        let mut world = world(GRASS, Some(SWORD));
        let mut kinds: Vec<ItemType> = [GRASS, SWORD, LETTER, PARCEL].map(ItemType::new).into();
        for kind in &mut kinds[1..3] {
            kind.flags.moveable = true;
            kind.flags.pickupable = true;
        }
        use_item_types(kinds);
        assert_eq!(clean(&mut world), 0, "nothing was left there yet");
        let mut quest = Item::from_type(LETTER, 1);
        quest.action_id = 1234;
        world.put_on_floor(HERE, vec![Item::from_type(LETTER, 1), quest, Item::from_type(PARCEL, 1)]);
        assert_eq!(clean(&mut world), 2);
        assert_eq!(floor(&world), [PARCEL, LETTER]);
        assert_eq!(clean(&mut world), 0);

        world.put_on_floor(HERE, vec![Item::from_type(SWORD, 1)]);
        world.map.write().get_tile_mut(&HERE).unwrap().house_id = Some(1);
        assert_eq!(clean(&mut world), 0, "a house keeps its things");
    }
}
