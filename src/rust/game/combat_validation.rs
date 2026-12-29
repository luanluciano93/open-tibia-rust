//! Who may attack whom, and what an attack costs the attacker: protection
//! zones, world type, fight condition, PZ lock and skulls.
//!
//! Maps to C++ `Combat::canTargetCreature`, `Combat::canDoCombat`
//! (`creatures/combat/combat.cpp`) and to `Player::onAttackedCreature`,
//! `Player::getSkullClient`, `Player::onKilledPlayer` and
//! `Player::addUnjustifiedDead` (`creatures/players/player.cpp`).

use crate::creatures::player::combat_state::{
    now_ms, UnjustifiedKill, FLAG_CANNOT_ATTACK_MONSTER, FLAG_CANNOT_ATTACK_PLAYER,
    FLAG_CANNOT_BE_ATTACKED, FLAG_CANNOT_USE_COMBAT, FLAG_IGNORE_PROTECTION_ZONE,
    FLAG_NOT_GAIN_IN_FIGHT, FLAG_NOT_GAIN_UNJUSTIFIED,
};
use crate::creatures::player::Player;
use crate::enums::creature::Skull;
use crate::game::condition_system::{Condition, ConditionType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::server::protocol::protocolgame::view_context::WorldType;
use crate::utils::definitions::{CreatureId, Position};
use crate::world::tile::TileFlags;

/// Why an attack is refused (subset of C++ `ReturnValue`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatError {
    ProtectionZone,
    PersonInProtectionZone,
    NoPvpZone,
    SecureMode,
    Player,
    Creature,
    NoRoom,
    CannotThrow,
    GoDown,
    GoUp,
    /// A script refused it and already told the player why.
    Script,
}

impl CombatError {
    /// Text the client shows (C++ `getReturnMessage`).
    pub fn message(self) -> &'static str {
        match self {
            Self::ProtectionZone => "This action is not permitted in a protection zone.",
            Self::PersonInProtectionZone => "You may not attack a person in a protection zone.",
            Self::NoPvpZone => "This action is not permitted in a non pvp zone.",
            Self::SecureMode => {
                "Turn secure mode off if you really want to attack unmarked players."
            }
            Self::Player => "You may not attack this player.",
            Self::Creature => "You may not attack this creature.",
            Self::NoRoom => "There is not enough room.",
            Self::CannotThrow => "You cannot throw there.",
            Self::GoDown => "First go downstairs.",
            Self::GoUp => "First go upstairs.",
            Self::Script => "",
        }
    }
}

pub(crate) const FACTION_DEFAULT: u8 = 0;
pub(crate) const FACTION_PLAYER: u8 = 1;
const VOCATION_NONE: u8 = 0;

// ── Zones ────────────────────────────────────────────────────────────────────

fn flags_at(world: &GameWorld, position: Position) -> TileFlags {
    world.map.read().get_tile(&position).map(|tile| tile.flags.clone()).unwrap_or_default()
}

fn flags_of(world: &GameWorld, id: CreatureId) -> TileFlags {
    world.creatures.get(&id).map(|c| flags_at(world, c.position)).unwrap_or_default()
}

/// Both creatures stand in a PvP zone, where nothing is a crime.
pub fn in_pvp_zone(world: &GameWorld, a: CreatureId, b: CreatureId) -> bool {
    flags_of(world, a).pvp_zone && flags_of(world, b).pvp_zone
}

pub(crate) fn faction_of(world: &GameWorld, id: CreatureId) -> u8 {
    if let Some(player) = world.players.get(&id) {
        return player.combat.faction.unwrap_or(FACTION_PLAYER);
    }
    match world.creatures.get(&id).and_then(|creature| creature.master) {
        Some(master) if master != id => faction_of(world, master),
        _ => world.monsters.get(&id).map_or(FACTION_DEFAULT, |monster| monster.get_faction()),
    }
}

/// C++ `Monster::isEnemyFaction`; a summon asks its master.
pub(crate) fn is_enemy_faction(world: &GameWorld, id: CreatureId, faction: u8) -> bool {
    let master = world.creatures.get(&id).and_then(|creature| creature.master);
    match master.filter(|master| world.monsters.contains_key(master)) {
        Some(master) => is_enemy_faction(world, master, faction),
        None => world
            .monsters
            .get(&id)
            .and_then(|monster| {
                crate::creatures::monster::monster::get_monster_type(&monster.type_name)
            })
            .is_some_and(|kind| kind.enemy_factions.contains(&faction)),
    }
}

// ── May attack ───────────────────────────────────────────────────────────────

/// Combat on a tile (C++ `Combat::canDoCombat(caster, tile, aggressive)`).
pub fn can_do_combat_tile(
    world: &GameWorld,
    caster: CreatureId,
    position: Position,
    aggressive: bool,
) -> Result<(), CombatError> {
    {
        let map = world.map.read();
        if let Some(tile) = map.get_tile(&position) {
            if tile.blocks_projectile() {
                return Err(CombatError::NoRoom);
            }
            let ignores = world
                .players
                .get(&caster)
                .is_some_and(|player| player.has_flag(FLAG_IGNORE_PROTECTION_ZONE));
            if aggressive && tile.flags.protection_zone && !ignores {
                return Err(CombatError::ProtectionZone);
            }
            if tile.has_teleport() {
                return Err(CombatError::CannotThrow);
            }
        }
    }
    if let Some(from) = world.creatures.get(&caster).map(|creature| creature.position) {
        if from.z < position.z {
            return Err(CombatError::GoDown);
        }
        if from.z > position.z {
            return Err(CombatError::GoUp);
        }
    }
    if crate::lua::combat_events::on_area_combat(world, caster, position, aggressive) {
        Ok(())
    } else {
        Err(CombatError::Script)
    }
}

/// C++ `Combat::isProtected`.
fn is_protected(world: &GameWorld, attacker: &Player, target: &Player) -> bool {
    let level = crate::config::get_unsigned("protectionLevel") as u32;
    if attacker.level < level || target.level < level {
        return true;
    }
    let peaceful = |player: &Player| {
        crate::io::xml::get_vocation(player.vocation as u16)
            .is_some_and(|vocation| !vocation.can_combat)
    };
    let none = |player: &Player| player.vocation as u8 == VOCATION_NONE;
    if (peaceful(attacker) || peaceful(target)) && (none(attacker) || none(target)) {
        return true;
    }
    attacker.skull == Skull::Black as u8
        && skull_seen_by(world, attacker.creature_id, target.creature_id) == Skull::None
}

/// [`is_protected`] for creatures; only players protect each other.
pub fn are_protected(world: &GameWorld, attacker: CreatureId, target: CreatureId) -> bool {
    match (world.players.get(&attacker), world.players.get(&target)) {
        (Some(attacker), Some(target)) => is_protected(world, attacker, target),
        _ => false,
    }
}

/// The player itself, or the one its master is.
pub fn player_behind(world: &GameWorld, id: CreatureId) -> Option<CreatureId> {
    let master = world.creatures.get(&id).and_then(|creature| creature.master);
    [Some(id), master].into_iter().flatten().find(|id| world.players.contains_key(id))
}

/// C++ `Combat::canDoCombat(attacker, target, aggressive)`: what every hit of
/// an area checks for each creature on it.
pub fn can_do_combat_creature(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    aggressive: bool,
) -> Result<(), CombatError> {
    if !aggressive {
        return Ok(());
    }
    let Some(victim) = world.creatures.get(&target) else {
        return Ok(());
    };
    let there = flags_at(world, victim.position);
    let target_player = world.players.get(&target);
    if target_player.is_some() && there.protection_zone {
        return Err(CombatError::ProtectionZone);
    }

    if let Some(source) = world.creatures.get(&attacker) {
        let attacker_player = world.players.get(&attacker);
        let master_player = source.master.and_then(|id| world.players.get(&id));
        let is_monster = world.monsters.contains_key(&attacker);
        let faction = faction_of(world, attacker);
        let target_master = victim.master.and_then(|id| world.players.get(&id));

        if let Some(victim) = target_player {
            if victim.has_flag(FLAG_CANNOT_BE_ATTACKED) {
                return Err(CombatError::Player);
            }
            if let Some(player) = attacker_player.or(master_player) {
                if player.has_flag(FLAG_CANNOT_ATTACK_PLAYER) || is_protected(world, player, victim) {
                    return Err(CombatError::Player);
                }
                let here = flags_at(world, source.position);
                if there.no_pvp_zone || (attacker_player.is_some() && here.no_pvp_zone) {
                    return Err(CombatError::NoPvpZone);
                }
            } else if is_monster
                && faction != FACTION_DEFAULT
                && !is_enemy_faction(world, attacker, FACTION_PLAYER)
            {
                return Err(CombatError::Player);
            }
        } else if world.monsters.contains_key(&target) {
            if is_monster
                && !matches!(faction, FACTION_DEFAULT | FACTION_PLAYER)
                && !is_enemy_faction(world, attacker, faction_of(world, target))
            {
                return Err(CombatError::Creature);
            }
            if let Some(player) = attacker_player {
                if player.has_flag(FLAG_CANNOT_ATTACK_MONSTER) {
                    return Err(CombatError::Creature);
                }
                if target_master.is_some() && there.no_pvp_zone {
                    return Err(CombatError::NoPvpZone);
                }
            } else if is_monster
                && target_master.is_none()
                && faction == FACTION_DEFAULT
                && master_player.is_none()
            {
                return Err(CombatError::Creature);
            }
        } else {
            return Err(CombatError::Creature);
        }

        let by_player = attacker_player.or(master_player).is_some();
        if by_player
            && WorldType::from_config() == WorldType::NoPvp
            && !in_pvp_zone(world, attacker, target)
        {
            if target_player.is_some() {
                return Err(CombatError::Player);
            }
            if target_master.is_some() {
                return Err(CombatError::Creature);
            }
        }
    }

    if crate::lua::combat_events::on_target_combat(world, attacker, target) {
        Ok(())
    } else {
        Err(CombatError::Script)
    }
}

/// Marking a creature to attack (C++ `Combat::canTargetCreature`).
pub fn can_target_creature(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
) -> Result<(), CombatError> {
    let (Some(player), Some(victim)) = (world.players.get(&attacker), world.creatures.get(&target))
    else {
        return Err(CombatError::Creature);
    };
    if attacker == target {
        return Err(CombatError::Player);
    }
    if !player.has_flag(FLAG_IGNORE_PROTECTION_ZONE) {
        let (here, there) = (flags_of(world, attacker), flags_at(world, victim.position));
        if here.protection_zone || there.protection_zone {
            return Err(CombatError::ProtectionZone);
        }
        if player_behind(world, target).is_some() {
            if here.no_pvp_zone {
                return Err(CombatError::NoPvpZone);
            }
            if there.no_pvp_zone {
                return Err(CombatError::PersonInProtectionZone);
            }
        }
    }
    let other = world.players.get(&target);
    if player.has_flag(FLAG_CANNOT_USE_COMBAT) || !victim.is_attackable() {
        return Err(if other.is_some() { CombatError::Player } else { CombatError::Creature });
    }
    if let Some(other) = other {
        if is_protected(world, player, other) {
            return Err(CombatError::Player);
        }
        if player.secure_mode
            && !in_pvp_zone(world, attacker, target)
            && skull_seen_by(world, attacker, target) == Skull::None
        {
            return Err(CombatError::SecureMode);
        }
    }
    can_do_combat_creature(world, attacker, target, true)
}

/// A black skull cannot touch, hurt or heal, someone who did nothing to them.
pub fn is_black_skull_against_innocent(
    world: &GameWorld,
    attacker: CreatureId,
    target: CreatureId,
) -> bool {
    attacker != target
        && world.players.contains_key(&target)
        && world.players.get(&attacker).is_some_and(|player| player.skull == Skull::Black as u8)
        && skull_seen_by(world, attacker, target) == Skull::None
}

// ── Fight condition ──────────────────────────────────────────────────────────

/// C++ `Player::addInFightTicks`.
pub fn enter_fight(world: &mut GameWorld, id: CreatureId, pz_lock: bool) {
    enter_fight_for(world, id, pz_lock, crate::config::get_integer("pzLocked"));
}

fn enter_fight_for(world: &mut GameWorld, id: CreatureId, pz_lock: bool, duration_ms: i64) {
    const MS_PER_TICK: i64 = 50;
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    if player.has_flag(FLAG_NOT_GAIN_IN_FIGHT) {
        return;
    }
    player.pz_locked |= pz_lock;
    let ticks = (duration_ms / MS_PER_TICK).max(1) as u32;
    world.add_condition(id, Condition::new(ConditionType::InFight, ticks));
}

/// The fight ended: unlock and forget who was attacked. Red and black skulls
/// have their own time (C++ `Player::onEndCondition(CONDITION_INFIGHT)`).
pub fn leave_fight(world: &mut GameWorld, id: CreatureId) {
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    player.pz_locked = false;
    player.combat.attacked.clear();
    if matches!(player.skull, skull if skull == Skull::Red as u8 || skull == Skull::Black as u8) {
        return;
    }
    set_skull(world, id, Skull::None);
}

/// `attacker` hit `target` (C++ `Player::onAttackedCreature`), itself or
/// through a summon.
pub fn on_attack(world: &mut GameWorld, attacker: CreatureId, target: CreatureId) {
    let attacker = match world.creatures.get(&attacker).and_then(|creature| creature.master) {
        Some(master) if world.players.contains_key(&master) => master,
        _ => attacker,
    };
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    if flags_of(world, target).pvp_zone {
        return;
    }
    if attacker == target {
        enter_fight(world, attacker, false);
        return;
    }
    if player.has_flag(FLAG_NOT_GAIN_IN_FIGHT) {
        return;
    }
    if let Some(victim) = world.players.get(&target) {
        let friends = is_partner(player, victim) || is_guild_mate(player, victim);
        if !friends {
            attack_player(world, attacker, target);
        }
    }
    enter_fight(world, attacker, false);
}

fn attack_player(world: &mut GameWorld, attacker: CreatureId, target: CreatureId) {
    let hardcore = WorldType::from_config() == WorldType::PvpEnforced;
    let defends = skull_seen_by(world, attacker, target) == Skull::Yellow;
    let at_war = are_at_war(world, attacker, target);
    let fair = in_pvp_zone(world, attacker, target) || at_war;
    let Some(victim) = world.players.get(&target) else {
        return;
    };
    let (victim_id, victim_skull) = (victim.id, victim.skull);
    let Some(player) = world.players.get(&attacker) else {
        return;
    };
    let attacked_first = !victim.has_attacked(player);
    let avenges = victim.has_killed(player.id);
    let clean = player.skull == Skull::None as u8;
    let lock = hardcore || !(clean && defends) && attacked_first;

    let mut white = false;
    if let Some(player) = world.players.get_mut(&attacker) {
        player.pz_locked |= lock;
        if clean && defends {
            player.add_attacked(victim_id);
        } else if attacked_first && !fair {
            player.add_attacked(victim_id);
            white = clean && victim_skull == Skull::None as u8 && !avenges;
        }
    }
    if white {
        set_skull(world, attacker, Skull::White);
    } else if clean && (defends || attacked_first && !fair) {
        send_skull(world, target, attacker);
    }
}

/// The player took a hit, blocked or not.
pub fn on_attacked(world: &mut GameWorld, target: CreatureId) {
    enter_fight(world, target, false);
}

// ── Skulls ───────────────────────────────────────────────────────────────────

pub(crate) fn is_partner(a: &Player, b: &Player) -> bool {
    a.creature_id != b.creature_id && a.party_id.is_some() && a.party_id == b.party_id
}

fn is_guild_mate(a: &Player, b: &Player) -> bool {
    a.guild_id.is_some() && a.guild_id == b.guild_id
}

/// The guilds of both players are at war with each other.
pub fn are_at_war(world: &GameWorld, a: CreatureId, b: CreatureId) -> bool {
    match (world.players.get(&a), world.players.get(&b)) {
        (Some(a), Some(b)) => match (a.guild_id, b.guild_id) {
            (Some(a), Some(b)) => a != b && world.guild_system.are_guilds_at_war(a, b),
            _ => false,
        },
        _ => false,
    }
}

/// Skull of `id` on the screen of `viewer` (C++ `Player::getSkullClient`).
pub fn skull_seen_by(world: &GameWorld, viewer: CreatureId, id: CreatureId) -> Skull {
    let Some(creature) = world.creatures.get(&id) else {
        return Skull::None;
    };
    let (Some(watching), Some(player)) = (world.players.get(&viewer), world.players.get(&id)) else {
        return creature.skull;
    };
    if WorldType::from_config() != WorldType::Pvp || player.has_flag(FLAG_NOT_GAIN_IN_FIGHT) {
        return Skull::None;
    }
    if creature.skull != Skull::None {
        return creature.skull;
    }
    let killer = match viewer == id {
        true => player.has_unavenged_kill(),
        false => player.has_killed(watching.id),
    };
    if killer {
        Skull::Orange
    } else if player.has_attacked(watching) {
        Skull::Yellow
    } else if player.party_id.is_some() && player.party_id == watching.party_id {
        Skull::Green
    } else {
        Skull::None
    }
}

/// Change the skull and show it to everybody around.
pub fn set_skull(world: &mut GameWorld, id: CreatureId, skull: Skull) {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return;
    };
    creature.skull = skull;
    let position = creature.position;
    if let Some(player) = world.players.get_mut(&id) {
        player.skull = skull as u8;
    }
    for viewer in world.spatial.get_in_range(&position, 9, 7) {
        send_skull(world, viewer, id);
    }
}

pub fn send_skull(world: &GameWorld, viewer: CreatureId, id: CreatureId) {
    if world.player_senders.contains_key(&viewer) {
        let skull = skull_seen_by(world, viewer, id) as u8;
        world.send_to_player(viewer, WorldToPlayerMessage::CreatureSkull { creature_id: id, skull });
    }
}

/// `killer` finished or helped to kill the player `target`. Returns whether it
/// was murder (C++ `Player::onKilledPlayer`).
pub fn on_killed_player(
    world: &mut GameWorld,
    killer: CreatureId,
    target: CreatureId,
    last_hit: bool,
) -> bool {
    let at_war = are_at_war(world, killer, target);
    let fair = in_pvp_zone(world, killer, target);
    let in_arena = flags_of(world, target).pvp_zone;
    let (Some(player), Some(victim)) = (world.players.get(&killer), world.players.get(&target))
    else {
        return false;
    };
    let provoked = !player.has_attacked(victim) || victim.has_attacked(player);
    if in_arena
        || fair
        || provoked
        || killer == target
        || player.has_flag(FLAG_NOT_GAIN_IN_FIGHT)
        || is_partner(player, victim)
        || is_guild_mate(player, victim)
    {
        return false;
    }

    let player_id = player.id;
    let (victim_id, victim_name) = (victim.id, victim.name.clone());
    let mut murder = false;
    if victim.has_killed(player_id) {
        if let Some(victim) = world.players.get_mut(&target) {
            let kill = victim
                .combat
                .kills
                .iter_mut()
                .find(|kill| kill.target == player_id && kill.unavenged);
            if let Some(kill) = kill {
                kill.unavenged = false;
            }
        }
        if let Some(player) = world.players.get_mut(&killer) {
            player.combat.attacked.remove(&victim_id);
        }
    } else if victim.skull == Skull::None as u8 && !at_war {
        murder = true;
        add_unjustified_kill(world, killer, victim_id, &victim_name);
    }

    let fighting = world
        .creatures
        .get(&killer)
        .is_some_and(|creature| creature.has_active_condition(ConditionType::InFight));
    if last_hit && fighting {
        enter_fight_for(world, killer, true, crate::config::get_integer("whiteSkullTime"));
    }
    murder
}

fn add_unjustified_kill(world: &mut GameWorld, killer: CreatureId, victim: u32, name: &str) {
    const MESSAGE_EVENT_ADVANCE: u8 = 19;
    const DAY: u64 = 24 * 60 * 60;
    let Some(player) = world.players.get_mut(&killer) else {
        return;
    };
    if player.has_flag(FLAG_NOT_GAIN_UNJUSTIFIED)
        || WorldType::from_config() == WorldType::PvpEnforced
    {
        return;
    }
    let kill = UnjustifiedKill { target: victim, time: now_ms() / 1000, unavenged: true };
    player.combat.kills.push(kill);
    let limits = ["dayKillsToRedSkull", "weekKillsToRedSkull", "monthKillsToRedSkull"]
        .map(crate::config::get_integer);
    let skull = skull_for_kills(player.kill_counts(), limits);
    let already_black = player.skull == Skull::Black as u8;
    if let Some(skull) = skull.filter(|_| !already_black) {
        let days = if skull == Skull::Black { "blackSkullDuration" } else { "redSkullDuration" };
        player.skull_time = crate::config::get_unsigned(days) * DAY;
        set_skull(world, killer, skull);
    }
    world.send_to_player(
        killer,
        WorldToPlayerMessage::TextMessage {
            text: format!("Warning! The murder of {name} was not justified."),
            message_type: MESSAGE_EVENT_ADVANCE,
        },
    );
    world.send_unjustified_points(killer);
}

/// Red skull at the limit of any period and black at twice as much.
fn skull_for_kills(kills: (i64, i64, i64), limits: [i64; 3]) -> Option<Skull> {
    let reached = |times: i64| {
        [kills.0, kills.1, kills.2].into_iter().zip(limits).any(|(kills, limit)| kills >= limit * times)
    };
    if reached(2) {
        Some(Skull::Black)
    } else if reached(1) {
        Some(Skull::Red)
    } else {
        None
    }
}

/// Count the skull down, only online; it ends outside of fights.
pub fn check_skull_time(world: &mut GameWorld, id: CreatureId, elapsed_seconds: u64) {
    let fighting = world
        .creatures
        .get(&id)
        .is_some_and(|creature| creature.has_active_condition(ConditionType::InFight));
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    player.skull_time = player.skull_time.saturating_sub(elapsed_seconds);
    let lasting = player.skull == Skull::Red as u8 || player.skull == Skull::Black as u8;
    if lasting && player.skull_time == 0 && !fighting {
        set_skull(world, id, Skull::None);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::monster::Monster;
    use crate::enums::creature::CreatureType;
    use crate::world::tile::Tile;

    const KILLER: CreatureId = 1;
    const VICTIM: CreatureId = 2;

    fn place(world: &mut GameWorld, id: CreatureId, x: u16, kind: CreatureType) {
        let mut creature = Creature::new(id, format!("c{id}"), kind);
        creature.position = Position::new(x, 100, 7);
        creature.health = 100;
        creature.health_max = 100;
        world.map.write().set_tile(Tile::new(creature.position));
        world.creatures.insert(id, creature);
    }

    fn duel() -> GameWorld {
        let mut world = GameWorld::default();
        for (id, x) in [(KILLER, 100), (VICTIM, 101)] {
            place(&mut world, id, x, CreatureType::Player);
            let mut player = Player::new(id, 1);
            player.id = 1000 + id;
            player.level = 200;
            player.secure_mode = false;
            world.players.insert(id, player);
        }
        world
    }

    fn zone(world: &GameWorld, x: u16, change: impl Fn(&mut TileFlags)) {
        if let Some(tile) = world.map.write().get_tile_mut(&Position::new(x, 100, 7)) {
            change(&mut tile.flags);
        }
    }

    #[test]
    fn a_player_marks_another_unless_a_zone_or_level_protects_them() {
        let mut world = duel();
        assert_eq!(can_target_creature(&world, KILLER, VICTIM), Ok(()));
        assert_eq!(can_target_creature(&world, KILLER, KILLER), Err(CombatError::Player));

        zone(&world, 101, |flags| flags.protection_zone = true);
        assert_eq!(can_target_creature(&world, KILLER, VICTIM), Err(CombatError::ProtectionZone));
        zone(&world, 101, |flags| flags.protection_zone = false);
        zone(&world, 101, |flags| flags.no_pvp_zone = true);
        assert_eq!(
            can_target_creature(&world, KILLER, VICTIM),
            Err(CombatError::PersonInProtectionZone)
        );
        zone(&world, 101, |flags| flags.no_pvp_zone = false);

        world.players.get_mut(&VICTIM).expect("victim").level = 1;
        let protected = crate::config::get_integer("protectionLevel") > 1;
        assert_eq!(can_target_creature(&world, KILLER, VICTIM).is_err(), protected);
    }

    #[test]
    fn secure_mode_stops_attacks_on_unmarked_players_only() {
        let mut world = duel();
        world.players.get_mut(&KILLER).expect("killer").secure_mode = true;
        assert_eq!(can_target_creature(&world, KILLER, VICTIM), Err(CombatError::SecureMode));
        world.creatures.get_mut(&VICTIM).expect("victim").skull = Skull::White;
        assert_eq!(can_target_creature(&world, KILLER, VICTIM), Ok(()));
    }

    #[test]
    fn wild_monsters_do_not_fight_each_other() {
        let mut world = GameWorld::default();
        for (id, x) in [(10, 100), (11, 101)] {
            place(&mut world, id, x, CreatureType::Monster);
            world.monsters.insert(id, Monster::new(id, "Rat".into()));
        }
        assert_eq!(can_do_combat_creature(&world, 10, 11, true), Err(CombatError::Creature));
        assert_eq!(can_do_combat_creature(&world, 10, 11, false), Ok(()));
    }

    #[test]
    fn attacking_first_gives_a_white_skull_and_defending_a_yellow_one() {
        let mut world = duel();
        on_attack(&mut world, KILLER, VICTIM);
        let killer = &world.players[&KILLER];
        assert!(killer.pz_locked);
        assert_eq!(killer.skull, Skull::White as u8);
        assert!(world.creatures[&KILLER].has_active_condition(ConditionType::InFight));

        on_attack(&mut world, VICTIM, KILLER);
        assert_eq!(world.players[&VICTIM].skull, Skull::None as u8);
        assert!(!world.players[&VICTIM].pz_locked);

        leave_fight(&mut world, KILLER);
        assert_eq!(world.players[&KILLER].skull, Skull::None as u8);
        assert!(!world.players[&KILLER].pz_locked);
    }

    #[test]
    fn party_members_hit_each_other_without_a_skull() {
        let mut world = duel();
        for id in [KILLER, VICTIM] {
            world.players.get_mut(&id).expect("player").party_id = Some(5);
        }
        on_attack(&mut world, KILLER, VICTIM);
        assert_eq!(world.players[&KILLER].skull, Skull::None as u8);
        assert_eq!(skull_seen_by(&world, KILLER, VICTIM), Skull::Green);
    }

    #[test]
    fn murder_is_remembered_until_avenged() {
        let mut world = duel();
        on_attack(&mut world, KILLER, VICTIM);
        assert!(on_killed_player(&mut world, KILLER, VICTIM, true));
        assert!(world.players[&KILLER].has_killed(1000 + VICTIM));

        leave_fight(&mut world, KILLER);
        assert_eq!(skull_seen_by(&world, VICTIM, KILLER), Skull::Orange);
        on_attack(&mut world, VICTIM, KILLER);
        assert_eq!(world.players[&VICTIM].skull, Skull::None as u8);
        assert!(!on_killed_player(&mut world, VICTIM, KILLER, true));
        assert!(!world.players[&KILLER].has_killed(1000 + VICTIM));
    }

    #[test]
    fn kills_turn_the_skull_red_and_then_black() {
        let limits = [3, 5, 10];
        assert_eq!(skull_for_kills((2, 4, 9), limits), None);
        assert_eq!(skull_for_kills((3, 3, 3), limits), Some(Skull::Red));
        assert_eq!(skull_for_kills((2, 4, 10), limits), Some(Skull::Red));
        assert_eq!(skull_for_kills((1, 10, 10), limits), Some(Skull::Black));
    }

    #[test]
    fn skull_time_only_ends_out_of_a_fight() {
        let mut world = duel();
        set_skull(&mut world, KILLER, Skull::Red);
        world.players.get_mut(&KILLER).expect("killer").skull_time = 10;
        enter_fight(&mut world, KILLER, false);
        check_skull_time(&mut world, KILLER, 20);
        assert_eq!(world.players[&KILLER].skull, Skull::Red as u8);
        world.remove_condition(KILLER, ConditionType::InFight);
        check_skull_time(&mut world, KILLER, 1);
        assert_eq!(world.players[&KILLER].skull, Skull::None as u8);
    }
}
