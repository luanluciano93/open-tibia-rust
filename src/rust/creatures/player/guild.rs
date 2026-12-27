//! Guild system.
//!
//! Maps to C++ `src/creatures/players/grouping/guild.hpp`.

use crate::utils::definitions::{CreatureId, GuildId};

/// Guild rank levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GuildRankLevel {
    Member = 1,
    Vice = 2,
    Leader = 3,
}

/// Guild rank definition.
#[derive(Debug, Clone)]
pub struct GuildRank {
    pub id: u32,
    pub name: String,
    pub level: GuildRankLevel,
}

/// Guild definition.
#[derive(Debug, Clone)]
pub struct Guild {
    pub id: GuildId,
    pub name: String,
    pub owner_id: CreatureId,
    pub motd: String,
    pub ranks: Vec<GuildRank>,
    pub members: Vec<GuildMember>,
    /// Guild bank balance in gold (C++ Bankable::bankBalance).
    pub bank_balance: u64,
    /// Online member IDs (runtime tracking).
    pub members_online: Vec<CreatureId>,
}

/// Guild member info.
#[derive(Debug, Clone)]
pub struct GuildMember {
    pub player_id: CreatureId,
    pub rank_id: u32,
    pub nick: String,
}

impl Guild {
    pub fn new(id: GuildId, name: String, owner_id: CreatureId) -> Self {
        Self {
            id,
            name,
            owner_id,
            motd: String::new(),
            ranks: vec![
                GuildRank {
                    id: 1,
                    name: "Leader".into(),
                    level: GuildRankLevel::Leader,
                },
                GuildRank {
                    id: 2,
                    name: "Vice-Leader".into(),
                    level: GuildRankLevel::Vice,
                },
                GuildRank {
                    id: 3,
                    name: "Member".into(),
                    level: GuildRankLevel::Member,
                },
            ],
            members: Vec::new(),
            bank_balance: 0,
            members_online: Vec::new(),
        }
    }

    pub fn get_rank(&self, rank_id: u32) -> Option<&GuildRank> {
        self.ranks.iter().find(|r| r.id == rank_id)
    }

    pub fn get_rank_by_name(&self, name: &str) -> Option<&GuildRank> {
        self.ranks
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
    }

    pub fn get_rank_by_level(&self, level: GuildRankLevel) -> Option<&GuildRank> {
        self.ranks.iter().find(|r| r.level == level)
    }

    pub fn add_rank(&mut self, id: u32, name: String, level: GuildRankLevel) {
        self.ranks.push(GuildRank { id, name, level });
    }

    pub fn get_member(&self, player_id: CreatureId) -> Option<&GuildMember> {
        self.members.iter().find(|m| m.player_id == player_id)
    }

    pub fn is_member(&self, player_id: CreatureId) -> bool {
        self.members.iter().any(|m| m.player_id == player_id)
    }

    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    /// Add a member to the guild. C++ Guild::addMember().
    pub fn add_member(&mut self, player_id: CreatureId, rank_id: u32, nick: String) {
        if !self.is_member(player_id) {
            self.members.push(GuildMember {
                player_id,
                rank_id,
                nick,
            });
        }
    }

    /// Remove a member from the guild. C++ Guild::removeMember().
    pub fn remove_member(&mut self, player_id: CreatureId) -> bool {
        let before = self.members.len();
        self.members.retain(|m| m.player_id != player_id);
        self.members_online.retain(|&id| id != player_id);
        self.members.len() != before
    }

    /// Track a member as online.
    pub fn set_member_online(&mut self, player_id: CreatureId) {
        if !self.members_online.contains(&player_id) {
            self.members_online.push(player_id);
        }
    }

    /// Remove a member from online tracking.
    pub fn set_member_offline(&mut self, player_id: CreatureId) {
        self.members_online.retain(|&id| id != player_id);
    }

    /// Get list of online members.
    pub fn get_members_online(&self) -> &[CreatureId] {
        &self.members_online
    }

    /// Get online member count.
    pub fn members_online_count(&self) -> usize {
        self.members_online.len()
    }

    /// Bank balance getters/setters (C++ Bankable).
    pub fn get_bank_balance(&self) -> u64 {
        self.bank_balance
    }

    pub fn set_bank_balance(&mut self, balance: u64) {
        self.bank_balance = balance;
    }

    pub fn deposit_to_bank(&mut self, amount: u64) {
        self.bank_balance = self.bank_balance.saturating_add(amount);
    }

    pub fn withdraw_from_bank(&mut self, amount: u64) -> bool {
        if self.bank_balance >= amount {
            self.bank_balance -= amount;
            true
        } else {
            false
        }
    }
}
