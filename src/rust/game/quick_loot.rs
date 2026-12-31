//! Quick loot, loot containers and auto loot.
//! C++ `Game::playerQuickLoot`, `Game::internalCollectManagedItems` and
//! `Player::refreshManagedContainer`.
//!
//! The containers chosen for each category are marked on the item itself: bit
//! `category` of `QuickLootContainer` (loot) or `ObtainContainer` (obtained).

use crate::creatures::player::Player;
use crate::enums::item::{ItemAttribute, ObjectCategory};
use crate::game::analyzers;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::ground_containers::{can_open_corpse, corpse_owner, refresh_windows};
use crate::game::item_move::play_move;
use crate::game::stance_system::send_packet;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::server::protocol::protocolgame::send::{self, ContainerMark};
use crate::utils::definitions::{CreatureId, Position};

const ITEM_GOLD_POUCH: u16 = 23_721;
pub(crate) const BACKPACK_SLOT: u16 = 3;
const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_GAME_HIGHLIGHT: u8 = 20;
const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_STATUS: u8 = 30;
const MAX_CORPSES: usize = 30;
const FILTER_ACCEPTED: u8 = 1;
const NOT_POSSIBLE: &str = "Sorry, not possible.";

/// What the player chose in the quick loot dialog.
#[derive(Debug, Clone, Default)]
pub struct QuickLootSettings {
    /// 0 skips the listed items, 1 takes only them.
    pub filter: u8,
    pub listed: Vec<u16>,
    /// When the last "too heavy" or "full" warning went out (unix ms).
    last_notice_ms: u64,
}

impl QuickLootSettings {
    fn wants(&self, item_id: u16) -> bool {
        self.listed.contains(&item_id) == (self.filter == FILTER_ACCEPTED)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Collected {
    All,
    TooHeavy,
    NoRoom,
    NotPossible,
}

/// The container and those inside of it, each one before what it holds (C++
/// `ContainerIterator`).
fn inner_containers(item: &Item) -> Vec<Vec<u16>> {
    let mut found = Vec::new();
    let mut pending = vec![(Vec::new(), item)];
    while let Some((path, item)) = pending.pop() {
        let Some(container) = &item.container else {
            continue;
        };
        for (index, inner) in container.items.iter().enumerate().rev() {
            if inner.container.is_some() {
                let mut inner_path: Vec<u16> = path.clone();
                inner_path.push(index as u16);
                pending.push((inner_path, inner));
            }
        }
        found.push(path);
    }
    found
}

/// Put what fits of `item` in a container; what is left stays in `item.count`.
fn fill(container: &mut Item, item: &mut Item) -> bool {
    let Some(container) = container.ensure_container() else {
        return false;
    };
    if item.is_stackable() {
        for other in &mut container.items {
            if other.can_stack_with(item) && other.merge_stacks(item) > 0 && item.count == 0 {
                return true;
            }
        }
    }
    if container.is_full() {
        return false;
    }
    // Containers go last: the open windows find theirs by its order.
    let index = if item.container.is_some() { container.items.len() } else { 0 };
    container.items.insert(index, item.clone());
    true
}

impl GameWorld {
    /// The worn backpack takes what has no container of its own, unless there is
    /// one for that already (C++ `Player::setMainBackpackUnassigned`).
    pub(crate) fn keep_loot_in_main_backpack(&mut self, id: CreatureId) {
        let Some(player) = self.players.get_mut(&id) else { return };
        let slot = usize::from(BACKPACK_SLOT);
        if player.inventory[slot].as_ref().is_none_or(|item| item.container.is_none()) {
            return;
        }
        let default = ObjectCategory::Default as u8;
        let missing = [true, false].map(|is_loot| (is_loot, player.marked_container(default, is_loot).is_none()));
        if !missing.iter().any(|(_, missing)| *missing) {
            return;
        }
        for (is_loot, _) in missing.into_iter().filter(|(_, missing)| *missing) {
            player.set_managed_container(default, Some(&[BACKPACK_SLOT]), is_loot);
        }
        let item = player.inventory[slot].clone();
        let (fallback, containers) = (player.quickloot_fallback != 0, player.managed_containers());
        self.send_to_player(id, WorldToPlayerMessage::InventoryUpdate { slot: slot as u8, item });
        send_packet(self, id, |msg| send::send_loot_containers(msg, fallback, &containers));
    }
}

impl Player {
    fn managed_attribute(is_loot: bool) -> ItemAttribute {
        if is_loot { ItemAttribute::QuickLootContainer } else { ItemAttribute::ObtainContainer }
    }

    /// Held containers with their path, the inventory slots first.
    fn held_containers(&self) -> Vec<(Vec<u16>, &Item)> {
        let mut found = Vec::new();
        for (slot, item) in self.inventory.iter().enumerate() {
            let Some(item) = item else { continue };
            for inner in inner_containers(item) {
                let path: Vec<u16> = std::iter::once(slot as u16).chain(inner).collect();
                if let Some(item) = self.item_at(&path) {
                    found.push((path, item));
                }
            }
        }
        found
    }

    /// C++ `Container::getSpecialCategory` of a container that the player holds.
    pub fn container_mark(&self, item: &Item) -> ContainerMark {
        let Some(content) = &item.container else { return ContainerMark::None };
        let bits = |is_loot| item.get_attribute_int(Self::managed_attribute(is_loot)).unwrap_or(0) as u32;
        let (loot, obtain) = (bits(true), bits(false));
        if item.is_quiver() {
            let usable = |item: &&Item| {
                get_item_type(item.type_id).is_some_and(|kind| self.level >= u32::from(kind.min_req_level))
            };
            let ammunition = content.items.iter().filter(usable).map(|item| u32::from(item.count.max(1))).sum();
            return ContainerMark::Quiver { loot, ammunition, obtain };
        }
        if loot | obtain == 0 { ContainerMark::None } else { ContainerMark::Manager { loot, obtain } }
    }

    fn marked_container(&self, category: u8, is_loot: bool) -> Option<(Vec<u16>, u16)> {
        let attribute = Self::managed_attribute(is_loot);
        self.held_containers().into_iter().find_map(|(path, item)| {
            let flags = item.get_attribute_int(attribute).unwrap_or(0);
            (flags & (1 << category) != 0).then_some((path, item.type_id))
        })
    }

    /// C++ `Player::getManagedContainer`.
    fn managed_container(&self, category: u8, is_loot: bool) -> Option<(Vec<u16>, u16)> {
        let default = ObjectCategory::Default as u8;
        let category = if self.is_premium() { category } else { default };
        self.marked_container(category, is_loot).or_else(|| self.marked_container(default, is_loot))
    }

    /// Move the mark of a category to the container at `path`, or clear it.
    fn set_managed_container(&mut self, category: u8, path: Option<&[u16]>, is_loot: bool) {
        let attribute = Self::managed_attribute(is_loot);
        let bit = 1i64 << category;
        self.store_open_windows();
        if let Some((old, _)) = self.marked_container(category, is_loot) {
            self.change_item_at(&old, |item| {
                let flags = item.get_attribute_int(attribute).unwrap_or(0) & !bit;
                if flags == 0 {
                    item.remove_attribute(attribute);
                } else {
                    item.set_attribute_int(attribute, flags);
                }
            });
        }
        if let Some(path) = path {
            self.change_item_at(path, |item| {
                let flags = item.get_attribute_int(attribute).unwrap_or(0) | bit;
                item.set_attribute_int(attribute, flags);
            });
        }
        self.reload_open_windows();
    }

    /// Categories in use: (category, loot container, obtain container).
    pub fn managed_containers(&self) -> Vec<(u8, u16, u16)> {
        let id = |category, is_loot| self.marked_container(category, is_loot).map_or(0, |(_, id)| id);
        (0..=31u8)
            .map(|category| (category, id(category, true), id(category, false)))
            .filter(|(_, loot, obtain)| *loot != 0 || *obtain != 0)
            .collect()
    }

    /// Take `item` into the container of its category. `item.count` keeps what
    /// did not fit. The windows have to be stored already.
    pub(crate) fn collect(&mut self, item: &mut Item, is_loot: bool) -> Collected {
        let worth = u64::from(item.get_worth());
        if worth > 0 && crate::config::get_boolean("autoBank") {
            self.balance = self.balance.saturating_add(worth);
            item.count = 0;
            return Collected::All;
        }
        if is_loot && !self.quick_loot.listed.is_empty() && !self.quick_loot.wants(item.type_id) {
            return Collected::NotPossible;
        }

        let backpack = || self.item_at(&[BACKPACK_SLOT]).filter(|item| item.container.is_some());
        let mut fallback = self.quickloot_fallback != 0 && backpack().is_some();
        let has_backpack = backpack().is_some();
        let path = match self.managed_container(category_of(item) as u8, is_loot) {
            Some((path, _)) => path,
            None if has_backpack && (fallback || !is_loot) => {
                fallback = false;
                if is_loot {
                    self.set_managed_container(ObjectCategory::Default as u8, Some(&[BACKPACK_SLOT]), true);
                }
                vec![BACKPACK_SLOT]
            }
            None => return Collected::NotPossible,
        };
        if i64::from(item.total_weight()) > i64::from(self.get_free_capacity()) {
            return Collected::TooHeavy;
        }
        let mut roots = vec![path];
        if fallback {
            roots.push(vec![BACKPACK_SLOT]);
        }
        for root in roots {
            let inner = self.item_at(&root).map(inner_containers).unwrap_or_default();
            for inner in inner {
                let path: Vec<u16> = root.iter().copied().chain(inner).collect();
                let mut done = false;
                self.change_item_at(&path, |container| done = fill(container, item));
                if done {
                    return Collected::All;
                }
            }
        }
        Collected::NoRoom
    }
}

/// C++ `Game::getObjectCategory`.
pub fn category_of(item: &Item) -> ObjectCategory {
    if item.get_worth() != 0 {
        return ObjectCategory::Gold;
    }
    get_item_type(item.type_id).map_or(ObjectCategory::Default, |kind| kind.object_category())
}

fn category_name(category: ObjectCategory) -> &'static str {
    use ObjectCategory as C;
    match category {
        C::None => "",
        C::Armors => "Armors",
        C::Necklaces => "Amulets",
        C::Boots => "Boots",
        C::Containers => "Containers",
        C::Decoration => "Decoration",
        C::Food => "Food",
        C::Helmets => "Helmets",
        C::Legs => "Legs",
        C::Others => "Others",
        C::Potions => "Potions",
        C::Rings => "Rings",
        C::Runes => "Runes",
        C::Shields => "Shields",
        C::Tools => "Tools",
        C::Valuables => "Valuables",
        C::Ammo => "Weapons: Ammunition",
        C::Axes => "Weapons: Axes",
        C::Clubs => "Weapons: Clubs",
        C::DistanceWeapons => "Weapons: Distance",
        C::Swords => "Weapons: Swords",
        C::Wands => "Weapons: Wands",
        C::PremiumScrolls => "Premium Scrolls",
        C::TibiaCoins => "Tibia Coins",
        C::CreatureProducts => "Creature Products",
        C::Quivers => "Quiver",
        C::Fists => "Weapons: Fists",
        C::Gold => "Gold",
        C::Default => "Unassigned Loot",
    }
}

/// What came out of one corpse.
#[derive(Debug, Default)]
struct Haul {
    gold: u32,
    items: u32,
    missed_gold: bool,
    missed_item: bool,
    too_heavy: bool,
    full: Option<ObjectCategory>,
    /// For the loot analyzer.
    looted: Vec<Item>,
}

/// Take the wanted items, the ones inside bags too. A bag comes after what it holds.
fn take_loot(player: &mut Player, items: &mut Vec<Item>, haul: &mut Haul) {
    let mut index = 0;
    while index < items.len() {
        if let Some(container) = items[index].container.as_mut() {
            take_loot(player, &mut container.items, haul);
        }
        let worth = items[index].get_worth();
        if !player.quick_loot.wants(items[index].type_id) {
            haul.missed_gold |= worth != 0;
            haul.missed_item |= worth == 0;
            index += 1;
            continue;
        }
        let mut item = items[index].clone();
        let before = item.count;
        let result = player.collect(&mut item, true);
        let taken_all = result == Collected::All;
        match result {
            Collected::TooHeavy => haul.too_heavy = true,
            Collected::NoRoom => haul.full = Some(category_of(&item)),
            _ => {}
        }
        if worth != 0 {
            haul.missed_gold |= !taken_all;
            haul.gold += if taken_all { worth } else { worth - item.get_worth() };
        } else {
            haul.missed_item |= !taken_all;
            haul.items += u32::from(taken_all || item.count != before);
        }
        if taken_all {
            haul.looted.push(items.remove(index));
        } else {
            if item.count != before {
                let mut part = item.clone();
                part.count = before - item.count;
                haul.looted.push(part);
            }
            items[index] = item;
            index += 1;
        }
    }
}

fn haul_message(haul: &Haul) -> String {
    let Haul { gold, items, missed_gold, missed_item, .. } = *haul;
    let all_gold = gold != 0 && !missed_gold;
    let all_items = items != 0 && !missed_item;
    let text = if all_gold {
        let rest = if all_items {
            " and all dropped items"
        } else if items != 0 {
            ", but you only looted some of the items"
        } else if missed_item {
            " but none of the dropped items"
        } else {
            return format!("You looted {gold} gold.");
        };
        format!("You looted the complete {gold} gold{rest}")
    } else if all_items {
        let what = if items == 1 {
            "1 item"
        } else if gold != 0 || missed_gold {
            "all of the dropped items"
        } else {
            "all items"
        };
        let rest = if gold != 0 {
            format!(", but you only looted {gold} of the dropped gold")
        } else if missed_gold {
            " but none of the dropped gold".to_string()
        } else {
            String::new()
        };
        format!("You looted {what}{rest}")
    } else if gold != 0 {
        let rest = if items != 0 {
            " and some of the dropped items"
        } else if missed_item {
            " but none of the dropped items"
        } else {
            ""
        };
        format!("You only looted {gold} of the dropped gold{rest}")
    } else if items != 0 {
        let rest = if missed_gold { " but none of the dropped gold" } else { "" };
        format!("You looted some of the dropped items{rest}")
    } else if missed_gold {
        let rest = if missed_item { " and none of the items" } else { "" };
        format!("You looted none of the dropped gold{rest}")
    } else if missed_item {
        "You looted none of the dropped items".to_string()
    } else {
        "No loot".to_string()
    };
    text + "."
}

fn is_marked(item: &Item) -> bool {
    item.unique_id != 0 || item.action_id != 0
}

/// Index on the tile of the container the client pointed at.
fn container_on_tile(world: &GameWorld, position: Position, item_id: u16) -> Option<usize> {
    let map = world.map.read();
    let tile = map.get_tile(&position)?;
    let is_wanted = |id: u16| {
        (item_id == 0 || id == item_id) && get_item_type(id).is_some_and(|kind| kind.is_container())
    };
    tile.items.iter().position(|entry| is_wanted(entry.type_id))
}

fn holds_wanted(player: &Player, items: &[Item]) -> bool {
    items.iter().any(|item| {
        let inside = item.container.as_ref().is_some_and(|content| holds_wanted(player, &content.items));
        inside || player.quick_loot.wants(item.type_id)
    })
}

/// Loot one container of a tile (C++ `playerQuickLootCorpse`).
fn loot_corpse(world: &mut GameWorld, player_id: CreatureId, position: Position, index: usize) {
    let slot = world.map.write().ensure_slot(&position, index);
    let mut haul = Haul::default();
    let item = world.map.read().ground_items.get(&position, slot).cloned();
    let Some(mut corpse) = item else {
        return;
    };
    let (Some(player), Some(container)) = (world.players.get_mut(&player_id), corpse.container.as_mut())
    else {
        return;
    };
    player.store_open_windows();
    take_loot(player, &mut container.items, &mut haul);
    player.reload_open_windows();
    // It stops to shine once nothing in it is for this player.
    let left = corpse.container.as_mut();
    if let Some(left) = left.filter(|left| !holds_wanted(player, &left.items)) {
        left.loot_seen = true;
    }
    let before = world.tile_look(position);
    if let Some(item) = world.map.write().ground_items.get_mut(&position, slot) {
        *item = corpse;
    }
    world.show_tile_changes(position, &before);

    if !haul.looted.is_empty() {
        world.refresh_held_windows(player_id);
        crate::game::game::send_stats_update(world, player_id);
        refresh_windows(world, position);
        for item in &haul.looted {
            analyzers::looted(world, player_id, item);
            if let Some(it) = get_item_type(item.type_id) {
                let backpack = Position::new(0xFFFF, BACKPACK_SLOT, 0);
                play_move(world, Some(player_id), player_id, it, backpack);
            }
        }
    }
    world.send_text_message(player_id, MESSAGE_STATUS, &haul_message(&haul));
    if haul.too_heavy {
        let text = "Attention! The loot you are trying to pick up is too heavy for you to carry.";
        send_notice(world, player_id, text);
    } else if let Some(category) = haul.full {
        let name = category_name(category);
        let text = format!("Attention! The container assigned to category {name} is full.");
        send_notice(world, player_id, &text);
    }
}

/// In red only when the last one was more than 15 seconds ago.
fn send_notice(world: &mut GameWorld, player_id: CreatureId, text: &str) {
    let now = crate::game::death::now_ms();
    let Some(player) = world.players.get_mut(&player_id) else {
        return;
    };
    let last = std::mem::replace(&mut player.quick_loot.last_notice_ms, now);
    let kind = if last + 15_000 < now { MESSAGE_GAME_HIGHLIGHT } else { MESSAGE_EVENT_ADVANCE };
    world.send_text_message(player_id, kind, text);
}

fn loot_around(world: &mut GameWorld, player_id: CreatureId, center: Position) {
    let mut looted = 0;
    let mut refused = false;
    'tiles: for dx in -1i32..=1 {
        for dy in -1i32..=1 {
            let (Ok(x), Ok(y)) =
                (u16::try_from(i32::from(center.x) + dx), u16::try_from(i32::from(center.y) + dy))
            else {
                continue;
            };
            let position = Position { x, y, z: center.z };
            let corpses: Vec<(usize, u32)> = {
                let map = world.map.read();
                let Some(tile) = map.get_tile(&position) else {
                    continue;
                };
                let entries = tile.items.iter().enumerate().rev();
                entries
                    .map(|(index, entry)| (index, map.full_item(&position, entry)))
                    .filter(|(_, item)| item.is_corpse() && item.container.is_some() && !is_marked(item))
                    .map(|(index, item)| (index, corpse_owner(&item)))
                    .collect()
            };
            for (index, owner) in corpses {
                if !can_open_corpse(world, player_id, owner) {
                    refused = true;
                    continue;
                }
                loot_corpse(world, player_id, position, index);
                looted += 1;
                if looted >= MAX_CORPSES {
                    break 'tiles;
                }
            }
        }
    }
    if refused {
        world.send_text_message(player_id, MESSAGE_FAILURE, NOT_POSSIBLE);
    }
    if looted > 1 {
        let text = format!("You looted {looted} corpses.");
        world.send_text_message(player_id, 31, &text);
    }
}

/// One item of an open corpse window (C++ `handleDirectLoot`).
fn loot_from_window(world: &mut GameWorld, player_id: CreatureId, cid: u8, index: usize, item_id: u16) -> bool {
    let Some((position, slot, path)) = window_on_ground(world, player_id, cid) else {
        return false;
    };
    let item = world.map.read().ground_items.get(&position, slot).cloned();
    let Some(mut root) = item else {
        return false;
    };
    if is_marked(&root) || !can_open_corpse(world, player_id, corpse_owner(&root)) {
        return false;
    }
    let mut container = root.container.as_mut();
    for inner in path {
        container = container.and_then(|c| c.items.get_mut(inner)).and_then(|item| item.container.as_mut());
    }
    let Some(items) = container.map(|c| &mut c.items) else {
        return false;
    };
    let Some(item) = items.get_mut(index).filter(|item| item.type_id == item_id) else {
        return false;
    };
    let Some(player) = world.players.get_mut(&player_id) else {
        return false;
    };

    let whole = item.clone();
    let worth = item.get_worth();
    let category = category_name(category_of(item));
    player.store_open_windows();
    let result = player.collect(item, true);
    player.reload_open_windows();
    if result == Collected::All {
        items.remove(index);
    }
    let before = world.tile_look(position);
    if let Some(ground) = world.map.write().ground_items.get_mut(&position, slot) {
        *ground = root;
    }
    world.show_tile_changes(position, &before);
    world.refresh_held_windows(player_id);
    crate::game::game::send_stats_update(world, player_id);
    refresh_windows(world, position);

    let what = if worth != 0 { format!("{worth} gold.") } else { "1 item.".to_string() };
    let text = match result {
        Collected::All => {
            analyzers::looted(world, player_id, &whole);
            format!("You looted {what}")
        }
        Collected::TooHeavy => {
            "Attention! The loot you are trying to pick up is too heavy.".to_string()
        }
        Collected::NoRoom => format!("Attention! The container for {category} is full."),
        Collected::NotPossible => format!("You could not loot {what}"),
    };
    send_notice(world, player_id, &text);
    true
}

/// The ground item an open window comes from, and the way inside it.
fn window_on_ground(world: &GameWorld, player_id: CreatureId, cid: u8) -> Option<(Position, u8, Vec<usize>)> {
    let windows = &world.players.get(&player_id)?.open_containers;
    let mut window = windows.get(&cid)?;
    let mut path = Vec::new();
    while let (Some(parent), Some(index)) = (window.parent_cid, window.parent_index) {
        path.push(index);
        window = windows.get(&parent)?;
        if path.len() > windows.len() {
            return None;
        }
    }
    path.reverse();
    Some((window.position?, window.ground_slot, path))
}

/// 0x8F. `loot_all` takes from every corpse around `position`, or around the
/// player when there is none.
pub fn quick_loot(
    world: &mut GameWorld,
    player_id: CreatureId,
    position: Option<Position>,
    item_id: u16,
    stack_pos: u8,
    loot_all: bool,
) {
    let Some(here) = world.creatures.get(&player_id).map(|creature| creature.position) else {
        return;
    };
    let position = position.unwrap_or(here);
    let fail = |world: &GameWorld, text: &str| world.send_text_message(player_id, MESSAGE_FAILURE, text);
    if world.players.get(&player_id).is_none_or(|player| !player.is_premium()) {
        fail(world, "You need a premium account.");
        return;
    }
    if position.x == 0xFFFF {
        let from_window = position.y & 0x40 != 0
            && position.window().is_some_and(|cid| loot_from_window(world, player_id, cid, stack_pos.into(), item_id));
        if !from_window {
            fail(world, NOT_POSSIBLE);
        }
        return;
    }
    let near = here.z == position.z
        && here.x.abs_diff(position.x) <= 1
        && here.y.abs_diff(position.y) <= 1;
    if !near {
        fail(world, "There is no way.");
        return;
    }
    if loot_all {
        loot_around(world, player_id, position);
        return;
    }
    let corpse = container_on_tile(world, position, item_id);
    let item = corpse.and_then(|index| {
        let map = world.map.read();
        map.get_tile(&position)?.items.get(index).map(|entry| map.full_item(&position, entry))
    });
    match (corpse, item) {
        (Some(index), Some(item))
            if !is_marked(&item) && can_open_corpse(world, player_id, corpse_owner(&item)) =>
        {
            loot_corpse(world, player_id, position, index);
        }
        _ => fail(world, NOT_POSSIBLE),
    }
}

/// C++ `Player::checkAutoLoot`: the player's `features.autoloot` is 1 (all but
/// bosses) or 2.
fn auto_loots(player: &Player, is_boss: bool) -> bool {
    if !crate::config::get_boolean("autoLoot") {
        return false;
    }
    let only_vip = crate::config::get_boolean("vipSystemEnabled")
        && crate::config::get_boolean("vipAutoLootVipOnly");
    if only_vip && !player.is_vip() {
        return false;
    }
    let kv = super::kv_store::scoped("player").scoped(&player.id.to_string()).scoped("features");
    match kv.get("autoloot").and_then(|value| value.as_f64()).unwrap_or(0.0) as i64 {
        2 => true,
        1 => !is_boss,
        _ => false,
    }
}

/// Loot a new corpse for its owner, when the owner can walk up to it.
pub fn auto_loot(world: &mut GameWorld, player_id: CreatureId, position: Position, corpse: usize, is_boss: bool) {
    let Some(here) = world.creatures.get(&player_id).map(|creature| creature.position) else {
        return;
    };
    if !world.players.get(&player_id).is_some_and(|player| auto_loots(player, is_boss)) {
        return;
    }
    if here.z == position.z && can_reach(world, here, position) {
        loot_corpse(world, player_id, position, corpse);
    }
}

fn can_reach(world: &GameWorld, from: Position, to: Position) -> bool {
    let beside = |p: &Position| p.x.abs_diff(to.x) <= 1 && p.y.abs_diff(to.y) <= 1;
    if beside(&from) {
        return true;
    }
    let map = world.map.read();
    let mut seen = std::collections::HashSet::from([(from.x, from.y)]);
    let mut queue = std::collections::VecDeque::from([from]);
    while let Some(current) = queue.pop_front() {
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (Some(x), Some(y)) = (current.x.checked_add_signed(dx), current.y.checked_add_signed(dy))
            else {
                continue;
            };
            let next = Position { x, y, z: from.z };
            let walkable = map.get_tile(&next).is_some_and(|tile| tile.is_walkable());
            // The screen of the player is the most a fight spans.
            if x.abs_diff(from.x) > 9 || y.abs_diff(from.y) > 7 || !walkable || !seen.insert((x, y)) {
                continue;
            }
            if beside(&next) {
                return true;
            }
            queue.push_back(next);
        }
    }
    false
}

/// 0x90: choose, clear or open the container of a category.
pub fn loot_container(world: &mut GameWorld, player_id: CreatureId, action: u8, data: &[u8]) {
    let Some(&first) = data.first() else {
        return;
    };
    let is_loot = action < 4;
    match action {
        0 | 4 => {
            let &[category, x0, x1, y0, y1, z, id0, id1, _stack_pos, ..] = data else {
                return;
            };
            let position =
                Position { x: u16::from_le_bytes([x0, x1]), y: u16::from_le_bytes([y0, y1]), z };
            let item_id = u16::from_le_bytes([id0, id1]);
            assign(world, player_id, category, position, item_id, is_loot);
        }
        1 | 5 => {
            if let Some(player) = world.players.get_mut(&player_id).filter(|_| first < 32) {
                player.set_managed_container(first, None, is_loot);
            }
            show_managed(world, player_id);
        }
        2 | 6 => open(world, player_id, first, is_loot),
        3 => {
            if let Some(player) = world.players.get_mut(&player_id) {
                player.quickloot_fallback = i32::from(first == 1);
            }
        }
        _ => {}
    }
}

fn show_managed(world: &mut GameWorld, player_id: CreatureId) {
    world.refresh_held_windows(player_id);
    if let Some(player) = world.players.get(&player_id) {
        let (fallback, containers) = (player.quickloot_fallback != 0, player.managed_containers());
        send_packet(world, player_id, |msg| send::send_loot_containers(msg, fallback, &containers));
    }
}

fn assign(
    world: &mut GameWorld,
    player_id: CreatureId,
    category: u8,
    position: Position,
    item_id: u16,
    is_loot: bool,
) {
    let Some(player) = world.players.get_mut(&player_id) else {
        return;
    };
    if position.x != 0xFFFF || category >= 32 {
        return;
    }
    player.store_open_windows();
    let path = player.held_path(position);
    let is_container = path
        .as_ref()
        .and_then(|path| player.item_at(path))
        .is_some_and(|item| item.type_id == item_id && item.container.is_some());
    let pouch_takes_all = crate::config::get_boolean("toggleGoldPouchAllowAnything")
        || crate::config::get_boolean("toggleGoldPouchQuickLootOnly");
    let is_pouch = item_id == ITEM_GOLD_POUCH;
    let error = match path {
        _ if is_pouch && category != ObjectCategory::Gold as u8 && !pouch_takes_all => NOT_POSSIBLE,
        _ if is_pouch && !is_loot => "You can only set the gold pouch as a loot container.",
        Some(path) if is_container => {
            player.set_managed_container(category, Some(&path), is_loot);
            show_managed(world, player_id);
            return;
        }
        // An open window that is not in the inventory.
        None if position.y & 0x40 != 0 => {
            "You must be holding the container to set it as a loot container."
        }
        _ => NOT_POSSIBLE,
    };
    world.send_text_message(player_id, MESSAGE_FAILURE, error);
}

fn open(world: &mut GameWorld, player_id: CreatureId, category: u8, is_loot: bool) {
    let Some(player) = world.players.get(&player_id).filter(|_| category < 32) else {
        return;
    };
    let Some((path, _)) = player.managed_container(category, is_loot) else {
        return;
    };
    if let [slot] = path[..] {
        let item_id = player.item_at(&path).map_or(0, |item| item.type_id);
        let position = Position { x: 0xFFFF, y: slot, z: 0 };
        crate::game::item_system::handle_use_item(world, player_id, position, item_id, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::container::Container;

    fn bag(size: u16, items: Vec<Item>) -> Item {
        let mut bag = Item::new(0, 2853);
        let mut container = Container::new(2853, size);
        container.items = items;
        bag.container = Some(Box::new(container));
        bag
    }

    fn player(backpack: Item) -> Player {
        let mut player = Player::new(1, 1);
        player.max_capacity = 1_000_000;
        player.inventory[usize::from(BACKPACK_SLOT)] = Some(backpack);
        player
    }

    #[test]
    fn the_loot_goes_to_the_marked_container() {
        let mut player = player(bag(20, vec![bag(8, vec![])]));
        let mut loot = vec![Item::new(0, 100)];
        let mut haul = Haul::default();
        take_loot(&mut player, &mut loot, &mut haul);
        assert_eq!(haul_message(&haul), "You looted none of the dropped items.");

        player.set_managed_container(ObjectCategory::Default as u8, Some(&[3, 0]), true);
        let mut haul = Haul::default();
        take_loot(&mut player, &mut loot, &mut haul);
        assert!(loot.is_empty());
        assert_eq!(player.item_at(&[3, 0, 0]).unwrap().type_id, 100);
        assert_eq!(haul_message(&haul), "You looted 1 item.");
    }

    #[test]
    fn a_full_container_uses_the_ones_inside_and_then_the_backpack() {
        let mut player = player(bag(3, vec![bag(1, vec![])]));
        player.set_managed_container(ObjectCategory::Default as u8, Some(&[3, 0]), true);
        player.quickloot_fallback = 1;
        let mut loot = vec![Item::new(0, 100), Item::new(0, 101), Item::new(0, 102), Item::new(0, 103)];
        let mut haul = Haul::default();
        take_loot(&mut player, &mut loot, &mut haul);
        assert_eq!(haul.items, 3);
        assert_eq!(loot.len(), 1);
        assert!(haul.full.is_some());
        assert_eq!(haul_message(&haul), "You looted some of the dropped items.");
    }

    #[test]
    fn the_list_skips_or_selects() {
        let mut settings = QuickLootSettings { listed: vec![100], ..Default::default() };
        assert!(!settings.wants(100) && settings.wants(101));
        settings.filter = FILTER_ACCEPTED;
        assert!(settings.wants(100) && !settings.wants(101));
    }

    #[test]
    fn a_category_marks_one_container_only() {
        let mut player = player(bag(20, vec![bag(8, vec![]), bag(8, vec![])]));
        player.set_managed_container(4, Some(&[3, 0]), true);
        player.set_managed_container(5, Some(&[3, 0]), true);
        player.set_managed_container(4, Some(&[3, 1]), true);
        assert_eq!(player.marked_container(4, true).unwrap().0, [3, 1]);
        assert_eq!(player.marked_container(5, true).unwrap().0, [3, 0]);
        player.set_managed_container(5, None, true);
        assert_eq!(player.managed_containers(), [(4, 2853, 0)]);
    }
}
