//! The modules of the datapack, called the way the client calls them.

use crate::creatures::player::player::Player;
use crate::creatures::Creature;
use crate::enums::creature::CreatureType;
use crate::game::game::{GameWorld, SendLua, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::items::item_type::{use_item_types, ItemType};
use crate::lua::event_dispatch::{
    clear_module_recvbyte_registry, dispatch_module_recvbyte, is_module_recvbyte_registered,
    lock_module_recvbyte_for_test,
};
use tokio::sync::mpsc::UnboundedReceiver;

const PLAYER: u32 = 7;
const BAZAAR: u8 = 0x76;
const HELMET: u16 = 3351;
const ARROW: u16 = 3447;
const BACKPACK: u16 = 2854;

fn datapack() -> mlua::Lua {
    crate::io::xml::load_vocations_for_tests();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let lua = crate::lua::environment::create_lua_state().unwrap();
    for (name, value) in [("CORE_DIRECTORY", "data"), ("DATA_DIRECTORY", "data-otservbr-global")] {
        lua.globals().set(name, root.join(value).to_string_lossy().into_owned()).unwrap();
    }
    lua.globals().set("SERVER_NAME", "test").unwrap();
    for file in ["config.lua.dist", "data/core.lua"] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        lua.load(source).set_name(file).exec().unwrap_or_else(|error| panic!("{file}: {error}"));
    }
    let modules = root.join("data/modules/modules.xml");
    let lines = std::fs::read_to_string(&modules).unwrap().matches("<module ").count();
    assert_eq!(crate::lua::load_modules(&lua, &modules).unwrap() as usize, lines);
    crate::lua::runtime_bindings::register_runtime_bindings(&lua).unwrap();
    lua
}

#[test]
fn the_store_search_takes_plain_text() {
    let _registry = lock_module_recvbyte_for_test();
    let lua = datapack();
    let found = |text: &str| -> usize {
        let search: mlua::Function = lua.load("return GameStore.fuzzySearchOffer").eval().unwrap();
        search.call::<mlua::Table>(text).unwrap().raw_len()
    };
    assert!(found("Potion") > 0);
    assert_eq!([found("(%"), found(".*potion")], [0, 0], "not a pattern");
    clear_module_recvbyte_registry();
}

/// A native method wins over a function of the datapack with the same name.
#[test]
fn no_native_method_hides_a_function_of_the_datapack() {
    let _registry = lock_module_recvbyte_for_test();
    let lua = datapack();
    let player = lua.create_userdata(crate::lua::refs::LuaPlayerRef(PLAYER)).unwrap();
    let class: mlua::Table = lua.globals().get("Player").unwrap();
    let functions: Vec<(String, mlua::Function)> = class
        .pairs::<mlua::Value, mlua::Value>()
        .filter_map(|pair| match pair.unwrap() {
            (mlua::Value::String(name), mlua::Value::Function(function)) => {
                (function.info().what == "Lua").then(|| (name.to_string_lossy(), function))
            }
            _ => None,
        })
        .collect();
    use mlua::ObjectLike;
    assert!(functions.len() > 50, "{}", functions.len());
    let mut hidden: Vec<String> = functions
        .into_iter()
        .filter(|(name, function)| {
            player.get::<mlua::Function>(name.as_str()).unwrap() != *function
        })
        .map(|(name, _)| name)
        .collect();
    hidden.sort();
    assert_eq!(hidden, [""; 0]);
    clear_module_recvbyte_registry();
}

/// `true` at the end asks for the tries as they are, without the server rate.
#[test]
fn the_rate_of_skills_is_up_to_the_datapack() {
    let _registry = lock_module_recvbyte_for_test();
    let lua = datapack();
    let events = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/events");
    crate::lua::events_xml::load(&lua, &events).unwrap();
    let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
    let mut player = Player::new(PLAYER, 1);
    player.skills[2].level = 10;
    world.players.insert(PLAYER, player);
    world.creatures.insert(PLAYER, Creature::new(PLAYER, "Seller".into(), CreatureType::Player));
    crate::lua::world_bridge::set_world(&mut world);
    lua.globals().set("player", crate::lua::refs::LuaPlayerRef(PLAYER)).unwrap();
    let applied: (bool, bool) = lua
        .load(
            "local applied = {}
             function IsRunningGlobalDatapack() return true end
             function isSkillGrowthLimited()
                 applied[#applied + 1] = APPLY_SKILL_MULTIPLIER
                 return true
             end
             player:addSkillTries(SKILL_SWORD, 1)
             player:addManaSpent(1, true)
             assert(#applied == 2)
             return applied[1], applied[2]",
        )
        .eval()
        .unwrap();
    crate::lua::world_bridge::clear_world();
    assert_eq!(applied, (true, false));
    clear_module_recvbyte_registry();
}

fn packets(receiver: &mut UnboundedReceiver<WorldToPlayerMessage>) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| receiver.try_recv().ok())
        .filter_map(|message| match message {
            WorldToPlayerMessage::RawMessage { data } => Some(data),
            _ => None,
        })
        .collect()
}

fn contains(packet: &[u8], text: &str) -> bool {
    packet.windows(text.len()).any(|window| window == text.as_bytes())
}

#[test]
fn the_client_gets_its_dialog() {
    let _registry = lock_module_recvbyte_for_test();
    let mut helmet = ItemType { id: HELMET, name: "steel helmet".into(), ..ItemType::default() };
    helmet.upgrade_classification = 1;
    let mut arrow = ItemType { id: ARROW, name: "arrow".into(), ..ItemType::default() };
    arrow.flags.stackable = true;
    let mut backpack = ItemType { id: BACKPACK, name: "backpack".into(), max_items: 20, ..ItemType::default() };
    backpack.flags.container = true;
    let _items = use_item_types([helmet, arrow, backpack]);

    let lua = datapack();
    assert!(is_module_recvbyte_registered(BAZAAR));
    let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
    let mut creature = Creature::new(PLAYER, "Seller".into(), CreatureType::Player);
    creature.outfit.look_type = 128;
    let mut player = Player::new(PLAYER, 1);
    player.level = 20;
    let mut item = Item::new(0, HELMET);
    item.tier = 3;
    let arrows = Item::from_type(ARROW, 40);
    let mut bag = Item::from_type(BACKPACK, 1);
    bag.ensure_container().unwrap().items.push(item.clone());
    let mut backpack = Item::from_type(BACKPACK, 1);
    backpack.ensure_container().unwrap().items.push(bag);
    player.inventory[3] = Some(backpack);
    player.inventory[10] = Some(arrows.clone());
    player.fill_depot_box(1, vec![item]);
    player.depot_inbox.items.push(arrows);
    world.creatures.insert(PLAYER, creature);
    world.players.insert(PLAYER, player);
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    world.player_senders.insert(PLAYER, sender);
    world.lua = Some(SendLua::new(lua));
    crate::lua::world_bridge::set_world(&mut world);
    let mut ask = |data: &[u8]| {
        // The client asks for two blocks at once.
        assert!(dispatch_module_recvbyte(world.lua.as_ref().unwrap(), PLAYER, BAZAAR, data));
        packets(&mut receiver)
    };

    let conditions = ask(&[0]);
    assert_eq!(conditions.len(), 2, "{conditions:?}");
    assert_eq!(conditions[0][..12], [0x80, 0, 6, 0, b'S', b'e', b'l', b'l', b'e', b'r', 20, 0]);
    assert!(contains(&conditions[0], "Your account must be registered."));
    assert_eq!(conditions[1][..3], [0x80, 3, 5]);
    assert!(contains(&conditions[1], "Level 20"));

    let items = ask(&[1]);
    // In the inventory, its bags, the inbox and the depot, with their tier.
    let mut expected = vec![0x80, 1, 3, 0];
    for (id, rest) in [(BACKPACK, &[2, 0, 0, 0][..]), (HELMET, &[3, 2, 0, 0, 0]), (ARROW, &[80, 0, 0, 0])] {
        expected.extend_from_slice(&id.to_le_bytes());
        expected.extend_from_slice(rest);
    }
    assert_eq!(items, [expected]);

    // Price, end, items, store items and highlights.
    let summary = ask(&[2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(summary[0][..2], [0x80, 4]);
    assert!(contains(&summary[0], "The starting price must be at least"));
    crate::lua::world_bridge::clear_world();
    clear_module_recvbyte_registry();
}

/// The hireling module gets the outfit packet first, and reads it only while
/// the player dresses a hireling.
#[test]
fn an_outfit_is_for_the_player_unless_a_hireling_is_being_dressed() {
    use crate::io::xml::{load_mounts, load_outfits, MOUNTS, OUTFITS};
    let xml = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/XML");
    OUTFITS.get_or_init(|| load_outfits(&xml.join("outfits.xml")).unwrap());
    MOUNTS.get_or_init(|| load_mounts(&xml.join("mounts.xml")).unwrap());
    let _registry = lock_module_recvbyte_for_test();
    let lua = datapack();
    let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
    let mut creature = Creature::new(PLAYER, "Dresser".into(), CreatureType::Player);
    creature.outfit.look_type = 128;
    let mut player = Player::new(PLAYER, 1);
    player.sex = crate::enums::creature::PlayerSex::Male;
    player.premium_ends = i64::MAX;
    player.outfit = creature.outfit;
    world.creatures.insert(PLAYER, creature);
    world.players.insert(PLAYER, player);
    world.lua = Some(SendLua::new(lua));
    crate::lua::world_bridge::set_world(&mut world);

    let wear = |world: &mut GameWorld, kind: u8, look: u8, addons: u8, mount: Option<u16>| {
        let [low, high] = mount.unwrap_or(0).to_le_bytes();
        let mut data = vec![0xD3, kind, look, 0, 1, 2, 3, 200, addons];
        data.extend([low, high, 5, 6, 7, 8, mount.is_some().into(), 0, 0, 0]);
        let mut msg = crate::network::message::NetworkMessage::from_bytes(data);
        let packet = crate::server::protocol::protocolgame::parse::parse_packet(&mut msg);
        let crate::server::protocol::protocolgame::parse::GamePacket::ModuleRecvbyte { opcode, raw_data } =
            packet.unwrap().unwrap()
        else {
            panic!("the module is registered");
        };
        world.handle_message(crate::game::PlayerToWorldMessage::ModuleRecvbyte { player_id: PLAYER, opcode, raw_data });
        let outfit = world.creatures[&PLAYER].outfit;
        assert_eq!(world.players[&PLAYER].outfit, outfit);
        (outfit.look_type, outfit.look_mount)
    };
    // Not dressing a hireling: trying on, addons and mounts that are not owned.
    assert_eq!(wear(&mut world, 1, 129, 0, None), (128, 0));
    assert_eq!(wear(&mut world, 0, 129, 3, None), (128, 0));
    assert_eq!(wear(&mut world, 0, 129, 0, Some(368)), (128, 0));
    assert_eq!(wear(&mut world, 0, 129, 0, None), (129, 0));
    assert_eq!(world.creatures[&PLAYER].outfit.look_feet, 132);
    let lua = |world: &GameWorld, code: &str| {
        let lua = &world.lua.as_ref().unwrap().0;
        lua.globals().set("player", crate::lua::refs::LuaPlayerRef(PLAYER)).unwrap();
        lua.load(code).exec().unwrap();
    };
    lua(&world, "player:addMount(1)");
    assert_eq!(wear(&mut world, 0, 130, 0, Some(368)), (130, 368));

    lua(&world, "HIRELING_OUTFIT_CHANGING[player:getGuid()] = 5");
    assert_eq!(wear(&mut world, 0, 129, 0, None), (130, 368));
    crate::lua::world_bridge::clear_world();
    clear_module_recvbyte_registry();
}
