//! Core type definitions and Position struct.
//!
//! Maps to C++ `src/utils/definitions.hpp` and `src/game/movement/position.hpp`.

use std::fmt;

// ── Entity ID types ──────────────────────────────────────────────────────────

/// Unique identifier for creatures (players, monsters, NPCs).
pub type CreatureId = u32;

// Each kind of creature counts in a range of its own.
pub const FIRST_PLAYER_ID: CreatureId = 0x1000_0000;
pub const FIRST_MONSTER_ID: CreatureId = 0x5000_0001;
pub const FIRST_NPC_ID: CreatureId = 0x8000_0000;

/// Unique identifier for items.
pub type ItemId = u32;

/// Unique identifier for tiles (derived from position).
pub type TileId = u64;

/// Item type ID (from items.xml / appearances).
pub type ItemTypeId = u16;

/// Monster type name.
pub type MonsterTypeName = String;

/// Account ID.
pub type AccountId = u32;

/// Guild ID.
pub type GuildId = u32;

/// House ID.
pub type HouseId = u32;

/// Town ID.
pub type TownId = u32;

// ── Position ─────────────────────────────────────────────────────────────────

/// 3D position in the game world.
///
/// Tibia uses a coordinate system where:
/// - `x` increases eastward
/// - `y` increases southward
/// - `z` is the floor level (0 = highest, 7 = ground, 15 = deepest)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Position {
    pub x: u16,
    pub y: u16,
    pub z: u8,
}

impl Position {
    pub const fn new(x: u16, y: u16, z: u8) -> Self {
        Self { x, y, z }
    }

    /// The window that a position of the client is in. Those of the hidden windows
    /// (`container_windows::hide_window`) have more bits, that a client cannot send.
    pub const fn window(self) -> Option<u8> {
        if self.x != 0xFFFF || self.y & 0x40 == 0 {
            return None;
        }
        Some((self.y & 0x0F | (self.y >> 8 & 0x0F) << 4) as u8)
    }

    /// A slot of a window.
    pub const fn in_window(cid: u8, slot: u8) -> Self {
        let cid = cid as u16;
        Self { x: 0xFFFF, y: 0x40 | cid & 0x0F | (cid >> 4) << 8, z: slot }
    }

    /// Chebyshev distance (max of dx, dy, dz).
    pub fn distance_to(&self, other: &Position) -> i32 {
        let dx = (self.x as i32 - other.x as i32).abs();
        let dy = (self.y as i32 - other.y as i32).abs();
        let dz = (self.z as i32 - other.z as i32).abs();
        dx.max(dy).max(dz)
    }

    /// Convert position to a unique tile ID for HashMap keys.
    pub fn to_tile_id(&self) -> TileId {
        (self.x as u64) | ((self.y as u64) << 16) | ((self.z as u64) << 32)
    }

    /// Check if two positions are on the same floor.
    pub fn same_floor(&self, other: &Position) -> bool {
        self.z == other.z
    }
}

impl fmt::Debug for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

// ── Direction ────────────────────────────────────────────────────────────────

/// Movement direction. Values match C++ DIRECTION_* constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Direction {
    North = 0,
    East = 1,
    South = 2,
    West = 3,
    SouthWest = 4,
    SouthEast = 5,
    NorthWest = 6,
    NorthEast = 7,
}

impl Direction {
    pub const ALL: [Self; 8] = [
        Self::North,
        Self::East,
        Self::South,
        Self::West,
        Self::SouthWest,
        Self::SouthEast,
        Self::NorthWest,
        Self::NorthEast,
    ];

    /// Bit threshold separating cardinal (0..=3) from diagonal (4..=7)
    /// directions. Mirrors the C++ `DIRECTION_DIAGONAL_MASK = 0x04` constant
    /// — variants 4-7 (SouthWest, SouthEast, NorthWest, NorthEast) all have
    /// bit 2 set, while cardinals 0-3 do not.
    pub const DIAGONAL_MASK: u8 = 0x04;

    /// Safely convert from a `u8` value. Returns `None` for invalid values
    /// (>= 8). Use this instead of `mem::transmute` to avoid undefined
    /// behaviour on out-of-range bytes received from Lua/clients.
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Direction::North),
            1 => Some(Direction::East),
            2 => Some(Direction::South),
            3 => Some(Direction::West),
            4 => Some(Direction::SouthWest),
            5 => Some(Direction::SouthEast),
            6 => Some(Direction::NorthWest),
            7 => Some(Direction::NorthEast),
            _ => None,
        }
    }

    /// Get the opposite direction.
    pub fn opposite(&self) -> Direction {
        match self {
            Direction::North => Direction::South,
            Direction::East => Direction::West,
            Direction::South => Direction::North,
            Direction::West => Direction::East,
            Direction::NorthEast => Direction::SouthWest,
            Direction::SouthEast => Direction::NorthWest,
            Direction::SouthWest => Direction::NorthEast,
            Direction::NorthWest => Direction::SouthEast,
        }
    }

    /// Check if this is a diagonal direction.
    ///
    /// Variants 4-7 (SouthWest, SouthEast, NorthWest, NorthEast) are
    /// diagonals — value bit 2 set per C++ `DIRECTION_DIAGONAL_MASK = 0x04`.
    pub fn is_diagonal(&self) -> bool {
        (*self as u8) >= Self::DIAGONAL_MASK
    }
}

/// Position + Direction arithmetic (from Legbone pattern).
impl std::ops::Add<Direction> for Position {
    type Output = Position;

    fn add(self, dir: Direction) -> Position {
        match dir {
            Direction::North => Position {
                x: self.x,
                y: self.y.wrapping_sub(1),
                z: self.z,
            },
            Direction::East => Position {
                x: self.x.wrapping_add(1),
                y: self.y,
                z: self.z,
            },
            Direction::South => Position {
                x: self.x,
                y: self.y.wrapping_add(1),
                z: self.z,
            },
            Direction::West => Position {
                x: self.x.wrapping_sub(1),
                y: self.y,
                z: self.z,
            },
            Direction::NorthEast => Position {
                x: self.x.wrapping_add(1),
                y: self.y.wrapping_sub(1),
                z: self.z,
            },
            Direction::SouthEast => Position {
                x: self.x.wrapping_add(1),
                y: self.y.wrapping_add(1),
                z: self.z,
            },
            Direction::SouthWest => Position {
                x: self.x.wrapping_sub(1),
                y: self.y.wrapping_add(1),
                z: self.z,
            },
            Direction::NorthWest => Position {
                x: self.x.wrapping_sub(1),
                y: self.y.wrapping_sub(1),
                z: self.z,
            },
        }
    }
}

// ── Outfit ───────────────────────────────────────────────────────────────────

/// Creature outfit (appearance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Outfit {
    pub look_type: u16,
    pub look_type_ex: u16,
    pub look_mount: u16,
    pub look_head: u8,
    pub look_body: u8,
    pub look_legs: u8,
    pub look_feet: u8,
    pub look_addons: u8,
    pub look_mount_head: u8,
    pub look_mount_body: u8,
    pub look_mount_legs: u8,
    pub look_mount_feet: u8,
}

// ── Light ────────────────────────────────────────────────────────────────────

/// Light info for creatures and items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightInfo {
    pub level: u8,
    pub color: u8,
}

impl Default for LightInfo {
    fn default() -> Self {
        Self { level: 0, color: 215 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_position_distance() {
        let a = Position::new(100, 100, 7);
        let b = Position::new(103, 102, 7);
        assert_eq!(a.distance_to(&b), 3);
    }

    #[test]
    fn test_position_direction_add() {
        let pos = Position::new(100, 100, 7);
        assert_eq!(pos + Direction::North, Position::new(100, 99, 7));
        assert_eq!(pos + Direction::East, Position::new(101, 100, 7));
        assert_eq!(pos + Direction::South, Position::new(100, 101, 7));
        assert_eq!(pos + Direction::West, Position::new(99, 100, 7));
        assert_eq!(pos + Direction::NorthEast, Position::new(101, 99, 7));
    }

    #[test]
    fn test_direction_opposite() {
        assert_eq!(Direction::North.opposite(), Direction::South);
        assert_eq!(Direction::NorthEast.opposite(), Direction::SouthWest);
    }

    #[test]
    fn test_position_tile_id_unique() {
        let a = Position::new(100, 200, 7);
        let b = Position::new(200, 100, 7);
        assert_ne!(a.to_tile_id(), b.to_tile_id());
    }

    #[test]
    fn position_distance_chebyshev_includes_z() {
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 101, 12);
        // dx=1, dy=1, dz=5 -> max = 5
        assert_eq!(a.distance_to(&b), 5);
    }

    #[test]
    fn position_distance_is_symmetric() {
        let a = Position::new(50, 75, 7);
        let b = Position::new(120, 200, 8);
        assert_eq!(a.distance_to(&b), b.distance_to(&a));
    }

    #[test]
    fn position_distance_zero_to_self() {
        let p = Position::new(100, 100, 7);
        assert_eq!(p.distance_to(&p), 0);
    }

    #[test]
    fn position_same_floor() {
        let a = Position::new(100, 100, 7);
        let b = Position::new(200, 200, 7);
        let c = Position::new(100, 100, 8);
        assert!(a.same_floor(&b));
        assert!(!a.same_floor(&c));
    }

    #[test]
    fn position_default_is_origin() {
        let p = Position::default();
        assert_eq!(p.x, 0);
        assert_eq!(p.y, 0);
        assert_eq!(p.z, 0);
    }

    #[test]
    fn position_display_and_debug_format() {
        let p = Position::new(100, 200, 7);
        assert_eq!(format!("{}", p), "(100, 200, 7)");
        assert_eq!(format!("{:?}", p), "(100, 200, 7)");
    }

    #[test]
    fn position_const_new_compiles() {
        const P: Position = Position::new(1, 2, 3);
        assert_eq!(P.x, 1);
        assert_eq!(P.y, 2);
        assert_eq!(P.z, 3);
    }

    #[test]
    fn position_to_tile_id_packing() {
        let p = Position::new(0xCAFE, 0xBEEF, 0x42);
        let id = p.to_tile_id();
        assert_eq!(id & 0xFFFF, 0xCAFE);
        assert_eq!((id >> 16) & 0xFFFF, 0xBEEF);
        assert_eq!((id >> 32) & 0xFF, 0x42);
    }

    #[test]
    fn direction_from_u8_round_trip_all_variants() {
        let variants = [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
            Direction::SouthWest,
            Direction::SouthEast,
            Direction::NorthWest,
            Direction::NorthEast,
        ];
        for v in variants.iter().copied() {
            let byte = v as u8;
            assert_eq!(Direction::from_u8(byte), Some(v));
        }
    }

    #[test]
    fn direction_from_u8_invalid_returns_none() {
        assert_eq!(Direction::from_u8(8), None);
        assert_eq!(Direction::from_u8(100), None);
        assert_eq!(Direction::from_u8(255), None);
    }

    #[test]
    fn direction_repr_match_cpp_constants() {
        assert_eq!(Direction::North as u8, 0);
        assert_eq!(Direction::East as u8, 1);
        assert_eq!(Direction::South as u8, 2);
        assert_eq!(Direction::West as u8, 3);
        assert_eq!(Direction::SouthWest as u8, 4);
        assert_eq!(Direction::SouthEast as u8, 5);
        assert_eq!(Direction::NorthWest as u8, 6);
        assert_eq!(Direction::NorthEast as u8, 7);
    }

    #[test]
    fn direction_opposite_is_involution() {
        let dirs = [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
            Direction::SouthWest,
            Direction::SouthEast,
            Direction::NorthWest,
            Direction::NorthEast,
        ];
        for d in dirs.iter().copied() {
            assert_eq!(d.opposite().opposite(), d);
        }
    }

    #[test]
    fn direction_is_diagonal() {
        assert!(!Direction::North.is_diagonal());
        assert!(!Direction::East.is_diagonal());
        assert!(!Direction::South.is_diagonal());
        assert!(!Direction::West.is_diagonal());
        assert!(Direction::SouthWest.is_diagonal());
        assert!(Direction::SouthEast.is_diagonal());
        assert!(Direction::NorthWest.is_diagonal());
        assert!(Direction::NorthEast.is_diagonal());
    }

    #[test]
    fn position_add_all_directions() {
        let p = Position::new(100, 100, 7);
        assert_eq!(p + Direction::North, Position::new(100, 99, 7));
        assert_eq!(p + Direction::East, Position::new(101, 100, 7));
        assert_eq!(p + Direction::South, Position::new(100, 101, 7));
        assert_eq!(p + Direction::West, Position::new(99, 100, 7));
        assert_eq!(p + Direction::NorthEast, Position::new(101, 99, 7));
        assert_eq!(p + Direction::NorthWest, Position::new(99, 99, 7));
        assert_eq!(p + Direction::SouthEast, Position::new(101, 101, 7));
        assert_eq!(p + Direction::SouthWest, Position::new(99, 101, 7));
    }

    #[test]
    fn position_add_wraps_at_zero() {
        // Verifica wrapping_sub no overflow de u16
        let p = Position::new(0, 0, 0);
        let n = p + Direction::North;
        let w = p + Direction::West;
        assert_eq!(n.y, u16::MAX);
        assert_eq!(w.x, u16::MAX);
    }

    #[test]
    fn outfit_default_is_zero() {
        let o = Outfit::default();
        assert_eq!(o.look_type, 0);
        assert_eq!(o.look_mount, 0);
        assert_eq!(o.look_addons, 0);
    }

    #[test]
    fn who_gives_no_light_has_the_white_one() {
        let l = LightInfo::default();
        assert_eq!((l.level, l.color), (0, 215));
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 45 — Fase 9o: Position arithmetic + invariants (32 tests)
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn position_add_diagonal_wraps_correctly() {
        // SE em (0,0) -> wrapping_sub no x e y
        let p = Position::new(0, 0, 0);
        let nw = p + Direction::NorthWest;
        assert_eq!(nw.x, u16::MAX);
        assert_eq!(nw.y, u16::MAX);
    }

    #[test]
    fn position_add_at_max_x_wraps_east() {
        let p = Position::new(u16::MAX, 100, 7);
        let e = p + Direction::East;
        assert_eq!(e.x, 0);
        assert_eq!(e.y, 100);
    }

    #[test]
    fn position_add_preserves_z() {
        for z in [0u8, 7, 15, u8::MAX] {
            let p = Position::new(100, 100, z);
            for d in [Direction::North, Direction::East, Direction::South, Direction::West,
                      Direction::NorthEast, Direction::SouthEast, Direction::NorthWest, Direction::SouthWest] {
                assert_eq!((p + d).z, z, "dir {:?} preserves z={}", d, z);
            }
        }
    }

    #[test]
    fn position_distance_max_x_dominates() {
        let a = Position::new(0, 0, 0);
        let b = Position::new(1000, 5, 1);
        assert_eq!(a.distance_to(&b), 1000);
    }

    #[test]
    fn position_distance_max_y_dominates() {
        let a = Position::new(0, 0, 0);
        let b = Position::new(5, 1000, 1);
        assert_eq!(a.distance_to(&b), 1000);
    }

    #[test]
    fn position_distance_max_z_dominates() {
        let a = Position::new(0, 0, 0);
        let b = Position::new(5, 5, 100);
        assert_eq!(a.distance_to(&b), 100);
    }

    #[test]
    fn position_eq_partial_eq_traits() {
        let a = Position::new(1, 2, 3);
        let b = Position::new(1, 2, 3);
        let c = Position::new(1, 2, 4);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn position_hash_works_with_hashmap() {
        use std::collections::HashMap;
        let mut m: HashMap<Position, i32> = HashMap::new();
        m.insert(Position::new(1, 2, 3), 42);
        m.insert(Position::new(4, 5, 6), 99);
        assert_eq!(m.get(&Position::new(1, 2, 3)), Some(&42));
        assert_eq!(m.get(&Position::new(4, 5, 6)), Some(&99));
        assert_eq!(m.get(&Position::new(0, 0, 0)), None);
    }

    #[test]
    fn position_copy_trait_enables_value_pass() {
        let a = Position::new(1, 2, 3);
        let b = a; // Copy
        assert_eq!(a, b);
        // a still usable
        assert_eq!(a.x, 1);
    }

    #[test]
    fn position_clone_returns_equal_value() {
        let a = Position::new(100, 200, 7);
        let b = a.clone();
        assert_eq!(a, b);
    }

    #[test]
    fn position_to_tile_id_is_consistent() {
        let p = Position::new(123, 456, 7);
        assert_eq!(p.to_tile_id(), p.to_tile_id());
    }

    #[test]
    fn position_to_tile_id_zero_position() {
        let p = Position::new(0, 0, 0);
        assert_eq!(p.to_tile_id(), 0);
    }

    #[test]
    fn position_to_tile_id_max_values() {
        let p = Position::new(u16::MAX, u16::MAX, u8::MAX);
        let expected = (u16::MAX as u64) | ((u16::MAX as u64) << 16) | ((u8::MAX as u64) << 32);
        assert_eq!(p.to_tile_id(), expected);
    }

    #[test]
    fn position_distance_to_self_is_zero_anywhere() {
        for &(x, y, z) in &[(0u16, 0u16, 0u8), (100, 200, 7), (u16::MAX, u16::MAX, u8::MAX)] {
            let p = Position::new(x, y, z);
            assert_eq!(p.distance_to(&p), 0);
        }
    }

    #[test]
    fn position_same_floor_only_z_matters() {
        let a = Position::new(0, 0, 7);
        let b = Position::new(u16::MAX, u16::MAX, 7);
        assert!(a.same_floor(&b));
    }

    #[test]
    fn direction_north_then_south_returns_to_origin() {
        let p = Position::new(50, 50, 7);
        let p2 = p + Direction::North + Direction::South;
        assert_eq!(p, p2);
    }

    #[test]
    fn direction_east_then_west_returns_to_origin() {
        let p = Position::new(50, 50, 7);
        let p2 = p + Direction::East + Direction::West;
        assert_eq!(p, p2);
    }

    #[test]
    fn direction_diagonal_pairs_return_to_origin() {
        let p = Position::new(50, 50, 7);
        for (d1, d2) in [
            (Direction::NorthEast, Direction::SouthWest),
            (Direction::NorthWest, Direction::SouthEast),
        ] {
            assert_eq!((p + d1) + d2, p);
        }
    }

    #[test]
    fn outfit_clone_preserves_all_fields() {
        let o = Outfit {
            look_type: 100,
            look_type_ex: 200,
            look_mount: 50,
            look_head: 1,
            look_body: 2,
            look_legs: 3,
            look_feet: 4,
            look_addons: 7,
            look_mount_head: 5,
            look_mount_body: 6,
            look_mount_legs: 7,
            look_mount_feet: 8,
        };
        let c = o.clone();
        assert_eq!(c, o);
    }

    #[test]
    fn outfit_partial_eq_diff_field() {
        let mut o = Outfit::default();
        let mut p = Outfit::default();
        assert_eq!(o, p);
        p.look_type = 1;
        assert_ne!(o, p);
        o.look_type = 1;
        assert_eq!(o, p);
    }

    #[test]
    fn light_info_clone_partial_eq() {
        let a = LightInfo { level: 7, color: 200 };
        let b = a;
        assert_eq!(a, b);
        let c = LightInfo { level: 8, color: 200 };
        assert_ne!(a, c);
    }

    #[test]
    fn position_default_implements_default() {
        let p: Position = Default::default();
        assert_eq!(p.x, 0);
    }

    #[test]
    fn outfit_default_implements_default() {
        let o: Outfit = Default::default();
        assert_eq!(o.look_mount_head, 0);
    }

    #[test]
    fn light_info_default_implements_default() {
        let l: LightInfo = Default::default();
        assert_eq!(l.level, 0);
    }

    #[test]
    fn direction_clone_copy() {
        let d = Direction::North;
        let e = d;
        assert_eq!(d, e);
    }

    #[test]
    fn direction_hash_works_in_hashmap() {
        use std::collections::HashMap;
        let mut m: HashMap<Direction, &'static str> = HashMap::new();
        m.insert(Direction::North, "N");
        m.insert(Direction::South, "S");
        assert_eq!(m.get(&Direction::North), Some(&"N"));
        assert_eq!(m.get(&Direction::West), None);
    }

    #[test]
    fn position_distance_negative_diff_uses_abs() {
        // dx pode ser negativo internamente (i32 cast)
        let a = Position::new(200, 200, 7);
        let b = Position::new(100, 100, 7);
        assert_eq!(a.distance_to(&b), 100);
        assert_eq!(b.distance_to(&a), 100);
    }

    #[test]
    fn position_to_tile_id_no_collision_for_different_z() {
        let a = Position::new(100, 100, 0);
        let b = Position::new(100, 100, 1);
        assert_ne!(a.to_tile_id(), b.to_tile_id());
    }

    #[test]
    fn position_to_tile_id_no_collision_for_swapped_xy() {
        let a = Position::new(50, 100, 0);
        let b = Position::new(100, 50, 0);
        assert_ne!(a.to_tile_id(), b.to_tile_id());
    }

    /// Property test: para (x, y, z) arbitrarios o `to_tile_id` decoder
    /// recupera os componentes originais.
    #[test]
    fn position_property_tile_id_round_trip_decodable() {
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xCAFEDEAD);
        for _ in 0..256 {
            let x: u16 = rng.gen();
            let y: u16 = rng.gen();
            let z: u8 = rng.gen();
            let p = Position::new(x, y, z);
            let id = p.to_tile_id();
            assert_eq!(id & 0xFFFF, x as u64);
            assert_eq!((id >> 16) & 0xFFFF, y as u64);
            assert_eq!((id >> 32) & 0xFF, z as u64);
        }
    }

    /// Property test: distancia e' simetrica.
    #[test]
    fn position_property_distance_symmetric() {
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xFEED);
        for _ in 0..256 {
            let a = Position::new(rng.gen(), rng.gen(), rng.gen());
            let b = Position::new(rng.gen(), rng.gen(), rng.gen());
            assert_eq!(a.distance_to(&b), b.distance_to(&a));
        }
    }

    /// Property test: opposite e' involucao para todas direcoes.
    #[test]
    fn direction_property_all_directions_opposite_involution() {
        for d in [
            Direction::North, Direction::East, Direction::South, Direction::West,
            Direction::NorthEast, Direction::SouthEast, Direction::NorthWest, Direction::SouthWest,
        ] {
            assert_eq!(d.opposite().opposite(), d);
        }
    }

    /// Property test: distancia satisfaz desigualdade triangular.
    #[test]
    fn position_property_distance_triangle_inequality() {
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0x12345);
        for _ in 0..256 {
            let a = Position::new(rng.gen_range(0..1000), rng.gen_range(0..1000), rng.gen_range(0..16));
            let b = Position::new(rng.gen_range(0..1000), rng.gen_range(0..1000), rng.gen_range(0..16));
            let c = Position::new(rng.gen_range(0..1000), rng.gen_range(0..1000), rng.gen_range(0..16));
            // Chebyshev d(a,c) <= d(a,b) + d(b,c)
            assert!(a.distance_to(&c) <= a.distance_to(&b) + b.distance_to(&c));
        }
    }

    /// Property test: distancia >= 0 sempre.
    #[test]
    fn position_property_distance_non_negative() {
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xABCD);
        for _ in 0..256 {
            let a = Position::new(rng.gen(), rng.gen(), rng.gen());
            let b = Position::new(rng.gen(), rng.gen(), rng.gen());
            assert!(a.distance_to(&b) >= 0);
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9u — re-add post-revert: round-trips, identities, u16::MAX edges
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn position_add_at_max_y_wraps_south() {
        let p = Position::new(100, u16::MAX, 7);
        let s = p + Direction::South;
        assert_eq!(s.x, 100);
        assert_eq!(s.y, 0);
    }

    #[test]
    fn position_add_at_zero_x_wraps_west() {
        let p = Position::new(0, 100, 7);
        let w = p + Direction::West;
        assert_eq!(w.x, u16::MAX);
        assert_eq!(w.y, 100);
    }

    #[test]
    fn position_add_at_zero_y_wraps_north() {
        let p = Position::new(50, 0, 0);
        let n = p + Direction::North;
        assert_eq!(n.x, 50);
        assert_eq!(n.y, u16::MAX);
    }

    #[test]
    fn position_add_at_max_x_wraps_north_east() {
        let p = Position::new(u16::MAX, 100, 0);
        let ne = p + Direction::NorthEast;
        assert_eq!(ne.x, 0);
        assert_eq!(ne.y, 99);
    }

    #[test]
    fn position_add_at_max_xy_wraps_south_east() {
        let p = Position::new(u16::MAX, u16::MAX, 0);
        let se = p + Direction::SouthEast;
        assert_eq!(se.x, 0);
        assert_eq!(se.y, 0);
    }

    #[test]
    fn direction_round_trip_all_directions_reverse_returns_origin() {
        // For every direction, going there and back returns to origin.
        let p = Position::new(100, 200, 7);
        for d in [
            Direction::North, Direction::East, Direction::South, Direction::West,
            Direction::NorthEast, Direction::NorthWest, Direction::SouthEast, Direction::SouthWest,
        ] {
            let q = p + d;
            let back = q + d.opposite();
            assert_eq!(p, back, "{:?} + opposite did not return origin", d);
        }
    }

    #[test]
    fn direction_three_step_loop_returns_to_origin() {
        // North + East + SouthWest = origin (1,-1) + (1,0) + (-1,1) = (1,0)... actually
        // Verify: north (0,-1) + east (+1,0) = (+1,-1), then sw (-1,+1) → (0,0). Yes!
        let p = Position::new(100, 100, 7);
        let p2 = p + Direction::North + Direction::East + Direction::SouthWest;
        assert_eq!(p, p2);
    }

    #[test]
    fn direction_all_8_step_loop_returns_to_origin() {
        // Take all 4 cardinal directions in sequence — net zero.
        let p = Position::new(50, 50, 7);
        let p2 = p + Direction::North + Direction::South + Direction::East + Direction::West;
        assert_eq!(p, p2);
    }

    #[test]
    fn position_distance_chebyshev_at_u16_boundary() {
        // Ensure distance_to handles diff > i16::MAX without overflow (uses i32).
        let a = Position::new(0, 0, 0);
        let b = Position::new(u16::MAX, 0, 0);
        assert_eq!(a.distance_to(&b), u16::MAX as i32);
    }

    #[test]
    fn position_distance_chebyshev_at_full_corner() {
        let a = Position::new(0, 0, 0);
        let b = Position::new(u16::MAX, u16::MAX, u8::MAX);
        // max(65535, 65535, 255) = 65535
        assert_eq!(a.distance_to(&b), u16::MAX as i32);
    }

    #[test]
    fn position_to_tile_id_no_collision_swap_z_with_x_low_byte() {
        // Different (x,y,z) tuples must produce different tile_ids.
        let a = Position::new(0x1234, 0, 0x56);
        let b = Position::new(0x5634, 0, 0x12);
        assert_ne!(a.to_tile_id(), b.to_tile_id());
    }

    #[test]
    fn direction_opposite_is_self_inverse_for_diagonals() {
        // Diagonal opposites pair correctly.
        assert_eq!(Direction::NorthEast.opposite(), Direction::SouthWest);
        assert_eq!(Direction::NorthWest.opposite(), Direction::SouthEast);
        assert_eq!(Direction::SouthEast.opposite(), Direction::NorthWest);
        assert_eq!(Direction::SouthWest.opposite(), Direction::NorthEast);
    }

    #[test]
    fn outfit_struct_size_is_reasonable() {
        // 3 * u16 (6) + 9 * u8 (9) = 15 bytes; allow padding up to 16.
        let sz = std::mem::size_of::<Outfit>();
        assert!(sz <= 24, "Outfit too large: {} bytes", sz);
    }

    #[test]
    fn position_struct_size_is_compact() {
        // 2 * u16 (4) + u8 (1) = 5; allow padding to 8.
        let sz = std::mem::size_of::<Position>();
        assert!(sz <= 8, "Position too large: {} bytes", sz);
    }

    #[test]
    fn light_info_size_exactly_two_bytes() {
        assert_eq!(std::mem::size_of::<LightInfo>(), 2);
    }

    #[test]
    fn direction_size_one_byte() {
        // repr(u8) should make it 1 byte.
        assert_eq!(std::mem::size_of::<Direction>(), 1);
    }

    #[test]
    fn position_property_chebyshev_at_least_per_axis_diff() {
        // Chebyshev distance >= each axis diff.
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xBEEF);
        for _ in 0..256 {
            let a = Position::new(rng.gen(), rng.gen(), rng.gen());
            let b = Position::new(rng.gen(), rng.gen(), rng.gen());
            let d = a.distance_to(&b);
            let dx = (a.x as i32 - b.x as i32).abs();
            let dy = (a.y as i32 - b.y as i32).abs();
            let dz = (a.z as i32 - b.z as i32).abs();
            assert!(d >= dx);
            assert!(d >= dy);
            assert!(d >= dz);
        }
    }

    #[test]
    fn position_add_property_distance_one_for_cardinal() {
        // For all cardinal directions: distance(p, p+d) == 1 (away from u16 boundaries).
        let p = Position::new(1000, 1000, 7);
        for d in [Direction::North, Direction::East, Direction::South, Direction::West] {
            assert_eq!(p.distance_to(&(p + d)), 1, "dir {:?}", d);
        }
    }

    #[test]
    fn position_add_property_distance_one_for_diagonal_chebyshev() {
        // Chebyshev of diagonal is 1 (max(1, 1) = 1).
        let p = Position::new(1000, 1000, 7);
        for d in [Direction::NorthEast, Direction::NorthWest, Direction::SouthEast, Direction::SouthWest] {
            assert_eq!(p.distance_to(&(p + d)), 1, "dir {:?}", d);
        }
    }

    #[test]
    fn outfit_partial_eq_field_by_field_sweep() {
        // Toggle each field and confirm inequality reported per field.
        let base = Outfit::default();
        let fields: [Outfit; 12] = [
            Outfit { look_type: 1, ..Outfit::default() },
            Outfit { look_type_ex: 1, ..Outfit::default() },
            Outfit { look_mount: 1, ..Outfit::default() },
            Outfit { look_head: 1, ..Outfit::default() },
            Outfit { look_body: 1, ..Outfit::default() },
            Outfit { look_legs: 1, ..Outfit::default() },
            Outfit { look_feet: 1, ..Outfit::default() },
            Outfit { look_addons: 1, ..Outfit::default() },
            Outfit { look_mount_head: 1, ..Outfit::default() },
            Outfit { look_mount_body: 1, ..Outfit::default() },
            Outfit { look_mount_legs: 1, ..Outfit::default() },
            Outfit { look_mount_feet: 1, ..Outfit::default() },
        ];
        for f in fields.iter() {
            assert_ne!(*f, base, "field-flip outfit equals base — field not in PartialEq?");
        }
    }

    #[test]
    fn type_aliases_are_correct_size() {
        // Type aliases compile + correct size.
        assert_eq!(std::mem::size_of::<CreatureId>(), 4);
        assert_eq!(std::mem::size_of::<ItemId>(), 4);
        assert_eq!(std::mem::size_of::<TileId>(), 8);
        assert_eq!(std::mem::size_of::<ItemTypeId>(), 2);
        assert_eq!(std::mem::size_of::<AccountId>(), 4);
        assert_eq!(std::mem::size_of::<GuildId>(), 4);
        assert_eq!(std::mem::size_of::<HouseId>(), 4);
        assert_eq!(std::mem::size_of::<TownId>(), 4);
    }

    #[test]
    fn position_to_tile_id_low_byte_isolation() {
        // Setting only z should not affect lower 32 bits.
        let p1 = Position::new(0, 0, 1);
        let p2 = Position::new(0, 0, 2);
        assert_eq!(p1.to_tile_id() & 0xFFFFFFFF, 0);
        assert_eq!(p2.to_tile_id() & 0xFFFFFFFF, 0);
        assert_ne!(p1.to_tile_id(), p2.to_tile_id());
    }

    #[test]
    fn direction_is_diagonal_matrix_is_consistent() {
        // is_diagonal returns true iff direction is one of the 4 diagonals.
        let table = [
            (Direction::North, false),
            (Direction::East, false),
            (Direction::South, false),
            (Direction::West, false),
            (Direction::SouthWest, true),
            (Direction::SouthEast, true),
            (Direction::NorthWest, true),
            (Direction::NorthEast, true),
        ];
        for (d, expected) in table {
            assert_eq!(d.is_diagonal(), expected, "{:?}", d);
        }
    }

    #[test]
    fn position_default_eq_zero_position() {
        assert_eq!(Position::default(), Position::new(0, 0, 0));
    }

    #[test]
    fn light_info_partial_eq_swap_fields() {
        // (level=1, color=2) != (level=2, color=1) — fields are distinct.
        let a = LightInfo { level: 1, color: 2 };
        let b = LightInfo { level: 2, color: 1 };
        assert_ne!(a, b);
    }

    #[test]
    fn direction_diagonal_mask_const_is_4() {
        // Mirrors C++ DIRECTION_DIAGONAL_MASK = 0x04.
        assert_eq!(Direction::DIAGONAL_MASK, 0x04);
    }

    #[test]
    fn direction_diagonal_mask_separates_cardinals_from_diagonals() {
        // Cardinal variants are below the mask...
        assert!((Direction::North as u8) < Direction::DIAGONAL_MASK);
        assert!((Direction::East as u8) < Direction::DIAGONAL_MASK);
        assert!((Direction::South as u8) < Direction::DIAGONAL_MASK);
        assert!((Direction::West as u8) < Direction::DIAGONAL_MASK);
        // ...and diagonals are at or above it.
        assert!((Direction::SouthWest as u8) >= Direction::DIAGONAL_MASK);
        assert!((Direction::SouthEast as u8) >= Direction::DIAGONAL_MASK);
        assert!((Direction::NorthWest as u8) >= Direction::DIAGONAL_MASK);
        assert!((Direction::NorthEast as u8) >= Direction::DIAGONAL_MASK);
    }

    #[test]
    fn position_to_tile_id_no_collision_at_boundary_cases() {
        // Boundary collision audit (sessao 62b): different (x, y, z) tuples
        // must always produce different tile IDs. Verifies that z-shift by 32
        // bits cannot leak into x:u16 (bits 0..=15) or y:u16 (bits 16..=31).
        let cases = [
            (Position::new(0, 0, 0), Position::new(0, 0, 1)),
            (Position::new(0xFFFF, 0xFFFF, 0), Position::new(0, 0, 1)),
            (Position::new(0xFFFF, 0xFFFF, 0xFE), Position::new(0xFFFF, 0xFFFF, 0xFF)),
            (Position::new(0xFFFF, 0, 0), Position::new(0, 1, 0)),
            (Position::new(0, 0xFFFF, 0), Position::new(0, 0, 1)),
            (Position::new(1, 0, 0), Position::new(0, 0, 0)),
            (Position::new(0, 1, 0), Position::new(0, 0, 0)),
            (Position::new(0, 0, 1), Position::new(0, 0, 0)),
        ];
        for (a, b) in cases {
            assert_ne!(
                a.to_tile_id(),
                b.to_tile_id(),
                "tile_id collision: {:?} vs {:?}",
                a,
                b
            );
        }
    }
}
