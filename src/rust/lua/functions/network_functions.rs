//! Lua bindings for NetworkMessage class.
//!
//! Maps to C++ `src/lua/functions/core/network/network_message_functions.cpp`.
//! The same class reads what a client sent to `onRecvbyte` and builds what a
//! script sends back.

use mlua::prelude::*;

use super::item_methods::{number, unsigned};
use crate::game::game::WorldToPlayerMessage;
use crate::lua::functions::item_ref;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world;
use crate::network::message::{decode_cp1252, encode_cp1252};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::add_item_with_item;
use crate::utils::definitions::Position;

/// C++ leaves room for the headers before the body; scripts count from here.
const INITIAL_BUFFER_POSITION: usize = 7;
/// C++ `MAX_BODY_LENGTH`: what does not fit is left out.
const MAX_BODY_LENGTH: usize = 65_500 - 7 - 4 - 8;

#[derive(Default)]
pub struct LuaNetworkMessage {
    body: Vec<u8>,
    /// Next byte to read or write, from the start of the body.
    position: usize,
}

impl LuaNetworkMessage {
    /// A message received from a client.
    pub fn new(body: Vec<u8>) -> Self {
        Self { body, position: 0 }
    }

    /// How many bytes were read or written.
    pub fn position(&self) -> usize {
        self.position
    }

    /// The next bytes, or `None` when the message ends before.
    fn read(&mut self, count: usize) -> Option<&[u8]> {
        let end = self.position.checked_add(count)?;
        let bytes = self.body.get(self.position..end);
        if bytes.is_none() {
            tracing::error!(
                "NetworkMessage: {count} bytes wanted at {} of {}",
                self.position,
                self.body.len()
            );
            return None;
        }
        self.position = end;
        bytes
    }

    /// Little endian number, 0 past the end.
    fn read_number(&mut self, size: usize) -> u64 {
        let bytes = self.read(size).unwrap_or_default();
        bytes.iter().rev().fold(0, |value, byte| value << 8 | u64::from(*byte))
    }

    fn write(&mut self, bytes: &[u8]) {
        if self.position + bytes.len() >= MAX_BODY_LENGTH {
            tracing::error!("NetworkMessage: no room for {} bytes at {}", bytes.len(), self.position);
            return;
        }
        let end = self.position + bytes.len();
        if self.body.len() < end {
            self.body.resize(end, 0);
        }
        self.body[self.position..end].copy_from_slice(bytes);
        self.position = end;
    }

    fn write_string(&mut self, text: &str) {
        let text = encode_cp1252(text);
        if self.position + text.len() + 2 >= MAX_BODY_LENGTH {
            tracing::error!("NetworkMessage: no room for a text of {} bytes", text.len());
            return;
        }
        self.write(&(text.len() as u16).to_le_bytes());
        self.write(&text);
    }
}

impl mlua::UserData for LuaNetworkMessage {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        for (name, size) in [("getByte", 1), ("getU16", 2), ("getU32", 4), ("getU64", 8)] {
            methods.add_method_mut(name, move |_, msg, ()| Ok(msg.read_number(size)));
        }
        methods.add_method_mut("getString", |_, msg, ()| {
            let length = msg.read_number(2) as usize;
            Ok(msg.read(length).map(decode_cp1252).unwrap_or_default())
        });
        methods.add_method_mut("getPosition", |_, msg, ()| {
            let (x, y, z) = (msg.read_number(2), msg.read_number(2), msg.read_number(1));
            Ok(Position::new(x as u16, y as u16, z as u8))
        });
        methods.add_method("getLength", |_, msg, ()| Ok(msg.body.len()));
        methods.add_method("getBufferPosition", |_, msg, ()| Ok(msg.position + INITIAL_BUFFER_POSITION));

        for (name, size) in [("addByte", 1), ("addU16", 2), ("addU32", 4), ("addU64", 8)] {
            let max = u64::MAX >> (64 - 8 * size);
            methods.add_method_mut(name, move |_, msg, value: LuaValue| {
                msg.write(&unsigned(&value, max).to_le_bytes()[..size]);
                Ok(true)
            });
        }
        for (name, size) in [("add8", 1), ("add16", 2), ("add32", 4), ("add64", 8)] {
            methods.add_method_mut(name, move |_, msg, value: LuaValue| {
                msg.write(&number(&value).unwrap_or(0).to_le_bytes()[..size]);
                Ok(true)
            });
        }
        // networkMessage:addString(string[, function]), the function only for the log
        methods.add_method_mut("addString", |lua, msg, (text, _): (LuaValue, LuaValue)| {
            let text = lua.coerce_string(text)?;
            msg.write_string(&text.map(|text| text.to_string_lossy()).unwrap_or_default());
            Ok(true)
        });
        methods.add_method_mut("addPosition", |_, msg, position: Position| {
            msg.write(&position.x.to_le_bytes());
            msg.write(&position.y.to_le_bytes());
            msg.write(&[position.z]);
            Ok(true)
        });
        // The binding of C++ always writes 4 decimals.
        methods.add_method_mut("addDouble", |_, msg, value: Option<f64>| {
            msg.write(&[4]);
            let value = value.unwrap_or(0.0) * 10_000.0 + f64::from(i32::MAX);
            msg.write(&(value as u32).to_le_bytes());
            Ok(true)
        });
        // networkMessage:addItem(item, player)
        methods.add_method_mut("addItem", |_, msg, (item, player): (LuaValue, LuaValue)| {
            let LuaValue::Table(item) = &item else {
                tracing::error!("NetworkMessage:addItem: item not found");
                return Ok(None);
            };
            if player_of(&player).is_none() {
                tracing::error!("NetworkMessage:addItem: player not found");
                return Ok(None);
            }
            let mut packet = OutputMessage::new();
            add_item_with_item(&mut packet, &item_ref::snapshot(item));
            msg.write(packet.as_bytes());
            Ok(Some(true))
        });

        methods.add_method_mut("reset", |_, msg, ()| {
            *msg = Self::default();
            Ok(true)
        });
        methods.add_method_mut("skipBytes", |_, msg, count: LuaValue| {
            let count = number(&count).unwrap_or(0) as isize;
            msg.position = msg.position.saturating_add_signed(count);
            Ok(true)
        });
        // networkMessage:sendToPlayer(player)
        methods.add_method("sendToPlayer", |_, msg, player: LuaValue| {
            let Some(player) = player_of(&player) else {
                tracing::error!("NetworkMessage:sendToPlayer: player not found");
                return Ok(None);
            };
            let message = WorldToPlayerMessage::RawMessage { data: msg.body.clone().into() };
            with_world(|world| world.send_to_player(player, message));
            Ok(Some(true))
        });
        // The garbage collector frees it.
        methods.add_method("delete", |_, _, ()| Ok(()));
    }
}

fn player_of(value: &LuaValue) -> Option<u32> {
    let player = value.as_userdata()?.borrow::<LuaPlayerRef>().ok()?.0;
    with_world(|world| world.players.contains_key(&player)).filter(|exists| *exists).map(|_| player)
}

pub fn register_network_message(lua: &Lua) -> LuaResult<()> {
    let create = lua.create_function(|_, ()| Ok(LuaNetworkMessage::default()))?;
    lua.globals().set("NetworkMessage", create)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::functions::item_methods::tests::{run, with_script, BAG, PLAYER};

    #[test]
    fn a_message_is_written_and_reaches_the_client() {
        with_script(|lua, world| {
            let (sender, mut sent) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(PLAYER, sender);
            run(
                lua,
                r#"
                local msg = NetworkMessage()
                assert(msg:getLength() == 0 and msg:getBufferPosition() == 7)
                assert(msg:addByte(300) and msg:addU16(-1) and msg:add8(-2) and msg:add16(-2))
                assert(msg:addU32(0xDEADBEEF) and msg:add64(-1))
                assert(msg:addString("é", "a script") and msg:addString(12))
                assert(msg:addPosition(Position(258, 3, 7)) and msg:addDouble(1.5))
                assert(msg:getLength() == 35 and msg:getBufferPosition() == 42)
                assert(msg:getByte() == 0, "there is nothing after what was written")
                msg:addItem(player:getSlotItem(CONST_SLOT_BACKPACK), player)
                assert(msg:addItem(nil, player) == nil and msg:sendToPlayer(nil) == nil)
                assert(msg:sendToPlayer(player) and msg:reset() and msg:getLength() == 0)
                "#,
            );
            let WorldToPlayerMessage::RawMessage { data } = sent.try_recv().unwrap() else {
                panic!("not a message of a script");
            };
            assert_eq!(data[..6], [0xFF, 0, 0, 0xFE, 0xFE, 0xFF]);
            assert_eq!(data[6..10], 0xDEAD_BEEF_u32.to_le_bytes());
            assert_eq!(data[10..18], [0xFF; 8]);
            assert_eq!(data[18..25], [1, 0, 0xE9, 2, 0, b'1', b'2']);
            assert_eq!(data[25..30], [2, 1, 3, 0, 7]);
            assert_eq!(data[31..35], (i32::MAX as u32 + 15_000).to_le_bytes());
            assert_eq!(data[35..37], BAG.to_le_bytes());
        });
    }

    #[test]
    fn a_short_message_reads_as_zeros() {
        let lua = Lua::new();
        let body = vec![7, 2, 0, b'o', 0xE9, 1, 0, 2, 0, 3, 9];
        lua.globals().set("msg", LuaNetworkMessage::new(body)).unwrap();
        let script = r#"
            assert(msg:getByte() == 7 and msg:getString() == "oé")
            local position = msg:getPosition()
            assert(position.x == 1 and position.y == 2 and position.z == 3)
            assert(msg:getU32() == 0, "one byte is not enough")
            assert(msg:getByte() == 9 and msg:getByte() == 0)
            assert(msg:getLength() - (msg:getBufferPosition() - 7) == 0)
            msg:skipBytes(-1)
            assert(msg:getByte() == 9)
            msg:skipBytes(-100)
            assert(msg:getByte() == 7 and msg:getString() == "oé")
        "#;
        lua.load(script).exec().unwrap_or_else(|error| panic!("{error}"));
    }
}
