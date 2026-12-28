//! Party system.
//!
//! Maps to C++ `src/creatures/players/grouping/party.hpp`.

use crate::utils::definitions::CreatureId;
use std::collections::HashMap;

pub type PartyId = u32;

/// What a member did for the analyzer (C++ `PartyAnalyzer`).
#[derive(Debug, Clone, Default)]
pub struct PartyAnalyzerEntry {
    pub name: String,
    /// By item.
    pub loot: HashMap<u16, u64>,
    pub supplies: HashMap<u16, u64>,
    pub damage: u64,
    pub healing: u64,
}

/// Which prices the analyzer uses, as the client numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceType {
    Market = 0,
    Leader = 1,
}

/// Party state.
#[derive(Debug, Clone)]
pub struct Party {
    pub leader: CreatureId,
    pub members: Vec<CreatureId>,
    pub invites: Vec<CreatureId>,
    pub shared_experience: bool,
    pub shared_experience_active: bool,
    pub price_type: PriceType,
    /// When the analyzer started, in unix seconds.
    pub analyzer_since: u64,
    /// The members have not been told of the last changes.
    pub analyzer_changed: bool,
    pub analyzer: HashMap<CreatureId, PartyAnalyzerEntry>,
    /// When each member last fought or healed a member, in unix ms.
    pub last_action: HashMap<CreatureId, u64>,
}

impl Party {
    pub fn new(leader: CreatureId) -> Self {
        Self {
            leader,
            members: vec![leader],
            invites: Vec::new(),
            shared_experience: false,
            shared_experience_active: false,
            price_type: PriceType::Market,
            analyzer_since: crate::game::kv_store::now_seconds(),
            analyzer_changed: false,
            analyzer: HashMap::new(),
            last_action: HashMap::new(),
        }
    }

    /// C++ `Party::isPlayerActive`: fought within `experienceShareActivity`.
    pub fn is_active(&self, member: CreatureId, now_ms: u64) -> bool {
        self.last_action.get(&member).is_some_and(|last| {
            now_ms.saturating_sub(*last) <= crate::config::get_unsigned("experienceShareActivity")
        })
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
