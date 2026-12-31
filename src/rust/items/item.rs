//! Item struct and runtime helpers.
//!
//! Maps to C++ `src/items/item.hpp`.

use crate::game::imbuement_system::{get_imbuement, Imbuement};
use crate::enums::item::ItemDecayState;
pub use crate::enums::item::ItemAttribute;
use crate::items::container::Container;
use crate::items::item_type::get_item_type;
use crate::utils::definitions::{CreatureId, ItemId, ItemTypeId};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Maximum allowed item tier (mirrors Crystal tier cap). Quadratic
/// chance formulas (`get_dodge_chance`, `get_fatal_chance`, etc.) only
/// produce sensible values within `[0, 10]` — beyond that they explode.
pub const MAX_ITEM_TIER: u8 = 10;

/// Maximum number of imbuement slots a single item can hold (C++ default).
pub const MAX_IMBUEMENT_SLOTS: usize = 3;

/// What became of an item while time passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passed {
    Same,
    Another,
    Gone,
}

/// Milliseconds a new item of a type lasts.
fn full_duration(it: &crate::items::item_type::ItemType) -> i32 {
    it.decay_time.saturating_mul(1000).min(i32::MAX as u32) as i32
}

/// Maximum decay duration in milliseconds (~24h). Mirrors the C++
/// `DECAY_MAX_DURATION` ceiling so an attacker-supplied blob cannot keep
/// items alive indefinitely.
pub const MAX_DECAY_DURATION_MS: i32 = 86_400_000;

/// Maximum legal value for `fluid_type` / liquid subtype (C++ LIQUID_*).
pub const MAX_FLUID_TYPE: u8 = 20;
/// Highest subtype an item is created with (C++ `FLUID_INK`).
const FLUID_INK: u16 = 18;

/// Process-global registry of item `unique_id` values. C++ `Items::loadFromOtb`
/// populates `uniqueItemMap` and rejects duplicates with a warning. We do the
/// same here so two items with the same `unique_id` cannot coexist silently.
///
/// We log on collision and accept the second registration — keeping the
/// behavior conservative (matches "still better than today" caveat in the
/// audit) while preserving idempotency for the same item identity.
static UNIQUE_ID_REGISTRY: Mutex<Option<HashSet<u16>>> = Mutex::new(None);

fn unique_id_registry_with<F, R>(f: F) -> R
where
    F: FnOnce(&mut HashSet<u16>) -> R,
{
    let mut guard = UNIQUE_ID_REGISTRY.lock().expect("unique_id registry poisoned");
    if guard.is_none() {
        *guard = Some(HashSet::new());
    }
    f(guard.as_mut().expect("unique_id registry initialized"))
}

/// Register a unique_id seen in OTBM map data. Public entry point for the
/// io/otbm.rs parser so that map-defined unique_ids are tracked alongside
/// runtime-set ones (audit P2 #11 follow-up — without this, the registry
/// only catches collisions among runtime items, leaving OTBM-vs-runtime and
/// OTBM-vs-OTBM collisions silent).
pub fn register_otbm_unique_id(unique_id: u16) {
    let _ = claim_unique_id(unique_id);
}

/// Try to claim a `unique_id` for a new item.
///
/// Returns `true` if the id was free and is now reserved, `false` if the
/// id was already taken (in which case the registry is unchanged and the
/// caller decides whether to proceed). Logs a warning on collision so the
/// drift is visible in production.
///
/// Runtime callers ([`Item::set_unique_id`]) treat `false` as a hard reject;
/// OTBM map-load callers ([`register_otbm_unique_id`]) ignore the return —
/// they simply log the duplicate and accept the map as-is, since the OTBM
/// is the source of truth.
fn claim_unique_id(unique_id: u16) -> bool {
    if unique_id == 0 {
        return true;
    }
    unique_id_registry_with(|set| {
        if set.contains(&unique_id) {
            tracing::warn!(
                unique_id,
                "Item::set_unique_id: duplicate unique_id, ignoring registry insertion"
            );
            false
        } else {
            set.insert(unique_id);
            true
        }
    })
}

impl Item {
    /// A unique id that was stored; a collision only warns.
    pub(super) fn claim_unique_id(&mut self, unique_id: u16) {
        if self.unique_id != unique_id {
            release_unique_id(self.unique_id);
        }
        claim_unique_id(unique_id);
        self.unique_id = unique_id;
    }
}

/// Release a previously claimed `unique_id` (item destroyed / overwritten).
fn release_unique_id(unique_id: u16) {
    if unique_id == 0 {
        return;
    }
    unique_id_registry_with(|set| {
        set.remove(&unique_id);
    });
}

#[cfg(test)]
fn reset_unique_id_registry_for_tests() {
    unique_id_registry_with(|set| set.clear());
}

/// Dynamic attribute value variants.
#[derive(Debug, Clone, PartialEq)]
pub enum AttributeValue {
    Int(i64),
    Float(f64),
    String(String),
    Bool(bool),
}

/// Item behavior specialization — replaces C++ polymorphic subclasses.
/// Maps to C++ BedItem, Teleport, TrashHolder, Mailbox, Door, MagicField,
/// DepotChest, DepotLocker, Inbox, RewardChest.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemBehavior {
    /// Normal item — no special behavior.
    Normal,
    /// Teleport item — teleports creatures to destination.
    Teleport {
        dest_x: u16,
        dest_y: u16,
        dest_z: u8,
    },
    /// Bed item — player can sleep to gain offline training time.
    Bed {
        sleep_partner_id: u16,
        sleep_start: u64,
        sleeper_guid: u32,
    },
    /// Door item — can be locked/unlocked, has access level.
    Door { is_locked: bool, door_id: u8 },
    /// Magic field — causes damage when stepped on (fire/energy/poison/etc).
    MagicField {
        combat_type: u8,
        damage: i32,
        ticks: u32,
    },
    /// Trash holder — items moved here are destroyed.
    TrashHolder,
    /// Mailbox — send mail/parcels to other players.
    Mailbox,
    /// Depot chest — per-player storage (depot_id identifies which slot).
    DepotChest { depot_id: u16 },
    /// Depot locker — the physical locker object, links to player depots.
    DepotLocker { depot_id: u16 },
    /// Inbox — receives mail items.
    Inbox,
    /// Reward chest — contains boss loot rewards.
    RewardChest { reward_id: u32 },
    /// Podium — shows creature/outfit.
    Podium {
        show_type: u16,
        show_direction: u8,
        is_visible: bool,
    },
}

impl Default for ItemBehavior {
    fn default() -> Self {
        Self::Normal
    }
}

/// A runtime game item instance.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: ItemId,
    pub type_id: ItemTypeId,
    pub count: u16,
    pub action_id: u16,
    pub unique_id: u16,
    pub decay_state: ItemDecayState,
    pub duration: i32,
    pub charges: u16,
    pub tier: u8,
    pub fluid_type: u8,
    pub house_door_id: Option<u32>,
    pub attributes: HashMap<ItemAttribute, AttributeValue>,
    pub custom_attributes: HashMap<String, AttributeValue>,
    pub parent_container: Option<ItemId>,
    pub holder: Option<CreatureId>,
    pub container: Option<Box<Container>>,
    /// Specialized item behavior (replaces C++ polymorphic subclasses).
    pub behavior: ItemBehavior,

    // ── Ownership (C++ Item::m_ownerId / setOwner / getOwnerId) ──
    //
    // Storage is unified on `attributes[ItemAttribute::Owner]`. The previous
    // `pub owner_id: u32` typed field was removed (Sessao 70) — having two
    // sources of truth invited drift. Use `set_owner(id)` / `get_owner_id()`.

    // ── Map/decay state ──
    /// Whether this item was loaded from OTBM map file (vs created at runtime).
    pub loaded_from_map: bool,
    /// Slot in `Map::ground_items` while the item lies on a tile.
    pub ground_slot: u8,
}

impl Item {
    /// Compatibility constructor.
    ///
    /// Existing code still calls `Item::new(runtime_id, type_id)`.
    /// The new item system can also call it as `Item::new(type_id, count)`.
    pub fn new(item_id_or_type: ItemId, type_or_count: u16) -> Self {
        if item_id_or_type == 0 {
            return Self::from_type_with_id(0, type_or_count, 1);
        }

        if type_or_count <= 100 {
            return Self::from_type_with_id(0, item_id_or_type as u16, type_or_count);
        }

        Self::from_type_with_id(item_id_or_type, type_or_count, 1)
    }

    pub fn from_type(type_id: ItemTypeId, count: u16) -> Self {
        Self::from_type_with_id(0, type_id, count)
    }

    pub fn with_runtime_id(id: ItemId, type_id: ItemTypeId) -> Self {
        Self::from_type_with_id(id, type_id, 1)
    }

    pub fn from_type_with_id(id: ItemId, type_id: ItemTypeId, count: u16) -> Self {
        let item_type = get_item_type(type_id);
        let mut item = Self {
            id,
            type_id,
            count: 1,
            action_id: 0,
            unique_id: 0,
            decay_state: ItemDecayState::False,
            duration: item_type.map_or(0, full_duration),
            charges: 0,
            tier: 0,
            fluid_type: 0,
            house_door_id: None,
            attributes: HashMap::new(),
            custom_attributes: HashMap::new(),
            parent_container: None,
            holder: None,
            container: None,
            behavior: ItemBehavior::Normal,
            loaded_from_map: false,
            ground_slot: 0,
        };

        // Determine specialized behavior from item type flags
        if let Some(it) = item_type {
            if it.flags.teleport {
                item.behavior = ItemBehavior::Teleport {
                    dest_x: 0,
                    dest_y: 0,
                    dest_z: 0,
                };
            } else if it.flags.bed {
                item.behavior = ItemBehavior::Bed {
                    sleep_partner_id: 0,
                    sleep_start: 0,
                    sleeper_guid: 0,
                };
            } else if it.flags.door {
                item.behavior = ItemBehavior::Door {
                    is_locked: false,
                    door_id: 0,
                };
            } else if it.flags.trashholder {
                item.behavior = ItemBehavior::TrashHolder;
            } else if it.flags.depot {
                item.behavior = ItemBehavior::DepotLocker { depot_id: 0 };
            }
        }

        if let Some(item_type) = item_type {
            if item_type.is_stackable() {
                item.count = count.clamp(1, item_type.max_stack_size());
            } else if item_type.is_fluid() {
                // An empty vial is fine, an empty pool is not.
                let lowest = u16::from(!item_type.is_fluid_container());
                item.fluid_type = count.clamp(lowest, FLUID_INK) as u8;
            } else if item_type.uses_charges() {
                item.charges = if count > 0 { count } else { item_type.charges };
            } else {
                item.count = count.max(1);
            }

            if item_type.is_container() {
                item.container = Some(Box::new(Container::new(
                    id.max(type_id as ItemId),
                    item_type.effective_container_size(),
                )));
            }
        } else {
            item.count = count.max(1);
        }

        item
    }

    pub fn is_stackable(&self) -> bool {
        get_item_type(self.type_id)
            .map(|item_type| item_type.is_stackable())
            .unwrap_or(false)
    }

    pub fn is_container(&self) -> bool {
        self.container.is_some()
            || get_item_type(self.type_id)
                .map(|item_type| item_type.is_container())
                .unwrap_or(false)
    }

    pub fn is_fluid(&self) -> bool {
        get_item_type(self.type_id)
            .map(|item_type| item_type.is_fluid())
            .unwrap_or(false)
    }

    pub fn is_upgradeable(&self) -> bool {
        get_item_type(self.type_id)
            .map(|item_type| item_type.is_upgradeable())
            .unwrap_or(false)
    }

    // ── Imbuement methods ────────────────────────────────────

    /// Get imbuement info from a slot (encoded in custom_attributes["500"+slot]).
    /// Returns (imbuement_id, duration_seconds).
    ///
    /// Audit P0 #2: clamp `slot` to `MAX_IMBUEMENT_SLOTS - 1` (0..=2). C++
    /// `Item::getImbuementInfo` validates slot < 3.
    pub fn get_imbuement(&self, slot: u8) -> Option<(u16, u32)> {
        let slot = slot.min((MAX_IMBUEMENT_SLOTS - 1) as u8);
        let key = (500 + slot as u16).to_string();
        match self.custom_attributes.get(&key)? {
            AttributeValue::Int(encoded) if *encoded > 0 => {
                let imbuement_id = (*encoded & 0xFF) as u16;
                let duration = (*encoded >> 8) as u32;
                if imbuement_id > 0 {
                    Some((imbuement_id, duration))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Set imbuement on a slot.
    ///
    /// Audit P0 #2: clamp `slot` to `MAX_IMBUEMENT_SLOTS - 1` (0..=2).
    pub fn set_imbuement(&mut self, slot: u8, imbuement_id: u16, duration: u32) {
        let slot = slot.min((MAX_IMBUEMENT_SLOTS - 1) as u8);
        let key = (500 + slot as u16).to_string();
        let encoded = ((duration as i64) << 8) | (imbuement_id as i64 & 0xFF);
        self.custom_attributes
            .insert(key, AttributeValue::Int(encoded));
    }

    /// Clear imbuement from a slot.
    ///
    /// Audit P0 #2: clamp `slot` to `MAX_IMBUEMENT_SLOTS - 1` (0..=2).
    pub fn clear_imbuement(&mut self, slot: u8) {
        let slot = slot.min((MAX_IMBUEMENT_SLOTS - 1) as u8);
        let key = (500 + slot as u16).to_string();
        self.custom_attributes.remove(&key);
    }

    /// Check if item has any active imbuements.
    pub fn has_imbuements(&self) -> bool {
        (0..MAX_IMBUEMENT_SLOTS as u8).any(|s| self.get_imbuement(s).is_some())
    }

    /// The definition and the seconds left of what is in a slot.
    pub fn active_imbuement(&self, slot: u8) -> Option<(u32, &'static Imbuement)> {
        let (id, left) = self.get_imbuement(slot).filter(|(_, left)| *left > 0)?;
        Some((left, get_imbuement(id.into())?))
    }

    pub fn active_imbuements(&self) -> impl Iterator<Item = (u32, &'static Imbuement)> + '_ {
        (0..self.imbuement_slot_count()).filter_map(|slot| self.active_imbuement(slot))
    }

    /// C++ `Item::getImbuementSlot`: the item's own number before that of its type.
    pub fn imbuement_slot_count(&self) -> u8 {
        if self.custom_attributes.is_empty() && self.attributes.is_empty() {
            return self.type_imbuement_slots();
        }
        let own = self.get_attribute_int(ItemAttribute::ImbuementSlot);
        let slots = own.unwrap_or_else(|| self.type_imbuement_slots().into());
        slots.clamp(0, MAX_IMBUEMENT_SLOTS as i64) as u8
    }

    fn type_imbuement_slots(&self) -> u8 {
        get_item_type(self.type_id).map_or(0, |it| it.imbuement_slots.min(MAX_IMBUEMENT_SLOTS as u8))
    }

    /// Decay imbuement duration by elapsed seconds.
    pub fn decay_imbuement(&mut self, slot: u8, elapsed: u32) {
        if let Some((id, dur)) = self.get_imbuement(slot) {
            let new_dur = dur.saturating_sub(elapsed);
            if new_dur == 0 {
                self.clear_imbuement(slot);
            } else {
                self.set_imbuement(slot, id, new_dur);
            }
        }
    }

    pub fn weight(&self) -> f32 {
        self.weight_hundredths() as f32 / 100.0
    }

    pub fn can_stack_with(&self, other: &Item) -> bool {
        self.is_stackable()
            && other.is_stackable()
            && self.type_id == other.type_id
            && self.action_id == other.action_id
            && self.unique_id == other.unique_id
            && self.tier == other.tier
            && self.fluid_type == other.fluid_type
            && self.charges == other.charges
            && self.attributes == other.attributes
            && self.custom_attributes == other.custom_attributes
    }

    pub fn split(&mut self, amount: u16) -> Option<Item> {
        if !self.is_stackable() || amount == 0 || self.count <= 1 {
            return None;
        }

        let move_amount = amount.min(self.count.saturating_sub(1));
        self.count -= move_amount;

        let mut split = self.clone();
        split.id = 0;
        split.count = move_amount;
        split.parent_container = None;
        split.holder = None;
        Some(split)
    }

    pub fn merge(&mut self, other: &Item) -> bool {
        if !self.can_stack_with(other) {
            return false;
        }

        let max_stack = get_item_type(self.type_id)
            .map(|item_type| item_type.max_stack_size())
            .unwrap_or(100);
        let free = max_stack.saturating_sub(self.count);
        if free == 0 {
            return false;
        }

        let moved = free.min(other.count.max(1));
        self.count = self.count.saturating_add(moved);
        moved > 0
    }

    pub fn get_attribute(&self, key: &str) -> Option<AttributeValue> {
        let key = normalize_attribute_key(key);
        match key.as_str() {
            "count" => Some(AttributeValue::Int(self.count as i64)),
            "action_id" => Some(AttributeValue::Int(self.action_id as i64)),
            "unique_id" => Some(AttributeValue::Int(self.unique_id as i64)),
            "duration" => Some(AttributeValue::Int(self.duration as i64)),
            "charges" => Some(AttributeValue::Int(self.charges as i64)),
            "tier" => Some(AttributeValue::Int(self.tier as i64)),
            "fluid_type" => Some(AttributeValue::Int(self.fluid_type as i64)),
            "house_door_id" => self
                .house_door_id
                .map(|value| AttributeValue::Int(value as i64)),
            _ => self.custom_attributes.get(&key).cloned().or_else(|| {
                attribute_key_from_str(&key).and_then(|attr| self.attributes.get(&attr).cloned())
            }),
        }
    }

    pub fn set_attribute(&mut self, key: &str, value: AttributeValue) {
        let key = normalize_attribute_key(key);
        match (key.as_str(), value.clone()) {
            ("count", AttributeValue::Int(value)) => {
                self.count = value.max(1).min(u16::MAX as i64) as u16;
                return;
            }
            ("action_id", AttributeValue::Int(value)) => {
                self.action_id = value.clamp(0, u16::MAX as i64) as u16;
                return;
            }
            ("unique_id", AttributeValue::Int(value)) => {
                // Audit P2 #11 (Sessao 70 follow-up): route through
                // `set_unique_id` for collision detection + registry
                // bookkeeping. Returns `false` on collision; we ignore the
                // return here because `set_attribute_int` is `()` — the
                // collision warn already fired from `claim_unique_id`. Lua
                // bindings calling `item:setUniqueId(x)` directly should
                // use the typed setter instead and check the bool.
                let new_uid = value.clamp(0, u16::MAX as i64) as u16;
                let _ = self.set_unique_id(new_uid);
                return;
            }
            ("duration", AttributeValue::Int(value)) => {
                // Audit P2 #13: clamp to DECAY_MAX_DURATION (24h = 86_400_000 ms).
                self.duration = (value.clamp(0, MAX_DECAY_DURATION_MS as i64)) as i32;
                return;
            }
            ("charges", AttributeValue::Int(value)) => {
                self.charges = value.clamp(0, u16::MAX as i64) as u16;
                return;
            }
            ("tier", AttributeValue::Int(value)) => {
                // Audit P0 #1: tier > 10 produces undefined behavior in
                // `get_dodge_chance/get_fatal_chance/...` quadratic formulas.
                self.tier = (value.clamp(0, MAX_ITEM_TIER as i64)) as u8;
                return;
            }
            ("fluid_type", AttributeValue::Int(value)) => {
                // Audit P2 #12: clamp to LIQUID_* range (0..=12).
                if value < 0 || value > MAX_FLUID_TYPE as i64 {
                    tracing::warn!(
                        value,
                        "Item::set_attribute(fluid_type): out of range, clamping to MAX_FLUID_TYPE"
                    );
                }
                self.fluid_type = (value.clamp(0, MAX_FLUID_TYPE as i64)) as u8;
                return;
            }
            ("house_door_id", AttributeValue::Int(value)) => {
                self.house_door_id = Some(value.clamp(0, u32::MAX as i64) as u32);
                return;
            }
            _ => {}
        }

        if let Some(attr) = attribute_key_from_str(&key) {
            self.attributes.insert(attr, value);
        } else {
            self.custom_attributes.insert(key, value);
        }
    }

    pub fn get_attribute_string(&self, attr: ItemAttribute) -> Option<&str> {
        match self.attributes.get(&attr) {
            Some(AttributeValue::String(value)) => Some(value.as_str()),
            _ => None,
        }
    }

    pub fn get_attribute_int(&self, attr: ItemAttribute) -> Option<i64> {
        match self.attributes.get(&attr) {
            Some(AttributeValue::Int(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn set_attribute_string(&mut self, attr: ItemAttribute, value: String) {
        self.attributes.insert(attr, AttributeValue::String(value));
    }

    pub fn remove_attribute(&mut self, attr: ItemAttribute) {
        self.attributes.remove(&attr);
    }

    pub fn set_attribute_int(&mut self, attr: ItemAttribute, value: i64) {
        self.attributes.insert(attr, AttributeValue::Int(value));
    }

    pub fn set_custom_attribute(&mut self, key: String, value: AttributeValue) {
        self.custom_attributes.insert(key, value);
    }

    /// Set this item's teleport destination, validating map bounds.
    ///
    /// Audit P1 #10: reject `dest_z >= 16` (the world has 16 floors, indexed
    /// 0..=15). Callers should treat `false` as "destination ignored".
    pub fn set_teleport_destination(&mut self, dest_x: u16, dest_y: u16, dest_z: u8) -> bool {
        if dest_z >= 16 {
            tracing::warn!(
                dest_x,
                dest_y,
                dest_z,
                "Item::set_teleport_destination: dest_z out of map bounds (must be < 16)"
            );
            return false;
        }
        self.behavior = ItemBehavior::Teleport {
            dest_x,
            dest_y,
            dest_z,
        };
        true
    }

    /// Set this item's `unique_id`, registering it in the global registry.
    ///
    /// Audit P2 #11: detect collisions with already-registered uniques and
    /// Set the item's unique_id with collision detection. Returns `true`
    /// on success, `false` if the id is already taken (the item is left
    /// unchanged in that case so the caller — typically a Lua script —
    /// can pick a different id or report the failure).
    ///
    /// Mirrors C++ `Items::loadFromOtb` rejection semantics. OTBM map
    /// loading uses [`register_otbm_unique_id`] which is permissive (the
    /// map is the source of truth — duplicates there are a map-data bug
    /// but we still load the map).
    ///
    /// Setting `unique_id == 0` always succeeds (clears the id).
    pub fn set_unique_id(&mut self, unique_id: u16) -> bool {
        if self.unique_id == unique_id {
            return true;
        }
        if unique_id == 0 {
            release_unique_id(self.unique_id);
            self.unique_id = 0;
            return true;
        }
        if !claim_unique_id(unique_id) {
            // Collision — keep the previous unique_id intact and signal
            // the failure. `claim_unique_id` already logged the warning.
            return false;
        }
        if self.unique_id != 0 {
            release_unique_id(self.unique_id);
        }
        self.unique_id = unique_id;
        true
    }

    pub fn base_weight(&self) -> u32 {
        self.get_attribute_int(ItemAttribute::Weight)
            .map(|weight| weight.max(0) as u32)
            .or_else(|| {
                self.get_attribute("weight").and_then(|value| match value {
                    AttributeValue::Int(weight) => Some(weight.max(0) as u32),
                    _ => None,
                })
            })
            .or_else(|| get_item_type(self.type_id).map(|item_type| item_type.weight))
            .unwrap_or(0)
    }

    pub fn total_weight(&self) -> u32 {
        self.weight_hundredths().saturating_add(
            self.container
                .as_deref()
                .map(Container::weight_total)
                .unwrap_or(0),
        )
    }

    pub fn ensure_container(&mut self) -> Option<&mut Container> {
        if self.container.is_none() {
            let item_type = get_item_type(self.type_id)?;
            if !item_type.is_container() {
                return None;
            }

            self.container = Some(Box::new(Container::new(
                self.id.max(self.type_id as ItemId),
                item_type.effective_container_size(),
            )));
        }

        self.container.as_deref_mut()
    }

    pub fn split_stack(&mut self, amount: u16) -> Option<Item> {
        self.split(amount)
    }

    pub fn merge_stacks(&mut self, other: &mut Item) -> u16 {
        if !self.can_stack_with(other) {
            return 0;
        }

        let max_stack = get_item_type(self.type_id)
            .map(|item_type| item_type.max_stack_size())
            .unwrap_or(100);
        let free = max_stack.saturating_sub(self.count);
        if free == 0 {
            return 0;
        }

        let moved = free.min(other.count.max(1));
        self.count = self.count.saturating_add(moved);
        other.count = other.count.saturating_sub(moved);
        moved
    }

    pub fn container_depth(&self) -> u8 {
        let Some(container) = self.container.as_deref() else {
            return 0;
        };

        let nested = container
            .items
            .iter()
            .map(Item::container_depth)
            .max()
            .unwrap_or(0);
        1u8.saturating_add(nested)
    }

    fn weight_hundredths(&self) -> u32 {
        if self.is_stackable() {
            self.base_weight()
                .saturating_mul(self.count.clamp(1, 100) as u32)
        } else {
            self.base_weight()
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 — Ownership system (C++ Item::setOwner/getOwnerId/hasOwner/isOwner)
    // ════════════════════════════════════════════════════════════════════════

    /// Set item owner. Storage is unified on `ItemAttribute::Owner`
    /// (Sessao 70 — the legacy `pub owner_id: u32` typed field was removed
    /// to eliminate the drift hazard between two parallel storages).
    /// Setting to 0 clears the attribute.
    ///
    /// Mirrors C++ `Item::setOwner` which also only stores in attributes.
    pub fn set_owner(&mut self, owner_id: u32) {
        if owner_id == 0 {
            self.attributes.remove(&ItemAttribute::Owner);
        } else {
            self.set_attribute_int(ItemAttribute::Owner, owner_id as i64);
        }
    }

    /// Returns the owner GUID from the canonical `ItemAttribute::Owner`
    /// attribute, or `0` if no owner is set.
    pub fn get_owner_id(&self) -> u32 {
        self.get_attribute_int(ItemAttribute::Owner)
            .filter(|&v| v > 0)
            .map(|v| v as u32)
            .unwrap_or(0)
    }

    pub fn has_owner(&self) -> bool {
        self.get_owner_id() != 0
    }

    pub fn is_owner(&self, creature_id: u32) -> bool {
        let oid = self.get_owner_id();
        oid != 0 && oid == creature_id
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 — Transform (C++ Item::transform) — change item to different type
    // ════════════════════════════════════════════════════════════════════════

    /// Become another item (C++ `Game::transformItem`): the same item with
    /// another id when both are of one kind, otherwise a new one. False when
    /// nothing is left of it.
    pub fn turn_into(&mut self, new_id: u16, sub_type: Option<u16>) -> bool {
        let current = self.get_sub_type();
        if self.type_id == new_id && sub_type.is_none_or(|other| other == current && other != 0) {
            return true;
        }
        let old = get_item_type(self.type_id);
        let new = get_item_type(new_id);
        if old.map(|old| old.kind()) != new.map(|new| new.kind()) {
            self.replace_by(new_id, sub_type);
            return true;
        }
        if sub_type == Some(0) && (self.is_stackable() || self.charges > 0) {
            if self.is_stackable() {
                return false;
            }
            // Out of charges: what it decays to takes its place.
            let next = if self.type_id == new_id { old.map_or(-1, |old| old.decay_to) } else { new_id.into() };
            if next < 0 {
                return false;
            }
            if next == i32::from(new_id) {
                return self.turn_into(new_id, None);
            }
            self.replace_by(next as u16, None);
            return true;
        }
        let has_sub_type =
            new.is_some_and(|new| new.is_fluid() || new.is_stackable() || new.charges != 0);
        self.become_type(new_id);
        self.set_sub_type(sub_type.filter(|_| has_sub_type).unwrap_or(current));
        true
    }

    /// C++ `Item::transform`: a new item in the place of this one.
    fn replace_by(&mut self, new_id: u16, sub_type: Option<u16>) {
        let count = sub_type.filter(|count| *count > 0).unwrap_or(1);
        let mut item = Self::from_type_with_id(self.id, new_id, count);
        item.ground_slot = self.ground_slot;
        *self = item;
    }

    /// Let `ms` pass for an item that decays (C++ `Decay::internalDecayItem`).
    pub fn pass_time(&mut self, ms: i32) -> Passed {
        let Some(it) = get_item_type(self.type_id).filter(|_| self.can_decay()) else {
            return Passed::Same;
        };
        if self.duration <= 0 {
            self.duration = full_duration(it);
        }
        self.duration -= ms;
        if self.duration > 0 {
            return Passed::Same;
        }
        let turns_in_circles = [it.transform_equip_to, it.transform_deequip_to].contains(&it.id);
        match u16::try_from(it.decay_to) {
            Ok(next) if next != 0 && !turns_in_circles && self.turn_into(next, None) => Passed::Another,
            _ => Passed::Gone,
        }
    }

    /// C++ `Item::setID`.
    fn become_type(&mut self, new_id: u16) {
        let old = get_item_type(self.type_id);
        self.type_id = new_id;
        self.attributes.remove(&ItemAttribute::CorpseOwner);
        let new = get_item_type(new_id);
        let time = new.map_or(0, full_duration);
        let stops = |it: Option<&crate::items::item_type::ItemType>| it.is_some_and(|it| it.flags.stop_duration);
        if time > 0 {
            // An item that only stopped goes on with the time it had left.
            if !stops(old) || self.duration <= 0 {
                self.duration = time;
            }
        } else if !stops(new) && new.is_none_or(|new| new.decay_to < 0) {
            self.duration = 0;
        }
        self.decay_state = ItemDecayState::False;
        if new.is_none_or(|new| !new.is_container()) {
            self.container = None;
        }
    }

    /// Start decay on this item (set state to decaying/pending).
    /// The actual decay timer is managed by the game's decay system.
    pub fn start_decaying(&mut self) {
        if self.decay_state == ItemDecayState::False {
            self.decay_state = ItemDecayState::Pending;
        }
    }

    /// Stop decay on this item.
    pub fn stop_decaying(&mut self) {
        if self.decay_state == ItemDecayState::True || self.decay_state == ItemDecayState::Pending {
            self.decay_state = ItemDecayState::Stopping;
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 — SubType (C++ Item::getSubType/setSubType)
    // ════════════════════════════════════════════════════════════════════════

    /// Get subtype: charges for runes, fluid_type for fluids, count for stackables.
    /// C++ Item::getSubType().
    pub fn get_sub_type(&self) -> u16 {
        use crate::items::item_type::get_item_type;
        if let Some(it) = get_item_type(self.type_id) {
            if it.is_fluid() {
                return self.fluid_type as u16;
            }
            if it.charges > 0 && !it.is_stackable() {
                return self.charges;
            }
        }
        self.count
    }

    /// Set subtype. C++ Item::setSubType(n).
    pub fn set_sub_type(&mut self, n: u16) {
        use crate::items::item_type::get_item_type;
        if let Some(it) = get_item_type(self.type_id) {
            if it.is_fluid() {
                self.fluid_type = n as u8;
                return;
            }
            if it.charges > 0 && !it.is_stackable() {
                self.charges = n;
                return;
            }
        }
        self.count = n;
    }

    // ════════════════════════════════════════════════════════════════════════
    // P1 — Type checks (C++ Item::isXxx boolean properties)
    // ════════════════════════════════════════════════════════════════════════

    /// Check if this item is movable (not immovable).
    pub fn is_movable(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.flags.moveable)
    }

    /// Check if this item can be picked up.
    pub fn is_pickupable(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.flags.pickupable)
    }

    /// C++ `Item::canBeMoved`: neither fixed by its type nor by the map.
    pub fn can_be_moved(&self) -> bool {
        const IMMOVABLE_ACTION_ID: u16 = 100;
        self.is_movable() && self.unique_id == 0 && self.action_id != IMMOVABLE_ACTION_ID
    }

    /// Check if this item is a corpse (determined by corpse_type on item type).
    pub fn is_corpse(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).is_some_and(|it| it.flags.corpse)
    }

    /// Check if this item is a shield.
    pub fn is_shield(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.weapon_type == 4) // WEAPON_SHIELD
    }

    /// Check if this item is a wand/rod.
    pub fn is_wand(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.weapon_type == 6) // WEAPON_WAND
    }

    /// Check if this item is ammo.
    pub fn is_ammo(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.weapon_type == 7) // WEAPON_AMMO
    }

    /// Check if this item is a ring (slot position check).
    pub fn is_ring(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.slot_position & 0x100 != 0) // SLOTP_RING
    }

    /// Check if this item is an amulet/necklace (slot position check).
    pub fn is_amulet(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.slot_position & 0x02 != 0) // SLOTP_NECKLACE
    }

    /// Check if this item is a quiver.
    pub fn is_quiver(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).is_some_and(|it| it.is_quiver())
    }

    /// Get the gold worth of this item (gold=1, platinum=100, crystal=10000).
    pub fn get_worth(&self) -> u32 {
        match self.type_id {
            3031 => self.count as u32,            // Gold Coin
            3035 => self.count as u32 * 100,      // Platinum Coin
            3043 => self.count as u32 * 10_000,   // Crystal Coin
            _ => 0,
        }
    }

    /// Check if this item blocks solid movement.
    pub fn is_blocking(&self) -> bool {
        get_item_type(self.type_id).map_or(false, |it| it.flags.block_solid)
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 — hasProperty (C++ Item::hasProperty with 12 property checks)
    // ════════════════════════════════════════════════════════════════════════

    /// Item property constants (C++ CONST_PROP_*).
    pub const PROP_BLOCK_SOLID: u8 = 0;
    pub const PROP_HAS_HEIGHT: u8 = 1;
    pub const PROP_BLOCK_PROJECTILE: u8 = 2;
    pub const PROP_BLOCK_PATH: u8 = 3;
    pub const PROP_IS_VERTICAL: u8 = 4;
    pub const PROP_IS_HORIZONTAL: u8 = 5;
    pub const PROP_MOVABLE: u8 = 6;
    pub const PROP_IMMOVABLE_BLOCK_SOLID: u8 = 7;
    pub const PROP_IMMOVABLE_BLOCK_PATH: u8 = 8;
    pub const PROP_IMMOVABLE_NO_FIELD_BLOCK_PATH: u8 = 9;
    pub const PROP_NO_FIELD_BLOCK_PATH: u8 = 10;
    pub const PROP_SUPPORT_HANGABLE: u8 = 11;

    /// Check an item property by constant. Maps to C++ Item::hasProperty(ItemProperty).
    pub fn has_property(&self, prop: u8) -> bool {
        let it = match get_item_type(self.type_id) {
            Some(t) => t,
            None => return false,
        };
        match prop {
            Self::PROP_BLOCK_SOLID => it.flags.block_solid,
            Self::PROP_MOVABLE => self.can_be_moved(),
            Self::PROP_HAS_HEIGHT => it.flags.has_height,
            Self::PROP_BLOCK_PROJECTILE => it.flags.block_projectile,
            Self::PROP_BLOCK_PATH => it.flags.block_path,
            Self::PROP_IS_VERTICAL => it.is_vertical,
            Self::PROP_IS_HORIZONTAL => it.is_horizontal,
            Self::PROP_IMMOVABLE_BLOCK_SOLID => it.flags.block_solid && !self.can_be_moved(),
            Self::PROP_IMMOVABLE_BLOCK_PATH => it.flags.block_path && !self.can_be_moved(),
            Self::PROP_IMMOVABLE_NO_FIELD_BLOCK_PATH => {
                !it.is_magic_field() && it.flags.block_path && !self.can_be_moved()
            }
            Self::PROP_NO_FIELD_BLOCK_PATH => !it.is_magic_field() && it.flags.block_path,
            Self::PROP_SUPPORT_HANGABLE => it.is_horizontal || it.is_vertical,
            _ => false,
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // P1 — canDecay, equals, setDefaultDuration, countByType
    // ════════════════════════════════════════════════════════════════════════

    /// Check if this item can decay. C++ Item::canDecay().
    pub fn can_decay(&self) -> bool {
        let it = match get_item_type(self.type_id) {
            Some(t) => t,
            None => return false,
        };
        // Must have valid decay target and time
        if it.decay_to < 0 || it.decay_time == 0 {
            return false;
        }
        // Unique items don't decay
        if self.unique_id != 0 {
            return false;
        }
        // Items with decay disabled don't decay
        if self.decay_state == ItemDecayState::Stopping {
            return false;
        }
        true
    }

    /// Deep equality comparison. C++ Item::equals().
    /// Compares type_id, owner_id, and all attributes.
    pub fn equals(&self, other: &Item) -> bool {
        if self.type_id != other.type_id {
            return false;
        }
        if self.get_owner_id() != other.get_owner_id() {
            return false;
        }
        // Compare all named attributes
        for (key, val) in &self.attributes {
            if matches!(key, ItemAttribute::Store) {
                continue;
            }
            match other.attributes.get(key) {
                Some(other_val) if other_val == val => {}
                _ => return false,
            }
        }
        // Check the other way for attributes in `other` but not `self`
        for (key, _) in &other.attributes {
            if matches!(key, ItemAttribute::Store) {
                continue;
            }
            if !self.attributes.contains_key(key) {
                return false;
            }
        }
        true
    }

    /// Set duration to the default value from item type (decayTime * 1000 ms).
    /// C++ Item::setDefaultDuration().
    pub fn set_default_duration(&mut self) {
        let dur = self.get_default_duration();
        if dur > 0 {
            self.duration = dur as i32;
        }
    }

    /// Get the default duration in milliseconds. C++ Item::getDefaultDuration().
    pub fn get_default_duration(&self) -> u32 {
        get_item_type(self.type_id)
            .map(|it| it.decay_time.saturating_mul(1000))
            .unwrap_or(0)
    }

    /// Count items matching a subtype. C++ Item::countByType(item, subType).
    pub fn count_by_type(&self, sub_type: i32) -> u32 {
        if sub_type == -1 || self.get_sub_type() as i32 == sub_type {
            self.count.max(1) as u32
        } else {
            0
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // P2 — Tier-based chance formulas (quadratic polynomial)
    // ════════════════════════════════════════════════════════════════════════

    /// `a * tier² + b * tier + c`, with the factors of `<key>ChanceFormulaA/B/C`.
    fn tier_chance(&self, key: &str) -> f64 {
        if self.tier == 0 {
            return 0.0;
        }
        let tier = f64::from(self.tier);
        let factor = |name: &str| crate::config::get_float(&format!("{key}ChanceFormula{name}"));
        factor("A") * tier * tier + factor("B") * tier + factor("C")
    }

    /// Ruse of an armor, in percent.
    pub fn get_dodge_chance(&self) -> f64 {
        self.tier_chance("ruse")
    }

    /// Onslaught of a weapon, in percent.
    pub fn get_fatal_chance(&self) -> f64 {
        self.tier_chance("onslaught")
    }

    /// Momentum of a helmet, in percent.
    pub fn get_momentum_chance(&self) -> f64 {
        self.tier_chance("momentum")
    }

    /// Transcendence of legs, in percent.
    pub fn get_transcendence_chance(&self) -> f64 {
        self.tier_chance("transcendence")
    }

    /// Amplification of boots, in percent of the other chances.
    pub fn get_amplification_chance(&self) -> f64 {
        self.tier_chance("amplification")
    }
}

fn normalize_attribute_key(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace('-', "_")
}

fn attribute_key_from_str(key: &str) -> Option<ItemAttribute> {
    match key {
        "action_id" => Some(ItemAttribute::ActionId),
        "unique_id" => Some(ItemAttribute::UniqueId),
        "description" => Some(ItemAttribute::Description),
        "text" => Some(ItemAttribute::Text),
        "date" => Some(ItemAttribute::Date),
        "writer" => Some(ItemAttribute::Writer),
        "name" => Some(ItemAttribute::Name),
        "article" => Some(ItemAttribute::Article),
        "plural_name" => Some(ItemAttribute::PluralName),
        "weight" => Some(ItemAttribute::Weight),
        "attack" => Some(ItemAttribute::Attack),
        "defense" => Some(ItemAttribute::Defense),
        "extra_defense" => Some(ItemAttribute::ExtraDefense),
        "armor" => Some(ItemAttribute::Armor),
        "hit_chance" => Some(ItemAttribute::HitChance),
        "shoot_range" => Some(ItemAttribute::ShootRange),
        "owner" => Some(ItemAttribute::Owner),
        "duration" => Some(ItemAttribute::Duration),
        "decay_state" => Some(ItemAttribute::DecayState),
        "corpse_owner" => Some(ItemAttribute::CorpseOwner),
        "charges" => Some(ItemAttribute::Charges),
        "fluid_type" => Some(ItemAttribute::FluidType),
        "door_id" => Some(ItemAttribute::DoorId),
        "special" => Some(ItemAttribute::Special),
        "imbuement_slot" => Some(ItemAttribute::ImbuementSlot),
        "open_container" => Some(ItemAttribute::OpenContainer),
        "quick_loot_container" => Some(ItemAttribute::QuickLootContainer),
        "duration_timestamp" => Some(ItemAttribute::DurationTimestamp),
        "amount" => Some(ItemAttribute::Amount),
        "tier" => Some(ItemAttribute::Tier),
        "store" => Some(ItemAttribute::Store),
        "loot_message_suffix" => Some(ItemAttribute::LootMessageSuffix),
        "store_inbox_category" => Some(ItemAttribute::StoreInboxCategory),
        "obtain_container" => Some(ItemAttribute::ObtainContainer),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::item::ObjectCategory;
    use crate::io::appearances::{AppearanceItemFlags, APPEARANCE_FLAGS};
    use crate::items::item_type::{ItemFlags, ItemType, ITEM_TYPES};
    use std::collections::HashMap;

    fn ensure_item_registry() {
        ITEM_TYPES.get_or_init(|| {
            let mut map = fxhash::FxHashMap::default();

            let mut helmet = ItemType::new(100);
            helmet.weight = 100;
            helmet.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            helmet.slot_position = 1;
            map.insert(helmet.id, helmet);

            let mut gold = ItemType::new(3031);
            gold.weight = 25;
            gold.flags = ItemFlags {
                stackable: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            gold.category = ObjectCategory::Gold;
            map.insert(gold.id, gold);

            let mut backpack = ItemType::new(1988);
            backpack.weight = 180;
            backpack.max_items = 20;
            backpack.flags = ItemFlags {
                container: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            backpack.slot_position = 3;
            map.insert(backpack.id, backpack);

            let mut potion = ItemType::new(266);
            potion.weight = 120;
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

        APPEARANCE_FLAGS.get_or_init(|| {
            let mut map = HashMap::new();
            map.insert(
                100,
                AppearanceItemFlags {
                    pickupable: true,
                    ..Default::default()
                },
            );
            map.insert(
                3031,
                AppearanceItemFlags {
                    stackable: true,
                    pickupable: true,
                    ..Default::default()
                },
            );
            map.insert(
                1988,
                AppearanceItemFlags {
                    container: true,
                    pickupable: true,
                    ..Default::default()
                },
            );
            map.insert(
                266,
                AppearanceItemFlags {
                    pickupable: true,
                    ..Default::default()
                },
            );
            map
        });
    }

    #[test]
    fn test_new_uses_type_and_count_form() {
        ensure_item_registry();

        let item = Item::new(3031, 4);
        assert_eq!(item.type_id, 3031);
        assert_eq!(item.count, 4);
        assert!(item.is_stackable());
    }

    #[test]
    fn test_total_weight_uses_stack_count() {
        ensure_item_registry();

        let item = Item::from_type(3031, 4);
        assert_eq!(item.total_weight(), 100);
        assert_eq!(item.weight(), 1.0);
    }

    #[test]
    fn test_split_stack_moves_requested_amount() {
        ensure_item_registry();

        let mut item = Item::from_type(3031, 10);
        let split = item.split(3).expect("stack should split");

        assert_eq!(item.count, 7);
        assert_eq!(split.count, 3);
        assert_eq!(split.type_id, item.type_id);
    }

    #[test]
    fn test_merge_stacks_caps_at_one_hundred() {
        ensure_item_registry();

        let mut left = Item::from_type(3031, 80);
        let mut right = Item::from_type(3031, 30);

        let moved = left.merge_stacks(&mut right);
        assert_eq!(moved, 20);
        assert_eq!(left.count, 100);
        assert_eq!(right.count, 10);
    }

    #[test]
    fn test_string_key_attributes_round_trip() {
        ensure_item_registry();

        let mut item = Item::from_type(1988, 1);
        item.set_attribute("owner_name", AttributeValue::String("Alice".into()));

        assert_eq!(
            item.get_attribute("owner_name"),
            Some(AttributeValue::String("Alice".into()))
        );
    }

    #[test]
    fn test_constructor_compatibility_overloads() {
        ensure_item_registry();

        // Ambiguous form: Item::new(type_or_id, count_or_type) chooses
        // based on whether the second arg is <= 100 (count) or > 100
        // (treated as a type id). Documents the legacy overload semantics.

        // count <= 100 path: (type=3031, count=10)
        let stack = Item::new(3031, 10);
        assert_eq!(stack.type_id, 3031);
        assert_eq!(stack.count, 10);

        // count > 100 path: (runtime_id=500, type_id=3031) — note however
        // that 3031 > 100 makes the first argument the runtime id and the
        // second the type id, a quirky but documented quirk.
        let item = Item::new(500, 3031);
        assert_eq!(item.id, 500);
        assert_eq!(item.type_id, 3031);

        // from_type explicit form, 0 runtime id.
        let item2 = Item::from_type(100, 1);
        assert_eq!(item2.id, 0);
        assert_eq!(item2.type_id, 100);
    }

    #[test]
    fn test_with_runtime_id_sets_both() {
        ensure_item_registry();

        let item = Item::with_runtime_id(0xCAFE, 100);
        assert_eq!(item.id, 0xCAFE);
        assert_eq!(item.type_id, 100);
        assert_eq!(item.count, 1);
    }

    #[test]
    fn test_count_clamped_for_stackables() {
        ensure_item_registry();

        // Stackable max is 100 — count of 250 must be clamped to 100.
        let big = Item::from_type(3031, 250);
        assert_eq!(big.count, 100);

        // Zero gets bumped to 1 (Item::from_type clamps stackable >=1).
        let small = Item::from_type(3031, 0);
        assert_eq!(small.count, 1);
    }

    #[test]
    fn test_split_invalid_inputs_return_none() {
        ensure_item_registry();

        // Non-stackable cannot be split.
        let mut helmet = Item::from_type(100, 1);
        assert!(helmet.split(1).is_none());

        // Stack of 1 cannot be split.
        let mut tiny = Item::from_type(3031, 1);
        assert!(tiny.split(1).is_none());

        // amount==0 returns None.
        let mut g = Item::from_type(3031, 10);
        assert!(g.split(0).is_none());
    }

    #[test]
    fn test_can_stack_with_attribute_sensitivity() {
        ensure_item_registry();

        let a = Item::from_type(3031, 5);
        let b = Item::from_type(3031, 5);
        assert!(a.can_stack_with(&b));

        let mut c = Item::from_type(3031, 5);
        c.action_id = 42;
        // Different action_id: cannot stack.
        assert!(!a.can_stack_with(&c));

        let mut d = Item::from_type(3031, 5);
        d.tier = 1;
        assert!(!a.can_stack_with(&d));

        // Non-stackable item never stacks.
        let helm1 = Item::from_type(100, 1);
        let helm2 = Item::from_type(100, 1);
        assert!(!helm1.can_stack_with(&helm2));
    }

    #[test]
    fn test_set_attribute_via_string_keys_clamps_overflow() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);

        // count via string key: i64 overflow clamped to u16::MAX.
        item.set_attribute("count", AttributeValue::Int(100_000_000));
        assert_eq!(item.count, u16::MAX);

        // negative value clamped to >=1 by max(1).
        item.set_attribute("count", AttributeValue::Int(-50));
        assert_eq!(item.count, 1);

        // tier overflow → MAX_ITEM_TIER (10) per audit P0 #1.
        item.set_attribute("tier", AttributeValue::Int(99_999));
        assert_eq!(item.tier, MAX_ITEM_TIER);

        // duration is clamped to [0, MAX_DECAY_DURATION_MS] per audit P2 #13.
        item.set_attribute("duration", AttributeValue::Int(-100));
        assert_eq!(item.duration, 0);
    }

    #[test]
    fn test_get_attribute_falls_back_to_attributes_map() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        item.set_attribute_int(ItemAttribute::Armor, 42);

        match item.get_attribute("armor") {
            Some(AttributeValue::Int(42)) => {}
            other => panic!("expected Int(42), got {:?}", other),
        }
    }

    #[test]
    fn test_get_attribute_normalizes_keys() {
        ensure_item_registry();

        // normalize_attribute_key: trim + lowercase + dash→underscore.
        let mut item = Item::from_type(100, 1);
        item.action_id = 7;
        match item.get_attribute("  ACTION-ID  ") {
            Some(AttributeValue::Int(7)) => {}
            other => panic!("expected Int(7), got {:?}", other),
        }
    }

    #[test]
    fn test_owner_helpers_round_trip() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        assert_eq!(item.get_owner_id(), 0);
        assert!(!item.has_owner());
        assert!(!item.is_owner(1));

        item.set_owner(424242);
        assert_eq!(item.get_owner_id(), 424242);
        assert!(item.has_owner());
        assert!(item.is_owner(424242));
        assert!(!item.is_owner(1));

        // Setting owner to 0 == clearing.
        item.set_owner(0);
        assert!(!item.has_owner());
    }

    #[test]
    fn turning_into_another_item_keeps_what_was_written_on_it() {
        let kind = |id, kind| ItemType { id, xml_kind: kind, ..ItemType::default() };
        let mut coin = kind(3, 40);
        coin.flags.stackable = true;
        let mut wand = kind(4, 21);
        wand.charges = 10;
        wand.decay_to = 5;
        let mut ring = kind(6, 11);
        ring.flags.stop_duration = true;
        let worn = ItemType { decay_time: 600, decay_to: 0, ..kind(7, 11) };
        crate::items::item_type::use_item_types([kind(1, 0), kind(2, 0), coin]);

        let mut item = Item::from_type(1, 1);
        item.action_id = 77;
        assert!(item.turn_into(2, None));
        assert_eq!((item.type_id, item.action_id), (2, 77));
        // Another kind of item is a new one.
        assert!(item.turn_into(3, Some(8)));
        assert_eq!((item.type_id, item.count, item.action_id), (3, 8, 0));
        assert!(!item.turn_into(3, Some(0)), "nothing is left");

        // A ring worn, taken off and worn again.
        crate::items::item_type::use_item_types([ring, worn]);
        let mut ring = Item::from_type(6, 1);
        ring.duration = 0;
        assert!(ring.turn_into(7, None));
        assert_eq!(ring.duration, 600_000);
        ring.duration = 250;
        assert!(ring.turn_into(6, None) && ring.turn_into(7, None));
        assert_eq!(ring.duration, 250);
        crate::items::item_type::use_item_types([wand, kind(5, 21)]);

        let mut wand = Item::from_type(4, 1);
        wand.charges = 3;
        assert!(wand.turn_into(4, Some(2)));
        assert_eq!(wand.charges, 2);
        assert!(wand.turn_into(4, Some(0)), "decays when it runs out");
        assert_eq!(wand.type_id, 5);
    }

    #[test]
    fn test_transform_changes_type_and_drops_container_when_unsuitable() {
        ensure_item_registry();

        // Backpack starts as a container.
        let mut bp = Item::from_type(1988, 1);
        assert!(bp.container.is_some());
        assert!(bp.is_container());

        // Transform into a helmet (not a container) — container must be cleared.
        assert!(bp.turn_into(100, None));
        assert_eq!(bp.type_id, 100);
        assert!(bp.container.is_none());
    }

    #[test]
    fn test_get_set_sub_type_for_stackable_and_charges() {
        ensure_item_registry();

        // Stackable: sub_type maps to count.
        let mut g = Item::from_type(3031, 7);
        assert_eq!(g.get_sub_type(), 7);
        g.set_sub_type(13);
        assert_eq!(g.count, 13);

        // No matching item type → sub_type falls back to count.
        let mut unknown = Item::from_type(0, 5);
        assert_eq!(unknown.get_sub_type(), unknown.count);
        unknown.set_sub_type(11);
        assert_eq!(unknown.count, 11);
    }

    #[test]
    fn test_get_worth_for_currency_only() {
        ensure_item_registry();

        let mut coins = Item::from_type(3031, 50);
        assert_eq!(coins.get_worth(), 50);
        coins.type_id = 3035;
        assert_eq!(coins.get_worth(), 5_000);
        coins.type_id = 3043;
        assert_eq!(coins.get_worth(), 500_000);
        coins.type_id = 2148;
        assert_eq!(coins.get_worth(), 0);
    }

    #[test]
    fn test_can_decay_rules() {
        ensure_item_registry();

        // Type 500 decays to 501; both are registered.
        let mut corpse = Item::from_type(500, 1);
        assert!(corpse.can_decay());

        // Unique items don't decay.
        corpse.unique_id = 1;
        assert!(!corpse.can_decay());
        corpse.unique_id = 0;

        // Stopping state disables decay.
        corpse.decay_state = ItemDecayState::Stopping;
        assert!(!corpse.can_decay());
        corpse.decay_state = ItemDecayState::False;
        assert!(corpse.can_decay());

        // Type 100 (helmet) has no decay_time → cannot decay.
        let helm = Item::from_type(100, 1);
        assert!(!helm.can_decay());
    }

    #[test]
    fn test_count_by_type_subtype_filter() {
        ensure_item_registry();

        let stack = Item::from_type(3031, 25);
        // sub_type == -1 means "any".
        assert_eq!(stack.count_by_type(-1), 25);
        // Stackable: get_sub_type == count == 25.
        assert_eq!(stack.count_by_type(25), 25);
        // Mismatch → 0.
        assert_eq!(stack.count_by_type(7), 0);
    }

    #[test]
    fn test_imbuement_set_get_decay_clear() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        assert_eq!(item.get_imbuement(0), None);
        assert!(!item.has_imbuements());

        item.set_imbuement(0, 42, 3600);
        assert_eq!(item.get_imbuement(0), Some((42, 3600)));
        assert!(item.has_imbuements());

        // Decay 600s remaining.
        item.decay_imbuement(0, 600);
        assert_eq!(item.get_imbuement(0), Some((42, 3000)));

        // Decay past zero clears the slot.
        item.decay_imbuement(0, 99_999);
        assert_eq!(item.get_imbuement(0), None);
        assert!(!item.has_imbuements());

        // Explicit clear is a no-op when slot is empty.
        item.clear_imbuement(0);
        assert_eq!(item.get_imbuement(0), None);
    }

    #[test]
    fn test_has_property_reflects_item_type_flags() {
        ensure_item_registry();

        // Helmet (id 100) is movable+pickupable, no block flags.
        let helm = Item::from_type(100, 1);
        assert!(helm.has_property(Item::PROP_MOVABLE));
        assert!(!helm.has_property(Item::PROP_BLOCK_SOLID));
        assert!(!helm.has_property(Item::PROP_BLOCK_PROJECTILE));

        // Unknown type — every property check returns false.
        let unknown = Item::from_type(0xFFEE, 1);
        for prop in 0..12u8 {
            assert!(
                !unknown.has_property(prop),
                "unknown type must not match property {}",
                prop
            );
        }
    }

    #[test]
    fn test_equals_ignores_store_attribute() {
        ensure_item_registry();

        let mut a = Item::from_type(100, 1);
        let mut b = Item::from_type(100, 1);
        assert!(a.equals(&b));

        // Differing Store attribute must NOT break equals.
        a.set_attribute_int(ItemAttribute::Store, 1_700_000_000);
        b.set_attribute_int(ItemAttribute::Store, 1_700_000_500);
        assert!(a.equals(&b));

        // Differing armor breaks equality.
        a.set_attribute_int(ItemAttribute::Armor, 5);
        assert!(!a.equals(&b));

        // Type mismatch always breaks.
        let c = Item::from_type(266, 1);
        assert!(!a.equals(&c));
    }

    #[test]
    fn test_get_default_duration_uses_decay_time_seconds() {
        ensure_item_registry();

        // Type 500 has decay_time=1 second → default duration = 1000 ms.
        let corpse = Item::from_type(500, 1);
        assert_eq!(corpse.get_default_duration(), 1_000);

        let mut item = Item::from_type(500, 1);
        item.duration = 0;
        item.set_default_duration();
        assert_eq!(item.duration, 1_000);

        // Type with no decay (helmet) — default_duration == 0, set_default
        // is a no-op.
        let mut helm = Item::from_type(100, 1);
        helm.duration = 555;
        helm.set_default_duration();
        assert_eq!(helm.duration, 555);
    }

    #[test]
    fn test_tier_chance_formulas_zero_at_tier_zero() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        assert_eq!(item.get_dodge_chance(), 0.0);
        assert_eq!(item.get_fatal_chance(), 0.0);
        assert_eq!(item.get_momentum_chance(), 0.0);
        assert_eq!(item.get_transcendence_chance(), 0.0);

        item.tier = 1;
        assert!((item.get_dodge_chance() - 0.4974546).abs() < 1e-9);
        assert!((item.get_fatal_chance() - 0.5).abs() < 1e-9);
        assert!((item.get_amplification_chance() - 2.5).abs() < 1e-9);

        item.tier = 10;
        assert!((item.get_momentum_chance() - 24.05).abs() < 1e-9);
    }

    #[test]
    fn test_container_depth_nested() {
        ensure_item_registry();

        // Empty container item: depth == 1.
        let bp = Item::from_type(1988, 1);
        assert_eq!(bp.container_depth(), 1);

        // Build outer { inner { potion } } via ensure_container.
        let mut inner_bp = Item::from_type(1988, 1);
        let inner_box = inner_bp.ensure_container().unwrap();
        inner_box.add_item(Item::from_type(266, 1)).unwrap();

        let mut outer_bp = Item::from_type(1988, 1);
        let outer_box = outer_bp.ensure_container().unwrap();
        outer_box.add_item(inner_bp).unwrap();

        // outer (1) + inner (1) + potion (0 — not container) = depth 2
        assert_eq!(outer_bp.container_depth(), 2);
    }

    #[test]
    fn test_ensure_container_for_non_container_type_returns_none() {
        ensure_item_registry();

        let mut helm = Item::from_type(100, 1);
        assert!(helm.ensure_container().is_none());
    }

    #[test]
    fn test_behavior_initialized_from_item_type_flags() {
        ensure_item_registry();

        // None of the registered test types set teleport/bed/door/etc.,
        // so behavior must be Normal for all of them.
        let helm = Item::from_type(100, 1);
        assert_eq!(helm.behavior, ItemBehavior::Normal);

        let bp = Item::from_type(1988, 1);
        assert_eq!(bp.behavior, ItemBehavior::Normal);

        let unknown = Item::from_type(0xFFEE, 1);
        assert_eq!(unknown.behavior, ItemBehavior::Normal);
    }

    // ────────────────────────────────────────────────────────────────────────
    // Sessao audit (items) — coverage for the 15 audited fixes
    // ────────────────────────────────────────────────────────────────────────

    #[test]
    fn test_audit_p0_tier_clamps_to_max_via_set_attribute() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        item.set_attribute("tier", AttributeValue::Int(99));
        assert_eq!(item.tier, MAX_ITEM_TIER);
        assert_eq!(MAX_ITEM_TIER, 10);
    }

    #[test]
    fn test_audit_p0_imbuement_slot_clamped() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        // Slot 99 must clamp to slot 2 (max).
        item.set_imbuement(99, 7, 3600);
        // Reading slot 99 also clamps and returns the same value.
        assert_eq!(item.get_imbuement(99), Some((7, 3600)));
        // Slot 2 (the actual storage) is populated.
        assert_eq!(item.get_imbuement(2), Some((7, 3600)));
        // Slots 0/1 must remain empty.
        assert_eq!(item.get_imbuement(0), None);
        assert_eq!(item.get_imbuement(1), None);

        item.clear_imbuement(99);
        assert_eq!(item.get_imbuement(2), None);
    }

    #[test]
    fn test_audit_p1_teleport_dest_z_rejects_out_of_bounds() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        // dest_z = 16 (one past the 0..=15 valid range).
        assert!(!item.set_teleport_destination(100, 100, 16));
        assert!(matches!(item.behavior, ItemBehavior::Normal));

        // dest_z = 15 (valid).
        assert!(item.set_teleport_destination(100, 100, 15));
        assert!(matches!(
            item.behavior,
            ItemBehavior::Teleport { dest_z: 15, .. }
        ));

        // dest_z = 255 (definitely out of bounds).
        let mut item2 = Item::from_type(100, 1);
        assert!(!item2.set_teleport_destination(100, 100, 255));
    }

    #[test]
    fn test_audit_p2_duration_clamps_to_24h_max() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        item.set_attribute("duration", AttributeValue::Int(999_999_999i64));
        assert_eq!(item.duration, MAX_DECAY_DURATION_MS);
        assert_eq!(MAX_DECAY_DURATION_MS, 86_400_000);
    }

    #[test]
    fn test_audit_p2_fluid_type_rejects_out_of_range() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        // Out of range gets clamped to the max LIQUID_* (12).
        item.set_attribute("fluid_type", AttributeValue::Int(99));
        assert_eq!(item.fluid_type, MAX_FLUID_TYPE);

        // Valid value passes through.
        item.set_attribute("fluid_type", AttributeValue::Int(5));
        assert_eq!(item.fluid_type, 5);
    }

    #[test]
    fn test_audit_p2_unique_id_collision_rejected_at_runtime() {
        ensure_item_registry();
        reset_unique_id_registry_for_tests();

        let mut a = Item::from_type(100, 1);
        assert!(a.set_unique_id(0xBEEF));
        assert_eq!(a.unique_id, 0xBEEF);

        // Sessao 70: runtime `set_unique_id` now REJECTS collisions
        // (returns `false` and leaves the item unchanged). The OTBM
        // path is permissive via `register_otbm_unique_id`; only the
        // typed runtime setter is hardened.
        let mut b = Item::from_type(100, 1);
        assert!(!b.set_unique_id(0xBEEF), "collision must be rejected");
        assert_eq!(b.unique_id, 0, "rejected set leaves unique_id unchanged");

        // Caller can still pick a different id and succeed.
        assert!(b.set_unique_id(0xCAFE));
        assert_eq!(b.unique_id, 0xCAFE);

        reset_unique_id_registry_for_tests();
    }

    #[test]
    fn test_unique_id_clear_to_zero_always_succeeds() {
        ensure_item_registry();
        reset_unique_id_registry_for_tests();

        let mut a = Item::from_type(100, 1);
        assert!(a.set_unique_id(0xDEAD));
        assert!(a.set_unique_id(0)); // clear
        assert_eq!(a.unique_id, 0);
        // Released id can be re-claimed.
        let mut b = Item::from_type(100, 1);
        assert!(b.set_unique_id(0xDEAD));

        reset_unique_id_registry_for_tests();
    }

}
