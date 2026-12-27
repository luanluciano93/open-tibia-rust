# items/ — Items, Containers, ItemType

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Sistema de items do servidor. 6.977 linhas em 5 arquivos.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `mod.rs` | 235 | Re-exports e enums compartilhados |
| `item.rs` | 3.039 | `Item` struct (id, count, attributes, owner, tier, imbuements, decay, teleport_dest, etc.) |
| `item_type.rs` | 1.229 | `ItemType` (propriedades estaticas), `LADDER_IDS`/`DOOR_IDS`/`UNIQUE_ID_REGISTRY` globais |
| `container.rs` | 1.414 | `Container` (items list, capacity, parent, depth) com `add_item` atomico |
| `abilities.rs` | 1.060 | `Abilities` struct (absorb/stats/skills/elements) com merge saturating |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `item.rs` | `items/item.cpp` + `item.hpp` |
| `container.rs` | `items/containers/container.cpp` |
| `item_type.rs` | `items/items.cpp` (parte estatica) |
| `abilities.rs` | inline em `item.hpp` (Abilities struct) |

A logica de containers especiais (depot/inbox/mailbox/reward) C++ vive em
`items/containers/{depot,inbox,mailbox,rewards}/`. No Rust, esses comportamentos
estao em `game/` (item_system, mailbox_system, reward_system) — `Container` aqui
e generico.

## Constantes & Limites

```rust
pub const MAX_ITEM_TIER: u8 = 10;
pub const MAX_IMBUEMENT_SLOTS: usize = 3;
pub const MAX_DECAY_DURATION_MS: i32 = 86_400_000;  // 24h
pub const MAX_FLUID_TYPE: u8 = 12;
// + MAX_CONTAINER_DEPTH em utils::constants
```

Reserved custom-attribute keys: `"500"`, `"501"`, `"502"`, `"mantra"` —
imbuement slots, NAO usar `custom_attributes.insert` direto.

## Invariantes Importantes

1. **Logica de uso de items** vive em `game/item_system.rs`, NAO aqui.
2. **ItemType** e carregado de `appearances.dat` (NAO items.otb).
3. **Decay** vive em `game/decay_system.rs`.
4. **`Container::add_item` e atomico**: se nao cabe, retorna `Err(ContainerFull)`
   sem mutar nada. Pre-check soma room dos partial stacks antes de chamar
   `merge_stacks`. Critico para evitar dup de gold/loot em fallback paths
   (bank withdraw, quick loot, trade).
5. **Item ownership**: persistir via `ItemAttribute::Owner`. Use os helpers
   `setOwner/getOwner/hasOwner/isOwner` — nao tocar o attribute direto.
6. **Tier maximum**: `MAX_ITEM_TIER` (10). Quadratic formulas
   (dodge/fatal/momentum/transcendence) tem UB para tier > 10.
7. **Imbuement slots**: 0..3, clampado em `get_imbuement/set_imbuement/clear_imbuement`.
8. **Reserved custom keys**: usar `set_custom_attribute(key, value)` que
   filtra `is_reserved_custom_key` antes de inserir.
9. **Teleport destination**: usar `set_teleport_destination(x, y, z)` — valida
   `dest_z < 16` (mapa tem 16 floors).
10. **Unique ID**: usar `set_unique_id(uid)` — registra em `UNIQUE_ID_REGISTRY`
    e loga colisao.
11. **HitChance**: signed na boundary — serialize `(v as i8).to_le_bytes()`,
    unserialize `data[p] as i8`.
12. **UTF-8 invalido em strings** retorna parse error (nao `from_utf8_lossy`),
    matchando contrato C++ ATTR_READ_ERROR.
13. **Abilities::merge** usa `saturating_add` em todas arrays/scalars (i32/i16/u32).

## LADDER_IDS / DOOR_IDS

`item_type.rs` mantem dois registries globais (`Mutex<Vec<u16>>`) populados
pelo pre-scan `io/xml.rs::prescan_items_types()` antes dos scripts Lua
carregarem. API publica:

- `register_ladder_id(id)` / `register_door_id(id)` — idempotentes
- `is_ladder(id) -> bool`
- `get_ladder_ids() -> Vec<u16>` / `get_door_ids() -> Vec<u16>`

Mapeia C++ `Items::addLadderId()` / `Items::getLadders()`. Consumido por
`Game.getLadderIds()` em `lua/functions/game_functions.rs`.

## Status

- Item core: completo (serialize/unserialize, attrs, tier, imbuements, owner, teleport, decay).
- Container: generico funcional com depth limit + atomico.
- ItemType: carrega de appearances.dat + merge XML overrides.
- Abilities: completo com merge saturating.
- Containers especiais (depot/inbox/mailbox/reward) ficam em `game/`.
- Weapons: sem classe separada; formulas estao em `combat/` e `game/combat_system.rs`.
