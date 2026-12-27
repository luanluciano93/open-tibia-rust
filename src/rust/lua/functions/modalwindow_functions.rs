//! Lua bindings for ModalWindow class.
//!
//! Maps to C++ `src/lua/functions/core/game/modal_window_functions.cpp`.

use crate::game::game::WorldToPlayerMessage;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world;
use mlua::prelude::*;

/// Modal dialog window shown to player.
#[derive(Debug, Clone)]
pub struct LuaModalWindow {
    pub id: u32,
    pub title: String,
    pub message: String,
    pub buttons: Vec<(u8, String)>, // (id, text)
    pub choices: Vec<(u8, String)>, // (id, text)
    pub default_enter: u8,
    pub default_escape: u8,
    pub priority: bool,
}

impl Default for LuaModalWindow {
    fn default() -> Self {
        Self {
            id: 0,
            title: String::new(),
            message: String::new(),
            buttons: Vec::new(),
            choices: Vec::new(),
            default_enter: 0xFF,
            default_escape: 0xFF,
            priority: false,
        }
    }
}

impl mlua::UserData for LuaModalWindow {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, mw, ()| Ok(mw.id));
        methods.add_method("getTitle", |_, mw, ()| Ok(mw.title.clone()));
        methods.add_method("getMessage", |_, mw, ()| Ok(mw.message.clone()));

        methods.add_method_mut("setTitle", |_, mw, t: Option<String>| {
            if let Some(t) = t {
                mw.title = t;
            }
            Ok(true)
        });
        methods.add_method_mut("setMessage", |_, mw, m: Option<String>| {
            if let Some(m) = m {
                mw.message = m;
            }
            Ok(true)
        });
        methods.add_method_mut("setDefaultEnterButton", |_, mw, id: Option<u8>| {
            if let Some(id) = id {
                mw.default_enter = id;
            }
            Ok(true)
        });
        methods.add_method_mut("setDefaultEscapeButton", |_, mw, id: Option<u8>| {
            if let Some(id) = id {
                mw.default_escape = id;
            }
            Ok(true)
        });
        methods.add_method_mut("hasPriority", |_, mw, v: Option<bool>| {
            if let Some(v) = v {
                mw.priority = v;
            }
            Ok(mw.priority)
        });
        methods.add_method_mut("setPriority", |_, mw, v: LuaValue| {
            mw.priority = match v {
                LuaValue::Boolean(b) => b,
                LuaValue::Integer(i) => i != 0,
                LuaValue::Number(n) => n != 0.0,
                _ => false,
            };
            Ok(true)
        });

        methods.add_method_mut("addButton", |_, mw, (id, text): (u8, String)| {
            mw.buttons.push((id, text));
            Ok(true)
        });
        methods.add_method_mut("addChoice", |_, mw, (id, text): (u8, String)| {
            mw.choices.push((id, text));
            Ok(true)
        });

        methods.add_method("getButtonCount", |_, mw, ()| Ok(mw.buttons.len()));
        methods.add_method("getChoiceCount", |_, mw, ()| Ok(mw.choices.len()));

        // sendToPlayer(player) — sends the modal window packet to the player.
        // C++ equivalent: player->sendModalWindow(modalWindow)
        methods.add_method("sendToPlayer", |_, mw, player: LuaValue| {
            let player_id = match &player {
                LuaValue::UserData(ud) => {
                    if let Ok(pr) = ud.borrow::<LuaPlayerRef>() {
                        pr.0
                    } else {
                        return Ok(true);
                    }
                }
                _ => return Ok(true), // nil or invalid — silently ignore
            };
            // Convert (id, text) to (text, id) for WorldToPlayerMessage format
            let buttons: Vec<(String, u8)> =
                mw.buttons.iter().map(|(id, t)| (t.clone(), *id)).collect();
            let choices: Vec<(String, u8)> =
                mw.choices.iter().map(|(id, t)| (t.clone(), *id)).collect();
            with_world(|w| {
                w.send_to_player(
                    player_id,
                    WorldToPlayerMessage::ModalWindow {
                        id: mw.id,
                        title: mw.title.clone(),
                        message: mw.message.clone(),
                        buttons,
                        choices,
                        default_escape: mw.default_escape,
                        default_enter: mw.default_enter,
                        priority: mw.priority,
                    },
                );
            });
            Ok(true)
        });

        // ── Additional methods for full compatibility ────────────────────
        methods.add_method_mut("setId", |_, mw, id: LuaValue| {
            if let LuaValue::Integer(v) = id {
                mw.id = v as u32;
            } else if let LuaValue::Number(v) = id {
                mw.id = v as u32;
            }
            Ok(true)
        });

        methods.add_method_mut("removeButton", |_, mw, id: LuaValue| {
            let btn_id = match id {
                LuaValue::Integer(v) => v as u8,
                LuaValue::Number(v) => v as u8,
                _ => return Ok(true),
            };
            mw.buttons.retain(|(bid, _)| *bid != btn_id);
            Ok(true)
        });
        methods.add_method_mut("removeChoice", |_, mw, id: LuaValue| {
            let ch_id = match id {
                LuaValue::Integer(v) => v as u8,
                LuaValue::Number(v) => v as u8,
                _ => return Ok(true),
            };
            mw.choices.retain(|(cid, _)| *cid != ch_id);
            Ok(true)
        });
        methods.add_method_mut("clearButtons", |_, mw, ()| {
            mw.buttons.clear();
            Ok(true)
        });
        methods.add_method_mut("clearChoices", |_, mw, ()| {
            mw.choices.clear();
            Ok(true)
        });
        methods.add_method_mut("clear", |_, mw, ()| {
            mw.buttons.clear();
            mw.choices.clear();
            mw.title.clear();
            mw.message.clear();
            Ok(true)
        });

        // callButton/callChoice — no-ops (used by Lua script logic, not by us)
        methods.add_method("callButton", |_, _mw, _args: LuaMultiValue| Ok(true));
        methods.add_method("callChoice", |_, _mw, _args: LuaMultiValue| Ok(true));

        // setDefaultCallback — no-op (callback stored in Lua, not natively)
        methods.add_method("setDefaultCallback", |_, _mw, _args: LuaMultiValue| Ok(true));

        // new() and create() — factory methods on instance (return clone or self)
        methods.add_method("new", |lua, mw, _args: LuaMultiValue| {
            lua.create_userdata(mw.clone())
        });
        methods.add_method("create", |lua, mw, _args: LuaMultiValue| {
            lua.create_userdata(mw.clone())
        });
    }
}

pub fn register_modalwindow(lua: &Lua) -> LuaResult<()> {
    let mw_new = lua.create_function(|_, (id, title, message): (u32, String, String)| {
        Ok(LuaModalWindow {
            id,
            title,
            message,
            ..Default::default()
        })
    })?;
    lua.globals().set("ModalWindow", mw_new)?;
    Ok(())
}
