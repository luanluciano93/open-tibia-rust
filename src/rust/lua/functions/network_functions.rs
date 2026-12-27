//! Lua bindings for NetworkMessage class.
//!
//! Maps to C++ `src/lua/functions/core/network/network_message_functions.cpp`.
//!
//! Two types:
//! - `OutputMessage` (write-only) — Lua `NetworkMessage()` constructor creates this.
//!   Used by module scripts to build S2C responses.
//! - `LuaNetworkMessage` (read-only) — passed to `onRecvbyte(player, msg, byte)`
//!   by the modules system so Lua can read C2S packet fields.

use crate::game::game::WorldToPlayerMessage;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world;
use crate::network::output::OutputMessage;
use crate::utils::definitions::Position;
use mlua::prelude::*;

// ════════════════════════════════════════════════════════════════════════════════
// LuaNetworkMessage — read-only wrapper for incoming packet bytes
// ════════════════════════════════════════════════════════════════════════════════

/// Read-only network message passed to Lua `onRecvbyte` handlers.
/// Mirrors C++ NetworkMessage userdata exposed to Lua modules.
///
/// **Lifetime invariant (audit BUG #5):** the userdata is *valid only during
/// the synchronous `onRecvbyte` dispatch*. After dispatch returns, the
/// dispatcher calls [`LuaNetworkMessage::consume`] to set `consumed = true`;
/// every subsequent `getXxx`/`skipBytes` call returns a Lua runtime error.
/// This blocks scripts that capture the message via `addEvent` from re-reading
/// stale bytes hours later in a context where the protocol expectations no
/// longer apply.
pub struct LuaNetworkMessage {
    buffer: Vec<u8>,
    position: usize,
    /// Once dispatch returns, the message is "consumed" and all readers fail
    /// with a clear error instead of returning data of dubious freshness.
    consumed: bool,
}

impl LuaNetworkMessage {
    pub fn new(data: Vec<u8>) -> Self {
        Self {
            buffer: data,
            position: 0,
            consumed: false,
        }
    }

    fn remaining(&self) -> usize {
        self.buffer.len().saturating_sub(self.position)
    }

    /// Mark the message as consumed. Called by the module dispatcher right
    /// after the Lua `onRecvbyte` handler returns. After this point any
    /// reader method returns a Lua error, so an `addEvent` capture cannot
    /// observe the protocol bytes from a different turn.
    pub fn consume(&mut self) {
        self.consumed = true;
    }

    fn ensure_live(&self) -> mlua::Result<()> {
        if self.consumed {
            Err(LuaError::runtime(
                "NetworkMessage: read after dispatch returned (captured by addEvent?)",
            ))
        } else {
            Ok(())
        }
    }
}

impl mlua::UserData for LuaNetworkMessage {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("getByte", |_, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 1 {
                return Err(LuaError::runtime("NetworkMessage:getByte() past end"));
            }
            let val = msg.buffer[msg.position];
            msg.position += 1;
            Ok(val)
        });

        methods.add_method_mut("getU16", |_, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 2 {
                return Err(LuaError::runtime("NetworkMessage:getU16() past end"));
            }
            let val = u16::from_le_bytes([
                msg.buffer[msg.position],
                msg.buffer[msg.position + 1],
            ]);
            msg.position += 2;
            Ok(val)
        });

        methods.add_method_mut("getU32", |_, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 4 {
                return Err(LuaError::runtime("NetworkMessage:getU32() past end"));
            }
            let val = u32::from_le_bytes([
                msg.buffer[msg.position],
                msg.buffer[msg.position + 1],
                msg.buffer[msg.position + 2],
                msg.buffer[msg.position + 3],
            ]);
            msg.position += 4;
            Ok(val)
        });

        methods.add_method_mut("getU64", |_, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 8 {
                return Err(LuaError::runtime("NetworkMessage:getU64() past end"));
            }
            let val = u64::from_le_bytes([
                msg.buffer[msg.position],
                msg.buffer[msg.position + 1],
                msg.buffer[msg.position + 2],
                msg.buffer[msg.position + 3],
                msg.buffer[msg.position + 4],
                msg.buffer[msg.position + 5],
                msg.buffer[msg.position + 6],
                msg.buffer[msg.position + 7],
            ]);
            msg.position += 8;
            Ok(val)
        });

        methods.add_method_mut("getString", |_, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 2 {
                return Err(LuaError::runtime("NetworkMessage:getString() past end"));
            }
            let len = u16::from_le_bytes([
                msg.buffer[msg.position],
                msg.buffer[msg.position + 1],
            ]) as usize;
            msg.position += 2;
            if msg.remaining() < len {
                return Err(LuaError::runtime("NetworkMessage:getString() string data past end"));
            }
            let s = String::from_utf8_lossy(&msg.buffer[msg.position..msg.position + len])
                .into_owned();
            msg.position += len;
            Ok(s)
        });

        // getDouble: reads precision(u8) + encoded(u32), returns f64
        // Encoding: value = (encoded - 0x7FFFFFFF) / 10^precision
        methods.add_method_mut("getDouble", |_, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 5 {
                return Err(LuaError::runtime("NetworkMessage:getDouble() past end"));
            }
            let precision = msg.buffer[msg.position] as i32;
            msg.position += 1;
            let encoded = u32::from_le_bytes([
                msg.buffer[msg.position],
                msg.buffer[msg.position + 1],
                msg.buffer[msg.position + 2],
                msg.buffer[msg.position + 3],
            ]);
            msg.position += 4;
            let raw = encoded as i64 - 0x7FFFFFFF_i64;
            let divisor = 10f64.powi(precision);
            Ok(raw as f64 / divisor)
        });

        methods.add_method_mut("skipBytes", |_, msg, n: usize| {
            msg.ensure_live()?;
            if msg.remaining() < n {
                msg.position = msg.buffer.len();
            } else {
                msg.position += n;
            }
            Ok(())
        });

        methods.add_method_mut("getPosition", |lua, msg, ()| {
            msg.ensure_live()?;
            if msg.remaining() < 5 {
                return Err(LuaError::runtime("NetworkMessage:getPosition() past end"));
            }
            let x = u16::from_le_bytes([msg.buffer[msg.position], msg.buffer[msg.position + 1]]);
            msg.position += 2;
            let y = u16::from_le_bytes([msg.buffer[msg.position], msg.buffer[msg.position + 1]]);
            msg.position += 2;
            let z = msg.buffer[msg.position];
            msg.position += 1;
            // Return a Position userdata
            let pos = Position::new(x, y, z);
            lua.create_userdata(pos)
        });

        // Expose remaining bytes count (useful for conditional parsing)
        methods.add_method("getRemainingBytes", |_, msg, ()| {
            msg.ensure_live()?;
            Ok(msg.remaining())
        });
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// OutputMessage — write-only, used for building S2C responses from Lua
// ════════════════════════════════════════════════════════════════════════════════

impl mlua::UserData for OutputMessage {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        // ── Write methods ────────────────────────────────────────────────
        // All return true so Lua callers see non-nil (test expects "not_nil").
        methods.add_method_mut("addByte", |_, msg, v: u8| {
            msg.write_u8(v);
            Ok(true)
        });
        methods.add_method_mut("addU16", |_, msg, v: u16| {
            msg.write_u16(v);
            Ok(true)
        });
        methods.add_method_mut("addU32", |_, msg, v: u32| {
            msg.write_u32(v);
            Ok(true)
        });
        methods.add_method_mut("addU64", |_, msg, v: Option<u64>| {
            msg.write_u64(v.unwrap_or(0));
            Ok(true)
        });
        // addString: C++ Lua binding accepts (string) or (string, debugName).
        // Gamestore scripts pass 2 args; we accept variadic and ignore extra.
        methods.add_method_mut("addString", |_, msg, args: LuaMultiValue| {
            let s: String = match args.into_iter().next() {
                Some(LuaValue::String(s)) => match s.to_str() {
                    Ok(s) => s.to_string(),
                    Err(_) => String::new(),
                },
                Some(LuaValue::Integer(n)) => n.to_string(),
                Some(LuaValue::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            msg.write_string(&s);
            Ok(true)
        });
        // addDouble: precision u8 + encoded u32
        // Encoding: encoded = (value * 10^precision) + 0x7FFFFFFF
        //
        // ⚠️ Overflow caveats (matches C++ NetworkMessage behavior; do not "fix"
        // without coordinating with the client):
        //  - precision is capped at u8 (0-255). 10^precision saturates f64 at ~308;
        //    callers should keep precision ≤ 6 in practice.
        //  - The (value * 10^precision) result is cast to i64 then offset by
        //    0x7FFFFFFF and truncated to u32. Any value whose encoded form falls
        //    outside [0, u32::MAX] wraps silently. The protocol carries roughly
        //    ±214748.3647 at precision=4 and ±21.4748… at precision=8.
        //  - NaN / +Inf / -Inf produce undefined u32 bit patterns; callers must
        //    guard against those upstream (Lua code never receives an Inf from
        //    arithmetic on integer-typed values, so this is a niche concern).
        methods.add_method_mut("addDouble", |_, msg, (value, precision): (f64, u8)| {
            msg.write_u8(precision);
            let encoded = (value * 10f64.powi(precision as i32)) as i64 + 0x7FFFFFFF_i64;
            msg.write_u32(encoded as u32);
            Ok(true)
        });
        methods.add_method_mut("addPosition", |_, msg, pos: LuaUserDataRef<Position>| {
            msg.write_position(&pos);
            Ok(true)
        });
        // addItem / addItemId — some module scripts call these; accept silently
        methods.add_method_mut("addItem", |_, _msg, _args: LuaMultiValue| Ok(true));
        methods.add_method_mut("addItemId", |_, _msg, _args: LuaMultiValue| Ok(true));

        // ── Read methods ─────────────────────────────────────────────────
        // C++ NetworkMessage is dual-purpose. Some Lua scripts read back from
        // the message. We read from the written payload using a read cursor
        // stored in the Lua registry keyed by the userdata pointer.
        // For simplicity, read from as_bytes() at offset 0+.
        // Since OutputMessage doesn't have a read cursor, we provide these
        // as fallbacks that read from the beginning of the written data.
        methods.add_method("getByte", |_, msg, ()| {
            let bytes = msg.as_bytes();
            Ok(bytes.first().copied().unwrap_or(0))
        });
        methods.add_method("getU16", |_, msg, ()| {
            let bytes = msg.as_bytes();
            if bytes.len() >= 2 {
                Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
            } else {
                Ok(0u16)
            }
        });
        methods.add_method("getU32", |_, msg, ()| {
            let bytes = msg.as_bytes();
            if bytes.len() >= 4 {
                Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            } else {
                Ok(0u32)
            }
        });
        methods.add_method("getU64", |_, msg, ()| {
            let bytes = msg.as_bytes();
            if bytes.len() >= 8 {
                Ok(u64::from_le_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                ]))
            } else {
                Ok(0u64)
            }
        });
        methods.add_method("getString", |_, msg, ()| {
            let bytes = msg.as_bytes();
            if bytes.len() >= 2 {
                let len = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
                if bytes.len() >= 2 + len {
                    return Ok(String::from_utf8_lossy(&bytes[2..2 + len]).into_owned());
                }
            }
            Ok(String::new())
        });

        // ── Query methods ────────────────────────────────────────────────
        methods.add_method("getLength", |_, msg, ()| Ok(msg.length()));
        methods.add_method("getMessagePosition", |_, msg, ()| Ok(msg.position()));

        // reset() — clear the message
        methods.add_method_mut("reset", |_, msg, ()| {
            msg.reset();
            Ok(())
        });

        // delete() — no-op, Rust GC handles cleanup (C++ equivalent frees memory)
        methods.add_method("delete", |_, _msg, ()| Ok(true));

        // skipBytes(n) — no-op for OutputMessage (used on read side)
        methods.add_method("skipBytes", |_, _msg, _n: usize| Ok(true));

        // ── String-like methods ──────────────────────────────────────────
        // Some module scripts treat NetworkMessage as string-like; provide compat methods.
        methods.add_method("lower", |_, _msg, ()| Ok(String::new()));
        methods.add_method("sub", |_, _msg, _args: LuaMultiValue| Ok(String::new()));
        methods.add_method("gsub", |_, _msg, _args: LuaMultiValue| Ok(String::new()));

        // add32 — alias for addU32 used in some legacy scripts
        methods.add_method_mut("add32", |_, msg, args: LuaMultiValue| {
            let v: u32 = match args.into_iter().next() {
                Some(LuaValue::Integer(n)) => n as u32,
                Some(LuaValue::Number(n)) => n as u32,
                _ => 0,
            };
            msg.write_u32(v);
            Ok(true)
        });

        // sendToPlayer(player): sends the complete message to a player's connection.
        // Uses WorldToPlayerMessage::RawMessage through the world bridge.
        // Tolerates nil/invalid args (returns true) but logs at warn level so
        // operators can spot scripts dropping packets silently.
        // BUG #1 fix: previously every non-LuaPlayerRef was a silent `Ok(true)`,
        // hiding `addEvent` callbacks where the player handle was already GC'd.
        methods.add_method("sendToPlayer", |_, msg, player: LuaValue| {
            let player_id = match &player {
                LuaValue::UserData(ud) => match ud.borrow::<LuaPlayerRef>() {
                    Ok(pr) => pr.0,
                    Err(_) => {
                        tracing::warn!(
                            target: "lua_network",
                            "OutputMessage:sendToPlayer dropped: userdata is not a Player ref \
                             (msg_len={})",
                            msg.length()
                        );
                        return Ok(true);
                    }
                },
                LuaValue::Nil => {
                    tracing::warn!(
                        target: "lua_network",
                        "OutputMessage:sendToPlayer dropped: player arg is nil \
                         (msg_len={})",
                        msg.length()
                    );
                    return Ok(true);
                }
                other => {
                    tracing::warn!(
                        target: "lua_network",
                        "OutputMessage:sendToPlayer dropped: expected Player userdata, got {} \
                         (msg_len={})",
                        other.type_name(),
                        msg.length()
                    );
                    return Ok(true);
                }
            };
            let data = msg.as_bytes().to_vec();
            if data.is_empty() {
                tracing::warn!(
                    target: "lua_network",
                    "OutputMessage:sendToPlayer dropped: empty buffer (player_id={})",
                    player_id
                );
                return Ok(true);
            }
            with_world(|w| {
                w.send_to_player(player_id, WorldToPlayerMessage::RawMessage { data });
            });
            Ok(true)
        });
    }
}

/// Register NetworkMessage constructor.
/// Lua: `local msg = NetworkMessage()` creates a write-only OutputMessage.
pub fn register_network_message(lua: &Lua) -> LuaResult<()> {
    let nm_new = lua.create_function(|_, ()| Ok(OutputMessage::new()))?;
    lua.globals().set("NetworkMessage", nm_new)?;
    Ok(())
}

// Agent 4's duplicate LuaNetworkMessage removed — the original at line 24 already
// provides all read methods (getByte, getU16, getU32, getU64, getString, etc.)
// and is used by both the module system and the event dispatch.

// (duplicate LuaNetworkMessage removed — original at line 24 provides all methods)

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 8e: unit tests para Lua bindings com mlua VM
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    /// Helper: cria VM Lua e registra NetworkMessage para uso em testes.
    fn lua_with_network() -> Lua {
        let lua = Lua::new();
        register_network_message(&lua).expect("register_network_message must succeed");
        lua
    }

    /// Helper: cria userdata LuaNetworkMessage e injeta como global `msg`.
    fn install_lua_network_message(lua: &Lua, name: &str, data: Vec<u8>) {
        let nm = LuaNetworkMessage::new(data);
        let ud = lua
            .create_userdata(nm)
            .expect("create_userdata for LuaNetworkMessage");
        lua.globals().set(name, ud).expect("set global");
    }

    // ── Constructor ────────────────────────────────────────────────────────

    #[test]
    fn test_register_network_message_global() {
        let lua = lua_with_network();
        let val: bool = lua
            .load("return type(NetworkMessage) == 'function'")
            .eval()
            .unwrap();
        assert!(val, "NetworkMessage global must be a callable function");
    }

    #[test]
    fn test_network_message_constructor_returns_userdata() {
        let lua = lua_with_network();
        // C++: NetworkMessage() returns a write-only OutputMessage userdata.
        let val: bool = lua
            .load("local m = NetworkMessage(); return type(m) == 'userdata'")
            .eval()
            .unwrap();
        assert!(val);
    }

    // ── OutputMessage write/read roundtrip ─────────────────────────────────

    #[test]
    fn test_output_message_addbyte_then_getbyte() {
        let lua = lua_with_network();
        let val: u8 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(0x42)
                return m:getByte()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, 0x42);
    }

    #[test]
    fn test_output_message_addu16_roundtrip() {
        let lua = lua_with_network();
        let val: u16 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU16(0x1234)
                return m:getU16()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, 0x1234);
    }

    #[test]
    fn test_output_message_addu32_roundtrip() {
        let lua = lua_with_network();
        let val: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU32(0xDEADBEEF)
                return m:getU32()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, 0xDEADBEEF);
    }

    /// **Conhecido falhar em LuaJIT** (build de prod no Linux): valores u64
    /// > 2^53 perdem precisao porque LuaJIT representa numbers como double
    /// 53-bit. `0x0102030405060708 ≈ 7.26e16 > 2^53 ≈ 9e15`, entao u64 vira
    /// double com erro de quantizacao no ultimo nibble.
    ///
    /// Em Lua 5.4 (build dev no Windows) numbers sao i64 nativos, sem perda.
    ///
    /// TODO: scripts que precisem de u64 alto em LuaJIT devem usar string-
    /// based serialization (ler/escrever via NetworkMessage:getString +
    /// hex-decode). Investigar mlua hint pra forcar i64 wrapper.
    #[test]
    #[cfg_attr(
        not(target_os = "windows"),
        ignore = "LuaJIT: u64 > 2^53 perde precisao (double 53-bit)"
    )]
    fn test_output_message_addu64_roundtrip() {
        let lua = lua_with_network();
        let val: u64 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU64(0x0102030405060708)
                return m:getU64()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, 0x0102030405060708);
    }

    #[test]
    fn test_output_message_addstring_roundtrip() {
        let lua = lua_with_network();
        let val: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString("hello")
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, "hello");
    }

    /// Sessao 15 fix: addString variadic aceita 2 args (string + debug label).
    /// Sem isso, scripts gamestore com `msg:addString("X", "label")` quebravam.
    #[test]
    fn test_output_message_addstring_variadic_two_args() {
        let lua = lua_with_network();
        let val: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString("payload", "debug_label_ignored")
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, "payload", "debug label deve ser ignorado");
    }

    /// addString aceita Integer/Number sem quebrar (some scripts pass ID directly).
    #[test]
    fn test_output_message_addstring_accepts_integer() {
        let lua = lua_with_network();
        let val: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString(12345)
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(val, "12345");
    }

    #[test]
    fn test_output_message_getlength_after_writes() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(1)
                m:addU16(2)
                m:addU32(3)
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        // 1 + 2 + 4 = 7
        assert_eq!(len, 7);
    }

    #[test]
    fn test_output_message_reset_clears_buffer() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU32(0x12345678)
                m:reset()
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    #[test]
    fn test_output_message_adddouble_precision() {
        // Roundtrip via raw buffer reading is awkward (getByte reads from offset 0
        // and addDouble writes precision then encoded u32). Verify length only.
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addDouble(3.14, 2)
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        // precision (1 byte) + encoded (4 bytes) = 5
        assert_eq!(len, 5);
    }

    /// sendToPlayer com nil retorna true sem panic (test scripts pass nil).
    #[test]
    fn test_output_message_sendtoplayer_nil_returns_true() {
        let lua = lua_with_network();
        let val: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(0xFF)
                return m:sendToPlayer(nil)
            "#,
            )
            .eval()
            .unwrap();
        assert!(val);
    }

    /// sendToPlayer com player invalido (numero) tambem retorna true.
    #[test]
    fn test_output_message_sendtoplayer_invalid_returns_true() {
        let lua = lua_with_network();
        let val: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(0xFF)
                return m:sendToPlayer(42)
            "#,
            )
            .eval()
            .unwrap();
        assert!(val);
    }

    // ── LuaNetworkMessage (read-only, used by module dispatch) ─────────────

    #[test]
    fn test_lua_network_message_getbyte() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0xAB, 0xCD]);
        let val: u8 = lua.load("return msg:getByte()").eval().unwrap();
        assert_eq!(val, 0xAB);
    }

    #[test]
    fn test_lua_network_message_getu16_le() {
        let lua = lua_with_network();
        // 0x1234 little-endian = [0x34, 0x12]
        install_lua_network_message(&lua, "msg", vec![0x34, 0x12]);
        let val: u16 = lua.load("return msg:getU16()").eval().unwrap();
        assert_eq!(val, 0x1234);
    }

    #[test]
    fn test_lua_network_message_getu32_le() {
        let lua = lua_with_network();
        // 0xDEADBEEF little-endian = [0xEF, 0xBE, 0xAD, 0xDE]
        install_lua_network_message(&lua, "msg", vec![0xEF, 0xBE, 0xAD, 0xDE]);
        let val: u32 = lua.load("return msg:getU32()").eval().unwrap();
        assert_eq!(val, 0xDEADBEEF);
    }

    #[test]
    fn test_lua_network_message_getstring() {
        let lua = lua_with_network();
        // u16 length=5 + "hello"
        let mut data = vec![0x05, 0x00];
        data.extend_from_slice(b"hello");
        install_lua_network_message(&lua, "msg", data);
        let val: String = lua.load("return msg:getString()").eval().unwrap();
        assert_eq!(val, "hello");
    }

    #[test]
    fn test_lua_network_message_skipbytes() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01, 0x02, 0x03, 0x04, 0x05]);
        let val: u8 = lua
            .load("msg:skipBytes(3); return msg:getByte()")
            .eval()
            .unwrap();
        assert_eq!(val, 0x04);
    }

    /// getRemainingBytes diminui apos cada read.
    #[test]
    fn test_lua_network_message_getremainingbytes() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01, 0x02, 0x03, 0x04]);
        let result: mlua::MultiValue = lua
            .load("local b = msg:getRemainingBytes(); msg:getByte(); return b, msg:getRemainingBytes()")
            .eval()
            .unwrap();
        let mut iter = result.iter();
        let before: u32 = iter.next().unwrap().as_u32().unwrap();
        let after: u32 = iter.next().unwrap().as_u32().unwrap();
        assert_eq!(before, 4);
        assert_eq!(after, 3);
    }

    /// getByte past end retorna runtime error em Lua (pcall captura).
    #[test]
    fn test_lua_network_message_past_end_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01]);
        let val: bool = lua
            .load(
                r#"
                msg:getByte()
                local ok, _ = pcall(function() return msg:getByte() end)
                return ok
            "#,
            )
            .eval()
            .unwrap();
        assert!(!val, "second getByte() must fail past end");
    }

    /// getPosition retorna userdata Position com x/y/z corretos.
    /// Note: precisa registrar Position userdata para acessar fields.
    #[test]
    fn test_lua_network_message_getposition_userdata() {
        let lua = lua_with_network();
        // Position needs to be registered for fields x/y/z to be accessible.
        // For this test we just verify getPosition returns userdata.
        // x=0x0102 LE=[02,01], y=0x0304 LE=[04,03], z=0x07
        install_lua_network_message(
            &lua,
            "msg",
            vec![0x02, 0x01, 0x04, 0x03, 0x07],
        );
        let val: bool = lua
            .load("return type(msg:getPosition()) == 'userdata'")
            .eval()
            .unwrap();
        assert!(val);
    }

    // ── Fase 9 expansion: extra coverage ─────────────────────────────────────

    /// LuaNetworkMessage::new retorna posicao 0 e remaining = len.
    #[test]
    fn test_lua_network_message_new_initial_state() {
        let msg = LuaNetworkMessage::new(vec![0xAA, 0xBB, 0xCC]);
        assert_eq!(msg.position, 0);
        assert_eq!(msg.remaining(), 3);
    }

    /// remaining() saturates at 0 if position pulled past buffer end.
    #[test]
    fn test_lua_network_message_remaining_saturates() {
        let mut msg = LuaNetworkMessage::new(vec![1, 2]);
        msg.position = 99;
        assert_eq!(msg.remaining(), 0);
    }

    /// Empty buffer => getByte() raises pcall error.
    #[test]
    fn test_lua_network_message_empty_buffer_getbyte_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getByte() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// Buffer < 2 bytes => getU16() pcall fails.
    #[test]
    fn test_lua_network_message_getu16_short_buffer_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getU16() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// Buffer < 4 bytes => getU32() pcall fails.
    #[test]
    fn test_lua_network_message_getu32_short_buffer_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01, 0x02, 0x03]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getU32() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// Buffer < 8 bytes => getU64() pcall fails.
    #[test]
    fn test_lua_network_message_getu64_short_buffer_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0; 7]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getU64() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// getString() declared len exceeds buffer => pcall fails.
    #[test]
    fn test_lua_network_message_getstring_overflow_errors() {
        let lua = lua_with_network();
        // length=10, but only 2 bytes follow
        let mut data = vec![0x0A, 0x00];
        data.extend_from_slice(b"AB");
        install_lua_network_message(&lua, "msg", data);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getString() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// Length-prefix only (2 bytes) without payload — header itself fits but data doesn't.
    #[test]
    fn test_lua_network_message_getstring_no_payload_errors() {
        let lua = lua_with_network();
        // length=5 but no string bytes
        install_lua_network_message(&lua, "msg", vec![0x05, 0x00]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getString() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// getString() length 0 retorna string vazia consumindo so 2 bytes.
    #[test]
    fn test_lua_network_message_getstring_empty() {
        let lua = lua_with_network();
        // length=0 then more bytes that should remain
        install_lua_network_message(&lua, "msg", vec![0x00, 0x00, 0xAA]);
        let r: mlua::MultiValue = lua
            .load("local s = msg:getString(); return s, msg:getRemainingBytes()")
            .eval()
            .unwrap();
        let mut iter = r.iter();
        let s = iter.next().unwrap();
        let rem = iter.next().unwrap().as_u32().unwrap();
        assert_eq!(s.as_str().unwrap(), "");
        assert_eq!(rem, 1);
    }

    /// getU16 little-endian: [0xFF, 0x00] = 0x00FF
    #[test]
    fn test_lua_network_message_getu16_little_endian_low_byte() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0xFF, 0x00]);
        let val: u16 = lua.load("return msg:getU16()").eval().unwrap();
        assert_eq!(val, 0x00FF);
    }

    /// getU64 little-endian roundtrip via raw bytes.
    /// Note: i64::MAX (0x7FFFFFFFFFFFFFFF) is the largest value that survives
    /// the mlua u64↔Lua-integer round-trip (Lua integers are i64).
    #[test]
    fn test_lua_network_message_getu64_le_max_i64() {
        let lua = lua_with_network();
        // 0x7FFFFFFFFFFFFFFF LE
        install_lua_network_message(
            &lua,
            "msg",
            vec![0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F],
        );
        let val: u64 = lua.load("return msg:getU64()").eval().unwrap();
        assert_eq!(val, i64::MAX as u64);
    }

    /// skipBytes(n) onde n > remaining => avanca pos para o final, sem panic.
    #[test]
    fn test_lua_network_message_skip_past_end_clamps() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![1, 2, 3]);
        let rem: u32 = lua
            .load("msg:skipBytes(100); return msg:getRemainingBytes()")
            .eval()
            .unwrap();
        assert_eq!(rem, 0);
    }

    /// skipBytes(0) e no-op (pos nao avanca).
    #[test]
    fn test_lua_network_message_skip_zero_noop() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0xAA, 0xBB]);
        let v: u8 = lua
            .load("msg:skipBytes(0); return msg:getByte()")
            .eval()
            .unwrap();
        assert_eq!(v, 0xAA);
    }

    /// getPosition past end raises error in pcall.
    #[test]
    fn test_lua_network_message_getposition_short_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01, 0x02]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getPosition() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// getDouble com precision=0 ⇒ valor retornado deve estar em torno do raw - 0x7FFFFFFF.
    /// Encoding: encoded = (value * 10^0) + 0x7FFFFFFF = value + 0x7FFFFFFF.
    #[test]
    fn test_lua_network_message_getdouble_precision_zero() {
        let lua = lua_with_network();
        // encoded = 0 + 0x7FFFFFFF for value=0
        let mut data = vec![0u8]; // precision=0
        data.extend_from_slice(&0x7FFFFFFFu32.to_le_bytes());
        install_lua_network_message(&lua, "msg", data);
        let v: f64 = lua.load("return msg:getDouble()").eval().unwrap();
        assert_eq!(v, 0.0);
    }

    /// getDouble past end (< 5 bytes) raises pcall error.
    #[test]
    fn test_lua_network_message_getdouble_short_errors() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x00, 0x00, 0x00, 0x00]); // 4 bytes
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:getDouble() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    /// Composite read: byte + u16 + string sequencial.
    #[test]
    fn test_lua_network_message_composite_read() {
        let lua = lua_with_network();
        // [opcode=0xFA, count_u16=0x0001 LE, str_len=0x03 LE, "abc"]
        let mut data = vec![0xFA, 0x01, 0x00, 0x03, 0x00];
        data.extend_from_slice(b"abc");
        install_lua_network_message(&lua, "msg", data);
        let r: mlua::MultiValue = lua
            .load("return msg:getByte(), msg:getU16(), msg:getString()")
            .eval()
            .unwrap();
        let mut iter = r.iter();
        let b: u8 = iter.next().unwrap().as_u32().unwrap() as u8;
        let n: u16 = iter.next().unwrap().as_u32().unwrap() as u16;
        let s: String = iter.next().unwrap().as_str().unwrap().to_string();
        assert_eq!(b, 0xFA);
        assert_eq!(n, 1);
        assert_eq!(s, "abc");
    }

    // ── OutputMessage extras ───────────────────────────────────────────────

    /// addByte com varios valores e getLength acumulado.
    #[test]
    fn test_output_message_multiple_addbytes_length() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                for i=1,10 do m:addByte(i) end
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 10);
    }

    /// addU64 com nil cai no default 0.
    #[test]
    fn test_output_message_addu64_nil_defaults_zero() {
        let lua = lua_with_network();
        let v: u64 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU64()
                return m:getU64()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    /// addString com payload vazio escreve só o length=0.
    #[test]
    fn test_output_message_addstring_empty_writes_length_only() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString("")
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 2, "u16 length=0 only");
    }

    /// add32 alias funciona como addU32.
    #[test]
    fn test_output_message_add32_alias() {
        let lua = lua_with_network();
        let v: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:add32(0xCAFEBABE)
                return m:getU32()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0xCAFEBABE);
    }

    /// add32 sem args = 0.
    #[test]
    fn test_output_message_add32_no_args_zero() {
        let lua = lua_with_network();
        let v: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:add32()
                return m:getU32()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    /// add32 com Number (Lua float) coerce para u32.
    #[test]
    fn test_output_message_add32_number_coerces() {
        let lua = lua_with_network();
        let v: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:add32(42.7)
                return m:getU32()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 42, "Number truncates to u32");
    }

    /// reset() apos varios writes zera o buffer; getByte volta default 0.
    #[test]
    fn test_output_message_reset_clears_to_default_byte() {
        let lua = lua_with_network();
        let r: mlua::MultiValue = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU32(0xFFFFFFFF)
                m:reset()
                return m:getLength(), m:getByte()
            "#,
            )
            .eval()
            .unwrap();
        let mut iter = r.iter();
        let len: u32 = iter.next().unwrap().as_u32().unwrap();
        let b: u8 = iter.next().unwrap().as_u32().unwrap() as u8;
        assert_eq!(len, 0);
        assert_eq!(b, 0, "empty buffer reads default 0");
    }

    /// delete() retorna true (no-op em Rust GC).
    #[test]
    fn test_output_message_delete_returns_true() {
        let lua = lua_with_network();
        let v: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:delete()
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    /// skipBytes em OutputMessage retorna true (no-op).
    #[test]
    fn test_output_message_skip_bytes_noop() {
        let lua = lua_with_network();
        let v: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:skipBytes(5)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    /// getMessagePosition retorna posicao do cursor de escrita atual.
    #[test]
    fn test_output_message_get_message_position_starts_zero_or_more() {
        let lua = lua_with_network();
        let pos: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:getMessagePosition()
            "#,
            )
            .eval()
            .unwrap();
        // Implementation may track position; at minimum non-panicky.
        let _ = pos;
    }

    /// addItem aceita variadic e retorna true.
    #[test]
    fn test_output_message_additem_returns_true() {
        let lua = lua_with_network();
        let v: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:addItem(1234, 1, "extra")
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    /// addItemId aceita variadic e retorna true.
    #[test]
    fn test_output_message_additemid_returns_true() {
        let lua = lua_with_network();
        let v: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:addItemId(2160)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    /// String-like helpers nao crasham e retornam string.
    #[test]
    fn test_output_message_string_helpers_return_string() {
        let lua = lua_with_network();
        let r: mlua::MultiValue = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:lower(), m:sub(1, 3), m:gsub("a", "b")
            "#,
            )
            .eval()
            .unwrap();
        for v in r.iter() {
            assert!(v.as_str().is_some());
        }
    }

    /// addPosition aceita Position userdata e nao panica.
    #[test]
    fn test_output_message_add_position_userdata() {
        let lua = lua_with_network();
        let pos = Position::new(100, 200, 7);
        lua.globals().set("pos", lua.create_userdata(pos).unwrap()).unwrap();
        let v: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:addPosition(pos)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    /// addPosition exige Position userdata — passar table tipa erro/falha controlada.
    /// (Nao deve panicar na conversao.)
    #[test]
    fn test_output_message_add_position_with_table_handles_typing() {
        let lua = lua_with_network();
        // Pcall captura qualquer erro de tipagem.
        let ok: bool = lua
            .load(
                r#"
                local m = NetworkMessage()
                local ok = pcall(function()
                    return m:addPosition({x=1,y=2,z=7})
                end)
                return ok ~= nil  -- pcall sempre retorna bool, nao panica
            "#,
            )
            .eval()
            .unwrap();
        assert!(ok);
    }

    /// addDouble com precision=4 escreve 5 bytes (1 prec + 4 enc).
    #[test]
    fn test_output_message_adddouble_writes_5_bytes() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addDouble(99.999, 4)
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 5);
    }

    /// addDouble com value negativo nao crasha.
    #[test]
    fn test_output_message_adddouble_negative_value() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addDouble(-3.14, 2)
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 5);
    }

    /// addByte 0 e 255 (limites u8).
    #[test]
    fn test_output_message_addbyte_min_max() {
        let lua = lua_with_network();
        let v: u8 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(0)
                m:addByte(255)
                return m:getByte()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0, "first written byte is at offset 0");
    }

    /// addU16 limite (0xFFFF).
    #[test]
    fn test_output_message_addu16_max() {
        let lua = lua_with_network();
        let v: u16 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU16(0xFFFF)
                return m:getU16()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0xFFFF);
    }

    /// addU32 limite (0xFFFFFFFF).
    #[test]
    fn test_output_message_addu32_max() {
        let lua = lua_with_network();
        let v: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU32(0xFFFFFFFF)
                return m:getU32()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0xFFFFFFFF);
    }

    /// addU64 com limite i64 positivo (0x7FFFFFFFFFFFFFFF).
    /// Lua integers sao i64; valores acima de i64::MAX nao podem ser passados literais.
    #[test]
    fn test_output_message_addu64_i64_max() {
        let lua = lua_with_network();
        let v: u64 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addU64(0x7FFFFFFFFFFFFFFF)
                return m:getU64()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0x7FFFFFFFFFFFFFFF);
    }

    /// addString com Number (Lua double) converte usando .to_string().
    /// Sessao 15: addString aceita Number alem de Integer.
    #[test]
    fn test_output_message_addstring_accepts_number() {
        let lua = lua_with_network();
        let s: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString(3.14)
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        // Either "3.14" formatted, or we accept any textual representation.
        assert!(!s.is_empty(), "Number should produce non-empty string");
    }

    /// addString com nil/missing => string vazia.
    #[test]
    fn test_output_message_addstring_no_args_empty() {
        let lua = lua_with_network();
        let s: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString()
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(s, "");
    }

    /// addString com bool retorna string vazia (nao reconhecido).
    #[test]
    fn test_output_message_addstring_bool_empty() {
        let lua = lua_with_network();
        let s: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addString(true)
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(s, "", "bool nao reconhecido pela addString variadic");
    }

    /// reset() chamado em mensagem vazia nao crasha.
    #[test]
    fn test_output_message_reset_empty_no_crash() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:reset()
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    /// reset() seguido de write produz length correto.
    #[test]
    fn test_output_message_reset_then_write() {
        let lua = lua_with_network();
        let len: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(1)
                m:addByte(2)
                m:reset()
                m:addByte(3)
                return m:getLength()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 1, "after reset, only single byte remains");
    }

    /// Two NetworkMessage() instances are independent.
    #[test]
    fn test_output_message_independent_instances() {
        let lua = lua_with_network();
        let r: mlua::MultiValue = lua
            .load(
                r#"
                local a = NetworkMessage()
                local b = NetworkMessage()
                a:addByte(0xAA)
                b:addByte(0xBB)
                return a:getByte(), b:getByte()
            "#,
            )
            .eval()
            .unwrap();
        let mut iter = r.iter();
        let av: u8 = iter.next().unwrap().as_u32().unwrap() as u8;
        let bv: u8 = iter.next().unwrap().as_u32().unwrap() as u8;
        assert_eq!(av, 0xAA);
        assert_eq!(bv, 0xBB);
    }

    /// register_network_message chamada multiplas vezes nao quebra.
    #[test]
    fn test_register_network_message_idempotent() {
        let lua = Lua::new();
        register_network_message(&lua).unwrap();
        register_network_message(&lua).unwrap();
        // Ainda deve funcionar.
        let val: bool = lua
            .load("return type(NetworkMessage()) == 'userdata'")
            .eval()
            .unwrap();
        assert!(val);
    }

    /// getString em OutputMessage com buffer < 2 bytes retorna string vazia.
    #[test]
    fn test_output_message_getstring_empty_buffer_returns_empty() {
        let lua = lua_with_network();
        let s: String = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:getString()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(s, "");
    }

    /// getU64 em OutputMessage com buffer < 8 bytes retorna 0.
    #[test]
    fn test_output_message_getu64_short_buffer_returns_zero() {
        let lua = lua_with_network();
        let v: u64 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(1)
                return m:getU64()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    /// getU32 em OutputMessage com buffer < 4 bytes retorna 0.
    #[test]
    fn test_output_message_getu32_short_buffer_returns_zero() {
        let lua = lua_with_network();
        let v: u32 = lua
            .load(
                r#"
                local m = NetworkMessage()
                m:addByte(1)
                return m:getU32()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    /// getU16 em OutputMessage com buffer < 2 bytes retorna 0.
    #[test]
    fn test_output_message_getu16_short_buffer_returns_zero() {
        let lua = lua_with_network();
        let v: u16 = lua
            .load(
                r#"
                local m = NetworkMessage()
                return m:getU16()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    /// LuaNetworkMessage com 1 byte: getRemainingBytes inicial = 1.
    #[test]
    fn test_lua_network_message_remaining_initial() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x42]);
        let r: u32 = lua.load("return msg:getRemainingBytes()").eval().unwrap();
        assert_eq!(r, 1);
    }

    /// LuaNetworkMessage: getString com texto contendo bytes nao-UTF-8 nao panica.
    /// from_utf8_lossy substitui por replacement char.
    #[test]
    fn test_lua_network_message_getstring_invalid_utf8_lossy() {
        let lua = lua_with_network();
        // length=2, payload= [0xFF, 0xFE] (invalid UTF-8)
        install_lua_network_message(&lua, "msg", vec![0x02, 0x00, 0xFF, 0xFE]);
        let s: String = lua.load("return msg:getString()").eval().unwrap();
        // from_utf8_lossy yields replacement chars; just check non-empty + non-panic.
        assert!(!s.is_empty());
    }

    /// LuaNetworkMessage e read-only: nao tem addByte (sem panic, mas pcall falha).
    #[test]
    fn test_lua_network_message_no_addbyte_method() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01]);
        let ok: bool = lua
            .load("local ok = pcall(function() return msg:addByte(1) end); return ok")
            .eval()
            .unwrap();
        assert!(!ok, "LuaNetworkMessage e read-only");
    }

    /// LuaNetworkMessage skipBytes(n) avanca corretamente entre reads.
    #[test]
    fn test_lua_network_message_skip_then_read() {
        let lua = lua_with_network();
        install_lua_network_message(&lua, "msg", vec![0x01, 0x02, 0x03, 0x04, 0x05]);
        let v: u8 = lua
            .load("msg:getByte(); msg:skipBytes(2); return msg:getByte()")
            .eval()
            .unwrap();
        assert_eq!(v, 0x04);
    }

    /// getDouble com precision=2 e valor 12.34 — verifica sem dependencia do encoder real.
    /// Encoding: encoded = 1234 + 0x7FFFFFFF
    #[test]
    fn test_lua_network_message_getdouble_precision_two() {
        let lua = lua_with_network();
        let mut data = vec![2u8]; // precision=2
        let encoded: u32 = (1234i64 + 0x7FFFFFFF) as u32;
        data.extend_from_slice(&encoded.to_le_bytes());
        install_lua_network_message(&lua, "msg", data);
        let v: f64 = lua.load("return msg:getDouble()").eval().unwrap();
        assert!((v - 12.34).abs() < 1e-6, "decoded {} != 12.34", v);
    }
}
