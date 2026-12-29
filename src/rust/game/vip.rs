//! The VIP list and its groups (C++ `PlayerVIP`).
//!
//! List and groups belong to the account. The client numbers the groups from 1
//! to 8; the database knows them by account and name.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use anyhow::Result;
use sqlx::mysql::MySqlPool;

use crate::creatures::player::player::ActionDelay;
use crate::creatures::player::{groups, Player};
use crate::database::queries;
use crate::game::game::GameWorld;
use crate::game::stance_system::send_packet;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const MESSAGE_FAILURE: u8 = 21;
const FLAG_SPECIAL_VIP: u64 = 1 << 31;
const MAX_ENTRIES: usize = 200;
const MAX_NAME: usize = 25;

/// `VipStatus_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VipStatus {
    Offline = 0,
    Online = 1,
    /// Dead and not back yet.
    Pending = 2,
    Training = 3,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VipEntry {
    pub name: String,
    pub description: String,
    pub icon: u32,
    pub notify: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VipGroup {
    pub id: u8,
    pub name: String,
    pub customizable: bool,
    pub members: BTreeSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct VipList {
    pub entries: BTreeMap<u32, VipEntry>,
    pub groups: Vec<VipGroup>,
}

impl VipList {
    pub fn contains(&self, guid: u32) -> bool {
        self.entries.contains_key(&guid)
    }

    /// `None` when the name is taken or there is no number left.
    pub fn add_group(&mut self, name: &str, customizable: bool) -> Option<&mut VipGroup> {
        let id = (1..=8).find(|id| self.groups.iter().all(|group| group.id != *id))?;
        if self.groups.iter().any(|group| group.name == name) {
            return None;
        }
        self.groups.push(VipGroup { id, name: name.into(), customizable, members: BTreeSet::new() });
        self.groups.last_mut()
    }

    fn groups_of(&self, guid: u32) -> Vec<u8> {
        self.groups.iter().filter(|group| group.members.contains(&guid)).map(|group| group.id).collect()
    }
}

fn max_entries(player: &Player) -> usize {
    let of_group = player.group().map_or(0, |group| group.max_vip_entries as usize);
    match of_group {
        0 if player.is_premium() => 100,
        0 => 20,
        _ => of_group.min(MAX_ENTRIES),
    }
}

/// Write to the database without holding the world.
fn write<F>(what: &'static str, query: impl FnOnce(MySqlPool) -> F)
where
    F: Future<Output = Result<()>> + Send + 'static,
{
    let Some((pool, handle)) = GameWorld::db_context() else { return };
    let query = query(pool.clone());
    handle.spawn(async move {
        if let Err(e) = query.await {
            tracing::error!("VIP list, {what}: {e:#}");
        }
    });
}

fn status_of(world: &GameWorld, viewer: CreatureId, guid: u32) -> VipStatus {
    let staff = world.players.get(&viewer).is_some_and(|player| player.is_access());
    match world.guid_to_cid.get(&guid).and_then(|id| world.players.get(id)) {
        Some(friend) if friend.ghost_mode && !staff => VipStatus::Offline,
        Some(friend) if friend.dead => VipStatus::Pending,
        Some(friend) if friend.is_training => VipStatus::Training,
        Some(_) => VipStatus::Online,
        None => VipStatus::Offline,
    }
}

fn send_entry(world: &GameWorld, id: CreatureId, guid: u32) {
    let Some(vip) = world.players.get(&id).map(|player| &player.vip) else { return };
    let Some(entry) = vip.entries.get(&guid) else { return };
    let status = status_of(world, id, guid) as u8;
    let VipEntry { name, description, icon, notify } = entry;
    send_packet(world, id, |msg| {
        send::send_vip(msg, guid, name, description, *icon, *notify, status, &vip.groups_of(guid));
    });
}

fn send_groups(world: &GameWorld, id: CreatureId) {
    let Some(player) = world.players.get(&id) else { return };
    let groups: Vec<_> =
        player.vip.groups.iter().map(|group| (group.id, group.name.as_str(), group.customizable)).collect();
    // Eight for who has premium: five of their own and the three of everybody.
    let limit = if player.is_premium() { 8 } else { 0 };
    send_packet(world, id, |msg| send::send_vip_groups(msg, &groups, limit));
}

/// The whole list, on login.
pub(crate) fn send_all(world: &GameWorld, id: CreatureId) {
    send_groups(world, id);
    for &guid in world.players.get(&id).into_iter().flat_map(|player| player.vip.entries.keys()) {
        send_entry(world, id, guid);
    }
}

/// Tell the friends of a player how it is now. `news` also says that it came or left.
pub(crate) fn tell_friends(world: &GameWorld, id: CreatureId, status: VipStatus, news: bool) {
    let Some(player) = world.players.get(&id) else { return };
    for (&friend, other) in &world.players {
        let unseen = player.ghost_mode && !other.is_access() && status != VipStatus::Offline;
        if friend == id || unseen || !other.vip.contains(player.id) {
            continue;
        }
        send_packet(world, friend, |msg| send::send_updated_vip_status(msg, player.id, status as u8));
        let news = match status {
            VipStatus::Online if news => format!("{} has logged in.", player.name),
            VipStatus::Offline if news => format!("{} has logged out.", player.name),
            _ => continue,
        };
        world.send_text_message(friend, MESSAGE_FAILURE, &news);
    }
}

/// Whether the website lists the player as online.
pub(crate) fn save_online(world: &GameWorld, id: CreatureId, online: bool) {
    let Some(guid) = world.players.get(&id).map(|player| player.id) else { return };
    write("online status", |pool| async move { queries::set_player_online(&pool, guid, online).await });
}

/// Whoever trains with an exercise weapon shows it in the list.
pub(crate) fn set_training(world: &mut GameWorld, id: CreatureId, training: bool) {
    let Some(player) = world.players.get_mut(&id).filter(|player| player.is_training != training) else {
        return;
    };
    player.is_training = training;
    let status = if training { VipStatus::Training } else { VipStatus::Online };
    tell_friends(world, id, status, false);
}

/// Whether the player may ask for a name now. The game waits for the database
/// when nobody online has it, so one lookup does not follow another at once.
pub(crate) fn may_look_up(world: &mut GameWorld, id: CreatureId, name: &str) -> bool {
    if world.players.values().any(|player| player.name.eq_ignore_ascii_case(name)) {
        return true;
    }
    let may = world.can_do_action(id, ActionDelay::NameLookup);
    if may {
        world.start_action_delay(id, ActionDelay::NameLookup);
    }
    may
}

pub(crate) fn find(world: &GameWorld, name: &str) -> Option<(u32, String, bool)> {
    if let Some(player) = world.players.values().find(|player| player.name.eq_ignore_ascii_case(name)) {
        return Some((player.id, player.name.clone(), player.has_flag(FLAG_SPECIAL_VIP)));
    }
    let (pool, handle) = GameWorld::db_context()?;
    let row = handle.block_on(queries::find_player_for_vip(pool, name));
    let (guid, name, group) = row.map_err(|e| tracing::error!("VIP list, {name}: {e:#}")).ok()??;
    let special = groups::group(group).is_some_and(|group| group.flags & FLAG_SPECIAL_VIP != 0);
    Some((guid, name, special))
}

/// C++ `Game::playerRequestAddVip`.
pub(crate) fn add(world: &mut GameWorld, id: CreatureId, name: &str) {
    if name.len() > MAX_NAME || !world.can_do_action(id, ActionDelay::Ui) {
        return;
    }
    if !may_look_up(world, id, name) {
        return;
    }
    let refuse = |world: &GameWorld, text: &str| world.send_text_message(id, MESSAGE_FAILURE, text);
    let Some((guid, name, special)) = find(world, name) else {
        return refuse(world, "A player with this name does not exist.");
    };
    let Some(player) = world.players.get_mut(&id) else { return };
    if special && !player.has_flag(FLAG_SPECIAL_VIP) {
        return refuse(world, "You can not add this player");
    }
    if player.vip.entries.len() >= max_entries(player) {
        refuse(world, "You cannot add more buddies.");
    } else if player.vip.contains(guid) {
        refuse(world, "This player is already in your list.");
    } else {
        player.vip.entries.insert(guid, VipEntry { name, ..Default::default() });
        let account = player.account_id;
        write("add", move |pool| async move { queries::add_vip(&pool, account as i32, guid as i32).await });
        send_entry(world, id, guid);
    }
    world.start_action_delay(id, ActionDelay::Ui);
}

pub(crate) fn remove(world: &mut GameWorld, id: CreatureId, guid: u32) {
    if !world.can_do_action(id, ActionDelay::Ui) {
        return;
    }
    let Some(player) = world.players.get_mut(&id) else { return };
    if player.vip.entries.remove(&guid).is_some() {
        player.vip.groups.iter_mut().for_each(|group| {
            group.members.remove(&guid);
        });
        let account = player.account_id;
        write("remove", move |pool| async move { queries::remove_vip(&pool, account as i32, guid as i32).await });
    }
    world.start_action_delay(id, ActionDelay::Ui);
}

/// What the client sends of an entry that was edited.
#[derive(Debug, Clone)]
pub struct VipEdit {
    pub guid: u32,
    pub description: String,
    pub icon: u32,
    pub notify: bool,
    pub groups: Vec<u8>,
}

pub(crate) fn edit(world: &mut GameWorld, id: CreatureId, edit: VipEdit) {
    if !world.can_do_action(id, ActionDelay::Ui) {
        return;
    }
    let Some(player) = world.players.get_mut(&id) else { return };
    if let Some(entry) = player.vip.entries.get_mut(&edit.guid) {
        entry.description.clone_from(&edit.description);
        (entry.icon, entry.notify) = (edit.icon, edit.notify);
        let mut names = Vec::new();
        for group in &mut player.vip.groups {
            group.members.remove(&edit.guid);
            if edit.groups.contains(&group.id) {
                group.members.insert(edit.guid);
                names.push(group.name.clone());
            }
        }
        let account = player.account_id;
        write("edit", move |pool| async move { queries::edit_vip(&pool, account, &edit, &names).await });
    }
    world.start_action_delay(id, ActionDelay::Ui);
}

/// C++ `parseVipGroupActions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VipGroupAction {
    Add { name: String },
    Rename { id: u8, name: String },
    Remove { id: u8 },
}

pub(crate) fn change_group(world: &mut GameWorld, id: CreatureId, action: VipGroupAction) {
    let taken = "A group with this name already exists. Please choose another name.";
    let Some(player) = world.players.get_mut(&id) else { return };
    let account = player.account_id;
    let used = |name: &str| player.vip.groups.iter().any(|group| group.name == name);
    match action {
        VipGroupAction::Add { name } | VipGroupAction::Rename { name, .. } if used(&name) => {
            return world.send_text_message(id, MESSAGE_FAILURE, taken);
        }
        VipGroupAction::Add { name } => {
            if player.vip.add_group(&name, true).is_none() {
                return;
            }
            write("new group", move |pool| async move { queries::add_vip_group(&pool, account, &name).await });
        }
        VipGroupAction::Rename { id, name } => {
            let Some(group) = player.vip.groups.iter_mut().find(|group| group.id == id) else { return };
            let old = std::mem::replace(&mut group.name, name.clone());
            group.customizable = true;
            write("rename", move |pool| async move { queries::rename_vip_group(&pool, account, &old, &name).await });
        }
        VipGroupAction::Remove { id } => {
            let Some(index) = player.vip.groups.iter().position(|group| group.id == id) else { return };
            let VipGroup { name, .. } = player.vip.groups.remove(index);
            write("group", move |pool| async move { queries::remove_vip_group(&pool, account, &name).await });
        }
    }
    send_groups(world, id);
}
