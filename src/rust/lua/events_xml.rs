//! The class events of `data/events/events.xml` (C++ `lua/creature/events.cpp`).
//!
//! Each class has one script in `data/events/scripts`, with methods such as
//! `Player:onGainExperience`. Only the methods enabled in the XML are called.

use std::collections::BTreeSet;
use std::path::Path;

use mlua::prelude::*;
use quick_xml::events::Event;

const REGISTRY: &str = "__xml_events";

/// `(class, method)` of every enabled event.
fn enabled_events(source: &str) -> Result<BTreeSet<(String, String)>, quick_xml::Error> {
    let mut reader = quick_xml::Reader::from_str(source);
    let mut found = BTreeSet::new();
    loop {
        let tag = match reader.read_event()? {
            Event::Eof => return Ok(found),
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == b"event" => tag,
            _ => continue,
        };
        let attribute = |name: &str| {
            tag.attributes()
                .flatten()
                .find(|a| a.key.as_ref() == name.as_bytes())
                .map(|a| String::from_utf8_lossy(&a.value).into_owned())
                .unwrap_or_default()
        };
        if matches!(attribute("enabled").as_str(), "1" | "true" | "yes") {
            found.insert((attribute("class"), attribute("method")));
        }
    }
}

/// Runs the class scripts and keeps the enabled methods. Needs the class tables
/// and `data/libs` in place.
pub fn load(lua: &Lua, events_directory: &Path) -> anyhow::Result<usize> {
    let source = std::fs::read_to_string(events_directory.join("events.xml"))?;
    // The comment before the XML declaration is accepted by C++ (pugixml).
    let enabled = enabled_events(&source)?;
    let classes: BTreeSet<&str> = enabled.iter().map(|(class, _)| class.as_str()).collect();
    for class in classes {
        let path = events_directory.join(format!("scripts/{}.lua", class.to_lowercase()));
        let loaded = std::fs::read_to_string(&path)
            .map_err(anyhow::Error::from)
            .and_then(|script| {
                lua.load(script)
                    .set_name(path.to_string_lossy())
                    .exec()
                    .map_err(|e| anyhow::anyhow!("{e}"))
            });
        if let Err(e) = loaded {
            tracing::error!("Cannot load the event script '{}': {e}", path.display());
        }
    }

    let registry = lua.create_table().map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut count = 0;
    for (class, method) in &enabled {
        let function = lua
            .globals()
            .get::<LuaTable>(class.as_str())
            .and_then(|table| table.raw_get::<Option<LuaFunction>>(method.as_str()));
        match function {
            Ok(Some(function)) => {
                registry
                    .raw_set(format!("{class}:{method}"), function)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                count += 1;
            }
            _ => tracing::warn!("Event {class}:{method} is enabled but has no function"),
        }
    }
    lua.set_named_registry_value(REGISTRY, registry)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(count)
}

/// The function of an enabled event, by `Class:method`.
pub fn event(lua: &Lua, name: &str) -> Option<LuaFunction> {
    lua.named_registry_value::<LuaTable>(REGISTRY)
        .ok()?
        .raw_get::<Option<LuaFunction>>(name)
        .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_enables_the_experience_events() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/events/events.xml");
        let events = enabled_events(&std::fs::read_to_string(path).unwrap()).unwrap();
        let has = |class: &str, method: &str| events.contains(&(class.into(), method.into()));
        assert!(has("Player", "onGainExperience") && has("Player", "onGainSkillTries"));
        assert!(!has("Player", "onLoseExperience"), "disabled in the file");
    }
}
