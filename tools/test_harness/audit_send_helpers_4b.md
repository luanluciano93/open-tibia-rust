# Branch-coverage audit 4b — map/tile/item send helpers

**Data:** 2026-04-22 (sessao 29, batch 4b)
**Escopo:** map/tile/item S2C helpers em `src/rust/server/protocol/protocolgame/send.rs` vs `Updates/winter-update-2025/src/server/network/protocol/protocolgame.cpp`
**Objetivo:** encontrar bugs de protocolo byte-level que o cross-val nao pega porque goldens nao exercitam as branches divergentes.

---

## Resumo

| Severidade | Ocorrencias | Aplicado inline | Listado so (refactor > 50 LOC) |
|-----------:|:-----------:|:---------------:|:------------------------------:|
| Critico (byte-level) | 1 | 1 | 0 |
| Medio (semanticamente errado em edge-cases) | 2 | 0 | 2 |
| Baixo (simplificacao que funciona na pratica) | 3 | 0 | 3 |
| Equivalente (forma diferente, bytes identicos) | 2 | — | — |

---

## CRITICO 1 — `add_item_with_item` envia `duration` em ms ao inves de segundos (FIX aplicado)

**Helper:** `add_item_with_item` em `send.rs:5510`
**C++:** `ProtocolGame::AddItem(msg, item)` em `protocolgame.cpp:549-556`
**Opcodes afetados:** 0x78 (inventory set), 0x70/0x71 (container add/update), 0x6A/0x6B (tile add/update), 0x69 (tile re-sync), qualquer helper que serialize `Item` via `add_item_with_item`.

### Antes (Rust — errado)

```rust
if flags.expire || flags.expire_stop || flags.clock_expire {
    let decay = if item.duration > 0 {
        item.duration as u32  // <-- item.duration esta em MS
    } else {
        ... it.decay_time  // <-- it.decay_time esta em SEGUNDOS (appearances.dat)
    };
    msg.write_u32(decay);   // <-- mistura ms e segundos
    let max_decay = ... it.decay_time;   // segundos
    msg.write_u8(if decay >= max_decay && max_decay > 0 { 0x01 } else { 0x00 });
    //             ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
    //   decay(ms) >= max_decay(s) = quase sempre true se duration != 0
}
```

### C++ referencia

```cpp
if (it.expire || it.expireStop || it.clockExpire) {
    if (item->hasAttribute(ItemAttribute_t::DURATION)) {
        msg.add<uint32_t>(item->getDuration() / 1000);
        msg.addByte((item->getDuration() / 1000) == it.decayTime ? 0x01 : 0x00);
    } else {
        msg.add<uint32_t>(it.decayTime);
        msg.addByte(0x01);
    }
}
```

### Fix

```rust
if flags.expire || flags.expire_stop || flags.clock_expire {
    let max_decay_secs = ... it.decay_time;
    let decay_secs = if item.duration > 0 {
        (item.duration as u32) / 1000   // ms -> s
    } else {
        max_decay_secs
    };
    msg.write_u32(decay_secs);
    msg.write_u8(if decay_secs == max_decay_secs && max_decay_secs > 0 { 0x01 } else { 0x00 });
}
```

### Impacto

Qualquer item com `expire`/`expireStop`/`clockExpire` flag (potions temporarias, items com timer, etc) enviava duration em milissegundos (ex.: 60000 para 60s). O client provavelmente exibe tempo em segundos — usuario ve "60000 segundos restantes" no tooltip. `brand-new` byte tambem estava quase sempre errado (mostrando item como novo quando estava sendo decaiado). Bug nao pego pelo cross-val porque os goldens atuais nao serializam items com duration ativa.

---

## MEDIO 1 — `send_container` hardcoda `isMovable=1, getHoldingPlayer=1` (nao aplicado — requer refactor)

**Helper:** `send_container` em `send.rs:1353-1388`
**C++:** `sendContainer` em `protocolgame.cpp:5239-5249`

```rust
// Rust (hardcoded):
msg.write_u8(0x01); // isMovable — default true
msg.write_u8(0x01); // getHoldingPlayer — default true
```

```cpp
// C++ (dinamico):
if (container->isMovable()) { msg.addByte(1); } else { msg.addByte(0); }
if (container->getHoldingPlayer()) { msg.addByte(1); } else { msg.addByte(0); }
```

**Impacto:** Containers estaticos (depot_chest, browse_field em tile, store inbox fora do player) serao enviados como `isMovable=1` — client pode mostrar opcao "arrastar" que nao funciona server-side. Nao fatal. Fix requer:
1. Adicionar `is_movable: bool` + `is_holding_player: bool` aos parametros.
2. Atualizar ~15 callers em `game.rs`, `item_system.rs`, `depot.rs`, etc.

Total > 50 LOC — **nao aplicado, listar para sessao dedicada.**

---

## MEDIO 2 — `get_tile_description_for_viewer` nao chama `checkCreatureAsKnown` (nao aplicado — requer refactor)

**Helper:** `get_tile_description_for_viewer` em `send.rs:5722-5784`
**C++:** `GetTileDescription` em `protocolgame.cpp:1616-1620`

```rust
// Rust: sempre envia como "unknown"
add_creature(msg, c, false, 0);
```

```cpp
// C++:
bool known; uint32_t removedKnown;
checkCreatureAsKnown(creature->getID(), known, removedKnown);
AddCreature(msg, creature, known, removedKnown);
```

**Impacto:** Toda criatura enviada via `sendMapDescription` (login, teleport, floor change que re-serializa stripe) e via `sendUpdateTile` e enviada com opcode `0x61` (unknown) + lookType/outfit/attrs completos ao inves de `0x62` (known) + apenas creature_id. Isso gasta ~30 bytes a mais por criatura vs comportamento C++ — em stripe com 50 criaturas sao ~1.5KB extras.

Funcional sem problemas — client aceita conhecer criatura de novo. Mas com cap de 1300 known creatures no client, em sessoes longas o overflow pode causar behavior indeterminado.

Fix requer: passar `&mut HashSet<CreatureId>` do ProtocolGame atraves da cadeia `get_tile_description` -> `add_creature` e chamar logica equivalente. Impacto em `send_update_tile`, `send_move_up_creature`, `send_move_down_creature`, `get_floor_description_with_offset`, `write_tile_at`, etc. — **refactor > 100 LOC listado.**

---

## BAIXO 1 — `add_item_with_item` nao escreve tipo especial de container (listar)

**Helper:** `add_item_with_item` em `send.rs:5510-5605`
**C++:** `ProtocolGame::AddItem(msg, item)` em `protocolgame.cpp:481-510`

Rust sempre escreve `0x00` (ContainerSpecial_t::None) para qualquer container. C++ tem 5 tipos com payloads diferentes:
- `LootHighlight` — nenhum byte extra
- `Manager` — `u32 lootFlags + u32 obtainFlags`
- `ContentCounter` — `u32 ammoTotal`
- `QuiverLoot` — `u32 lootFlags + u32 ammoTotal + u32 obtainFlags`
- `None` — nenhum byte extra

**Impacto:** Quivers (com setas/bolts) e managed loot containers exibirao contadores/badges zerados no client. Nao crasha, mas degrada UX. Nao-trivial — requer conhecer `Container.special_category()` + `object_category_flags()` que nao existem hoje em Rust.

## BAIXO 2 — `add_item` (variant "by id") ignora `count` para stackable (listar)

**Helper:** `add_item` em `send.rs:5422-5505`
**C++:** `ProtocolGame::AddItem(msg, id, count, tier)` em `protocolgame.cpp:378-444`

Rust `add_item(item_id)` escreve `count=1`, `tier=0` fixos. Existe variante `add_item_with_count(id, count, tier)` e `add_item_with_item(item)` — porem alguns callers de `add_item(msg, id)` serializam stackables (gold, mana potion) sempre com count=1. Ex.: `send_container` chamado com `Vec<u16>` de items, usa `add_item`. `sendBrowseField` em C++ serializa com dados reais.

Busca revelou que `send_container` atual soh passa `item_id` — perde contagem.

**Impacto:** Containers abertos via `send_container` (browse field, depot search results) com items stackable mostram count=1 mesmo para pilhas. Nao fatal mas incorreto. Refactor: `send_container` precisa receber `&[ItemRef]` ou `&[(u16, u8, u8)]` (id, count, tier). **Listar.**

## BAIXO 3 — `send_item_inspection` escreve `0x01` hardcoded para "item count" (listar)

**Helper:** `send_item_inspection` em `send.rs:3923`
**C++:** `sendItemInspection` em `protocolgame.cpp:2304-2313`

Rust:
```rust
msg.write_u8(0x01); // item count
msg.write_string(item_name);
add_item(msg, item_id);
```

C++:
```cpp
msg.addByte(0x01);
if (item) {
    msg.addString(item->getName());
    AddItem(msg, item);
} else {
    msg.addString(it.name);
    AddItem(msg, it.id, itemCount, 0);  // <-- usa itemCount parameter
}
```

Rust sempre usa `add_item(id)` (count=1). Isso esta ok quando passed item tem `upgradeable=false` e nao e stackable, mas items com tier > 0 ou count > 1 virao sem tier/count na inspecao. **Fix requer receber `item: Option<&Item>` + `count: u8` + `tier: u8` — listar.**

---

## EQUIVALENTES (diferenca so na forma, bytes identicos)

### EQ 1 — `GetFloorDescription` skip encoding

C++ verifica `skip == 0xFE` antes de `++skip`. Rust incrementa primeiro e verifica `*skip == 0xFF`. Ambos emitem `0xFF 0xFF` apos 255 tiles vazios consecutivos.

### EQ 2 — `write_tile_at` vs C++ usa `canSee` guard

Rust nao tem `canSee` guard no helper mas todos os callers (send_add_tile_item, send_update_tile, etc.) ja sao guardados pelos callers C++-side. Por inspecao, os callers Rust tb guardam via `world.positions[]` lookup e pre-flush. Ok na pratica.

---

## Fixes aplicados neste batch

- `send.rs:5559-5579` — `add_item_with_item` agora converte `item.duration` de ms para segundos antes de serializar (CRITICO 1). Corrige brand-new byte tambem.

## Backlog para sessoes futuras

1. Refactor `send_container` para aceitar items com count/tier real.
2. Adicionar `ContainerSpecial_t` serialization no `add_item_with_item`.
3. Thread `knownCreatureSet` atraves de `get_tile_description_*`.
4. Parametros `is_movable`/`is_holding_player` em `send_container`.
5. `send_item_inspection` aceitar `Option<&Item>` + count + tier.
