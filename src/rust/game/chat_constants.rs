//! Chat-related protocol constants.
//!
//! Channel IDs and TalkType values used by chat handlers in `game.rs` and
//! by send/parse helpers. The runtime channel state lives in
//! `GameWorld::channels: HashMap<u16, HashSet<CreatureId>>`; there is no
//! separate `ChatSystem` struct (the previous `chat_system.rs` module was
//! removed in sessao 61 — its `ChatSystem` type was never wired up to the
//! runtime, all production logic lives in `game.rs::handle_open_channel`,
//! `handle_say`, etc.).
//!
//! Maps to C++ `src/creatures/interactions/chat.hpp` constants and
//! `src/utils/const.hpp` SpeakClasses enum.

/// Default channel IDs — must match data/chatchannels/chatchannels.xml
/// AND the C++ const.hpp values for CHANNEL_GUILD/CHANNEL_PARTY.
///
/// chatchannels.xml defines: 2=Tutor, 3=World Chat, 4=English Chat,
/// 5=Advertising, 6=Advertising-Rookgaard, 7=Help, 8=Gamemaster,
/// 11=Guild Leaders.
///
/// C++ const.hpp: CHANNEL_GUILD = 0, CHANNEL_PARTY = 1.
/// C++ dummyPrivate uses id 0xFFFF.
pub const CHANNEL_GUILD: u16 = 0; // C++ CHANNEL_GUILD = 0x00
pub const CHANNEL_PARTY: u16 = 1; // C++ CHANNEL_PARTY = 0x01
pub const CHANNEL_TUTOR: u16 = 2; // chatchannels.xml id=2
pub const CHANNEL_WORLD: u16 = 3; // chatchannels.xml id=3
pub const CHANNEL_ENGLISH: u16 = 4; // chatchannels.xml id=4
pub const CHANNEL_ADVERTISING: u16 = 5; // chatchannels.xml id=5
pub const CHANNEL_ADVERTISING_ROOK: u16 = 6; // chatchannels.xml id=6
pub const CHANNEL_HELP: u16 = 7; // chatchannels.xml id=7
pub const CHANNEL_GAMEMASTER: u16 = 8; // chatchannels.xml id=8
pub const CHANNEL_GUILD_LEADERS: u16 = 11; // chatchannels.xml id=11
/// Trade channels — not in chatchannels.xml but referenced by game.rs.
/// Using IDs that don't conflict with XML-defined channels.
pub const CHANNEL_TRADE: u16 = 10; // Trade (not in current XML)
pub const CHANNEL_TRADE_ROOK: u16 = 13; // Trade - Rookgaard (not in XML)
pub const CHANNEL_RL_CHAT: u16 = 14; // RL Chat (not in XML)
pub const CHANNEL_GAME: u16 = 0xFFFF; // Local/default (not a real channel)
/// Private channels start at this ID and increment.
pub const CHANNEL_PRIVATE_START: u16 = 0x8000;
/// Backward compat aliases — DO NOT use CHANNEL_GUILD_BASE for new code.
/// C++ does not have a GUILD_BASE offset; guild channel is always id=0.
pub const CHANNEL_GUILD_BASE: u16 = 0x4000;

// ── C++ TalkType constants ─────────────────────────────────────────────────
// These match the C++ SpeakClasses enum used in 0x96 (Say) and 0xAA
// (CreatureSay) packets.  The values are protocol-level, NOT internal IDs.
/// Normal say (visible to nearby players).
pub const TALKTYPE_SAY: u8 = 1;
/// Whisper (shorter range).
pub const TALKTYPE_WHISPER: u8 = 2;
/// Yell (longer range, uppercased).
pub const TALKTYPE_YELL: u8 = 3;
/// Private message FROM sender (shown to receiver as incoming message).
/// In C++: TALKTYPE_PRIVATE_FROM = 4.
pub const TALKTYPE_PRIVATE_FROM: u8 = 4;
/// Private message TO target (sender confirmation echo).
/// In C++: TALKTYPE_PRIVATE_TO = 5.
pub const TALKTYPE_PRIVATE_TO: u8 = 5;
/// Channel message (yellow).
pub const TALKTYPE_CHANNEL_Y: u8 = 7;
/// Channel message (orange, operator).
pub const TALKTYPE_CHANNEL_O: u8 = 8;
/// NPC speech: player -> NPC private (client sends this to talk to NPC).
/// In C++: TALKTYPE_PRIVATE_NP = 10.
pub const TALKTYPE_PRIVATE_NP: u8 = 10;
/// NPC speech: NPC -> player private (server sends this for NPC replies).
/// In C++: TALKTYPE_PRIVATE_PN = 12.
pub const TALKTYPE_PRIVATE_PN: u8 = 12;
/// Channel message (red, moderator).
pub const TALKTYPE_CHANNEL_R1: u8 = 14;
/// Words above a creature, in orange.
pub const TALKTYPE_MONSTER_SAY: u8 = 36;
