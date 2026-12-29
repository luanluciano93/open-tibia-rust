//! What happens when something is put on or taken off.
//!
//! C++ side: `MoveEvent::EquipItem` and `DeEquipItem` (`lua/creature/movement.cpp`),
//! and `Decay` for the items that players carry (`items/decay/decay.cpp`).

use mlua::prelude::*;

use crate::creatures::player::Player;
use crate::game::condition_system::{
    self, ms_to_ticks, Condition, ConditionType, Effect, Regeneration, PERMANENT,
};
use crate::game::game::GameWorld;
use crate::game::steps::LateScript;
use crate::items::item::{Item, Passed};
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch::{dispatch_event_callback, dispatch_wear};
use crate::lua::event_index::{self, Ids};
use crate::lua::events_xml;
use crate::lua::functions::item_ref;
use crate::lua::world_bridge::scripts_can_run;
use crate::utils::definitions::{CreatureId, LightInfo};

const SLOTS: std::ops::RangeInclusive<usize> = 1..=10;
const SLOT_RIGHT: usize = 5;
const SLOT_LEFT: usize = 6;

/// What a player wears, by slot.
pub(crate) type Worn = [Ids; 11];

pub(crate) fn worn_in(inventory: &[Option<Item>]) -> Worn {
    std::array::from_fn(|slot| match inventory.get(slot).and_then(Option::as_ref) {
        Some(item) if SLOTS.contains(&slot) => {
            Ids { item: item.type_id, action: item.action_id, unique: item.unique_id }
        }
        _ => Ids::default(),
    })
}

/// The worn form of an item that is worn no more goes back to the usual one.
pub(crate) fn take_off(item: &mut Item) -> bool {
    let to = get_item_type(item.type_id).map_or(0, |it| it.transform_deequip_to);
    to != 0 && item.turn_into(to, None)
}

fn take_off_inside(items: &mut [Item]) -> bool {
    items.iter_mut().fold(false, |changed, item| {
        let inside = item.container.as_mut().is_some_and(|inner| take_off_inside(&mut inner.items));
        take_off(item) | inside | changed
    })
}

/// Let `ms` pass for the items of a container. Whether one became another.
fn age_inside(items: &mut Vec<Item>, ms: i32) -> bool {
    let mut changed = false;
    items.retain_mut(|item| {
        changed |= item.container.as_mut().is_some_and(|inner| age_inside(&mut inner.items, ms));
        let passed = item.pass_time(ms);
        changed |= passed != Passed::Same;
        passed != Passed::Gone
    });
    changed
}

impl Player {
    /// Let `ms` pass for everything the player carries. Whether an item became
    /// another or is gone.
    fn age_items(&mut self, ms: i32) -> bool {
        let mut decays = false;
        self.visit_carried(|item| decays |= item.can_decay());
        decays && self.change_held(|player| {
            let mut changed = false;
            for slot in player.inventory.iter_mut().skip(1) {
                let Some(item) = slot else { continue };
                changed |= item.container.as_mut().is_some_and(|inner| age_inside(&mut inner.items, ms));
                match item.pass_time(ms) {
                    Passed::Same => {}
                    Passed::Another => changed = true,
                    Passed::Gone => (*slot, changed) = (None, true),
                }
            }
            changed
        })
    }
}

/// Time passes for the items that players carry.
pub(crate) fn pass_time(world: &mut GameWorld, ms: i32) {
    let changed: Vec<(CreatureId, Worn)> = world
        .players
        .iter_mut()
        .filter_map(|(&id, player)| {
            let worn = worn_in(&player.inventory);
            player.age_items(ms).then_some((id, worn))
        })
        .collect();
    for (id, worn) in changed {
        world.refresh_held_windows(id);
        world.worn_changed(id, &worn);
    }
}

/// The script of an item put on or taken off, and those that watch the
/// inventory (C++ `MoveEvents::onPlayerEquip`).
fn wear_event(lua: &Lua, moment: &str, id: CreatureId, item: (Ids, LuaValue), slot: usize) {
    let of_type = get_item_type(item.0.item).is_some_and(|it| it.script.is_some());
    if !of_type && event_index::find_for_slot(lua, moment, item.0, slot).is_none() {
        return;
    }
    let equip = moment == "equip";
    let args =
        [creature_value(lua, Some(id)), item.1.clone(), LuaValue::Integer(slot as i64), LuaValue::Boolean(equip)];
    if let Some(event) = events_xml::event(lua, "Player:onInventoryUpdate") {
        if let Err(error) = event.call::<()>(LuaMultiValue::from_vec(args.to_vec())) {
            tracing::error!("Player:onInventoryUpdate: {error:?}");
        }
    }
    dispatch_event_callback(lua, "playerOnInventoryUpdate", &args);
    dispatch_wear(lua, moment, id, item, slot, false);
}

impl Player {
    pub(crate) fn worn_light(&self) -> LightInfo {
        let worn = SLOTS.filter_map(|slot| get_item_type(self.inventory.get(slot)?.as_ref()?.type_id));
        worn.fold(LightInfo::default(), |light, it| {
            let brighter = it.light_level > light.level;
            if brighter { LightInfo { level: it.light_level, color: it.light_color } } else { light }
        })
    }
}

impl GameWorld {
    pub(crate) fn worn_by(&self, id: CreatureId) -> Worn {
        self.players.get(&id).map_or_else(Worn::default, |player| worn_in(&player.inventory))
    }

    /// Bring the player up to date after the inventory changed: `before` is what
    /// was worn until then.
    pub(crate) fn worn_changed(&mut self, id: CreatureId, before: &Worn) {
        self.worn_changes(id, before);
        self.update_items_light(id);
    }

    /// C++ `Player::updateItemsLight`: the strongest light worn.
    fn update_items_light(&mut self, id: CreatureId) {
        let light = self.players.get(&id).map(Player::worn_light).unwrap_or_default();
        if let Some(creature) = self.creatures.get_mut(&id).filter(|creature| creature.items_light != light) {
            creature.items_light = light;
            condition_system::show_light(self, id);
        }
    }

    fn worn_changes(&mut self, id: CreatureId, before: &Worn) {
        let now = self.worn_by(id);
        let changed: Vec<usize> =
            SLOTS.filter(|&slot| before[slot].item != now[slot].item).collect();
        if changed.is_empty() {
            // Another item of the same kind may have other imbuements.
            if self.players.get(&id).is_some_and(|player| player.counted_imbuements != player.worn_imbuements()) {
                crate::game::imbuing::changed(self, id);
            }
            return;
        }
        let Some(player) = self.players.get_mut(&id) else { return };
        let worn_form = |ids: &Ids| get_item_type(ids.item).is_some_and(|it| it.transform_deequip_to != 0);
        let mut show = changed.iter().any(|&slot| worn_form(&before[slot]))
            && player.change_held(|player| {
                let holders = player.inventory.iter_mut().skip(1).flatten();
                holders.fold(false, |changed, item| {
                    changed | item.container.as_mut().is_some_and(|inner| take_off_inside(&mut inner.items))
                })
            });
        for &slot in &changed {
            let kind = get_item_type(now[slot].item);
            player.unfit_slots[slot] = kind.is_some_and(|it| !player.meets_equip(slot, it));
            let to = kind.map_or(0, |it| it.transform_equip_to);
            if to != 0 && !player.unfit_slots[slot] {
                if let Some(item) = player.inventory[slot].as_mut() {
                    show |= item.turn_into(to, None);
                }
            }
        }
        if show {
            self.refresh_held_windows(id);
        }
        let put_on = now;
        let now = self.worn_by(id);
        self.wear_conditions(id, &changed, &now);
        let backpack = usize::from(crate::game::quick_loot::BACKPACK_SLOT);
        if changed.contains(&backpack) {
            self.keep_loot_in_main_backpack(id);
        }
        self.wear_scripts(id, changed, before, &put_on);
        self.sync_abilities(id);
        self.equipment_changed(id, [before[SLOT_RIGHT].item, before[SLOT_LEFT].item]);
        crate::game::imbuing::update_tracker(self, id);
    }

    /// Conditions that last while the item is worn, each with its slot as id.
    fn wear_conditions(&mut self, id: CreatureId, changed: &[usize], now: &Worn) {
        let of_changed = |condition: &Condition| {
            usize::try_from(condition.condition_id).is_ok_and(|slot| changed.contains(&slot))
        };
        condition_system::remove_where(self, id, of_changed);
        for &slot in changed {
            let unfit = self.players.get(&id).is_none_or(|player| player.unfit_slots[slot]);
            let kind = get_item_type(now[slot].item).filter(|_| !unfit);
            let Some(gives) = kind.and_then(|it| it.abilities.as_deref()) else { continue };
            let lasting = |kind| Condition::new(kind, PERMANENT).with_condition_id(slot as i8);
            if gives.invisible {
                condition_system::add(self, id, lasting(ConditionType::Invisible));
            }
            if gives.health_gain != 0 || gives.mana_gain != 0 {
                let every = |ms: u32| ms_to_ticks(if ms == 0 { 1000 } else { ms.min(i32::MAX as u32) as i32 });
                let effect = Effect::Regeneration(Regeneration {
                    health_gain: gives.health_gain as i32,
                    health_interval: every(gives.health_ticks),
                    mana_gain: gives.mana_gain as i32,
                    mana_interval: every(gives.mana_ticks),
                    ..Regeneration::default()
                });
                condition_system::add(self, id, lasting(ConditionType::Regeneration).with_effect(effect));
            }
        }
    }

    pub(crate) fn wear_scripts(&mut self, id: CreatureId, changed: Vec<usize>, before: &Worn, now: &Worn) {
        if !scripts_can_run() {
            self.late_scripts.push(LateScript::Worn { id, changed, before: *before, now: *now });
            return;
        }
        let Some(lua) = self.lua.as_ref() else { return };
        for &slot in changed.iter().filter(|&&slot| before[slot].item != 0) {
            let gone = Item::from_type(before[slot].item, 1);
            match item_ref::push_loose(&lua.0, gone) {
                Ok(item) => wear_event(&lua.0, "deequip", id, (before[slot], item), slot),
                Err(error) => tracing::error!("item taken off: {error:?}"),
            }
        }
        for &slot in changed.iter().filter(|&&slot| now[slot].item != 0) {
            // An item that took another form has the scripts of both.
            let worn = self.worn_by(id)[slot];
            let forms = [Some(now[slot]), (worn.item != now[slot].item).then_some(worn)];
            for ids in forms.into_iter().flatten() {
                match item_ref::push_held(&lua.0, id, &[slot as u16]) {
                    Ok(item) => wear_event(&lua.0, "equip", id, (ids, item), slot),
                    Err(error) => tracing::error!("item put on: {error:?}"),
                }
            }
        }
    }

    /// Whether the script of an item lets the player put it on.
    pub(crate) fn script_allows_wearing(&self, id: CreatureId, item: &Item, slot: usize) -> bool {
        let Some(lua) = self.lua.as_ref() else { return true };
        let ids = Ids { item: item.type_id, action: item.action_id, unique: item.unique_id };
        item_ref::push_loose(&lua.0, item.clone())
            .is_ok_and(|item| dispatch_wear(&lua.0, "equip", id, (ids, item), slot, true))
    }

    /// The scripts of what is worn, when the player leaves.
    pub(crate) fn wear_scripts_at_logout(&mut self, id: CreatureId) {
        let worn = self.worn_by(id);
        let slots: Vec<usize> = SLOTS.filter(|&slot| worn[slot].item != 0).collect();
        self.wear_scripts(id, slots, &worn, &Worn::default());
    }

    /// Rebuild what the equipment gives, for the player and for the combat.
    pub(crate) fn sync_abilities(&mut self, id: CreatureId) {
        let Some(player) = self.players.get_mut(&id) else { return };
        player.recalculate_abilities();
        let abilities = &player.total_abilities;
        if let Some(creature) = self.creatures.get_mut(&id) {
            creature.armor = player.armor;
            creature.defense = player.defense;
            for i in 0..crate::items::abilities::COMBAT_COUNT {
                creature.absorb_percent[i] = abilities.absorb_percent[i].into();
                creature.absorb_flat[i] = abilities.absorb_flat[i];
                creature.reflect_percent[i] = abilities.reflect_percent[i].into();
                creature.reflect_flat[i] = abilities.reflect_flat[i];
                creature.increase_percent[i] = abilities.increase_percent[i].into();
            }
        }
        self.refresh_creature_speed(id);
        condition_system::send_icons(self, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::Creature;
    use crate::enums::creature::{CreatureType, VocationType};
    use crate::game::game::{PlayerToWorldMessage, WorldToPlayerMessage};
    use crate::items::abilities::Abilities;
    use crate::items::container::Container;
    use crate::items::item_script::ItemScript;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::utils::definitions::Position;
    use crate::world::tile::Tile;

    const ID: CreatureId = 0x1000_0001;
    const RING: u16 = 100;
    const RING_WORN: u16 = 101;
    const BAG: u16 = 102;
    const BOOTS: u16 = 103;
    const OLD_BOOTS: u16 = 104;
    const PLAIN_RING: u16 = 105;
    const SLOT_BAG: usize = 3;
    const SLOT_FEET: usize = 8;
    const SLOT_RING: usize = 9;

    fn kind(id: u16, slot: u32) -> ItemType {
        let mut it = ItemType::new(id);
        it.slot_position = ItemType::SLOTP_HAND | slot;
        it.flags.pickupable = true;
        it.flags.moveable = true;
        it
    }

    fn types() {
        let mut ring = kind(RING, ItemType::SLOTP_RING);
        ring.transform_equip_to = RING_WORN;
        ring.flags.stop_duration = true;
        let mut worn = kind(RING_WORN, ItemType::SLOTP_RING);
        worn.transform_deequip_to = RING;
        worn.decay_to = 0;
        worn.decay_time = 60;
        worn.abilities = Some(Box::new(Abilities {
            invisible: true,
            health_gain: 1,
            health_ticks: 3000,
            speed: 20,
            ..Abilities::default()
        }));
        let mut bag = kind(BAG, ItemType::SLOTP_BACKPACK);
        bag.flags.container = true;
        bag.max_items = 8;
        let mut boots = kind(BOOTS, ItemType::SLOTP_FEET);
        boots.decay_time = 2;
        boots.decay_to = OLD_BOOTS.into();
        let mut script = ItemScript::new("moveevent");
        script.read("level", "50");
        script.read("slot", "feet");
        boots.script = Some(Box::new(script));
        boots.abilities = Some(Box::new(Abilities { speed: 40, ..Abilities::default() }));
        let old = kind(OLD_BOOTS, ItemType::SLOTP_FEET);
        use_item_types([ring, worn, bag, boots, old, kind(PLAIN_RING, ItemType::SLOTP_RING)]);
    }

    /// A player with a bag, its window open, holding `items`.
    fn world(items: &[u16]) -> GameWorld {
        types();
        let mut world = GameWorld::default();
        let position = Position::new(100, 100, 7);
        world.map.write().set_tile(Tile::new(position));
        let mut player = Player::new(1, 1);
        player.creature_id = ID;
        player.vocation = VocationType::Knight;
        player.level = 50;
        player.capacity = 100_000;
        let mut content = Container::new(BAG.into(), 8);
        content.items = items.iter().map(|&id| Item::from_type(id, 1)).collect();
        let mut bag = Item::from_type(BAG, 1);
        bag.container = Some(Box::new(content));
        player.inventory[SLOT_BAG] = Some(bag);
        world.players.insert(ID, player);
        let mut creature = Creature::new(ID, "Wearer".into(), CreatureType::Player);
        creature.position = position;
        world.creatures.insert(ID, creature);
        world.handle_message(PlayerToWorldMessage::UseItem {
            player_id: ID,
            pos: Position::new(0xFFFF, SLOT_BAG as u16, 0),
            sprite_id: BAG,
            stack_pos: 0,
            index: 0,
        });
        assert!(world.players[&ID].open_containers.contains_key(&0));
        world
    }

    fn drag(world: &mut GameWorld, item: u16, from: Position, to: Position) {
        // The delay of the action before is over.
        world.tick_count += 20;
        world.handle_message(PlayerToWorldMessage::MoveObject {
            player_id: ID,
            from_pos: from,
            from_sprite: item,
            from_stack: 0,
            to_pos: to,
            to_sprite: 0,
            to_stack: 0,
            count: 1,
        });
    }

    fn slot(slot: usize) -> Position {
        Position::new(0xFFFF, slot as u16, 0)
    }

    fn window(index: u8) -> Position {
        Position::new(0xFFFF, 0x40, index)
    }

    fn worn_id(world: &GameWorld, slot: usize) -> u16 {
        world.worn_by(ID)[slot].item
    }

    fn in_bag(world: &GameWorld) -> Vec<u16> {
        let bag = world.players[&ID].inventory[SLOT_BAG].as_ref().unwrap();
        bag.container.as_ref().unwrap().items.iter().map(|item| item.type_id).collect()
    }

    fn conditions(world: &GameWorld) -> Vec<ConditionType> {
        world.creatures[&ID].conditions.iter().map(|condition| condition.condition_type).collect()
    }

    #[test]
    fn a_ring_takes_its_worn_form_and_goes_back() {
        let mut world = world(&[RING]);
        drag(&mut world, RING, window(0), slot(SLOT_RING));
        assert_eq!(worn_id(&world, SLOT_RING), RING_WORN);
        assert_eq!(conditions(&world), [ConditionType::Invisible, ConditionType::Regeneration]);
        assert_eq!(world.players[&ID].total_abilities.speed, 20);
        pass_time(&mut world, 1000);
        drag(&mut world, RING_WORN, slot(SLOT_RING), window(0));
        assert_eq!(in_bag(&world), [RING]);
        assert!(conditions(&world).is_empty());
        assert_eq!(world.players[&ID].total_abilities.speed, 0);
        let bag = world.players[&ID].inventory[SLOT_BAG].as_ref().unwrap();
        let ring = &bag.container.as_ref().unwrap().items[0];
        assert_eq!(ring.duration, 59_000, "the time left stays with the ring");
        pass_time(&mut world, 60_000);
        assert_eq!(in_bag(&world), [RING], "it only runs while worn");
    }

    #[test]
    fn a_ring_ends_and_boots_wear_out() {
        let mut world = world(&[RING, BOOTS]);
        drag(&mut world, RING, window(0), slot(SLOT_RING));
        drag(&mut world, BOOTS, window(0), slot(SLOT_FEET));
        assert_eq!(world.players[&ID].total_abilities.speed, 60);
        pass_time(&mut world, 2000);
        assert_eq!(worn_id(&world, SLOT_FEET), OLD_BOOTS);
        assert_eq!(world.players[&ID].total_abilities.speed, 20);
        pass_time(&mut world, 58_000);
        assert_eq!(worn_id(&world, SLOT_RING), 0);
        assert!(conditions(&world).is_empty());
    }

    #[test]
    fn an_item_dragged_to_a_taken_slot_changes_places() {
        let mut world = world(&[PLAIN_RING, OLD_BOOTS]);
        world.players.get_mut(&ID).unwrap().inventory[SLOT_RING] = Some(Item::from_type(RING, 1));
        world.worn_changed(ID, &Worn::default());
        drag(&mut world, PLAIN_RING, window(0), slot(SLOT_RING));
        assert_eq!(worn_id(&world, SLOT_RING), PLAIN_RING);
        assert_eq!(in_bag(&world), [RING, OLD_BOOTS]);
        drag(&mut world, OLD_BOOTS, window(1), slot(SLOT_RING));
        assert_eq!(worn_id(&world, SLOT_RING), PLAIN_RING, "boots are no ring");
        assert_eq!(in_bag(&world), [RING, OLD_BOOTS]);
    }

    #[test]
    fn an_item_of_the_floor_changes_places_too() {
        let mut world = world(&[]);
        let here = Position::new(100, 100, 7);
        world.players.get_mut(&ID).unwrap().inventory[SLOT_RING] = Some(Item::from_type(RING, 1));
        world.worn_changed(ID, &Worn::default());
        world.put_on_floor(here, vec![Item::from_type(PLAIN_RING, 1)]);
        drag(&mut world, PLAIN_RING, here, slot(SLOT_RING));
        assert_eq!(worn_id(&world, SLOT_RING), PLAIN_RING);
        let floor: Vec<u16> =
            world.map.read().get_tile(&here).unwrap().items.iter().map(|item| item.type_id).collect();
        assert_eq!(floor, [RING]);
    }

    #[test]
    fn the_item_of_the_browsed_slot_is_the_one_that_moves() {
        let bag_with = |item: u16| {
            let mut content = Container::new(BAG.into(), 8);
            content.items.push(Item::from_type(item, 1));
            Item { container: Some(Box::new(content)), ..Item::from_type(BAG, 1) }
        };
        let inside = |item: &Item| item.container.as_ref().map(|content| content.items[0].type_id);
        for asked in [0, 1] {
            let mut world = world(&[]);
            let here = Position::new(100, 100, 7);
            world.put_on_floor(here, vec![bag_with(RING), bag_with(PLAIN_RING)]);
            world.browse_field(ID, here);
            let windows = &world.players[&ID].open_containers;
            let (&cid, shown) = windows.iter().find(|(_, window)| window.position == Some(here)).unwrap();
            let wanted = inside(&shown.items[usize::from(asked)]);
            drag(&mut world, BAG, Position::new(0xFFFF, 0x40 | u16::from(cid), asked), window(0));
            let backpack = world.players[&ID].inventory[SLOT_BAG].as_ref().unwrap();
            let got: Vec<_> = backpack.container.iter().flat_map(|content| &content.items).map(inside).collect();
            assert_eq!(got, [wanted], "slot {asked}");
        }
    }

    #[test]
    fn what_was_picked_up_leaves_the_window_of_the_tile() {
        let mut world = world(&[]);
        let here = Position::new(100, 100, 7);
        world.put_on_floor(here, vec![Item::from_type(PLAIN_RING, 1)]);
        world.browse_field(ID, here);
        let shown = |world: &GameWorld| {
            let windows = world.players[&ID].open_containers.values();
            windows.filter(|window| window.position == Some(here)).map(|window| window.items.len()).sum::<usize>()
        };
        assert_eq!(shown(&world), 1);
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(ID, sender);
        drag(&mut world, PLAIN_RING, here, slot(SLOT_RING));
        assert_eq!((worn_id(&world, SLOT_RING), shown(&world)), (PLAIN_RING, 0));
        let mut packets = std::iter::from_fn(|| receiver.try_recv().ok()).filter_map(|message| match message {
            WorldToPlayerMessage::RawMessage { data } => data.first().copied(),
            _ => None,
        });
        assert!(packets.all(|opcode| opcode != 0x70), "it does not come back");
    }

    #[test]
    fn what_the_player_may_not_wear_gives_nothing() {
        let mut world = world(&[]);
        let player = world.players.get_mut(&ID).unwrap();
        player.level = 49;
        player.inventory[SLOT_FEET] = Some(Item::from_type(BOOTS, 1));
        world.worn_changed(ID, &Worn::default());
        assert_eq!(world.players[&ID].total_abilities.speed, 0);
    }

    #[test]
    fn scripts_hear_of_what_another_script_puts_on() {
        use crate::lua::world_bridge::{clear_world, set_world};
        let mut world = Box::new(world(&[]));
        let lua = crate::lua::environment::create_lua_state().unwrap();
        lua.load(
            r#"
            log = {}
            for _, kind in ipairs({ "onEquip", "onDeEquip" }) do
                local event = MoveEvent()
                event[kind](event, function(player, item, slot, isCheck)
                    log[#log + 1] = kind .. player:getName() .. item:getId() .. "in" .. slot .. tostring(isCheck)
                    return true
                end)
                event:id(105)
                event:register()
            end
            "#,
        )
        .exec()
        .unwrap();
        world.lua = Some(crate::game::game::SendLua(lua.clone()));
        world.players.get_mut(&ID).unwrap().name = "Wearer".into();
        set_world(&mut world);
        lua.load(&format!("Player({ID}):addItem({PLAIN_RING}, 1, true, 1, CONST_SLOT_RING)")).exec().unwrap();
        let log = |lua: &Lua| lua.load("return table.concat(log, ' ')").eval::<String>().unwrap();
        assert_eq!(log(&lua), "", "the first script has not ended");
        crate::game::steps::process(&mut world);
        assert_eq!(log(&lua), "onEquipWearer105in9false");
        drag(&mut world, PLAIN_RING, slot(SLOT_RING), window(0));
        assert!(log(&lua).ends_with(" onDeEquipWearer105in9false"), "{}", log(&lua));
        clear_world();
    }

    #[test]
    fn what_is_dropped_on_a_closed_container_goes_inside() {
        let mut world = world(&[PLAIN_RING, PLAIN_RING, BAG]);
        let inner = |world: &GameWorld| {
            let bag = world.players[&ID].inventory[SLOT_BAG].as_ref().unwrap();
            let inner = bag.container.as_ref().unwrap().items.iter().find(|item| item.type_id == BAG).unwrap();
            inner.container.as_ref().map_or(0, |container| container.items.len())
        };
        drag(&mut world, PLAIN_RING, window(0), window(2));
        assert_eq!((in_bag(&world), inner(&world)), (vec![PLAIN_RING, BAG], 1));
        // Its window shows the same.
        world.tick_count += 20;
        world.handle_message(PlayerToWorldMessage::UseItem {
            player_id: ID,
            pos: window(1),
            sprite_id: BAG,
            stack_pos: 1,
            index: 1,
        });
        drag(&mut world, PLAIN_RING, window(0), window(1));
        assert_eq!((in_bag(&world), inner(&world)), (vec![BAG], 2));
        assert!(world.players[&ID].open_containers.values().any(|window| window.items.len() == 2));
        // From the window of the inner bag to the slot of the outer one, and not into itself.
        drag(&mut world, PLAIN_RING, Position::new(0xFFFF, 0x41, 0), slot(SLOT_BAG));
        assert_eq!((in_bag(&world), inner(&world)), (vec![PLAIN_RING, BAG], 1));
        drag(&mut world, BAG, slot(SLOT_BAG), window(1));
        assert_eq!((in_bag(&world), inner(&world)), (vec![PLAIN_RING, BAG], 1));
    }
}
