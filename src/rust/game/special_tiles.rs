//! Tiles only for premium players (`toggleSpecialTiles`): who logs in there
//! without it goes to the free town.
//!
//! C++ side: `Game::loadSpecialTiles` and `Game::checkSpecialTiles`.

use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;

use crate::game::game::GameWorld;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_ADMINISTRATOR: u8 = 18;

/// Corners of a range of tiles in one floor.
type Range = (Position, Position);

static RANGES: OnceLock<Vec<Range>> = OnceLock::new();

/// Read `specialtiles.xml`, when the configuration asks for it.
pub fn load(core_dir: &Path) {
    if !crate::config::get_boolean("toggleSpecialTiles") {
        return;
    }
    let path = core_dir.join("XML").join("specialtiles.xml");
    let ranges = std::fs::read_to_string(&path)
        .with_context(|| path.display().to_string())
        .and_then(|content| parse(&content));
    match ranges {
        Ok(ranges) => {
            tracing::info!("Special tiles: {} ranges", ranges.len());
            let _ = RANGES.set(ranges);
        }
        Err(error) => tracing::error!("Special tiles: {error:#}"),
    }
}

fn parse(content: &str) -> Result<Vec<Range>> {
    let mut reader = Reader::from_str(content);
    let mut ranges = Vec::new();
    loop {
        let tag = match reader.read_event()? {
            Event::Empty(tag) | Event::Start(tag) => tag,
            Event::Eof => return Ok(ranges),
            _ => continue,
        };
        let number = |name: &str| -> Result<u16> {
            let value = tag.try_get_attribute(name)?.with_context(|| format!("no {name}"))?;
            Ok(value.unescape_value()?.parse()?)
        };
        match tag.name().as_ref() {
            b"tile" => {
                let at = Position::new(number("x")?, number("y")?, number("z")? as u8);
                ranges.push((at, at));
            }
            b"tiles" => {
                let floor = number("fromZ")? as u8;
                let from = Position::new(number("fromX")?, number("fromY")?, floor);
                ranges.push((from, Position::new(number("toX")?, number("toY")?, floor)));
            }
            _ => {}
        }
    }
}

fn is_inside(ranges: &[Range], at: Position) -> bool {
    ranges.iter().any(|(from, to)| {
        from.z == at.z && (from.x..=to.x).contains(&at.x) && (from.y..=to.y).contains(&at.y)
    })
}

/// A player entered the game.
pub fn log_in(world: &mut GameWorld, id: CreatureId) {
    let Some(ranges) = RANGES.get() else { return };
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else { return };
    let pays = world.players.get(&id).is_none_or(|player| player.is_premium() || player.is_vip());
    let town = crate::config::get_unsigned("freeTownId") as u32;
    if pays || !is_inside(ranges, at) || world.house_system.get_town(town).is_none() {
        return;
    }
    let text = "Your premium has expired. You are being teleported to a free town.";
    world.send_text_message(id, MESSAGE_ADMINISTRATOR, text);
    let temple = world.temple_position(town);
    world.teleport_player(id, temple);
    if let Some(player) = world.players.get_mut(&id) {
        player.town_id = town;
    }
    world.save_player_now(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_come_alone_or_in_ranges() {
        let xml = r#"<specialtiles><tile x="5" y="6" z="7" />
            <tiles fromX="10" fromY="20" fromZ="7" toX="12" toY="21" /></specialtiles>"#;
        let ranges = parse(xml).expect("valid file");
        let inside = |x, y, z| is_inside(&ranges, Position::new(x, y, z));
        assert!(inside(5, 6, 7) && inside(12, 21, 7) && inside(10, 20, 7));
        assert!(!inside(6, 6, 7) && !inside(12, 21, 8) && !inside(13, 20, 7));
        assert!(parse(r#"<specialtiles><tile x="5" /></specialtiles>"#).is_err());
    }
}
