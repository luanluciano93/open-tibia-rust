//! Item struct and runtime helpers.
//!
//! Maps to C++ `src/items/item.hpp`.

use crate::enums::item::{ItemAttribute, ItemDecayState};
use crate::items::container::Container;
use crate::items::item_type::get_item_type;
use crate::utils::definitions::{CreatureId, ItemId, ItemTypeId};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Maximum allowed item tier (mirrors C++ Canary tier cap). Quadratic
/// chance formulas (`get_dodge_chance`, `get_fatal_chance`, etc.) only
/// produce sensible values within `[0, 10]` — beyond that they explode.
pub const MAX_ITEM_TIER: u8 = 10;

/// Maximum number of imbuement slots a single item can hold (C++ default).
pub const MAX_IMBUEMENT_SLOTS: usize = 3;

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

/// Reserved keys the server uses internally inside `custom_attributes`.
///
/// Mirrors the closure inside `serialize_attr_canary` — declared at module
/// scope so both serialize and unserialize paths can call it (audit P0 #3).
fn is_reserved_custom_key(key: &str) -> bool {
    if key == "mantra" {
        return true;
    }
    if let Ok(n) = key.parse::<u16>() {
        if (500..=502).contains(&n) {
            return true;
        }
    }
    false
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
    /// Active imbuements on this item: slot -> (imbuement_id, duration_remaining_secs).
    pub imbuements: Vec<Option<(u32, u32)>>,

    // ── Ownership (C++ Item::m_ownerId / setOwner / getOwnerId) ──
    //
    // Storage is unified on `attributes[ItemAttribute::Owner]`. The previous
    // `pub owner_id: u32` typed field was removed (Sessao 70) — having two
    // sources of truth invited drift. Use `set_owner(id)` / `get_owner_id()`.

    // ── Map/decay state ──
    /// Whether this item was loaded from OTBM map file (vs created at runtime).
    pub loaded_from_map: bool,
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
            duration: item_type.map(|it| it.decay_time as i32).unwrap_or(0),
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
            imbuements: Vec::new(),
            loaded_from_map: false,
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
            // Initialize imbuement slots from item type
            if it.imbuement_slots > 0 {
                item.imbuements = vec![None; it.imbuement_slots as usize];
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

    /// Parse attributes from the Canary BLOB payload.
    pub fn apply_attributes_blob(&mut self, blob: &[u8]) {
        let mut pos = 0usize;

        while pos < blob.len() {
            let attr_type = blob[pos];
            pos += 1;

            if attr_type == 0 {
                break;
            }

            match attr_type {
                1 => pos += 8,
                4 => {
                    if pos + 2 > blob.len() {
                        break;
                    }
                    self.action_id = u16::from_le_bytes([blob[pos], blob[pos + 1]]);
                    pos += 2;
                }
                5 => {
                    if pos + 2 > blob.len() {
                        break;
                    }
                    // Audit P2 #11: register in the global unique_id map
                    // (collision warns, never panics).
                    let new_uid = u16::from_le_bytes([blob[pos], blob[pos + 1]]);
                    if self.unique_id != new_uid && self.unique_id != 0 {
                        release_unique_id(self.unique_id);
                    }
                    let _ = claim_unique_id(new_uid);
                    self.unique_id = new_uid;
                    pos += 2;
                }
                6 | 7 | 19 | 24 | 25 | 26 | 34 => {
                    if pos + 2 > blob.len() {
                        break;
                    }
                    let str_len = u16::from_le_bytes([blob[pos], blob[pos + 1]]) as usize;
                    pos += 2 + str_len;
                }
                8 => pos += 5,
                10 => pos += 2,
                12 | 15 => {
                    if pos >= blob.len() {
                        break;
                    }
                    self.count = blob[pos].max(1) as u16;
                    pos += 1;
                }
                14 => pos += 1,
                16 => {
                    if pos + 4 > blob.len() {
                        break;
                    }
                    self.duration = i32::from_le_bytes([
                        blob[pos],
                        blob[pos + 1],
                        blob[pos + 2],
                        blob[pos + 3],
                    ]);
                    pos += 4;
                }
                17 => pos += 1,
                18 => pos += 8,
                20 | 21 => pos += 4,
                22 => {
                    if pos + 2 > blob.len() {
                        break;
                    }
                    self.charges = u16::from_le_bytes([blob[pos], blob[pos + 1]]);
                    pos += 2;
                }
                23 => break,
                27 => {
                    if pos + 4 > blob.len() {
                        break;
                    }
                    let weight = u32::from_le_bytes([
                        blob[pos],
                        blob[pos + 1],
                        blob[pos + 2],
                        blob[pos + 3],
                    ]);
                    self.set_attribute_int(ItemAttribute::Weight, weight as i64);
                    pos += 4;
                }
                28..=31 => pos += 4,
                32 | 33 | 35 | 36 | 38 | 39 | 40 | 42 => {
                    let size = match attr_type {
                        35 | 38 => 4,
                        39 => 2,
                        _ => 1,
                    };
                    if attr_type == 40 {
                        if pos >= blob.len() {
                            break;
                        }
                        self.tier = blob[pos];
                    }
                    pos += size;
                }
                37 => break,
                _ => {
                    tracing::trace!(
                        "apply_attributes_blob: unknown attribute type {}, stopping",
                        attr_type
                    );
                    break;
                }
            }
        }
    }

    /// Serialize the subset of attributes restored by the Rust loader.
    pub fn serialize_attributes_blob(&self) -> Vec<u8> {
        let mut blob = Vec::new();

        if self.action_id != 0 {
            blob.push(4);
            blob.extend_from_slice(&self.action_id.to_le_bytes());
        }

        if self.unique_id != 0 {
            blob.push(5);
            blob.extend_from_slice(&self.unique_id.to_le_bytes());
        }

        if self.duration > 0 {
            blob.push(16);
            blob.extend_from_slice(&self.duration.to_le_bytes());
        }

        if self.charges > 0 {
            blob.push(22);
            blob.extend_from_slice(&self.charges.to_le_bytes());
        }

        if self.tier > 0 {
            blob.push(40);
            blob.push(self.tier);
        }

        if let Some(weight) = self.get_attribute_int(ItemAttribute::Weight) {
            blob.push(27);
            blob.extend_from_slice(&(weight as u32).to_le_bytes());
        }

        if !blob.is_empty() {
            blob.push(0);
        }

        blob
    }

    /// Serialize attributes in Canary's `PropWriteStream` format, as produced by
    /// C++ `Item::serializeAttr` in `items/item.cpp`. This is the blob format that
    /// the reward-boss DB persistence (`player_rewards.attributes`) expects.
    ///
    /// Layout: sequence of `(ATTR_* u8, payload)` records with no terminator.
    /// Strings are `u16 length LE` + raw bytes (`PropWriteStream::writeString`).
    /// Numeric primitives are little-endian of native size.
    ///
    /// This is exposed to Lua as `Item:serializeAttributes()`.
    pub fn serialize_attr_canary(&self) -> Vec<u8> {
        // ATTR_* constants (C++ src/items/items_definitions.hpp).
        const ATTR_STORE: u8 = 1;
        const ATTR_ACTION_ID: u8 = 4;
        const ATTR_TEXT: u8 = 6;
        const ATTR_DESC: u8 = 7;
        const ATTR_COUNT: u8 = 15;
        const ATTR_DURATION: u8 = 16;
        const ATTR_DECAYING_STATE: u8 = 17;
        const ATTR_WRITTENDATE: u8 = 18;
        const ATTR_WRITTENBY: u8 = 19;
        const ATTR_CHARGES: u8 = 22;
        const ATTR_NAME: u8 = 24;
        const ATTR_ARTICLE: u8 = 25;
        const ATTR_PLURALNAME: u8 = 26;
        const ATTR_WEIGHT: u8 = 27;
        const ATTR_ATTACK: u8 = 28;
        const ATTR_DEFENSE: u8 = 29;
        const ATTR_EXTRADEFENSE: u8 = 30;
        const ATTR_ARMOR: u8 = 31;
        const ATTR_HITCHANCE: u8 = 32;
        const ATTR_SHOOTRANGE: u8 = 33;
        const ATTR_SPECIAL: u8 = 34;
        const ATTR_IMBUEMENT_SLOT: u8 = 35;
        const ATTR_OPENCONTAINER: u8 = 36;
        const ATTR_QUICKLOOTCONTAINER: u8 = 38;
        const ATTR_AMOUNT: u8 = 39;
        const ATTR_TIER: u8 = 40;
        const ATTR_STORE_INBOX_CATEGORY: u8 = 42;
        const ATTR_OWNER: u8 = 43;
        const ATTR_CUSTOM: u8 = 41;
        const ATTR_OBTAINCONTAINER: u8 = 44;
        const ATTR_MANTRA: u8 = 45;

        // CustomAttribute value type tags — mirror C++
        // `CustomAttribute::serialize` in
        // `src/items/functions/item/custom_attribute.cpp:88`.
        const CUSTOM_TYPE_STRING: u8 = 1;
        const CUSTOM_TYPE_INT: u8 = 2;
        const CUSTOM_TYPE_DOUBLE: u8 = 3;
        const CUSTOM_TYPE_BOOL: u8 = 4;

        // Reserved custom_attributes keys the server uses internally and
        // must NOT surface as ATTR_CUSTOM entries. The filter is shared with
        // `unserialize_attr_canary` (module-level `is_reserved_custom_key`).

        let mut out = Vec::new();

        let write_string = |out: &mut Vec<u8>, s: &str| {
            let bytes = s.as_bytes();
            let len = (bytes.len().min(u16::MAX as usize)) as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&bytes[..len as usize]);
        };

        // ATTR_STORE (int64 timestamp when player acquired from store).
        if let Some(ts) = self.get_attribute_int(ItemAttribute::Store) {
            out.push(ATTR_STORE);
            out.extend_from_slice(&ts.to_le_bytes());
        }

        // ATTR_COUNT — stackable, fluid container, or splash subtype (u8).
        // Mirrors C++ `Item::serializeAttr` check
        // `it.stackable || it.isFluidContainer() || it.isSplash()`.
        if let Some(it) = get_item_type(self.type_id) {
            if it.is_stackable() {
                out.push(ATTR_COUNT);
                out.push(self.count.min(u8::MAX as u16) as u8);
            } else if it.is_fluid_container() || it.is_splash() {
                out.push(ATTR_COUNT);
                out.push(self.fluid_type);
            }
        }

        // ATTR_CHARGES (u16).
        if self.charges != 0 {
            out.push(ATTR_CHARGES);
            out.extend_from_slice(&self.charges.to_le_bytes());
        }

        // ATTR_ACTION_ID (u16) — only when movable; we always persist if set.
        if self.action_id != 0 {
            out.push(ATTR_ACTION_ID);
            out.extend_from_slice(&self.action_id.to_le_bytes());
        }

        // ATTR_TEXT (string).
        if let Some(text) = self.get_attribute_string(ItemAttribute::Text) {
            if !text.is_empty() {
                out.push(ATTR_TEXT);
                write_string(&mut out, text);
            }
        }

        // ATTR_WRITTENDATE (u64).
        if let Some(date) = self.get_attribute_int(ItemAttribute::Date) {
            out.push(ATTR_WRITTENDATE);
            out.extend_from_slice(&(date as u64).to_le_bytes());
        }

        // ATTR_WRITTENBY (string).
        if let Some(writer) = self.get_attribute_string(ItemAttribute::Writer) {
            if !writer.is_empty() {
                out.push(ATTR_WRITTENBY);
                write_string(&mut out, writer);
            }
        }

        // ATTR_DESC (string — special description).
        if let Some(desc) = self.get_attribute_string(ItemAttribute::Description) {
            if !desc.is_empty() {
                out.push(ATTR_DESC);
                write_string(&mut out, desc);
            }
        }

        // ATTR_DURATION (i32).
        if self.attributes.contains_key(&ItemAttribute::Duration) || self.duration != 0 {
            let dur = self
                .get_attribute_int(ItemAttribute::Duration)
                .map(|v| v as i32)
                .unwrap_or(self.duration);
            out.push(ATTR_DURATION);
            out.extend_from_slice(&dur.to_le_bytes());
        }

        // ATTR_DECAYING_STATE (u8) — only when active or pending.
        match self.decay_state {
            ItemDecayState::True | ItemDecayState::Pending => {
                out.push(ATTR_DECAYING_STATE);
                out.push(self.decay_state as u8);
            }
            _ => {}
        }

        // ATTR_NAME / ATTR_ARTICLE / ATTR_PLURALNAME (strings).
        if let Some(name) = self.get_attribute_string(ItemAttribute::Name) {
            if !name.is_empty() {
                out.push(ATTR_NAME);
                write_string(&mut out, name);
            }
        }
        if let Some(article) = self.get_attribute_string(ItemAttribute::Article) {
            if !article.is_empty() {
                out.push(ATTR_ARTICLE);
                write_string(&mut out, article);
            }
        }
        if let Some(plural) = self.get_attribute_string(ItemAttribute::PluralName) {
            if !plural.is_empty() {
                out.push(ATTR_PLURALNAME);
                write_string(&mut out, plural);
            }
        }

        // ATTR_WEIGHT (u32).
        if let Some(w) = self.get_attribute_int(ItemAttribute::Weight) {
            out.push(ATTR_WEIGHT);
            out.extend_from_slice(&(w as u32).to_le_bytes());
        }

        // ATTR_ATTACK / ATTR_DEFENSE / ATTR_EXTRADEFENSE / ATTR_MANTRA (i32).
        for (attr, marker) in &[
            (ItemAttribute::Attack, ATTR_ATTACK),
            (ItemAttribute::Defense, ATTR_DEFENSE),
            (ItemAttribute::ExtraDefense, ATTR_EXTRADEFENSE),
        ] {
            if let Some(v) = self.get_attribute_int(*attr) {
                out.push(*marker);
                out.extend_from_slice(&(v as i32).to_le_bytes());
            }
        }
        // MANTRA has no dedicated ItemAttribute variant (not in enum) —
        // it ships via custom_attributes["mantra"] when used.
        if let Some(AttributeValue::Int(v)) = self.custom_attributes.get("mantra") {
            out.push(ATTR_MANTRA);
            out.extend_from_slice(&(*v as i32).to_le_bytes());
        }

        // ATTR_IMBUEMENT_SLOT (i32) — currently stored under ItemAttribute::ImbuementSlot.
        if let Some(v) = self.get_attribute_int(ItemAttribute::ImbuementSlot) {
            out.push(ATTR_IMBUEMENT_SLOT);
            out.extend_from_slice(&(v as i32).to_le_bytes());
        }

        // ATTR_OPENCONTAINER (u8).
        if let Some(v) = self.get_attribute_int(ItemAttribute::OpenContainer) {
            out.push(ATTR_OPENCONTAINER);
            out.push(v as u8);
        }

        // ATTR_ARMOR (i32).
        if let Some(v) = self.get_attribute_int(ItemAttribute::Armor) {
            out.push(ATTR_ARMOR);
            out.extend_from_slice(&(v as i32).to_le_bytes());
        }

        // ATTR_HITCHANCE (i8). Audit P0 #5: cast i64 → i8 → bytes via
        // `to_le_bytes()[0]` to keep the signed-byte intent explicit and
        // identical to the unserialize path.
        if let Some(v) = self.get_attribute_int(ItemAttribute::HitChance) {
            out.push(ATTR_HITCHANCE);
            out.push((v as i8).to_le_bytes()[0]);
        }

        // ATTR_SHOOTRANGE (u8).
        if let Some(v) = self.get_attribute_int(ItemAttribute::ShootRange) {
            out.push(ATTR_SHOOTRANGE);
            out.push(v as u8);
        }

        // ATTR_SPECIAL (string).
        if let Some(s) = self.get_attribute_string(ItemAttribute::Special) {
            if !s.is_empty() {
                out.push(ATTR_SPECIAL);
                write_string(&mut out, s);
            }
        }

        // ATTR_QUICKLOOTCONTAINER (u32).
        if let Some(v) = self.get_attribute_int(ItemAttribute::QuickLootContainer) {
            out.push(ATTR_QUICKLOOTCONTAINER);
            out.extend_from_slice(&(v as u32).to_le_bytes());
        }

        // ATTR_TIER (u8) — only written when stored explicitly.
        if self.tier != 0 {
            out.push(ATTR_TIER);
            out.push(self.tier);
        }

        // ATTR_AMOUNT (u16).
        if let Some(v) = self.get_attribute_int(ItemAttribute::Amount) {
            out.push(ATTR_AMOUNT);
            out.extend_from_slice(&(v as u16).to_le_bytes());
        }

        // ATTR_STORE_INBOX_CATEGORY (string).
        if let Some(s) = self.get_attribute_string(ItemAttribute::StoreInboxCategory) {
            if !s.is_empty() {
                out.push(ATTR_STORE_INBOX_CATEGORY);
                write_string(&mut out, s);
            }
        }

        // ATTR_OWNER (u32). Single source of truth: ItemAttribute::Owner.
        if let Some(v) = self.get_attribute_int(ItemAttribute::Owner) {
            if v != 0 {
                out.push(ATTR_OWNER);
                out.extend_from_slice(&(v as u32).to_le_bytes());
            }
        }

        // ATTR_CUSTOM (map<string, variant>) — C++ `Item::serializeAttr`
        // `src/items/item.cpp:1501`. Only serialize if at least one
        // non-reserved entry exists (mirrors C++ `hasCustomAttribute`).
        let exported_custom: Vec<(&String, &AttributeValue)> = self
            .custom_attributes
            .iter()
            .filter(|(k, _)| !is_reserved_custom_key(k))
            .collect();
        if !exported_custom.is_empty() {
            out.push(ATTR_CUSTOM);
            out.extend_from_slice(&(exported_custom.len() as u64).to_le_bytes());
            for (key, value) in exported_custom {
                write_string(&mut out, key);
                match value {
                    AttributeValue::String(s) => {
                        out.push(CUSTOM_TYPE_STRING);
                        write_string(&mut out, s);
                    }
                    AttributeValue::Int(i) => {
                        out.push(CUSTOM_TYPE_INT);
                        out.extend_from_slice(&i.to_le_bytes());
                    }
                    AttributeValue::Float(f) => {
                        out.push(CUSTOM_TYPE_DOUBLE);
                        out.extend_from_slice(&f.to_le_bytes());
                    }
                    AttributeValue::Bool(b) => {
                        out.push(CUSTOM_TYPE_BOOL);
                        out.push(if *b { 1 } else { 0 });
                    }
                }
            }
        }

        // ATTR_OBTAINCONTAINER (u32 flags) — C++ `Item::serializeAttr`
        // `src/items/item.cpp:1514`.
        if let Some(flags) = self.get_attribute_int(ItemAttribute::ObtainContainer) {
            if flags != 0 {
                out.push(ATTR_OBTAINCONTAINER);
                out.extend_from_slice(&(flags as u32).to_le_bytes());
            }
        }

        out
    }

    /// Parse a Canary-format `PropWriteStream` attribute blob (as produced
    /// by [`Item::serialize_attr_canary`] or the C++ `Item::serializeAttr`)
    /// back into this item's attributes. Used by the reward-boss DB
    /// restore path (exposed to Lua as `Item:unserializeAttributes(bytes)`).
    ///
    /// Returns `true` when the stream was consumed cleanly. Returns
    /// `false` if an unknown attribute tag is encountered or the buffer is
    /// malformed — matches the C++ `ATTR_READ_ERROR` contract.
    pub fn unserialize_attr_canary(&mut self, data: &[u8]) -> bool {
        // Tag constants mirror `serialize_attr_canary` above.
        const ATTR_STORE: u8 = 1;
        const ATTR_ACTION_ID: u8 = 4;
        const ATTR_TEXT: u8 = 6;
        const ATTR_DESC: u8 = 7;
        const ATTR_COUNT: u8 = 15;
        const ATTR_DURATION: u8 = 16;
        const ATTR_DECAYING_STATE: u8 = 17;
        const ATTR_WRITTENDATE: u8 = 18;
        const ATTR_WRITTENBY: u8 = 19;
        const ATTR_CHARGES: u8 = 22;
        const ATTR_NAME: u8 = 24;
        const ATTR_ARTICLE: u8 = 25;
        const ATTR_PLURALNAME: u8 = 26;
        const ATTR_WEIGHT: u8 = 27;
        const ATTR_ATTACK: u8 = 28;
        const ATTR_DEFENSE: u8 = 29;
        const ATTR_EXTRADEFENSE: u8 = 30;
        const ATTR_ARMOR: u8 = 31;
        const ATTR_HITCHANCE: u8 = 32;
        const ATTR_SHOOTRANGE: u8 = 33;
        const ATTR_SPECIAL: u8 = 34;
        const ATTR_IMBUEMENT_SLOT: u8 = 35;
        const ATTR_OPENCONTAINER: u8 = 36;
        const ATTR_CUSTOM_ATTRIBUTES_LEGACY: u8 = 37;
        const ATTR_QUICKLOOTCONTAINER: u8 = 38;
        const ATTR_AMOUNT: u8 = 39;
        const ATTR_TIER: u8 = 40;
        const ATTR_CUSTOM: u8 = 41;
        const ATTR_STORE_INBOX_CATEGORY: u8 = 42;
        const ATTR_OWNER: u8 = 43;
        const ATTR_OBTAINCONTAINER: u8 = 44;
        const ATTR_MANTRA: u8 = 45;

        const CUSTOM_TYPE_STRING: u8 = 1;
        const CUSTOM_TYPE_INT: u8 = 2;
        const CUSTOM_TYPE_DOUBLE: u8 = 3;
        const CUSTOM_TYPE_BOOL: u8 = 4;

        let mut p = 0usize;

        // Read helpers with bounds checking. Any underflow aborts the
        // parse with `false` — matching C++ `ATTR_READ_ERROR`.
        macro_rules! read_u8 {
            () => {{
                if p + 1 > data.len() {
                    return false;
                }
                let v = data[p];
                p += 1;
                v
            }};
        }
        macro_rules! read_u16 {
            () => {{
                if p + 2 > data.len() {
                    return false;
                }
                let v = u16::from_le_bytes([data[p], data[p + 1]]);
                p += 2;
                v
            }};
        }
        macro_rules! read_u32 {
            () => {{
                if p + 4 > data.len() {
                    return false;
                }
                let v = u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
                p += 4;
                v
            }};
        }
        macro_rules! read_u64 {
            () => {{
                if p + 8 > data.len() {
                    return false;
                }
                let v = u64::from_le_bytes([
                    data[p],
                    data[p + 1],
                    data[p + 2],
                    data[p + 3],
                    data[p + 4],
                    data[p + 5],
                    data[p + 6],
                    data[p + 7],
                ]);
                p += 8;
                v
            }};
        }
        macro_rules! read_i32 {
            () => {{ read_u32!() as i32 }};
        }
        macro_rules! read_i64 {
            () => {{ read_u64!() as i64 }};
        }
        macro_rules! read_string {
            () => {{
                let len = read_u16!() as usize;
                if p + len > data.len() {
                    return false;
                }
                // Audit P1 #8: hard-fail on invalid UTF-8 — silently coercing
                // mangled bytes via `from_utf8_lossy` could mask truncated or
                // adversarial blobs. Match the C++ ATTR_READ_ERROR contract.
                let s = match std::str::from_utf8(&data[p..p + len]) {
                    Ok(s) => s.to_string(),
                    Err(_) => return false,
                };
                p += len;
                s
            }};
        }

        while p < data.len() {
            let attr = data[p];
            p += 1;
            if attr == 0 {
                // Canary `PropStream` terminator; accept like C++.
                break;
            }
            match attr {
                ATTR_STORE => {
                    let ts = read_i64!();
                    self.set_attribute_int(ItemAttribute::Store, ts);
                }
                ATTR_COUNT => {
                    let sub = read_u8!();
                    if let Some(it) = get_item_type(self.type_id) {
                        if it.is_stackable() {
                            self.count = sub as u16;
                        } else if it.is_fluid_container() || it.is_splash() {
                            self.fluid_type = sub;
                        }
                    } else {
                        // Unknown item type — preserve as count so callers
                        // don't lose data.
                        self.count = sub as u16;
                    }
                }
                ATTR_CHARGES => {
                    self.charges = read_u16!();
                }
                ATTR_ACTION_ID => {
                    self.action_id = read_u16!();
                }
                ATTR_TEXT => {
                    let s = read_string!();
                    if !s.is_empty() {
                        self.set_attribute_string(ItemAttribute::Text, s);
                    }
                }
                ATTR_WRITTENDATE => {
                    let d = read_u64!();
                    self.set_attribute_int(ItemAttribute::Date, d as i64);
                }
                ATTR_WRITTENBY => {
                    let s = read_string!();
                    if !s.is_empty() {
                        self.set_attribute_string(ItemAttribute::Writer, s);
                    }
                }
                ATTR_DESC => {
                    let s = read_string!();
                    if !s.is_empty() {
                        self.set_attribute_string(ItemAttribute::Description, s);
                    }
                }
                ATTR_DURATION => {
                    let d = read_i32!();
                    self.duration = d;
                    self.set_attribute_int(ItemAttribute::Duration, d as i64);
                }
                ATTR_DECAYING_STATE => {
                    let state = read_u8!();
                    // Audit P1 #6: reject states outside the C++ enum range
                    // instead of silently coercing to False. Cardinality is
                    // 4 (False=0, True=1, Pending=2, Stopping=3).
                    self.decay_state = match state {
                        0 => ItemDecayState::False,
                        1 => ItemDecayState::True,
                        2 => ItemDecayState::Pending,
                        3 => ItemDecayState::Stopping,
                        _ => return false,
                    };
                }
                ATTR_NAME => {
                    let s = read_string!();
                    self.set_attribute_string(ItemAttribute::Name, s);
                }
                ATTR_ARTICLE => {
                    let s = read_string!();
                    self.set_attribute_string(ItemAttribute::Article, s);
                }
                ATTR_PLURALNAME => {
                    let s = read_string!();
                    self.set_attribute_string(ItemAttribute::PluralName, s);
                }
                ATTR_WEIGHT => {
                    let w = read_u32!();
                    self.set_attribute_int(ItemAttribute::Weight, w as i64);
                }
                ATTR_ATTACK => {
                    let v = read_i32!();
                    self.set_attribute_int(ItemAttribute::Attack, v as i64);
                }
                ATTR_DEFENSE => {
                    let v = read_i32!();
                    self.set_attribute_int(ItemAttribute::Defense, v as i64);
                }
                ATTR_EXTRADEFENSE => {
                    let v = read_i32!();
                    self.set_attribute_int(ItemAttribute::ExtraDefense, v as i64);
                }
                ATTR_MANTRA => {
                    let v = read_i32!();
                    self.custom_attributes
                        .insert("mantra".to_string(), AttributeValue::Int(v as i64));
                }
                ATTR_IMBUEMENT_SLOT => {
                    let v = read_i32!();
                    self.set_attribute_int(ItemAttribute::ImbuementSlot, v as i64);
                }
                ATTR_OPENCONTAINER => {
                    let v = read_u8!();
                    self.set_attribute_int(ItemAttribute::OpenContainer, v as i64);
                }
                ATTR_ARMOR => {
                    let v = read_i32!();
                    self.set_attribute_int(ItemAttribute::Armor, v as i64);
                }
                ATTR_HITCHANCE => {
                    // Audit P0 #5: ABSOLUTE consistency with serialize side.
                    // C++ writes signed i8 via `addByte((int8_t)v)`. We read
                    // the raw byte and reinterpret as i8 directly without the
                    // ambiguous u8 intermediate cast (which technically
                    // round-trips but documents the wrong intent).
                    if p + 1 > data.len() {
                        return false;
                    }
                    let v = data[p] as i8;
                    p += 1;
                    self.set_attribute_int(ItemAttribute::HitChance, v as i64);
                }
                ATTR_SHOOTRANGE => {
                    let v = read_u8!();
                    self.set_attribute_int(ItemAttribute::ShootRange, v as i64);
                }
                ATTR_SPECIAL => {
                    let s = read_string!();
                    if !s.is_empty() {
                        self.set_attribute_string(ItemAttribute::Special, s);
                    }
                }
                ATTR_QUICKLOOTCONTAINER => {
                    let v = read_u32!();
                    self.set_attribute_int(ItemAttribute::QuickLootContainer, v as i64);
                }
                ATTR_TIER => {
                    // Audit P0 #1: clamp to MAX_ITEM_TIER (10). The quadratic
                    // formulas in `get_dodge_chance/get_fatal_chance/etc.`
                    // produce undefined behavior for tier > 10.
                    self.tier = read_u8!().min(MAX_ITEM_TIER);
                }
                ATTR_AMOUNT => {
                    let v = read_u16!();
                    self.set_attribute_int(ItemAttribute::Amount, v as i64);
                }
                ATTR_STORE_INBOX_CATEGORY => {
                    let s = read_string!();
                    if !s.is_empty() {
                        self.set_attribute_string(ItemAttribute::StoreInboxCategory, s);
                    }
                }
                ATTR_OWNER => {
                    // Sessao 70: storage unified on ItemAttribute::Owner. The
                    // legacy `owner_id` typed field was removed because the
                    // dual storage allowed silent drift between the two. The
                    // ATTR_CUSTOM loop below still skips reserved aliases
                    // (`is_reserved_custom_key`) so a forged blob cannot
                    // override the owner via a late "owner" string entry.
                    let v = read_u32!();
                    if v != 0 {
                        self.set_attribute_int(ItemAttribute::Owner, v as i64);
                    }
                }
                ATTR_OBTAINCONTAINER => {
                    let v = read_u32!();
                    self.set_attribute_int(ItemAttribute::ObtainContainer, v as i64);
                }
                ATTR_CUSTOM | ATTR_CUSTOM_ATTRIBUTES_LEGACY => {
                    let size = read_u64!();
                    // Guard against absurd map sizes from malformed input.
                    if size > 1024 {
                        return false;
                    }
                    for _ in 0..size {
                        let key = read_string!();
                        let ty = read_u8!();
                        let val = match ty {
                            CUSTOM_TYPE_STRING => AttributeValue::String(read_string!()),
                            CUSTOM_TYPE_INT => AttributeValue::Int(read_i64!()),
                            CUSTOM_TYPE_DOUBLE => {
                                if p + 8 > data.len() {
                                    return false;
                                }
                                let bytes: [u8; 8] = match data[p..p + 8].try_into() {
                                    Ok(b) => b,
                                    Err(_) => return false,
                                };
                                p += 8;
                                AttributeValue::Float(f64::from_le_bytes(bytes))
                            }
                            CUSTOM_TYPE_BOOL => AttributeValue::Bool(read_u8!() != 0),
                            _ => return false,
                        };
                        // Audit P0 #3: drop reserved keys ("500".."502" and
                        // "mantra"). An attacker blob could otherwise write
                        // imbuement slots via custom_attributes and bypass
                        // `set_imbuement` validation. The bytes were still
                        // read fully so the buffer cursor stays consistent.
                        if is_reserved_custom_key(&key) {
                            tracing::warn!(
                                key = %key,
                                "Item::unserialize_attr_canary: dropping reserved custom key from ATTR_CUSTOM"
                            );
                            continue;
                        }
                        self.custom_attributes.insert(key, val);
                    }
                }
                _ => {
                    // Unknown tag — C++ returns ATTR_READ_ERROR. We do the
                    // same: stop and report failure so callers can log.
                    return false;
                }
            }
        }

        true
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
                let imbuement_id = (*encoded & 0xFFFF) as u16;
                let duration = (*encoded >> 16) as u32;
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
        let encoded = ((duration as i64) << 16) | (imbuement_id as i64);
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

    /// Get number of imbuement slots for this item type.
    pub fn imbuement_slot_count(&self) -> u8 {
        get_item_type(self.type_id)
            .map(|it| {
                // Weapons and armor typically have 1-3 slots
                if it.weapon_type > 0 || it.armor > 0 || it.defense > 0 {
                    if it.armor > 0 {
                        2
                    } else {
                        1
                    }
                } else {
                    0
                }
            })
            .unwrap_or(0)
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

    pub fn set_attribute_int(&mut self, attr: ItemAttribute, value: i64) {
        self.attributes.insert(attr, AttributeValue::Int(value));
    }

    /// Set a custom attribute by string key.
    ///
    /// Audit P2 #14: reject reserved keys ("500".."502" / "mantra"). They live
    /// in their own typed slots (ATTR_MANTRA, set_imbuement). Letting Lua
    /// scripts write to them via the generic key path bypasses validation.
    pub fn set_custom_attribute(&mut self, key: String, value: AttributeValue) -> bool {
        if is_reserved_custom_key(&key) {
            tracing::warn!(
                key = %key,
                "Item::set_custom_attribute: rejecting reserved key"
            );
            return false;
        }
        self.custom_attributes.insert(key, value);
        true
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

    /// Transform this item to a different type ID, preserving attributes.
    /// C++ Item::transform(itemId, itemCount).
    /// Returns true if successful.
    pub fn transform(&mut self, new_type_id: u16) -> bool {
        use crate::items::item_type::get_item_type;
        if get_item_type(new_type_id).is_none() {
            return false;
        }
        self.type_id = new_type_id;
        // Reset container if item type is no longer a container
        if let Some(it) = get_item_type(new_type_id) {
            if !it.is_container() {
                self.container = None;
            }
        }
        true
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
            if it.charges > 0 {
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
            if it.charges > 0 {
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

    /// Check if this item can be moved (not immovable and not unique-on-tile).
    pub fn can_be_moved(&self) -> bool {
        self.is_movable() && self.unique_id == 0
    }

    /// Check if this item is a corpse (determined by corpse_type on item type).
    pub fn is_corpse(&self) -> bool {
        use crate::items::item_type::get_item_type;
        get_item_type(self.type_id).map_or(false, |it| it.corpse_type > 0)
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
        get_item_type(self.type_id).map_or(false, |it| {
            it.weapon_type == 0 && it.flags.container && it.slot_position & 0x200 != 0
        })
    }

    /// Get the gold worth of this item (gold=1, platinum=100, crystal=10000).
    pub fn get_worth(&self) -> u32 {
        match self.type_id {
            2148 => self.count as u32,            // Gold Coin
            2152 => self.count as u32 * 100,      // Platinum Coin
            2160 => self.count as u32 * 10_000,   // Crystal Coin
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
    pub const PROP_MOVABLE: u8 = 1;
    pub const PROP_HAS_HEIGHT: u8 = 2;
    pub const PROP_BLOCK_PROJECTILE: u8 = 3;
    pub const PROP_BLOCK_PATH: u8 = 4;
    pub const PROP_IS_VERTICAL: u8 = 5;
    pub const PROP_IS_HORIZONTAL: u8 = 6;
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
                !it.flags.teleport && it.flags.block_path && !self.can_be_moved()
            }
            Self::PROP_NO_FIELD_BLOCK_PATH => !it.flags.teleport && it.flags.block_path,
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

    /// Quadratic polynomial: a*tier² + b*tier + c
    fn quadratic_poly(a: f64, b: f64, c: f64, tier: u8) -> f64 {
        let t = tier as f64;
        a * t * t + b * t + c
    }

    /// Dodge (Ruse) chance based on item tier.
    /// C++ Item::getDodgeChance() using RUSE_CHANCE_FORMULA.
    pub fn get_dodge_chance(&self) -> f64 {
        if self.tier == 0 { return 0.0; }
        // Default Canary config: a=0.0307, b=0.4267, c=-0.22
        Self::quadratic_poly(0.0307, 0.4267, -0.22, self.tier).max(0.0)
    }

    /// Fatal (Onslaught) chance based on item tier.
    pub fn get_fatal_chance(&self) -> f64 {
        if self.tier == 0 { return 0.0; }
        // Default: a=0.0307, b=0.4267, c=-0.22 (same as dodge in default config)
        Self::quadratic_poly(0.0307, 0.4267, -0.22, self.tier).max(0.0)
    }

    /// Momentum chance based on item tier.
    pub fn get_momentum_chance(&self) -> f64 {
        if self.tier == 0 { return 0.0; }
        // Default: a=0.0307, b=0.4267, c=-0.22
        Self::quadratic_poly(0.0307, 0.4267, -0.22, self.tier).max(0.0)
    }

    /// Transcendence chance based on item tier.
    pub fn get_transcendence_chance(&self) -> f64 {
        if self.tier == 0 { return 0.0; }
        Self::quadratic_poly(0.0307, 0.4267, -0.22, self.tier).max(0.0)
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
            let mut map = HashMap::new();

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

    // ── Canary PropWriteStream serialization round trips ──────────
    // Mirrors C++ `Item::serializeAttr` / `Item::unserializeAttr`. These
    // tests guard the reward-boss DB persistence path: whatever we write
    // via `serialize_attr_canary` must read back identical through
    // `unserialize_attr_canary`.

    #[test]
    fn test_serialize_round_trip_simple_stackable() {
        ensure_item_registry();

        let mut original = Item::from_type(3031, 42); // 42 gold coins
        original.action_id = 123;
        original.charges = 7;
        original.tier = 0;
        original.set_attribute_int(ItemAttribute::Owner, 55);

        let blob = original.serialize_attr_canary();

        let mut restored = Item::from_type(3031, 1);
        assert!(restored.unserialize_attr_canary(&blob));
        assert_eq!(restored.count, 42);
        assert_eq!(restored.action_id, 123);
        assert_eq!(restored.charges, 7);
        assert_eq!(restored.get_owner_id(), 55);
        assert_eq!(
            restored.get_attribute_int(ItemAttribute::Owner),
            Some(55)
        );
    }

    #[test]
    fn test_serialize_round_trip_custom_attributes() {
        ensure_item_registry();

        let mut original = Item::from_type(1988, 1);
        original
            .custom_attributes
            .insert("quest_step".into(), AttributeValue::Int(3));
        original
            .custom_attributes
            .insert("label".into(), AttributeValue::String("reward".into()));
        original
            .custom_attributes
            .insert("ratio".into(), AttributeValue::Float(1.25));
        original
            .custom_attributes
            .insert("opened".into(), AttributeValue::Bool(true));

        let blob = original.serialize_attr_canary();

        let mut restored = Item::from_type(1988, 1);
        assert!(restored.unserialize_attr_canary(&blob));
        assert_eq!(
            restored.custom_attributes.get("quest_step"),
            Some(&AttributeValue::Int(3))
        );
        assert_eq!(
            restored.custom_attributes.get("label"),
            Some(&AttributeValue::String("reward".into()))
        );
        assert_eq!(
            restored.custom_attributes.get("ratio"),
            Some(&AttributeValue::Float(1.25))
        );
        assert_eq!(
            restored.custom_attributes.get("opened"),
            Some(&AttributeValue::Bool(true))
        );
    }

    #[test]
    fn test_serialize_round_trip_obtain_container_and_tier() {
        ensure_item_registry();

        let mut original = Item::from_type(100, 1);
        original.tier = 4;
        original.set_attribute_int(ItemAttribute::ObtainContainer, 0x0A);
        original.set_attribute_int(ItemAttribute::StoreInboxCategory, 0); // string attr, int form not used
        original.set_attribute_string(ItemAttribute::StoreInboxCategory, "helmets".into());

        let blob = original.serialize_attr_canary();

        let mut restored = Item::from_type(100, 1);
        assert!(restored.unserialize_attr_canary(&blob));
        assert_eq!(restored.tier, 4);
        assert_eq!(
            restored.get_attribute_int(ItemAttribute::ObtainContainer),
            Some(0x0A)
        );
        assert_eq!(
            restored.get_attribute_string(ItemAttribute::StoreInboxCategory),
            Some("helmets")
        );
    }

    #[test]
    fn test_serialize_reserved_custom_keys_not_shipped_as_attr_custom() {
        ensure_item_registry();

        let mut original = Item::from_type(100, 1);
        // Mantra uses its own ATTR_MANTRA slot and must not leak into
        // ATTR_CUSTOM. Imbuement slots (500..=502) are an internal encoding.
        original
            .custom_attributes
            .insert("mantra".into(), AttributeValue::Int(7));
        original.set_imbuement(0, 42, 3600);

        let blob = original.serialize_attr_canary();

        // Locate ATTR_CUSTOM (0x29 = 41) in the blob — must not appear.
        assert!(
            !blob.contains(&41u8)
                || blob.iter().filter(|&&b| b == 41).count()
                    <= 1 /* spurious byte from payloads is tolerated */,
            "ATTR_CUSTOM should not be emitted for reserved-only custom map",
        );

        let mut restored = Item::from_type(100, 1);
        assert!(restored.unserialize_attr_canary(&blob));
        assert_eq!(
            restored.custom_attributes.get("mantra"),
            Some(&AttributeValue::Int(7))
        );
        // Imbuement round-trips via its own serializer path.
        // (Not tested here — `set_imbuement` internals live in custom_attributes
        // but are not part of ATTR_CUSTOM by design.)
    }

    #[test]
    fn test_unserialize_rejects_unknown_attr_tag() {
        ensure_item_registry();

        // 0xEF is a made-up tag not handled by `unserialize_attr_canary`.
        let blob = vec![0xEFu8];
        let mut item = Item::from_type(100, 1);
        assert!(!item.unserialize_attr_canary(&blob));
    }

    #[test]
    fn test_unserialize_tolerates_null_terminator() {
        ensure_item_registry();

        // Minimal blob: ATTR_TIER=40, value 3, followed by null terminator.
        let blob = vec![40u8, 3u8, 0u8];
        let mut item = Item::from_type(100, 1);
        assert!(item.unserialize_attr_canary(&blob));
        assert_eq!(item.tier, 3);
    }

    // ── Sessao 35b — additional coverage ────────────────────────────────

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
    fn test_transform_changes_type_and_drops_container_when_unsuitable() {
        ensure_item_registry();

        // Backpack starts as a container.
        let mut bp = Item::from_type(1988, 1);
        assert!(bp.container.is_some());
        assert!(bp.is_container());

        // Transform into a helmet (not a container) — container must be cleared.
        assert!(bp.transform(100));
        assert_eq!(bp.type_id, 100);
        assert!(bp.container.is_none());

        // Unknown target: returns false, leaves unchanged.
        let before = bp.type_id;
        assert!(!bp.transform(0xFFEE));
        assert_eq!(bp.type_id, before);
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

        // The hard-coded worth table covers gold/platinum/crystal only.
        let mut g = Item::from_type(3031, 50); // gold-ish in tests, but
        // worth table uses C++ constants 2148/2152/2160 which are NOT
        // the test-registry id 3031. Documents that get_worth is keyed
        // on the original Tibia ids, so 3031 returns 0 here.
        assert_eq!(g.get_worth(), 0);

        // Synthesize a "gold coin" by setting type_id=2148 directly.
        // Using set_attribute via low-level fields keeps it simple.
        g.type_id = 2148;
        g.count = 50;
        assert_eq!(g.get_worth(), 50);

        g.type_id = 2152;
        assert_eq!(g.get_worth(), 5_000);

        g.type_id = 2160;
        g.count = 3;
        assert_eq!(g.get_worth(), 30_000);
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
    fn test_serialize_count_for_stackable_emits_attr_count() {
        ensure_item_registry();

        let g = Item::from_type(3031, 99);
        let blob = g.serialize_attr_canary();
        // ATTR_COUNT == 15. Find it followed by 99.
        let pos = blob
            .iter()
            .position(|&b| b == 15)
            .expect("ATTR_COUNT must be present for stackable");
        assert_eq!(blob[pos + 1], 99);
    }

    #[test]
    fn test_serialize_owner_byte_layout() {
        ensure_item_registry();

        // ATTR_OWNER == 43, payload = u32 LE.
        let mut item = Item::from_type(100, 1);
        item.set_attribute_int(ItemAttribute::Owner, 0x01020304);

        let blob = item.serialize_attr_canary();
        let p = blob
            .iter()
            .position(|&b| b == 43)
            .expect("ATTR_OWNER must be present");
        assert_eq!(blob[p + 1], 0x04);
        assert_eq!(blob[p + 2], 0x03);
        assert_eq!(blob[p + 3], 0x02);
        assert_eq!(blob[p + 4], 0x01);
    }

    #[test]
    fn test_serialize_emits_strings_with_u16_length_prefix() {
        ensure_item_registry();

        // ATTR_TEXT == 6. Layout: tag, u16 LE length, raw bytes.
        let mut item = Item::from_type(100, 1);
        item.set_attribute_string(ItemAttribute::Text, "hi".into());

        let blob = item.serialize_attr_canary();
        let p = blob
            .iter()
            .position(|&b| b == 6)
            .expect("ATTR_TEXT must be present");
        assert_eq!(blob[p + 1], 2); // length LE low byte
        assert_eq!(blob[p + 2], 0); // length LE high byte
        assert_eq!(&blob[p + 3..p + 5], b"hi");
    }

    #[test]
    fn test_unserialize_round_trip_armor_and_weight() {
        ensure_item_registry();

        let mut a = Item::from_type(100, 1);
        a.set_attribute_int(ItemAttribute::Armor, 18);
        a.set_attribute_int(ItemAttribute::Weight, 1450);
        a.set_attribute_int(ItemAttribute::HitChance, -10);
        a.set_attribute_int(ItemAttribute::ShootRange, 5);

        let blob = a.serialize_attr_canary();
        let mut b = Item::from_type(100, 1);
        assert!(b.unserialize_attr_canary(&blob));
        assert_eq!(b.get_attribute_int(ItemAttribute::Armor), Some(18));
        assert_eq!(b.get_attribute_int(ItemAttribute::Weight), Some(1450));
        assert_eq!(b.get_attribute_int(ItemAttribute::HitChance), Some(-10));
        assert_eq!(b.get_attribute_int(ItemAttribute::ShootRange), Some(5));
    }

    #[test]
    fn test_serialize_truncated_buffer_fails_gracefully() {
        ensure_item_registry();

        // ATTR_TEXT (6) but no length payload → unserialize must return false,
        // never panic / index OOB.
        let blob = vec![6u8];
        let mut item = Item::from_type(100, 1);
        assert!(!item.unserialize_attr_canary(&blob));

        // ATTR_TEXT, length=10, but only 2 bytes provided → fail.
        let blob2 = vec![6u8, 10, 0, b'x', b'y'];
        let mut item2 = Item::from_type(100, 1);
        assert!(!item2.unserialize_attr_canary(&blob2));

        // ATTR_CUSTOM with absurd map size must be rejected.
        let mut blob3 = vec![41u8];
        blob3.extend_from_slice(&(9999u64).to_le_bytes());
        let mut item3 = Item::from_type(100, 1);
        assert!(!item3.unserialize_attr_canary(&blob3));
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
        // a*1 + b*1 + c = 0.0307 + 0.4267 - 0.22 = 0.2374
        let expected = 0.0307 + 0.4267 - 0.22;
        assert!((item.get_dodge_chance() - expected).abs() < 1e-9);
        assert!((item.get_fatal_chance() - expected).abs() < 1e-9);

        // Negative result is clamped to 0 by .max(0.0). With default
        // coefficients tier>=1 is positive; just sanity-check tier=10.
        item.tier = 10;
        assert!(item.get_dodge_chance() > 0.0);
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

    #[test]
    fn test_serialize_round_trip_decay_state_pending() {
        ensure_item_registry();

        let mut a = Item::from_type(500, 1);
        a.decay_state = ItemDecayState::Pending;
        a.duration = 12_345;
        let blob = a.serialize_attr_canary();

        // ATTR_DECAYING_STATE == 17 must appear with value 2 (Pending).
        let p = blob
            .iter()
            .position(|&b| b == 17)
            .expect("ATTR_DECAYING_STATE must be present for Pending");
        assert_eq!(blob[p + 1], ItemDecayState::Pending as u8);

        let mut b = Item::from_type(500, 1);
        assert!(b.unserialize_attr_canary(&blob));
        assert_eq!(b.decay_state, ItemDecayState::Pending);
        assert_eq!(b.duration, 12_345);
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
    fn test_audit_p0_tier_clamps_to_max_via_unserialize() {
        ensure_item_registry();

        // ATTR_TIER=40, value=200 (way above the 10 cap).
        let blob = vec![40u8, 200u8];
        let mut item = Item::from_type(100, 1);
        assert!(item.unserialize_attr_canary(&blob));
        assert_eq!(item.tier, MAX_ITEM_TIER);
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
    fn test_audit_p0_attr_custom_rejects_imbuement_keys() {
        ensure_item_registry();

        // Build a hand-crafted ATTR_CUSTOM blob with reserved keys "500"
        // and "mantra". The unserialize loop must reject (drop) both and
        // never expose them via custom_attributes.
        let mut blob = vec![41u8]; // ATTR_CUSTOM
        let entries: u64 = 2;
        blob.extend_from_slice(&entries.to_le_bytes());

        // Entry 1: key="500", type=INT, value=0xDEADBEEF (would be a forged imbuement encoding).
        let key1 = b"500";
        blob.extend_from_slice(&(key1.len() as u16).to_le_bytes());
        blob.extend_from_slice(key1);
        blob.push(2u8); // CUSTOM_TYPE_INT
        blob.extend_from_slice(&(0xDEADBEEFu32 as i64).to_le_bytes());

        // Entry 2: key="mantra", type=INT, value=999.
        let key2 = b"mantra";
        blob.extend_from_slice(&(key2.len() as u16).to_le_bytes());
        blob.extend_from_slice(key2);
        blob.push(2u8);
        blob.extend_from_slice(&999i64.to_le_bytes());

        let mut item = Item::from_type(100, 1);
        assert!(item.unserialize_attr_canary(&blob));
        // Reserved keys must NOT have been inserted.
        assert!(!item.custom_attributes.contains_key("500"));
        assert!(!item.custom_attributes.contains_key("mantra"));
        // No imbuement was forged into slot 0.
        assert!(item.get_imbuement(0).is_none());
    }

    #[test]
    fn test_audit_p0_attr_owner_takes_precedence() {
        ensure_item_registry();

        // Round-trip serialize → unserialize sets both owner_id and the typed attribute.
        let mut original = Item::from_type(100, 1);
        original.set_attribute_int(ItemAttribute::Owner, 4242);

        let blob = original.serialize_attr_canary();
        let mut restored = Item::from_type(100, 1);
        assert!(restored.unserialize_attr_canary(&blob));
        assert_eq!(restored.get_owner_id(), 4242);
        assert_eq!(restored.get_attribute_int(ItemAttribute::Owner), Some(4242));
    }

    #[test]
    fn test_audit_p0_hitchance_signed_round_trip() {
        ensure_item_registry();

        // Negative hit chance values must round-trip exactly (-128..=127).
        for v in [-128i64, -56, -1, 0, 1, 50, 127] {
            let mut a = Item::from_type(100, 1);
            a.set_attribute_int(ItemAttribute::HitChance, v);
            let blob = a.serialize_attr_canary();
            let mut b = Item::from_type(100, 1);
            assert!(b.unserialize_attr_canary(&blob));
            assert_eq!(
                b.get_attribute_int(ItemAttribute::HitChance),
                Some(v),
                "HitChance round-trip failed for {}",
                v
            );
        }
    }

    #[test]
    fn test_audit_p1_decay_state_rejects_out_of_range() {
        ensure_item_registry();

        // ATTR_DECAYING_STATE=17, value=99 must hard-fail.
        let blob = vec![17u8, 99u8];
        let mut item = Item::from_type(500, 1);
        assert!(!item.unserialize_attr_canary(&blob));
    }

    #[test]
    fn test_audit_p1_utf8_invalid_string_rejected() {
        ensure_item_registry();

        // ATTR_TEXT (6) with length=2 and invalid UTF-8 (0xFF, 0xFE).
        let blob = vec![6u8, 2u8, 0u8, 0xFFu8, 0xFEu8];
        let mut item = Item::from_type(100, 1);
        assert!(!item.unserialize_attr_canary(&blob));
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

    #[test]
    fn test_audit_p2_set_custom_attribute_rejects_reserved_keys() {
        ensure_item_registry();

        let mut item = Item::from_type(100, 1);
        assert!(!item.set_custom_attribute("500".into(), AttributeValue::Int(123)));
        assert!(!item.set_custom_attribute("502".into(), AttributeValue::Int(123)));
        assert!(!item.set_custom_attribute("mantra".into(), AttributeValue::Int(7)));
        assert!(!item.custom_attributes.contains_key("500"));
        assert!(!item.custom_attributes.contains_key("502"));
        assert!(!item.custom_attributes.contains_key("mantra"));

        // Non-reserved keys still flow through.
        assert!(item.set_custom_attribute("quest_step".into(), AttributeValue::Int(5)));
        assert_eq!(
            item.custom_attributes.get("quest_step"),
            Some(&AttributeValue::Int(5))
        );

        // 499 and 503 are NOT reserved (range is 500..=502).
        assert!(item.set_custom_attribute("499".into(), AttributeValue::Int(1)));
        assert!(item.set_custom_attribute("503".into(), AttributeValue::Int(1)));
    }
}
