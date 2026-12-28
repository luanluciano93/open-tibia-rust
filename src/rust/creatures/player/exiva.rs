//! Who may find the player with the "Find Person" spell, and the panel of the
//! client that sets it (0xCA in both directions).
//!
//! C++ side: `Player::canExiva` and `ProtocolGame::parseExivaRestrictions`.

use anyhow::Result;
use sqlx::MySqlPool;

use crate::creatures::player::Player;
use crate::database::queries;
use crate::game::game::GameWorld;
use crate::game::kv_store::{self, KvScope, KvValue};
use crate::game::stance_system::send_packet;
use crate::network::message::NetworkMessage;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::view_context::WorldType;
use crate::utils::definitions::CreatureId;

/// Keys of the choices in the key-value store, in the order of the packet.
const CHOICES: [&str; 6] = [
    "allowAll",
    "allowOwnGuild",
    "allowOwnParty",
    "allowVipList",
    "allowPlayerWhitelist",
    "allowGuildWhitelist",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExivaRestrictions {
    pub all: bool,
    pub own_guild: bool,
    pub own_party: bool,
    pub vip_list: bool,
    pub player_whitelist: bool,
    pub guild_whitelist: bool,
    /// Database ids.
    pub players: Vec<u32>,
    pub guilds: Vec<u32>,
}

impl Default for ExivaRestrictions {
    fn default() -> Self {
        Self::with_choices([false, true, true, true, true, true])
    }
}

/// Names that go in and out of a whitelist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// What the client asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExivaRequest {
    pub choices: [bool; 6],
    pub players: Changes,
    pub guilds: Changes,
}

impl ExivaRequest {
    pub fn read(msg: &mut NetworkMessage) -> Result<Self> {
        let mut choices = [false; 6];
        for choice in &mut choices {
            *choice = msg.read_u8()? != 0;
        }
        let mut names = || -> Result<Vec<String>> {
            let count = msg.read_u16()?;
            (0..count).map(|_| msg.read_string()).collect()
        };
        Ok(Self {
            choices,
            players: Changes { added: names()?, removed: names()? },
            guilds: Changes { added: names()?, removed: names()? },
        })
    }
}

impl ExivaRestrictions {
    fn with_choices(choices: [bool; 6]) -> Self {
        let [all, own_guild, own_party, vip_list, player_whitelist, guild_whitelist] = choices;
        Self {
            all,
            own_guild,
            own_party,
            vip_list,
            player_whitelist,
            guild_whitelist,
            players: Vec::new(),
            guilds: Vec::new(),
        }
    }

    fn choices(&self) -> [bool; 6] {
        [
            self.all,
            self.own_guild,
            self.own_party,
            self.vip_list,
            self.player_whitelist,
            self.guild_whitelist,
        ]
    }

    pub fn load(guid: u32) -> Self {
        let scope = scope(guid);
        let mut choices = Self::default().choices();
        for (choice, key) in choices.iter_mut().zip(CHOICES) {
            match scope.get(key) {
                Some(KvValue::Bool(value)) => *choice = value,
                Some(value) => *choice = value.as_f64().is_some_and(|value| value != 0.0),
                None => {}
            }
        }
        let ids = |key: &str| match scope.get(key) {
            Some(KvValue::Array(ids)) => {
                ids.iter().filter_map(KvValue::as_f64).map(|id| id as u32).collect()
            }
            _ => Vec::new(),
        };
        Self {
            players: ids("playerWhitelist"),
            guilds: ids("guildWhitelist"),
            ..Self::with_choices(choices)
        }
    }

    fn save(&self, guid: u32) {
        let scope = scope(guid);
        for (value, key) in self.choices().into_iter().zip(CHOICES) {
            scope.set(key, KvValue::Bool(value));
        }
        let ids = |ids: &[u32]| {
            KvValue::Array(ids.iter().map(|id| KvValue::Int(i64::from(*id))).collect())
        };
        scope.set("playerWhitelist", ids(&self.players));
        scope.set("guildWhitelist", ids(&self.guilds));
    }

    /// `seeker` may find `target`, whose restrictions these are.
    fn allows(&self, seeker: &Player, target: &Player) -> bool {
        let same = |a: Option<u32>, b: Option<u32>| a.is_some() && a == b;
        self.all
            || (self.own_guild && same(seeker.guild_id, target.guild_id))
            || (self.own_party && same(seeker.party_id, target.party_id))
            || (self.vip_list && target.vip_list.contains(&seeker.id))
            || (self.guild_whitelist
                && seeker.guild_id.is_some_and(|guild| self.guilds.contains(&guild)))
            || (self.player_whitelist && self.players.contains(&seeker.id))
    }
}

fn scope(guid: u32) -> KvScope {
    kv_store::scoped("player").scoped(&guid.to_string()).scoped("exiva-restrictions")
}

/// The restrictions count in this world, and the client shows its button.
pub fn enabled() -> bool {
    WorldType::from_config() == WorldType::NoPvp
        || !crate::config::get_boolean("exivaRestrictionsOnlyOptionalWorlds")
}

/// C++ `Player::canExiva`: false also when nobody online has this name.
pub fn can_find(world: &GameWorld, seeker: CreatureId, name: &str) -> bool {
    !enabled() || is_open_to(world, seeker, name)
}

fn is_open_to(world: &GameWorld, seeker: CreatureId, name: &str) -> bool {
    let target = world.logged_characters.get(&name.trim().to_lowercase());
    let target = target.and_then(|id| world.players.get(id));
    let seeker = world.players.get(&seeker);
    seeker.zip(target).is_some_and(|(seeker, target)| target.exiva.allows(seeker, target))
}

fn write(msg: &mut OutputMessage, choices: [bool; 6], players: &Changes, guilds: &Changes) {
    msg.write_u8(0xCA);
    for choice in choices {
        msg.write_u8(choice.into());
    }
    for names in [&players.added, &players.removed, &guilds.added, &guilds.removed] {
        msg.write_u16(names.len() as u16);
        for name in names {
            msg.write_string(name);
        }
    }
}

/// The whole whitelists, for the login.
pub async fn send_all(msg: &mut OutputMessage, pool: &MySqlPool, exiva: &ExivaRestrictions) -> Result<()> {
    let mut players = Changes::default();
    for guid in &exiva.players {
        players.added.push(queries::get_player_name(pool, *guid).await?.unwrap_or_default());
    }
    let mut guilds = Changes::default();
    for guild in &exiva.guilds {
        let guild = queries::load_guild(pool, *guild as i32).await?;
        guilds.added.push(guild.map(|guild| guild.name).unwrap_or_default());
    }
    write(msg, exiva.choices(), &players, &guilds);
    Ok(())
}

/// Apply `names` to the whitelist and return the ones that made a difference.
/// Only the first `limit` names are looked up, as each one may ask the database.
fn change(
    whitelist: &mut Vec<u32>,
    names: &Changes,
    limit: usize,
    lookup: impl Fn(&str) -> Option<u32>,
) -> Changes {
    let mut done = Changes::default();
    for name in names.added.iter().take(limit) {
        if whitelist.len() >= limit {
            break;
        }
        if let Some(id) = lookup(name).filter(|id| !whitelist.contains(id)) {
            whitelist.push(id);
            done.added.push(name.clone());
        }
    }
    for name in names.removed.iter().take(limit) {
        let index = lookup(name).and_then(|id| whitelist.iter().position(|listed| *listed == id));
        if let Some(index) = index {
            whitelist.remove(index);
            done.removed.push(name.clone());
        }
    }
    done
}

/// C++ `ProtocolGame::parseExivaRestrictions`. C++ ignores the panel exactly in
/// the optional worlds with the restrictions on everywhere, where the button
/// is shown; here it works wherever the button is.
pub fn update(world: &mut GameWorld, id: CreatureId, request: &ExivaRequest) {
    if !enabled() {
        return;
    }
    let Some(player) = world.players.get(&id) else { return };
    let limit = usize::try_from(crate::config::get_integer("maxExivaWhitelist")).unwrap_or(0);
    let mut exiva = ExivaRestrictions {
        players: player.exiva.players.clone(),
        guilds: player.exiva.guilds.clone(),
        ..ExivaRestrictions::with_choices(request.choices)
    };
    let players = change(&mut exiva.players, &request.players, limit, |name| {
        let online = world.logged_characters.get(&name.to_lowercase());
        if let Some(player) = online.and_then(|id| world.players.get(id)) {
            return Some(player.id);
        }
        let (pool, handle) = GameWorld::db_context()?;
        handle.block_on(queries::find_player_id(pool, name)).unwrap_or_else(|error| {
            tracing::error!("Exiva whitelist: {error}");
            None
        })
    });
    let guilds = change(&mut exiva.guilds, &request.guilds, limit, |name| {
        world.guild_system.find_by_name(name).map(|guild| guild.id)
    });
    exiva.save(player.id);
    send_packet(world, id, |msg| write(msg, exiva.choices(), &players, &guilds));
    if let Some(player) = world.players.get_mut(&id) {
        player.exiva = exiva;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn each_choice_opens_its_own_way() {
        let (mut seeker, mut target) = (Player::new(1, 1), Player::new(2, 2));
        let only = |index: usize| {
            let mut choices = [false; 6];
            choices[index] = true;
            ExivaRestrictions { players: vec![1], guilds: vec![9], ..ExivaRestrictions::with_choices(choices) }
        };
        let open = |seeker: &Player, target: &Player| {
            std::array::from_fn::<_, 6, _>(|index| only(index).allows(seeker, target))
        };
        // Neither a guild nor a party in common counts when there is none.
        assert_eq!(open(&seeker, &target), [true, false, false, false, true, false]);
        seeker.guild_id = Some(9);
        target.guild_id = Some(8);
        seeker.party_id = Some(3);
        target.party_id = Some(3);
        target.vip_list.insert(1);
        assert_eq!(open(&seeker, &target), [true, false, true, true, true, true]);
        target.guild_id = Some(9);
        assert!(only(1).allows(&seeker, &target));
        assert!(!ExivaRestrictions::with_choices([false; 6]).allows(&seeker, &target));
    }

    #[test]
    fn only_who_is_online_can_be_found() {
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        world.players.insert(1, Player::new(1, 1));
        world.players.insert(2, Player::new(2, 2));
        world.logged_characters.insert("knight".into(), 2);
        assert!(!is_open_to(&world, 1, "Knight"), "a stranger");
        world.players.get_mut(&2).unwrap().vip_list.insert(1);
        assert!(is_open_to(&world, 1, "Knight"));
        assert!(!is_open_to(&world, 1, "Nobody"));
    }

    #[test]
    fn a_whitelist_takes_what_exists_up_to_its_limit() {
        let ids = |name: &str| ["a", "b", "c", "d"].iter().position(|known| *known == name).map(|i| i as u32);
        let mut list = vec![0];
        let asked = Changes { added: names(&["a", "nobody", "b"]), removed: names(&["a", "c"]) };
        let done = change(&mut list, &asked, 3, ids);
        assert_eq!(done, Changes { added: names(&["b"]), removed: names(&["a"]) });
        assert_eq!(list, [1]);

        let asked = Changes { added: names(&["c", "d", "a"]), removed: Vec::new() };
        change(&mut list, &asked, 2, ids);
        assert_eq!(list, [1, 2], "full");
    }

    #[test]
    fn restrictions_come_back_from_the_store() {
        const GUID: u32 = 990_002;
        kv_store::init();
        assert_eq!(ExivaRestrictions::load(GUID), ExivaRestrictions::default());
        let exiva = ExivaRestrictions {
            players: vec![5, 6],
            guilds: vec![7],
            ..ExivaRestrictions::with_choices([true, false, true, false, true, false])
        };
        exiva.save(GUID);
        assert_eq!(ExivaRestrictions::load(GUID), exiva);
    }

    #[test]
    fn the_answer_has_the_layout_of_the_request() {
        let request = ExivaRequest {
            choices: [false, true, false, true, false, true],
            players: Changes { added: names(&["Bob"]), removed: Vec::new() },
            guilds: Changes { added: Vec::new(), removed: names(&["Red"]) },
        };
        let mut msg = OutputMessage::new();
        write(&mut msg, request.choices, &request.players, &request.guilds);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[..9], [0xCA, 0, 1, 0, 1, 0, 1, 1, 0]);
        let mut read = NetworkMessage::from_bytes(bytes[1..].to_vec());
        assert_eq!(ExivaRequest::read(&mut read).unwrap(), request);
    }
}
