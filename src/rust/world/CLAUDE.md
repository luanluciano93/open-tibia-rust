# world/ — Mapa, Tiles, Pathfinding, Houses

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Representacao do mundo. **5.032 LOC, 7 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `map.rs` | 987 | `Map`: tiles, zonas, waypoints e atributos raros dos itens do mapa |
| `tile_store.rs` | 183 | `TileStore`: onde os tiles ficam, em setores de 16x16 |
| `tile.rs` | 1.771 | `Tile`: chao, itens, criaturas e `TILESTATE_*` |
| `ground_items.rs` | 355 | Itens do chao que precisam de estado: conteudo, atributos, tier |
| `pathfinding.rs` | 1.069 | A* em um andar e entre andares |
| `house.rs` | 651 | `House` e `HouseMap` |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `map.rs` | `map/map.cpp` + `map/zones/zones.cpp` |
| `tile_store.rs` | `map/mapcache.hpp` (setores) |
| `tile.rs` | `items/tile.cpp` |
| `pathfinding.rs` | `map/utils/astarnodes.hpp` + combat pathfinding |
| `house.rs` | `map/house/house.cpp` (struct apenas — logica em `game/house_system.rs`) |

## API & Conceitos chave

### Tile state (tile.rs)

- Constantes `TILESTATE_*` (24 bitflags) + enum `ZoneType`. Match 1:1 com
  `items/items_definitions.hpp` C++.
- `Tile::tilestate() -> u32` — agrega `TileFlags` + contribuicoes dos items
  (teleport, magic field, mailbox, trashholder, bed, block_solid, block_path,
  floor change). Mirror C++ `Tile::setTileFlags`/`hasFlag`.
- `Tile::has_flag(flag)`, `get_zone_type()` (Protection > NoPvp > Pvp > NoLogout > Normal).
- Accessors: `get_top_item_idx`, `get_top_down_item_idx`, `get_teleport_item_idx`,
  `get_bed_item_idx`, `get_trash_holder_idx`, `get_mailbox_idx`, `get_door_item_idx`.
- `get_item_count_by_id(id, subtype)`, `has_height(n)`, `is_movable_blocking()`,
  `has_harmful_field()`.

### Onde os tiles ficam (tile_store.rs)

- Andar -> regiao -> setor de 16x16 -> tile, tudo por indice, sem hash. So existem setores com tiles.
- O resto do codigo usa `Map::get_tile`, `get_tile_mut`, `set_tile`, `get_or_create_tile` e `tiles()`.
- `Map::tiles()` passa por 18 milhoes de tiles: so na partida. Para uma area, `get_tiles_in_range`.

### Map (map.rs)

- `Map::tile_item_extras: FxHashMap<(x,y,z,idx), TileItemExtras>` — sidecar para
  atributos ricos (teleport_dest, depot_id, charges, duration). Mantem
  `TileItem` pequeno (hot path com 18M tiles).
- Zonas: `Map::zones` (forward) + `Map::tile_zones` (reverse). API:
  `add_tile_to_zone`, `remove_tile_from_zone`, `zones_for_tile`,
  `tile_in_zone`, `zone_count`, `refresh_zones(pos)` (rebuild reverse index).
- Waypoints: `Map::waypoints: FxHashMap<String, Position>` + `set_waypoint`,
  `get_waypoint`, `remove_waypoint`.
- `get_surrounding_tiles(pos) -> Vec<&Tile>` — 8 vizinhos no mesmo andar.

### Itens com estado no chao (ground_items.rs)

- `Map::ground_items` guarda o `Item` inteiro (conteudo, atributos, tier) dos itens do chao que precisam
  dele; `TileItem.slot` aponta para la. Item simples continua so `TileItem`.
- `Map::adopt_loaded_contents()` converte, na partida, o que o mapa e as casas trouxeram dentro de containers.

### Pathfinding (pathfinding.rs)

- `find_path` — A* single-floor com Chebyshev heuristic.
- `find_path_cross_floor` — quando `from.z != to.z`, busca uma stairs/hole/ramp
  no raio 24 tiles e retorna o caminho ate a tile de transicao. Caller avanca
  ate la, deixa o sistema de floor change teleportar, e reissue query no novo
  andar.
- **Corner-cut prevention**: diagonais sao bloqueadas quando ambas as cardinais
  adjacentes estao bloqueadas/off-map. Match C++ `Map::canWalkTo`.

### HouseXmlEntry (parser em `io/xml.rs`)

`House::exit_pos: Option<Position>` populado quando `entryx/y/z` triplo esta
presente E nao e todos zero (sentinel). Lua `house:getExitPosition()` cai no
town temple quando `None`.

## Invariantes

1. **18.2M tiles** carregados do OTBM em produção.
2. **Pathfinding cross-floor** retorna apenas o primeiro leg (ate a transicao);
   caller deve reissue.
3. **House logic real** vive em `game/house_system.rs` — aqui e so storage.
4. **Tile flags** (PZ, no-PvP, no-logout, etc.) carregados do OTBM + zonas dinamicas.
5. **Rich OTBM attrs** vao em `Map::tile_item_extras` — NAO adicionar campos
   a `TileItem` (hot path, 18M instances).
6. **Spectators cache** vive em `game/spatial_index.rs`, nao aqui (Rust separa
   visibility cache do storage; C++ mistura em `Map : MapCache`).
