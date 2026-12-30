//! What a client asks of one item besides using it: reading, writing and
//! turning it around. The item is a Lua reference, which finds it again when
//! it moved in the meantime.

use std::time::{SystemTime, UNIX_EPOCH};

use mlua::prelude::*;

use crate::enums::item::ItemAttribute;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::movement::MESSAGE_FAILURE;
use crate::game::use_target;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::{self, creature_value};
use crate::lua::event_dispatch;
use crate::lua::functions::item_ref::{self, Place};
use crate::lua::functions::position_functions::make_position_table;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Position};

/// Item each player has open in the text window.
const WRITE_ITEMS: &str = "__write_items";
const NOT_POSSIBLE: &str = "Sorry, not possible.";
const NOT_YOURS: &str = "This item is not yours.";

fn beside(at: Position, place: Position) -> bool {
    at.z == place.z && at.x.abs_diff(place.x) <= 1 && at.y.abs_diff(place.y) <= 1
}

fn refuse(world: &GameWorld, id: CreatureId, text: &str) {
    world.send_text_message(id, MESSAGE_FAILURE, text);
}

/// C++ `Player::setWriteItem`: every window has a number of its own.
fn set_write_item(lua: &Lua, id: CreatureId, item: Option<&LuaTable>, max_len: u16) -> LuaResult<u32> {
    let items = match lua.named_registry_value::<Option<LuaTable>>(WRITE_ITEMS)? {
        Some(items) => items,
        None => {
            let items = lua.create_table()?;
            lua.set_named_registry_value(WRITE_ITEMS, &items)?;
            items
        }
    };
    items.raw_set(id, item)?;
    let window = with_world_mut(|world| {
        let player = world.players.get_mut(&id)?;
        player.text_window_id = player.text_window_id.wrapping_add(1);
        player.max_write_len = max_len;
        Some(player.text_window_id)
    });
    Ok(window.flatten().unwrap_or(0))
}

/// Show the text of `item`, which the player may change up to `max_len` when
/// `writes` (C++ `Player::sendTextWindow`).
pub fn open_text_window(
    lua: &Lua,
    id: CreatureId,
    item: &LuaTable,
    max_len: u16,
    writes: bool,
) -> LuaResult<()> {
    let window_id = set_write_item(lua, id, Some(item), max_len)?;
    send_text_window(lua, id, window_id, &item_ref::snapshot(item), writes.then_some(max_len))
}

fn send_text_window(
    lua: &Lua,
    id: CreatureId,
    window_id: u32,
    item: &Item,
    max_len: Option<u16>,
) -> LuaResult<()> {
    let attribute = |key| item.get_attribute_string(key).unwrap_or_default().to_string();
    let text = attribute(ItemAttribute::Text);
    let date = match item.get_attribute_int(ItemAttribute::Date) {
        Some(date) if date != 0 => {
            let os: LuaTable = lua.globals().get("os")?;
            os.get::<LuaFunction>("date")?.call(("%Y-%m-%d %X", date))?
        }
        _ => String::new(),
    };
    let message = WorldToPlayerMessage::TextWindow {
        window_id,
        item_id: item.type_id,
        max_len: max_len.unwrap_or(text.len() as u16),
        text,
        writer: attribute(ItemAttribute::Writer),
        date,
    };
    with_world(|world| world.send_to_player(id, message));
    Ok(())
}

/// Use of a book, a sign or anything else with a text.
pub fn read_item(lua: &Lua, id: CreatureId, type_id: u16, position: Position) -> LuaResult<()> {
    let Some(it) = get_item_type(type_id) else { return Ok(()) };
    let LuaValue::Table(item) = item_ref::push_at(lua, id, type_id, position)? else { return Ok(()) };
    if it.flags.writable {
        return open_text_window(lua, id, &item, it.max_text_len, true);
    }
    let window_id = set_write_item(lua, id, None, 0)?;
    send_text_window(lua, id, window_id, &item_ref::snapshot(&item), None)
}

/// The client closed a text window with `text` in it (C++ `Game::playerWriteItem`).
pub fn write_item(lua: &Lua, id: CreatureId, window_id: u32, text: &str) -> LuaResult<()> {
    let player = with_world(|world| {
        let player = world.players.get(&id)?;
        let at = world.creatures.get(&id)?.position;
        let open = player.text_window_id == window_id && text.len() <= usize::from(player.max_write_len);
        open.then(|| (player.name.clone(), player.id, at))
    });
    let Some((name, guid, at)) = player.flatten() else { return Ok(()) };
    let items = lua.named_registry_value::<Option<LuaTable>>(WRITE_ITEMS)?;
    let item = items.as_ref().and_then(|items| items.raw_get::<Option<LuaTable>>(id).ok().flatten());

    let cancel = |text| {
        with_world(|world| refuse(world, id, text));
        Ok(())
    };
    let Some(item) = item.filter(|item| item_ref::read(item, |_| Some(())).is_some()) else {
        return cancel(NOT_POSSIBLE);
    };
    let now = item_ref::snapshot(&item);
    if now.has_owner() && !now.is_owner(id) && !now.is_owner(guid) {
        return cancel(NOT_YOURS);
    }
    let within_reach = match item_ref::place(&item) {
        // Shown by a script, which gives it to the player for the occasion.
        Some(Place::Loose(_)) => true,
        Some(Place::Held { player, .. } | Place::Depot { player, .. }) => player == id,
        Some(Place::Ground { position, .. } | Place::Floor(position) | Place::InGround { position, .. }) => {
            beside(at, position)
        }
        _ => false,
    };
    if !within_reach {
        return cancel(NOT_POSSIBLE);
    }

    if creature_events::text_edit(lua, id, &item, text) {
        write_text(&item, text, &name);
        let next = get_item_type(now.type_id).map_or(0, |it| it.write_once_to);
        if next != 0 {
            item_ref::reshape(&item, |item| item.turn_into(next, None));
        }
    }
    set_write_item(lua, id, None, 0).map(|_| ())
}

fn write_text(item: &LuaTable, text: &str, writer: &str) {
    let date = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs() as i64);
    item_ref::change(item, |item| {
        if text.is_empty() {
            for key in [ItemAttribute::Text, ItemAttribute::Writer, ItemAttribute::Date] {
                item.remove_attribute(key);
            }
        } else if item.get_attribute_string(ItemAttribute::Text) != Some(text) {
            item.set_attribute_string(ItemAttribute::Text, text.to_string());
            item.set_attribute_string(ItemAttribute::Writer, writer.to_string());
            item.set_attribute_int(ItemAttribute::Date, date);
        }
    });
}

/// C++ `Game::playerRotateItem`, for an item beside the player.
pub fn rotate_item(lua: &Lua, id: CreatureId, type_id: u16, position: Position) -> LuaResult<()> {
    let Some(it) = get_item_type(type_id) else { return Ok(()) };
    let refusal = with_world(|world| {
        let at = world.creatures.get(&id)?.position;
        let item = crate::game::item_system::locate(world, id, position, type_id);
        if !item.is_some_and(|item| item.unique_id == 0) || !it.flags.rotatable {
            return Some(NOT_POSSIBLE);
        }
        if use_target::house_refuses(world, id, position, type_id) {
            return Some(use_target::CANNOT_USE);
        }
        (position.x != 0xFFFF && !beside(at, position)).then_some("There is no way.")
    });
    if let Some(text) = refusal.flatten() {
        with_world(|world| refuse(world, id, text));
        return Ok(());
    }
    let LuaValue::Table(item) = item_ref::push_at(lua, id, type_id, position)? else { return Ok(()) };
    let now = item_ref::snapshot(&item);
    let guid = with_world(|world| world.players.get(&id).map(|player| player.id)).flatten();
    if now.has_owner() && !now.is_owner(id) && !guid.is_some_and(|guid| now.is_owner(guid)) {
        with_world(|world| refuse(world, id, NOT_YOURS));
        return Ok(());
    }
    let args = [
        creature_value(lua, Some(id)),
        LuaValue::Table(item.clone()),
        LuaValue::Table(make_position_table(lua, position)?),
    ];
    if !event_dispatch::event_callback_allows(lua, "playerOnRotateItem", &args) {
        return Ok(());
    }
    if it.rotate_to != 0 {
        item_ref::reshape(&item, |item| item.turn_into(it.rotate_to, None));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::game::PlayerToWorldMessage;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::lua::functions::item_methods::tests::{run, with_script, PLAYER};
    use crate::world::tile::TileItem;

    const LETTER: u16 = 3505;
    const SEALED: u16 = 3506;
    const CHAIR: u16 = 2775;
    const TURNED: u16 = 2776;
    const HERE: Position = Position { x: 100, y: 100, z: 7 };

    fn items() {
        let mut letter = ItemType { max_text_len: 20, write_once_to: SEALED, ..ItemType::new(LETTER) };
        (letter.flags.readable, letter.flags.writable) = (true, true);
        let mut sealed = ItemType::new(SEALED);
        sealed.flags.readable = true;
        let mut chair = ItemType { rotate_to: TURNED, ..ItemType::new(CHAIR) };
        chair.flags.rotatable = true;
        use_item_types([letter, sealed, chair, ItemType::new(TURNED)]);
    }

    /// Text windows sent: number, longest text and text.
    fn windows(sent: &mut tokio::sync::mpsc::UnboundedReceiver<WorldToPlayerMessage>) -> Vec<(u32, u16, String)> {
        std::iter::from_fn(|| sent.try_recv().ok())
            .filter_map(|message| match message {
                WorldToPlayerMessage::TextWindow { window_id, max_len, text, .. } => {
                    Some((window_id, max_len, text))
                }
                _ => None,
            })
            .collect()
    }

    fn write(world: &mut GameWorld, window_text_id: u32, text: &str) {
        world.handle_message(PlayerToWorldMessage::TextWindow {
            player_id: PLAYER,
            window_text_id,
            new_text: text.into(),
        });
    }

    #[test]
    fn a_letter_is_written_once() {
        with_script(|_, world| {
            items();
            world.map.write().get_tile_mut(&HERE).unwrap().items.push(TileItem::new(LETTER));
            let (sender, mut sent) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(PLAYER, sender);
            let open = |world: &mut GameWorld, sprite_id| {
                world.tick_count += 20;
                world.handle_message(PlayerToWorldMessage::UseItem {
                    player_id: PLAYER,
                    pos: HERE,
                    sprite_id,
                    stack_pos: 1,
                    index: 0,
                });
            };
            let type_id = |world: &GameWorld| world.map.read().get_tile(&HERE).unwrap().items[0].type_id;

            open(world, LETTER);
            assert_eq!(windows(&mut sent), [(1, 20, String::new())]);
            write(world, 2, "wrong window");
            write(world, 1, "longer than what fits in it");
            assert_eq!(type_id(world), LETTER);
            write(world, 1, "Thais");
            assert_eq!(type_id(world), SEALED);

            open(world, SEALED);
            assert_eq!(windows(&mut sent), [(3, 5, "Thais".into())]);
            write(world, 3, "");
            open(world, SEALED);
            assert_eq!(windows(&mut sent)[0].2, "Thais", "only to read");
        });
    }

    #[test]
    fn a_script_shows_a_text_and_may_refuse_the_new_one() {
        with_script(|lua, world| {
            items();
            let (sender, mut sent) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(PLAYER, sender);
            run(
                lua,
                r#"
                local event = CreatureEvent("Editor")
                event:onTextEdit(function(player, item, text)
                    edited = item:getId() .. text
                    return false
                end)
                event:register()
                player:registerEvent("Editor")
                assert(player:showTextDialog(3505, "old", true))
                assert(not player:showTextDialog(nil))
                "#,
            );
            assert_eq!(windows(&mut sent), [(1, 20, "old".into())]);
            write(world, 1, "new");
            assert_eq!(lua.globals().get::<String>("edited").unwrap(), "3505new");
        });
    }

    #[test]
    fn furniture_turns_around() {
        with_script(|_, world| {
            items();
            let tile = |world: &GameWorld| {
                let map = world.map.read();
                let items = &map.get_tile(&HERE).unwrap().items;
                (items[0].type_id, items[0].action_id)
            };
            let mut chair = TileItem::new(CHAIR);
            chair.action_id = 5;
            world.map.write().get_tile_mut(&HERE).unwrap().items.push(chair);
            let rotate = |world: &mut GameWorld, sprite_id| {
                world.handle_message(PlayerToWorldMessage::RotateItem {
                    player_id: PLAYER,
                    pos: HERE,
                    sprite_id,
                    stack_pos: 1,
                });
            };
            rotate(world, CHAIR);
            assert_eq!(tile(world), (TURNED, 5));
            rotate(world, TURNED);
            assert_eq!(tile(world), (TURNED, 5), "it does not rotate");
        });
    }
}
