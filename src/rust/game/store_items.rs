//! Where the items of the store and the items with an owner may go
//! (C++ `Game::checkMoveItemToCylinder`).

use crate::creatures::player::carried::GOLD_POUCH;
use crate::creatures::player::Player;
use crate::enums::item::ItemAttribute;
use crate::game::container_windows::{is_depot_box, ITEM_DEPOT_CHEST, ITEM_INBOX, ITEM_LOCKER, ITEM_REWARD_CHEST, ITEM_REWARD_CONTAINER};
use crate::game::game::GameWorld;
use crate::game::house_system::HouseAccessLevel;
use crate::items::container::{Container, ContainerId, ItemError};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::creatures::player::carried::{ITEM_CRYSTAL_COIN, ITEM_GOLD_COIN, ITEM_PLATINUM_COIN};
use crate::utils::definitions::{CreatureId, Position};

pub(crate) fn is_store_item(item: &Item) -> bool {
    item.get_attribute_int(ItemAttribute::Store).is_some_and(|bought| bought > 0)
}

pub(crate) fn holds_store_item(item: &Item) -> bool {
    let inside = item.container.iter().flat_map(|container| container.items.iter());
    !is_store_item(item) && inside.into_iter().any(|item| is_store_item(item) || holds_store_item(item))
}

fn is_yours(player: &Player, player_id: CreatureId, item: &Item) -> bool {
    !item.has_owner() || item.is_owner(player.id) || item.is_owner(player_id)
}

/// Where the item comes from or goes to.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    /// A tile, or the player standing on it.
    Tile(Position),
    Slot(Position),
    /// An open window, and the index of an item in its container.
    Window(ContainerId, u16),
}

impl Player {
    pub(crate) fn root_window(&self, cid: ContainerId) -> Option<&Container> {
        let mut window = self.open_containers.get(&cid.value())?;
        // Windows do not nest deeper than there are windows.
        for _ in 0..self.open_containers.len() {
            match window.parent_cid.and_then(|parent| self.open_containers.get(&parent)) {
                Some(parent) => window = parent,
                None => break,
            }
        }
        Some(window)
    }
}

impl GameWorld {
    /// The house at `position`, and whether the player is its owner.
    fn house_owned(&self, player_id: CreatureId, position: &Position) -> Option<(u32, bool)> {
        let house_id = self.map.read().get_tile(position)?.house_id?;
        let player = self.players.get(&player_id)?;
        let level = self.house_system.get_house(house_id)?.level_of(player);
        Some((house_id, level == HouseAccessLevel::Owner))
    }

    pub(crate) fn check_store_move(
        &self,
        player_id: CreatureId,
        item: &Item,
        from: Place,
        to: Place,
    ) -> Result<(), ItemError> {
        let player = self.players.get(&player_id).ok_or(ItemError::NotPossible)?;
        // What is in the locker is fixed, and so are the boxes of the depot.
        if let Place::Window(cid, _) = from {
            let window = player.open_containers.get(&cid.value());
            let fixed = [ITEM_LOCKER, ITEM_DEPOT_CHEST].map(u32::from);
            if window.is_some_and(|window| fixed.contains(&window.item_id) && window.position.is_none()) {
                return Err(ItemError::NotMoveable);
            }
        }
        match to {
            Place::Window(cid, index) => self.check_move_to_window(player_id, player, item, from, cid, index)?,
            Place::Tile(position) | Place::Slot(position) => {
                if matches!(from, Place::Window(..)) {
                    let house = self.house_owned(player_id, &position);
                    if is_store_item(item) && house.is_some_and(|(_, owned)| !owned) {
                        return Err(ItemError::NotPossible);
                    }
                    if holds_store_item(item) {
                        return Err(ItemError::NotPossible);
                    }
                    if is_store_item(item) && house.is_none() {
                        return Err(ItemError::CannotBeMovedThere);
                    }
                }
            }
        }
        self.check_house_bound(player_id, player, item, from, to)
    }

    fn check_move_to_window(
        &self,
        player_id: CreatureId,
        player: &Player,
        item: &Item,
        from: Place,
        cid: ContainerId,
        index: u16,
    ) -> Result<(), ItemError> {
        let window = player.open_containers.get(&cid.value()).ok_or(ItemError::ContainerNotOpen)?;
        let root = player.root_window(cid).ok_or(ItemError::ContainerNotOpen)?;
        let bought = is_store_item(item) || item.has_owner();
        let is_store_inbox = window.item_id == u32::from(Player::STORE_INBOX_ITEM_ID);
        let inside_store_inbox = !is_store_inbox && root.item_id == u32::from(Player::STORE_INBOX_ITEM_ID);

        // Dropping something on the gold pouch puts it inside.
        let mut target = window.item_id as u16;
        if is_store_inbox {
            let under = window.items.get(usize::from(index));
            if under.is_some_and(|under| under.type_id == GOLD_POUCH) {
                target = GOLD_POUCH;
            }
        }
        if target == ITEM_DEPOT_CHEST {
            if let Some(under) = window.items.get(usize::from(index)) {
                target = under.type_id;
            }
        }
        if is_store_inbox && !bought && item.type_id != GOLD_POUCH {
            return Err(ItemError::NotBoughtInStore);
        }
        if target == GOLD_POUCH {
            if crate::config::get_boolean("toggleGoldPouchQuickLootOnly") {
                return Err(ItemError::ContainerFull);
            }
            let is_coin = [ITEM_GOLD_COIN, ITEM_PLATINUM_COIN, ITEM_CRYSTAL_COIN].contains(&item.type_id);
            if !is_coin && !crate::config::get_boolean("toggleGoldPouchAllowAnything") {
                return Err(ItemError::CannotBeMovedToPouch);
            }
            return Ok(());
        }
        if (is_store_inbox || inside_store_inbox) && !bought {
            return Err(ItemError::NotBoughtInStore);
        }
        let is_chest = is_depot_box(target);
        if is_store_item(item) {
            if let Place::Tile(position) = from {
                if self.house_owned(player_id, &position).is_some_and(|(_, owned)| !owned) {
                    return Err(ItemError::NotPossible);
                }
            }
            if !is_store_inbox && !inside_store_inbox && !is_chest && item.type_id != GOLD_POUCH {
                return Err(ItemError::CannotBeMovedThere);
            }
            if !is_yours(player, player_id, item) {
                return Err(ItemError::NotYours);
            }
        }
        if holds_store_item(item) && !is_store_inbox {
            return Err(ItemError::NotPossible);
        }

        // `queryAdd` of the containers of the depot.
        match target {
            ITEM_LOCKER if window.position.is_none() => Err(ItemError::MaxContainerDepth),
            ITEM_INBOX | ITEM_DEPOT_CHEST => Err(ItemError::ContainerFull),
            ITEM_REWARD_CHEST | ITEM_REWARD_CONTAINER => Err(ItemError::NotPossible),
            _ if root.item_id != u32::from(ITEM_LOCKER) => Ok(()),
            _ if is_chest && !is_yours(player, player_id, item) => Err(ItemError::NotYours),
            _ => {
                let same_depot = matches!(from, Place::Window(source, _)
                    if player.root_window(source).is_some_and(|root| root.item_id == u32::from(ITEM_LOCKER)));
                let held: usize = player.depot().map(|items| count_all(items)).sum();
                let added = 1 + item.container.as_ref().map_or(0, |container| count_all(&container.items));
                if !same_depot && held + added > player.get_max_depot_items() as usize {
                    return Err(ItemError::DepotFull);
                }
                Ok(())
            }
        }
    }

    /// Furniture and store items stay in the house they are in.
    fn check_house_bound(
        &self,
        player_id: CreatureId,
        player: &Player,
        item: &Item,
        from: Place,
        to: Place,
    ) -> Result<(), ItemError> {
        let Place::Tile(from) = from else { return Ok(()) };
        let wrapable = get_item_type(item.type_id).is_some_and(|it| it.is_wrapable());
        if !wrapable && !is_store_item(item) && is_yours(player, player_id, item) {
            return Ok(());
        }
        let Some((house, _)) = self.house_owned(player_id, &from) else { return Ok(()) };
        let to = match to {
            Place::Tile(position) | Place::Slot(position) => position,
            Place::Window(cid, _) => {
                let ground = player.root_window(cid).and_then(|root| root.position);
                ground.or(self.creatures.get(&player_id).map(|creature| creature.position)).unwrap_or(from)
            }
        };
        match self.house_owned(player_id, &to) {
            Some((other, _)) if other == house => Ok(()),
            _ => Err(ItemError::BoundToHouse),
        }
    }
}

fn count_all(items: &[Item]) -> usize {
    items.iter().map(|item| 1 + item.container.as_ref().map_or(0, |inside| count_all(&inside.items))).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::house_system::House;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::world::tile::Tile;

    const PLAYER: CreatureId = 1;
    const GUID: u32 = 50;
    const SWORD: u16 = 100;
    const BAG: u16 = 101;
    const INSIDE: Position = Position { x: 100, y: 100, z: 7 };
    const STREET: Position = Position { x: 101, y: 100, z: 7 };

    const BACKPACK_WINDOW: ContainerId = ContainerId(0);
    const STORE_WINDOW: ContainerId = ContainerId(1);
    const CHEST_WINDOW: ContainerId = ContainerId(3);
    const INBOX_WINDOW: ContainerId = ContainerId(4);

    fn world() -> GameWorld {
        use_item_types([SWORD, BAG, GOLD_POUCH, ITEM_GOLD_COIN].map(|id| ItemType { id, ..ItemType::default() }));
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut creature = Creature::new(PLAYER, "Ann".into(), CreatureType::Player);
        creature.position = STREET;
        world.add_creature(creature);
        let mut player = Player::new(PLAYER, PLAYER);
        player.id = GUID;
        let mut open = |cid: ContainerId, item_id: u16, slot: Option<u8>, parent: Option<u8>| {
            let mut window = Container::new(u32::from(item_id), 20);
            (window.inventory_slot, window.parent_cid) = (slot, parent);
            player.open_containers.insert(cid.value(), window);
        };
        open(BACKPACK_WINDOW, BAG, Some(3), None);
        open(STORE_WINDOW, Player::STORE_INBOX_ITEM_ID, Some(11), None);
        open(ContainerId(2), ITEM_LOCKER, None, None);
        open(CHEST_WINDOW, 22797, None, Some(2));
        open(INBOX_WINDOW, ITEM_INBOX, None, Some(2));
        world.players.insert(PLAYER, player);
        let mut tile = Tile::new(INSIDE);
        tile.house_id = Some(1);
        world.map.write().set_tile(tile);
        world.map.write().set_tile(Tile::new(STREET));
        world.house_system.insert_house(House { id: 1, owner_guid: GUID, ..House::default() });
        world
    }

    fn bought() -> Item {
        let mut item = Item::from_type(SWORD, 1);
        item.set_attribute_int(ItemAttribute::Store, 1_700_000_000);
        item
    }

    fn window(cid: ContainerId) -> Place {
        Place::Window(cid, 0)
    }

    fn check(world: &GameWorld, item: &Item, from: Place, to: Place) -> Option<ItemError> {
        world.check_store_move(PLAYER, item, from, to).err()
    }

    #[test]
    fn the_store_inbox_takes_back_what_was_bought() {
        let world = world();
        let (backpack, store) = (window(BACKPACK_WINDOW), window(STORE_WINDOW));
        assert_eq!(check(&world, &bought(), window(CHEST_WINDOW), store), None);
        let mut owned = Item::from_type(SWORD, 1);
        assert_eq!(check(&world, &owned, backpack, store), Some(ItemError::NotBoughtInStore));
        owned.set_owner(GUID);
        assert_eq!(check(&world, &owned, backpack, store), None);
        // So does the gold pouch there, in the C++: only the check for the pouch lets it by.
        let pouch = Item::from_type(GOLD_POUCH, 1);
        assert_eq!(check(&world, &pouch, store, store), Some(ItemError::NotBoughtInStore));
    }

    #[test]
    fn store_items_only_go_to_the_depot_and_to_houses() {
        let mut world = world();
        let store = window(STORE_WINDOW);
        assert_eq!(check(&world, &bought(), store, window(CHEST_WINDOW)), None);
        assert_eq!(check(&world, &bought(), store, window(BACKPACK_WINDOW)), Some(ItemError::CannotBeMovedThere));
        assert_eq!(check(&world, &bought(), store, Place::Tile(STREET)), Some(ItemError::CannotBeMovedThere));
        assert_eq!(check(&world, &bought(), store, Place::Tile(INSIDE)), None);
        assert_eq!(check(&world, &bought(), Place::Tile(INSIDE), Place::Tile(STREET)), Some(ItemError::BoundToHouse));
        let mut stolen = bought();
        stolen.set_owner(77);
        assert_eq!(check(&world, &stolen, store, window(CHEST_WINDOW)), Some(ItemError::NotYours));
        world.house_system.insert_house(House { id: 1, owner_guid: 9, ..House::default() });
        assert_eq!(check(&world, &bought(), store, Place::Tile(INSIDE)), Some(ItemError::NotPossible));
    }

    #[test]
    fn a_bag_does_not_smuggle_store_items() {
        let world = world();
        let mut bag = Item::from_type(BAG, 1);
        bag.container = Some(Box::new(Container { items: vec![bought()], ..Container::new(101, 20) }));
        let from = window(CHEST_WINDOW);
        assert_eq!(check(&world, &bag, from, window(BACKPACK_WINDOW)), Some(ItemError::NotPossible));
        assert_eq!(check(&world, &bag, from, Place::Slot(STREET)), Some(ItemError::NotPossible));
        assert_eq!(check(&world, &bag, from, window(CHEST_WINDOW)), Some(ItemError::NotPossible));
    }

    #[test]
    fn the_gold_pouch_takes_coins() {
        let mut world = world();
        let store = world.players.get_mut(&PLAYER).unwrap().open_containers.get_mut(&1).unwrap();
        store.items.push(Item::from_type(GOLD_POUCH, 1));
        let (backpack, pouch) = (window(BACKPACK_WINDOW), window(STORE_WINDOW));
        let mut coins = Item::from_type(ITEM_GOLD_COIN, 5);
        assert_eq!(check(&world, &coins, backpack, pouch), Some(ItemError::NotBoughtInStore));
        coins.set_owner(GUID);
        assert_eq!(check(&world, &coins, backpack, pouch), None);
        assert_eq!(check(&world, &bought(), backpack, pouch), Some(ItemError::CannotBeMovedToPouch));
    }

    #[test]
    fn nothing_is_put_in_the_inbox_or_loose_in_the_locker() {
        let world = world();
        let sword = Item::from_type(SWORD, 1);
        let backpack = window(BACKPACK_WINDOW);
        assert_eq!(check(&world, &sword, backpack, window(INBOX_WINDOW)), Some(ItemError::ContainerFull));
        assert_eq!(check(&world, &sword, backpack, window(ContainerId(2))), Some(ItemError::MaxContainerDepth));
        assert_eq!(check(&world, &sword, window(ContainerId(2)), backpack), Some(ItemError::NotMoveable));
        assert_eq!(check(&world, &sword, backpack, window(CHEST_WINDOW)), None);
    }
}
