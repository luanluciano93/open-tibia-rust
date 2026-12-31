//! The reward chest: what each player earned from the reward bosses.
//!
//! C++ side: `RewardChest`, `Reward`, `Game::playerRewardChestCollect` and the
//! part of `Actions::internalUseItem` about them. A reward is a container of
//! `Player::rewards`, known by the time in its date attribute.

use crate::creatures::player::Player;
use crate::enums::item::ItemAttribute;
use crate::game::container_windows::{ITEM_REWARD_CHEST, ITEM_REWARD_CONTAINER};
use crate::game::game::{GameWorld, PlayerToWorldMessage};
use crate::game::ground_containers::corpse_owner;
use crate::game::quick_loot::Collected;
use crate::game::use_target::walk_and_then;
use crate::items::item::Item;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const GROUP_GAMEMASTER: u8 = 4;
/// Owner of the corpse of a reward boss, see `Container:registerReward`.
pub const REWARD_CORPSE_OWNER: CreatureId = i32::MAX as CreatureId;

const CHEST_IS_EMPTY: &str = "The chest is currently empty. You did not take part in any battles in the last seven days or already claimed your reward.";
const ALREADY_CLAIMED: &str = "You already claimed your reward.";
const NOT_POSSIBLE: &str = "Sorry, not possible.";
const TOO_HEAVY: &str = "This object is too heavy for you to carry.";

pub fn id_of(reward: &Item) -> i64 {
    reward.get_attribute_int(ItemAttribute::Date).unwrap_or(0)
}

fn is_empty(reward: &Item) -> bool {
    reward.container.as_ref().is_none_or(|container| container.items.is_empty())
}

impl Player {
    pub fn reward(&self, id: i64) -> Option<&Item> {
        self.rewards.iter().find(|reward| id_of(reward) == id)
    }

    pub fn reward_mut(&mut self, id: i64) -> Option<&mut Item> {
        self.rewards.iter_mut().find(|reward| id_of(reward) == id)
    }

    /// The reward of a fight, made when the player has none of it yet.
    pub fn add_reward(&mut self, id: i64) {
        if self.reward(id).is_none() {
            let mut reward = Item::from_type(ITEM_REWARD_CONTAINER, 1);
            let _ = reward.ensure_container();
            reward.set_attribute_int(ItemAttribute::Date, id);
            // The newest comes first.
            self.rewards.insert(0, reward);
        }
    }

    /// What goes to the database: rewards last a week.
    pub fn lasting_rewards(&self, now_ms: i64) -> Vec<Item> {
        const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;
        let lasts = |reward: &&Item| !is_empty(reward) && now_ms - id_of(reward) <= WEEK_MS;
        self.rewards.iter().filter(lasts).cloned().collect()
    }
}

/// Use what is about rewards: the chest, the corpse of a boss and the reward
/// inside of it. Returns false when the item is something else, or only a
/// container to open.
pub fn use_item(world: &mut GameWorld, id: CreatureId, item: &Item, window: u8, at: Position) -> bool {
    let Some(player) = world.players.get_mut(&id) else { return false };
    let reward_id = id_of(item);
    let refusal = if item.type_id == ITEM_REWARD_CHEST {
        if !player.has_reward_window() {
            player.rewards.retain(|reward| !is_empty(reward));
        }
        if !player.rewards.is_empty() {
            world.open_reward_window(id, None, window, at);
            return true;
        }
        CHEST_IS_EMPTY
    } else if item.type_id == ITEM_REWARD_CONTAINER {
        match player.reward(reward_id) {
            None => "This is impossible.",
            Some(reward) if is_empty(reward) => ALREADY_CLAIMED,
            Some(_) => {
                world.open_reward_window(id, Some(reward_id), window, at);
                return true;
            }
        }
    } else if corpse_owner(item) == REWARD_CORPSE_OWNER {
        match player.reward(reward_id) {
            _ if player.group_id == GROUP_GAMEMASTER => "You can't open this corpse, because you are an Admin.",
            None => "You are not the owner.",
            Some(reward) if is_empty(reward) => ALREADY_CLAIMED,
            Some(_) => return false,
        }
    } else {
        return false;
    };
    world.send_text_message(id, MESSAGE_FAILURE, refusal);
    true
}

/// 0xFF: take everything out of the chest at `position`.
pub fn collect(world: &mut GameWorld, id: CreatureId, position: Position, item_id: u16) {
    if !crate::config::get_boolean("rewardChestCollectEnabled") {
        return;
    }
    let there = world.map.read().get_tile(&position).is_some_and(|tile| {
        tile.items.iter().any(|item| item.type_id == item_id)
    });
    if item_id != ITEM_REWARD_CHEST || !there {
        world.send_text_message(id, MESSAGE_FAILURE, NOT_POSSIBLE);
        return;
    }
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else { return };
    if at.z != position.z || at.distance_to(&position) > 1 {
        walk_and_then(world, id, position, PlayerToWorldMessage::RewardChestCollect { player_id: id, position, item_id });
        return;
    }
    if world.players.get(&id).is_none_or(|player| player.rewards.is_empty()) {
        world.send_text_message(id, MESSAGE_FAILURE, CHEST_IS_EMPTY);
        return;
    }
    let most = crate::config::get_integer("rewardChestMaxCollectItems");
    let most = usize::try_from(most).ok().filter(|most| *most != 0).unwrap_or(usize::MAX);
    let taken = world.change_carried(id, |player| player.change_held(|player| take_rewards(player, most)));
    let Some(taken) = taken else { return };
    let Taken { moved, total, too_heavy, stopped } = taken;
    if too_heavy {
        world.send_text_message(id, MESSAGE_FAILURE, TOO_HEAVY);
    }
    let limit = if stopped { format!("You can only collect {most} items at a time. ") } else { String::new() };
    let text = format!("{limit}{moved} of {total} objects were picked up.");
    world.send_text_message(id, MESSAGE_EVENT_ADVANCE, &text);
    if moved == 0 {
        world.send_text_message(id, MESSAGE_FAILURE, NOT_POSSIBLE);
    }
    world.send_depot_windows(id);
}

#[derive(Debug, Default, PartialEq)]
struct Taken {
    moved: usize,
    total: usize,
    too_heavy: bool,
    /// There was more than one time takes.
    stopped: bool,
}

/// Each item goes to the loot container of its category.
fn take_rewards(player: &mut Player, most: usize) -> Taken {
    let mut rewards = std::mem::take(&mut player.rewards);
    let contents = |reward: &Item| reward.container.as_ref().map_or(0, |container| container.items.len());
    let mut taken = Taken { total: rewards.iter().map(contents).sum(), ..Taken::default() };
    'rewards: for reward in &mut rewards {
        let Some(container) = reward.container.as_mut() else { continue };
        let mut index = 0;
        while index < container.items.len() {
            if taken.moved == most {
                taken.stopped = true;
                break 'rewards;
            }
            match player.collect(&mut container.items[index], true) {
                Collected::All => {
                    container.items.remove(index);
                    taken.moved += 1;
                }
                Collected::TooHeavy => {
                    taken.too_heavy = true;
                    break 'rewards;
                }
                Collected::NoRoom | Collected::NotPossible => index += 1,
            }
        }
    }
    player.rewards = rewards;
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::game::WorldToPlayerMessage;
    use crate::items::container::{Container, ContainerId};
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::world::tile::{Tile, TileItem};

    const ID: CreatureId = 0x1000_0001;
    const SWORD: u16 = 100;
    const BACKPACK: u16 = 101;
    const HERE: Position = Position { x: 100, y: 100, z: 7 };
    const FIGHT: i64 = 5_000;

    fn world() -> (GameWorld, tokio::sync::mpsc::UnboundedReceiver<WorldToPlayerMessage>) {
        let mut sword = ItemType::new(SWORD);
        sword.flags.pickupable = true;
        let container = |id, max_items| {
            let mut kind = ItemType { max_items, ..ItemType::new(id) };
            (kind.flags.container, kind.flags.pickupable) = (true, true);
            kind
        };
        use_item_types([
            sword,
            container(BACKPACK, 20),
            container(ITEM_REWARD_CHEST, 32),
            container(ITEM_REWARD_CONTAINER, 32),
        ]);
        let mut world = GameWorld::default();
        let mut tile = Tile::new(HERE);
        tile.items.push(TileItem::new(ITEM_REWARD_CHEST));
        world.map.write().set_tile(tile);
        let mut player = Player::new(ID, 1);
        (player.capacity, player.max_capacity) = (100_000, 100_000);
        let mut backpack = Item::from_type(BACKPACK, 1);
        backpack.container = Some(Box::new(Container::new(BACKPACK.into(), 20)));
        player.inventory[3] = Some(backpack);
        player.quickloot_fallback = 1;
        world.players.insert(ID, player);
        let mut creature = Creature::new(ID, "Hunter".into(), CreatureType::Player);
        creature.position = HERE;
        world.add_creature(creature);
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(ID, sender);
        (world, receiver)
    }

    fn earn(world: &mut GameWorld, fight: i64, swords: usize) {
        let player = world.players.get_mut(&ID).unwrap();
        player.add_reward(fight);
        let reward = player.reward_mut(fight).unwrap().container.as_mut().unwrap();
        reward.items.extend((0..swords).map(|_| Item::from_type(SWORD, 1)));
    }

    fn texts(receiver: &mut tokio::sync::mpsc::UnboundedReceiver<WorldToPlayerMessage>) -> Vec<String> {
        std::iter::from_fn(|| receiver.try_recv().ok())
            .filter_map(|message| match message {
                WorldToPlayerMessage::TextMessage { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_corpse_of_a_boss_opens_for_who_fought() {
        let (mut world, mut receiver) = world();
        let mut corpse = Item::from_type(BACKPACK, 1);
        corpse.set_attribute_int(ItemAttribute::Date, FIGHT);
        corpse.set_attribute_int(ItemAttribute::CorpseOwner, REWARD_CORPSE_OWNER.into());
        assert!(use_item(&mut world, ID, &corpse, 0, Position::default()));
        assert_eq!(texts(&mut receiver), ["You are not the owner."]);
        earn(&mut world, FIGHT, 0);
        assert!(use_item(&mut world, ID, &corpse, 0, Position::default()));
        assert_eq!(texts(&mut receiver), [ALREADY_CLAIMED]);
        earn(&mut world, FIGHT, 1);
        assert!(!use_item(&mut world, ID, &corpse, 0, Position::default()), "it opens like any container");

        // The reward lying in it shows what this player earned.
        let mut proxy = Item::from_type(ITEM_REWARD_CONTAINER, 1);
        proxy.set_attribute_int(ItemAttribute::Date, FIGHT);
        assert!(use_item(&mut world, ID, &proxy, 0, Position::default()));
        let player = &world.players[&ID];
        let window = player.open_containers.values().next().unwrap();
        assert_eq!((window.item_id, window.items.len()), (ITEM_REWARD_CONTAINER.into(), 1));
    }

    /// The reward inside of the corpse of a boss lies where the corpse does.
    #[test]
    fn a_reward_from_a_corpse_closes_only_when_the_player_leaves() {
        let (mut world, _receiver) = world();
        earn(&mut world, FIGHT, 2);
        let mut corpse = Container::new(BACKPACK.into(), 20);
        let mut reward = Item::from_type(ITEM_REWARD_CONTAINER, 1);
        reward.set_attribute_int(ItemAttribute::Date, FIGHT);
        (corpse.items, corpse.position) = (vec![reward], Some(HERE));
        let player = world.players.get_mut(&ID).unwrap();
        player.open_containers.insert(3, corpse);
        crate::game::item_system::handle_use_item(&mut world, ID, Position::in_window(3, 0), ITEM_REWARD_CONTAINER, 0, 4);
        let swords = |world: &GameWorld| world.players[&ID].open_containers.get(&4).map(|window| window.items.len());
        assert_eq!(swords(&world), Some(2));
        let step = |x| Position { x, ..HERE };
        crate::game::ground_containers::close_far_windows(&mut world, ID, step(101));
        assert_eq!(swords(&world), Some(2));
        crate::game::ground_containers::close_far_windows(&mut world, ID, step(102));
        assert_eq!(swords(&world), None);
    }

    #[test]
    fn what_leaves_the_windows_leaves_the_chest() {
        let (mut world, mut receiver) = world();
        let chest = Item::from_type(ITEM_REWARD_CHEST, 1);
        assert!(use_item(&mut world, ID, &chest, 0, Position::default()));
        assert_eq!(texts(&mut receiver), [CHEST_IS_EMPTY]);
        earn(&mut world, FIGHT, 2);
        earn(&mut world, FIGHT + 1, 1);
        assert!(use_item(&mut world, ID, &chest, 0, Position::default()));
        // The older one, in a window of its own.
        world.tick_count += 20;
        world.handle_message(PlayerToWorldMessage::UseItem {
            player_id: ID,
            pos: Position::new(0xFFFF, 0x40, 1),
            sprite_id: ITEM_REWARD_CONTAINER,
            stack_pos: 1,
            index: 1,
        });
        assert_eq!(world.players[&ID].open_containers.len(), 2);
        world.tick_count += 20;
        world.handle_message(PlayerToWorldMessage::MoveObject {
            player_id: ID,
            from_pos: Position::new(0xFFFF, 0x41, 0),
            from_sprite: SWORD,
            from_stack: 0,
            to_pos: Position::new(0xFFFF, 3, 0),
            to_sprite: 0,
            to_stack: 0,
            count: 1,
        });
        assert_eq!(texts(&mut receiver), Vec::<String>::new());
        let player = &world.players[&ID];
        assert_eq!(player.reward(FIGHT).unwrap().container.as_ref().unwrap().items.len(), 1);
        assert_eq!(player.carried_item_count(SWORD), 1);
        // Nothing is put there.
        let cid = ContainerId::try_from(1).unwrap().value();
        world.handle_message(PlayerToWorldMessage::MoveObject {
            player_id: ID,
            from_pos: Position::new(0xFFFF, 3, 0),
            from_sprite: BACKPACK,
            from_stack: 0,
            to_pos: Position::new(0xFFFF, 0x40 | u16::from(cid), 0),
            to_sprite: 0,
            to_stack: 0,
            count: 1,
        });
        assert!(world.players[&ID].inventory[3].is_some());
    }

    #[test]
    fn collecting_takes_all_that_fits() {
        let (mut world, mut receiver) = world();
        earn(&mut world, FIGHT, 3);
        let taken = world.change_carried(ID, |player| take_rewards(player, 2)).unwrap();
        assert_eq!(taken, Taken { moved: 2, total: 3, too_heavy: false, stopped: true });
        let taken = world.change_carried(ID, |player| take_rewards(player, 2)).unwrap();
        assert_eq!(taken, Taken { moved: 1, total: 1, too_heavy: false, stopped: false });
        assert_eq!(world.players[&ID].carried_item_count(SWORD), 3);
        let _ = texts(&mut receiver);
    }

    #[test]
    fn rewards_last_a_week() {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let (mut world, _receiver) = world();
        earn(&mut world, FIGHT, 1);
        earn(&mut world, FIGHT + DAY, 1);
        earn(&mut world, FIGHT + 2 * DAY, 0);
        let player = &world.players[&ID];
        assert_eq!(player.lasting_rewards(FIGHT + DAY).len(), 2);
        assert_eq!(player.lasting_rewards(FIGHT + 7 * DAY + 1).len(), 1);
        assert!(player.lasting_rewards(FIGHT + 8 * DAY + 1).is_empty());
    }
}
