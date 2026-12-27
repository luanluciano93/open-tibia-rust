---
name: translate-module
description: Translate a C++ module from Crystal Server to idiomatic Rust, following the project's architecture and conventions
user_invocable: true
---

# Translate C++ Module to Rust

## Instructions

When the user asks to translate a C++ module, follow this process:

### 1. Read the source
- The reference is Crystal Server (`../crystalserver/src/`); read `docs/CRYSTAL_PORT.md` for the current stage
- Read the C++ header (.hpp) and implementation (.cpp) files completely
- Read `docs/c2rust-mapping.md` to find the target Rust file path
- Read `docs/architecture.md` for the entity model (ID-based, not pointers)

### 2. Understand dependencies
- Identify what other modules this code depends on
- Check if those Rust modules already exist
- If dependencies don't exist yet, create minimal stubs/traits

### 3. Translate following these rules
- **Entity references**: Replace `shared_ptr<T>` / `T*` with ID types (`CreatureId`, `ItemId`, `TileId`)
- **Inheritance**: Replace C++ class hierarchy with Rust traits + composition
- **Enums**: Use Rust enums with `#[repr(u32)]` where values must match C++
- **Error handling**: Return `Result<T, E>` instead of returning -1/nullptr/false
- **Strings**: Use `String` / `&str`, not raw char pointers
- **Containers**: `std::vector` → `Vec`, `std::map` → `HashMap`, `std::unordered_map` → `HashMap`
- **Optional**: `std::optional` → `Option<T>`
- **Threading**: No `std::mutex` — use Rust ownership or `tokio::sync::Mutex` if async
- **Constants**: Keep exact same numeric values (protocol opcodes, enum values, etc.)

### 4. Keep compatibility
- Lua API must be identical (same method names, same parameters)
- Network protocol must produce identical bytes
- Database queries must be compatible with schema.sql
- Config keys must match config.lua

### 5. Write the Rust file
- Use the path from c2rust-mapping.md
- Add `mod` declaration to parent module
- Add doc comments for public items
- Run `cargo check` to verify compilation

### 6. Report
- List what was translated
- List any stubs created for missing dependencies
- List any behavioral differences or decisions made
