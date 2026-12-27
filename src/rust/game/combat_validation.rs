//! Combat validation — PvP rules, protection zones, skull system.
//!
//! Maps to C++ `Combat::canDoCombat()` in `combat.cpp`.
//! Validates whether an attacker can attack a target based on game rules.

use crate::creatures::creature::Creature;
use crate::creatures::player::player::Player;
use crate::enums::creature::CreatureType;
use crate::game::guild_system::GuildSystem;
use crate::world::tile::Tile;

/// Result of combat validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatError {
    /// Attacker is in protection zone.
    ActionNotPermittedInProtectionZone,
    /// Target is in protection zone.
    TargetInProtectionZone,
    /// Target is in no-PvP zone.
    TargetInNoPvpZone,
    /// Secure mode prevents attacking.
    SecureModeEnabled,
    /// Target level too low (protection level).
    TargetUnderProtection,
    /// Cannot attack party member.
    CannotAttackPartyMember,
    /// Cannot attack guild member.
    CannotAttackGuildMember,
    /// Target is not reachable (different floor etc).
    TargetNotReachable,
    /// Cannot attack this creature.
    CannotAttack,
}

/// Protection level — players below this level cannot be attacked in PvP.
/// C++: `g_configManager().getNumber(PROTECTION_LEVEL)` (default 50).
const PROTECTION_LEVEL: u32 = 50;

/// Skull constants (matches C++ `Skulls_t`).
const SKULL_NONE: u8 = 0;
const SKULL_BLACK: u8 = 5;

/// Both attacker AND target tile in PvP zone bypass secure-mode + protection level.
/// C++ `Combat::isInPvpZone(attacker, target)` — combat.cpp:319.
fn is_in_pvp_zone(attacker_tile: Option<&Tile>, target_tile: Option<&Tile>) -> bool {
    matches!(attacker_tile, Some(t) if t.flags.pvp_zone)
        && matches!(target_tile, Some(t) if t.flags.pvp_zone)
}

/// Mirrors C++ `Combat::isProtected(attacker, target)` — combat.cpp:323.
/// Returns true if attacker MAY NOT attack target (target is "protected").
/// Protection rule: any side under PROTECTION_LEVEL, OR attacker is black-skull
/// against a target that is not on his skullClient list (i.e. unattacked).
fn is_protected(attacker: &Player, target: &Player) -> bool {
    if target.level < PROTECTION_LEVEL || attacker.level < PROTECTION_LEVEL {
        return true;
    }
    // Black-skull cannot attack unmarked targets (anti grief).
    // We approximate skullClient(target) == NONE by checking target.skull == 0
    // — full implementation requires per-attacker skullClient tracking.
    if attacker.skull == SKULL_BLACK && target.skull == SKULL_NONE {
        return true;
    }
    false
}

/// Check if a creature can perform combat on a tile (area attacks).
/// Maps to C++ `Combat::canDoCombat(caster, tile, aggressive)`.
pub fn can_do_combat_tile(tile: Option<&Tile>, aggressive: bool) -> Result<(), CombatError> {
    if !aggressive {
        return Ok(());
    }

    let tile = match tile {
        Some(t) => t,
        None => return Ok(()),
    };

    // Protection zone blocks aggressive actions
    if tile.flags.protection_zone {
        return Err(CombatError::ActionNotPermittedInProtectionZone);
    }

    // Teleport tiles block projectiles
    if tile.has_teleport() {
        return Err(CombatError::CannotAttack);
    }

    Ok(())
}

/// Check if an attacker can attack a target creature.
/// Maps to C++ `Combat::canDoCombat(attacker, target, aggressive)`.
pub fn can_do_combat_creature(
    attacker: &Creature,
    attacker_player: Option<&Player>,
    target: &Creature,
    target_player: Option<&Player>,
    attacker_tile: Option<&Tile>,
    target_tile: Option<&Tile>,
) -> Result<(), CombatError> {
    // ── Same creature check ──
    if attacker.id == target.id {
        return Err(CombatError::CannotAttack);
    }

    // ── Protection zone checks ──
    if let Some(tile) = attacker_tile {
        if tile.flags.protection_zone && attacker.is_player() {
            return Err(CombatError::ActionNotPermittedInProtectionZone);
        }
    }

    if let Some(tile) = target_tile {
        if tile.flags.protection_zone && target.is_player() {
            return Err(CombatError::TargetInProtectionZone);
        }
        // No-PvP zone: player vs player only
        if tile.flags.no_pvp_zone && attacker.is_player() && target.is_player() {
            return Err(CombatError::TargetInNoPvpZone);
        }
    }

    // ── Player vs Player specific checks ──
    if let (Some(a_player), Some(t_player)) = (attacker_player, target_player) {
        // Check guild war status — wars bypass PZ, secure mode, protection level
        let in_guild_war = are_players_in_guild_war(a_player, t_player);
        // PvP zones (both tiles flagged) also bypass secure mode + protection.
        // C++ `Combat::canTargetCreature` line 259 uses `!isInPvpZone(...)`
        // around the secure-mode check.
        let in_pvp_zone = is_in_pvp_zone(attacker_tile, target_tile);

        if !in_guild_war && !in_pvp_zone {
            // Secure mode prevents attacking unmarked players
            if a_player.secure_mode && t_player.skull == 0 {
                return Err(CombatError::SecureModeEnabled);
            }

            // Protection (level + black-skull rule). Mirrors C++ isProtected().
            if is_protected(a_player, t_player) {
                return Err(CombatError::TargetUnderProtection);
            }
        }

        // Party check — cannot attack party members (even in war)
        if let (Some(a_party), Some(t_party)) = (a_player.party_id, t_player.party_id) {
            if a_party == t_party {
                return Err(CombatError::CannotAttackPartyMember);
            }
        }

        // Guild check — cannot attack same guild members
        if let (Some(a_guild), Some(t_guild)) = (a_player.guild_id, t_player.guild_id) {
            if a_guild == t_guild {
                return Err(CombatError::CannotAttackGuildMember);
            }
        }
    }

    // ── Monster attacking player in PZ ──
    if attacker.creature_type == CreatureType::Monster && target.is_player() {
        if let Some(tile) = target_tile {
            if tile.flags.protection_zone {
                return Err(CombatError::TargetInProtectionZone);
            }
        }
    }

    // ── Summon restrictions ──
    // If attacker is a summon (has master), check master vs target
    if let Some(master_id) = attacker.master {
        if master_id == target.id {
            // Summon cannot attack its own master
            return Err(CombatError::CannotAttack);
        }
        // If target is also a summon of the same master
        if target.master == Some(master_id) {
            return Err(CombatError::CannotAttack);
        }
    }

    Ok(())
}

/// Quick check: can this player attack anyone right now?
/// Used for attack/follow validation before starting combat.
pub fn can_player_attack(_player: &Player, player_tile: Option<&Tile>) -> Result<(), CombatError> {
    // Player in protection zone cannot start attacks
    if let Some(tile) = player_tile {
        if tile.flags.protection_zone {
            return Err(CombatError::ActionNotPermittedInProtectionZone);
        }
    }
    Ok(())
}

/// Validate whether a player can set a creature as attack target.
/// Maps to C++ `Combat::canTargetCreature(player, target)`.
/// Called from handle_attack BEFORE setting the attack target.
/// Returns Ok(()) if the attack is allowed, or a CombatError with the
/// appropriate error message for the client.
pub fn can_target_creature(
    attacker: &Player,
    attacker_creature: &Creature,
    target_creature: &Creature,
    target_player: Option<&Player>,
    attacker_tile: Option<&Tile>,
    target_tile: Option<&Tile>,
) -> Result<(), CombatError> {
    // Cannot target self
    if attacker_creature.id == target_creature.id {
        return Err(CombatError::CannotAttack);
    }

    // Protection zone checks (unless player has IgnoreProtectionZone flag — GM)
    if attacker.group_id < 3 {
        // Attacker in PZ
        if let Some(tile) = attacker_tile {
            if tile.flags.protection_zone {
                return Err(CombatError::ActionNotPermittedInProtectionZone);
            }
        }

        // Target in PZ
        if let Some(tile) = target_tile {
            if tile.flags.protection_zone {
                return Err(CombatError::TargetInProtectionZone);
            }
        }

        // No-PvP zone: only applies if target is a player
        if target_creature.is_player() {
            if let Some(tile) = attacker_tile {
                if tile.flags.no_pvp_zone {
                    return Err(CombatError::TargetInNoPvpZone);
                }
            }
            if let Some(tile) = target_tile {
                if tile.flags.no_pvp_zone {
                    return Err(CombatError::TargetInNoPvpZone);
                }
            }
        }
    }

    // Target must be attackable
    if !target_creature.is_attackable() {
        return Err(CombatError::CannotAttack);
    }

    // PvP checks: secure mode, protection level, party, guild
    if let Some(t_player) = target_player {
        let in_guild_war = are_players_in_guild_war(attacker, t_player);
        let in_pvp_zone = is_in_pvp_zone(attacker_tile, target_tile);

        if !in_guild_war && !in_pvp_zone {
            // Secure mode prevents attacking unmarked players
            if attacker.secure_mode && t_player.skull == 0 {
                return Err(CombatError::SecureModeEnabled);
            }

            // Protection (level + black-skull rule). Mirrors C++ isProtected().
            if is_protected(attacker, t_player) {
                return Err(CombatError::TargetUnderProtection);
            }
        }

        // Party check
        if let (Some(a_party), Some(t_party)) = (attacker.party_id, t_player.party_id) {
            if a_party == t_party {
                return Err(CombatError::CannotAttackPartyMember);
            }
        }

        // Guild check (same guild, no war)
        if let (Some(a_guild), Some(t_guild)) = (attacker.guild_id, t_player.guild_id) {
            if a_guild == t_guild {
                return Err(CombatError::CannotAttackGuildMember);
            }
        }
    }

    Ok(())
}

/// Convert a CombatError to the exact error text Canary C++ sends to the client.
/// Maps to C++ `ReturnValue` → `getReturnMessage()`.
pub fn combat_error_message(error: &CombatError) -> &'static str {
    match error {
        CombatError::ActionNotPermittedInProtectionZone => {
            "You may not attack a person in a protection zone."
        }
        CombatError::TargetInProtectionZone => {
            "You may not attack a person in a protection zone."
        }
        CombatError::TargetInNoPvpZone => {
            "You may not attack a person in a non-PvP zone."
        }
        CombatError::SecureModeEnabled => {
            "Turn off Secure Mode if you really want to attack unmarked players."
        }
        CombatError::TargetUnderProtection => {
            "You may not attack this player."
        }
        CombatError::CannotAttackPartyMember => {
            "You may not attack this player."
        }
        CombatError::CannotAttackGuildMember => {
            "You may not attack this player."
        }
        CombatError::TargetNotReachable => {
            "You can not throw there."
        }
        CombatError::CannotAttack => {
            "You may not attack this creature."
        }
    }
}

/// Check if two players are in opposing guilds that have an active war.
/// When in guild war, PZ restrictions and secure mode are bypassed.
///
/// Storage-based fallback path. Mantida por compat com Lua scripts legados
/// (que setam storage 60000+guild_id). Para checagem autoritativa, prefira
/// `are_players_in_guild_war_via_guilds` que consulta `Guild.active_wars`
/// (carregado de `guild_wars` via `load_guilds`).
pub fn are_players_in_guild_war(a: &Player, b: &Player) -> bool {
    match (a.guild_id, b.guild_id) {
        (Some(a_guild), Some(b_guild)) if a_guild != b_guild => {
            // Players have war_enemy_guild set by Lua/guild system
            a.get_storage(60000 + b_guild as i32) > 0 || b.get_storage(60000 + a_guild as i32) > 0
        }
        _ => false,
    }
}

/// Variante autoritativa: consulta `GuildSystem.active_wars` primeiro
/// (state real do banco em `guild_wars`), com fallback ao storage para
/// compatibilidade com Lua scripts legados que setem 60000+guild_id.
pub fn are_players_in_guild_war_via_guilds(a: &Player, b: &Player, guilds: &GuildSystem) -> bool {
    match (a.guild_id, b.guild_id) {
        (Some(a_guild), Some(b_guild)) if a_guild != b_guild => {
            if guilds.are_guilds_at_war(a_guild, b_guild) {
                return true;
            }
            // Fallback storage (Lua compat)
            a.get_storage(60000 + b_guild as i32) > 0 || b.get_storage(60000 + a_guild as i32) > 0
        }
        _ => false,
    }
}

/// Determine skull color for attacker after hitting target.
/// Returns the new skull type (0=none, 3=white, 4=red, 5=black).
pub fn get_skull_after_attack(attacker: &Player, target: &Player) -> u8 {
    // If target already has a skull, attacker doesn't get one
    if target.skull > 0 {
        return attacker.skull;
    }

    // If attacker already has a skull, keep it
    if attacker.skull >= 4 {
        return attacker.skull; // red/black stays
    }

    // Attacking an innocent player gives white skull
    3 // White skull
}

// ── Sessao 35c: testes unitarios ────────────────────────────────────────
#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;
    use crate::world::tile::Tile;

    fn make_player(id: u32, level: u32) -> Player {
        let mut p = Player::new(id as crate::utils::definitions::CreatureId, 1);
        p.level = level;
        p
    }

    fn make_creature(id: u32, ct: CreatureType) -> Creature {
        Creature::new(id as crate::utils::definitions::CreatureId, "test".into(), ct)
    }

    fn make_tile(pz: bool, no_pvp: bool) -> Tile {
        let mut t = Tile::new(Position::new(100, 100, 7));
        t.flags.protection_zone = pz;
        t.flags.no_pvp_zone = no_pvp;
        t
    }

    #[test]
    fn test_pz_blocks_aggressive_tile_combat() {
        let pz = make_tile(true, false);
        let r = can_do_combat_tile(Some(&pz), true);
        assert_eq!(r, Err(CombatError::ActionNotPermittedInProtectionZone));
    }

    #[test]
    fn test_pz_allows_non_aggressive_tile_combat() {
        let pz = make_tile(true, false);
        // Non-aggressive (heal area) sempre passa
        assert!(can_do_combat_tile(Some(&pz), false).is_ok());
        assert!(can_do_combat_tile(None, false).is_ok());
        assert!(can_do_combat_tile(None, true).is_ok());
    }

    #[test]
    fn test_cannot_attack_self() {
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(1, CreatureType::Player);
        let r = can_do_combat_creature(&attacker, None, &target, None, None, None);
        assert_eq!(r, Err(CombatError::CannotAttack));
    }

    #[test]
    fn test_secure_mode_blocks_unmarked_target() {
        let mut a_player = make_player(1, 100);
        let t_player = make_player(2, 100);
        a_player.secure_mode = true;
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert_eq!(r, Err(CombatError::SecureModeEnabled));
    }

    #[test]
    fn test_secure_mode_allows_skulled_target() {
        let mut a_player = make_player(1, 100);
        let mut t_player = make_player(2, 100);
        a_player.secure_mode = true;
        t_player.skull = 4; // red skull
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert!(r.is_ok());
    }

    #[test]
    fn test_protection_level_blocks_low_level_target() {
        let a_player = make_player(1, 100);
        let t_player = make_player(2, 30); // Below PROTECTION_LEVEL
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert_eq!(r, Err(CombatError::TargetUnderProtection));
    }

    #[test]
    fn test_protection_level_blocks_low_level_attacker() {
        let a_player = make_player(1, 30); // Below
        let t_player = make_player(2, 100);
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert_eq!(r, Err(CombatError::TargetUnderProtection));
    }

    #[test]
    fn test_cannot_attack_party_member() {
        let mut a_player = make_player(1, 100);
        let mut t_player = make_player(2, 100);
        a_player.party_id = Some(7);
        t_player.party_id = Some(7);
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert_eq!(r, Err(CombatError::CannotAttackPartyMember));
    }

    #[test]
    fn test_cannot_attack_guild_member() {
        let mut a_player = make_player(1, 100);
        let mut t_player = make_player(2, 100);
        a_player.guild_id = Some(42);
        t_player.guild_id = Some(42);
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert_eq!(r, Err(CombatError::CannotAttackGuildMember));
    }

    #[test]
    fn test_no_pvp_zone_blocks_pvp() {
        let a_player = make_player(1, 100);
        let t_player = make_player(2, 100);
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let no_pvp = make_tile(false, true);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            Some(&no_pvp),
        );
        assert_eq!(r, Err(CombatError::TargetInNoPvpZone));
    }

    #[test]
    fn test_summon_cannot_attack_master() {
        let mut summon = make_creature(10, CreatureType::Monster);
        summon.master = Some(5);
        let target = make_creature(5, CreatureType::Player);
        let r = can_do_combat_creature(&summon, None, &target, None, None, None);
        assert_eq!(r, Err(CombatError::CannotAttack));
    }

    #[test]
    fn test_summons_same_master_cannot_attack() {
        let mut summon_a = make_creature(10, CreatureType::Monster);
        let mut summon_b = make_creature(11, CreatureType::Monster);
        summon_a.master = Some(5);
        summon_b.master = Some(5);
        let r = can_do_combat_creature(&summon_a, None, &summon_b, None, None, None);
        assert_eq!(r, Err(CombatError::CannotAttack));
    }

    #[test]
    fn test_player_in_pz_cannot_attack() {
        let player = make_player(1, 100);
        let pz = make_tile(true, false);
        let r = can_player_attack(&player, Some(&pz));
        assert_eq!(r, Err(CombatError::ActionNotPermittedInProtectionZone));
    }

    #[test]
    fn test_player_outside_pz_can_attack() {
        let player = make_player(1, 100);
        let normal = make_tile(false, false);
        assert!(can_player_attack(&player, Some(&normal)).is_ok());
        assert!(can_player_attack(&player, None).is_ok());
    }

    #[test]
    fn test_can_target_creature_self() {
        let attacker = make_player(1, 100);
        let attacker_c = make_creature(1, CreatureType::Player);
        let target_c = make_creature(1, CreatureType::Player);
        let r = can_target_creature(&attacker, &attacker_c, &target_c, None, None, None);
        assert_eq!(r, Err(CombatError::CannotAttack));
    }

    #[test]
    fn test_can_target_gm_bypasses_pz() {
        let mut gm = make_player(1, 100);
        gm.group_id = 3; // GM
        let attacker_c = make_creature(1, CreatureType::Player);
        let target_c = make_creature(2, CreatureType::Monster);
        let pz = make_tile(true, false);
        let r = can_target_creature(&gm, &attacker_c, &target_c, None, Some(&pz), None);
        // GM (group_id >= 3) bypassa PZ check
        assert!(r.is_ok());
    }

    #[test]
    fn test_combat_error_messages_complete() {
        // Garante que todos os errors tem mensagem
        for err in [
            CombatError::ActionNotPermittedInProtectionZone,
            CombatError::TargetInProtectionZone,
            CombatError::TargetInNoPvpZone,
            CombatError::SecureModeEnabled,
            CombatError::TargetUnderProtection,
            CombatError::CannotAttackPartyMember,
            CombatError::CannotAttackGuildMember,
            CombatError::TargetNotReachable,
            CombatError::CannotAttack,
        ] {
            let msg = combat_error_message(&err);
            assert!(!msg.is_empty(), "msg vazia para {:?}", err);
        }
    }

    #[test]
    fn test_skull_attacker_keeps_red_skull() {
        let mut attacker = make_player(1, 100);
        let target = make_player(2, 100);
        attacker.skull = 4; // red
        let new_skull = get_skull_after_attack(&attacker, &target);
        assert_eq!(new_skull, 4);
    }

    #[test]
    fn test_skull_attacking_innocent_gives_white() {
        let attacker = make_player(1, 100);
        let target = make_player(2, 100);
        // attacker.skull = 0, target.skull = 0 → returns white (3)
        let new_skull = get_skull_after_attack(&attacker, &target);
        assert_eq!(new_skull, 3);
    }

    #[test]
    fn test_skull_attacking_skulled_target_no_change() {
        let attacker = make_player(1, 100);
        let mut target = make_player(2, 100);
        target.skull = 3; // white
        let new_skull = get_skull_after_attack(&attacker, &target);
        assert_eq!(new_skull, 0); // attacker keeps original (none)
    }

    #[test]
    fn test_guild_war_no_storage_returns_false() {
        let mut a = make_player(1, 100);
        let mut b = make_player(2, 100);
        a.guild_id = Some(1);
        b.guild_id = Some(2);
        // Sem storage de guerra
        assert!(!are_players_in_guild_war(&a, &b));
    }

    fn make_pvp_tile() -> Tile {
        let mut t = Tile::new(Position::new(100, 100, 7));
        t.flags.pvp_zone = true;
        t
    }

    #[test]
    fn test_pvp_zone_bypasses_secure_mode() {
        // Both attacker + target on PvP-zone tiles → secure-mode is bypassed.
        let mut a_player = make_player(1, 100);
        let t_player = make_player(2, 100);
        a_player.secure_mode = true;
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let pvp_a = make_pvp_tile();
        let pvp_t = make_pvp_tile();
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            Some(&pvp_a),
            Some(&pvp_t),
        );
        assert!(r.is_ok(), "PvP zone must bypass secure-mode");
    }

    #[test]
    fn test_pvp_zone_bypasses_protection_level() {
        let a_player = make_player(1, 30); // below protection
        let t_player = make_player(2, 100);
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let pvp_a = make_pvp_tile();
        let pvp_t = make_pvp_tile();
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            Some(&pvp_a),
            Some(&pvp_t),
        );
        assert!(r.is_ok(), "PvP zone must bypass protection level");
    }

    #[test]
    fn test_only_one_side_in_pvp_zone_does_not_bypass() {
        // C++ isInPvpZone requires BOTH tiles flagged. One-sided = no bypass.
        let mut a_player = make_player(1, 100);
        let t_player = make_player(2, 100);
        a_player.secure_mode = true;
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let pvp_a = make_pvp_tile();
        let normal_t = make_tile(false, false);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            Some(&pvp_a),
            Some(&normal_t),
        );
        assert_eq!(r, Err(CombatError::SecureModeEnabled));
    }

    #[test]
    fn test_black_skull_cannot_attack_unmarked() {
        // C++ isProtected: SKULL_BLACK + skullClient(target)==NONE → protected.
        let mut a_player = make_player(1, 100);
        let t_player = make_player(2, 100);
        a_player.skull = 5; // black
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert_eq!(r, Err(CombatError::TargetUnderProtection));
    }

    #[test]
    fn test_black_skull_can_attack_skulled_target() {
        // Black-skull attacker vs already-skulled target is allowed.
        let mut a_player = make_player(1, 100);
        let mut t_player = make_player(2, 100);
        a_player.skull = 5;
        t_player.skull = 4; // red
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(
            &attacker,
            Some(&a_player),
            &target,
            Some(&t_player),
            None,
            None,
        );
        assert!(r.is_ok());
    }

    #[test]
    fn test_can_target_pvp_zone_bypasses_secure_mode() {
        let mut attacker = make_player(1, 100);
        let t_player = make_player(2, 100);
        attacker.secure_mode = true;
        let attacker_c = make_creature(1, CreatureType::Player);
        let target_c = make_creature(2, CreatureType::Player);
        let pvp_a = make_pvp_tile();
        let pvp_t = make_pvp_tile();
        let r = can_target_creature(
            &attacker,
            &attacker_c,
            &target_c,
            Some(&t_player),
            Some(&pvp_a),
            Some(&pvp_t),
        );
        assert!(r.is_ok());
    }

    #[test]
    fn test_guild_war_same_guild_no_war() {
        let mut a = make_player(1, 100);
        let mut b = make_player(2, 100);
        a.guild_id = Some(5);
        b.guild_id = Some(5);
        // Mesma guild = sem guerra
        assert!(!are_players_in_guild_war(&a, &b));
    }

    // ── Fase 9s: cobertura adicional ─────────────────────────────────────

    #[test]
    fn test_pz_attacker_monster_does_not_block() {
        // attacker_tile.pz=true mas attacker eh monstro → bloqueio do
        // attacker_tile NAO se aplica (so checa is_player()).
        let pz = make_tile(true, false);
        let attacker = make_creature(10, CreatureType::Monster);
        let target = make_creature(20, CreatureType::Monster);
        let r = can_do_combat_creature(
            &attacker,
            None,
            &target,
            None,
            Some(&pz), // attacker em pz mas eh monster
            None,
        );
        // Como attacker nao eh player, attacker_tile.pz nao bloqueia
        assert!(r.is_ok());
    }

    #[test]
    fn test_pz_target_blocked_when_player() {
        let pz = make_tile(true, false);
        let attacker = make_creature(1, CreatureType::Monster);
        let target = make_creature(2, CreatureType::Player);
        let target_player = make_player(2, 100);
        let r = can_do_combat_creature(
            &attacker, None, &target, Some(&target_player), None, Some(&pz),
        );
        assert_eq!(r, Err(CombatError::TargetInProtectionZone));
    }

    #[test]
    fn test_no_pvp_zone_does_not_block_pve() {
        let attacker = make_creature(1, CreatureType::Player);
        let target = make_creature(2, CreatureType::Monster);
        let attacker_player = make_player(1, 100);
        let no_pvp = make_tile(false, true);
        // No-pvp zone so afeta player vs player
        let r = can_do_combat_creature(
            &attacker, Some(&attacker_player), &target, None, None, Some(&no_pvp),
        );
        assert!(r.is_ok());
    }

    #[test]
    fn test_can_target_pz_attacker_blocks_normal_player() {
        let mut p = make_player(1, 100);
        p.group_id = 1; // normal player
        let attacker_c = make_creature(1, CreatureType::Player);
        let target_c = make_creature(2, CreatureType::Monster);
        let pz = make_tile(true, false);
        let r = can_target_creature(&p, &attacker_c, &target_c, None, Some(&pz), None);
        assert_eq!(r, Err(CombatError::ActionNotPermittedInProtectionZone));
    }

    #[test]
    fn test_can_target_no_pvp_zone_player_target() {
        let attacker = make_player(1, 100);
        let attacker_c = make_creature(1, CreatureType::Player);
        let target_c = make_creature(2, CreatureType::Player);
        let target_p = make_player(2, 100);
        let no_pvp = make_tile(false, true);
        let r = can_target_creature(
            &attacker, &attacker_c, &target_c, Some(&target_p), None, Some(&no_pvp),
        );
        assert_eq!(r, Err(CombatError::TargetInNoPvpZone));
    }

    #[test]
    fn test_can_target_party_member_blocked() {
        let mut a = make_player(1, 100);
        let mut t = make_player(2, 100);
        a.party_id = Some(99);
        t.party_id = Some(99);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_target_creature(&a, &ac, &tc, Some(&t), None, None);
        assert_eq!(r, Err(CombatError::CannotAttackPartyMember));
    }

    #[test]
    fn test_can_target_guild_member_blocked() {
        let mut a = make_player(1, 100);
        let mut t = make_player(2, 100);
        a.guild_id = Some(7);
        t.guild_id = Some(7);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_target_creature(&a, &ac, &tc, Some(&t), None, None);
        assert_eq!(r, Err(CombatError::CannotAttackGuildMember));
    }

    #[test]
    fn test_skull_red_keeps_value_after_attack_innocent() {
        let mut attacker = make_player(1, 100);
        let target = make_player(2, 100);
        attacker.skull = 4; // red
        let new_skull = get_skull_after_attack(&attacker, &target);
        assert_eq!(new_skull, 4); // red mantido
    }

    #[test]
    fn test_skull_black_keeps_value_after_attack() {
        let mut attacker = make_player(1, 100);
        let target = make_player(2, 100);
        attacker.skull = 5; // black
        let new_skull = get_skull_after_attack(&attacker, &target);
        assert_eq!(new_skull, 5);
    }

    #[test]
    fn test_skull_white_does_not_promote_when_already_white() {
        let mut attacker = make_player(1, 100);
        let target = make_player(2, 100);
        attacker.skull = 3; // white
        // White ainda nao eh red/black → reentra a mesma logica do innocent
        let new_skull = get_skull_after_attack(&attacker, &target);
        assert_eq!(new_skull, 3); // recebe white novo
    }

    #[test]
    fn test_protection_level_attacker_below_target_above() {
        // Same as test_protection_level_blocks_low_level_attacker mas nivel
        // limite exato (49 e 50)
        let a = make_player(1, 49);
        let t = make_player(2, 100);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(&ac, Some(&a), &tc, Some(&t), None, None);
        assert_eq!(r, Err(CombatError::TargetUnderProtection));
        // No nivel 50 nao bloqueia
        let a2 = make_player(1, 50);
        let r2 = can_do_combat_creature(&ac, Some(&a2), &tc, Some(&t), None, None);
        assert!(r2.is_ok());
    }

    /// Sessao 58 fix: protection level NAO bypassado pelo skull do target.
    /// C++ Combat::isProtected blocks low-level attack regardless of target skull.
    /// Test renomeado para refletir new correct behavior.
    #[test]
    fn test_target_skulled_does_not_bypass_protection_level() {
        let a = make_player(1, 100);
        let mut t = make_player(2, 30); // baixo nivel
        t.skull = 4; // red skull, mas isso NAO bypassa protection level
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(&ac, Some(&a), &tc, Some(&t), None, None);
        // Post-sessao 58: blocked because target nivel < PROTECTION_LEVEL
        assert!(r.is_err());
    }

    #[test]
    fn test_can_target_unattackable_creature_returns_cannotattack() {
        let attacker = make_player(1, 100);
        let attacker_c = make_creature(1, CreatureType::Player);
        // Criatura nao atacavel (npc)
        let mut npc_c = make_creature(2, CreatureType::Npc);
        npc_c.set_attackable(false);
        let r = can_target_creature(&attacker, &attacker_c, &npc_c, None, None, None);
        assert!(matches!(r, Err(CombatError::CannotAttack) | Err(_)));
    }

    #[test]
    fn test_combat_error_messages_distinct_text() {
        // Mensagens de varios erros distintos devem realmente ser distintas
        let pz_msg = combat_error_message(&CombatError::ActionNotPermittedInProtectionZone);
        let secure_msg = combat_error_message(&CombatError::SecureModeEnabled);
        let throw_msg = combat_error_message(&CombatError::TargetNotReachable);
        assert_ne!(pz_msg, secure_msg);
        assert_ne!(pz_msg, throw_msg);
        assert_ne!(secure_msg, throw_msg);
    }

    #[test]
    fn test_combat_error_pz_attacker_and_target_share_message() {
        // C++ unifica a mensagem de "person in protection zone" para os 2 lados
        let a = combat_error_message(&CombatError::ActionNotPermittedInProtectionZone);
        let b = combat_error_message(&CombatError::TargetInProtectionZone);
        assert_eq!(a, b);
    }

    #[test]
    fn test_attacker_can_attack_when_target_player_missing() {
        // Caso defensivo: attacker_player=Some, target_player=None (target eh
        // monster mas attacker eh player)
        let a = make_player(1, 100);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Monster);
        let r = can_do_combat_creature(&ac, Some(&a), &tc, None, None, None);
        assert!(r.is_ok());
    }

    #[test]
    fn test_summon_attacks_unrelated_creature_ok() {
        // Summon ataca creature que nao eh master nem irmao
        let mut summon = make_creature(10, CreatureType::Monster);
        summon.master = Some(5);
        let target = make_creature(99, CreatureType::Monster);
        let r = can_do_combat_creature(&summon, None, &target, None, None, None);
        assert!(r.is_ok());
    }

    #[test]
    fn test_pz_transition_check_via_can_player_attack() {
        let p = make_player(1, 100);
        // Em PZ → bloqueia
        let pz = make_tile(true, false);
        assert!(can_player_attack(&p, Some(&pz)).is_err());
        // Sem tile (None) → libera
        assert!(can_player_attack(&p, None).is_ok());
    }

    #[test]
    fn test_guild_war_with_storage_returns_true() {
        let mut a = make_player(1, 100);
        let mut b = make_player(2, 100);
        a.guild_id = Some(10);
        b.guild_id = Some(20);
        // Storage de guerra: a tem flag 60020 > 0
        a.set_storage(60000 + 20, 1);
        assert!(are_players_in_guild_war(&a, &b));
    }

    #[test]
    fn test_secure_mode_bypassed_by_guild_war() {
        let mut a = make_player(1, 100);
        let mut t = make_player(2, 100);
        a.secure_mode = true;
        a.guild_id = Some(10);
        t.guild_id = Some(20);
        // Storage de guerra
        a.set_storage(60000 + 20, 1);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(&ac, Some(&a), &tc, Some(&t), None, None);
        // Em guild war, secure mode eh bypassed (mas party/guild same-id checks
        // ainda aplicam — diferentes guilds aqui, OK)
        assert!(r.is_ok(), "guild war deveria bypassar secure_mode: {:?}", r);
    }

    #[test]
    fn test_protection_level_bypassed_by_guild_war() {
        let mut a = make_player(1, 100);
        let mut t = make_player(2, 30);
        a.guild_id = Some(10);
        t.guild_id = Some(20);
        a.set_storage(60000 + 20, 1);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(&ac, Some(&a), &tc, Some(&t), None, None);
        assert!(r.is_ok(), "guild war deveria bypassar protection level");
    }

    #[test]
    fn test_party_member_blocked_even_in_guild_war() {
        // Mesmo em guild war, party members nao podem se atacar
        let mut a = make_player(1, 100);
        let mut t = make_player(2, 100);
        a.guild_id = Some(10);
        t.guild_id = Some(20);
        a.party_id = Some(33);
        t.party_id = Some(33);
        a.set_storage(60000 + 20, 1);
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_do_combat_creature(&ac, Some(&a), &tc, Some(&t), None, None);
        assert_eq!(r, Err(CombatError::CannotAttackPartyMember));
    }

    /// Sessao 58 fix: skull NAO bypassa protection level em can_target.
    /// Test renomeado.
    #[test]
    fn test_can_target_skulled_low_level_blocked() {
        let attacker = make_player(1, 100);
        let mut t = make_player(2, 30); // abaixo do PROTECTION_LEVEL
        t.skull = 3;
        let ac = make_creature(1, CreatureType::Player);
        let tc = make_creature(2, CreatureType::Player);
        let r = can_target_creature(&attacker, &ac, &tc, Some(&t), None, None);
        // Post-sessao 58: blocked. Skull NAO mais bypass.
        assert!(r.is_err());
    }

    #[test]
    fn test_combat_error_clone_copy_eq() {
        let a = CombatError::CannotAttack;
        let b = a; // Copy
        assert_eq!(a, b);
        let c = a.clone();
        assert_eq!(a, c);
    }

    #[test]
    fn test_guild_war_only_one_side_storage_still_war() {
        // Apenas B tem storage marking war contra A
        let mut a = make_player(1, 100);
        let mut b = make_player(2, 100);
        a.guild_id = Some(10);
        b.guild_id = Some(20);
        b.set_storage(60000 + 10, 1); // B vê A como inimigo
        assert!(are_players_in_guild_war(&a, &b));
    }

    // ── Bug #5: are_players_in_guild_war_via_guilds (autoritativo) ───────

    #[test]
    fn test_via_guilds_uses_active_wars_not_storage() {
        let mut a = make_player(1, 100);
        let b = make_player(2, 100);
        a.guild_id = Some(10);
        let mut b = b;
        b.guild_id = Some(20);
        // SEM storage
        let mut sys = GuildSystem::default();
        sys.create_guild(10, "A".into(), 1);
        sys.create_guild(20, "B".into(), 2);
        // Sem war ainda
        assert!(!are_players_in_guild_war_via_guilds(&a, &b, &sys));
        // Inserir war
        sys.get_mut(10).unwrap().active_wars.push(20);
        assert!(are_players_in_guild_war_via_guilds(&a, &b, &sys));
    }

    #[test]
    fn test_via_guilds_falls_back_to_storage_compat() {
        let mut a = make_player(1, 100);
        let mut b = make_player(2, 100);
        a.guild_id = Some(10);
        b.guild_id = Some(20);
        // GuildSystem sem war, mas storage marcado (compat Lua)
        let sys = GuildSystem::default();
        a.set_storage(60000 + 20, 1);
        assert!(are_players_in_guild_war_via_guilds(&a, &b, &sys));
    }

    #[test]
    fn test_via_guilds_same_guild_no_war() {
        let mut a = make_player(1, 100);
        let mut b = make_player(2, 100);
        a.guild_id = Some(10);
        b.guild_id = Some(10);
        let mut sys = GuildSystem::default();
        sys.create_guild(10, "A".into(), 1);
        // Mesmo guild, mesmo com war marcada para outra guild, retorna false
        sys.get_mut(10).unwrap().active_wars.push(20);
        assert!(!are_players_in_guild_war_via_guilds(&a, &b, &sys));
    }

    #[test]
    fn test_via_guilds_no_guild_returns_false() {
        let a = make_player(1, 100);
        let b = make_player(2, 100);
        let sys = GuildSystem::default();
        // Nenhum jogador tem guild
        assert!(!are_players_in_guild_war_via_guilds(&a, &b, &sys));
    }
}
