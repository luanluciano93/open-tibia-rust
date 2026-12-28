//! Item system.
//!
//! Items, containers, item types, weapons, decay, and special items.
//! Maps to C++ `src/items/`.

pub mod abilities;
pub mod classification;
pub mod container;
pub mod description;
pub mod item;
pub mod item_script;
pub mod item_stream;
pub mod item_type;
pub mod surprise_bags;
pub mod store_category;

pub use crate::game::decay_system::DecayAction;
pub use crate::game::item_system::{
    ItemCooldownGroup, ItemLocation, ItemSystem, ItemUseEffect, PendingItemAction, SLOT_AMMO, SLOT_ARMOR, SLOT_BACKPACK, SLOT_FEET, SLOT_HEAD, SLOT_LEFT, SLOT_LEGS,
    SLOT_NECKLACE, SLOT_RIGHT, SLOT_RING,
};
pub use abilities::Abilities;
pub use container::{Container, ContainerId, ItemError};
pub use item::{AttributeValue, Item};
pub use item_type::{get_item_type, ItemType, ITEM_TYPES};
