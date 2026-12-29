//! The imbuing window, the imbuement scrolls and the time imbuements last.
//!
//! C++ side: `Player::onApplyImbuement`, `onClearImbuement`,
//! `applyImbuementScrollToItem`, `updateInventoryImbuement` and
//! `ProtocolGame::openImbuementWindow`.

use crate::creatures::player::player::ActionDelay;
use crate::creatures::player::Player;
use crate::game::condition_system::ConditionType;
use crate::game::game::GameWorld;
use crate::game::imbuement_system::{get_imbuement, Imbuement, ImbuementTier, IMBUEMENTS};
use crate::game::stance_system::send_packet;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const ITEM_BLANK_IMBUEMENT_SCROLL: u16 = 51442;
const ITEM_ETCHER: u16 = 51443;

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_STATUS: u8 = 22;

const WINDOW_SELECT_ITEM: u8 = 1;
const WINDOW_SCROLL: u8 = 2;

const REOPEN: &str = "An error ocurred, please reopen imbuement window.";

/// Names of the categories in `items.xml`, by the id they have in `imbuements.xml`.
const CATEGORIES: [&str; 20] = [
    "elemental damage",
    "life leech",
    "mana leech",
    "critical hit",
    "elemental protection death",
    "elemental protection earth",
    "elemental protection fire",
    "elemental protection ice",
    "elemental protection energy",
    "elemental protection holy",
    "increase speed",
    "skillboost axe",
    "skillboost sword",
    "skillboost club",
    "skillboost shielding",
    "skillboost distance",
    "skillboost magic level",
    "increase capacity",
    "skillboost fist",
    "paralysis removal",
];

/// What the open window is about. Nothing can be moved meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imbuing {
    /// Runtime id of the item.
    Item(u32),
    Scroll,
}

/// Whether the item takes this imbuement, whatever it has already.
fn accepts(item: &Item, imbuement: &Imbuement) -> bool {
    let Some(category) = CATEGORIES.get(usize::from(imbuement.category_id)) else {
        return false;
    };
    get_item_type(item.type_id).is_some_and(|it| {
        let highest = it.imbuement_types.iter().rev().find(|(name, _)| name == category);
        highest.is_some_and(|(_, tier)| *tier >= imbuement.tier as u8)
    })
}

fn has_category(item: &Item, category_id: u16) -> bool {
    item.active_imbuements().any(|(_, imbuement)| imbuement.category_id == category_id)
}

fn has_name(item: &Item, name: &str) -> bool {
    item.active_imbuements().any(|(_, imbuement)| imbuement.name == name)
}

/// `toggleImbuementShrineStorage`: the strongest imbuements have to be learned.
fn is_known(player: &Player, imbuement: &Imbuement) -> bool {
    imbuement.storage == 0
        || !crate::config::get_boolean("toggleImbuementShrineStorage")
        || i32::try_from(imbuement.storage).is_ok_and(|key| player.get_storage(key) != -1)
}

fn sorted(filter: impl Fn(&Imbuement) -> bool) -> Vec<&'static Imbuement> {
    let all = IMBUEMENTS.get().into_iter().flat_map(|registry| registry.imbuements.values());
    let mut found: Vec<_> = all.filter(|imbuement| filter(imbuement)).collect();
    found.sort_unstable_by_key(|imbuement| imbuement.id);
    found
}

/// C++ `Imbuements::getImbuements`.
fn available(player: &Player, item: &Item) -> Vec<&'static Imbuement> {
    sorted(|imbuement| {
        is_known(player, imbuement)
            && accepts(item, imbuement)
            && !has_category(item, imbuement.category_id)
    })
}

fn owned(player: &Player, item_id: u16) -> u32 {
    player.carried_item_count(item_id).saturating_add(player.get_stash_item_count(item_id))
}

/// How many the player has of everything the listed imbuements ask for.
fn materials(player: &Player, listed: &[&Imbuement], scroll: bool) -> Vec<(u16, u16)> {
    let asked = listed.iter().flat_map(|imbuement| &imbuement.required_items);
    let mut ids: Vec<u16> = asked.map(|(id, _)| *id).collect();
    if scroll && !listed.is_empty() {
        ids.push(ITEM_BLANK_IMBUEMENT_SCROLL);
    }
    ids.sort_unstable();
    ids.dedup();
    let count = |id| owned(player, id).min(u32::from(u16::MAX)) as u16;
    ids.into_iter().map(|id| (id, count(id))).collect()
}

fn say(world: &GameWorld, id: CreatureId, text: &str) {
    world.send_text_message(id, MESSAGE_EVENT_ADVANCE, text);
}

fn result(world: &GameWorld, id: CreatureId, text: &str) {
    send_packet(world, id, |msg| send::send_imbuement_result(msg, text));
}

pub fn show_choice(world: &mut GameWorld, id: CreatureId) {
    close(world, id);
    world.send_resource_balances(id);
    send_packet(world, id, send::send_imbuement_choice);
}

fn show_scrolls(world: &mut GameWorld, id: CreatureId) {
    let Some(player) = world.players.get_mut(&id) else { return };
    player.imbuing = Some(Imbuing::Scroll);
    let listed = sorted(|imbuement| imbuement.tier != ImbuementTier::Basic && is_known(player, imbuement));
    let materials = materials(player, &listed, true);
    world.send_resource_balances(id);
    send_packet(world, id, |msg| {
        send::send_imbuement_scrolls(msg, &listed, ITEM_BLANK_IMBUEMENT_SCROLL, &materials);
    });
}

fn show_item(world: &mut GameWorld, id: CreatureId, position: Position) {
    close(world, id);
    let Some(type_id) = crate::game::item_system::item_at(world, id, position) else { return };
    let new_id = world.next_item_id();
    let Some(player) = world.players.get_mut(&id) else { return };
    player.store_open_windows();
    let path = (position.x == 0xFFFF).then(|| player.held_path(position)).flatten();
    let item = path.as_ref().and_then(|path| player.item_at(path)).cloned();
    let slots = match &item {
        Some(item) => item.imbuement_slot_count(),
        None => get_item_type(type_id).map_or(0, |it| it.imbuement_slots),
    };
    if slots == 0 {
        say(world, id, "This item is not imbuable.");
        return;
    }
    let (Some(path), Some(item)) = (path, item) else {
        say(world, id, "You have to pick up the item to imbue it.");
        return;
    };
    // The id finds it again when something else in the backpack moves.
    let item_id = if item.id == 0 { new_id } else { item.id };
    player.change_item_at(&path, |item| item.id = item_id);
    player.reload_open_windows();
    player.imbuing = Some(Imbuing::Item(item_id));
    let listed = available(player, &item);
    let materials = materials(player, &listed, false);
    world.send_resource_balances(id);
    send_packet(world, id, |msg| send::send_imbuement_item(msg, &item, &listed, &materials));
}

/// The client asks for one of the three windows.
pub fn open(world: &mut GameWorld, id: CreatureId, window: u8, position: Option<Position>) {
    match (window, position) {
        (WINDOW_SELECT_ITEM, Some(position)) => show_item(world, id, position),
        (WINDOW_SCROLL, _) => show_scrolls(world, id),
        _ => show_choice(world, id),
    }
}

pub fn close(world: &mut GameWorld, id: CreatureId) {
    if let Some(player) = world.players.get_mut(&id) {
        player.imbuing = None;
    }
}

/// The item of the open window, and where it is.
fn held(world: &mut GameWorld, id: CreatureId, item_id: u32) -> Option<(Vec<u16>, Item)> {
    let player = world.players.get_mut(&id)?;
    player.store_open_windows();
    let path = player.held_path_of(item_id)?;
    let item = player.item_at(&path)?.clone();
    Some((path, item))
}

/// The bonuses, the skills and the tracker after an imbuement came or went.
pub fn changed(world: &mut GameWorld, id: CreatureId) {
    world.sync_abilities(id);
    world.send_skills_update(id);
    update_tracker(world, id);
}

pub fn apply(world: &mut GameWorld, id: CreatureId, slot: u8, imbuement_id: u32) {
    if !world.can_do_action(id, ActionDelay::Imbuement) {
        return;
    }
    let Some(imbuing) = world.players.get(&id).and_then(|player| player.imbuing) else { return };
    let Some(imbuement) = get_imbuement(imbuement_id) else { return };
    match imbuing {
        Imbuing::Item(item) => match held(world, id, item) {
            Some((path, item)) => apply_to_item(world, id, &path, &item, slot, imbuement),
            None => result(
                world,
                id,
                "An error has occurred, reopen the imbuement window. If the problem persists, \
                 contact your administrator.",
            ),
        },
        Imbuing::Scroll => make_scroll(world, id, imbuement),
    }
    world.start_action_delay(id, ActionDelay::Imbuement);
}

fn apply_to_item(
    world: &mut GameWorld,
    id: CreatureId,
    path: &[u16],
    item: &Item,
    slot: u8,
    imbuement: &'static Imbuement,
) {
    if slot >= item.imbuement_slot_count() {
        result(world, id, "Invalid slot selection.");
        return;
    }
    if !accepts(item, imbuement) {
        return;
    }
    if has_category(item, imbuement.category_id) || item.active_imbuement(slot).is_some() {
        result(world, id, REOPEN);
        return;
    }
    if has_name(item, &imbuement.name) {
        result(world, id, "You cannot apply the same imbuement in multiple slots.");
        return;
    }
    if !can_afford(world, id, imbuement) {
        return;
    }
    let Some(base) = imbuement.base() else { return };
    // The item first: its place may change with the materials gone.
    let done = world.change_carried(id, |player| {
        player.change_held_item(path, item.type_id, |item| {
            item.set_imbuement(slot, imbuement.id as u16, base.duration);
            true
        })
    });
    if done == Some(true) {
        charge(world, id, imbuement);
        changed(world, id);
    }
    show_choice(world, id);
}

/// Imbue a blank scroll, to use on an item later.
fn make_scroll(world: &mut GameWorld, id: CreatureId, imbuement: &'static Imbuement) {
    if imbuement.scroll_id == 0 || imbuement.tier == ImbuementTier::Basic {
        return;
    }
    let blank = |player: &Player| player.carried_item_count(ITEM_BLANK_IMBUEMENT_SCROLL);
    if !can_afford(world, id, imbuement) {
        return;
    }
    if world.players.get(&id).map_or(0, blank) == 0 {
        result(world, id, "You don't have a blank imbuement scroll.");
        return;
    }
    charge(world, id, imbuement);
    world.change_carried(id, |player| {
        if player.remove_carried_items(ITEM_BLANK_IMBUEMENT_SCROLL, 1)
            && !player.add_carried_items(imbuement.scroll_id, 1)
        {
            player.floor_drops.push(Item::from_type(imbuement.scroll_id, 1));
        }
    });
    result(world, id, "Congratulations! You have successfully imbued your item.");
    show_scrolls(world, id);
}

fn can_afford(world: &GameWorld, id: CreatureId, imbuement: &Imbuement) -> bool {
    let (Some(player), Some(base)) = (world.players.get(&id), imbuement.base()) else {
        return false;
    };
    if !is_known(player, imbuement) {
        return false;
    }
    let has = |(item_id, count): &(u16, u16)| owned(player, *item_id) >= u32::from(*count);
    if !imbuement.required_items.iter().all(has) {
        result(world, id, "You don't have all necessary items.");
        return false;
    }
    let price = u64::from(base.price);
    if player.carried_money().saturating_add(player.balance) < price {
        result(world, id, &format!("You don't have {price} gold coins."));
        return false;
    }
    true
}

/// Take the price and the materials that [`can_afford`] found.
fn charge(world: &mut GameWorld, id: CreatureId, imbuement: &'static Imbuement) {
    let Some(base) = imbuement.base() else { return };
    let from_stash = world.change_carried(id, |player| {
        player.pay_with_bank(u64::from(base.price));
        let mut from_stash = Vec::new();
        for &(item_id, count) in &imbuement.required_items {
            let count = u32::from(count);
            let carried = player.carried_item_count(item_id).min(count);
            if carried > 0 {
                player.remove_carried_items(item_id, carried);
            }
            if carried < count {
                player.withdraw_item(item_id, count - carried);
                from_stash.push((item_id, count - carried));
            }
        }
        from_stash
    });
    for (item_id, count) in from_stash.unwrap_or_default() {
        let name = get_item_type(item_id).map_or("", |it| it.name.as_str());
        let text = format!("Using {count}x {name} from your stash. ");
        world.send_text_message(id, MESSAGE_STATUS, &text);
    }
}

pub fn clear(world: &mut GameWorld, id: CreatureId, slot: u8) {
    if !world.can_do_action(id, ActionDelay::Imbuement) {
        return;
    }
    match world.players.get(&id).and_then(|player| player.imbuing) {
        Some(Imbuing::Item(item)) => clear_slot(world, id, item, slot),
        Some(_) => result(world, id, REOPEN),
        None => return,
    }
    world.start_action_delay(id, ActionDelay::Imbuement);
}

fn clear_slot(world: &mut GameWorld, id: CreatureId, item: u32, slot: u8) {
    let found = held(world, id, item);
    let base = found.as_ref().and_then(|(_, item)| item.active_imbuement(slot)?.1.base());
    let (Some((path, item)), Some(base)) = (found, base) else {
        result(world, id, REOPEN);
        return;
    };
    let cost = u64::from(base.remove_cost);
    let cleared = world.change_carried(id, |player| {
        if player.carried_money().saturating_add(player.balance) < cost {
            return false;
        }
        player.change_held_item(&path, item.type_id, |item| {
            item.clear_imbuement(slot);
            true
        }) && player.pay_with_bank(cost)
    });
    if cleared == Some(true) {
        changed(world, id);
    } else {
        result(world, id, &format!("You don't have {cost} gold coins."));
    }
    show_choice(world, id);
}

/// C++ `Player::applyImbuementScrollToItem`. `path` leads to the item when the
/// player carries it.
pub fn use_scroll(
    world: &mut GameWorld,
    id: CreatureId,
    scroll_id: u16,
    item: &Item,
    path: Option<Vec<u16>>,
) {
    let slots = item.imbuement_slot_count();
    if slots == 0 {
        say(world, id, "This item is not imbuable.");
        return;
    }
    let Some(path) = path else {
        say(world, id, "You have to pick up the item to imbue it.");
        return;
    };
    let Some(slot) = (0..slots).find(|slot| item.active_imbuement(*slot).is_none()) else {
        say(world, id, "You have apply imbuement in an invalid slot.");
        return;
    };
    let Some(player) = world.players.get(&id) else { return };
    let listed = available(player, item);
    let found = listed.into_iter().find(|imbuement| imbuement.scroll_id == scroll_id);
    let Some((imbuement, base)) = found.and_then(|imbuement| Some((imbuement, imbuement.base()?))) else {
        say(world, id, "You don't have a valid imbuement.");
        return;
    };
    if has_name(item, &imbuement.name) {
        say(world, id, "You cannot apply the same imbuement in multiple slots.");
        return;
    }
    if player.carried_item_count(scroll_id) == 0 {
        say(world, id, "You don't have an imbuement scroll.");
        return;
    }
    let done = world.change_carried(id, |player| {
        player.change_held_item(&path, item.type_id, |item| {
            item.set_imbuement(slot, imbuement.id as u16, base.duration);
            true
        }) && player.remove_carried_items(scroll_id, 1)
    });
    if done == Some(true) {
        changed(world, id);
        say(world, id, "You have successfully imbued the object.");
    }
}

/// C++ `Player::onClearAllImbuementsOnEtcher`, for an item the player carries.
pub fn use_etcher(world: &mut GameWorld, id: CreatureId, item: &Item, path: Option<Vec<u16>>) {
    if world.players.get(&id).is_none_or(|player| player.carried_item_count(ITEM_ETCHER) == 0) {
        say(world, id, "You don't have an etcher.");
        return;
    }
    let Some(path) = path.filter(|_| item.has_imbuements()) else { return };
    world.change_carried(id, |player| {
        player.change_held_item(&path, item.type_id, |item| {
            (0..item.imbuement_slot_count()).for_each(|slot| item.clear_imbuement(slot));
            true
        }) && player.remove_carried_items(ITEM_ETCHER, 1)
    });
    changed(world, id);
    say(world, id, "You successfully extracted all imbuements from the object.");
}

/// The client opened or closed the imbuement tracker.
pub fn track(world: &mut GameWorld, id: CreatureId, open: bool) {
    if let Some(player) = world.players.get_mut(&id) {
        player.imbuement_tracker_open = open;
    }
    update_tracker(world, id);
}

pub fn update_tracker(world: &GameWorld, id: CreatureId) {
    let Some(player) = world.players.get(&id).filter(|player| player.imbuement_tracker_open) else {
        return;
    };
    let fighting = is_wearing_out(world, id);
    let worn = (1..=11u8).filter_map(|slot| Some((slot, player.get_inventory_item(slot)?)));
    let items: Vec<_> = worn
        .map(|(slot, item)| {
            let each = (0..item.imbuement_slot_count()).map(|slot| {
                let (left, imbuement) = item.active_imbuement(slot)?;
                let decaying = fighting || !imbuement.aggressive;
                Some((imbuement.full_name(), imbuement.icon_id, left, decaying))
            });
            let mark = player.container_mark(item);
            send::TrackedItem { slot, item, mark, imbuements: each.collect() }
        })
        .collect();
    send_packet(world, id, |msg| send::send_inventory_imbuements(msg, &items));
}

/// Whether the imbuements that only last in a fight are being spent.
fn is_wearing_out(world: &GameWorld, id: CreatureId) -> bool {
    world.creatures.get(&id).is_some_and(|creature| {
        creature.has_active_condition(ConditionType::InFight)
            && !world.map.read().get_tile(&creature.position).is_some_and(|tile| tile.is_protection_zone())
    })
}

/// One second of every worn imbuement (C++ `Player::updateInventoryImbuement`).
pub fn pass_time(world: &mut GameWorld) {
    let only_in_fight = crate::config::get_boolean("toggleImbuementNonAggressiveFightOnly");
    let imbued = |player: &Player| {
        player.inventory[1..=10].iter().flatten().any(|item| item.has_imbuements())
    };
    let wearing: Vec<(CreatureId, bool)> = world
        .players
        .iter()
        .filter(|(_, player)| imbued(player))
        .map(|(&id, _)| (id, is_wearing_out(world, id)))
        .collect();
    for (id, fighting) in wearing {
        let Some(player) = world.players.get_mut(&id) else { continue };
        let mut over = false;
        for item in player.inventory[1..=10].iter_mut().flatten() {
            for slot in 0..item.imbuement_slot_count() {
                let Some((_, imbuement)) = item.active_imbuement(slot) else { continue };
                if fighting || !(imbuement.aggressive || only_in_fight) {
                    item.decay_imbuement(slot, 1);
                    over |= item.active_imbuement(slot).is_none();
                }
            }
        }
        if over {
            changed(world, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::condition_system::{self, Condition};
    use crate::items::container::Container;
    use crate::items::item_type::{use_item_types, ItemType};

    const PLAYER: CreatureId = 1;
    const HAND: usize = 6;
    const SWORD: u16 = 63_201;
    const BAG: u16 = 63_202;
    const TEETH: u16 = 11_444;
    const BASIC_STRIKE: u32 = 1;
    const INTRICATE_STRIKE: u32 = 2;
    const INTRICATE_STRIKE_SCROLL: u16 = 51_742;
    const CRITICAL_CHANCE: usize = 7;
    const DAY: u32 = 72_000;

    /// A player with an imbuable sword in hand and a bag with the materials.
    fn world(sword_tier: u8) -> GameWorld {
        let _ = crate::io::load_imbuements_xml(std::path::Path::new("data/XML/imbuements.xml"));
        let sword = ItemType {
            id: SWORD,
            imbuement_slots: 2,
            imbuement_types: vec![("critical hit".into(), sword_tier)],
            ..ItemType::default()
        };
        let mut bag = ItemType { id: BAG, max_items: 20, ..ItemType::default() };
        bag.flags.container = true;
        let stackable = [TEETH, 10_311, ITEM_BLANK_IMBUEMENT_SCROLL].map(|id| {
            let mut it = ItemType { id, name: format!("item {id}"), ..ItemType::default() };
            it.flags.stackable = true;
            it
        });
        let scroll = ItemType { id: INTRICATE_STRIKE_SCROLL, ..ItemType::default() };
        use_item_types([sword, bag, scroll].into_iter().chain(stackable));

        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut player = Player::new(PLAYER, PLAYER);
        player.balance = 100_000;
        player.inventory[HAND] = Some(Item::from_type(SWORD, 1));
        let mut bag = Item::from_type(BAG, 1);
        let mut inside = Container::new(BAG.into(), 20);
        inside.items = vec![Item::from_type(TEETH, 15)];
        bag.container = Some(Box::new(inside));
        player.inventory[3] = Some(bag);
        player.add_item_on_stash(TEETH, 30);
        world.players.insert(PLAYER, player);
        let creature = Creature::new(PLAYER, "Mage".into(), CreatureType::Player);
        world.creatures.insert(PLAYER, creature);
        world
    }

    fn player(world: &GameWorld) -> &Player {
        &world.players[&PLAYER]
    }

    fn in_hand(world: &GameWorld) -> Option<(u16, u32)> {
        player(world).inventory[HAND].as_ref()?.get_imbuement(0)
    }

    fn ready(world: &mut GameWorld) {
        world.players.get_mut(&PLAYER).unwrap().next_delayed_action_ms = [0; 4];
    }

    const HAND_POSITION: Position = Position { x: 0xFFFF, y: HAND as u16, z: 0 };

    #[test]
    fn an_imbuement_costs_gold_and_materials_and_gives_its_bonus() {
        let mut world = world(1);
        apply(&mut world, PLAYER, 0, BASIC_STRIKE);
        assert_eq!(in_hand(&world), None, "no window is open");

        open(&mut world, PLAYER, WINDOW_SELECT_ITEM, Some(HAND_POSITION));
        assert!(matches!(player(&world).imbuing, Some(Imbuing::Item(_))));
        apply(&mut world, PLAYER, 0, INTRICATE_STRIKE);
        assert_eq!(in_hand(&world), None, "the sword only takes the first tier");

        ready(&mut world);
        apply(&mut world, PLAYER, 0, BASIC_STRIKE);
        assert_eq!(in_hand(&world), Some((1, DAY)));
        assert_eq!(player(&world).balance, 92_500);
        assert_eq!(player(&world).carried_item_count(TEETH), 0);
        assert_eq!(player(&world).get_stash_item_count(TEETH), 25);
        assert_eq!(player(&world).total_abilities.skills[CRITICAL_CHANCE], 500);
        assert_eq!(player(&world).imbuing, None);

        ready(&mut world);
        open(&mut world, PLAYER, WINDOW_SELECT_ITEM, Some(HAND_POSITION));
        apply(&mut world, PLAYER, 1, BASIC_STRIKE);
        assert_eq!(player(&world).balance, 92_500, "only one of each category");

        ready(&mut world);
        clear(&mut world, PLAYER, 0);
        assert_eq!(in_hand(&world), None);
        assert_eq!(player(&world).balance, 77_500);
        assert_eq!(player(&world).total_abilities.skills[CRITICAL_CHANCE], 0);
    }

    #[test]
    fn a_scroll_is_imbued_and_used_on_an_item() {
        let mut world = world(3);
        let owner = world.players.get_mut(&PLAYER).unwrap();
        owner.add_carried_items(ITEM_BLANK_IMBUEMENT_SCROLL, 1);
        owner.add_carried_items(10_311, 25);
        open(&mut world, PLAYER, WINDOW_SCROLL, None);
        apply(&mut world, PLAYER, 0, INTRICATE_STRIKE);
        assert_eq!(player(&world).carried_item_count(ITEM_BLANK_IMBUEMENT_SCROLL), 0);
        assert_eq!(player(&world).carried_item_count(INTRICATE_STRIKE_SCROLL), 1);
        assert_eq!(player(&world).balance, 40_000);

        let hand = || Some(vec![HAND as u16]);
        let sword = player(&world).inventory[HAND].clone().unwrap();
        use_scroll(&mut world, PLAYER, INTRICATE_STRIKE_SCROLL, &sword, None);
        assert_eq!(in_hand(&world), None, "it has to be carried");
        use_scroll(&mut world, PLAYER, INTRICATE_STRIKE_SCROLL, &sword, hand());
        assert_eq!(in_hand(&world), Some((2, DAY)));
        assert_eq!(player(&world).carried_item_count(INTRICATE_STRIKE_SCROLL), 0);
        let sword = player(&world).inventory[HAND].clone().unwrap();
        use_etcher(&mut world, PLAYER, &sword, hand());
        assert_eq!(in_hand(&world), Some((2, DAY)), "no etcher");
    }

    #[test]
    fn the_bonus_follows_the_item_that_is_worn() {
        let mut world = world(1);
        let mut other = Item::from_type(SWORD, 1);
        other.set_imbuement(0, 1, DAY);
        world.change_carried(PLAYER, |player| player.inventory[HAND] = Some(other));
        assert_eq!(player(&world).total_abilities.skills[CRITICAL_CHANCE], 500);
        world.change_carried(PLAYER, |player| player.inventory[HAND] = Some(Item::from_type(SWORD, 1)));
        assert_eq!(player(&world).total_abilities.skills[CRITICAL_CHANCE], 0);
    }

    #[test]
    fn it_lasts_only_in_a_fight_and_leaves_with_its_bonus() {
        let mut world = world(1);
        let sword = world.players.get_mut(&PLAYER).unwrap().inventory[HAND].as_mut().unwrap();
        sword.set_imbuement(0, 1, 2);
        changed(&mut world, PLAYER);
        pass_time(&mut world);
        assert_eq!(in_hand(&world), Some((1, 2)));

        condition_system::add(&mut world, PLAYER, Condition::new(ConditionType::InFight, 1000));
        pass_time(&mut world);
        assert_eq!(in_hand(&world), Some((1, 1)));
        assert_eq!(player(&world).total_abilities.skills[CRITICAL_CHANCE], 500);
        pass_time(&mut world);
        assert_eq!(in_hand(&world), None);
        assert_eq!(player(&world).total_abilities.skills[CRITICAL_CHANCE], 0);
    }
}
