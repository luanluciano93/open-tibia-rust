//! Items as bytes: the `attributes` of the item tables and the `data` of
//! `tile_store`.
//!
//! C++ `Item::serializeAttr`, `Item::readAttr` and `IOMapSerialize::saveItem`.

use crate::enums::item::ItemDecayState;
use crate::items::item::{AttributeValue, Item, ItemAttribute, ItemBehavior, MAX_ITEM_TIER};
use crate::network::message::{decode_cp1252, encode_cp1252};
use crate::utils::constants::MAX_CONTAINER_DEPTH;

/// `AttrTypes_t`.
mod tag {
    pub const END: u8 = 0;
    pub const STORE: u8 = 1;
    pub const ACTION_ID: u8 = 4;
    pub const UNIQUE_ID: u8 = 5;
    pub const TELE_DEST: u8 = 8;
    pub const DEPOT_ID: u8 = 10;
    pub const RUNE_CHARGES: u8 = 12;
    pub const HOUSE_DOOR_ID: u8 = 14;
    pub const COUNT: u8 = 15;
    pub const DURATION: u8 = 16;
    pub const DECAYING_STATE: u8 = 17;
    pub const WRITTEN_DATE: u8 = 18;
    pub const SLEEPER_GUID: u8 = 20;
    pub const SLEEP_START: u8 = 21;
    pub const CHARGES: u8 = 22;
    pub const CONTAINER_ITEMS: u8 = 23;
    pub const OLD_CUSTOM: u8 = 37;
    pub const TIER: u8 = 40;
    pub const CUSTOM: u8 = 41;
}

/// `ItemAttribute`s that are texts, with their tags.
const TEXTS: [(u8, ItemAttribute); 8] = [
    (6, ItemAttribute::Text),
    (19, ItemAttribute::Writer),
    (7, ItemAttribute::Description),
    (24, ItemAttribute::Name),
    (25, ItemAttribute::Article),
    (26, ItemAttribute::PluralName),
    (34, ItemAttribute::Special),
    (42, ItemAttribute::StoreInboxCategory),
];

#[derive(Clone, Copy)]
enum Width {
    U8,
    I8,
    U16,
    I32,
    U32,
}

/// `ItemAttribute`s that are numbers, with their tags.
const NUMBERS: [(u8, ItemAttribute, Width); 13] = [
    (27, ItemAttribute::Weight, Width::U32),
    (28, ItemAttribute::Attack, Width::I32),
    (29, ItemAttribute::Defense, Width::I32),
    (30, ItemAttribute::ExtraDefense, Width::I32),
    (35, ItemAttribute::ImbuementSlot, Width::I32),
    (36, ItemAttribute::OpenContainer, Width::U8),
    (31, ItemAttribute::Armor, Width::I32),
    (32, ItemAttribute::HitChance, Width::I8),
    (33, ItemAttribute::ShootRange, Width::U8),
    (38, ItemAttribute::QuickLootContainer, Width::U32),
    (39, ItemAttribute::Amount, Width::U16),
    (43, ItemAttribute::Owner, Width::U32),
    (44, ItemAttribute::ObtainContainer, Width::U32),
];

/// Little-endian reader (C++ `PropStream`). `None` when the bytes run out.
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn i64(&mut self) -> Option<i64> {
        self.array().map(i64::from_le_bytes)
    }

    fn string(&mut self) -> Option<String> {
        let length = self.u16()?;
        self.take(length.into()).map(decode_cp1252)
    }

    /// A text with a longer length in front.
    pub fn long_string(&mut self) -> Option<String> {
        let length = self.u32()?;
        self.take(length as usize).map(decode_cp1252)
    }

    fn number(&mut self, width: Width) -> Option<i64> {
        Some(match width {
            Width::U8 => self.u8()?.into(),
            Width::I8 => i8::from_le_bytes(self.array()?).into(),
            Width::U16 => self.u16()?.into(),
            Width::I32 => i32::from_le_bytes(self.array()?).into(),
            Width::U32 => self.u32()?.into(),
        })
    }

    fn custom_value(&mut self) -> Option<AttributeValue> {
        Some(match self.u8()? {
            1 => AttributeValue::String(self.string()?),
            2 => AttributeValue::Int(self.i64()?),
            3 => AttributeValue::Float(f64::from_le_bytes(self.array()?)),
            4 => AttributeValue::Bool(self.u8()? != 0),
            _ => return None,
        })
    }
}

fn write_string(out: &mut Vec<u8>, text: &str) {
    let mut bytes = encode_cp1252(text);
    bytes.truncate(u16::MAX.into());
    out.extend((bytes.len() as u16).to_le_bytes());
    out.extend(bytes);
}

fn write_number(out: &mut Vec<u8>, value: i64, width: Width) {
    match width {
        Width::U8 | Width::I8 => out.push(value as u8),
        Width::U16 => out.extend((value as u16).to_le_bytes()),
        Width::I32 | Width::U32 => out.extend((value as u32).to_le_bytes()),
    }
}

fn write_custom_value(out: &mut Vec<u8>, value: &AttributeValue) {
    match value {
        AttributeValue::String(text) => {
            out.push(1);
            write_string(out, text);
        }
        AttributeValue::Int(number) => {
            out.push(2);
            out.extend(number.to_le_bytes());
        }
        AttributeValue::Float(number) => {
            out.push(3);
            out.extend(number.to_le_bytes());
        }
        AttributeValue::Bool(yes) => out.extend([4, u8::from(*yes)]),
    }
}

/// What comes after the attributes of an item.
enum Rest {
    Nothing,
    /// This many items inside.
    Contents(u32),
}

impl Item {
    /// The attributes of an item, without the type and the content.
    pub fn attributes_blob(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_attributes(&mut out);
        out
    }

    /// False when the blob is broken; what came before the fault is kept.
    pub fn apply_attributes_blob(&mut self, blob: &[u8]) -> bool {
        matches!(self.read_attributes(&mut Reader::new(blob)), Some(Rest::Nothing))
    }

    /// The whole item, with what is inside.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend(self.type_id.to_le_bytes());
        self.write_attributes(out);
        if let Some(container) = &self.container {
            out.push(tag::CONTAINER_ITEMS);
            out.extend((container.items.len() as u32).to_le_bytes());
            for item in container.items.iter().rev() {
                item.write_to(out);
            }
        }
        out.push(tag::END);
    }

    pub fn read_from(reader: &mut Reader) -> Option<Self> {
        Self::read_inside(reader, 0)
    }

    fn read_inside(reader: &mut Reader, depth: usize) -> Option<Self> {
        if depth > MAX_CONTAINER_DEPTH {
            return None;
        }
        let mut item = Self::new(0, reader.u16()?);
        if let Rest::Contents(count) = item.read_attributes(reader)? {
            let mut items = Vec::new();
            for _ in 0..count {
                items.push(Self::read_inside(reader, depth + 1)?);
            }
            items.reverse();
            if let Some(container) = item.ensure_container() {
                container.items = items;
            }
            if reader.u8()? != tag::END {
                return None;
            }
        }
        Some(item)
    }

    fn write_attributes(&self, out: &mut Vec<u8>) {
        if let ItemBehavior::Bed { sleeper_guid, sleep_start, .. } = self.behavior {
            for (tag, value) in [(tag::SLEEPER_GUID, sleeper_guid), (tag::SLEEP_START, sleep_start as u32)] {
                if value != 0 {
                    out.push(tag);
                    out.extend(value.to_le_bytes());
                }
            }
        }
        let number = |attribute| self.get_attribute_int(attribute).filter(|value| *value != 0);
        if let Some(time) = number(ItemAttribute::Store) {
            out.push(tag::STORE);
            out.extend(time.to_le_bytes());
        }
        if self.is_stackable() || self.fluid_type != 0 {
            let count = if self.is_stackable() { self.count } else { self.fluid_type.into() };
            out.extend([tag::COUNT, count.min(u8::MAX.into()) as u8]);
        }
        if self.charges != 0 {
            out.push(tag::CHARGES);
            out.extend(self.charges.to_le_bytes());
        }
        if self.action_id != 0 {
            out.push(tag::ACTION_ID);
            out.extend(self.action_id.to_le_bytes());
        }
        if let Some(date) = number(ItemAttribute::Date) {
            out.push(tag::WRITTEN_DATE);
            out.extend(date.to_le_bytes());
        }
        if self.duration > 0 {
            out.push(tag::DURATION);
            out.extend(self.duration.to_le_bytes());
        }
        if matches!(self.decay_state, ItemDecayState::True | ItemDecayState::Pending) {
            out.extend([tag::DECAYING_STATE, self.decay_state as u8]);
        }
        if self.tier != 0 {
            out.extend([tag::TIER, self.tier]);
        }
        for (tag, attribute) in TEXTS {
            if let Some(text) = self.get_attribute_string(attribute).filter(|text| !text.is_empty()) {
                out.push(tag);
                write_string(out, text);
            }
        }
        for (tag, attribute, width) in NUMBERS {
            if let Some(value) = self.get_attribute_int(attribute) {
                out.push(tag);
                write_number(out, value, width);
            }
        }
        if !self.custom_attributes.is_empty() {
            let mut custom: Vec<_> = self.custom_attributes.iter().collect();
            custom.sort_by_key(|(key, _)| *key);
            out.push(tag::CUSTOM);
            out.extend((custom.len() as u64).to_le_bytes());
            for (key, value) in custom {
                write_string(out, key);
                write_custom_value(out, value);
            }
        }
    }

    fn read_attributes(&mut self, reader: &mut Reader) -> Option<Rest> {
        while !reader.is_empty() {
            let tag = reader.u8()?;
            if let Some((_, attribute)) = TEXTS.into_iter().find(|(text, _)| *text == tag) {
                self.set_attribute_string(attribute, reader.string()?);
                continue;
            }
            if let Some((_, attribute, width)) = NUMBERS.into_iter().find(|(number, ..)| *number == tag) {
                self.set_attribute_int(attribute, reader.number(width)?);
                continue;
            }
            match tag {
                tag::END => break,
                tag::CONTAINER_ITEMS => return Some(Rest::Contents(reader.u32()?)),
                tag::STORE => self.set_attribute_int(ItemAttribute::Store, reader.i64()?),
                tag::WRITTEN_DATE => self.set_attribute_int(ItemAttribute::Date, reader.i64()?),
                tag::COUNT | tag::RUNE_CHARGES => self.set_sub_type(reader.u8()?.into()),
                tag::CHARGES => self.charges = reader.u16()?,
                tag::ACTION_ID => self.action_id = reader.u16()?,
                tag::UNIQUE_ID => self.claim_unique_id(reader.u16()?),
                tag::DURATION => self.duration = i32::from_le_bytes(reader.array()?),
                tag::DECAYING_STATE => {
                    if reader.u8()? != 0 {
                        self.decay_state = ItemDecayState::Pending;
                    }
                }
                tag::TIER => self.tier = reader.u8()?.min(MAX_ITEM_TIER),
                tag::SLEEPER_GUID | tag::SLEEP_START => {
                    let value = reader.u32()?;
                    if let ItemBehavior::Bed { sleeper_guid, sleep_start, .. } = &mut self.behavior {
                        match tag {
                            tag::SLEEPER_GUID => *sleeper_guid = value,
                            _ => *sleep_start = value.into(),
                        }
                    }
                }
                tag::CUSTOM | tag::OLD_CUSTOM => {
                    let count = u64::from_le_bytes(reader.array()?);
                    for _ in 0..count {
                        let key = reader.string()?;
                        self.custom_attributes.insert(key, reader.custom_value()?);
                    }
                }
                // The map file tells these.
                tag::DEPOT_ID => drop(reader.take(2)?),
                tag::HOUSE_DOOR_ID => drop(reader.take(1)?),
                tag::TELE_DEST => drop(reader.take(5)?),
                _ => return None,
            }
        }
        Some(Rest::Nothing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item_type::{use_item_types, ItemType};

    const BAG: u16 = 2853;
    const COIN: u16 = 3031;
    const SWORD: u16 = 3264;

    fn use_types() {
        let kind = |id| ItemType { id, ..ItemType::default() };
        let (mut bag, mut coin) = (kind(BAG), kind(COIN));
        bag.flags.container = true;
        coin.flags.stackable = true;
        use_item_types([bag, coin, kind(SWORD)]);
    }

    fn full_sword() -> Item {
        let mut sword = Item::new(0, SWORD);
        sword.action_id = 1000;
        sword.charges = 300;
        sword.duration = 77_000;
        sword.tier = 5;
        for (index, (_, attribute)) in TEXTS.into_iter().enumerate() {
            sword.set_attribute_string(attribute, format!("João {index}"));
        }
        for (index, (_, attribute, _)) in NUMBERS.into_iter().enumerate() {
            sword.set_attribute_int(attribute, index as i64 + 1);
        }
        sword.set_attribute_int(ItemAttribute::HitChance, -7);
        sword.set_attribute_int(ItemAttribute::Store, 1_700_000_000);
        sword.set_attribute_int(ItemAttribute::Date, 1_700_000_001);
        sword.set_imbuement(2, 17, 72_000);
        for (key, value) in [
            ("a", AttributeValue::Bool(true)),
            ("b", AttributeValue::Float(1.5)),
            ("c", AttributeValue::String("x".into())),
        ] {
            sword.custom_attributes.insert(key.into(), value);
        }
        sword
    }

    fn assert_same(left: &Item, right: &Item) {
        assert_eq!(left.attributes, right.attributes);
        assert_eq!(left.custom_attributes, right.custom_attributes);
        assert_eq!(
            (left.action_id, left.charges, left.duration, left.tier),
            (right.action_id, right.charges, right.duration, right.tier)
        );
    }

    #[test]
    fn every_attribute_comes_back() {
        use_types();
        let sword = full_sword();
        let mut read = Item::new(0, SWORD);
        assert!(read.apply_attributes_blob(&sword.attributes_blob()));
        assert_same(&read, &sword);
        assert_eq!(read.get_imbuement(2), Some((17, 72_000)));
    }

    #[test]
    fn a_container_comes_back_with_what_is_inside() {
        use_types();
        let mut inner = Item::new(0, BAG);
        inner.ensure_container().expect("bag").items = vec![full_sword()];
        let mut coins = Item::new(0, COIN);
        coins.count = 55;
        let mut bag = Item::new(0, BAG);
        bag.ensure_container().expect("bag").items = vec![coins, inner];

        let mut bytes = Vec::new();
        bag.write_to(&mut bytes);
        let mut reader = Reader::new(&bytes);
        let read = Item::read_from(&mut reader).expect("item");
        assert!(reader.is_empty());
        let items = &read.container.as_ref().expect("bag").items;
        assert_eq!((items[0].type_id, items[0].count), (COIN, 55));
        assert_same(&items[1].container.as_ref().expect("bag").items[0], &full_sword());
    }

    /// Bytes laid out by hand after C++ `Item::serializeAttr`.
    #[test]
    fn the_layout_is_the_one_of_crystal() {
        use_types();
        let mut sword = Item::new(0, SWORD);
        sword.action_id = 0x1234;
        sword.set_attribute_string(ItemAttribute::Text, "é".into());
        sword.set_imbuement(0, 3, 2);
        let mut expected = vec![4, 0x34, 0x12, 6, 1, 0, 0xE9, 41, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0];
        expected.extend(b"500");
        expected.push(2);
        expected.extend((2i64 << 8 | 3).to_le_bytes());
        assert_eq!(sword.attributes_blob(), expected);
    }

    #[test]
    fn broken_bytes_are_refused() {
        use_types();
        let mut item = Item::new(0, SWORD);
        assert!(item.apply_attributes_blob(&[]));
        assert!(!item.apply_attributes_blob(&[0xEF]), "unknown tag");
        assert!(!item.apply_attributes_blob(&[6, 9, 0, b'a']), "text cut short");
        let blob = full_sword().attributes_blob();
        assert!(!item.apply_attributes_blob(&blob[..blob.len() - 1]));
        assert!(Item::read_from(&mut Reader::new(&[1])).is_none());
    }
}
