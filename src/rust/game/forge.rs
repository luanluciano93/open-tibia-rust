//! The exaltation forge: window, requests and history.
//!
//! C++ side: `Game::playerForge*`, `Player::forge*` and
//! `ProtocolGame::sendOpenForge` / `parseForgeEnter`.

use crate::creatures::player::carry_add::{holding, Refusal};
use crate::creatures::player::forge::{
    bonus_for, describe_fusion, describe_transfer, fusion_allowed, history_page, prices_for, resolve_fusion,
    transfer_result, ForgeRecord, FusionRoll,
};
use crate::creatures::player::player::ActionDelay;
use crate::database::queries;
use crate::enums::item::ForgeAction;
use crate::game::game::GameWorld;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;
use rand::Rng;

const ITEM_FORGE_SLIVER: u16 = 37109;
const ITEM_FORGE_CORE: u16 = 37110;
const ITEM_EXALTATION_CHEST: u16 = 37561;
const SLOT_BACKPACK: usize = 3;
const MESSAGE_FAILURE: u8 = 21;
const FORGE_ERROR: &str = "An error has occurred, please contact your administrator.";
/// The client asks for the history while the window is open.
const WINDOW_REFRESH_MS: u64 = 1000;

/// What the forge window asks for.
#[derive(Debug, Clone, Copy)]
pub enum ForgeRequest {
    Fuse { first: u16, tier: u8, second: u16, use_core: bool, reduce_tier_loss: bool, convergence: bool },
    Transfer { donor: u16, tier: u8, receiver: u16, convergence: bool },
    Convert(ForgeAction),
    History { page: u8 },
}

/// Why the forge refuses.
enum Refused {
    Message(&'static str),
    /// The client only offers what is allowed, so this closes the window.
    Error,
}

struct Forged {
    chest: Vec<(u16, u8)>,
    cores: u8,
    dust: u64,
    gold: u64,
}

fn dust_cost(key: &str) -> u64 {
    crate::config::get_unsigned(key)
}

fn unix_now() -> u64 {
    crate::game::game::unix_now_ms() / 1000
}

fn percent_roll(chance: u64) -> bool {
    rand::thread_rng().gen_range(1..=100) <= chance
}

/// `forgeBaseSuccessRate` with the event and the core on top.
fn success_rate(base: u64, event_percent: Option<i64>, core_bonus: u64) -> u64 {
    let base = base.min(100) as i64;
    let base = event_percent.map_or(base, |event| (base + event - 100).clamp(0, 100));
    base as u64 + core_bonus
}

impl GameWorld {
    pub(crate) fn handle_forge_request(&mut self, player_id: CreatureId, request: ForgeRequest) {
        if let ForgeRequest::History { .. } = request {
            let now = crate::game::game::unix_now_ms();
            let Some(player) = self.players.get_mut(&player_id) else { return };
            if now.saturating_sub(player.forge.window_sent_ms) > WINDOW_REFRESH_MS {
                player.forge.window_sent_ms = now;
                self.send_open_forge(player_id);
            }
        }
        if !self.players.contains_key(&player_id) || !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        self.start_action_delay(player_id, ActionDelay::Ui);
        let done = match request {
            ForgeRequest::Fuse { first, tier, second, use_core, reduce_tier_loss, convergence } => {
                self.forge_fuse(player_id, first, tier, second, use_core, reduce_tier_loss, convergence)
            }
            ForgeRequest::Transfer { donor, tier, receiver, convergence } => {
                self.forge_transfer(player_id, donor, tier, receiver, convergence)
            }
            ForgeRequest::Convert(action) => self.forge_convert(player_id, action),
            ForgeRequest::History { page } => {
                self.send_forge_history(player_id, page);
                Ok(())
            }
        };
        match done {
            Ok(()) => {}
            Err(Refused::Message(text)) => self.send_text_message(player_id, MESSAGE_FAILURE, text),
            Err(Refused::Error) => {
                let mut msg = OutputMessage::new();
                send::send_forge_error(&mut msg, FORGE_ERROR);
                self.send_raw(player_id, &msg);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn forge_fuse(
        &mut self,
        player_id: CreatureId,
        first: u16,
        tier: u8,
        second: u16,
        use_core: bool,
        reduce_tier_loss: bool,
        convergence: bool,
    ) -> Result<(), Refused> {
        let player = self.players.get(&player_id).ok_or(Refused::Error)?;
        if player.free_backpack_slots() == 0 {
            return Err(Refused::Message(Refusal::NoRoom.message()));
        }
        let backpack = player.inventory[SLOT_BACKPACK].as_ref().and_then(|item| item.container.as_deref());
        let containers = backpack.map_or(0, |container| holding(container).0);
        if containers as u64 >= crate::config::get_unsigned("maxContainer") {
            return Err(Refused::Message("You cannot put more items in this container."));
        }
        let key = if convergence { "forgeConvergenceFusionDustCost" } else { "forgeFusionDustCost" };
        let dust = dust_cost(key);
        let cores = u8::from(use_core) + u8::from(reduce_tier_loss);
        if player.forge.dust < dust || player.owned_count(ITEM_FORGE_CORE) < u32::from(cores) {
            return Err(Refused::Error);
        }
        let (first_type, second_type) =
            get_item_type(first).zip(get_item_type(second)).ok_or(Refused::Error)?;
        if !fusion_allowed(first_type, second_type, tier, convergence)
            || !player.has_fusion_items(first, second, tier)
        {
            tracing::warn!(
                "Player {} sent an invalid fusion (items {first} and {second}, tier {tier}, convergence {convergence})",
                player.id
            );
            return Err(Refused::Error);
        }
        let prices = prices_for(first_type, tier + 1).ok_or(Refused::Error)?;

        let core_bonus = if use_core { crate::config::get_unsigned("forgeBonusSuccessRate") } else { 0 };
        let event = crate::game::kv_store::scoped("eventscheduler").get("forge-chance");
        let event = event.and_then(|value| value.as_f64()).map(|percent| percent as i64);
        let rate = success_rate(crate::config::get_unsigned("forgeBaseSuccessRate"), event, core_bonus);
        let loss = if reduce_tier_loss { crate::config::get_unsigned("forgeTierLossReduction") } else { 100 };
        let roll = FusionRoll {
            success: percent_roll(rate),
            tier_lost: percent_roll(loss),
            bonus: bonus_for(rand::thread_rng().gen_range(0..=10_000)),
        };
        let fusion =
            resolve_fusion(tier, first_type.upgrade_classification, convergence, roll, dust, cores, prices);

        let second_item = fusion.second_tier.map(|tier| (second, tier));
        let forged = Forged {
            chest: std::iter::once((first, fusion.first_tier)).chain(second_item).collect(),
            cores: fusion.cores,
            dust: fusion.dust,
            gold: fusion.gold,
        };
        self.exchange_in_forge(player_id, [(first, tier), (second, tier)], forged)?;
        self.record_forge(
            player_id,
            ForgeRecord {
                action: ForgeAction::Fusion,
                description: describe_fusion(first_type, tier, convergence, &fusion),
                created_at: unix_now(),
                success: fusion.success,
                bonus: fusion.bonus,
            },
        );
        let mut msg = OutputMessage::new();
        send::send_forge_result(
            &mut msg,
            ForgeAction::Fusion as u8,
            convergence,
            fusion.success,
            first,
            tier,
            second,
            tier + 1,
            fusion.bonus,
            cores,
        );
        self.send_raw(player_id, &msg);
        self.send_open_forge(player_id);
        Ok(())
    }

    fn forge_transfer(
        &mut self,
        player_id: CreatureId,
        donor: u16,
        tier: u8,
        receiver: u16,
        convergence: bool,
    ) -> Result<(), Refused> {
        let player = self.players.get(&player_id).ok_or(Refused::Error)?;
        if player.free_backpack_slots() == 0 {
            return Err(Refused::Message(Refusal::NoRoom.message()));
        }
        let key = if convergence { "forgeConvergenceTransferCost" } else { "forgeTransferDustCost" };
        let dust = dust_cost(key);
        if player.forge.dust < dust {
            return Err(Refused::Error);
        }
        let (donor_type, receiver_type) =
            get_item_type(donor).zip(get_item_type(receiver)).ok_or(Refused::Error)?;
        let new_tier = transfer_result(donor_type, receiver_type, tier, convergence).ok_or(Refused::Error)?;
        if player.forge_item_count(receiver, 0) == 0 || player.forge_item_count(donor, tier) == 0 {
            return Err(Refused::Error);
        }
        prices_for(donor_type, tier).ok_or(Refused::Error)?;
        let prices = prices_for(donor_type, new_tier).ok_or(Refused::Error)?;
        let gold = if convergence { prices.convergence_transfer } else { prices.regular };
        let forged = Forged { chest: vec![(receiver, new_tier)], cores: prices.cores, dust, gold };
        self.exchange_in_forge(player_id, [(donor, tier), (receiver, 0)], forged)?;
        self.record_forge(
            player_id,
            ForgeRecord {
                action: ForgeAction::Transfer,
                description: describe_transfer(donor_type, tier, convergence, gold),
                created_at: unix_now(),
                success: true,
                bonus: 0,
            },
        );
        let mut msg = OutputMessage::new();
        let action = ForgeAction::Transfer as u8;
        send::send_forge_result(&mut msg, action, convergence, true, donor, tier, receiver, new_tier, 0, 0);
        self.send_raw(player_id, &msg);
        self.send_open_forge(player_id);
        Ok(())
    }

    /// Take the two items and the costs, and give the chest with the result.
    /// Nothing changes unless the player has it all.
    fn exchange_in_forge(
        &mut self,
        player_id: CreatureId,
        items: [(u16, u8); 2],
        forged: Forged,
    ) -> Result<(), Refused> {
        let mut chest = Item::from_type_with_id(0, ITEM_EXALTATION_CHEST, 1);
        let inside = chest.ensure_container().ok_or(Refused::Error)?;
        for &(id, tier) in &forged.chest {
            let mut item = Item::from_type_with_id(0, id, 1);
            item.tier = tier;
            inside.items.insert(0, item);
        }
        let exchanged = self.change_carried(player_id, |player| {
            if player.carried_money().saturating_add(player.balance) < forged.gold
                || player.owned_count(ITEM_FORGE_CORE) < u32::from(forged.cores)
                || player.forge.dust < forged.dust
            {
                return false;
            }
            for (id, tier) in items {
                player.take_forge_item(id, tier);
            }
            player.forge.dust -= forged.dust;
            player.remove_owned(ITEM_FORGE_CORE, u32::from(forged.cores));
            player.pay_with_bank(forged.gold);
            if let Err(refused) = player.add_carried_item(chest) {
                player.floor_drops.push(refused.item);
            }
            true
        });
        if exchanged == Some(true) { Ok(()) } else { Err(Refused::Error) }
    }

    /// C++ `Player::forgeResourceConversion`.
    fn forge_convert(&mut self, player_id: CreatureId, action: ForgeAction) -> Result<(), Refused> {
        let config = crate::config::get_unsigned;
        let (item, count) = match action {
            ForgeAction::DustToSlivers => (ITEM_FORGE_SLIVER, config("forgeSliverAmount").clamp(1, 100)),
            _ => (ITEM_FORGE_CORE, 1),
        };
        let converted = self.change_carried(player_id, |player| {
            let description = match action {
                ForgeAction::DustToSlivers => {
                    let cost = config("forgeCostOneSliver") * count;
                    player.forge.dust = player.forge.dust.checked_sub(cost)?;
                    format!("Converted {cost} dust to {count} slivers.")
                }
                ForgeAction::SliversToCores => {
                    let cost = config("forgeCoreCost").min(u64::from(u16::MAX)) as u32;
                    if !player.remove_owned(ITEM_FORGE_SLIVER, cost) {
                        return None;
                    }
                    format!("Converted {cost} slivers to {count} exalted core.")
                }
                _ => {
                    let limit = player.forge.dust_limit;
                    let cost = 25 + limit.saturating_sub(100) / 20;
                    if limit >= config("forgeMaxDust") {
                        return None;
                    }
                    player.forge.dust = player.forge.dust.checked_sub(cost)?;
                    player.forge.dust_limit = limit + 20;
                    return Some(format!("Spent {cost} dust to increase the dust limit to {}.", limit + 20));
                }
            };
            if let Err(refused) = player.add_carried_item(Item::from_type_with_id(0, item, count as u16)) {
                player.floor_drops.push(refused.item);
            }
            Some(description)
        });
        let description = converted.flatten().ok_or(Refused::Error)?;
        self.record_forge(
            player_id,
            // The client has one line for all the conversions.
            ForgeRecord {
                action: ForgeAction::DustToSlivers,
                description,
                created_at: unix_now(),
                success: true,
                bonus: 0,
            },
        );
        self.send_forging_data(player_id);
        Ok(())
    }

    /// 0x86 and the resource balances.
    pub(crate) fn send_forging_data(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let mut msg = OutputMessage::new();
        let classifications = crate::items::classification::all();
        send::send_forging_data(&mut msg, &classifications, player.forge.dust_limit);
        self.send_resource_balances(player_id);
        self.send_raw(player_id, &msg);
    }

    /// 0x87, with the items that the player may use.
    pub(crate) fn send_open_forge(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let lists = player.forge_lists();
        let mut msg = OutputMessage::new();
        send::send_open_forge(
            &mut msg,
            &lists.fusion,
            &lists.convergence_fusion,
            &lists.transfer,
            &lists.convergence_transfer,
            player.forge.dust_limit,
        );
        self.send_raw(player_id, &msg);
        self.send_forging_data(player_id);
    }

    pub(crate) fn close_forge(&self, player_id: CreatureId) {
        let mut msg = OutputMessage::new();
        send::send_close_forge_window(&mut msg);
        self.send_raw(player_id, &msg);
    }

    fn forge_history(&mut self, player_id: CreatureId) -> Option<&mut Vec<ForgeRecord>> {
        let player = self.players.get_mut(&player_id)?;
        if player.forge.history.is_none() {
            let loaded = Self::db_context().map(|(pool, handle)| {
                handle.block_on(queries::load_forge_history(pool, player.id)).unwrap_or_else(|error| {
                    tracing::warn!("Forge history of player {}: {error}", player.id);
                    Vec::new()
                })
            });
            player.forge.history = Some(loaded.unwrap_or_default());
        }
        player.forge.history.as_mut()
    }

    fn record_forge(&mut self, player_id: CreatureId, record: ForgeRecord) {
        let Some(guid) = self.players.get(&player_id).map(|player| player.id) else { return };
        if let Some(history) = self.forge_history(player_id) {
            history.push(record.clone());
        }
        if let Some((pool, handle)) = Self::db_context() {
            handle.spawn(async move {
                if let Err(error) = queries::insert_forge_history(pool, guid, &record).await {
                    tracing::error!("Forge history of player {guid}: {error}");
                }
            });
        }
    }

    fn send_forge_history(&mut self, player_id: CreatureId, page: u8) {
        let Some(history) = self.forge_history(player_id) else { return };
        let (page, last, records) = history_page(history, page);
        let lines: Vec<_> = records
            .into_iter()
            .map(|record| {
                (record.created_at as u32, record.action as u8, record.description.as_str(), record.bonus)
            })
            .collect();
        let mut msg = OutputMessage::new();
        send::send_forge_history(&mut msg, page, last, &lines);
        self.send_raw(player_id, &msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::items::classification::{set_tier, TierPrices};
    use crate::items::item_type::{use_item_types, ItemType};

    const PLAYER: CreatureId = 1;
    const BACKPACK: u16 = 2854;
    const SWORD: u16 = 100;
    const CORES_SPENT: u32 = 5;

    fn world(items: &[(u16, u16, u8)], dust: u64, gold: u64) -> GameWorld {
        let item_type = |id, stackable, container| {
            let mut it = ItemType { id, name: format!("item {id}"), max_items: 20, ..ItemType::default() };
            (it.flags.pickupable, it.flags.stackable, it.flags.container) = (true, stackable, container);
            it
        };
        let mut sword = item_type(SWORD, false, false);
        (sword.upgrade_classification, sword.slot_position) = (4, ItemType::SLOTP_LEFT);
        let mut backpack = item_type(BACKPACK, false, true);
        backpack.slot_position = ItemType::SLOTP_BACKPACK;
        use_item_types([
            sword,
            backpack,
            item_type(ITEM_EXALTATION_CHEST, false, true),
            item_type(ITEM_FORGE_CORE, true, false),
            item_type(ITEM_FORGE_SLIVER, true, false),
        ]);
        for tier in 1..=10 {
            let prices =
                TierPrices { cores: tier, regular: 1000, convergence_fusion: 5000, convergence_transfer: 7000 };
            set_tier(4, tier, prices);
        }
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        world.add_creature(Creature::new(PLAYER, "Smith".into(), CreatureType::Player));
        let mut player = Player::new(PLAYER, 1);
        (player.capacity, player.forge.dust, player.forge.dust_limit, player.balance) = (100_000, dust, 100, gold);
        let mut backpack = Item::from_type_with_id(0, BACKPACK, 1);
        for &(id, count, tier) in items {
            let mut item = Item::from_type_with_id(0, id, count);
            item.tier = tier;
            backpack.ensure_container().unwrap().items.push(item);
        }
        player.inventory[SLOT_BACKPACK] = Some(backpack);
        world.players.insert(PLAYER, player);
        world
    }

    fn player(world: &GameWorld) -> &Player {
        &world.players[&PLAYER]
    }

    #[test]
    fn convergence_fusion_gives_a_chest_and_charges() {
        let mut world = world(&[(SWORD, 1, 3), (SWORD, 1, 3)], 130, 6000);
        assert!(world.forge_fuse(PLAYER, SWORD, 3, SWORD, false, false, true).is_ok());
        let smith = player(&world);
        assert_eq!((smith.forge_item_count(SWORD, 3), smith.forge_item_count(SWORD, 4)), (0, 1));
        assert_eq!(smith.carried_item_count(ITEM_EXALTATION_CHEST), 1);
        assert_eq!((smith.forge.dust, smith.balance), (0, 1000));
        assert_eq!(smith.forge.history.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn an_invalid_request_takes_nothing() {
        // No gold for it.
        let mut poor = world(&[(SWORD, 1, 3), (SWORD, 1, 3)], 200, 10);
        assert!(poor.forge_fuse(PLAYER, SWORD, 3, SWORD, false, false, true).is_err());
        assert_eq!((player(&poor).forge_item_count(SWORD, 3), player(&poor).forge.dust), (2, 200));
        // Only one item, and no core.
        let mut world = world(&[(SWORD, 1, 3)], 200, 10_000);
        assert!(world.forge_fuse(PLAYER, SWORD, 3, SWORD, false, false, false).is_err());
        assert!(world.forge_fuse(PLAYER, SWORD, 3, SWORD, true, false, false).is_err());
        assert_eq!((player(&world).forge_item_count(SWORD, 3), player(&world).balance), (1, 10_000));
    }

    #[test]
    fn transfer_moves_a_tier_less() {
        let items = [(SWORD, 1, 6), (SWORD, 1, 0), (ITEM_FORGE_CORE, 3, 0)];
        let mut world = world(&items, 100, 1000);
        world.players.get_mut(&PLAYER).unwrap().add_item_on_stash(ITEM_FORGE_CORE, 4);
        assert!(world.forge_transfer(PLAYER, SWORD, 6, SWORD, false).is_ok());
        let smith = player(&world);
        assert_eq!((smith.forge_item_count(SWORD, 5), smith.forge_item_count(SWORD, 6)), (1, 0));
        assert_eq!(smith.owned_count(ITEM_FORGE_CORE), 7 - CORES_SPENT, "the stash pays the rest");
        assert_eq!(smith.balance, 0);
    }

    #[test]
    fn conversions_use_real_items() {
        let mut world = world(&[], 90, 0);
        assert!(world.forge_convert(PLAYER, ForgeAction::DustToSlivers).is_ok());
        assert_eq!((player(&world).forge.dust, player(&world).carried_item_count(ITEM_FORGE_SLIVER)), (30, 3));
        assert!(world.forge_convert(PLAYER, ForgeAction::SliversToCores).is_err());
        assert_eq!(player(&world).carried_item_count(ITEM_FORGE_SLIVER), 3);
        assert!(world.forge_convert(PLAYER, ForgeAction::IncreaseLimit).is_ok());
        assert_eq!((player(&world).forge.dust, player(&world).forge.dust_limit), (5, 120));
        assert!(world.forge_convert(PLAYER, ForgeAction::IncreaseLimit).is_err());
    }

    #[test]
    fn the_event_changes_the_success_rate() {
        assert_eq!(success_rate(50, None, 15), 65);
        assert_eq!(success_rate(50, Some(120), 0), 70);
        assert_eq!(success_rate(50, Some(10), 15), 15);
    }
}
