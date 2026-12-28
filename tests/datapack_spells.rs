//! Casts every instant spell of `data/scripts` from Lua and looks at the result,
//! so a script that calls a missing binding or a formula that stopped hurting
//! shows up here instead of in the server log.

use std::path::Path;

use open_tibia_rust::creatures::creature::Creature;
use open_tibia_rust::creatures::monster::monster::{extract_monster_types, Monster, MONSTER_TYPES};
use open_tibia_rust::creatures::player::combat_state::FLAG_IGNORE_SPELL_CHECK;
use open_tibia_rust::creatures::player::Player;
use open_tibia_rust::enums::creature::{CreatureType, VocationType};
use open_tibia_rust::game::cast::process_script_casts;
use open_tibia_rust::game::game::{GameWorld, SendLua};
use open_tibia_rust::game::spell_cast::{self, Said};
use open_tibia_rust::game::spell_registry;
use open_tibia_rust::items::container::Container;
use open_tibia_rust::items::item::Item;
use open_tibia_rust::lua::{datapack, world_bridge};
use open_tibia_rust::utils::definitions::{Direction, Position};
use open_tibia_rust::world::tile::Tile;

const CASTER: u32 = 1;
const MONSTER: u32 = 10;
const HEALTH: i32 = 50_000;

fn vocation(name: &str) -> VocationType {
    match name.to_ascii_lowercase().as_str() {
        "sorcerer" | "master sorcerer" => VocationType::MasterSorcerer,
        "druid" | "elder druid" => VocationType::ElderDruid,
        "paladin" | "royal paladin" => VocationType::RoyalPaladin,
        "knight" | "elite knight" => VocationType::EliteKnight,
        "monk" | "exalted monk" => VocationType::ExaltedMonk,
        _ => VocationType::None,
    }
}

/// What the spells that make an item use up.
fn backpack() -> Item {
    const BACKPACK: u16 = 2854;
    let mut inside = Container::new(BACKPACK.into(), 20);
    inside.items = [3147, 3277, 3289].map(|id| Item::from_type(id, 1)).into();
    let mut backpack = Item::from_type(BACKPACK, 1);
    backpack.container = Some(Box::new(inside));
    backpack
}

/// Caster facing a monster two tiles away on an open field.
fn world(vocation: VocationType) -> GameWorld {
    let mut world = GameWorld::default();
    for x in 90..=110 {
        for y in 90..=110 {
            let mut tile = Tile::new(Position::new(x, y, 7));
            tile.ground = Some(106);
            world.map.write().set_tile(tile);
        }
    }
    for (id, x, kind) in [(CASTER, 100, CreatureType::Player), (MONSTER, 101, CreatureType::Monster)]
    {
        let mut creature = Creature::new(id, format!("C{id}"), kind);
        creature.position = Position::new(x, 100, 7);
        creature.direction = Direction::East;
        creature.health = HEALTH;
        creature.health_max = 100_000;
        creature.mana = 50_000;
        creature.mana_max = 100_000;
        world.add_creature(creature);
        let position = Position::new(x, 100, 7);
        let mut tile = world.map.read().get_tile(&position).unwrap().clone();
        if !tile.creatures.contains(&id) {
            tile.creatures.push(id);
        }
        world.map.write().set_tile(tile);
    }
    world.monsters.insert(MONSTER, Monster::new(MONSTER, "Rat".into()));
    let mut player = Player::new(CASTER, 1);
    player.vocation = vocation;
    player.level = 500;
    player.magic_level = 100;
    player.health = HEALTH;
    player.health_max = 100_000;
    player.mana = 50_000;
    player.mana_max = 100_000;
    player.group_flags = FLAG_IGNORE_SPELL_CHECK;
    player.capacity = 1_000_000;
    player.max_capacity = 1_000_000;
    player.inventory[3] = Some(backpack());
    world.players.insert(CASTER, player);
    world.creatures.get_mut(&CASTER).unwrap().attack_target = Some(MONSTER);
    world
}

#[test]
fn every_instant_spell_runs() {
    // Load errors of the scripts are told in the log.
    let _ = tracing_subscriber::fmt().with_max_level(tracing::Level::WARN).try_init();
    open_tibia_rust::io::load_appearances(Path::new("data/items/appearances.dat")).unwrap();
    open_tibia_rust::io::xml::load_items_xml(Path::new("data/items/items.xml")).unwrap();
    let lua = open_tibia_rust::lua::create_lua_state().unwrap();
    lua.globals().set("CORE_DIRECTORY", "data").unwrap();
    lua.globals().set("DATA_DIRECTORY", "data-otservbr-global").unwrap();
    lua.load(std::fs::read_to_string("config.lua.dist").unwrap()).exec().unwrap();
    lua.load("SERVER_NAME = '' SERVER_MOTD = ''").exec().unwrap();
    let core = datapack::load_core(&lua, Path::new("data"));
    // The datapack only adds spells of monsters.
    let spells = spell_registry::instants();
    assert!(spells.len() > 150, "so {} magias", spells.len());
    let global = datapack::load_datapack(&lua, Path::new("data-otservbr-global"));
    assert!(global.scripts > 4000, "{global:?}");
    assert_eq!((core.errors, global.errors), (0, 0), "scripts com erro ao carregar");
    let monsters = extract_monster_types(&lua);
    assert!(monsters.contains_key("rat"));
    let _ = MONSTER_TYPES.set(monsters);

    let mut refused = Vec::new();
    let mut harmless = Vec::new();
    for spell in &spells {
        if spell.name.starts_with("House ") {
            continue; // needs a house
        }
        let name = spell.vocations.first().map(String::as_str).unwrap_or("");
        let mut world = world(vocation(name));
        world.lua = Some(SendLua(lua.clone()));
        let text = match spell.has_params {
            true => format!("{} \"C1\"", spell.words),
            false => spell.words.clone(),
        };
        world_bridge::set_world(&mut world);
        let said = spell_cast::say(&mut world, CASTER, &text, None);
        process_script_casts(&mut world);
        world_bridge::clear_world();
        if !matches!(said, Said::Cast(_)) {
            refused.push(spell.name.clone());
            continue;
        }
        if spell.is_attack() && spell.aggressive && world.creatures[&MONSTER].health == HEALTH {
            harmless.push(spell.name.clone());
        }
        assert!(world.creatures[&CASTER].health >= HEALTH, "{} fere quem lanca", spell.name);
    }
    harmless.sort();
    refused.sort();
    // They hurt over time or explode later.
    assert_eq!(
        harmless,
        [
            "Curse",
            "Divine Grenade",
            "Electrify",
            "Envenom",
            "Holy Flash",
            "Ignite",
            "Inflict Wound",
        ]
    );
    // They need the Wheel of Destiny, a party, a shield, a friend, a monster
    // that fights from afar, a hole or something else this field does not have.
    assert_eq!(
        refused,
        [
            "Avatar of Balance",
            "Avatar of Light",
            "Avatar of Nature",
            "Avatar of Steel",
            "Avatar of Storm",
            "Chivalrous Challenge",
            "Creature Illusion",
            "Divine Dazzle",
            "Divine Empowerment",
            "Druid familiar",
            "Enchant Party",
            "Enlighten Party",
            "Executioner's Throw",
            "Find Fiend",
            "Find Person",
            "Heal Friend",
            "Heal Party",
            "Ice Burst",
            "Knight familiar",
            "Levitate",
            "Magic Rope",
            "Monk Familiar",
            "Nature's Embrace",
            "Paladin familiar",
            "Protect Party",
            "Restore Balance",
            "Shield Bash",
            "Shield Slam",
            "Sorcerer familiar",
            "Spiritual Outburst",
            "Summon Creature",
            "Terra Burst",
            "Train Party",
        ]
    );
}
