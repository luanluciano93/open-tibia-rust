# io/ — Parsers de Arquivos (OTBM, XML, Appearances)

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Dados estaticos do mundo, itens e spawns, e os itens das casas. **7.733 LOC, 7 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `xml.rs` | 3.180 | `items.xml`, vocacoes, casas, montarias, roupas e outros XML | `io/fileloader.cpp` + parsers |
| `otbm.rs` | 2.077 | Mapa OTBM: tiles, itens, spawns, cidades, zonas, conteudo de containers | `io/iomap.cpp` + `map/mapcache.cpp` |
| `map_serialize.rs` | 323 | Itens das casas em `tile_store`, no formato do C++ | `io/iomapserialize.cpp` |
| `spawns.rs` | 1.219 | Spawns de monstros e NPCs | `spawn_monster.cpp` + `spawn_npc.cpp` |
| `appearances.rs` | 874 | `appearances.dat` (protobuf) | `items/items.cpp` |
| `text.rs` | 41 | Texto CP-1252, com limite de tamanho | — |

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

Items dentro de containers no map editor sao lidos recursivamente por `parse_nested_items` (`MAX_CONTAINER_DEPTH = 16`). Na carga ficam em
`Map::tile_item_contents`; depois do mapa e das casas, `Map::adopt_loaded_contents()` os transforma em itens completos
(`Map::ground_items`, ver `world/`).

Os bytes dos atributos de um item (casas, tabelas do jogador e scripts) sao lidos e escritos em `items/item_stream.rs`.

## Invariantes

1. **`appearances.dat`** (protobuf) e a fonte de visual data — items.otb NAO necessario.
2. **OTBM** e formato fixo do mapa — nao alterar parsing. ~18M tiles na inicializacao: cada area vai para o mapa assim
   que e lida (`load_area`), sem guardar a arvore inteira do arquivo.
3. **Rich OTBM attrs -> sidecar `TileItemExtras`**, nao adicionar campos a `TileItem` (~18M instances).
4. **Conteudo de container** segue o caminho de "Nested items"; nao ler `tile_item_contents` com o servidor no ar.
5. **CP-1252 decode obrigatorio** em strings OTBM/disco — `crate::io::text::decode_cp1252`. Lengths capadas em `MAX_OTBM_STRING_BYTES` / `MAX_TILE_TEXT_BYTES` (`u16::MAX`).
6. **Spawn radius default = 5 tiles** (Chebyshev), nao 1. Manter consistente com Tibia padrao.
7. **`apply_house_tile_store_rows`** loga `warn!` quando tile nao existe ou house_id mudou — nao silencioso.
8. **O que no C++ e regra de jogo dentro de `io/`** (bestiary, market, prey, bosstiary, tarefas) fica em `game/`.

## Gaps conhecidos

- **Podium attrs** (`ATTR_PODIUMOUTFIT`, mount visibility): nao em OTBM (serializados via PlayerInbox). Schema teria que estender se algum mapa trazer preset.

## Regras

1. **NAO alterar OTBM/XML schemas** — protocolo com editor de mapa fixo.
2. **Sidecar pattern** para campos opcionais raros — protege hot path.
3. **Bounds checking + erro propagado** em todo parser. Truncar mid-attr aborta o load com offset/posicao no erro.
