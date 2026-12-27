---
name: test-module
description: Create comprehensive unit and integration tests for a Rust module, covering edge cases from C++ behavior
user_invocable: true
---

# Test Module

## Instructions

When creating tests for a Rust module:

### 1. Identify test scenarios from C++ behavior
- Read the C++ implementation to understand edge cases
- Read existing C++ tests in `tests/` if they exist for this module
- Identify boundary conditions, error paths, and invariants

### 2. Unit test pattern
```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic_functionality() {
        // Arrange
        let mut entity = Entity::new_test();

        // Act
        entity.set_health(100);

        // Assert
        assert_eq!(entity.health(), 100);
    }

    #[test]
    fn test_edge_case_zero() {
        let mut entity = Entity::new_test();
        entity.set_health(0);
        assert_eq!(entity.health(), 0);
        assert!(entity.is_dead());
    }

    #[test]
    fn test_edge_case_overflow() {
        let mut entity = Entity::new_test();
        entity.set_health(i32::MAX);
        assert_eq!(entity.health(), i32::MAX);
    }
}
```

### 3. Lua binding tests
```rust
#[test]
fn test_lua_player_get_health() {
    let lua = create_test_lua_env();
    let result: i32 = lua.load(r#"
        local p = Player("TestPlayer")
        return p:getHealth()
    "#).eval().unwrap();
    assert_eq!(result, 100);
}
```

### 4. Protocol tests
```rust
#[test]
fn test_xtea_round_trip() {
    let key = [0x12345678, 0x9ABCDEF0, 0x11111111, 0x22222222];
    let original = b"Hello World!XXXX"; // 16 bytes (2 blocks)
    let mut data = original.to_vec();
    xtea_encrypt(&mut data, &key);
    assert_ne!(&data, original);
    xtea_decrypt(&mut data, &key);
    assert_eq!(&data, original);
}
```

### 5. Test categories to cover
- **Happy path**: Normal usage
- **Edge cases**: Zero, empty, max values
- **Error conditions**: Invalid input, missing entities
- **Compatibility**: Same behavior as C++ for identical input
- **Concurrency**: If the module is accessed from multiple contexts

### 6. Run tests
```bash
cargo test --lib module_name
```

Report test results and coverage gaps.
