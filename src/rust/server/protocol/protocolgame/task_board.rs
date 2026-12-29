//! Task board window (0x5B). C++ `sendBountyTaskData`, `sendWeeklyTaskData`
//! and `sendHuntingTaskShopData`.

use crate::creatures::player::systems::task_board::{
    talisman_cost, unlocked_difficulty, BountyState, BountyTask, BountyTasks, WeeklyTasks,
    MAX_REROLLS,
};
use crate::game::task_board::{Offer, OfferKind};
use crate::network::OutputMessage;

const OPCODE: u8 = 0x5B;

fn write_bounty(msg: &mut OutputMessage, index: u8, task: &BountyTask, claim: u8) {
    msg.write_u8(index);
    msg.write_u16(task.race_id);
    msg.write_u16(task.required_kills);
    msg.write_u32(task.reward_exp);
    msg.write_u8(task.reward_points);
    msg.write_u16(task.kills);
    msg.write_u8(claim);
    msg.write_u8(task.grade);
}

pub fn send_bounty(msg: &mut OutputMessage, tasks: &BountyTasks, now_ms: i64) {
    msg.write_u8(OPCODE);
    msg.write_u8(0);
    match tasks.state {
        BountyState::None => msg.write_u8(0),
        BountyState::Selection => {
            msg.write_u8(tasks.offers.len() as u8);
            for (index, offer) in tasks.offers.iter().enumerate() {
                write_bounty(msg, index as u8, offer, offer.claim);
            }
        }
        BountyState::Active | BountyState::Completed => {
            let claim = if tasks.state == BountyState::Completed { 2 } else { 1 };
            msg.write_u8(1);
            write_bounty(msg, tasks.active.index, &tasks.active, claim);
        }
    }
    msg.write_u8(tasks.rerolls);
    msg.write_u8(if tasks.rerolls >= MAX_REROLLS {
        2
    } else {
        u8::from(tasks.free_reroll_at > now_ms)
    });
    msg.write_u8(tasks.difficulty);
    for (path, &level) in tasks.talisman.iter().enumerate() {
        // C++ only knows the cost once the board was opened, which gives the lists.
        let cost = talisman_cost(path, level).filter(|_| level > 0 || !tasks.lists.is_empty());
        msg.write_u8(level);
        msg.write_u8(0);
        msg.write_u8(u8::from(cost.is_some()));
        msg.write_u16(cost.unwrap_or(0));
    }
    msg.write_u8(tasks.lists.len() as u8);
    for slot in &tasks.lists {
        msg.write_u8(u8::from(slot.unlocked));
        msg.write_u16(slot.preferred);
        msg.write_u16(slot.unwanted);
    }
}

/// `owned` counts what the player has of each delivery.
pub fn send_weekly(
    msg: &mut OutputMessage,
    tasks: &WeeklyTasks,
    level: u32,
    reset_at: u32,
    owned: impl Fn(u16) -> u32,
) {
    msg.write_u8(OPCODE);
    msg.write_u8(1);
    msg.write_u16(tasks.any_total);
    msg.write_u16(tasks.any_kills);
    msg.write_u8(tasks.kills.len() as u8);
    for task in &tasks.kills {
        msg.write_u16(task.race_id);
        msg.write_u16(task.total);
        msg.write_u16(task.kills);
    }
    msg.write_u8(tasks.deliveries.len() as u8);
    for task in &tasks.deliveries {
        msg.write_u8(task.index);
        msg.write_u16(task.item_id);
        msg.write_u8(task.unknown[0]);
        msg.write_u8(task.unknown[1]);
        msg.write_u32(task.total);
        msg.write_u32(if task.delivered != 0 { task.total } else { owned(task.item_id) });
        msg.write_u8(task.delivered);
    }
    msg.write_u8(tasks.multiplier);
    msg.write_u32(tasks.kill_exp);
    msg.write_u32(tasks.delivery_exp);
    msg.write_u8(tasks.kills_done);
    msg.write_u8(tasks.deliveries_done);
    msg.write_u8(tasks.finished);
    msg.write_u8(unlocked_difficulty(level));
    msg.write_u32(reset_at);
    msg.write_u8(u8::from(tasks.expansion));
    msg.write_u32(tasks.reward_points);
    msg.write_u32(tasks.reward_soul_seals);
}

/// `status` is what the button of an offer says; `promotions` counts the ones
/// bought and `points` is the balance.
pub fn send_shop(
    msg: &mut OutputMessage,
    offers: &[Offer],
    promotions: u16,
    points: u64,
    status: impl Fn(&Offer) -> u8,
) {
    msg.write_u8(OPCODE);
    msg.write_u8(2);
    let offers = &offers[..offers.len().min(usize::from(u8::MAX))];
    msg.write_u8(offers.len() as u8);
    for offer in offers {
        if offer.kind == OfferKind::Promotion {
            let price = Offer::promotion_price(promotions);
            msg.write_u8(OfferKind::Promotion as u8);
            msg.write_u16(promotions + 1);
            msg.write_u32(price.unwrap_or(0));
            msg.write_u8(match price {
                None => Offer::BOUGHT,
                Some(price) if points < u64::from(price) => Offer::NOT_ENOUGH_POINTS,
                Some(_) => Offer::AVAILABLE,
            });
            continue;
        }
        // The client has no entry for the expansion: it goes as an item.
        let kind = if offer.kind == OfferKind::Expansion { OfferKind::Item } else { offer.kind };
        msg.write_u8(kind as u8);
        msg.write_string(&offer.name);
        msg.write_string(&offer.description);
        msg.write_u32(offer.look_or_item);
        if kind == OfferKind::Outfit {
            msg.write_u8(offer.addon);
        }
        if kind == OfferKind::ItemPair {
            msg.write_u32(offer.second_item);
        }
        msg.write_u32(offer.price);
        msg.write_u8(status(offer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::systems::task_board::{WeeklyDeliveryTask, WeeklyKillTask};

    #[test]
    fn the_bounty_window_follows_the_state() {
        let mut tasks = BountyTasks { rerolls: 2, free_reroll_at: 10, ..BountyTasks::default() };
        let written = |tasks: &BountyTasks, now| {
            let mut msg = OutputMessage::new();
            send_bounty(&mut msg, tasks, now);
            msg.as_bytes().to_vec()
        };
        assert_eq!(written(&tasks, 5)[6..11], [0; 5], "no cost before the board is opened");
        tasks.prepare_lists();
        let empty = written(&tasks, 5);
        assert_eq!(empty[..6], [0x5B, 0, 0, 2, 1, 0]);
        assert_eq!(empty[6..11], [0, 0, 1, 5, 0], "the first level costs 5 points");
        assert_eq!(empty.len(), 6 + 4 * 5 + 1 + 5 * 5);
        assert_eq!(written(&tasks, 10)[4], 0, "the free reroll can be claimed");
        tasks.state = BountyState::Completed;
        tasks.active = BountyTask { race_id: 7, required_kills: 50, kills: 50, index: 2, ..BountyTask::default() };
        let done = written(&tasks, 5);
        assert_eq!(done[2..8], [1, 2, 7, 0, 50, 0]);
        assert_eq!(done[13..17], [50, 0, 2, 0], "the reward can be claimed");
    }

    #[test]
    fn a_delivery_shows_what_the_player_has() {
        let delivery = WeeklyDeliveryTask { item_id: 300, total: 9, ..WeeklyDeliveryTask::default() };
        let tasks = WeeklyTasks {
            kills: vec![WeeklyKillTask { race_id: 1, total: 2, kills: 1 }],
            deliveries: vec![delivery, WeeklyDeliveryTask { delivered: 1, ..delivery }],
            ..WeeklyTasks::default()
        };
        let mut msg = OutputMessage::new();
        send_weekly(&mut msg, &tasks, 150, 77, |_| 4);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[6..13], [1, 1, 0, 2, 0, 1, 0]);
        let have = |start: usize| u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap());
        assert_eq!((have(14 + 9), have(14 + 14 + 9)), (4, 9));
        let tail = &bytes[14 + 28..];
        assert_eq!(tail[12], 2, "level 150 opens the third difficulty");
        assert_eq!(tail.len(), 1 + 8 + 4 + 4 + 1 + 8);
    }
}
