//! Forge system — item fusion, transfer, dust/slivers/cores.
//!
//! Maps to C++ `src/creatures/players/components/player_forge_history.hpp`.

use crate::enums::item::ForgeAction;

// ════════════════════════════════════════════════════════════════════════
// Forge configuration constants
// ────────────────────────────────────────────────────────────────────────
// Mirrors values from `configmanager.cpp` in winter-update-2025:
//   - forgeCostOneSliver  = 20  (FORGE_COST_ONE_SLIVER)
//   - forgeSliverAmount   = 3   (FORGE_SLIVER_AMOUNT)
//   - dustToSliverCost    = forgeCostOneSliver * forgeSliverAmount = 60
//   - sliversGained       = forgeSliverAmount = 3
//   - forgeCoreCost       = 50  (FORGE_CORE_COST, slivers per core)
// See `Player::forgeResourceConversion` in player.cpp:11177.
// ════════════════════════════════════════════════════════════════════════

/// Cost in dust per single sliver (C++ FORGE_COST_ONE_SLIVER, default 20).
pub const FORGE_COST_ONE_SLIVER: u64 = 20;

/// Number of slivers granted per dust→slivers conversion
/// (C++ FORGE_SLIVER_AMOUNT, default 3).
pub const FORGE_SLIVER_AMOUNT: u64 = 3;

/// Total dust consumed per dust→slivers conversion (20 * 3 = 60).
pub const FORGE_DUST_TO_SLIVERS_COST: u64 = FORGE_COST_ONE_SLIVER * FORGE_SLIVER_AMOUNT;

/// Slivers consumed per slivers→core conversion (C++ FORGE_CORE_COST, default 50).
pub const FORGE_CORE_COST: u64 = 50;

/// Base success rate for fusion (C++ FORGE_BASE_SUCCESS_RATE, default 50%).
pub const FORGE_FUSION_BASE_SUCCESS_PCT: u8 = 50;

/// Tier penalty per tier above 1 (C++ implicit `(tier - 1) * 5`).
pub const FORGE_FUSION_TIER_PENALTY_PCT: u8 = 5;

/// Bonus to fusion success rate from spending one core
/// (C++ `forge_config.lua` / Lua callbacks adds 15 points when use_core).
pub const FORGE_FUSION_CORE_BONUS_PCT: u8 = 15;

/// Forge dust/resource tracking.
#[derive(Debug, Clone, Default)]
pub struct PlayerForge {
    pub dust: u64,
    pub dust_limit: u64,
    pub slivers: u64,
    pub cores: u64,
    pub history: Vec<ForgeHistoryEntry>,
}

/// Forge action history entry (C++ ForgeHistory).
#[derive(Debug, Clone)]
pub struct ForgeHistoryEntry {
    pub id: u32,
    pub action: ForgeAction,
    pub timestamp: u64,
    pub description: String,
    pub success: bool,
    pub tier_from: u8,
    pub tier_to: u8,
    pub dust_cost: u64,
    /// Gold cost of the operation.
    pub gold_cost: u64,
    /// Cores spent (for fusion with core).
    pub cores_cost: u64,
    /// Bonus level (C++ bonus field).
    pub bonus: u8,
    /// Whether tier was lost on failure.
    pub tier_loss: bool,
}

impl PlayerForge {
    pub fn add_dust(&mut self, amount: u64) {
        self.dust = (self.dust + amount).min(self.dust_limit);
    }

    pub fn remove_dust(&mut self, amount: u64) -> bool {
        if self.dust >= amount {
            self.dust -= amount;
            true
        } else {
            false
        }
    }

    /// Convert dust to slivers using the Canary ratio (C++
    /// `Player::forgeResourceConversion` with action `DUSTTOSLIVERS`):
    /// `FORGE_COST_ONE_SLIVER * FORGE_SLIVER_AMOUNT` dust → `FORGE_SLIVER_AMOUNT`
    /// slivers (defaults: 60 dust → 3 slivers).
    pub fn convert_dust_to_slivers(&mut self) -> bool {
        if self.dust >= FORGE_DUST_TO_SLIVERS_COST {
            self.dust -= FORGE_DUST_TO_SLIVERS_COST;
            self.slivers += FORGE_SLIVER_AMOUNT;
            true
        } else {
            false
        }
    }

    /// Convert slivers to a core using the Canary ratio (C++ `FORGE_CORE_COST`,
    /// default 50 slivers → 1 core).
    pub fn convert_slivers_to_cores(&mut self) -> bool {
        if self.slivers >= FORGE_CORE_COST {
            self.slivers -= FORGE_CORE_COST;
            self.cores += 1;
            true
        } else {
            false
        }
    }

    /// Get fusion dust cost for a given tier transition.
    /// C++ configManager FORGE_FUSION_DUST_COST (100 base) + tier scaling.
    pub fn fusion_dust_cost(target_tier: u8) -> u64 {
        match target_tier {
            1 => 100,
            2 => 100,
            3 => 150,
            4 => 200,
            5 => 250,
            6 => 300,
            7 => 350,
            8 => 400,
            9 => 450,
            10 => 500,
            _ => 100,
        }
    }

    /// Get convergence fusion dust cost (C++ FORGE_CONVERGENCE_FUSION_DUST_COST = 130).
    pub fn convergence_fusion_dust_cost(target_tier: u8) -> u64 {
        Self::fusion_dust_cost(target_tier) * 130 / 100
    }

    /// Get base success rate for fusion (C++ `FORGE_BASE_SUCCESS_RATE`, default 50).
    /// Real formula: `base - ((target_tier - 1) * tier_penalty) + core_bonus`.
    /// Constants come from `forge.rs` module-level config (C++ `forge_config.lua`).
    pub fn fusion_success_rate(target_tier: u8, use_core: bool) -> u16 {
        let base = FORGE_FUSION_BASE_SUCCESS_PCT as i32;
        let tier_penalty = (target_tier as i32 - 1) * FORGE_FUSION_TIER_PENALTY_PCT as i32;
        let core_bonus: i32 = if use_core { FORGE_FUSION_CORE_BONUS_PCT as i32 } else { 0 };
        (base - tier_penalty + core_bonus).clamp(0, 100) as u16
    }

    /// Get transfer dust cost (C++ FORGE_TRANSFER_DUST_COST = 100).
    pub fn transfer_dust_cost() -> u64 {
        100
    }

    /// Gold cost for fusion by tier (C++ itemClassification tiers convergenceFusionPrice).
    /// Approximation based on common OT server values.
    pub fn fusion_gold_cost(target_tier: u8) -> u64 {
        match target_tier {
            1 => 10_000,
            2 => 50_000,
            3 => 100_000,
            4 => 250_000,
            5 => 500_000,
            6 => 1_000_000,
            7 => 2_000_000,
            8 => 5_000_000,
            9 => 10_000_000,
            10 => 20_000_000,
            _ => 100_000,
        }
    }

    /// Gold cost for transfer (C++ convergenceTransferPrice — flat 500k).
    pub fn transfer_gold_cost() -> u64 {
        500_000
    }

    /// Attempt a fusion. Returns (success, new_tier, gold_cost).
    /// The caller must deduct gold_cost from the player's bank balance.
    pub fn attempt_fusion(
        &mut self,
        item_tier: u8,
        use_core: bool,
        convergence: bool,
    ) -> Option<(bool, u8, u64)> {
        let target_tier = item_tier + 1;
        if target_tier > 10 {
            return None;
        }

        let dust_cost = if convergence {
            Self::convergence_fusion_dust_cost(target_tier)
        } else {
            Self::fusion_dust_cost(target_tier)
        };

        if self.dust < dust_cost {
            return None;
        }

        if use_core && self.cores == 0 {
            return None;
        }

        let gold_cost = Self::fusion_gold_cost(target_tier);

        self.dust -= dust_cost;
        if use_core {
            self.cores -= 1;
        }

        let success_rate = Self::fusion_success_rate(target_tier, use_core);
        let roll = crate::creatures::player::forge::simple_random(100);
        let success = roll < success_rate;

        let result_tier = if success {
            target_tier
        } else if convergence {
            item_tier // convergence prevents tier loss
        } else {
            item_tier.saturating_sub(1) // tier loss on failure
        };

        let next_id = self.history.len() as u32 + 1;
        self.history.push(ForgeHistoryEntry {
            id: next_id,
            action: ForgeAction::Fusion,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            description: format!(
                "Fusion tier {} → {} ({})",
                item_tier,
                result_tier,
                if success { "success" } else { "failed" }
            ),
            success,
            tier_from: item_tier,
            tier_to: result_tier,
            dust_cost,
            gold_cost,
            cores_cost: if use_core { 1 } else { 0 },
            bonus: 0,
            tier_loss: !success && !convergence && result_tier < item_tier,
        });

        Some((success, result_tier, gold_cost))
    }

    /// Attempt a tier transfer from one item to another. Returns (success, tier, gold_cost).
    pub fn attempt_transfer(&mut self, from_tier: u8) -> Option<(bool, u8, u64)> {
        let dust_cost = Self::transfer_dust_cost();
        if self.dust < dust_cost || from_tier == 0 {
            return None;
        }
        self.dust -= dust_cost;
        let gold_cost = Self::transfer_gold_cost();

        let next_id = self.history.len() as u32 + 1;
        self.history.push(ForgeHistoryEntry {
            id: next_id,
            action: ForgeAction::Transfer,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            description: format!("Transfer tier {}", from_tier),
            success: true,
            tier_from: from_tier,
            tier_to: from_tier,
            dust_cost,
            gold_cost,
            cores_cost: 0,
            bonus: 0,
            tier_loss: false,
        });

        Some((true, from_tier, gold_cost))
    }
}

/// Simple random 0..max (non-crypto, adequate for game forge).
fn simple_random(max: u16) -> u16 {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    (seed % max as u32) as u16
}

// ════════════════════════════════════════════════════════════════════════
// Unit tests — sessao 35d
// ════════════════════════════════════════════════════════════════════════
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dust_add_clamped_to_limit() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100;
        f.add_dust(60);
        assert_eq!(f.dust, 60);
        f.add_dust(80); // would be 140 → clamped to 100
        assert_eq!(f.dust, 100);
    }

    #[test]
    fn test_dust_remove_returns_false_when_insufficient() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100;
        f.add_dust(50);
        assert!(!f.remove_dust(75));
        assert_eq!(f.dust, 50);
        assert!(f.remove_dust(50));
        assert_eq!(f.dust, 0);
    }

    #[test]
    fn test_convert_dust_to_slivers_canary_ratio_60_to_3() {
        // Canary defaults: 20 (FORGE_COST_ONE_SLIVER) * 3 (FORGE_SLIVER_AMOUNT)
        // = 60 dust consumed → 3 slivers gained.
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(150);
        assert!(f.convert_dust_to_slivers());
        assert_eq!(f.dust, 150 - FORGE_DUST_TO_SLIVERS_COST);
        assert_eq!(f.slivers, FORGE_SLIVER_AMOUNT);
        assert!(f.convert_dust_to_slivers());
        assert_eq!(f.slivers, FORGE_SLIVER_AMOUNT * 2);
        // Insufficient dust now (150 - 120 = 30 < 60).
        assert!(!f.convert_dust_to_slivers());
    }

    #[test]
    fn test_convert_slivers_to_cores_50_to_1() {
        let mut f = PlayerForge::default();
        f.slivers = 100;
        assert!(f.convert_slivers_to_cores());
        assert_eq!(f.slivers, 100 - FORGE_CORE_COST);
        assert_eq!(f.cores, 1);
        assert!(f.convert_slivers_to_cores());
        assert_eq!(f.cores, 2);
        assert_eq!(f.slivers, 0);
        // Insufficient
        assert!(!f.convert_slivers_to_cores());
    }

    #[test]
    fn test_forge_constants_match_canary_defaults() {
        assert_eq!(FORGE_COST_ONE_SLIVER, 20);
        assert_eq!(FORGE_SLIVER_AMOUNT, 3);
        assert_eq!(FORGE_DUST_TO_SLIVERS_COST, 60);
        assert_eq!(FORGE_CORE_COST, 50);
        assert_eq!(FORGE_FUSION_BASE_SUCCESS_PCT, 50);
        assert_eq!(FORGE_FUSION_TIER_PENALTY_PCT, 5);
        assert_eq!(FORGE_FUSION_CORE_BONUS_PCT, 15);
    }

    #[test]
    fn test_fusion_dust_cost_table() {
        assert_eq!(PlayerForge::fusion_dust_cost(1), 100);
        assert_eq!(PlayerForge::fusion_dust_cost(5), 250);
        assert_eq!(PlayerForge::fusion_dust_cost(10), 500);
        // Past max returns default 100
        assert_eq!(PlayerForge::fusion_dust_cost(99), 100);
    }

    #[test]
    fn test_convergence_fusion_costs_30pct_more() {
        let base = PlayerForge::fusion_dust_cost(5);
        let conv = PlayerForge::convergence_fusion_dust_cost(5);
        assert_eq!(conv, base * 130 / 100);
    }

    #[test]
    fn test_fusion_success_rate_clamped_and_core_bonus() {
        // tier=1 → 50 - 0 = 50, no core
        assert_eq!(PlayerForge::fusion_success_rate(1, false), 50);
        // tier=1 + core → 65
        assert_eq!(PlayerForge::fusion_success_rate(1, true), 65);
        // High tier becomes very low
        let high = PlayerForge::fusion_success_rate(11, false);
        assert!(high <= 5);
        // tier=10 + core: 50 - 45 + 15 = 20
        assert_eq!(PlayerForge::fusion_success_rate(10, true), 20);
    }

    #[test]
    fn test_transfer_dust_cost_constant() {
        assert_eq!(PlayerForge::transfer_dust_cost(), 100);
    }

    #[test]
    fn test_fusion_gold_cost_table() {
        assert_eq!(PlayerForge::fusion_gold_cost(1), 10_000);
        assert_eq!(PlayerForge::fusion_gold_cost(5), 500_000);
        assert_eq!(PlayerForge::fusion_gold_cost(10), 20_000_000);
        assert_eq!(PlayerForge::fusion_gold_cost(99), 100_000);
    }

    #[test]
    fn test_transfer_gold_cost_constant() {
        assert_eq!(PlayerForge::transfer_gold_cost(), 500_000);
    }

    #[test]
    fn test_attempt_fusion_insufficient_dust_returns_none() {
        let mut f = PlayerForge::default();
        // No dust → can't fuse
        assert!(f.attempt_fusion(1, false, false).is_none());
    }

    #[test]
    fn test_attempt_fusion_max_tier_returns_none() {
        let mut f = PlayerForge::default();
        f.dust_limit = 10000;
        f.add_dust(5000);
        // Cannot fuse from tier 10 (target = 11)
        assert!(f.attempt_fusion(10, false, false).is_none());
    }

    #[test]
    fn test_attempt_fusion_with_core_consumes_one() {
        let mut f = PlayerForge::default();
        f.dust_limit = 10000;
        f.add_dust(5000);
        f.cores = 2;
        let result = f.attempt_fusion(1, true, false);
        assert!(result.is_some());
        assert_eq!(f.cores, 1);
        assert!(!f.history.is_empty());
    }

    #[test]
    fn test_attempt_fusion_no_core_when_required() {
        let mut f = PlayerForge::default();
        f.dust_limit = 10000;
        f.add_dust(5000);
        f.cores = 0;
        // use_core=true but cores=0 → None
        assert!(f.attempt_fusion(1, true, false).is_none());
    }

    #[test]
    fn test_attempt_transfer_no_dust_returns_none() {
        let mut f = PlayerForge::default();
        assert!(f.attempt_transfer(1).is_none());
    }

    #[test]
    fn test_attempt_transfer_tier_zero_returns_none() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(500);
        // from_tier=0 rejected
        assert!(f.attempt_transfer(0).is_none());
    }

    #[test]
    fn test_attempt_transfer_records_history() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(200);
        let prev = f.history.len();
        let r = f.attempt_transfer(5).expect("transfer should succeed");
        assert!(r.0); // success
        assert_eq!(r.1, 5); // tier preserved
        assert_eq!(r.2, PlayerForge::transfer_gold_cost());
        assert_eq!(f.history.len(), prev + 1);
        assert_eq!(f.dust, 100); // 200 - 100
    }

    #[test]
    fn test_simple_random_in_range() {
        for _ in 0..10 {
            assert!(simple_random(100) < 100);
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_player_forge_default_zero_state() {
        let f = PlayerForge::default();
        assert_eq!(f.dust, 0);
        assert_eq!(f.dust_limit, 0);
        assert_eq!(f.slivers, 0);
        assert_eq!(f.cores, 0);
        assert!(f.history.is_empty());
    }

    #[test]
    fn test_add_dust_stops_at_limit_when_already_full() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100;
        f.add_dust(100);
        assert_eq!(f.dust, 100);
        // Already at limit.
        f.add_dust(50);
        assert_eq!(f.dust, 100);
    }

    #[test]
    fn test_add_dust_when_limit_zero_is_clamped_to_zero() {
        let mut f = PlayerForge::default();
        // dust_limit = 0 → adding any dust is clamped.
        f.add_dust(50);
        assert_eq!(f.dust, 0);
    }

    #[test]
    fn test_remove_dust_zero_amount_succeeds() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100;
        f.add_dust(50);
        // Removing 0 always succeeds.
        assert!(f.remove_dust(0));
        assert_eq!(f.dust, 50);
    }

    #[test]
    fn test_remove_dust_exact_match() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100;
        f.add_dust(75);
        assert!(f.remove_dust(75));
        assert_eq!(f.dust, 0);
    }

    #[test]
    fn test_convert_dust_to_slivers_zero_dust_fails() {
        let mut f = PlayerForge::default();
        assert!(!f.convert_dust_to_slivers());
    }

    #[test]
    fn test_convert_dust_to_slivers_repeated_use_consumes_dust() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        // With 60 dust per conversion granting 3 slivers, 200 dust allows
        // exactly 3 conversions (3 * 60 = 180), leaving 20 dust insufficient.
        f.add_dust(200);
        assert!(f.convert_dust_to_slivers());
        assert!(f.convert_dust_to_slivers());
        assert!(f.convert_dust_to_slivers());
        assert!(!f.convert_dust_to_slivers());
        assert_eq!(f.slivers, FORGE_SLIVER_AMOUNT * 3);
        assert_eq!(f.dust, 200 - FORGE_DUST_TO_SLIVERS_COST * 3);
    }

    #[test]
    fn test_convert_slivers_to_cores_zero_slivers_fails() {
        let mut f = PlayerForge::default();
        assert!(!f.convert_slivers_to_cores());
    }

    #[test]
    fn test_convert_slivers_to_cores_exact_cost_makes_one() {
        let mut f = PlayerForge::default();
        f.slivers = FORGE_CORE_COST;
        assert!(f.convert_slivers_to_cores());
        assert_eq!(f.slivers, 0);
        assert_eq!(f.cores, 1);
    }

    #[test]
    fn test_fusion_dust_cost_min_is_100() {
        for tier in 1..=10 {
            assert!(PlayerForge::fusion_dust_cost(tier) >= 100);
        }
    }

    #[test]
    fn test_fusion_dust_cost_per_tier_strictly_monotonic_after_tier_2() {
        let mut prev = PlayerForge::fusion_dust_cost(2);
        for tier in 3..=10 {
            let curr = PlayerForge::fusion_dust_cost(tier);
            assert!(curr > prev, "tier {} not strictly greater", tier);
            prev = curr;
        }
    }

    #[test]
    fn test_convergence_multiplier_consistent() {
        for tier in 1..=10 {
            let base = PlayerForge::fusion_dust_cost(tier);
            let conv = PlayerForge::convergence_fusion_dust_cost(tier);
            assert_eq!(conv, base * 130 / 100);
        }
    }

    #[test]
    fn test_fusion_success_rate_decreases_with_tier() {
        let r1 = PlayerForge::fusion_success_rate(1, false);
        let r5 = PlayerForge::fusion_success_rate(5, false);
        let r10 = PlayerForge::fusion_success_rate(10, false);
        assert!(r1 > r5);
        assert!(r5 > r10);
    }

    #[test]
    fn test_fusion_success_rate_max_clamp() {
        // Adding core to tier 1: 50 + 15 = 65, never above 100.
        let r = PlayerForge::fusion_success_rate(1, true);
        assert!(r <= 100);
    }

    #[test]
    fn test_fusion_success_rate_min_clamp_zero() {
        // High tier without core: should not go negative.
        let r = PlayerForge::fusion_success_rate(99, false);
        assert_eq!(r, 0);
    }

    #[test]
    fn test_fusion_success_rate_with_core_always_higher_or_equal() {
        for tier in 1..=10u8 {
            let no_core = PlayerForge::fusion_success_rate(tier, false);
            let with_core = PlayerForge::fusion_success_rate(tier, true);
            assert!(with_core >= no_core, "tier {} core not better", tier);
        }
    }

    #[test]
    fn test_attempt_fusion_consumes_dust() {
        let mut f = PlayerForge::default();
        f.dust_limit = 10000;
        f.add_dust(1000);
        let r = f.attempt_fusion(2, false, false);
        assert!(r.is_some());
        assert!(f.dust < 1000);
    }

    #[test]
    fn test_attempt_fusion_records_history_with_tier_info() {
        let mut f = PlayerForge::default();
        f.dust_limit = 10000;
        f.add_dust(5000);
        f.attempt_fusion(3, false, false);
        let h = f.history.last().unwrap();
        assert_eq!(h.action, ForgeAction::Fusion);
        assert_eq!(h.tier_from, 3);
        assert!(h.dust_cost > 0);
        // Description contains "Fusion".
        assert!(h.description.contains("Fusion"));
    }

    #[test]
    fn test_attempt_fusion_convergence_does_not_lose_tier() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100000;
        f.add_dust(50000);
        // High tier with no core; success unlikely.
        // Convergence flag prevents tier loss on failure.
        let r = f.attempt_fusion(5, false, true);
        if let Some((success, tier, _)) = r {
            if !success {
                // On failure with convergence, tier preserved.
                assert_eq!(tier, 5);
            }
        }
    }

    #[test]
    fn test_attempt_transfer_consumes_dust_and_returns_gold_cost() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(200);
        let (success, tier, gold) = f.attempt_transfer(5).unwrap();
        assert!(success);
        assert_eq!(tier, 5);
        assert_eq!(gold, PlayerForge::transfer_gold_cost());
        assert_eq!(f.dust, 100);
    }

    #[test]
    fn test_attempt_transfer_max_tier_works() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(200);
        // Max tier 10 — transfer preserves tier.
        let (_, tier, _) = f.attempt_transfer(10).unwrap();
        assert_eq!(tier, 10);
    }

    #[test]
    fn test_attempt_transfer_history_action_is_transfer() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(200);
        f.attempt_transfer(7);
        let h = f.history.last().unwrap();
        assert_eq!(h.action, ForgeAction::Transfer);
        assert!(h.success);
        assert!(!h.tier_loss);
    }

    #[test]
    fn test_history_id_increments_per_action() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100000;
        f.add_dust(5000);
        f.attempt_transfer(1);
        f.attempt_transfer(2);
        f.attempt_transfer(3);
        assert_eq!(f.history[0].id, 1);
        assert_eq!(f.history[1].id, 2);
        assert_eq!(f.history[2].id, 3);
    }

    #[test]
    fn test_fusion_gold_cost_monotonic_increasing() {
        let mut prev = PlayerForge::fusion_gold_cost(1);
        for tier in 2..=10 {
            let curr = PlayerForge::fusion_gold_cost(tier);
            assert!(curr > prev, "fusion_gold_cost not monotonic at tier {}", tier);
            prev = curr;
        }
    }

    #[test]
    fn test_player_forge_clone_independent() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(500);
        let mut cloned = f.clone();
        cloned.add_dust(200);
        assert_eq!(f.dust, 500);
        assert_eq!(cloned.dust, 700);
    }

    #[test]
    fn test_forge_history_entry_clone() {
        let entry = ForgeHistoryEntry {
            id: 42,
            action: ForgeAction::Fusion,
            timestamp: 1000,
            description: "test".into(),
            success: true,
            tier_from: 3,
            tier_to: 4,
            dust_cost: 200,
            gold_cost: 50000,
            cores_cost: 1,
            bonus: 5,
            tier_loss: false,
        };
        let cloned = entry.clone();
        assert_eq!(cloned.id, entry.id);
        assert_eq!(cloned.tier_from, entry.tier_from);
        assert_eq!(cloned.tier_to, entry.tier_to);
        assert_eq!(cloned.description, entry.description);
    }

    #[test]
    fn test_attempt_fusion_zero_dust_no_history_added() {
        let mut f = PlayerForge::default();
        let pre = f.history.len();
        let r = f.attempt_fusion(1, false, false);
        assert!(r.is_none());
        assert_eq!(f.history.len(), pre);
    }

    #[test]
    fn test_attempt_transfer_consumes_only_transfer_dust_cost() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(150);
        f.attempt_transfer(2);
        // 150 - 100 = 50.
        assert_eq!(f.dust, 50);
    }

    #[test]
    fn test_fusion_gold_cost_default_for_tier_above_10() {
        assert_eq!(PlayerForge::fusion_gold_cost(11), 100_000);
        assert_eq!(PlayerForge::fusion_gold_cost(255), 100_000);
    }

    #[test]
    fn test_convergence_fusion_dust_cost_more_than_base() {
        for tier in 1..=10 {
            let base = PlayerForge::fusion_dust_cost(tier);
            let conv = PlayerForge::convergence_fusion_dust_cost(tier);
            assert!(conv >= base, "convergence < base at tier {}", tier);
        }
    }

    #[test]
    fn test_attempt_fusion_with_zero_cores_use_core_returns_none() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(500);
        f.cores = 0;
        let r = f.attempt_fusion(2, true, false);
        assert!(r.is_none());
        // No dust consumed.
        assert_eq!(f.dust, 500);
    }

    #[test]
    fn test_attempt_fusion_partial_dust_returns_none() {
        let mut f = PlayerForge::default();
        f.dust_limit = 1000;
        f.add_dust(50); // not enough for cost 100
        let r = f.attempt_fusion(1, false, false);
        assert!(r.is_none());
    }

    #[test]
    fn test_attempt_fusion_dust_cost_higher_with_convergence() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100000;
        f.add_dust(50000);
        let dust_pre = f.dust;
        f.attempt_fusion(3, false, true); // convergence
        let drop_conv = dust_pre - f.dust;

        // Reset and try non-convergence with same params.
        let mut f2 = PlayerForge::default();
        f2.dust_limit = 100000;
        f2.add_dust(50000);
        let dust_pre2 = f2.dust;
        f2.attempt_fusion(3, false, false);
        let drop_normal = dust_pre2 - f2.dust;

        // Convergence costs strictly more.
        assert!(drop_conv > drop_normal);
    }

    #[test]
    fn test_player_forge_history_grows_correctly() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100000;
        f.add_dust(10000);
        for i in 1..=5u8 {
            f.attempt_transfer(i);
        }
        assert_eq!(f.history.len(), 5);
    }

    #[test]
    fn test_simple_random_low_max_returns_zero() {
        // simple_random(1) → seed % 1 = 0 always.
        for _ in 0..5 {
            assert_eq!(simple_random(1), 0);
        }
    }

    #[test]
    fn test_attempt_fusion_at_tier_9_targets_10() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100000;
        f.add_dust(50000);
        // tier 9 → target tier 10, allowed.
        let r = f.attempt_fusion(9, false, false);
        assert!(r.is_some());
    }

    #[test]
    fn test_transfer_dust_cost_constant_across_calls() {
        // Should be deterministic constant.
        for _ in 0..3 {
            assert_eq!(PlayerForge::transfer_dust_cost(), 100);
        }
    }

    #[test]
    fn test_transfer_gold_cost_constant_across_calls() {
        for _ in 0..3 {
            assert_eq!(PlayerForge::transfer_gold_cost(), 500_000);
        }
    }

    #[test]
    fn test_attempt_fusion_returns_target_or_lower_tier() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100000;
        f.add_dust(50000);
        for source_tier in 1..10u8 {
            f.dust_limit = 100000;
            f.dust = 50000;
            if let Some((success, result_tier, _)) = f.attempt_fusion(source_tier, false, false) {
                if success {
                    assert_eq!(result_tier, source_tier + 1);
                } else {
                    // Failure non-convergence: tier loss possible, result <= source.
                    assert!(result_tier <= source_tier);
                }
            }
        }
    }

    #[test]
    fn test_dust_remove_overshoot_no_underflow() {
        let mut f = PlayerForge::default();
        f.dust_limit = 100;
        f.add_dust(10);
        // 10 dust, tries to remove 100 → false, dust unchanged.
        assert!(!f.remove_dust(100));
        assert_eq!(f.dust, 10);
    }

    #[test]
    fn test_fusion_dust_cost_default_branch() {
        // Tier above 10 hits default branch (returns 100).
        assert_eq!(PlayerForge::fusion_dust_cost(50), 100);
        assert_eq!(PlayerForge::fusion_dust_cost(0), 100);
    }
}
