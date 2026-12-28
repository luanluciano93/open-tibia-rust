//! Casts every instant spell of `data/scripts` from Lua and looks at the result,
//! so a script that calls a missing binding or a formula that stopped hurting
//! shows up here instead of in the server log.

use std::path::Path;

use open_tibia_rust::creatures::creature::Creature;
use open_tibia_rust::creatures::player::Player;
use open_tibia_rust::enums::creature::{CreatureType, VocationType};
use open_tibia_rust::game::game::GameWorld;
use open_tibia_rust::game::spell_cast::{create_variant, resolve_target};
use open_tibia_rust::game::spell_registry;
use open_tibia_rust::lua::{refs::LuaPlayerRef, world_bridge};
use open_tibia_rust::utils::definitions::{Direction, Position};
use open_tibia_rust::world::tile::Tile;

const CASTER: u32 = 1;
const MONSTER: u32 = 10;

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
        creature.health = 50_000;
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
    let mut player = Player::new(CASTER, 1);
    player.vocation = vocation;
    player.level = 500;
    player.magic_level = 100;
    world.players.insert(CASTER, player);
    world.creatures.get_mut(&CASTER).unwrap().attack_target = Some(MONSTER);
    world
}

#[test]
fn every_instant_spell_runs() {
    let lua = open_tibia_rust::lua::create_lua_state().unwrap();
    lua.globals().set("CORE_DIRECTORY", "data").unwrap();
    lua.globals().set("DATA_DIRECTORY", "data-otservbr-global").unwrap();
    lua.load(std::fs::read_to_string("config.lua.dist").unwrap()).exec().unwrap();
    lua.load("SERVER_NAME = '' SERVER_MOTD = ''").exec().unwrap();
    lua.load(std::fs::read_to_string("data/global.lua").unwrap()).exec().unwrap();
    for dir in ["data/libs", "data/scripts/lib", "data/scripts/spells", "data/scripts/runes"] {
        let (count, errors) = open_tibia_rust::lua::load_scripts(&lua, Path::new(dir)).unwrap();
        assert!(count > 0, "{dir}: nada carregado");
        assert_eq!(errors, 0, "{dir}: scripts com erro ao carregar");
    }
    spell_registry::finalize();

    let spells: mlua::Table = lua.globals().get("__spells").unwrap();
    let mut words: Vec<String> =
        spells.pairs::<String, mlua::Table>().map(|pair| pair.unwrap().0).collect();
    words.sort();
    assert!(words.len() > 150, "so {} magias", words.len());

    let mut failed = Vec::new();
    let mut harmless = Vec::new();
    for words in &words {
        let spell = spell_registry::find_spell(words).unwrap();
        if spell.name.starts_with("House ") {
            continue; // needs a house
        }
        let script: mlua::Table = spells.get(words.as_str()).unwrap();
        let Ok(callback) = script.get::<mlua::Function>("_onCastSpell") else {
            continue;
        };
        let name = spell.vocations.first().map(String::as_str).unwrap_or("");
        let mut world = world(vocation(name));
        let param = spell.extra.has_params.then_some("C1");
        let target = match resolve_target(&world, CASTER, spell, param, None) {
            Ok(target) => target,
            Err(message) => {
                // Healing a friend is refused on the caster itself.
                if spell.extra.allow_on_self {
                    failed.push(format!("{}: {message}", spell.name));
                }
                continue;
            }
        };
        let variant = create_variant(&lua, &target, Some(&spell.name)).unwrap();
        world_bridge::set_world(&mut world);
        let caster = lua.create_userdata(LuaPlayerRef(CASTER)).unwrap();
        let result = callback.call::<mlua::MultiValue>((caster, variant));
        world_bridge::clear_world();
        if let Err(error) = result {
            let text = error.to_string();
            failed.push(format!("{}: {}", spell.name, text.lines().next().unwrap_or_default()));
        }
        let queued = open_tibia_rust::combat::take_script_damage();
        let hurts = queued.iter().any(|hit| hit.target_id == MONSTER && hit.amount > 0);
        if spell.group == "attack" && spell.extra.aggressive && !hurts {
            harmless.push(spell.name.clone());
        }
        assert!(
            queued.iter().all(|hit| hit.target_id != CASTER),
            "{} fere quem lanca",
            spell.name
        );
    }
    // Attack spells without damage in this field: they need the Wheel of Destiny
    // (Ice Burst, Terra Burst, Executioner's Throw), a shield, a fist weapon and
    // a path to the monster (Chained Penance, Spiritual Outburst), hurt over
    // time or explode later (Divine Grenade).
    harmless.sort();
    assert_eq!(
        harmless,
        [
            "Chained Penance",
            "Curse",
            "Divine Grenade",
            "Electrify",
            "Envenom",
            "Executioner's Throw",
            "Holy Flash",
            "Ice Burst",
            "Ignite",
            "Inflict Wound",
            "Shield Bash",
            "Shield Slam",
            "Spiritual Outburst",
            "Terra Burst",
        ]
    );
    assert!(failed.is_empty(), "{} magias falharam:\n{}", failed.len(), failed.join("\n"));
}
