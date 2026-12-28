//! Daily reward: the reward wall, the streak and the bonuses of the resting areas.
//!
//! C++ side: `DailyRewards` (src/creatures/players/daily_reward), configured by
//! data/XML/dailyrewards.xml.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use anyhow::Context;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use tracing::{error, warn};

use crate::creatures::player::player::Player;
use crate::creatures::player::wheel::vocation_base;
use crate::game::game::{send_stats_update, GameWorld};
use crate::game::kv_store::{self, now_seconds, KvValue};
use crate::game::stance_system::send_packet;
use crate::items::item::{Item, ItemAttribute};
use crate::items::item_type::{get_item_id_by_name, get_item_type};
use crate::network::output::OutputMessage;
use crate::utils::definitions::{CreatureId, Position};

const REWARD_COUNT: u8 = 7;

/// `DailyRewardStatus`, kept in `players.isreward`.
const COLLECTED: i8 = 0;
const NOT_COLLECTED: i8 = 1;

/// Level of the streak that turns each bonus on (`DailyRewardBonus`).
const HP_REGENERATION: u32 = 2;
const MP_REGENERATION: u32 = 3;
const STAMINA_REGENERATION: u32 = 4;
const DOUBLE_HP_REGENERATION: u32 = 5;
const DOUBLE_MP_REGENERATION: u32 = 6;
const SOUL_REGENERATION: u32 = 7;

const MESSAGE_LOGIN: u8 = 17;
const MESSAGE_FAILURE: u8 = 21;
const EFFECT_FIREWORK_YELLOW: u16 = 29;

const MINUTE_MS: u64 = 60_000;
const TICK_MS: u64 = 50;
/// Below this the storage was written by an old quest, not by this system.
const MIN_VALID_TIMESTAMP: i32 = 1_400_000_000;

/// What the client asked (0xD8, 0xD9 and 0xDA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    OpenWall,
    History,
    /// `target` is not zero away from a shrine, which costs a collection token.
    Select { target: u8, items: Vec<(u16, u8)> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RewardType {
    Item,
    Storage,
    PreyReroll,
    XpBoost,
}

#[derive(Debug, Clone)]
struct DayConfig {
    kind: RewardType,
    system_type: u8,
    free: u16,
    premium: u16,
    item_charges: u16,
    items: Vec<u16>,
}

/// Player storages, except `last_server_save`, which is a global one.
#[derive(Debug, Clone)]
struct Storages {
    current_day_streak: i32,
    next_reward_time: i32,
    collection_tokens: i32,
    joker_tokens: i32,
    last_server_save: i32,
    avoid_double: i32,
    notify_reset: i32,
}

impl Default for Storages {
    fn default() -> Self {
        Self {
            current_day_streak: 14897,
            next_reward_time: 14899,
            collection_tokens: 14901,
            joker_tokens: 14903,
            last_server_save: 14110,
            avoid_double: 13412,
            notify_reset: 13413,
        }
    }
}

impl Storages {
    fn field(&mut self, name: &str) -> Option<&mut i32> {
        Some(match name {
            "currentDayStreak" => &mut self.current_day_streak,
            "nextRewardTime" => &mut self.next_reward_time,
            "collectionTokens" => &mut self.collection_tokens,
            "jokerTokens" => &mut self.joker_tokens,
            "lastServerSave" => &mut self.last_server_save,
            "avoidDouble" => &mut self.avoid_double,
            "notifyReset" => &mut self.notify_reset,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    test_mode: bool,
    /// Seconds between rewards, and for how long a reward waits.
    threshold: u32,
    storages: Storages,
    strike_bonuses: BTreeMap<u8, String>,
    rewards: BTreeMap<u8, DayConfig>,
    vocation_items: BTreeMap<u8, Vec<u16>>,
    shrines: HashSet<u16>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            test_mode: false,
            threshold: 86_400,
            storages: Storages::default(),
            strike_bonuses: BTreeMap::new(),
            rewards: BTreeMap::new(),
            vocation_items: BTreeMap::new(),
            shrines: HashSet::new(),
        }
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

fn config() -> &'static Config {
    CONFIG.get_or_init(Config::default)
}

/// Loads data/XML/dailyrewards.xml. The item types must already be loaded.
pub fn load(path: &Path) -> anyhow::Result<usize> {
    let text = std::fs::read_to_string(path).with_context(|| format!("Failed to read {}", path.display()))?;
    let config = parse(&text)?;
    let count = config.rewards.len();
    let _ = CONFIG.set(config);
    Ok(count)
}

pub fn is_shrine(item_id: u16) -> bool {
    config().shrines.contains(&item_id)
}

fn attribute(element: &BytesStart, name: &str) -> Option<String> {
    let attribute = element.try_get_attribute(name).ok().flatten()?;
    attribute.unescape_value().ok().map(|value| value.into_owned())
}

fn number<T: std::str::FromStr + Default>(element: &BytesStart, name: &str) -> T {
    attribute(element, name).and_then(|value| value.parse().ok()).unwrap_or_default()
}

fn item_id(element: &BytesStart) -> Option<u16> {
    if attribute(element, "id").is_some() {
        return Some(number(element, "id")).filter(|id| *id != 0);
    }
    let Some(name) = attribute(element, "name") else {
        error!("dailyrewards.xml: <item> without 'id' and 'name'");
        return None;
    };
    let id = get_item_id_by_name(&name);
    if id.is_none() {
        error!("dailyrewards.xml: unknown item name '{name}'");
    }
    id
}

/// Which list the `<item>` nodes being read belong to.
enum Section {
    None,
    Group(String),
    Vocation(u8),
    Reward(u8),
    Shrines,
}

fn parse(text: &str) -> anyhow::Result<Config> {
    let mut config = Config::default();
    let mut groups: HashMap<String, Vec<u16>> = HashMap::new();
    let mut section = Section::None;
    let mut reader = Reader::from_str(text);
    let mut has_root = false;
    loop {
        let (element, empty) = match reader.read_event()? {
            Event::Eof => break,
            Event::Start(element) => (element, false),
            Event::Empty(element) => (element, true),
            Event::End(element) => {
                if matches!(element.name().as_ref(), b"group" | b"vocation" | b"reward" | b"shrines") {
                    section = Section::None;
                }
                continue;
            }
            _ => continue,
        };
        let opened = match element.name().as_ref() {
            b"dailyrewards" => {
                has_root = true;
                config.test_mode = attribute(&element, "testMode").is_some_and(|v| matches!(v.as_str(), "true" | "1"));
                if attribute(&element, "serverTimeThreshold").is_some() {
                    config.threshold = number(&element, "serverTimeThreshold");
                }
                continue;
            }
            b"storage" => {
                let name = attribute(&element, "name").unwrap_or_default();
                let key: i32 = number(&element, "key");
                match config.storages.field(&name) {
                    Some(field) if key > 0 => *field = key,
                    Some(_) => error!("dailyrewards.xml: storage '{name}' has an invalid key"),
                    // Known to C++, where nothing reads them either.
                    None if matches!(name.as_str(), "staminaBonus" | "avoidDoubleJoker") => {}
                    None => warn!("dailyrewards.xml: unknown storage name '{name}'"),
                }
                continue;
            }
            b"bonus" => {
                let day: u8 = number(&element, "day");
                if (1..=REWARD_COUNT).contains(&day) {
                    config.strike_bonuses.entry(day).or_insert(attribute(&element, "text").unwrap_or_default());
                } else {
                    error!("dailyrewards.xml: strike bonus of day {day} is out of range");
                }
                continue;
            }
            b"group" => {
                let name = attribute(&element, "name").unwrap_or_default();
                groups.entry(name.clone()).or_default();
                Section::Group(name)
            }
            b"vocation" => {
                let id: u8 = number(&element, "id");
                let list = config.vocation_items.entry(id).or_default();
                for name in attribute(&element, "groups").unwrap_or_default().split(',').filter(|n| !n.is_empty()) {
                    match groups.get(name) {
                        Some(items) => items.iter().for_each(|item| push_unique(list, *item)),
                        None => error!("dailyrewards.xml: vocation {id} references unknown item group '{name}'"),
                    }
                }
                Section::Vocation(id)
            }
            b"reward" => match parse_day(&element) {
                Some((day, reward)) if !config.rewards.contains_key(&day) => {
                    config.rewards.insert(day, reward);
                    Section::Reward(day)
                }
                Some((day, _)) => {
                    error!("dailyrewards.xml: duplicate reward for day {day}");
                    Section::None
                }
                None => Section::None,
            },
            b"shrines" => Section::Shrines,
            b"item" => {
                let Some(id) = item_id(&element) else { continue };
                match &section {
                    Section::Group(name) => groups.entry(name.clone()).or_default().push(id),
                    Section::Vocation(vocation) => push_unique(config.vocation_items.entry(*vocation).or_default(), id),
                    Section::Reward(day) => {
                        if let Some(reward) = config.rewards.get_mut(day) {
                            reward.items.push(id);
                        }
                    }
                    Section::Shrines => {
                        config.shrines.insert(id);
                    }
                    Section::None => {}
                }
                continue;
            }
            _ => continue,
        };
        if !empty {
            section = opened;
        }
    }
    anyhow::ensure!(has_root, "dailyrewards.xml: missing dailyrewards root node");
    Ok(config)
}

fn push_unique(list: &mut Vec<u16>, item: u16) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn parse_day(element: &BytesStart) -> Option<(u8, DayConfig)> {
    let day: u8 = number(element, "day");
    if !(1..=REWARD_COUNT).contains(&day) {
        error!("dailyrewards.xml: reward day {day} is out of range");
        return None;
    }
    let kind = match attribute(element, "type").as_deref().unwrap_or("item") {
        "item" => RewardType::Item,
        "storage" => RewardType::Storage,
        "preyReroll" => RewardType::PreyReroll,
        "xpBoost" => RewardType::XpBoost,
        other => {
            error!("dailyrewards.xml: reward day {day} has unknown type '{other}'");
            return None;
        }
    };
    let system_type = match attribute(element, "systemType").as_deref().unwrap_or("one") {
        "one" => 1,
        "two" => 2,
        other => {
            error!("dailyrewards.xml: reward day {day} has unknown systemType '{other}'");
            return None;
        }
    };
    let config = DayConfig {
        kind,
        system_type,
        free: number(element, "freeAccount"),
        premium: number(element, "premiumAccount"),
        item_charges: number(element, "itemCharges"),
        items: Vec::new(),
    };
    Some((day, config))
}

/// A bonus of the resting area waiting to act again.
#[derive(Debug, Clone, Copy)]
struct Timer {
    due_tick: u64,
    delay_ms: u64,
}

impl Timer {
    fn after(now_tick: u64, delay_ms: u64) -> Self {
        Self { due_tick: now_tick + (delay_ms / TICK_MS).max(1), delay_ms }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Resting {
    position: Position,
    protection: bool,
    streak: u32,
}

/// Runtime state (`staminaEvents`, `soulEvents`, `cachedLastServerSave`).
#[derive(Debug, Default)]
pub struct DailyRewards {
    stamina: HashMap<CreatureId, Timer>,
    soul: HashMap<CreatureId, Timer>,
    resting: HashMap<CreatureId, Resting>,
    last_server_save: u64,
}

impl DailyRewards {
    /// Whether the player stands in a protection zone.
    pub fn is_resting(&self, player_id: CreatureId) -> bool {
        self.resting.get(&player_id).is_some_and(|resting| resting.protection)
    }

    fn stop_bonuses(&mut self, player_id: CreatureId) {
        self.stamina.remove(&player_id);
        self.soul.remove(&player_id);
    }
}

pub(crate) mod db {
    use super::{config, now_seconds};
    use sqlx::{MySqlPool, Result};

    pub async fn save_server_save(pool: &MySqlPool, timestamp: u64) -> Result<()> {
        sqlx::query(
            "INSERT INTO `global_storage` (`key`, `value`) VALUES (?, ?) ON DUPLICATE KEY UPDATE `value` = VALUES(`value`)",
        )
        .bind(config().storages.last_server_save.to_string())
        .bind(timestamp.to_string())
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn server_save(pool: &MySqlPool) -> Result<Option<u64>> {
        let value: Option<String> = sqlx::query_scalar("SELECT `value` FROM `global_storage` WHERE `key` = ?")
            .bind(config().storages.last_server_save.to_string())
            .fetch_optional(pool)
            .await?;
        Ok(value.and_then(|value| value.trim().parse().ok()).filter(|value| *value > 0))
    }

    pub async fn add_history(pool: &MySqlPool, player_id: u32, streak: u8, description: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO `daily_reward_history` (`player_id`, `daystreak`, `timestamp`, `description`) VALUES (?, ?, ?, ?)",
        )
        .bind(player_id)
        .bind(streak)
        .bind(now_seconds())
        .bind(description)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Description, time and streak of the last rewards.
    pub async fn history(pool: &MySqlPool, player_id: u32) -> Result<Vec<(Option<String>, i32, i16)>> {
        sqlx::query_as(
            "SELECT `description`, `timestamp`, `daystreak` FROM `daily_reward_history`
             WHERE `player_id` = ? ORDER BY `timestamp` DESC LIMIT 15",
        )
        .bind(player_id)
        .fetch_all(pool)
        .await
    }
}

// ── Player state ────────────────────────────────────────────────────────────

fn day_streak(player: &Player) -> u8 {
    player.get_storage(config().storages.current_day_streak).max(0) as u8
}

pub fn joker_tokens(player: &Player) -> u32 {
    player.get_storage(config().storages.joker_tokens).max(0) as u32
}

pub fn set_joker_tokens(player: &mut Player, value: u32) {
    player.set_storage(config().storages.joker_tokens, value.min(i32::MAX as u32) as i32);
}

pub fn collection_tokens(player: &Player) -> u32 {
    player.get_storage(config().storages.collection_tokens).max(0) as u32
}

pub fn set_collection_tokens(player: &mut Player, value: u32) {
    player.set_storage(config().storages.collection_tokens, value.min(i32::MAX as u32) as i32);
}

fn next_reward_time(player: &Player) -> u64 {
    let value = player.get_storage(config().storages.next_reward_time);
    if value < MIN_VALID_TIMESTAMP { 0 } else { value as u64 }
}

fn set_next_reward_time(player: &mut Player, value: u64) {
    player.set_storage(config().storages.next_reward_time, value.min(i32::MAX as u64) as i32);
}

fn player_kv(player: &Player) -> kv_store::KvScope {
    kv_store::scoped("player").scoped(&player.id.to_string())
}

/// Rewards collected in a row: what turns the bonuses on.
pub fn streak_level(player: &Player) -> u32 {
    let streak = player_kv(player).scoped("daily-reward").get("streak");
    streak.and_then(|value| value.as_f64()).unwrap_or(0.0) as u32
}

fn set_streak_level(player: &Player, value: u32) {
    player_kv(player).scoped("daily-reward").set("streak", KvValue::Int(i64::from(value)));
}

pub fn update_last_server_save(world: &mut GameWorld, timestamp: u64) {
    world.daily_rewards.last_server_save = timestamp;
    let Some((pool, handle)) = GameWorld::db_context() else { return };
    if let Err(e) = handle.block_on(db::save_server_save(pool, timestamp)) {
        error!("Daily reward: failed to save the time of the last server save: {e:?}");
    }
}

fn last_server_save(world: &mut GameWorld) -> u64 {
    if world.daily_rewards.last_server_save > 0 {
        return world.daily_rewards.last_server_save;
    }
    if let Some((pool, handle)) = GameWorld::db_context() {
        match handle.block_on(db::server_save(pool)) {
            Ok(Some(saved)) => {
                world.daily_rewards.last_server_save = saved;
                return saved;
            }
            Ok(None) => {}
            Err(e) => error!("Daily reward: failed to read the time of the last server save: {e:?}"),
        }
    }
    let now = now_seconds();
    update_last_server_save(world, now);
    now
}

fn is_reward_taken(player: &Player, last_save: u64, now: u64) -> bool {
    let next = next_reward_time(player);
    if next > 0 {
        return next > now;
    }
    player.isreward == COLLECTED || i64::from(player.get_storage(config().storages.avoid_double)) == last_save as i64
}

fn reward_taken(world: &mut GameWorld, player_id: CreatureId) -> bool {
    let last_save = last_server_save(world);
    world.players.get(&player_id).is_none_or(|player| is_reward_taken(player, last_save, now_seconds()))
}

/// Ends the streak, or spends jokers to keep it, once a reward was left behind.
/// Returns what to tell the player.
fn refresh_streak_at(player: &mut Player, now: u64) -> Option<String> {
    let config = config();
    let next = next_reward_time(player);
    let threshold = u64::from(config.threshold);
    if next == 0 || threshold == 0 || now < next + threshold {
        return None;
    }
    if player.get_storage(config.storages.notify_reset) as i64 == next as i64 {
        return None; // already lost in this period
    }
    let missed = (now - next) / threshold;
    let jokers = joker_tokens(player);
    if u64::from(jokers) >= missed {
        set_joker_tokens(player, jokers - missed as u32);
        set_next_reward_time(player, next + missed * threshold);
        return Some(format!("You used {missed} joker token(s) to keep your daily reward streak."));
    }
    player.set_storage(config.storages.notify_reset, next as i32);
    let had_streak = streak_level(player) > 0;
    set_streak_level(player, 0);
    if jokers > 0 {
        set_joker_tokens(player, 0);
    }
    had_streak.then(|| "You just lost your daily reward streak.".to_string())
}

fn refresh_streak(world: &mut GameWorld, player_id: CreatureId) {
    let Some(player) = world.players.get_mut(&player_id) else { return };
    if let Some(text) = refresh_streak_at(player, now_seconds()) {
        world.send_text_message(player_id, MESSAGE_LOGIN, &text);
    }
}

// ── Packets ─────────────────────────────────────────────────────────────────

fn write_day(msg: &mut OutputMessage, config: &Config, player: &Player, day: u8, premium: bool) {
    let Some(reward) = config.rewards.get(&day) else { return };
    let amount = if premium { reward.premium } else { reward.free };
    msg.write_u8(reward.system_type);
    match (reward.system_type, reward.kind) {
        (1, RewardType::Item) => {
            let items = reward_items(config, reward, player);
            msg.write_u8(amount as u8);
            msg.write_u8(items.len() as u8);
            for &item_id in items {
                let item_type = get_item_type(item_id);
                msg.write_u16(item_id);
                msg.write_string(&item_type.map_or_else(|| " ".into(), |it| format!("{} {}", it.article, it.name)));
                msg.write_u32(item_type.map_or(0, |it| it.weight));
            }
        }
        (2, RewardType::PreyReroll) => {
            msg.write_u8(1);
            msg.write_u8(2);
            msg.write_u8(amount as u8);
        }
        (2, RewardType::XpBoost) => {
            msg.write_u8(1);
            msg.write_u8(3);
            msg.write_u16(amount);
        }
        _ => {}
    }
}

fn reward_items<'a>(config: &'a Config, reward: &'a DayConfig, player: &Player) -> &'a [u16] {
    if !reward.items.is_empty() {
        return &reward.items;
    }
    config.vocation_items.get(&vocation_base(player.vocation as u8)).map_or(&[], Vec::as_slice)
}

/// 0xE4
fn write_basic(msg: &mut OutputMessage, config: &Config, player: &Player) {
    msg.write_u8(0xE4);
    msg.write_u8(REWARD_COUNT);
    for day in 1..=REWARD_COUNT {
        write_day(msg, config, player, day, false);
        write_day(msg, config, player, day, true);
    }
    msg.write_u8(REWARD_COUNT - 1);
    for day in 2..=REWARD_COUNT {
        if let Some(text) = config.strike_bonuses.get(&day) {
            msg.write_string(text);
            msg.write_u8(day);
        }
    }
    msg.write_u8(1);
}

struct Wall {
    shrine: bool,
    day_streak: u8,
    jokers: u16,
    streak: u16,
    next_reward: u32,
    collected: bool,
    test_mode: bool,
    /// When the reward became available, if the player never took one.
    available_at: u32,
}

/// 0xE2
fn write_wall(msg: &mut OutputMessage, wall: &Wall) {
    msg.write_u8(0xE2);
    msg.write_u8(u8::from(wall.shrine));
    msg.write_u32(if wall.test_mode || !wall.collected { 0 } else { wall.next_reward });
    msg.write_u8(wall.day_streak);
    if wall.collected {
        msg.write_u8(1);
        msg.write_string("Sorry, you have already taken your daily reward or you are unable to collect it.");
        if wall.jokers > 0 {
            msg.write_u8(1);
            msg.write_u16(wall.jokers);
        } else {
            msg.write_u8(0);
        }
    } else {
        msg.write_u8(0);
        msg.write_u8(2);
        msg.write_u32(if wall.next_reward == 0 { wall.available_at } else { wall.next_reward });
        msg.write_u16(wall.jokers);
    }
    msg.write_u16(wall.streak);
}

fn send_state(world: &GameWorld, player_id: CreatureId, state: i8) {
    send_packet(world, player_id, |msg| {
        msg.write_u8(0xDE);
        msg.write_u8(state as u8);
    });
}

fn send_resource(world: &GameWorld, player_id: CreatureId, resource: u8, value: u32) {
    send_packet(world, player_id, |msg| {
        msg.write_u8(0xEE);
        msg.write_u8(resource);
        msg.write_u64(u64::from(value));
    });
}

fn send_dialog(world: &GameWorld, player_id: CreatureId, text: &str) {
    send_packet(world, player_id, |msg| {
        msg.write_u8(0xED);
        msg.write_u8(0x14);
        msg.write_string(text);
    });
}

/// Text of the resting area (`ProtocolGame::sendRestingStatus`).
fn resting_description(streak: u32) -> String {
    if streak < HP_REGENERATION {
        return "Resting Area (no active bonus)".into();
    }
    let mut text = String::from("Active Resting Area Bonuses: ");
    text += if streak < DOUBLE_HP_REGENERATION { "\nHit Points Regeneration" } else { "\nDouble Hit Points Regeneration" };
    if streak >= MP_REGENERATION {
        text += if streak < DOUBLE_MP_REGENERATION {
            ",\nMana Points Regeneration"
        } else {
            ",\nDouble Mana Points Regeneration"
        };
    }
    if streak >= STAMINA_REGENERATION {
        text += ",\nStamina Points Regeneration";
    }
    if streak >= SOUL_REGENERATION {
        text += ",\nSoul Points Regeneration";
    }
    text + "."
}

fn send_history(world: &GameWorld, player_id: CreatureId) {
    let Some(guid) = world.players.get(&player_id).map(|player| player.id) else { return };
    let rows = GameWorld::db_context().map(|(pool, handle)| handle.block_on(db::history(pool, guid)));
    let rows = match rows {
        Some(Ok(rows)) => rows,
        Some(Err(e)) => {
            error!("Daily reward: failed to read the history of player {player_id}: {e:?}");
            Vec::new()
        }
        None => Vec::new(),
    };
    if rows.is_empty() {
        send_dialog(world, player_id, "You don't have any entries yet.");
        return;
    }
    send_packet(world, player_id, |msg| {
        msg.write_u8(0xE5);
        msg.write_u8(rows.len() as u8);
        for (description, timestamp, streak) in &rows {
            msg.write_u32(*timestamp as u32);
            msg.write_u8(0);
            msg.write_string(description.as_deref().unwrap_or_default());
            msg.write_u16((*streak as u16).wrapping_add(1));
        }
    });
}

// ── Reward wall ─────────────────────────────────────────────────────────────

pub fn handle(world: &mut GameWorld, player_id: CreatureId, request: Request) {
    match request {
        Request::OpenWall => open_wall(world, player_id, false),
        Request::History => send_history(world, player_id),
        Request::Select { target, items } => select_reward(world, player_id, target, &items),
    }
}

/// `DailyRewards::loadDailyReward`.
pub fn open_wall(world: &mut GameWorld, player_id: CreatureId, shrine: bool) {
    refresh_streak(world, player_id);
    let taken = reward_taken(world, player_id);
    let last_save = last_server_save(world);
    let config = config();
    let Some(player) = world.players.get_mut(&player_id) else { return };
    player.isreward = if taken { COLLECTED } else { NOT_COLLECTED };
    let mut next = next_reward_time(player);
    if taken && next == 0 {
        next = now_seconds() + u64::from(config.threshold);
    }
    let (jokers, tokens, state) = (joker_tokens(player), collection_tokens(player), player.isreward);
    let wall = Wall {
        shrine,
        day_streak: day_streak(player),
        jokers: jokers as u16,
        streak: streak_level(player) as u16,
        next_reward: next as u32,
        collected: taken,
        test_mode: config.test_mode,
        available_at: (last_save + u64::from(config.threshold)) as u32,
    };
    send_resource(world, player_id, 0x15, jokers);
    send_resource(world, player_id, 0x14, tokens);
    if let Some(player) = world.players.get(&player_id) {
        send_packet(world, player_id, |msg| write_basic(msg, config, player));
    }
    send_packet(world, player_id, |msg| write_wall(msg, &wall));
    send_state(world, player_id, state);
}

/// The items picked, or the message that refuses them (empty: refused in silence).
fn check_selection(items: &[(u16, u8)], allowed: &[u16], limit: u16) -> Result<Vec<(u16, u8)>, &'static str> {
    let picked: Vec<_> = items.iter().copied().filter(|(_, count)| *count > 0).collect();
    let valid: Vec<_> = picked.iter().copied().filter(|(id, _)| allowed.contains(id)).collect();
    let total = |list: &[(u16, u8)]| list.iter().map(|(_, count)| u32::from(*count)).sum::<u32>();
    if valid.is_empty() {
        return Err("You must select at least one item.");
    }
    if total(&valid) > u32::from(limit) {
        return Err("You cannot collect more items than the daily reward allows.");
    }
    if valid.len() != picked.len() {
        return Err("");
    }
    Ok(valid)
}

fn select_reward(world: &mut GameWorld, player_id: CreatureId, target: u8, items: &[(u16, u8)]) {
    refresh_streak(world, player_id);
    let config = config();
    if reward_taken(world, player_id) && !config.test_mode {
        send_dialog(world, player_id, "You have already collected your daily reward.");
        return;
    }
    let Some(player) = world.players.get_mut(&player_id) else { return };
    if target != 0 {
        let tokens = collection_tokens(player);
        if tokens < 1 {
            send_dialog(world, player_id, "You do not have enough collection tokens to proceed.");
            return;
        }
        set_collection_tokens(player, tokens - 1);
    }
    let day = day_streak(player).wrapping_add(1);
    let Some(reward) = config.rewards.get(&day) else {
        send_dialog(world, player_id, "Something went wrong and we cannot process this request.");
        return;
    };
    let amount = if player.is_vip() || player.is_premium() { reward.premium } else { reward.free };
    let text = match reward.kind {
        RewardType::Item => {
            let picked = match check_selection(items, reward_items(config, reward, player), amount) {
                Ok(picked) => picked,
                Err(text) => {
                    warn!("Daily reward: refused the items picked by player {player_id}: {items:?}");
                    if !text.is_empty() {
                        send_dialog(world, player_id, text);
                    }
                    return;
                }
            };
            let Some(inbox) = player.ensure_store_inbox() else { return };
            if inbox.items.len() + picked.len() > usize::from(inbox.max_size) {
                send_dialog(world, player_id, "You do not have enough space in your store inbox.");
                return;
            }
            inbox.items.extend(create_items(&picked, reward.item_charges));
            let names: Vec<_> = picked
                .iter()
                .map(|(id, count)| format!("{count}x {}", get_item_type(*id).map_or("", |it| it.name.as_str())))
                .collect();
            world.refresh_held_windows(player_id);
            format!("Picked items: {}.", names.join(", "))
        }
        RewardType::XpBoost => {
            // What is left of the boost of another reward does not add up.
            let kv = player_kv(player);
            let left = kv.get("daily-reward-xp-boost").and_then(|value| value.as_f64()).unwrap_or(0.0).max(0.0) as u16;
            let seconds = u32::from(amount.saturating_sub(left)) * 60;
            player.xpboost_stamina = (u32::from(player.xpboost_stamina) + seconds).min(u32::from(u16::MAX)) as u16;
            player.xpboost_value = 50;
            kv.set("daily-reward-xp-boost", KvValue::Int(i64::from(amount)));
            send_stats_update(world, player_id);
            format!("Picked reward: XP Bonus for {amount} minutes.")
        }
        RewardType::PreyReroll => {
            player.prey_cards = player.prey_cards.saturating_add(u32::from(amount));
            let cards = player.prey_cards;
            send_resource(world, player_id, crate::enums::network::Resource::PreyCards as u8, cards);
            format!("Picked reward: {amount}x Prey bonus reroll(s).")
        }
        RewardType::Storage => return,
    };
    if let Some(player) = world.players.get(&player_id) {
        insert_history(player.id, day - 1, format!("Claimed reward no. {day}. {text}"));
    }
    picked_reward(world, player_id);
    open_wall(world, player_id, target == 0);
    load_bonuses(world, player_id);
}

fn create_items(picked: &[(u16, u8)], charges: u16) -> Vec<Item> {
    let now = now_seconds() as i64;
    let mut items = Vec::new();
    for &(id, count) in picked {
        let Some(item_type) = get_item_type(id) else { continue };
        let (times, amount) = if item_type.is_stackable() {
            (1, u16::from(count))
        } else {
            // Charges are kept in the count of the item.
            (count, if charges > 0 { charges } else { item_type.charges.max(1) })
        };
        for _ in 0..times {
            let mut item = Item::from_type(id, amount);
            item.set_attribute_int(ItemAttribute::Store, now);
            items.push(item);
        }
    }
    items
}

fn insert_history(guid: u32, streak: u8, description: String) {
    let Some((pool, handle)) = GameWorld::db_context() else { return };
    if let Err(e) = handle.block_on(db::add_history(pool, guid, streak, &description)) {
        error!("Daily reward: failed to write the history of player {guid}: {e:?}");
    }
}

fn picked_reward(world: &mut GameWorld, player_id: CreatureId) {
    let last_save = last_server_save(world);
    let config = config();
    let Some(player) = world.players.get_mut(&player_id) else { return };
    let streak = day_streak(player);
    player.set_storage(config.storages.current_day_streak, if streak == 6 { 0 } else { i32::from(streak) + 1 });
    set_streak_level(player, streak_level(player).saturating_add(1));
    player.set_storage(config.storages.avoid_double, last_save as i32);
    player.isreward = COLLECTED;
    set_next_reward_time(player, now_seconds() + u64::from(config.threshold));
    if let Some(position) = world.creatures.get(&player_id).map(|creature| creature.position) {
        crate::game::death::magic_effect(world, position, EFFECT_FIREWORK_YELLOW);
    }
}

// ── Login and bonuses ───────────────────────────────────────────────────────

/// `DailyRewards::initPlayer`, right after the login scripts.
pub fn init_player(world: &mut GameWorld, player_id: CreatureId) {
    let Some(player) = world.players.get_mut(&player_id) else { return };
    if player.isreward == COLLECTED && next_reward_time(player) == 0 {
        set_next_reward_time(player, now_seconds() + u64::from(config().threshold));
    }
    refresh_streak(world, player_id);
    let taken = reward_taken(world, player_id);
    let last_save = last_server_save(world);
    let Some(player) = world.players.get_mut(&player_id) else { return };
    player.isreward = if taken { COLLECTED } else { NOT_COLLECTED };
    if last_save >= player.last_login {
        player.bestiary.boss_remove_times = 1;
    }
    let state = player.isreward;
    send_state(world, player_id, state);
    load_bonuses(world, player_id);
}

pub fn remove_player(world: &mut GameWorld, player_id: CreatureId) {
    world.daily_rewards.stop_bonuses(player_id);
    world.daily_rewards.resting.remove(&player_id);
}

fn soul_delay(player: &Player) -> u64 {
    crate::io::xml::get_vocation(player.vocation as u16).map_or(120_000, |v| u64::from(v.soul_interval()))
}

fn load_bonuses(world: &mut GameWorld, player_id: CreatureId) {
    refresh_streak(world, player_id);
    let now = world.tick_count;
    let Some(player) = world.players.get(&player_id) else { return };
    let streak = streak_level(player);
    if streak >= STAMINA_REGENERATION {
        let minutes = if player.stamina > 2340 { 6 } else { 3 };
        world.daily_rewards.stamina.insert(player_id, Timer::after(now, minutes * MINUTE_MS));
    } else {
        world.daily_rewards.stop_bonuses(player_id);
    }
    if streak >= SOUL_REGENERATION {
        world.daily_rewards.soul.insert(player_id, Timer::after(now, soul_delay(player)));
    }
}

fn due(timers: &HashMap<CreatureId, Timer>, now: u64) -> Vec<(CreatureId, u64)> {
    timers.iter().filter(|(_, timer)| timer.due_tick <= now).map(|(id, timer)| (*id, timer.delay_ms)).collect()
}

/// Runs every tick: the resting status of who moved, and the bonuses due.
pub fn process(world: &mut GameWorld) {
    update_resting(world);
    let now = world.tick_count;
    for (player_id, delay) in due(&world.daily_rewards.stamina, now) {
        regenerate_stamina(world, player_id, delay);
    }
    for (player_id, delay) in due(&world.daily_rewards.soul, now) {
        regenerate_soul(world, player_id, delay);
    }
}

fn regenerate_stamina(world: &mut GameWorld, player_id: CreatureId, delay_ms: u64) {
    refresh_streak(world, player_id);
    let resting = world.daily_rewards.is_resting(player_id);
    let player = world.players.get_mut(&player_id);
    let Some(player) = player.filter(|player| streak_level(player) >= STAMINA_REGENERATION) else {
        world.daily_rewards.stop_bonuses(player_id);
        return;
    };
    let mut next = delay_ms;
    if resting && player.stamina < 2520 {
        if player.stamina > 2340 {
            next = 6 * MINUTE_MS;
        }
        player.stamina += 1;
        send_stats_update(world, player_id);
        world.send_text_message(player_id, MESSAGE_FAILURE, "One minute of stamina has been refilled.");
    }
    let timer = Timer::after(world.tick_count, next);
    world.daily_rewards.stamina.insert(player_id, timer);
}

fn regenerate_soul(world: &mut GameWorld, player_id: CreatureId, delay_ms: u64) {
    refresh_streak(world, player_id);
    let resting = world.daily_rewards.is_resting(player_id);
    let player = world.players.get_mut(&player_id);
    let Some(player) = player.filter(|player| streak_level(player) >= SOUL_REGENERATION) else {
        world.daily_rewards.stop_bonuses(player_id);
        return;
    };
    let max = if player.is_vip() || player.is_premium() { 200 } else { 100 };
    if resting && player.soul < max {
        player.change_soul(1);
        send_stats_update(world, player_id);
        world.send_text_message(player_id, MESSAGE_FAILURE, "One soul point has been restored.");
    }
    let timer = Timer::after(world.tick_count, delay_ms);
    world.daily_rewards.soul.insert(player_id, timer);
}

/// Sends the resting status when a player enters or leaves a protection zone.
fn update_resting(world: &mut GameWorld) {
    // The streak changes without a step; once a second is enough for it.
    let check_streak = world.tick_count.is_multiple_of(20);
    let mut changed = Vec::new();
    {
        let map = world.map.read();
        for (player_id, player) in &world.players {
            let Some(position) = world.creatures.get(player_id).map(|creature| creature.position) else { continue };
            let known = world.daily_rewards.resting.get(player_id).copied();
            if !check_streak && known.is_some_and(|resting| resting.position == position) {
                continue;
            }
            let protection = map.get_tile(&position).is_some_and(|tile| tile.flags.protection_zone);
            let resting = Resting { position, protection, streak: streak_level(player) };
            if known != Some(resting) {
                changed.push((*player_id, known, resting));
            }
        }
    }
    for (player_id, known, resting) in changed {
        world.daily_rewards.resting.insert(player_id, resting);
        if known.is_some_and(|old| (old.protection, old.streak) == (resting.protection, resting.streak)) {
            continue;
        }
        send_packet(world, player_id, |msg| {
            crate::server::protocol::protocolgame::send::send_resting_status(
                msg,
                resting.protection,
                resting.streak >= HP_REGENERATION,
                &resting_description(resting.streak),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<dailyrewards serverTimeThreshold="86400">
        <storages><storage name="jokerTokens" key="77" /></storages>
        <strikeBonuses><bonus day="2" text="HP" /><bonus day="9" text="x" /></strikeBonuses>
        <itemGroups><group name="runes"><item id="10" /><item id="11" /></group></itemGroups>
        <vocationItems>
            <vocation id="1" groups="runes"><item id="12" /><item id="10" /></vocation>
            <vocation id="2" groups="runes" />
        </vocationItems>
        <rewards>
            <reward day="1" type="item" systemType="one" freeAccount="5" premiumAccount="10" />
            <reward day="2" type="preyReroll" systemType="two" freeAccount="1" premiumAccount="2" />
            <reward day="3" type="item" freeAccount="1" premiumAccount="2" itemCharges="50"><item id="20" /></reward>
        </rewards>
        <shrines><item id="25720" /></shrines>
    </dailyrewards>"#;

    #[test]
    fn the_file_is_read_with_its_item_groups() {
        let config = parse(XML).unwrap();
        assert_eq!(config.storages.joker_tokens, 77);
        assert_eq!(config.storages.next_reward_time, 14899);
        assert_eq!(config.vocation_items[&1], [10, 11, 12]);
        assert_eq!(config.vocation_items[&2], [10, 11]);
        assert_eq!((config.rewards[&3].item_charges, config.rewards[&3].items.as_slice()), (50, &[20u16][..]));
        assert_eq!(config.strike_bonuses.len(), 1);
        assert!(config.shrines.contains(&25720));
    }

    #[test]
    fn the_wall_packets_follow_the_client_layout() {
        let config = parse(XML).unwrap();
        let mut player = Player::new(1, 1);
        player.vocation = crate::enums::creature::VocationType::Sorcerer;
        let mut msg = OutputMessage::new();
        write_day(&mut msg, &config, &player, 2, true);
        assert_eq!(msg.as_bytes(), [2, 1, 2, 2]);

        let mut wall = Wall {
            shrine: true,
            day_streak: 3,
            jokers: 0,
            streak: 9,
            next_reward: 0,
            collected: false,
            test_mode: false,
            available_at: 0x01020304,
        };
        let mut msg = OutputMessage::new();
        write_wall(&mut msg, &wall);
        assert_eq!(msg.as_bytes(), [0xE2, 1, 0, 0, 0, 0, 3, 0, 2, 4, 3, 2, 1, 0, 0, 9, 0]);

        wall.collected = true;
        wall.next_reward = 5;
        let mut msg = OutputMessage::new();
        write_wall(&mut msg, &wall);
        assert_eq!(&msg.as_bytes()[..8], [0xE2, 1, 5, 0, 0, 0, 3, 1]);
        assert!(msg.as_bytes().ends_with(&[b'.', 0, 9, 0]));
    }

    #[test]
    fn items_outside_the_reward_are_refused() {
        let allowed = [10, 11];
        assert_eq!(check_selection(&[(10, 2), (11, 0)], &allowed, 5), Ok(vec![(10, 2)]));
        assert_eq!(check_selection(&[(10, 6)], &allowed, 5), Err("You cannot collect more items than the daily reward allows."));
        assert_eq!(check_selection(&[(10, 1), (99, 1)], &allowed, 5), Err(""));
        assert_eq!(check_selection(&[(99, 1)], &allowed, 5), Err("You must select at least one item."));
    }

    #[test]
    fn a_missed_reward_spends_jokers_or_ends_the_streak() {
        let _guard = kv_store::GLOBAL_KV_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        kv_store::init();
        const DAY: u64 = 86_400;
        const NEXT: u64 = 1_700_000_000;
        let mut player = Player::new(991_337, 1);
        set_next_reward_time(&mut player, NEXT);
        set_streak_level(&player, 4);
        set_joker_tokens(&mut player, 2);

        // The reward waits for a whole day.
        assert_eq!(refresh_streak_at(&mut player, NEXT + DAY - 1), None);
        assert!(refresh_streak_at(&mut player, NEXT + 2 * DAY).is_some_and(|t| t.contains("2 joker")));
        assert_eq!((joker_tokens(&player), next_reward_time(&player), streak_level(&player)), (0, NEXT + 2 * DAY, 4));

        let lost = refresh_streak_at(&mut player, NEXT + 3 * DAY);
        assert_eq!(lost.as_deref(), Some("You just lost your daily reward streak."));
        assert_eq!(streak_level(&player), 0);
        set_streak_level(&player, 1);
        assert_eq!(refresh_streak_at(&mut player, NEXT + 4 * DAY), None, "only once per reward");
        assert_eq!(streak_level(&player), 1);
    }

    #[test]
    fn an_old_quest_storage_is_not_a_reward_time() {
        let mut player = Player::new(1, 1);
        player.isreward = NOT_COLLECTED;
        player.set_storage(config().storages.next_reward_time, 1);
        assert_eq!(next_reward_time(&player), 0);
        assert!(!is_reward_taken(&player, 5, 1_700_000_000));
        player.set_storage(config().storages.avoid_double, 5);
        assert!(is_reward_taken(&player, 5, 1_700_000_000));
    }
}
