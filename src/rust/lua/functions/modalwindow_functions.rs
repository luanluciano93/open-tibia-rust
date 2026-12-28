//! Lua bindings for ModalWindow class.
//!
//! Maps to C++ `src/lua/functions/core/game/modal_window_functions.cpp`. The
//! datapack wraps it (`data/libs/functions/modal_window_helper.lua`).

use mlua::prelude::*;

use crate::game::game::WorldToPlayerMessage;
use crate::lua::functions::item_methods::number;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world_mut;

/// Dialog shown to a player.
#[derive(Debug, Clone)]
pub struct LuaModalWindow {
    pub id: u32,
    pub title: String,
    pub message: String,
    /// Text and id, as the packet has them.
    pub buttons: Vec<(String, u8)>,
    pub choices: Vec<(String, u8)>,
    pub default_enter: u8,
    pub default_escape: u8,
    pub priority: bool,
}

impl LuaModalWindow {
    fn new(id: u32, title: String, message: String) -> Self {
        Self {
            id,
            title,
            message,
            buttons: Vec::new(),
            choices: Vec::new(),
            default_enter: 0xFF,
            default_escape: 0xFF,
            priority: false,
        }
    }

    /// Nothing happens while the player still has this window open.
    fn send_to(&self, player_id: u32) -> bool {
        with_world_mut(|world| {
            let Some(player) = world.players.get_mut(&player_id) else { return false };
            if player.modal_windows.contains(&self.id) {
                return true;
            }
            player.modal_windows.push(self.id);
            let message = WorldToPlayerMessage::ModalWindow {
                id: self.id,
                title: self.title.clone(),
                message: self.message.clone(),
                buttons: self.buttons.clone(),
                choices: self.choices.clone(),
                default_escape: self.default_escape,
                default_enter: self.default_enter,
                priority: self.priority,
            };
            world.send_to_player(player_id, message);
            true
        })
        .unwrap_or(false)
    }
}

fn byte(value: &LuaValue) -> u8 {
    number(value).unwrap_or(0) as u8
}

impl mlua::UserData for LuaModalWindow {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, window, ()| Ok(window.id));
        methods.add_method("getTitle", |_, window, ()| Ok(window.title.clone()));
        methods.add_method("getMessage", |_, window, ()| Ok(window.message.clone()));
        methods.add_method("getButtonCount", |_, window, ()| Ok(window.buttons.len()));
        methods.add_method("getChoiceCount", |_, window, ()| Ok(window.choices.len()));
        methods.add_method("getDefaultEnterButton", |_, window, ()| Ok(window.default_enter));
        methods.add_method("getDefaultEscapeButton", |_, window, ()| Ok(window.default_escape));
        methods.add_method("hasPriority", |_, window, ()| Ok(window.priority));

        methods.add_method_mut("setTitle", |_, window, title: Option<String>| {
            window.title = title.unwrap_or_default();
            Ok(true)
        });
        methods.add_method_mut("setMessage", |_, window, message: Option<String>| {
            window.message = message.unwrap_or_default();
            Ok(true)
        });
        // The datapack also hands over the text of a button, which counts as 0.
        methods.add_method_mut("addButton", |_, window, (id, text): (LuaValue, Option<String>)| {
            window.buttons.push((text.unwrap_or_default(), byte(&id)));
            Ok(true)
        });
        methods.add_method_mut("addChoice", |_, window, (id, text): (LuaValue, Option<String>)| {
            window.choices.push((text.unwrap_or_default(), byte(&id)));
            Ok(true)
        });
        methods.add_method_mut("setDefaultEnterButton", |_, window, id: LuaValue| {
            window.default_enter = byte(&id);
            Ok(true)
        });
        methods.add_method_mut("setDefaultEscapeButton", |_, window, id: LuaValue| {
            window.default_escape = byte(&id);
            Ok(true)
        });
        methods.add_method_mut("setPriority", |_, window, priority: LuaValue| {
            window.priority = !matches!(priority, LuaNil | LuaValue::Boolean(false));
            Ok(true)
        });

        // modalWindow:sendToPlayer(player)
        methods.add_method("sendToPlayer", |_, window, player: LuaValue| {
            let player = player.as_userdata().and_then(|player| player.borrow::<LuaPlayerRef>().ok());
            if player.is_some_and(|player| window.send_to(player.0)) {
                return Ok(LuaValue::Boolean(true));
            }
            tracing::error!("ModalWindow:sendToPlayer: player not found");
            Ok(LuaNil)
        });
    }
}

pub fn register_modalwindow(lua: &Lua) -> LuaResult<()> {
    let create = |_: &Lua, (id, title, message): (u32, Option<String>, Option<String>)| {
        Ok(LuaModalWindow::new(id, title.unwrap_or_default(), message.unwrap_or_default()))
    };
    lua.globals().set("ModalWindow", lua.create_function(create)?)
}

#[cfg(test)]
mod tests {
    use crate::game::game::{PlayerToWorldMessage, WorldToPlayerMessage};
    use crate::lua::functions::item_methods::tests::{run, with_script, PLAYER};

    #[test]
    fn an_answer_runs_the_callback_of_the_datapack_once() {
        with_script(|lua, world| {
            for file in [
                "data/libs/functions/revscriptsys.lua",
                "data/libs/functions/modal_window_helper.lua",
                "data/scripts/creaturescripts/others/modal_window_helper.lua",
            ] {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
                run(lua, &std::fs::read_to_string(path).unwrap());
            }
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(PLAYER, sender);
            run(
                lua,
                r#"
                pressed = 0
                local window = ModalWindow({ title = "Title", message = "Text" })
                window:addButton("Yes", function(player, button) pressed = pressed + button.id end)
                window:setDefaultEscapeButton("Yes")
                assert(window:sendToPlayer(player))
                "#,
            );
            let sent = std::iter::from_fn(|| receiver.try_recv().ok()).find_map(|message| match message {
                WorldToPlayerMessage::ModalWindow { id, buttons, default_escape, .. } => {
                    Some((id, buttons, default_escape))
                }
                _ => None,
            });
            let (id, buttons, default_escape) = sent.unwrap();
            assert_eq!((buttons, default_escape), (vec![("Yes".to_string(), 1)], 0));
            for window_id in [id + 1, id, id] {
                world.handle_message(PlayerToWorldMessage::ModalWindowAnswer {
                    player_id: PLAYER,
                    window_id,
                    button: 1,
                    choice: 0,
                });
            }
            assert_eq!(lua.globals().get::<u32>("pressed").unwrap(), 1);
        });
    }
}
