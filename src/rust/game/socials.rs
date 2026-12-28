//! Socials window: 0x81 from the client, 0x74 (`FriendSystemData`) back.
//!
//! C++ side: `protocolgame_socials.cpp` and `ProtocolGame::sendSocialBadges`.

use crate::creatures::player::player::Player;
use crate::database::socials::{self, Change, Relation, SocialCharacter, SocialEntry};
use crate::enums::creature::{PlayerSex, VocationType};
use crate::game::advanced_systems::{get_player_badges, BADGE_DEFS, TITLE_DEFS};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::kv_store::{self, now_seconds, KvScope, KvValue};
use crate::network::message::NetworkMessage;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::send_cyclopedia_character_no_data;
use crate::utils::definitions::CreatureId;
use tracing::warn;

const MAX_PROFILE_CHARACTERS: usize = 32;
const INFO_INSPECTION: u8 = 9;

/// `SocialData`: second byte of the answer.
const DATA_ERROR: u8 = 0;
const DATA_NEW_INVITATION: u8 = 1;
const DATA_FRIENDS: u8 = 2;
const DATA_INVITATIONS: u8 = 3;
const DATA_BLOCKED: u8 = 4;
const DATA_PROFILE: u8 = 5;
const DATA_BADGES: u8 = 6;
const DATA_NEW_FRIEND: u8 = 7;
const DATA_SETTINGS: u8 = 8;

/// What the client asks for with 0x81.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Request {
    List { data: u8 },
    Change { change: Change, other: u32 },
    Profile { account: u32 },
    Search { name: String },
    Badges,
    ShowBadge { id: u32, visible: bool },
    Title { id: u8 },
    Settings,
    SetSettings { group: u8, privacy: Privacy },
}

/// What a group of friends (0 = everybody else) sees of the account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Privacy {
    character: bool,
    account: bool,
    inspect: bool,
}

impl Privacy {
    const ALL: Self = Self { character: true, account: true, inspect: true };

    fn scope(account: u32) -> KvScope {
        kv_store::scoped("social-settings").scoped(&account.to_string())
    }

    fn load(account: u32, group: u8) -> Self {
        let mask = Self::scope(account)
            .get(&group.to_string())
            .and_then(|value| value.as_f64())
            .unwrap_or_default() as u8;
        Self { character: mask & 1 != 0, account: mask & 2 != 0, inspect: mask & 4 != 0 }
    }

    fn save(self, account: u32, group: u8) {
        let mask =
            i64::from(self.character) | i64::from(self.account) << 1 | i64::from(self.inspect) << 2;
        Self::scope(account).set(&group.to_string(), KvValue::Int(mask));
    }
}

/// `None` for an unknown action, a short packet or a value out of range.
fn parse(action: u8, data: Vec<u8>, character: u32) -> Option<Request> {
    let mut msg = NetworkMessage::from_bytes(data);
    let flag = |msg: &mut NetworkMessage| match msg.read_u8() {
        Ok(value @ 0..=1) => Some(value == 1),
        _ => None,
    };
    Some(match action {
        0..=2 => Request::List { data: action + DATA_FRIENDS },
        3..=8 | 10 => {
            let other = msg.read_u32().ok()?;
            let change = match action {
                3 => Change::Invite { character },
                4 => Change::Accept { group: msg.read_u8().ok()? },
                5 => Change::Decline,
                6 => Change::Cancel,
                7 => Change::Block,
                8 => Change::Unblock,
                _ => Change::SetGroup { group: msg.read_u8().ok()? },
            };
            Request::Change { change, other }
        }
        9 => Request::Profile { account: msg.read_u32().ok()? },
        11 => Request::Search { name: msg.read_string().ok()? },
        12 => Request::Badges,
        13 => Request::ShowBadge { id: msg.read_u32().ok()?, visible: flag(&mut msg)? },
        14 => Request::Title { id: msg.read_u8().ok()? },
        15 => Request::Settings,
        16 => Request::SetSettings {
            group: msg.read_u8().ok().filter(|group| *group < 4)?,
            privacy: Privacy {
                character: flag(&mut msg)?,
                account: flag(&mut msg)?,
                inspect: flag(&mut msg)?,
            },
        },
        _ => return None,
    })
}

fn title_name(player: &Player) -> &'static str {
    TITLE_DEFS
        .iter()
        .find(|title| title.id == player.current_title_id)
        .map_or("", |title| match player.sex {
            PlayerSex::Female => title.female_name,
            PlayerSex::Male => title.male_name,
        })
}

/// World, vocation, level and outfit, or nothing of it when it is private.
struct Details<'a> {
    world: &'a str,
    vocation: &'a str,
    level: u16,
    outfit: (u16, [u8; 5]),
}

impl<'a> Details<'a> {
    fn of(character: &'a SocialCharacter, visible: bool) -> Self {
        if !visible {
            return Self { world: "", vocation: "", level: 0, outfit: Default::default() };
        }
        Self {
            world: &character.world,
            vocation: VocationType::from_u16(character.vocation.into()).name(),
            level: character.level,
            outfit: character.outfit,
        }
    }

    fn write_outfit(&self, msg: &mut OutputMessage) {
        let (look_type, parts) = self.outfit;
        msg.write_u16(look_type);
        if look_type == 0 {
            msg.write_u16(0);
        } else {
            parts.iter().for_each(|part| msg.write_u8(*part));
        }
    }
}

fn begin(data: u8) -> OutputMessage {
    let mut msg = OutputMessage::new();
    msg.write_u8(0x74);
    msg.write_u8(data);
    msg
}

fn badge_scope(account: u32) -> KvScope {
    kv_store::scoped("account").scoped(&account.to_string()).scoped("badge-visibility")
}

impl GameWorld {
    fn send_social(&self, player_id: CreatureId, msg: OutputMessage) {
        let data = msg.as_bytes().to_vec();
        self.send_to_player(player_id, WorldToPlayerMessage::RawMessage { data });
    }

    /// An online character that others may know about.
    fn visible_player(&self, guid: u32) -> Option<&Player> {
        let id = self.guid_to_cid.get(&guid)?;
        self.players.get(id).filter(|player| !player.ghost_mode)
    }

    pub(crate) fn handle_friend_system_action(
        &mut self,
        player_id: CreatureId,
        action: u8,
        data: Vec<u8>,
    ) {
        let Some(player) = self.players.get(&player_id) else { return };
        let account = player.account_id;
        let Some(request) = parse(action, data, player.id) else { return };
        match request {
            Request::List { data } => self.send_social_list(player_id, account, data),
            Request::Change { change, other } => {
                self.change_social_relation(player_id, account, other, change);
            }
            Request::Profile { account: other } => {
                self.send_social_profile(player_id, account, other, None);
            }
            Request::Search { name } => {
                self.send_social_profile(player_id, account, 0, Some(&name));
            }
            Request::Badges => self.send_social_badges(player_id),
            Request::ShowBadge { id, visible } => {
                if get_player_badges(player).iter().any(|(badge, _)| *badge == id) {
                    badge_scope(account).set(&id.to_string(), KvValue::Bool(visible));
                }
                self.send_social_badges(player_id);
            }
            Request::Title { id } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.current_title_id = id;
                }
                self.send_cyclopedia_character_base_information(player_id);
            }
            Request::Settings => self.send_social_settings(player_id, account),
            Request::SetSettings { group, privacy } => {
                privacy.save(account, group);
                self.send_social_settings(player_id, account);
            }
        }
    }

    fn change_social_relation(
        &self,
        player_id: CreatureId,
        account: u32,
        other: u32,
        change: Change,
    ) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let now = now_seconds() as u32;
        let changed = handle
            .block_on(socials::change(pool, change, account, other, now))
            .unwrap_or_else(|e| {
                warn!("Socials change failed: {e}");
                false
            });
        if !changed {
            let mut msg = begin(DATA_ERROR);
            msg.write_u8(1);
            msg.write_string("This Socials action could not be completed.");
            return self.send_social(player_id, msg);
        }
        let notice = match change {
            Change::Invite { .. } => Some(DATA_NEW_INVITATION),
            Change::Accept { .. } => Some(DATA_NEW_FRIEND),
            _ => None,
        };
        for (&id, player) in &self.players {
            if player.account_id != account && player.account_id != other {
                continue;
            }
            for data in [DATA_FRIENDS, DATA_INVITATIONS, DATA_BLOCKED] {
                self.send_social_list(id, player.account_id, data);
            }
            if let Some(notice) = notice.filter(|_| player.account_id == other) {
                self.send_social(id, begin(notice));
            }
        }
    }

    fn send_social_list(&self, player_id: CreatureId, account: u32, data: u8) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let mut entries = match handle.block_on(socials::entries(pool, account)) {
            Ok(entries) => entries,
            Err(e) => return warn!("Socials list failed: {e}"),
        };
        entries.retain(|entry| match data {
            DATA_FRIENDS => entry.relation.friends(),
            DATA_INVITATIONS => entry.relation.inviter != 0,
            _ => entry.relation.side(account).blocked,
        });
        let own_name = self.players.get(&player_id).map_or("", |player| player.name.as_str());

        let mut msg = begin(data);
        msg.write_u16(entries.len() as u16);
        for entry in &entries {
            match data {
                DATA_FRIENDS => self.write_friend(&mut msg, account, entry),
                DATA_INVITATIONS => write_invitation(&mut msg, account, own_name, entry),
                _ => {
                    msg.write_u32(entry.character.account);
                    msg.write_string(&entry.character.name);
                    msg.write_u32(entry.relation.side(account).block_date);
                }
            }
        }
        self.send_social(player_id, msg);
    }

    fn write_friend(&self, msg: &mut OutputMessage, account: u32, entry: &SocialEntry) {
        let SocialEntry { character, relation, .. } = entry;
        let group = relation.side(character.account).group;
        let shown = Privacy::load(character.account, group).character;
        let online = self.visible_player(character.id).filter(|_| shown);
        let details = Details::of(character, shown);
        msg.write_u32(character.account);
        msg.write_u32(character.id);
        msg.write_string(&character.name);
        msg.write_string(online.map_or("", title_name));
        msg.write_string(details.world);
        msg.write_string(details.vocation);
        msg.write_u16(details.level);
        details.write_outfit(msg);
        msg.write_u8(relation.side(account).group);
        msg.write_u32(character.account);
    }

    fn send_social_settings(&self, player_id: CreatureId, account: u32) {
        let mut msg = begin(DATA_SETTINGS);
        msg.write_u8(4);
        for group in 0..4 {
            let privacy = Privacy::load(account, group);
            msg.write_u8(group);
            msg.write_u8(privacy.character.into());
            msg.write_u8(privacy.account.into());
            msg.write_u8(privacy.inspect.into());
        }
        self.send_social(player_id, msg);
    }

    fn send_social_badges(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let owned = get_player_badges(player);
        let visibility = badge_scope(player.account_id);
        let mut msg = begin(DATA_BADGES);
        msg.write_u8(BADGE_DEFS.len() as u8);
        for badge in BADGE_DEFS {
            let id = u32::from(badge.id);
            let unlocked = owned.iter().any(|(own, _)| *own == id);
            let visible = visibility.get(&id.to_string()) == Some(KvValue::Bool(true));
            msg.write_u32(id);
            msg.write_string(badge.name);
            msg.write_string(&badge.description());
            msg.write_u8(unlocked.into());
            msg.write_u8((unlocked && visible).into());
        }
        self.send_social(player_id, msg);
    }

    /// Profile of an account, or of the one that owns the character `name`.
    fn send_social_profile(
        &self,
        player_id: CreatureId,
        account: u32,
        other: u32,
        name: Option<&str>,
    ) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let load = async {
            let found = match name {
                Some(name) => socials::find_character(pool, name).await?,
                None => None,
            };
            let other = found.as_ref().map_or(other, |character| character.account);
            let relation = socials::relation(pool, account, other).await?;
            let own = other == account;
            let known = own || found.is_some() || !relation.is_empty();
            let characters = if other != 0 && known && !relation.side(other).blocked {
                socials::account_characters(pool, other, MAX_PROFILE_CHARACTERS as u32).await?
            } else {
                Vec::new()
            };
            anyhow::Ok((found, relation, characters))
        };
        let (found, relation, characters) = match handle.block_on(load) {
            Ok(loaded) => loaded,
            Err(e) => return warn!("Socials profile failed: {e}"),
        };
        self.send_social(player_id, self.social_profile(account, found, &relation, characters));
    }

    fn social_profile(
        &self,
        account: u32,
        found: Option<SocialCharacter>,
        relation: &Relation,
        mut characters: Vec<SocialCharacter>,
    ) -> OutputMessage {
        let other = characters.first().map_or(0, |character| character.account);
        let own = other == account;
        let privacy = match other {
            0 => Privacy::default(),
            _ if own => Privacy::ALL,
            _ => Privacy::load(other, relation.side(other).group),
        };

        let mut msg = begin(DATA_PROFILE);
        msg.write_u32(other);
        msg.write_u8((own || relation.friends() || relation.inviter != 0).into());
        msg.write_u8(relation.side(account).blocked.into());
        msg.write_u8(privacy.account.into());
        if privacy.account {
            let online = characters.iter().find_map(|character| self.visible_player(character.id));
            msg.write_u8(online.is_some().into());
            msg.write_u32(characters.first().map_or(0, |character| character.last_login));
            msg.write_u8(online.is_some_and(Player::is_premium).into());
            msg.write_string(""); // Loyalty title.
            msg.write_u8(0); // Public badges.
        }

        // Private: only the name that was asked for. Otherwise the searched
        // character shows even when it is not among the first ones.
        let mut main = characters.first().map(|character| character.id);
        if let Some(found) = found.filter(|_| other != 0) {
            if !privacy.character {
                main = Some(found.id);
                characters = vec![found];
            } else if characters.iter().all(|character| character.id != found.id) {
                *characters.last_mut().expect("the account has characters") = found;
            }
        } else if !privacy.character {
            characters.truncate(1);
        }
        msg.write_u8(characters.len() as u8);
        for character in &characters {
            let online = self.visible_player(character.id).filter(|_| privacy.character);
            let details = Details::of(character, privacy.character);
            msg.write_u32(character.id);
            msg.write_string(&character.name);
            msg.write_u8((main == Some(character.id)).into());
            msg.write_string(online.map_or("", title_name));
            msg.write_string(details.world);
            msg.write_string(details.vocation);
            msg.write_u16(details.level);
            msg.write_u8(online.is_some().into());
            details.write_outfit(&mut msg);
        }
        msg
    }

    /// Cyclopedia inspection of somebody else: the target decides who may look.
    pub(crate) fn inspect_social_character(&self, player_id: CreatureId, guid: u32) {
        const NOT_FOUND: u8 = 1;
        const NOT_ALLOWED: u8 = 3;
        let refuse = |error| {
            let mut msg = OutputMessage::new();
            send_cyclopedia_character_no_data(&mut msg, INFO_INSPECTION, error);
            self.send_social(player_id, msg);
        };
        let Some(account) = self.players.get(&player_id).map(|player| player.account_id) else {
            return;
        };
        let Some(target) = self.visible_player(guid) else { return refuse(NOT_FOUND) };
        let other = target.account_id;
        if account != other {
            let Some((pool, handle)) = Self::db_context() else { return refuse(NOT_ALLOWED) };
            let allowed = handle.block_on(socials::relation(pool, account, other)).is_ok_and(|relation| {
                !relation.side(account).blocked
                    && !relation.side(other).blocked
                    && Privacy::load(other, relation.side(other).group).inspect
            });
            if !allowed {
                return refuse(NOT_ALLOWED);
            }
        }
        self.send_character_inspection(player_id, target);
    }
}

fn write_invitation(msg: &mut OutputMessage, account: u32, own_name: &str, entry: &SocialEntry) {
    let SocialEntry { character, relation, inviter_name } = entry;
    let own = relation.inviter == account;
    let inviter = match (inviter_name.as_str(), own) {
        ("", true) => own_name,
        ("", false) => &character.name,
        (name, _) => name,
    };
    msg.write_u8(own.into());
    msg.write_u32(character.account);
    msg.write_string(&character.name);
    msg.write_string(""); // Title of the main character.
    msg.write_string(inviter);
    msg.write_u32(relation.invite_date);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(id: u32, account: u32, name: &str) -> SocialCharacter {
        SocialCharacter {
            id,
            account,
            name: name.into(),
            world: "World".into(),
            vocation: 4,
            level: 50,
            last_login: 77,
            outfit: (128, [1, 2, 3, 4, 0]),
        }
    }

    #[test]
    fn requests_are_checked() {
        let bytes = |parts: &[&[u8]]| parts.concat();
        let account = 7u32.to_le_bytes();
        assert_eq!(parse(1, vec![], 5), Some(Request::List { data: DATA_INVITATIONS }));
        assert_eq!(
            parse(3, account.to_vec(), 5),
            Some(Request::Change { change: Change::Invite { character: 5 }, other: 7 })
        );
        assert_eq!(
            parse(10, bytes(&[&account, &[2]]), 5),
            Some(Request::Change { change: Change::SetGroup { group: 2 }, other: 7 })
        );
        assert_eq!(parse(4, account.to_vec(), 5), None, "no group");
        assert_eq!(parse(13, bytes(&[&account, &[2]]), 5), None);
        assert_eq!(parse(14, vec![9], 5), Some(Request::Title { id: 9 }));
        assert_eq!(parse(16, vec![4, 0, 0, 0], 5), None);
        let privacy = Privacy { character: true, account: false, inspect: true };
        assert_eq!(
            parse(16, vec![3, 1, 0, 1], 5),
            Some(Request::SetSettings { group: 3, privacy })
        );
        assert_eq!(parse(17, vec![0; 8], 5), None);
    }

    #[test]
    fn a_private_profile_shows_only_the_name() {
        let world = GameWorld::default();
        let relation = Relation::new(900_001, 900_002);
        let characters = vec![character(1, 900_002, "Main"), character(2, 900_002, "Alt")];
        let found = Some(characters[1].clone());
        let msg = world.social_profile(900_001, found, &relation, characters);
        let mut expected = begin(DATA_PROFILE);
        expected.write_u32(900_002);
        [0, 0, 0, 1].iter().for_each(|byte| expected.write_u8(*byte));
        expected.write_u32(2);
        expected.write_string("Alt");
        expected.write_u8(1);
        for _ in 0..3 {
            expected.write_string("");
        }
        expected.write_u16(0);
        expected.write_u8(0);
        expected.write_u32(0); // No outfit.
        assert_eq!(msg.as_bytes(), expected.as_bytes());
    }

    #[test]
    fn an_unknown_account_is_an_empty_profile() {
        let world = GameWorld::default();
        let msg = world.social_profile(1, None, &Relation::new(1, 0), Vec::new());
        assert_eq!(msg.as_bytes(), [0x74, 5, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn own_profile_is_complete() {
        let world = GameWorld::default();
        let characters = vec![character(1, 3, "Main")];
        let msg = world.social_profile(3, None, &Relation::new(3, 3), characters);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[2..9], [3, 0, 0, 0, 1, 0, 1]);
        // Offline, last login, not premium, no loyalty title, no badges.
        assert_eq!(bytes[9..18], [0, 77, 0, 0, 0, 0, 0, 0, 0]);
        assert!(bytes.windows(6).any(|part| part == b"Knight"));
    }
}
