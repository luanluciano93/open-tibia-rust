//! Windows of the containers that have pages (store inbox, gold pouch, depot and
//! inbox) and the depot locker. C++ side: `Game::playerSeekInContainer`,
//! `ProtocolGame::sendContainer` and `DepotLocker`.

use std::collections::HashMap;
use std::hash::Hash;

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
pub(crate) const LOCKER_CHEST: usize = 0;
const LOCKER_STASH: u8 = 1;
pub(crate) const LOCKER_INBOX: usize = 2;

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
    let on_tile = window.position.or(window.lies_at).is_some() && item_id != ITEM_BROWSE_FIELD;
    msg.write_u8(u8::from(window.parent_cid.is_some() || on_tile));
    msg.write_u8(u8::from(player.depot_search.available && player.is_in_depot(window)));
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

/// Take a window off the screen. The server goes on with it, under an id that no
/// client uses: what is open inside is found through it (C++ has pointers).
/// `taken` are the ids of windows that are not in `windows`.
pub(crate) fn hide_window<K: Copy + Eq + Hash>(
    windows: &mut HashMap<K, Container>,
    cid: K,
    key: impl Fn(u8) -> K,
    value: impl Fn(K) -> u8,
    taken: impl Fn(K) -> bool,
) -> Option<K> {
    let window = windows.remove(&cid)?;
    let hidden = (ContainerId::MAX_OPEN_CONTAINERS..u8::MAX).find(|&free| !windows.contains_key(&key(free)) && !taken(key(free)))?;
    for inside in windows.values_mut().filter(|inside| inside.parent_cid == Some(value(cid))) {
        inside.parent_cid = Some(hidden);
    }
    windows.insert(key(hidden), window);
    Some(key(hidden))
}

pub(crate) fn is_on_screen(cid: u8) -> bool {
    cid < ContainerId::MAX_OPEN_CONTAINERS
}

/// Whether two windows show the same container.
fn are_twins(one: &Container, other: &Container) -> bool {
    let place = |window: &Container| {
        (window.inventory_slot, window.parent_cid, window.parent_index, window.position, window.ground_slot)
    };
    place(one) == place(other) && (one.item_id, one.reward) == (other.item_id, other.reward)
}

impl Player {
    /// The windows that show the container of another one, with that other: of
    /// all that show the same it is the first, and the one that changes.
    pub(crate) fn twin_windows(&self) -> Vec<(u8, u8)> {
        let mut windows: Vec<(&u8, &Container)> = self.open_containers.iter().collect();
        windows.sort_unstable_by_key(|(cid, _)| **cid);
        let first = |index: usize| windows[..index].iter().find(|(_, other)| are_twins(other, windows[index].1));
        (0..windows.len()).filter_map(|index| Some((*windows[index].0, *first(index)?.0))).collect()
    }

    /// After the first of each pair changed. Returns the windows that were left
    /// without a container.
    pub(crate) fn update_twins(&mut self, twins: &[(u8, u8)]) -> Vec<u8> {
        let mut gone = Vec::new();
        for &(twin, first) in twins {
            match self.open_containers.get(&first).cloned() {
                Some(mut window) => {
                    // Each one is on a page of its own.
                    if let Some(before) = self.open_containers.get(&twin) {
                        (window.first_index, window.category) = (before.first_index, before.category);
                    }
                    self.open_containers.insert(twin, window);
                }
                None if self.open_containers.remove(&twin).is_some() => gone.push(twin),
                None => {}
            }
        }
        gone
    }

    /// Put the windows in order: what is inside a container belongs to its first
    /// window, and a hidden one stays only for what is open inside of it.
    pub(crate) fn settle_windows(&mut self) {
        loop {
            let twins: HashMap<u8, u8> = self.twin_windows().into_iter().collect();
            let mut changed = false;
            for window in self.open_containers.values_mut() {
                if let Some(&first) = window.parent_cid.and_then(|parent| twins.get(&parent)) {
                    window.parent_cid = Some(first);
                    changed = true;
                }
            }
            let parents: Vec<u8> = self.open_containers.values().filter_map(|window| window.parent_cid).collect();
            let before = self.open_containers.len();
            let searched = self.depot_search.window();
            self.open_containers.retain(|cid, _| is_on_screen(*cid) || parents.contains(cid) || searched == Some(*cid));
            if !changed && self.open_containers.len() == before {
                return;
            }
        }
    }

    /// The player closed a window. What is open inside of it stays.
    pub(crate) fn close_window(&mut self, cid: u8) -> bool {
        let closed = hide_window(&mut self.open_containers, cid, |cid| cid, |cid| cid, |_| false).is_some();
        self.settle_windows();
        closed
    }

    /// Open a window, in the place of the one that has this id.
    pub(crate) fn place_window(&mut self, cid: u8, mut window: Container) {
        let hidden = hide_window(&mut self.open_containers, cid, |cid| cid, |cid| cid, |_| false);
        if hidden.is_some() && window.parent_cid == Some(cid) {
            window.parent_cid = hidden;
        }
        self.open_containers.insert(cid, window);
        self.settle_windows();
    }

    /// The tile where the container of a window is, or the one of what it is in.
    pub(crate) fn tile_of_window(&self, cid: u8) -> Option<Position> {
        self.root_window(ContainerId(cid)).and_then(|root| root.position.or(root.lies_at))
    }

    /// The tile of an item that the client pointed at, there or in a window.
    fn tile_of(&self, at: Position) -> Option<Position> {
        match at.window() {
            Some(cid) => self.tile_of_window(cid),
            None => Some(at),
        }
    }

    /// Whether a window shows the locker, or something in it.
    pub(crate) fn is_in_depot(&self, window: &Container) -> bool {
        let root = window.parent_cid.and_then(|parent| self.root_window(ContainerId(parent)));
        root.unwrap_or(window).item_id == u32::from(ITEM_LOCKER)
    }

    /// A window that only the server knows. It goes away with
    /// [`Self::settle_windows`] when nothing is open inside of it.
    pub(crate) fn add_hidden_window(&mut self, window: Container) -> Option<u8> {
        let mut free = ContainerId::MAX_OPEN_CONTAINERS..u8::MAX;
        let cid = free.find(|cid| !self.open_containers.contains_key(cid))?;
        self.open_containers.insert(cid, window);
        Some(cid)
    }

    /// The first window of the container at an index of another one.
    pub(crate) fn window_inside(&self, parent: u8, index: usize) -> Option<u8> {
        let is_it = |window: &Container| window.parent_cid == Some(parent) && window.parent_index == Some(index);
        self.open_containers.iter().filter(|(_, window)| is_it(window)).map(|(cid, _)| *cid).min()
    }

    /// The window of a container of the depot, by the way from the locker to it.
    /// Those that are missing are made, hidden. `at` is where the player stands.
    pub(crate) fn window_along(&mut self, path: &[usize], at: Option<Position>) -> Option<u8> {
        let mut cid = match self.locker_windows().into_iter().min() {
            Some(cid) => cid,
            None => self.add_hidden_window(Container { lies_at: at, ..self.locker() })?,
        };
        for &index in path {
            cid = match self.window_inside(cid, index) {
                Some(inside) => inside,
                None => {
                    let parent = &self.open_containers[&cid];
                    let depth = parent.depth.saturating_add(1);
                    let item = parent.items.get(index)?;
                    let mut window = item.container.as_deref()?.clone();
                    (window.item_id, window.depth, window.first_index) = (item.type_id.into(), depth, 0);
                    (window.parent_cid, window.parent_index) = (Some(cid), Some(index));
                    self.add_hidden_window(window)?
                }
            };
        }
        Some(cid)
    }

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

    pub(crate) fn locker_windows(&self) -> Vec<u8> {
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

    /// The container of a window is gone, and with it what is open inside of it:
    /// a window without the container it is in would be a copy.
    pub(crate) fn lose_window(&mut self, cid: u8) {
        let mut lost = vec![cid];
        while let Some(cid) = lost.pop() {
            if self.open_containers.remove(&cid).is_some() {
                self.lost_windows.push(cid);
                lost.extend(self.open_containers.iter().filter(|(_, inside)| inside.parent_cid == Some(cid)).map(|(cid, _)| *cid));
            }
        }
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
                        self.lose_window(cid);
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
    pub(crate) fn open_reward_window(&mut self, player_id: CreatureId, reward: Option<i64>, cid: u8, at: Position) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let mut open = player.reward_windows();
        open.retain(|cid| is_on_screen(*cid) && player.open_containers[cid].reward == reward);
        if !open.is_empty() {
            return self.close_windows(player_id, open);
        }
        let Some(items) = player.rewards_of(reward) else { return };
        let item_id = if reward.is_some() { ITEM_REWARD_CONTAINER } else { ITEM_REWARD_CHEST };
        let mut window = Container::new(item_id.into(), MAX_CONTAINER_SIZE as u16);
        (window.items, window.reward, window.lies_at) = (items, reward, player.tile_of(at));
        player.place_window(cid, window.clone());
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
        let Some(cid) = position.window().filter(|_| position.z == LOCKER_STASH) else { return false };
        self.players.get(&player_id).is_some_and(|player| player.locker_windows().contains(&cid))
    }

    /// The locker that is at a tile, in the window that the client chose.
    pub(crate) fn open_depot_locker(&mut self, player_id: CreatureId, cid: u8, at: Position) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        // Using it again closes it.
        let mut open = player.locker_windows();
        open.retain(|cid| is_on_screen(*cid));
        if !open.is_empty() {
            return self.close_windows(player_id, open);
        }
        let mut locker = player.locker();
        locker.lies_at = player.tile_of(at);
        player.place_window(cid, locker.clone());
        self.send_container_page(player_id, cid, &locker);
    }

    /// Close every window of the container that this one shows.
    pub(crate) fn close_twins(&mut self, player_id: CreatureId, cid: u8) {
        let Some(player) = self.players.get(&player_id) else { return };
        let twins = player.twin_windows();
        let mut windows: Vec<u8> = twins.into_iter().filter(|(_, first)| *first == cid).map(|(twin, _)| twin).collect();
        windows.push(cid);
        windows.retain(|cid| is_on_screen(*cid));
        self.close_windows(player_id, windows);
    }

    fn close_windows(&mut self, player_id: CreatureId, mut windows: Vec<u8>) {
        windows.sort_unstable();
        for cid in windows {
            self.close_window(player_id, cid);
        }
    }

    pub(crate) fn close_window(&mut self, player_id: CreatureId, cid: u8) {
        if let Some(player) = self.players.get_mut(&player_id).filter(|_| is_on_screen(cid)) {
            player.close_window(cid);
        }
        self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
    }

    /// Show the container that the one of this window is in.
    pub(crate) fn move_up_container(&mut self, player_id: CreatureId, cid: u8) {
        let Some(player) = self.players.get_mut(&player_id).filter(|_| is_on_screen(cid)) else { return };
        let Some(window) = player.open_containers.get(&cid) else { return };
        let Some(parent) = window.parent_cid else {
            return self.browse_around(player_id, cid);
        };
        let index = window.parent_index.unwrap_or(0);
        let Some(mut parent) = player.open_containers.get(&parent).cloned() else { return };
        // The page that the container is on.
        let page = usize::from(parent.page_size()).max(1);
        let paged = parent.has_pages() && parent.parent_cid.is_some();
        parent.first_index = if paged { (index / page * page) as u16 } else { 0 };
        player.place_window(cid, parent.clone());
        self.send_container_page(player_id, cid, &parent);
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
        let window = player.open_containers.get_mut(&cid).filter(|window| is_on_screen(cid) && window.has_pages());
        let Some(window) = window else { return };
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
        let item_type = |id: u16, store_category| {
            let mut it = ItemType { id, store_category, ..ItemType::default() };
            (it.flags.moveable, it.flags.pickupable) = (true, true);
            it
        };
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

    /// A world where the player stands and has a helmet in the first box of the depot
    /// and another in a bag inside the backpack.
    fn world_with_a_depot() -> GameWorld {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        item_types();
        let at = Position::new(100, 100, 7);
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut tile = crate::world::tile::Tile::new(at);
        tile.ground = Some(1);
        world.map.write().set_tile(tile);
        let mut creature = Creature::new(PLAYER, "P".into(), CreatureType::Player);
        creature.position = at;
        world.creatures.insert(PLAYER, creature);
        let mut player = Player::new(PLAYER, PLAYER);
        player.capacity = 100_000;
        let holding = |inside: Vec<Item>| {
            let mut bag = Item::from_type(BAG, 1);
            bag.container = Some(Box::new(Container { items: inside, ..Container::new(BAG.into(), 20) }));
            bag
        };
        player.inventory[3] = Some(holding(vec![holding(items(HELMET, 1))]));
        player.fill_depot_box(1, items(HELMET, 1));
        world.players.insert(PLAYER, player);
        world
    }

    const BACKPACK: Position = Position::new(0xFFFF, 3, 0);
    const FLOOR: Position = Position::new(100, 100, 7);

    fn slot(cid: u8, slot: u8) -> Position {
        Position::in_window(cid, slot)
    }

    fn open(world: &mut GameWorld, from: Position, item_id: u16, cid: u8) {
        world.tick_count += 100;
        crate::game::item_system::handle_use_item(world, PLAYER, from, item_id, from.z, cid);
    }

    fn drop_helmet(world: &mut GameWorld, from: Position) {
        crate::game::item_system::handle_throw_item(world, PLAYER, from, HELMET, from.z, None, FLOOR, 1);
    }

    /// Helmets in the depot, with the player and on the floor.
    fn helmets(world: &GameWorld) -> [usize; 3] {
        let player = &world.players[&PLAYER];
        let on_floor = world.map.read().get_tile(&FLOOR).map_or(0, |tile| tile.items.len());
        [player.depot_box(1).len(), player.carried_item_count(HELMET) as usize, on_floor]
    }

    /// Windows of the client, and how many the server keeps for itself.
    fn windows(world: &GameWorld) -> (Vec<u8>, usize) {
        let player = &world.players[&PLAYER];
        let (mut shown, hidden): (Vec<u8>, Vec<u8>) = player.open_containers.keys().partition(|cid| is_on_screen(**cid));
        shown.sort_unstable();
        (shown, hidden.len())
    }

    fn open_depot_box(world: &mut GameWorld, cids: [u8; 3]) {
        world.open_depot_locker(PLAYER, cids[0], FLOOR);
        open(world, slot(cids[0], LOCKER_CHEST as u8), ITEM_DEPOT_CHEST, cids[1]);
        open(world, slot(cids[1], 0), depot_box_id(1), cids[2]);
    }

    #[test]
    fn what_is_inside_a_closed_window_is_not_a_copy() {
        for closed in [&[][..], &[0], &[1], &[0, 1], &[1, 0]] {
            let mut world = world_with_a_depot();
            open_depot_box(&mut world, [0, 1, 2]);
            closed.iter().for_each(|&cid| world.close_window(PLAYER, cid));
            assert_eq!(windows(&world).0.len(), 3 - closed.len());
            drop_helmet(&mut world, slot(2, 0));
            assert_eq!(helmets(&world), [0, 1, 1], "closed {closed:?}");
        }
        let mut world = world_with_a_depot();
        open(&mut world, BACKPACK, BAG, 0);
        open(&mut world, slot(0, 0), BAG, 1);
        world.close_window(PLAYER, 0);
        assert_eq!(windows(&world), (vec![1], 1));
        drop_helmet(&mut world, slot(1, 0));
        assert_eq!(helmets(&world), [1, 0, 1]);
        world.close_window(PLAYER, 1);
        assert_eq!(windows(&world), (vec![], 0));
    }

    #[test]
    fn a_container_opens_in_the_window_the_client_chose() {
        let mut world = world_with_a_depot();
        open_depot_box(&mut world, [0, 0, 0]);
        assert_eq!(windows(&world), (vec![0], 2));
        drop_helmet(&mut world, slot(0, 0));
        assert_eq!(helmets(&world), [0, 1, 1]);
        // And back, up to the locker.
        for item_id in [ITEM_DEPOT_CHEST, ITEM_LOCKER] {
            world.move_up_container(PLAYER, 0);
            assert_eq!(world.players[&PLAYER].open_containers[&0].item_id, u32::from(item_id));
        }
        assert_eq!(windows(&world), (vec![0], 0));
    }

    #[test]
    fn two_windows_of_a_container_show_the_same() {
        for from in [0, 1] {
            let mut world = world_with_a_depot();
            let backpack = world.players.get_mut(&PLAYER).unwrap().inventory[3].as_mut().unwrap();
            backpack.container.as_mut().unwrap().items.insert(0, Item::from_type(HELMET, 1));
            open(&mut world, BACKPACK, BAG, 0);
            open(&mut world, slot(0, 1), BAG, 1);
            open(&mut world, slot(1, 0), BAG, 2);
            world.move_up_container(PLAYER, 1);
            open(&mut world, slot(from, 1), BAG, 3);
            assert_eq!(windows(&world), (vec![0, 1, 3], 0));

            // The bag of window 3 is not where it was.
            drop_helmet(&mut world, slot(from, 0));
            assert_eq!(helmets(&world), [1, 1, 1], "from {from}");
            let sizes = |world: &GameWorld| [0, 1, 3].map(|cid| world.players[&PLAYER].open_containers[&cid].items.len());
            assert_eq!(sizes(&world), [1, 1, 1]);
            drop_helmet(&mut world, slot(3, 0));
            assert_eq!(helmets(&world), [1, 0, 2]);
            assert!(!world.players.get_mut(&PLAYER).unwrap().remove_carried_items(HELMET, 1));
            assert_eq!(sizes(&world), [1, 1, 0]);
            // Using the container again closes both.
            open(&mut world, BACKPACK, BAG, 5);
            assert_eq!(windows(&world), (vec![3], 1));
        }
    }

    /// Each window of a container is on a page of its own.
    #[test]
    fn an_item_goes_inside_the_bag_of_the_page_it_was_dropped_on() {
        for (cid, bag) in [(0, 0), (1, 32)] {
            let mut world = world_with_a_depot();
            let player = world.players.get_mut(&PLAYER).unwrap();
            player.depot_boxes = Vec::new();
            player.fill_depot_box(1, items(BAG, 40));
            open_depot_box(&mut world, [5, 6, 0]);
            let player = world.players.get_mut(&PLAYER).unwrap();
            let window = Container { first_index: 32, ..player.open_containers[&0].clone() };
            player.place_window(1, window);
            let player = world.players.get_mut(&PLAYER).unwrap();
            player.open_containers.get_mut(&1).unwrap().items[33] = Item::from_type(POTION, 1);
            assert_eq!(crate::game::item_system::item_at(&world, PLAYER, slot(1, 1)), Some(POTION));
            open(&mut world, BACKPACK, BAG, 3);
            open(&mut world, slot(3, 0), BAG, 4);
            crate::game::item_system::handle_throw_item(&mut world, PLAYER, slot(4, 0), HELMET, 0, None, slot(cid, 0), 1);
            let holds = |item: &Item| item.container.as_ref().is_some_and(|bag| !bag.items.is_empty());
            let player = &world.players[&PLAYER];
            assert_eq!(player.depot_box(1).iter().position(holds), Some(bag), "window {cid}");
        }
    }

    #[test]
    fn the_locker_closes_when_the_player_leaves() {
        let mut world = world_with_a_depot();
        open(&mut world, BACKPACK, BAG, 4);
        open_depot_box(&mut world, [0, 1, 2]);
        world.close_window(PLAYER, 0);
        let step = |x| Position::new(x, 100, 7);
        crate::game::ground_containers::close_far_windows(&mut world, PLAYER, step(101));
        assert_eq!(windows(&world).0, [1, 2, 4]);
        crate::game::ground_containers::close_far_windows(&mut world, PLAYER, step(102));
        assert_eq!(windows(&world), (vec![4], 0));
    }
}
