//! Spatial indexing para creatures — grid de chunks 32x32.
//!
//! Divide o mapa em chunks e indexa creatures por chunk.
//! Busca por raio: so olha chunks vizinhos em vez de iterar todas creatures.
//! Igual ao SpectatorCache do Canary C++ mas mais simples.

use crate::utils::definitions::{CreatureId, Position};
use fxhash::{FxHashMap, FxHashSet};

/// Tamanho de cada chunk em tiles (16x16 = 256 tiles por chunk).
/// Igual ao SECTOR_SIZE do Canary C++ (map_const.hpp).
const CHUNK_SIZE: u16 = 16;

/// Maximum view-port half-extent in X (tiles) used by C++ Canary
/// `MAP_MAX_VIEW_PORT_X` (`map/map_const.hpp:14`):
/// `MAP_MAX_CLIENT_VIEW_PORT_X (=8) + 3 = 11`.
///
/// Use as the default `range_x` for [`SpatialIndex::get_in_range_default`] /
/// [`SpatialIndex::get_in_range_multifloor_default`] when callers want the
/// same window the C++ server uses for `Spectators::find()` with the
/// default `minRangeX=0/maxRangeX=0` arguments (which expand to
/// `±MAP_MAX_VIEW_PORT_X` per `spectators.cpp:163-164`).
pub const MAX_VIEW_PORT_X: i32 = 11;

/// Maximum view-port half-extent in Y (tiles) used by C++ Canary
/// `MAP_MAX_VIEW_PORT_Y` (`map/map_const.hpp:15`):
/// `MAP_MAX_CLIENT_VIEW_PORT_Y (=6) + 5 = 11`.
///
/// See [`MAX_VIEW_PORT_X`] for usage.
pub const MAX_VIEW_PORT_Y: i32 = 11;

/// C++ `MAP_INIT_SURFACE_LAYER` (`map/map_const.hpp:18`). Boundary between
/// surface (z<=7) and underground (z>=8) for the `Spectators::find` z-window
/// branch logic.
pub const MAP_INIT_SURFACE_LAYER: u8 = 7;

/// C++ `MAP_LAYER_VIEW_LIMIT` (`map/map_const.hpp:19`). Underground players
/// see two floors above and below their own.
pub const MAP_LAYER_VIEW_LIMIT: u8 = 2;

/// C++ `MAP_MAX_LAYERS` (`map/map_const.hpp:17`). 0..15 valid z values.
pub const MAP_MAX_LAYERS: u8 = 16;

/// Chave de chunk: (chunk_x, chunk_y, z).
type ChunkKey = (u16, u16, u8);

/// Cache key: (center_x, center_y, center_z, range_x, range_y, multifloor).
type CacheKey = (u16, u16, u8, i32, i32, bool);

/// Spatial index — mapeia chunks para sets de creature IDs.
/// Includes a per-tick spectator cache (C++ SpectatorCache equivalent).
pub struct SpatialIndex {
    /// Chunk -> set de creature IDs naquele chunk.
    chunks: FxHashMap<ChunkKey, FxHashSet<CreatureId>>,
    /// Creature ID -> chunk key atual (para remocao rapida).
    creature_chunk: FxHashMap<CreatureId, ChunkKey>,
    /// Spectator result cache — invalidated on any creature add/remove/move.
    /// Matches C++ Spectators::spectatorsCache with global clearCache() on tile changes.
    cache: FxHashMap<CacheKey, Vec<CreatureId>>,
}

impl SpatialIndex {
    pub fn new() -> Self {
        Self {
            chunks: FxHashMap::default(),
            creature_chunk: FxHashMap::default(),
            cache: FxHashMap::default(),
        }
    }

    /// Calcula a chave do chunk para uma posicao.
    #[inline]
    fn chunk_key(pos: &Position) -> ChunkKey {
        (pos.x / CHUNK_SIZE, pos.y / CHUNK_SIZE, pos.z)
    }

    /// Adiciona uma creature ao index na posicao dada.
    /// If the creature is already indexed (stale insert after login race),
    /// first remove it from the previous chunk to prevent duplicate entries.
    pub fn insert(&mut self, id: CreatureId, pos: &Position) {
        let key = Self::chunk_key(pos);
        // Remove from previous chunk if present — fixes duplicate-login /
        // re-register races where spatial.insert is called a second time
        // without a matching remove. Without this, a stale entry in the
        // old chunk persists and get_in_range() returns the id twice,
        // causing self-broadcasts (e.g. 0xAA CreatureSay) to duplicate.
        if let Some(old_key) = self.creature_chunk.get(&id).copied() {
            if old_key != key {
                if let Some(set) = self.chunks.get_mut(&old_key) {
                    set.remove(&id);
                    if set.is_empty() {
                        self.chunks.remove(&old_key);
                    }
                }
            }
        }
        self.chunks
            .entry(key)
            .or_insert_with(FxHashSet::default)
            .insert(id);
        self.creature_chunk.insert(id, key);
        self.cache.clear(); // Invalidate cache (C++ Spectators::clearCache)
    }

    /// Remove uma creature do index.
    pub fn remove(&mut self, id: CreatureId) {
        if let Some(key) = self.creature_chunk.remove(&id) {
            if let Some(set) = self.chunks.get_mut(&key) {
                set.remove(&id);
                if set.is_empty() {
                    self.chunks.remove(&key);
                }
            }
            self.cache.clear(); // Invalidate cache
        }
    }

    /// Move uma creature de uma posicao para outra.
    pub fn update(&mut self, id: CreatureId, old_pos: &Position, new_pos: &Position) {
        let old_key = Self::chunk_key(old_pos);
        let new_key = Self::chunk_key(new_pos);
        if old_key == new_key {
            return; // Mesmo chunk, nada a fazer
        }
        // Remove do chunk antigo
        if let Some(set) = self.chunks.get_mut(&old_key) {
            set.remove(&id);
            if set.is_empty() {
                self.chunks.remove(&old_key);
            }
        }
        // Adiciona ao chunk novo
        self.chunks
            .entry(new_key)
            .or_insert_with(FxHashSet::default)
            .insert(id);
        self.creature_chunk.insert(id, new_key);
        self.cache.clear(); // Invalidate cache
    }

    /// Clear the spectator result cache. Called automatically on insert/remove/update,
    /// but can also be called manually at tick boundaries.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Retorna todos creature IDs num raio de range_x/range_y tiles da posicao central.
    /// So olha chunks que intersectam o retangulo de busca.
    pub fn get_in_range(&self, center: &Position, range_x: i32, range_y: i32) -> Vec<CreatureId> {
        let min_cx = ((center.x as i32 - range_x).max(0) as u16) / CHUNK_SIZE;
        let max_cx = ((center.x as i32 + range_x).max(0) as u16) / CHUNK_SIZE;
        let min_cy = ((center.y as i32 - range_y).max(0) as u16) / CHUNK_SIZE;
        let max_cy = ((center.y as i32 + range_y).max(0) as u16) / CHUNK_SIZE;
        let z = center.z;

        let mut result = Vec::new();
        for cx in min_cx..=max_cx {
            for cy in min_cy..=max_cy {
                if let Some(set) = self.chunks.get(&(cx, cy, z)) {
                    result.extend(set.iter());
                }
            }
        }
        result
    }

    /// Retorna creature IDs num raio de range_x/range_y tiles, incluindo andares vizinhos.
    ///
    /// Reproduz exatamente o branch z do C++ `Spectators::getSpectators`
    /// (`map/spectators.cpp:82-99`):
    ///
    /// - `z >  MAP_INIT_SURFACE_LAYER` (underground, z>=8):
    ///   `(max(z-2, 0), min(z+2, MAP_MAX_LAYERS-1))` — uma janela de
    ///   ±2 floors. NOTE: `z=8` resulta em `(6, 10)` — 6 e 7 (surface)
    ///   ainda sao incluidos pelo C++.
    /// - `z == MAP_INIT_SURFACE_LAYER - 1` (z=6):
    ///   `(0, 6 + 2 = 8)` — a transicao surface→underground vê 0..=8.
    /// - `z == MAP_INIT_SURFACE_LAYER` (z=7):
    ///   `(0, 7 + 2 = 9)` — surface boundary vê 0..=9.
    /// - `z <  MAP_INIT_SURFACE_LAYER - 1` (z<=5):
    ///   `(0, MAP_INIT_SURFACE_LAYER = 7)` — surface puro vê 0..=7.
    ///
    /// O branch antigo era `z<=7 → (0,7); z>7 → (z-2,z+2)`, perdendo o
    /// alargamento do bound superior em z=6 e z=7 — clientes nessas
    /// floors observavam menos dois andares para baixo do que o C++.
    pub fn get_in_range_multifloor(
        &self,
        center: &Position,
        range_x: i32,
        range_y: i32,
    ) -> Vec<CreatureId> {
        let min_cx = ((center.x as i32 - range_x).max(0) as u16) / CHUNK_SIZE;
        let max_cx = ((center.x as i32 + range_x).max(0) as u16) / CHUNK_SIZE;
        let min_cy = ((center.y as i32 - range_y).max(0) as u16) / CHUNK_SIZE;
        let max_cy = ((center.y as i32 + range_y).max(0) as u16) / CHUNK_SIZE;

        // Z window — replica os 4 ramos C++ (spectators.cpp:82-99).
        let z = center.z;
        let (min_z, max_z) = if z > MAP_INIT_SURFACE_LAYER {
            (
                z.saturating_sub(MAP_LAYER_VIEW_LIMIT),
                z.saturating_add(MAP_LAYER_VIEW_LIMIT).min(MAP_MAX_LAYERS - 1),
            )
        } else if z == MAP_INIT_SURFACE_LAYER {
            // z=7: 0..=(7+2)=9
            (0u8, MAP_INIT_SURFACE_LAYER + MAP_LAYER_VIEW_LIMIT)
        } else if z + 1 == MAP_INIT_SURFACE_LAYER {
            // z=6: 0..=(6+2)=8
            (0u8, (MAP_INIT_SURFACE_LAYER - 1) + MAP_LAYER_VIEW_LIMIT)
        } else {
            // z<=5: surface puro
            (0u8, MAP_INIT_SURFACE_LAYER)
        };

        let mut result = Vec::new();
        for z in min_z..=max_z {
            for cx in min_cx..=max_cx {
                for cy in min_cy..=max_cy {
                    if let Some(set) = self.chunks.get(&(cx, cy, z)) {
                        result.extend(set.iter());
                    }
                }
            }
        }
        result
    }

    /// Convenience wrapper around [`Self::get_in_range`] using
    /// `(MAX_VIEW_PORT_X, MAX_VIEW_PORT_Y)` as the half-extent.
    ///
    /// Equivalent to C++ `Spectators::find(centerPos)` with the default
    /// `minRange*=0/maxRange*=0` arguments which expand to
    /// `±MAP_MAX_VIEW_PORT_*` per `spectators.cpp:163-166`.
    pub fn get_in_range_default(&self, center: &Position) -> Vec<CreatureId> {
        self.get_in_range(center, MAX_VIEW_PORT_X, MAX_VIEW_PORT_Y)
    }

    /// Convenience wrapper around [`Self::get_in_range_multifloor`] using
    /// `(MAX_VIEW_PORT_X, MAX_VIEW_PORT_Y)` as the half-extent. Mirrors
    /// C++ `Spectators::find(centerPos, /*multifloor=*/ true)` defaults.
    pub fn get_in_range_multifloor_default(&self, center: &Position) -> Vec<CreatureId> {
        self.get_in_range_multifloor(center, MAX_VIEW_PORT_X, MAX_VIEW_PORT_Y)
    }

    /// Cached version of get_in_range — returns cached result if available.
    /// Matches C++ Spectators::find() with caching.
    pub fn get_in_range_cached(
        &mut self,
        center: &Position,
        range_x: i32,
        range_y: i32,
    ) -> Vec<CreatureId> {
        let cache_key = (center.x, center.y, center.z, range_x, range_y, false);
        if let Some(cached) = self.cache.get(&cache_key) {
            return cached.clone();
        }
        let result = self.get_in_range(center, range_x, range_y);
        self.cache.insert(cache_key, result.clone());
        result
    }

    /// Cached version of get_in_range_multifloor.
    pub fn get_in_range_multifloor_cached(
        &mut self,
        center: &Position,
        range_x: i32,
        range_y: i32,
    ) -> Vec<CreatureId> {
        let cache_key = (center.x, center.y, center.z, range_x, range_y, true);
        if let Some(cached) = self.cache.get(&cache_key) {
            return cached.clone();
        }
        let result = self.get_in_range_multifloor(center, range_x, range_y);
        self.cache.insert(cache_key, result.clone());
        result
    }

    /// Retorna todos creature IDs no mesmo chunk que a posicao.
    pub fn get_at_chunk(&self, pos: &Position) -> Vec<CreatureId> {
        let key = Self::chunk_key(pos);
        self.chunks
            .get(&key)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Numero total de creatures indexadas.
    pub fn len(&self) -> usize {
        self.creature_chunk.len()
    }

    /// Numero de chunks ativos.
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_insert_and_get() {
        let mut idx = SpatialIndex::new();
        let pos = Position::new(100, 200, 7);
        idx.insert(1, &pos);
        idx.insert(2, &pos);

        let nearby = idx.get_in_range(&pos, 16, 16);
        assert!(nearby.contains(&1));
        assert!(nearby.contains(&2));
        assert_eq!(idx.len(), 2);
    }

    #[test]
    fn test_remove() {
        let mut idx = SpatialIndex::new();
        let pos = Position::new(100, 200, 7);
        idx.insert(1, &pos);
        idx.remove(1);

        let nearby = idx.get_in_range(&pos, 16, 16);
        assert!(nearby.is_empty());
        assert_eq!(idx.len(), 0);
    }

    #[test]
    fn test_update_same_chunk() {
        let mut idx = SpatialIndex::new();
        let pos1 = Position::new(100, 200, 7);
        let pos2 = Position::new(101, 200, 7); // Mesmo chunk
        idx.insert(1, &pos1);
        idx.update(1, &pos1, &pos2);

        assert_eq!(idx.len(), 1);
        assert_eq!(idx.chunk_count(), 1);
    }

    #[test]
    fn test_update_different_chunk() {
        let mut idx = SpatialIndex::new();
        let pos1 = Position::new(10, 10, 7); // Chunk (0, 0, 7)
        let pos2 = Position::new(100, 100, 7); // Chunk (3, 3, 7)
        idx.insert(1, &pos1);
        idx.update(1, &pos1, &pos2);

        let near_old = idx.get_in_range(&pos1, 5, 5);
        let near_new = idx.get_in_range(&pos2, 5, 5);
        assert!(near_old.is_empty());
        assert!(near_new.contains(&1));
    }

    #[test]
    fn test_range_query_cross_chunk() {
        let mut idx = SpatialIndex::new();
        // Creature no chunk (3, 6, 7) — pos (100, 200, 7)
        idx.insert(1, &Position::new(100, 200, 7));
        // Creature no chunk (3, 7, 7) — pos (100, 230, 7)
        idx.insert(2, &Position::new(100, 230, 7));

        // Busca com raio que cobre ambos chunks
        let nearby = idx.get_in_range(&Position::new(100, 215, 7), 10, 20);
        assert!(nearby.contains(&1));
        assert!(nearby.contains(&2));
    }

    #[test]
    fn test_different_floors() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(100, 100, 8));

        let floor7 = idx.get_in_range(&Position::new(100, 100, 7), 10, 10);
        let floor8 = idx.get_in_range(&Position::new(100, 100, 8), 10, 10);
        assert_eq!(floor7.len(), 1);
        assert_eq!(floor8.len(), 1);
        assert!(floor7.contains(&1));
        assert!(floor8.contains(&2));
    }

    // ── Sessao 35c: novos testes ────────────────────────────────────────

    #[test]
    fn test_duplicate_insert_no_double_entry() {
        // Simulando race de duplicate-login: insert mesmo id em pos diferentes
        let mut idx = SpatialIndex::new();
        let pos1 = Position::new(10, 10, 7);
        let pos2 = Position::new(100, 100, 7);
        idx.insert(1, &pos1);
        idx.insert(1, &pos2); // re-insert, deve mover sem duplicar

        assert_eq!(idx.len(), 1);
        // Nao deve aparecer no chunk antigo
        let near_old = idx.get_in_range(&pos1, 5, 5);
        let near_new = idx.get_in_range(&pos2, 5, 5);
        assert!(near_old.is_empty());
        assert_eq!(near_new.len(), 1);
        assert!(near_new.contains(&1));
    }

    #[test]
    fn test_chunk_boundary_query() {
        let mut idx = SpatialIndex::new();
        // Chunks size = 16 → tile (15,15) = chunk(0,0); tile(16,16) = chunk(1,1)
        idx.insert(1, &Position::new(15, 15, 7));
        idx.insert(2, &Position::new(16, 16, 7));

        // Buscar pos (15,15) com raio 1 deve pegar ambos
        let near = idx.get_in_range(&Position::new(15, 15, 7), 1, 1);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
    }

    #[test]
    fn test_multifloor_surface() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 0));
        idx.insert(2, &Position::new(100, 100, 7));
        idx.insert(3, &Position::new(100, 100, 9)); // underground +2 (incluido)
        idx.insert(4, &Position::new(100, 100, 10)); // fora (z=7 → max=9)

        // Surface boundary (z=7) → ve 0..=9 conforme C++ branch.
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 7), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
        assert!(near.contains(&3), "z=7 deveria incluir z=9 (surface boundary 0..=9)");
        assert!(!near.contains(&4), "z=7 nao deveria incluir z=10");
    }

    #[test]
    fn test_multifloor_underground() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 8));
        idx.insert(2, &Position::new(100, 100, 10));
        idx.insert(3, &Position::new(100, 100, 13)); // fora do raio

        // Underground center (z=10) → ve 8..=12
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 10), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
        assert!(!near.contains(&3));
    }

    #[test]
    fn test_cache_invalidated_on_mutation() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));

        // Primeiro lookup popula cache
        let before = idx.get_in_range_cached(&Position::new(100, 100, 7), 10, 10);
        assert_eq!(before.len(), 1);

        // Insert nova creature → cache invalidado
        idx.insert(2, &Position::new(100, 100, 7));
        let after = idx.get_in_range_cached(&Position::new(100, 100, 7), 10, 10);
        assert_eq!(after.len(), 2);
    }

    #[test]
    fn test_chunk_count_tracks_active() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(0, 0, 7));
        idx.insert(2, &Position::new(100, 100, 7));
        assert_eq!(idx.chunk_count(), 2);

        // Remove 1 → chunk fica vazio e e removido
        idx.remove(1);
        assert_eq!(idx.chunk_count(), 1);
        idx.remove(2);
        assert_eq!(idx.chunk_count(), 0);
    }

    // ── Fase 9r: ampliacao de coverage ─────────────────────────────────

    #[test]
    fn test_new_index_is_empty() {
        let idx = SpatialIndex::new();
        assert_eq!(idx.len(), 0);
        assert_eq!(idx.chunk_count(), 0);
        assert!(idx.get_in_range(&Position::new(100, 100, 7), 10, 10).is_empty());
    }

    #[test]
    fn test_remove_nonexistent_no_panic() {
        let mut idx = SpatialIndex::new();
        idx.remove(99); // sem panic
        assert_eq!(idx.len(), 0);
    }

    #[test]
    fn test_remove_then_insert_same_id() {
        let mut idx = SpatialIndex::new();
        let pos = Position::new(50, 50, 7);
        idx.insert(1, &pos);
        idx.remove(1);
        idx.insert(1, &pos);
        assert_eq!(idx.len(), 1);
        let near = idx.get_in_range(&pos, 5, 5);
        assert_eq!(near.len(), 1);
        assert!(near.contains(&1));
    }

    #[test]
    fn test_get_at_chunk_returns_creatures_in_chunk() {
        let mut idx = SpatialIndex::new();
        // Mesmo chunk: chunk_size=16 → tile (0..16, 0..16) = chunk(0,0)
        idx.insert(1, &Position::new(5, 5, 7));
        idx.insert(2, &Position::new(10, 10, 7));
        // Chunk diferente
        idx.insert(3, &Position::new(20, 20, 7));

        let at = idx.get_at_chunk(&Position::new(7, 7, 7));
        assert_eq!(at.len(), 2);
        assert!(at.contains(&1));
        assert!(at.contains(&2));
        assert!(!at.contains(&3));
    }

    #[test]
    fn test_get_at_chunk_empty_returns_empty() {
        let idx = SpatialIndex::new();
        let at = idx.get_at_chunk(&Position::new(100, 100, 7));
        assert!(at.is_empty());
    }

    #[test]
    fn test_update_to_same_position_idempotent() {
        let mut idx = SpatialIndex::new();
        let pos = Position::new(100, 100, 7);
        idx.insert(1, &pos);
        idx.update(1, &pos, &pos);
        assert_eq!(idx.len(), 1);
        assert_eq!(idx.chunk_count(), 1);
    }

    #[test]
    fn test_update_across_floors() {
        let mut idx = SpatialIndex::new();
        let p1 = Position::new(100, 100, 7);
        let p2 = Position::new(100, 100, 8);
        idx.insert(1, &p1);
        idx.update(1, &p1, &p2);
        // Agora so existe em z=8
        assert!(idx.get_in_range(&p1, 5, 5).is_empty());
        let near = idx.get_in_range(&p2, 5, 5);
        assert!(near.contains(&1));
    }

    #[test]
    fn test_clear_cache_empties_cache() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        // popula cache
        let _ = idx.get_in_range_cached(&Position::new(100, 100, 7), 10, 10);
        // limpar manualmente
        idx.clear_cache();
        // proxima leitura ainda funciona (recompute)
        let after = idx.get_in_range_cached(&Position::new(100, 100, 7), 10, 10);
        assert_eq!(after.len(), 1);
    }

    #[test]
    fn test_cached_returns_same_result_as_uncached() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(110, 110, 7));
        let center = Position::new(105, 105, 7);

        let mut uncached = idx.get_in_range(&center, 10, 10);
        uncached.sort();
        let mut cached = idx.get_in_range_cached(&center, 10, 10);
        cached.sort();
        assert_eq!(uncached, cached);
    }

    #[test]
    fn test_cached_multifloor_returns_same_as_uncached() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 0));
        idx.insert(2, &Position::new(100, 100, 7));
        let center = Position::new(100, 100, 7);

        let mut uncached = idx.get_in_range_multifloor(&center, 5, 5);
        uncached.sort();
        let mut cached = idx.get_in_range_multifloor_cached(&center, 5, 5);
        cached.sort();
        assert_eq!(uncached, cached);
    }

    #[test]
    fn test_cache_invalidated_on_remove() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(100, 100, 7));
        let center = Position::new(100, 100, 7);
        assert_eq!(idx.get_in_range_cached(&center, 5, 5).len(), 2);
        idx.remove(1);
        // Cache invalidated → segunda leitura reflete remocao
        assert_eq!(idx.get_in_range_cached(&center, 5, 5).len(), 1);
    }

    #[test]
    fn test_cache_invalidated_on_update() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        let center = Position::new(100, 100, 7);
        assert_eq!(idx.get_in_range_cached(&center, 5, 5).len(), 1);
        // Move para longe
        idx.update(1, &Position::new(100, 100, 7), &Position::new(500, 500, 7));
        assert_eq!(idx.get_in_range_cached(&center, 5, 5).len(), 0);
    }

    #[test]
    fn test_get_in_range_zero_radius_returns_only_same_chunk() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(120, 120, 7));
        // Raio 0: cobre apenas chunk de center
        let near = idx.get_in_range(&Position::new(100, 100, 7), 0, 0);
        assert!(near.contains(&1));
        assert!(!near.contains(&2));
    }

    #[test]
    fn test_get_in_range_negative_radius_returns_empty() {
        // Surpresa documentada: range_x negativo gera intervalo invertido em
        // chunks (min > max), entao o loop nao executa e o retorno e vazio.
        // Comportamento atual aceito (defensivo — caller passa raio positivo).
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(0, 0, 7));
        let near = idx.get_in_range(&Position::new(5, 5, 7), -100, -100);
        assert!(near.is_empty(), "range negativo deveria render conjunto vazio");
    }

    #[test]
    fn test_multifloor_underground_z_15_clamps_to_15() {
        // z=15 (max) e z=14 sao incluidos no upper bound (z+2 saturated to 15)
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 15));
        idx.insert(2, &Position::new(100, 100, 13));
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 15), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
    }

    #[test]
    fn test_multifloor_z_8_underground_window() {
        // z=8 underground → window (8-2..=8+2) = 6..=10. NOTE: 6 e 7 estao
        // tecnicamente em surface → ainda incluidos pelo window underground.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 6));
        idx.insert(2, &Position::new(100, 100, 8));
        idx.insert(3, &Position::new(100, 100, 10));
        idx.insert(4, &Position::new(100, 100, 11)); // fora
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 8), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
        assert!(near.contains(&3));
        assert!(!near.contains(&4));
    }

    #[test]
    fn test_multifloor_surface_excludes_underground() {
        let mut idx = SpatialIndex::new();
        for z in 0u8..=15 {
            idx.insert(z as u32 + 1, &Position::new(100, 100, z));
        }
        // z=0 cai no ramo "z < SURFACE_LAYER - 1" → janela 0..=7.
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 0), 5, 5);
        for z in 0u8..=7 {
            assert!(near.contains(&(z as u32 + 1)), "z={z} deveria ser visivel");
        }
        for z in 8u8..=15 {
            assert!(!near.contains(&(z as u32 + 1)), "z={z} nao deveria ser visivel");
        }
    }

    #[test]
    fn test_many_inserts_then_remove_all() {
        let mut idx = SpatialIndex::new();
        for i in 0..100u32 {
            idx.insert(i, &Position::new(100 + (i as u16 % 10), 100, 7));
        }
        assert_eq!(idx.len(), 100);
        for i in 0..100u32 {
            idx.remove(i);
        }
        assert_eq!(idx.len(), 0);
        assert_eq!(idx.chunk_count(), 0);
    }

    #[test]
    fn test_chunk_size_boundary_15_vs_16() {
        // Chunks: tile x=15 → cx=0; tile x=16 → cx=1
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(15, 0, 7));
        idx.insert(2, &Position::new(16, 0, 7));
        let chunks_at_15 = idx.get_at_chunk(&Position::new(15, 0, 7));
        let chunks_at_16 = idx.get_at_chunk(&Position::new(16, 0, 7));
        assert_eq!(chunks_at_15.len(), 1);
        assert_eq!(chunks_at_16.len(), 1);
        assert!(chunks_at_15.contains(&1));
        assert!(chunks_at_16.contains(&2));
    }

    #[test]
    fn test_get_in_range_returns_unique_creatures() {
        // Creature aparece exatamente uma vez por (chunk, id), entao mesmo
        // que chunks sobreponham consultas, cada id aparece uma vez.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        let near = idx.get_in_range(&Position::new(100, 100, 7), 50, 50);
        let count_of_1 = near.iter().filter(|&&c| c == 1).count();
        assert_eq!(count_of_1, 1);
    }

    #[test]
    fn test_update_creature_not_in_index_inserts_at_new_chunk() {
        // update para id nao indexado: tenta remover do old (no-op) e adiciona
        // ao new. Resulta em insert silencioso.
        let mut idx = SpatialIndex::new();
        let new_pos = Position::new(100, 100, 7);
        idx.update(99, &Position::new(0, 0, 7), &new_pos);
        // Implementacao adiciona no new_pos mesmo sem registro previo
        let near = idx.get_in_range(&new_pos, 5, 5);
        assert!(near.contains(&99));
    }

    #[test]
    fn test_chunk_emptied_after_remove_disappears() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        assert_eq!(idx.chunk_count(), 1);
        idx.remove(1);
        // Chunk vazio removido
        assert_eq!(idx.chunk_count(), 0);
        let after = idx.get_at_chunk(&Position::new(100, 100, 7));
        assert!(after.is_empty());
    }

    #[test]
    fn test_duplicate_insert_same_chunk_keeps_one_entry() {
        // Re-insert no mesmo chunk: nao gera duplicate, len=1.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(1, &Position::new(101, 101, 7)); // mesmo chunk
        assert_eq!(idx.len(), 1);
        // E um unico item no chunk
        let at = idx.get_at_chunk(&Position::new(100, 100, 7));
        assert_eq!(at.len(), 1);
    }

    #[test]
    fn test_multiple_floors_insert_and_count() {
        let mut idx = SpatialIndex::new();
        for z in 0u8..=7 {
            idx.insert(z as u32 + 1, &Position::new(100, 100, z));
        }
        // 8 chunks distintos (1 per floor)
        assert_eq!(idx.chunk_count(), 8);
        assert_eq!(idx.len(), 8);
    }

    #[test]
    fn test_spatial_index_default_via_new() {
        // Sanity de constructor.
        let idx = SpatialIndex::new();
        assert_eq!(idx.len(), 0);
        assert_eq!(idx.chunk_count(), 0);
    }

    #[test]
    fn test_get_in_range_cross_floor_excluded() {
        // get_in_range (sem multifloor) NAO atravessa floors.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(100, 100, 8));
        let near = idx.get_in_range(&Position::new(100, 100, 7), 50, 50);
        assert!(near.contains(&1));
        assert!(!near.contains(&2));
    }

    #[test]
    fn test_huge_range_covers_far_chunks() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(2000, 2000, 7));
        // Raio enorme cobre ambos chunks distantes
        let near = idx.get_in_range(&Position::new(100, 100, 7), 4000, 4000);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
    }

    // ── Regression: z=6/z=7 surface-boundary windows replicam C++ ────────

    #[test]
    fn test_multifloor_z_6_includes_through_z_8() {
        // C++ ramo z == SURFACE_LAYER - 1 (z=6) → janela 0..=8.
        // Antes Rust tratava z<=7 como (0,7), perdendo z=8.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 0));
        idx.insert(2, &Position::new(100, 100, 6));
        idx.insert(3, &Position::new(100, 100, 8));
        idx.insert(4, &Position::new(100, 100, 9));
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 6), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
        assert!(near.contains(&3), "z=6 deveria ver z=8 (boundary 0..=8)");
        assert!(!near.contains(&4), "z=6 nao deveria ver z=9");
    }

    #[test]
    fn test_multifloor_z_7_includes_through_z_9() {
        // C++ ramo z == SURFACE_LAYER (z=7) → janela 0..=9.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 0));
        idx.insert(2, &Position::new(100, 100, 7));
        idx.insert(3, &Position::new(100, 100, 9));
        idx.insert(4, &Position::new(100, 100, 10));
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 7), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
        assert!(near.contains(&3), "z=7 deveria ver z=9 (boundary 0..=9)");
        assert!(!near.contains(&4), "z=7 nao deveria ver z=10");
    }

    #[test]
    fn test_multifloor_z_5_uses_surface_window_only() {
        // C++ ramo z < SURFACE_LAYER - 1 (z<=5) → janela 0..=7.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 5));
        idx.insert(2, &Position::new(100, 100, 7));
        idx.insert(3, &Position::new(100, 100, 8));
        let near = idx.get_in_range_multifloor(&Position::new(100, 100, 5), 5, 5);
        assert!(near.contains(&1));
        assert!(near.contains(&2));
        assert!(!near.contains(&3), "z=5 nao deveria ver underground");
    }

    #[test]
    fn test_view_port_constants_match_cpp() {
        // C++ MAP_MAX_VIEW_PORT_X=11, MAP_MAX_VIEW_PORT_Y=11 (map_const.hpp:14-15).
        assert_eq!(MAX_VIEW_PORT_X, 11);
        assert_eq!(MAX_VIEW_PORT_Y, 11);
        assert_eq!(MAP_INIT_SURFACE_LAYER, 7);
        assert_eq!(MAP_LAYER_VIEW_LIMIT, 2);
        assert_eq!(MAP_MAX_LAYERS, 16);
    }

    #[test]
    fn test_get_in_range_default_uses_view_port_constants() {
        let mut idx = SpatialIndex::new();
        // Creature dentro do view-port C++ (±11 tiles).
        idx.insert(1, &Position::new(105, 105, 7));
        // Creature claramente fora (±20 tiles).
        idx.insert(2, &Position::new(125, 125, 7));
        let near = idx.get_in_range_default(&Position::new(100, 100, 7));
        assert!(near.contains(&1));
        assert!(!near.contains(&2));
    }

    #[test]
    fn test_get_in_range_multifloor_default_z_window() {
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 9));
        let near = idx.get_in_range_multifloor_default(&Position::new(100, 100, 7));
        assert!(near.contains(&1), "z=7 default multifloor deve ver z=9");
    }

    #[test]
    fn test_cache_keyed_by_radius() {
        // Lookups com raio diferente nao colidem no cache.
        let mut idx = SpatialIndex::new();
        idx.insert(1, &Position::new(100, 100, 7));
        idx.insert(2, &Position::new(110, 110, 7));
        let near_small = idx.get_in_range_cached(&Position::new(100, 100, 7), 1, 1);
        let near_large = idx.get_in_range_cached(&Position::new(100, 100, 7), 50, 50);
        // small so vê 1 (talvez nao 2); large vê ambos
        assert!(near_small.contains(&1));
        assert!(near_large.contains(&1));
        assert!(near_large.contains(&2));
    }
}
