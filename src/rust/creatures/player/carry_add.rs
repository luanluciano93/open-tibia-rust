//! Putting an item on the player, wherever it fits.
//!
//! C++ side: `Player::queryDestination`, `Player::queryAdd`,
//! `Container::queryAdd` and the stacking of `Game::internalAddItem`.

use crate::creatures::player::carried::{has_market_attributes, visit, GOLD_POUCH};
use crate::creatures::player::Player;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::{get_item_type, ItemType};
use std::collections::{BTreeMap, VecDeque};

const SLOT_BACKPACK: usize = 3;
const SLOT_AMMO: usize = 10;

const COINS: [(u16, u64); 3] = [(3043, 10_000), (3035, 100), (3031, 1)];
const COINS_PER_STACK: u64 = 100;
/// Places in a shopping bag.
const BAG_SLOTS: u32 = 20;

/// Why an item did not go in (the `RETURNVALUE_*` of the C++).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NotPickupable,
    TooHeavy,
    NoRoom,
}

impl Refusal {
    pub fn message(self) -> &'static str {
        match self {
            Refusal::NotPickupable => "You cannot take this object.",
            Refusal::TooHeavy => "This object is too heavy for you to carry.",
            Refusal::NoRoom => "There is not enough room.",
        }
    }
}

/// What was left of an item that did not go in, or not as a whole.
#[derive(Debug)]
pub struct NotCarried {
    pub item: Item,
    pub reason: Refusal,
    /// Some units went in. The C++ always drops the others on the floor.
    pub partial: bool,
}

/// Limits of a whole container tree: `maxContainer` and `maxItem`.
#[derive(Clone, Copy)]
struct TreeLimits {
    containers: usize,
    items: usize,
    /// Id of the item offered in a trade, where nothing goes. 0 is none.
    offered: u32,
}

impl TreeLimits {
    fn from_config() -> Self {
        Self {
            containers: crate::config::get_unsigned("maxContainer") as usize,
            items: crate::config::get_unsigned("maxItem") as usize,
            offered: 0,
        }
    }

    fn is_offered(self, item: &Item) -> bool {
        self.offered != 0 && item.id == self.offered
    }

    fn accept(self, top: &Container, item: &Item) -> bool {
        let (containers, items) = holding(top);
        match &item.container {
            Some(inner) => {
                let (inner_containers, inner_items) = holding(inner);
                containers + inner_containers < self.containers && items + inner_items < self.items
            }
            None => items < self.items,
        }
    }
}

/// Kit that becomes `it` when unwrapped in a house.
pub(crate) fn decoration_kit(it: &crate::items::item_type::ItemType) -> Item {
    use crate::items::item::AttributeValue;
    let mut kit = Item::from_type_with_id(0, crate::game::npc_shop::ITEM_DECORATION_KIT, 1);
    kit.set_custom_attribute("unWrapId".into(), AttributeValue::Int(i64::from(it.id)));
    kit.set_attribute_string(
        crate::enums::item::ItemAttribute::Description,
        format!("Unwrap this item in your own house to create a <{}>.", it.name),
    );
    kit
}

/// Containers and items inside `container`, at any depth.
pub(crate) fn holding(container: &Container) -> (usize, usize) {
    let (mut containers, mut items) = (0, 0);
    visit(container.items.iter(), &mut |item| {
        items += 1;
        containers += usize::from(item.container.is_some());
    });
    (containers, items)
}

/// C++ `Container::getFreeSlots`: the containers inside count too.
fn free_slots(container: &Container) -> u32 {
    let own = container.limit().saturating_sub(container.items.len());
    let inside = container.items.iter().filter_map(|item| item.container.as_deref());
    own as u32 + inside.map(free_slots).sum::<u32>()
}

fn max_stack(item: &Item) -> u16 {
    get_item_type(item.type_id).map_or(100, |it| it.max_stack_size())
}

enum Step {
    /// Everything went in.
    Done,
    /// The item topped up a stack and the rest still needs a place.
    Partly(Item),
    NoPlace(Item),
}

/// Fill `stack` from `item`; what is left, if anything.
fn top_up(stack: &mut Item, mut item: Item) -> Step {
    stack.merge_stacks(&mut item);
    if item.count == 0 {
        Step::Done
    } else {
        Step::Partly(item)
    }
}

fn has_partial_stack(stack: &Item, item: &Item) -> bool {
    stack.can_stack_with(item) && stack.count < max_stack(stack)
}

fn inner_mut<'a>(top: &'a mut Container, path: &[usize]) -> Option<&'a mut Container> {
    path.iter().try_fold(top, |container, &index| container.items.get_mut(index)?.container.as_deref_mut())
}

impl Player {
    /// C++ `Player::getFreeBackpackSlots`: only the main backpack counts.
    pub fn free_backpack_slots(&self) -> u32 {
        let backpack = self.inventory[SLOT_BACKPACK].as_ref();
        backpack.and_then(|item| item.container.as_deref()).map_or(0, free_slots)
    }

    /// Put `item` in the first place that takes it: an empty slot made for it,
    /// a stack of the same, or the containers from the outside in.
    pub fn add_carried_item(&mut self, item: Item) -> Result<(), NotCarried> {
        self.change_held(|player| player.place(item, None))
    }

    /// Same, but neither in nor on top of `offered`, the id of what the player
    /// gives in a trade (C++ `Player::tradeItem`).
    pub fn add_traded_item(&mut self, item: Item, offered: u32) -> Result<(), NotCarried> {
        let limits = TreeLimits { offered, ..TreeLimits::from_config() };
        self.change_held(|player| player.place_within(item, None, limits))
    }

    /// Into `slot` and nowhere else; 0 is wherever it fits.
    pub fn add_carried_item_to(&mut self, slot: usize, item: Item) -> Result<(), NotCarried> {
        if !(1..=SLOT_AMMO).contains(&slot) {
            return self.add_carried_item(item);
        }
        let takes = get_item_type(item.type_id).is_some_and(|it| self.equip_check(slot, it).is_ok());
        if i64::from(item.total_weight()) > i64::from(self.get_free_capacity()) {
            return Err(NotCarried { item, reason: Refusal::TooHeavy, partial: false });
        }
        if !takes || self.inventory[slot].is_some() {
            return Err(NotCarried { item, reason: Refusal::NoRoom, partial: false });
        }
        self.inventory[slot] = Some(item);
        Ok(())
    }

    /// Same as [`Self::add_carried_item`], but into the container found by `path` from the main backpack.
    /// The windows have to be stored already.
    pub(crate) fn place(&mut self, item: Item, into: Option<&[usize]>) -> Result<(), NotCarried> {
        self.place_within(item, into, TreeLimits::from_config())
    }

    fn place_within(&mut self, item: Item, into: Option<&[usize]>, limits: TreeLimits) -> Result<(), NotCarried> {
        let refuse = |item, reason, partial| Err(NotCarried { item, reason, partial });
        let Some(it) = get_item_type(item.type_id).filter(|it| it.flags.pickupable) else {
            return refuse(item, Refusal::NotPickupable, false);
        };
        if i64::from(item.total_weight()) > i64::from(self.get_free_capacity()) {
            return refuse(item, Refusal::TooHeavy, false);
        }
        let (mut item, mut partial) = (item, false);
        loop {
            let step = match into {
                Some(path) => {
                    let backpack = self.inventory[SLOT_BACKPACK].as_mut();
                    match backpack.and_then(|backpack| backpack.container.as_deref_mut()) {
                        Some(top) => place_inside(top, path, item, it, limits),
                        None => Step::NoPlace(item),
                    }
                }
                None => self.place_once(item, it, limits),
            };
            match step {
                Step::Done => return Ok(()),
                Step::Partly(rest) => {
                    item = rest;
                    partial = true;
                }
                Step::NoPlace(rest) => return refuse(rest, Refusal::NoRoom, partial),
            }
        }
    }

    fn place_once(&mut self, mut item: Item, it: &ItemType, limits: TreeLimits) -> Step {
        for slot in 1..=SLOT_AMMO {
            let takes = self.equip_check(slot, it).is_ok();
            match &mut self.inventory[slot] {
                Some(worn) if limits.is_offered(worn) => {}
                Some(worn) if takes && has_partial_stack(worn, &item) => return top_up(worn, item),
                Some(_) => {}
                None if takes => {
                    self.inventory[slot] = Some(item);
                    return Step::Done;
                }
                None => {}
            }
        }
        // Breadth first over the containers of all slots, like the C++.
        let mut queue: VecDeque<(usize, Vec<usize>)> = (1..=SLOT_AMMO)
            .filter(|&slot| {
                let worn = self.inventory[slot].as_ref();
                worn.is_some_and(|item| item.container.is_some() && !limits.is_offered(item))
            })
            .map(|slot| (slot, Vec::new()))
            .collect();
        while let Some((slot, path)) = queue.pop_front() {
            let Some(top) = self.inventory[slot].as_mut().and_then(|item| item.container.as_deref_mut())
            else {
                continue;
            };
            match place_at(top, &path, item, it, limits) {
                Step::NoPlace(rest) => item = rest,
                placed => return placed,
            }
            let Some(container) = inner_mut(top, &path) else { continue };
            for (index, inner) in container.items.iter().enumerate() {
                if inner.container.is_some() && !limits.is_offered(inner) {
                    let mut path = path.clone();
                    path.push(index);
                    queue.push_back((slot, path));
                }
            }
        }
        Step::NoPlace(item)
    }

    /// C++ `Game::addMoney`: the coins that do not fit come back.
    pub fn add_carried_money(&mut self, amount: u64) -> Vec<Item> {
        self.change_held(|player| player.place_money(amount))
    }

    pub(super) fn place_money(&mut self, mut amount: u64) -> Vec<Item> {
        let mut left = Vec::new();
        for (coin, value) in COINS {
            let mut coins = amount / value;
            amount %= value;
            while coins > 0 {
                let stack = coins.min(COINS_PER_STACK);
                coins -= stack;
                let stack = Item::from_type_with_id(0, coin, stack as u16);
                if let Err(refused) = self.place(stack, None) {
                    left.push(refused.item);
                }
            }
        }
        left
    }

    /// C++ `Game::addItemBatch` without `dropOnMap`: `items` go in one by one,
    /// inside new `bag_id` containers when it is not zero, until one does not
    /// fit.
    pub fn add_carried_batch(&mut self, items: Vec<Item>, bag_id: u16) -> Batch {
        self.change_held(|player| player.place_batch(items, bag_id))
    }

    fn place_batch(&mut self, items: Vec<Item>, bag_id: u16) -> Batch {
        let mut batch = Batch::default();
        let mut bag = None;
        if bag_id != 0 {
            bag = self.new_bag(bag_id, &mut batch);
        }
        for item in items {
            if bag_id != 0 && bag.as_ref().is_none_or(|bag| self.bag_is_full(bag)) {
                bag = self.new_bag(bag_id, &mut batch);
            }
            let units = u32::from(item.count.max(1));
            let placed = match &mut bag {
                Some(Bag::Carried(path)) => match self.place(item, Some(path)) {
                    Err(refused) if !refused.partial => self.place(refused.item, None),
                    placed => placed,
                },
                // What lies on the floor inside a container keeps no counts
                // (`tile_containers`), so the items go next to the bag.
                Some(Bag::Floor { items }) => {
                    *items += 1;
                    batch.dropped.push(item);
                    Ok(())
                }
                None => self.place(item, None),
            };
            match placed {
                Ok(()) => {}
                Err(refused) if refused.partial => batch.dropped.push(refused.item),
                Err(refused) => {
                    batch.refused = Some(refused.reason);
                    break;
                }
            }
            batch.added += units;
        }
        batch
    }

    fn new_bag(&mut self, bag_id: u16, batch: &mut Batch) -> Option<Bag> {
        let mut bag = Item::from_type_with_id(0, bag_id, 1);
        bag.ensure_container()?;
        batch.bags += 1;
        // Marked, to find where it went.
        bag.unique_id = u16::MAX;
        match self.place(bag, None) {
            Ok(()) => {
                let backpack = self.inventory[SLOT_BACKPACK].as_mut()?;
                if backpack.unique_id == u16::MAX {
                    backpack.unique_id = 0;
                    return Some(Bag::Carried(Vec::new()));
                }
                let path = find_marked(backpack.container.as_deref_mut()?)?;
                Some(Bag::Carried(path))
            }
            Err(refused) => {
                let mut bag = refused.item;
                bag.unique_id = 0;
                batch.dropped.push(bag);
                Some(Bag::Floor { items: 0 })
            }
        }
    }

    fn bag_is_full(&mut self, bag: &Bag) -> bool {
        let path = match bag {
            Bag::Carried(path) => path,
            Bag::Floor { items } => return *items >= BAG_SLOTS,
        };
        let backpack = self.inventory[SLOT_BACKPACK].as_mut();
        backpack
            .and_then(|backpack| inner_mut(backpack.container.as_deref_mut()?, path))
            .is_none_or(|container| free_slots(container) == 0)
    }

    /// C++ `Player::getAllSaleItemIdAndCount`: what an NPC would buy.
    pub fn sale_counts(&self) -> BTreeMap<u16, u32> {
        let mut counts = BTreeMap::new();
        visit(self.inventory.iter().skip(1).flatten(), &mut |item| {
            if is_sellable(item) || (item.type_id == GOLD_POUCH && !item.has_imbuements()) {
                *counts.entry(item.type_id).or_insert(0) += u32::from(item.count.max(1));
            }
        });
        counts
    }

    /// Units of `item_id` an NPC would buy; `ignore_equipped` leaves out what
    /// is in the slots.
    pub fn sellable_count(&self, item_id: u16, ignore_equipped: bool) -> u32 {
        let mut count = 0;
        let mut add = |item: &Item| {
            if item.type_id == item_id && is_sellable(item) {
                count += u32::from(item.count.max(1));
            }
        };
        for item in self.inventory.iter().skip(1).flatten() {
            if !ignore_equipped {
                add(item);
            }
            if let Some(container) = &item.container {
                visit(container.items.iter(), &mut add);
            }
        }
        count
    }

    /// Take up to `amount` units for an NPC; how many it got.
    pub fn take_sellable(&mut self, item_id: u16, amount: u32, ignore_equipped: bool) -> u32 {
        let mut missing = amount;
        self.change_held(|player| {
            for slot in player.inventory.iter_mut().skip(1) {
                let Some(item) = slot else { continue };
                if !ignore_equipped && take_units(item, item_id, &mut missing) {
                    *slot = None;
                } else if let Some(container) = &mut item.container {
                    take_sellable_inside(&mut container.items, item_id, &mut missing);
                }
            }
        });
        amount - missing
    }
}

/// Result of [`Player::add_carried_batch`].
#[derive(Debug, Default)]
pub struct Batch {
    /// Units delivered, the ones left on the floor included.
    pub added: u32,
    pub bags: u32,
    /// To put on the floor.
    pub dropped: Vec<Item>,
    pub refused: Option<Refusal>,
}

enum Bag {
    /// Path from the main backpack.
    Carried(Vec<usize>),
    /// It did not fit; with how many items came with it.
    Floor { items: u32 },
}

fn find_marked(container: &mut Container) -> Option<Vec<usize>> {
    for (index, item) in container.items.iter_mut().enumerate() {
        if item.unique_id == u16::MAX {
            item.unique_id = 0;
            return Some(vec![index]);
        }
        if let Some(mut path) = item.container.as_deref_mut().and_then(find_marked) {
            path.insert(0, index);
            return Some(path);
        }
    }
    None
}

/// Into the container at `path` only: a stack of the same, or a free place.
fn place_at(top: &mut Container, path: &[usize], item: Item, it: &ItemType, limits: TreeLimits) -> Step {
    let accepted = limits.accept(top, &item);
    let Some(container) = inner_mut(top, path) else { return Step::NoPlace(item) };
    if it.is_stackable() {
        let takes = |stack: &&mut Item| !limits.is_offered(stack) && has_partial_stack(stack, &item);
        if let Some(stack) = container.items.iter_mut().find(takes) {
            return top_up(stack, item);
        }
    }
    let is_quiver = get_item_type(container.item_id as u16).is_some_and(ItemType::is_quiver);
    let too_deep = path.len() + 1 + usize::from(item.container_depth()) > usize::from(Container::MAX_NESTING_DEPTH);
    if container.is_full() || !accepted || too_deep || (is_quiver && !it.is_ammo()) {
        return Step::NoPlace(item);
    }
    container.items.insert(0, item);
    Step::Done
}

/// Into the container at `path` or the ones inside it.
fn place_inside(top: &mut Container, path: &[usize], mut item: Item, it: &ItemType, limits: TreeLimits) -> Step {
    let mut queue = VecDeque::from([path.to_vec()]);
    while let Some(path) = queue.pop_front() {
        match place_at(top, &path, item, it, limits) {
            Step::NoPlace(rest) => item = rest,
            placed => return placed,
        }
        let Some(container) = inner_mut(top, &path) else { continue };
        for (index, inner) in container.items.iter().enumerate() {
            if inner.container.is_some() {
                let mut path = path.clone();
                path.push(index);
                queue.push_back(path);
            }
        }
    }
    Step::NoPlace(item)
}

/// An item as good as new, without tier, imbuements or anything inside.
pub(crate) fn is_sellable(item: &Item) -> bool {
    item.tier == 0
        && item.container.as_ref().is_none_or(|container| container.items.is_empty())
        && has_market_attributes(item)
}

/// Take what is missing out of `item`; true when it is used up.
fn take_units(item: &mut Item, item_id: u16, missing: &mut u32) -> bool {
    if *missing == 0 || item.type_id != item_id || !is_sellable(item) {
        return false;
    }
    let units = u32::from(item.count.max(1));
    let taken = units.min(*missing);
    *missing -= taken;
    item.count = (units - taken) as u16;
    taken == units
}

pub(crate) fn take_sellable_inside(items: &mut Vec<Item>, item_id: u16, missing: &mut u32) {
    items.retain_mut(|item| {
        if take_units(item, item_id, missing) {
            return false;
        }
        if let Some(container) = &mut item.container {
            take_sellable_inside(&mut container.items, item_id, missing);
        }
        true
    });
}
