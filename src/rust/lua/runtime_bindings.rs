//! Runtime Lua bindings com acesso ao GameWorld.
//!
//! Estas funções sobrescrevem os defaults definidos durante o startup,
//! adicionando acesso real ao mundo via world_bridge.
//! Chamado uma vez quando o tick loop começa (dentro da tick thread).

use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef};
use crate::lua::world_bridge::with_world;
use crate::utils::definitions::FIRST_PLAYER_ID;
use mlua::prelude::*;

/// Re-registra funções Lua com acesso real ao GameWorld.
/// Deve ser chamado na tick thread, após Lua ser movido para GameWorld.
pub fn register_runtime_bindings(lua: &Lua) -> LuaResult<()> {
    register_constructors(lua)?;
    tracing::info!("Lua runtime bindings registered (world access enabled)");
    Ok(())
}

/// Scripts give either the creature id or the id of the database, which are in ranges apart.
fn player_of(id: u32) -> Option<u32> {
    if id >= FIRST_PLAYER_ID {
        return Some(id);
    }
    with_world(|w| w.guid_to_cid.get(&id).copied()).flatten()
}

fn register_constructors(lua: &Lua) -> LuaResult<()> {
    let globals = lua.globals();

    // Helper: update an existing global table's __call metatable to use real world access,
    // or create a new callable table if the global doesn't exist yet.
    // This preserves any static methods (getById, getByName, etc.) already on the table.

    // Player(cid) constructor — preserva table existente, atualiza __call.
    //
    // Aceita chamadas em formatos múltiplos:
    //   - `Player(cid)`          → __call passa (class_table_self, cid)
    //   - `Player(guid)`         → id do banco, lookup em `guid_to_cid`
    //   - `Player.new(cid)`      → passa só (cid) sem self
    //   - `Player(name)`         → string, lookup por nome (case-insensitive)
    //   - `Player(player_ud)`    → re-wrap de userdata existente (idempotente)
    {
        let player_table: LuaTable = globals
            .get::<LuaTable>("Player")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = player_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                // Pula `self` se presente: heurística — primeiro arg que NÃO
                // é a class_table conta como argumento real. Como a class_table
                // chega como LuaTable e os args válidos são Integer/Number/
                // String/UserData/Nil, basta procurar o primeiro arg "útil".
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => player_of(n as u32),
                    Some(LuaValue::Number(n)) => player_of(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        let name_lower = name.to_lowercase();
                        with_world(|w| {
                            w.logged_characters.get(&name_lower).copied().filter(|c| {
                                w.players.contains_key(c)
                            })
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        // Idempotente: Player(player_ud) → mesmo cid
                        ud.borrow::<LuaPlayerRef>().ok().map(|r| r.0)
                    }
                    _ => None,
                };
                match cid {
                    Some(id) if with_world(|w| w.players.contains_key(&id)).unwrap_or(false) => {
                        Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(id))?))
                    }
                    _ => Ok(LuaNil),
                }
            })?,
        )?;
        player_table.set_metatable(Some(meta));

        // Also update static methods with real world access
        player_table.set(
            "getById",
            lua.create_function(|lua, guid: u32| {
                let cid = with_world(|w| {
                    w.players
                        .iter()
                        .find(|(_, p)| p.id == guid)
                        .map(|(&k, _)| k)
                })
                .flatten();
                match cid {
                    Some(id) => Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(id))?)),
                    None => Ok(LuaNil),
                }
            })?,
        )?;
        player_table.set(
            "getByName",
            lua.create_function(|lua, name: String| {
                let name_lower = name.to_lowercase();
                let cid = with_world(|w| {
                    for (&cid, creature) in &w.creatures {
                        if w.players.contains_key(&cid)
                            && creature.name.to_lowercase() == name_lower
                        {
                            return Some(cid);
                        }
                    }
                    None
                })
                .flatten();
                match cid {
                    Some(id) => Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(id))?)),
                    None => Ok(LuaNil),
                }
            })?,
        )?;
        globals.set("Player", player_table)?;
    }

    // Monster(cid) / Monster(name) / Monster(monster_ud) — variadic robusto
    {
        let monster_table: LuaTable = globals
            .get::<LuaTable>("Monster")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = monster_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => Some(n as u32),
                    Some(LuaValue::Number(n)) => Some(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        with_world(|w| {
                            w.monsters
                                .values()
                                .find(|m| m.type_name.eq_ignore_ascii_case(&name))
                                .map(|m| m.creature_id)
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        ud.borrow::<LuaMonsterRef>()
                            .ok()
                            .map(|r| r.0)
                            .or_else(|| ud.borrow::<LuaCreatureRef>().ok().map(|r| r.0))
                    }
                    _ => None,
                };
                match cid {
                    Some(id) if with_world(|w| w.monsters.contains_key(&id)).unwrap_or(false) => {
                        Ok(LuaValue::UserData(lua.create_userdata(LuaMonsterRef(id))?))
                    }
                    _ => Ok(LuaNil),
                }
            })?,
        )?;
        monster_table.set_metatable(Some(meta));
        globals.set("Monster", monster_table)?;
    }

    // Npc(cid) / Npc(name) / Npc(npc_ud) — variadic robusto
    {
        let npc_table: LuaTable = globals
            .get::<LuaTable>("Npc")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = npc_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => Some(n as u32),
                    Some(LuaValue::Number(n)) => Some(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        with_world(|w| {
                            w.npcs
                                .values()
                                .find(|n| n.type_name.eq_ignore_ascii_case(&name))
                                .map(|n| n.creature_id)
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        ud.borrow::<LuaNpcRef>()
                            .ok()
                            .map(|r| r.0)
                            .or_else(|| ud.borrow::<LuaCreatureRef>().ok().map(|r| r.0))
                    }
                    _ => None,
                };
                let cid = match cid {
                    Some(id) => id,
                    None => return Ok(LuaNil),
                };
                let exists = with_world(|w| w.npcs.contains_key(&cid)).unwrap_or(false);
                if exists {
                    Ok(LuaValue::UserData(lua.create_userdata(LuaNpcRef(cid))?))
                } else {
                    Ok(LuaNil)
                }
            })?,
        )?;
        npc_table.set_metatable(Some(meta));
        globals.set("Npc", npc_table)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    //! Tests for `register_runtime_bindings`.
    //!
    //! No GameWorld is set in tests (`world_bridge::set_world` is never
    //! called), so every `with_world(...)` returns `None`. The bindings'
    //! `unwrap_or(...)` fallbacks are exercised directly.
    //!
    //! Each test gets its own `Lua::new()` to avoid the thread-local
    //! `WORLD_PTR` interfering across cases.

    use super::register_runtime_bindings;
    use crate::lua::environment::create_lua_state;
    use mlua::prelude::*;

    /// Build a Lua state with the full environment + runtime bindings layered.
    fn fresh_runtime_lua() -> Lua {
        let lua = create_lua_state().expect("create_lua_state");
        register_runtime_bindings(&lua).expect("register_runtime_bindings");
        lua
    }

    // ── Basic registration ─────────────────────────────────────────

    #[test]
    fn register_runtime_bindings_succeeds() {
        let lua = create_lua_state().unwrap();
        let result = register_runtime_bindings(&lua);
        assert!(result.is_ok(), "registration must succeed");
    }

    #[test]
    fn register_runtime_bindings_is_idempotent() {
        // Calling twice should not error (overrides existing entries).
        let lua = create_lua_state().unwrap();
        register_runtime_bindings(&lua).unwrap();
        register_runtime_bindings(&lua).unwrap();
    }

    // ── Game.* counters fallback to 0 when no world ────────────────

    #[test]
    fn player_constructor_without_world_returns_nil() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Player(42) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_id_static_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Player.getById(7) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_name_static_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Player.getByName('Foo') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn creature_constructor_with_int_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Creature(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn creature_constructor_with_string_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Creature('Foo') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn monster_constructor_with_int_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Monster(2) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn npc_constructor_with_int_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Npc(3) == nil").eval().unwrap();
        assert!(is_nil);
    }

}
