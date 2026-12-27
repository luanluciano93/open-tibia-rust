//! Protobuf types used by the Rust port.
//!
//! These map the original C++ protos in `src/protobuf/`.

use prost::{Enumeration, Message};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum PlayerAction {
    None = 0,
    Look = 1,
    Use = 2,
    Open = 3,
    AutowalkHighlight = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum ItemCategory {
    Armors = 1,
    Amulets = 2,
    Boots = 3,
    Containers = 4,
    Decoration = 5,
    Food = 6,
    HelmetsHats = 7,
    Legs = 8,
    Others = 9,
    Potions = 10,
    Rings = 11,
    Runes = 12,
    Shields = 13,
    Tools = 14,
    Valuables = 15,
    Ammunition = 16,
    Axes = 17,
    Clubs = 18,
    DistanceWeapons = 19,
    Swords = 20,
    WandsRods = 21,
    PremiumScrolls = 22,
    TibiaCoins = 23,
    CreatureProducts = 24,
    Quiver = 25,
    Soulcores = 26,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum PlayerProfession {
    Any = -1,
    None = 0,
    Knight = 1,
    Paladin = 2,
    Sorcerer = 3,
    Druid = 4,
    Promoted = 10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum AnimationLoopType {
    Pingpong = -1,
    Infinite = 0,
    Counted = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum HookType {
    South = 1,
    East = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum WeaponType {
    NoWeapon = 0,
    Sword = 1,
    Axe = 2,
    Club = 3,
    Fist = 4,
    Bow = 5,
    Crossbow = 6,
    WandRod = 7,
    Throw = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum Vocation {
    Any = -1,
    None = 0,
    Knight = 1,
    Paladin = 2,
    Sorcerer = 3,
    Druid = 4,
    Monk = 5,
    Promoted = 10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
#[repr(i32)]
pub enum FixedFrameGroup {
    OutfitIdle = 0,
    OutfitMoving = 1,
    ObjectInitial = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct Coordinate {
    #[prost(uint32, optional, tag = "1")]
    pub x: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub y: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub z: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Appearances {
    #[prost(message, repeated, tag = "1")]
    pub object: Vec<Appearance>,
    #[prost(message, repeated, tag = "2")]
    pub outfit: Vec<Appearance>,
    #[prost(message, repeated, tag = "3")]
    pub effect: Vec<Appearance>,
    #[prost(message, repeated, tag = "4")]
    pub missile: Vec<Appearance>,
    #[prost(message, optional, tag = "5")]
    pub special_meaning_appearance_ids: Option<SpecialMeaningAppearanceIds>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SpritePhase {
    #[prost(uint32, optional, tag = "1")]
    pub duration_min: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub duration_max: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SpriteAnimation {
    #[prost(uint32, optional, tag = "1")]
    pub default_start_phase: Option<u32>,
    #[prost(bool, optional, tag = "2")]
    pub synchronized: Option<bool>,
    #[prost(bool, optional, tag = "3")]
    pub random_start_phase: Option<bool>,
    #[prost(enumeration = "AnimationLoopType", optional, tag = "4")]
    pub loop_type: Option<i32>,
    #[prost(uint32, optional, tag = "5")]
    pub loop_count: Option<u32>,
    #[prost(message, repeated, tag = "6")]
    pub sprite_phase: Vec<SpritePhase>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceBox {
    #[prost(uint32, optional, tag = "1")]
    pub x: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub y: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub width: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub height: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SpriteInfo {
    #[prost(uint32, optional, tag = "1")]
    pub pattern_width: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub pattern_height: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub pattern_depth: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub layers: Option<u32>,
    #[prost(uint32, repeated, tag = "5")]
    pub sprite_id: Vec<u32>,
    #[prost(message, optional, tag = "6")]
    pub animation: Option<SpriteAnimation>,
    #[prost(uint32, optional, tag = "7")]
    pub bounding_square: Option<u32>,
    #[prost(bool, optional, tag = "8")]
    pub is_opaque: Option<bool>,
    #[prost(message, repeated, tag = "9")]
    pub bounding_box_per_direction: Vec<AppearanceBox>,
}

#[derive(Clone, PartialEq, Message)]
pub struct FrameGroup {
    #[prost(enumeration = "FixedFrameGroup", optional, tag = "1")]
    pub fixed_frame_group: Option<i32>,
    #[prost(uint32, optional, tag = "2")]
    pub id: Option<u32>,
    #[prost(message, optional, tag = "3")]
    pub sprite_info: Option<SpriteInfo>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Appearance {
    #[prost(uint32, optional, tag = "1")]
    pub id: Option<u32>,
    #[prost(message, repeated, tag = "2")]
    pub frame_group: Vec<FrameGroup>,
    #[prost(message, optional, tag = "3")]
    pub flags: Option<AppearanceFlags>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub name: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub description: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlags {
    #[prost(message, optional, tag = "1")]
    pub bank: Option<AppearanceFlagBank>,
    #[prost(bool, optional, tag = "2")]
    pub clip: Option<bool>,
    #[prost(bool, optional, tag = "3")]
    pub bottom: Option<bool>,
    #[prost(bool, optional, tag = "4")]
    pub top: Option<bool>,
    #[prost(bool, optional, tag = "5")]
    pub container: Option<bool>,
    #[prost(bool, optional, tag = "6")]
    pub cumulative: Option<bool>,
    #[prost(bool, optional, tag = "7")]
    pub usable: Option<bool>,
    #[prost(bool, optional, tag = "8")]
    pub forceuse: Option<bool>,
    #[prost(bool, optional, tag = "9")]
    pub multiuse: Option<bool>,
    #[prost(message, optional, tag = "10")]
    pub write: Option<AppearanceFlagWrite>,
    #[prost(message, optional, tag = "11")]
    pub write_once: Option<AppearanceFlagWriteOnce>,
    #[prost(bool, optional, tag = "12")]
    pub liquidpool: Option<bool>,
    #[prost(bool, optional, tag = "13")]
    pub unpass: Option<bool>,
    #[prost(bool, optional, tag = "14")]
    pub unmove: Option<bool>,
    #[prost(bool, optional, tag = "15")]
    pub unsight: Option<bool>,
    #[prost(bool, optional, tag = "16")]
    pub avoid: Option<bool>,
    #[prost(bool, optional, tag = "17")]
    pub no_movement_animation: Option<bool>,
    #[prost(bool, optional, tag = "18")]
    pub take: Option<bool>,
    #[prost(bool, optional, tag = "19")]
    pub liquidcontainer: Option<bool>,
    #[prost(bool, optional, tag = "20")]
    pub hang: Option<bool>,
    #[prost(message, optional, tag = "21")]
    pub hook: Option<AppearanceFlagHook>,
    #[prost(bool, optional, tag = "22")]
    pub rotate: Option<bool>,
    #[prost(message, optional, tag = "23")]
    pub light: Option<AppearanceFlagLight>,
    #[prost(bool, optional, tag = "24")]
    pub dont_hide: Option<bool>,
    #[prost(bool, optional, tag = "25")]
    pub translucent: Option<bool>,
    #[prost(message, optional, tag = "26")]
    pub shift: Option<AppearanceFlagShift>,
    #[prost(message, optional, tag = "27")]
    pub height: Option<AppearanceFlagHeight>,
    #[prost(bool, optional, tag = "28")]
    pub lying_object: Option<bool>,
    #[prost(bool, optional, tag = "29")]
    pub animate_always: Option<bool>,
    #[prost(message, optional, tag = "30")]
    pub automap: Option<AppearanceFlagAutomap>,
    #[prost(message, optional, tag = "31")]
    pub lenshelp: Option<AppearanceFlagLenshelp>,
    #[prost(bool, optional, tag = "32")]
    pub fullbank: Option<bool>,
    #[prost(bool, optional, tag = "33")]
    pub ignore_look: Option<bool>,
    #[prost(message, optional, tag = "34")]
    pub clothes: Option<AppearanceFlagClothes>,
    #[prost(message, optional, tag = "35")]
    pub default_action: Option<AppearanceFlagDefaultAction>,
    #[prost(message, optional, tag = "36")]
    pub market: Option<AppearanceFlagMarket>,
    #[prost(bool, optional, tag = "37")]
    pub wrap: Option<bool>,
    #[prost(bool, optional, tag = "38")]
    pub unwrap: Option<bool>,
    #[prost(bool, optional, tag = "39")]
    pub topeffect: Option<bool>,
    #[prost(message, repeated, tag = "40")]
    pub npcsaledata: Vec<AppearanceFlagNpc>,
    #[prost(message, optional, tag = "41")]
    pub changedtoexpire: Option<AppearanceFlagChangedToExpire>,
    #[prost(bool, optional, tag = "42")]
    pub corpse: Option<bool>,
    #[prost(bool, optional, tag = "43")]
    pub player_corpse: Option<bool>,
    #[prost(message, optional, tag = "44")]
    pub cyclopediaitem: Option<AppearanceFlagCyclopedia>,
    #[prost(bool, optional, tag = "45")]
    pub ammo: Option<bool>,
    #[prost(bool, optional, tag = "46")]
    pub show_off_socket: Option<bool>,
    #[prost(bool, optional, tag = "47")]
    pub reportable: Option<bool>,
    #[prost(message, optional, tag = "48")]
    pub upgradeclassification: Option<AppearanceFlagUpgradeClassification>,
    #[prost(bool, optional, tag = "49")]
    pub reverse_addons_east: Option<bool>,
    #[prost(bool, optional, tag = "50")]
    pub reverse_addons_west: Option<bool>,
    #[prost(bool, optional, tag = "51")]
    pub reverse_addons_south: Option<bool>,
    #[prost(bool, optional, tag = "52")]
    pub reverse_addons_north: Option<bool>,
    #[prost(bool, optional, tag = "53")]
    pub wearout: Option<bool>,
    #[prost(bool, optional, tag = "54")]
    pub clockexpire: Option<bool>,
    #[prost(bool, optional, tag = "55")]
    pub expire: Option<bool>,
    #[prost(bool, optional, tag = "56")]
    pub expirestop: Option<bool>,
    #[prost(bool, optional, tag = "57")]
    pub wrapkit: Option<bool>,
    #[prost(message, optional, tag = "58")]
    pub skillwheel_gem: Option<AppearanceFlagSkillWheelGem>,
    #[prost(bool, optional, tag = "59")]
    pub dual_wielding: Option<bool>,
    #[prost(message, optional, tag = "60")]
    pub imbueable: Option<AppearanceFlagImbueable>,
    #[prost(message, optional, tag = "61")]
    pub proficiency: Option<AppearanceFlagProficiency>,
    #[prost(enumeration = "Vocation", repeated, tag = "62")]
    pub restrict_to_vocation: Vec<i32>,
    #[prost(uint32, optional, tag = "63")]
    pub minimum_level: Option<u32>,
    #[prost(enumeration = "WeaponType", optional, tag = "64")]
    pub weapon_type: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagUpgradeClassification {
    #[prost(uint32, optional, tag = "1")]
    pub upgrade_classification: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagBank {
    #[prost(uint32, optional, tag = "1")]
    pub waypoints: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagWrite {
    #[prost(uint32, optional, tag = "1")]
    pub max_text_length: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagWriteOnce {
    #[prost(uint32, optional, tag = "1")]
    pub max_text_length_once: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagLight {
    #[prost(uint32, optional, tag = "1")]
    pub brightness: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub color: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagHeight {
    #[prost(uint32, optional, tag = "1")]
    pub elevation: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagShift {
    #[prost(uint32, optional, tag = "1")]
    pub x: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub y: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagClothes {
    #[prost(uint32, optional, tag = "1")]
    pub slot: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagDefaultAction {
    #[prost(enumeration = "PlayerAction", optional, tag = "1")]
    pub action: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagMarket {
    #[prost(enumeration = "ItemCategory", optional, tag = "1")]
    pub category: Option<i32>,
    #[prost(uint32, optional, tag = "2")]
    pub trade_as_object_id: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub show_as_object_id: Option<u32>,
    #[prost(enumeration = "PlayerProfession", repeated, tag = "5")]
    pub restrict_to_profession: Vec<i32>,
    #[prost(uint32, optional, tag = "6")]
    pub minimum_level: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagNpc {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub name: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub location: Option<Vec<u8>>,
    #[prost(uint32, optional, tag = "3")]
    pub sale_price: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub buy_price: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub currency_object_type_id: Option<u32>,
    #[prost(bytes = "vec", optional, tag = "6")]
    pub currency_quest_flag_display_name: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagAutomap {
    #[prost(uint32, optional, tag = "1")]
    pub color: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagHook {
    #[prost(enumeration = "HookType", optional, tag = "1")]
    pub direction: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagLenshelp {
    #[prost(uint32, optional, tag = "1")]
    pub id: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagChangedToExpire {
    #[prost(uint32, optional, tag = "1")]
    pub former_object_typeid: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagCyclopedia {
    #[prost(uint32, optional, tag = "1")]
    pub cyclopedia_type: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SpecialMeaningAppearanceIds {
    #[prost(uint32, optional, tag = "1")]
    pub gold_coin_id: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub platinum_coin_id: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub crystal_coin_id: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub tibia_coin_id: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub stamped_letter_id: Option<u32>,
    #[prost(uint32, optional, tag = "6")]
    pub supply_stash_id: Option<u32>,
    #[prost(uint32, optional, tag = "7")]
    pub reward_chest_id: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagSkillWheelGem {
    #[prost(uint32, optional, tag = "1")]
    pub gem_quality_id: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub vocation_id: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagImbueable {
    #[prost(uint32, optional, tag = "1")]
    pub slot_count: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppearanceFlagProficiency {
    #[prost(uint32, optional, tag = "1")]
    pub proficiency_id: Option<u32>,
}

pub mod kv {
    use prost::Message;

    #[derive(Clone, PartialEq, Message)]
    pub struct ValueWrapper {
        #[prost(oneof = "value_wrapper::Value", tags = "1, 2, 3, 4, 5, 6")]
        pub value: Option<value_wrapper::Value>,
    }

    pub mod value_wrapper {
        use super::{ArrayType, MapType};
        use prost::Oneof;

        #[derive(Clone, PartialEq, Oneof)]
        pub enum Value {
            #[prost(string, tag = "1")]
            StrValue(String),
            #[prost(int32, tag = "2")]
            IntValue(i32),
            #[prost(double, tag = "3")]
            DoubleValue(f64),
            #[prost(message, tag = "4")]
            ArrayValue(ArrayType),
            #[prost(message, tag = "5")]
            MapValue(MapType),
            #[prost(bool, tag = "6")]
            BoolValue(bool),
        }
    }

    #[derive(Clone, PartialEq, Message)]
    pub struct ArrayType {
        #[prost(message, repeated, tag = "1")]
        pub values: Vec<ValueWrapper>,
    }

    #[derive(Clone, PartialEq, Message)]
    pub struct KeyValuePair {
        #[prost(string, tag = "1")]
        pub key: String,
        #[prost(message, optional, tag = "2")]
        pub value: Option<ValueWrapper>,
    }

    #[derive(Clone, PartialEq, Message)]
    pub struct MapType {
        #[prost(message, repeated, tag = "1")]
        pub items: Vec<KeyValuePair>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    #[test]
    fn coordinate_roundtrip_some_values() {
        let c = Coordinate {
            x: Some(100),
            y: Some(200),
            z: Some(7),
        };
        let mut buf = Vec::new();
        c.encode(&mut buf).unwrap();
        let parsed = Coordinate::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.x, Some(100));
        assert_eq!(parsed.y, Some(200));
        assert_eq!(parsed.z, Some(7));
    }

    #[test]
    fn coordinate_roundtrip_none_values_default_omitted() {
        let c = Coordinate {
            x: None,
            y: None,
            z: None,
        };
        let mut buf = Vec::new();
        c.encode(&mut buf).unwrap();
        // Sem campos: encoding vazio
        assert!(buf.is_empty());
        let parsed = Coordinate::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.x, None);
        assert_eq!(parsed.y, None);
        assert_eq!(parsed.z, None);
    }

    #[test]
    fn coordinate_roundtrip_max_u32() {
        let c = Coordinate {
            x: Some(u32::MAX),
            y: Some(u32::MAX),
            z: Some(u32::MAX),
        };
        let mut buf = Vec::new();
        c.encode(&mut buf).unwrap();
        let parsed = Coordinate::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.x, Some(u32::MAX));
        assert_eq!(parsed.y, Some(u32::MAX));
        assert_eq!(parsed.z, Some(u32::MAX));
    }

    #[test]
    fn appearance_flags_roundtrip_minimal() {
        let mut flags = AppearanceFlags::default();
        flags.container = Some(true);
        flags.cumulative = Some(true);
        flags.usable = Some(false);
        flags.minimum_level = Some(50);

        let mut buf = Vec::new();
        flags.encode(&mut buf).unwrap();
        let parsed = AppearanceFlags::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.container, Some(true));
        assert_eq!(parsed.cumulative, Some(true));
        assert_eq!(parsed.usable, Some(false));
        assert_eq!(parsed.minimum_level, Some(50));
        assert_eq!(parsed.clip, None);
    }

    #[test]
    fn appearance_roundtrip_with_id_and_name() {
        let app = Appearance {
            id: Some(2160), // crystal coin
            frame_group: vec![],
            flags: None,
            name: Some(b"crystal coin".to_vec()),
            description: Some(b"shiny".to_vec()),
        };
        let mut buf = Vec::new();
        app.encode(&mut buf).unwrap();
        let parsed = Appearance::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.id, Some(2160));
        assert_eq!(parsed.name.as_deref(), Some(b"crystal coin".as_ref()));
        assert_eq!(parsed.description.as_deref(), Some(b"shiny".as_ref()));
    }

    #[test]
    fn appearances_roundtrip_with_objects() {
        let appearances = Appearances {
            object: vec![
                Appearance {
                    id: Some(1),
                    frame_group: vec![],
                    flags: None,
                    name: Some(b"a".to_vec()),
                    description: None,
                },
                Appearance {
                    id: Some(2),
                    frame_group: vec![],
                    flags: None,
                    name: Some(b"b".to_vec()),
                    description: None,
                },
            ],
            outfit: vec![],
            effect: vec![],
            missile: vec![],
            special_meaning_appearance_ids: Some(SpecialMeaningAppearanceIds {
                gold_coin_id: Some(2148),
                platinum_coin_id: Some(2152),
                crystal_coin_id: Some(2160),
                tibia_coin_id: Some(24774),
                stamped_letter_id: None,
                supply_stash_id: None,
                reward_chest_id: None,
            }),
        };
        let mut buf = Vec::new();
        appearances.encode(&mut buf).unwrap();
        let parsed = Appearances::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.object.len(), 2);
        assert_eq!(parsed.object[0].id, Some(1));
        assert_eq!(parsed.object[1].id, Some(2));
        assert_eq!(parsed.outfit.len(), 0);
        let smai = parsed.special_meaning_appearance_ids.unwrap();
        assert_eq!(smai.gold_coin_id, Some(2148));
        assert_eq!(smai.crystal_coin_id, Some(2160));
        assert_eq!(smai.stamped_letter_id, None);
    }

    #[test]
    fn enum_variants_have_expected_repr() {
        assert_eq!(PlayerAction::None as i32, 0);
        assert_eq!(PlayerAction::AutowalkHighlight as i32, 4);
        assert_eq!(WeaponType::NoWeapon as i32, 0);
        assert_eq!(WeaponType::Throw as i32, 8);
        assert_eq!(Vocation::Any as i32, -1);
        assert_eq!(Vocation::None as i32, 0);
        assert_eq!(Vocation::Promoted as i32, 10);
        assert_eq!(AnimationLoopType::Pingpong as i32, -1);
        assert_eq!(HookType::South as i32, 1);
        assert_eq!(HookType::East as i32, 2);
        assert_eq!(ItemCategory::Soulcores as i32, 26);
    }

    #[test]
    fn kv_value_wrapper_roundtrip_string() {
        use kv::value_wrapper::Value;
        let v = kv::ValueWrapper {
            value: Some(Value::StrValue("hello".into())),
        };
        let mut buf = Vec::new();
        v.encode(&mut buf).unwrap();
        let parsed = kv::ValueWrapper::decode(buf.as_slice()).unwrap();
        match parsed.value {
            Some(Value::StrValue(s)) => assert_eq!(s, "hello"),
            other => panic!("esperava StrValue, recebi {:?}", other),
        }
    }

    #[test]
    fn kv_value_wrapper_roundtrip_int_and_bool() {
        use kv::value_wrapper::Value;
        let int_v = kv::ValueWrapper {
            value: Some(Value::IntValue(-42)),
        };
        let bool_v = kv::ValueWrapper {
            value: Some(Value::BoolValue(true)),
        };
        for v in [int_v, bool_v] {
            let mut buf = Vec::new();
            v.clone().encode(&mut buf).unwrap();
            let parsed = kv::ValueWrapper::decode(buf.as_slice()).unwrap();
            assert_eq!(parsed, v);
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9t — testes adicionais (sessao 9t)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn coordinate_default_is_all_none() {
        let c = Coordinate::default();
        assert_eq!(c.x, None);
        assert_eq!(c.y, None);
        assert_eq!(c.z, None);
    }

    #[test]
    fn coordinate_partial_some_roundtrip() {
        let c = Coordinate { x: Some(42), y: None, z: Some(7) };
        let mut buf = Vec::new();
        c.encode(&mut buf).unwrap();
        let parsed = Coordinate::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.x, Some(42));
        assert_eq!(parsed.y, None);
        assert_eq!(parsed.z, Some(7));
    }

    #[test]
    fn appearance_flags_decode_unknown_fields_ignored() {
        // Flag desconhecida (mas com bytes valid wire-format) deve ser silenciosamente ignorada.
        let mut flags = AppearanceFlags::default();
        flags.minimum_level = Some(100);
        let mut buf = Vec::new();
        flags.encode(&mut buf).unwrap();
        // Append fake unknown field (tag 99, varint, value 1)
        // Wire encoding: tag = (99 << 3) | 0 = 792, then varint 1.
        // 792 em varint: 0x98, 0x06.
        buf.push(0x98);
        buf.push(0x06);
        buf.push(0x01);
        // Decode should still succeed and preserve known field.
        let parsed = AppearanceFlags::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.minimum_level, Some(100));
    }

    #[test]
    fn appearance_flag_market_roundtrip_with_restricts() {
        let m = AppearanceFlagMarket {
            category: Some(ItemCategory::Swords as i32),
            trade_as_object_id: Some(2160),
            show_as_object_id: Some(2160),
            restrict_to_profession: vec![
                PlayerProfession::Knight as i32,
                PlayerProfession::Paladin as i32,
            ],
            minimum_level: Some(20),
        };
        let mut buf = Vec::new();
        m.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagMarket::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.trade_as_object_id, Some(2160));
        assert_eq!(parsed.minimum_level, Some(20));
        assert_eq!(parsed.restrict_to_profession.len(), 2);
        assert!(parsed
            .restrict_to_profession
            .contains(&(PlayerProfession::Knight as i32)));
    }

    #[test]
    fn appearance_flag_npc_data_roundtrip() {
        let n = AppearanceFlagNpc {
            name: Some(b"Rashid".to_vec()),
            location: Some(b"Carlin".to_vec()),
            sale_price: Some(100),
            buy_price: Some(150),
            currency_object_type_id: Some(2160),
            currency_quest_flag_display_name: None,
        };
        let mut buf = Vec::new();
        n.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagNpc::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.name.as_deref(), Some(b"Rashid".as_ref()));
        assert_eq!(parsed.location.as_deref(), Some(b"Carlin".as_ref()));
        assert_eq!(parsed.sale_price, Some(100));
        assert_eq!(parsed.buy_price, Some(150));
        assert_eq!(parsed.currency_object_type_id, Some(2160));
    }

    #[test]
    fn appearance_flag_light_roundtrip() {
        let l = AppearanceFlagLight {
            brightness: Some(8),
            color: Some(215),
        };
        let mut buf = Vec::new();
        l.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagLight::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.brightness, Some(8));
        assert_eq!(parsed.color, Some(215));
    }

    #[test]
    fn appearance_flag_clothes_slot_roundtrip() {
        for slot in 1u32..=10u32 {
            let c = AppearanceFlagClothes { slot: Some(slot) };
            let mut buf = Vec::new();
            c.encode(&mut buf).unwrap();
            let parsed = AppearanceFlagClothes::decode(buf.as_slice()).unwrap();
            assert_eq!(parsed.slot, Some(slot));
        }
    }

    #[test]
    fn appearance_flag_imbueable_slot_count_roundtrip() {
        let i = AppearanceFlagImbueable { slot_count: Some(3) };
        let mut buf = Vec::new();
        i.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagImbueable::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.slot_count, Some(3));
    }

    #[test]
    fn appearance_flag_skillwheel_gem_roundtrip() {
        let g = AppearanceFlagSkillWheelGem {
            gem_quality_id: Some(4),
            vocation_id: Some(Vocation::Knight as i32 as u32),
        };
        let mut buf = Vec::new();
        g.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagSkillWheelGem::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.gem_quality_id, Some(4));
        assert_eq!(parsed.vocation_id, Some(1));
    }

    #[test]
    fn appearance_flag_upgrade_classification_zero_vs_some() {
        let zero = AppearanceFlagUpgradeClassification {
            upgrade_classification: Some(0),
        };
        let four = AppearanceFlagUpgradeClassification {
            upgrade_classification: Some(4),
        };
        let mut b1 = Vec::new();
        let mut b2 = Vec::new();
        zero.encode(&mut b1).unwrap();
        four.encode(&mut b2).unwrap();
        let p1 = AppearanceFlagUpgradeClassification::decode(b1.as_slice()).unwrap();
        let p2 = AppearanceFlagUpgradeClassification::decode(b2.as_slice()).unwrap();
        assert_eq!(p1.upgrade_classification, Some(0));
        assert_eq!(p2.upgrade_classification, Some(4));
    }

    #[test]
    fn appearance_with_all_basic_fields() {
        let app = Appearance {
            id: Some(100),
            frame_group: vec![FrameGroup {
                fixed_frame_group: Some(FixedFrameGroup::OutfitIdle as i32),
                id: Some(0),
                sprite_info: None,
            }],
            flags: Some(AppearanceFlags {
                cumulative: Some(true),
                ..Default::default()
            }),
            name: Some(b"item".to_vec()),
            description: Some(b"desc".to_vec()),
        };
        let mut buf = Vec::new();
        app.encode(&mut buf).unwrap();
        let parsed = Appearance::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.id, Some(100));
        assert_eq!(parsed.frame_group.len(), 1);
        assert_eq!(parsed.flags.unwrap().cumulative, Some(true));
    }

    #[test]
    fn sprite_animation_roundtrip_with_phases() {
        let anim = SpriteAnimation {
            default_start_phase: Some(0),
            synchronized: Some(true),
            random_start_phase: Some(false),
            loop_type: Some(AnimationLoopType::Infinite as i32),
            loop_count: Some(0),
            sprite_phase: vec![
                SpritePhase { duration_min: Some(100), duration_max: Some(200) },
                SpritePhase { duration_min: Some(150), duration_max: Some(250) },
            ],
        };
        let mut buf = Vec::new();
        anim.encode(&mut buf).unwrap();
        let parsed = SpriteAnimation::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.synchronized, Some(true));
        assert_eq!(parsed.sprite_phase.len(), 2);
        assert_eq!(parsed.sprite_phase[0].duration_min, Some(100));
        assert_eq!(parsed.loop_type, Some(0));
    }

    #[test]
    fn sprite_info_roundtrip_minimal() {
        let s = SpriteInfo {
            pattern_width: Some(1),
            pattern_height: Some(2),
            pattern_depth: Some(3),
            layers: Some(1),
            sprite_id: vec![100, 101, 102],
            animation: None,
            bounding_square: Some(64),
            is_opaque: Some(true),
            bounding_box_per_direction: vec![],
        };
        let mut buf = Vec::new();
        s.encode(&mut buf).unwrap();
        let parsed = SpriteInfo::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.sprite_id, vec![100, 101, 102]);
        assert_eq!(parsed.is_opaque, Some(true));
        assert_eq!(parsed.layers, Some(1));
    }

    #[test]
    fn appearance_box_roundtrip() {
        let b = AppearanceBox {
            x: Some(0),
            y: Some(0),
            width: Some(64),
            height: Some(128),
        };
        let mut buf = Vec::new();
        b.encode(&mut buf).unwrap();
        let parsed = AppearanceBox::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.width, Some(64));
        assert_eq!(parsed.height, Some(128));
    }

    #[test]
    fn appearance_flag_bank_waypoints() {
        let b = AppearanceFlagBank { waypoints: Some(7) };
        let mut buf = Vec::new();
        b.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagBank::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.waypoints, Some(7));
    }

    #[test]
    fn appearance_flag_write_roundtrip() {
        let w = AppearanceFlagWrite {
            max_text_length: Some(140),
        };
        let mut buf = Vec::new();
        w.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagWrite::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.max_text_length, Some(140));
    }

    #[test]
    fn appearance_flag_write_once_roundtrip() {
        let w = AppearanceFlagWriteOnce {
            max_text_length_once: Some(255),
        };
        let mut buf = Vec::new();
        w.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagWriteOnce::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.max_text_length_once, Some(255));
    }

    #[test]
    fn appearance_flag_height_elevation_roundtrip() {
        let h = AppearanceFlagHeight { elevation: Some(8) };
        let mut buf = Vec::new();
        h.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagHeight::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.elevation, Some(8));
    }

    #[test]
    fn appearance_flag_shift_roundtrip() {
        let s = AppearanceFlagShift { x: Some(5), y: Some(10) };
        let mut buf = Vec::new();
        s.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagShift::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.x, Some(5));
        assert_eq!(parsed.y, Some(10));
    }

    #[test]
    fn appearance_flag_default_action_roundtrip() {
        let a = AppearanceFlagDefaultAction {
            action: Some(PlayerAction::Use as i32),
        };
        let mut buf = Vec::new();
        a.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagDefaultAction::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.action, Some(2));
    }

    #[test]
    fn appearance_flag_hook_direction_roundtrip() {
        let h = AppearanceFlagHook {
            direction: Some(HookType::South as i32),
        };
        let mut buf = Vec::new();
        h.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagHook::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.direction, Some(1));
    }

    #[test]
    fn appearance_flag_changed_to_expire_roundtrip() {
        let c = AppearanceFlagChangedToExpire {
            former_object_typeid: Some(1234),
        };
        let mut buf = Vec::new();
        c.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagChangedToExpire::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.former_object_typeid, Some(1234));
    }

    #[test]
    fn appearance_flag_lenshelp_roundtrip() {
        let l = AppearanceFlagLenshelp { id: Some(99) };
        let mut buf = Vec::new();
        l.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagLenshelp::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.id, Some(99));
    }

    #[test]
    fn appearance_flag_proficiency_roundtrip() {
        let p = AppearanceFlagProficiency {
            proficiency_id: Some(3),
        };
        let mut buf = Vec::new();
        p.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagProficiency::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.proficiency_id, Some(3));
    }

    #[test]
    fn appearance_flag_automap_color_roundtrip() {
        let a = AppearanceFlagAutomap { color: Some(0xFF0000) };
        let mut buf = Vec::new();
        a.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagAutomap::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.color, Some(0xFF0000));
    }

    #[test]
    fn appearance_flag_cyclopedia_roundtrip() {
        let c = AppearanceFlagCyclopedia {
            cyclopedia_type: Some(2),
        };
        let mut buf = Vec::new();
        c.encode(&mut buf).unwrap();
        let parsed = AppearanceFlagCyclopedia::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.cyclopedia_type, Some(2));
    }

    #[test]
    fn enum_player_profession_negatives() {
        assert_eq!(PlayerProfession::Any as i32, -1);
        assert_eq!(PlayerProfession::None as i32, 0);
        assert_eq!(PlayerProfession::Knight as i32, 1);
        assert_eq!(PlayerProfession::Promoted as i32, 10);
    }

    #[test]
    fn enum_fixed_frame_group_values() {
        assert_eq!(FixedFrameGroup::OutfitIdle as i32, 0);
        assert_eq!(FixedFrameGroup::OutfitMoving as i32, 1);
        assert_eq!(FixedFrameGroup::ObjectInitial as i32, 2);
    }

    #[test]
    fn kv_value_wrapper_roundtrip_double() {
        use kv::value_wrapper::Value;
        let v = kv::ValueWrapper {
            value: Some(Value::DoubleValue(std::f64::consts::PI)),
        };
        let mut buf = Vec::new();
        v.clone().encode(&mut buf).unwrap();
        let parsed = kv::ValueWrapper::decode(buf.as_slice()).unwrap();
        match parsed.value {
            Some(Value::DoubleValue(d)) => assert!((d - std::f64::consts::PI).abs() < 1e-12),
            other => panic!("esperava DoubleValue, recebi {:?}", other),
        }
    }

    #[test]
    fn kv_array_value_with_multiple_entries() {
        use kv::value_wrapper::Value;
        let arr = kv::ArrayType {
            values: vec![
                kv::ValueWrapper { value: Some(Value::IntValue(1)) },
                kv::ValueWrapper { value: Some(Value::IntValue(2)) },
                kv::ValueWrapper { value: Some(Value::StrValue("three".into())) },
            ],
        };
        let v = kv::ValueWrapper { value: Some(Value::ArrayValue(arr)) };
        let mut buf = Vec::new();
        v.clone().encode(&mut buf).unwrap();
        let parsed = kv::ValueWrapper::decode(buf.as_slice()).unwrap();
        match parsed.value {
            Some(Value::ArrayValue(a)) => assert_eq!(a.values.len(), 3),
            other => panic!("esperava ArrayValue, recebi {:?}", other),
        }
    }

    #[test]
    fn kv_map_type_roundtrip() {
        use kv::value_wrapper::Value;
        let map = kv::MapType {
            items: vec![
                kv::KeyValuePair {
                    key: "name".into(),
                    value: Some(kv::ValueWrapper { value: Some(Value::StrValue("Bob".into())) }),
                },
                kv::KeyValuePair {
                    key: "level".into(),
                    value: Some(kv::ValueWrapper { value: Some(Value::IntValue(50)) }),
                },
            ],
        };
        let mut buf = Vec::new();
        map.encode(&mut buf).unwrap();
        let parsed = kv::MapType::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.items[0].key, "name");
    }

    #[test]
    fn kv_value_wrapper_none_value_decodes_to_none() {
        let v = kv::ValueWrapper { value: None };
        let mut buf = Vec::new();
        v.encode(&mut buf).unwrap();
        // Empty encoding
        assert!(buf.is_empty());
        let parsed = kv::ValueWrapper::decode(buf.as_slice()).unwrap();
        assert!(parsed.value.is_none());
    }

    #[test]
    fn appearance_flags_partial_roundtrip_preserves_only_set_fields() {
        let mut f = AppearanceFlags::default();
        f.cumulative = Some(true);
        f.take = Some(true);
        f.show_off_socket = Some(false);
        let mut buf = Vec::new();
        f.encode(&mut buf).unwrap();
        let parsed = AppearanceFlags::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.cumulative, Some(true));
        assert_eq!(parsed.take, Some(true));
        assert_eq!(parsed.show_off_socket, Some(false));
        // outros campos seguem None
        assert_eq!(parsed.container, None);
        assert_eq!(parsed.liquidcontainer, None);
    }

    #[test]
    fn special_meaning_appearance_ids_partial_roundtrip() {
        let s = SpecialMeaningAppearanceIds {
            gold_coin_id: Some(2148),
            platinum_coin_id: None,
            crystal_coin_id: None,
            tibia_coin_id: Some(24774),
            stamped_letter_id: None,
            supply_stash_id: None,
            reward_chest_id: None,
        };
        let mut buf = Vec::new();
        s.encode(&mut buf).unwrap();
        let parsed = SpecialMeaningAppearanceIds::decode(buf.as_slice()).unwrap();
        assert_eq!(parsed.gold_coin_id, Some(2148));
        assert_eq!(parsed.tibia_coin_id, Some(24774));
        assert_eq!(parsed.platinum_coin_id, None);
    }
}
