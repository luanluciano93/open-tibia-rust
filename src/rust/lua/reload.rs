//! `Game.reload`, C++ `GameReload`. Scripts register themselves when they run,
//! and the data of items, monsters and appearances is read only once, so what
//! needs those again is refused: it takes a restart.

use std::path::Path;

use mlua::prelude::*;

use crate::lua::world_bridge::with_world_mut;

const NAMES: [&str; 17] = [
    "all", "chat", "config", "events", "modules", "outfits", "mounts", "familiars", "imbuements",
    "vocations", "core", "groups", "scripts", "items", "monsters", "npcs", "raids",
];

/// `None` when there is no such type.
pub fn reload(lua: &Lua, kind: u8) -> Option<bool> {
    let name = *NAMES.get(usize::from(kind).checked_sub(1)?)?;
    if name == "all" {
        // Every one is tried, and one is enough.
        return Some(NAMES[1..].iter().filter(|name| run(lua, name)).count() > 0);
    }
    Some(run(lua, name))
}

/// What `SIGHUP` reloads: everything that does not take a restart.
pub fn reload_all(lua: &Lua) {
    for name in ["config", "chat", "events", "modules", "raids"] {
        run(lua, name);
    }
}

fn run(lua: &Lua, name: &str) -> bool {
    let folder = crate::config::get_string;
    let result = match name {
        "config" => crate::config::reload().map(|_| ()),
        "events" => {
            super::events_xml::load(lua, &Path::new(&folder("coreDirectory")).join("events")).map(|_| ())
        }
        "chat" => {
            let path = Path::new(&folder("coreDirectory")).join("chatchannels");
            with_world_mut(|world| crate::game::chat::load(world, &path).map(|_| ()))
                .unwrap_or_else(|| Err(anyhow::anyhow!("there is no world")))
        }
        "modules" => {
            let path = Path::new(&folder("coreDirectory")).join("modules/modules.xml");
            super::load_modules(lua, &path).map(|_| ())
        }
        "raids" => {
            let path = folder("dataPackDirectory");
            with_world_mut(|world| crate::game::raids::load(world, Path::new(&path)).map(|_| ()))
                .unwrap_or_else(|| Err(anyhow::anyhow!("there is no world")))
        }
        _ => Err(anyhow::anyhow!("it takes a restart")),
    };
    match &result {
        Ok(()) => tracing::info!("Reloaded: {name}"),
        Err(e) => tracing::error!("Failed to reload {name}: {e:#}"),
    }
    result.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_not_reloaded_is_not_called_a_success() {
        let lua = crate::lua::create_lua_state().unwrap();
        assert_eq!(reload(&lua, 0), None);
        assert_eq!(reload(&lua, 18), None);
        assert_eq!(reload(&lua, 13), Some(false), "scripts");
        assert_eq!(reload(&lua, 17), Some(false), "raids, without a world");
    }
}
