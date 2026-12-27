---
name: add-lua-enum
description: Register C++ enums as Lua globals in the Rust server, matching exact numeric values
user_invocable: true
---

# Add Lua Enum Registration

## Instructions

When adding enum registrations to the Lua environment:

### 1. Read the C++ source
- Read `src/lua/functions/core/game/lua_enums.cpp` for the enum values
- Read the corresponding C++ enum definition in `src/enums/` or `src/lua/lua_definitions.hpp`
- Note the exact numeric values — they must match precisely

### 2. Create the Rust enum
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum CombatType {
    None = 0,
    PhysicalDamage = 1,
    EnergyDamage = 2,
    EarthDamage = 3,
    FireDamage = 4,
    // ... exact values from C++
}
```

### 3. Register in Lua
```rust
fn register_combat_enums(lua: &Lua) -> LuaResult<()> {
    let globals = lua.globals();
    globals.set("COMBAT_NONE", CombatType::None as u32)?;
    globals.set("COMBAT_PHYSICALDAMAGE", CombatType::PhysicalDamage as u32)?;
    globals.set("COMBAT_ENERGYDAMAGE", CombatType::EnergyDamage as u32)?;
    // ... all values
    Ok(())
}
```

### 4. Rules
- Lua global name must be EXACTLY the same as in C++ (case-sensitive, with underscores)
- Numeric value must be EXACTLY the same
- Group related enums in the same function
- Add the registration call to the main `register_enums()` function

### 5. Verify
- Count enums in Rust vs C++ — must match
- Spot-check 5+ random values to confirm correctness
- Run `cargo check`
