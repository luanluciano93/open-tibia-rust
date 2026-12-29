//! Windows of the containers that have pages (store inbox, gold pouch, depot and
//! inbox) and the depot locker. C++ side: `Game::playerSeekInContainer`,
//! `ProtocolGame::sendContainer` and `DepotLocker`.

use crate::creatures::player::carried::GOLD_POUCH;
use crate::creatures::player::Player;
use crate::enums::item::ItemAttribute;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::container::{Container, ContainerId};
use crate::items::item::{AttributeValue, Item};
use crate::game::browse_field::ITEM_BROWSE_FIELD;
use crate::game::shown::Window;
use crate::items::item_type::get_item_type;
use crate::items::store_category;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::{self, ContainerMark};
use crate::utils::constants::MAX_CONTAINER_SIZE;
use crate::utils::definitions::{CreatureId, Position};

pub(crate) const ITEM_LOCKER: u16 = 3497;
pub(crate) const ITEM_DEPOT_CHEST: u16 = 3502;
pub(crate) const ITEM_REWARD_CHEST: u16 = 19250;
pub(crate) const ITEM_REWARD_CONTAINER: u16 = 19202;
pub(crate) const ITEM_INBOX: u16 = Player::DEPOT_INBOX_ITEM_ID;

/// What the client draws for a browse field.
const ITEM_BAG: u16 = 2853;
const ITEM_STASH: u16 = 28750;
const ITEM_MARKET: u16 = 12903;

/// Order of the things in the locker.
const LOCKER_CHEST: usize = 0;
const LOCKER_STASH: u8 = 1;
const LOCKER_INBOX: usize = 2;

const LAST_DEPOT_BOX: u16 = 20;

/// The item of the depot box with this number, from 1 on.
fn depot_box_id(number: usize) -> u16 {
    match number {
        0..=17 => 22796 + number as u16,
        18 => 31915,
        19 => 39723,
        _ => 39724,
    }
}

pub(crate) fn is_depot_box(item_id: u16) -> bool {
    matches!(item_id, 22797..=22813 | 31915 | 39723 | 39724)
}

fn depot_box(number: usize) -> Item {
    let item_id = depot_box_id(number);
    let mut item = Item::from_type_with_id(0, item_id, 1);
    item.container = Some(Box::new(Container::new(u32::from(item_id), u16::MAX)));
    item
}

/// The empty boxes of a depot, `depotBoxes` of them.
pub(crate) fn depot_boxes() -> Vec<Item> {
    let count = crate::config::get_unsigned("depotBoxes").clamp(1, u64::from(LAST_DEPOT_BOX));
    (1..=count as usize).map(depot_box).collect()
}

/// An item of the store may be packed in a decoration kit.
fn category_of(item: &Item) -> Option<u8> {
    let packed = match item.custom_attributes.get("unWrapId") {
        Some(AttributeValue::Int(id)) if *id > 0 => u16::try_from(*id).ok(),
        _ => None,
    };
    get_item_type(packed.unwrap_or(item.type_id))?.store_category
}

/// Category that a store inbox was left in.
pub(crate) fn chosen_category(inbox: &Item) -> Option<u8> {
    store_category::from_name(inbox.get_attribute_string(ItemAttribute::StoreInboxCategory)?)
}

impl Container {
    fn is_store_inbox(&self) -> bool {
        self.item_id == u32::from(Player::STORE_INBOX_ITEM_ID)
    }

    pub(crate) fn has_pages(&self) -> bool {
        matches!(
            self.item_id as u16,
            Player::STORE_INBOX_ITEM_ID
                | GOLD_POUCH
                | ITEM_INBOX
                | ITEM_REWARD_CHEST
                | ITEM_REWARD_CONTAINER
                | ITEM_BROWSE_FIELD
        ) || is_depot_box(self.item_id as u16)
    }

    /// Slots of the window.
    pub(crate) fn page_size(&self) -> u8 {
        match self.item_id as u16 {
            Player::STORE_INBOX_ITEM_ID | GOLD_POUCH | ITEM_REWARD_CHEST | ITEM_REWARD_CONTAINER => {
                MAX_CONTAINER_SIZE as u8
            }
            ITEM_INBOX => 30,
            id if is_depot_box(id) => 32,
            _ => usize::from(self.max_size).min(MAX_CONTAINER_SIZE) as u8,
        }
    }

    /// Indexes of the items of the chosen category; `None` shows them all.
    fn filtered(&self) -> Option<Vec<usize>> {
        let category = self.category.filter(|&category| category != store_category::ALL)?;
        let found: Vec<usize> = (0..self.items.len())
            .filter(|&index| category_of(&self.items[index]) == Some(category))
            .collect();
        (self.is_store_inbox() && !found.is_empty()).then_some(found)
    }

    /// Item behind a slot of the window.
    pub(crate) fn index_of_slot(&self, slot: u8) -> usize {
        let index = usize::from(self.first_index) + usize::from(slot);
        match self.filtered() {
            Some(found) => found.get(index).copied().unwrap_or(usize::MAX),
            None => index,
        }
    }

    /// Categories with something in them, in order.
    fn categories(&self) -> Vec<u8> {
        let mut found: Vec<u8> = self.items.iter().filter_map(category_of).collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// C++ `ProtocolGame::sendContainer`: `item` is the container itself.
fn draw_window(window: &Container, item: Option<&Item>, player: &Player) -> Window {
    let item_id = window.item_id as u16;
    let it = get_item_type(item_id);
    let filtered = window.filtered();
    let total = filtered.as_ref().map_or(window.items.len(), Vec::len);
    let page = usize::from(window.page_size());
    let shown: Vec<&Item> = (usize::from(window.first_index)..total)
        .take(page)
        .filter_map(|index| window.items.get(filtered.as_ref().map_or(index, |found| found[index])))
        .collect();
    let add = |msg: &mut OutputMessage, item: &Item| {
        let mark = if window.held_by_player { player.container_mark(item) } else { ContainerMark::None };
        send::add_marked_item(msg, item, mark);
    };

    let mut head = OutputMessage::new();
    let msg = &mut head;
    if item_id == ITEM_BROWSE_FIELD {
        send::add_item(msg, ITEM_BAG);
        msg.write_string("Browse Field");
    } else {
        match item {
            Some(item) => add(msg, item),
            None => send::add_item(msg, item_id),
        }
        msg.write_string(it.map_or("", |it| it.name.as_str()));
    }
    msg.write_u8(page as u8);
    // The tile counts as a parent, the player does not.
    let on_tile = window.position.is_some() && item_id != ITEM_BROWSE_FIELD;
    msg.write_u8(u8::from(window.parent_cid.is_some() || on_tile));
    msg.write_u8(0); // depot search
    let locked = matches!(item_id, ITEM_INBOX | ITEM_REWARD_CHEST | ITEM_REWARD_CONTAINER | ITEM_BROWSE_FIELD)
        || it.is_some_and(|it| it.flags.corpse);
    msg.write_u8(u8::from(!locked)); // drag and drop
    msg.write_u8(u8::from(window.has_pages()));

    let items = shown.into_iter().map(|item| {
        let mut msg = OutputMessage::new();
        add(&mut msg, item);
        msg.as_bytes().to_vec()
    });
    let items = items.collect();
    let mut tail = OutputMessage::new();
    let msg = &mut tail;
    if window.is_store_inbox() {
        let categories = window.categories();
        msg.write_u8(window.category.unwrap_or(store_category::ALL));
        msg.write_u8(categories.len() as u8);
        for category in categories {
            // C++ counts this one and leaves it out.
            if category != store_category::ALL {
                msg.write_u8(category);
                msg.write_string(&store_category::title(category));
            }
        }
    } else {
        msg.write_u8(0);
        msg.write_u8(0);
    }
    msg.write_u8(u8::from(it.is_some_and(|it| it.flags.moveable)));
    msg.write_u8(u8::from(window.held_by_player));
    Window {
        head: head.as_bytes().to_vec(),
        total: total.min(usize::from(u16::MAX)) as u16,
        first: window.first_index,
        items,
        tail: tail.as_bytes().to_vec(),
    }
}

impl Player {
    fn keep_store_inbox_category(&mut self, category: Option<u8>) {
        let Some(inbox) = self.get_inventory_item_mut(Self::STORE_INBOX_SLOT) else { return };
        match category {
            Some(category) => inbox.set_attribute_string(
                ItemAttribute::StoreInboxCategory,
                store_category::name(category).to_string(),
            ),
            None => {
                inbox.attributes.remove(&ItemAttribute::StoreInboxCategory);
            }
        }
    }

    /// Windows of `item_id` that stand for something only the player has.
    fn own_windows(&self, item_id: u16) -> Vec<u8> {
        let is_own = |window: &Container| {
            window.item_id == u32::from(item_id)
                && window.position.is_none()
                && window.parent_cid.is_none()
                && window.inventory_slot.is_none()
        };
        self.open_containers.iter().filter(|(_, window)| is_own(window)).map(|(&cid, _)| cid).collect()
    }

    fn locker_windows(&self) -> Vec<u8> {
        self.own_windows(ITEM_LOCKER)
    }

    fn reward_windows(&self) -> Vec<u8> {
        [self.own_windows(ITEM_REWARD_CHEST), self.own_windows(ITEM_REWARD_CONTAINER)].concat()
    }

    pub(crate) fn has_reward_window(&self) -> bool {
        !self.reward_windows().is_empty()
    }

    /// What a window of the rewards shows: one of them, or the whole chest.
    fn rewards_of(&self, reward: Option<i64>) -> Option<Vec<Item>> {
        match reward {
            Some(id) => self.reward(id)?.container.as_ref().map(|container| container.items.clone()),
            None => Some(self.rewards.clone()),
        }
    }

    /// What is in each box of the depot.
    pub(crate) fn depot(&self) -> impl Iterator<Item = &Vec<Item>> {
        self.depot_boxes.iter().filter_map(|depot_box| depot_box.container.as_ref()).map(|inside| &inside.items)
    }

    pub(crate) fn depot_mut(&mut self) -> impl Iterator<Item = &mut Vec<Item>> {
        self.depot_boxes.iter_mut().filter_map(|depot_box| depot_box.container.as_mut()).map(|inside| &mut inside.items)
    }

    /// The items of one box, numbered from 1 on.
    pub(crate) fn depot_box(&self, number: usize) -> &[Item] {
        number.checked_sub(1).and_then(|index| self.depot().nth(index)).map_or(&[], Vec::as_slice)
    }

    /// Used while loading. Boxes beyond `depotBoxes` appear when they hold something.
    pub(crate) fn fill_depot_box(&mut self, number: usize, items: Vec<Item>) {
        let number = number.clamp(1, LAST_DEPOT_BOX.into());
        while self.depot_boxes.len() < number {
            self.depot_boxes.push(depot_box(self.depot_boxes.len() + 1));
        }
        if let Some(inside) = self.depot_mut().nth(number - 1) {
            inside.extend(items);
        }
    }

    /// The locker as the client sees it.
    fn locker(&self) -> Container {
        let holding = |item_id: u16, max_size: u16, items: &[Item]| {
            let mut item = Item::from_type_with_id(0, item_id, 1);
            let mut container = Container::new(u32::from(item_id), 30);
            container.max_size = max_size;
            container.items = items.to_vec();
            item.container = Some(Box::new(container));
            item
        };
        let mut locker = Container::new(u32::from(ITEM_LOCKER), 4);
        locker.items = vec![
            holding(ITEM_DEPOT_CHEST, self.depot_boxes.len() as u16, &self.depot_boxes),
            Item::from_type_with_id(0, ITEM_STASH, 1),
            holding(ITEM_INBOX, Self::MAX_INBOX_ITEMS, &self.depot_inbox.items),
            Item::from_type_with_id(0, ITEM_MARKET, 1),
        ];
        locker
    }

    /// Bring the windows of the depot up to date with it: the market, the stash
    /// and others change it while they are open. Windows of containers that are
    /// gone go to `lost_windows`.
    pub(crate) fn refresh_depot_windows(&mut self) {
        for root in [self.locker_windows(), self.reward_windows()].concat() {
            let window = &self.open_containers[&root];
            let fresh = if window.item_id == u32::from(ITEM_LOCKER) {
                Some(self.locker().items)
            } else {
                self.rewards_of(window.reward)
            };
            if let Some(window) = self.open_containers.get_mut(&root) {
                window.items = fresh.unwrap_or_default();
            }
            let mut parents = vec![root];
            while let Some(parent) = parents.pop() {
                let children: Vec<u8> = self
                    .open_containers
                    .iter()
                    .filter(|(&cid, window)| window.parent_cid == Some(parent) && cid != parent)
                    .map(|(&cid, _)| cid)
                    .collect();
                for cid in children {
                    let index = self.open_containers[&cid].parent_index;
                    let source = self
                        .open_containers
                        .get(&parent)
                        .and_then(|window| window.items.get(index?))
                        .filter(|item| u32::from(item.type_id) == self.open_containers[&cid].item_id)
                        .and_then(|item| item.container.as_ref());
                    if let Some(items) = source.map(|container| container.items.clone()) {
                        if let Some(window) = self.open_containers.get_mut(&cid) {
                            window.items = items;
                        }
                        parents.push(cid);
                    } else {
                        self.open_containers.remove(&cid);
                        self.lost_windows.push(cid);
                    }
                }
            }
        }
    }

    /// The other way round, after items were moved in the windows.
    pub(crate) fn keep_depot_windows(&mut self) {
        self.keep_reward_windows();
        let Some(&locker) = self.locker_windows().first() else { return };
        let inside = |index: usize| {
            let item = self.open_containers[&locker].items.get(index)?;
            item.container.as_ref().map(|container| container.items.clone())
        };
        if let (Some(chest), Some(inbox)) = (inside(LOCKER_CHEST), inside(LOCKER_INBOX)) {
            self.depot_boxes = chest;
            self.depot_inbox.items = inbox;
        }
    }

    fn keep_reward_windows(&mut self) {
        fn units(items: &[Item]) -> u32 {
            let inside = |item: &Item| item.container.as_ref().map_or(0, |container| units(&container.items));
            items.iter().map(|item| u32::from(item.count.max(1)) + inside(item)).sum()
        }
        for cid in self.reward_windows() {
            let window = &self.open_containers[&cid];
            let (reward, items) = (window.reward, window.items.clone());
            // Of two windows of the same reward, only one saw the change.
            if self.rewards_of(reward).is_none_or(|kept| units(&kept) == units(&items)) {
                continue;
            }
            match reward {
                None => self.rewards = items,
                Some(id) => {
                    if let Some(container) = self.reward_mut(id).and_then(|reward| reward.container.as_mut()) {
                        container.items = items;
                    }
                }
            }
            return;
        }
    }
}

impl GameWorld {
    /// The reward chest, or one reward. Using it again closes it.
    pub(crate) fn open_reward_window(&mut self, player_id: CreatureId, reward: Option<i64>) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let open = player.reward_windows().into_iter().find(|cid| player.open_containers[cid].reward == reward);
        if let Some(cid) = open {
            player.open_containers.remove(&cid);
            self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
            return;
        }
        let free = (0..ContainerId::MAX_OPEN_CONTAINERS).find(|cid| !player.open_containers.contains_key(cid));
        let Some((cid, items)) = free.zip(player.rewards_of(reward)) else { return };
        let item_id = if reward.is_some() { ITEM_REWARD_CONTAINER } else { ITEM_REWARD_CHEST };
        let mut window = Container::new(item_id.into(), MAX_CONTAINER_SIZE as u16);
        (window.items, window.reward) = (items, reward);
        player.open_containers.insert(cid, window.clone());
        self.send_container_page(player_id, cid, &window);
    }

    /// The container that a window shows.
    fn window_item(&self, player: &Player, window: &Container) -> Option<Item> {
        let same = |item: &&Item| u32::from(item.type_id) == window.item_id;
        if let Some((parent, index)) = window.parent_cid.zip(window.parent_index) {
            return player.open_containers.get(&parent)?.items.get(index).filter(same).cloned();
        }
        if let Some(position) = window.position {
            let map = self.map.read();
            return map.ground_items.get(&position, window.ground_slot).filter(same).cloned();
        }
        player.inventory.get(usize::from(window.inventory_slot?))?.as_ref().filter(same).cloned()
    }

    pub(crate) fn send_container_page(&self, player_id: CreatureId, cid: u8, container: &Container) {
        if let Some(window) = self.drawn_window(player_id, container) {
            self.show_window(player_id, cid, window);
        }
    }

    /// Show what is new in a window that is open.
    pub(crate) fn update_window(&self, player_id: CreatureId, cid: u8, container: &Container) {
        if let Some(window) = self.drawn_window(player_id, container) {
            self.refresh_window(player_id, cid, window);
        }
    }

    fn drawn_window(&self, player_id: CreatureId, container: &Container) -> Option<Window> {
        let player = self.players.get(&player_id)?;
        let item = self.window_item(player, container);
        Some(draw_window(container, item.as_ref(), player))
    }

    /// Show what changed in an open window.
    pub(crate) fn refresh_container(&mut self, player_id: CreatureId, cid: u8) {
        self.refresh_depot_windows(player_id);
        let container = self.players.get(&player_id).and_then(|player| player.open_containers.get(&cid));
        if let Some(window) = container.and_then(|container| self.drawn_window(player_id, container)) {
            self.refresh_window(player_id, cid, window);
        }
    }

    /// Whether a client position is the stash in the window of the locker.
    pub(crate) fn is_stash_in_locker(&self, player_id: CreatureId, position: Position) -> bool {
        position.x == 0xFFFF
            && position.y & 0x40 != 0
            && position.z == LOCKER_STASH
            && self.players.get(&player_id).is_some_and(|player| {
                player.locker_windows().contains(&((position.y & 0x0F) as u8))
            })
    }

    pub(crate) fn open_depot_locker(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        // Using it again closes it.
        if let Some(&cid) = player.locker_windows().first() {
            player.open_containers.remove(&cid);
            self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
            return;
        }
        let free = (0..ContainerId::MAX_OPEN_CONTAINERS).find(|cid| !player.open_containers.contains_key(cid));
        let Some(cid) = free else { return };
        let locker = player.locker();
        player.open_containers.insert(cid, locker.clone());
        self.send_container_page(player_id, cid, &locker);
    }

    /// Before the player touches a container.
    pub(crate) fn refresh_depot_windows(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        player.refresh_depot_windows();
        for cid in std::mem::take(&mut player.lost_windows) {
            self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
        }
    }

    pub(crate) fn send_depot_windows(&mut self, player_id: CreatureId) {
        self.refresh_depot_windows(player_id);
        let Some(player) = self.players.get(&player_id) else { return };
        let outside = player.open_containers.iter().filter(|(_, window)| !window.held_by_player);
        let changes = |window: &Container| window.parent_cid.is_some() || window.item_id == u32::from(ITEM_REWARD_CHEST) || window.reward.is_some();
        let windows: Vec<u8> = outside.filter(|(_, window)| changes(window)).map(|(&cid, _)| cid).collect();
        for cid in windows {
            self.refresh_container(player_id, cid);
        }
    }

    pub(crate) fn seek_in_container(&mut self, player_id: CreatureId, cid: u8, index: u16, category: u8) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let Some(window) = player.open_containers.get_mut(&cid).filter(|window| window.has_pages()) else {
            return;
        };
        let is_store_inbox = window.is_store_inbox();
        if is_store_inbox {
            window.category = Some(store_category::requested(category));
        }
        let valid = index % u16::from(window.page_size()) == 0 && usize::from(index) < window.items.len();
        if valid {
            window.first_index = index;
        }
        let window = window.clone();
        if is_store_inbox {
            // A category without items left is shown once and forgotten.
            let known = window.category.filter(|category| window.categories().contains(category));
            player.keep_store_inbox_category(if valid { known } else { window.category });
        }
        if valid {
            self.send_container_page(player_id, cid, &window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item_type::{use_item_types, ItemType};

    const PLAYER: CreatureId = 1;
    const POTION: u16 = 100;
    const HELMET: u16 = 101;
    const BAG: u16 = 102;

    fn item_types() {
        let item_type = |id: u16, store_category| ItemType { id, store_category, ..ItemType::default() };
        let container = |id| {
            let mut it = ItemType { id, max_items: 20, ..ItemType::default() };
            it.flags.container = true;
            it
        };
        use_item_types([
            item_type(POTION, store_category::from_name("Food")),
            item_type(HELMET, store_category::from_name("Helmets")),
            container(BAG),
            container(ITEM_LOCKER),
            container(ITEM_DEPOT_CHEST),
            container(ITEM_INBOX),
            container(Player::STORE_INBOX_ITEM_ID),
        ]);
    }

    fn items(type_id: u16, count: usize) -> Vec<Item> {
        (0..count).map(|_| Item::from_type(type_id, 1)).collect()
    }

    fn store_inbox() -> Container {
        let mut inbox = Container::new(u32::from(Player::STORE_INBOX_ITEM_ID), 20);
        inbox.items = items(POTION, 40);
        inbox.items.insert(7, Item::from_type(HELMET, 1));
        inbox
    }

    #[test]
    fn slots_follow_the_page_and_the_category() {
        item_types();
        let mut inbox = store_inbox();
        assert_eq!(inbox.index_of_slot(3), 3);
        inbox.first_index = 32;
        assert_eq!(inbox.index_of_slot(3), 35);
        inbox.first_index = 0;
        inbox.category = store_category::from_name("Helmets");
        assert_eq!(inbox.index_of_slot(0), 7);
        assert!(inbox.items.get(inbox.index_of_slot(1)).is_none());
        inbox.category = store_category::from_name("Doors");
        assert_eq!(inbox.index_of_slot(1), 1, "an empty category shows everything");
    }

    #[test]
    fn seeking_checks_the_index_and_the_category() {
        item_types();
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut player = Player::new(PLAYER, PLAYER);
        player.ensure_store_inbox();
        player.open_containers.insert(0, store_inbox());
        world.players.insert(PLAYER, player);
        let window = |world: &GameWorld| {
            let window = &world.players[&PLAYER].open_containers[&0];
            (window.first_index, window.category)
        };
        world.seek_in_container(PLAYER, 0, 32, 0);
        assert_eq!(window(&world), (32, Some(0)));
        world.seek_in_container(PLAYER, 0, 5, 0);
        world.seek_in_container(PLAYER, 0, 64, 250);
        assert_eq!(window(&world), (32, Some(0)), "off the page, past the end, unknown category");
        let helmets = store_category::from_name("Helmets");
        world.seek_in_container(PLAYER, 0, 0, helmets.unwrap());
        assert_eq!(window(&world), (0, helmets));
        let inbox = world.players[&PLAYER].get_inventory_item(Player::STORE_INBOX_SLOT).unwrap();
        assert_eq!(chosen_category(inbox), helmets);
    }

    #[test]
    fn a_page_has_the_categories_of_the_store_inbox() {
        item_types();
        let mut inbox = store_inbox();
        inbox.category = store_category::from_name("Helmets");
        let bytes = draw_window(&inbox, None, &Player::new(PLAYER, PLAYER)).tail;
        let tail = b"\x04\x00Food";
        let (food, helmets) = (store_category::from_name("Food").unwrap(), inbox.category.unwrap());
        let mut expected = vec![helmets, 2, food];
        expected.extend(tail);
        expected.push(helmets);
        expected.extend(b"\x07\x00Helmets\x00\x00");
        assert!(bytes.ends_with(&expected), "{bytes:?}");
    }

    #[test]
    fn the_depot_and_its_windows_stay_in_step() {
        item_types();
        let mut player = Player::new(PLAYER, PLAYER);
        let mut bag = Item::from_type(BAG, 1);
        bag.container = Some(Box::new(Container { items: items(HELMET, 2), ..Container::new(102, 20) }));
        player.fill_depot_box(1, vec![bag]);
        player.depot_inbox.items = items(POTION, 1);
        let locker = player.locker();
        let mut inside = |cid: u8, parent: u8, index: usize, item_id: u16| {
            let mut window = Container::new(u32::from(item_id), 30);
            (window.parent_cid, window.parent_index) = (Some(parent), Some(index));
            player.open_containers.insert(cid, window);
        };
        inside(1, 0, LOCKER_CHEST, ITEM_DEPOT_CHEST);
        inside(4, 1, 0, depot_box_id(1));
        inside(2, 4, 0, BAG);
        inside(3, 0, LOCKER_INBOX, ITEM_INBOX);
        player.open_containers.insert(0, locker);

        player.depot_inbox.items.extend(items(HELMET, 1));
        player.refresh_depot_windows();
        let sizes = |player: &Player| [4, 2, 3].map(|cid| player.open_containers.get(&cid).map(|w| w.items.len()));
        assert_eq!(sizes(&player), [Some(1), Some(2), Some(2)]);

        let window = player.open_containers.get_mut(&0).unwrap();
        window.items[LOCKER_INBOX].container.as_mut().unwrap().items.remove(0);
        player.keep_depot_windows();
        assert_eq!(player.depot_inbox.items.len(), 1);
        assert_eq!(player.depot_box(1).len(), 1);

        player.depot_mut().for_each(Vec::clear);
        player.refresh_depot_windows();
        assert_eq!(sizes(&player), [Some(0), None, Some(1)]);
        assert_eq!(player.lost_windows, [2]);
    }
}
