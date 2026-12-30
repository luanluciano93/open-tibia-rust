//! What each client already has of its own things, to send only what changes:
//! the slots of the inventory and the windows of the containers.

use std::collections::HashMap;

use parking_lot::Mutex;

use crate::game::container_windows::is_on_screen;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::{self, ContainerMark};
use crate::utils::definitions::CreatureId;

/// A window as it was written, in pieces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Window {
    /// From the container up to the number of items.
    pub head: Vec<u8>,
    pub total: u16,
    pub first: u16,
    pub items: Vec<Vec<u8>>,
    /// After the items.
    pub tail: Vec<u8>,
}

impl Window {
    fn write(&self, cid: u8, msg: &mut OutputMessage) {
        msg.write_u8(0x6E);
        msg.write_u8(cid);
        msg.write_bytes(&self.head);
        msg.write_u16(self.total);
        msg.write_u16(self.first);
        msg.write_u8(self.items.len() as u8);
        self.items.iter().for_each(|item| msg.write_bytes(item));
        msg.write_bytes(&self.tail);
    }

    /// The changes of items that lead from this window to `now`, in the order of
    /// C++; `None` when the client needs the whole window.
    fn changes_to(&self, cid: u8, now: &Self) -> Option<OutputMessage> {
        let same_window = (&self.head, self.first, &self.tail) == (&now.head, now.first, &now.tail);
        if !same_window || now.first != 0 {
            return None;
        }
        let mut msg = OutputMessage::new();
        let mut write = |opcode: u8, slot: usize, item: &[u8]| {
            msg.write_u8(opcode);
            msg.write_u8(cid);
            msg.write_u16(slot as u16);
            msg.write_bytes(item);
        };
        let (before, after) = (&self.items, &now.items);
        let differs = (0..before.len().min(after.len())).find(|&slot| before[slot] != after[slot]);
        if self.total == now.total {
            for (slot, item) in after.iter().enumerate().filter(|&(slot, item)| before.get(slot) != Some(item)) {
                write(0x71, slot, item);
            }
        } else if now.total == self.total + 1 && after.get(1..)? == &before[..after.len() - 1] {
            write(0x70, 0, &after[0]);
        } else if self.total == now.total + 1 {
            let slot = differs.unwrap_or(before.len() - 1);
            let shown = before.len() - 1;
            if before[slot + 1..] != after[slot..shown] {
                return None;
            }
            // The item of the next page that comes into view.
            write(0x72, slot, after.get(shown).map_or(&[0, 0], Vec::as_slice));
        } else {
            return None;
        }
        Some(msg)
    }
}

#[derive(Debug, Default)]
struct Screen {
    slots: HashMap<u8, Option<Vec<u8>>>,
    windows: HashMap<u8, Window>,
    /// Something carried may have changed since `carried` and `managed` were told.
    changed: bool,
    carried: Option<Vec<((u16, u8), u32)>>,
    managed: Option<Vec<(u8, u16, u16)>>,
}

#[derive(Debug, Default)]
pub struct Shown(Mutex<HashMap<CreatureId, Screen>>);

fn item_bytes(item: &Item, mark: ContainerMark) -> Vec<u8> {
    let mut msg = OutputMessage::new();
    send::add_marked_item(&mut msg, item, mark);
    msg.as_bytes().to_vec()
}

impl Shown {
    pub fn forget(&self, id: CreatureId) {
        self.0.lock().remove(&id);
    }

    fn note_change(&self, id: CreatureId) {
        if let Some(screen) = self.0.lock().get_mut(&id) {
            screen.changed = true;
        }
    }

    /// `window` was sent whole, or its changes were.
    fn keep(&self, id: CreatureId, cid: u8, window: Window) {
        self.0.lock().entry(id).or_default().windows.insert(cid, window);
    }

    fn window(&self, id: CreatureId, cid: u8) -> Option<Window> {
        self.0.lock().get(&id)?.windows.get(&cid).cloned()
    }

    fn change(&self, id: CreatureId, cid: u8, change: impl FnOnce(&mut Window)) {
        if let Some(window) = self.0.lock().get_mut(&id).and_then(|screen| screen.windows.get_mut(&cid)) {
            change(window);
        }
    }

    fn close(&self, id: CreatureId, cid: u8) {
        if let Some(screen) = self.0.lock().get_mut(&id) {
            screen.windows.remove(&cid);
        }
    }
}

impl GameWorld {
    /// What the player carries, by which the client knows what its action bars can use, and the
    /// containers of quick loot. C++ tells them with each item that comes or goes.
    pub(crate) fn tell_carried(&self) {
        let changed: Vec<CreatureId> = {
            let screens = self.shown.0.lock();
            screens.iter().filter(|(_, screen)| screen.changed).map(|(id, _)| *id).collect()
        };
        changed.into_iter().for_each(|id| self.tell_carried_to(id));
    }

    pub(crate) fn tell_carried_to(&self, id: CreatureId) {
        let Some(player) = self.players.get(&id) else {
            self.shown.forget(id);
            return;
        };
        let carried = Some(player.carried_by_tier().into_iter().collect());
        let managed = player.managed_containers();
        let (new_carried, new_managed) = {
            let mut screens = self.shown.0.lock();
            let screen = screens.entry(id).or_default();
            let new = (screen.carried != carried, screen.managed.as_ref() != Some(&managed));
            (screen.changed, screen.carried, screen.managed) = (false, carried, Some(managed.clone()));
            new
        };
        if new_carried {
            crate::game::login_state::send_carried_ids(self, id);
        }
        if new_managed {
            let mut msg = OutputMessage::new();
            send::send_loot_containers(&mut msg, player.quickloot_fallback != 0, &managed);
            self.send_raw(id, &msg);
        }
    }

    /// Follow a change in the windows and the slots; the items of the player go
    /// with the marks of quick loot, that only the world knows.
    pub(crate) fn track_shown(&self, id: CreatureId, message: WorldToPlayerMessage) -> WorldToPlayerMessage {
        use WorldToPlayerMessage as M;
        let mark_in = |cid: Option<u8>, item: &Item| {
            let player = self.players.get(&id);
            let held = |cid: u8| {
                player.is_some_and(|player| player.open_containers.get(&cid).is_some_and(|window| window.held_by_player))
            };
            let player = player.filter(|_| item.container.is_some() && cid.is_none_or(held));
            player.map_or(ContainerMark::None, |player| player.container_mark(item))
        };
        if matches!(
            message,
            M::InventoryUpdate { .. }
                | M::AddContainerItem { .. }
                | M::UpdateContainerItem { .. }
                | M::RemoveContainerItem { .. }
                | M::StatsUpdate { .. }
        ) {
            self.shown.note_change(id);
        }
        let mut msg = OutputMessage::new();
        match &message {
            M::InventoryUpdate { slot, item } => {
                let bytes = item.as_ref().map(|item| item_bytes(item, mark_in(None, item)));
                match &bytes {
                    Some(bytes) => {
                        msg.write_u8(0x78);
                        msg.write_u8(*slot);
                        msg.write_bytes(bytes);
                    }
                    None => {
                        msg.write_u8(0x79);
                        msg.write_u8(*slot);
                    }
                }
                self.shown.0.lock().entry(id).or_default().slots.insert(*slot, bytes);
            }
            M::AddContainerItem { cid, slot, item } => {
                let bytes = item_bytes(item, mark_in(Some(*cid), item));
                msg.write_u8(0x70);
                msg.write_u8(*cid);
                msg.write_u16(*slot);
                msg.write_bytes(&bytes);
                self.shown.change(id, *cid, |window| {
                    let slot = usize::from(slot.saturating_sub(window.first)).min(window.items.len());
                    window.items.insert(slot, bytes);
                    window.total = window.total.saturating_add(1);
                });
            }
            M::UpdateContainerItem { cid, slot, item } => {
                let bytes = item_bytes(item, mark_in(Some(*cid), item));
                msg.write_u8(0x71);
                msg.write_u8(*cid);
                msg.write_u16(*slot);
                msg.write_bytes(&bytes);
                self.shown.change(id, *cid, |window| {
                    let slot = usize::from(slot.saturating_sub(window.first));
                    if let Some(item) = window.items.get_mut(slot) {
                        *item = bytes;
                    }
                });
            }
            M::RemoveContainerItem { cid, slot, last_item } => {
                self.shown.change(id, *cid, |window| {
                    let slot = usize::from(slot.saturating_sub(window.first));
                    if slot < window.items.len() {
                        window.items.remove(slot);
                    }
                    window.items.extend(last_item.iter().map(|item| item_bytes(item, mark_in(Some(*cid), item))));
                    window.total = window.total.saturating_sub(1);
                });
                return message;
            }
            M::CloseContainer { cid } => {
                self.shown.close(id, *cid);
                return message;
            }
            _ => return message,
        }
        M::RawMessage { data: msg.to_raw() }
    }

    /// Send a slot of the inventory, unless the client has it like this.
    pub(crate) fn refresh_slot(&self, id: CreatureId, slot: u8) {
        let Some(player) = self.players.get(&id) else { return };
        let item = player.inventory.get(usize::from(slot)).cloned().flatten();
        let now = item.as_ref().map(|item| item_bytes(item, player.container_mark(item)));
        let before = self.shown.0.lock().get(&id).and_then(|screen| screen.slots.get(&slot).cloned());
        if before != Some(now) {
            self.send_to_player(id, WorldToPlayerMessage::InventoryUpdate { slot, item });
        }
    }

    pub(crate) fn show_window(&self, id: CreatureId, cid: u8, window: Window) {
        if !is_on_screen(cid) {
            return;
        }
        let mut msg = OutputMessage::new();
        window.write(cid, &mut msg);
        self.shown.keep(id, cid, window);
        self.shown.note_change(id);
        self.send_raw(id, &msg);
    }

    /// Bring a window that the client may have up to date.
    pub(crate) fn refresh_window(&self, id: CreatureId, cid: u8, window: Window) {
        if !is_on_screen(cid) {
            return;
        }
        let before = self.shown.window(id, cid);
        match before.and_then(|before| before.changes_to(cid, &window)) {
            Some(changes) => {
                self.shown.keep(id, cid, window);
                if !changes.as_bytes().is_empty() {
                    self.shown.note_change(id);
                    self.send_raw(id, &changes);
                }
            }
            None => self.show_window(id, cid, window),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(total: u16, items: &[&[u8]]) -> Window {
        let items = items.iter().map(|item| item.to_vec()).collect();
        Window { head: vec![7], total, first: 0, items, tail: vec![1] }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let changes = |before: &Window, after: &Window| {
            before.changes_to(0, after).map(|msg| msg.as_bytes().to_vec())
        };
        let full = window(3, &[&[1, 0], &[2, 0], &[3, 0]]);
        assert_eq!(changes(&full, &full), Some(vec![]));
        assert_eq!(changes(&full, &window(3, &[&[1, 0], &[9, 0], &[3, 0]])), Some(vec![0x71, 0, 1, 0, 9, 0]));
        assert_eq!(changes(&full, &window(2, &[&[1, 0], &[3, 0]])), Some(vec![0x72, 0, 1, 0, 0, 0]));
        assert_eq!(changes(&full, &window(2, &[&[1, 0], &[2, 0]])), Some(vec![0x72, 0, 2, 0, 0, 0]));
        assert_eq!(
            changes(&full, &window(4, &[&[9, 0], &[1, 0], &[2, 0], &[3, 0]])),
            Some(vec![0x70, 0, 0, 0, 9, 0])
        );
        assert_eq!(changes(&full, &window(1, &[&[3, 0]])), None);
        assert_eq!(changes(&full, &Window { first: 20, ..full.clone() }), None);
    }

    #[test]
    fn a_page_keeps_its_size() {
        let page = window(5, &[&[1, 0], &[2, 0]]);
        let removed = page.changes_to(0, &window(4, &[&[2, 0], &[3, 0]])).expect("changes");
        assert_eq!(removed.as_bytes(), [0x72, 0, 0, 0, 3, 0]);
        let added = page.changes_to(0, &window(6, &[&[9, 0], &[1, 0]])).expect("changes");
        assert_eq!(added.as_bytes(), [0x70, 0, 0, 0, 9, 0]);
    }
}
