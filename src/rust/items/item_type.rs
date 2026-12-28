//! Item type definitions (loaded from items.xml / appearances).
//!
//! Stored in OnceLock after startup loading.
//! Maps to C++ `src/items/items.hpp` Items/ItemType classes.

use crate::enums::item::ObjectCategory;
use crate::io::appearances::{get_appearance_flags, AppearanceItemFlags};
use crate::items::abilities::Abilities;
use crate::utils::definitions::ItemTypeId;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Global item type registry (loaded once at startup from items.xml/appearances).
pub static ITEM_TYPES: OnceLock<HashMap<ItemTypeId, ItemType>> = OnceLock::new();

/// Global ladder item IDs (populated from items.xml `type="ladder"`).
/// C++ equivalent: `Item::items.getLadders()` / `Items::addLadderId(id)`.
pub static LADDER_IDS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// Global door item IDs (populated from items.xml `type="door"`).
pub static DOOR_IDS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// Register an item ID as a ladder (called from items.xml parser).
pub fn register_ladder_id(id: u16) {
    if let Ok(mut ladders) = LADDER_IDS.lock() {
        if !ladders.contains(&id) {
            ladders.push(id);
        }
    }
}

/// Register an item ID as a door (called from items.xml parser).
pub fn register_door_id(id: u16) {
    if let Ok(mut doors) = DOOR_IDS.lock() {
        if !doors.contains(&id) {
            doors.push(id);
        }
    }
}

/// Check if an item ID is a ladder.
pub fn is_ladder(id: u16) -> bool {
    LADDER_IDS.lock().map(|l| l.contains(&id)).unwrap_or(false)
}

/// Returns a copy of all registered ladder IDs.
pub fn get_ladder_ids() -> Vec<u16> {
    LADDER_IDS.lock().map(|l| l.clone()).unwrap_or_default()
}

/// Returns a copy of all registered door IDs.
#[allow(dead_code)]
pub fn get_door_ids() -> Vec<u16> {
    DOOR_IDS.lock().map(|d| d.clone()).unwrap_or_default()
}


/// Item type flags.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemFlags {
    pub stackable: bool,
    pub useable: bool,
    pub moveable: bool,
    pub pickupable: bool,
    pub rotatable: bool,
    pub hangable: bool,
    pub readable: bool,
    pub writable: bool,
    pub container: bool,
    pub splash: bool,
    pub fluid: bool,
    pub door: bool,
    pub bed: bool,
    pub depot: bool,
    pub teleport: bool,
    pub trashholder: bool,
    pub show_count: bool,
    pub block_solid: bool,
    pub block_projectile: bool,
    pub block_path: bool,
    pub has_height: bool,
    pub floor_change: FloorChange,
    pub wrapable: bool,
    /// `weaponType="spellbook"`: a shield slot item that is not a real shield.
    pub spellbook: bool,
}

/// Direção de mudança de andar (floorchange).
///
/// Mapeia C++ `TILESTATE_FLOORCHANGE_*` (items_definitions.hpp:435-441).
/// `SouthAlt`/`EastAlt` são variantes "alt" para escadas em diagonal:
///   - Em UP (`Tile::queryDestination` linha 969-975): dy/dx += 2 (em vez de 1)
///   - Em DOWN (linha 909/914/928/936): consultadas em tiles ADJACENTES da
///     destino (southDown/eastDown) ou na propria dest (com offset -2)
///
/// 7+ items em `data/items/items.xml` usam `floorchange="southalt"` ou
/// `"eastalt"`. ANTES dessas variantes existirem no enum, eram parseadas
/// como `FloorChange::Up` (fallback), causando teleports para posicao errada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FloorChange {
    #[default]
    None,
    Down,     // buraco/rampa para baixo (z+1)
    North,    // escada sobe ao norte (z-1, y-1)
    South,    // escada sobe ao sul (z-1, y+1)
    East,     // escada sobe ao leste (z-1, x+1)
    West,     // escada sobe ao oeste (z-1, x-1)
    Up,       // escada genérica para cima (z-1)
    SouthAlt, // sobe ao sul, dy+=2 (escadas duplas/diagonais)
    EastAlt,  // sobe ao leste, dx+=2
}

/// Item type definition (static data loaded from items.xml).
#[derive(Debug, Clone)]
pub struct ItemType {
    pub id: ItemTypeId,
    pub client_id: u16,
    pub name: String,
    pub article: String,
    pub plural: String,
    pub description: String,

    // Attributes
    pub weight: u32, // in 1/100 oz
    pub attack: i16,
    pub defense: i16,
    pub extra_defense: i16,
    pub armor: i16,
    pub hit_chance: i8,
    /// `meleeAttackEffect` as the weapon type of the swing (0 = by weapon).
    pub melee_swing: u8,
    pub shoot_range: u8,
    pub speed: i16,
    pub slot_position: u32,
    pub weapon_type: u8,
    pub ammo_type: u8,
    pub max_items: u16, // For containers

    // Light
    pub light_level: u8,
    pub light_color: u8,

    // Decay
    pub decay_to: i32,
    pub decay_time: u32,
    pub show_duration: bool,

    // Classification
    pub category: ObjectCategory,
    /// `ItemTypes_t` given by `items.xml`, 0 when it does not say. See [`Self::kind`].
    pub xml_kind: u8,

    // Flags
    pub flags: ItemFlags,

    // Charges
    pub charges: u16,

    // Transform (portas, alavancas, etc)
    pub transform_to: u16, // item ID quando usado (0 = sem transformação)

    // Equipment abilities (bonuses conferred when equipped)
    pub abilities: Option<Box<Abilities>>,

    // Classification
    pub imbuement_slots: u8,

    // Required level/vocation
    pub min_req_level: u16,
    pub min_req_magic_level: u16,

    // Market
    pub ware_id: u16,

    // ── P0 fields ──
    /// Corpse race type: 0=none, 1=venom, 2=blood, 3=undead, 4=fire, 5=energy.
    /// Used by monster push system to skip corpses.
    pub corpse_type: u8,

    // ── P1 fields ──
    /// Item ID after rotation (e.g. turning furniture). 0 = not rotatable.
    pub rotate_to: u16,
    /// Item transforms to this ID when equipped. 0 = no transform.
    pub transform_equip_to: u16,
    /// Item transforms to this ID when unequipped. 0 = no transform.
    pub transform_deequip_to: u16,
    /// Item transforms to this ID when destroyed. 0 = just disappears.
    pub destroy_to: u16,
    /// Target item ID for wrapping (C++ wrapableTo, typically DECORATION_KIT=26054).
    pub wrapable_to: i32,
    /// NPC buy price (how much NPC pays to buy this from player).
    pub buy_price: u32,
    /// NPC sell price (how much player pays to buy this from NPC).
    pub sell_price: u32,
    /// Rune spell name (e.g. "adori vita vis" for Sudden Death Rune).
    pub rune_spell_name: String,
    /// Rune required magic level.
    pub rune_magic_level: i32,
    /// Rune required player level.
    pub rune_level: i32,
    /// Forge upgrade classification tier (1-4). 0 = not upgradeable.
    pub upgrade_classification: u8,
    /// Item group classification (C++ ItemGroup_t).
    pub group: u8,
    /// Combat type for magic fields/runes.
    pub combat_type: u8,
    /// Max stack size (default 100).
    pub stack_size: u8,
    /// Item is a vertical wall piece (for hangable support check).
    pub is_vertical: bool,
    /// Item is a horizontal wall piece.
    pub is_horizontal: bool,
}

impl Default for ItemType {
    fn default() -> Self {
        Self {
            id: 0,
            client_id: 0,
            name: String::new(),
            article: String::new(),
            plural: String::new(),
            description: String::new(),
            weight: 0,
            attack: 0,
            defense: 0,
            extra_defense: 0,
            armor: 0,
            hit_chance: 0,
            melee_swing: 0,
            shoot_range: 0,
            speed: 0,
            slot_position: 0,
            weapon_type: 0,
            ammo_type: 0,
            max_items: 0,
            light_level: 0,
            light_color: 0,
            decay_to: -1,
            decay_time: 0,
            show_duration: false,
            category: ObjectCategory::None,
            xml_kind: 0,
            flags: ItemFlags::default(),
            charges: 0,
            transform_to: 0,
            abilities: None,
            imbuement_slots: 0,
            min_req_level: 0,
            min_req_magic_level: 0,
            ware_id: 0,
            corpse_type: 0,
            rotate_to: 0,
            transform_equip_to: 0,
            transform_deequip_to: 0,
            destroy_to: 0,
            wrapable_to: 0,
            buy_price: 0,
            sell_price: 0,
            rune_spell_name: String::new(),
            rune_magic_level: 0,
            rune_level: 0,
            upgrade_classification: 0,
            group: 0,
            combat_type: 0,
            stack_size: 100,
            is_vertical: false,
            is_horizontal: false,
        }
    }
}

impl ItemType {
    pub fn new(id: ItemTypeId) -> Self {
        Self {
            id,
            ..Default::default()
        }
    }

    pub fn appearance_flags(&self) -> AppearanceItemFlags {
        get_appearance_flags(self.id).copied().unwrap_or_default()
    }

    pub fn is_stackable(&self) -> bool {
        self.flags.stackable || self.appearance_flags().stackable
    }

    pub fn is_container(&self) -> bool {
        self.flags.container || self.appearance_flags().container
    }

    pub fn is_fluid(&self) -> bool {
        self.flags.fluid
            || self.flags.splash
            || self.appearance_flags().fluid_container
            || self.appearance_flags().splash
    }

    /// Splash — a spilled liquid pool (C++ `ItemType::isSplash`,
    /// `group == ITEM_GROUP_SPLASH`). Splash items carry a subtype byte
    /// (fluid type) in OTBM/DB blobs just like fluid containers, so they
    /// must be serialized under `ATTR_COUNT`.
    pub fn is_splash(&self) -> bool {
        self.flags.splash || self.appearance_flags().splash
    }

    /// Fluid container — an item that holds a liquid (vials, wells).
    /// Splash (pool on the ground) is different from a fluid container.
    pub fn is_fluid_container(&self) -> bool {
        self.flags.fluid || self.appearance_flags().fluid_container
    }

    pub fn is_upgradeable(&self) -> bool {
        self.appearance_flags().upgradeable
    }

    pub fn max_stack_size(&self) -> u16 {
        if self.is_stackable() {
            100
        } else {
            1
        }
    }

    pub fn effective_container_size(&self) -> u16 {
        self.max_items.max(1)
    }

    pub fn is_wrapable(&self) -> bool {
        self.flags.wrapable || self.appearance_flags().wrapable
    }

    pub fn has_decay(&self) -> bool {
        self.decay_time > 0 || self.decay_to > 0
    }

    pub fn decay_target(&self) -> Option<u16> {
        (self.decay_to > 0).then_some(self.decay_to as u16)
    }

    pub fn uses_charges(&self) -> bool {
        self.charges > 0 || self.appearance_flags().wearout
    }

    // ════════════════════════════════════════════════════════════════════════
    // P1 — Type classification checks (C++ ItemType::isXxx)
    // ════════════════════════════════════════════════════════════════════════

    /// Slot position bitmask constants (C++ SLOTP_*).
    pub const SLOTP_HEAD: u32 = 1 << 0;
    pub const SLOTP_NECKLACE: u32 = 1 << 1;
    pub const SLOTP_BACKPACK: u32 = 1 << 2;
    pub const SLOTP_ARMOR: u32 = 1 << 3;
    pub const SLOTP_RIGHT: u32 = 1 << 4;
    pub const SLOTP_LEFT: u32 = 1 << 5;
    pub const SLOTP_LEGS: u32 = 1 << 6;
    pub const SLOTP_FEET: u32 = 1 << 7;
    pub const SLOTP_RING: u32 = 1 << 8;
    pub const SLOTP_AMMO: u32 = 1 << 9;
    pub const SLOTP_TWO_HAND: u32 = Self::SLOTP_LEFT | Self::SLOTP_RIGHT;

    /// Weapon type constants (C++ WeaponType_t).
    pub const WEAPON_NONE: u8 = 0;
    pub const WEAPON_SWORD: u8 = 1;
    pub const WEAPON_CLUB: u8 = 2;
    pub const WEAPON_AXE: u8 = 3;
    pub const WEAPON_SHIELD: u8 = 4;
    pub const WEAPON_DISTANCE: u8 = 5;
    pub const WEAPON_WAND: u8 = 6;
    pub const WEAPON_AMMO: u8 = 7;

    /// Check if this is a weapon (melee, distance, or wand — excludes shield/ammo).
    pub fn is_weapon(&self) -> bool {
        self.weapon_type != Self::WEAPON_NONE
            && self.weapon_type != Self::WEAPON_SHIELD
            && self.weapon_type != Self::WEAPON_AMMO
    }

    /// Check if this is body armor (SLOTP_ARMOR).
    pub fn is_armor(&self) -> bool {
        self.slot_position & Self::SLOTP_ARMOR != 0
    }

    /// Check if this is a helmet (SLOTP_HEAD).
    pub fn is_helmet(&self) -> bool {
        self.slot_position & Self::SLOTP_HEAD != 0
    }

    /// Check if these are legs (SLOTP_LEGS).
    pub fn is_legs(&self) -> bool {
        self.slot_position & Self::SLOTP_LEGS != 0
    }

    /// Check if these are boots (SLOTP_FEET).
    pub fn is_boots(&self) -> bool {
        self.slot_position & Self::SLOTP_FEET != 0
    }

    /// Check if this is a ranged weapon (WEAPON_DISTANCE).
    pub fn is_ranged(&self) -> bool {
        self.weapon_type == Self::WEAPON_DISTANCE
    }

    /// Shield that is not a spellbook (C++ `hasRealShield` uses this split).
    pub fn is_real_shield(&self) -> bool {
        self.is_shield() && !self.flags.spellbook
    }

    /// Check if this is a shield (C++ types spellbooks as shields too).
    pub fn is_shield(&self) -> bool {
        self.weapon_type == Self::WEAPON_SHIELD
    }

    /// Check if this is a wand/rod.
    pub fn is_wand(&self) -> bool {
        self.weapon_type == Self::WEAPON_WAND
    }

    /// Check if this is a ring (SLOTP_RING).
    pub fn is_ring(&self) -> bool {
        self.slot_position & Self::SLOTP_RING != 0
    }

    /// Check if this is an amulet/necklace (SLOTP_NECKLACE).
    pub fn is_amulet(&self) -> bool {
        self.slot_position & Self::SLOTP_NECKLACE != 0
    }

    /// Check if this is ammo (WEAPON_AMMO).
    pub fn is_ammo(&self) -> bool {
        self.weapon_type == Self::WEAPON_AMMO
    }

    /// Check if this is a rune (has rune_spell_name set).
    /// C++ `ItemType::type`, one of the `ITEM_TYPE_*` of the scripts.
    pub fn kind(&self) -> u8 {
        match self.xml_kind {
            0 => self.appearance_flags().kind,
            kind => kind,
        }
    }

    pub fn is_rune(&self) -> bool {
        !self.rune_spell_name.is_empty()
    }

    /// Check if this is a two-handed weapon.
    pub fn is_two_handed(&self) -> bool {
        self.slot_position & Self::SLOTP_TWO_HAND == Self::SLOTP_TWO_HAND
    }

    /// Check if this is a quiver (container in ammo slot).
    pub fn is_quiver(&self) -> bool {
        self.flags.container && self.slot_position & Self::SLOTP_AMMO != 0
    }

    /// Check if this is a door item.
    pub fn is_door(&self) -> bool {
        self.flags.door
    }

    /// Check if this is a magic field.
    pub fn is_magic_field(&self) -> bool {
        self.flags.teleport // magic fields use teleport flag in some implementations
            || self.combat_type > 0
    }

    /// Check if this is a bed.
    pub fn is_bed(&self) -> bool {
        self.flags.bed
    }

    /// Validate that this item type can be equipped in the given inventory slot.
    ///
    /// `slot_position` is a BITMASK (C++ SLOTP_* flags). Each client slot
    /// (CONST_SLOT_HEAD..=CONST_SLOT_AMMO = 1..=10) maps to one bit of the mask.
    /// The item is valid for a slot iff that slot's bit is set.
    ///
    /// Mapping matches C++ `Item::getSlotType`/`Player::__queryAdd` in
    /// `items/functions/item/item_parse.cpp` and `creatures/players/player.cpp`.
    pub fn matches_inventory_slot(&self, slot: u8) -> bool {
        let required = match slot {
            1 => Self::SLOTP_HEAD,
            2 => Self::SLOTP_NECKLACE,
            3 => Self::SLOTP_BACKPACK,
            4 => Self::SLOTP_ARMOR,
            5 => Self::SLOTP_RIGHT,
            6 => Self::SLOTP_LEFT,
            7 => Self::SLOTP_LEGS,
            8 => Self::SLOTP_FEET,
            9 => Self::SLOTP_RING,
            10 => Self::SLOTP_AMMO,
            _ => return false,
        };
        self.slot_position & required != 0
    }
}

/// Get an item type by ID.
pub fn get_item_type(id: ItemTypeId) -> Option<&'static ItemType> {
    ITEM_TYPES.get()?.get(&id)
}

/// Get item ID by name (case-insensitive search).
pub fn get_item_id_by_name(name: &str) -> Option<u16> {
    let lower = name.to_lowercase();
    ITEM_TYPES
        .get()?
        .values()
        .find(|it| it.name.to_lowercase() == lower)
        .map(|it| it.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sessao 35b — unit tests for ItemType + global lookup tables.
    //
    // ITEM_TYPES is a process-global OnceLock; the test file in `item.rs`
    // already initializes it with ids {100, 3031, 1988, 266, 500, 501}.
    // To keep these tests independent of test execution order, we use
    // helpers that don't rely on the registry, plus the LADDER/DOOR
    // mutex-backed registries which CAN be exercised directly.

    #[test]
    fn test_register_ladder_id_is_idempotent() {
        // Use a unique id far from production seed values to avoid
        // contaminating other tests that read get_ladder_ids().
        let probe = 0xFE10u16;
        register_ladder_id(probe);
        register_ladder_id(probe);
        register_ladder_id(probe);

        let ids = get_ladder_ids();
        let occurrences = ids.iter().filter(|&&id| id == probe).count();
        assert_eq!(occurrences, 1, "register_ladder_id must dedupe");
        assert!(is_ladder(probe));
    }

    #[test]
    fn test_register_door_id_distinct_from_ladder() {
        let probe = 0xFE20u16;
        register_door_id(probe);

        let doors = get_door_ids();
        assert!(doors.contains(&probe));
        // Same id must NOT appear in ladder registry — they're separate.
        assert!(!is_ladder(probe));
    }

    #[test]
    fn test_is_ladder_for_unregistered_returns_false() {
        // 0xFFFF is reserved-sentinel-ish and must never be registered.
        assert!(!is_ladder(0xFFFF));
    }

    #[test]
    fn test_itemtype_default_decay_to_minus_one() {
        // C++ default for decay_to is -1 (no target) — this is a contract
        // because `decay_target()` filters out -1 / non-positive values.
        let it = ItemType::new(99);
        assert_eq!(it.decay_to, -1);
        assert!(!it.has_decay());
        assert_eq!(it.decay_target(), None);
    }

    #[test]
    fn test_itemtype_has_decay_and_target() {
        let mut it = ItemType::new(500);
        it.decay_time = 60;
        it.decay_to = 501;
        assert!(it.has_decay());
        assert_eq!(it.decay_target(), Some(501));

        // Terminal item (decays to nothing): C++ uses 0 → no target.
        it.decay_to = 0;
        // has_decay still true (decay_time>0), but no target.
        assert!(it.has_decay());
        assert_eq!(it.decay_target(), None);
    }

    #[test]
    fn test_max_stack_size_depends_on_stackable() {
        let mut it = ItemType::new(7);
        assert_eq!(it.max_stack_size(), 1);
        it.flags.stackable = true;
        assert_eq!(it.max_stack_size(), 100);
    }

    #[test]
    fn test_effective_container_size_min_one() {
        // A container with max_items=0 must still report capacity 1
        // (matches Container::new clamping max_size to >=1).
        let mut it = ItemType::new(8);
        it.max_items = 0;
        assert_eq!(it.effective_container_size(), 1);

        it.max_items = 36;
        assert_eq!(it.effective_container_size(), 36);
    }

    #[test]
    fn test_uses_charges() {
        let mut it = ItemType::new(9);
        assert!(!it.uses_charges());
        it.charges = 10;
        assert!(it.uses_charges());
    }

    #[test]
    fn test_slot_position_bitmask_classification() {
        // Each helper checks one slot bit independently. Two items in the
        // same slot bit must both classify; an unrelated bit must not.
        let mut helmet = ItemType::new(10);
        helmet.slot_position = ItemType::SLOTP_HEAD;
        assert!(helmet.is_helmet());
        assert!(!helmet.is_armor());
        assert!(!helmet.is_legs());

        let mut armor = ItemType::new(11);
        armor.slot_position = ItemType::SLOTP_ARMOR;
        assert!(armor.is_armor());
        assert!(!armor.is_helmet());

        let mut ring = ItemType::new(12);
        ring.slot_position = ItemType::SLOTP_RING;
        assert!(ring.is_ring());
        assert!(!ring.is_amulet());

        let mut amulet = ItemType::new(13);
        amulet.slot_position = ItemType::SLOTP_NECKLACE;
        assert!(amulet.is_amulet());
        assert!(!amulet.is_ring());

        let mut boots = ItemType::new(14);
        boots.slot_position = ItemType::SLOTP_FEET;
        assert!(boots.is_boots());

        let mut legs = ItemType::new(15);
        legs.slot_position = ItemType::SLOTP_LEGS;
        assert!(legs.is_legs());
    }

    #[test]
    fn test_two_handed_requires_both_hand_bits() {
        let mut weapon = ItemType::new(16);
        weapon.slot_position = ItemType::SLOTP_LEFT;
        assert!(!weapon.is_two_handed());

        weapon.slot_position = ItemType::SLOTP_TWO_HAND;
        assert!(weapon.is_two_handed());

        // Setting only RIGHT must NOT classify as two-handed.
        weapon.slot_position = ItemType::SLOTP_RIGHT;
        assert!(!weapon.is_two_handed());
    }

    #[test]
    fn test_is_weapon_excludes_shield_and_ammo() {
        let mut sword = ItemType::new(17);
        sword.weapon_type = ItemType::WEAPON_SWORD;
        assert!(sword.is_weapon());
        assert!(!sword.is_shield());

        let mut shield = ItemType::new(18);
        shield.weapon_type = ItemType::WEAPON_SHIELD;
        assert!(!shield.is_weapon());
        assert!(shield.is_shield());

        let mut ammo = ItemType::new(19);
        ammo.weapon_type = ItemType::WEAPON_AMMO;
        assert!(!ammo.is_weapon());
        assert!(ammo.is_ammo());

        let mut wand = ItemType::new(20);
        wand.weapon_type = ItemType::WEAPON_WAND;
        assert!(wand.is_weapon());
        assert!(wand.is_wand());

        let none = ItemType::new(21);
        assert!(!none.is_weapon());
    }

    #[test]
    fn test_is_quiver_requires_container_and_ammo_slot() {
        let mut q = ItemType::new(22);
        q.flags.container = true;
        // Without ammo slot, not a quiver.
        assert!(!q.is_quiver());
        q.slot_position = ItemType::SLOTP_AMMO;
        assert!(q.is_quiver());

        // Container+ring is NOT a quiver (wrong slot bit).
        let mut not_q = ItemType::new(23);
        not_q.flags.container = true;
        not_q.slot_position = ItemType::SLOTP_RING;
        assert!(!not_q.is_quiver());
    }

    #[test]
    fn test_matches_inventory_slot_mapping() {
        // Validate the 1..=10 client-slot → SLOTP_* mapping.
        let mut it = ItemType::new(24);
        it.slot_position = ItemType::SLOTP_HEAD;
        assert!(it.matches_inventory_slot(1));
        assert!(!it.matches_inventory_slot(2));
        assert!(!it.matches_inventory_slot(0)); // reserved
        assert!(!it.matches_inventory_slot(11)); // out of range

        it.slot_position = ItemType::SLOTP_AMMO;
        assert!(it.matches_inventory_slot(10));

        // Multi-slot item: head + ring → matches both 1 and 9.
        it.slot_position = ItemType::SLOTP_HEAD | ItemType::SLOTP_RING;
        assert!(it.matches_inventory_slot(1));
        assert!(it.matches_inventory_slot(9));
        assert!(!it.matches_inventory_slot(2));
    }

    #[test]
    fn test_is_rune_via_spell_name_presence() {
        let mut r = ItemType::new(25);
        assert!(!r.is_rune());
        r.rune_spell_name = "adori vita vis".into();
        assert!(r.is_rune());
    }

    #[test]
    fn test_get_item_type_unknown_returns_none() {
        // After other test files have initialized ITEM_TYPES, asking for
        // an obviously-unregistered id must return None (not panic).
        // Range 0xFFE0..0xFFFE is reserved by these tests as "never present".
        assert!(get_item_type(0xFFE0).is_none());
        assert!(get_item_type(0xFFE1).is_none());
    }

    // ─── Fase 9n — additional coverage ───

    #[test]
    fn test_floor_change_default_is_none() {
        let f = FloorChange::default();
        assert_eq!(f, FloorChange::None);
    }

    #[test]
    fn test_floor_change_variants_distinct() {
        let variants = [
            FloorChange::None,
            FloorChange::Down,
            FloorChange::North,
            FloorChange::South,
            FloorChange::East,
            FloorChange::West,
            FloorChange::Up,
        ];
        // All distinct by Eq.
        for (i, a) in variants.iter().enumerate() {
            for (j, b) in variants.iter().enumerate() {
                if i == j {
                    assert_eq!(a, b);
                } else {
                    assert_ne!(a, b);
                }
            }
        }
    }

    #[test]
    fn test_register_ladder_id_multiple_distinct() {
        register_ladder_id(0xFE30);
        register_ladder_id(0xFE31);
        register_ladder_id(0xFE32);
        let ids = get_ladder_ids();
        assert!(ids.contains(&0xFE30));
        assert!(ids.contains(&0xFE31));
        assert!(ids.contains(&0xFE32));
    }

    #[test]
    fn test_register_door_id_idempotent() {
        let probe = 0xFE40u16;
        register_door_id(probe);
        register_door_id(probe);
        register_door_id(probe);
        let doors = get_door_ids();
        let count = doors.iter().filter(|&&id| id == probe).count();
        assert_eq!(count, 1, "register_door_id must dedupe");
    }

    #[test]
    fn test_get_ladder_ids_returns_snapshot_not_reference() {
        register_ladder_id(0xFE50);
        let snap1 = get_ladder_ids();
        register_ladder_id(0xFE51);
        let snap2 = get_ladder_ids();
        // Snap1 should still NOT contain 0xFE51 (it's a snapshot).
        assert!(!snap1.contains(&0xFE51));
        assert!(snap2.contains(&0xFE51));
    }

    #[test]
    fn test_itemtype_default_full_struct() {
        let it = ItemType::default();
        assert_eq!(it.id, 0);
        assert_eq!(it.client_id, 0);
        assert!(it.name.is_empty());
        assert_eq!(it.weight, 0);
        assert_eq!(it.attack, 0);
        assert_eq!(it.defense, 0);
        assert_eq!(it.armor, 0);
        assert_eq!(it.stack_size, 100);
        assert_eq!(it.decay_to, -1);
        assert!(it.abilities.is_none());
        assert!(!it.is_vertical);
        assert!(!it.is_horizontal);
    }

    #[test]
    fn test_itemtype_new_only_sets_id() {
        let it = ItemType::new(42);
        assert_eq!(it.id, 42);
        assert_eq!(it.client_id, 0);
        assert!(it.name.is_empty());
    }

    #[test]
    fn test_is_container_via_flag() {
        let mut it = ItemType::new(100);
        assert!(!it.is_container());
        it.flags.container = true;
        assert!(it.is_container());
    }

    #[test]
    fn test_is_stackable_via_flag() {
        let mut it = ItemType::new(101);
        assert!(!it.is_stackable());
        it.flags.stackable = true;
        assert!(it.is_stackable());
    }

    #[test]
    fn test_is_fluid_via_flag_or_splash() {
        let mut it = ItemType::new(102);
        assert!(!it.is_fluid());
        it.flags.fluid = true;
        assert!(it.is_fluid());
        it.flags.fluid = false;
        it.flags.splash = true;
        assert!(it.is_fluid());
    }

    #[test]
    fn test_is_splash_distinguishes_from_fluid_container() {
        let mut splash = ItemType::new(103);
        splash.flags.splash = true;
        assert!(splash.is_splash());
        assert!(!splash.is_fluid_container());

        let mut vial = ItemType::new(104);
        vial.flags.fluid = true;
        assert!(!vial.is_splash());
        assert!(vial.is_fluid_container());
    }

    #[test]
    fn test_is_wrapable_via_flag() {
        let mut it = ItemType::new(105);
        assert!(!it.is_wrapable());
        it.flags.wrapable = true;
        assert!(it.is_wrapable());
    }

    #[test]
    fn test_has_decay_when_only_decay_to_set() {
        let mut it = ItemType::new(106);
        it.decay_to = 200;
        // Per code: decay_time>0 || decay_to>0 — decay_to alone is enough.
        assert!(it.has_decay());
    }

    #[test]
    fn test_has_decay_decay_to_minus_one_default() {
        let it = ItemType::new(107);
        // decay_to default = -1, decay_time = 0 → no decay.
        assert!(!it.has_decay());
    }

    #[test]
    fn test_decay_target_returns_none_for_zero() {
        let mut it = ItemType::new(108);
        it.decay_to = 0;
        assert_eq!(it.decay_target(), None);
    }

    #[test]
    fn test_decay_target_returns_some_for_positive() {
        let mut it = ItemType::new(109);
        it.decay_to = 12345;
        assert_eq!(it.decay_target(), Some(12345));
    }

    #[test]
    fn test_max_stack_size_when_default() {
        let it = ItemType::new(110);
        assert_eq!(it.max_stack_size(), 1);
    }

    #[test]
    fn test_effective_container_size_high() {
        let mut it = ItemType::new(111);
        it.max_items = 1000;
        assert_eq!(it.effective_container_size(), 1000);
    }

    #[test]
    fn test_uses_charges_zero_default() {
        let it = ItemType::new(112);
        assert!(!it.uses_charges());
    }

    #[test]
    fn test_slot_position_constants_are_distinct_bits() {
        // Each SLOTP_* must be a distinct power-of-two bit (except TWO_HAND).
        let bits = [
            ItemType::SLOTP_HEAD,
            ItemType::SLOTP_NECKLACE,
            ItemType::SLOTP_BACKPACK,
            ItemType::SLOTP_ARMOR,
            ItemType::SLOTP_RIGHT,
            ItemType::SLOTP_LEFT,
            ItemType::SLOTP_LEGS,
            ItemType::SLOTP_FEET,
            ItemType::SLOTP_RING,
            ItemType::SLOTP_AMMO,
        ];
        for b in &bits {
            assert!(b.count_ones() == 1, "bit {b:#x} not single power-of-two");
        }
        // TWO_HAND is OR of LEFT + RIGHT.
        assert_eq!(
            ItemType::SLOTP_TWO_HAND,
            ItemType::SLOTP_LEFT | ItemType::SLOTP_RIGHT
        );
        assert_eq!(ItemType::SLOTP_TWO_HAND.count_ones(), 2);
    }

    #[test]
    fn test_weapon_constants_have_expected_repr() {
        assert_eq!(ItemType::WEAPON_NONE, 0);
        assert_eq!(ItemType::WEAPON_SWORD, 1);
        assert_eq!(ItemType::WEAPON_CLUB, 2);
        assert_eq!(ItemType::WEAPON_AXE, 3);
        assert_eq!(ItemType::WEAPON_SHIELD, 4);
        assert_eq!(ItemType::WEAPON_DISTANCE, 5);
        assert_eq!(ItemType::WEAPON_WAND, 6);
        assert_eq!(ItemType::WEAPON_AMMO, 7);
    }

    #[test]
    fn test_is_weapon_for_each_weapon_type() {
        let mut it = ItemType::new(120);
        for wt in [
            ItemType::WEAPON_SWORD,
            ItemType::WEAPON_CLUB,
            ItemType::WEAPON_AXE,
            ItemType::WEAPON_DISTANCE,
            ItemType::WEAPON_WAND,
        ] {
            it.weapon_type = wt;
            assert!(it.is_weapon(), "weapon_type {} should be a weapon", wt);
        }
        for nw in [
            ItemType::WEAPON_NONE,
            ItemType::WEAPON_SHIELD,
            ItemType::WEAPON_AMMO,
        ] {
            it.weapon_type = nw;
            assert!(!it.is_weapon(), "weapon_type {} must NOT be a weapon", nw);
        }
    }

    #[test]
    fn test_is_ranged_only_for_distance() {
        let mut it = ItemType::new(121);
        for wt in 0..=10u8 {
            it.weapon_type = wt;
            assert_eq!(it.is_ranged(), wt == ItemType::WEAPON_DISTANCE);
        }
    }

    #[test]
    fn test_is_door_via_flag() {
        let mut it = ItemType::new(122);
        assert!(!it.is_door());
        it.flags.door = true;
        assert!(it.is_door());
    }

    #[test]
    fn test_is_bed_via_flag() {
        let mut it = ItemType::new(123);
        assert!(!it.is_bed());
        it.flags.bed = true;
        assert!(it.is_bed());
    }

    #[test]
    fn test_is_magic_field_via_combat_type() {
        let mut it = ItemType::new(124);
        assert!(!it.is_magic_field());
        it.combat_type = 3; // fire
        assert!(it.is_magic_field());
    }

    #[test]
    fn test_is_magic_field_via_teleport_flag() {
        // Surprising: implementation classifies teleport as magic field too.
        let mut it = ItemType::new(125);
        it.flags.teleport = true;
        assert!(it.is_magic_field());
    }

    #[test]
    fn test_matches_inventory_slot_zero_invalid() {
        let mut it = ItemType::new(126);
        it.slot_position = ItemType::SLOTP_HEAD;
        assert!(!it.matches_inventory_slot(0));
    }

    #[test]
    fn test_matches_inventory_slot_out_of_range() {
        let mut it = ItemType::new(127);
        it.slot_position = ItemType::SLOTP_HEAD;
        assert!(!it.matches_inventory_slot(11));
        assert!(!it.matches_inventory_slot(255));
    }

    #[test]
    fn test_matches_inventory_slot_all_one_to_ten() {
        // Set every slot bit and check each maps.
        let mut it = ItemType::new(128);
        it.slot_position = !0u32; // all bits set
        for slot in 1..=10u8 {
            assert!(
                it.matches_inventory_slot(slot),
                "slot {} should match",
                slot
            );
        }
    }

    #[test]
    fn test_matches_inventory_slot_no_bits_set() {
        let it = ItemType::new(129);
        // slot_position default = 0 — never matches any slot.
        for slot in 0..=11u8 {
            assert!(!it.matches_inventory_slot(slot));
        }
    }

    #[test]
    fn test_is_two_handed_requires_both_bits() {
        let mut it = ItemType::new(130);
        // Only LEFT — not two-handed.
        it.slot_position = ItemType::SLOTP_LEFT;
        assert!(!it.is_two_handed());
        // LEFT + RIGHT + extras — still two-handed.
        it.slot_position = ItemType::SLOTP_TWO_HAND | ItemType::SLOTP_AMMO;
        assert!(it.is_two_handed());
    }

    #[test]
    fn test_is_quiver_negative_only_container() {
        let mut it = ItemType::new(131);
        it.flags.container = true;
        // No slot_position bits.
        assert!(!it.is_quiver());
    }

    #[test]
    fn test_is_quiver_negative_only_ammo_slot() {
        let mut it = ItemType::new(132);
        it.slot_position = ItemType::SLOTP_AMMO;
        // No container flag.
        assert!(!it.is_quiver());
    }

    #[test]
    fn test_get_item_id_by_name_no_registry_returns_none() {
        // ITEM_TYPES may not have arbitrary names; an obviously-fake name
        // should return None whether or not registry is initialized.
        assert!(get_item_id_by_name("__nonexistent_item_zzz_xxx__").is_none());
    }

    #[test]
    fn test_clone_itemtype_preserves_fields() {
        let mut it = ItemType::new(140);
        it.name = "foo".into();
        it.weight = 100;
        it.armor = 5;
        it.attack = 10;
        let copy = it.clone();
        assert_eq!(copy.id, 140);
        assert_eq!(copy.name, "foo");
        assert_eq!(copy.weight, 100);
        assert_eq!(copy.armor, 5);
        assert_eq!(copy.attack, 10);
    }

    #[test]
    fn test_itemflags_default_all_false() {
        let f = ItemFlags::default();
        assert!(!f.stackable);
        assert!(!f.useable);
        assert!(!f.moveable);
        assert!(!f.pickupable);
        assert!(!f.rotatable);
        assert!(!f.hangable);
        assert!(!f.readable);
        assert!(!f.writable);
        assert!(!f.container);
        assert!(!f.splash);
        assert!(!f.fluid);
        assert!(!f.door);
        assert!(!f.bed);
        assert!(!f.depot);
        assert!(!f.teleport);
        assert!(!f.trashholder);
        assert!(!f.show_count);
        assert!(!f.block_solid);
        assert!(!f.block_projectile);
        assert!(!f.block_path);
        assert!(!f.has_height);
        assert!(!f.wrapable);
        assert_eq!(f.floor_change, FloorChange::None);
    }

    #[test]
    fn test_itemtype_destroy_to_default_zero() {
        let it = ItemType::new(141);
        assert_eq!(it.destroy_to, 0);
        assert_eq!(it.transform_equip_to, 0);
        assert_eq!(it.transform_deequip_to, 0);
        assert_eq!(it.rotate_to, 0);
    }

    #[test]
    fn test_itemtype_market_fields_default() {
        let it = ItemType::new(142);
        assert_eq!(it.ware_id, 0);
        assert_eq!(it.buy_price, 0);
        assert_eq!(it.sell_price, 0);
    }

    #[test]
    fn test_itemtype_corpse_type_zero_default() {
        let it = ItemType::new(143);
        assert_eq!(it.corpse_type, 0);
    }

    #[test]
    fn test_itemtype_imbuement_slots_default_zero() {
        let it = ItemType::new(144);
        assert_eq!(it.imbuement_slots, 0);
    }

    #[test]
    fn test_itemtype_min_req_levels_default_zero() {
        let it = ItemType::new(145);
        assert_eq!(it.min_req_level, 0);
        assert_eq!(it.min_req_magic_level, 0);
    }

    #[test]
    fn test_itemtype_walls_default_false() {
        let it = ItemType::new(146);
        assert!(!it.is_vertical);
        assert!(!it.is_horizontal);
    }

    #[test]
    fn test_itemtype_rune_fields_default() {
        let it = ItemType::new(147);
        assert_eq!(it.rune_magic_level, 0);
        assert_eq!(it.rune_level, 0);
        assert!(it.rune_spell_name.is_empty());
        assert!(!it.is_rune());
    }

    #[test]
    fn test_itemtype_charges_field() {
        let mut it = ItemType::new(148);
        it.charges = 999;
        assert_eq!(it.charges, 999);
        assert!(it.uses_charges());
    }

    #[test]
    fn test_itemtype_transform_to_assignable() {
        let mut it = ItemType::new(149);
        it.transform_to = 4242;
        assert_eq!(it.transform_to, 4242);
    }

    #[test]
    fn test_itemtype_upgrade_classification_default_zero() {
        let it = ItemType::new(150);
        assert_eq!(it.upgrade_classification, 0);
    }

    #[test]
    fn test_is_armor_helmet_legs_boots_distinct() {
        // Each slot bit triggers exactly one classifier.
        let mut it = ItemType::new(151);
        it.slot_position = ItemType::SLOTP_ARMOR;
        assert!(it.is_armor() && !it.is_helmet() && !it.is_legs() && !it.is_boots());
        it.slot_position = ItemType::SLOTP_HEAD;
        assert!(!it.is_armor() && it.is_helmet() && !it.is_legs() && !it.is_boots());
        it.slot_position = ItemType::SLOTP_LEGS;
        assert!(!it.is_armor() && !it.is_helmet() && it.is_legs() && !it.is_boots());
        it.slot_position = ItemType::SLOTP_FEET;
        assert!(!it.is_armor() && !it.is_helmet() && !it.is_legs() && it.is_boots());
    }

    #[test]
    fn test_is_ring_amulet_via_slot_bits() {
        let mut it = ItemType::new(152);
        it.slot_position = ItemType::SLOTP_RING;
        assert!(it.is_ring());
        assert!(!it.is_amulet());
        it.slot_position = ItemType::SLOTP_NECKLACE;
        assert!(it.is_amulet());
        assert!(!it.is_ring());
    }

    #[test]
    fn test_register_ladder_id_thread_safe_smoke() {
        // Smoke: lock works without panic across many sequential calls.
        for offset in 0..20u16 {
            register_ladder_id(0xFD00 + offset);
        }
        let ids = get_ladder_ids();
        for offset in 0..20u16 {
            assert!(ids.contains(&(0xFD00 + offset)));
        }
    }
}

/// C++ `ItemTypes_t`: the names `items.xml` uses (`type="..."`, without `_`) and
/// the scripts read as `ITEM_TYPE_*`.
pub const ITEM_KINDS: [&str; 44] = [
    "NONE", "ARMOR", "AMULET", "BOOTS", "CONTAINER", "DECORATION", "FOOD", "HELMET", "LEGS",
    "OTHER", "POTION", "RING", "RUNE", "SHIELD", "TOOLS", "VALUABLE", "AMMO", "AXE", "CLUB",
    "DISTANCE", "SWORD", "WAND", "PREMIUMSCROLL", "TIBIACOIN", "CREATUREPRODUCT", "QUIVER",
    "SOULCORES", "FIST", "DEPOT", "MAILBOX", "TRASHHOLDER", "DOOR", "MAGICFIELD", "TELEPORT",
    "BED", "KEY", "SUPPLY", "REWARDCHEST", "CARPET", "RETRIEVE", "GOLD", "UNASSIGNED", "LADDER",
    "DUMMY",
];

/// Kind named by the `type` attribute of `items.xml`.
pub fn kind_by_xml_name(name: &str) -> Option<u8> {
    let name = if name == "soulcore" { "soulcores" } else { name };
    let index = ITEM_KINDS.iter().position(|kind| kind.eq_ignore_ascii_case(name))?;
    Some(index as u8)
}

#[cfg(test)]
mod kind_tests {
    use super::*;

    #[test]
    fn kinds_follow_the_crystal_numbers() {
        for (name, kind) in [
            ("container", 4), ("rune", 12), ("creatureproduct", 24), ("soulcore", 26),
            ("depot", 28), ("magicfield", 32), ("teleport", 33), ("bed", 34), ("dummy", 43),
        ] {
            assert_eq!(kind_by_xml_name(name), Some(kind), "{name}");
        }
        assert_eq!(kind_by_xml_name("podium"), None);
    }

    #[test]
    fn the_xml_kind_wins() {
        let mut item = ItemType::default();
        assert_eq!(item.kind(), 0);
        item.xml_kind = 28;
        assert_eq!(item.kind(), 28);
    }
}
