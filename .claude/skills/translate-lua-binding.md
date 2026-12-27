---
name: translate-lua-binding
description: Translate a C++ Lua binding file to Rust using mlua, preserving the exact Lua API
user_invocable: true
---

# Translate Lua Binding to Rust (mlua)

## Instructions

When translating a Lua binding file from C++ to Rust:

### 1. Read the source
- Read the C++ binding file (e.g., `src/lua/functions/creatures/player_functions.cpp`)
- Read the corresponding header file (.hpp) for method signatures
- Read `docs/lua-bindings.md` for the mlua pattern
- Count total methods to track progress

### 2. For each registered method, translate using this pattern

**C++ pattern:**
```cpp
registerMethod(L, "Player", "getHealth", PlayerFunctions::luaPlayerGetHealth);

int PlayerFunctions::luaPlayerGetHealth(lua_State* L) {
    const auto &player = getUserdataShared<Player>(L, 1);
    if (player) {
        lua_pushnumber(L, player->getHealth());
    } else {
        lua_pushnil(L);
    }
    return 1;
}
```

**Rust pattern:**
```rust
methods.add_method("getHealth", |lua, this, ()| {
    let world = lua.app_data_ref::<GameWorld>()
        .ok_or_else(|| mlua::Error::runtime("no game world"))?;
    let player = world.get_player(this.id)
        .ok_or_else(|| mlua::Error::runtime("player not found"))?;
    Ok(player.health)
});
```

### 3. Translation rules
- `getUserdataShared<T>(L, 1)` → `this` (first arg is self in mlua)
- `getNumber<T>(L, 2)` → typed parameter (e.g., `health: i32`)
- `getString(L, 2)` → `name: String`
- `getBoolean(L, 2)` → `flag: bool`
- `lua_pushnumber` → `Ok(value)`
- `lua_pushboolean` → `Ok(value)`
- `lua_pushstring` → `Ok(value)`
- `lua_pushnil` → `Ok(mlua::Value::Nil)` or `Ok(None::<T>)`
- `pushUserdata` → return the wrapper struct
- Multiple return values → return a tuple
- `getPosition(L, 2)` → `pos: LuaPosition` parameter

### 4. Handle inheritance
If the class inherits from Creature (Player, Monster, Npc):
- Include creature methods via `add_creature_methods(methods)`
- Only add class-specific methods in the impl

### 5. Register the class
```rust
pub fn register(lua: &Lua) -> LuaResult<()> {
    lua.globals().set("ClassName", lua.create_function(|lua, args| {
        // constructor
    })?)?;
    Ok(())
}
```

### 6. Verify
- Count methods in Rust vs C++ — must match exactly
- Method names must be identical (case-sensitive)
- Parameter types must be compatible
- Return types must be compatible
- Run `cargo check`
