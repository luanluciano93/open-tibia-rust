//! The corpse of a monster: owner, loot, loot message and `onDeath`.
//! C++ `Creature::dropCorpse`, `Monster::getCorpse` and `Monster::dropLoot`.

use rand::Rng;

use crate::creatures::monster::monster::get_monster_type;
use crate::enums::creature::RaceType;
use crate::game::death::{credit, dispatch_kill, give_experience, magic_effect, queue_script_death, Credit};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::quick_loot;
use crate::items::item::{Item, ItemAttribute};
use crate::lua::creature_events;
use crate::lua::event_dispatch::{dispatch_event_callback, make_item_ref_pub};
use crate::lua::functions::item_container;
use crate::lua::functions::item_functions::push_item_ref;
use crate::utils::definitions::{CreatureId, Position};
use crate::world::tile::TileItem;

const CONST_ME_POFF: u16 = 3;
const ITEM_FULLSPLASH: u16 = 2886;
const ITEM_FORGE_SLIVER: u16 = 37_109;
const MESSAGE_LOOT: u8 = 31;
const FORGE_FIENDISH: u8 = 2;

/// The fluid of the splash a creature leaves.
pub fn blood_of(race: RaceType) -> Option<u8> {
    match race {
        RaceType::Venom => Some(6),
        RaceType::Blood => Some(5),
        RaceType::Ink => Some(18),
        RaceType::Chocolate => Some(20),
        RaceType::Candy => Some(19),
        _ => None,
    }
}

pub fn add_splash(world: &mut GameWorld, position: Position, fluid: u8) {
    let index = world.map.write().get_tile_mut(&position).map(|tile| {
        tile.add_tile_item(TileItem::with_subtype(ITEM_FULLSPLASH, fluid));
        tile.items.iter().rposition(|item| item.type_id == ITEM_FULLSPLASH).unwrap_or(0)
    });
    if let Some(index) = index {
        world.decay_system.add_decay(position, index, ITEM_FULLSPLASH);
    }
}

/// Put an item on a tile and start its decay. Returns its index.
pub fn place_on_ground(world: &mut GameWorld, position: Position, item: &Item) -> Option<usize> {
    let index = {
        let mut map = world.map.write();
        map.get_tile(&position)?;
        let entry = map.tile_item_of(&position, item);
        let slot = entry.slot;
        let tile = map.get_tile_mut(&position)?;
        tile.add_tile_item(entry);
        tile.items.iter().rposition(|other| other.type_id == item.type_id && other.slot == slot)?
    };
    world.decay_system.add_decay_for_item(position, index, item);
    Some(index)
}

pub fn show_tile(world: &GameWorld, position: Position) {
    let tile = world.map.read().get_tile(&position).cloned();
    world.broadcast_in_range(&position, 9, 7, WorldToPlayerMessage::TileUpdate { position, tile });
}

/// What the death of a monster gives: experience and kills to who hurt it, then
/// the corpse with the loot, and the death events. The monster has to be in the
/// world still: the scripts ask about it.
pub fn create_corpse(
    world: &mut GameWorld,
    target_id: CreatureId,
    killer_id: CreatureId,
    position: Position,
) {
    // Spells of the engine take the health without filling the damage map.
    if let Some(creature) = world.creatures.get_mut(&target_id) {
        if creature.damage_map.is_empty() && killer_id != target_id {
            creature.record_damage(killer_id, creature.health_max.into());
        }
    }
    let credit = credit(world, target_id, killer_id);
    give_experience(world, target_id, &credit);
    for &player_id in &credit.participants {
        world.on_monster_killed(player_id, target_id);
    }
    if let Some(most_damage) = credit.killers.most_damage {
        dispatch_kill(world, most_damage, target_id, false);
    }
    drop_corpse(world, target_id, &credit, position);
    crate::game::forge_monsters::on_death(world, target_id);
    kill_summons(world, target_id);
}

fn kill_summons(world: &mut GameWorld, master: CreatureId) {
    let summons = world.monsters.get(&master).and_then(|m| get_monster_type(&m.type_name));
    if summons.is_none_or(|kind| kind.max_summons == 0) {
        return;
    }
    for (&id, creature) in &mut world.creatures {
        if creature.master == Some(master) && creature.health > 0 {
            creature.health = 0;
            queue_script_death(id);
        }
    }
}

fn drop_corpse(world: &mut GameWorld, target_id: CreatureId, credit: &Credit, position: Position) {
    let Some(monster) = world.monsters.get(&target_id) else {
        return;
    };
    let kind = get_monster_type(&monster.type_name);
    let has_loot = monster.can_drop_loot
        && world.creatures.get(&target_id).is_none_or(|creature| creature.drop_loot);
    let is_fiendish = monster.forge_classification == FORGE_FIENDISH;
    let is_reward_boss = monster.is_reward_boss || kind.as_ref().is_some_and(|kind| kind.is_boss);
    let is_summon = world.creatures.get(&target_id).is_some_and(|c| c.master.is_some());
    let lua = world.lua.as_ref().map(|lua| lua.0.clone());

    let no_loot_flag = credit.participants.iter().any(|id| {
        const FLAG_NOT_GENERATE_LOOT: u64 = 1 << 32;
        world.players.get(id).is_some_and(|p| p.group_flags & FLAG_NOT_GENERATE_LOOT != 0)
    });
    if !has_loot || is_summon || no_loot_flag {
        if is_summon {
            if let Some(lua) = &lua {
                creature_events::death(lua, target_id, mlua::Value::Nil, credit.killers);
            }
        }
        magic_effect(world, position, CONST_ME_POFF);
        return;
    }

    let race = kind.as_ref().map_or(RaceType::None, |kind| kind.race);
    if let Some(fluid) = blood_of(race) {
        add_splash(world, position, fluid);
    }

    let corpse_id = kind.as_ref().map_or(0, |kind| kind.corpse_id);
    let mut corpse_ref = mlua::Value::Nil;
    if corpse_id != 0 {
        let uid = world.next_item_id();
        let mut corpse = Item::from_type_with_id(uid, corpse_id, 1);
        let owner = credit.killers.most_damage.filter(|id| world.players.contains_key(id));
        if let Some(owner) = owner {
            corpse.set_attribute_int(ItemAttribute::CorpseOwner, i64::from(owner));
        }
        if corpse.container.is_some() {
            if is_fiendish {
                add_slivers(&mut corpse);
            }
            for (item_id, count) in
                kind.as_ref().map_or_else(Vec::new, |kind| crate::items::surprise_bags::roll(kind))
            {
                let _ = item_container::add(&mut corpse, Item::from_type(item_id, count), true);
            }
        }
        let holds_loot = corpse.container.is_some();
        world.items.insert(uid, corpse);
        if let Some(lua) = &lua {
            let rate_loot = crate::config::get_float("rateLoot");
            if holds_loot && !is_reward_boss && rate_loot > 0.0 {
                run_loot_callbacks(lua, target_id, uid, corpse_id);
            }
        }
        // A callback may have removed or transformed it.
        if let Some(corpse) = world.items.remove(&uid) {
            let index = place_on_ground(world, position, &corpse);
            show_tile(world, position);
            if let Some(owner) = owner.filter(|_| corpse.container.is_some()) {
                if !is_reward_boss {
                    let name = kind.as_ref().map_or("", |kind| kind.name_description.as_str());
                    send_loot_message(world, owner, &loot_message(name, &corpse));
                }
                if let Some(index) = index {
                    quick_loot::auto_loot(world, owner, position, index, is_reward_boss);
                }
            }
            if let Some(lua) = &lua {
                corpse_ref =
                    make_item_ref_pub(lua, corpse.type_id, (position.x, position.y, position.z));
            }
        }
    }
    if let Some(lua) = &lua {
        creature_events::death(lua, target_id, corpse_ref, credit.killers);
    }
}

/// Only fiendish monsters drop slivers.
fn add_slivers(corpse: &mut Item) {
    let min = crate::config::get_unsigned("forgeMinSlivers").min(100) as u16;
    let max = (crate::config::get_unsigned("forgeMaxSlivers").min(100) as u16).max(min);
    let count = rand::thread_rng().gen_range(min..=max);
    if count > 0 {
        let _ = item_container::add(corpse, Item::from_type(ITEM_FORGE_SLIVER, count), true);
    }
}

fn run_loot_callbacks(lua: &mlua::Lua, monster: CreatureId, corpse: u32, corpse_id: u16) {
    let monster = creature_events::creature_value(lua, Some(monster));
    let corpse = match push_item_ref(lua, Some(corpse), corpse_id, None, None, 1) {
        Ok(corpse) => corpse,
        Err(e) => {
            tracing::error!("monsterOnDropLoot: {e:?}");
            return;
        }
    };
    for name in ["monsterOnDropLoot", "monsterPostDropLoot"] {
        dispatch_event_callback(lua, name, &[monster.clone(), corpse.clone()]);
    }
}

fn loot_message(name: &str, corpse: &Item) -> String {
    let contents = item_container::content_description(corpse, true);
    match corpse.get_attribute_string(ItemAttribute::LootMessageSuffix) {
        Some(suffix) if !suffix.is_empty() => format!("Loot of {name}: {contents} ({suffix})."),
        _ => format!("Loot of {name}: {contents}."),
    }
}

/// C++ `Player::sendLootMessage`: the whole party reads it.
pub fn send_loot_message(world: &GameWorld, player_id: CreatureId, text: &str) {
    let party = world
        .players
        .get(&player_id)
        .and_then(|player| player.party_id)
        .and_then(|id| world.parties.get(&id));
    match party {
        Some(party) => {
            for &member in &party.members {
                world.send_text_message(member, MESSAGE_LOOT, text);
            }
        }
        None => world.send_text_message(player_id, MESSAGE_LOOT, text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loot_message_carries_the_suffix() {
        let mut corpse = Item::new(0, 64_001);
        assert_eq!(loot_message("a rat", &corpse), "Loot of a rat: nothing.");
        corpse.set_attribute_string(ItemAttribute::LootMessageSuffix, "vip bonus 10%".into());
        assert_eq!(loot_message("a rat", &corpse), "Loot of a rat: nothing (vip bonus 10%).");
    }
}
