---
name: check-compatibility
description: Verify that translated Rust code maintains compatibility with Lua scripts, OTClient protocol, and MySQL schema
user_invocable: true
---

# Check Compatibility

## Instructions

Run a comprehensive compatibility check on the translated Rust code:

### 1. Lua API Compatibility
For each Lua binding file in `src/lua/functions/`:
- Read the corresponding C++ file
- Compare method names — must be identical (case-sensitive)
- Compare parameter counts and types
- Compare return types
- Check that all registerEnum values match C++ numeric values
- Verify class inheritance matches (Player inherits Creature methods)

Report:
```
✅ Player.getHealth — matches
✅ Player.setHealth — matches
❌ Player.getMana — MISSING in Rust
⚠️ Player.getLevel — parameter type differs (i32 vs u32)
```

### 2. Protocol Compatibility
For protocol handlers:
- Check all opcodes are handled (compare with docs/protocol.md)
- Verify byte order (must be little-endian everywhere)
- Check string encoding (u16 length prefix)
- Verify XTEA implementation matches C++ output
- Check Adler32 checksum calculation
- Verify compression format (raw deflate, window -15)

### 3. Database Compatibility
For database queries:
- Check table names match schema.sql
- Check column names match
- Check data types are compatible (MySQL types → Rust types)
- Verify query parameter order

### 4. Config Compatibility
- Check all config.lua keys are read
- Verify default values match C++ defaults
- Check type conversions (Lua number → Rust i32/f64/etc.)

### 5. Data File Compatibility
- OTBM map format parsing matches C++
- XML config parsing (vocations.xml, items.xml, etc.)
- Lua data files load correctly

### 6. Generate Report
Output a summary with:
- Total items checked
- Passing checks (✅)
- Failing checks (❌)
- Warnings (⚠️)
- Action items for each failure
