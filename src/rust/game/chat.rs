//! What players say, and the channels they say it in: C++ `Game::playerSay`
//! and `creatures/interactions/chat.cpp`. The channels of the datapack are in
//! `chatchannels/chatchannels.xml`, each one with a script.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use mlua::prelude::*;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::creatures::player::combat_state::{FLAG_CAN_BROADCAST, FLAG_CAN_TALK_RED_PRIVATE};
use crate::game::chat_constants::*;
use crate::game::creature_control::{self, Speech};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::spell_cast::{self, Said};
use crate::game::stance_system::send_packet;
use crate::game::{hit, kv_store::{self, KvValue}, vip};
use crate::lua::creature_events::creature_value;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_GUILD: u8 = 33;
const MESSAGE_PARTY_MANAGEMENT: u8 = 34;
/// 150 ms, as the C++ waits for the client to open the channel.
const MOTD_TICKS: u64 = 3;
const SCRIPTS: &str = "__chat_channels";
/// What a character sees around, and hears.
const VIEW_X: i32 = 8;
const VIEW_Y: i32 = 6;
const GROUP_GAMEMASTER: u8 = 4;

/// C++ `ChannelEvent_t`.
#[derive(Clone, Copy)]
enum ChannelEvent {
    Join = 0,
    Leave = 1,
    Invite = 2,
    Exclude = 3,
}

#[derive(Debug, Default, PartialEq)]
pub struct Channel {
    name: String,
    /// Who is in it is not told.
    public: bool,
    /// The character that opened a private channel, by its number in the database.
    owner: u32,
    members: BTreeSet<CreatureId>,
    invited: BTreeMap<u32, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Guild(u32),
    Party(u32),
    /// Of the datapack.
    Normal(u16),
    Private(u16),
}

impl Place {
    fn id(self) -> u16 {
        match self {
            Self::Guild(_) => CHANNEL_GUILD,
            Self::Party(_) => CHANNEL_PARTY,
            Self::Normal(id) | Self::Private(id) => id,
        }
    }
}

#[derive(Debug, Default)]
pub struct Chat {
    channels: BTreeMap<Place, Channel>,
    /// When each player reads the message of the guild.
    motd: Vec<(u64, CreatureId)>,
}

// ── The channels of the datapack ─────────────────────────────────────────────

fn attributes(tag: &BytesStart) -> HashMap<String, String> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    tag.attributes().flatten().map(|a| (text(a.key.as_ref()), text(&a.value))).collect()
}

/// Each script defines the same functions, so each one gets its own globals.
fn load_script(lua: &Lua, scripts: &LuaTable, id: u16, path: &Path) -> LuaResult<()> {
    let outside = lua.create_table()?;
    outside.set("__index", lua.globals())?;
    let own = lua.create_table()?;
    own.set_metatable(Some(outside));
    let source = std::fs::read(path)?;
    lua.load(source).set_name(format!("@{}", path.display())).set_environment(own.clone()).exec()?;
    scripts.raw_set(id, own)
}

fn read(folder: &Path) -> Result<Vec<(u16, Channel, Option<String>)>> {
    let file = folder.join("chatchannels.xml");
    let source = std::fs::read_to_string(&file).with_context(|| file.display().to_string())?;
    let mut reader = Reader::from_str(&source);
    let mut channels = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Empty(tag) | Event::Start(tag) if tag.name().as_ref() == b"channel" => {
                let mut tag = attributes(&tag);
                let id = tag.get("id").context("a channel without id")?.parse()?;
                let public = tag.get("public").is_some_and(|value| matches!(value.as_str(), "1" | "true" | "yes"));
                let name = tag.remove("name").unwrap_or_default();
                channels.push((id, Channel { name, public, ..Default::default() }, tag.remove("script")));
            }
            Event::Eof => return Ok(channels),
            _ => {}
        }
    }
}

/// C++ `Chat::load`. Whoever is in a channel stays in it.
pub fn load(world: &mut GameWorld, folder: &Path) -> Result<usize> {
    let channels = read(folder)?;
    let count = channels.len();
    if let Some(lua) = world.lua.as_ref() {
        let load = || {
            let scripts = lua.create_table()?;
            for (id, _, script) in &channels {
                if let Some(script) = script {
                    load_script(lua, &scripts, *id, &folder.join("scripts").join(script))?;
                }
            }
            lua.set_named_registry_value(SCRIPTS, scripts)
        };
        load().map_err(|error| anyhow!("{error}"))?;
    }
    for (id, mut channel, _) in channels {
        if let Some(old) = world.chat.channels.remove(&Place::Normal(id)) {
            channel.members = old.members;
        }
        world.chat.channels.insert(Place::Normal(id), channel);
    }
    Ok(count)
}

/// `None` when the channel has no such function.
fn call(world: &GameWorld, place: Place, name: &str, id: CreatureId, more: &[LuaValue]) -> Option<LuaValue> {
    let (Place::Normal(channel), Some(lua)) = (place, world.lua.as_ref()) else { return None };
    let scripts: LuaTable = lua.named_registry_value(SCRIPTS).ok()?;
    let function: LuaFunction = scripts.raw_get::<LuaTable>(channel).ok()?.raw_get(name).ok()?;
    let args = std::iter::once(creature_value(lua, Some(id))).chain(more.iter().cloned());
    let result = function.call(args.collect::<LuaMultiValue>());
    Some(result.unwrap_or_else(|error| {
        tracing::error!("Channel {channel}, {name}: {error:?}");
        LuaValue::Boolean(false)
    }))
}

fn allows(world: &GameWorld, place: Place, name: &str, id: CreatureId) -> bool {
    match call(world, place, name, id, &[]) {
        None => true,
        Some(LuaValue::Boolean(allowed)) => allowed,
        Some(value) => value.as_f64().is_some_and(|number| number != 0.0),
    }
}

// ── Finding a channel ────────────────────────────────────────────────────────

/// C++ `Chat::getChannel`: the channel this number is for the player.
fn channel(world: &GameWorld, id: CreatureId, number: u16) -> Option<Place> {
    let player = world.players.get(&id)?;
    let place = match number {
        CHANNEL_GUILD => Place::Guild(player.guild_id?),
        CHANNEL_PARTY => Place::Party(player.party_id?),
        _ if world.chat.channels.contains_key(&Place::Normal(number)) => Place::Normal(number),
        _ => Place::Private(number),
    };
    let found = world.chat.channels.get(&place)?;
    let guid = player.id;
    match place {
        Place::Normal(_) => allows(world, place, "canJoin", id).then_some(place),
        Place::Private(_) => (found.owner == guid || found.invited.contains_key(&guid)).then_some(place),
        _ => Some(place),
    }
}

/// C++ `Chat::getChannelList`: the guild and the party get theirs here.
fn list(world: &mut GameWorld, id: CreatureId) -> Vec<(u16, String)> {
    let Some(player) = world.players.get(&id) else { return Vec::new() };
    let (guid, premium) = (player.id, player.is_premium());
    let guild = player.guild_id.and_then(|guild| Some((guild, world.guild_system.get(guild)?.name.clone())));
    let party = player.party_id;
    let mut open = |place, name| {
        world.chat.channels.entry(place).or_insert_with(|| Channel { name, ..Default::default() });
    };
    if let Some((guild, name)) = guild {
        open(Place::Guild(guild), name);
    }
    if let Some(party) = party {
        open(Place::Party(party), "Party".into());
    }
    let numbers: BTreeSet<u16> = world.chat.channels.keys().map(|place| place.id()).collect();
    let places = numbers.into_iter().filter_map(|number| channel(world, id, number));
    let mut list: Vec<_> = places.map(|place| (place.id(), world.chat.channels[&place].name.clone())).collect();
    if premium && private_of(world, guid).is_none() {
        list.push((CHANNEL_PRIVATE, "Private Chat Channel".into()));
    }
    list
}

fn private_of(world: &GameWorld, guid: u32) -> Option<Place> {
    let mut channels = world.chat.channels.iter();
    channels.find(|(place, channel)| matches!(place, Place::Private(_)) && channel.owner == guid).map(|(place, _)| *place)
}

fn members(world: &GameWorld, place: Place) -> Vec<CreatureId> {
    world.chat.channels.get(&place).map_or_else(Vec::new, |channel| channel.members.iter().copied().collect())
}

fn tell(world: &GameWorld, place: Place, name: &str, event: ChannelEvent) {
    for member in members(world, place) {
        send_packet(world, member, |msg| send::send_channel_event(msg, place.id(), name, event as u8));
    }
}

// ── Coming and going ─────────────────────────────────────────────────────────

/// C++ `ChatChannel::addUser`.
fn enter(world: &mut GameWorld, id: CreatureId, place: Place) -> bool {
    if members(world, place).contains(&id) || !allows(world, place, "onJoin", id) {
        return false;
    }
    let Some(name) = world.players.get(&id).map(|player| player.name.clone()) else { return false };
    if matches!(place, Place::Guild(_)) {
        world.chat.motd.push((world.tick_count + MOTD_TICKS, id));
    }
    if world.chat.channels.get(&place).is_some_and(|channel| !channel.public) {
        tell(world, place, &name, ChannelEvent::Join);
    }
    world.chat.channels.get_mut(&place).is_some_and(|channel| channel.members.insert(id))
}

/// C++ `ChatChannel::removeUser`.
fn leave(world: &mut GameWorld, id: CreatureId, place: Place) -> bool {
    let Some(channel) = world.chat.channels.get_mut(&place) else { return false };
    if !channel.members.remove(&id) {
        return false;
    }
    let public = channel.public;
    let name = world.players.get(&id).map_or_else(String::new, |player| player.name.clone());
    if !public {
        tell(world, place, &name, ChannelEvent::Leave);
    }
    call(world, place, "onLeave", id, &[]);
    true
}

fn delete_private(world: &mut GameWorld, place: Place) {
    for member in members(world, place) {
        send_packet(world, member, |msg| send::send_close_private(msg, place.id()));
    }
    world.chat.channels.remove(&place);
}

/// C++ `Game::playerOpenChannel`.
pub(crate) fn open(world: &mut GameWorld, id: CreatureId, number: u16) {
    let Some(place) = channel(world, id, number) else { return };
    if !enter(world, id, place) {
        return;
    }
    let channel = &world.chat.channels[&place];
    let member = |id: &CreatureId| world.players.get(id).map(|player| player.name.as_str());
    let members: Vec<&str> = channel.members.iter().filter(|_| !channel.public).filter_map(member).collect();
    let invited: Vec<&str> = channel.invited.values().map(String::as_str).collect();
    send_packet(world, id, |msg| send::send_channel(msg, number, &channel.name, &members, &invited));
}

/// C++ `Game::playerCloseChannel`.
pub(crate) fn close(world: &mut GameWorld, id: CreatureId, number: u16) {
    let Some(place) = channel(world, id, number) else { return };
    let owned = world.players.get(&id).is_some_and(|player| world.chat.channels[&place].owner == player.id);
    if leave(world, id, place) && owned {
        delete_private(world, place);
    }
}

/// Whoever leaves a party or a guild no longer hears it.
pub(crate) fn expel(world: &mut GameWorld, id: CreatureId, place: Place) {
    if let Some(channel) = world.chat.channels.get_mut(&place) {
        channel.members.remove(&id);
        if channel.members.is_empty() {
            world.chat.channels.remove(&place);
        }
    }
}

/// C++ `Chat::removeUserFromAllChannels`.
pub(crate) fn log_out(world: &mut GameWorld, id: CreatureId) {
    let guid = world.players.get(&id).map(|player| player.id);
    for place in world.chat.channels.keys().copied().collect::<Vec<_>>() {
        leave(world, id, place);
        let (Place::Private(_), Some(guid)) = (place, guid) else { continue };
        let Some(channel) = world.chat.channels.get_mut(&place) else { continue };
        channel.invited.remove(&guid);
        if channel.owner == guid {
            delete_private(world, place);
        }
    }
}

pub(crate) fn show_list(world: &mut GameWorld, id: CreatureId) {
    let list = list(world, id);
    let list: Vec<(u16, &str)> = list.iter().map(|(number, name)| (*number, name.as_str())).collect();
    send_packet(world, id, |msg| send::send_channels_dialog(msg, &list));
}

// ── Private channels ─────────────────────────────────────────────────────────

/// C++ `Game::playerCreatePrivateChannel`: one for each premium player.
pub(crate) fn create_private(world: &mut GameWorld, id: CreatureId) {
    let Some(player) = world.players.get(&id).filter(|player| player.is_premium()) else { return };
    let (owner, own_name) = (player.id, player.name.clone());
    if private_of(world, owner).is_some() {
        return;
    }
    let free = |number: &u16| {
        [Place::Normal(*number), Place::Private(*number)].iter().all(|place| !world.chat.channels.contains_key(place))
    };
    let Some(place) = (100..10_000).find(free).map(Place::Private) else { return };
    let name = format!("{own_name}'s Channel");
    let channel = Channel { name: name.clone(), owner, ..Default::default() };
    world.chat.channels.insert(place, channel);
    enter(world, id, place);
    send_packet(world, id, |msg| send::send_create_private_channel(msg, place.id(), &name, &own_name));
}

/// The private channel of the player and somebody else online.
fn guest(world: &GameWorld, id: CreatureId, name: &str) -> Option<(Place, CreatureId)> {
    let place = private_of(world, world.players.get(&id)?.id)?;
    let guest = online(world, name).filter(|guest| *guest != id)?;
    Some((place, guest))
}

fn online(world: &GameWorld, name: &str) -> Option<CreatureId> {
    world.players.iter().find(|(_, player)| player.name.eq_ignore_ascii_case(name)).map(|(id, _)| *id)
}

/// C++ `PrivateChatChannel::invitePlayer`.
pub(crate) fn invite(world: &mut GameWorld, id: CreatureId, name: &str) {
    let Some((place, guest)) = guest(world, id, name) else { return };
    let (host, player) = (&world.players[&id], &world.players[&guest]);
    let (guid, name) = (player.id, player.name.clone());
    let invitation = format!("{} invites you to {} private chat channel.", host.name, hit::pronouns(world, id).0);
    let Some(channel) = world.chat.channels.get_mut(&place) else { return };
    if channel.invited.insert(guid, name.clone()).is_some() {
        return;
    }
    world.send_text_message(guest, MESSAGE_PARTY_MANAGEMENT, &invitation);
    world.send_text_message(id, MESSAGE_PARTY_MANAGEMENT, &format!("{name} has been invited."));
    tell(world, place, &name, ChannelEvent::Invite);
}

/// C++ `PrivateChatChannel::excludePlayer`.
pub(crate) fn exclude(world: &mut GameWorld, id: CreatureId, name: &str) {
    let Some((place, guest)) = guest(world, id, name) else { return };
    let (guid, name) = (world.players[&guest].id, world.players[&guest].name.clone());
    if world.chat.channels.get_mut(&place).is_none_or(|channel| channel.invited.remove(&guid).is_none()) {
        return;
    }
    leave(world, guest, place);
    world.send_text_message(id, MESSAGE_PARTY_MANAGEMENT, &format!("{name} has been excluded."));
    send_packet(world, guest, |msg| send::send_close_private(msg, place.id()));
    tell(world, place, &name, ChannelEvent::Exclude);
}

/// The window to talk with somebody (C++ `Game::playerOpenPrivateChannel`).
pub(crate) fn open_window(world: &mut GameWorld, id: CreatureId, name: &str) {
    if !vip::may_look_up(world, id, name) {
        return;
    }
    let Some((_, name, _)) = vip::find(world, name) else {
        return world.send_text_message(id, MESSAGE_FAILURE, "A player with this name does not exist.");
    };
    if world.players.get(&id).is_some_and(|player| player.name == name) {
        let text = "You cannot set up a private message channel with yourself.";
        return world.send_text_message(id, MESSAGE_FAILURE, text);
    }
    send_packet(world, id, |msg| send::send_open_private_channel(msg, &name));
}

// ── Messages without an author ───────────────────────────────────────────────

/// C++ `ChatChannel::sendToAll`. `false` when there is no such channel.
pub(crate) fn announce(world: &GameWorld, place: Place, kind: u8, text: &str) -> bool {
    for member in members(world, place) {
        send_packet(world, member, |msg| send::send_channel_message(msg, "", kind, place.id(), text));
    }
    world.chat.channels.contains_key(&place)
}

/// Whether the player is in the channel this number is for them.
pub(crate) fn is_in(world: &GameWorld, id: CreatureId, number: u16) -> bool {
    channel(world, id, number).is_some_and(|place| members(world, place).contains(&id))
}

pub(super) fn tell_motd(world: &GameWorld, id: CreatureId, motd: &str) {
    world.send_text_message(id, MESSAGE_GUILD, &format!("Message of the Day: {motd}"));
}

/// Show the message of the guild to who has just opened its channel.
pub(crate) fn process(world: &mut GameWorld) {
    let now = world.tick_count;
    let due: Vec<_> = world.chat.motd.extract_if(.., |(tick, _)| *tick <= now).collect();
    for (_, id) in due {
        let guild = world.players.get(&id).and_then(|player| world.guild_system.get(player.guild_id?));
        if let Some(motd) = guild.map(|guild| guild.motd.as_str()).filter(|motd| !motd.is_empty()) {
            tell_motd(world, id, motd);
        }
    }
}

// ── Speaking ─────────────────────────────────────────────────────────────────

/// C++ `Game::playerSay`.
pub(crate) fn say(world: &mut GameWorld, id: CreatureId, kind: u8, receiver: &str, number: u16, text: &str) {
    const MAX_TEXT: usize = 255;
    // C++ `ProtocolGame::parseSay`.
    let text = text.trim_matches(' ');
    if text.is_empty() || text.chars().count() > MAX_TEXT || is_command_or_spell(world, id, kind, number, text) {
        return;
    }
    let Some(player) = world.players.get(&id) else { return };
    let features = kv_store::scoped("player").scoped(&player.id.to_string()).scoped("features");
    if features.get("mutePlayer").is_some_and(|value| value == KvValue::Bool(true)) {
        return world.send_text_message(id, MESSAGE_FAILURE, "- You have been forbidden to speak.");
    }
    let muted = player.is_muted_seconds(world.tick_count);
    if muted > 0 {
        return world.send_text_message(id, MESSAGE_FAILURE, &format!("You are still muted for {muted} seconds."));
    }
    if text.starts_with('/') && player.is_access() {
        return;
    }
    if kind != TALKTYPE_PRIVATE_PN {
        let tick = world.tick_count;
        let mute = world.players.get_mut(&id).and_then(|player| player.message_buffer_increment(tick));
        if let Some((seconds, _)) = mute {
            world.mute(id, seconds);
            world.send_text_message(id, MESSAGE_FAILURE, &format!("You are muted for {seconds} seconds."));
        }
    }
    world.log_statement(id, receiver, number, text);
    match kind {
        TALKTYPE_SAY => aloud(world, id, kind, text),
        TALKTYPE_WHISPER => whisper(world, id, text),
        TALKTYPE_YELL => yell(world, id, text),
        TALKTYPE_PRIVATE_TO | TALKTYPE_PRIVATE_RED_TO => speak_to(world, id, kind, receiver, text),
        TALKTYPE_CHANNEL_O | TALKTYPE_CHANNEL_Y | TALKTYPE_CHANNEL_R1 => talk(world, id, kind, number, text),
        TALKTYPE_PRIVATE_PN => world.speak_to_npcs(id, text),
        TALKTYPE_BROADCAST => broadcast(world, id, text),
        _ => {}
    }
}

/// C++ `Game::playerSaySpell`: true when nothing is left to say.
fn is_command_or_spell(world: &mut GameWorld, id: CreatureId, kind: u8, number: u16, text: &str) -> bool {
    if text.starts_with(['/', '!']) {
        let (Some(lua), Some(player)) = (world.lua.as_ref(), world.players.get(&id)) else { return false };
        let number = if kind == TALKTYPE_SAY { CHANNEL_DEFAULT } else { number };
        if crate::lua::event_dispatch::dispatch_talkaction(lua, id, text, player.group_id, kind, number) {
            return true;
        }
    }
    let aim = world.players.get(&id).and_then(|player| player.spell_aim_position);
    match spell_cast::say(world, id, text, aim) {
        Said::Nothing => false,
        Said::Refused => true,
        Said::Cast(words) => {
            let emote = crate::config::get_boolean("emoteSpells");
            aloud(world, id, if emote { TALKTYPE_MONSTER_SAY } else { TALKTYPE_SAY }, &words);
            true
        }
    }
}

fn aloud(world: &mut GameWorld, id: CreatureId, kind: u8, text: &str) {
    creature_control::say(world, id, &Speech { kind, text, ghost: false, listener: None, position: None });
    world.npcs_hear(id, kind, text);
}

/// Only who is beside understands it.
fn whisper(world: &mut GameWorld, id: CreatureId, text: &str) {
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else { return };
    for viewer in world.spatial.get_in_range(&at, VIEW_X, VIEW_Y) {
        let Some(seen_from) = world.creatures.get(&viewer).map(|creature| creature.position) else { continue };
        let words = if at.distance_to(&seen_from) <= 1 { text } else { "pspsps" };
        send_speech(world, viewer, id, TALKTYPE_WHISPER, at, words);
    }
    world.npcs_hear(id, TALKTYPE_WHISPER, text);
    world.note_speech(id, TALKTYPE_WHISPER, text, None);
}

/// C++ `Game::playerYell`: every 30 seconds, but for the staff.
fn yell(world: &mut GameWorld, id: CreatureId, text: &str) {
    use crate::game::condition_system::{Condition, ConditionType};
    let Some(player) = world.players.get(&id) else { return };
    if player.level == 1 {
        let text = "You may not yell as long as you are on level 1.";
        return world.send_text_message(id, MESSAGE_FAILURE, text);
    }
    let staff = is_staff(player);
    if world.creatures.get(&id).is_some_and(|c| c.has_active_condition(ConditionType::YellTicks)) {
        return world.send_text_message(id, MESSAGE_FAILURE, "You are exhausted.");
    }
    if !staff {
        world.add_condition(id, Condition::new(ConditionType::YellTicks, 600));
    }
    aloud(world, id, TALKTYPE_YELL, &text.to_uppercase());
}

fn is_staff(player: &crate::creatures::player::Player) -> bool {
    player.group_id >= GROUP_GAMEMASTER
}

fn send_speech(world: &GameWorld, to: CreatureId, speaker: CreatureId, kind: u8, position: Position, text: &str) {
    let Some(player) = world.players.get(&speaker) else { return };
    let message = WorldToPlayerMessage::CreatureSay {
        creature_id: speaker,
        name: player.name.clone(),
        level: player.level as u16,
        speak_type: kind,
        position,
        text: text.to_string(),
    };
    world.send_to_player(to, message);
}

/// C++ `Game::playerSpeakTo`.
fn speak_to(world: &mut GameWorld, id: CreatureId, kind: u8, receiver: &str, text: &str) {
    const NOT_ONLINE: &str = "A player with this name is not online.";
    let (Some(player), Some(to)) = (world.players.get(&id), online(world, receiver)) else {
        return world.send_text_message(id, MESSAGE_FAILURE, NOT_ONLINE);
    };
    let red = kind == TALKTYPE_PRIVATE_RED_TO && (player.has_flag(FLAG_CAN_TALK_RED_PRIVATE) || is_staff(player));
    let sees_ghosts = player.is_access();
    let kind = if red { TALKTYPE_PRIVATE_RED_FROM } else { TALKTYPE_PRIVATE_FROM };
    send_speech(world, to, id, kind, Position::default(), text);
    world.note_speech(id, kind, text, Some(to));
    let receiver = &world.players[&to];
    let answer = match receiver.ghost_mode && !sees_ghosts {
        true => NOT_ONLINE.to_string(),
        false => format!("Message sent to {}.", receiver.name),
    };
    world.send_text_message(id, MESSAGE_FAILURE, &answer);
}

/// C++ `Game::playerBroadcastMessage`.
fn broadcast(world: &GameWorld, id: CreatureId, text: &str) {
    let Some(player) = world.players.get(&id).filter(|player| player.has_flag(FLAG_CAN_BROADCAST)) else { return };
    tracing::info!("{} broadcasted: {text}", player.name);
    for &to in world.players.keys() {
        send_speech(world, to, id, TALKTYPE_BROADCAST, Position::default(), text);
    }
}

/// C++ `Chat::talkToChannel`: the script of the channel has the last word.
fn talk(world: &GameWorld, id: CreatureId, kind: u8, number: u16, text: &str) {
    const RANK_MEMBER: u32 = 1;
    let Some(place) = channel(world, id, number) else { return };
    let Some(player) = world.players.get(&id) else { return };
    let mut kind = match place {
        Place::Guild(_) if player.guild_rank.is_some_and(|rank| rank > RANK_MEMBER) => TALKTYPE_CHANNEL_O,
        Place::Guild(_) | Place::Party(_) => TALKTYPE_CHANNEL_Y,
        _ => kind,
    };
    if let Some(lua) = world.lua.as_ref() {
        let words = lua.create_string(text).map_or(LuaValue::Nil, LuaValue::String);
        match call(world, place, "onSpeak", id, &[LuaValue::Integer(i64::from(kind)), words]) {
            None | Some(LuaValue::Boolean(true)) => {}
            Some(LuaValue::Integer(changed)) => kind = changed as u8,
            Some(LuaValue::Number(changed)) => kind = changed as u8,
            Some(_) => return,
        }
    }
    let members = members(world, place);
    if !members.contains(&id) {
        return;
    }
    let message = WorldToPlayerMessage::ChannelMessage {
        name: player.name.clone(),
        level: player.level as u16,
        speak_type: kind,
        channel_id: number,
        text: text.to_string(),
    };
    for member in members {
        world.send_to_player(member, message.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use tokio::sync::mpsc::UnboundedReceiver;

    const ANA: CreatureId = 1;
    const BIA: CreatureId = 2;
    const GAMEMASTER_CHANNEL: u16 = 8;

    type Screen = UnboundedReceiver<WorldToPlayerMessage>;

    fn world() -> (GameWorld, [Screen; 2]) {
        let mut world = GameWorld::default();
        let screens = [(ANA, "Ana", 100), (BIA, "Bia", 103)].map(|(id, name, x)| {
            let mut creature = Creature::new(id, name.into(), CreatureType::Player);
            creature.position = Position::new(x, 100, 7);
            world.add_creature(creature);
            let mut player = Player::new(id, id);
            (player.name, player.level, player.premium_ends) = (name.into(), 20, i64::MAX);
            world.players.insert(id, player);
            let (sender, screen) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(id, sender);
            screen
        });
        assert_eq!(load(&mut world, Path::new("data/chatchannels")).unwrap(), 8);
        (world, screens)
    }

    /// Kind and text of what the player reads, and the first byte of the other packets.
    fn seen(screen: &mut Screen) -> Vec<(u8, String)> {
        std::iter::from_fn(|| screen.try_recv().ok())
            .map(|message| match message {
                WorldToPlayerMessage::TextMessage { message_type, text } => (message_type, text),
                WorldToPlayerMessage::CreatureSay { speak_type, text, .. }
                | WorldToPlayerMessage::ChannelMessage { speak_type, text, .. } => (speak_type, text),
                WorldToPlayerMessage::RawMessage { data } => (data[0], String::new()),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn packet(kind: u8) -> (u8, String) {
        (kind, String::new())
    }

    #[test]
    fn the_text_is_trimmed_and_has_a_limit() {
        let (mut world, [mut ana, _bia]) = world();
        for text in ["   ", &"a".repeat(256)] {
            say(&mut world, ANA, TALKTYPE_SAY, "", 0, text);
            assert_eq!(seen(&mut ana), []);
        }
        say(&mut world, ANA, TALKTYPE_SAY, "", 0, " hello ");
        assert_eq!(seen(&mut ana), [(TALKTYPE_SAY, "hello".to_string())]);
    }

    #[test]
    fn unknown_names_are_not_looked_up_one_after_the_other() {
        let (mut world, [mut ana, _bia]) = world();
        for text in ["A player with this name does not exist.", "You are exhausted."] {
            open_window(&mut world, ANA, "Nobody");
            assert_eq!(seen(&mut ana), [(MESSAGE_FAILURE, text.to_string())]);
        }
        vip::add(&mut world, ANA, "Nobody");
        assert_eq!(seen(&mut ana), [(MESSAGE_FAILURE, "You are exhausted.".to_string())]);
        // Who is in the game needs no lookup.
        open_window(&mut world, ANA, "Bia");
        assert_eq!(seen(&mut ana).len(), 1);
    }

    #[test]
    fn only_who_is_beside_understands_a_whisper() {
        let (mut world, [mut ana, mut bia]) = world();
        say(&mut world, ANA, TALKTYPE_WHISPER, "", 0, "secret");
        assert_eq!(seen(&mut ana), [(TALKTYPE_WHISPER, "secret".into())]);
        assert_eq!(seen(&mut bia), [(TALKTYPE_WHISPER, "pspsps".into())]);
    }

    #[test]
    fn a_channel_is_heard_by_who_opened_it() {
        let (mut world, [mut ana, mut bia]) = world();
        open(&mut world, ANA, CHANNEL_WORLD);
        assert_eq!(seen(&mut ana), [packet(0xAC)]);
        say(&mut world, BIA, TALKTYPE_CHANNEL_Y, "", CHANNEL_WORLD, "not in it");
        say(&mut world, ANA, TALKTYPE_CHANNEL_Y, "", CHANNEL_WORLD, "hello");
        assert_eq!(seen(&mut ana), [(TALKTYPE_CHANNEL_Y, "hello".into())]);
        assert!(seen(&mut bia).is_empty());
        close(&mut world, ANA, CHANNEL_WORLD);
        say(&mut world, ANA, TALKTYPE_CHANNEL_Y, "", CHANNEL_WORLD, "gone");
        assert!(seen(&mut ana).is_empty());
    }

    #[test]
    fn a_private_channel_is_for_who_was_invited() {
        let (mut world, [mut ana, mut bia]) = world();
        create_private(&mut world, ANA);
        create_private(&mut world, ANA);
        assert_eq!(seen(&mut ana), [packet(0xB2)], "one for each player");
        open(&mut world, BIA, 100);
        assert!(seen(&mut bia).is_empty());

        invite(&mut world, ANA, "bia");
        invite(&mut world, ANA, "bia");
        open(&mut world, BIA, 100);
        assert_eq!(seen(&mut ana), [(34, "Bia has been invited.".into()), packet(0xF3), packet(0xF3)]);
        let invited = (34, "Ana invites you to his private chat channel.".into());
        assert_eq!(seen(&mut bia), [invited, packet(0xAC)]);

        exclude(&mut world, ANA, "Bia");
        assert_eq!(seen(&mut ana), [packet(0xF3), (34, "Bia has been excluded.".into()), packet(0xF3)]);
        assert_eq!(seen(&mut bia), [packet(0xB3)]);
        close(&mut world, ANA, 100);
        assert!(!world.chat.channels.contains_key(&Place::Private(100)));
    }

    #[test]
    fn who_leaves_the_game_leaves_the_channels() {
        let (mut world, [_, mut bia]) = world();
        create_private(&mut world, ANA);
        invite(&mut world, ANA, "Bia");
        open(&mut world, BIA, 100);
        seen(&mut bia);
        log_out(&mut world, ANA);
        assert_eq!(seen(&mut bia), [packet(0xF3), packet(0xB3)]);
        assert!(world.chat.channels.values().all(|channel| channel.members.is_empty()));
    }

    #[test]
    fn the_scripts_say_who_joins_and_in_which_colour() {
        let (mut world, [mut ana, _]) = world();
        world.lua = Some(crate::game::game::SendLua(crate::lua::create_lua_state().unwrap()));
        load(&mut world, Path::new("data/chatchannels")).unwrap();
        let lua = world.lua.as_ref().unwrap();
        let scripts: LuaTable = lua.named_registry_value(SCRIPTS).unwrap();
        for (number, function) in [(GAMEMASTER_CHANNEL, "canJoin"), (CHANNEL_HELP, "onSpeak")] {
            assert!(scripts.raw_get::<LuaTable>(number).unwrap().raw_get::<LuaFunction>(function).is_ok());
        }
        let own: LuaTable = scripts.raw_get(GAMEMASTER_CHANNEL).unwrap();
        own.raw_set("canJoin", lua.create_function(|_, _: LuaMultiValue| Ok(false)).unwrap()).unwrap();
        let own: LuaTable = scripts.raw_get(CHANNEL_WORLD).unwrap();
        own.raw_set("onSpeak", lua.create_function(|_, _: LuaMultiValue| Ok(TALKTYPE_CHANNEL_O)).unwrap()).unwrap();
        open(&mut world, ANA, GAMEMASTER_CHANNEL);
        assert!(seen(&mut ana).is_empty());
        open(&mut world, ANA, CHANNEL_WORLD);
        talk(&world, ANA, TALKTYPE_CHANNEL_Y, CHANNEL_WORLD, "hello");
        assert_eq!(seen(&mut ana), [packet(0xAC), (TALKTYPE_CHANNEL_O, "hello".into())]);
    }

    #[test]
    fn staff_only_broadcasts() {
        let (mut world, [mut ana, mut bia]) = world();
        say(&mut world, ANA, TALKTYPE_BROADCAST, "", 0, "listen");
        assert!(seen(&mut bia).is_empty());
        world.players.get_mut(&ANA).unwrap().group_flags = FLAG_CAN_BROADCAST;
        say(&mut world, ANA, TALKTYPE_BROADCAST, "", 0, "listen");
        assert_eq!(seen(&mut bia), [(TALKTYPE_BROADCAST, "listen".into())]);
        assert_eq!(seen(&mut ana).len(), 1);
    }

    #[test]
    fn a_private_message_is_confirmed() {
        let (mut world, [mut ana, mut bia]) = world();
        say(&mut world, ANA, TALKTYPE_PRIVATE_TO, "bia", 0, "hi");
        say(&mut world, ANA, TALKTYPE_PRIVATE_TO, "Nobody", 0, "hi");
        assert_eq!(seen(&mut bia), [(TALKTYPE_PRIVATE_FROM, "hi".into())]);
        let answers = ["Message sent to Bia.", "A player with this name is not online."];
        assert_eq!(seen(&mut ana), answers.map(|text| (21, text.to_string())));
    }
}
