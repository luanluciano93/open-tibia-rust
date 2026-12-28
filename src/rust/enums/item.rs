//! Item-related enums.

/// Item attribute types. Values match C++ `ItemAttribute_t`.
///
/// **`#[repr(u64)]` rationale (audit, sessao 62b):** the C++ source declares
/// `enum class ItemAttribute_t : uint64_t` in
/// `Updates/winter-update-2025/src/enums/item_attribute.hpp`. We deliberately
/// keep the same underlying type so that any FFI / serialization layer that
/// observes the discriminant width sees the exact same byte layout as the
/// reference implementation. The current Rust code never uses these values
/// as a bitmask — they are HashMap keys (`HashMap<ItemAttribute, ...>`) — but
/// downgrading to `u8` would silently introduce a parity gap with C++ that a
/// future serializer could trip over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u64)]
pub enum ItemAttribute {
    None = 0,
    ActionId = 1,
    UniqueId = 2,
    Description = 3,
    Text = 4,
    Date = 5,
    Writer = 6,
    Name = 7,
    Article = 8,
    PluralName = 9,
    Weight = 10,
    Attack = 11,
    Defense = 12,
    ExtraDefense = 13,
    Armor = 14,
    HitChance = 15,
    ShootRange = 16,
    Owner = 17,
    Duration = 18,
    DecayState = 19,
    CorpseOwner = 20,
    Charges = 21,
    FluidType = 22,
    DoorId = 23,
    Special = 24,
    ImbuementSlot = 25,
    OpenContainer = 26,
    QuickLootContainer = 27,
    DurationTimestamp = 28,
    Amount = 29,
    Tier = 30,
    Store = 31,
    Custom = 32,
    LootMessageSuffix = 33,
    StoreInboxCategory = 34,
    ObtainContainer = 35,
    Augments = 36,
}

/// Item decay state. Values match C++ ItemDecayState_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ItemDecayState {
    False = 0,
    True = 1,
    Pending = 2,
    Stopping = 3,
}

/// Object category (for quickloot, depot search, etc). Values match C++ ObjectCategory_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ObjectCategory {
    None = 0,
    Armors = 1,
    Necklaces = 2,
    Boots = 3,
    Containers = 4,
    Decoration = 5,
    Food = 6,
    Helmets = 7,
    Legs = 8,
    Others = 9,
    Potions = 10,
    Rings = 11,
    Runes = 12,
    Shields = 13,
    Tools = 14,
    Valuables = 15,
    Ammo = 16,
    Axes = 17,
    Clubs = 18,
    DistanceWeapons = 19,
    Swords = 20,
    Wands = 21,
    PremiumScrolls = 22,
    TibiaCoins = 23,
    CreatureProducts = 24,
    Quivers = 25,
    Fists = 27,
    Gold = 30,
    Default = 31,
}

/// Equipment slot. Values match C++ Slots_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Slot {
    Whereever = 0,
    Head = 1,
    Necklace = 2,
    Backpack = 3,
    Armor = 4,
    Right = 5,
    Left = 6,
    Legs = 7,
    Feet = 8,
    Ring = 9,
    Ammo = 10,
    StoreInbox = 11,
}

/// Forge action type. Values match C++ ForgeAction_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ForgeAction {
    Fusion = 0,
    Transfer = 1,
    DustToSlivers = 2,
    SliversToCores = 3,
    IncreaseLimit = 4,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_attribute_repr_u64_values() {
        assert_eq!(ItemAttribute::None as u64, 0);
        assert_eq!(ItemAttribute::ActionId as u64, 1);
        assert_eq!(ItemAttribute::UniqueId as u64, 2);
        assert_eq!(ItemAttribute::Name as u64, 7);
        assert_eq!(ItemAttribute::Tier as u64, 30);
        assert_eq!(ItemAttribute::Augments as u64, 36);
    }

    #[test]
    fn item_decay_state_full_range() {
        assert_eq!(ItemDecayState::False as u8, 0);
        assert_eq!(ItemDecayState::True as u8, 1);
        assert_eq!(ItemDecayState::Pending as u8, 2);
        assert_eq!(ItemDecayState::Stopping as u8, 3);
    }

    #[test]
    fn object_category_known_values() {
        assert_eq!(ObjectCategory::None as u8, 0);
        assert_eq!(ObjectCategory::Armors as u8, 1);
        assert_eq!(ObjectCategory::Quivers as u8, 25);
        assert_eq!(ObjectCategory::Gold as u8, 30);
        assert_eq!(ObjectCategory::Default as u8, 31);
    }

    #[test]
    fn slot_repr_values_match_cpp() {
        assert_eq!(Slot::Whereever as u8, 0);
        assert_eq!(Slot::Head as u8, 1);
        assert_eq!(Slot::Necklace as u8, 2);
        assert_eq!(Slot::Backpack as u8, 3);
        assert_eq!(Slot::Armor as u8, 4);
        assert_eq!(Slot::Right as u8, 5);
        assert_eq!(Slot::Left as u8, 6);
        assert_eq!(Slot::Legs as u8, 7);
        assert_eq!(Slot::Feet as u8, 8);
        assert_eq!(Slot::Ring as u8, 9);
        assert_eq!(Slot::Ammo as u8, 10);
        assert_eq!(Slot::StoreInbox as u8, 11);
    }

    #[test]
    fn forge_action_full_range() {
        assert_eq!(ForgeAction::Fusion as u8, 0);
        assert_eq!(ForgeAction::Transfer as u8, 1);
        assert_eq!(ForgeAction::DustToSlivers as u8, 2);
        assert_eq!(ForgeAction::SliversToCores as u8, 3);
        assert_eq!(ForgeAction::IncreaseLimit as u8, 4);
    }

    #[test]
    fn item_attribute_clone_copy_eq() {
        let a = ItemAttribute::Tier;
        let b = a;
        assert_eq!(a, b);
        assert_eq!(a.clone(), b);
        assert_ne!(ItemAttribute::Tier, ItemAttribute::Augments);
    }

    #[test]
    fn debug_formatting_safe() {
        let _ = format!("{:?}", ItemAttribute::Augments);
        let _ = format!("{:?}", ItemDecayState::Pending);
        let _ = format!("{:?}", ObjectCategory::Quivers);
        let _ = format!("{:?}", Slot::StoreInbox);
        let _ = format!("{:?}", ForgeAction::Fusion);
    }
}
