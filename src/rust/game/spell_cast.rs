//! Where an instant spell lands (C++ `InstantSpell::playerCastInstant`) and the
//! variant handed to its `onCastSpell` script.

use crate::game::combat_system::world_has_sight_clear_pub;
use crate::game::game::GameWorld;
use crate::game::spell_registry::SpellData;
use crate::utils::definitions::{CreatureId, Position};

/// Range of a spell without `spell:range()`: the client viewport.
const VIEWPORT_X: i32 = 8;
const VIEWPORT_Y: i32 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellTarget {
    Creature(CreatureId),
    Position(Position),
    Text(String),
}

/// Resolve the target of `spell`, or the message explaining why it cannot be
/// cast. `aim` is the tile sent by the 15.25 client in the say packet.
pub fn resolve_target(
    world: &GameWorld,
    player_id: CreatureId,
    spell: &SpellData,
    param: Option<&str>,
    aim: Option<Position>,
) -> Result<SpellTarget, &'static str> {
    const NOT_POSSIBLE: &str = "Sorry, not possible.";
    let caster = world.creatures.get(&player_id).ok_or(NOT_POSSIBLE)?;
    let extra = &spell.extra;
    let from = caster.position;

    if extra.aggressive && tile_is_protection_zone(world, &from) {
        return Err("This action is not permitted in a protection zone.");
    }
    if extra.self_target {
        return Ok(SpellTarget::Creature(player_id));
    }

    if extra.need_target || extra.caster_target_or_direction {
        let target = match param.filter(|_| extra.has_params) {
            Some(name) => find_player(world, name),
            None => caster.attack_target,
        };
        let target = target
            .and_then(|id| world.creatures.get(&id))
            .filter(|creature| creature.health > 0);
        let Some(target) = target else {
            if extra.caster_target_or_direction {
                return Ok(SpellTarget::Position(from + caster.direction));
            }
            return Err(if extra.has_params && param.is_some() {
                "A player with this name is not online."
            } else {
                "You can only use it on creatures."
            });
        };
        if target.id == player_id && !extra.allow_on_self {
            return Err(NOT_POSSIBLE);
        }
        let to = target.position;
        if !in_range(from, to, extra.range)
            || (extra.block_walls && !world_has_sight_clear_pub(world, from, to))
        {
            return Err("Creature is not reachable.");
        }
        return Ok(SpellTarget::Creature(target.id));
    }

    if extra.has_params {
        return Ok(SpellTarget::Text(param.unwrap_or_default().to_string()));
    }
    if extra.need_direction {
        return Ok(SpellTarget::Position(from + caster.direction));
    }
    let Some(aim) = aim.filter(|aim| extra.need_position && aim.x != 0) else {
        return Ok(SpellTarget::Position(from));
    };
    if aim.z != from.z {
        return Err(NOT_POSSIBLE);
    }
    if !in_range(from, aim, extra.range) {
        return Err("Destination is out of reach.");
    }
    if extra.block_walls && !world_has_sight_clear_pub(world, from, aim) {
        return Err("You cannot throw there.");
    }
    if extra.aggressive && tile_is_protection_zone(world, &aim) {
        return Err("This action is not permitted in a protection zone.");
    }
    Ok(SpellTarget::Position(aim))
}

fn in_range(from: Position, to: Position, range: Option<i32>) -> bool {
    let (range_x, range_y) = range.map_or((VIEWPORT_X, VIEWPORT_Y), |range| (range, range));
    from.z == to.z
        && i32::from(from.x.abs_diff(to.x)) <= range_x
        && i32::from(from.y.abs_diff(to.y)) <= range_y
}

fn tile_is_protection_zone(world: &GameWorld, position: &Position) -> bool {
    world
        .map
        .read()
        .get_tile(position)
        .is_some_and(|tile| tile.flags.protection_zone)
}

fn find_player(world: &GameWorld, name: &str) -> Option<CreatureId> {
    world
        .players
        .keys()
        .copied()
        .find(|id| {
            world
                .creatures
                .get(id)
                .is_some_and(|creature| creature.name.eq_ignore_ascii_case(name))
        })
}

/// Variant table with the metatable created in `lua/environment.rs`.
pub fn create_variant(
    lua: &mlua::Lua,
    target: &SpellTarget,
    instant_name: Option<&str>,
) -> mlua::Result<mlua::Value> {
    let variant = lua.create_table()?;
    match target {
        SpellTarget::Creature(id) => {
            variant.set("_val", *id)?;
            variant.set("type", 1)?;
        }
        SpellTarget::Text(text) => {
            variant.set("_val", text.as_str())?;
            variant.set("type", 2)?;
        }
        SpellTarget::Position(position) => {
            let position =
                crate::lua::functions::position_functions::make_position_table(lua, *position)?;
            variant.set("_val", position)?;
            variant.set("type", 3)?;
        }
    }
    if let Some(name) = instant_name {
        variant.set("instantName", name)?;
    }
    let metatable: mlua::Table = lua.globals().get("Variant")?;
    variant.set_metatable(Some(metatable));
    Ok(mlua::Value::Table(variant))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::game::spell_registry::SpellExtra;
    use crate::utils::definitions::Direction;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for (id, x) in [(1, 100), (2, 104)] {
            let mut creature = Creature::new(id, format!("P{id}"), CreatureType::Player);
            creature.position = Position::new(x, 100, 7);
            creature.direction = Direction::East;
            creature.health = 100;
            creature.health_max = 100;
            world.add_creature(creature);
            world.players.insert(id, Player::new(id, 1));
        }
        world
    }

    fn spell(extra: SpellExtra) -> SpellData {
        SpellData { extra, ..SpellData::default() }
    }

    #[test]
    fn aimed_spell_lands_on_the_clicked_tile() {
        let world = world();
        let spell = spell(SpellExtra {
            need_position: true,
            range: Some(5),
            ..SpellExtra::default()
        });
        let cast = |aim| resolve_target(&world, 1, &spell, None, aim);
        let near = Position::new(103, 98, 7);
        assert_eq!(cast(Some(near)), Ok(SpellTarget::Position(near)));
        assert!(cast(Some(Position::new(106, 100, 7))).is_err(), "fora do alcance");
        assert!(cast(Some(Position::new(103, 98, 6))).is_err(), "outro andar");
        // Without an aimed tile (old hotkeys) it lands on the caster.
        assert_eq!(cast(None), Ok(SpellTarget::Position(Position::new(100, 100, 7))));
    }

    #[test]
    fn aim_is_ignored_by_other_spells() {
        let world = world();
        let plain = spell(SpellExtra::default());
        let aim = Some(Position::new(103, 98, 7));
        assert_eq!(
            resolve_target(&world, 1, &plain, None, aim),
            Ok(SpellTarget::Position(Position::new(100, 100, 7)))
        );
        let wave = spell(SpellExtra { need_direction: true, ..SpellExtra::default() });
        assert_eq!(
            resolve_target(&world, 1, &wave, None, aim),
            Ok(SpellTarget::Position(Position::new(101, 100, 7)))
        );
    }

    #[test]
    fn targeted_spell_needs_a_reachable_target() {
        let mut world = world();
        let strike = spell(SpellExtra {
            need_target: true,
            range: Some(3),
            ..SpellExtra::default()
        });
        assert!(resolve_target(&world, 1, &strike, None, None).is_err(), "sem alvo");
        world.creatures.get_mut(&1).unwrap().attack_target = Some(2);
        assert!(resolve_target(&world, 1, &strike, None, None).is_err(), "longe demais");
        world.creatures.get_mut(&2).unwrap().position = Position::new(103, 100, 7);
        assert_eq!(
            resolve_target(&world, 1, &strike, None, None),
            Ok(SpellTarget::Creature(2))
        );
    }

    #[test]
    fn healing_a_friend_uses_the_name_parameter() {
        let world = world();
        let sio = spell(SpellExtra {
            need_target: true,
            has_params: true,
            aggressive: false,
            allow_on_self: false,
            ..SpellExtra::default()
        });
        let cast = |name| resolve_target(&world, 1, &sio, Some(name), None);
        assert_eq!(cast("p2"), Ok(SpellTarget::Creature(2)));
        assert!(cast("p1").is_err(), "nao vale em si mesmo");
        assert!(cast("ninguem").is_err());
    }

    // ── Lua combat → world ─────────────────────────────────────────────────

    /// Player 1 at (100,100) facing east; monsters 10, 11 and 12 on the tiles
    /// (101,100), (103,100) and (100,103), all with 1000 HP.
    fn battlefield() -> GameWorld {
        let mut world = GameWorld::default();
        for (id, x, y) in [(1, 100, 100), (10, 101, 100), (11, 103, 100), (12, 100, 103)] {
            let kind = if id == 1 { CreatureType::Player } else { CreatureType::Monster };
            let mut creature = Creature::new(id, format!("C{id}"), kind);
            creature.position = Position::new(x, y, 7);
            creature.direction = Direction::East;
            creature.health = 1000;
            creature.health_max = 1000;
            creature.mana_max = 100;
            world.add_creature(creature);
            let mut tile = crate::world::tile::Tile::new(Position::new(x, y, 7));
            tile.creatures.push(id);
            world.map.write().set_tile(tile);
        }
        let mut player = Player::new(1, 1);
        player.level = 100;
        player.magic_level = 50;
        world.players.insert(1, player);
        world
    }

    /// Run `script` with `caster` and `var` defined and land what it queued.
    fn cast(world: &mut GameWorld, target: SpellTarget, script: &str) {
        let lua = crate::lua::environment::create_lua_state().unwrap();
        crate::lua::world_bridge::set_world(world);
        lua.globals()
            .set("caster", lua.create_userdata(crate::lua::refs::LuaPlayerRef(1)).unwrap())
            .unwrap();
        lua.globals().set("var", create_variant(&lua, &target, None).unwrap()).unwrap();
        let result = lua.load(script).exec();
        crate::lua::world_bridge::clear_world();
        result.unwrap();
        crate::game::combat_system::process_script_damage(world);
    }

    fn lost(world: &GameWorld, id: CreatureId) -> i32 {
        1000 - world.creatures[&id].health
    }

    const FIRE: &str = "local combat = Combat()
        combat:setParameter(COMBAT_PARAM_TYPE, COMBAT_FIREDAMAGE)
        function onGetFormulaValues() return -100, -100 end
        combat:setCallback(CALLBACK_PARAM_LEVELMAGICVALUE, 'onGetFormulaValues')\n";

    #[test]
    fn script_damage_takes_health_from_the_target_only() {
        let mut world = battlefield();
        cast(
            &mut world,
            SpellTarget::Creature(10),
            &format!("{FIRE} assert(combat:execute(caster, var))"),
        );
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 1)], [100, 0, 0]);
    }

    #[test]
    fn combat_keeps_the_callback_it_was_given() {
        // Every spell file redefines the same global after registering its own.
        let mut world = battlefield();
        cast(
            &mut world,
            SpellTarget::Creature(10),
            &format!(
                "{FIRE} function onGetFormulaValues() return -900, -900 end
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!(lost(&world, 10), 100);
    }

    #[test]
    fn beam_follows_the_direction_of_the_variant() {
        let mut world = battlefield();
        // 3 tiles forward, starting at the tile in front of the caster.
        cast(
            &mut world,
            SpellTarget::Position(Position::new(101, 100, 7)),
            &format!(
                "{FIRE} combat:setArea(createCombatArea({{{{1}}, {{1}}, {{3}}}}))
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 12)], [100, 100, 0]);
    }

    #[test]
    fn aimed_area_is_centred_on_the_clicked_tile() {
        let mut world = battlefield();
        cast(
            &mut world,
            SpellTarget::Position(Position::new(100, 102, 7)),
            &format!(
                "{FIRE} combat:setArea(createCombatArea({{{{0,1,0}}, {{1,3,1}}, {{0,1,0}}}}))
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!([lost(&world, 10), lost(&world, 12)], [0, 100]);
    }

    #[test]
    fn demotion_on_login_keeps_the_base_vocation() {
        // What login.lua does with a promoted player without premium time.
        let mut world = battlefield();
        let here = SpellTarget::Position(Position::new(100, 100, 7));
        cast(
            &mut world,
            here,
            "caster:setVocation(8)
             result = caster:setVocation(caster:getVocation():getDemotion())",
        );
        assert_eq!(world.players[&1].vocation as u16, 4);
    }

    #[test]
    fn chain_jumps_to_the_closest_creature_each_time() {
        let mut world = battlefield();
        let chain = |targets: i32, distance: i32| {
            format!(
                "{FIRE} function getChainValue() return {targets}, {distance}, false end
                 combat:setCallback(CALLBACK_PARAM_CHAINVALUE, 'getChainValue')
                 result = combat:execute(caster, var)"
            )
        };
        let here = SpellTarget::Position(Position::new(100, 100, 7));
        cast(&mut world, here.clone(), &chain(2, 3));
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 12)], [100, 100, 0]);
        // From monster 11 the last one is 3 tiles away, inside the range.
        cast(&mut world, here.clone(), &chain(7, 3));
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 12)], [200, 200, 100]);
        // Jumps of 1 tile only reach the first one.
        cast(&mut world, here, &chain(7, 1));
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 1)], [300, 200, 0]);
    }

    #[test]
    fn fire_stance_converts_the_next_spell() {
        use crate::creatures::player::stance::Stance;
        use crate::enums::creature::VocationType;
        let mut world = battlefield();
        let player = world.players.get_mut(&1).unwrap();
        player.vocation = VocationType::Sorcerer;
        assert!(player.set_elemental_stance(Stance::MasterOfFlames));
        let script = |kind: &str| {
            format!("{FIRE} combat:setParameter(COMBAT_PARAM_TYPE, {kind}); combat:execute(caster, var)")
        };
        cast(&mut world, SpellTarget::Creature(10), &script("COMBAT_FIREDAMAGE"));
        assert_eq!(lost(&world, 10), 104);
        // The ice spell becomes fire and gets the same 4%.
        cast(&mut world, SpellTarget::Creature(11), &script("COMBAT_ICEDAMAGE"));
        assert_eq!(lost(&world, 11), 104);
        cast(&mut world, SpellTarget::Creature(12), &script("COMBAT_ICEDAMAGE"));
        assert_eq!(lost(&world, 12), 100, "a conversao vale so para uma magia");
    }

    #[test]
    fn healing_reaches_the_caster_and_stops_at_the_maximum() {
        let mut world = battlefield();
        world.creatures.get_mut(&1).unwrap().health = 950;
        cast(
            &mut world,
            SpellTarget::Creature(1),
            &format!(
                "{FIRE} combat:setParameter(COMBAT_PARAM_TYPE, COMBAT_HEALING)
                 combat:setParameter(COMBAT_PARAM_AGGRESSIVE, false)
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!(world.creatures[&1].health, 1000);
        assert_eq!(world.players[&1].health, 1000);
    }

    #[test]
    fn stance_api_is_kept_for_the_next_login() {
        use crate::game::kv_store::{get, KvValue};
        let mut world = battlefield();
        let player = world.players.get_mut(&1).unwrap();
        player.id = 987_654;
        player.vocation = crate::enums::creature::VocationType::Knight;
        cast(
            &mut world,
            SpellTarget::Creature(1),
            "assert(caster:getStance() == STANCE_NONE)
             assert(caster:setStance(STANCE_BLOOD_RAGE))
             assert(caster:getStance() == STANCE_BLOOD_RAGE)
             assert(not caster:setElementalStance(STANCE_MASTER_OF_FLAMES))
             assert(caster:getSpellAimPosition() == nil)
             assert(caster:upgradeSpellsWOD('Magic Shield') >= 0)
             assert(caster:kv():scoped('stance'):get('primary') == STANCE_BLOOD_RAGE)",
        );
        assert_eq!(get("player.987654.stance.primary"), Some(KvValue::Int(2)));
    }

    #[test]
    fn base_damage_matches_the_lua_helper() {
        // calculateBaseDamageHealing in data/scripts/lib/register_spells.lua
        let lua = mlua::Lua::new();
        lua.load(
            "function f(level)
                local step = math.floor((math.sqrt(2 * level + 2025) + 5) / 10)
                return math.floor((level + 1000) / step) + 50 * step - 450
            end",
        )
        .exec()
        .unwrap();
        let f: mlua::Function = lua.globals().get("f").unwrap();
        for level in [1u32, 8, 100, 499, 500, 1100, 1101, 2600, 5000] {
            assert_eq!(
                crate::lua::functions::combat_functions::base_damage_healing(level),
                f.call::<i32>(level).unwrap(),
                "level {level}"
            );
        }
    }
}
