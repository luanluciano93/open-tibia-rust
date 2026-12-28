//! Outfits and mounts: the window, the choice (0xD3) and the mount key.
//!
//! C++ `ProtocolGame::sendOutfitWindow`, `parseSetOutfit`,
//! `Game::playerChangeOutfit` and `Player::toggleMount`.

use rand::seq::SliceRandom;

use crate::game::condition_system::ConditionType;
use crate::game::game::GameWorld;
use crate::game::WorldToPlayerMessage;
use crate::io::xml::{familiars_of, get_all_mounts, get_outfits_for_sex, MountData};
use crate::lua::event_dispatch::run_module;
use crate::lua::refs::{can_player_wear_outfit, has_player_mount, outfit_addons};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::creatures::player::combat_state::now_ms;
use crate::creatures::player::Player;
use crate::utils::constants::PSTRG_MOUNTS_CURRENTMOUNT;
use crate::utils::definitions::{CreatureId, Outfit};

pub const OPCODE: u8 = 0xD3;

/// Looks of the staff, which ride nothing.
const SUPPORT_OUTFITS: [(u16, &str); 3] =
    [(75, "Gamemaster"), (266, "Customer Support"), (302, "Community Manager")];
const MESSAGE_FAILURE: u8 = 21;
const TOGGLE_MOUNT_MS: i64 = 3000;

/// How the window shows an outfit or a mount.
mod mode {
    pub const OWNED: u8 = 0;
    pub const STORE: u8 = 1;
    pub const GOLDEN: u8 = 2;
    pub const ROYAL: u8 = 3;
}

fn is_support(look_type: u16) -> bool {
    SUPPORT_OUTFITS.iter().any(|(support, _)| *support == look_type)
}

/// Addons and mode of an outfit in the window, `None` to leave it out.
fn window_entry(player: &Player, outfit: &crate::io::xml::OutfitData) -> Option<(u8, u8)> {
    const WITHOUT_ADDONS: std::ops::RangeInclusive<u16> = 962..=975;
    if let Some(addons) = outfit_addons(player, outfit) {
        return Some((addons, mode::OWNED));
    }
    match outfit.look_type {
        1210 | 1211 => Some((3, mode::GOLDEN)),
        1456 | 1457 => Some((3, mode::ROYAL)),
        look if outfit.from_store => Some((if WITHOUT_ADDONS.contains(&look) { 0 } else { 3 }, mode::STORE)),
        _ => None,
    }
}

fn current_mount(player: &Player) -> Option<&'static MountData> {
    let id = player.get_storage(PSTRG_MOUNTS_CURRENTMOUNT);
    get_all_mounts().iter().find(|mount| i32::from(mount.id) == id)
}

pub fn show_window(world: &GameWorld, id: CreatureId) {
    let Some(player) = world.players.get(&id) else { return };
    let mut outfit = player.outfit;
    let mounted = outfit.look_mount != 0 && !is_support(outfit.look_type);
    outfit.look_mount = 0;
    if !is_support(outfit.look_type) {
        outfit.look_mount = current_mount(player).map_or(0, |mount| mount.client_id);
    }

    let mut outfits: Vec<(u16, &str, u8, u8)> = Vec::new();
    if player.is_access() && crate::config::get_boolean("enableSupportOutfit") {
        outfits.extend(SUPPORT_OUTFITS.map(|(look, name)| (look, name, 0, mode::OWNED)));
    }
    let known = get_outfits_for_sex(player.sex as u8);
    outfits.extend(known.iter().filter_map(|outfit| {
        let (addons, mode) = window_entry(player, outfit)?;
        Some((outfit.look_type, outfit.name.as_str(), addons, mode))
    }));
    let mounts: Vec<(u16, &str, u8)> = get_all_mounts()
        .iter()
        .filter_map(|mount| {
            let mode = match has_player_mount(player, mount.id) {
                true => mode::OWNED,
                false if mount.from_store => mode::STORE,
                false => return None,
            };
            Some((mount.client_id, mount.name.as_str(), mode))
        })
        .collect();
    let familiars: Vec<(u16, &str, u8)> =
        familiars_of(player).map(|familiar| (familiar.look_type, familiar.name.as_str(), 0)).collect();

    let mut msg = OutputMessage::new();
    let random = player.randomize_mount != 0;
    send::send_outfit_window(
        &mut msg,
        &outfit,
        player.active_familiar,
        &outfits,
        &mounts,
        &familiars,
        mounted,
        random,
    );
    world.send_raw(id, &msg);
}

/// The hireling module of the datapack gets the packet first. It reads the
/// packet when the outfit is for a hireling, and otherwise leaves it alone:
/// then the outfit is for the player.
pub fn receive(world: &mut GameWorld, id: CreatureId, data: &[u8]) {
    let read = world.lua.as_ref().and_then(|lua| run_module(lua, id, OPCODE, data));
    if read.unwrap_or(0) > 0 {
        return;
    }
    if let Some(message) = crate::server::protocol::game_loop::outfit_message(id, data) {
        world.handle_message(message);
    }
}

pub fn change(world: &mut GameWorld, id: CreatureId, mut outfit: Outfit, mounted: bool, random: bool) {
    let Some(player) = world.players.get(&id) else { return };
    let Some(creature) = world.creatures.get(&id) else { return };
    if !crate::config::get_boolean("allowChangeOutfit")
        || !can_player_wear_outfit(player, outfit.look_type, outfit.look_addons)
    {
        return;
    }
    let rides = mounted
        && !is_support(creature.outfit.look_type)
        && get_outfits_for_sex(player.sex as u8).iter().any(|known| known.look_type == outfit.look_type);
    let random = random && rides;
    let mut mount = None;
    if rides && outfit.look_mount != 0 {
        mount = if random {
            random_mount(player)
        } else {
            owned_mounts(player).find(|mount| mount.client_id == outfit.look_mount)
        };
        if mount.is_none() {
            return;
        }
    }
    let on_foot = world.map.read().get_tile(&creature.position).is_some_and(|tile| tile.flags.protection_zone)
        && !crate::config::get_boolean("toggleMountInProtectionZone");
    outfit.look_mount = mount.filter(|_| !on_foot).map_or(0, |mount| mount.client_id);

    let Some(player) = world.players.get_mut(&id) else { return };
    player.outfit = outfit;
    player.randomize_mount = random.into();
    if let Some(mount) = mount {
        player.set_storage(PSTRG_MOUNTS_CURRENTMOUNT, mount.id.into());
    }
    show(world, id);
}

fn owned_mounts(player: &Player) -> impl Iterator<Item = &'static MountData> + '_ {
    get_all_mounts().iter().filter(|mount| has_player_mount(player, mount.id))
}

fn random_mount(player: &Player) -> Option<&'static MountData> {
    owned_mounts(player).collect::<Vec<_>>().choose(&mut rand::thread_rng()).copied()
}

/// Show the outfit the player chose, with what the mount brings. It waits for
/// the end of a condition that changes the looks.
fn show(world: &mut GameWorld, id: CreatureId) {
    let Some(outfit) = world.players.get(&id).map(|player| player.outfit) else { return };
    let Some(creature) = world.creatures.get_mut(&id) else { return };
    if creature.has_active_condition(ConditionType::Outfit) {
        return;
    }
    creature.outfit = outfit;
    let position = creature.position;
    world.broadcast_in_range(&position, 9, 7, WorldToPlayerMessage::CreatureOutfit { creature_id: id, outfit });
    world.update_mount_light(id);
    world.refresh_creature_speed(id);
}

fn is_mounted(world: &GameWorld, id: CreatureId) -> bool {
    world.players.get(&id).is_some_and(|player| player.outfit.look_mount != 0)
}

/// C++ `Player::toggleMount`.
pub fn toggle_mount(world: &mut GameWorld, id: CreatureId, mount: bool) -> bool {
    let done = try_toggle(world, id, mount);
    if let Err(Some(refusal)) = done {
        world.send_text_message(id, MESSAGE_FAILURE, refusal);
    }
    done.is_ok()
}

fn try_toggle(world: &mut GameWorld, id: CreatureId, mount: bool) -> Result<(), Option<&'static str>> {
    let player = world.players.get(&id).ok_or(None)?;
    let creature = world.creatures.get(&id).ok_or(None)?;
    let waited = now_ms() - player.last_toggle_mount_ms;
    if waited < TOGGLE_MOUNT_MS && !player.was_mounted {
        return Err(Some("You are exhausted."));
    }
    if is_support(creature.outfit.look_type) || mount == is_mounted(world, id) {
        return Err(None);
    }
    let mut chosen = None;
    if mount {
        let protected = || {
            world.map.read().get_tile(&creature.position).is_some_and(|tile| tile.flags.protection_zone)
        };
        if !mounts_in_protection_zone(player) && protected() {
            return Err(Some("This action is not permitted in a protection zone."));
        }
        let known = get_outfits_for_sex(player.sex as u8);
        if !known.iter().any(|outfit| outfit.look_type == player.outfit.look_type) {
            return Err(None);
        }
        let current = match current_mount(player) {
            Some(_) if player.randomize_mount != 0 => random_mount(player),
            current => current.filter(|mount| has_player_mount(player, mount.id)),
        };
        let Some(current) = current else {
            if let Some(player) = world.players.get_mut(&id) {
                player.set_storage(PSTRG_MOUNTS_CURRENTMOUNT, 0);
            }
            show_window(world, id);
            return Err(None);
        };
        if creature.has_active_condition(ConditionType::Outfit) {
            return Err(Some("Sorry, not possible."));
        }
        chosen = Some(current);
    }
    let player = world.players.get_mut(&id).ok_or(None)?;
    player.last_toggle_mount_ms = now_ms();
    player.outfit.look_mount = chosen.map_or(0, |mount| mount.client_id);
    if let Some(mount) = chosen {
        player.set_storage(PSTRG_MOUNTS_CURRENTMOUNT, mount.id.into());
    }
    show(world, id);
    Ok(())
}

fn mounts_in_protection_zone(player: &Player) -> bool {
    player.is_access() || crate::config::get_boolean("toggleMountInProtectionZone")
}

/// Everybody walks in a protection zone.
pub fn enter_protection_zone(world: &mut GameWorld, id: CreatureId) {
    if world.players.get(&id).is_some_and(|player| !mounts_in_protection_zone(player)) {
        dismount_for_now(world, id);
    }
}

/// The player rides again with `mount_again`.
pub fn dismount_for_now(world: &mut GameWorld, id: CreatureId) {
    if !is_mounted(world, id) {
        return;
    }
    if let Some(player) = world.players.get_mut(&id) {
        player.outfit.look_mount = 0;
        player.was_mounted = true;
    }
    show(world, id);
}

pub fn mount_again(world: &mut GameWorld, id: CreatureId) {
    if world.players.get(&id).is_some_and(|player| player.was_mounted) && toggle_mount(world, id, true) {
        if let Some(player) = world.players.get_mut(&id) {
            player.was_mounted = false;
        }
    }
}

/// `playerAlwaysLoginMounted`.
pub fn log_in(world: &mut GameWorld, id: CreatureId) {
    let rides = world.players.get(&id).is_some_and(|player| player.get_storage(PSTRG_MOUNTS_CURRENTMOUNT) > 0);
    if rides && crate::config::get_boolean("playerAlwaysLoginMounted") {
        toggle_mount(world, id, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;
    use crate::world::tile::Tile;

    const ID: CreatureId = 0x1000_0001;
    /// Male citizen.
    const CITIZEN: u16 = 128;

    fn world() -> GameWorld {
        crate::io::xml::load_looks_for_tests();
        let mut world = GameWorld::default();
        let position = Position::new(100, 100, 7);
        world.map.write().set_tile(Tile::new(position));
        let mut creature = Creature::new(ID, "Ana".into(), CreatureType::Player);
        creature.position = position;
        (creature.base_speed, creature.speed) = (220, 220);
        let mut player = Player::new(ID, 1);
        player.sex = crate::enums::creature::PlayerSex::Male;
        player.outfit.look_type = CITIZEN;
        creature.outfit = player.outfit;
        // The first mount, tamed and chosen.
        player.set_storage(crate::utils::constants::PSTRG_MOUNTS_RANGE_START, 1);
        player.set_storage(PSTRG_MOUNTS_CURRENTMOUNT, 1);
        player.premium_ends = i64::MAX;
        world.creatures.insert(ID, creature);
        world.players.insert(ID, player);
        world
    }

    #[test]
    fn a_mount_makes_the_player_faster() {
        let mut world = world();
        assert!(toggle_mount(&mut world, ID, true));
        let mount = get_all_mounts().iter().find(|mount| mount.id == 1).expect("mount");
        let creature = &world.creatures[&ID];
        assert_eq!((creature.outfit.look_mount, creature.speed), (mount.client_id, 220 + mount.speed));
        assert!(!toggle_mount(&mut world, ID, false), "too soon");
        world.players.get_mut(&ID).expect("player").last_toggle_mount_ms = 0;
        assert!(toggle_mount(&mut world, ID, false));
        assert_eq!(world.creatures[&ID].speed, 220);
    }

    #[test]
    fn the_player_walks_in_a_protection_zone_and_rides_after_it() {
        let mut world = world();
        toggle_mount(&mut world, ID, true);
        enter_protection_zone(&mut world, ID);
        assert_eq!(world.creatures[&ID].outfit.look_mount, 0);
        mount_again(&mut world, ID);
        assert_ne!(world.creatures[&ID].outfit.look_mount, 0);
    }

    #[test]
    fn the_window_has_what_is_owned_and_what_the_store_sells() {
        let world = world();
        let player = &world.players[&ID];
        let entry = |look_type| {
            let outfits = get_outfits_for_sex(player.sex as u8);
            outfits.iter().find(|outfit| outfit.look_type == look_type).and_then(|outfit| window_entry(player, outfit))
        };
        assert_eq!(entry(CITIZEN), Some((0, mode::OWNED)));
        assert_eq!(entry(1210), Some((3, mode::GOLDEN)));
        let quest = get_outfits_for_sex(player.sex as u8).into_iter().find(|outfit| !outfit.unlocked && outfit.from == "quest");
        assert_eq!(quest.and_then(|outfit| window_entry(player, outfit)), None);
    }
}
