//! NPC struct and NPC type.
//!
//! Maps to C++ `src/creatures/npcs/npc.hpp` and `npcs.hpp`.

use crate::items::item_type::get_item_type;
use crate::lua::functions::game_functions::parse_outfit;
use crate::utils::definitions::{CreatureId, LightInfo, Outfit, Position};
use mlua::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

pub const ITEM_GOLD_COIN: u16 = 3031;

const DEFAULT_SPEED: u16 = 55;
const DEFAULT_HEALTH: i32 = 100;
const DEFAULT_WALK_INTERVAL_MS: u32 = 2000;
const DEFAULT_WALK_RADIUS: i32 = 10;

const SPEECHBUBBLE_NORMAL: u8 = 1;
pub const SPEECHBUBBLE_TRADE: u8 = 2;
pub const SPEECHBUBBLE_QUESTTRADER: u8 = 4;
pub const SPEECHBUBBLE_TRAVELER: u8 = 5;

/// One line of a shop (C++ `ShopBlock`). A price of zero means that the NPC
/// does not sell, or does not buy, the item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShopBlock {
    pub item_id: u16,
    pub name: String,
    pub sub_type: i32,
    pub buy_price: u32,
    pub sell_price: u32,
    pub storage_key: i32,
    pub storage_value: i32,
}

fn number<T: FromLua + Default>(table: &LuaTable, keys: &[&str]) -> T {
    keys.iter()
        .find_map(|&key| table.raw_get::<Option<T>>(key).ok().flatten())
        .unwrap_or_default()
}

impl ShopBlock {
    /// A line of `npcConfig.shop`, or of the table of `openShopWindowTable`.
    pub fn from_lua(table: &LuaTable) -> Self {
        let item_id = number(table, &["clientId", "clientid"]);
        let mut name: String = number(table, &["itemName", "itemname"]);
        if name.is_empty() {
            name = get_item_type(item_id).map(|it| it.name.clone()).unwrap_or_default();
        }
        Self {
            item_id,
            name,
            sub_type: number(table, &["subType", "subtype", "count"]),
            buy_price: number(table, &["buyPrice", "buy"]),
            sell_price: number(table, &["sellPrice", "sell"]),
            storage_key: number(table, &["storageKey", "storagekey"]),
            storage_value: number(table, &["storageValue", "storagevalue"]),
        }
    }
}

/// What a script registered with `Game.createNpcType` (C++ `NpcType`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcType {
    /// Key in `__npcTypes`, where the callbacks are.
    pub type_name: String,
    pub name: String,
    /// How it is called when looked at.
    pub description: String,
    pub currency: u16,
    pub speech_bubble: u8,
    pub shop: Vec<ShopBlock>,
    pub dialog_options: Vec<(u8, String)>,
    /// Sentence, and whether it is yelled.
    pub voices: Vec<(String, bool)>,
    pub yell_interval_ms: u32,
    pub yell_chance: u32,
    pub health: i32,
    pub speed: u16,
    pub outfit: Outfit,
    pub light: LightInfo,
    /// How often it takes a step, and how far from home. Zero is never.
    pub walk_interval_ms: u32,
    pub walk_radius: i32,
    /// Whether it takes stairs and teleports.
    pub floor_change: bool,
}

impl NpcType {
    fn unknown(type_name: &str) -> Self {
        Self {
            type_name: type_name.to_string(),
            name: type_name.to_string(),
            description: type_name.to_string(),
            currency: ITEM_GOLD_COIN,
            speech_bubble: SPEECHBUBBLE_NORMAL,
            health: DEFAULT_HEALTH,
            speed: DEFAULT_SPEED,
            walk_interval_ms: DEFAULT_WALK_INTERVAL_MS,
            walk_radius: DEFAULT_WALK_RADIUS,
            ..Self::default()
        }
    }

    /// The registered type of this name, in any letter case.
    pub fn find(lua: &Lua, name: &str) -> Self {
        let registry = lua.globals().get::<LuaTable>("__npcTypes").ok();
        let table = registry.as_ref().and_then(|registry| {
            if let Ok(table) = registry.get::<LuaTable>(name) {
                return Some((name.to_string(), table));
            }
            registry
                .pairs::<String, LuaTable>()
                .flatten()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
        });
        match table {
            Some((type_name, table)) => Self::from_lua(&type_name, &table),
            None => Self::unknown(name),
        }
    }

    fn from_lua(type_name: &str, table: &LuaTable) -> Self {
        let mut kind = Self::unknown(type_name);
        if let Ok(Some(name)) = table.raw_get::<Option<String>>("name") {
            kind.description.clone_from(&name);
            kind.name = name;
        }
        if let Ok(Some(description)) = table.raw_get::<Option<String>>("_nameDescription") {
            kind.description = description;
        }
        if let Ok(Some(currency)) = table.raw_get::<Option<u16>>("_currency") {
            kind.currency = currency;
        }
        for block in sequence::<LuaTable>(table, "_shopItems") {
            let block = ShopBlock::from_lua(&block);
            if !kind.shop.contains(&block) {
                kind.shop.push(block);
            }
        }
        if !kind.shop.is_empty() {
            kind.speech_bubble = SPEECHBUBBLE_TRADE;
            crate::game::item_prices::note_shop(&kind.shop);
        }
        if let Ok(Some(bubble)) = table.raw_get::<Option<u8>>("_speechBubble") {
            kind.speech_bubble = bubble;
        }
        let set = |key| table.raw_get::<Option<f64>>(key).ok().flatten();
        kind.health = set("_health").map_or(kind.health, |health| health as i32);
        kind.speed = set("_baseSpeed").map_or(kind.speed, |speed| speed as u16);
        kind.walk_interval_ms = set("_walkInterval").map_or(kind.walk_interval_ms, |ms| ms as u32);
        kind.walk_radius = set("_walkRadius").map_or(kind.walk_radius, |radius| radius as i32);
        kind.floor_change = number(table, &["_floorChange"]);
        if let Ok(outfit) = table.raw_get::<LuaTable>("outfit") {
            kind.outfit = parse_outfit(&outfit);
        }
        if let (Some(color), Some(level)) = (set("lightColor"), set("lightLevel")) {
            kind.light = LightInfo { color: color as u8, level: level as u8 };
        }
        kind.dialog_options = sequence::<LuaTable>(table, "_dialogOptions")
            .iter()
            .map(|option| (number(option, &["id"]), number(option, &["text"])))
            .collect();
        for voice in sequence::<LuaTable>(table, "_voices") {
            kind.yell_interval_ms = number(&voice, &["interval"]);
            kind.yell_chance = number(&voice, &["chance"]);
            kind.voices.push((number(&voice, &["text"]), number(&voice, &["yell"])));
        }
        if let Ok(Some(interval)) = table.raw_get::<Option<u32>>("_yellSpeedTicks") {
            kind.yell_interval_ms = interval;
        }
        if let Ok(Some(chance)) = table.raw_get::<Option<_>>("_yellChance") {
            kind.yell_chance = chance;
        }
        kind
    }
}

fn sequence<T: FromLua>(table: &LuaTable, key: &str) -> Vec<T> {
    table
        .raw_get::<LuaTable>(key)
        .map(|list| list.sequence_values().flatten().collect())
        .unwrap_or_default()
}

/// NPC in the world.
#[derive(Debug, Clone)]
pub struct Npc {
    pub creature_id: CreatureId,
    pub type_name: String,
    pub kind: Arc<NpcType>,
    pub spawn_position: Position,
    pub master_pos: Position,
    pub focus_creature: Option<CreatureId>,
    pub speech_bubble: u8,
    /// Open shop windows by player guid. The lines are empty for the ones that
    /// show the shop of the type.
    pub shop_players: HashMap<u32, Arc<Vec<ShopBlock>>>,
    /// Topic of the conversation with each player.
    pub player_interactions: HashMap<CreatureId, u16>,
    pub player_interactions_order: Vec<CreatureId>,
    pub yell_ticks_ms: u32,
    pub walk_ticks_ms: u32,
}

impl Npc {
    pub fn new(creature_id: CreatureId, kind: NpcType) -> Self {
        Self {
            creature_id,
            type_name: kind.type_name.clone(),
            speech_bubble: kind.speech_bubble,
            kind: Arc::new(kind),
            spawn_position: Position::default(),
            master_pos: Position::default(),
            focus_creature: None,
            shop_players: HashMap::new(),
            player_interactions: HashMap::new(),
            player_interactions_order: Vec::new(),
            yell_ticks_ms: 0,
            walk_ticks_ms: 0,
        }
    }

    pub fn with_spawn(mut self, position: Position) -> Self {
        self.spawn_position = position;
        self.master_pos = position;
        self
    }

    pub fn currency(&self) -> u16 {
        self.kind.currency
    }

    /// C++ `Npc::getShopItemVector`. Guid 0 stands for nobody.
    pub fn shop_for(&self, player_guid: u32) -> &[ShopBlock] {
        match self.shop_players.get(&player_guid) {
            Some(own) if player_guid != 0 && !own.is_empty() => own,
            _ => &self.kind.shop,
        }
    }

    pub fn is_interacting_with(&self, player_id: CreatureId) -> bool {
        self.player_interactions.contains_key(&player_id)
    }

    pub fn is_on_topic(&self, player_id: CreatureId, topic: u16) -> bool {
        self.player_interactions.get(&player_id) == Some(&topic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_come_from_the_registry() {
        let lua = Lua::new();
        lua.load(
            r#"__npcTypes = { ["Rashid"] = {
                _currency = 22118, _walkInterval = 0, outfit = { lookType = 146 }, _dialogOptions = { "balance" },
                _voices = { { text = "Hey!", interval = 5000, chance = 50, yell = true } },
                _shopItems = {
                    { itemName = "rope", clientId = 3003, buyPrice = 50, sellPrice = 15 },
                    { itemName = "rope", clientId = 3003, buyPrice = 50, sellPrice = 15 },
                    { itemName = "vial", clientId = 2874, subType = 1, buyPrice = 5, storageKey = 7, storageValue = 2 },
                } } }"#,
        )
        .exec()
        .unwrap();
        let kind = NpcType::find(&lua, "rashid");
        assert_eq!((kind.type_name.as_str(), kind.currency), ("Rashid", 22118));
        assert_eq!((kind.walk_interval_ms, kind.walk_radius, kind.speed), (0, 10, 55));
        assert_eq!((kind.outfit.look_type, kind.health), (146, 100));
        assert_eq!(kind.shop.len(), 2, "the same line only counts once");
        assert_eq!((kind.shop[1].sub_type, kind.shop[1].storage_key), (1, 7));
        assert_eq!(kind.speech_bubble, SPEECHBUBBLE_TRADE);
        assert_eq!((kind.yell_interval_ms, kind.yell_chance), (5000, 50));
        assert_eq!(kind.voices, [("Hey!".to_string(), true)]);

        let stranger = NpcType::find(&lua, "Nobody");
        assert_eq!((stranger.currency, stranger.speech_bubble), (ITEM_GOLD_COIN, SPEECHBUBBLE_NORMAL));
    }

    #[test]
    fn an_own_shop_hides_the_one_of_the_type() {
        let line = |item_id| ShopBlock { item_id, ..ShopBlock::default() };
        let mut npc = Npc::new(1, NpcType { shop: vec![line(1)], ..NpcType::default() });
        npc.shop_players.insert(10, Arc::new(vec![line(2)]));
        npc.shop_players.insert(11, Arc::default());
        assert_eq!(npc.shop_for(10)[0].item_id, 2);
        assert_eq!(npc.shop_for(11)[0].item_id, 1);
        assert_eq!(npc.shop_for(0)[0].item_id, 1);
    }
}
