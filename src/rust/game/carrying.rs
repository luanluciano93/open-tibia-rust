//! Changes to what a player carries, with everything the client has to hear
//! about them.
//!
//! C++ side: `Game::internalPlayerAddItem` and the notifications of
//! `Player::postAddNotification` / `postRemoveNotification`.

use crate::creatures::player::Player;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::utils::definitions::{CreatureId, Position};

impl GameWorld {
    /// Change the inventory and send what changed: the windows, the slots, the
    /// weight, the equipment and the open shop. `None` when the player is gone.
    pub(crate) fn change_carried<R>(
        &mut self,
        player_id: CreatureId,
        change: impl FnOnce(&mut Player) -> R,
    ) -> Option<R> {
        let worn = self.worn_by(player_id);
        let result = change(self.players.get_mut(&player_id)?);
        self.settle_inventory(player_id, worn);
        Some(result)
    }

    fn settle_inventory(&mut self, player_id: CreatureId, worn: crate::game::equipment::Worn) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let lost = std::mem::take(&mut player.lost_windows);
        let dropped = std::mem::take(&mut player.floor_drops);
        for cid in lost {
            self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
        }
        self.put_on_floor_of(player_id, dropped);
        self.refresh_held_windows(player_id);
        self.worn_changed(player_id, &worn);
        crate::game::game::send_stats_update(self, player_id);
        self.send_sale_list(player_id);
        self.refresh_deliveries(player_id);
    }

    /// Charge the coins first and the bank for the rest, or nothing at all.
    pub(crate) fn charge(&mut self, player_id: CreatureId, amount: u64) -> bool {
        self.change_carried(player_id, |player| player.pay_with_bank(amount)).unwrap_or(false)
    }

    pub(crate) fn put_on_floor_of(&mut self, player_id: CreatureId, items: Vec<Item>) {
        if let Some(position) = self.creatures.get(&player_id).map(|creature| creature.position) {
            self.put_on_floor(position, items);
        }
    }

    pub(crate) fn put_on_floor(&mut self, position: Position, items: Vec<Item>) {
        if items.is_empty() {
            return;
        }
        let snapshot = {
            let mut map = self.map.write();
            let entries: Vec<_> = items.iter().map(|item| map.tile_item_of(&position, item)).collect();
            let Some(tile) = map.get_tile_mut(&position) else { return };
            for (item, entry) in items.iter().zip(entries) {
                tile.add_tile_item(entry);
                self.decay_system.add_decay_for_item(position, tile.items.len() - 1, item);
            }
            tile.clone()
        };
        self.broadcast_in_range(
            &position,
            9,
            7,
            WorldToPlayerMessage::TileUpdate { position, tile: Some(snapshot) },
        );
        for item in items {
            crate::game::floor_takers::landed(self, position, item.type_id);
        }
    }

    /// Items on the floor under the player (C++ `Tile::getItemList` size).
    pub(crate) fn floor_item_count(&self, player_id: CreatureId) -> usize {
        let Some(position) = self.creatures.get(&player_id).map(|creature| creature.position) else {
            return 0;
        };
        self.map.read().get_tile(&position).map_or(0, |tile| tile.items.len())
    }
}
