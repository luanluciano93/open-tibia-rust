//! Combat system.
//!
//! Damage calculation, area combat, conditions (54+ types),
//! spells (instant + rune), and damage formulas.
//! Maps to C++ `src/creatures/combat/`.

use crate::enums::combat::{CombatType, ConditionType};
use crate::game::condition_system::Condition as RuntimeCondition;
use crate::utils::definitions::{CreatureId, Position};
use std::sync::{Mutex, OnceLock};

pub mod combat;
pub mod condition;

pub use combat::{CombatArea, CombatDamage, DamageFormula};
pub use condition::Condition;

/// Damage event produced by the combat system and drained by protocol/game loop code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDamage {
    pub attacker_id: CreatureId,
    pub target_id: CreatureId,
    pub amount: i32,
    pub damage_type: CombatType,
    pub tick: u64,
}

/// Hit decided by a Lua combat, waiting for `process_script_damage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptDamage {
    pub attacker_id: CreatureId,
    pub target_id: CreatureId,
    pub amount: i32,
    pub damage_type: CombatType,
    pub origin: crate::enums::combat::CombatOrigin,
    pub blocked_by_armor: bool,
}

thread_local! {
    /// Lua only runs on the game thread, so the queue belongs to it.
    static SCRIPT_DAMAGE: std::cell::RefCell<Vec<ScriptDamage>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub fn queue_script_damage(hit: ScriptDamage) {
    SCRIPT_DAMAGE.with(|queue| queue.borrow_mut().push(hit));
}

pub fn take_script_damage() -> Vec<ScriptDamage> {
    SCRIPT_DAMAGE.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

/// Death event produced when a creature reaches zero HP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDeath {
    pub creature_id: CreatureId,
    pub killer_id: CreatureId,
    pub position: Position,
    pub tick: u64,
}

/// Monster respawn event queued when a spawn should return later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRespawn {
    pub monster_type_name: String,
    pub position: Position,
    pub respawn_at_tick: u64,
}

/// Condition tick event produced by `condition_system`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionTick {
    pub creature_id: CreatureId,
    pub condition_type: ConditionType,
    pub damage_or_heal: i32,
    pub effect: Option<u16>,
}

/// Result returned by `spell_registry::execute_spell`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellResult {
    pub damage_amount: i32,
    pub damage_type: CombatType,
    pub affected_positions: Vec<Position>,
    pub visual_effect: u16,
    pub applied_condition: Option<RuntimeCondition>,
}

static PENDING_DAMAGE_QUEUE: OnceLock<Mutex<Vec<PendingDamage>>> = OnceLock::new();
static PENDING_DEATH_QUEUE: OnceLock<Mutex<Vec<PendingDeath>>> = OnceLock::new();
static PENDING_RESPAWN_QUEUE: OnceLock<Mutex<Vec<PendingRespawn>>> = OnceLock::new();
static CONDITION_TICK_QUEUE: OnceLock<Mutex<Vec<ConditionTick>>> = OnceLock::new();

#[cfg(test)]
static TEST_EVENT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn pending_damage_queue() -> &'static Mutex<Vec<PendingDamage>> {
    PENDING_DAMAGE_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

fn pending_death_queue() -> &'static Mutex<Vec<PendingDeath>> {
    PENDING_DEATH_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

fn pending_respawn_queue() -> &'static Mutex<Vec<PendingRespawn>> {
    PENDING_RESPAWN_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

fn condition_tick_queue() -> &'static Mutex<Vec<ConditionTick>> {
    CONDITION_TICK_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Queue a damage event for later flushing by protocol code.
pub fn push_pending_damage(event: PendingDamage) {
    pending_damage_queue().lock().unwrap().push(event);
}

/// Queue a death event for later flushing by protocol code.
pub fn push_pending_death(event: PendingDeath) {
    pending_death_queue().lock().unwrap().push(event);
}

/// Queue a respawn event for later flushing by protocol code.
pub fn push_pending_respawn(event: PendingRespawn) {
    pending_respawn_queue().lock().unwrap().push(event);
}

/// Queue a condition tick event for later flushing by protocol code.
pub fn push_condition_tick(event: ConditionTick) {
    condition_tick_queue().lock().unwrap().push(event);
}

/// Drain all pending damage events in FIFO order.
pub fn drain_pending_damage() -> Vec<PendingDamage> {
    let mut queue = pending_damage_queue().lock().unwrap();
    queue.drain(..).collect()
}

/// Drain all pending death events in FIFO order.
pub fn drain_pending_death() -> Vec<PendingDeath> {
    let mut queue = pending_death_queue().lock().unwrap();
    queue.drain(..).collect()
}

/// Drain all pending respawn events in FIFO order.
pub fn drain_pending_respawn() -> Vec<PendingRespawn> {
    let mut queue = pending_respawn_queue().lock().unwrap();
    queue.drain(..).collect()
}

/// Drain all pending condition tick events in FIFO order.
pub fn drain_condition_ticks() -> Vec<ConditionTick> {
    let mut queue = condition_tick_queue().lock().unwrap();
    queue.drain(..).collect()
}

/// Clear all queued combat events.
pub fn clear_pending_events() {
    drain_pending_damage();
    drain_pending_death();
    drain_pending_respawn();
    drain_condition_ticks();
}

#[cfg(test)]
pub(crate) fn acquire_test_event_lock() -> std::sync::MutexGuard<'static, ()> {
    // Resilient to poison: if a previous test panicked while holding the lock,
    // subsequent tests would otherwise cascade into PoisonError. We recover by
    // taking the inner guard — the global queues are still safe to use because
    // each test calls clear_pending_events() at the start.
    match TEST_EVENT_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
    {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pending_damage_struct_roundtrip() {
        let event = PendingDamage {
            attacker_id: 10,
            target_id: 11,
            amount: 42,
            damage_type: CombatType::PhysicalDamage,
            tick: 99,
        };

        assert_eq!(event.attacker_id, 10);
        assert_eq!(event.target_id, 11);
        assert_eq!(event.amount, 42);
        assert_eq!(event.damage_type, CombatType::PhysicalDamage);
        assert_eq!(event.tick, 99);
    }

    #[test]
    fn test_spell_result_struct_roundtrip() {
        let result = SpellResult {
            damage_amount: -55,
            damage_type: CombatType::Healing,
            affected_positions: vec![Position::new(100, 100, 7)],
            visual_effect: 2,
            applied_condition: None,
        };

        assert_eq!(result.damage_amount, -55);
        assert_eq!(result.damage_type, CombatType::Healing);
        assert_eq!(result.affected_positions.len(), 1);
        assert_eq!(result.visual_effect, 2);
        assert!(result.applied_condition.is_none());
    }
}
