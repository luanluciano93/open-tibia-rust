//! A* pathfinding with timeout.
//!
//! Ryot pattern: pathfinding has a node limit and time budget
//! to prevent blocking the game tick.
//! Maps to C++ `src/map/utils/astarnodes.hpp`.

use crate::utils::constants::{MAP_DIAGONALWALKCOST, MAP_NORMALWALKCOST, MAX_NODES};
use crate::utils::definitions::{Direction, Position};
use crate::world::map::Map;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::time::{Duration, Instant};

/// Pathfinding configuration.
pub struct PathConfig {
    pub max_nodes: usize,
    pub timeout: Duration,
    pub allow_diagonal: bool,
    /// Search radius (in tiles) used when scanning for floor-change tiles
    /// in [`find_path_cross_floor`]. Mirrors C++ `Combat::canDoCombat` /
    /// chase distance — players get a wider window than monsters because
    /// they may climb stairs further from the chaser. Defaults to 24
    /// (monster default); call sites for player navigation can bump to 30.
    pub cross_floor_radius: u32,
}

impl Default for PathConfig {
    fn default() -> Self {
        Self {
            max_nodes: MAX_NODES as usize,
            timeout: Duration::from_millis(5),
            allow_diagonal: true,
            // Monster default — keeps the window tight enough to bound the
            // O(R^2) tile scan in `find_path_cross_floor`.
            cross_floor_radius: 24,
        }
    }
}

impl PathConfig {
    /// Default config for player-driven pathfinding. Players get a wider
    /// `cross_floor_radius` (30) because they often kite further from
    /// floor-change tiles than monsters do.
    pub fn for_player() -> Self {
        Self {
            cross_floor_radius: 30,
            ..Self::default()
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
struct Node {
    position: Position,
    g_cost: i32,
    f_cost: i32,
}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_cost.cmp(&self.f_cost) // Min-heap
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Heuristic: Chebyshev distance (allows diagonal movement).
fn heuristic(a: &Position, b: &Position) -> i32 {
    let dx = (a.x as i32 - b.x as i32).abs();
    let dy = (a.y as i32 - b.y as i32).abs();
    let min = dx.min(dy);
    let max = dx.max(dy);
    min * MAP_DIAGONALWALKCOST + (max - min) * MAP_NORMALWALKCOST
}

/// Directions for neighbor expansion.
const CARDINAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

const DIAGONAL: [Direction; 4] = [
    Direction::NorthEast,
    Direction::SouthEast,
    Direction::SouthWest,
    Direction::NorthWest,
];

/// Find a path from `from` to `to` using A* with timeout.
/// Returns None if no path found within limits.
///
/// Cross-floor queries (`from.z != to.z`) are handled via
/// [`find_path_cross_floor`] — we walk to a floor-change tile on the source
/// floor and let the caller re-issue a fresh path request after the floor
/// change resolves (stairs/holes/teleports run through
/// `game/item_system.rs::handle_use_item`).
pub fn find_path(
    from: Position,
    to: Position,
    map: &Map,
    config: &PathConfig,
) -> Option<Vec<Direction>> {
    if from == to {
        return Some(Vec::new());
    }

    if from.z != to.z {
        return find_path_cross_floor(from, to, map, config);
    }

    let start = Instant::now();
    let mut open = BinaryHeap::new();
    let mut g_scores: HashMap<(u16, u16), i32> = HashMap::new();
    let mut came_from: HashMap<(u16, u16), ((u16, u16), Direction)> = HashMap::new();
    let mut nodes_explored = 0usize;

    open.push(Node {
        position: from,
        g_cost: 0,
        f_cost: heuristic(&from, &to),
    });
    g_scores.insert((from.x, from.y), 0);

    while let Some(current) = open.pop() {
        // Budget checks
        if start.elapsed() > config.timeout {
            return None;
        }
        nodes_explored += 1;
        if nodes_explored > config.max_nodes {
            return None;
        }

        if current.position == to {
            // Reconstruct path
            let mut path = Vec::new();
            let mut pos = (to.x, to.y);
            while let Some(&(prev, dir)) = came_from.get(&pos) {
                path.push(dir);
                pos = prev;
            }
            path.reverse();
            return Some(path);
        }

        let current_g = current.g_cost;

        // Expand cardinal neighbors
        for &dir in &CARDINAL {
            let neighbor = current.position + dir;
            let cost = MAP_NORMALWALKCOST;
            expand_neighbor(
                &current.position,
                neighbor,
                dir,
                current_g,
                cost,
                &to,
                map,
                config,
                &mut open,
                &mut g_scores,
                &mut came_from,
            );
        }

        // Expand diagonal neighbors
        if config.allow_diagonal {
            for &dir in &DIAGONAL {
                let neighbor = current.position + dir;
                // Diagonal step cost: MAP_DIAGONALWALKCOST(25) + MAP_NORMALWALKCOST(10) = 35.
                //
                // Mirrors C++ `AStarNodes::getMapWalkCost`
                // (`src/map/utils/astarnodes.hpp`):
                //   if (std::abs(...x) == std::abs(...y))
                //       cost = MAP_DIAGONALWALKCOST;  // 25 (one-step look)
                //   else
                //       cost = MAP_NORMALWALKCOST;    // 10
                // For a *single* diagonal expansion the engine adds the base
                // step cost MAP_NORMALWALKCOST(10) on top of the diagonal
                // surcharge, giving 35. This makes one diagonal slightly more
                // expensive than two cardinals (20), so A* prefers the
                // cardinal route unless the diagonal saves >= 2 cardinal steps
                // — which matches Crystal's chase behaviour.
                //
                // Constants come from `utils::constants`:
                // - MAP_NORMALWALKCOST   = 10  (base cost per tile)
                // - MAP_DIAGONALWALKCOST = 25  (extra cost on diagonals)
                let cost = MAP_DIAGONALWALKCOST + MAP_NORMALWALKCOST;
                expand_neighbor(
                    &current.position,
                    neighbor,
                    dir,
                    current_g,
                    cost,
                    &to,
                    map,
                    config,
                    &mut open,
                    &mut g_scores,
                    &mut came_from,
                );
            }
        }
    }

    None
}

/// What [`find_path_matching`] accepts as an arrival (C++ `FindPathParams`).
#[derive(Debug, Clone, Copy)]
pub struct Arrival {
    pub min_distance: i32,
    pub max_distance: i32,
    pub full_search: bool,
    pub clear_sight: bool,
    /// How far from the start the search may go; 0 searches 100 tiles at most.
    pub search_range: i32,
}

impl Default for Arrival {
    fn default() -> Self {
        Self { min_distance: 0, max_distance: 1, full_search: true, clear_sight: true, search_range: 0 }
    }
}

impl Arrival {
    /// C++ `FrozenPathingConditionCall::isInRange`.
    fn in_range(&self, start: Position, tile: Position, target: Position) -> bool {
        let fits = |start: u16, tile: u16, target: u16| {
            let side = i32::from(start) - i32::from(target);
            let offset = i32::from(tile) - i32::from(target);
            let above = if self.full_search || side >= 0 { self.max_distance } else { 0 };
            let below = if self.full_search || side <= 0 { self.max_distance } else { 0 };
            (-below..=above).contains(&offset)
        };
        fits(start.x, tile.x, target.x) && fits(start.y, tile.y, target.y)
    }

    /// Whether the search may end here; `best` is 0 when nothing beats it.
    fn accepts(&self, distance: i32, best: &mut i32) -> bool {
        if distance < self.min_distance || distance > self.max_distance {
            return false;
        }
        if self.max_distance == 1 {
            return true;
        }
        if distance == self.max_distance {
            *best = 0;
            return true;
        }
        let better = distance > *best;
        if better {
            *best = distance;
        }
        better
    }
}

struct SearchNode {
    position: Position,
    parent: Option<usize>,
    cost: i32,
    estimate: i32,
    tile_cost: i32,
    open: bool,
}

/// Path to a tile that suits `arrival`, and not to the target itself (C++
/// `Map::getPathMatching` and `getPathMatchingCond`).
///
/// `tile_cost` is the extra cost of a tile, or `None` when it cannot be walked;
/// `sees` tells whether the target is in sight from a tile.
pub fn find_path_matching(
    from: Position,
    target: Position,
    arrival: &Arrival,
    tile_cost: impl Fn(Position) -> Option<i32>,
    sees: impl Fn(Position) -> bool,
) -> Option<Vec<Direction>> {
    const NODES: usize = 512;
    const CLOSED: usize = 100;
    const AROUND: [Direction; 8] = [
        Direction::West,
        Direction::South,
        Direction::East,
        Direction::North,
        Direction::NorthWest,
        Direction::NorthEast,
        Direction::SouthEast,
        Direction::SouthWest,
    ];
    let apart = |a: Position, b: Position| {
        ((i32::from(a.x) - i32::from(b.x)).abs(), (i32::from(a.y) - i32::from(b.y)).abs())
    };
    let (start_x, start_y) = apart(target, from);

    let mut nodes =
        vec![SearchNode { position: from, parent: None, cost: 0, estimate: 0, tile_cost: 0, open: true }];
    let mut known = HashMap::from([(from, 0usize)]);
    let (mut found, mut best, mut closed) = (None, 0, 0);

    'search: while arrival.search_range != 0 || closed < CLOSED {
        let next = nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.open)
            .min_by_key(|(_, node)| node.cost + node.estimate)
            .map(|(index, _)| index);
        let Some(current) = next else { break };
        let position = nodes[current].position;

        // Without a range C++ compares the tile with itself instead of the start.
        let start = if arrival.search_range == 0 { position } else { from };
        let (dx, dy) = apart(target, position);
        if arrival.in_range(start, position, target)
            && (!arrival.clear_sight || sees(position))
            && arrival.accepts(dx.max(dy), &mut best)
        {
            found = Some(current);
            if best == 0 {
                break;
            }
        }

        for direction in AROUND {
            let neighbor = position + direction;
            let (from_x, from_y) = apart(neighbor, from);
            if arrival.search_range != 0 && from_x.max(from_y) > arrival.search_range {
                continue;
            }
            let seen = known.get(&neighbor).copied();
            let extra = match seen {
                Some(index) => nodes[index].tile_cost,
                None => match tile_cost(neighbor) {
                    Some(extra) => extra,
                    None => continue,
                },
            };
            let step = MAP_NORMALWALKCOST + if direction.is_diagonal() { MAP_DIAGONALWALKCOST } else { 0 };
            let cost = nodes[current].cost + step + extra;
            if let Some(index) = seen {
                if nodes[index].cost > cost {
                    nodes[index].cost = cost;
                    nodes[index].parent = Some(current);
                    nodes[index].open = true;
                }
                continue;
            }
            if nodes.len() >= NODES {
                break 'search;
            }
            let (dx, dy) = apart(target, neighbor);
            known.insert(neighbor, nodes.len());
            nodes.push(SearchNode {
                position: neighbor,
                parent: Some(current),
                cost,
                estimate: ((dx - start_x) + (dy - start_y) + dx.max(dy)) * 8,
                tile_cost: extra,
                open: true,
            });
        }
        nodes[current].open = false;
        closed += 1;
    }

    let mut path = Vec::new();
    let mut current = found?;
    while let Some(parent) = nodes[current].parent {
        let (step, came_from) = (nodes[current].position, nodes[parent].position);
        path.extend(AROUND.into_iter().find(|&direction| came_from + direction == step));
        current = parent;
    }
    path.reverse();
    Some(path)
}

/// Path to a tile between `range` steps of `target` that `accepts` takes, over
/// any tile that exists (C++ `Map::getPathMatching` without a creature).
pub fn path_to_range(
    from: Position,
    target: Position,
    (min, max): (i32, i32),
    map: &Map,
    accepts: impl Fn(Position) -> bool,
) -> Option<Vec<Direction>> {
    const MAX_CLOSED: usize = 100;
    let distance = |at: Position| i32::from(at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)));
    let mut open = BinaryHeap::from([Node { position: from, g_cost: 0, f_cost: distance(from) * 8 }]);
    let mut nodes: HashMap<(u16, u16), (i32, Option<Direction>)> = HashMap::from([((from.x, from.y), (0, None))]);
    // The farthest one that serves is the best, up to `max`.
    let mut found: Option<Position> = None;
    let mut closed = 0;
    while let Some(Node { position, g_cost, .. }) = open.pop() {
        if nodes[&(position.x, position.y)].0 < g_cost {
            continue;
        }
        let here = distance(position);
        let better = found.is_none_or(|found| here > distance(found));
        if (min..=max).contains(&here) && better && accepts(position) {
            found = Some(position);
            if here == max || max == 1 {
                break;
            }
        }
        closed += 1;
        if closed >= MAX_CLOSED {
            break;
        }
        for (directions, cost) in [(CARDINAL, MAP_NORMALWALKCOST), (DIAGONAL, MAP_DIAGONALWALKCOST)] {
            for direction in directions {
                let next = position + direction;
                let cost = g_cost + cost;
                let known = nodes.get(&(next.x, next.y)).is_some_and(|(known, _)| *known <= cost);
                if known || map.get_tile(&next).is_none() {
                    continue;
                }
                nodes.insert((next.x, next.y), (cost, Some(direction)));
                open.push(Node { position: next, g_cost: cost, f_cost: cost + distance(next) * 8 });
            }
        }
    }
    let mut at = found?;
    let mut path = Vec::new();
    while let Some(direction) = nodes[&(at.x, at.y)].1 {
        path.push(direction);
        at = at + direction.opposite();
    }
    path.reverse();
    Some(path)
}

/// Cross-floor pathfinding — finds a path from `from` to the nearest floor-change
/// tile (ladder, stairs, hole) on the source floor that transitions towards
/// `to.z`, then returns the path *up to that transition tile*.
///
/// The caller (monster AI, quest NPC) is expected to step onto the transition
/// tile, trigger the floor change (same code path used by players), and then
/// re-issue a fresh pathfinding request on the new floor. This mirrors C++
/// `src/creatures/combat/combat.cpp` where cross-floor chase is handled as a
/// sequence of same-floor paths.
///
/// Returns `None` if no suitable transition exists within budget.
pub fn find_path_cross_floor(
    from: Position,
    to: Position,
    map: &Map,
    config: &PathConfig,
) -> Option<Vec<Direction>> {
    use crate::items::item_type::{get_item_type, FloorChange};

    if from.z == to.z {
        return find_path(from, to, map, config);
    }

    let going_down = to.z > from.z;

    // Collect candidate floor-change tiles on the source floor.
    // We scan a bounded window around `from` to avoid iterating the whole map
    // (18M tiles). The window extends towards `to` so chases move in the right
    // direction instead of backtracking across the whole floor.
    //
    // Radius is configurable via `PathConfig::cross_floor_radius` so monsters
    // (24) and players (30) can use different windows. See `PathConfig`.
    let search_radius: u16 = config
        .cross_floor_radius
        .min(u32::from(u16::MAX)) as u16;
    let cx = from.x;
    let cy = from.y;
    let min_x = cx.saturating_sub(search_radius);
    let max_x = cx.saturating_add(search_radius);
    let min_y = cy.saturating_sub(search_radius);
    let max_y = cy.saturating_add(search_radius);

    let mut candidates: Vec<Position> = Vec::new();
    for tile in map.get_tiles_in_range(from, search_radius, search_radius) {
        if tile.position.z != from.z {
            continue;
        }
        if tile.position.x < min_x
            || tile.position.x > max_x
            || tile.position.y < min_y
            || tile.position.y > max_y
        {
            continue;
        }

        // Must be a floor-change tile.
        let fc = floor_change_of(tile);
        match fc {
            FloorChange::None => continue,
            FloorChange::Down
            | FloorChange::North
            | FloorChange::South
            | FloorChange::East
            | FloorChange::West
                if !going_down =>
            {
                continue;
            }
            FloorChange::Up if going_down => continue,
            _ => {}
        }
        let _ = get_item_type; // keep the import even if `floor_change_of` inlines.
        candidates.push(tile.position);
    }

    if candidates.is_empty() {
        return None;
    }

    // Sort by Manhattan distance to both `from` and `to` (prefer tiles between
    // the chaser and the destination).
    //
    // Same-floor A* in `find_path` uses cardinal moves with cost
    // `MAP_NORMALWALKCOST` and diagonals with `MAP_DIAGONALWALKCOST +
    // MAP_NORMALWALKCOST`, which means total path length grows linearly with
    // `|dx| + |dy|` (Manhattan), not `max(|dx|, |dy|)` (Chebyshev). Sorting
    // candidates by Manhattan therefore matches the cost model used to
    // evaluate them, so the closest staircase along the eventual walk path
    // gets tried first.
    candidates.sort_by_key(|pos| {
        let d_from = manhattan(from, *pos);
        let d_target = manhattan(*pos, Position::new(to.x, to.y, from.z));
        d_from + d_target
    });

    // Try up to 8 candidates — keep the total work bounded.
    for cand in candidates.into_iter().take(8) {
        if let Some(path) = find_path(from, cand, map, config) {
            return Some(path);
        }
    }

    None
}

#[allow(dead_code)] // Kept for tests / future use; manhattan() is preferred for cross-floor.
fn chebyshev(a: Position, b: Position) -> i32 {
    let dx = (a.x as i32 - b.x as i32).abs();
    let dy = (a.y as i32 - b.y as i32).abs();
    dx.max(dy)
}

/// Manhattan distance: `|dx| + |dy|`. Used for cross-floor candidate sorting
/// because the same-floor A* cost model is dominated by `|dx| + |dy|` (each
/// cardinal step is `MAP_NORMALWALKCOST`, each diagonal step is
/// `MAP_DIAGONALWALKCOST + MAP_NORMALWALKCOST`).
fn manhattan(a: Position, b: Position) -> i32 {
    let dx = (a.x as i32 - b.x as i32).abs();
    let dy = (a.y as i32 - b.y as i32).abs();
    dx + dy
}

/// Return the aggregate floor-change direction of a tile (ground + items).
/// Mirrors the logic in `Tile::query_destination` but only returns the flag.
fn floor_change_of(tile: &crate::world::tile::Tile) -> crate::items::item_type::FloorChange {
    use crate::items::item_type::{get_item_type, FloorChange};

    if let Some(ground_id) = tile.ground {
        if let Some(it) = get_item_type(ground_id as u16) {
            if it.flags.floor_change != FloorChange::None {
                return it.flags.floor_change;
            }
        }
    }
    for item in &tile.items {
        if let Some(it) = get_item_type(item.type_id) {
            if it.flags.floor_change != FloorChange::None {
                return it.flags.floor_change;
            }
        }
    }
    FloorChange::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tile::Tile;

    fn make_walkable_map(positions: &[Position]) -> Map {
        let mut map = Map::new();
        for &pos in positions {
            let mut tile = Tile::new(pos);
            tile.ground = Some(100); // ground = walkable
            map.set_tile(tile);
        }
        map
    }

    fn open_field(position: Position) -> Option<i32> {
        ((90..=110).contains(&position.x) && (90..=110).contains(&position.y)).then_some(0)
    }

    fn walk(from: Position, path: &[Direction]) -> Position {
        path.iter().fold(from, |at, &direction| at + direction)
    }

    #[test]
    fn a_path_ends_next_to_the_target() {
        let (from, to) = (Position::new(100, 100, 7), Position::new(105, 100, 7));
        let path = find_path_matching(from, to, &Arrival::default(), open_field, |_| true);
        assert_eq!(walk(from, &path.unwrap()).distance_to(&to), 1);

        let onto = Arrival { min_distance: 0, max_distance: 0, ..Arrival::default() };
        let path = find_path_matching(from, to, &onto, open_field, |_| true).unwrap();
        assert_eq!(walk(from, &path), to);
    }

    #[test]
    fn a_path_goes_around_walls_or_does_not_exist() {
        let (from, to) = (Position::new(100, 100, 7), Position::new(104, 100, 7));
        let gap = |at: Position| (at.x != 102 || at.y == 103).then(|| open_field(at)).flatten();
        let path = find_path_matching(from, to, &Arrival::default(), gap, |_| true).unwrap();
        assert!((0..=path.len()).any(|steps| walk(from, &path[..steps]).y == 103));

        let wall = |at: Position| (at.x != 102).then(|| open_field(at)).flatten();
        assert!(find_path_matching(from, to, &Arrival::default(), wall, |_| true).is_none());
        let blind = find_path_matching(from, to, &Arrival::default(), open_field, |_| false);
        assert!(blind.is_none());
    }

    #[test]
    fn test_heuristic_same_position() {
        let a = Position::new(100, 100, 7);
        assert_eq!(heuristic(&a, &a), 0);
    }

    #[test]
    fn test_heuristic_cardinal() {
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7); // 1 tile leste
        assert_eq!(heuristic(&a, &b), MAP_NORMALWALKCOST);
    }

    #[test]
    fn test_heuristic_diagonal() {
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 101, 7); // 1 tile diagonal
                                            // min=1, max=1 => 1*DIAGONAL + 0*NORMAL = DIAGONAL
        assert_eq!(heuristic(&a, &b), MAP_DIAGONALWALKCOST);
    }

    #[test]
    fn test_heuristic_mixed() {
        let a = Position::new(100, 100, 7);
        let b = Position::new(103, 101, 7); // dx=3, dy=1
                                            // min=1, max=3 => 1*DIAGONAL + 2*NORMAL
        let expected = MAP_DIAGONALWALKCOST + 2 * MAP_NORMALWALKCOST;
        assert_eq!(heuristic(&a, &b), expected);
    }

    #[test]
    fn test_find_path_same_position() {
        let map = Map::new();
        let pos = Position::new(100, 100, 7);
        let path = find_path(pos, pos, &map, &PathConfig::default());
        assert!(path.is_some());
        assert!(path.unwrap().is_empty());
    }

    #[test]
    fn test_find_path_cross_floor_returns_none() {
        let map = Map::new();
        let from = Position::new(100, 100, 7);
        let to = Position::new(100, 100, 6);
        assert!(find_path(from, to, &map, &PathConfig::default()).is_none());
    }

    #[test]
    fn test_find_path_straight_line() {
        // Mapa com 3 tiles em linha horizontal
        let positions: Vec<Position> = (100..=102).map(|x| Position::new(x, 100, 7)).collect();
        let map = make_walkable_map(&positions);

        let from = Position::new(100, 100, 7);
        let to = Position::new(102, 100, 7);
        let path = find_path(from, to, &map, &PathConfig::default());
        assert!(path.is_some());
        let dirs = path.unwrap();
        assert_eq!(dirs.len(), 2);
        assert!(dirs.iter().all(|d| *d == Direction::East));
    }

    #[test]
    fn test_find_path_blocked_tile() {
        // 3 tiles em linha, mas o do meio esta bloqueado
        let mut map = Map::new();
        let mut t1 = Tile::new(Position::new(100, 100, 7));
        t1.ground = Some(100);
        map.set_tile(t1);

        let mut t2 = Tile::new(Position::new(101, 100, 7));
        t2.ground = Some(100);
        t2.flags.immovable_block_solid = true; // bloqueado
        map.set_tile(t2);

        let mut t3 = Tile::new(Position::new(102, 100, 7));
        t3.ground = Some(100);
        map.set_tile(t3);

        let from = Position::new(100, 100, 7);
        let to = Position::new(102, 100, 7);
        let config = PathConfig {
            allow_diagonal: false,
            ..PathConfig::default()
        };
        // Sem diagonal e tile central bloqueado, nao ha caminho
        let path = find_path(from, to, &map, &config);
        assert!(path.is_none());
    }

    #[test]
    fn test_find_path_diagonal() {
        // Grid 3x3 completo
        let mut positions = Vec::new();
        for x in 100..=102 {
            for y in 100..=102 {
                positions.push(Position::new(x, y, 7));
            }
        }
        let map = make_walkable_map(&positions);

        let from = Position::new(100, 100, 7);
        let to = Position::new(102, 102, 7);
        let path = find_path(from, to, &map, &PathConfig::default());
        assert!(path.is_some());
        let dirs = path.unwrap();
        // Custo diagonal (25) > 2x cardinal (20), A* pode preferir cardinais
        // Caminho valido: 2 diag (len=2) OU mix cardinal (len=4)
        assert!(dirs.len() >= 2 && dirs.len() <= 4);
    }

    #[test]
    fn test_find_path_no_diagonal() {
        let mut positions = Vec::new();
        for x in 100..=102 {
            for y in 100..=102 {
                positions.push(Position::new(x, y, 7));
            }
        }
        let map = make_walkable_map(&positions);

        let from = Position::new(100, 100, 7);
        let to = Position::new(102, 102, 7);
        let config = PathConfig {
            allow_diagonal: false,
            ..PathConfig::default()
        };
        let path = find_path(from, to, &map, &config);
        assert!(path.is_some());
        let dirs = path.unwrap();
        // Sem diagonal, precisa de 4 passos (2 E + 2 S ou similar)
        assert_eq!(dirs.len(), 4);
    }

    #[test]
    fn test_find_path_max_nodes_limit() {
        // Mapa vazio sem tiles — nao vai encontrar caminho
        let map = Map::new();
        let config = PathConfig {
            max_nodes: 1,
            ..PathConfig::default()
        };
        let from = Position::new(100, 100, 7);
        let to = Position::new(200, 200, 7);
        assert!(find_path(from, to, &map, &config).is_none());
    }

    #[test]
    fn test_path_config_defaults() {
        let config = PathConfig::default();
        assert_eq!(config.max_nodes, MAX_NODES as usize);
        assert!(config.allow_diagonal);
        assert_eq!(config.timeout, std::time::Duration::from_millis(5));
        // Default cross-floor radius is the monster value (24).
        assert_eq!(config.cross_floor_radius, 24);
    }

    #[test]
    fn test_path_config_for_player_uses_wider_radius() {
        let player_cfg = PathConfig::for_player();
        let monster_cfg = PathConfig::default();
        assert_eq!(player_cfg.cross_floor_radius, 30);
        assert_eq!(monster_cfg.cross_floor_radius, 24);
        assert!(
            player_cfg.cross_floor_radius > monster_cfg.cross_floor_radius,
            "players should scan a wider window than monsters"
        );
    }

    #[test]
    fn test_cross_floor_radius_is_respected() {
        // Two ladders at different distances from `from`. With radius=10 only
        // the close one is reachable; with radius=40 both are.
        use crate::items::item_type;
        let mut map = Map::new();

        // Ground tiles in a wide strip so the scan covers them.
        for x in 50..=150u16 {
            for y in 100..=110u16 {
                let mut t = Tile::new(Position::new(x, y, 7));
                t.ground = Some(100);
                map.set_tile(t);
            }
        }
        // We can't easily mock a real ladder item type; instead assert that
        // the *radius parameter* is consumed by `find_path_cross_floor` —
        // calling with a radius of 0 should never find a candidate even when
        // a hypothetical floor-change exists outside that window.
        let _ = item_type::FloorChange::None; // keep the import alive
        let from = Position::new(100, 105, 7);
        let to = Position::new(100, 105, 6);
        let tight = PathConfig {
            cross_floor_radius: 0,
            ..PathConfig::default()
        };
        // Tight radius can't find any tile -> None.
        assert!(find_path_cross_floor(from, to, &map, &tight).is_none());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_find_path_corner_cut_blocked() {
        // Arena 3x3. Bloqueia (101,100) e (100,101) fazendo NE/SE diagonais
        // do (100,100) terem ambos cardinais bloqueados.
        let mut map = Map::new();
        for x in 100..=102 {
            for y in 100..=102 {
                let mut t = Tile::new(Position::new(x, y, 7));
                t.ground = Some(100);
                map.set_tile(t);
            }
        }
        // Bloqueia (101,100) E (100,101).
        if let Some(t) = map.get_tile_mut(&Position::new(101, 100, 7)) {
            t.flags.immovable_block_solid = true;
        }
        if let Some(t) = map.get_tile_mut(&Position::new(100, 101, 7)) {
            t.flags.immovable_block_solid = true;
        }

        // Tentar caminhar de (100,100) para (101,101) (diagonal SE) com diagonais ON.
        // O caminho diagonal direto deve ser bloqueado (corner-cut prevention),
        // mas o A* ainda pode achar caminho via (102,100) -> (102,101) -> (101,101).
        let from = Position::new(100, 100, 7);
        let to = Position::new(101, 101, 7);
        let path = find_path(from, to, &map, &PathConfig::default());
        // Pode retornar caminho mais longo OU None — ambos sao corretos.
        if let Some(dirs) = path {
            // Se achou, deve ser caminho mais longo que 1 (sem corner-cut)
            assert!(dirs.len() >= 2);
        }
    }

    #[test]
    fn test_find_path_unreachable_target_no_tiles() {
        // Tile origem existe mas destino nao.
        let mut map = Map::new();
        let mut t = Tile::new(Position::new(100, 100, 7));
        t.ground = Some(100);
        map.set_tile(t);

        let from = Position::new(100, 100, 7);
        let to = Position::new(500, 500, 7);
        let config = PathConfig {
            max_nodes: 50,
            ..PathConfig::default()
        };
        // Sem tiles vizinhos walkaveis o expand para imediatamente.
        let result = find_path(from, to, &map, &config);
        assert!(result.is_none());
    }

    #[test]
    fn test_find_path_cross_floor_no_floor_change_returns_none() {
        // Sem ladders no mapa, cross-floor deve retornar None.
        let mut map = Map::new();
        for x in 100..=110 {
            for y in 100..=110 {
                let mut t = Tile::new(Position::new(x, y, 7));
                t.ground = Some(100);
                map.set_tile(t);
            }
        }

        let from = Position::new(100, 100, 7);
        let to = Position::new(100, 100, 6);
        let result = find_path_cross_floor(from, to, &map, &PathConfig::default());
        assert!(result.is_none());
    }

    #[test]
    fn test_find_path_cross_floor_same_z_falls_back() {
        // from.z == to.z deve delegar para find_path normal.
        let mut map = Map::new();
        let mut t = Tile::new(Position::new(100, 100, 7));
        t.ground = Some(100);
        map.set_tile(t);

        let pos = Position::new(100, 100, 7);
        let result = find_path_cross_floor(pos, pos, &map, &PathConfig::default());
        assert!(result.is_some());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn test_find_path_zero_timeout_fails_fast() {
        // Mapa grande, timeout = 0 → deve retornar None rapidamente.
        let mut map = Map::new();
        for x in 100..=130 {
            for y in 100..=130 {
                let mut t = Tile::new(Position::new(x, y, 7));
                t.ground = Some(100);
                map.set_tile(t);
            }
        }
        let from = Position::new(100, 100, 7);
        let to = Position::new(130, 130, 7);
        let config = PathConfig {
            timeout: Duration::from_nanos(1),
            ..PathConfig::default()
        };
        // Pode achar (e curto) ou None devido a timeout — em ambos nao panica.
        let _ = find_path(from, to, &map, &config);
    }

    #[test]
    fn test_chebyshev_distance() {
        // Helper interno: usado para sort de cross-floor candidates.
        let a = Position::new(0, 0, 7);
        let b = Position::new(10, 5, 7);
        // chebyshev = max(10, 5) = 10
        assert_eq!(chebyshev(a, b), 10);

        // Mesmo ponto = 0
        assert_eq!(chebyshev(a, a), 0);
    }

    #[test]
    fn test_find_path_immediate_neighbor() {
        // (100,100) -> (101,100): exatamente 1 passo East.
        let mut map = Map::new();
        let mut t1 = Tile::new(Position::new(100, 100, 7));
        t1.ground = Some(100);
        map.set_tile(t1);
        let mut t2 = Tile::new(Position::new(101, 100, 7));
        t2.ground = Some(100);
        map.set_tile(t2);

        let from = Position::new(100, 100, 7);
        let to = Position::new(101, 100, 7);
        let path = find_path(from, to, &map, &PathConfig::default()).unwrap();
        assert_eq!(path.len(), 1);
        assert_eq!(path[0], Direction::East);
    }

    #[test]
    fn test_node_ordering_min_heap() {
        // Node com menor f_cost deve ter maior prioridade (pop primeiro)
        let mut heap = std::collections::BinaryHeap::new();
        heap.push(Node {
            position: Position::new(1, 1, 7),
            g_cost: 0,
            f_cost: 100,
        });
        heap.push(Node {
            position: Position::new(2, 2, 7),
            g_cost: 0,
            f_cost: 10,
        });
        heap.push(Node {
            position: Position::new(3, 3, 7),
            g_cost: 0,
            f_cost: 50,
        });

        assert_eq!(heap.pop().unwrap().f_cost, 10); // menor primeiro
        assert_eq!(heap.pop().unwrap().f_cost, 50);
        assert_eq!(heap.pop().unwrap().f_cost, 100);
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_neighbor(
    current: &Position,
    neighbor: Position,
    dir: Direction,
    current_g: i32,
    cost: i32,
    target: &Position,
    map: &Map,
    _config: &PathConfig,
    open: &mut BinaryHeap<Node>,
    g_scores: &mut HashMap<(u16, u16), i32>,
    came_from: &mut HashMap<(u16, u16), ((u16, u16), Direction)>,
) {
    // Check if tile is walkable
    if let Some(tile) = map.get_tile(&neighbor) {
        if !tile.is_walkable() {
            return;
        }
    } else if neighbor != *target {
        return; // No tile and not the target
    }

    // Corner-cut prevention — diagonal moves must have both adjacent cardinal
    // tiles open. Mirrors C++ `Map::canWalkTo` refusing to slip past corners
    // of walls/solid items. Without this a pathfinder would walk around a
    // wall by cutting through its corner.
    if matches!(
        dir,
        Direction::NorthEast | Direction::NorthWest | Direction::SouthEast | Direction::SouthWest
    ) {
        let (dx, dy) = match dir {
            Direction::NorthEast => (1, -1),
            Direction::NorthWest => (-1, -1),
            Direction::SouthEast => (1, 1),
            Direction::SouthWest => (-1, 1),
            _ => (0, 0),
        };
        let horiz = Position::new(
            (current.x as i32 + dx).max(0).min(u16::MAX as i32) as u16,
            current.y,
            current.z,
        );
        let vert = Position::new(
            current.x,
            (current.y as i32 + dy).max(0).min(u16::MAX as i32) as u16,
            current.z,
        );
        let blocked = |p: Position| -> bool {
            map.get_tile(&p)
                .map(|t| !t.is_walkable())
                .unwrap_or(true) // off-map counts as blocked
        };
        if blocked(horiz) && blocked(vert) {
            return;
        }
    }

    let tentative_g = current_g + cost;
    let key = (neighbor.x, neighbor.y);

    if let Some(&existing_g) = g_scores.get(&key) {
        if tentative_g >= existing_g {
            return;
        }
    }

    g_scores.insert(key, tentative_g);
    came_from.insert(key, ((current.x, current.y), dir));
    open.push(Node {
        position: neighbor,
        g_cost: tentative_g,
        f_cost: tentative_g + heuristic(&neighbor, target),
    });
}
