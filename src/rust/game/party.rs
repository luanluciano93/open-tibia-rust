//! Invitations, members and leadership of a party (C++ `Party`).
//!
//! The packets and the Lua bindings both pass here. The events of the scripts
//! run between two borrows of the world, as in `rates.rs`.

use mlua::prelude::*;

use crate::creatures::player::party::{Party, PartyId};
use crate::game::combat_validation::send_skull;
use crate::game::chat::{self, Place};
use crate::game::chat_constants::CHANNEL_PARTY;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit::pronouns;
use crate::game::party_share::{self, ShareStatus};
use crate::game::rates::Host;
use crate::game::stance_system::send_packet;
use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch::event_callback_allows;
use crate::lua::events_xml;
use crate::lua::functions::guild_functions::create_party_ref;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const MESSAGE_PARTY_MANAGEMENT: u8 = 34;

fn event_allows(lua: &Lua, method: &str, party: PartyId, player: Option<CreatureId>) -> bool {
    let Some(event) = events_xml::event(lua, &format!("Party:{method}")) else {
        return true;
    };
    let result = create_party_ref(lua, party).and_then(|party| match player {
        Some(id) => event.call::<LuaValue>((party, creature_value(lua, Some(id)))),
        None => event.call::<LuaValue>(party),
    });
    match result {
        Ok(value) => matches!(value, LuaValue::Boolean(true)),
        Err(e) => {
            tracing::error!("Party:{method}: {e:?}");
            false
        }
    }
}

fn callback_allows(lua: &Lua, name: &str, party: PartyId, player: Option<CreatureId>) -> bool {
    let Ok(party) = create_party_ref(lua, party) else {
        return true;
    };
    let mut args = vec![LuaValue::Table(party)];
    if player.is_some() {
        args.push(creature_value(lua, player));
    }
    event_callback_allows(lua, name, &args)
}

fn scripts_allow(
    host: &impl Host,
    method: &str,
    callback: &str,
    party: PartyId,
    player: Option<CreatureId>,
) -> bool {
    host.lua().is_none_or(|lua| {
        event_allows(&lua, method, party, player) && callback_allows(&lua, callback, party, player)
    })
}

fn say(world: &GameWorld, to: CreatureId, text: &str) {
    world.send_text_message(to, MESSAGE_PARTY_MANAGEMENT, text);
}

fn name_of(world: &GameWorld, id: CreatureId) -> String {
    world.players.get(&id).map_or_else(String::new, |player| player.name.clone())
}

fn is_on_screen(world: &GameWorld, viewer: CreatureId, id: CreatureId) -> bool {
    let places = world.creatures.get(&viewer).zip(world.creatures.get(&id));
    places.is_some_and(|(from, to)| GameWorld::can_see_position(&from.position, &to.position))
        && world.can_see_creature(viewer, id)
}

fn show_shield(world: &GameWorld, viewer: CreatureId, id: CreatureId) {
    if is_on_screen(world, viewer, id) {
        show_member_shield(world, viewer, id);
    }
}

/// Also of a companion who is not on the screen.
fn show_member_shield(world: &GameWorld, viewer: CreatureId, id: CreatureId) {
    let party_shield = world.player_party_shield(viewer, id);
    world.send_to_player(viewer, WorldToPlayerMessage::CreatureShield { creature_id: id, party_shield });
}

/// C++ `Game::updatePlayerShield`.
fn update_shield(world: &GameWorld, id: CreatureId) {
    let Some(creature) = world.creatures.get(&id) else { return };
    for viewer in world.nearby_player_ids(&creature.position, 9, 7) {
        show_shield(world, viewer, id);
    }
}

fn show_skull(world: &GameWorld, viewer: CreatureId, id: CreatureId) {
    if is_on_screen(world, viewer, id) {
        send_skull(world, viewer, id);
    }
}

/// C++ `Player::sendPlayerPartyIcons`.
fn show_icons(world: &GameWorld, viewer: CreatureId, id: CreatureId) {
    show_member_shield(world, viewer, id);
    send_skull(world, viewer, id);
}

/// C++ `Party::updateAllPartyIcons`.
fn update_all_icons(world: &mut GameWorld, id: PartyId) {
    let Some(party) = world.parties.get_mut(&id) else { return };
    party.analyzer_changed = true;
    let members = party.members.clone();
    for &viewer in &members {
        for &member in &members {
            show_member_shield(world, viewer, member);
        }
    }
}

/// C++ `Party::updateSharedExperience`: the shields say whether it is shared.
pub(crate) fn update_sharing(world: &mut GameWorld, id: PartyId) {
    let Some(party) = world.parties.get(&id).filter(|party| party.shared_experience_active) else { return };
    let (before, now) = (party.shared_experience, party_share::party_status(world, id) == ShareStatus::Ok);
    if before != now {
        if let Some(party) = world.parties.get_mut(&id) {
            party.shared_experience = now;
        }
        update_all_icons(world, id);
    }
}

fn note_analyzer(world: &mut GameWorld, id: PartyId) {
    if let Some(party) = world.parties.get_mut(&id) {
        party.analyzer_changed = true;
    }
}

fn close_channel(world: &mut GameWorld, party: PartyId, id: CreatureId) {
    chat::expel(world, id, Place::Party(party));
    send_packet(world, id, |msg| send::send_close_private(msg, CHANNEL_PARTY));
}

/// C++ `Party::create`. `None` when the player is gone or has a party.
pub fn create(world: &mut GameWorld, leader: CreatureId) -> Option<PartyId> {
    let id = world.next_party_id();
    let player = world.players.get_mut(&leader).filter(|player| player.party_id.is_none())?;
    player.party_id = Some(id);
    world.parties.insert(id, Party::new(leader));
    if crate::config::get_boolean("partyAutoShareExperience") {
        set_shared_experience(world, id, true);
    }
    Some(id)
}

/// C++ `Party::getMinLevel` and `getMaxLevel`.
pub fn level_range(world: &GameWorld, party: PartyId) -> Option<(u32, u32)> {
    let party = world.parties.get(&party)?;
    let levels = || party.members.iter().filter_map(|id| world.players.get(id)).map(|p| p.level);
    let (lowest, highest) = (levels().min()?, levels().max()?);
    let multiplier = crate::config::get_float("partyShareRangeMultiplier");
    let highest_allowed = (f64::from(lowest) * multiplier).floor() as u32;
    Some((party_share::min_level(highest, multiplier), highest_allowed))
}

/// C++ `Party::disband`.
pub fn disband(host: &mut impl Host, party: PartyId) {
    if scripts_allow(host, "onDisband", "partyOnDisband", party, None) {
        host.with(|world| dissolve(world, party));
    }
}

fn dissolve(world: &mut GameWorld, id: PartyId) {
    let Some(party) = world.parties.remove(&id) else {
        return;
    };
    let leader = party.leader;
    let members: Vec<CreatureId> = party.members.iter().copied().filter(|member| *member != leader).collect();
    for member in &party.members {
        if let Some(player) = world.players.get_mut(member) {
            player.party_id = None;
        }
    }
    close_channel(world, id, leader);
    update_shield(world, leader);
    show_skull(world, leader, leader);
    say(world, leader, "Your party has been disbanded.");
    for invited in party.invites {
        show_shield(world, leader, invited);
    }
    for &member in &members {
        close_channel(world, id, member);
        say(world, member, "Your party has been disbanded.");
    }
    for &member in &members {
        update_shield(world, member);
        for &other in &members {
            show_skull(world, other, member);
        }
        show_skull(world, member, leader);
        show_skull(world, leader, member);
    }
}

/// C++ `Party::leaveParty`. A `forced` player (who is leaving the game) goes
/// whatever the scripts say.
pub fn leave(host: &mut impl Host, party: PartyId, id: CreatureId, forced: bool) -> bool {
    let belongs = host.with(|world| {
        world.parties.get(&party).is_some_and(|party| party.is_member(id))
    });
    if belongs != Some(true) {
        return false;
    }
    if !scripts_allow(host, "onLeave", "partyOnLeave", party, Some(id)) && !forced {
        return false;
    }
    let left_empty = host.with(|world| remove_member(world, party, id)).flatten();
    match left_empty {
        Some(true) if forced => {
            // The scripts cannot keep the party of somebody who is gone.
            scripts_allow(host, "onDisband", "partyOnDisband", party, None);
            host.with(|world| dissolve(world, party));
        }
        Some(true) => disband(host, party),
        Some(false) => {}
        None => return false,
    }
    true
}

/// Whether nobody is left with whom to have a party.
fn remove_member(world: &mut GameWorld, id: PartyId, member: CreatureId) -> Option<bool> {
    let party = world.parties.get(&id)?;
    let mut alone = false;
    let led = party.leader == member;
    if led {
        let next = party.members.iter().copied().find(|id| *id != member);
        match next {
            Some(_) if party.members.len() == 2 && party.invites.is_empty() => alone = true,
            Some(next) => {
                pass_leadership(world, id, next);
            }
            None => alone = true,
        }
    }

    let party = world.parties.get_mut(&id)?;
    party.members.retain(|id| *id != member);
    party.last_action.remove(&member);
    let (remaining, leader) = (party.members.clone(), party.leader);
    let alone = alone || party.is_empty();
    if let Some(player) = world.players.get_mut(&member) {
        player.party_id = None;
    }
    close_channel(world, id, member);
    update_shield(world, member);
    for &other in &remaining {
        show_skull(world, other, member);
        show_icons(world, member, other);
        world.send_creature_update(other, member);
    }
    if !remaining.contains(&leader) {
        show_icons(world, member, leader);
    }
    show_skull(world, member, member);
    if led {
        world.send_creature_update(member, member);
    }
    say(world, member, "You have left the party.");
    update_sharing(world, id);
    let text = format!("{} has left the party.", name_of(world, member));
    let still_leads = (leader == member).then_some(leader);
    for id in remaining.into_iter().chain(still_leads) {
        say(world, id, &text);
    }
    Some(alone)
}

/// C++ `Party::passPartyLeadership`.
pub fn pass_leadership(world: &mut GameWorld, id: PartyId, new_leader: CreatureId) -> bool {
    let Some(party) = world.parties.get_mut(&id) else {
        return false;
    };
    if party.leader == new_leader || !party.is_member(new_leader) {
        return false;
    }
    let old_leader = party.leader;
    // The old leader becomes the first of the members.
    party.members.retain(|id| *id != old_leader);
    party.members.insert(0, old_leader);
    party.leader = new_leader;

    let ids = world.party_related_ids(id);
    let text = format!("{} is now the leader of the party.", name_of(world, new_leader));
    for &id in ids.iter().filter(|id| **id != new_leader) {
        say(world, id, &text);
    }
    update_sharing(world, id);
    note_analyzer(world, id);
    let party = world.parties.get(&id);
    let (members, invites) = party.map(|party| (party.members.clone(), party.invites.clone())).unwrap_or_default();
    for changed in [old_leader, new_leader] {
        members.iter().for_each(|&member| show_member_shield(world, member, changed));
        invites.iter().for_each(|&invited| show_shield(world, invited, changed));
    }
    say(world, new_leader, "You are now the leader of the party.");
    true
}

/// C++ `Party::joinParty`: only who was invited can join.
pub fn join(host: &mut impl Host, party: PartyId, id: CreatureId) -> bool {
    scripts_allow(host, "onJoin", "partyOnJoin", party, Some(id))
        && host.with(|world| add_member(world, party, id)) == Some(true)
}

fn add_member(world: &mut GameWorld, id: PartyId, player_id: CreatureId) -> bool {
    let Some(player) = world.players.get_mut(&player_id) else {
        return false;
    };
    let Some(party) = world.parties.get_mut(&id) else {
        return false;
    };
    let (leader, others) = (party.leader, party.members.clone());
    if !party.join(player_id) {
        return false;
    }
    player.party_id = Some(id);

    let text = format!("{} has joined the party.", name_of(world, player_id));
    for &id in &others {
        say(world, id, &text);
    }
    update_shield(world, player_id);
    for &other in &others {
        show_skull(world, other, player_id);
        show_icons(world, other, player_id);
        show_icons(world, player_id, other);
    }
    show_skull(world, player_id, player_id);
    update_sharing(world, id);
    note_analyzer(world, id);
    let leader = name_of(world, leader);
    let ending = if leader.ends_with('s') { "" } else { "s" };
    let text = format!(
        "You have joined {leader}'{ending} party. Open the party channel to communicate with your companions."
    );
    say(world, player_id, &text);
    true
}

/// C++ `Party::invitePlayer`.
pub fn invite(world: &mut GameWorld, id: PartyId, player: CreatureId) -> bool {
    let Some((lowest, highest)) = level_range(world, id) else {
        return false;
    };
    let Some(party) = world.parties.get_mut(&id) else {
        return false;
    };
    if party.is_invited(player) || !world.players.contains_key(&player) {
        return false;
    }
    let was_empty = party.is_empty();
    party.invites.push(player);
    let leader = party.leader;

    let range = format!("(Share range: {lowest}-{highest}).");
    let mut text =
        format!("{} has been invited to join the party {range}", name_of(world, player));
    if was_empty {
        text.push_str(" Open the party channel to communicate with your members.");
        update_shield(world, leader);
        show_skull(world, leader, leader);
    }
    say(world, leader, &text);
    show_shield(world, leader, player);
    show_shield(world, player, leader);
    let text = format!(
        "{} has invited you to {} party {range}",
        name_of(world, leader),
        pronouns(world, leader).0
    );
    say(world, player, &text);
    true
}

/// C++ `Party::removeInvite`: the last invitation takes an empty party along.
pub fn remove_invite(host: &mut impl Host, party: PartyId, player: CreatureId) -> bool {
    let left_empty = host.with(|world| {
        let state = world.parties.get_mut(&party)?;
        if !state.revoke_invite(player) {
            return None;
        }
        let (leader, empty) = (state.leader, state.is_empty());
        show_shield(world, leader, player);
        show_shield(world, player, leader);
        Some(empty)
    });
    match left_empty.flatten() {
        Some(true) => disband(host, party),
        Some(false) => {}
        None => return false,
    }
    true
}

/// C++ `Party::revokeInvitation`.
pub fn revoke_invitation(world: &mut GameWorld, id: PartyId, player: CreatureId) {
    let Some(leader) = world
        .parties
        .get(&id)
        .filter(|party| party.is_invited(player))
        .map(|party| party.leader)
    else {
        return;
    };
    let own = pronouns(world, leader).0;
    let text = format!("{} has revoked {own} invitation.", name_of(world, leader));
    say(world, player, &text);
    let text = format!("Invitation for {} has been revoked.", name_of(world, player));
    say(world, leader, &text);
    let mut world = world;
    remove_invite(&mut world, id, player);
}

/// C++ `Party::setSharedExperience`, asked by the leader.
pub fn set_shared_experience(world: &mut GameWorld, id: PartyId, active: bool) -> bool {
    let Some(party) = world.parties.get_mut(&id) else {
        return false;
    };
    if party.shared_experience_active == active {
        return true;
    }
    party.shared_experience_active = active;
    let leader = party.leader;
    let status = party_share::party_status(world, id);
    if let Some(party) = world.parties.get_mut(&id) {
        party.shared_experience = active && status == ShareStatus::Ok;
    }
    let text = match active {
        true => status.message(),
        false => "Shared Experience has been deactivated.",
    };
    say(world, leader, text);
    update_all_icons(world, id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;

    fn world_with(names: &[&str]) -> GameWorld {
        let mut world = GameWorld::default();
        for (index, name) in names.iter().enumerate() {
            let id = index as u32 + 1;
            let mut player = Player::new(id, id);
            player.name = (*name).to_string();
            player.level = 100;
            world.players.insert(id, player);
            let mut creature = Creature::new(id, (*name).to_string(), CreatureType::Player);
            creature.position = Position::new(100, 100, 7);
            world.add_creature(creature);
        }
        world
    }

    fn listen(
        world: &mut GameWorld,
        id: CreatureId,
    ) -> tokio::sync::mpsc::UnboundedReceiver<WorldToPlayerMessage> {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(id, sender);
        receiver
    }

    fn texts(from: &mut tokio::sync::mpsc::UnboundedReceiver<WorldToPlayerMessage>) -> Vec<String> {
        let mut texts = Vec::new();
        while let Ok(message) = from.try_recv() {
            if let WorldToPlayerMessage::TextMessage { text, .. } = message {
                texts.push(text.to_string());
            }
        }
        texts
    }

    #[test]
    fn only_invited_players_join() {
        let mut owned = world_with(&["James", "Bob"]);
        let mut world = &mut owned;
        let party = create(world, 1).unwrap();
        assert!(!join(&mut world, party, 2));
        assert!(invite(world, party, 2));
        assert!(!invite(world, party, 2), "invited already");
        let mut bob = listen(world, 2);
        assert!(join(&mut world, party, 2));
        assert_eq!(world.players[&2].party_id, Some(party));
        assert_eq!(
            texts(&mut bob),
            ["You have joined James' party. Open the party channel to communicate with your companions."]
        );
    }

    #[test]
    fn the_first_member_takes_the_place_of_a_leader_who_leaves() {
        let mut owned = world_with(&["Ann", "Bob", "Cid"]);
        let mut world = &mut owned;
        let party = create(world, 1).unwrap();
        for id in [2, 3] {
            invite(world, party, id);
            assert!(join(&mut world, party, id));
        }
        assert!(leave(&mut world, party, 1, false));
        assert_eq!(world.parties[&party].leader, 2);
        assert_eq!(world.parties[&party].members, [2, 3]);
        assert_eq!(world.players[&1].party_id, None);
        assert!(leave(&mut world, party, 2, false));
        assert!(world.parties.is_empty(), "nobody has a party alone");
        assert_eq!(world.players[&3].party_id, None);
        assert!(!leave(&mut world, party, 3, false));
    }

    #[test]
    fn taking_the_only_invitation_back_ends_the_party() {
        let mut owned = world_with(&["Ann", "Bob"]);
        let mut world = &mut owned;
        let party = create(world, 1).unwrap();
        invite(world, party, 2);
        assert!(!remove_invite(&mut world, party, 1));
        assert!(remove_invite(&mut world, party, 2));
        assert!(world.parties.is_empty());
        assert_eq!(world.players[&1].party_id, None);
    }

    #[test]
    fn a_script_can_keep_a_member_but_not_who_logs_out() {
        let lua = crate::lua::environment::create_lua_state().unwrap();
        lua.load("callbacks = { { partyOnLeave = function() return false end } }").exec().unwrap();
        let by_name = lua.create_table().unwrap();
        by_name.set("partyOnLeave", lua.globals().get::<LuaTable>("callbacks").unwrap()).unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name).unwrap();
        let mut owned = world_with(&["Ann", "Bob", "Cid"]);
        owned.lua = Some(crate::game::game::SendLua(lua));
        let mut world = &mut owned;
        let party = create(world, 1).unwrap();
        for id in [2, 3] {
            invite(world, party, id);
            join(&mut world, party, id);
        }
        assert!(!leave(&mut world, party, 2, false));
        assert!(leave(&mut world, party, 2, true));
        assert_eq!(world.parties[&party].members, [1, 3]);
    }
}
