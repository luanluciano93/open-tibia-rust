//! Beds of the houses: lying down, the offline training dialog and waking up.
//!
//! C++ `BedItem`. Who sleeps is kept in both halves of the bed; the world has an
//! index from the sleeper to the pillow.

use crate::config::{get_boolean, get_float};
use crate::enums::creature::Skill;
use crate::game::cast::EFFECT_POFF;
use crate::game::condition_system::{ms_to_ticks, ConditionType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit::{change_health, change_mana, send_stats, show_effect, show_health};
use crate::game::kv_store::{self, KvValue};
use crate::game::player_save::unix_now;
use crate::items::item::{Item, ItemAttribute, ItemBehavior};
use crate::items::item_type::{get_item_type, ItemType};
use crate::utils::definitions::{CreatureId, Position};
use crate::world::map::Map;

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const EFFECT_SLEEP: u16 = 33;
/// Id of the training dialog; the scripts never see its answer.
pub const TRAINING_WINDOW: u32 = u32::MAX;
const BUTTON_OKAY: u8 = 1;
const ABORTED: &str = "Offline training aborted.";
const SLEPT: &str = "slept";

const TRAININGS: [(&str, Skill); 6] = [
    ("Axe Fighting and Shielding", Skill::Axe),
    ("Club Fighting and Shielding", Skill::Club),
    ("Distance Fighting and Shielding", Skill::Distance),
    ("Fist Fighting and Shielding", Skill::Fist),
    ("Magic Level and Shielding", Skill::MagicLevel),
    ("Sword Fighting and Shielding", Skill::Sword),
];

/// The bed of a tile, with its index there.
fn bed_at(map: &Map, position: Position) -> Option<(usize, Item, &'static ItemType)> {
    let entries = &map.get_tile(&position)?.items;
    entries.iter().enumerate().rev().find_map(|(index, entry)| {
        let kind = get_item_type(entry.type_id).filter(|kind| kind.is_bed())?;
        Some((index, map.full_item(&position, entry), kind))
    })
}

fn partner_position(kind: &ItemType, position: Position) -> Option<Position> {
    let (dx, dy) = kind.bed.partner;
    Some(Position::new(
        position.x.checked_add_signed(dx.into())?,
        position.y.checked_add_signed(dy.into())?,
        position.z,
    ))
}

fn is_whole(kind: &ItemType, partner: &Item) -> bool {
    kind.bed.part_of == partner.type_id
}

/// Who sleeps in the bed and since when.
fn sleep_of(item: &Item) -> Option<(u32, u64)> {
    match item.behavior {
        ItemBehavior::Bed { sleeper_guid, sleep_start, .. } if sleeper_guid != 0 => {
            Some((sleeper_guid, sleep_start))
        }
        _ => None,
    }
}

/// C++ `House::getBedCount`: the whole beds.
pub fn count(world: &GameWorld, house_id: u32) -> u32 {
    let positions = world.house_positions(house_id);
    let map = world.map.read();
    let whole = positions.iter().filter(|position| {
        bed_at(&map, **position).is_some_and(|(_, _, kind)| {
            partner_position(kind, **position)
                .and_then(|partner| bed_at(&map, partner))
                .is_some_and(|(_, partner, _)| is_whole(kind, &partner))
        })
    });
    whole.count() as u32 / 2
}

/// Fill the index of the sleepers with the stored items of the houses.
pub fn find_sleepers(world: &mut GameWorld) {
    let map = world.map.read();
    let pillows = map.house_tile_positions().iter().filter_map(|&(x, y, z)| {
        let position = Position::new(x, y, z);
        let (_, bed, kind) = bed_at(&map, position)?;
        Some((sleep_of(&bed)?.0, position)).filter(|_| kind.bed.pillow)
    });
    world.bed_sleepers = pillows.collect();
}

/// C++ `BedItem::canUse`; the message is for who may not.
fn check_use(world: &GameWorld, id: CreatureId, position: Position) -> Result<Option<u32>, &'static str> {
    const REFUSED: &str = "You cannot use this object.";
    let player = world.players.get(&id).ok_or(REFUSED)?;
    let sleeper = {
        let map = world.map.read();
        let (_, bed, kind) = bed_at(&map, position).ok_or(REFUSED)?;
        if get_boolean("bedsOnlyPremium") && !player.is_premium() {
            return Err("You need a premium account.");
        }
        let partner = partner_position(kind, position).and_then(|partner| bed_at(&map, partner));
        let (_, partner, partner_kind) = partner.ok_or(REFUSED)?;
        let in_place = kind.flags.moveable && partner_kind.flags.moveable;
        if !kind.bed.pillow || !in_place || !is_whole(kind, &partner) {
            return Err(REFUSED);
        }
        sleep_of(&bed).map(|(guid, _)| guid)
    };
    let house = world.map.read().get_tile(&position).and_then(|tile| tile.house_id);
    let house = house.and_then(|house| world.house_system.get_house(house)).ok_or(REFUSED)?;
    let Some(guid) = sleeper.filter(|_| house.owner_guid != player.id) else {
        return Ok(sleeper);
    };
    let sleeper = world.find_house_owner(guid).ok_or(REFUSED)?;
    if house.get_access_level(guid, &sleeper.name) > house.level_of(player) {
        return Err(REFUSED);
    }
    Ok(Some(guid))
}

/// The player used a bed. False when the item there is not one.
pub fn use_bed(world: &mut GameWorld, id: CreatureId, position: Position, item_id: u16) -> bool {
    if !get_item_type(item_id).is_some_and(ItemType::is_bed) || position.x == u16::MAX {
        return false;
    }
    let sleeper = match check_use(world, id, position) {
        Ok(sleeper) => sleeper,
        Err(refusal) => {
            world.send_text_message(id, MESSAGE_FAILURE, refusal);
            return true;
        }
    };
    let Some(player) = world.players.get_mut(&id) else { return true };
    if sleeper.is_some() {
        let guid = player.id;
        if owner_of(world, position) == Some(guid) {
            wake(world, position, None);
        }
        if let Some(position) = world.creatures.get(&id).map(|creature| creature.position) {
            show_effect(world, position, EFFECT_POFF);
        }
        return true;
    }
    player.bed = Some(position);
    if get_boolean("enableOfflineTraining") {
        show_training_window(world, id);
    } else {
        lie_down(world, id);
    }
    true
}

fn owner_of(world: &GameWorld, position: Position) -> Option<u32> {
    let house = world.map.read().get_tile(&position)?.house_id?;
    Some(world.house_system.get_house(house)?.owner_guid)
}

/// C++ `Game::sendOfflineTrainingDialog`.
pub fn show_training_window(world: &mut GameWorld, id: CreatureId) {
    let Some(player) = world.players.get_mut(&id) else { return };
    if player.modal_windows.contains(&TRAINING_WINDOW) {
        return;
    }
    player.modal_windows.push(TRAINING_WINDOW);
    world.send_to_player(
        id,
        WorldToPlayerMessage::ModalWindow {
            id: TRAINING_WINDOW,
            title: "Choose a Skill".into(),
            message: "Please choose a skill:".into(),
            buttons: vec![("Okay".into(), BUTTON_OKAY), ("Cancel".into(), 0)],
            choices: TRAININGS.map(|(name, skill)| (name.into(), skill as u8)).to_vec(),
            default_escape: 1,
            default_enter: 0,
            priority: true,
        },
    );
}

pub fn answer_training_window(world: &mut GameWorld, id: CreatureId, button: u8, choice: u8) {
    if button != BUTTON_OKAY {
        world.send_text_message(id, MESSAGE_EVENT_ADVANCE, ABORTED);
    } else if let Some((_, skill)) = TRAININGS.iter().find(|(_, skill)| *skill as u8 == choice) {
        if lie_down(world, id) {
            set_training(world, id, *skill);
        }
    }
    if let Some(player) = world.players.get_mut(&id) {
        player.bed = None;
    }
}

/// The player walked away from the window.
pub fn abort_training(world: &mut GameWorld, id: CreatureId) {
    let Some(player) = world.players.get_mut(&id) else { return };
    if player.modal_windows.contains(&TRAINING_WINDOW) {
        player.modal_windows.clear();
        player.bed = None;
        world.send_text_message(id, MESSAGE_EVENT_ADVANCE, ABORTED);
    }
}

fn set_training(world: &mut GameWorld, id: CreatureId, skill: Skill) {
    if let Some(player) = world.players.get_mut(&id) {
        player.offline_training_skill = skill as i8;
    }
}

/// C++ `Game::playerStartOfflineTraining`, from the window of the client.
pub fn start_training(world: &mut GameWorld, id: CreatureId, skill: Skill) {
    let Some(player) = world.players.get(&id) else { return };
    if player.bed.is_some() {
        if lie_down(world, id) {
            set_training(world, id, skill);
        } else {
            world.send_text_message(id, MESSAGE_EVENT_ADVANCE, ABORTED);
        }
    } else if player.pz_locked {
        let refusal = "You can not start offline training while in a fight.";
        world.send_text_message(id, MESSAGE_EVENT_ADVANCE, refusal);
    } else {
        set_training(world, id, skill);
        world.log_out(id, false);
    }
}

/// C++ `BedItem::sleep`: into the bed and out of the game.
fn lie_down(world: &mut GameWorld, id: CreatureId) -> bool {
    let Some(player) = world.players.get_mut(&id) else { return false };
    let (guid, sex, name) = (player.id, player.sex, player.name.clone());
    let Some(position) = player.bed.take() else { return false };
    if check_use(world, id, position) != Ok(None) {
        return false;
    }
    let start = unix_now();
    change_bed(world, position, |bed, kind| {
        bed.behavior = ItemBehavior::Bed { sleep_partner_id: 0, sleep_start: start, sleeper_guid: guid };
        bed.set_attribute_string(ItemAttribute::Description, format!("{name} is sleeping there."));
        match kind.bed.used_by(sex) {
            0 => kind.bed.free,
            used => used,
        }
    });
    world.bed_sleepers.insert(guid, position);
    world.teleport_player(id, position);
    show_effect(world, position, EFFECT_SLEEP);
    world.log_out(id, false);
    true
}

/// C++ `BedItem::wakeUp`. A sleeper who is not in the game rests when it returns.
pub(crate) fn wake(world: &mut GameWorld, position: Position, sleeper: Option<CreatureId>) {
    let Some((guid, start)) = bed_at(&world.map.read(), position).and_then(|(_, bed, _)| sleep_of(&bed)) else {
        return;
    };
    let slept = unix_now().saturating_sub(start);
    match sleeper {
        Some(id) => rest(world, id, slept),
        None => {
            let store = kv_store::scoped("player").scoped(&guid.to_string());
            store.set(SLEPT, KvValue::Int(slept.min(i32::MAX as u64) as _));
        }
    }
    world.bed_sleepers.remove(&guid);
    change_bed(world, position, |bed, kind| {
        bed.behavior = ItemBehavior::Bed { sleep_partner_id: 0, sleep_start: 0, sleeper_guid: 0 };
        bed.set_attribute_string(ItemAttribute::Description, "Nobody is sleeping there.".into());
        kind.bed.free
    });
}

/// The player is back in the game.
pub fn log_in(world: &mut GameWorld, id: CreatureId) {
    let Some(guid) = world.players.get(&id).map(|player| player.id) else { return };
    if let Some(KvValue::Int(slept)) = kv_store::scoped("player").scoped(&guid.to_string()).remove(SLEPT) {
        rest(world, id, slept as u64);
    }
    if let Some(position) = world.bed_sleepers.remove(&guid) {
        let still_there = bed_at(&world.map.read(), position)
            .is_some_and(|(_, bed, _)| sleep_of(&bed).is_some_and(|(sleeper, _)| sleeper == guid));
        if still_there {
            wake(world, position, Some(id));
        }
    }
}

/// Everybody out of the beds of a house that changes hands.
pub fn wake_house(world: &mut GameWorld, house_id: u32) {
    let positions = world.house_positions(house_id);
    let beds: Vec<Position> =
        world.bed_sleepers.values().copied().filter(|position| positions.contains(position)).collect();
    for position in beds {
        wake(world, position, None);
    }
}

/// C++ `BedItem::regeneratePlayer`.
fn rest(world: &mut GameWorld, id: CreatureId, slept: u64) {
    const SECONDS_PER_GAIN: u64 = 30;
    const SECONDS_PER_SOUL: u64 = 15 * 60;
    if let Some(creature) = world.creatures.get_mut(&id) {
        let food = creature.conditions.iter_mut().find(|condition| {
            condition.condition_type == ConditionType::Regeneration && condition.condition_id == -1
        });
        if let Some(food) = food {
            let one_second = ms_to_ticks(1000);
            let seconds = u64::from(food.ticks_remaining / one_second).min(slept);
            let gains = seconds / SECONDS_PER_GAIN;
            let eaten = (gains * SECONDS_PER_GAIN) as u32 * one_second;
            food.ticks_remaining = food.ticks_remaining.saturating_sub(eaten);
            let gain = |rate| (gains as f64 * get_float(rate)) as i32;
            change_health(world, id, gain("rateHealthRegen"));
            change_mana(world, id, gain("rateManaRegen"));
        }
    }
    if let Some(player) = world.players.get_mut(&id) {
        player.change_soul((slept / SECONDS_PER_SOUL).min(i32::MAX as u64) as i32);
    }
    show_health(world, id);
    send_stats(world, id);
}

/// Change both halves of a bed. `change` answers the item it becomes, or 0.
fn change_bed(world: &mut GameWorld, position: Position, change: impl Fn(&mut Item, &ItemType) -> u16) {
    let partner = bed_at(&world.map.read(), position).and_then(|(_, _, kind)| partner_position(kind, position));
    for position in [Some(position), partner].into_iter().flatten() {
        let items = {
            let map = world.map.read();
            let Some((index, _, kind)) = bed_at(&map, position) else { continue };
            let Some(tile) = map.get_tile(&position) else { continue };
            let mut items: Vec<Item> = tile.items.iter().map(|entry| map.full_item(&position, entry)).collect();
            let becomes = change(&mut items[index], kind);
            if get_item_type(becomes).is_some_and(ItemType::is_bed) {
                items[index].type_id = becomes;
            }
            items
        };
        world.map.write().set_ground(&position, &items);
        world.decay_system.resync_position(position, &items);
        crate::game::ground_containers::refresh_windows(world, position);
        crate::game::monster_death::show_tile(world, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::house_system::House;
    use crate::items::item_type::{use_item_types, BedType};
    use crate::world::tile::{Tile, TileItem};
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    const OWNER: CreatureId = 0x1000_0001;
    const GUEST: CreatureId = 0x1000_0002;
    const PILLOW: Position = Position { x: 100, y: 100, z: 7 };
    const BLANKET: Position = Position { x: 100, y: 101, z: 7 };
    const DOOR: Position = Position { x: 101, y: 100, z: 7 };

    /// A house with a bed; beds 10/11 are free and 20/21 are in use.
    fn world() -> GameWorld {
        use_item_types([(10, true, 11, 20), (11, false, 10, 21), (20, true, 21, 0), (21, false, 20, 0)].map(
            |(id, pillow, part_of, used)| {
                let mut kind = ItemType { id, ..ItemType::default() };
                kind.flags.bed = true;
                kind.flags.moveable = true;
                let free = if id >= 20 { id - 10 } else { 0 };
                let partner = if pillow { (0, 1) } else { (0, -1) };
                kind.bed = BedType { pillow, part_of, partner, male: used, female: used, free };
                kind
            },
        ));
        let mut world = GameWorld::default();
        for (position, bed) in [(PILLOW, Some(10)), (BLANKET, Some(11)), (DOOR, None)] {
            let mut tile = Tile::new(position);
            tile.house_id = Some(1);
            tile.items = bed.map(TileItem::new).into_iter().collect();
            world.map.write().set_tile(tile);
        }
        world.house_system.insert_house(House { id: 1, owner_guid: 5, new_owner: -1, ..House::default() });
        world
    }

    fn enter(world: &mut GameWorld, id: CreatureId, guid: u32) -> UnboundedReceiver<WorldToPlayerMessage> {
        let mut player = Player::new(guid, 1);
        player.creature_id = id;
        player.name = format!("Player {guid}");
        player.premium_ends = i64::MAX;
        let mut creature = Creature::new(id, player.name.clone(), CreatureType::Player);
        creature.position = DOOR;
        world.players.insert(id, player);
        world.creatures.insert(id, creature);
        world.guid_to_cid.insert(guid, id);
        let (sender, receiver) = unbounded_channel();
        world.player_senders.insert(id, sender.into());
        receiver
    }

    fn kinds(world: &GameWorld) -> [u16; 2] {
        [PILLOW, BLANKET].map(|position| bed_at(&world.map.read(), position).expect("bed").1.type_id)
    }

    #[test]
    fn the_player_chooses_a_skill_and_sleeps() {
        let mut world = world();
        let mut messages = enter(&mut world, OWNER, 5);
        assert!(use_bed(&mut world, OWNER, PILLOW, 10));
        let shown = std::iter::from_fn(|| messages.try_recv().ok())
            .any(|message| matches!(message, WorldToPlayerMessage::ModalWindow { id: TRAINING_WINDOW, .. }));
        assert!(shown);
        answer_training_window(&mut world, OWNER, BUTTON_OKAY, Skill::Sword as u8);
        assert_eq!(kinds(&world), [20, 21]);
        assert_eq!(world.players[&OWNER].offline_training_skill, Skill::Sword as i8);
        assert_eq!(world.creatures[&OWNER].position, PILLOW);
        assert_eq!(world.bed_sleepers.get(&5), Some(&PILLOW));
        assert!(std::iter::from_fn(|| messages.try_recv().ok())
            .any(|message| matches!(message, WorldToPlayerMessage::Kick { .. })));

        // The index comes back from the stored items.
        world.bed_sleepers.clear();
        find_sleepers(&mut world);
        assert_eq!(world.bed_sleepers.get(&5), Some(&PILLOW));
        log_in(&mut world, OWNER);
        assert_eq!(kinds(&world), [10, 11]);
        assert!(world.bed_sleepers.is_empty());
    }

    #[test]
    fn cancelling_keeps_the_player_awake() {
        let mut world = world();
        let _messages = enter(&mut world, OWNER, 5);
        use_bed(&mut world, OWNER, PILLOW, 10);
        answer_training_window(&mut world, OWNER, 0, 0);
        assert_eq!((kinds(&world), world.players[&OWNER].bed), ([10, 11], None));
        // Only the pillow is used.
        assert!(check_use(&world, OWNER, BLANKET).is_err());
    }

    #[test]
    fn only_the_owner_wakes_somebody_else() {
        let mut world = world();
        let _guest = enter(&mut world, GUEST, 6);
        world.players.get_mut(&GUEST).expect("guest").bed = Some(PILLOW);
        assert!(lie_down(&mut world, GUEST));
        let _other = enter(&mut world, 0x1000_0003, 7);
        use_bed(&mut world, 0x1000_0003, PILLOW, 20);
        assert_eq!(kinds(&world), [20, 21]);
        let _owner = enter(&mut world, OWNER, 5);
        use_bed(&mut world, OWNER, PILLOW, 20);
        assert_eq!(kinds(&world), [10, 11]);
        assert!(world.bed_sleepers.is_empty());
    }

    #[test]
    fn sleep_gives_health_for_the_food_eaten() {
        let mut world = world();
        let _messages = enter(&mut world, OWNER, 5);
        let creature = world.creatures.get_mut(&OWNER).expect("creature");
        (creature.health, creature.health_max) = (50, 500);
        let mut food = crate::game::condition_system::Condition::new(ConditionType::Regeneration, ms_to_ticks(90_000));
        food.condition_id = -1;
        creature.conditions = vec![food];
        rest(&mut world, OWNER, 65);
        let creature = &world.creatures[&OWNER];
        assert_eq!(creature.health, 52);
        assert_eq!(creature.conditions[0].ticks_remaining, ms_to_ticks(30_000));
    }
}
