# io/ — Parsers de Arquivos (OTBM, XML, Appearances)

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Carregamento de dados estaticos do mundo, monstros, NPCs, items + persistencia de tiles dirty / house items. **8.173 LOC, 8 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `xml.rs` | 2.448 | XML parser (monsters, NPCs, items, vocations) + `prescan_items_types` | `io/fileloader.cpp` + parsers diversos |
| `otbm.rs` | 1.964 | OTBM map loader (tiles, items, spawns, towns, zones, nested items) | `io/iomap.cpp` + `map/mapcache.cpp::BasicItem::readAttr` |
| `map_serialize.rs` | 1.522 | Save/load dirty tiles + house items + nested contents | `io/iomapserialize.cpp` |
| `spawns.rs` | 1.221 | Monster/NPC spawn loader (XML + radius defaults) | `io/iospawn.cpp` |
| `appearances.rs` | 764 | appearances.dat (protobuf) — visual data | (Rust-specific) |
| `weekly_tasks.rs` | 193 | XML weekly task definitions loader | `io/ioweeklytasks.cpp` (parcial — runtime em `creatures/player/systems/weekly_tasks.rs`) |
| `text.rs` | 41 | CP-1252 (Windows-1252) decoder, capped lengths | — |
| `mod.rs` | 20 | re-exports | — |

## OTBM attributes (`parse_item_attributes`)

Stream de atributos lidos por item (espelha `BasicItem::readAttr` em `src/map/mapcache.cpp:300`):

| Tag | Campo | Destino |
|-----|-------|---------|
| 0x04 ACTION_ID | `action_id` | `TileItem` |
| 0x05 UNIQUE_ID | `unique_id` | `TileItem` |
| 0x06 TEXT | text (CP-1252) | `TileItem::text` |
| 0x07 DESC | desc | consumido (ignorado) |
| 0x08 TELE_DEST | teleport dest | `TileItemExtras::teleport_dest` |
| 0x0A DEPOT_ID | depot id | `TileItemExtras::depot_id` |
| 0x0E HOUSEDOORID | door id | `TileItem::house_door_id` |
| 0x0F COUNT | subtype/count | `TileItem::subtype` |
| 0x10 DURATION | duration ms | `TileItemExtras::duration` |
| 0x11 DECAYING_STATE | — | consumido |
| 0x12 WRITTENDATE | — | consumido |
| 0x13 WRITTENBY | — | consumido |
| 0x14 SLEEPERGUID | — | consumido |
| 0x15 SLEEPSTART | — | consumido |
| 0x16 CHARGES | charges | `TileItemExtras::charges` |

Node `OTBM_TILE_ZONE (0x13)` carrega `u16 count` + `count * u16 zone_id` -> `Map::add_tile_to_zone`.

## Nested items

Items dentro de containers no map editor sao lidos recursivamente por `parse_nested_items` (`MAX_CONTAINER_DEPTH = 16`). Vivem em sidecar `Map::tile_item_contents: FxHashMap<(x,y,z,idx), Vec<NestedItem>>` — fora de `TileItem` para nao inflar o hot path (~18M tiles).

Persistencia em `map_serialize.rs` via flag `TILE_ITEM_FLAG_CONTENTS` (bit 2) + helpers `write_nested_items` / `read_nested_items`.

## Item attribute serialize (round-trip C++ `PropWriteStream`)

`Item::serialize_attr_canary` / `unserialize_attr_canary` cobrem 29+2 attributes incluindo:

- `ATTR_SPLASH` via `is_splash()` (separado de fluid_container; espelha `items.cpp:1355`)
- `ATTR_CUSTOM (41)`: `u64 size` + `{ string key, u8 tag, payload }[]` (tags 1=string, 2=int64, 3=double, 4=bool). Reserved keys (`mantra`, imbuement slots 500..502) NAO sao escritos aqui — tem path proprio.
- `ATTR_OBTAINCONTAINER (44)`: `u32` flags
- `ATTR_CUSTOM_ATTRIBUTES (37)` legacy aceito no unserialize (deprecated)

Lua binding `Item:unserializeAttributes(bytes) -> bool` (em `lua/functions/item_functions.rs`) carrega o blob de `player_rewards.attributes`. Detached userdata retorna `false`.

## Pre-scan items.xml (ordem de boot)

`prescan_items_types()` em `xml.rs` roda em `main.rs` ANTES de carregar Lua scripts: scan leve que captura `type="ladder"` + `type="door"` -> `items::item_type::LADDER_IDS` / `DOOR_IDS` (Mutex<Vec<u16>> globais). Scripts como `ladder_up.lua` chamam `Game.getLadderIds()` em load-time e cacheiam, entao o registry precisa estar populado.

`load_items_xml()` full roda depois normalmente.

## Invariantes

1. **`appearances.dat`** (protobuf) e a fonte de visual data — items.otb NAO necessario.
2. **OTBM** e formato fixo do mapa — nao alterar parsing. ~18M tiles na inicializacao.
3. **Rich OTBM attrs -> sidecar `TileItemExtras`**, nao adicionar campos a `TileItem` (~18M instances).
4. **Nested items -> `Map::tile_item_contents` sidecar**. Hidratacao lazy quando player abre tile container ainda NAO esta wired (gap conhecido — bag no chao aparece vazio apesar dos dados estarem em memoria).
5. **CP-1252 decode obrigatorio** em strings OTBM/disco — `crate::io::text::decode_cp1252`. Lengths capadas em `MAX_OTBM_STRING_BYTES` / `MAX_TILE_TEXT_BYTES` (`u16::MAX`).
6. **Spawn radius default = 5 tiles** (Chebyshev), nao 1. Manter consistente com Tibia padrao.
7. **`apply_house_tile_store_rows`** loga `warn!` quando tile nao existe ou house_id mudou — nao silencioso.
8. **Reorganizacao vs C++**: muita logica que em C++ esta em `io/` (bestiary, market, prey, bosstiary) foi movida para `game/advanced_systems.rs`. Nao e gap, e arquitetura.

## Gaps conhecidos

- **Nested items hydratation runtime**: dados carregam para `Map::tile_item_contents` mas nao populam `Container::items` quando player abre o tile.
- **Podium attrs** (`ATTR_PODIUMOUTFIT`, mount visibility): nao em OTBM (serializados via PlayerInbox). Schema teria que estender se algum mapa trazer preset.

## Regras

1. **NAO alterar OTBM/XML schemas** — protocolo com editor de mapa fixo.
2. **Sidecar pattern** para campos opcionais raros — protege hot path.
3. **Bounds checking + erro propagado** em todo parser. Truncar mid-attr aborta o load com offset/posicao no erro.
