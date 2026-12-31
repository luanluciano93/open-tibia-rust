//! Search in the depot: everything that is in the boxes, the inbox and the stash.
//!
//! C++ side: `Player::requestDepotItems` and the functions after it. The items of
//! the search have positions of their own, the n-th of the depot or of the inbox;
//! here they become a slot of a window that only the server knows, so that moving,
//! using and looking work as for any other window.

use std::collections::BTreeMap;

use crate::creatures::player::player::ActionDelay;
use crate::creatures::player::Player;
use crate::game::container_windows::{is_depot_box, is_on_screen, LOCKER_CHEST, LOCKER_INBOX};
use crate::game::game::{GameWorld, PlayerToWorldMessage};
use crate::game::item_move::play_move;
use crate::game::movement::MESSAGE_FAILURE;
use crate::game::quick_loot::Collected;
use crate::game::stance_system::send_packet;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

/// `y` of the items found, with `x` 0xFFFF and the index in `z`.
const IN_DEPOT: u16 = 0x20;
const IN_INBOX: u16 = 0x21;

/// The slot of the backpack.
const IN_BACKPACK: Position = Position::new(0xFFFF, 3, 0);

const NOT_POSSIBLE: &str = "Sorry, not possible.";

/// What the client asks for with the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepotSearchRequest {
    /// 0x92 without a body.
    Open,
    /// 0x93
    Close,
    /// 0x94: where this item is.
    Item { item_id: u16, tier: u8 },
    /// 0x29: take all of them.
    Retrieve { item_id: u16, tier: u8, from_depot: bool },
    /// 0x95: open the container that this one is in.
    OpenParent(Position),
}

/// The search of a player.
#[derive(Debug, Clone, Default)]
pub struct DepotSearch {
    /// The scripts allow it, on the tiles of a depot.
    pub available: bool,
    is_open: bool,
    /// Item and tier on the screen, and the packet that shows them.
    item: Option<(u16, u8, Vec<u8>)>,
    /// The window made for a position of the search.
    place: Option<SearchedPlace>,
}

#[derive(Debug, Clone, Copy)]
struct SearchedPlace {
    cid: u8,
    asked: Position,
}

impl DepotSearch {
    pub(crate) fn window(&self) -> Option<u8> {
        self.place.map(|place| place.cid)
    }
}

/// From the locker to the item: an index in each container.
type Path = Vec<usize>;

fn units(item: &Item) -> u32 {
    if item.is_stackable() { u32::from(item.count.max(1)) } else { 1 }
}

fn has_tiers(item_id: u16) -> bool {
    get_item_type(item_id).is_some_and(|it| it.upgrade_classification > 0)
}

impl Player {
    fn search_root(&self, in_inbox: bool) -> (usize, &[Item]) {
        if in_inbox { (LOCKER_INBOX, &self.depot_inbox.items) } else { (LOCKER_CHEST, &self.depot_boxes) }
    }

    /// Everything in the depot or in the inbox, in the order of C++
    /// `ContainerIterator`: what is in a container comes right after it. Stops when
    /// `visit` returns false.
    fn visit_depot<'a>(&'a self, in_inbox: bool, mut visit: impl FnMut(&Path, usize, &'a Item) -> bool) {
        let (root, items) = self.search_root(in_inbox);
        let mut path = vec![root];
        let mut pending = vec![items.iter().enumerate()];
        while let Some(items) = pending.last_mut() {
            let Some((index, item)) = items.next() else {
                pending.pop();
                path.pop();
                continue;
            };
            if !visit(&path, index, item) {
                return;
            }
            if let Some(inside) = &item.container {
                path.push(index);
                pending.push(inside.items.iter().enumerate());
            }
        }
    }

    /// The n-th item found: the containers it is in and its index in the last.
    fn searched_item(&self, in_inbox: bool, item_id: u16, tier: u8, number: usize) -> Option<(Path, usize)> {
        let (mut found, mut left) = (None, number);
        self.visit_depot(in_inbox, |path, index, item| {
            if item.type_id == item_id && item.tier == tier {
                if left == 0 {
                    found = Some((path.clone(), index));
                    return false;
                }
                left -= 1;
            }
            true
        });
        found
    }

    fn depot_items_packet(&self) -> OutputMessage {
        // Without tiers the second number is 0, with them it is the tier + 1.
        let mut counts: BTreeMap<(u16, u8), u32> = BTreeMap::new();
        for in_inbox in [false, true] {
            self.visit_depot(in_inbox, |_, _, item| {
                let tier = if has_tiers(item.type_id) { item.tier + 1 } else { 0 };
                let count = counts.entry((item.type_id, tier)).or_default();
                *count = count.saturating_add(units(item));
                true
            });
        }
        for (&item_id, &stashed) in self.stash_items.iter().filter(|(item_id, _)| !has_tiers(**item_id)) {
            let count = counts.entry((item_id, 0)).or_default();
            *count = count.saturating_add(stashed);
        }
        let short = |count: u32| u16::try_from(count).unwrap_or(u16::MAX);
        let items: Vec<(u16, u8, u16)> = counts.into_iter().map(|((id, tier), count)| (id, tier, short(count))).collect();
        let mut msg = OutputMessage::new();
        send::send_depot_items(&mut msg, items.len() as u16, &items);
        msg
    }

    fn depot_search_packet(&self, item_id: u16, tier: u8) -> OutputMessage {
        const SHOWN: usize = 255;
        let find = |in_inbox: bool| {
            let (mut count, mut items) = (0u32, Vec::new());
            self.visit_depot(in_inbox, |_, _, item| {
                if item.type_id == item_id && item.tier == tier {
                    count = count.saturating_add(units(item));
                    if items.len() < SHOWN {
                        items.push(item.clone());
                    }
                }
                true
            });
            (count, items)
        };
        let ((in_depot, depot_items), (in_inbox, inbox_items)) = (find(false), find(true));
        let is_stowable = tier == 0 && get_item_type(item_id).is_some_and(|it| it.ware_id > 0);
        let stashed = if is_stowable { self.get_stash_item_count(item_id) } else { 0 };
        let mut msg = OutputMessage::new();
        send::send_depot_search_result_detail(
            &mut msg,
            item_id,
            has_tiers(item_id),
            tier,
            in_depot,
            &depot_items,
            in_inbox,
            &inbox_items,
            stashed,
        );
        msg
    }

    /// Take everything found, until something does not go in. `taken` counts it.
    fn retrieve_searched(&mut self, (item_id, tier): (u16, u8), in_inbox: bool, taken: &mut usize) -> Result<(), &'static str> {
        while let Some((path, index)) = self.searched_item(in_inbox, item_id, tier, 0) {
            if is_depot_box(item_id) && path == [LOCKER_CHEST] {
                return Err("You cannot move this object.");
            }
            let windows = self.depot_window(&path);
            let items = self.depot_container(&path).ok_or(NOT_POSSIBLE)?;
            let mut item = items[index].clone();
            let given = match self.collect(&mut item, false) {
                Collected::All => Ok(()),
                // Not in the container it should go to: anywhere.
                _ => self.place(item, None),
            };
            let items = self.depot_container(&path).ok_or(NOT_POSSIBLE)?;
            match given {
                Ok(()) => _ = items.remove(index),
                Err(refused) => {
                    items[index] = refused.item;
                    return Err(refused.reason.message());
                }
            }
            self.shift_depot_windows(windows, index);
            *taken += 1;
        }
        Ok(())
    }

    /// The item at the end of a way from the locker.
    pub(crate) fn depot_item(&self, path: &[u16]) -> Option<&Item> {
        let (root, inner) = path.split_first()?;
        let (_, mut items) = self.search_root(usize::from(*root) == LOCKER_INBOX);
        let (last, inner) = inner.split_last()?;
        for index in inner {
            items = &items.get(usize::from(*index))?.container.as_ref()?.items;
        }
        items.get(usize::from(*last))
    }

    /// The way to the item of the depot with this runtime id.
    pub(crate) fn depot_path_of(&self, id: u32) -> Option<Vec<u16>> {
        let mut found = None;
        for in_inbox in [false, true] {
            self.visit_depot(in_inbox, |path, index, item| {
                if item.id == id {
                    found = path.iter().copied().chain([index]).map(|index| u16::try_from(index).ok()).collect();
                }
                found.is_none()
            });
        }
        found
    }

    /// Change an item of the depot, or take it away when `change` returns false.
    pub(crate) fn change_depot_item(&mut self, path: &[u16], change: impl FnOnce(&mut Item) -> bool) -> bool {
        let path: Vec<usize> = path.iter().copied().map(usize::from).collect();
        let Some((&index, holder)) = path.split_last() else { return false };
        let window = self.depot_window(holder);
        let Some(items) = self.depot_container(holder).filter(|items| index < items.len()) else { return false };
        if !change(&mut items[index]) {
            items.remove(index);
            self.shift_depot_windows(window, index);
        }
        true
    }

    /// The items of a container of the depot.
    fn depot_container(&mut self, path: &[usize]) -> Option<&mut Vec<Item>> {
        let (root, inner) = path.split_first()?;
        let mut items = if *root == LOCKER_INBOX { &mut self.depot_inbox.items } else { &mut self.depot_boxes };
        for index in inner {
            items = &mut items.get_mut(*index)?.container.as_mut()?.items;
        }
        Some(items)
    }

    /// The first window of a container of the depot, when there is one.
    fn depot_window(&self, path: &[usize]) -> Option<u8> {
        let mut cid = self.locker_windows().into_iter().min()?;
        for index in path {
            cid = self.window_inside(cid, *index)?;
        }
        Some(cid)
    }

    /// An item left a container of the depot, and those after it moved.
    fn shift_depot_windows(&mut self, window: Option<u8>, index: usize) {
        let Some(window) = window else { return };
        let mut gone = Vec::new();
        for (cid, inside) in self.open_containers.iter_mut().filter(|(_, inside)| inside.parent_cid == Some(window)) {
            match inside.parent_index {
                Some(at) if at == index => gone.push(*cid),
                Some(at) if at > index => inside.parent_index = Some(at - 1),
                _ => {}
            }
        }
        for cid in gone {
            self.lose_window(cid);
        }
    }
}

impl GameWorld {
    pub(crate) fn handle_depot_search(&mut self, player_id: CreatureId, request: DepotSearchRequest) {
        if request == DepotSearchRequest::Open && !self.may_open_depot_search(player_id) {
            return self.handle_map_request(player_id, None);
        }
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let search = &mut player.depot_search;
        let is_open_on = |item: u16| search.item.as_ref().is_some_and(|(open, ..)| *open == item);
        let answers = match request {
            DepotSearchRequest::Open => search.available,
            DepotSearchRequest::Close => return self.close_depot_search(player_id),
            DepotSearchRequest::Item { .. } | DepotSearchRequest::OpenParent(_) => search.is_open,
            DepotSearchRequest::Retrieve { item_id, .. } => is_open_on(item_id),
        };
        if !answers || !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        self.start_action_delay(player_id, ActionDelay::Ui);
        match request {
            DepotSearchRequest::Open => self.show_depot_items(player_id),
            DepotSearchRequest::Item { item_id, tier } => self.show_depot_search(player_id, item_id, tier),
            DepotSearchRequest::Retrieve { item_id, tier, from_depot } => {
                self.retrieve_depot_search(player_id, item_id, tier, !from_depot);
            }
            DepotSearchRequest::OpenParent(position) => self.open_searched_parent(player_id, position),
            DepotSearchRequest::Close => {}
        }
    }

    /// Whether 0x92 without a body asks for the search: the client has its button in
    /// the windows of the depot. In Crystal 15.30 nothing opens the search any more,
    /// because 0x92 became a request about the map of the Cyclopedia, so this is the
    /// opening that it had until 15.25.
    fn may_open_depot_search(&self, player_id: CreatureId) -> bool {
        self.players.get(&player_id).is_some_and(|player| {
            let mut windows = player.open_containers.iter().filter(|(cid, _)| is_on_screen(**cid));
            player.depot_search.available && windows.any(|(_, window)| player.is_in_depot(window))
        })
    }

    fn close_depot_search(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        if std::mem::take(&mut player.depot_search.is_open) {
            player.depot_search.item = None;
            send_packet(self, player_id, send::send_close_depot_search);
        }
    }

    /// C++ `Player::setSpecialMenuAvailable`.
    pub(crate) fn set_depot_search_available(&mut self, player_id: CreatureId, available: bool) {
        if !available {
            self.close_depot_search(player_id);
        }
        if let Some(player) = self.players.get_mut(&player_id) {
            player.depot_search.available = available;
        }
    }

    fn show_depot_items(&mut self, player_id: CreatureId) {
        self.refresh_depot_windows(player_id);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        (player.depot_search.is_open, player.depot_search.item) = (true, None);
        let msg = player.depot_items_packet();
        self.send_raw(player_id, &msg);
    }

    fn show_depot_search(&mut self, player_id: CreatureId, item_id: u16, tier: u8) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let msg = player.depot_search_packet(item_id, tier);
        player.depot_search.item = Some((item_id, tier, msg.as_bytes().to_vec()));
        self.send_raw(player_id, &msg);
    }

    fn retrieve_depot_search(&mut self, player_id: CreatureId, item_id: u16, tier: u8, in_inbox: bool) {
        self.refresh_depot_windows(player_id);
        let mut taken = 0;
        let retrieved = self.change_carried(player_id, |player| {
            player.change_held(|player| player.retrieve_searched((item_id, tier), in_inbox, &mut taken))
        });
        self.send_depot_windows(player_id);
        for it in std::iter::repeat_n(get_item_type(item_id), taken).flatten() {
            play_move(self, Some(player_id), player_id, it, IN_BACKPACK);
        }
        match retrieved {
            Some(Err(refused)) => {
                self.send_text_message(player_id, MESSAGE_FAILURE, refused);
                self.update_depot_search(player_id);
            }
            _ => self.show_depot_search(player_id, item_id, tier),
        }
    }

    fn open_searched_parent(&mut self, player_id: CreatureId, position: Position) {
        const WINDOW: u8 = 0;
        self.refresh_depot_windows(player_id);
        let at = self.creatures.get(&player_id).map(|creature| creature.position);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let parent = player.searched_position(position).and_then(|(path, _)| player.window_along(&path, at));
        let Some(parent) = parent else {
            return self.send_text_message(player_id, MESSAGE_FAILURE, NOT_POSSIBLE);
        };
        if is_on_screen(parent) {
            return self.close_twins(player_id, parent);
        }
        let Some(window) = player.open_containers.get(&parent).cloned() else { return };
        player.place_window(WINDOW, window);
        let window = self.players.get(&player_id).and_then(|player| player.open_containers.get(&WINDOW));
        if let Some(window) = window {
            self.send_container_page(player_id, WINDOW, window);
        }
    }

    /// Handle a message whose positions may be of the search, and show there what
    /// it changed.
    pub(crate) fn with_depot_search(
        &mut self,
        mut msg: PlayerToWorldMessage,
        handle: impl FnOnce(&mut Self, PlayerToWorldMessage),
    ) {
        let Some((player_id, positions)) = searched_positions(&mut msg) else { return handle(self, msg) };
        if positions.iter().any(|position| is_searched(position)) {
            self.refresh_depot_windows(player_id);
            for position in positions {
                if !is_searched(position) {
                    continue;
                }
                match self.place_searched(player_id, *position) {
                    Some(place) => *position = place,
                    None => return self.send_text_message(player_id, MESSAGE_FAILURE, NOT_POSSIBLE),
                }
            }
        }
        handle(self, msg);
        if let Some(player) = self.players.get_mut(&player_id) {
            if player.depot_search.place.take().is_some() {
                player.settle_windows();
            }
        }
        self.update_depot_search(player_id);
    }

    /// A slot of a hidden window for an item of the search.
    pub(crate) fn place_searched(&mut self, player_id: CreatureId, asked: Position) -> Option<Position> {
        let at = self.creatures.get(&player_id).map(|creature| creature.position);
        let player = self.players.get_mut(&player_id)?;
        let (path, index) = player.searched_position(asked)?;
        let parent = player.window_along(&path, at)?;
        let mut window = player.open_containers.get(&parent)?.clone();
        window.first_index = u16::try_from(index).ok()?;
        let cid = player.add_hidden_window(window)?;
        player.depot_search.place = Some(SearchedPlace { cid, asked });
        Some(Position::in_window(cid, 0))
    }

    /// An action that waits for its time keeps the positions that the client sent.
    pub(crate) fn as_asked(&self, player_id: CreatureId, mut msg: PlayerToWorldMessage) -> PlayerToWorldMessage {
        let place = self.players.get(&player_id).and_then(|player| player.depot_search.place);
        if let Some((place, (_, positions))) = place.zip(searched_positions(&mut msg)) {
            for position in positions.into_iter().filter(|position| position.window() == Some(place.cid)) {
                *position = place.asked;
            }
        }
        msg
    }

    /// Show the search again when what it shows has changed.
    fn update_depot_search(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let Some((item_id, tier, shown)) = &player.depot_search.item else { return };
        if player.depot_search_packet(*item_id, *tier).as_bytes() != shown.as_slice() {
            let (item_id, tier) = (*item_id, *tier);
            self.show_depot_search(player_id, item_id, tier);
        }
    }
}

impl Player {
    /// What a position of the search points at.
    fn searched_position(&self, position: Position) -> Option<(Path, usize)> {
        let (item_id, tier, _) = self.depot_search.item.as_ref().filter(|_| is_searched(&position))?;
        self.searched_item(position.y == IN_INBOX, *item_id, *tier, position.z.into())
    }
}

pub(crate) fn is_searched(position: &Position) -> bool {
    position.x == 0xFFFF && matches!(position.y, IN_DEPOT | IN_INBOX)
}

/// Who acts, and the positions of the things they act on.
fn searched_positions(msg: &mut PlayerToWorldMessage) -> Option<(CreatureId, Vec<&mut Position>)> {
    use PlayerToWorldMessage as M;
    match msg {
        M::UseItem { player_id, pos, .. } | M::LookAt { player_id, pos } => Some((*player_id, vec![pos])),
        M::UseItemEx { player_id, from_pos, to_pos, .. } => Some((*player_id, vec![from_pos, to_pos])),
        M::UseWithCreature { player_id, from_pos, .. } | M::MoveObject { player_id, from_pos, .. } => {
            Some((*player_id, vec![from_pos]))
        }
        // Its position is read later.
        M::StashAction { player_id, .. } => Some((*player_id, Vec::new())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::game::WorldToPlayerMessage;
    use crate::items::container::{Container, ContainerId};
    use crate::items::item_type::{use_item_types, ItemType};
    use tokio::sync::mpsc::UnboundedReceiver;

    const PLAYER: CreatureId = 1;
    const GEM: u16 = 64_101;
    const SWORD: u16 = 64_102;
    const BAG: u16 = 64_103;
    const LOCKER: u16 = 3497;
    const HERE: Position = Position::new(100, 100, 7);

    fn bag(items: Vec<Item>) -> Item {
        let mut bag = Item::from_type(BAG, 1);
        bag.container = Some(Box::new(Container { items, ..Container::new(BAG.into(), 20) }));
        bag
    }

    fn sword(tier: u8) -> Item {
        Item { tier, ..Item::from_type(SWORD, 1) }
    }

    /// Two boxes, one of them with bags in bags, the inbox and the stash.
    fn world() -> (GameWorld, UnboundedReceiver<WorldToPlayerMessage>) {
        let mut gem = ItemType { id: GEM, weight: 1, ware_id: GEM, ..ItemType::default() };
        gem.flags.stackable = true;
        let sword_type = ItemType { id: SWORD, weight: 1, upgrade_classification: 4, ..ItemType::default() };
        let container = |id| {
            let mut it = ItemType { id, max_items: 20, ..ItemType::default() };
            it.flags.container = true;
            it
        };
        let types = [gem, sword_type, container(BAG), container(LOCKER), container(3502), container(Player::DEPOT_INBOX_ITEM_ID)];
        use_item_types(types.into_iter().chain([22797, 22798].map(container)).map(|mut it| {
            (it.flags.moveable, it.flags.pickupable) = (true, ![LOCKER, 3502, 22797, 22798].contains(&it.id));
            it
        }));
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut tile = crate::world::tile::Tile::new(HERE);
        tile.ground = Some(1);
        world.map.write().set_tile(tile);
        let mut creature = Creature::new(PLAYER, "P".into(), CreatureType::Player);
        creature.position = HERE;
        world.add_creature(creature);
        let mut player = Player::new(PLAYER, PLAYER);
        player.capacity = 1_000_000;
        player.inventory[3] = Some(bag(Vec::new()));
        player.depot_boxes = Vec::new();
        let inner = bag(vec![Item::from_type(GEM, 3), sword(1)]);
        player.fill_depot_box(1, vec![sword(0), bag(vec![inner, Item::from_type(GEM, 2)]), Item::from_type(GEM, 1)]);
        player.fill_depot_box(2, vec![Item::from_type(GEM, 4)]);
        player.depot_inbox.items = vec![Item::from_type(GEM, 50)];
        player.stash_items.insert(GEM, 70_000);
        player.depot_search.available = true;
        world.players.insert(PLAYER, player);
        let (sender, screen) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(PLAYER, sender);
        (world, screen)
    }

    fn ask(world: &mut GameWorld, request: DepotSearchRequest) {
        world.players.get_mut(&PLAYER).unwrap().next_delayed_action_ms = Default::default();
        world.handle_message(PlayerToWorldMessage::DepotSearch { player_id: PLAYER, request });
    }

    /// The packets of the search that were sent, and the texts.
    fn seen(screen: &mut UnboundedReceiver<WorldToPlayerMessage>) -> (Vec<Vec<u8>>, Vec<String>) {
        let (mut packets, mut texts) = (Vec::new(), Vec::new());
        while let Ok(message) = screen.try_recv() {
            match message {
                WorldToPlayerMessage::RawMessage { data } if matches!(data[0], 0x94 | 0x99 | 0x9A) => packets.push(data.to_vec()),
                WorldToPlayerMessage::TextMessage { text, .. } => texts.push(text.to_string()),
                _ => {}
            }
        }
        (packets, texts)
    }

    fn open_search(world: &mut GameWorld, item_id: u16, tier: u8) {
        world.open_depot_locker(PLAYER, 5, HERE);
        ask(world, DepotSearchRequest::Open);
        ask(world, DepotSearchRequest::Item { item_id, tier });
    }

    fn drag(world: &mut GameWorld, from_pos: Position, item_id: u16, count: u8) {
        world.tick_count += 100;
        world.handle_message(PlayerToWorldMessage::MoveObject {
            player_id: PLAYER,
            from_pos,
            from_sprite: item_id,
            from_stack: from_pos.z,
            to_pos: IN_BACKPACK,
            to_sprite: 0,
            to_stack: 0,
            count,
        });
    }

    /// Gems in the depot, in the inbox and with the player.
    fn gems(world: &GameWorld) -> [u32; 3] {
        let player = &world.players[&PLAYER];
        let count = |in_inbox| {
            let mut count = 0;
            player.visit_depot(in_inbox, |_, _, item| {
                count += if item.type_id == GEM { units(item) } else { 0 };
                true
            });
            count
        };
        [count(false), count(true), player.carried_item_count(GEM)]
    }

    const fn found(number: u8) -> Position {
        Position::new(0xFFFF, IN_DEPOT, number)
    }

    #[test]
    fn it_opens_in_a_depot_window_and_counts_everything() {
        let (mut world, mut screen) = world();
        ask(&mut world, DepotSearchRequest::Open);
        ask(&mut world, DepotSearchRequest::Item { item_id: GEM, tier: 0 });
        assert_eq!(seen(&mut screen).0, Vec::<Vec<u8>>::new(), "no window of the depot");

        world.open_depot_locker(PLAYER, 0, HERE);
        ask(&mut world, DepotSearchRequest::Open);
        let entry = |id: u16, tier: Option<u8>, count: u16| {
            [&id.to_le_bytes()[..], tier.as_slice(), &count.to_le_bytes()].concat()
        };
        let list = [
            vec![0x94, 6, 0],
            entry(22797, None, 1),
            entry(22798, None, 1),
            entry(GEM, None, u16::MAX),
            entry(SWORD, Some(0), 1),
            entry(SWORD, Some(1), 1),
            entry(BAG, None, 2),
        ];
        assert_eq!(seen(&mut screen).0, [list.concat()]);

        world.set_depot_search_available(PLAYER, false);
        assert_eq!(seen(&mut screen).0, [[0x9A]]);
        ask(&mut world, DepotSearchRequest::Close);
        ask(&mut world, DepotSearchRequest::Item { item_id: GEM, tier: 0 });
        assert_eq!(seen(&mut screen).0, Vec::<Vec<u8>>::new());
    }

    #[test]
    fn what_is_found_can_be_moved_from_there() {
        // The 3 of the bag in the bag come first, then what is after each bag.
        for (number, count) in [(0, 3), (1, 2), (2, 1), (3, 4)] {
            for closed in [false, true] {
                let (mut world, mut screen) = world();
                open_search(&mut world, GEM, 0);
                if closed {
                    world.close_window(PLAYER, 5);
                }
                seen(&mut screen);
                drag(&mut world, found(number), GEM, 100);
                assert_eq!(gems(&world), [10 - count, 50, count], "number {number}");
                let (packets, texts) = seen(&mut screen);
                assert_eq!((packets.len(), packets[0][0], texts.len()), (1, 0x99, 0));
                assert_eq!(world.players[&PLAYER].open_containers.len(), usize::from(!closed));
            }
        }
        let (mut world, mut screen) = world();
        open_search(&mut world, GEM, 0);
        drag(&mut world, Position::new(0xFFFF, IN_INBOX, 0), GEM, 20);
        assert_eq!(gems(&world), [10, 30, 20]);
        seen(&mut screen);
        drag(&mut world, found(4), GEM, 1);
        assert_eq!(seen(&mut screen), (Vec::new(), vec![NOT_POSSIBLE.to_string()]));
    }

    #[test]
    fn a_move_that_waits_still_finds_the_item() {
        let (mut world, _screen) = world();
        open_search(&mut world, GEM, 0);
        world.players.get_mut(&PLAYER).unwrap().next_action_time = world.tick_count + 103;
        drag(&mut world, found(0), GEM, 100);
        assert_eq!(gems(&world), [10, 50, 0]);
        world.tick_count += 10;
        crate::game::use_target::run_delayed(&mut world);
        assert_eq!(gems(&world), [7, 50, 3]);
    }

    #[test]
    fn all_of_them_are_retrieved() {
        let (mut world, mut screen) = world();
        open_search(&mut world, GEM, 0);
        // The bag of the first box, that moves up when the sword leaves.
        let path = [LOCKER_CHEST, 0, 1];
        let player = world.players.get_mut(&PLAYER).unwrap();
        let window = player.window_along(&path, None).unwrap();
        let window = player.open_containers[&window].clone();
        player.place_window(7, window);
        ask(&mut world, DepotSearchRequest::Retrieve { item_id: GEM, tier: 0, from_depot: true });
        assert_eq!(gems(&world), [0, 50, 10]);
        ask(&mut world, DepotSearchRequest::Item { item_id: SWORD, tier: 0 });
        ask(&mut world, DepotSearchRequest::Retrieve { item_id: SWORD, tier: 0, from_depot: true });
        let window = &world.players[&PLAYER].open_containers[&7];
        assert_eq!((window.parent_index, window.items.len()), (Some(0), 1));
        ask(&mut world, DepotSearchRequest::Item { item_id: GEM, tier: 0 });
        ask(&mut world, DepotSearchRequest::Retrieve { item_id: GEM, tier: 0, from_depot: false });
        assert_eq!(gems(&world), [0, 0, 60]);
        assert_eq!(seen(&mut screen).1, Vec::<String>::new());

        // What is too heavy stays.
        world.players.get_mut(&PLAYER).unwrap().depot_inbox.items = vec![Item::from_type(GEM, 9)];
        world.players.get_mut(&PLAYER).unwrap().capacity = 0;
        ask(&mut world, DepotSearchRequest::Retrieve { item_id: GEM, tier: 0, from_depot: false });
        assert_eq!(gems(&world), [0, 9, 60]);
        assert_eq!(seen(&mut screen).1, ["This object is too heavy for you to carry."]);
    }

    #[test]
    fn what_is_open_inside_a_retrieved_container_closes_with_it() {
        let (mut world, _screen) = world();
        // Another kind of bag inside, that the search does not take by itself.
        let mut inner = Item::from_type(Player::DEPOT_INBOX_ITEM_ID, 1);
        inner.container = Some(Box::new(Container { items: vec![sword(0)], ..Container::new(inner.type_id.into(), 20) }));
        let player = world.players.get_mut(&PLAYER).unwrap();
        player.depot_boxes = Vec::new();
        player.fill_depot_box(1, vec![bag(vec![inner])]);
        open_search(&mut world, BAG, 0);
        let player = world.players.get_mut(&PLAYER).unwrap();
        for (cid, path) in [(7, &[LOCKER_CHEST, 0, 0][..]), (8, &[LOCKER_CHEST, 0, 0, 0])] {
            let window = player.window_along(path, None).unwrap();
            let window = player.open_containers[&window].clone();
            player.place_window(cid, window);
        }
        ask(&mut world, DepotSearchRequest::Retrieve { item_id: BAG, tier: 0, from_depot: true });
        assert_eq!(world.players[&PLAYER].carried_item_count(SWORD), 1);
        drag(&mut world, Position::in_window(8, 0), SWORD, 1);
        assert_eq!(world.players[&PLAYER].carried_item_count(SWORD), 1, "the sword is not a copy");
        assert_eq!(world.players[&PLAYER].open_containers.keys().collect::<Vec<_>>(), [&5]);
    }

    #[test]
    fn a_bag_of_the_search_opens_over_a_window_with_another_inside() {
        let (mut world, _screen) = world();
        let player = world.players.get_mut(&PLAYER).unwrap();
        player.inventory[3] = Some(bag(vec![bag(vec![Item::from_type(GEM, 9)])]));
        open_search(&mut world, BAG, 0);
        // The box that the bag is in is open.
        let player = world.players.get_mut(&PLAYER).unwrap();
        let window = player.window_along(&[LOCKER_CHEST, 0], None).unwrap();
        let window = player.open_containers[&window].clone();
        player.place_window(6, window);
        let open = |world: &mut GameWorld, pos: Position, index: u8| {
            world.tick_count += 100;
            world.handle_message(PlayerToWorldMessage::UseItem { player_id: PLAYER, pos, sprite_id: BAG, stack_pos: pos.z, index });
        };
        open(&mut world, Position::new(0xFFFF, 3, 0), 0);
        open(&mut world, Position::in_window(0, 0), 1);
        open(&mut world, found(0), 0);
        let player = &world.players[&PLAYER];
        let sizes = [0, 1].map(|cid| player.open_containers[&cid].items.len());
        assert_eq!(sizes, [2, 1]);
        assert_eq!(player.root_window(ContainerId(1)).unwrap().inventory_slot, Some(3));
        assert_eq!(gems(&world), [10, 50, 9]);
        world.tick_count += 100;
        crate::game::item_system::handle_throw_item(&mut world, PLAYER, Position::in_window(1, 0), GEM, 0, None, HERE, 9);
        assert_eq!(gems(&world), [10, 50, 0]);
    }

    #[test]
    fn the_container_of_an_item_opens_and_closes() {
        let (mut world, _screen) = world();
        open_search(&mut world, GEM, 0);
        ask(&mut world, DepotSearchRequest::OpenParent(found(0)));
        let window = |world: &GameWorld| world.players[&PLAYER].open_containers.get(&0).map(|window| window.items.len());
        assert_eq!(window(&world), Some(2));
        // The item leaves it, from the window or from the search.
        drag(&mut world, Position::in_window(0, 0), GEM, 1);
        assert_eq!(gems(&world), [9, 50, 1]);
        drag(&mut world, found(0), GEM, 2);
        assert_eq!((gems(&world), window(&world)), ([7, 50, 3], Some(1)));
        ask(&mut world, DepotSearchRequest::OpenParent(found(0)));
        assert_eq!(window(&world), Some(2), "the outer bag takes its place");
        ask(&mut world, DepotSearchRequest::OpenParent(found(0)));
        assert_eq!((window(&world), world.players[&PLAYER].open_containers.len()), (None, 1));
    }
}
