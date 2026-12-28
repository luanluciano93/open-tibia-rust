//! Death of a player: the corpse with its text, the items the datapack takes
//! from the inventory (`DropLoot`), and the penalties.
//! C++ `Player::dropCorpse`, `Player::getCorpse` and `Player::death`.

use std::collections::HashMap;

use crate::creatures::monster::monster::get_monster_type;
use crate::creatures::player::player::Player;
use crate::enums::creature::{PlayerPronoun, PlayerSex};
use crate::enums::item::Slot;
use crate::game::combat_validation::on_killed_player;
use crate::game::death::{credit, dispatch_kill, give_experience, now_ms, Credit};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::monster_death::{add_splash, blood_of, place_on_ground, show_tile};
use crate::items::description::capitalized;
use crate::items::item::{Item, ItemAttribute};
use crate::lua::creature_events;
use crate::lua::event_dispatch::make_item_ref_pub;
use crate::utils::definitions::{CreatureId, Position};
use crate::world::tile::ZoneType;

const ITEM_MALE_CORPSE: u16 = 4240;
const ITEM_FEMALE_CORPSE: u16 = 4247;
pub const ITEM_AMULET_OF_LOSS: u16 = 3057;
const MESSAGE_EVENT_ADVANCE: u8 = 19;

const BLESSINGS: [&str; 8] = [
    "Twist Of Fate",
    "The Wisdom Of Solitude",
    "The Spark Of The Phoenix",
    "The Fire Of The Suns",
    "The Spiritual Shielding",
    "The Embrace Of Tibia",
    "Hearth Of The Mountain",
    "Blood Of The Mountain",
];

/// C++ `getPlayerSubjectPronoun`.
pub fn subject_pronoun(player: &Player) -> &str {
    match player.pronoun {
        PlayerPronoun::They => "they",
        PlayerPronoun::She => "she",
        PlayerPronoun::He => "he",
        PlayerPronoun::Ze => "ze",
        PlayerPronoun::Name => &player.name,
        PlayerPronoun::Unset if player.sex == PlayerSex::Female => "she",
        PlayerPronoun::Unset => "he",
    }
}

/// "A, B and C".
fn join_and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The player behind an attacker: itself, or the master of a summon.
fn player_of(world: &GameWorld, id: Option<CreatureId>) -> Option<CreatureId> {
    let id = id?;
    let master = world.creatures.get(&id).and_then(|creature| creature.master);
    [Some(id), master].into_iter().flatten().find(|id| world.players.contains_key(id))
}

/// "You recognize X. He was killed by ...".
fn corpse_text(world: &GameWorld, victim: CreatureId, last_hit: Option<CreatureId>) -> String {
    let (Some(player), Some(creature)) = (world.players.get(&victim), world.creatures.get(&victim))
    else {
        return String::new();
    };
    let recognize = format!("You recognize {}.", player.name);
    if creature.damage_map.is_empty() {
        return recognize;
    }

    let window = crate::config::get_unsigned("pzLocked");
    let now = now_ms();
    let mut recent: Vec<(CreatureId, i64)> = creature
        .damage_map
        .iter()
        .filter(|(&id, &(total, last))| {
            id != victim && total > 0 && now.saturating_sub(last) <= window
        })
        .map(|(&id, &(total, _))| (id, total))
        .collect();
    recent.sort_unstable();

    // The monster of the final blow, or else the one that hurt the most.
    let is_monster = |id: &CreatureId| world.monsters.contains_key(id);
    let monster = last_hit
        .filter(|id| is_monster(id) && recent.iter().any(|(other, _)| other == id))
        .or_else(|| {
            let monsters = recent.iter().rev().filter(|(id, _)| is_monster(id));
            monsters.max_by_key(|(_, total)| *total).map(|(id, _)| *id)
        });
    let monster = monster.and_then(|id| {
        let kind = get_monster_type(&world.monsters.get(&id)?.type_name)?;
        let master = world.creatures.get(&id).and_then(|creature| creature.master);
        Some(match master.and_then(|id| world.players.get(&id)) {
            Some(master) => format!("{} summoned by {}", kind.name_description, master.name),
            None => kind.name_description.clone(),
        })
    });
    let players: Vec<String> = recent
        .iter()
        .filter_map(|(id, _)| world.players.get(id))
        .map(|player| player.name.clone())
        .collect();
    let killers = match (players.is_empty(), monster) {
        (true, Some(monster)) => monster,
        (true, None) => "an unknown attacker".to_string(),
        (false, Some(monster)) => format!("{} and {monster}", join_and(&players)),
        (false, None) => join_and(&players),
    };
    format!("{recognize} {} was killed by {killers}.", capitalized(subject_pronoun(player)))
}

/// The corpse and the `onDeath` events, which take the lost items into it.
fn drop_corpse(world: &mut GameWorld, victim: CreatureId, credit: &Credit, position: Position) {
    let Some(is_female) = world.players.get(&victim).map(|p| p.sex == PlayerSex::Female) else {
        return;
    };
    if let Some(fluid) = blood_of(crate::enums::creature::RaceType::Blood) {
        add_splash(world, position, fluid);
    }
    let corpse_id = if is_female { ITEM_FEMALE_CORPSE } else { ITEM_MALE_CORPSE };
    let mut corpse = Item::from_type_with_id(world.next_item_id(), corpse_id, 1);
    let mut placed = false;
    if corpse.container.is_some() {
        let text = corpse_text(world, victim, credit.killers.last_hit);
        corpse.set_attribute_string(ItemAttribute::Description, text);
        placed = place_on_ground(world, position, &corpse).is_some();
        show_tile(world, position);
    }

    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return;
    };
    let corpse = if placed {
        make_item_ref_pub(&lua, corpse_id, (position.x, position.y, position.z))
    } else {
        mlua::Value::Nil
    };
    creature_events::death(&lua, victim, corpse, credit.killers);
}

/// Blessing names for the death message, before they are taken.
fn blessing_message(player: &Player) -> String {
    let level = crate::config::get_unsigned("adventurersBlessingLevel");
    if u64::from(player.level) < level && player.vocation as u8 != 0 {
        return format!(
            "You still have adventurer's blessings for being level lower than {level}!"
        );
    }
    let mut names: Vec<&str> = (1u8..)
        .zip(BLESSINGS)
        .filter(|(id, _)| player.has_blessing(*id))
        .map(|(_, name)| name)
        .collect();
    let Some(last) = names.pop() else {
        return "You weren't protected with any blessings.".to_string();
    };
    match names.is_empty() {
        true => format!("You were blessed with {last}."),
        false => format!("You were blessed with {}, and {last}.", names.join(", ")),
    }
}

/// An amulet of loss breaks unless a blessing was spent in its place.
fn break_amulet_of_loss(player: &mut Player) -> bool {
    let slot = Slot::Necklace as usize;
    let wears = player.inventory[slot]
        .as_ref()
        .is_some_and(|item| item.type_id == ITEM_AMULET_OF_LOSS);
    let protected = (2..=8).any(|blessing| player.has_blessing(blessing));
    if wears && !protected {
        player.inventory[slot] = None;
        return true;
    }
    false
}

/// Everything after the health of a player reached zero.
pub fn handle_player_death(
    world: &mut GameWorld,
    victim: CreatureId,
    last_hit: CreatureId,
    position: Position,
) {
    let mut credit = credit(world, victim, last_hit);
    let last_hit = credit.killers.last_hit;
    let killer = player_of(world, last_hit);
    let zone = world.map.read().get_tile(&position).map(|tile| tile.get_zone_type());
    let in_arena = zone == Some(ZoneType::Pvp);

    if let (Some(killer), Some(last_hit)) = (killer, last_hit) {
        dispatch_kill(world, last_hit, victim, true);
        credit.killers.last_hit_unjustified = on_killed_player(world, killer, victim, true);
    }
    forget_attack(world, victim);
    give_experience(world, victim, &credit);
    for &helper in &credit.participants {
        if credit.killers.most_damage != Some(helper) {
            on_killed_player(world, helper, victim, false);
        }
    }
    if let Some(most) = credit.killers.most_damage {
        let master_of_last = last_hit.and_then(|id| world.creatures.get(&id)?.master);
        if Some(most) != last_hit && Some(most) != master_of_last {
            dispatch_kill(world, most, victim, false);
        }
    }

    if in_arena && killer.is_some() {
        leave_arena(world, victim);
        return;
    }
    drop_corpse(world, victim, &credit, position);
    let stack_pos = world
        .map
        .read()
        .get_tile(&position)
        .map_or(1, |tile| tile.get_creature_stack_pos(victim));
    let message = WorldToPlayerMessage::CreatureDisappear { creature_id: victim, position, stack_pos };
    world.broadcast_in_range(&position, 9, 7, message);
    apply_penalties(world, victim, killer.is_some());
    if crate::config::get_boolean("leavePartyOnDeath") {
        world.force_leave_party(victim);
    }
}

/// The attack on a dead player is over for everyone that hurt it. The C++ does
/// it before it looks at who helped, so only the final blow is murder.
fn forget_attack(world: &mut GameWorld, victim: CreatureId) {
    let Some(victim_id) = world.players.get(&victim).map(|player| player.id) else {
        return;
    };
    let attackers: Vec<CreatureId> = world
        .creatures
        .get(&victim)
        .map(|creature| creature.damage_map.keys().copied().collect())
        .unwrap_or_default();
    for attacker in attackers {
        let player = player_of(world, Some(attacker)).and_then(|id| world.players.get_mut(&id));
        if let Some(player) = player {
            player.combat.attacked.remove(&victim_id);
        }
    }
}

/// A death in a PvP zone costs nothing.
fn leave_arena(world: &mut GameWorld, victim: CreatureId) {
    if let Some(creature) = world.creatures.get_mut(&victim) {
        creature.health = creature.health_max;
        creature.mana = creature.mana_max;
        creature.damage_map.clear();
        creature.attack_target = None;
        creature.follow_target = None;
        let (health, mana) = (creature.health, creature.mana);
        if let Some(player) = world.players.get_mut(&victim) {
            player.health = health;
            player.mana = mana;
        }
    }
    world.combat_active.remove(&victim);
    if let Some(temple) = world.players.get(&victim).map(|p| world.temple_position(p.town_id)) {
        world.teleport_player(victim, temple);
    }
    crate::game::game::send_stats_update(world, victim);
}

fn apply_penalties(world: &mut GameWorld, victim: CreatureId, last_hit_is_player: bool) {
    let attackers: Vec<CreatureId> = world
        .creatures
        .get(&victim)
        .map(|creature| creature.damage_map.keys().copied().collect())
        .unwrap_or_default();
    let levels: HashMap<CreatureId, u32> = attackers
        .into_iter()
        .filter(|id| *id != victim)
        .filter_map(|id| Some((id, world.players.get(&id)?.level)))
        .collect();
    let (Some(player), Some(creature)) =
        (world.players.get_mut(&victim), world.creatures.get_mut(&victim))
    else {
        return;
    };
    let old_level = player.level;
    let blessings = blessing_message(player);
    let amulet_broke = break_amulet_of_loss(player);
    let (lost, levels_lost, pvp, fairness) = player.death(creature, last_hit_is_player, &levels);
    player.dead = true;
    player.health = 0;
    creature.health = 0;
    creature.attack_target = None;
    creature.follow_target = None;
    creature.damage_map.clear();
    let level = player.level;
    world.combat_active.remove(&victim);

    let mut texts = vec!["You are dead.".to_string(), format!("You lost {lost} experience.")];
    if levels_lost > 0 {
        texts.push(format!("You were downgraded from Level {old_level} to Level {level}."));
    }
    texts.push(format!("You died during {}.", if pvp { "PvP" } else { "PvE" }));
    texts.push(blessings);
    for text in texts {
        world.send_text_message(victim, MESSAGE_EVENT_ADVANCE, &text);
    }
    if amulet_broke {
        let slot = Slot::Necklace as u8;
        world.send_to_player(victim, WorldToPlayerMessage::InventoryUpdate { slot, item: None });
    }
    crate::game::game::send_stats_update(world, victim);
    if let Some(player) = world.players.get(&victim).cloned() {
        world.send_to_player(victim, WorldToPlayerMessage::SkillsUpdate { player });
    }
    world.send_to_player(
        victim,
        WorldToPlayerMessage::PlayerDeath { unfair_fight_reduction: fairness },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;

    fn world(names: &[&str]) -> GameWorld {
        let mut world = GameWorld::default();
        for (id, name) in (1..).zip(names) {
            let mut player = Player::new(id, id);
            player.name = name.to_string();
            world.players.insert(id, player);
            world
                .creatures
                .insert(id, Creature::new(id, name.to_string(), CreatureType::Player));
        }
        world
    }

    #[test]
    fn the_corpse_names_only_the_attackers_of_the_last_fight() {
        let mut world = world(&["Ana", "Bo", "Cid", "Dan"]);
        assert_eq!(corpse_text(&world, 1, None), "You recognize Ana.");

        let now = now_ms();
        let ana = world.creatures.get_mut(&1).unwrap();
        ana.add_damage_points(4, 900, now.saturating_sub(3_600_000));
        assert_eq!(
            corpse_text(&world, 1, None),
            "You recognize Ana. He was killed by an unknown attacker."
        );
        let ana = world.creatures.get_mut(&1).unwrap();
        ana.add_damage_points(2, 10, now);
        ana.add_damage_points(3, 10, now);
        world.players.get_mut(&1).unwrap().pronoun = PlayerPronoun::They;
        assert_eq!(
            corpse_text(&world, 1, Some(2)),
            "You recognize Ana. They was killed by Bo and Cid."
        );
    }

    #[test]
    fn the_blessings_are_listed() {
        let mut player = Player::new(1, 1);
        player.level = 100;
        assert_eq!(blessing_message(&player), "You weren't protected with any blessings.");
        player.add_blessing(1, 1);
        assert_eq!(blessing_message(&player), "You were blessed with Twist Of Fate.");
        player.add_blessing(2, 1);
        assert_eq!(
            blessing_message(&player),
            "You were blessed with Twist Of Fate, and The Wisdom Of Solitude."
        );
    }
}
