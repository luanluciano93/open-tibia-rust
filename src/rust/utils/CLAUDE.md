# utils/ — Utilidades Gerais

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Tipos basicos e constantes globais. 1.431 linhas em 3 arquivos.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `mod.rs` | 7 | Re-exports |
| `definitions.rs` | 1.053 | `Position`, `Direction`, helpers de geometria, conversoes de andar/direcao |
| `constants.rs` | 392 | Constantes globais (limits, magic numbers, sentinel values) |

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `definitions.rs` | `utils/tools.cpp` (parte) + `utils_definitions.hpp` |
| `constants.rs` | `game/game_definitions.hpp` + `items/items_definitions.hpp` (constantes) |

Rust tem menos LOC porque muito do `tools.cpp` C++ e desnecessario
(string handling, memory helpers, etc.).

## Tipos publicos chave

- `Position { x: u16, y: u16, z: u8 }` — coordenadas no mapa (ate 65535x65535x16).
- `Direction` — enum com 8 direcoes (N/E/S/W + 4 diagonais).
- Helpers `is_diagonal`, `direction_to`, `position_offset`, `chebyshev_distance`.

## Constantes notaveis

- `MAX_CONTAINER_DEPTH` — limite de aninhamento de containers (importado por `items/container.rs`).
- Limites de mapa: `MAP_MAX_LAYERS = 16`, `MAP_INIT_X/Y`, etc.
- Sentinels: `INVALID_POSITION`, posicoes especiais de inventario/depot.

## Invariantes

1. **Position::z**: 0..=15 (16 floors). Usar `MAP_MAX_LAYERS` (NAO hardcode 16).
2. **Direction**: cardinais primeiro (N=0, E=1, S=2, W=3), diagonais 4-7. Match
   exato com C++ `Direction` enum — usado em pacotes de rede.
3. **Sem dependencias circulares** — este modulo e folha. Outros modulos
   importam daqui, nunca o contrario.

## Status

- 100% do que outros modulos consomem (Position/Direction sao usados em todos
  os hot paths do servidor).
