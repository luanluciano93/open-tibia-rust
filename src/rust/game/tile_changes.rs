//! What the clients see of the floor when its items change (C++
//! `Tile::onAddTileItem`, `onUpdateTileItem` and `onRemoveTileItem`).

use crate::game::game::GameWorld;
use crate::game::ground_containers::{can_open_corpse, loot_owner};
use crate::game::sight::STACK_LIMIT;
use crate::io::appearances::is_item_on_top;
use crate::items::item::Item;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

/// The items of a tile as the client gets them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TileLook {
    floor: Option<ItemLook>,
    items: Vec<ItemLook>,
}

#[derive(Debug, Clone, PartialEq)]
struct ItemLook {
    on_top: bool,
    /// Whose loot is in this corpse, that shines for them.
    loot: Option<CreatureId>,
    bytes: Vec<u8>,
}

#[derive(Debug, PartialEq)]
enum Change<'a> {
    Remove { place: usize },
    Add { place: usize, item: &'a ItemLook },
    Update { place: usize, item: &'a ItemLook },
}

fn look_of(item: &Item) -> Option<ItemLook> {
    send::has_client_appearance(item.type_id).then(|| {
        let mut msg = OutputMessage::new();
        send::add_item_with_item(&mut msg, item);
        ItemLook { on_top: is_item_on_top(item.type_id), loot: loot_owner(item), bytes: msg.as_bytes().to_vec() }
    })
}

impl TileLook {
    /// Place of an item in the stack of the tile, for who sees `creatures` there.
    fn place(&self, index: usize, creatures: usize) -> usize {
        let (below, own) = (&self.items[..index], self.items.get(index).is_some_and(|item| item.on_top));
        let same = below.iter().filter(|item| item.on_top == own).count();
        let tops = if own { 0 } else { self.items.iter().filter(|item| item.on_top).count() + creatures };
        usize::from(self.floor.is_some()) + tops + same
    }

    /// The packets that lead from this look to `after`; `None` when only the
    /// whole tile does.
    fn changes<'a>(&self, after: &'a TileLook, creatures: usize) -> Option<Vec<Change<'a>>> {
        let mut changes = Vec::new();
        match (&self.floor, &after.floor) {
            (Some(old), Some(new)) if old != new => changes.push(Change::Update { place: 0, item: new }),
            (old, new) if old.is_some() != new.is_some() => return None,
            _ => {}
        }
        let (old, new) = (&self.items, &after.items);
        let start = old.iter().zip(new).take_while(|(old, new)| old == new).count();
        let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(old, new)| old == new).count();
        let (old, new) = (&old[start..old.len() - end], &new[start..new.len() - end]);
        let remove = |index| Change::Remove { place: self.place(index, creatures) };
        let add = |index: usize| Change::Add { place: after.place(index, creatures), item: &after.items[index] };
        match (old, new) {
            ([], []) => {}
            ([_], []) => changes.push(remove(start)),
            ([], [_]) => changes.push(add(start)),
            ([old], [new]) if old.on_top == new.on_top => {
                changes.push(Change::Update { place: after.place(start, creatures), item: new });
            }
            ([rest @ .., _], [_, other @ ..]) if rest == other => {
                changes.extend([remove(start + rest.len()), add(start)]);
            }
            ([_, rest @ ..], [other @ .., _]) if rest == other => {
                changes.extend([remove(start), add(start + rest.len())]);
            }
            _ => return None,
        }
        Some(changes)
    }
}

impl GameWorld {
    pub(crate) fn tile_look(&self, position: Position) -> TileLook {
        let map = self.map.read();
        let Some(tile) = map.get_tile(&position) else { return TileLook::default() };
        let items = tile.items.iter().filter_map(|entry| look_of(&map.full_item(&position, entry)));
        TileLook { floor: map.floor(&position).and_then(|floor| look_of(&floor)), items: items.collect() }
    }

    /// Show the difference to `before`, taken with [`GameWorld::tile_look`].
    pub(crate) fn show_tile_changes(&self, position: Position, before: &TileLook) {
        let after = self.tile_look(position);
        for viewer in self.watchers(position) {
            let creatures = self.creatures_on(viewer, position).len();
            let Some(changes) = before.changes(&after, creatures) else {
                self.show_tile_to(viewer, position);
                continue;
            };
            let mut msg = OutputMessage::new();
            for change in changes {
                let (opcode, place, item) = match change {
                    Change::Add { place, item } => (0x6A, place, Some(item)),
                    Change::Update { place, item } => (0x6B, place, Some(item)),
                    Change::Remove { place } => (0x6C, place, None),
                };
                if place < usize::from(STACK_LIMIT) {
                    msg.write_u8(opcode);
                    msg.write_position(&position);
                    msg.write_u8(place as u8);
                    let Some(item) = item else { continue };
                    if item.loot.is_some_and(|owner| can_open_corpse(self, viewer, owner)) {
                        // After the id comes what the container is.
                        msg.write_bytes(&item.bytes[..2]);
                        msg.write_u8(4);
                        msg.write_bytes(&item.bytes[3..]);
                    } else {
                        msg.write_bytes(&item.bytes);
                    }
                }
            }
            if msg.length() > 0 {
                self.send_raw(viewer, &msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(on_top: bool, byte: u8) -> ItemLook {
        ItemLook { on_top, loot: None, bytes: vec![byte] }
    }

    fn look(items: &[(bool, u8)]) -> TileLook {
        TileLook { floor: Some(item(false, 0)), items: items.iter().map(|&(on_top, byte)| item(on_top, byte)).collect() }
    }

    #[test]
    fn items_lie_above_the_creatures_and_the_borders_below_them() {
        let before = look(&[(false, 1), (true, 9)]);
        // Floor, border and two creatures come before the new one.
        let after = look(&[(false, 2), (false, 1), (true, 9)]);
        assert_eq!(before.changes(&after, 2), Some(vec![Change::Add { place: 4, item: &item(false, 2) }]));
        assert_eq!(after.changes(&before, 2), Some(vec![Change::Remove { place: 4 }]));
        let after = look(&[(false, 1), (true, 8), (true, 9)]);
        assert_eq!(before.changes(&after, 2), Some(vec![Change::Add { place: 1, item: &item(true, 8) }]));
        let after = look(&[(false, 3), (true, 9)]);
        assert_eq!(before.changes(&after, 0), Some(vec![Change::Update { place: 2, item: &item(false, 3) }]));
        assert_eq!(before.changes(&before.clone(), 0), Some(vec![]));
    }

    #[test]
    fn an_item_that_takes_the_place_of_another_comes_after_it_left() {
        let before = look(&[(false, 1), (false, 2)]);
        let after = look(&[(false, 7), (false, 1)]);
        let new = item(false, 7);
        let expected = vec![Change::Remove { place: 2 }, Change::Add { place: 1, item: &new }];
        assert_eq!(before.changes(&after, 0), Some(expected));
        assert_eq!(before.changes(&look(&[(false, 7), (false, 8), (false, 9)]), 0), None);
        let mut floor = before.clone();
        let new = item(false, 5);
        floor.floor = Some(new.clone());
        assert_eq!(before.changes(&floor, 0), Some(vec![Change::Update { place: 0, item: &new }]));
        floor.floor = None;
        assert_eq!(before.changes(&floor, 0), None);
    }
}
