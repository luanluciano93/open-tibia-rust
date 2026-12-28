//! Weapon proficiency requests of the client (0xB3) and what follows a change
//! of weapon. C++ `ProtocolGame::parseWeaponProficiency`.

use crate::creatures::player::systems::proficiency_shape::{ShapeAction, ShapeReply};
use crate::enums::network::Resource;
use crate::game::game::{send_stats_update, GameWorld};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const ITEM_INFO: u8 = 0;
const LIST_INFO: u8 = 1;
const RESET_PERKS: u8 = 2;
const APPLY_PERKS: u8 = 3;
const MODIFY_SLOT: u8 = 4;
const REFINE_SLOT: u8 = 5;
const MAXIMISE_SLOT: u8 = 6;
const RESHAPE_SLOT: u8 = 7;
const PICK_OFFER: u8 = 8;
const CLEAR_SLOT: u8 = 9;

impl GameWorld {
    /// 0xB3; `data` is what follows the request type.
    pub(crate) fn handle_weapon_proficiency(
        &mut self,
        player_id: CreatureId,
        request: u8,
        data: &[u8],
    ) {
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if request == LIST_INFO {
            let mut items: Vec<u16> = player.weapon_proficiencies.keys().copied().collect();
            items.sort_unstable();
            for &item_id in &items {
                player.sanitize_shaped_slots(item_id);
            }
            for item_id in items {
                self.send_weapon_proficiency_info(player_id, item_id);
            }
            return;
        }

        let Some((id, rest)) = data.split_first_chunk::<2>() else {
            return;
        };
        let item_id = u16::from_le_bytes(*id);
        match request {
            ITEM_INFO => {
                player.sanitize_shaped_slots(item_id);
                self.send_weapon_proficiency_info(player_id, item_id);
            }
            RESET_PERKS => {
                if player.set_active_perks(item_id, &[]) {
                    self.weapon_perks_changed(player_id, item_id);
                    self.send_weapon_proficiency_info(player_id, item_id);
                }
            }
            APPLY_PERKS => {
                let Some((&count, pairs)) = rest.split_first() else {
                    return;
                };
                let perks: Vec<(u8, u8)> = pairs
                    .chunks_exact(2)
                    .take(usize::from(count))
                    .map(|pair| (pair[0], pair[1]))
                    .collect();
                if player.set_active_perks(item_id, &perks) {
                    self.weapon_perks_changed(player_id, item_id);
                }
            }
            PICK_OFFER => {
                // Item, the slot again and the offer.
                let Some(&offer) = rest.get(2) else {
                    return;
                };
                if player.pick_reshape_offer(item_id, offer) {
                    self.weapon_perks_changed(player_id, item_id);
                    self.send_weapon_proficiency_info(player_id, item_id);
                }
            }
            MODIFY_SLOT | REFINE_SLOT | MAXIMISE_SLOT | RESHAPE_SLOT | CLEAR_SLOT => {
                let (Some(&level), Some(&position)) = (rest.first(), rest.get(1)) else {
                    return;
                };
                let action = match request {
                    MODIFY_SLOT => ShapeAction::Modify,
                    REFINE_SLOT => ShapeAction::Refine,
                    MAXIMISE_SLOT => ShapeAction::Maximise,
                    RESHAPE_SLOT => ShapeAction::Reshape,
                    _ => ShapeAction::Clear,
                };
                self.shape_weapon_proficiency(player_id, item_id, action, level, position);
            }
            _ => {}
        }
    }

    fn shape_weapon_proficiency(
        &mut self,
        player_id: CreatureId,
        item_id: u16,
        action: ShapeAction,
        level: u8,
        position: u8,
    ) {
        let in_protection_zone = self
            .creatures
            .get(&player_id)
            .is_some_and(|creature| self.is_protection_zone(creature.position));
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let reply = player.shape_weapon_proficiency(
            item_id,
            action,
            level,
            position,
            in_protection_zone,
        );
        let mut msg = OutputMessage::new();
        match reply {
            Err(text) => {
                self.send_text_message(player_id, crate::game::movement::MESSAGE_FAILURE, &text);
                return;
            }
            Ok(ShapeReply::Offers) => {
                if let Some(entry) = player.weapon_proficiencies.get(&item_id) {
                    if let Some(pending) = &entry.reshape {
                        if let Some(slot) = entry.shaped.iter().find(|slot| {
                            (slot.level, slot.position) == (pending.level, pending.position)
                        }) {
                            send::send_weapon_proficiency_reshape_offers(
                                &mut msg,
                                item_id,
                                slot,
                                &pending.offers,
                            );
                        }
                    }
                }
            }
            Ok(reply) => {
                if reply == ShapeReply::InfoAndOrbs {
                    send::send_resource_balance(
                        &mut msg,
                        Resource::LunarAscensionOrbs as u8,
                        player.resource_balance(Resource::LunarAscensionOrbs),
                    );
                }
                self.weapon_perks_changed(player_id, item_id);
                self.send_weapon_proficiency_info(player_id, item_id);
            }
        }
        let Some(player) = self.players.get(&player_id) else { return };
        send::send_resource_balance(&mut msg, Resource::ForgeDust as u8, player.forge.dust);
        self.send_raw(player_id, &msg);
    }

    /// 0xC4. Weapons without progress get no answer, as in C++.
    fn send_weapon_proficiency_info(&self, player_id: CreatureId, item_id: u16) {
        let Some(entry) = self
            .players
            .get(&player_id)
            .and_then(|player| player.weapon_proficiencies.get(&item_id))
        else {
            return;
        };
        let mut msg = OutputMessage::new();
        send::send_weapon_proficiency_info(
            &mut msg,
            item_id,
            entry.experience,
            &entry.active_perks,
            &entry.shaped,
        );
        self.send_raw(player_id, &msg);
    }

    /// The perks of `item_id` changed: they count at once if it is in the hands.
    fn weapon_perks_changed(&mut self, player_id: CreatureId, item_id: u16) {
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if player.proficiency_weapon() != item_id {
            return;
        }
        player.refresh_weapon_perks();
        send_stats_update(self, player_id);
        self.send_skills_update(player_id);
    }

    /// Adds experience to the weapon in the hands and shows it (0x5C).
    /// C++ `Player::sendWeaponProficiencyExperience`.
    pub(crate) fn add_weapon_proficiency_experience(&mut self, player_id: CreatureId, amount: u32) {
        let Some((item_id, experience)) = self
            .players
            .get_mut(&player_id)
            .and_then(|player| player.add_weapon_proficiency_experience(amount))
        else {
            return;
        };
        let mut msg = OutputMessage::new();
        send::send_weapon_proficiency_experience(&mut msg, item_id, experience);
        self.send_raw(player_id, &msg);
    }

    /// Something worn changed; the abilities of the player were rebuilt already.
    /// `hands` are the item types that were in the right and left hands.
    pub(crate) fn equipment_changed(&mut self, player_id: CreatureId, hands: [u16; 2]) {
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        let now = [5u8, 6].map(|slot| player.get_inventory_item(slot).map_or(0, |i| i.type_id));
        let (health_max, mana_max) = (player.get_max_health(), player.get_max_mana());
        // What the old equipment gave is gone from the bars too.
        player.health = player.health.min(health_max);
        player.mana = player.mana.min(mana_max);
        if let Some(creature) = self.creatures.get_mut(&player_id) {
            creature.health = creature.health.min(health_max);
            creature.mana = creature.mana.min(mana_max);
        }
        if now != hands {
            self.add_weapon_proficiency_experience(player_id, 0);
        }
        send_stats_update(self, player_id);
        self.send_skills_update(player_id);
    }
}
