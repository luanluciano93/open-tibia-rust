# items/ — Items, Containers, ItemType

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Sistema de items do servidor. **8.031 LOC, 11 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `item.rs` | 1.931 | `Item`: quantidade, atributos, dono, tier, encantamentos, decay |
| `item_type.rs` | 1.420 | `ItemType`: propriedades fixas; registros de escadas, portas e unique ids |
| `item_script.rs` | 410 | Blocos `script` e `augments` do `items.xml`, e o que os scripts registram |
| `item_stream.rs` | 460 | Itens em bytes: atributos das tabelas e `tile_store`, no formato do C++ |
| `container.rs` | 1.458 | `Container`, com `add_item` atomico |
| `abilities.rs` | 1.065 | `Abilities`: absorcao, atributos, skills, elementos |
| `description.rs` | 995 | Texto de olhar e da janela de inspecao |
| `classification.rs`, `store_category.rs`, `surprise_bags.rs` | 267 | Precos dos tiers; categorias da store inbox; `bags.xml` |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `item.rs` | `items/item.cpp` + `item.hpp` |
| `container.rs` | `items/containers/container.cpp` |
| `item_type.rs` | `items/items.cpp` (parte estatica) |
| `abilities.rs` | inline em `item.hpp` (Abilities struct) |

A logica de containers especiais (depot/inbox/mailbox/reward) C++ vive em
`items/containers/{depot,inbox,mailbox,rewards}/`. No Rust, esses comportamentos
estao em `game/` (`container_windows.rs`, `floor_takers.rs`, `rewards.rs`); `Container` aqui
e generico.

## Constantes & Limites

```rust
pub const MAX_ITEM_TIER: u8 = 10;
pub const MAX_IMBUEMENT_SLOTS: usize = 3;
pub const MAX_DECAY_DURATION_MS: i32 = 86_400_000;  // 24h
pub const MAX_FLUID_TYPE: u8 = 20;
// + MAX_CONTAINER_DEPTH em utils::constants
```

**Encantamentos** existem so nos atributos proprios `500`, `501` e `502`, como no Crystal. Use
`active_imbuement(slot)`, `active_imbuements()` e `imbuement_slot_count()`; nao escreva as chaves direto.

## Invariantes Importantes

1. **Logica de uso de items** vive em `game/item_system.rs`, NAO aqui.
2. **ItemType** vem de `appearances.dat` e `items.xml` (NAO items.otb).
3. **Decay** vive em `game/decay_system.rs`.
4. **`Container::add_item` e atomico**: se nao cabe, retorna `Err(ContainerFull)`
   sem mutar nada. Pre-check soma room dos partial stacks antes de chamar
   `merge_stacks`. Critico para evitar dup de gold/loot em fallback paths
   (bank withdraw, quick loot, trade).
5. **Item ownership**: persistir via `ItemAttribute::Owner`. Use os helpers
   `setOwner/getOwner/hasOwner/isOwner` — nao tocar o attribute direto.
6. **Tier maximum**: `MAX_ITEM_TIER` (10). Quadratic formulas
   (dodge/fatal/momentum/transcendence) tem UB para tier > 10.
7. **Slots de encantamento**: 0..3. Quantos o item tem vem do atributo `ImbuementSlot` ou do tipo.
8. **Formato em bytes** so em `item_stream.rs`: tabelas de itens, casas e scripts usam o mesmo codigo.
9. **Teleport destination**: usar `set_teleport_destination(x, y, z)` — valida
   `dest_z < 16` (mapa tem 16 floors).
10. **Unique ID**: usar `set_unique_id(uid)` — registra em `UNIQUE_ID_REGISTRY`
    e loga colisao.
11. **HitChance**: signed na boundary — serialize `(v as i8).to_le_bytes()`,
    unserialize `data[p] as i8`.
12. **UTF-8 invalido em strings** retorna parse error (nao `from_utf8_lossy`),
    igual ao `ATTR_READ_ERROR` do C++.
13. **Abilities::merge** usa `saturating_add` em todos os campos.
14. **`slot_position`** segue o C++: tudo que tem outro lugar tambem traz os bits das maos. Para saber se algo
    pode ser vestido use `Player::equip_check`, nunca `matches_inventory_slot`.

## LADDER_IDS / DOOR_IDS

`item_type.rs` mantem dois registries globais (`Mutex<Vec<u16>>`) populados
pelo `items.xml`, que carrega antes dos scripts Lua. API publica:

- `register_ladder_id(id)` / `register_door_id(id)` — idempotentes
- `is_ladder(id) -> bool`
- `get_ladder_ids() -> Vec<u16>` / `get_door_ids() -> Vec<u16>`

Mapeia C++ `Items::addLadderId()` / `Items::getLadders()`. Consumido por
`Game.getLadderIds()` em `lua/functions/game_functions.rs`.
