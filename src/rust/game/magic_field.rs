//! Magic fields on the floor: fire, poison, energy and the walls that vanish.
//!
//! Maps to C++ `MagicField` (`creatures/combat/combat.cpp`) and to the built-in
//! move event `StepInField`. The condition of each field comes from the `field`
//! attribute of `items.xml`.

use crate::creatures::player::combat_state::now_ms;
use crate::enums::combat::CombatType;
use crate::game::combat_validation;
use crate::game::condition_system;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item_type::get_item_type;
use crate::server::protocol::protocolgame::view_context::WorldType;
use crate::utils::definitions::{CreatureId, Position};

const MAGIC_WALL_SAFE: u16 = 10181;
const WILD_GROWTH_SAFE: u16 = 10182;
/// Fields last a few minutes at most; older owners are forgotten.
const FORGET_OWNER_MS: i64 = 10 * 60 * 1000;

/// Who created the field of a tile, and when.
#[derive(Debug, Clone, Copy)]
pub struct FieldOwner {
    pub id: CreatureId,
    pub created_ms: i64,
}

/// Item id of the field on a tile.
fn field_at(world: &GameWorld, position: Position) -> Option<u16> {
    let map = world.map.read();
    let tile = map.get_tile(&position)?;
    tile.items.iter().map(|item| item.type_id).find(|id| {
        matches!(*id, MAGIC_WALL_SAFE | WILD_GROWTH_SAFE)
            || get_item_type(*id).is_some_and(|kind| kind.field.is_some())
    })
}

/// Element of the field on a tile.
pub fn element_at(world: &GameWorld, position: Position) -> Option<CombatType> {
    let field = get_item_type(field_at(world, position)?)?.field.as_ref()?;
    field.condition_type.damage_type()
}

/// A field was put on the floor: remember its owner and hit who stands there.
pub fn placed(world: &mut GameWorld, position: Position, owner: CreatureId) {
    let now = now_ms();
    world.field_owners.retain(|_, field| now - field.created_ms < FORGET_OWNER_MS);
    world.field_owners.insert(position, FieldOwner { id: owner, created_ms: now });
    let standing = world.positions.get(&(position.x, position.y, position.z)).cloned();
    world.field_steps.extend(standing.into_iter().flatten());
}

/// Hit the creatures that stepped on a tile since the last server tick.
pub fn process_steps(world: &mut GameWorld) {
    for id in std::mem::take(&mut world.field_steps) {
        let Some(position) = world.creatures.get(&id).map(|creature| creature.position) else {
            continue;
        };
        if let Some(field) = field_at(world, position) {
            step_in(world, id, position, field);
        }
    }
}

fn step_in(world: &mut GameWorld, id: CreatureId, position: Position, field: u16) {
    if matches!(field, MAGIC_WALL_SAFE | WILD_GROWTH_SAFE) {
        if world.players.get(&id).is_none_or(|player| !player.ghost_mode) {
            remove(world, position, field);
        }
        return;
    }
    let Some(mut condition) =
        get_item_type(field).and_then(|kind| kind.field.as_deref().cloned())
    else {
        return;
    };
    if let Some(owner) = world.field_owners.get(&position).copied() {
        if owner.id != 0 && blames_owner(world, id, position, owner) {
            condition.owner = owner.id;
        }
    }
    condition_system::add(world, id, condition);
}

fn remove(world: &mut GameWorld, position: Position, field: u16) {
    let index = world.map.write().get_tile_mut(&position).and_then(|tile| {
        let index = tile.items.iter().position(|item| item.type_id == field)?;
        tile.items.remove(index);
        Some(index)
    });
    if let Some(index) = index {
        world.decay_system.remove_decay(position, index, field);
        world.broadcast_in_range(
            &position,
            9,
            7,
            WorldToPlayerMessage::TileItemRemove { position, stack_pos: index as u8 + 1 },
        );
    }
}

/// Whether the damage counts as an attack of the owner of the field.
fn blames_owner(world: &GameWorld, id: CreatureId, position: Position, owner: FieldOwner) -> bool {
    let peaceful = WorldType::from_config() == WorldType::NoPvp
        || world.map.read().get_tile(&position).is_some_and(|tile| tile.flags.no_pvp_zone);
    let from_player = combat_validation::player_behind(world, owner.id).is_some();
    let harmless = peaceful && from_player
        || combat_validation::are_protected(world, owner.id, id);
    let fresh = now_ms() - owner.created_ms <= crate::config::get_integer("fieldOwnershipDuration");
    let known = world
        .creatures
        .get(&id)
        .is_some_and(|creature| creature.damage_map.contains_key(&owner.id));
    harmless || fresh || known
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::condition_system::{Condition, ConditionType};
    use crate::items::item::Item;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::world::tile::Tile;

    const FIRE: u16 = 2118;
    const ID: CreatureId = 0x4000_0001;

    fn world(field: u16) -> (GameWorld, Position) {
        let burn = Condition::damage(ConditionType::Fire, 3, 2000, -10);
        use_item_types([ItemType { id: FIRE, field: Some(Box::new(burn)), ..ItemType::default() }]);
        let mut world = GameWorld::default();
        let position = Position::new(100, 100, 7);
        world.map.write().set_tile(Tile::new(position));
        world.map.write().set_ground(&position, &[Item::from_type(field, 1)]);
        let mut creature = Creature::new(ID, "Rat".into(), CreatureType::Monster);
        creature.position = position;
        world.creatures.insert(ID, creature);
        world.field_steps.push(ID);
        (world, position)
    }

    #[test]
    fn stepping_on_a_field_burns() {
        let (mut world, position) = world(FIRE);
        assert_eq!(element_at(&world, position), Some(CombatType::FireDamage));
        process_steps(&mut world);
        let conditions = &world.creatures[&ID].conditions;
        assert_eq!(conditions.first().map(|c| c.condition_type), Some(ConditionType::Fire));
        assert!(world.field_steps.is_empty());
    }

    #[test]
    fn the_wall_of_a_safe_world_vanishes_under_the_feet() {
        let (mut world, position) = world(MAGIC_WALL_SAFE);
        process_steps(&mut world);
        assert!(world.map.read().get_tile(&position).is_some_and(|tile| tile.items.is_empty()));
    }
}
