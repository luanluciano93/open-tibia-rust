//! Prey actions of the client and the time the hunts spend.
//! C++ `IOPrey::parsePreyAction` and `IOPrey::checkPlayerPreys`.

use crate::config::{get_boolean, get_integer};
use crate::creatures::player::bestiary::race_index;
use crate::creatures::player::player::Player;
use crate::creatures::player::prey::{option, PreyBonusType, PreySlotState};
use crate::game::game::GameWorld;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const MESSAGE_STATUS: u8 = 30;
const PROCESSING_ERROR: &str =
    "There was an error while processing your action. Please try reopening the prey window.";

/// The `PreyAction_t` of the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreyAction {
    RerollList,
    RerollBonus,
    PickFromList(u8),
    OpenBestiary,
    PickFromBestiary(u16),
    SetOption(u8),
}

fn price(key: &str) -> u32 {
    get_integer(key).clamp(0, i64::from(u32::MAX)) as u32
}

/// `Err` carries what the dialog says; an accepted action changed the slot.
fn act(player: &mut Player, index: usize, action: PreyAction) -> Result<(), &'static str> {
    use PreyAction as A;

    const LOCKED: &str = "To unlock this prey slot first you must buy it on store.";
    const OCCUPIED: &str = "You already have an active monster on this prey slot.";
    const REPEATED: &str = "This creature is already selected on another slot.";

    let level = player.level;
    let slot = player.prey.slots.get(index).ok_or(LOCKED)?;
    if slot.state == PreySlotState::Locked {
        return Err(LOCKED);
    }
    let (occupied, can_select, free) = (slot.is_occupied(), slot.can_select(), slot.list_is_free());
    let bestiary = slot.state == PreySlotState::ListSelection;
    match action {
        A::RerollList => {
            if !free && !player.pay_with_bank(u64::from(player.prey_reroll_price())) {
                return Err("You don't have enought money to reroll the prey slot.");
            }
            let slot = &mut player.prey.slots[index];
            if free {
                slot.wait_for_free_list();
            }
            slot.erase(true);
            if slot.bonus_type != PreyBonusType::None {
                slot.state = PreySlotState::SelectionChangeMonster;
            }
            player.prey.reload_list(index, level);
        }
        A::OpenBestiary => {
            if !player.use_prey_cards(price("preySelectListPrice")) {
                return Err("You don't have enought prey cards to choose a monsters on the list.");
            }
            let slot = &mut player.prey.slots[index];
            slot.seconds_left = 0;
            slot.monster_race = 0;
            slot.state = PreySlotState::ListSelection;
        }
        A::PickFromBestiary(race) => {
            if occupied {
                return Err(OCCUPIED);
            }
            // The C++ takes any number; without a creature the slot would be lost.
            let kind = race_index().creature(race);
            let Some(kind) = kind.filter(|_| bestiary) else {
                return Err(PROCESSING_ERROR);
            };
            if player.prey.hunting(race).is_some() {
                return Err(REPEATED);
            }
            if !kind.is_preyable {
                return Err("This creature can't be select on prey. Please choose another one.");
            }
            player.prey.slots[index].hunt(race);
        }
        A::RerollBonus => {
            if !occupied {
                return Err("You don't have any active monster on this prey slot.");
            }
            if !player.use_prey_cards(price("preyBonusRerollPrice")) {
                return Err(
                    "You don't have enought prey cards to reroll this prey slot bonus type.",
                );
            }
            let slot = &mut player.prey.slots[index];
            slot.roll_bonus();
            slot.restart_time();
        }
        A::PickFromList(place) => {
            if occupied {
                return Err(OCCUPIED);
            }
            let list = &player.prey.slots[index].monster_list;
            let race = list.get(usize::from(place)).copied().filter(|_| can_select);
            let race = race.ok_or(PROCESSING_ERROR)?;
            if player.prey.hunting(race).is_some() {
                return Err(REPEATED);
            }
            player.prey.slots[index].hunt(race);
        }
        A::SetOption(choice) => {
            if choice == option::AUTOMATIC_REROLL
                && player.prey_cards < price("preyBonusRerollPrice")
            {
                return Err("You don't have enought prey cards to enable automatic reroll when your slot expire.");
            }
            if choice == option::LOCKED && player.prey_cards < price("preySelectListPrice") {
                return Err("You don't have enought prey cards to lock monster and bonus when the slot expire.");
            }
            player.prey.slots[index].option = choice;
        }
    }
    Ok(())
}

/// Takes `seconds` from a hunt. What to tell the player when it ended.
fn spend(player: &mut Player, index: usize, seconds: u16) -> Vec<&'static str> {
    let level = player.level;
    let slot = &mut player.prey.slots[index];
    if slot.seconds_left > seconds {
        slot.seconds_left -= seconds;
        return Vec::new();
    }
    let choice = slot.option;
    let texts = match choice {
        option::AUTOMATIC_REROLL if player.use_prey_cards(price("preyBonusRerollPrice")) => {
            let slot = &mut player.prey.slots[index];
            slot.roll_bonus();
            slot.restart_time();
            return vec!["Your prey bonus type and time has been succesfully reseted."];
        }
        option::AUTOMATIC_REROLL => {
            "You don't have enought prey cards to enable automatic reroll when your slot expire."
        }
        option::LOCKED if player.use_prey_cards(price("preySelectListPrice")) => {
            player.prey.slots[index].restart_time();
            return vec!["Your prey bonus time has been succesfully reseted."];
        }
        option::LOCKED => {
            "You don't have enought prey cards to lock monster and bonus when the slot expire."
        }
        _ => {
            player.prey.reload_list(index, level);
            "Your prey bonus has expired."
        }
    };
    player.prey.slots[index].erase(false);
    vec![texts]
}

impl Player {
    pub fn prey_reroll_price(&self) -> u32 {
        self.level.saturating_mul(price("preyRerollPricePerLevel"))
    }

    pub fn use_prey_cards(&mut self, amount: u32) -> bool {
        let left = self.prey_cards.checked_sub(amount);
        self.prey_cards = left.unwrap_or(self.prey_cards);
        left.is_some()
    }
}

impl GameWorld {
    pub fn prey_action(&mut self, player_id: CreatureId, slot: u8, action: PreyAction) {
        if !get_boolean("preySystemEnabled") {
            return;
        }
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        match act(player, usize::from(slot), action) {
            Ok(()) => {
                if action == PreyAction::RerollList {
                    self.refresh_held_windows(player_id);
                }
                self.send_prey_slot(player_id, slot);
            }
            Err(text) => {
                let mut msg = OutputMessage::new();
                send::send_message_dialog(&mut msg, text);
                self.send_raw(player_id, &msg);
            }
        }
    }

    /// One slot with the balances (C++ `Player::reloadPreySlot`).
    pub fn send_prey_slot(&self, player_id: CreatureId, slot: u8) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let Some(prey) = player.prey.slots.get(usize::from(slot)) else {
            return;
        };
        let mut msg = OutputMessage::new();
        send::send_prey_data(&mut msg, prey, player.is_premium());
        self.send_raw(player_id, &msg);
        self.send_resource_balances(player_id);
    }

    /// The hunts of a player lose time as the stamina does: the script that
    /// spends one spends the other (`player:removePreyStamina`).
    pub fn spend_prey_time(&mut self, player_id: CreatureId, seconds: u8) {
        for index in 0..3u8 {
            let Some(player) = self.players.get_mut(&player_id) else {
                return;
            };
            if !player.prey.slots[usize::from(index)].is_occupied() {
                continue;
            }
            let texts = spend(player, usize::from(index), u16::from(seconds));
            if texts.is_empty() {
                let left = player.prey.slots[usize::from(index)].seconds_left;
                let mut msg = OutputMessage::new();
                send::send_prey_time_left(&mut msg, index, left);
                self.send_raw(player_id, &msg);
                continue;
            }
            for text in texts {
                self.send_text_message(player_id, MESSAGE_STATUS, text);
            }
            self.send_prey_slot(player_id, index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunter() -> Player {
        let mut player = Player::new(1, 1);
        player.level = 100;
        let slot = &mut player.prey.slots[0];
        slot.state = PreySlotState::Selection;
        slot.monster_list = vec![5, 6];
        player
    }

    #[test]
    fn a_hunt_starts_from_the_list_and_does_not_repeat() {
        let mut player = hunter();
        assert_eq!(act(&mut player, 0, PreyAction::PickFromList(9)), Err(PROCESSING_ERROR));
        assert_eq!(act(&mut player, 0, PreyAction::PickFromList(1)), Ok(()));
        let slot = &player.prey.slots[0];
        assert_eq!((slot.state, slot.monster_race), (PreySlotState::Active, 6));
        assert_ne!(slot.bonus_type, PreyBonusType::None);
        assert!(act(&mut player, 0, PreyAction::PickFromList(0)).is_err(), "occupied");
        let second = &mut player.prey.slots[1];
        second.state = PreySlotState::Selection;
        second.monster_list = vec![6];
        assert!(act(&mut player, 1, PreyAction::PickFromList(0)).is_err(), "same creature");
        assert!(act(&mut player, 2, PreyAction::RerollList).is_err(), "locked");
    }

    #[test]
    fn cards_pay_for_the_bonus_and_the_bestiary() {
        let mut player = hunter();
        player.prey.slots[0].hunt(6);
        assert!(act(&mut player, 0, PreyAction::RerollBonus).is_err());
        player.prey_cards = 1 + price("preySelectListPrice");
        assert_eq!(act(&mut player, 0, PreyAction::RerollBonus), Ok(()));
        assert_eq!(act(&mut player, 0, PreyAction::OpenBestiary), Ok(()));
        assert_eq!(player.prey_cards, 0);
        assert_eq!(player.prey.slots[0].state, PreySlotState::ListSelection);
    }

    #[test]
    fn the_list_is_free_once_and_then_costs_by_level() {
        let mut player = hunter();
        assert_eq!(act(&mut player, 0, PreyAction::RerollList), Ok(()));
        assert!(act(&mut player, 0, PreyAction::RerollList).is_err());
        player.balance = u64::from(player.prey_reroll_price());
        assert_eq!(act(&mut player, 0, PreyAction::RerollList), Ok(()));
        assert_eq!(player.balance, 0);
    }

    #[test]
    fn an_ended_hunt_renews_with_cards_or_frees_the_slot() {
        let mut player = hunter();
        player.prey.slots[0].hunt(6);
        player.prey.slots[0].seconds_left = 90;
        assert!(spend(&mut player, 0, 60).is_empty());
        assert_eq!(player.prey.slots[0].seconds_left, 30);

        player.prey.slots[0].option = option::LOCKED;
        player.prey_cards = price("preySelectListPrice");
        spend(&mut player, 0, 60);
        assert_eq!((player.prey.slots[0].monster_race, player.prey_cards), (6, 0));
        assert!(player.prey.slots[0].seconds_left > 90);

        player.prey.slots[0].seconds_left = 10;
        spend(&mut player, 0, 60);
        let slot = &player.prey.slots[0];
        assert_eq!((slot.monster_race, slot.state), (0, PreySlotState::Selection));
        assert_eq!(slot.bonus_type, PreyBonusType::None);
    }
}
