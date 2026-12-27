//! Item system.
//!
//! Items, containers, item types, weapons, decay, and special items.
//! Maps to C++ `src/items/`.

pub mod abilities;
pub mod container;
pub mod item;
pub mod item_type;

pub use crate::game::decay_system::DecayAction;
pub use crate::game::item_system::{
    ItemCooldownGroup, ItemLocation, ItemSystem, ItemUseEffect, PendingItemAction, UseTarget,
    SLOT_AMMO, SLOT_ARMOR, SLOT_BACKPACK, SLOT_FEET, SLOT_HEAD, SLOT_LEFT, SLOT_LEGS,
    SLOT_NECKLACE, SLOT_RIGHT, SLOT_RING,
};
pub use abilities::Abilities;
pub use container::{Container, ContainerId, ItemError};
pub use item::{AttributeValue, Item};
pub use item_type::{get_item_type, ItemType, ITEM_TYPES};

// ─────────────────────────────────────────────────────────────────────────────
// Item parent sidecar (`ItemParent` map) — C++ `Thing::getParent / getTopParent`.
//
// Rust stores items flat in `world.items: HashMap<u32, Item>`; the ownership
// relationship (tile ground, container, creature inventory) is implicit —
// recorded on the owning side (tile.items, container.items, player slot).
//
// This sidecar makes that relationship queryable by `Item:getParent()` in Lua
// without adding a back-pointer to the hot-path `Item` struct. The map is
// populated best-effort by callers that know where an item is placed
// (container add, tile add, creature equip). Readers that miss the map
// fall back to position-based inference (ground → Tile).
// ─────────────────────────────────────────────────────────────────────────────

use crate::utils::definitions::Position;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// A parent reference for an item, mapping to C++ `Thing::getParent()` return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemParent {
    /// Item lies on the ground of a tile.
    Tile(Position),
    /// Item is stored inside another item (container).
    Container(u32),
    /// Item is equipped / carried by a creature (player id or creature id).
    Creature(u32),
}

static ITEM_PARENTS: OnceLock<Mutex<HashMap<u32, ItemParent>>> = OnceLock::new();

fn item_parents() -> &'static Mutex<HashMap<u32, ItemParent>> {
    ITEM_PARENTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Register (or replace) the parent of an item. Callers: container.add_item,
/// tile.add_item, creature.equip. Safe to call for any item uid.
pub fn set_item_parent(item_uid: u32, parent: ItemParent) {
    if item_uid == 0 {
        return;
    }
    if let Ok(mut map) = item_parents().lock() {
        map.insert(item_uid, parent);
    }
}

/// Lookup the direct parent of an item.
pub fn get_item_parent(item_uid: u32) -> Option<ItemParent> {
    if item_uid == 0 {
        return None;
    }
    item_parents().lock().ok().and_then(|m| m.get(&item_uid).copied())
}

/// Remove the parent mapping (item removed from world).
pub fn clear_item_parent(item_uid: u32) {
    if item_uid == 0 {
        return;
    }
    if let Ok(mut map) = item_parents().lock() {
        map.remove(&item_uid);
    }
}

/// Walk up the parent chain until reaching a Tile or Creature. Mirrors C++
/// `Thing::getTopParent()` which returns the topmost cylinder.
///
/// The `lookup_container_parent` closure is injected so this helper can be
/// reused from places that don't have a `World` reference.
pub fn resolve_top_parent<F>(item_uid: u32, mut lookup_container_parent: F) -> Option<ItemParent>
where
    F: FnMut(u32) -> Option<ItemParent>,
{
    let mut current = get_item_parent(item_uid)?;
    let mut hops = 0usize;
    while hops < 32 {
        match current {
            ItemParent::Tile(_) | ItemParent::Creature(_) => return Some(current),
            ItemParent::Container(container_uid) => {
                match lookup_container_parent(container_uid)
                    .or_else(|| get_item_parent(container_uid))
                {
                    Some(next) => {
                        current = next;
                        hops += 1;
                    }
                    None => return Some(current),
                }
            }
        }
    }
    Some(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sidecar tests use disjoint, very-large item_uid ranges so they do NOT
    // collide with the production sidecar map (initialized lazily) or with
    // other tests when run in parallel. The sidecar is a process-global
    // singleton (`ITEM_PARENTS`), so test isolation is uid-based.

    fn pos(x: u16) -> Position {
        Position { x, y: 100, z: 7 }
    }

    #[test]
    fn test_set_and_get_item_parent_round_trip() {
        let uid = 0x70_00_00_01;
        set_item_parent(uid, ItemParent::Tile(pos(10)));
        assert_eq!(get_item_parent(uid), Some(ItemParent::Tile(pos(10))));
        clear_item_parent(uid);
        assert_eq!(get_item_parent(uid), None);
    }

    #[test]
    fn test_set_item_parent_zero_uid_is_noop() {
        // uid==0 is sentinel "no item" — must never enter the map.
        set_item_parent(0, ItemParent::Tile(pos(20)));
        assert_eq!(get_item_parent(0), None);
        clear_item_parent(0); // no panic
    }

    #[test]
    fn test_resolve_top_parent_walks_container_to_tile() {
        // tile -> container 0x7100 -> container 0x7110 -> item 0x7120
        let item = 0x70_00_00_10u32;
        let inner_box = 0x70_00_01_10u32;
        let outer_box = 0x70_00_02_10u32;
        let tile = pos(30);

        set_item_parent(item, ItemParent::Container(inner_box));
        set_item_parent(inner_box, ItemParent::Container(outer_box));
        set_item_parent(outer_box, ItemParent::Tile(tile));

        let resolved = resolve_top_parent(item, |_| None);
        assert_eq!(resolved, Some(ItemParent::Tile(tile)));
    }

    #[test]
    fn test_resolve_top_parent_walks_to_creature() {
        // Item carried by a player: ends at Creature(player_id).
        let item = 0x70_00_00_20u32;
        let bp = 0x70_00_01_20u32;
        let player_id = 12345u32;

        set_item_parent(item, ItemParent::Container(bp));
        set_item_parent(bp, ItemParent::Creature(player_id));

        let resolved = resolve_top_parent(item, |_| None);
        assert_eq!(resolved, Some(ItemParent::Creature(player_id)));
    }

    #[test]
    fn test_resolve_top_parent_uses_injected_lookup() {
        // Outer container is NOT in the sidecar — caller supplies it via
        // closure (mirrors World-aware containers that aren't items).
        let item = 0x70_00_00_30u32;
        let bp = 0x70_00_01_30u32;
        let tile = pos(40);

        set_item_parent(item, ItemParent::Container(bp));
        // bp NOT inserted into sidecar; closure resolves it.

        let resolved = resolve_top_parent(item, |cid| {
            if cid == bp {
                Some(ItemParent::Tile(tile))
            } else {
                None
            }
        });
        assert_eq!(resolved, Some(ItemParent::Tile(tile)));
    }

    #[test]
    fn test_resolve_top_parent_unknown_returns_none() {
        // Item never registered → no chain at all.
        assert_eq!(resolve_top_parent(0x70_00_FF_FFu32, |_| None), None);
    }

    #[test]
    fn test_resolve_top_parent_caps_at_32_hops_on_cycle() {
        // Cycle: container A → container B → container A. Resolver must NOT
        // loop forever — it caps at 32 hops and returns the current
        // Container ref (whatever it landed on). Documents the
        // sessao-18 cycle-detection behavior.
        let a = 0x70_00_F0_01u32;
        let b = 0x70_00_F0_02u32;
        set_item_parent(a, ItemParent::Container(b));
        set_item_parent(b, ItemParent::Container(a));

        let resolved = resolve_top_parent(a, |_| None);
        // Must return Some(Container(_)) — cycle detection prevents hang
        // but cannot identify a "real" top parent.
        // Audit P2 #15: use `unreachable!` to document intent — anything
        // other than a Container variant after the cycle cap is a logic bug.
        match resolved {
            Some(ItemParent::Container(_)) => {}
            other => unreachable!("expected Container variant after cycle cap, got {:?}", other),
        }
    }

    #[test]
    fn test_clear_item_parent_idempotent() {
        let uid = 0x70_00_AA_BBu32;
        set_item_parent(uid, ItemParent::Creature(7));
        clear_item_parent(uid);
        // Second clear must be a no-op (no panic, still absent).
        clear_item_parent(uid);
        assert_eq!(get_item_parent(uid), None);
    }
}

