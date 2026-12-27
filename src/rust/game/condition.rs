//! Legacy persistence shim for `take_persisted_conditions`.
//!
//! Sessao 61 cleanup: this file used to host a duplicated condition system
//! (`Condition`, `ConditionType`, `ConditionSystem`, `PERSISTED_CONDITIONS`)
//! that paralleled `condition_system.rs`. The legacy `ConditionSystem` was
//! never instantiated outside its own tests, so the global `DashMap` used by
//! `take_persisted_conditions` was always empty. The active condition pipeline
//! lives entirely in `condition_system.rs` (via `Creature::conditions`).
//!
//! What remains here is a minimal shim so that the player-save call site in
//! `server/protocol/game_loop.rs` keeps building. The function returns an
//! empty `Vec` because no caller pushes into the legacy DashMap any more —
//! conditions are now serialized directly from `Creature::conditions` (see
//! `condition_system::Condition::serialize_list`) when needed.

use crate::utils::definitions::CreatureId;

/// Backwards-compatible struct preserved for the `game_loop.rs` save path.
/// New code should use `condition_system::Condition` directly.
#[derive(Debug, Clone)]
pub struct PersistedCondition {
    pub condition_type: u8,
    pub ticks_remaining: u32,
    pub tick_interval: u32,
    pub damage_per_tick: i32,
    pub ticks_until_next: u32,
}

/// No-op shim. Always returns empty — the legacy DashMap was never populated
/// in production. Conditions are now persisted from `Creature::conditions`.
pub fn take_persisted_conditions(_creature_id: CreatureId) -> Vec<PersistedCondition> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_take_persisted_conditions_returns_empty() {
        // Shim sempre retorna vazio — legado nao tem mais callers
        // que populem o DashMap. Conditions reais sao persistidas via
        // condition_system::Condition::serialize_list.
        assert!(take_persisted_conditions(1).is_empty());
        assert!(take_persisted_conditions(0xDEAD_BEEF).is_empty());
    }

    #[test]
    fn test_persisted_condition_clone() {
        let pc = PersistedCondition {
            condition_type: 2,
            ticks_remaining: 5,
            tick_interval: 4,
            damage_per_tick: 99,
            ticks_until_next: 3,
        };
        let cloned = pc.clone();
        assert_eq!(cloned.condition_type, 2);
        assert_eq!(cloned.damage_per_tick, 99);
        assert_eq!(cloned.ticks_remaining, 5);
    }
}
