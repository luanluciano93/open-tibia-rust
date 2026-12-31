//! Creatures as the scripts see them: a small floor with a player, a monster
//! and an NPC, and the scripts that watch them.

use mlua::prelude::*;

use crate::game::condition_system::{Condition, ConditionType};
use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::{add_monster_type, change_monster_type, get_monster_type, Monster};
use crate::creatures::monster::spell::SpellDefinition;
use crate::creatures::npc::npc::Npc;
use crate::creatures::npc::NpcType;
use crate::creatures::player::player::Player;
use crate::enums::combat::CombatType;
use crate::enums::creature::CreatureType;
use crate::game::game::{GameWorld, SendLua};
use crate::game::monster_ai::process_monster_ai;
use crate::game::monster_attack::cast_spell;
use crate::lua::creature_events::creature_value;
use crate::lua::environment::create_lua_state;
use crate::lua::refs::LuaMonsterTypeRef;
use crate::lua::world_bridge::{clear_world, set_world};
use crate::utils::definitions::{CreatureId, Position};
use crate::world::tile::Tile;

const PLAYER: CreatureId = 10;
const MONSTER: CreatureId = 20;
const NPC: CreatureId = 30;

fn at(x: u16, y: u16) -> Position {
    Position::new(x, y, 7)
}

struct Scene {
    world: Box<GameWorld>,
    lua: Lua,
}

impl Drop for Scene {
    fn drop(&mut self) {
        clear_world();
    }
}

impl Scene {
    /// The type belongs to one test: the types are shared by the process.
    fn new(type_name: &str) -> Self {
        let lua = create_lua_state().expect("lua");
        let mut world = Box::new(GameWorld::default());
        world.tick_count = 1000;
        {
            let mut map = world.map.write();
            for (x, y) in (90..=110).flat_map(|x| (90..=110).map(move |y| (x, y))) {
                let mut tile = Tile::new(at(x, y));
                tile.ground = Some(100);
                map.set_tile(tile);
            }
        }
        add_monster_type(type_name, |kind| kind.is_hostile = true);
        let mut scene = Self { world, lua };
        scene.world.players.insert(PLAYER, Player::new(PLAYER, 1));
        scene.put(PLAYER, "Knight", CreatureType::Player, at(100, 100));
        scene.world.monsters.insert(MONSTER, Monster::new(MONSTER, type_name.into()));
        scene.put(MONSTER, type_name, CreatureType::Monster, at(104, 100));
        scene.world.npcs.insert(NPC, Npc::new(NPC, NpcType::default().into()));
        scene.put(NPC, "Seller", CreatureType::Npc, at(100, 104));
        scene.world.monsters.get_mut(&MONSTER).expect("monster").spawn_position = at(104, 100);
        scene.world.lua = Some(SendLua(scene.lua.clone()));
        set_world(&mut scene.world);
        for (name, id) in [("player", PLAYER), ("monster", MONSTER), ("npc", NPC)] {
            scene.lua.globals().set(name, creature_value(&scene.lua, Some(id))).expect("global");
        }
        // Without a client nobody is around for the monsters.
        let (sender, _) = tokio::sync::mpsc::unbounded_channel();
        scene.world.player_senders.insert(PLAYER, sender);
        scene.lua.globals().set("mtype", LuaMonsterTypeRef(type_name.into())).expect("global");
        scene
    }

    fn put(&mut self, id: CreatureId, name: &str, kind: CreatureType, position: Position) {
        let mut creature = Creature::new(id, name.into(), kind);
        creature.position = position;
        creature.health = 100;
        creature.health_max = 100;
        creature.speed = 200;
        creature.base_speed = 200;
        self.world.add_creature(creature);
    }

    fn run(&self, source: &str) {
        if let Err(error) = self.lua.load(source).exec() {
            panic!("{error}");
        }
    }

    /// Scripts of the monster type, as its file leaves them.
    fn script(&self, type_name: &str, source: &str) {
        let kind: LuaTable = self.lua.load(source).eval().expect("type");
        let types = self
            .lua
            .globals()
            .get::<Option<LuaTable>>("__monsterTypes")
            .expect("types")
            .unwrap_or_else(|| self.lua.create_table().expect("table"));
        types.set(type_name, kind).expect("type");
        self.lua.globals().set("__monsterTypes", types).expect("types");
        crate::lua::monster_events::types_changed(&self.lua);
    }

    fn position(&self, id: CreatureId) -> Position {
        self.world.creatures[&id].position
    }

    fn think(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.world.tick_count += 1;
            process_monster_ai(&mut self.world);
        }
    }
}

#[test]
fn every_creature_finds_a_path() {
    let scene = Scene::new("Path Rat");
    scene.run(
        r#"
        for _, creature in ipairs({ player, monster, npc }) do
            local path = creature:getPathTo(Position(108, 108, 7))
            assert(type(path) == "table" and #path > 0, creature:getName())
            assert(creature:getPathTo(Position(300, 300, 7)) == false)
        end
        assert(#player:getPathTo(Position(104, 100, 7)) == 3)
        "#,
    );
}

#[test]
fn creatures_follow_and_leave_each_other() {
    let scene = Scene::new("Follow Rat");
    scene.run(
        r#"
        assert(monster:getFollowCreature() == nil)
        assert(monster:setFollowCreature(player) == true)
        assert(monster:getFollowCreature():getId() == player:getId())
        assert(monster:setFollowCreature(nil) == true)
        assert(monster:getFollowCreature() == nil)
        assert(npc:follow(player) == true)
        assert(monster:canSee(Position(100, 100, 7)) and not monster:canSee(Position(300, 300, 7)))
        assert(monster:canSeeCreature(player))
        assert(monster:hasBeenSummoned() == false)
        "#,
    );
    assert_eq!(scene.world.creatures[&NPC].follow_target, Some(PLAYER));
}

#[test]
fn a_master_has_its_summon() {
    let scene = Scene::new("Summon Rat");
    scene.run(
        r#"
        assert(monster:setMaster(player) == true)
        assert(monster:getMaster():isPlayer() and monster:hasBeenSummoned())
        assert(#player:getSummons() == 1 and player:getSummons()[1]:getId() == monster:getId())
        "#,
    );
}

#[test]
fn an_event_of_a_creature_is_listed_until_it_is_removed() {
    let scene = Scene::new("Event Rat");
    scene.run(
        r#"
        local event = CreatureEvent("Heart")
        beats = 0
        event:onThink(function(creature, interval)
            assert(creature:getId() == monster:getId() and interval == 1000)
            beats = beats + 1
            return true
        end)
        event:register()
        assert(monster:registerEvent("Nothing") == false)
        assert(monster:registerEvent("Heart") == true)
        assert(monster:getEvents(CREATURE_EVENT_THINK)[1] == "Heart")
        "#,
    );
    let mut scene = scene;
    crate::lua::monster_events::process_think(&mut scene.world);
    scene.run(
        r#"
        assert(beats == 1)
        assert(monster:unregisterEvent("Heart") == true)
        assert(#monster:getEvents(CREATURE_EVENT_THINK) == 0)
        "#,
    );
    crate::lua::monster_events::process_think(&mut scene.world);
    scene.run("assert(beats == 1)");
}

#[test]
fn a_type_sees_what_happens_around_it() {
    let mut scene = Scene::new("Watcher Rat");
    scene.script(
        "Watcher Rat",
        r#"
        seen = {}
        local function note(name)
            return function(self, ...)
                assert(self:isMonster())
                seen[#seen + 1] = { name = name, ... }
            end
        end
        return {
            onThink = note("think"), onAppear = note("appear"), onDisappear = note("disappear"),
            onMove = note("move"), onSay = note("say"), onSpawn = note("spawn"),
            onPlayerAttack = note("attack"),
        }
        "#,
    );
    scene.world.witnessed.clear();
    scene.world.note_appear(MONSTER, at(104, 100));
    scene.world.note_spawn(MONSTER);
    scene.world.process_monster_witnesses();
    scene.run(
        r#"
        assert(#seen == 2 and seen[1].name == "appear" and seen[2].name == "spawn")
        assert(seen[2][1].x == 104)
        seen = {}
        player:teleportTo(Position(101, 100, 7))
        player:say("hi", TALKTYPE_SAY)
        "#,
    );
    scene.world.process_monster_witnesses();
    scene.run(
        r#"
        assert(#seen == 2, seen[1].name)
        assert(seen[1].name == "move" and seen[1][1]:getId() == player:getId())
        assert(seen[1][2].x == 100 and seen[1][3].x == 101)
        assert(seen[2].name == "say" and seen[2][3] == "hi")
        seen = {}
        npc:remove()
        assert(#seen == 1, #seen)
        assert(#seen == 1 and seen[1].name == "disappear" and seen[1][1]:isNpc() == true)
        assert(npc:isRemoved())
        "#,
    );
    crate::lua::monster_events::attacked(&scene.lua, MONSTER, PLAYER);
    crate::lua::monster_events::process_think(&mut scene.world);
    scene.run("assert(seen[2].name == 'attack' and seen[3].name == 'think' and seen[3][1] == 1000)");
}

#[test]
fn the_lists_of_a_monster() {
    let scene = Scene::new("List Rat");
    scene.run(
        r#"
        assert(monster:isOpponent(player) and not monster:isFriend(player))
        assert(monster:isTarget(player) and monster:getTargetCount() == 1)
        assert(monster:getTargetList()[1]:getId() == player:getId())
        assert(monster:selectTarget(player) == true)
        assert(monster:getTarget():getId() == player:getId())
        monster:setIdle(true)
        assert(monster:getTarget() == nil)
        monster:removeTarget(player)
        assert(monster:getTargetCount() == 0 and monster:searchTarget() == false)
        monster:addTarget(player)
        assert(monster:searchTarget(TARGETSEARCH_NEAREST) == true)
        assert(monster:getFriendCount() == 0)
        monster:addFriend(npc)
        assert(monster:getFriendCount() == 1)
        monster:removeFriend(npc)
        assert(monster:getFriendCount() == 0 and not monster:isDead())
        "#,
    );
}

#[test]
fn the_hazard_of_a_monster() {
    let scene = Scene::new("Hazard Rat");
    scene.run(
        r#"
        for _, name in ipairs({ "hazard", "hazardCrit", "hazardDodge", "hazardDamageBoost",
            "hazardDefenseBoost", "soulPit" }) do
            assert(monster[name](monster) == false, name)
            monster[name](monster, true)
            assert(monster[name](monster) == true, name)
        end
        assert(monster:criticalChance() == false and monster:criticalChance(25) == true)
        "#,
    );
}

/// The numbers are the `COMBAT_*` of the scripts, from 0 to 13.
#[test]
fn a_type_takes_the_elements_of_the_scripts() {
    let scene = Scene::new("Element Rat");
    scene.run(
        r#"
        assert(mtype:addElement(COMBAT_PHYSICALDAMAGE, 5) == true)
        mtype:addElement(COMBAT_FIREDAMAGE, -20)
        mtype:addElement(COMBAT_ICEDAMAGE, 30)
        mtype:addReflect(COMBAT_DEATHDAMAGE, 10)
        mtype:addHealing(COMBAT_EARTHDAMAGE, 50)
        assert(mtype:getElementList()[COMBAT_ICEDAMAGE] == 30)
        "#,
    );
    let kind = get_monster_type("Element Rat").expect("type");
    assert_eq!(kind.elements[&CombatType::PhysicalDamage], 5);
    assert_eq!(kind.elements[&CombatType::FireDamage], -20);
    assert_eq!(kind.elements[&CombatType::IceDamage], 30);
    assert_eq!(kind.reflect_map[&CombatType::DeathDamage], 10);
    assert_eq!(kind.healing_map[&CombatType::EarthDamage], 50);
}

#[test]
fn the_loot_of_the_datapack_reaches_the_type() {
    let scene = Scene::new("Loot Rat");
    let source = include_str!("../../../data/scripts/lib/register_monster_type.lua");
    let start = source.find("function SortLootByChance").expect("SortLootByChance");
    let loot = source.find("registerMonsterType.loot = ").expect("loot");
    let end = loot + source[loot..].find("\nend\n").expect("end") + 5;
    scene.run("registerMonsterType = {} function isInteger(n) return n % 1 == 0 end");
    scene.run(&source[start..end]);
    scene.run("registerMonsterType.loot(mtype, { loot = { { id = 3031, chance = 1000, maxCount = 7 } } })");
    let loot = &get_monster_type("Loot Rat").expect("type").loot;
    assert_eq!(loot.len(), 1);
    assert_eq!((loot[0].item_id, loot[0].chance, loot[0].count_max), (3031, 1000, 7));
}

#[test]
fn a_rooted_monster_stays() {
    let mut scene = Scene::new("Rooted Rat");
    let rooted = Condition::new(ConditionType::Rooted, 100_000);
    scene.world.creatures.get_mut(&MONSTER).expect("monster").conditions.push(rooted);
    scene.think(200);
    assert_eq!(scene.position(MONSTER), at(104, 100));

    scene.world.creatures.get_mut(&MONSTER).expect("monster").conditions.clear();
    scene.think(200);
    assert_eq!(scene.position(MONSTER).distance_to(&at(100, 100)), 1);
}

#[test]
fn a_type_that_cannot_walk_stays() {
    let mut scene = Scene::new("Statue Rat");
    scene.run("assert(mtype:canWalk() == true and mtype:canWalk(false) == true)");
    scene.think(200);
    assert_eq!(scene.position(MONSTER), at(104, 100));
}

#[test]
fn a_drunk_monster_stumbles() {
    let mut scene = Scene::new("Drunk Rat");
    scene.run("mtype:canTarget(false)");
    let mut drunk = Condition::new(ConditionType::Drunk, 100_000);
    drunk.sub_id = 200;
    scene.world.creatures.get_mut(&MONSTER).expect("monster").conditions.push(drunk);
    // Sent east, it can only leave the row by stumbling.
    scene.run("monster:walkTo(Position(109, 100, 7))");
    let mut strayed = false;
    for _ in 0..400 {
        scene.think(1);
        strayed |= scene.position(MONSTER).y != 100;
    }
    assert!(strayed);
}

#[test]
fn a_monster_walks_to_where_it_is_sent() {
    let mut scene = Scene::new("Sent Rat");
    scene.run("mtype:canTarget(false) monster:walkTo(Position(107, 103, 7))");
    let mut reached = false;
    for _ in 0..400 {
        scene.think(1);
        reached |= scene.position(MONSTER) == at(107, 103);
    }
    assert!(reached);
}

#[test]
fn an_npc_is_born_nowhere_and_placed_once() {
    let mut scene = Scene::new("Npc Rat");
    scene.run(
        r#"
        __npcTypes = __npcTypes or {}
        __npcTypes["Hireling Test"] = { name = "Hireling Test" }
        assert(Game.generateNpc("Nobody At All") == nil)
        local born = Npc(Game.generateNpc("Hireling Test"))
        assert(Creature(born):isNpc() and Npc(player) == nil)
        assert(born:place(Position(300, 300, 7)) == nil)
        assert(born:place(Position(95, 95, 7)):getId() == born:getId())
        assert(born:place(Position(96, 96, 7)) == nil)
        assert(born:getPosition().y == 95)
        born:turn(DIRECTION_EAST)
        assert(born:getDirection() == DIRECTION_EAST)
        born:move(DIRECTION_SOUTH)
        assert(born:getPosition().y == 96)
        assert(npc:getDistanceTo(player:getId()) == 4)
        "#,
    );
    scene.world.witnessed.clear();
}

#[test]
fn the_health_of_a_creature() {
    let scene = Scene::new("Health Rat");
    scene.run(
        r#"
        monster:setHealth(40)
        assert(monster:getHealth() == 40)
        monster:setMaxHealth(60)
        monster:addHealth(100)
        assert(monster:getHealth() == 60)
        monster:setHiddenHealth(true)
        assert(monster:isHealthHidden())
        assert(monster:setSkillLoss(false) == true)
        "#,
    );
    let monster = &scene.world.creatures[&MONSTER];
    assert!(!monster.skill_loss);
    assert_eq!((monster.shown_health_percent(), monster.health_percent()), (0, 100));
}

#[test]
fn effects_and_shader_stay_on_the_creature() {
    let scene = Scene::new("Effect Rat");
    scene.run(
        r#"
        for _, creature in ipairs({ player, monster, npc }) do
            creature:attachEffectById(7)
            assert(creature:getAttachedEffects()[1] == 7)
            creature:detachEffectById(7)
            assert(#creature:getAttachedEffects() == 0)
            creature:setShader("Outfit - Rainbow")
            assert(creature:getShader() == "Outfit - Rainbow")
        end
        "#,
    );
}

/// The world is held by the method while the creature is hurt, so the script is
/// asked before.
#[test]
fn a_script_may_save_a_creature_from_another_script() {
    let scene = Scene::new("Saved Rat");
    scene.run(
        r#"
        local event = CreatureEvent("Saviour")
        event:onPrepareDeath(function(creature, killer, damage)
            assert(creature:getId() == monster:getId() and killer == nil)
            asked = (asked or 0) + 1
            return asked > 1
        end)
        event:register()
        monster:registerEvent("Saviour")
        monster:addHealth(-500)
        assert(asked == 1 and monster:getHealth() == 100)
        monster:addHealth(-500)
        assert(asked == 2 and monster:getHealth() == 0)
        "#,
    );
}

#[test]
fn monsters_made_by_scripts_find_a_place() {
    let scene = Scene::new("Placed Rat");
    scene.run(
        r#"
        assert(Game.createMonster("No Such Monster", Position(95, 95, 7)) == nil)
        local first = Game.createMonster("Placed Rat", Position(95, 95, 7))
        assert(first:getPosition() == Position(95, 95, 7))
        local second = Game.createMonster("Placed Rat", Position(95, 95, 7))
        assert(second:getPosition() ~= first:getPosition())
        assert(second:getPosition():getDistance(first:getPosition()) == 1)
        local third = Game.createMonster("Placed Rat", Position(95, 95, 7), false, true, player)
        assert(third:getPosition() == Position(95, 95, 7))
        assert(third:getMaster():getId() == player:getId())
        assert(Game.createMonster("Placed Rat", Position(10, 10, 7), true) == nil)
        "#,
    );
}

#[test]
fn monsters_of_the_soul_pit() {
    let scene = Scene::new("Pit Rat");
    scene.run(
        r#"
        local plain = Game.createMonster("Pit Rat", Position(94, 94, 7))
        local weak = Game.createSoulPitMonster("Pit Rat", Position(96, 96, 7), 5)
        assert(weak:soulPit() and not plain:soulPit())
        assert(weak:getForgeStack() == 5)
        assert(weak:getMaxHealth() > plain:getMaxHealth())
        "#,
    );
}

#[test]
fn a_zone_changes_what_comes_back() {
    let mut scene = Scene::new("Zone Rat");
    add_monster_type("wild|zone rat", |kind| kind.name = "Zone Rat".into());
    let mut spawned = |name: &str, position| {
        let world = &mut scene.world;
        crate::game::creature_control::schedule_respawn(world, name.into(), position, 60);
    };
    spawned("Zone Rat", at(95, 95));
    spawned("Zone Rat", at(105, 105));
    spawned("Zone Bat", at(96, 96));
    scene.run(
        r#"
        local zone = Zone("wild.zone")
        zone:addArea(Position(94, 94, 7), Position(97, 97, 7))
        assert(zone:setMonsterVariant("") == false)
        assert(zone:setMonsterVariant("wild") == true)
        "#,
    );
    let names: Vec<_> = scene.world.respawn_queue.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["wild|Zone Rat", "Zone Rat"]);
}

#[test]
fn a_monster_of_the_night_leaves_by_day() {
    use crate::creatures::monster::monster::RespawnType;
    let mut scene = Scene::new("Night Rat");
    add_monster_type("Night Rat", |kind| kind.respawn = RespawnType { period: 2, underground: false });
    let world = &mut scene.world;
    process_monster_ai(world);
    // The clock of the tests starts at the real minute.
    let day = crate::game::world_clock::is_day();
    assert_eq!(!world.creatures.contains_key(&MONSTER), day);
    assert_eq!(world.respawn_queue.len(), usize::from(day), "it comes back at night");
}

/// The first round of a condition comes at once, and its events ask for the
/// world that the script is still using.
#[test]
fn a_condition_that_hurts_runs_the_health_events() {
    let mut scene = Scene::new("Drowned Rat");
    scene.run(
        r#"
        seen = {}
        local event = CreatureEvent("Watch")
        event:type("healthchange")
        event:onHealthChange(function(creature, attacker, primaryDamage, primaryType, secondaryDamage, secondaryType, origin)
            seen[#seen + 1] = { id = creature and creature:getId(), damage = primaryDamage }
            return primaryDamage, primaryType, secondaryDamage, secondaryType
        end)
        event:register()
        monster:registerEvent("Watch")
        local condition = Condition(CONDITION_DROWN)
        condition:setParameter(CONDITION_PARAM_PERIODICDAMAGE, -20)
        condition:setParameter(CONDITION_PARAM_TICKS, -1)
        condition:setParameter(CONDITION_PARAM_TICKINTERVAL, 2000)
        assert(monster:addCondition(condition))
        "#,
    );
    crate::game::steps::process(&mut scene.world);
    scene.run("assert(#seen == 1 and seen[1].id == monster:getId(), 'the event found no creature')");
    assert_eq!(scene.world.creatures[&MONSTER].health, 80);
    scene.run("assert(monster:getCondition(CONDITION_DROWN))");
}

#[test]
fn a_condition_whose_hit_is_refused_does_not_stay() {
    let mut scene = Scene::new("Water Rat");
    change_monster_type("Water Rat", |kind| {
        kind.damage_immunities.insert(CombatType::DrownDamage);
    });
    scene.run(
        r#"
        local condition = Condition(CONDITION_DROWN)
        condition:setParameter(CONDITION_PARAM_PERIODICDAMAGE, -20)
        condition:setParameter(CONDITION_PARAM_TICKS, -1)
        condition:setParameter(CONDITION_PARAM_TICKINTERVAL, 2000)
        monster:addCondition(condition)
        "#,
    );
    crate::game::steps::process(&mut scene.world);
    assert_eq!(scene.world.creatures[&MONSTER].health, 100);
    scene.run("assert(not monster:getCondition(CONDITION_DROWN))");
}

/// An area rune does not ask for a target, and a monster still throws it at one
/// (C++ `RuneSpell::castSpell`). An area spell stays around the monster.
#[test]
fn a_monster_throws_an_area_rune_at_its_target() {
    let mut scene = Scene::new("Rune Rat");
    scene.run(
        r#"
        local combat = Combat()
        combat:setParameter(COMBAT_PARAM_TYPE, COMBAT_ENERGYDAMAGE)
        combat:setArea(createCombatArea({ { 1, 1, 1 }, { 1, 3, 1 }, { 1, 1, 1 } }))
        cast = {}
        local function add(spell, name)
            spell:name(name)
            function spell.onCastSpell(creature, var)
                cast[#cast + 1] = name
                return combat:execute(creature, var)
            end
            spell:register()
        end
        local rune = Spell("rune")
        rune:runeId(60125)
        add(rune, "Rat Storm")
        local wave = Spell("instant")
        wave:words("ut rat wave")
        add(wave, "Rat Wave")
        "#,
    );
    // The player is four tiles away, out of the area around the monster.
    for (name, health) in [("rat wave", 100), ("rat storm", 80)] {
        let spell = SpellDefinition { name: name.into(), min: -20, max: -20, ..SpellDefinition::default() };
        cast_spell(&mut scene.world, MONSTER, PLAYER, &spell.build().expect("spell"));
        assert_eq!(scene.world.creatures[&PLAYER].health, health, "{name}");
    }
    scene.run("assert(#cast == 2)");
}
