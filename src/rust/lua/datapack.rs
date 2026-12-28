//! Loads the Lua side of the server, in the order of `CrystalServer::loadModules`.
//!
//! The order matters: what comes later replaces globals of what came before.

use std::path::Path;

use mlua::prelude::*;

use super::environment::{exec_file, load_modules, load_scripts, Folder, Loaded};
use super::events_xml;

/// Load `core_dir` (`data`) and `data_dir` (the datapack). What fails is told in
/// the log and counted.
pub fn load(lua: &Lua, core_dir: &Path, data_dir: &Path) -> Loaded {
    let mut loaded = load_core(lua, core_dir);
    loaded += load_datapack(lua, data_dir);
    loaded
}

pub fn load_datapack(lua: &Lua, data_dir: &Path) -> Loaded {
    let mut loaded = Loaded::default();
    for (folder, kind) in [
        ("scripts/lib", Folder::Library),
        ("scripts", Folder::Scripts),
        ("monster", Folder::Scripts),
        ("npc", Folder::Scripts),
    ] {
        loaded += load_scripts(lua, &data_dir.join(folder), kind);
    }
    loaded
}

/// What every datapack uses.
pub fn load_core(lua: &Lua, core_dir: &Path) -> Loaded {
    let mut loaded = exec_file(lua, &core_dir.join("core.lua"));
    loaded += load_scripts(lua, &core_dir.join("scripts/lib"), Folder::Library);
    loaded += load_scripts(lua, &core_dir.join("scripts"), Folder::Scripts);
    loaded += exec_file(lua, &core_dir.join("npclib/load.lua"));
    match events_xml::load(lua, &core_dir.join("events")) {
        Ok(count) => tracing::info!("Class events loaded: {count}"),
        Err(error) => loaded.fail("events.xml", &error),
    }
    loaded += exec_file(lua, &core_dir.join("modules/lib/modules.lua"));
    match load_modules(lua, &core_dir.join("modules/modules.xml")) {
        Ok(count) => {
            loaded.scripts += count;
            tracing::info!("Modules loaded: {count} opcode handlers");
        }
        Err(error) => loaded.fail("modules.xml", &error),
    }
    loaded
}
