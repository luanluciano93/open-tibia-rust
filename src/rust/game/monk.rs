//! Harmony, serenity and the virtue aura of the monks.
//!
//! Maps to C++ `Game::checkImbuementsAndSereneStatus`,
//! `Game::projectMonkVirtueAura` (`game/game.cpp`) and `Player::setHarmony`
//! (`creatures/players/player.cpp`).

use crate::creatures::player::combat_state::now_ms;
use crate::game::condition_system::send_icons;
use crate::game::game::GameWorld;
use crate::game::stance_system::send_packet;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const VOCATION_SORCERER: u8 = 1;
const VOCATION_KNIGHT: u8 = 4;
const VOCATION_MONK: u8 = 5;
const VIRTUE_HARMONY: u8 = 1;
const VIRTUE_JUSTICE: u8 = 2;
const MAX_HARMONY: u8 = 5;

/// Change the harmony; the virtue keeps one point.
pub fn set_harmony(world: &mut GameWorld, id: CreatureId, harmony: u8) {
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    let least = u8::from(player.virtue == VIRTUE_HARMONY);
    let harmony = harmony.clamp(least, MAX_HARMONY);
    player.combat.harmony = harmony;
    send_packet(world, id, |msg| send::send_harmony_protocol(msg, harmony));
}

/// Add to the harmony, or take from it.
pub fn change_harmony(world: &mut GameWorld, id: CreatureId, delta: i32) {
    let now = world.players.get(&id).map_or(0, |player| player.combat.harmony);
    set_harmony(world, id, (i32::from(now) + delta).clamp(0, i32::from(MAX_HARMONY)) as u8);
}

pub fn set_serene(world: &mut GameWorld, id: CreatureId, serene: bool) {
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    if player.combat.serene == serene {
        return;
    }
    player.combat.serene = serene;
    let justice = player.virtue == VIRTUE_JUSTICE;
    send_packet(world, id, |msg| send::send_serene_protocol(msg, serene));
    if justice {
        world.mark_skills_changed(id);
    }
}

/// Serenity and auras of every monk, once per second.
pub fn update(world: &mut GameWorld) {
    let now = now_ms();
    let monks: Vec<CreatureId> = world
        .players
        .iter()
        .filter(|(_, player)| player.base_vocation() == VOCATION_MONK)
        .map(|(id, _)| *id)
        .collect();
    for id in monks {
        let forced = world.players[&id].combat.serene_until_ms > now;
        let serene = forced || !party_nearby(world, id) && !is_boxed(world, id);
        set_serene(world, id, serene);
        project_aura(world, id, now);
    }
    let lapsed: Vec<CreatureId> = world
        .players
        .iter()
        .filter(|(_, player)| {
            player.combat.monk_aura != 0 && player.combat.monk_aura_until_ms < now
        })
        .map(|(id, _)| *id)
        .collect();
    for id in lapsed {
        set_aura(world, id, 0, now);
    }
}

fn set_aura(world: &mut GameWorld, id: CreatureId, aura: u8, now: i64) {
    const LAPSE_MS: i64 = 2500;
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    let was_active = player.combat.monk_aura != 0;
    player.combat.monk_aura = aura;
    player.combat.monk_aura_until_ms = now + LAPSE_MS;
    if was_active != (aura != 0) {
        send_icons(world, id);
    }
}

/// Creatures on top of the tiles up to `range` from the player.
fn around(world: &GameWorld, id: CreatureId, range: i32) -> Vec<CreatureId> {
    let Some(center) = world.creatures.get(&id).map(|creature| creature.position) else {
        return Vec::new();
    };
    let map = world.map.read();
    (-range..=range)
        .flat_map(|dx| (-range..=range).map(move |dy| (dx, dy)))
        .filter(|offset| *offset != (0, 0))
        .filter_map(|(dx, dy)| {
            let position = Position {
                x: center.x.checked_add_signed(dx as i16)?,
                y: center.y.checked_add_signed(dy as i16)?,
                z: center.z,
            };
            map.get_tile(&position)?.creatures.last().copied()
        })
        .filter(|creature| *creature != id)
        .collect()
}

fn in_same_party(world: &GameWorld, a: CreatureId, b: CreatureId) -> bool {
    let party = |id| world.players.get(&id).and_then(|player| player.party_id);
    party(a).is_some() && party(a) == party(b)
}

fn party_nearby(world: &GameWorld, id: CreatureId) -> bool {
    const RANGE: i32 = 3;
    world.players.get(&id).is_some_and(|player| player.party_id.is_some())
        && around(world, id, RANGE).into_iter().any(|other| in_same_party(world, id, other))
}

/// Six monsters beside the player leave no room for serenity.
fn is_boxed(world: &GameWorld, id: CreatureId) -> bool {
    const BOX: usize = 6;
    let threatens = |other: &CreatureId| {
        !world.players.contains_key(other)
            && world.creatures.get(other).is_some_and(|creature| creature.master != Some(id))
    };
    around(world, id, 1).iter().filter(|other| threatens(other)).count() >= BOX
}

/// While the monk is serene, each member of the party nearby gets the bonus of
/// their own vocation, and the monk all of those.
fn project_aura(world: &mut GameWorld, id: CreatureId, now: i64) {
    const RANGE: i32 = 5;
    let monk = &world.players[&id];
    if monk.party_id.is_none() || !monk.combat.serene {
        set_aura(world, id, 0, now);
        return;
    }
    let mut union = 0;
    for member in around(world, id, RANGE) {
        if !in_same_party(world, id, member) {
            continue;
        }
        let vocation = world.players[&member].base_vocation();
        if (VOCATION_SORCERER..=VOCATION_KNIGHT).contains(&vocation) {
            union |= 1 << vocation;
            set_aura(world, member, 1 << vocation, now);
        }
    }
    set_aura(world, id, union, now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::{CreatureType, VocationType};

    fn place(world: &mut GameWorld, id: CreatureId, kind: CreatureType, x: u16, y: u16) {
        let mut creature = Creature::new(id, format!("C{id}"), kind);
        creature.position = Position::new(x, y, 7);
        let mut tile = crate::world::tile::Tile::new(creature.position);
        tile.creatures.push(id);
        world.map.write().set_tile(tile);
        world.add_creature(creature);
    }

    /// Monk 1 at (100, 100).
    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        place(&mut world, 1, CreatureType::Player, 100, 100);
        let mut monk = Player::new(1, 1);
        monk.vocation = VocationType::Monk;
        world.players.insert(1, monk);
        world
    }

    #[test]
    fn harmony_goes_from_zero_to_five() {
        let mut world = world();
        change_harmony(&mut world, 1, 7);
        assert_eq!(world.players[&1].combat.harmony, 5);
        change_harmony(&mut world, 1, -9);
        assert_eq!(world.players[&1].combat.harmony, 0);
        world.players.get_mut(&1).unwrap().virtue = VIRTUE_HARMONY;
        set_harmony(&mut world, 1, 0);
        assert_eq!(world.players[&1].combat.harmony, 1, "a virtude guarda um ponto");
    }

    #[test]
    fn six_monsters_around_break_the_serenity() {
        let mut world = world();
        let spots = [(99, 99), (100, 99), (101, 99), (99, 100), (101, 100), (99, 101)];
        for (id, (x, y)) in (10..).zip(spots) {
            update(&mut world);
            assert!(world.players[&1].combat.serene);
            place(&mut world, id, CreatureType::Monster, x, y);
        }
        update(&mut world);
        assert!(!world.players[&1].combat.serene);
        world.players.get_mut(&1).unwrap().combat.serene_until_ms = now_ms() + 60_000;
        update(&mut world);
        assert!(world.players[&1].combat.serene, "forcada pela magia");
    }

    #[test]
    fn serene_monk_shares_the_aura_of_each_vocation() {
        let mut world = world();
        // Out of the 3 tiles that break the serenity, inside the 5 of the aura.
        place(&mut world, 2, CreatureType::Player, 104, 100);
        let mut druid = Player::new(2, 2);
        druid.vocation = VocationType::Druid;
        druid.party_id = Some(9);
        world.players.insert(2, druid);
        world.players.get_mut(&1).unwrap().party_id = Some(9);
        update(&mut world);
        let aura = |world: &GameWorld, id| world.players[&id].combat.monk_aura;
        assert_eq!((aura(&world, 1), aura(&world, 2)), (1 << 2, 1 << 2));

        world.players.get_mut(&2).unwrap().party_id = None;
        world.players.get_mut(&2).unwrap().combat.monk_aura_until_ms = 0;
        update(&mut world);
        assert_eq!((aura(&world, 1), aura(&world, 2)), (0, 0));
    }
}
