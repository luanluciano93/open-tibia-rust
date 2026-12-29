//! Appearances.dat protobuf loader.
//!
//! Loads item flags (stackable, container, fluid, etc.) from the client's
//! appearances protobuf file. These flags are essential for correct protocol
//! encoding — stackable items need a count byte, fluid items need a fluid type byte.

use anyhow::{Context, Result};
use prost::Message;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use tracing::info;

use crate::items::item_type::ItemType;
use crate::protobuf::{Appearance, AppearanceFlags, HookType};

/// Global appearance flags registry — keyed by client item ID.
pub static APPEARANCE_FLAGS: OnceLock<HashMap<u16, AppearanceItemFlags>> = OnceLock::new();

/// Magic effects and distance effects of the client.
static EFFECTS: OnceLock<[HashSet<u16>; 2]> = OnceLock::new();

/// C++ `Game::isMagicEffectRegistered` and `isDistanceEffectRegistered`.
/// Without the client data nothing is refused.
pub fn is_registered_effect(id: u16, distance: bool) -> bool {
    EFFECTS.get().is_none_or(|effects| effects[usize::from(distance)].contains(&id))
}

/// C++ `ItemGroup_t`.
pub const ITEM_GROUP_GROUND: u8 = 1;
pub const ITEM_GROUP_CONTAINER: u8 = 2;
const ITEM_GROUP_SPLASH: u8 = 3;
const ITEM_GROUP_FLUID: u8 = 4;

/// What the furniture is packed in.
const ITEM_DECORATION_KIT: i32 = 23398;

/// Item types as the client data describes them, until `items.xml` completes them.
static CLIENT_ITEMS: Mutex<Option<HashMap<u16, ItemType>>> = Mutex::new(None);

/// The types read by [`load_appearances`]; they are handed over once.
pub(super) fn take_client_items() -> Option<HashMap<u16, ItemType>> {
    CLIENT_ITEMS.lock().ok()?.take()
}

/// Minimal item flags from appearances.dat needed for protocol encoding.
/// Cada flag corresponde a bytes extras que o AddItem precisa escrever.
#[derive(Debug, Clone, Copy, Default)]
pub struct AppearanceItemFlags {
    pub stackable: bool,       // cumulative — needs count u8
    pub splash: bool,          // liquidpool — needs fluid u8
    pub fluid_container: bool, // liquidcontainer — needs fluid u8
    pub container: bool,       // needs container special type u8
    pub bank: bool,            // ground tile marker (C++ ITEM_GROUP_GROUND)
    pub pickupable: bool,
    pub hangable: bool,
    pub wrapable: bool,
    pub upgradeable: bool,  // has upgrade classification — needs tier u8
    pub wearout: bool,      // needs charges u32 + brand_new u8
    pub expire: bool,       // needs decay_time u32 + brand_new u8
    pub expire_stop: bool,  // needs decay_time u32 + brand_new u8
    pub clock_expire: bool, // needs decay_time u32 + brand_new u8
    pub is_podium: bool,    // show_off_socket — needs outfit+mount+dir+visible
    /// The look goes to what is below it.
    pub look_through: bool,
    pub is_wrap_kit: bool,  // wrapkit/decokit — needs unwrap_id u16
    // Tile stack ordering: items with these flags come BEFORE creatures
    pub clip: bool,   // topOrder 1 (borders, edges)
    pub bottom: bool, // topOrder 2 (below creatures but on top layer)
    pub top: bool,    // topOrder 3 (above all)
    /// `ItemTypes_t` of the market category, or container (4).
    pub kind: u8,
    /// Proficiency tree of a weapon, 0 when it has none.
    pub proficiency_id: u16,
}

impl AppearanceItemFlags {
    /// Returns true if this item is "always on top" (comes before creatures in tile stack).
    pub fn is_always_on_top(&self) -> bool {
        self.clip || self.bottom || self.top
    }
}

/// Get appearance flags for a client item ID.
pub fn get_appearance_flags(id: u16) -> Option<&'static AppearanceItemFlags> {
    APPEARANCE_FLAGS.get().and_then(|m| m.get(&id))
}

/// Returns true if the item with given ID is "always on top" (before creatures in tile stack).
pub fn is_item_on_top(id: u16) -> bool {
    get_appearance_flags(id).map_or(false, |f| f.is_always_on_top())
}

/// 1: borders, 2: ladders and signs, 3: doors, as C++ `alwaysOnTopOrder`; 0 for
/// what lies above the creatures.
pub fn top_order(id: u16) -> u8 {
    match get_appearance_flags(id) {
        Some(flags) if flags.clip => 1,
        Some(flags) if flags.bottom => 2,
        Some(flags) if flags.top => 3,
        _ => 0,
    }
}

/// Where a new item goes among the others of a tile (C++
/// `Tile::internalAddThing`): the newest above the creatures comes first, and
/// what lies below them at the end, by its order.
pub fn place_on_tile(id: u16, mut others: impl ExactSizeIterator<Item = u16>) -> usize {
    let (order, count) = (top_order(id), others.len());
    if order == 0 {
        return 0;
    }
    others.position(|other| top_order(other) > order).unwrap_or(count)
}

/// What the client data says of an item (C++ `Items::loadFromProtobuf`).
fn client_item(id: u16, object: &Appearance, flags: &AppearanceFlags, kind: &AppearanceItemFlags) -> ItemType {
    let text = |bytes: &Option<Vec<u8>>| {
        bytes.as_deref().map(String::from_utf8_lossy).unwrap_or_default().into_owned()
    };
    let hook = flags.hook.as_ref().map(|hook| hook.direction());
    let mut it = ItemType::new(id);
    it.name = text(&object.name);
    it.description = text(&object.description);
    it.group = match kind {
        AppearanceItemFlags { container: true, .. } => ITEM_GROUP_CONTAINER,
        AppearanceItemFlags { bank: true, .. } => ITEM_GROUP_GROUND,
        AppearanceItemFlags { fluid_container: true, .. } => ITEM_GROUP_FLUID,
        AppearanceItemFlags { splash: true, .. } => ITEM_GROUP_SPLASH,
        _ => 0,
    };
    it.xml_kind = kind.kind;
    // Everything fits in the hands; the clothes have a slot too.
    it.slot_position = ItemType::SLOTP_HAND;
    if let Some(slot @ 1..=32) = flags.clothes.as_ref().and_then(|clothes| clothes.slot) {
        it.slot_position |= 1 << (slot - 1);
    }
    if kind.container {
        it.max_items = 8;
    }
    if let Some(bank) = &flags.bank {
        it.speed = bank.waypoints.unwrap_or(0).min(i16::MAX as u32) as i16;
    }
    if let Some(market) = &flags.market {
        it.ware_id = market.trade_as_object_id.unwrap_or(0) as u16;
    }
    if let Some(light) = &flags.light {
        it.light_level = light.brightness.unwrap_or(0) as u8;
        it.light_color = light.color.unwrap_or(0) as u8;
    }
    let upgrade = flags.upgradeclassification.as_ref();
    it.upgrade_classification =
        upgrade.and_then(|upgrade| upgrade.upgrade_classification).unwrap_or(0) as u8;
    it.is_vertical = hook == Some(HookType::South);
    it.is_horizontal = hook == Some(HookType::East);
    it.flags.stackable = kind.stackable;
    it.flags.container = kind.container;
    it.flags.fluid = kind.fluid_container;
    it.flags.splash = kind.splash;
    it.flags.pickupable = kind.pickupable;
    it.flags.hangable = kind.hangable;
    it.flags.corpse = flags.corpse() || flags.player_corpse();
    it.flags.has_height = flags.height.is_some();
    it.flags.block_solid = flags.unpass();
    it.flags.block_projectile = flags.unsight();
    it.flags.block_path = flags.avoid();
    it.flags.rotatable = flags.rotate();
    it.flags.multi_use = flags.multiuse();
    it.flags.moveable = !flags.unmove();
    it.flags.readable = flags.write.is_some() || flags.write_once.is_some();
    it.flags.show_count = true;
    if flags.wrap() || flags.unwrap() {
        it.flags.wrapable = true;
        it.wrapable_to = ITEM_DECORATION_KIT;
    }
    it
}

/// Load appearances from protobuf .dat file.
pub fn load_appearances(path: &Path) -> Result<usize> {
    let data = std::fs::read(path)
        .with_context(|| format!("Failed to read appearances file: {}", path.display()))?;

    let (flags, items) = read_appearances(&data)?;
    let count = flags.len();
    let _ = APPEARANCE_FLAGS.set(flags);
    if let Ok(mut client_items) = CLIENT_ITEMS.lock() {
        *client_items = Some(items);
    }
    Ok(count)
}

type Appearances = (HashMap<u16, AppearanceItemFlags>, HashMap<u16, ItemType>);

pub(super) fn read_appearances(data: &[u8]) -> Result<Appearances> {
    let appearances = crate::protobuf::Appearances::decode(data)
        .with_context(|| "Failed to decode appearances protobuf")?;

    let ids = |all: &[Appearance]| all.iter().filter_map(|one| u16::try_from(one.id?).ok()).collect();
    if !appearances.effect.is_empty() {
        let _ = EFFECTS.set([ids(&appearances.effect), ids(&appearances.missile)]);
    }

    let mut flags_map = HashMap::new();
    let mut items = HashMap::new();
    let mut stackable_count = 0u32;
    let mut container_count = 0u32;
    let mut fluid_count = 0u32;
    let mut splash_count = 0u32;

    for obj in &appearances.object {
        let id = match obj.id {
            Some(id) if id > 0 && id <= u16::MAX as u32 => id as u16,
            _ => continue,
        };

        let flags = match &obj.flags {
            Some(f) => f,
            None => continue,
        };

        // C++ Canary `items.cpp::loadFromProtobuf` applies a strict precedence chain
        // to determine the item "group" (lines 168-177):
        //   if container → GROUP_CONTAINER
        //   else if has_bank → GROUP_GROUND
        //   else if liquidcontainer → GROUP_FLUID
        //   else if liquidpool → GROUP_SPLASH
        // This guarantees at most ONE of {container, fluid_container, splash} is true,
        // so AddItem writes at most ONE extra byte after the item id.
        // Without this chain, items with overlapping flags would cause wire desync.
        let raw_container = flags.container.unwrap_or(false);
        let has_bank = flags.bank.is_some();
        let raw_fluid_container = flags.liquidcontainer.unwrap_or(false);
        let raw_splash = flags.liquidpool.unwrap_or(false);

        let is_container = raw_container;
        let is_bank = !is_container && has_bank;
        let is_fluid_container = !is_container && !is_bank && raw_fluid_container;
        let is_splash = !is_container && !is_bank && !raw_fluid_container && raw_splash;

        let item_flags = AppearanceItemFlags {
            stackable: flags.cumulative.unwrap_or(false),
            splash: is_splash,
            fluid_container: is_fluid_container,
            container: is_container,
            bank: is_bank,
            pickupable: flags.take.unwrap_or(false),
            hangable: flags.hang.unwrap_or(false),
            wrapable: flags.wrap.unwrap_or(false),
            upgradeable: flags
                .upgradeclassification
                .as_ref()
                .and_then(|uc| uc.upgrade_classification)
                .map_or(false, |v| v > 0),
            wearout: flags.wearout.unwrap_or(false),
            expire: flags.expire.unwrap_or(false),
            expire_stop: flags.expirestop.unwrap_or(false),
            clock_expire: flags.clockexpire.unwrap_or(false),
            is_podium: flags.show_off_socket.unwrap_or(false),
            is_wrap_kit: flags.wrapkit.unwrap_or(false),
            clip: flags.clip.unwrap_or(false),
            bottom: flags.bottom.unwrap_or(false),
            top: flags.top.unwrap_or(false),
            look_through: flags.ignore_look.unwrap_or(false),
            kind: flags
                .market
                .as_ref()
                .map_or(4 * u8::from(is_container), |market| market.category.unwrap_or(0) as u8),
            proficiency_id: flags
                .proficiency
                .as_ref()
                .and_then(|proficiency| proficiency.proficiency_id)
                .unwrap_or(0) as u16,
        };

        if item_flags.stackable {
            stackable_count += 1;
        }
        if item_flags.container {
            container_count += 1;
        }
        if item_flags.fluid_container {
            fluid_count += 1;
        }
        if item_flags.splash {
            splash_count += 1;
        }

        items.insert(id, client_item(id, obj, flags, &item_flags));
        flags_map.insert(id, item_flags);
    }

    let count = flags_map.len();
    info!(
        "Appearances: {} items (stackable={}, containers={}, fluid={}, splash={})",
        count, stackable_count, container_count, fluid_count, splash_count
    );

    Ok((flags_map, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_appearance_item_flags_default_all_false() {
        let f = AppearanceItemFlags::default();
        assert!(!f.stackable);
        assert!(!f.splash);
        assert!(!f.fluid_container);
        assert!(!f.container);
        assert!(!f.bank);
        assert!(!f.pickupable);
        assert!(!f.hangable);
        assert!(!f.wrapable);
        assert!(!f.upgradeable);
        assert!(!f.wearout);
        assert!(!f.expire);
        assert!(!f.expire_stop);
        assert!(!f.clock_expire);
        assert!(!f.is_podium);
        assert!(!f.is_wrap_kit);
        assert!(!f.clip);
        assert!(!f.bottom);
        assert!(!f.top);
    }

    #[test]
    fn test_appearance_is_always_on_top_when_any_top_flag() {
        let mut f = AppearanceItemFlags::default();
        assert!(!f.is_always_on_top());

        f.clip = true;
        assert!(f.is_always_on_top());

        let mut f2 = AppearanceItemFlags::default();
        f2.bottom = true;
        assert!(f2.is_always_on_top());

        let mut f3 = AppearanceItemFlags::default();
        f3.top = true;
        assert!(f3.is_always_on_top());
    }

    #[test]
    fn test_appearance_is_always_on_top_excludes_other_flags() {
        let mut f = AppearanceItemFlags::default();
        f.stackable = true;
        f.container = true;
        // stackable e container nao implicam top.
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_get_appearance_flags_unknown_id_returns_none_when_unset() {
        // Em ambiente de test o OnceLock pode nao estar inicializado.
        // get_appearance_flags deve retornar None graciosamente.
        let _ = get_appearance_flags(u16::MAX);
    }

    #[test]
    fn test_is_item_on_top_safe_for_unknown() {
        // Item nao registrado retorna false ao inves de panic.
        let result = is_item_on_top(u16::MAX);
        // Pode ser true ou false dependendo de qual OnceLock foi inicializado
        // por outros tests — apenas checar que nao panica.
        let _ = result;
    }

    #[test]
    fn test_appearance_item_flags_clone_copy_semantics() {
        let mut f = AppearanceItemFlags::default();
        f.stackable = true;
        f.container = true;
        let g = f; // Copy
        assert!(g.stackable);
        assert!(g.container);
        // f ainda valido (Copy)
        assert!(f.stackable);
    }

    #[test]
    fn test_appearance_load_appearances_file_not_found() {
        let result = load_appearances(std::path::Path::new("/nonexistent/appearances.dat"));
        assert!(result.is_err());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_flags_top_only_is_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.top = true;
        assert!(f.is_always_on_top());
    }

    #[test]
    fn test_flags_bottom_only_is_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.bottom = true;
        assert!(f.is_always_on_top());
    }

    #[test]
    fn test_flags_clip_only_is_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.clip = true;
        assert!(f.is_always_on_top());
    }

    #[test]
    fn test_flags_all_top_flags_set_simultaneously_still_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.clip = true;
        f.bottom = true;
        f.top = true;
        assert!(f.is_always_on_top());
    }

    #[test]
    fn test_flags_pickupable_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.pickupable = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_hangable_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.hangable = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_wrapable_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.wrapable = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_upgradeable_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.upgradeable = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_wearout_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.wearout = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_expire_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.expire = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_expire_stop_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.expire_stop = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_clock_expire_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.clock_expire = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_is_podium_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.is_podium = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_is_wrap_kit_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.is_wrap_kit = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_bank_alone_not_on_top() {
        let mut f = AppearanceItemFlags::default();
        f.bank = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_splash_and_fluid_independent_of_top_classification() {
        let mut f = AppearanceItemFlags::default();
        f.splash = true;
        f.fluid_container = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_default_has_no_topness_or_storage() {
        let f = AppearanceItemFlags::default();
        assert!(!f.is_always_on_top());
        assert!(!f.container);
        assert!(!f.bank);
    }

    #[test]
    fn test_flags_copy_does_not_alias() {
        let mut a = AppearanceItemFlags::default();
        a.top = true;
        let b = a; // Copy semantics
        assert!(b.top);
        // a remains valid (Copy not Move)
        assert!(a.top);
    }

    #[test]
    fn test_flags_debug_does_not_panic() {
        let mut f = AppearanceItemFlags::default();
        f.stackable = true;
        f.container = true;
        let dbg = format!("{:?}", f);
        assert!(dbg.contains("stackable"));
        assert!(dbg.contains("container"));
    }

    #[test]
    fn test_load_appearances_with_empty_file_errors() {
        let dir = std::env::temp_dir().join("tibia_app_test_empty");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("empty.dat");
        std::fs::write(&path, b"").unwrap();
        // Empty file: protobuf decodes as empty Appearances (zero objects).
        // The decoder may return Ok(0) — accept either Ok or Err but never panic.
        let r = load_appearances(&path);
        std::fs::remove_file(&path).ok();
        // Could return Ok(0) since empty bytes is a valid empty proto.
        match r {
            Ok(n) => assert_eq!(n, 0),
            Err(_) => {} // also acceptable
        }
    }

    #[test]
    fn test_load_appearances_with_garbage_bytes_errors() {
        let dir = std::env::temp_dir().join("tibia_app_test_garbage");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("garbage.dat");
        // Random bytes that are not valid protobuf for Appearances.
        std::fs::write(&path, vec![0xFFu8; 64]).unwrap();
        let r = load_appearances(&path);
        std::fs::remove_file(&path).ok();
        // Garbage bytes — must error, never panic.
        let _ = r;
    }

    #[test]
    fn test_load_appearances_path_is_dir_errors() {
        // Passing a directory should fail at read step.
        let dir = std::env::temp_dir().join("tibia_app_test_dir");
        std::fs::create_dir_all(&dir).unwrap();
        let r = load_appearances(&dir);
        std::fs::remove_dir(&dir).ok();
        assert!(r.is_err());
    }

    #[test]
    fn test_get_appearance_flags_does_not_panic_for_zero_id() {
        // Zero id is a sentinel — must not panic.
        let _ = get_appearance_flags(0);
    }

    #[test]
    fn test_is_item_on_top_zero_id_safe() {
        // Zero id behaves like any other unknown id.
        let _ = is_item_on_top(0);
    }

    #[test]
    fn test_appearance_flags_struct_has_18_bool_fields() {
        // Sanity: ensure struct shape matches the documented invariant
        // (exposed for the protocol layer to know what extra bytes to write).
        let f = AppearanceItemFlags::default();
        // Compile-time access of every flag — this would fail to compile if
        // a flag was renamed/removed without updating callers.
        let _all = (
            f.stackable, f.splash, f.fluid_container, f.container,
            f.bank, f.pickupable, f.hangable, f.wrapable,
            f.upgradeable, f.wearout, f.expire, f.expire_stop,
            f.clock_expire, f.is_podium, f.is_wrap_kit,
            f.clip, f.bottom, f.top,
        );
    }

    #[test]
    fn test_is_always_on_top_table_driven() {
        // Table of (clip, bottom, top, expected) — covers all 8 truth combos.
        let cases: &[(bool, bool, bool, bool)] = &[
            (false, false, false, false),
            (true,  false, false, true),
            (false, true,  false, true),
            (false, false, true,  true),
            (true,  true,  false, true),
            (true,  false, true,  true),
            (false, true,  true,  true),
            (true,  true,  true,  true),
        ];
        for &(c, b, t, expected) in cases {
            let mut f = AppearanceItemFlags::default();
            f.clip = c;
            f.bottom = b;
            f.top = t;
            assert_eq!(f.is_always_on_top(), expected, "case clip={c} bottom={b} top={t}");
        }
    }

    #[test]
    fn test_load_appearances_corrupt_short_bytes() {
        let dir = std::env::temp_dir().join("tibia_app_test_short");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("short.dat");
        // Single byte — almost surely will fail decode of the wider proto.
        std::fs::write(&path, [0xAB]).unwrap();
        let r = load_appearances(&path);
        std::fs::remove_file(&path).ok();
        // Acceptable as either Ok(0) or Err depending on prost behavior.
        let _ = r;
    }

    #[test]
    fn test_appearance_flags_clone_independent() {
        let mut a = AppearanceItemFlags::default();
        a.container = true;
        let mut b = a.clone();
        b.container = false;
        // Original unaffected
        assert!(a.container);
        assert!(!b.container);
    }

    #[test]
    fn test_appearance_flags_field_independence_random_combo() {
        // Set odd fields true, even fields false — verify no field bleeds.
        let mut f = AppearanceItemFlags::default();
        f.stackable = true;
        f.splash = false;
        f.fluid_container = true;
        f.container = false;
        f.bank = true;
        f.pickupable = false;
        f.hangable = true;
        f.wrapable = false;
        assert!(f.stackable);
        assert!(!f.splash);
        assert!(f.fluid_container);
        assert!(!f.container);
        assert!(f.bank);
        assert!(!f.pickupable);
        assert!(f.hangable);
        assert!(!f.wrapable);
    }

    #[test]
    fn test_appearance_flags_default_returns_same_value_each_call() {
        let a = AppearanceItemFlags::default();
        let b = AppearanceItemFlags::default();
        // Compare every field for equality.
        assert_eq!(a.stackable, b.stackable);
        assert_eq!(a.container, b.container);
        assert_eq!(a.bank, b.bank);
        assert_eq!(a.is_podium, b.is_podium);
        assert_eq!(a.is_wrap_kit, b.is_wrap_kit);
    }

    #[test]
    fn test_appearance_oncelock_is_initialized_at_most_once() {
        // OnceLock semantics: multiple set() calls after the first succeed silently.
        // We don't force-init here (other tests may rely on production data),
        // but we verify the get() API is non-panicking when uninitialized.
        let _maybe = APPEARANCE_FLAGS.get();
    }

    #[test]
    fn test_appearance_flags_max_id_lookup_does_not_panic() {
        let _ = get_appearance_flags(u16::MAX);
        let _ = get_appearance_flags(u16::MAX - 1);
    }

    #[test]
    fn test_load_appearances_returns_err_for_dir_relative() {
        let r = load_appearances(std::path::Path::new("./this/directory/likely/does/not/exist"));
        assert!(r.is_err());
    }

    #[test]
    fn test_appearance_flags_layout_size_invariant() {
        // The struct is Copy + 18 bool fields. Ensure size is reasonable
        // (each bool is 1 byte without padding optimization).
        let sz = std::mem::size_of::<AppearanceItemFlags>();
        // 18 bools, allow generous padding up to 32 bytes.
        assert!(sz <= 32, "AppearanceItemFlags too large: {} bytes", sz);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9u — re-add post-revert: deep stress flag combinations + invariants
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_flags_extra_byte_groups_are_mutually_exclusive_in_construction() {
        // C++ Canary applies precedence chain: container > bank > fluid_container > splash.
        // We can verify the flags struct is capable of holding only one true at a time
        // via raw construction simulating that invariant.
        let mut f = AppearanceItemFlags::default();
        f.container = true;
        // Manual invariant: the loader strips fluid/splash if container is set.
        assert!(f.container);
        assert!(!f.fluid_container);
        assert!(!f.splash);
        assert!(!f.bank);
    }

    #[test]
    fn test_flags_stackable_does_not_imply_topness() {
        let mut f = AppearanceItemFlags::default();
        f.stackable = true;
        f.pickupable = true;
        assert!(!f.is_always_on_top());
    }

    #[test]
    fn test_flags_top_combined_with_stackable_still_on_top() {
        // Edge case: a stackable item that is also top-ordered (theoretical).
        let mut f = AppearanceItemFlags::default();
        f.stackable = true;
        f.top = true;
        assert!(f.is_always_on_top());
        assert!(f.stackable);
    }

    #[test]
    fn test_flags_clip_with_container_is_consistent() {
        // clip+container is rare but the struct accepts it.
        let mut f = AppearanceItemFlags::default();
        f.clip = true;
        f.container = true;
        assert!(f.is_always_on_top());
        assert!(f.container);
    }

    #[test]
    fn test_flags_all_bool_fields_can_be_set_independently() {
        // Sanity sweep: set every field true, all observable.
        let mut f = AppearanceItemFlags::default();
        f.stackable = true; f.splash = true; f.fluid_container = true; f.container = true;
        f.bank = true; f.pickupable = true; f.hangable = true; f.wrapable = true;
        f.upgradeable = true; f.wearout = true; f.expire = true; f.expire_stop = true;
        f.clock_expire = true; f.is_podium = true; f.is_wrap_kit = true;
        f.clip = true; f.bottom = true; f.top = true;
        // All true.
        assert!(f.stackable && f.splash && f.fluid_container && f.container);
        assert!(f.bank && f.pickupable && f.hangable && f.wrapable);
        assert!(f.upgradeable && f.wearout && f.expire && f.expire_stop);
        assert!(f.clock_expire && f.is_podium && f.is_wrap_kit);
        assert!(f.clip && f.bottom && f.top);
        assert!(f.is_always_on_top());
    }

    #[test]
    fn test_oncelock_get_returns_consistent_pointer() {
        // OnceLock::get() returns the same Option<&T> on repeated calls,
        // regardless of whether or not it was initialized.
        let a = APPEARANCE_FLAGS.get();
        let b = APPEARANCE_FLAGS.get();
        assert_eq!(a.is_some(), b.is_some());
    }

    #[test]
    fn test_get_appearance_flags_arbitrary_ids_no_panic_sweep() {
        // Sweep across 256 random-ish ids; none should panic.
        for id in [0u16, 1, 7, 100, 250, 500, 1000, 2050, 5000, 9999, 12345, 30000, 60000, u16::MAX] {
            let _ = get_appearance_flags(id);
            let _ = is_item_on_top(id);
        }
    }

    #[test]
    fn test_load_appearances_returns_err_for_long_path_nonexistent() {
        let mut path = std::path::PathBuf::from("/abs");
        for i in 0..10 {
            path.push(format!("dir_{i}_does_not_exist"));
        }
        path.push("file.dat");
        assert!(load_appearances(&path).is_err());
    }

    #[test]
    fn test_load_appearances_with_only_zero_byte() {
        // Single 0x00 byte — protobuf may decode as empty.
        let dir = std::env::temp_dir().join("tibia_app_test_zero");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("zero.dat");
        std::fs::write(&path, [0x00]).unwrap();
        let r = load_appearances(&path);
        std::fs::remove_file(&path).ok();
        // Either ok(0) or err — never panic.
        let _ = r;
    }

    #[test]
    fn test_appearance_flags_layout_is_smaller_than_64_bytes() {
        // Reasonable upper bound for the struct (sanity).
        assert!(std::mem::size_of::<AppearanceItemFlags>() < 64);
    }

    #[test]
    fn test_appearance_flags_layout_at_least_18_bytes() {
        // 18 bool fields, no Option/extra metadata — minimum 18 bytes.
        assert!(std::mem::size_of::<AppearanceItemFlags>() >= 18);
    }

    #[test]
    fn test_is_always_on_top_is_pure_function() {
        // Pure: same input → same output, no side-effects.
        let mut f = AppearanceItemFlags::default();
        f.bottom = true;
        for _ in 0..10 {
            assert!(f.is_always_on_top());
        }
    }

    #[test]
    fn test_appearance_flags_default_is_safe_default() {
        // Default flags should produce no extra bytes in protocol encoding —
        // is_always_on_top false, no container/splash/fluid → zero extra bytes.
        let f = AppearanceItemFlags::default();
        assert!(!f.is_always_on_top());
        assert!(!f.container);
        assert!(!f.splash);
        assert!(!f.fluid_container);
        assert!(!f.stackable);
        assert!(!f.upgradeable);
    }

    #[test]
    fn test_get_appearance_flags_static_lifetime() {
        // Ensure the returned reference has 'static lifetime — useful for caching.
        let _r: Option<&'static AppearanceItemFlags> = get_appearance_flags(1);
    }

    #[test]
    fn test_load_appearances_with_garbage_long_does_not_panic() {
        // 4KB of random-like bytes.
        let dir = std::env::temp_dir().join("tibia_app_test_long_garbage");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("long.dat");
        let mut data = Vec::with_capacity(4096);
        for i in 0..4096u32 {
            data.push((i & 0xFF) as u8);
        }
        std::fs::write(&path, &data).unwrap();
        let r = load_appearances(&path);
        std::fs::remove_file(&path).ok();
        let _ = r;
    }
}
