//! NPC entity and NPC type definitions.
//!
//! Maps to C++ `src/creatures/npcs/`.

pub mod dialogue;
pub mod npc;

pub use dialogue::{DialogueManager, DialogueState, DIALOGUE_TIMEOUT_TICKS};
pub use npc::{Npc, NpcShop, NpcTradeState, ShopItem, DEFAULT_NPC_CURRENCY_ID};
