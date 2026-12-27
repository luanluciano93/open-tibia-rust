//! Party system.
//!
//! Maps to C++ `src/creatures/players/grouping/party.hpp`.

use crate::utils::definitions::CreatureId;
use std::collections::HashMap;

pub type PartyId = u32;

/// Per-member analyzer data (C++ PartyAnalyzer).
#[derive(Debug, Clone, Default)]
pub struct PartyAnalyzerEntry {
    pub loot_value: u64,
    pub supply_value: u64,
    pub damage_dealt: i64,
    pub healing_done: i64,
    pub loot_items: Vec<(u16, u16)>, // (item_id, count) for detailed tracking
}

/// Party state.
#[derive(Debug, Clone)]
pub struct Party {
    pub leader: CreatureId,
    pub members: Vec<CreatureId>,
    pub invites: Vec<CreatureId>,
    pub shared_experience: bool,
    pub shared_experience_active: bool,
    /// Party analyzer data per member (C++ Party::m_priceType, m_analyzerMap).
    pub analyzer: HashMap<CreatureId, PartyAnalyzerEntry>,
}

impl Party {
    pub fn new(leader: CreatureId) -> Self {
        Self {
            leader,
            members: vec![leader],
            invites: Vec::new(),
            shared_experience: false,
            shared_experience_active: false,
            analyzer: HashMap::new(),
        }
    }

    pub fn is_leader(&self, player_id: CreatureId) -> bool {
        self.leader == player_id
    }

    pub fn is_member(&self, player_id: CreatureId) -> bool {
        self.members.contains(&player_id)
    }

    pub fn is_invited(&self, player_id: CreatureId) -> bool {
        self.invites.contains(&player_id)
    }

    pub fn invite(&mut self, player_id: CreatureId) -> bool {
        if self.is_member(player_id) || self.is_invited(player_id) {
            return false;
        }
        self.invites.push(player_id);
        true
    }

    pub fn join(&mut self, player_id: CreatureId) -> bool {
        if let Some(pos) = self.invites.iter().position(|&id| id == player_id) {
            self.invites.remove(pos);
            self.members.push(player_id);
            true
        } else {
            false
        }
    }

    pub fn leave(&mut self, player_id: CreatureId) -> bool {
        if player_id == self.leader {
            return false; // Leader can't leave, must disband
        }
        if let Some(pos) = self.members.iter().position(|&id| id == player_id) {
            self.members.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn revoke_invite(&mut self, player_id: CreatureId) -> bool {
        if let Some(pos) = self.invites.iter().position(|&id| id == player_id) {
            self.invites.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn pass_leadership(&mut self, new_leader: CreatureId) -> bool {
        if self.is_member(new_leader) {
            self.leader = new_leader;
            true
        } else {
            false
        }
    }

    pub fn size(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.len() <= 1 && self.invites.is_empty()
    }

    /// Check if shared experience can be active (level range check).
    /// C++ Party::canUseSharedExperience — levels within 2/3 ratio.
    pub fn can_share_experience(&self, levels: &[u32]) -> bool {
        if levels.len() < 2 {
            return false;
        }
        let min = *levels.iter().min().unwrap_or(&1);
        let max = *levels.iter().max().unwrap_or(&1);
        // C++ formula: highest <= lowest * 1.5 (or 3/2 ratio)
        (max as f64) <= (min as f64) * 1.5
    }

    /// Calculate shared experience for party.
    /// C++ Party::shareExperience — distributes XP among members.
    /// Returns a vec of (member_id, xp_share) for each member.
    pub fn calculate_shared_experience(
        &self,
        raw_exp: u64,
        killer_id: CreatureId,
        member_levels: &[(CreatureId, u32, u8)], // (id, level, vocation_base_id)
    ) -> Vec<(CreatureId, u64)> {
        if !self.shared_experience || member_levels.len() < 2 {
            return vec![(killer_id, raw_exp)];
        }

        let levels: Vec<u32> = member_levels.iter().map(|(_, l, _)| *l).collect();
        if !self.can_share_experience(&levels) {
            return vec![(killer_id, raw_exp)];
        }

        let member_count = member_levels.len() as f64;

        // Count unique base vocations for bonus
        let mut voc_set = std::collections::HashSet::new();
        for (_, _, voc) in member_levels {
            if *voc > 0 {
                voc_set.insert(*voc);
            }
        }
        let unique_vocations = voc_set.len();

        // Vocation bonus: 20% per unique vocation beyond the first (C++ formula)
        let vocation_bonus = if unique_vocations > 1 {
            ((unique_vocations - 1) as f64) * 0.20
        } else {
            0.0
        };

        // Base XP per member: raw / count * (1 + bonus)
        // C++ SharedExpMultiplier = 0.80 base (each member gets 80% / count, + voc bonus)
        let base_share = raw_exp as f64 / member_count;
        let stamina_multiplier = 1.0; // Simplified; C++ checks each member's stamina

        let mut result = Vec::with_capacity(member_levels.len());
        for (id, _level, _voc) in member_levels {
            let share = (base_share * (1.0 + vocation_bonus) * stamina_multiplier).floor() as u64;
            result.push((*id, share.max(1)));
        }

        result
    }

    // ── Party Analyzer ────────────────────────────────────────────

    /// Party analyzer tracking data (C++ Party::updatePlayerTicks, Party::addAnalyzerLoot).

    /// Track looted item for party analyzer.
    pub fn track_loot(&mut self, player_id: CreatureId, item_id: u16, count: u16) {
        let entry = self.analyzer.entry(player_id).or_default();
        entry.loot_items.push((item_id, count));
        // Value calculation requires item_type price lookup — caller should provide value
    }

    /// Track loot value (gold amount) for party analyzer.
    pub fn track_loot_value(&mut self, player_id: CreatureId, value: u64) {
        self.analyzer.entry(player_id).or_default().loot_value += value;
    }

    /// Track supply use (potion/rune cost) for party analyzer.
    pub fn track_supply(&mut self, player_id: CreatureId, value: u64) {
        self.analyzer.entry(player_id).or_default().supply_value += value;
    }

    /// Track damage dealt for party analyzer.
    pub fn track_damage(&mut self, player_id: CreatureId, damage: i32) {
        self.analyzer.entry(player_id).or_default().damage_dealt += damage as i64;
    }

    /// Track healing done for party analyzer.
    pub fn track_healing(&mut self, player_id: CreatureId, healing: i32) {
        self.analyzer.entry(player_id).or_default().healing_done += healing as i64;
    }

    /// Get analyzer entry for a member.
    pub fn get_analyzer(&self, player_id: CreatureId) -> Option<&PartyAnalyzerEntry> {
        self.analyzer.get(&player_id)
    }

    /// Reset analyzer data for all members.
    pub fn reset_analyzer(&mut self) {
        self.analyzer.clear();
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 — disband, shareExperience
    // ════════════════════════════════════════════════════════════════════════

    /// Disband the party entirely. Returns list of all members (for notification).
    /// C++ Party::disband().
    pub fn disband(&mut self) -> Vec<CreatureId> {
        let all = self.members.drain(..).collect::<Vec<_>>();
        self.invites.clear();
        self.analyzer.clear();
        self.shared_experience = false;
        self.shared_experience_active = false;
        all
    }

    // ════════════════════════════════════════════════════════════════════════
    // P1 — utility methods
    // ════════════════════════════════════════════════════════════════════════

    /// Check if a player can open a corpse owned by a party member.
    /// C++ Party::canOpenCorpse(ownerId).
    pub fn can_open_corpse(&self, owner_id: CreatureId) -> bool {
        self.is_member(owner_id)
    }

    /// Get the lowest level in the party (for shared exp validation).
    pub fn get_min_level(&self, levels: &HashMap<CreatureId, u32>) -> u32 {
        self.members
            .iter()
            .filter_map(|id| levels.get(id))
            .copied()
            .min()
            .unwrap_or(1)
    }

    /// Get the highest level in the party.
    pub fn get_max_level(&self, levels: &HashMap<CreatureId, u32>) -> u32 {
        self.members
            .iter()
            .filter_map(|id| levels.get(id))
            .copied()
            .max()
            .unwrap_or(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_party_flow() {
        let mut party = Party::new(1);
        assert!(party.is_leader(1));
        assert_eq!(party.size(), 1);

        // Invite player 2
        assert!(party.invite(2));
        assert!(party.is_invited(2));

        // Player 2 joins
        assert!(party.join(2));
        assert!(party.is_member(2));
        assert!(!party.is_invited(2));
        assert_eq!(party.size(), 2);

        // Player 2 leaves
        assert!(party.leave(2));
        assert_eq!(party.size(), 1);
    }

    #[test]
    fn test_party_leadership() {
        let mut party = Party::new(1);
        party.invite(2);
        party.join(2);

        assert!(party.pass_leadership(2));
        assert!(party.is_leader(2));
        assert!(!party.is_leader(1));
    }
}
