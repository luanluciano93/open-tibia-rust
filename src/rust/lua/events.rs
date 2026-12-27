//! Lua event system — creature events, move events, callbacks.
//!
//! Maps to C++ `src/lua/creature/creatureevent.hpp`,
//! `src/lua/callbacks/event_callback.hpp`, etc.

/// Creature event types (matches C++ CreatureEventType_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CreatureEventType {
    None = 0,
    Login = 1,
    Logout = 2,
    Think = 3,
    PrepareDeath = 4,
    Death = 5,
    Kill = 6,
    Advance = 7,
    ModalWindow = 8,
    TextEdit = 9,
    HealthChange = 10,
    ManaChange = 11,
    ExtendedOpcode = 12,
}

/// Move event types (matches C++ MoveEvent_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MoveEventType {
    StepIn = 0,
    StepOut = 1,
    Equip = 2,
    Deequip = 3,
    AddItem = 4,
    RemoveItem = 5,
    AddItemTile = 6,
    RemoveItemTile = 7,
}

/// Global event types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GlobalEventType {
    None = 0,
    Timer = 1,
    Startup = 2,
    Shutdown = 3,
    Record = 4,
    PeriodChange = 5,
    OnThink = 6,
    Save = 7,
}

/// Registered Lua event.
#[derive(Debug, Clone)]
pub struct LuaEvent {
    pub name: String,
    pub script_name: String,
    pub event_type: CreatureEventType,
    pub loaded: bool,
}

/// Event callback registration.
#[derive(Debug, Clone)]
pub struct EventCallback {
    pub name: String,
    pub callback_type: u8,
    pub script_id: u32,
}

/// Event manager — tracks all registered Lua events.
pub struct EventManager {
    pub creature_events: Vec<LuaEvent>,
    pub move_events: Vec<(MoveEventType, String)>,
    pub global_events: Vec<(GlobalEventType, String)>,
    pub callbacks: Vec<EventCallback>,
}

impl EventManager {
    pub fn new() -> Self {
        Self {
            creature_events: Vec::new(),
            move_events: Vec::new(),
            global_events: Vec::new(),
            callbacks: Vec::new(),
        }
    }

    pub fn register_creature_event(&mut self, event: LuaEvent) {
        self.creature_events.push(event);
    }

    pub fn get_events_by_type(&self, event_type: CreatureEventType) -> Vec<&LuaEvent> {
        self.creature_events
            .iter()
            .filter(|e| e.event_type == event_type && e.loaded)
            .collect()
    }
}

impl Default for EventManager {
    fn default() -> Self {
        Self::new()
    }
}
