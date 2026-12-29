//! Numbers of the chat: channels and C++ `SpeakClasses`.

pub const CHANNEL_GUILD: u16 = 0;
pub const CHANNEL_PARTY: u16 = 1;
/// Of `data/chatchannels/chatchannels.xml`.
pub const CHANNEL_WORLD: u16 = 3;
pub const CHANNEL_HELP: u16 = 7;
/// What is said out loud, not in a channel.
pub const CHANNEL_DEFAULT: u16 = 0xFFFE;
/// Opens a private channel.
pub const CHANNEL_PRIVATE: u16 = 0xFFFF;

pub const TALKTYPE_SAY: u8 = 1;
pub const TALKTYPE_WHISPER: u8 = 2;
pub const TALKTYPE_YELL: u8 = 3;
pub const TALKTYPE_PRIVATE_FROM: u8 = 4;
pub const TALKTYPE_PRIVATE_TO: u8 = 5;
/// Yellow.
pub const TALKTYPE_CHANNEL_Y: u8 = 7;
/// Orange.
pub const TALKTYPE_CHANNEL_O: u8 = 8;
/// A player to an NPC.
pub const TALKTYPE_PRIVATE_PN: u8 = 12;
pub const TALKTYPE_BROADCAST: u8 = 13;
/// Red.
pub const TALKTYPE_CHANNEL_R1: u8 = 14;
pub const TALKTYPE_PRIVATE_RED_FROM: u8 = 15;
pub const TALKTYPE_PRIVATE_RED_TO: u8 = 16;
/// Words above a creature, in orange.
pub const TALKTYPE_MONSTER_SAY: u8 = 36;
