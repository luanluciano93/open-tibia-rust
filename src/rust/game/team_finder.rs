//! Team Finder (Leader/Member Finder).
//!
//! Equivalente a `creatures/players/grouping/team_finder.hpp` em C++ Canary.
//! Sistema de "team assemble" — leaders criam listings com criterios (level,
//! vocacao, slots) e tipo de team (boss/hunt/quest); members procuram listings
//! e enviam pedidos de join. Leaders aceitam ou rejeitam pedidos.
//!
//! Estado mantido em `GameWorld::team_finders: HashMap<CreatureId, TeamFinder>`
//! (key = leader player_id, equivalente ao C++ `teamFinderMap[leaderGUID]`).
//!
//! Member status (mapeado a C++ valores literais usados em `protocolgame.cpp`):
//! - 1 = pending request (membro pediu para entrar)
//! - 2 = invited (leader convidou)
//! - 3 = accepted (membro confirmado)
//! - 4 = denied (leader negou)

use std::collections::BTreeMap;

use crate::utils::definitions::CreatureId;

/// Definicao de uma listagem de team finder.
///
/// Campos sao identicos ao C++ `TeamFinder` em `team_finder.hpp`.
#[derive(Debug, Clone, Default)]
pub struct TeamFinder {
    pub min_level: u16,
    pub max_level: u16,
    pub vocation_ids: u8,
    pub team_slots: u16,
    pub free_slots: u16,
    pub party_bool: bool,
    pub timestamp: u32,
    /// Tipo do team: 1=boss, 2=hunt, 3=quest, 0=outro.
    pub team_type: u8,
    pub boss_id: u16,
    pub hunt_type: u16,
    pub hunt_area: u16,
    pub quest_id: u16,
    pub leader_guid: CreatureId,
    /// Membros: guid -> status (1=pending, 2=invited, 3=accepted, 4=denied).
    /// `BTreeMap` para ordenacao deterministica do output (C++ usa `std::map`).
    pub members_map: BTreeMap<CreatureId, u8>,
}

impl TeamFinder {
    pub fn new(leader_guid: CreatureId) -> Self {
        Self {
            leader_guid,
            ..Default::default()
        }
    }
}
