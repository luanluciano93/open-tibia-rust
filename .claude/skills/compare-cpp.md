---
name: compare-cpp
description: Compare a Rust implementation side-by-side with the original C++ to find missing logic, behavioral differences, or bugs
user_invocable: true
---

# Compare with C++ Original

## Instructions

When asked to compare a Rust file with its C++ original:

### 1. Identify the mapping
- Read `docs/c2rust-mapping.md` to find the C++ source file
- Read both the C++ and Rust files completely

### 2. Function-by-function comparison
For each function/method in the C++ file:
- Find the corresponding Rust function
- Compare logic step by step
- Flag any differences in:
  - Control flow (if/else branches, loops, early returns)
  - Numeric calculations (integer overflow, rounding, casts)
  - Error handling (what happens on failure)
  - Edge cases (null checks, empty collections, zero values)
  - Constants and magic numbers

### 3. Check for missing code
- List all C++ functions/methods
- Mark which ones exist in Rust
- Flag any that are completely missing

### 4. Check behavioral equivalence
- Same input should produce same output
- Side effects should match (database writes, network sends, Lua calls)
- Error conditions should produce same error behavior

### 5. Report format
```
## File: src/creatures/player/player.rs vs src/creatures/players/player.cpp

### ✅ Matching (N functions)
- getHealth: identical logic
- setHealth: identical logic

### ⚠️ Differences (N functions)
- getMana: C++ returns 0 on null player, Rust returns Error
  → Recommendation: return Ok(0) to match C++ behavior

### ❌ Missing (N functions)
- getStorageValue: not implemented
- setStorageValue: not implemented

### 🔍 Notes
- C++ uses int32_t for health, Rust uses i32 — compatible
- C++ getExperience returns uint64_t, Rust uses u64 — compatible
```
