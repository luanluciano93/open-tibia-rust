//! Scheduled server events: rates that change between two dates.
//!
//! C++ `src/game/scheduling/events_scheduler.cpp`. Read once at startup from
//! `XML/events.xml` and `json/eventscheduler/events.json`. Rates are
//! percentages; events that overlap multiply each other. The switches (double
//! bestiary, fast exercise...) go to the `eventscheduler` scope of the KV store,
//! where the datapack reads them.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::RwLock;

use mlua::prelude::*;
use serde_json::Value;

use crate::game::kv_store::{self, KvValue};

const KV_SCOPE: &str = "eventscheduler";
const KV_KEYS: [&str; 5] = [
    "forge-chance",
    "double-bestiary",
    "double-bosstiary",
    "fast-exercise",
    "boss-cooldown",
];

/// Rates in force, as percentages of the configured ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub exp: u32,
    pub loot: u32,
    pub boss_loot: u32,
    pub skill: u32,
    pub spawn: u32,
    pub fiendish: u32,
    pub influenced: u32,
}

impl Schedule {
    const NONE: Self = Self {
        exp: 100,
        loot: 100,
        boss_loot: 100,
        skill: 100,
        spawn: 100,
        fiendish: 100,
        influenced: 100,
    };
}

static SCHEDULE: RwLock<Schedule> = RwLock::new(Schedule::NONE);

pub fn schedule() -> Schedule {
    *SCHEDULE.read().unwrap_or_else(|e| e.into_inner())
}

/// What one event changes. Fields at their default leave the server as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EventRates {
    schedule: Schedule,
    forge_chance: u8,
    boss_cooldown: u8,
    double_bestiary: bool,
    double_bosstiary: bool,
    fast_exercise: bool,
}

impl Default for EventRates {
    fn default() -> Self {
        Self {
            schedule: Schedule::NONE,
            forge_chance: 100,
            boss_cooldown: 100,
            double_bestiary: false,
            double_bosstiary: false,
            fast_exercise: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct EventEntry {
    name: String,
    script: String,
    start_date: String,
    end_date: String,
    hour: Option<String>,
    start_hour: Option<String>,
    end_hour: Option<String>,
    rates: EventRates,
}

/// `(year, month, day, hour, minute, second)` in the server's time zone.
type LocalTime = (i32, i32, i32, i32, i32, i32);

/// `mm/dd/yyyy` and `HH:MM[:SS]`.
fn parse_date_time(date: &str, time: &str) -> Option<LocalTime> {
    let numbers = |text: &str, separator: char| -> Option<Vec<i32>> {
        text.split(separator)
            .map(|part| part.trim().parse::<i32>().ok())
            .collect()
    };
    let date = numbers(date, '/')?;
    let [month, day, year] = date[..] else {
        return None;
    };
    let (hour, minute, second) = match numbers(time, ':')?[..] {
        [hour, minute] => (hour, minute, 0),
        [hour, minute, second] => (hour, minute, second),
        _ => return None,
    };
    let valid = (0..24).contains(&hour) && (0..60).contains(&minute) && (0..60).contains(&second);
    valid.then_some((year, month, day, hour, minute, second))
}

fn text(event: &Value, key: &str) -> Option<String> {
    event.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn parse_json(source: &str) -> Result<Vec<EventEntry>, serde_json::Error> {
    let root: Value = serde_json::from_str(source)?;
    let events = root.get("events").and_then(Value::as_array);
    Ok(events
        .into_iter()
        .flatten()
        .map(|event| {
            let ingame = event.get("ingame").unwrap_or(&Value::Null);
            let rate = |key: &str| {
                ingame
                    .get(key)
                    .and_then(Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
            };
            let byte = |key: &str| rate(key).map(|value| value.min(255) as u8);
            let flag = |key: &str| ingame.get(key).and_then(Value::as_bool);
            EventEntry {
                name: text(event, "name").unwrap_or_default(),
                script: text(event, "script").unwrap_or_default(),
                start_date: text(event, "startdate").unwrap_or_default(),
                end_date: text(event, "enddate").unwrap_or_default(),
                hour: text(event, "hour"),
                start_hour: text(event, "starthour"),
                end_hour: text(event, "endhour"),
                rates: EventRates {
                    schedule: Schedule {
                        exp: rate("exprate").unwrap_or(100),
                        loot: rate("lootrate").unwrap_or(100),
                        boss_loot: rate("bosslootrate").unwrap_or(100),
                        skill: rate("skillrate").unwrap_or(100),
                        spawn: rate("spawnrate").unwrap_or(100),
                        fiendish: rate("fiendishrate").unwrap_or(100),
                        influenced: rate("influencedrate").unwrap_or(100),
                    },
                    forge_chance: byte("forgechance")
                        .or_else(|| byte("forge-chance"))
                        .unwrap_or(100),
                    boss_cooldown: byte("bosscooldown").unwrap_or(100),
                    double_bestiary: flag("doublebestiary").unwrap_or(false),
                    double_bosstiary: flag("doublebosstiary").unwrap_or(false),
                    fast_exercise: flag("fastexercise")
                        .or_else(|| flag("doubleexercise"))
                        .unwrap_or(false),
                },
            }
        })
        .collect())
}

fn parse_xml(source: &str) -> Result<Vec<EventEntry>, quick_xml::Error> {
    use quick_xml::events::{BytesStart, Event};

    fn attributes(tag: &BytesStart) -> BTreeMap<String, String> {
        tag.attributes()
            .flatten()
            .map(|attribute| {
                (
                    String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
                    attribute
                        .unescape_value()
                        .map(|value| value.into_owned())
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    let mut reader = quick_xml::Reader::from_str(source);
    let mut events: Vec<EventEntry> = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Eof => return Ok(events),
            Event::Start(tag) | Event::Empty(tag) => match tag.name().as_ref() {
                b"event" => {
                    let mut found = attributes(&tag);
                    let mut take = |key: &str| found.remove(key);
                    events.push(EventEntry {
                        name: take("name").unwrap_or_default(),
                        script: take("script").unwrap_or_default(),
                        start_date: take("startdate").unwrap_or_default(),
                        end_date: take("enddate").unwrap_or_default(),
                        hour: take("hour").filter(|hour| !hour.is_empty()),
                        start_hour: take("starthour").filter(|hour| !hour.is_empty()),
                        end_hour: take("endhour").filter(|hour| !hour.is_empty()),
                        rates: EventRates::default(),
                    });
                }
                b"ingame" => {
                    let Some(event) = events.last_mut() else {
                        continue;
                    };
                    let found = attributes(&tag);
                    let schedule = &mut event.rates.schedule;
                    for (key, rate) in [
                        ("exprate", &mut schedule.exp),
                        ("lootrate", &mut schedule.loot),
                        ("bosslootrate", &mut schedule.boss_loot),
                        ("skillrate", &mut schedule.skill),
                        ("spawnrate", &mut schedule.spawn),
                        ("fiendishrate", &mut schedule.fiendish),
                        ("influencedrate", &mut schedule.influenced),
                    ] {
                        if let Some(value) = found.get(key) {
                            *rate = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// Applies the events in force at `now`. Two events with the same value for the
/// same rate count once.
///
/// `to_timestamp` turns a local time into a Unix time; `run_script` runs the
/// script of an event and returns whether it loaded.
fn apply_events(
    source: &str,
    events: &[EventEntry],
    now: i64,
    total: &mut Schedule,
    to_timestamp: impl Fn(LocalTime) -> Option<i64>,
    mut run_script: impl FnMut(&str) -> bool,
) -> Vec<String> {
    let kv = kv_store::scoped(KV_SCOPE);
    let mut scripts = HashSet::new();
    let mut applied: BTreeMap<&str, EventRates> = BTreeMap::new();
    let mut active = Vec::new();

    for event in events {
        let name = event.name.as_str();
        if event.start_date.is_empty() || event.end_date.is_empty() {
            tracing::warn!("{source}: missing 'startdate' or 'enddate' for event '{name}'");
            continue;
        }
        let hour = |own: &Option<String>, default: &str| -> String {
            own.as_ref()
                .or(event.hour.as_ref().filter(|hour| !hour.is_empty()))
                .map_or_else(|| default.to_owned(), Clone::clone)
        };
        let moment = |date: &str, hour: &str| parse_date_time(date, hour).and_then(&to_timestamp);
        let start = moment(&event.start_date, &hour(&event.start_hour, "00:00"));
        let end = moment(&event.end_date, &hour(&event.end_hour, "23:59:59"));
        let (Some(start), Some(end)) = (start, end) else {
            tracing::warn!("{source}: invalid date or hour format for event '{name}'");
            continue;
        };
        if end < start {
            tracing::warn!("{source}: event '{name}' end time is before start time");
            continue;
        }
        if now < start || now > end {
            continue;
        }
        if !event.script.is_empty() {
            if !scripts.insert(event.script.as_str()) {
                tracing::warn!("{source}: script '{}' is duplicated", event.script);
                continue;
            }
            if !run_script(&event.script) {
                tracing::warn!("{source}: cannot load the script '{}'", event.script);
                return active;
            }
        }

        let rates = &event.rates;
        // The first event already applied with this same value for the rate.
        let repeated = |same: &dyn Fn(&EventRates) -> bool| {
            applied
                .iter()
                .find(|(_, other)| same(other))
                .map(|(other, _)| *other)
        };
        let warn = |other: &str, key: &str| {
            tracing::warn!("{source}: events '{name}' and '{other}' have the same rate [{key}] on the same day");
        };
        let multiply = |key: &str, rate: &mut u32, get: fn(&Schedule) -> u32| {
            let value = get(&rates.schedule);
            if value == 100 {
                return;
            }
            match repeated(&|other| get(&other.schedule) == value) {
                Some(other) => warn(other, key),
                None => *rate = (u64::from(*rate) * u64::from(value) / 100).min(u64::from(u32::MAX)) as u32,
            }
        };
        multiply("exprate", &mut total.exp, |s| s.exp);
        multiply("lootrate", &mut total.loot, |s| s.loot);
        multiply("bosslootrate", &mut total.boss_loot, |s| s.boss_loot);
        multiply("spawnrate", &mut total.spawn, |s| s.spawn);
        multiply("skillrate", &mut total.skill, |s| s.skill);
        multiply("fiendishrate", &mut total.fiendish, |s| s.fiendish);
        multiply("influencedrate", &mut total.influenced, |s| s.influenced);

        let percent = |key: &str, get: fn(&EventRates) -> u8| {
            let value = get(rates);
            if value == 100 {
                return;
            }
            match repeated(&|other| get(other) == value) {
                Some(other) => warn(other, key),
                None => kv.set(key, KvValue::Int(i64::from(value))),
            }
        };
        percent("forge-chance", |r| r.forge_chance);
        percent("boss-cooldown", |r| r.boss_cooldown);

        let switch = |key: &str, get: fn(&EventRates) -> bool| {
            if get(rates) {
                match repeated(&|other| get(other)) {
                    Some(other) => warn(other, key),
                    None => kv.set(key, KvValue::Bool(true)),
                }
            }
        };
        switch("double-bestiary", |r| r.double_bestiary);
        switch("double-bosstiary", |r| r.double_bosstiary);
        switch("fast-exercise", |r| r.fast_exercise);

        applied.insert(name, *rates);
        active.push(event.name.clone());
    }
    active
}

fn run_script(lua: &Lua, path: &Path) -> bool {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(e) => {
            tracing::warn!("Cannot read event script '{}': {e}", path.display());
            return false;
        }
    };
    match lua.load(source).set_name(path.to_string_lossy()).exec() {
        Ok(()) => true,
        Err(e) => {
            tracing::error!("Event script '{}': {e}", path.display());
            false
        }
    }
}

/// Reads both event files and puts the events of today in force. Needs the KV
/// store loaded and the datapack scripts registered.
pub fn load(lua: &Lua, core_directory: &Path) {
    // The store outlives the event: without this an event that ended would
    // stay in force after a restart.
    let kv = kv_store::scoped(KV_SCOPE);
    for key in KV_KEYS {
        if kv.get(key).is_some() {
            kv.remove(key);
        }
    }

    // `os.time` is the `mktime` of the server's time zone.
    let to_timestamp = |(year, month, day, hour, min, sec): LocalTime| -> Option<i64> {
        let date = lua.create_table().ok()?;
        for (key, value) in [
            ("year", year),
            ("month", month),
            ("day", day),
            ("hour", hour),
            ("min", min),
            ("sec", sec),
        ] {
            date.set(key, value).ok()?;
        }
        let os: LuaTable = lua.globals().get("os").ok()?;
        let time: LuaFunction = os.get("time").ok()?;
        time.call::<f64>(date).ok().map(|time| time as i64)
    };
    let now = kv_store::now_seconds() as i64;
    let mut total = Schedule::NONE;
    let mut active = Vec::new();

    let xml = core_directory.join("XML/events.xml");
    match std::fs::read_to_string(&xml).map(|source| parse_xml(&source)) {
        Ok(Ok(events)) => {
            let scripts = core_directory.join("events/scripts/scheduler");
            active.extend(apply_events("XML/events.xml", &events, now, &mut total, to_timestamp, |script| {
                run_script(lua, &scripts.join(script))
            }));
        }
        Ok(Err(e)) => tracing::error!("Cannot parse '{}': {e}", xml.display()),
        Err(e) => tracing::warn!("Cannot read '{}': {e}", xml.display()),
    }

    let json = core_directory.join("json/eventscheduler/events.json");
    match std::fs::read_to_string(&json).map(|source| parse_json(&source)) {
        Ok(Ok(events)) => {
            let scripts = core_directory.join("json/eventscheduler/scripts");
            active.extend(apply_events("eventscheduler/events.json", &events, now, &mut total, to_timestamp, |script| {
                run_script(lua, &scripts.join(script))
            }));
        }
        Ok(Err(e)) => tracing::error!("Cannot parse '{}': {e}", json.display()),
        Err(e) => tracing::warn!("Cannot read '{}': {e}", json.display()),
    }

    for name in active {
        tracing::info!("Active EventScheduler: {name}");
    }
    *SCHEDULE.write().unwrap_or_else(|e| e.into_inner()) = total;
}

/// The `EventsScheduler` table of the scripts.
pub fn register_events_scheduler(lua: &Lua) -> LuaResult<()> {
    let table = lua.create_table()?;
    let getters: [(&str, fn(&Schedule) -> u32); 7] = [
        ("getEventSLoot", |s| s.loot),
        ("getEventSBossLoot", |s| s.boss_loot),
        ("getEventSSkill", |s| s.skill),
        ("getEventSExp", |s| s.exp),
        ("getSpawnMonsterSchedule", |s| s.spawn),
        ("getEventSFiendish", |s| s.fiendish),
        ("getEventSInfluenced", |s| s.influenced),
    ];
    for (name, get) in getters {
        table.set(name, lua.create_function(move |_, ()| Ok(get(&schedule())))?)?;
    }
    lua.globals().set("EventsScheduler", table)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Days and seconds are enough to order the dates of the tests.
    fn flat_time((year, month, day, hour, min, sec): LocalTime) -> Option<i64> {
        let days = i64::from(year) * 372 + i64::from(month) * 31 + i64::from(day);
        Some(days * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60 + i64::from(sec))
    }

    fn event(name: &str, extra: &str, ingame: &str) -> String {
        format!(
            r#"{{"name":"{name}","startdate":"11/12/2024","enddate":"11/17/2024"{extra},"ingame":{{{ingame}}}}}"#
        )
    }

    fn run(events: &[String], now: LocalTime) -> (Schedule, Vec<String>) {
        let source = format!(r#"{{"events":[{}]}}"#, events.join(","));
        let events = parse_json(&source).expect("json");
        let mut total = Schedule::NONE;
        let now = flat_time(now).unwrap();
        let active = apply_events("test", &events, now, &mut total, flat_time, |_| true);
        (total, active)
    }

    #[test]
    fn overlapping_events_multiply_and_equal_ones_count_once() {
        let events = [
            event("a", "", r#""exprate":150"#),
            event("b", "", r#""exprate":200,"lootrate":150"#),
            event("c", "", r#""exprate":150"#),
        ];
        let (total, active) = run(&events, (2024, 11, 13, 0, 0, 0));
        assert_eq!((total.exp, total.loot), (300, 150));
        assert_eq!(active, ["a", "b", "c"]);
    }

    #[test]
    fn an_event_lasts_to_the_end_of_its_last_day() {
        let events = [event("a", "", r#""spawnrate":200"#)];
        assert_eq!(run(&events, (2024, 11, 17, 23, 59, 59)).0.spawn, 200);
        assert_eq!(run(&events, (2024, 11, 18, 0, 0, 0)).0, Schedule::NONE);
        assert_eq!(run(&events, (2024, 11, 11, 23, 59, 59)).0, Schedule::NONE);
    }

    #[test]
    fn hours_narrow_the_window_and_hour_is_the_fallback_of_both() {
        let own = [event("a", r#","starthour":"10:00","endhour":"12:30:15""#, r#""exprate":200"#)];
        assert_eq!(run(&own, (2024, 11, 12, 9, 59, 59)).0.exp, 100);
        assert_eq!(run(&own, (2024, 11, 17, 12, 30, 15)).0.exp, 200);
        assert_eq!(run(&own, (2024, 11, 17, 12, 30, 16)).0.exp, 100);
        let shared = [event("a", r#","hour":"10:00""#, r#""exprate":200"#)];
        assert_eq!(run(&shared, (2024, 11, 17, 10, 0, 1)).0.exp, 100);
    }

    #[test]
    fn a_script_runs_once_and_a_broken_one_stops_the_file() {
        let source = format!(
            r#"{{"events":[{},{},{},{}]}}"#,
            event("a", r#","script":"x.lua""#, r#""exprate":200"#),
            event("b", r#","script":"x.lua""#, r#""lootrate":200"#),
            event("c", r#","script":"broken.lua""#, r#""skillrate":200"#),
            event("d", "", r#""spawnrate":200"#),
        );
        let events = parse_json(&source).unwrap();
        let mut total = Schedule::NONE;
        let now = flat_time((2024, 11, 13, 0, 0, 0)).unwrap();
        let active = apply_events("test", &events, now, &mut total, flat_time, |s| s == "x.lua");
        assert_eq!(active, ["a"]);
        assert_eq!((total.exp, total.loot, total.skill, total.spawn), (200, 100, 100, 100));
    }

    #[test]
    fn bad_dates_are_refused() {
        assert_eq!(parse_date_time("1/2/2024", "00:00"), Some((2024, 1, 2, 0, 0, 0)));
        for (date, hour) in [("1/2", "00:00"), ("1/2/2024", "24:00"), ("1/2/2024", "7"), ("x/2/2024", "00:00")] {
            assert_eq!(parse_date_time(date, hour), None, "{date} {hour}");
        }
    }

    #[test]
    fn the_shipped_files_parse() {
        let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let json = std::fs::read_to_string(core.join("json/eventscheduler/events.json")).unwrap();
        let events = parse_json(&json).unwrap();
        assert_eq!(events[0].rates.forge_chance, 120);
        assert!(events.iter().all(|e| parse_date_time(&e.start_date, "00:00").is_some()));
        let xml = std::fs::read_to_string(core.join("XML/events.xml")).unwrap();
        assert_eq!(parse_xml(&xml).unwrap().len(), 2);
    }
}
