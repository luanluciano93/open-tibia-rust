---
name: optimize-perf
description: Analyze and optimize Rust code for maximum server performance — allocations, parallelism, async patterns
user_invocable: true
---

# Optimize Performance

## Instructions

Analyze and optimize the Rust code for maximum OT server performance:

### 1. Allocation Analysis
- Search for unnecessary `clone()`, `to_string()`, `to_vec()` calls
- Find hot paths (game tick, Lua calls, network parsing) and minimize allocations
- Suggest `&str` instead of `String` where ownership isn't needed
- Identify candidates for arena allocation (per-tick temporaries)
- Check that `mimalloc` is set as global allocator

### 2. Parallelism Check
- Verify independent game systems use `rayon::join` or `rayon::par_iter`
- Systems that should be parallel: monster AI, item decay, projectiles, spatial queries
- Lua execution must remain single-threaded (LuaJIT constraint)
- Network I/O must use tokio async, not blocking threads

### 3. Async Patterns
- Verify database queries use `sqlx` async, not blocking
- Check that network reads/writes are fully async with tokio
- Look for accidental blocking in async contexts (`std::thread::sleep`, blocking mutex)
- Verify `tokio::spawn` is used for independent tasks

### 4. Data Structure Optimization
- `HashMap` hot lookups → consider `FxHashMap` (faster hash)
- Creature/Item iteration → check cache locality (Vec vs HashMap)
- Spectator queries → verify spatial indexing efficiency
- String comparisons → consider interning or pre-hashing

### 5. Network Optimization
- Verify compression is applied for messages >= 128 bytes
- Check for unnecessary buffer copies in protocol handling
- Verify output message pooling (avoid alloc per send)
- Consider batching multiple updates in single tick

### 6. Lua Optimization
- Minimize Lua ↔ Rust boundary crossings
- Cache frequently accessed values (don't call Lua for constants)
- Use `lua.scope()` for temporary userdata (avoids GC pressure)
- Check LuaJIT is enabled (not standard Lua)

### 7. Generate Report
```
🔴 Critical: [issue] — estimated impact: [high/medium/low]
🟡 Improvement: [suggestion] — estimated gain: [X%]
🟢 Good: [pattern already optimal]
```

Include before/after code snippets for each suggestion.
