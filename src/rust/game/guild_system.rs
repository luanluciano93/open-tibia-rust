//! In-memory guild state loaded from the database.
//!
//! Keeps guild metadata, ranks and memberships available to the runtime
//! without repeated DB queries.

use crate::utils::definitions::{CreatureId, GuildId};
use std::collections::HashMap;

/// Erros de operacoes em guild quando o invocador nao tem permissao
/// suficiente, ou o alvo nao existe. C++ `Game::playerInviteToGuild` etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuildError {
    /// Guild nao existe.
    NotFound,
    /// Membro alvo nao existe na guild.
    MemberNotFound,
    /// Invocador nao tem rank suficiente para a operacao.
    NotAuthorized,
    /// Membro ja existia (duplicate add).
    AlreadyMember,
}

/// Resultado de `disband_guild_full`: ids dos membros (para limpar
/// `player.guild_id` no `world.players`) + saldo a transferir ao owner +
/// owner_id (alvo do mailbox).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisbandResult {
    pub member_ids: Vec<CreatureId>,
    pub owner_balance: u64,
    pub owner_id: CreatureId,
}

#[derive(Debug, Clone)]
pub struct GuildRank {
    pub id: u32,
    pub name: String,
    pub level: u32,
}

#[derive(Debug, Clone)]
pub struct GuildMember {
    pub player_id: CreatureId,
    pub name: String,
    pub rank_id: u32,
    pub nick: String,
}

#[derive(Debug, Clone)]
pub struct Guild {
    pub id: GuildId,
    pub name: String,
    pub owner_id: CreatureId,
    pub motd: String,
    pub ranks: Vec<GuildRank>,
    pub members: Vec<GuildMember>,
    pub bank_balance: u64,
    /// Runtime tracking of online member creature IDs.
    pub members_online: Vec<CreatureId>,
    /// Active guild war IDs (enemy guild IDs).
    pub active_wars: Vec<u32>,
    /// Total de membros (mesmo offline). Espelha `SELECT COUNT(*) FROM
    /// guild_membership WHERE guild_id=?` em C++ `IOGuild`. Distinto de
    /// `members_online.len()` (snapshot runtime).
    pub member_count_total: u32,
}

impl Guild {
    /// Check if this guild is at war with another guild.
    pub fn is_at_war_with(&self, other_guild_id: u32) -> bool {
        self.active_wars.contains(&other_guild_id)
    }

    /// Check if guild is in any war.
    pub fn is_in_war(&self) -> bool {
        !self.active_wars.is_empty()
    }

    pub fn get_rank_by_id(&self, rank_id: u32) -> Option<&GuildRank> {
        self.ranks.iter().find(|rank| rank.id == rank_id)
    }

    pub fn get_rank_by_level(&self, level: u32) -> Option<&GuildRank> {
        self.ranks.iter().find(|rank| rank.level == level)
    }

    pub fn get_member(&self, player_id: CreatureId) -> Option<&GuildMember> {
        self.members
            .iter()
            .find(|member| member.player_id == player_id)
    }

    pub fn get_member_by_creature_id(&self, creature_id: CreatureId) -> Option<&GuildMember> {
        // For runtime lookups using creature ID (which may differ from player GUID)
        self.members.iter().find(|m| m.player_id == creature_id)
    }

    pub fn is_member(&self, player_id: CreatureId) -> bool {
        self.get_member(player_id).is_some()
    }

    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    pub fn members_online_count(&self) -> usize {
        self.members_online.len()
    }

    pub fn set_member_online(&mut self, creature_id: CreatureId) {
        if !self.members_online.contains(&creature_id) {
            self.members_online.push(creature_id);
        }
    }

    pub fn set_member_offline(&mut self, creature_id: CreatureId) {
        self.members_online.retain(|&id| id != creature_id);
    }

    /// Lookup do rank-level de um membro (1=Member, 2=Vice, 3=Leader).
    /// Retorna None se membro/rank nao existirem.
    pub fn member_rank_level(&self, player_id: CreatureId) -> Option<u32> {
        let m = self.get_member(player_id)?;
        self.get_rank_by_id(m.rank_id).map(|r| r.level)
    }
}

/// Niveis minimos de rank para cada acao. Espelha C++ `Game::playerInviteToGuild`,
/// `Game::playerExpelFromGuild`, etc. (>= Vice = 2 para invite/kick/setMotd,
/// >= Leader = 3 para promote/disband).
const RANK_VICE: u32 = 2;
pub const RANK_LEADER: u32 = 3;

#[derive(Debug, Clone, Default)]
pub struct GuildSystem {
    pub guilds: HashMap<u32, Guild>,
}

impl GuildSystem {
    pub fn new(guilds: HashMap<u32, Guild>) -> Self {
        Self { guilds }
    }

    pub fn from_guilds(guilds: Vec<Guild>) -> Self {
        Self {
            guilds: guilds.into_iter().map(|guild| (guild.id, guild)).collect(),
        }
    }

    pub fn get(&self, guild_id: u32) -> Option<&Guild> {
        self.guilds.get(&guild_id)
    }

    pub fn get_mut(&mut self, guild_id: u32) -> Option<&mut Guild> {
        self.guilds.get_mut(&guild_id)
    }

    /// Add a member to a guild. C++ Game::guildMemberJoin().
    /// Returns true if the member was added successfully.
    ///
    /// Sem permission check (`add_member_checked` para essa variante).
    /// Mantida para chamadas internas (load_guilds, criacao inicial).
    pub fn add_member(
        &mut self,
        guild_id: u32,
        player_id: CreatureId,
        player_name: &str,
        rank_id: u32,
        nick: String,
    ) -> bool {
        self.add_member_checked(guild_id, None, player_id, player_name, rank_id, nick)
            .is_ok()
    }

    /// Variante com permission check. `actor_rank_level=None` bypassa
    /// a checagem (sistema). `Some(n)` exige n >= RANK_VICE para invite.
    pub fn add_member_checked(
        &mut self,
        guild_id: u32,
        actor_rank_level: Option<u32>,
        player_id: CreatureId,
        player_name: &str,
        rank_id: u32,
        nick: String,
    ) -> Result<(), GuildError> {
        if let Some(level) = actor_rank_level {
            if level < RANK_VICE {
                return Err(GuildError::NotAuthorized);
            }
        }
        let guild = self.guilds.get_mut(&guild_id).ok_or(GuildError::NotFound)?;
        if guild.is_member(player_id) {
            return Err(GuildError::AlreadyMember);
        }
        guild.members.push(GuildMember {
            player_id,
            name: player_name.to_string(),
            rank_id,
            nick,
        });
        guild.member_count_total = guild.member_count_total.saturating_add(1);
        Ok(())
    }

    /// Remove a member from a guild. C++ Game::guildMemberLeave().
    /// Returns true if the member was removed.
    pub fn remove_member(&mut self, guild_id: u32, player_id: CreatureId) -> bool {
        self.remove_member_checked(guild_id, None, player_id).is_ok()
    }

    /// Variante com permission check. `actor_rank_level=None` bypassa
    /// (self-leave, sistema). `Some(n)` exige n >= RANK_VICE para kick.
    pub fn remove_member_checked(
        &mut self,
        guild_id: u32,
        actor_rank_level: Option<u32>,
        player_id: CreatureId,
    ) -> Result<(), GuildError> {
        if let Some(level) = actor_rank_level {
            if level < RANK_VICE {
                return Err(GuildError::NotAuthorized);
            }
        }
        let guild = self.guilds.get_mut(&guild_id).ok_or(GuildError::NotFound)?;
        let before = guild.members.len();
        guild.members.retain(|m| m.player_id != player_id);
        guild.members_online.retain(|&id| id != player_id);
        if guild.members.len() == before {
            return Err(GuildError::MemberNotFound);
        }
        guild.member_count_total = guild.member_count_total.saturating_sub(1);
        Ok(())
    }

    /// Find a guild by name (case-insensitive).
    pub fn find_by_name(&self, name: &str) -> Option<&Guild> {
        self.guilds.values().find(|g| g.name.eq_ignore_ascii_case(name))
    }

    /// Find guild ID that a player belongs to.
    pub fn find_player_guild(&self, player_id: CreatureId) -> Option<u32> {
        self.guilds.iter()
            .find(|(_, g)| g.is_member(player_id))
            .map(|(&id, _)| id)
    }

    /// Get all online member IDs for a guild (for channel broadcast).
    pub fn get_online_members(&self, guild_id: u32) -> Vec<CreatureId> {
        self.guilds.get(&guild_id)
            .map(|g| g.members_online.clone())
            .unwrap_or_default()
    }

    /// Set guild MOTD. C++ Guild::setMotd().
    ///
    /// **In-memory apenas** — caller (game.rs) deve chamar
    /// `database::queries::update_guild_motd` para persistir.
    pub fn set_motd(&mut self, guild_id: u32, motd: String) -> bool {
        self.set_motd_checked(guild_id, None, motd).is_ok()
    }

    /// Variante com permission check. Vice (>=2) ou Leader podem mudar MOTD.
    pub fn set_motd_checked(
        &mut self,
        guild_id: u32,
        actor_rank_level: Option<u32>,
        motd: String,
    ) -> Result<(), GuildError> {
        if let Some(level) = actor_rank_level {
            if level < RANK_VICE {
                return Err(GuildError::NotAuthorized);
            }
        }
        let guild = self.guilds.get_mut(&guild_id).ok_or(GuildError::NotFound)?;
        guild.motd = motd;
        Ok(())
    }

    /// Update bank balance in-memory. Caller deve persistir via
    /// `database::queries::update_guild_balance`.
    pub fn set_bank_balance(&mut self, guild_id: u32, balance: u64) -> bool {
        if let Some(guild) = self.guilds.get_mut(&guild_id) {
            guild.bank_balance = balance;
            true
        } else {
            false
        }
    }

    /// Change a member's rank. C++ Guild::changeMemberRank().
    pub fn change_member_rank(&mut self, guild_id: u32, player_id: CreatureId, new_rank_id: u32) -> bool {
        self.change_member_rank_checked(guild_id, None, player_id, new_rank_id)
            .is_ok()
    }

    /// Variante com permission check. Apenas Leader (>=3) pode promover/demover.
    pub fn change_member_rank_checked(
        &mut self,
        guild_id: u32,
        actor_rank_level: Option<u32>,
        player_id: CreatureId,
        new_rank_id: u32,
    ) -> Result<(), GuildError> {
        if let Some(level) = actor_rank_level {
            if level < RANK_LEADER {
                return Err(GuildError::NotAuthorized);
            }
        }
        let guild = self.guilds.get_mut(&guild_id).ok_or(GuildError::NotFound)?;
        let member = guild
            .members
            .iter_mut()
            .find(|m| m.player_id == player_id)
            .ok_or(GuildError::MemberNotFound)?;
        member.rank_id = new_rank_id;
        Ok(())
    }

    /// Set a member's guild nick. C++ Guild::setMemberNick().
    pub fn set_member_nick(&mut self, guild_id: u32, player_id: CreatureId, nick: String) -> bool {
        if let Some(guild) = self.guilds.get_mut(&guild_id) {
            if let Some(member) = guild.members.iter_mut().find(|m| m.player_id == player_id) {
                member.nick = nick;
                return true;
            }
        }
        false
    }

    /// Create a new guild. Returns the guild ID.
    pub fn create_guild(&mut self, id: u32, name: String, owner_id: CreatureId) -> u32 {
        let guild = Guild {
            id,
            name,
            owner_id,
            motd: String::new(),
            ranks: vec![
                GuildRank { id: 1, name: "Leader".into(), level: 3 },
                GuildRank { id: 2, name: "Vice-Leader".into(), level: 2 },
                GuildRank { id: 3, name: "Member".into(), level: 1 },
            ],
            members: vec![GuildMember {
                player_id: owner_id,
                name: String::new(),
                rank_id: 1, // Leader rank
                nick: String::new(),
            }],
            bank_balance: 0,
            members_online: Vec::new(),
            active_wars: Vec::new(),
            member_count_total: 1, // owner
        };
        self.guilds.insert(id, guild);
        id
    }

    /// Disband a guild. Returns list of member IDs for notification.
    ///
    /// **Backwards-compat shim**: descarta balance e owner_id. Para
    /// limpar `player.guild_id` em world.players + transferir balance,
    /// use `disband_guild_full`.
    pub fn disband_guild(&mut self, guild_id: u32) -> Vec<CreatureId> {
        self.disband_guild_full(guild_id, None)
            .map(|r| r.member_ids)
            .unwrap_or_default()
    }

    /// Disband completo da guild com permission check.
    ///
    /// Retorna `DisbandResult` com:
    /// - `member_ids`: caller deve iterar e setar `player.guild_id = None`
    ///   em todos os players online
    /// - `owner_balance`: caller deve transferir para o owner via mailbox
    ///   ou bank deposit
    /// - `owner_id`: alvo da transferencia
    ///
    /// O caller tambem precisa chamar `database::queries::delete_guild_cascade`
    /// para apagar rows do banco (guild_membership/guild_ranks/guild_wars/guilds).
    pub fn disband_guild_full(
        &mut self,
        guild_id: u32,
        actor_rank_level: Option<u32>,
    ) -> Result<DisbandResult, GuildError> {
        if let Some(level) = actor_rank_level {
            if level < RANK_LEADER {
                return Err(GuildError::NotAuthorized);
            }
        }
        let guild = self.guilds.remove(&guild_id).ok_or(GuildError::NotFound)?;
        Ok(DisbandResult {
            member_ids: guild.members.iter().map(|m| m.player_id).collect(),
            owner_balance: guild.bank_balance,
            owner_id: guild.owner_id,
        })
    }

    /// Verifica se duas guilds estao em guerra ativa (bidirectional).
    /// Mais correto que checar storage no Player. Caller pode passar pelo
    /// `Guild.active_wars` carregado em `load_guilds`.
    pub fn are_guilds_at_war(&self, guild_a: u32, guild_b: u32) -> bool {
        if guild_a == guild_b {
            return false;
        }
        self.guilds
            .get(&guild_a)
            .map(|g| g.is_at_war_with(guild_b))
            .unwrap_or(false)
            || self
                .guilds
                .get(&guild_b)
                .map(|g| g.is_at_war_with(guild_a))
                .unwrap_or(false)
    }
}

// ── Sessao 35c: testes unitarios ────────────────────────────────────────
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_and_disband_guild() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights".into(), 100);
        assert!(sys.get(1).is_some());
        let members = sys.disband_guild(1);
        // Owner é membro inicial
        assert_eq!(members, vec![100]);
        assert!(sys.get(1).is_none());
    }

    #[test]
    fn test_add_member_creates_correctly() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights".into(), 100);
        assert!(sys.add_member(1, 200, "Bob", 3, "warrior".into()));
        let g = sys.get(1).unwrap();
        assert_eq!(g.member_count(), 2);
        let m = g.get_member(200).unwrap();
        assert_eq!(m.name, "Bob");
        assert_eq!(m.rank_id, 3);
        assert_eq!(m.nick, "warrior");
    }

    #[test]
    fn test_add_member_duplicate_returns_false() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights".into(), 100);
        assert!(sys.add_member(1, 200, "Bob", 3, "".into()));
        // Adicionar de novo retorna false
        assert!(!sys.add_member(1, 200, "Bob", 3, "".into()));
    }

    #[test]
    fn test_remove_member() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights".into(), 100);
        sys.add_member(1, 200, "Bob", 3, "".into());
        assert!(sys.remove_member(1, 200));
        assert_eq!(sys.get(1).unwrap().member_count(), 1);
        // Remove de novo retorna false
        assert!(!sys.remove_member(1, 200));
    }

    #[test]
    fn test_set_motd() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights".into(), 100);
        assert!(sys.set_motd(1, "Welcome warriors!".into()));
        assert_eq!(sys.get(1).unwrap().motd, "Welcome warriors!");

        // MOTD em guild inexistente
        assert!(!sys.set_motd(999, "X".into()));
    }

    #[test]
    fn test_change_member_rank() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights".into(), 100);
        sys.add_member(1, 200, "Bob", 3, "".into());
        assert!(sys.change_member_rank(1, 200, 1));
        let m = sys.get(1).unwrap().get_member(200).unwrap();
        assert_eq!(m.rank_id, 1);

        // Member nao existe
        assert!(!sys.change_member_rank(1, 999, 1));
    }

    #[test]
    fn test_find_by_name_case_insensitive() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "Knights of Dawn".into(), 100);
        assert!(sys.find_by_name("knights of dawn").is_some());
        assert!(sys.find_by_name("KNIGHTS OF DAWN").is_some());
        assert!(sys.find_by_name("Other").is_none());
    }

    #[test]
    fn test_find_player_guild() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G1".into(), 100);
        sys.create_guild(2, "G2".into(), 200);
        sys.add_member(1, 50, "X", 3, "".into());
        assert_eq!(sys.find_player_guild(50), Some(1));
        assert_eq!(sys.find_player_guild(100), Some(1));
        assert_eq!(sys.find_player_guild(999), None);
    }

    #[test]
    fn test_online_members_tracking() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        let g = sys.get_mut(1).unwrap();
        g.set_member_online(100);
        g.set_member_online(200);
        // Set duplicate é idempotente
        g.set_member_online(100);
        assert_eq!(g.members_online_count(), 2);

        g.set_member_offline(100);
        assert_eq!(g.members_online_count(), 1);
    }

    #[test]
    fn test_war_state() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G1".into(), 100);
        let g = sys.get_mut(1).unwrap();
        assert!(!g.is_in_war());
        g.active_wars.push(2);
        g.active_wars.push(3);
        assert!(g.is_in_war());
        assert!(g.is_at_war_with(2));
        assert!(g.is_at_war_with(3));
        assert!(!g.is_at_war_with(99));
    }

    #[test]
    fn test_get_rank_lookups() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        let g = sys.get(1).unwrap();
        // Rank 1 default = Leader (level 3)
        assert_eq!(g.get_rank_by_id(1).unwrap().name, "Leader");
        assert_eq!(g.get_rank_by_level(3).unwrap().id, 1);
        assert_eq!(g.get_rank_by_level(2).unwrap().name, "Vice-Leader");
        assert!(g.get_rank_by_id(99).is_none());
    }

    // ── Fase 9s: cobertura adicional ─────────────────────────────────────

    #[test]
    fn test_set_member_nick() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "old".into());
        assert!(sys.set_member_nick(1, 200, "newnick".into()));
        assert_eq!(sys.get(1).unwrap().get_member(200).unwrap().nick, "newnick");

        // Nao existe
        assert!(!sys.set_member_nick(1, 999, "x".into()));
        assert!(!sys.set_member_nick(99, 200, "x".into()));
    }

    #[test]
    fn test_get_online_members_returns_empty_for_unknown_guild() {
        let sys = GuildSystem::default();
        let online = sys.get_online_members(999);
        assert!(online.is_empty());
    }

    #[test]
    fn test_get_online_members_returns_clone() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        let g = sys.get_mut(1).unwrap();
        g.set_member_online(100);
        g.set_member_online(200);
        g.set_member_online(300);
        let online = sys.get_online_members(1);
        assert_eq!(online.len(), 3);
        assert!(online.contains(&100));
        assert!(online.contains(&200));
        assert!(online.contains(&300));
    }

    #[test]
    fn test_remove_member_clears_online_too() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        let g = sys.get_mut(1).unwrap();
        g.set_member_online(200);
        // Remove member tambem deve remover online
        sys.remove_member(1, 200);
        let g = sys.get(1).unwrap();
        assert!(!g.members_online.contains(&200));
    }

    #[test]
    fn test_disband_returns_all_member_ids() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        sys.add_member(1, 300, "C", 3, "".into());
        let mut members = sys.disband_guild(1);
        members.sort();
        assert_eq!(members, vec![100, 200, 300]);
    }

    #[test]
    fn test_disband_unknown_returns_empty() {
        let mut sys = GuildSystem::default();
        let m = sys.disband_guild(999);
        assert!(m.is_empty());
    }

    #[test]
    fn test_change_member_rank_unknown_guild_returns_false() {
        let mut sys = GuildSystem::default();
        assert!(!sys.change_member_rank(999, 1, 1));
    }

    #[test]
    fn test_remove_member_from_unknown_guild() {
        let mut sys = GuildSystem::default();
        assert!(!sys.remove_member(999, 100));
    }

    #[test]
    fn test_add_member_unknown_guild() {
        let mut sys = GuildSystem::default();
        assert!(!sys.add_member(999, 100, "X", 3, "".into()));
    }

    #[test]
    fn test_is_member_helper() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        let g = sys.get(1).unwrap();
        assert!(g.is_member(100));
        assert!(g.is_member(200));
        assert!(!g.is_member(999));
    }

    #[test]
    fn test_get_member_by_creature_id_alias_works() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        let g = sys.get(1).unwrap();
        assert!(g.get_member_by_creature_id(100).is_some());
        assert!(g.get_member_by_creature_id(200).is_some());
        assert!(g.get_member_by_creature_id(999).is_none());
    }

    #[test]
    fn test_set_member_offline_idempotent() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        let g = sys.get_mut(1).unwrap();
        g.set_member_online(50);
        g.set_member_offline(50);
        // Set offline novamente nao panica
        g.set_member_offline(50);
        assert_eq!(g.members_online_count(), 0);
    }

    #[test]
    fn test_member_count_increments_with_adds() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        assert_eq!(sys.get(1).unwrap().member_count(), 1);
        sys.add_member(1, 200, "A", 3, "".into());
        assert_eq!(sys.get(1).unwrap().member_count(), 2);
        sys.add_member(1, 300, "B", 3, "".into());
        assert_eq!(sys.get(1).unwrap().member_count(), 3);
    }

    #[test]
    fn test_war_methods_consistent() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        let g = sys.get_mut(1).unwrap();
        assert!(!g.is_in_war());
        g.active_wars.push(50);
        assert!(g.is_in_war());
        assert!(g.is_at_war_with(50));
        // Remove war
        g.active_wars.clear();
        assert!(!g.is_in_war());
        assert!(!g.is_at_war_with(50));
    }

    #[test]
    fn test_create_guild_overwrites_existing_id() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "First".into(), 100);
        sys.create_guild(1, "Second".into(), 200);
        // Documenta o comportamento: insert sobreescreve
        let g = sys.get(1).unwrap();
        assert_eq!(g.name, "Second");
        assert_eq!(g.owner_id, 200);
    }

    #[test]
    fn test_from_guilds_constructor() {
        let g1 = Guild {
            id: 1,
            name: "A".into(),
            owner_id: 10,
            motd: "".into(),
            ranks: Vec::new(),
            members: Vec::new(),
            bank_balance: 0,
            members_online: Vec::new(),
            active_wars: Vec::new(),
            member_count_total: 0,
        };
        let g2 = Guild {
            id: 2,
            name: "B".into(),
            owner_id: 20,
            motd: "".into(),
            ranks: Vec::new(),
            members: Vec::new(),
            bank_balance: 0,
            members_online: Vec::new(),
            active_wars: Vec::new(),
            member_count_total: 0,
        };
        let sys = GuildSystem::from_guilds(vec![g1, g2]);
        assert!(sys.get(1).is_some());
        assert!(sys.get(2).is_some());
        assert_eq!(sys.get(1).unwrap().name, "A");
        assert_eq!(sys.get(2).unwrap().name, "B");
    }

    #[test]
    fn test_default_ranks_have_three_tiers() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        let g = sys.get(1).unwrap();
        assert_eq!(g.ranks.len(), 3);
        // Names em ordem
        assert_eq!(g.ranks[0].name, "Leader");
        assert_eq!(g.ranks[1].name, "Vice-Leader");
        assert_eq!(g.ranks[2].name, "Member");
    }

    #[test]
    fn test_owner_starts_with_leader_rank() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        let g = sys.get(1).unwrap();
        let owner = g.get_member(100).unwrap();
        assert_eq!(owner.rank_id, 1);
    }

    #[test]
    fn test_find_player_guild_returns_none_for_unknown() {
        let sys = GuildSystem::default();
        assert!(sys.find_player_guild(123).is_none());
    }

    #[test]
    fn test_find_by_name_returns_none_for_empty_system() {
        let sys = GuildSystem::default();
        assert!(sys.find_by_name("Anything").is_none());
    }

    #[test]
    fn test_set_motd_empty_string() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.set_motd(1, "Welcome".into());
        // Limpar
        sys.set_motd(1, "".into());
        assert_eq!(sys.get(1).unwrap().motd, "");
    }

    // ── Bug #3: rank permission checks (sessao auditoria) ─────────────────

    #[test]
    fn test_set_motd_checked_blocks_member() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // Member (level 1) nao pode setar MOTD
        let r = sys.set_motd_checked(1, Some(1), "X".into());
        assert_eq!(r, Err(GuildError::NotAuthorized));
        assert_eq!(sys.get(1).unwrap().motd, "");
    }

    #[test]
    fn test_set_motd_checked_allows_vice() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // Vice-Leader (level 2) pode setar MOTD
        let r = sys.set_motd_checked(1, Some(2), "Hi".into());
        assert!(r.is_ok());
        assert_eq!(sys.get(1).unwrap().motd, "Hi");
    }

    #[test]
    fn test_set_motd_checked_system_bypass() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // None bypassa permission check (sistema/load_guilds)
        let r = sys.set_motd_checked(1, None, "Sys".into());
        assert!(r.is_ok());
    }

    #[test]
    fn test_add_member_checked_blocks_member_rank() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // Member (level 1) nao pode invitar
        let r = sys.add_member_checked(1, Some(1), 200, "Bob", 3, "".into());
        assert_eq!(r, Err(GuildError::NotAuthorized));
        assert_eq!(sys.get(1).unwrap().member_count_total, 1);
    }

    #[test]
    fn test_remove_member_checked_blocks_member_rank() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        let r = sys.remove_member_checked(1, Some(1), 200);
        assert_eq!(r, Err(GuildError::NotAuthorized));
        // Membro continua presente
        assert!(sys.get(1).unwrap().is_member(200));
    }

    #[test]
    fn test_change_rank_checked_requires_leader() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        // Vice (level 2) NAO pode promover (precisa Leader=3)
        let r = sys.change_member_rank_checked(1, Some(2), 200, 1);
        assert_eq!(r, Err(GuildError::NotAuthorized));
        // Leader (level 3) pode
        let r = sys.change_member_rank_checked(1, Some(3), 200, 1);
        assert!(r.is_ok());
    }

    #[test]
    fn test_disband_full_requires_leader() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // Vice nao pode disband
        let r = sys.disband_guild_full(1, Some(2));
        assert_eq!(r, Err(GuildError::NotAuthorized));
        // Guild ainda existe
        assert!(sys.get(1).is_some());
    }

    #[test]
    fn test_disband_full_returns_balance_and_members() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "A", 3, "".into());
        sys.add_member(1, 300, "B", 3, "".into());
        // Set balance via set_bank_balance
        sys.set_bank_balance(1, 50_000);
        let r = sys.disband_guild_full(1, Some(3)).unwrap();
        assert_eq!(r.owner_id, 100);
        assert_eq!(r.owner_balance, 50_000);
        assert_eq!(r.member_ids.len(), 3);
        // Guild removida
        assert!(sys.get(1).is_none());
    }

    #[test]
    fn test_disband_full_unknown_returns_error() {
        let mut sys = GuildSystem::default();
        let r = sys.disband_guild_full(999, None);
        assert_eq!(r, Err(GuildError::NotFound));
    }

    // ── Bug #4: member_count_total separado de members_online ─────────────

    #[test]
    fn test_member_count_total_increments_with_add() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // Owner ja conta
        assert_eq!(sys.get(1).unwrap().member_count_total, 1);
        sys.add_member(1, 200, "B", 3, "".into());
        assert_eq!(sys.get(1).unwrap().member_count_total, 2);
        sys.add_member(1, 300, "C", 3, "".into());
        assert_eq!(sys.get(1).unwrap().member_count_total, 3);
    }

    #[test]
    fn test_member_count_total_decrements_with_remove() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        sys.add_member(1, 300, "C", 3, "".into());
        assert_eq!(sys.get(1).unwrap().member_count_total, 3);
        sys.remove_member(1, 200);
        assert_eq!(sys.get(1).unwrap().member_count_total, 2);
    }

    #[test]
    fn test_member_count_total_distinct_from_online() {
        // Bug #4 regressao: total != online
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        sys.add_member(1, 200, "B", 3, "".into());
        sys.add_member(1, 300, "C", 3, "".into());
        let g = sys.get_mut(1).unwrap();
        g.set_member_online(200);
        // total=3, online=1
        assert_eq!(g.member_count_total, 3);
        assert_eq!(g.members_online_count(), 1);
    }

    // ── Bug #5: are_guilds_at_war via active_wars ─────────────────────────

    #[test]
    fn test_are_guilds_at_war_via_active_wars() {
        let mut sys = GuildSystem::default();
        sys.create_guild(10, "G10".into(), 100);
        sys.create_guild(20, "G20".into(), 200);
        // Sem guerra
        assert!(!sys.are_guilds_at_war(10, 20));
        // Inserir guerra unilateral em G10 (load_guilds insere nos dois lados)
        sys.get_mut(10).unwrap().active_wars.push(20);
        assert!(sys.are_guilds_at_war(10, 20));
        // Bidirecional: tambem true se inverter
        assert!(sys.are_guilds_at_war(20, 10));
    }

    #[test]
    fn test_are_guilds_at_war_same_guild_false() {
        let mut sys = GuildSystem::default();
        sys.create_guild(10, "G".into(), 100);
        // Guild consigo mesma nunca eh war
        assert!(!sys.are_guilds_at_war(10, 10));
    }

    #[test]
    fn test_member_rank_level_lookup() {
        let mut sys = GuildSystem::default();
        sys.create_guild(1, "G".into(), 100);
        // Owner tem rank_id=1 que tem level=3 (Leader)
        let g = sys.get(1).unwrap();
        assert_eq!(g.member_rank_level(100), Some(3));
        assert_eq!(g.member_rank_level(999), None);
    }
}
