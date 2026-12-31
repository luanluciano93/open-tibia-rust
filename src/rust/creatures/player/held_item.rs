//! One item the player carries, found by its path: the inventory slot, then
//! the index inside each container. Lua keeps the path, as C++ keeps a pointer.

use crate::creatures::player::Player;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::utils::definitions::Position;

fn find_in(items: &[Item], item_id: u16, path: &mut Vec<u16>) -> bool {
    if let Some(index) = items.iter().position(|item| item.type_id == item_id) {
        path.push(index as u16);
        return true;
    }
    for (index, item) in items.iter().enumerate() {
        let Some(container) = &item.container else {
            continue;
        };
        path.push(index as u16);
        if find_in(&container.items, item_id, path) {
            return true;
        }
        path.pop();
    }
    false
}

impl Player {
    /// First item with this id; `deep` also looks inside the containers.
    pub fn find_held_item(&mut self, item_id: u16, deep: bool) -> Option<Vec<u16>> {
        self.store_open_windows();
        let slots = || self.inventory.iter().enumerate();
        let mut found = slots()
            .find(|(_, item)| item.as_ref().is_some_and(|item| item.type_id == item_id))
            .map(|(slot, _)| vec![slot as u16]);
        if found.is_none() && deep {
            found = slots().find_map(|(slot, item)| {
                let mut path = vec![slot as u16];
                let container = item.as_ref()?.container.as_ref()?;
                find_in(&container.items, item_id, &mut path).then_some(path)
            });
        }
        found
    }

    /// The item at `path`, while it still is an `item_id`.
    pub fn held_item(&self, path: &[u16], item_id: u16) -> Option<&Item> {
        self.item_at(path).filter(|item| item.type_id == item_id)
    }

    /// The path of what a client position (x = 0xFFFF) points at: an inventory
    /// slot, or an item in a window of the inventory.
    pub fn held_path(&self, position: Position) -> Option<Vec<u16>> {
        let Some(cid) = position.window() else {
            return Some(vec![position.y]);
        };
        let mut window = self.open_containers.get(&cid)?;
        let mut path = vec![u16::try_from(window.index_of_slot(position.z)).ok()?];
        for _ in 0..=self.open_containers.len() {
            if let Some(slot) = window.inventory_slot {
                path.push(slot.into());
                path.reverse();
                return Some(path);
            }
            path.push(window.parent_index? as u16);
            window = self.open_containers.get(&window.parent_cid?)?;
        }
        None
    }

    /// The window that this one was opened from, and the way from its container to
    /// the one that this window shows.
    pub(crate) fn way_to_window(&self, cid: u8) -> Option<(&Container, Vec<u16>)> {
        let mut window = self.open_containers.get(&cid)?;
        let mut path = Vec::new();
        while let Some(parent) = window.parent_cid.filter(|_| path.len() <= self.open_containers.len()) {
            path.push(u16::try_from(window.parent_index?).ok()?);
            window = self.open_containers.get(&parent)?;
        }
        path.reverse();
        Some((window, path))
    }

    /// Where the carried item with this runtime id is.
    pub fn held_path_of(&self, id: u32) -> Option<Vec<u16>> {
        fn inside(items: &[Item], id: u32, path: &mut Vec<u16>) -> bool {
            for (index, item) in (0u16..).zip(items) {
                path.push(index);
                let contents = item.container.as_ref();
                if item.id == id || contents.is_some_and(|contents| inside(&contents.items, id, path)) {
                    return true;
                }
                path.pop();
            }
            false
        }
        if id == 0 {
            return None;
        }
        self.inventory.iter().enumerate().find_map(|(slot, item)| {
            let item = item.as_ref()?;
            let mut path = vec![slot as u16];
            let contents = item.container.as_ref();
            let found = item.id == id || contents.is_some_and(|contents| inside(&contents.items, id, &mut path));
            found.then_some(path)
        })
    }

    pub fn item_at(&self, path: &[u16]) -> Option<&Item> {
        let (slot, inner) = path.split_first()?;
        let mut item = self.inventory.get(usize::from(*slot))?.as_ref()?;
        for index in inner {
            item = item.container.as_ref()?.items.get(usize::from(*index))?;
        }
        Some(item)
    }

    /// Change the item at `path`; it is taken away when `change` returns false.
    /// Returns false when the item is not there any more.
    pub fn change_held_item(
        &mut self,
        path: &[u16],
        item_id: u16,
        change: impl FnOnce(&mut Item) -> bool,
    ) -> bool {
        self.store_open_windows();
        if self.held_item(path, item_id).is_none() {
            return false;
        }
        let changed = self.apply_to_held(path, change).is_some();
        self.reload_open_windows();
        changed
    }

    /// Change the item at `path` where it is. The caller stores and reloads the
    /// open windows.
    pub fn change_item_at(&mut self, path: &[u16], change: impl FnOnce(&mut Item)) -> bool {
        let changed = self.apply_to_held(path, |item| {
            change(item);
            true
        });
        changed.is_some()
    }

    fn apply_to_held(&mut self, path: &[u16], change: impl FnOnce(&mut Item) -> bool) -> Option<()> {
        let (slot, inner) = path.split_first()?;
        let entry = self.inventory.get_mut(usize::from(*slot))?;
        let Some((last, parents)) = inner.split_last() else {
            if !change(entry.as_mut()?) {
                *entry = None;
            }
            return Some(());
        };
        let mut items = &mut entry.as_mut()?.container.as_mut()?.items;
        for index in parents {
            items = &mut items.get_mut(usize::from(*index))?.container.as_mut()?.items;
        }
        let last = usize::from(*last);
        if !change(items.get_mut(last)?) {
            items.remove(last);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::container::Container;

    #[test]
    fn a_nested_item_is_found_changed_and_taken_away() {
        let mut pouch = Item::new(0, 2853);
        let mut inner = Container::new(2853, 8);
        inner.items = vec![Item::new(0, 3031), Item::new(0, 28552)];
        pouch.container = Some(Box::new(inner));
        let mut backpack = Item::new(0, 2854);
        let mut outer = Container::new(2854, 20);
        outer.items = vec![Item::new(0, 3031), pouch];
        backpack.container = Some(Box::new(outer));
        let mut player = Player::new(1, 1);
        player.inventory[3] = Some(backpack);

        assert_eq!(player.find_held_item(28552, false), None);
        let path = player.find_held_item(28552, true).unwrap();
        assert_eq!(path, [3, 1, 1]);
        assert!(player.change_held_item(&path, 28552, |item| {
            item.charges = 499;
            true
        }));
        assert_eq!(player.held_item(&path, 28552).unwrap().charges, 499);
        assert!(player.change_held_item(&path, 28552, |_| false));
        assert!(player.held_item(&path, 28552).is_none());
        assert!(!player.change_held_item(&path, 28552, |_| false), "a stale path does nothing");
    }
}
