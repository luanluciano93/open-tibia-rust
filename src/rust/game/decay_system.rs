//! Item decay scheduling and execution.
//!
//! Only items on the ground are here: what is held or in a depot keeps its
//! duration.

use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::utils::definitions::Position;
use crate::world::map::Map;
use std::array;

const DECAY_BUCKET_COUNT: usize = 4;
/// Rotations of the decay wheel per second. `process_decay` runs every 5
/// server ticks (~250ms — see `tick.rs`), and after BUG #2's fix entries
/// surviving a drain are re-pushed into the *same* bucket — so each entry
/// is decremented once per full 4-bucket rotation = 1 second.
///
/// Hence `ticks_remaining = decay_time_seconds * 1`. The constant is kept
/// for clarity and to localize any future server-tick rate changes.
const DECAY_TICKS_PER_SECOND: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecayAction {
    Transform {
        position: Position,
        item_id: u16,
        to_item_id: u16,
        item_index: Option<usize>,
    },
    Remove {
        position: Position,
        item_id: u16,
        item_index: Option<usize>,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct DecayEntry {
    pub position: Position,
    pub item_index: Option<usize>,
    pub item_id: u16,
    pub decay_to: Option<u16>,
    pub ticks_remaining: u32,
    /// Placed by the map file: it changes, but never disappears.
    pub from_map: bool,
}

#[derive(Debug)]
pub struct DecaySystem {
    pub buckets: [Vec<DecayEntry>; DECAY_BUCKET_COUNT],
    pub current_bucket: usize,
}

impl DecaySystem {
    pub fn new() -> Self {
        Self {
            buckets: array::from_fn(|_| Vec::new()),
            current_bucket: 0,
        }
    }

    /// Schedule decay for an item assumed to be a fresh instance with
    /// default state (no `unique_id`, decay enabled). Backward-compatible
    /// entrypoint.
    ///
    /// For known [`Item`] instances, prefer [`Self::add_decay_for_item`]
    /// which performs the full instance check equivalent to C++
    /// `Item::canDecay` (`unique_id`, decay state, decay_to < 0).
    pub fn add_decay(&mut self, position: Position, item_index: usize, item_id: u16) {
        self.add_decay_with_context(position, item_index, item_id, 0, false);
    }

    /// Schedule decay for a known [`Item`] instance, applying the full
    /// `Item::can_decay()` contract (`unique_id`, `decay_to < 0`, decay
    /// stopping/disabled). Mirror of C++ `Decay::startDecay` which gates on
    /// `Item::canDecay`.
    pub fn add_decay_for_item(&mut self, position: Position, item_index: usize, item: &Item) {
        if !item.can_decay() {
            return;
        }
        // can_decay() already covered unique_id and decay state; pass
        // sentinels to avoid double-checking.
        self.add_decay_with_context(position, item_index, item.type_id, 0, false);
    }

    /// Lower-level helper: schedules decay only if both the [`ItemType`]
    /// (has `decay_time > 0`) and the per-instance flags
    /// (`unique_id == 0`, `decay_disabled == false`) allow it.
    /// Mirror of C++ `Decay::startDecay`, which checks `Item::canDecay`.
    pub fn add_decay_with_context(
        &mut self,
        position: Position,
        item_index: usize,
        item_id: u16,
        unique_id: u16,
        decay_disabled: bool,
    ) {
        // BUG #3 fix: per-instance gate. Items with a unique_id or with
        // decay explicitly disabled must never enter the decay queue,
        // regardless of their ItemType template.
        if unique_id != 0 || decay_disabled {
            return;
        }

        let Some(item_type) = get_item_type(item_id) else {
            return;
        };
        if !item_type.has_decay() || item_type.decay_time == 0 {
            return;
        }
        let ticks_remaining = item_type
            .decay_time
            .saturating_mul(DECAY_TICKS_PER_SECOND)
            .max(1);
        self.schedule_decay(
            position,
            Some(item_index),
            item_id,
            item_type.decay_target(),
            ticks_remaining,
        );
    }

    pub fn schedule_decay(
        &mut self,
        position: Position,
        item_index: Option<usize>,
        item_id: u16,
        decay_to: Option<u16>,
        ticks_remaining: u32,
    ) {
        if ticks_remaining == 0 {
            return;
        }

        // BUG #5 fix: normalize `Some(0)` to `None`. In Canary C++, a
        // decayTo of 0 is the sentinel for "remove on decay", not
        // "transform into item id 0". `ItemType::decay_target()` already
        // filters `decay_to <= 0` to `None`, but defensive callers can
        // still pass `Some(0)` directly. Treat it as Remove to mirror
        // C++ `Decay::internalDecayItem`
        // (`decayTo == 0 -> g_game.internalRemoveItem`).
        let decay_to = decay_to.filter(|&id| id != 0);

        self.buckets[self.current_bucket].push(DecayEntry {
            position,
            item_index,
            item_id,
            decay_to,
            ticks_remaining,
            from_map: false,
        });
    }

    /// Start the decay of what the map file placed: only what nobody can carry
    /// away, as `MapCache::createItem` in C++. There the tile starts when it is
    /// first visited; here the whole map is loaded, so everything starts now.
    pub fn add_map_items(&mut self, map: &Map) -> usize {
        let mut count = 0;
        for (&(x, y, z), tile) in &map.tiles {
            for (index, item) in tile.items.iter().enumerate() {
                let Some(kind) = get_item_type(item.type_id).filter(|_| item.unique_id == 0) else {
                    continue;
                };
                let Some(target) = kind.decay_target().filter(|_| kind.decay_time > 0) else {
                    continue;
                };
                if kind.flags.moveable {
                    continue;
                }
                // Spread over the wheel, so that no tick has to walk them all.
                let bucket = count % DECAY_BUCKET_COUNT;
                self.buckets[bucket].push(DecayEntry {
                    position: Position { x, y, z },
                    item_index: Some(index),
                    item_id: item.type_id,
                    decay_to: Some(target),
                    ticks_remaining: kind.decay_time.saturating_mul(DECAY_TICKS_PER_SECOND),
                    from_map: true,
                });
                count += 1;
            }
        }
        count
    }

    pub fn move_decay(
        &mut self,
        from_position: Position,
        from_item_index: usize,
        item_id: u16,
        to_position: Position,
        to_item_index: usize,
    ) {
        if let Some(entry) = self.find_entry_mut(from_position, Some(from_item_index), item_id) {
            entry.position = to_position;
            entry.item_index = Some(to_item_index);
            return;
        }

        self.add_decay(to_position, to_item_index, item_id);
    }

    pub fn remove_decay(&mut self, position: Position, item_index: usize, item_id: u16) {
        if remove_matching_entry(&mut self.buckets, position, Some(item_index), item_id, true) {
            return;
        }
        let _ = remove_matching_entry(
            &mut self.buckets,
            position,
            Some(item_index),
            item_id,
            false,
        );
    }

    /// Stop what decays on the tiles that `gone` says were replaced.
    pub fn forget(&mut self, gone: impl Fn(Position) -> bool) {
        for bucket in &mut self.buckets {
            bucket.retain(|entry| !gone(entry.position));
        }
    }

    /// Seconds until an item decays, `None` when it is not decaying.
    pub fn time_left(&self, position: Position, item_index: usize, item_id: u16) -> Option<u32> {
        let find = |exact| {
            find_entry_index(&self.buckets, position, Some(item_index), item_id, exact)
        };
        let (bucket, entry) = find(true).or_else(|| find(false))?;
        Some(self.buckets[bucket][entry].ticks_remaining)
    }

    /// The items of a tile changed: what stays keeps the time it had left.
    pub fn resync_position(&mut self, position: Position, items: &[Item]) {
        let mut before = Vec::new();
        for bucket in &mut self.buckets {
            before.extend(bucket.iter().filter(|entry| entry.position == position).copied());
            bucket.retain(|entry| entry.position != position);
        }
        before.sort_by_key(|entry| entry.item_index);
        for (index, item) in items.iter().enumerate() {
            match before.iter().position(|entry| entry.item_id == item.type_id) {
                Some(known) => {
                    let mut entry = before.remove(known);
                    entry.item_index = Some(index);
                    self.buckets[self.current_bucket].push(entry);
                }
                None => self.add_decay_for_item(position, index, item),
            }
        }
    }

    pub fn process_tick(&mut self) -> Vec<DecayAction> {
        // BUG #2 fix: drain the current bucket BEFORE rotating, and re-push
        // surviving entries into the SAME bucket (now empty after
        // `mem::take`). With 4 buckets, that means an entry will be
        // drained again exactly 4 process_tick calls later — a full
        // rotation = 1 second. Previously we rotated first and re-pushed
        // into the next bucket, causing entries to re-fire after only 1
        // process_tick (4× faster than intended).
        let bucket_index = self.current_bucket;

        let mut actions = Vec::new();
        for mut entry in std::mem::take(&mut self.buckets[bucket_index]) {
            entry.ticks_remaining = entry.ticks_remaining.saturating_sub(1);
            if entry.ticks_remaining > 0 {
                self.buckets[bucket_index].push(entry);
                continue;
            }

            match entry.decay_to {
                Some(to_item_id) => {
                    // Mirror C++ Decay::internalDecayItem: defend against
                    // malformed item data where an item's decay_to equals its
                    // own id (or its transform_equip_to / transform_deequip_to)
                    // — would otherwise loop forever transforming-into-itself.
                    let cycle = to_item_id == entry.item_id
                        || get_item_type(entry.item_id).is_some_and(|t| {
                            (t.transform_equip_to != 0 && t.transform_equip_to == entry.item_id)
                                || (t.transform_deequip_to != 0
                                    && t.transform_deequip_to == entry.item_id)
                        });
                    if cycle {
                        actions.push(DecayAction::Remove {
                            position: entry.position,
                            item_id: entry.item_id,
                            item_index: entry.item_index,
                        });
                        continue;
                    }

                    actions.push(DecayAction::Transform {
                        position: entry.position,
                        item_id: entry.item_id,
                        to_item_id,
                        item_index: entry.item_index,
                    });

                    if let Some(item_type) = get_item_type(to_item_id) {
                        if item_type.decay_time > 0 {
                            let next_ticks = item_type
                                .decay_time
                                .saturating_mul(DECAY_TICKS_PER_SECOND)
                                .max(1);
                            self.schedule_decay(
                                entry.position,
                                entry.item_index,
                                to_item_id,
                                item_type.decay_target(),
                                next_ticks,
                            );
                            if let Some(next) = self.buckets[bucket_index].last_mut() {
                                next.from_map = entry.from_map;
                            }
                        }
                    }
                }
                None if entry.from_map => {}
                None => actions.push(DecayAction::Remove {
                    position: entry.position,
                    item_id: entry.item_id,
                    item_index: entry.item_index,
                }),
            }
        }

        // BUG #2 fix: advance the bucket cursor only after the loop.
        // Surviving entries (and chained `schedule_decay` from transforms)
        // all landed in `bucket_index` (== old `current_bucket`), giving
        // them a full rotation before being drained again.
        self.current_bucket = (self.current_bucket + 1) % self.buckets.len();

        actions
    }

    pub fn process_decay(&mut self, world: &mut GameWorld) {
        for action in self.process_tick() {
            apply_decay_action(world, action);
        }
    }

    fn find_entry_mut(
        &mut self,
        position: Position,
        item_index: Option<usize>,
        item_id: u16,
    ) -> Option<&mut DecayEntry> {
        let (bucket_index, entry_index) =
            find_entry_index(&self.buckets, position, item_index, item_id, true).or_else(|| {
                find_entry_index(&self.buckets, position, item_index, item_id, false)
            })?;

        self.buckets
            .get_mut(bucket_index)
            .and_then(|bucket| bucket.get_mut(entry_index))
    }
}

impl Default for DecaySystem {
    fn default() -> Self {
        Self::new()
    }
}

pub fn process_decay(world: &mut GameWorld) {
    let mut decay_system = std::mem::take(&mut world.decay_system);
    decay_system.process_decay(world);
    world.decay_system = decay_system;
}

fn apply_decay_action(world: &mut GameWorld, action: DecayAction) {
    match action {
        DecayAction::Transform {
            position,
            item_id,
            to_item_id,
            item_index,
        } => {
            let Some(index) = find_item_index(world, position, item_index, item_id) else {
                return;
            };

            if let Some(tile) = world.map.write().get_tile_mut(&position) {
                if let Some(item) = tile.items.get_mut(index) {
                    item.type_id = to_item_id;
                } else {
                    return;
                }
            } else {
                return;
            }

            world.map.write().prune_ground(&position);
            crate::game::ground_containers::refresh_windows(world, position);

            let snapshot = world.map.read().get_tile(&position).cloned();
            world.broadcast_in_range(
                &position,
                9,
                7,
                WorldToPlayerMessage::TileUpdate { position, tile: snapshot },
            );
        }
        DecayAction::Remove {
            position,
            item_id,
            item_index,
        } => {
            let Some(index) = find_item_index(world, position, item_index, item_id) else {
                return;
            };

            if let Some(tile) = world.map.write().get_tile_mut(&position) {
                if index < tile.items.len() {
                    tile.items.remove(index);
                } else {
                    return;
                }
            } else {
                return;
            }

            world.map.write().prune_ground(&position);
            crate::game::ground_containers::refresh_windows(world, position);

            let snapshot = world.map.read().get_tile(&position).cloned();
            world.broadcast_in_range(
                &position,
                9,
                7,
                WorldToPlayerMessage::TileUpdate { position, tile: snapshot },
            );
        }
    }
}

fn find_item_index(
    world: &GameWorld,
    position: Position,
    preferred_index: Option<usize>,
    item_id: u16,
) -> Option<usize> {
    let map_guard = world.map.read();
    let tile = map_guard.get_tile(&position)?;
    if let Some(index) = preferred_index {
        if tile
            .items
            .get(index)
            .is_some_and(|item| item.type_id == item_id)
        {
            return Some(index);
        }
    }
    tile.items.iter().position(|item| item.type_id == item_id)
}

fn remove_matching_entry(
    buckets: &mut [Vec<DecayEntry>; DECAY_BUCKET_COUNT],
    position: Position,
    item_index: Option<usize>,
    item_id: u16,
    match_index: bool,
) -> bool {
    for bucket in buckets {
        if let Some(index) = bucket.iter().position(|entry| {
            entry.position == position
                && entry.item_id == item_id
                && (!match_index || entry.item_index == item_index)
        }) {
            bucket.remove(index);
            return true;
        }
    }
    false
}

fn find_entry_index(
    buckets: &[Vec<DecayEntry>; DECAY_BUCKET_COUNT],
    position: Position,
    item_index: Option<usize>,
    item_id: u16,
    match_index: bool,
) -> Option<(usize, usize)> {
    for (bucket_index, bucket) in buckets.iter().enumerate() {
        if let Some(entry_index) = bucket.iter().position(|entry| {
            entry.position == position
                && entry.item_id == item_id
                && (!match_index || entry.item_index == item_index)
        }) {
            return Some((bucket_index, entry_index));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::item::ObjectCategory;
    use crate::items::item_type::{ItemFlags, ItemType, ITEM_TYPES};
    use std::collections::HashMap;

    fn ensure_item_registry() {
        ITEM_TYPES.get_or_init(|| {
            let mut map = HashMap::new();

            let mut helmet = ItemType::new(100);
            helmet.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            helmet.weight = 100;
            helmet.slot_position = 1;
            map.insert(helmet.id, helmet);

            let mut backpack = ItemType::new(1988);
            backpack.flags = ItemFlags {
                container: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            backpack.max_items = 8;
            backpack.slot_position = 3;
            map.insert(backpack.id, backpack);

            let mut gold = ItemType::new(3031);
            gold.flags = ItemFlags {
                stackable: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            gold.weight = 25;
            gold.category = ObjectCategory::Gold;
            map.insert(gold.id, gold);

            let mut potion = ItemType::new(266);
            potion.flags = ItemFlags {
                useable: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            potion.category = ObjectCategory::Potions;
            map.insert(potion.id, potion);

            let mut corpse = ItemType::new(500);
            corpse.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            corpse.category = ObjectCategory::Others;
            corpse.decay_time = 1;
            corpse.decay_to = 501;
            map.insert(corpse.id, corpse);

            let mut skeleton = ItemType::new(501);
            skeleton.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            skeleton.category = ObjectCategory::Others;
            skeleton.decay_time = 1;
            skeleton.decay_to = 0;
            map.insert(skeleton.id, skeleton);

            map
        });
    }

    #[test]
    fn test_decay_stages_transform_then_remove() {
        ensure_item_registry();

        let position = Position::new(100, 100, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(position, Some(0), 500, Some(501), 1);

        let first = system.process_tick();
        assert_eq!(
            first,
            vec![DecayAction::Transform {
                position,
                item_id: 500,
                to_item_id: 501,
                item_index: Some(0),
            }]
        );

        // After BUG #2 fix the chained skeleton entry sits in the original
        // bucket (cursor rotated AFTER the loop), so the next drain of
        // that bucket happens exactly DECAY_BUCKET_COUNT process_tick
        // calls later. skeleton.decay_time=1s ⇒ ticks_remaining=1 ⇒ fires
        // on the very next drain of the origin bucket.
        let mut second = Vec::new();
        for _ in 0..DECAY_BUCKET_COUNT {
            second = system.process_tick();
        }
        assert_eq!(
            second,
            vec![DecayAction::Remove {
                position,
                item_id: 501,
                item_index: Some(0),
            }]
        );
    }

    // ── Sessao 9c — testes adicionais ─────────────────────────────────────

    #[test]
    fn test_new_decay_system_starts_empty() {
        let system = DecaySystem::new();
        assert_eq!(system.current_bucket, 0);
        for bucket in &system.buckets {
            assert!(bucket.is_empty());
        }
        assert_eq!(system.buckets.len(), 4);
    }

    #[test]
    fn test_default_equals_new() {
        let a = DecaySystem::default();
        let b = DecaySystem::new();
        assert_eq!(a.current_bucket, b.current_bucket);
        assert_eq!(a.buckets.len(), b.buckets.len());
    }

    #[test]
    fn test_schedule_decay_zero_ticks_is_noop() {
        let mut system = DecaySystem::new();
        system.schedule_decay(Position::new(1, 1, 7), Some(0), 100, None, 0);
        for bucket in &system.buckets {
            assert!(bucket.is_empty());
        }
    }

    #[test]
    fn test_bucket_rotation_4_cycle() {
        let mut system = DecaySystem::new();
        // After 4 process_tick calls, current_bucket should return to 0.
        let starts = [0usize, 1, 2, 3, 0, 1];
        for &expected in starts.iter().take(4) {
            assert_eq!(system.current_bucket, expected);
            system.process_tick();
        }
        assert_eq!(system.current_bucket, 0); // wrapped
        // Two more rotations
        system.process_tick();
        system.process_tick();
        assert_eq!(system.current_bucket, 2);
    }

    #[test]
    fn test_decay_remove_no_target() {
        // Item with decay_to = None goes straight to Remove action.
        let position = Position::new(50, 60, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(position, Some(2), 999, None, 1);
        let actions = system.process_tick();
        assert_eq!(actions.len(), 1);
        match actions[0] {
            DecayAction::Remove { item_id, item_index, .. } => {
                assert_eq!(item_id, 999);
                assert_eq!(item_index, Some(2));
            }
            _ => panic!("expected Remove"),
        }
    }

    #[test]
    fn test_remove_decay_drops_entry() {
        let position = Position::new(10, 10, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(position, Some(0), 500, Some(501), 5);
        // Verify entry exists
        let total_before: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total_before, 1);

        system.remove_decay(position, 0, 500);
        let total_after: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total_after, 0);
    }

    #[test]
    fn test_remove_decay_unknown_is_noop() {
        let mut system = DecaySystem::new();
        // Removing an entry that does not exist must not panic
        system.remove_decay(Position::new(0, 0, 0), 0, 500);
        // No-op: state remains empty
        for bucket in &system.buckets {
            assert!(bucket.is_empty());
        }
    }

    #[test]
    fn test_move_decay_relocates_entry() {
        let from = Position::new(10, 10, 7);
        let to = Position::new(20, 20, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(from, Some(3), 500, Some(501), 5);

        system.move_decay(from, 3, 500, to, 1);

        let mut found = None;
        for bucket in &system.buckets {
            for entry in bucket {
                if entry.item_id == 500 {
                    found = Some(*entry);
                }
            }
        }
        let entry = found.expect("entry should still exist after move");
        assert_eq!(entry.position, to);
        assert_eq!(entry.item_index, Some(1));
    }

    #[test]
    fn test_move_decay_creates_new_when_missing() {
        // If source not present, move_decay falls back to add_decay (which uses
        // ItemType.decay_time). Item 500 has decay_time = 1.
        ensure_item_registry();
        let to = Position::new(20, 20, 7);
        let mut system = DecaySystem::new();
        system.move_decay(Position::new(0, 0, 0), 99, 500, to, 0);

        let total: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total, 1, "should fall back to add_decay");
    }

    #[test]
    fn test_resync_position_clears_then_repopulates() {
        ensure_item_registry();
        let pos = Position::new(5, 5, 7);
        let mut system = DecaySystem::new();

        // The corpse was at another index and has 10 seconds left.
        system.schedule_decay(pos, Some(99), 500, Some(501), 10);
        system.schedule_decay(pos, Some(98), 777, None, 10);
        let items = vec![Item::from_type(500, 1), Item::from_type(100, 1)];
        system.resync_position(pos, &items);

        let entries_at_pos: Vec<DecayEntry> = system
            .buckets
            .iter()
            .flatten()
            .copied()
            .filter(|entry| entry.position == pos)
            .collect();

        assert_eq!(entries_at_pos.len(), 1);
        assert_eq!(entries_at_pos[0].item_id, 500);
        assert_eq!(entries_at_pos[0].item_index, Some(0));
        assert_eq!(entries_at_pos[0].ticks_remaining, 10);
    }

    #[test]
    fn what_the_map_placed_never_disappears() {
        let mut system = DecaySystem::new();
        system.schedule_decay(Position::new(5, 5, 7), Some(0), 64_000, None, 1);
        system.buckets[0][0].from_map = true;
        assert!(system.process_tick().is_empty());
        assert!(system.buckets.iter().all(Vec::is_empty));
    }

    #[test]
    fn test_add_decay_skips_items_without_decay() {
        ensure_item_registry();
        let mut system = DecaySystem::new();
        // Item 100 (helmet) has no decay_time -> add_decay must be a no-op
        system.add_decay(Position::new(1, 2, 3), 0, 100);
        for bucket in &system.buckets {
            assert!(bucket.is_empty());
        }
    }

    #[test]
    fn test_add_decay_unknown_item_is_noop() {
        let mut system = DecaySystem::new();
        // Item id 65535 not registered -> get_item_type returns None
        system.add_decay(Position::new(1, 2, 3), 0, 65535);
        for bucket in &system.buckets {
            assert!(bucket.is_empty());
        }
    }

    #[test]
    fn test_multiple_entries_same_bucket() {
        let pos1 = Position::new(1, 1, 7);
        let pos2 = Position::new(2, 2, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos1, Some(0), 500, Some(501), 1);
        system.schedule_decay(pos2, Some(0), 500, Some(501), 1);

        let actions = system.process_tick();
        assert_eq!(actions.len(), 2);
        // Both entries should have been transformed
        let positions: Vec<Position> = actions
            .iter()
            .map(|action| match action {
                DecayAction::Transform { position, .. } => *position,
                DecayAction::Remove { position, .. } => *position,
            })
            .collect();
        assert!(positions.contains(&pos1));
        assert!(positions.contains(&pos2));
    }

    #[test]
    fn test_ticks_remaining_decrements_across_buckets() {
        // BUG #2 fix: ticks_remaining is now in *bucket rotations*. With
        // DECAY_BUCKET_COUNT=4, a fresh entry with ticks_remaining=N fires
        // on call index (N-1) * DECAY_BUCKET_COUNT (zero-indexed): the
        // first drain decrements N→N-1, then N-1 full rotations are
        // needed before the entry returns to its origin bucket and the
        // last drain decrements 1→0.
        let pos = Position::new(1, 1, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(501), 3);
        let fire_index = (3 - 1) * DECAY_BUCKET_COUNT;
        for tick in 0..fire_index {
            let actions = system.process_tick();
            assert!(actions.is_empty(), "should not fire on tick {}", tick);
        }
        let last = system.process_tick();
        assert_eq!(last.len(), 1, "should fire on tick {}", fire_index);
    }

    #[test]
    fn test_decay_action_equality() {
        // Sanity check on PartialEq derive used elsewhere
        let pos = Position::new(1, 1, 7);
        let a = DecayAction::Remove { position: pos, item_id: 1, item_index: Some(0) };
        let b = DecayAction::Remove { position: pos, item_id: 1, item_index: Some(0) };
        let c = DecayAction::Remove { position: pos, item_id: 2, item_index: Some(0) };
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn test_decay_self_cycle_is_removed_not_transformed() {
        // Defensive parity with C++ Decay::internalDecayItem: an item whose
        // decay_to equals its own id (data corruption / bugged item.xml) must
        // not loop forever — it must be removed instead.
        let pos = Position::new(8, 8, 7);
        let mut system = DecaySystem::new();
        // Schedule a self-referencing decay (item 999 -> 999) with 1 tick.
        system.schedule_decay(pos, Some(0), 999, Some(999), 1);
        let actions = system.process_tick();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0], DecayAction::Remove { item_id: 999, .. }),
            "self-referencing decay must produce Remove, got {:?}",
            actions[0]
        );
        // No follow-up entries should have been re-scheduled.
        let remaining: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(remaining, 0, "no entries should linger after cycle break");
    }

    #[test]
    fn test_decay_chain_corpse_to_skeleton_to_remove() {
        // Item 500 (corpse, decay_time=1s) decays to 501 (skeleton,
        // decay_time=1s) which decays to id 0 (remove). After BUG #2 fix,
        // ticks_remaining is in rotation units; with DECAY_BUCKET_COUNT=4
        // each rotation takes 4 process_tick calls, so each 1-second stage
        // fires within the next 4 process_tick calls.
        ensure_item_registry();
        let pos = Position::new(7, 7, 7);
        let mut system = DecaySystem::new();
        system.add_decay(pos, 0, 500);

        // After 4 ticks: corpse -> skeleton (Transform)
        let mut transform_action = None;
        for _ in 0..4 {
            let actions = system.process_tick();
            if !actions.is_empty() {
                transform_action = Some(actions[0].clone());
                break;
            }
        }
        let transform = transform_action.expect("should have transformed");
        assert!(matches!(transform, DecayAction::Transform { to_item_id: 501, .. }));

        // After 4 more ticks: skeleton (501) decays to id 0 -> Remove
        let mut remove_action = None;
        for _ in 0..4 {
            let actions = system.process_tick();
            if !actions.is_empty() {
                remove_action = Some(actions[0].clone());
                break;
            }
        }
        let remove = remove_action.expect("should have removed");
        assert!(matches!(remove, DecayAction::Remove { item_id: 501, .. }));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9q — testes adicionais (cobertura ampliada)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decay_entry_clone_copy_roundtrip() {
        let entry = DecayEntry {
            position: Position::new(1, 2, 3),
            item_index: Some(4),
            item_id: 500,
            decay_to: Some(501),
            ticks_remaining: 12,
            from_map: false,
        };
        let copy = entry;
        assert_eq!(copy.position, entry.position);
        assert_eq!(copy.item_index, entry.item_index);
        assert_eq!(copy.item_id, entry.item_id);
        assert_eq!(copy.decay_to, entry.decay_to);
        assert_eq!(copy.ticks_remaining, entry.ticks_remaining);
    }

    #[test]
    fn test_decay_action_transform_equality() {
        let pos = Position::new(1, 1, 7);
        let a = DecayAction::Transform {
            position: pos,
            item_id: 500,
            to_item_id: 501,
            item_index: Some(0),
        };
        let b = DecayAction::Transform {
            position: pos,
            item_id: 500,
            to_item_id: 501,
            item_index: Some(0),
        };
        let c = DecayAction::Transform {
            position: pos,
            item_id: 500,
            to_item_id: 502, // different
            item_index: Some(0),
        };
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn test_schedule_decay_to_specific_bucket_on_rotation() {
        // Apos N rotacoes, novas entries devem ir para bucket N % 4
        let mut system = DecaySystem::new();
        for _ in 0..5 {
            system.process_tick();
        }
        assert_eq!(system.current_bucket, 1);
        system.schedule_decay(Position::new(1, 1, 7), Some(0), 500, Some(501), 4);
        assert_eq!(system.buckets[1].len(), 1);
        for (i, b) in system.buckets.iter().enumerate() {
            if i != 1 {
                assert!(b.is_empty());
            }
        }
    }

    #[test]
    fn test_remove_decay_with_index_then_without() {
        // remove_decay tenta primeiro com match exato de item_index, depois sem
        let position = Position::new(10, 10, 7);
        let mut system = DecaySystem::new();
        // Schedule com item_index = 5
        system.schedule_decay(position, Some(5), 500, Some(501), 5);

        // Removendo com index errado: nao deve remover por match exato, mas
        // a chamada inclui um fallback sem match — ja que so existe esta
        // entry com item_id=500, ela acaba sendo removida pelo fallback.
        system.remove_decay(position, 99, 500);
        let total: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total, 0, "fallback sem match remove a entrada");
    }

    #[test]
    fn test_remove_decay_distinct_item_ids_preserved() {
        let position = Position::new(10, 10, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(position, Some(0), 500, Some(501), 5);
        system.schedule_decay(position, Some(1), 999, None, 5);

        system.remove_decay(position, 0, 500);
        let total: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total, 1, "999 nao deve ser afetado pela remocao de 500");
    }

    #[test]
    fn test_resync_with_empty_items_clears_position() {
        ensure_item_registry();
        let pos = Position::new(50, 50, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(501), 5);

        // Resync com vec vazio deve apenas limpar
        system.resync_position(pos, &[]);
        let total: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total, 0);
    }

    #[test]
    fn test_resync_does_not_touch_other_positions() {
        ensure_item_registry();
        let pos_a = Position::new(10, 10, 7);
        let pos_b = Position::new(20, 20, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos_a, Some(0), 500, Some(501), 5);
        system.schedule_decay(pos_b, Some(0), 500, Some(501), 5);

        // Resync apenas pos_a
        system.resync_position(pos_a, &[]);

        let entries_b: Vec<_> = system
            .buckets
            .iter()
            .flatten()
            .filter(|e| e.position == pos_b)
            .collect();
        assert_eq!(entries_b.len(), 1, "entries em pos_b devem permanecer");
    }

    #[test]
    fn test_move_decay_preserves_remaining_ticks() {
        let from = Position::new(10, 10, 7);
        let to = Position::new(20, 20, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(from, Some(3), 500, Some(501), 42);

        system.move_decay(from, 3, 500, to, 1);

        let entry = system
            .buckets
            .iter()
            .flatten()
            .find(|e| e.item_id == 500)
            .expect("entry should exist");
        assert_eq!(entry.ticks_remaining, 42, "ticks devem ser preservados");
        assert_eq!(entry.decay_to, Some(501));
    }

    #[test]
    fn test_process_tick_returns_empty_for_empty_bucket() {
        let mut system = DecaySystem::new();
        let actions = system.process_tick();
        assert!(actions.is_empty());
        // bucket rotacionou
        assert_eq!(system.current_bucket, 1);
    }

    #[test]
    fn test_process_tick_keeps_entry_until_zero() {
        // BUG #2 fix: ticks_remaining=N now fires on call index
        // (N-1) * DECAY_BUCKET_COUNT. For N=8: fire_index = 28.
        let pos = Position::new(1, 1, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(501), 8);
        let fire_index = (8 - 1) * DECAY_BUCKET_COUNT;
        for i in 0..=fire_index {
            let actions = system.process_tick();
            if i == fire_index {
                assert_eq!(actions.len(), 1, "fire on call index {}", fire_index);
            } else {
                assert!(actions.is_empty(), "tick {} should not fire", i);
            }
        }
    }

    #[test]
    fn test_add_decay_uses_decay_time_from_item_type() {
        ensure_item_registry();
        // After BUG #2 fix, ticks_remaining is in *rotations* (1 rotation =
        // 1 second). Item 500 (corpse) has decay_time=1s ⇒ ticks_remaining=1.
        let mut system = DecaySystem::new();
        system.add_decay(Position::new(1, 1, 7), 0, 500);
        let entry = system
            .buckets
            .iter()
            .flatten()
            .next()
            .expect("entry");
        assert_eq!(entry.ticks_remaining, 1);
        assert_eq!(entry.decay_to, Some(501));
    }

    #[test]
    fn test_decay_action_transform_vs_remove_distinct() {
        let pos = Position::new(1, 1, 7);
        let t = DecayAction::Transform {
            position: pos,
            item_id: 1,
            to_item_id: 2,
            item_index: Some(0),
        };
        let r = DecayAction::Remove {
            position: pos,
            item_id: 1,
            item_index: Some(0),
        };
        assert_ne!(t, r);
    }

    #[test]
    fn test_schedule_decay_with_none_target_remove() {
        let pos = Position::new(50, 50, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(7), 999, None, 1);

        let actions = system.process_tick();
        assert_eq!(actions.len(), 1);
        match actions[0] {
            DecayAction::Remove { item_id, item_index, .. } => {
                assert_eq!(item_id, 999);
                assert_eq!(item_index, Some(7));
            }
            _ => panic!("expected Remove with None target"),
        }
    }

    #[test]
    fn test_add_decay_clamps_min_ticks_to_one() {
        // Mesmo se decay_time=0... mas verificamos ja que esse caso eh skip,
        // testamos o branch where decay_time > 0 mas ja resulta em ticks >= 1.
        // O codigo usa .max(1) antes de retornar — verifica que ele nao
        // permita 0 ticks.
        ensure_item_registry();
        let mut system = DecaySystem::new();
        system.add_decay(Position::new(1, 1, 7), 0, 500);
        let entry = system.buckets.iter().flatten().next().unwrap();
        assert!(entry.ticks_remaining >= 1);
    }

    #[test]
    fn test_buckets_independent_after_rotation() {
        // BUG #2 fix: surviving entries stay in their original bucket so
        // they wait a full rotation before the next drain. After one
        // process_tick call, the entry remains in bucket 0 (not bucket 1)
        // and the cursor advances to 1.
        let mut system = DecaySystem::new();
        system.schedule_decay(Position::new(1, 1, 7), Some(0), 500, Some(501), 10);
        assert_eq!(system.buckets[0].len(), 1);

        system.process_tick();
        assert_eq!(system.buckets[0].len(), 1, "entry stays in bucket 0");
        assert_eq!(system.buckets[1].len(), 0);
        assert_eq!(system.current_bucket, 1, "cursor advanced after the loop");

        // New schedules land in the current bucket (1), independent of
        // the surviving entry in bucket 0.
        system.schedule_decay(Position::new(2, 2, 7), Some(0), 500, Some(501), 10);
        assert_eq!(system.buckets[0].len(), 1);
        assert_eq!(system.buckets[1].len(), 1);
    }

    #[test]
    fn test_resync_assigns_index_by_position_in_items_vec() {
        ensure_item_registry();
        let pos = Position::new(5, 5, 7);
        let mut system = DecaySystem::new();
        // 3 corpses (id=500, decays); o index deve corresponder ao slot no vec
        let items = vec![
            Item::from_type(500, 1),
            Item::from_type(100, 1), // helmet sem decay
            Item::from_type(500, 1),
        ];
        system.resync_position(pos, &items);

        let mut entries: Vec<DecayEntry> = system
            .buckets
            .iter()
            .flatten()
            .copied()
            .filter(|e| e.position == pos)
            .collect();
        entries.sort_by_key(|e| e.item_index.unwrap_or(0));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].item_index, Some(0));
        assert_eq!(entries[1].item_index, Some(2));
    }

    #[test]
    fn test_decay_entries_in_different_buckets_after_multi_schedule() {
        // BUG #2 fix: the first entry stays in bucket 0; the second entry
        // (scheduled after rotation) lands in bucket 1. They are now in
        // different buckets — the opposite of the legacy "next-bucket
        // re-push" behavior.
        let mut system = DecaySystem::new();
        system.schedule_decay(Position::new(1, 1, 7), Some(0), 500, Some(501), 5);
        system.process_tick(); // cursor 0 -> 1, entry stays in bucket 0
        system.schedule_decay(Position::new(2, 2, 7), Some(0), 500, Some(501), 5);

        assert_eq!(system.buckets[0].len(), 1);
        assert_eq!(system.buckets[1].len(), 1);
    }

    #[test]
    fn test_move_decay_reuses_first_bucket_match() {
        // Quando ha duplicatas em bucket diferentes, move_decay encontra
        // a primeira ocorrencia (match com item_index)
        let pos = Position::new(10, 10, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(501), 5);
        let to = Position::new(20, 20, 7);

        system.move_decay(pos, 0, 500, to, 9);

        let entry = system.buckets.iter().flatten().find(|e| e.item_id == 500).unwrap();
        assert_eq!(entry.position, to);
        assert_eq!(entry.item_index, Some(9));
    }

    #[test]
    fn test_remove_decay_after_full_rotation() {
        // Ainda funcional apos varias process_tick sem matches
        let pos = Position::new(10, 10, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(501), 100);

        // 8 rotacoes (sem fire pois ticks_remaining alto)
        for _ in 0..8 {
            system.process_tick();
        }

        // Entry ainda existe e pode ser removida
        let total_before: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total_before, 1);
        system.remove_decay(pos, 0, 500);
        let total_after: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total_after, 0);
    }

    #[test]
    fn test_decay_action_remove_clone() {
        let r = DecayAction::Remove {
            position: Position::new(1, 1, 7),
            item_id: 500,
            item_index: Some(3),
        };
        let r2 = r;
        assert_eq!(r, r2);
    }

    #[test]
    fn test_schedule_decay_normalizes_decay_to_zero_to_remove() {
        // BUG #5 fix: `Some(0)` was treated as Transform to id 0 — Canary
        // C++ instead treats decayTo == 0 as the sentinel for "remove on
        // decay" (`g_game.internalRemoveItem`). `schedule_decay` now
        // normalizes `Some(0)` to `None`, so the action is Remove.
        let pos = Position::new(1, 1, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(0), 1);
        let actions = system.process_tick();
        assert_eq!(actions.len(), 1);
        match actions[0] {
            DecayAction::Remove { item_id, .. } => assert_eq!(item_id, 500),
            _ => panic!("expected Remove (decay_to=Some(0) must be normalized)"),
        }
    }

    #[test]
    fn test_decay_chain_does_not_re_schedule_when_target_has_no_decay() {
        // Item 100 (helmet) nao decai. Se um item decay_to=100, apos transform
        // nao deve haver re-agendamento.
        ensure_item_registry();
        let pos = Position::new(7, 7, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(100), 1);

        let actions = system.process_tick();
        assert!(matches!(actions[0], DecayAction::Transform { to_item_id: 100, .. }));

        // Apos rotacionar 4 vezes, nao deve ter mais nenhuma acao (helmet nao decai)
        for _ in 0..6 {
            let acts = system.process_tick();
            assert!(acts.is_empty(), "helmet nao deve gerar mais decays");
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Sessao 62 — Auditoria de decay (BUGs #2/#3/#5) regression tests
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn bug2_regression_entry_survives_full_rotation_after_one_tick_decrement() {
        // BUG #2: previously the surviving entry was pushed into the
        // *next* bucket (drained on the next call), causing a 1-tick
        // re-fire instead of waiting a full 4-bucket rotation. The fix
        // re-pushes into the ORIGIN bucket. With ticks_remaining=2, the
        // entry must fire on call index (2-1) * DECAY_BUCKET_COUNT = 4
        // — surviving 4 calls and firing on the 5th.
        let pos = Position::new(1, 1, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(0), 500, Some(501), 2);

        let expected_fire_index = (2 - 1) * DECAY_BUCKET_COUNT;
        let mut fired_at: Option<usize> = None;
        for i in 0..(expected_fire_index + 2) {
            let actions = system.process_tick();
            if !actions.is_empty() {
                fired_at = Some(i);
                break;
            }
        }
        assert_eq!(
            fired_at,
            Some(expected_fire_index),
            "BUG #2: ticks_remaining=2 must fire on call index {} \
             (one drain, one full rotation, second drain), not earlier",
            expected_fire_index
        );
    }

    #[test]
    fn bug2_regression_surviving_entry_stays_in_origin_bucket() {
        // Direct structural assertion: after a single process_tick, the
        // surviving entry must remain in its origin bucket. Buggy code
        // moved it to the next bucket.
        let mut system = DecaySystem::new();
        system.schedule_decay(Position::new(1, 1, 7), Some(0), 500, Some(501), 5);
        assert_eq!(system.buckets[0].len(), 1);
        assert!(system.buckets[1..].iter().all(|b| b.is_empty()));

        system.process_tick();

        assert_eq!(
            system.buckets[0].len(),
            1,
            "BUG #2: surviving entry must remain in origin bucket 0"
        );
        assert!(
            system.buckets[1..].iter().all(|b| b.is_empty()),
            "BUG #2: no other bucket may have received the entry"
        );
        assert_eq!(system.current_bucket, 1, "cursor advances after the loop");
    }

    #[test]
    fn bug5_regression_decay_to_zero_emits_remove_not_transform() {
        // BUG #5: callers passing decay_to=Some(0) (e.g. items where the
        // raw value 0 was not normalized upstream) used to produce a
        // Transform with to_item_id=0, leaving a phantom item id 0 on
        // the tile. The fix normalizes Some(0) to None at schedule time,
        // matching C++ Canary's `Decay::internalDecayItem` which treats 0
        // as the sentinel for `g_game.internalRemoveItem`.
        let pos = Position::new(1, 1, 7);
        let mut system = DecaySystem::new();
        system.schedule_decay(pos, Some(3), 777, Some(0), 1);
        let actions = system.process_tick();
        assert_eq!(actions.len(), 1);
        match actions[0] {
            DecayAction::Remove { item_id, item_index, .. } => {
                assert_eq!(item_id, 777);
                assert_eq!(item_index, Some(3));
            }
            other => panic!(
                "BUG #5: decay_to=Some(0) must produce Remove, got {:?}",
                other
            ),
        }
    }

    #[test]
    fn bug3_regression_unique_id_skips_decay() {
        // BUG #3: items with unique_id != 0 must never enter the decay
        // queue, mirroring `Item::can_decay()` which short-circuits on
        // unique_id. Calling `add_decay_with_context` with unique_id=42
        // must be a no-op even when the ItemType has decay configured.
        ensure_item_registry();
        let mut system = DecaySystem::new();
        // Item 500 (corpse) has decay_time=1, decay_to=501.
        system.add_decay_with_context(
            Position::new(1, 1, 7),
            0,
            500,
            42, /* unique_id */
            false,
        );
        for bucket in &system.buckets {
            assert!(
                bucket.is_empty(),
                "BUG #3: unique_id != 0 must skip scheduling"
            );
        }
    }

    #[test]
    fn bug3_regression_decay_disabled_skips_decay() {
        // BUG #3: items with decay disabled (Item::decay_state ==
        // ItemDecayState::Stopping) must skip scheduling.
        ensure_item_registry();
        let mut system = DecaySystem::new();
        system.add_decay_with_context(
            Position::new(1, 1, 7),
            0,
            500,
            0,
            true, /* decay_disabled */
        );
        for bucket in &system.buckets {
            assert!(
                bucket.is_empty(),
                "BUG #3: decay_disabled must skip scheduling"
            );
        }
    }

    #[test]
    fn bug3_regression_add_decay_for_item_uses_can_decay() {
        // BUG #3: `add_decay_for_item` must defer to `Item::can_decay`,
        // so an item with unique_id != 0 (or stopping decay state) is
        // rejected even though its ItemType template would allow decay.
        ensure_item_registry();

        // Baseline: a fresh corpse is accepted.
        let mut system = DecaySystem::new();
        let fresh = Item::from_type(500, 1);
        system.add_decay_for_item(Position::new(1, 1, 7), 0, &fresh);
        let total: usize = system.buckets.iter().map(|b| b.len()).sum();
        assert_eq!(total, 1, "fresh corpse should be scheduled");

        // unique_id != 0 → no-op
        let mut system = DecaySystem::new();
        let mut tagged = Item::from_type(500, 1);
        tagged.unique_id = 7;
        system.add_decay_for_item(Position::new(2, 2, 7), 0, &tagged);
        for bucket in &system.buckets {
            assert!(bucket.is_empty(), "unique_id != 0 must skip scheduling");
        }

        // decay_state = Stopping → no-op
        let mut system = DecaySystem::new();
        let mut stopped = Item::from_type(500, 1);
        stopped.decay_state = crate::enums::item::ItemDecayState::Stopping;
        system.add_decay_for_item(Position::new(3, 3, 7), 0, &stopped);
        for bucket in &system.buckets {
            assert!(bucket.is_empty(), "decay stopping must skip scheduling");
        }
    }
}
