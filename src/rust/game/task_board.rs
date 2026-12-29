//! Task board: the bounty hunts, the tasks of the week and their shop.
//! C++ `IOBountyTasks`, `IOWeeklyTasks` and the `Game::player*Task*` handlers.

use crate::config::{get_boolean, get_string, get_unsigned};
use crate::creatures::player::bestiary::race_index;
use crate::creatures::player::carry_add::decoration_kit;
use crate::creatures::player::combat_state::now_ms;
use crate::creatures::player::player::Player;
use crate::creatures::player::systems::task_board::{
    min_level, talisman_cost, BountyState, BountyTask, DeliveryItem, BOUNTY_CREATURES,
    LAST_DIFFICULTY, MAX_REROLLS, TALISMAN_PATHS,
};
use crate::enums::network::Resource;
use crate::game::game::GameWorld;
use crate::game::kv_store::{self, KvValue};
use crate::game::rates;
use crate::game::stance_system::{send_packet, BANNER_WEEKLY_TASK_ANY_CREATURE};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::refs::{can_player_wear_outfit, has_player_mount, set_player_mount, unlock_outfit};
use crate::server::protocol::protocolgame::{send, task_board as packets};
use crate::utils::definitions::CreatureId;
use mlua::{Lua, Table};
use sqlx::MySqlPool;

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_STATUS: u8 = 30;
const CLEAR_LIST_COST: u32 = 10;
/// Points for each list slot, by its place.
const LIST_COSTS: [u32; 5] = [0, 300, 600, 900, 1200];
const MOST_PROMOTIONS: u16 = 50;
const WEEK_SECONDS: u32 = 7 * 24 * 60 * 60;
const DELIVERY_REFRESH_MS: i64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OfferKind {
    Item = 0,
    Mount = 1,
    Outfit = 2,
    ItemPair = 3,
    Promotion = 4,
    Expansion = 5,
}

/// Something the hunting task points buy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub kind: OfferKind,
    pub name: String,
    pub description: String,
    pub look_or_item: u32,
    pub addon: u8,
    pub second_item: u32,
    pub price: u32,
}

impl Offer {
    pub const AVAILABLE: u8 = 0;
    pub const NOT_ENOUGH_POINTS: u8 = 2;
    const REQUIRES_OUTFIT: u8 = 3;
    pub const BOUGHT: u8 = 4;

    /// Price of the next wheel point after `bought`, while there is one.
    pub fn promotion_price(bought: u16) -> Option<u32> {
        let bought = u32::from(bought);
        (bought < u32::from(MOST_PROMOTIONS)).then(|| 100 + 50 * bought * (bought + 1))
    }

    fn look(&self) -> u16 {
        u16::try_from(self.look_or_item).unwrap_or(0)
    }

    fn mount(&self) -> Option<u16> {
        let mounts = crate::io::xml::get_all_mounts().iter();
        mounts.into_iter().find(|mount| mount.client_id == self.look()).map(|mount| mount.id)
    }

    /// The table has the look of one sex; the other one has it by name.
    fn outfit_of(&self, player: &Player) -> Option<u16> {
        use crate::io::xml::get_outfits_for_sex;
        let own = get_outfits_for_sex(player.sex as u8);
        if own.iter().any(|outfit| outfit.look_type == self.look()) {
            return Some(self.look());
        }
        let all = (0..=1).flat_map(get_outfits_for_sex);
        let name = all.into_iter().find(|outfit| outfit.look_type == self.look())?.name.as_str();
        own.iter().find(|outfit| outfit.name == name).map(|outfit| outfit.look_type)
    }

    /// C++ `getPlayerOfferStatus`.
    fn status_for(&self, player: &Player) -> u8 {
        let wears = |addon| {
            self.outfit_of(player).is_some_and(|look| can_player_wear_outfit(player, look, addon))
        };
        let bought = match self.kind {
            OfferKind::Outfit => wears(self.addon),
            OfferKind::Mount => self.mount().is_some_and(|id| has_player_mount(player, id)),
            OfferKind::Expansion => player.weekly_tasks.expansion,
            _ => false,
        };
        if bought {
            Self::BOUGHT
        } else if self.kind == OfferKind::Outfit && self.addon > 0 && !wears(0) {
            Self::REQUIRES_OUTFIT
        } else {
            Self::AVAILABLE
        }
    }
}

/// What the datapack and the calendar say about the board.
#[derive(Debug, Clone, Default)]
pub struct TaskBoard {
    pub offers: Vec<Offer>,
    pub deliveries: Vec<DeliveryItem>,
    /// Unix time of the end of the week.
    pub reset_at: u32,
}

fn read_offer(row: &Table) -> mlua::Result<Option<Offer>> {
    let number = |key: &str| Ok::<u32, mlua::Error>(row.get::<Option<u32>>(key)?.unwrap_or(0));
    let text = |key: &str| Ok::<String, mlua::Error>(row.get::<Option<String>>(key)?.unwrap_or_default());
    let kind = match number("offerType")? {
        0 => OfferKind::Item,
        1 => OfferKind::Mount,
        2 => OfferKind::Outfit,
        3 => OfferKind::ItemPair,
        4 => OfferKind::Promotion,
        5 => OfferKind::Expansion,
        _ => return Ok(None),
    };
    let offer = Offer {
        kind,
        name: text("name")?,
        description: text("description")?,
        look_or_item: number("looktypeOrItemId")?,
        addon: number("addon")? as u8,
        second_item: number("itemId2")?,
        price: number("price")?,
    };
    let known = match kind {
        OfferKind::Mount => offer.mount().is_some(),
        OfferKind::Outfit => (0..=1)
            .flat_map(crate::io::xml::get_outfits_for_sex)
            .any(|outfit| outfit.look_type == offer.look()),
        _ => true,
    };
    if !known {
        tracing::warn!("Task shop offer '{}' has unknown look {}", offer.name, offer.look_or_item);
    }
    Ok(known.then_some(offer))
}

fn weekday(name: &str) -> u32 {
    const DAYS: [&str; 7] =
        ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
    DAYS.iter().position(|day| day.eq_ignore_ascii_case(name)).unwrap_or_else(|| {
        tracing::warn!("Invalid weekly day '{name}', using monday");
        1
    }) as u32
}

/// Next server save of the reset day, in the time zone of the server.
/// C++ `getNextResetTimestamp`.
fn next_reset(lua: &Lua) -> mlua::Result<u32> {
    let day = weekday(&get_string("weeklyTasksResetDay"));
    let save_time = get_string("globalServerSaveTime");
    let mut parts = save_time.split(':').map(|part| part.trim().parse::<u32>().unwrap_or(0));
    let (hour, minute, second) =
        (parts.next().unwrap_or(6), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    lua.load(
        "local day, hour, min, sec = ...\n\
         local now = os.time()\n\
         local at = os.date('*t', now)\n\
         local function save(days)\n\
             return os.time({ year = at.year, month = at.month, day = at.day + days, hour = hour, min = min, sec = sec })\n\
         end\n\
         local days = (7 + day - (at.wday - 1)) % 7\n\
         local reset = save(days)\n\
         return reset > now and reset or save(7)",
    )
    .set_name("weekly_reset")
    .call((day, hour, minute, second))
}

impl TaskBoard {
    /// Reads the tables of `data/scripts/lib/task_board_*.lua`.
    pub fn load(lua: &Lua) -> mlua::Result<Self> {
        let mut board = Self { reset_at: next_reset(lua)?, ..Self::default() };
        let globals = lua.globals();
        if let Some(rows) = globals.get::<Option<Table>>("HUNT_TASK_SHOP_OFFERS")? {
            for row in rows.sequence_values::<Table>() {
                board.offers.extend(read_offer(&row?)?);
            }
        }
        if let Some(rows) = globals.get::<Option<Table>>("WEEKLY_DELIVERY_ITEMS")? {
            for row in rows.sequence_values::<Table>() {
                let row = row?;
                let item = DeliveryItem { item_id: row.get("itemId")?, count: row.get("count")? };
                if item.item_id != 0 && item.count != 0 {
                    board.deliveries.push(item);
                }
            }
        }
        tracing::info!(
            "Task board: {} shop offers, {} delivery items",
            board.offers.len(),
            board.deliveries.len()
        );
        Ok(board)
    }

    /// The week that ended while the server was down: who had tasks gets the
    /// reward at the next login. C++ `checkWeeklyResetOnStartup`.
    pub async fn close_past_week(&self, pool: &MySqlPool) -> Result<(), sqlx::Error> {
        if !get_boolean("weeklyTasksEnabled") {
            return Ok(());
        }
        let last = self.reset_at.saturating_sub(WEEK_SECONDS);
        if crate::database::task_board::close_week(pool, last).await? {
            tracing::info!("Weekly tasks: the week that ended at {last} will be rewarded");
        }
        Ok(())
    }
}

/// What the client asks of the board (0x5F).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardAction {
    OpenBounty,
    OpenWeekly,
    BountyDifficulty(u8),
    Reroll,
    ClaimReroll,
    SelectBounty(u8),
    ClaimBounty,
    UpgradeTalisman(u8),
    Deliver(u8),
    WeeklyDifficulty(u8),
    OpenShop,
    Buy(u8),
    UnlockList,
    /// Slot and creature, 0 to clear it.
    Prefer(u16, u16),
    Avoid(u16, u16),
}

impl BoardAction {
    pub fn parse(option: u8, data: &[u8]) -> Option<Self> {
        let byte = || data.first().copied();
        let word = |at: usize| Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]));
        Some(match option {
            0 => Self::OpenBounty,
            1 => Self::OpenWeekly,
            2 => Self::BountyDifficulty(byte()?),
            3 => Self::Reroll,
            4 => Self::ClaimReroll,
            5 => Self::SelectBounty(byte()?),
            6 => Self::ClaimBounty,
            7 => Self::UpgradeTalisman(byte()?),
            8 => Self::Deliver(byte()?),
            9 => Self::WeeklyDifficulty(byte()?),
            10 => Self::OpenShop,
            11 => Self::Buy(byte()?),
            // The client always sends slot 0.
            12 => Self::UnlockList,
            13 => Self::Prefer(word(0)?, 0),
            14 => Self::Avoid(word(0)?, 0),
            15 => Self::Prefer(word(0)?, word(2)?),
            16 => Self::Avoid(word(0)?, word(2)?),
            _ => return None,
        })
    }

    fn is_weekly(self) -> bool {
        matches!(
            self,
            Self::OpenWeekly | Self::Deliver(_) | Self::WeeklyDifficulty(_) | Self::OpenShop | Self::Buy(_)
        )
    }
}

fn multiplier(key: &str) -> u32 {
    get_unsigned(key).clamp(1, u64::from(u32::MAX)) as u32
}

/// `item_id` in the depot, at any depth.
fn count_in(items: &[Item], item_id: u16) -> u32 {
    let inside = |item: &Item| item.container.as_ref().map_or(0, |bag| count_in(&bag.items, item_id));
    items.iter().fold(0, |sum: u32, item| {
        let own = if item.type_id == item_id { u32::from(item.count.max(1)) } else { inside(item) };
        sum.saturating_add(own)
    })
}

impl Player {
    fn deliverable(&self, item_id: u16) -> u32 {
        self.carried_item_count(item_id)
            .saturating_add(self.get_stash_item_count(item_id))
            .saturating_add(count_in(&self.depot_boxes, item_id))
    }

    /// Inventory first, then the stash and the depot.
    fn take_delivery(&mut self, item_id: u16, amount: u32) -> bool {
        if self.deliverable(item_id) < amount {
            return false;
        }
        let mut missing = amount;
        let carried = self.carried_item_count(item_id).min(missing);
        if carried > 0 && self.remove_carried_items(item_id, carried) {
            missing -= carried;
        }
        let stowed = self.get_stash_item_count(item_id).min(missing);
        if stowed > 0 && self.withdraw_item(item_id, stowed) {
            missing -= stowed;
        }
        for items in self.depot_mut() {
            items.retain_mut(|item| !crate::creatures::player::carried::take_from(item, item_id, &mut missing));
        }
        missing == 0
    }
}

/// `Err` is what the dialog says.
type Answer = Result<(), &'static str>;

impl GameWorld {
    pub fn task_board_action(&mut self, player_id: CreatureId, action: BoardAction) {
        use BoardAction as A;
        let key = if action.is_weekly() { "weeklyTasksEnabled" } else { "bountyTasksEnabled" };
        if !get_boolean(key) || !self.players.contains_key(&player_id) {
            return;
        }
        let result = match action {
            A::OpenBounty => self.open_bounty(player_id),
            A::BountyDifficulty(difficulty) => {
                self.choose_bounty_difficulty(player_id, difficulty);
                return;
            }
            A::Reroll => self.reroll_bounty(player_id),
            A::ClaimReroll => self.claim_reroll(player_id),
            A::SelectBounty(index) => self.select_bounty(player_id, index),
            A::ClaimBounty => self.claim_bounty(player_id),
            A::UpgradeTalisman(path) => self.upgrade_talisman(player_id, path),
            A::UnlockList => self.unlock_bounty_list(player_id),
            A::Prefer(slot, race) => self.set_bounty_list(player_id, slot, race, true),
            A::Avoid(slot, race) => self.set_bounty_list(player_id, slot, race, false),
            A::OpenWeekly => {
                self.close_player_week(player_id);
                if let Some(player) = self.players.get_mut(&player_id) {
                    if player.weekly_tasks.kills.is_empty() {
                        player.weekly_tasks.finished = 1;
                    }
                }
                self.send_weekly_tasks(player_id);
                return;
            }
            A::WeeklyDifficulty(difficulty) => {
                self.choose_weekly_difficulty(player_id, difficulty);
                return;
            }
            A::Deliver(index) => {
                self.deliver_weekly(player_id, index);
                return;
            }
            A::OpenShop | A::Buy(_) => {
                if let A::Buy(index) = action {
                    if let Err(text) = self.buy_task_offer(player_id, index) {
                        self.show_dialog(player_id, text);
                    }
                }
                self.send_task_shop(player_id);
                return;
            }
        };
        if let Err(text) = result {
            self.show_dialog(player_id, text);
        }
        self.send_bounty_tasks(player_id);
    }

    fn show_dialog(&self, player_id: CreatureId, text: &str) {
        send_packet(self, player_id, |msg| send::send_message_dialog(msg, text));
    }

    fn open_bounty(&mut self, player_id: CreatureId) -> Answer {
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        if player.base_vocation() == 0 {
            return Err("Bounty Tasks are not available in Rookgaard.");
        }
        let tasks = &mut player.bounty_tasks;
        let (bestiary, mut rng) = (&race_index().creatures, rand::thread_rng());
        match tasks.state {
            BountyState::None => tasks.draw_offers(bestiary, &mut rng),
            BountyState::Selection if tasks.offers.len() < BOUNTY_CREATURES => {
                tasks.fill_offers(bestiary, &mut rng);
            }
            _ => {}
        }
        Ok(())
    }

    /// The new difficulty is for the next offers.
    fn choose_bounty_difficulty(&mut self, player_id: CreatureId, difficulty: u8) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        if difficulty > LAST_DIFFICULTY {
            return;
        }
        let level = min_level(difficulty);
        if player.level >= level {
            player.bounty_tasks.difficulty = difficulty;
            return;
        }
        let text = format!("You need level {level} or higher to select this difficulty.");
        self.send_text_message(player_id, MESSAGE_FAILURE, &text);
        self.send_bounty_tasks(player_id);
    }

    fn reroll_bounty(&mut self, player_id: CreatureId) -> Answer {
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let tasks = &mut player.bounty_tasks;
        let now = now_ms();
        if tasks.free_reroll_at <= now {
            tasks.free_reroll_at = next_free_reroll(now);
        } else if tasks.rerolls > 0 {
            tasks.rerolls -= 1;
        } else {
            return Err("You don't have any reroll tokens available.");
        }
        tasks.draw_offers(&race_index().creatures, &mut rand::thread_rng());
        self.refresh_task_icons(player_id);
        Ok(())
    }

    fn claim_reroll(&mut self, player_id: CreatureId) -> Answer {
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let tasks = &mut player.bounty_tasks;
        let now = now_ms();
        if tasks.rerolls >= MAX_REROLLS {
            return Err("You already have the maximum number of reroll tokens.");
        }
        if tasks.free_reroll_at > now {
            return Err("You cannot claim a daily reroll right now.");
        }
        tasks.rerolls += 1;
        tasks.free_reroll_at = next_free_reroll(now);
        self.send_text_message(player_id, MESSAGE_STATUS, "You have claimed a daily reroll token.");
        Ok(())
    }

    fn select_bounty(&mut self, player_id: CreatureId, index: u8) -> Answer {
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let tasks = &mut player.bounty_tasks;
        if tasks.state != BountyState::Selection {
            return Err("You don't have any tasks available to select.");
        }
        let offer = tasks.offers.get(usize::from(index)).ok_or("Invalid task selection.")?;
        tasks.active = BountyTask { kills: 0, index, ..offer.clone() };
        tasks.state = BountyState::Active;
        tasks.offers.clear();
        self.refresh_task_icons(player_id);
        Ok(())
    }

    fn claim_bounty(&mut self, player_id: CreatureId) -> Answer {
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let tasks = &mut player.bounty_tasks;
        if tasks.state != BountyState::Completed {
            return Err("You don't have a completed task to claim.");
        }
        let task = std::mem::take(&mut tasks.active);
        let experience = task.reward_exp.saturating_mul(multiplier("bountyTasksExpMultiplier"));
        let points = u32::from(task.reward_points)
            .saturating_mul(multiplier("bountyTasksPointsMultiplier"))
            .min(u32::from(u8::MAX));
        tasks.points = tasks.points.saturating_add(points);
        let rerolls = multiplier("bountyTasksRerollMultiplier").min(u32::from(u8::MAX)) as u8;
        tasks.rerolls = tasks.rerolls.saturating_add(rerolls);
        tasks.draw_offers(&race_index().creatures, &mut rand::thread_rng());
        rates::add_experience(&mut *self, player_id, None, u64::from(experience), true);
        let text = format!(
            "You have claimed your bounty task reward! (+{experience} exp, +{points} bounty points)"
        );
        self.send_text_message(player_id, MESSAGE_STATUS, &text);
        self.refresh_task_icons(player_id);
        Ok(())
    }

    fn upgrade_talisman(&mut self, player_id: CreatureId, path: u8) -> Answer {
        let path = usize::from(path);
        let Some(player) = self.players.get_mut(&player_id).filter(|_| path < TALISMAN_PATHS) else {
            return Ok(());
        };
        let tasks = &mut player.bounty_tasks;
        let cost = talisman_cost(path, tasks.talisman[path])
            .ok_or("This talisman path upgrade is not available.")?;
        tasks.points = tasks
            .points
            .checked_sub(u32::from(cost))
            .ok_or("You don't have enough bounty points to upgrade this talisman path.")?;
        tasks.talisman[path] += 1;
        Ok(())
    }

    fn unlock_bounty_list(&mut self, player_id: CreatureId) -> Answer {
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let tasks = &mut player.bounty_tasks;
        tasks.prepare_lists();
        let next = tasks.lists.iter().position(|slot| !slot.unlocked);
        let Some((slot, cost)) = next.and_then(|slot| Some((slot, LIST_COSTS.get(slot)?))) else {
            return Ok(());
        };
        tasks.points = tasks
            .points
            .checked_sub(*cost)
            .ok_or("You don't have enough bounty points to unlock this list slot.")?;
        tasks.lists[slot].unlocked = true;
        Ok(())
    }

    fn set_bounty_list(&mut self, player_id: CreatureId, slot: u16, race: u16, preferred: bool) -> Answer {
        if race != 0 && race_index().creature(race).is_none() {
            return Ok(());
        }
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let tasks = &mut player.bounty_tasks;
        tasks.prepare_lists();
        let Some(list) = tasks.lists.get_mut(usize::from(slot)).filter(|list| list.unlocked) else {
            return Ok(());
        };
        let entry = if preferred { &mut list.preferred } else { &mut list.unwanted };
        if race == 0 && *entry != 0 {
            tasks.points = tasks
                .points
                .checked_sub(CLEAR_LIST_COST)
                .ok_or("You don't have enough bounty points to clear this slot.")?;
        }
        *entry = race;
        Ok(())
    }

    /// Pays the week that ended. C++ `initializeWeeklyTasks` and
    /// `checkWeeklyRewardsOnLogin`.
    fn close_player_week(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        if std::mem::take(&mut player.weekly_tasks.needs_reward) {
            self.perform_weekly_reset(player_id);
        }
    }

    /// C++ `performWeeklyReset`: the old tasks stay on show until the player
    /// chooses the next difficulty.
    pub fn perform_weekly_reset(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let week = &mut player.weekly_tasks;
        if !week.is_running() {
            return;
        }
        week.finished = 1;
        let done = week.tasks_done();
        if done == 0 {
            return;
        }
        week.update_reward();
        let points = week.reward_points;
        player.task_points = player.task_points.saturating_add(u64::from(points));
        player.soulseal_points = player.soulseal_points.saturating_add(u64::from(done));
        let text = format!(
            "[Weekly Tasks] Week ended! You completed {done} tasks.\n  Hunting Task Points: +{points}\n  Soulseals: +{done}"
        );
        self.send_text_message(player_id, MESSAGE_EVENT_ADVANCE, &text);
        self.send_task_balances(player_id);
    }

    fn choose_weekly_difficulty(&mut self, player_id: CreatureId, difficulty: u8) {
        let Some(player) = self.players.get(&player_id).filter(|_| difficulty <= LAST_DIFFICULTY) else {
            return;
        };
        if player.weekly_tasks.is_running() {
            let text = "You have already chosen your weekly tasks for this week.";
            self.send_text_message(player_id, MESSAGE_STATUS, text);
            self.send_weekly_tasks(player_id);
            return;
        }
        let level = min_level(difficulty);
        if player.level < level {
            let text = format!("You need at least level {level} to select this difficulty.");
            self.send_text_message(player_id, MESSAGE_STATUS, &text);
            return;
        }
        self.start_week(player_id, difficulty);
        self.send_weekly_tasks(player_id);
        self.refresh_task_icons(player_id);
    }

    pub fn start_week(&mut self, player_id: CreatureId, difficulty: u8) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let (bestiary, items) = (&race_index().creatures, &self.task_board.deliveries);
        let level = player.level;
        player.weekly_tasks.start(difficulty, level, bestiary, items, &mut rand::thread_rng());
    }

    fn deliver_weekly(&mut self, player_id: CreatureId, index: u8) {
        let index = usize::from(index);
        let task = self.players.get(&player_id).and_then(|p| p.weekly_tasks.deliveries.get(index));
        let Some(task) = task.copied().filter(|task| task.delivered == 0) else { return };
        let taken = self.change_carried(player_id, |player| player.take_delivery(task.item_id, task.total));
        if taken != Some(true) {
            return;
        }
        self.send_depot_windows(player_id);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let week = &mut player.weekly_tasks;
        if let Some(task) = week.deliveries.get_mut(index) {
            task.collected = task.total;
            task.delivered = 1;
        }
        week.deliveries_done = week.deliveries_done.saturating_add(1);
        week.update_reward();
        let experience = u64::from(week.delivery_exp);
        rates::add_experience(&mut *self, player_id, None, experience, false);
        let text = "You have completed a weekly delivery task!";
        self.send_text_message(player_id, MESSAGE_STATUS, text);
        self.send_weekly_tasks(player_id);
    }

    /// C++ `onCreatureKill` of both kinds of task.
    pub(crate) fn count_task_kill(&mut self, player_id: CreatureId, race_id: u16) {
        self.count_bounty_kill(player_id, race_id);
        self.count_weekly_kill(player_id, race_id);
    }

    fn count_bounty_kill(&mut self, player_id: CreatureId, race_id: u16) {
        if !get_boolean("bountyTasksEnabled") {
            return;
        }
        let times = get_unsigned("bountyTasksKillMultiplier").min(u64::from(u16::MAX)) as u16;
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let Some(done) = player.bounty_tasks.count_kill(race_id, times) else { return };
        if done {
            let text = "You have completed your bounty task! Claim your reward.";
            self.send_text_message(player_id, MESSAGE_STATUS, text);
            send_packet(self, player_id, |msg| send::send_banner_bounty_task(msg, race_id));
            self.refresh_task_icons(player_id);
        }
        self.send_bounty_tasks(player_id);
    }

    fn count_weekly_kill(&mut self, player_id: CreatureId, race_id: u16) {
        if !get_boolean("weeklyTasksEnabled") {
            return;
        }
        let any = race_index()
            .creature(race_id)
            .is_some_and(|kind| kind.experience > 0 && kind.is_preyable && !kind.is_prey_exclusive);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let experience = u64::from(player.weekly_tasks.kill_exp);
        let kill = player.weekly_tasks.count_kill(race_id, any);
        if kill.any_done {
            rates::add_experience(&mut *self, player_id, None, experience, false);
            let text = "You have completed the weekly 'any creature' kill task!";
            self.send_text_message(player_id, MESSAGE_STATUS, text);
            send_packet(self, player_id, |msg| {
                send::send_banner_type(msg, BANNER_WEEKLY_TASK_ANY_CREATURE);
            });
        }
        if kill.creature_done {
            rates::add_experience(&mut *self, player_id, None, experience, false);
            let text = "You have completed a weekly kill task!";
            self.send_text_message(player_id, MESSAGE_STATUS, text);
            send_packet(self, player_id, |msg| send::send_banner_weekly_task(msg, race_id));
            self.refresh_task_icons(player_id);
        }
        if kill.counted {
            self.send_weekly_tasks(player_id);
        }
    }

    /// C++ `buyShopOffer`; `Err` is what the dialog says.
    fn buy_task_offer(&mut self, player_id: CreatureId, index: u8) -> Answer {
        let Some(offer) = self.task_board.offers.get(usize::from(index)).cloned() else {
            tracing::warn!("Player {player_id} asked for unknown task shop offer {index}");
            return Ok(());
        };
        let Some(player) = self.players.get_mut(&player_id) else { return Ok(()) };
        let price = match offer.kind {
            OfferKind::Promotion => Offer::promotion_price(player.wheel.extra_points_hunting)
                .ok_or("You have already purchased the maximum number of promotion points.")?,
            _ => offer.price,
        };
        let points = player
            .task_points
            .checked_sub(u64::from(price))
            .ok_or("You don't have enough Hunting Task Points to purchase this offer.")?;
        match (offer.status_for(player), offer.kind) {
            (Offer::BOUGHT, OfferKind::Mount) => return Err("You already have this mount."),
            (Offer::BOUGHT, OfferKind::Outfit) => return Err("You already have this outfit."),
            (Offer::BOUGHT, _) => {
                return Err("You already have the Permanent Weekly Task Expansion.");
            }
            (Offer::REQUIRES_OUTFIT, _) => return Err("You need the base outfit first."),
            _ => {}
        }
        let text = match offer.kind {
            OfferKind::Item | OfferKind::ItemPair => {
                // Both halves of a bed come out of the kit of the first one.
                let it = get_item_type(offer.look())
                    .ok_or("Failed to create item. Please contact an administrator.")?;
                let item = if it.is_wrapable() || !it.flags.pickupable {
                    decoration_kit(it)
                } else {
                    Item::from_type_with_id(0, it.id, 1)
                };
                player.depot_inbox.items.push(item);
                format!("You have purchased: {}. Check your inbox.", offer.name)
            }
            OfferKind::Mount => {
                if let Some(id) = offer.mount() {
                    set_player_mount(player, id, true);
                }
                format!("You have unlocked the mount: {}", offer.name)
            }
            OfferKind::Outfit => {
                if let Some(look) = offer.outfit_of(player) {
                    unlock_outfit(player, look, offer.addon);
                }
                format!("You have unlocked the outfit: {}", offer.name)
            }
            OfferKind::Promotion => {
                player.wheel.extra_points_hunting += 1;
                kv_store::scoped("player")
                    .scoped(&player.id.to_string())
                    .scoped("wheel-of-destiny")
                    .set(
                        "hunting-task-shop-extra-points",
                        KvValue::Int(i64::from(player.wheel.extra_points_hunting)),
                    );
                "You have purchased an extra Wheel of Destiny promotion point.".to_owned()
            }
            OfferKind::Expansion => {
                player.weekly_tasks.expansion = true;
                "You have purchased the Permanent Weekly Task Expansion! Your weekly tasks will now have 9 slots instead of 6.".to_owned()
            }
        };
        player.task_points = points;
        self.send_depot_windows(player_id);
        self.send_text_message(player_id, MESSAGE_STATUS, &text);
        Ok(())
    }

    /// C++ `sendTaskBoardResourceBalance`.
    pub fn send_task_balances(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        send_packet(self, player_id, |msg| {
            for resource in [Resource::BountyPoints, Resource::TaskHunting, Resource::SoulSealsPoints] {
                send::send_resource_balance(msg, resource as u8, player.resource_balance(resource));
            }
        });
    }

    pub fn send_bounty_tasks(&self, player_id: CreatureId) {
        self.send_task_balances(player_id);
        let Some(player) = self.players.get(&player_id) else { return };
        send_packet(self, player_id, |msg| {
            packets::send_bounty(msg, &player.bounty_tasks, now_ms());
        });
    }

    pub fn send_weekly_tasks(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let week = &mut player.weekly_tasks;
        if !week.kills.is_empty() || !week.deliveries.is_empty() {
            let (bestiary, items) = (&race_index().creatures, &self.task_board.deliveries);
            week.fill(bestiary, items, &mut rand::thread_rng());
        }
        let Some(player) = self.players.get(&player_id) else { return };
        send_packet(self, player_id, |msg| {
            let reset_at = self.task_board.reset_at;
            packets::send_weekly(msg, &player.weekly_tasks, player.level, reset_at, |item_id| {
                player.deliverable(item_id)
            });
        });
    }

    pub fn send_task_shop(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        send_packet(self, player_id, |msg| {
            let points = player.task_points;
            send::send_resource_balance(msg, Resource::TaskHunting as u8, points);
            let promotions = player.wheel.extra_points_hunting;
            packets::send_shop(msg, &self.task_board.offers, promotions, points, |offer| {
                offer.status_for(player)
            });
        });
    }

    /// The marks over the creatures on screen, after the tasks changed.
    pub fn refresh_task_icons(&self, player_id: CreatureId) {
        let (Some(player), Some(me)) = (self.players.get(&player_id), self.creatures.get(&player_id))
        else {
            return;
        };
        for id in self.spatial.get_in_range_multifloor_default(&me.position) {
            let Some(creature) = self.creatures.get(&id).filter(|_| self.monsters.contains_key(&id)) else {
                continue;
            };
            let race = self.resolve_creature_race_id_local(id);
            send_packet(self, player_id, |msg| {
                send::send_creature_icon_with_augment(msg, id, &creature.icons, player, race);
            });
        }
    }

    pub(crate) fn show_task_board_on_login(&mut self, player_id: CreatureId) {
        if get_boolean("weeklyTasksEnabled") {
            self.close_player_week(player_id);
            self.send_weekly_tasks(player_id);
        }
        if get_boolean("bountyTasksEnabled") {
            self.send_bounty_tasks(player_id);
        }
        self.refresh_task_icons(player_id);
    }

    /// The inventory changed: the window of the week shows how many of the
    /// wanted items the player has, at most once a second.
    pub(crate) fn refresh_deliveries(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let (shown_at, shown) = player.weekly_tasks.deliveries_shown;
        let wanted: Vec<u16> = player.weekly_tasks.wanted_items().collect();
        if wanted.is_empty() || now_ms() - shown_at < DELIVERY_REFRESH_MS {
            return;
        }
        let mut carried = 0u32;
        player.visit_carried(|item| {
            if wanted.contains(&item.type_id) {
                carried = carried.saturating_add(u32::from(item.count.max(1)));
            }
        });
        if carried != shown {
            player.weekly_tasks.deliveries_shown = (now_ms(), carried);
            self.send_weekly_tasks(player_id);
        }
    }
}

fn next_free_reroll(now: i64) -> i64 {
    let wait = get_unsigned("bountyTasksFreeRerollTime").min(u64::from(u32::MAX));
    now + wait as i64 * 1000
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::systems::task_board::{BountyTasks, WeeklyDeliveryTask, WeeklyKillTask};

    const PLAYER: CreatureId = 7;
    const BONE: u16 = 3115;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        let mut player = Player::new(PLAYER, 1);
        player.level = 100;
        player.vocation = crate::enums::creature::VocationType::Knight;
        world.players.insert(PLAYER, player);
        world
    }

    fn offer(kind: OfferKind, look_or_item: u32, price: u32) -> Offer {
        Offer {
            kind,
            name: "x".into(),
            description: String::new(),
            look_or_item,
            addon: 0,
            second_item: 0,
            price,
        }
    }

    #[test]
    fn the_client_options_are_read_as_the_cpp_does() {
        use BoardAction as A;
        assert_eq!(BoardAction::parse(0, &[]), Some(A::OpenBounty));
        assert_eq!(BoardAction::parse(5, &[2]), Some(A::SelectBounty(2)));
        assert_eq!(BoardAction::parse(5, &[]), None);
        assert_eq!(BoardAction::parse(11, &[3, 1]), Some(A::Buy(3)));
        assert_eq!(BoardAction::parse(13, &[1, 0]), Some(A::Prefer(1, 0)));
        assert_eq!(BoardAction::parse(16, &[1, 0, 5, 1]), Some(A::Avoid(1, 0x105)));
        assert_eq!(BoardAction::parse(16, &[1, 0, 5]), None);
        assert_eq!(BoardAction::parse(17, &[]), None);
    }

    #[test]
    fn a_finished_hunt_pays_once() {
        let mut world = world();
        let player = world.players.get_mut(&PLAYER).expect("player");
        player.bounty_tasks = BountyTasks::hunting(7);
        player.bounty_tasks.active.reward_points = 27;
        assert!(world.claim_bounty(PLAYER).is_err(), "not over yet");
        world.count_task_kill(PLAYER, 7);
        world.players.get_mut(&PLAYER).expect("player").bounty_tasks.state = BountyState::Completed;
        assert!(world.claim_bounty(PLAYER).is_ok());
        assert!(world.claim_bounty(PLAYER).is_err());
        let tasks = &world.players[&PLAYER].bounty_tasks;
        assert_eq!((tasks.points, tasks.rerolls), (27, 1));
    }

    #[test]
    fn points_open_lists_and_levels() {
        let mut world = world();
        let tasks = |world: &GameWorld| world.players[&PLAYER].bounty_tasks.clone();
        assert!(world.unlock_bounty_list(PLAYER).is_err());
        world.players.get_mut(&PLAYER).expect("player").bounty_tasks.points = 310;
        assert!(world.unlock_bounty_list(PLAYER).is_ok());
        assert_eq!((tasks(&world).points, tasks(&world).lists[1].unlocked), (10, true));
        world.players.get_mut(&PLAYER).expect("player").bounty_tasks.lists[1].preferred = 7;
        assert!(world.set_bounty_list(PLAYER, 1, 0, true).is_ok());
        assert!(world.set_bounty_list(PLAYER, 1, 0, true).is_ok(), "an empty one is free");
        assert_eq!((tasks(&world).points, tasks(&world).lists[1].preferred), (0, 0));
        assert!(world.upgrade_talisman(PLAYER, 0).is_err());
        world.players.get_mut(&PLAYER).expect("player").bounty_tasks.points = 6;
        assert!(world.upgrade_talisman(PLAYER, 0).is_ok());
        assert!(world.upgrade_talisman(PLAYER, 9).is_ok());
        assert_eq!((tasks(&world).points, tasks(&world).talisman), (1, [1, 0, 0, 0]));
    }

    #[test]
    fn a_delivery_takes_from_the_depot_last() {
        let mut world = world();
        let player = world.players.get_mut(&PLAYER).expect("player");
        player.weekly_tasks.deliveries =
            vec![WeeklyDeliveryTask { item_id: BONE, total: 10, ..WeeklyDeliveryTask::default() }];
        player.stash_items.insert(BONE, 4);
        player.fill_depot_box(1, vec![Item::from_type_with_id(1, BONE, 5)]);
        world.deliver_weekly(PLAYER, 0);
        let player = world.players.get_mut(&PLAYER).expect("player");
        assert_eq!((player.weekly_tasks.deliveries_done, player.deliverable(BONE)), (0, 9), "one is missing");
        player.fill_depot_box(3, vec![Item::from_type_with_id(2, BONE, 5)]);
        world.deliver_weekly(PLAYER, 0);
        world.deliver_weekly(PLAYER, 0);
        let player = &world.players[&PLAYER];
        assert_eq!(player.get_stash_item_count(BONE), 0);
        assert_eq!(count_in(&player.depot_boxes, BONE), 4);
        let week = &player.weekly_tasks;
        assert_eq!((week.deliveries_done, week.deliveries[0].delivered, week.reward_points), (1, 1, 75));
    }

    #[test]
    fn the_week_is_paid_when_it_ends() {
        let mut world = world();
        let player = world.players.get_mut(&PLAYER).expect("player");
        player.weekly_tasks.kills = vec![WeeklyKillTask::default()];
        player.weekly_tasks.kills_done = 2;
        player.weekly_tasks.needs_reward = true;
        world.close_player_week(PLAYER);
        world.close_player_week(PLAYER);
        world.perform_weekly_reset(PLAYER);
        let player = &world.players[&PLAYER];
        assert_eq!((player.task_points, player.soulseal_points), (50, 2));
        assert_eq!((player.weekly_tasks.finished, player.weekly_tasks.kills.len()), (1, 1));
    }

    #[test]
    fn the_shop_charges_what_it_gives() {
        assert_eq!([0, 1, 2, 49, 50].map(Offer::promotion_price), [Some(100), Some(200), Some(400), Some(122_600), None]);
        let mut world = world();
        world.task_board.offers = vec![
            offer(OfferKind::Expansion, 1, 60),
            offer(OfferKind::Promotion, 0, 0),
            offer(OfferKind::Item, 0, 1),
        ];
        assert!(world.buy_task_offer(PLAYER, 0).is_err());
        world.players.get_mut(&PLAYER).expect("player").task_points = 170;
        assert!(world.buy_task_offer(PLAYER, 0).is_ok());
        assert!(world.buy_task_offer(PLAYER, 0).is_err(), "bought already");
        assert!(world.buy_task_offer(PLAYER, 1).is_ok());
        assert!(world.buy_task_offer(PLAYER, 2).is_err(), "no such item");
        assert!(world.buy_task_offer(PLAYER, 9).is_ok());
        let player = &world.players[&PLAYER];
        assert_eq!((player.task_points, player.wheel.extra_points_hunting), (10, 1));
        assert!(player.weekly_tasks.expansion);
    }

    #[test]
    fn the_reset_is_ahead_within_a_week() {
        let lua = Lua::new();
        let reset = i64::from(next_reset(&lua).expect("reset"));
        let ahead = reset - now_ms() / 1000;
        assert!((1..=i64::from(WEEK_SECONDS) + 3600).contains(&ahead), "{ahead}");
        assert_eq!((weekday("Sunday"), weekday("friday"), weekday("x")), (0, 5, 1));
    }

    #[test]
    fn the_datapack_fills_the_board() {
        let lua = Lua::new();
        lua.load(
            "HUNT_TASK_SHOP_OFFERS = { { offerType = 4, price = 100 }, { offerType = 9 }, { offerType = 1, looktypeOrItemId = 65000 } }\n\
             WEEKLY_DELIVERY_ITEMS = { { itemId = 3115, count = 5 }, { itemId = 0, count = 5 } }",
        )
        .exec()
        .expect("tables");
        let board = TaskBoard::load(&lua).expect("board");
        assert_eq!(board.offers.len(), 1);
        assert_eq!(board.deliveries, [DeliveryItem { item_id: BONE, count: 5 }]);
    }
}
