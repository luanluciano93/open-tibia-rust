//! Summons that stay behind when their master goes far.
//!
//! C++ side: `Creature::checkSummonMove` and `handleLostSummon`
//! (`creatures/creature.cpp`).

use crate::creatures::monster::monster::get_monster_type;
use crate::game::creature_control::{despawn, teleport};
use crate::game::game::GameWorld;
use crate::game::hit::show_effect;
use crate::game::steps::Step;
use crate::utils::definitions::{CreatureId, Position};

const POFF: u16 = 3;
/// A familiar comes back from here on.
const NEAR: u16 = 15;
/// Any other summon is lost from here on.
const FAR: u16 = 30;

fn apart(one: Position, other: Position) -> (u16, u8) {
    (one.x.abs_diff(other.x).max(one.y.abs_diff(other.y)), one.z.abs_diff(other.z))
}

/// A creature went to another tile.
pub fn follow(world: &mut GameWorld, step: Step) {
    let Some(creature) = world.creatures.get(&step.id) else { return };
    let (at, master, summons) = (creature.position, creature.master, creature.summons.clone());
    let bring = crate::config::get_boolean("teleportSummons");
    if !summons.is_empty() {
        let safe = world.map.read().get_tile(&at).is_some_and(|tile| tile.flags.protection_zone);
        for summon in summons {
            stay_with(world, summon, at, bring && !safe, bring);
        }
    }
    let Some(home) = master.and_then(|master| world.creatures.get(&master)).map(|master| master.position)
    else {
        return;
    };
    if apart(at, home).0 > FAR {
        if bring {
            teleport(world, step.id, home, true);
            show_effect(world, home, POFF);
        } else {
            despawn(world, step.id);
            show_effect(world, at, POFF);
        }
    }
}

fn stay_with(world: &mut GameWorld, summon: CreatureId, master: Position, comes: bool, bring: bool) {
    let Some(at) = world.creatures.get(&summon).map(|creature| creature.position) else { return };
    let familiar = world
        .monsters
        .get(&summon)
        .and_then(|monster| get_monster_type(&monster.type_name))
        .is_some_and(|kind| kind.is_familiar);
    let (distance, floors) = apart(at, master);
    if (familiar || comes) && (floors > 0 || distance > NEAR) {
        teleport(world, summon, master, true);
    } else if !familiar && !bring && (floors > 2 || distance > FAR) {
        despawn(world, summon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::monster::{add_monster_type, Monster};
    use crate::enums::creature::CreatureType;
    use crate::world::tile::Tile;

    const MASTER: CreatureId = 0x1000_0001;

    /// Where a summon that was at (100, 100, 7) is after its master goes to `to`.
    fn after_walk(kind: &str, to: Position) -> Option<Position> {
        const SUMMON: CreatureId = 0x4000_0001;
        let from = Position::new(100, 100, 7);
        let mut world = GameWorld::default();
        for position in [from, to] {
            world.map.write().set_tile(Tile::new(position));
        }
        let mut master = Creature::new(MASTER, "Ana".into(), CreatureType::Player);
        master.position = to;
        master.summons.push(SUMMON);
        world.creatures.insert(MASTER, master);
        let mut summon = Creature::new(SUMMON, kind.into(), CreatureType::Monster);
        summon.position = from;
        summon.master = Some(MASTER);
        world.add_creature(summon);
        let mut monster = Monster::new(SUMMON, kind.into());
        monster.from_spawn = false;
        world.monsters.insert(SUMMON, monster);
        follow(&mut world, Step { id: MASTER, from, to });
        world.creatures.get(&SUMMON).map(|summon| summon.position)
    }

    #[test]
    fn a_familiar_comes_and_the_others_are_lost() {
        add_monster_type("Summons Familiar", |kind| kind.is_familiar = true);
        add_monster_type("Summons Wolf", |_| {});
        let start = Position::new(100, 100, 7);
        let (near, far) = (Position::new(116, 100, 7), Position::new(131, 100, 7));
        assert_eq!(after_walk("Summons Familiar", Position::new(115, 100, 7)), Some(start));
        assert_eq!(after_walk("Summons Familiar", near), Some(near));
        assert_eq!(after_walk("Summons Wolf", near), Some(start));
        assert_eq!(after_walk("Summons Wolf", far), None);
        assert_eq!(after_walk("Summons Wolf", Position::new(100, 100, 5)), Some(start));
    }
}
