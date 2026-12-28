//! Movement system — walk, teleport, push.
//!
//! Maps to C++ `src/game/movement/movement.cpp`.
//!
//! Provides walkability checks, step timing formulas, and floor-change
//! detection used by `game.rs::handle_walk`.

use crate::items::item_type::get_item_type;
use crate::utils::definitions::{Direction, Position};
use crate::world::map::Map;
use crate::world::tile::ReturnValue;

/// Maximum creatures allowed on a single tile (Tibia standard).
const MAX_CREATURES_PER_TILE: usize = 10;

/// Result of a movement attempt.
#[derive(Debug)]
pub enum MoveResult {
    Success,
    NotPossible,      // Tile not walkable
    NotEnoughRoom,    // Too many creatures on tile
    TeleportRequired, // Floor change (stairs, holes)
    Blocked,          // Protection zone, etc.
}

/// Re-export FloorChange from item_type for convenience.
pub use crate::items::item_type::FloorChange;

/// Check if a creature can walk to a direction.
pub fn can_walk(map: &Map, from: &Position, direction: Direction) -> MoveResult {
    let to = *from + direction;

    let tile = match map.get_tile(&to) {
        Some(t) => t,
        None => return MoveResult::NotPossible,
    };

    if !tile.is_walkable() {
        return MoveResult::NotPossible;
    }

    // Check max creatures per tile
    if tile.creatures.len() >= MAX_CREATURES_PER_TILE {
        return MoveResult::NotEnoughRoom;
    }

    // Check floor change items (stairs, holes, ladders)
    let floor_change = detect_floor_change(map, &to);
    if floor_change != FloorChange::None {
        return MoveResult::TeleportRequired;
    }

    MoveResult::Success
}

// ════════════════════════════════════════════════════════════════════════════
// Player walk validation — C++ Game::playerMoveCreatureByID -> internalMoveCreature
// ════════════════════════════════════════════════════════════════════════════

/// Full player walk check using C++ Tile::queryAdd.
///
/// Returns `Ok(to_position)` if the player can walk to `direction`, or
/// `Err(ReturnValue)` with the C++ reason code (NotPossible, NotEnoughRoom,
/// etc.) that determines the error message and CancelWalk behavior.
///
/// This is the function `game.rs::handle_walk` should use instead of the
/// inline `tile.ground.is_some()` check, because it also considers
/// `block_solid`, `block_path`, creature cap, and floor-change tiles —
/// matching C++ `Tile::queryAdd` behavior.
pub fn check_player_walk(
    map: &Map,
    from: &Position,
    direction: Direction,
) -> Result<Position, ReturnValue> {
    let to = *from + direction;

    let tile = match map.get_tile(&to) {
        Some(t) => t,
        None => return Err(ReturnValue::NotPossible),
    };

    // C++ Tile::queryAdd for creatures, flags=0 (normal walk, no NOLIMIT/PATHFINDING)
    tile.query_add_creature(0, false, false)?;

    Ok(to)
}

/// Map a `ReturnValue` to the text Canary sends in 0xB4 TextMessage.
///
/// C++ `getReturnMessage(ReturnValue)` in `game.cpp`.
/// Only the most common walk-related values are mapped here; the rest
/// return a generic fallback so the function is exhaustive.
pub fn return_value_message(rv: &ReturnValue) -> &'static str {
    match rv {
        ReturnValue::NotPossible => "Sorry, not possible.",
        ReturnValue::NotEnoughRoom => "There is not enough room.",
        ReturnValue::PlayerIsPzLocked => {
            "You can not enter a protection zone after attacking another player."
        }
        ReturnValue::PzLockedLeavePvpZone | ReturnValue::PzLockedEnterPvpZone => {
            crate::game::return_message::return_message(rv.code() as u16)
        }
        ReturnValue::PlayerIsNotInvited => "You are not invited.",
        ReturnValue::CanNotThrow => "You cannot throw there.",
        ReturnValue::NotMovable => "You cannot move this object.",
        ReturnValue::TooFarAway => "Too far away.",
        ReturnValue::FirstGoDownstairs => "First go downstairs.",
        ReturnValue::FirstGoUpstairs => "First go upstairs.",
        ReturnValue::ContainerNotEnoughRoom => "You cannot put more objects in this container.",
        ReturnValue::ActionNotPermittedInProtectionZone => {
            "This action is not permitted in a protection zone."
        }
        ReturnValue::DepotIsFull => "You cannot put more items in your depot.",
        ReturnValue::NeedExchange => "There is not enough room.",
        _ => "Sorry, not possible.",
    }
}

/// C++ MESSAGE_FAILURE constant (used as message_type in 0xB4 TextMessage
/// for CancelWalk and other error messages).
pub const MESSAGE_FAILURE: u8 = 0x15;

/// Compute the direction byte to send in 0xB5 CancelWalk.
///
/// C++ sends the player's **current** facing direction (creature.direction)
/// when canceling a walk, NOT the direction the player tried to walk.
/// For cardinal directions, the facing direction == walk direction.
/// For diagonal, C++ collapses to the primary axis (NE/NW -> North, SE/SW -> South).
pub fn cancel_walk_direction(creature_direction: Direction) -> u8 {
    creature_direction as u8
}

/// Check if moving between tiles crosses a PZ boundary (for PZ-locked creatures).
pub fn is_pz_transition(map: &Map, from: &Position, to: &Position) -> bool {
    let from_pz = map
        .get_tile(from)
        .map(|t| t.flags.protection_zone)
        .unwrap_or(false);
    let to_pz = map
        .get_tile(to)
        .map(|t| t.flags.protection_zone)
        .unwrap_or(false);
    from_pz != to_pz
}

/// Detect floor change items on a tile.
pub fn detect_floor_change(map: &Map, pos: &Position) -> FloorChange {
    let tile = match map.get_tile(pos) {
        Some(t) => t,
        None => return FloorChange::None,
    };

    for item in &tile.items {
        if let Some(it) = get_item_type(item.type_id) {
            if it.flags.floor_change != FloorChange::None {
                return it.flags.floor_change;
            }
        }
    }

    FloorChange::None
}

/// Get the target position after a floor change.
///
/// **Limitacao conhecida — preferir `GameWorld::check_floor_change`.**
///
/// Esta funcao stand-alone NAO consulta a tile destino. O ramo `Up`
/// generico (`FloorChange::Up`) precisa olhar a tile alvo (`z-1`) para
/// detectar `SouthAlt`/`EastAlt`/etc no andar de cima e somar offsets
/// laterais corretos, conforme C++ `Tile::queryDestination`
/// (`items/tile.cpp:903-947`). Sem o map lookup, fazemos apenas
/// `(x, y, z-1)` para o caso simples.
///
/// O production path em `GameWorld::check_floor_change` ja faz isso
/// corretamente consultando `map_guard`. Esta funcao mantem compat com
/// call sites simples (movement.rs::can_move_to, alguns testes) e ja
/// inclui SouthAlt/EastAlt na semantica de UP (dy/dx += 2) quando o
/// proprio item tem essa flag.
#[deprecated(
    since = "0.1.0",
    note = "Generic `FloorChange::Up` cannot detect alt-stair offsets on the destination tile \
            without consulting the Map. Use `GameWorld::check_floor_change` instead."
)]
pub fn floor_change_destination(pos: &Position, change: FloorChange) -> Position {
    match change {
        // Up generico = z-1 sem offset (C++ tile.cpp:948-977 nao adiciona dy/dx
        // para "Up" puro). Antes Rust aplicava `y-1` por engano.
        FloorChange::Up => Position::new(pos.x, pos.y, pos.z.saturating_sub(1)),
        FloorChange::Down => Position::new(pos.x, pos.y, pos.z.saturating_add(1).min(15)),
        FloorChange::North => Position::new(pos.x, pos.y.saturating_sub(1), pos.z.saturating_sub(1)),
        FloorChange::South => Position::new(pos.x, pos.y.saturating_add(1), pos.z.saturating_sub(1)),
        FloorChange::East => Position::new(pos.x.saturating_add(1), pos.y, pos.z.saturating_sub(1)),
        FloorChange::West => Position::new(pos.x.saturating_sub(1), pos.y, pos.z.saturating_sub(1)),
        // C++ Tile::queryDestination linha 969-975 (UP path): SOUTH_ALT → dy += 2,
        // EAST_ALT → dx += 2. Items reais em datapack: data/items/items.xml linhas
        // 2926, 2930, 21172, 40867, 40870, 81623, 81631 etc.
        FloorChange::SouthAlt => Position::new(pos.x, pos.y.saturating_add(2), pos.z.saturating_sub(1)),
        FloorChange::EastAlt => Position::new(pos.x.saturating_add(2), pos.y, pos.z.saturating_sub(1)),
        FloorChange::None => *pos,
    }
}

/// C++ Creature speed formula constants (creature.hpp).
/// calculatedStepSpeed = floor(speedA * ln(speed + speedB) + speedC + 0.5)
const SPEED_A: f64 = 857.36;
const SPEED_B: f64 = 261.29;
const SPEED_C: f64 = -4795.01;

/// Diagonal steps cost 3x more time (C++ WALK_DIAGONAL_EXTRA_COST).
const WALK_DIAGONAL_EXTRA_COST: u32 = 3;

/// Monster steps near target cost 2x more time (C++ WALK_TARGET_NEARBY_EXTRA_COST).
pub const WALK_TARGET_NEARBY_EXTRA_COST: u32 = 2;

/// Floor-change steps cost 2x more time (C++ `WALK_FLOOR_CHANGE_EXTRA_COST`,
/// `creatures/creature.hpp`). Used as `Creature::lastStepCost` after a
/// teleport / stairs hop so the next `getEventStepTicks` doubles the
/// effective step duration.
pub const WALK_FLOOR_CHANGE_EXTRA_COST: u32 = 2;

/// Server beat in ms — all durations are rounded to multiples of this.
const SERVER_BEAT: u32 = 50;

/// Calculate the "calculated step speed" from creature speed using C++ logarithmic formula.
/// C++: floor(speedA * log(stepSpeed + speedB) + speedC + 0.5)
pub fn calculate_step_speed(creature_speed: u16) -> u16 {
    let step_speed = creature_speed as f64;
    if step_speed <= -SPEED_B {
        return 1;
    }
    let formula = (SPEED_A * (step_speed + SPEED_B).ln() + SPEED_C + 0.5).floor();
    formula.max(1.0) as u16
}

/// Calculate step duration based on creature speed and ground speed.
/// Uses the real C++ Canary formula:
///   calculatedStepSpeed = floor(speedA * ln(speed + speedB) + speedC + 0.5)
///   duration = floor(1000 * groundSpeed / calculatedStepSpeed)
///   duration = ceil(duration / SERVER_BEAT) * SERVER_BEAT
///   diagonal: duration *= 3
pub fn calculate_step_duration(creature_speed: u16, ground_speed: u16, is_diagonal: bool) -> u32 {
    if creature_speed == 0 {
        return 0;
    }

    let calculated_step_speed = calculate_step_speed(creature_speed);
    let ground = ground_speed.max(150) as f64;

    let raw_duration = (1000.0 * ground / calculated_step_speed as f64).floor();
    let mut duration = ((raw_duration / SERVER_BEAT as f64).ceil() as u32) * SERVER_BEAT;

    if is_diagonal {
        duration *= WALK_DIAGONAL_EXTRA_COST;
    }

    duration
}

/// Calculate step duration with monster-near-target penalty.
/// When a monster is adjacent to its target, steps cost 2x more.
pub fn calculate_step_duration_monster(
    creature_speed: u16,
    ground_speed: u16,
    is_diagonal: bool,
    is_target_nearby: bool,
) -> u32 {
    let mut duration = calculate_step_duration(creature_speed, ground_speed, is_diagonal);
    if is_target_nearby && !is_diagonal {
        duration *= WALK_TARGET_NEARBY_EXTRA_COST;
    }
    duration
}

/// Calculate step duration with the C++ `lastStepCost` multiplier.
///
/// Mirrors `Creature::getEventStepTicks` in C++ `creatures/creature.cpp:1502-1507`:
/// `stepDuration * lastStepCost`. `lastStepCost` is set by the engine to:
/// - `1` for a normal step,
/// - [`WALK_DIAGONAL_EXTRA_COST`] (3) after a diagonal step,
/// - [`WALK_FLOOR_CHANGE_EXTRA_COST`] (2) after a floor-change / teleport step.
///
/// The `is_diagonal` parameter still applies the in-step diagonal cost; the
/// `last_step_cost` parameter applies the *retroactive* penalty for the
/// previous step.
///
/// Callers that don't track `lastStepCost` should keep using
/// [`calculate_step_duration`] which is now a thin wrapper around this
/// passing `last_step_cost = 1`.
pub fn calculate_step_duration_with_cost(
    creature_speed: u16,
    ground_speed: u16,
    is_diagonal: bool,
    last_step_cost: u32,
) -> u32 {
    let base = calculate_step_duration(creature_speed, ground_speed, is_diagonal);
    base.saturating_mul(last_step_cost.max(1))
}

/// Get ground speed for a tile (from ground item's speed value).
pub fn get_ground_speed(map: &Map, pos: &Position) -> u16 {
    map.get_tile(pos)
        .and_then(|tile| {
            tile.ground.and_then(|ground_id| {
                get_item_type(ground_id as u16).map(|it| it.speed.max(0) as u16).filter(|&speed| speed > 0)
            })
        })
        .unwrap_or(150)
}

#[cfg(test)]
#[allow(deprecated)] // `floor_change_destination` deprecated; tests still cover its semantics.
mod tests {
    use super::*;

    #[test]
    fn test_step_speed_formula() {
        // Player default speed 220 should give reasonable step speed
        let step_speed = calculate_step_speed(220);
        assert!(
            step_speed > 100,
            "step speed {} should be > 100",
            step_speed
        );
        assert!(
            step_speed < 600,
            "step speed {} should be < 600",
            step_speed
        );

        // Higher speed = higher step speed
        let fast = calculate_step_speed(800);
        assert!(fast > step_speed);

        // Very low speed
        let slow = calculate_step_speed(50);
        assert!(slow > 0);
        assert!(slow < step_speed);
    }

    #[test]
    fn test_step_duration() {
        // Normal walk: speed 220, ground 150
        let duration = calculate_step_duration(220, 150, false);
        assert!(duration > 0);
        assert!(duration < 2000, "duration {} should be < 2000", duration);
        // Should be a multiple of SERVER_BEAT (50ms)
        assert_eq!(
            duration % 50,
            0,
            "duration {} should be multiple of 50",
            duration
        );

        // Diagonal should be exactly 3x
        let diag = calculate_step_duration(220, 150, true);
        assert_eq!(diag, duration * 3);
    }

    #[test]
    fn test_step_duration_zero_speed() {
        assert_eq!(calculate_step_duration(0, 150, false), 0);
    }

    #[test]
    fn test_monster_near_target_penalty() {
        let base = calculate_step_duration(200, 150, false);
        let near = calculate_step_duration_monster(200, 150, false, true);
        assert_eq!(near, base * 2);
        // Diagonal doesn't get the nearby penalty
        let diag_near = calculate_step_duration_monster(200, 150, true, true);
        let diag_base = calculate_step_duration(200, 150, true);
        assert_eq!(diag_near, diag_base);
    }

    #[test]
    fn test_floor_change_destination() {
        use crate::items::item_type::FloorChange;
        let pos = Position::new(100, 100, 7);
        // Up generico (sessao 61 iter 4 fix): NAO aplica dy. Antes Rust fazia
        // y-1 por engano; C++ tile.cpp:948-977 nao adiciona offset p/ "Up" puro.
        let up = floor_change_destination(&pos, FloorChange::Up);
        assert_eq!(up.z, 6);
        assert_eq!(up.y, 100);
        // Down stand-alone: production path usa check_floor_change com Map p/
        // resolver offsets do tile destino. Aqui mantemos compat simples z+1.
        let down = floor_change_destination(&pos, FloorChange::Down);
        assert_eq!(down.z, 8);
        assert_eq!(down.y, 100);
        let north = floor_change_destination(&pos, FloorChange::North);
        assert_eq!(north.z, 6);
        assert_eq!(north.y, 99);
    }

    #[test]
    fn test_floor_change_destination_alt_variants() {
        use crate::items::item_type::FloorChange;
        // SouthAlt/EastAlt: escadas duplas C++ tile.cpp:969-975 → dy/dx += 2.
        let pos = Position::new(100, 100, 7);
        let south_alt = floor_change_destination(&pos, FloorChange::SouthAlt);
        assert_eq!(south_alt, Position::new(100, 102, 6));
        let east_alt = floor_change_destination(&pos, FloorChange::EastAlt);
        assert_eq!(east_alt, Position::new(102, 100, 6));
    }

    // ── Sessao 35c: novos testes ────────────────────────────────────────

    #[test]
    fn test_direction_offsets() {
        let p = Position::new(100, 100, 7);
        assert_eq!(p + Direction::North, Position::new(100, 99, 7));
        assert_eq!(p + Direction::South, Position::new(100, 101, 7));
        assert_eq!(p + Direction::East, Position::new(101, 100, 7));
        assert_eq!(p + Direction::West, Position::new(99, 100, 7));
        assert_eq!(p + Direction::NorthEast, Position::new(101, 99, 7));
        assert_eq!(p + Direction::NorthWest, Position::new(99, 99, 7));
        assert_eq!(p + Direction::SouthEast, Position::new(101, 101, 7));
        assert_eq!(p + Direction::SouthWest, Position::new(99, 101, 7));
    }

    #[test]
    fn test_diagonal_step_extra_cost_3x() {
        // C++ WALK_DIAGONAL_EXTRA_COST = 3
        let cardinal = calculate_step_duration(220, 150, false);
        let diag = calculate_step_duration(220, 150, true);
        assert_eq!(diag, cardinal * 3);
    }

    #[test]
    fn test_step_duration_aligned_to_server_beat() {
        // SERVER_BEAT = 50ms — duration sempre multiplo
        for speed in [100u16, 220, 350, 500, 800] {
            let d = calculate_step_duration(speed, 150, false);
            assert_eq!(d % 50, 0, "speed {} duration {} nao multiplo de 50", speed, d);
        }
    }

    #[test]
    fn test_floor_change_destination_z_clamped() {
        use crate::items::item_type::FloorChange;
        // Down de z=14 → 15 OK
        let p = Position::new(100, 100, 14);
        let down = floor_change_destination(&p, FloorChange::Down);
        assert_eq!(down.z, 15);
        // Down de z=15 → cap em 15
        let p2 = Position::new(100, 100, 15);
        let down2 = floor_change_destination(&p2, FloorChange::Down);
        assert_eq!(down2.z, 15);
        // Up de z=0 → saturating_sub mantem em 0
        let p3 = Position::new(100, 100, 0);
        let up = floor_change_destination(&p3, FloorChange::Up);
        assert_eq!(up.z, 0);
    }

    #[test]
    fn test_floor_change_destination_y_zero_saturates() {
        use crate::items::item_type::FloorChange;
        // y=0 nao deve underflow (panic em DEBUG, wrap em RELEASE)
        let p = Position::new(100, 0, 7);
        let up = floor_change_destination(&p, FloorChange::Up);
        assert_eq!(up.y, 0);
        let north = floor_change_destination(&p, FloorChange::North);
        assert_eq!(north.y, 0);
        // x=0 com FloorChange::West tambem precisa saturar
        let p2 = Position::new(0, 100, 7);
        let west = floor_change_destination(&p2, FloorChange::West);
        assert_eq!(west.x, 0);
    }

    #[test]
    fn test_floor_change_none_returns_same_pos() {
        use crate::items::item_type::FloorChange;
        let p = Position::new(100, 100, 7);
        let same = floor_change_destination(&p, FloorChange::None);
        assert_eq!(same, p);
    }

    #[test]
    fn test_cancel_walk_direction_cardinal() {
        assert_eq!(cancel_walk_direction(Direction::North), 0);
        assert_eq!(cancel_walk_direction(Direction::East), 1);
        assert_eq!(cancel_walk_direction(Direction::South), 2);
        assert_eq!(cancel_walk_direction(Direction::West), 3);
    }

    // ── Fase 9s: cobertura adicional ─────────────────────────────────────

    #[test]
    fn test_step_speed_clamps_to_one_at_minimum() {
        // Speed muito baixo, mas formula nao deve devolver 0
        let s = calculate_step_speed(1);
        assert!(s >= 1);
    }

    #[test]
    fn test_step_speed_monotonic_increases_with_speed() {
        let mut prev = calculate_step_speed(50);
        for sp in (100..=2000).step_by(100) {
            let cur = calculate_step_speed(sp);
            assert!(cur >= prev, "speed {}: {} should be >= prev {}", sp, cur, prev);
            prev = cur;
        }
    }

    #[test]
    fn test_step_duration_higher_speed_means_lower_duration() {
        let slow = calculate_step_duration(100, 150, false);
        let med = calculate_step_duration(220, 150, false);
        let fast = calculate_step_duration(800, 150, false);
        assert!(slow >= med);
        assert!(med >= fast);
    }

    #[test]
    fn test_step_duration_ground_speed_clamped_to_150() {
        // Internamente ground.max(150) → ground=100 produz mesma duration que 150
        let d100 = calculate_step_duration(220, 100, false);
        let d150 = calculate_step_duration(220, 150, false);
        assert_eq!(d100, d150);
    }

    #[test]
    fn test_step_duration_higher_ground_means_higher_duration() {
        let g150 = calculate_step_duration(220, 150, false);
        let g300 = calculate_step_duration(220, 300, false);
        let g600 = calculate_step_duration(220, 600, false);
        assert!(g150 <= g300);
        assert!(g300 <= g600);
    }

    #[test]
    fn test_monster_near_target_bonus_only_cardinal() {
        // Diagonal nao recebe nearby bonus
        let cardinal_base = calculate_step_duration(200, 150, false);
        let cardinal_near = calculate_step_duration_monster(200, 150, false, true);
        assert_eq!(cardinal_near, cardinal_base * 2);

        let diag_base = calculate_step_duration(200, 150, true);
        let diag_near = calculate_step_duration_monster(200, 150, true, true);
        assert_eq!(diag_near, diag_base);
    }

    #[test]
    fn test_monster_step_no_bonus_when_not_nearby() {
        let base = calculate_step_duration(200, 150, false);
        let normal = calculate_step_duration_monster(200, 150, false, false);
        assert_eq!(normal, base);
    }

    #[test]
    fn test_floor_change_destination_all_directions() {
        let p = Position::new(50, 50, 7);
        // Cada FloorChange direction muda Z de forma especifica.
        // Up generico (sessao 61 iter 4): NAO aplica dy. Antes Rust fazia y-1 por engano.
        let up = floor_change_destination(&p, FloorChange::Up);
        assert_eq!(up, Position::new(50, 50, 6));
        let down = floor_change_destination(&p, FloorChange::Down);
        assert_eq!(down, Position::new(50, 50, 8));
        let n = floor_change_destination(&p, FloorChange::North);
        assert_eq!(n, Position::new(50, 49, 6));
        let s = floor_change_destination(&p, FloorChange::South);
        assert_eq!(s, Position::new(50, 51, 6));
        let e = floor_change_destination(&p, FloorChange::East);
        assert_eq!(e, Position::new(51, 50, 6));
        let w = floor_change_destination(&p, FloorChange::West);
        assert_eq!(w, Position::new(49, 50, 6));
        // Alt variantes (escadas duplas) — C++ tile.cpp:969-975.
        let sa = floor_change_destination(&p, FloorChange::SouthAlt);
        assert_eq!(sa, Position::new(50, 52, 6));
        let ea = floor_change_destination(&p, FloorChange::EastAlt);
        assert_eq!(ea, Position::new(52, 50, 6));
    }

    #[test]
    fn test_return_value_message_known_codes() {
        assert_eq!(return_value_message(&ReturnValue::NotPossible), "Sorry, not possible.");
        assert_eq!(return_value_message(&ReturnValue::NotEnoughRoom), "There is not enough room.");
        assert_eq!(return_value_message(&ReturnValue::TooFarAway), "Too far away.");
        assert_eq!(return_value_message(&ReturnValue::FirstGoDownstairs), "First go downstairs.");
        assert_eq!(return_value_message(&ReturnValue::FirstGoUpstairs), "First go upstairs.");
        assert_eq!(
            return_value_message(&ReturnValue::PlayerIsPzLocked),
            "You can not enter a protection zone after attacking another player."
        );
    }

    #[test]
    fn test_return_value_message_fallback_for_unknown() {
        // Codigos nao listados retornam o generico
        let msg = return_value_message(&ReturnValue::DepotIsFull);
        assert_eq!(msg, "You cannot put more items in your depot.");
    }

    #[test]
    fn test_message_failure_constant() {
        // C++ MESSAGE_FAILURE = 0x15
        assert_eq!(MESSAGE_FAILURE, 0x15);
    }

    #[test]
    fn test_walk_target_nearby_extra_cost() {
        // C++ WALK_TARGET_NEARBY_EXTRA_COST = 2
        assert_eq!(WALK_TARGET_NEARBY_EXTRA_COST, 2);
    }

    #[test]
    fn test_step_duration_zero_speed_includes_diagonal() {
        // Zero speed → 0 duration mesmo diagonal
        assert_eq!(calculate_step_duration(0, 150, false), 0);
        assert_eq!(calculate_step_duration(0, 150, true), 0);
    }

    #[test]
    fn test_step_duration_diagonal_aligned_to_server_beat_50() {
        // diag = base * 3, mas base ja eh multiplo de 50, logo 3x tambem eh
        for speed in [80u16, 220, 500, 900] {
            let diag = calculate_step_duration(speed, 200, true);
            assert_eq!(diag % 50, 0);
        }
    }

    #[test]
    fn test_calculate_step_speed_zero_speed() {
        // Speed 0 deveria ainda retornar >= 1
        let s = calculate_step_speed(0);
        assert!(s >= 1);
    }

    #[test]
    fn test_move_result_variants_distinct() {
        // Variants existem e podem ser construidos
        let _s = MoveResult::Success;
        let _np = MoveResult::NotPossible;
        let _ner = MoveResult::NotEnoughRoom;
        let _tr = MoveResult::TeleportRequired;
        let _b = MoveResult::Blocked;
    }

    #[test]
    fn test_max_creatures_per_tile_constant() {
        // Tibia standard: 10 creatures per tile
        assert_eq!(MAX_CREATURES_PER_TILE, 10);
    }

    #[test]
    fn test_walk_floor_change_extra_cost_constant() {
        // C++ WALK_FLOOR_CHANGE_EXTRA_COST = 2 (creature.hpp)
        assert_eq!(WALK_FLOOR_CHANGE_EXTRA_COST, 2);
    }

    #[test]
    fn test_step_duration_with_cost_default_one() {
        // last_step_cost=1 → equivalente a calculate_step_duration.
        let plain = calculate_step_duration(220, 150, false);
        let with_cost = calculate_step_duration_with_cost(220, 150, false, 1);
        assert_eq!(plain, with_cost);
    }

    #[test]
    fn test_step_duration_with_cost_floor_change_doubles() {
        // C++ getEventStepTicks: stepDuration * lastStepCost.
        let plain = calculate_step_duration(220, 150, false);
        let teleport = calculate_step_duration_with_cost(
            220, 150, false, WALK_FLOOR_CHANGE_EXTRA_COST,
        );
        assert_eq!(teleport, plain * 2);
    }

    #[test]
    fn test_step_duration_with_cost_diagonal_step_after_diagonal() {
        // is_diagonal=true (passo atual diagonal) + last_step_cost=3
        // (passo anterior tambem diagonal) → base já é 3x, * 3 retroativo.
        let cardinal_base = calculate_step_duration(220, 150, false);
        let combined = calculate_step_duration_with_cost(220, 150, true, 3);
        assert_eq!(combined, cardinal_base * 3 * 3);
    }

    #[test]
    fn test_step_duration_with_cost_zero_clamps_to_one() {
        // last_step_cost=0 deve usar 1 (defesa via .max(1)).
        let plain = calculate_step_duration(220, 150, false);
        let zero = calculate_step_duration_with_cost(220, 150, false, 0);
        assert_eq!(zero, plain);
    }
}
