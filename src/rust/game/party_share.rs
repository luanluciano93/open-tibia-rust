//! Who may share the experience of a party (C++ `Party::getSharedExperienceStatus`).

use crate::creatures::player::party::PartyId;
use crate::game::game::GameWorld;
use crate::utils::definitions::CreatureId;

const FLAG_NOT_GAIN_IN_FIGHT: u64 = 1 << 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareStatus {
    Ok,
    TooFarAway,
    LevelDiffTooLarge,
    MemberInactive,
    EmptyParty,
}

impl ShareStatus {
    pub fn message(self) -> &'static str {
        match self {
            Self::Ok => "Shared Experience is now active.",
            Self::TooFarAway => {
                "Shared Experience has been activated, but some members of your party are too far away."
            }
            Self::LevelDiffTooLarge => {
                "Shared Experience has been activated, but the level spread of your party is too wide."
            }
            Self::MemberInactive => {
                "Shared Experience has been activated, but some members of your party are inactive."
            }
            Self::EmptyParty => {
                "Shared Experience has been activated, but you are alone in your party."
            }
        }
    }
}

pub fn min_level(highest: u32, multiplier: f64) -> u32 {
    if multiplier > 0.0 {
        (f64::from(highest) / multiplier).ceil() as u32
    } else {
        highest
    }
}

pub fn member_status(world: &GameWorld, party: PartyId, member: CreatureId) -> ShareStatus {
    let Some(party) = world.parties.get(&party).filter(|party| party.members.len() > 1) else {
        return ShareStatus::EmptyParty;
    };
    let highest = party
        .members
        .iter()
        .filter_map(|id| world.players.get(id))
        .map(|player| player.level)
        .max()
        .unwrap_or(0);
    let positions = (world.creatures.get(&party.leader), world.creatures.get(&member));
    let (Some(player), (Some(leader), Some(creature))) = (world.players.get(&member), positions) else {
        return ShareStatus::TooFarAway;
    };
    if player.level < min_level(highest, crate::config::get_float("partyShareRangeMultiplier")) {
        return ShareStatus::LevelDiffTooLarge;
    }
    let (from, to) = (leader.position, creature.position);
    if from.x.abs_diff(to.x) > 30 || from.y.abs_diff(to.y) > 30 || from.z.abs_diff(to.z) > 1 {
        return ShareStatus::TooFarAway;
    }
    if player.group_flags & FLAG_NOT_GAIN_IN_FIGHT == 0
        && !party.is_active(member, crate::game::death::now_ms())
    {
        return ShareStatus::MemberInactive;
    }
    ShareStatus::Ok
}

/// The first reason why the party cannot share, the leader first.
pub fn party_status(world: &GameWorld, party: PartyId) -> ShareStatus {
    let Some(members) = world.parties.get(&party).map(|party| &party.members) else {
        return ShareStatus::EmptyParty;
    };
    members
        .iter()
        .map(|&member| member_status(world, party, member))
        .find(|&status| status != ShareStatus::Ok)
        .unwrap_or(ShareStatus::Ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lowest_level_follows_the_highest() {
        assert_eq!(min_level(100, 1.5), 67);
        assert_eq!(min_level(150, 1.5), 100);
        assert_eq!(min_level(10, 0.0), 10);
    }
}
