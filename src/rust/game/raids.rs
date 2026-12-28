//! Raids of `raids/raids.xml` (`disableLegacyRaids` turns them off).
//!
//! C++ side: src/lua/creature/raids.cpp. The raids written in Lua
//! (data/libs/systems/raids.lua) are another system and do not pass here.

use std::path::Path;

use anyhow::Context;
use mlua::prelude::*;
use quick_xml::events::{BytesStart, Event as XmlEvent};
use quick_xml::Reader;
use rand::Rng;
use tracing::{error, warn};

use crate::creatures::monster::monster::get_monster_type;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::utils::definitions::{CreatureId, Position};

const TICKS_PER_SECOND: u64 = 20;
const TICK_MS: u64 = 50;
const CHECK_INTERVAL: u64 = 60;
const MIN_DELAY_MS: u64 = 1000;
const TRIES_PER_MONSTER: u32 = 10;
const MAX_RAND_RANGE: u64 = 10_000_000;

const RETURNVALUE_NOERROR: i32 = 0;
const RETURNVALUE_NOSUCHRAIDEXISTS: i32 = 70;
const RETURNVALUE_ANOTHERRAIDISALREADYEXECUTING: i32 = 71;

const MESSAGE_GAMEMASTER_CONSOLE: u8 = 13;
const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_LOOK: u8 = 22;
const MESSAGE_GAME_HIGHLIGHT: u8 = 50;

#[derive(Debug, Clone, PartialEq)]
struct SpawnGroup {
    name: String,
    min: u32,
    max: u32,
}

#[derive(Debug, Clone, PartialEq)]
enum Action {
    Announce { text: String, message_type: u8 },
    Single { name: String, position: Position },
    Area { from: Position, to: Position, monsters: Vec<SpawnGroup> },
    /// File of `raids/scripts` that defines `onRaid`.
    Script { file: String },
}

#[derive(Debug, Clone)]
struct RaidEvent {
    delay_ms: u64,
    action: Action,
}

#[derive(Debug, Clone)]
struct Raid {
    name: String,
    /// Seconds, on average, between two of them.
    interval: u64,
    /// Ticks without any raid before this one may come.
    margin: u64,
    repeat: bool,
    executed: bool,
    events: Vec<RaidEvent>,
}

#[derive(Debug, Clone, Copy)]
struct Running {
    raid: usize,
    event: usize,
    due_tick: u64,
}

#[derive(Debug, Default)]
pub struct Raids {
    raids: Vec<Raid>,
    running: Option<Running>,
    last_end: u64,
    scripts_dir: String,
}

// ── Loading ─────────────────────────────────────────────────────────────────

fn attribute(element: &BytesStart, name: &str) -> Option<String> {
    let attribute = element.try_get_attribute(name).ok().flatten()?;
    attribute.unescape_value().ok().map(|value| value.into_owned())
}

fn required<T: std::str::FromStr>(element: &BytesStart, name: &str) -> anyhow::Result<T> {
    attribute(element, name)
        .and_then(|value| value.trim().parse().ok())
        .with_context(|| format!("'{name}' attribute missing or invalid"))
}

/// Loads `raids/raids.xml` of the datapack; returns how many raids it has.
pub fn load(world: &mut GameWorld, data_dir: &Path) -> anyhow::Result<usize> {
    if crate::config::get_boolean("disableLegacyRaids") {
        return Ok(0);
    }
    let folder = data_dir.join("raids");
    let path = folder.join("raids.xml");
    let text = std::fs::read_to_string(&path).with_context(|| format!("Failed to read {}", path.display()))?;
    let mut raids = Vec::new();
    for (mut raid, file) in parse_list(&text)? {
        let path = folder.join(&file);
        let events = std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|text| parse_raid(&text));
        match events {
            Ok(events) => {
                raid.events = events;
                raids.push(raid);
            }
            Err(e) => error!("Failed to load raid {} ({}): {e:?}", raid.name, path.display()),
        }
    }
    world.raids = Raids {
        raids,
        running: None,
        last_end: world.tick_count,
        scripts_dir: folder.join("scripts").to_string_lossy().into_owned(),
    };
    Ok(world.raids.raids.len())
}

fn parse_list(text: &str) -> anyhow::Result<Vec<(Raid, String)>> {
    let mut reader = Reader::from_str(text);
    let mut raids = Vec::new();
    loop {
        let element = match reader.read_event()? {
            XmlEvent::Eof => return Ok(raids),
            XmlEvent::Start(element) | XmlEvent::Empty(element) if element.name().as_ref() == b"raid" => element,
            _ => continue,
        };
        let Some(name) = attribute(&element, "name") else {
            error!("raids.xml: name missing for a raid");
            continue;
        };
        let file = attribute(&element, "file").unwrap_or_else(|| {
            warn!("raids.xml: 'file' missing for raid {name}, using the default");
            format!("{name}.xml")
        });
        let interval = required::<u64>(&element, "interval2").unwrap_or(0) * 60;
        if interval == 0 {
            error!("raids.xml: 'interval2' missing or zero for raid {name}");
            continue;
        }
        let margin = required::<u64>(&element, "margin").unwrap_or(0) * 60 * TICKS_PER_SECOND;
        let repeat = attribute(&element, "repeat")
            .is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "true" | "yes" | "1"));
        raids.push((Raid { name, interval, margin, repeat, executed: false, events: Vec::new() }, file));
    }
}

/// A broken event is logged and left out, as in C++.
fn parse_raid(text: &str) -> anyhow::Result<Vec<RaidEvent>> {
    let mut reader = Reader::from_str(text);
    let mut events: Vec<RaidEvent> = Vec::new();
    let mut in_area = false;
    loop {
        let (element, empty) = match reader.read_event()? {
            XmlEvent::Eof => break,
            XmlEvent::Start(element) => (element, false),
            XmlEvent::Empty(element) => (element, true),
            XmlEvent::End(element) => {
                in_area &= !element.name().as_ref().eq_ignore_ascii_case(b"areaspawn");
                continue;
            }
            _ => continue,
        };
        let tag = String::from_utf8_lossy(element.name().as_ref()).to_ascii_lowercase();
        if tag == "monster" {
            let group = parse_group(&element);
            match (group, events.last_mut().map(|event| &mut event.action)) {
                (Ok(group), Some(Action::Area { monsters, .. })) if in_area => monsters.push(group),
                (Err(e), _) => error!("raid: monster of an areaspawn: {e:?}"),
                _ => {}
            }
            continue;
        }
        if tag == "areaspawn" {
            in_area = false;
        }
        match parse_event(&tag, &element) {
            Ok(Some(event)) => {
                in_area = tag == "areaspawn" && !empty;
                events.push(event);
            }
            Ok(None) => {}
            Err(e) => error!("raid: event {tag}: {e:?}"),
        }
    }
    events.sort_by_key(|event| event.delay_ms);
    Ok(events)
}

fn parse_event(tag: &str, element: &BytesStart) -> anyhow::Result<Option<RaidEvent>> {
    let action = match tag {
        "announce" => Action::Announce {
            text: attribute(element, "message").context("'message' attribute missing")?,
            message_type: announce_type(attribute(element, "type").as_deref()),
        },
        "singlespawn" => Action::Single {
            name: attribute(element, "name").context("'name' attribute missing")?,
            position: Position::new(required(element, "x")?, required(element, "y")?, required(element, "z")?),
        },
        "areaspawn" => {
            let (from, to) = parse_area(element)?;
            Action::Area { from, to, monsters: Vec::new() }
        }
        "script" => Action::Script { file: attribute(element, "script").context("'script' attribute missing")? },
        _ => return Ok(None),
    };
    let delay_ms = required::<u64>(element, "delay")?.max(MIN_DELAY_MS);
    Ok(Some(RaidEvent { delay_ms, action }))
}

fn announce_type(kind: Option<&str>) -> u8 {
    match kind.map(str::to_ascii_lowercase).as_deref() {
        Some("warning") => MESSAGE_GAME_HIGHLIGHT,
        Some("event" | "default") => MESSAGE_EVENT_ADVANCE,
        Some("description") => MESSAGE_LOOK,
        Some("smallstatus") => MESSAGE_FAILURE,
        Some("redconsole") => MESSAGE_GAMEMASTER_CONSOLE,
        other => {
            warn!("raid: unknown announce type {other:?}, using the default");
            MESSAGE_EVENT_ADVANCE
        }
    }
}

fn parse_area(element: &BytesStart) -> anyhow::Result<(Position, Position)> {
    let position = |x: &str, y: &str, z: &str| -> anyhow::Result<Position> {
        Ok(Position::new(required(element, x)?, required(element, y)?, required(element, z)?))
    };
    if attribute(element, "radius").is_none() {
        return Ok((position("fromx", "fromy", "fromz")?, position("tox", "toy", "toz")?));
    }
    let radius: u16 = required(element, "radius")?;
    let center = position("centerx", "centery", "centerz")?;
    Ok((
        Position::new(center.x.saturating_sub(radius), center.y.saturating_sub(radius), center.z),
        Position::new(center.x.saturating_add(radius), center.y.saturating_add(radius), center.z),
    ))
}

fn parse_group(element: &BytesStart) -> anyhow::Result<SpawnGroup> {
    let name = attribute(element, "name").context("'name' attribute missing")?;
    let mut min = required(element, "minamount").unwrap_or(0);
    let mut max = required(element, "maxamount").unwrap_or(0);
    if min == 0 && max == 0 {
        min = required(element, "amount")?;
        max = min;
    }
    Ok(SpawnGroup { name, min, max })
}

// ── Running ─────────────────────────────────────────────────────────────────

/// Highest roll, of `MAX_RAND_RANGE`, that starts a raid at one check.
fn chance(interval: u64) -> u64 {
    MAX_RAND_RANGE * CHECK_INTERVAL / interval.max(1)
}

/// `Game.startRaid`.
pub fn start(world: &mut GameWorld, name: &str) -> i32 {
    let Some(index) = world.raids.raids.iter().position(|raid| raid.name.eq_ignore_ascii_case(name)) else {
        return RETURNVALUE_NOSUCHRAIDEXISTS;
    };
    if world.raids.running.is_some() {
        return RETURNVALUE_ANOTHERRAIDISALREADYEXECUTING;
    }
    begin(world, index);
    RETURNVALUE_NOERROR
}

fn begin(world: &mut GameWorld, index: usize) {
    let raid = &world.raids.raids[index];
    match raid.events.first() {
        Some(event) => {
            let due_tick = world.tick_count + event.delay_ms / TICK_MS;
            world.raids.running = Some(Running { raid: index, event: 0, due_tick });
        }
        None => {
            warn!("Raid {} has no events", raid.name);
            finish(world, index);
        }
    }
}

fn finish(world: &mut GameWorld, index: usize) {
    world.raids.raids[index].executed = true;
    world.raids.running = None;
    world.raids.last_end = world.tick_count;
}

/// Runs every tick.
pub fn process(world: &mut GameWorld) {
    let now = world.tick_count;
    if let Some(running) = world.raids.running {
        if running.due_tick <= now {
            run_event(world, running);
        }
        return;
    }
    if now == 0 || !now.is_multiple_of(CHECK_INTERVAL * TICKS_PER_SECOND) {
        return;
    }
    let waited = now.saturating_sub(world.raids.last_end);
    let mut rng = rand::thread_rng();
    let chosen = world.raids.raids.iter().position(|raid| {
        (raid.repeat || !raid.executed)
            && waited >= raid.margin
            && chance(raid.interval) >= rng.gen_range(0..=MAX_RAND_RANGE)
    });
    if let Some(index) = chosen {
        begin(world, index);
    }
}

fn run_event(world: &mut GameWorld, running: Running) {
    let events = &world.raids.raids[running.raid].events;
    let event = events[running.event].clone();
    let next = events.get(running.event + 1).map(|next| (next.delay_ms - event.delay_ms).max(MIN_DELAY_MS));
    if !execute(world, &event.action) {
        finish(world, running.raid);
        return;
    }
    match next {
        Some(wait_ms) => {
            world.raids.running =
                Some(Running { event: running.event + 1, due_tick: world.tick_count + wait_ms / TICK_MS, ..running });
        }
        None => finish(world, running.raid),
    }
}

/// False ends the raid.
fn execute(world: &mut GameWorld, action: &Action) -> bool {
    match action {
        Action::Announce { text, message_type } => {
            world.broadcast_to_all(WorldToPlayerMessage::TextMessage {
                text: text.clone(),
                message_type: *message_type,
            });
            true
        }
        Action::Single { name, position } => {
            let has_tile = world.map.read().get_tile(position).is_some();
            let Some(id) = spawn(world, name, *position).filter(|_| has_tile) else {
                error!("Raid: can't create monster {name} at {position}");
                return false;
            };
            world.note_spawn(id);
            true
        }
        Action::Area { from, to, monsters } => {
            monsters.iter().all(|group| spawn_group(world, group, *from, *to))
        }
        Action::Script { file } => run_script(world, file),
    }
}

fn spawn_group(world: &mut GameWorld, group: &SpawnGroup, from: Position, to: Position) -> bool {
    let between = |a: u16, b: u16| rand::thread_rng().gen_range(a.min(b)..=a.max(b));
    for _ in 0..between_u32(group.min, group.max) {
        if get_monster_type(&group.name).is_none() {
            error!("Raid: can't create monster {}", group.name);
            return false;
        }
        for _ in 0..TRIES_PER_MONSTER {
            let position = Position::new(
                between(from.x, to.x),
                between(from.y, to.y),
                between(u16::from(from.z), u16::from(to.z)) as u8,
            );
            let free = world.map.read().get_tile(&position).is_some_and(|tile| {
                tile.is_walkable() && !tile.flags.protection_zone && tile.creatures.is_empty()
            });
            if let Some(id) = free.then(|| spawn(world, &group.name, position)).flatten() {
                world.note_spawn(id);
                break;
            }
        }
    }
    true
}

fn between_u32(min: u32, max: u32) -> u32 {
    rand::thread_rng().gen_range(min.min(max)..=min.max(max))
}

/// A monster of a raid never becomes a forge one.
fn spawn(world: &mut GameWorld, name: &str, position: Position) -> Option<CreatureId> {
    let id = crate::game::monster_creation::create(world, name, position)?;
    if let Some(monster) = world.monsters.get_mut(&id) {
        monster.never_forged = true;
    }
    Some(id)
}

fn run_script(world: &GameWorld, file: &str) -> bool {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else { return false };
    let path = Path::new(&world.raids.scripts_dir).join(file);
    let run = || -> LuaResult<bool> {
        let globals = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.set("__index", lua.globals())?;
        globals.set_metatable(Some(meta));
        lua.load(path.clone()).set_environment(globals.clone()).exec()?;
        globals.get::<LuaFunction>("onRaid")?.call(())
    };
    run().unwrap_or_else(|e| {
        error!("Raid script {}: {e:?}", path.display());
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chance_does_not_overflow() {
        // 500 minutes: one check in 500 starts it.
        assert_eq!(chance(500 * 60), MAX_RAND_RANGE / 500);
        assert!(chance(1) > MAX_RAND_RANGE);
    }

    #[test]
    fn events_are_read_in_the_order_of_their_delay() {
        let events = parse_raid(
            r#"<raid>
                <areaspawn delay="2000" radius="5" centerx="100" centery="3" centerz="7">
                    <monster name="Rat" amount="4" /><monster name="Orc" minamount="1" maxamount="3" />
                </areaspawn>
                <singlespawn delay="5000" name="Boss" x="1" y="2" />
                <announce delay="0" type="Warning" message="Run!" />
            </raid>"#,
        )
        .unwrap();
        assert_eq!(events.len(), 2, "the spawn without a floor is left out");
        assert_eq!(events[0].delay_ms, MIN_DELAY_MS);
        assert_eq!(events[0].action, Action::Announce { text: "Run!".into(), message_type: MESSAGE_GAME_HIGHLIGHT });
        let Action::Area { from, to, monsters } = &events[1].action else { panic!("not an area") };
        assert_eq!((*from, *to), (Position::new(95, 0, 7), Position::new(105, 8, 7)));
        assert_eq!(monsters.iter().map(|m| (m.min, m.max)).collect::<Vec<_>>(), [(4, 4), (1, 3)]);
    }

    #[test]
    fn the_raids_of_the_datapack_are_complete() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("data-otservbr-global/raids");
        let raids = parse_list(&std::fs::read_to_string(folder.join("raids.xml")).unwrap()).unwrap();
        assert!(!raids.is_empty());
        for (raid, file) in raids {
            let text = std::fs::read_to_string(folder.join(&file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            let events = parse_raid(&text).unwrap_or_else(|e| panic!("{file}: {e:?}"));
            assert!(!events.is_empty(), "{} has no events", raid.name);
            for event in events {
                assert!(!matches!(&event.action, Action::Area { monsters, .. } if monsters.is_empty()), "{file}");
            }
        }
    }

    #[test]
    fn one_raid_runs_at_a_time_and_ends_after_its_events() {
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let raid = |name: &str| Raid {
            name: name.into(),
            interval: 60,
            margin: 0,
            repeat: false,
            executed: false,
            events: parse_raid(r#"<raid><announce delay="1000" type="event" message="a" /><announce delay="1500" type="event" message="b" /></raid>"#).unwrap(),
        };
        world.raids.raids = vec![raid("Rats"), raid("Orcs")];
        assert_eq!(start(&mut world, "nothing"), RETURNVALUE_NOSUCHRAIDEXISTS);
        assert_eq!(start(&mut world, "rats"), RETURNVALUE_NOERROR);
        assert_eq!(start(&mut world, "Orcs"), RETURNVALUE_ANOTHERRAIDISALREADYEXECUTING);
        // One second for the first event, and never less than another between two.
        for tick in 1..=40 {
            assert!(world.raids.running.is_some(), "tick {tick}");
            world.tick_count = tick;
            process(&mut world);
        }
        assert!(world.raids.running.is_none());
        assert!(world.raids.raids[0].executed);
        assert_eq!(world.raids.last_end, 40);
    }
}
