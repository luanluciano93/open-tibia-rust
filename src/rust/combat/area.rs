//! Tiles a cast reaches (C++ `AreaCombat`, `creatures/combat/combat.cpp`).

use crate::utils::definitions::Position;
use crate::world::map::Map;

/// Offset from the aimed tile.
type Offset = (i32, i32);

/// Distance of each tile to the centre in the round areas; 0 is out of reach.
const CIRCLE: [[u8; 13]; 13] = [
    [0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 8, 8, 7, 8, 8, 0, 0, 0, 0],
    [0, 0, 0, 8, 7, 6, 6, 6, 7, 8, 0, 0, 0],
    [0, 0, 8, 7, 6, 5, 5, 5, 6, 7, 8, 0, 0],
    [0, 8, 7, 6, 5, 4, 4, 4, 5, 6, 7, 8, 0],
    [0, 8, 6, 5, 4, 3, 2, 3, 4, 5, 6, 8, 0],
    [8, 7, 6, 5, 4, 2, 1, 2, 4, 5, 6, 7, 8],
    [0, 8, 6, 5, 4, 3, 2, 3, 4, 5, 6, 8, 0],
    [0, 8, 7, 6, 5, 4, 4, 4, 5, 6, 7, 8, 0],
    [0, 0, 8, 7, 6, 5, 5, 5, 6, 7, 8, 0, 0],
    [0, 0, 0, 8, 7, 6, 6, 6, 7, 8, 0, 0, 0],
    [0, 0, 0, 0, 8, 8, 7, 8, 8, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0],
];

/// Shape of a cast. Drawn facing north and, optionally, facing northwest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CombatArea {
    north: Vec<Offset>,
    northwest: Option<Vec<Offset>>,
}

/// Cells of a matrix: 1 hits, 2 is the centre, 3 is the centre and hits.
fn offsets(rows: &[Vec<u8>]) -> Vec<Offset> {
    let cells = || {
        rows.iter()
            .enumerate()
            .flat_map(|(y, row)| row.iter().enumerate().map(move |(x, &cell)| (x, y, cell)))
    };
    let (center_x, center_y) = cells()
        .filter(|&(_, _, cell)| cell == 2 || cell == 3)
        .last()
        .map_or((0, 0), |(x, y, _)| (x as i32, y as i32));
    cells()
        .filter(|&(_, _, cell)| cell == 1 || cell == 3)
        .map(|(x, y, _)| (x as i32 - center_x, y as i32 - center_y))
        .collect()
}

impl CombatArea {
    /// `diagonal` is the shape towards the northwest (`setupExtArea`).
    pub fn from_rows(rows: &[Vec<u8>], diagonal: Option<&[Vec<u8>]>) -> Self {
        Self { north: offsets(rows), northwest: diagonal.map(offsets) }
    }

    /// Straight line of `length` tiles. With a `spread` it is widest at the far
    /// end and narrows every `spread` tiles.
    pub fn beam(length: i32, spread: i32) -> Self {
        let length = length.max(1);
        let half = |row: i32| if spread > 0 { (length / spread - row / spread).max(0) } else { 0 };
        let north = (0..length)
            .flat_map(|row| (-half(row)..=half(row)).map(move |x| (x, row + 1 - length)))
            .collect();
        Self { north, northwest: None }
    }

    pub fn circle(radius: i32) -> Self {
        let rows: Vec<Vec<u8>> = CIRCLE
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&cell| match cell {
                        1 => 3,
                        0 => 0,
                        cell => u8::from(i32::from(cell) <= radius),
                    })
                    .collect()
            })
            .collect();
        Self::from_rows(&rows, None)
    }

    /// Offsets for a cast from `center` aimed at `target`, row by row.
    fn towards(&self, center: Position, target: Position) -> Vec<Offset> {
        let dx = i32::from(target.x) - i32::from(center.x);
        let dy = i32::from(target.y) - i32::from(center.y);
        let mut offsets: Vec<Offset> = match &self.northwest {
            Some(diagonal) if dx != 0 && dy != 0 => {
                diagonal.iter().map(|&(x, y)| (-x * dx.signum(), -y * dy.signum())).collect()
            }
            _ => self
                .north
                .iter()
                .map(|&(x, y)| match (dx.signum(), dy.signum()) {
                    (-1, _) => (y, -x),
                    (1, _) => (-y, x),
                    (_, -1) => (x, y),
                    _ => (-x, -y),
                })
                .collect(),
        };
        offsets.sort_unstable_by_key(|&(x, y)| (y, x));
        offsets
    }

    /// Tiles the cast reaches: in sight of the tile just before the aimed one
    /// and not a hole or a stair.
    pub fn tiles(&self, map: &Map, center: Position, target: Position) -> Vec<Position> {
        let before = step_towards(target, center);
        self.towards(center, target)
            .into_iter()
            .filter_map(|(x, y)| {
                Some(Position::new(
                    u16::try_from(i32::from(target.x) + x).ok()?,
                    u16::try_from(i32::from(target.y) + y).ok()?,
                    target.z,
                ))
            })
            .filter(|tile| !map.get_tile(tile).is_some_and(|tile| tile.has_floor_change()))
            .filter(|&tile| map.is_sight_clear(before, tile))
            .collect()
    }
}

/// Neighbour of `from` in the direction of `to` (C++ `getDirectionTo`): a
/// diagonal only when both axes differ by the same amount.
fn step_towards(from: Position, to: Position) -> Position {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    let x = if dx.abs() >= dy.abs() { dx.signum() } else { 0 };
    let y = if dy.abs() >= dx.abs() { dy.signum() } else { 0 };
    Position::new(
        from.x.saturating_add_signed(x as i16),
        from.y.saturating_add_signed(y as i16),
        from.z,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Position = Position { x: 100, y: 100, z: 7 };

    fn aimed(area: &CombatArea, dx: i32, dy: i32) -> Vec<Offset> {
        let target =
            Position::new((100 + dx) as u16, (100 + dy) as u16, 7);
        area.towards(AT, target)
    }

    #[test]
    fn a_beam_follows_the_direction() {
        let beam = CombatArea::beam(3, 0);
        assert_eq!(aimed(&beam, 0, -1), [(0, -2), (0, -1), (0, 0)]);
        assert_eq!(aimed(&beam, 1, 0), [(0, 0), (1, 0), (2, 0)]);
        assert_eq!(aimed(&beam, 0, 1), [(0, 0), (0, 1), (0, 2)]);
        assert_eq!(aimed(&beam, -1, 0), [(-2, 0), (-1, 0), (0, 0)]);
    }

    #[test]
    fn a_spreading_beam_widens_with_the_distance() {
        let widths = |length: i32, spread| {
            let cells = aimed(&CombatArea::beam(length, spread), 0, -1);
            let width = |row: i32| cells.iter().filter(|cell| cell.1 == -row).count();
            (0..length).map(width).collect::<Vec<_>>()
        };
        assert_eq!(widths(8, 3), [1, 1, 3, 3, 3, 5, 5, 5]);
        assert_eq!(widths(6, 3), [3, 3, 3, 5, 5, 5]);
    }

    #[test]
    fn circles_grow_with_the_radius() {
        let count = |radius| CombatArea::circle(radius).north.len();
        assert_eq!((count(1), count(2), count(3)), (1, 5, 9));
        assert_eq!(count(8), CIRCLE.iter().flatten().filter(|&&cell| cell > 0).count());
    }

    #[test]
    fn the_diagonal_shape_is_mirrored() {
        let rows = vec![vec![0, 1, 0], vec![0, 3, 0]];
        let diagonal = vec![vec![1, 0], vec![1, 3]];
        let area = CombatArea::from_rows(&rows, Some(&diagonal));
        assert_eq!(aimed(&area, -1, -1), [(-1, -1), (-1, 0), (0, 0)]);
        assert_eq!(aimed(&area, 1, -1), [(1, -1), (0, 0), (1, 0)]);
        assert_eq!(aimed(&area, 1, 1), [(0, 0), (1, 0), (1, 1)]);
        assert_eq!(aimed(&area, 0, -1), [(0, -1), (0, 0)]);
    }

    #[test]
    fn cells_off_the_map_are_left_out() {
        let corner = Position::new(0, 0, 7);
        let tiles = CombatArea::circle(2).tiles(&Map::default(), corner, corner);
        assert_eq!(tiles.len(), 3);
    }
}
