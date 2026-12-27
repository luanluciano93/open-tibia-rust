# Branch-coverage audit 4d — cyclopedia/market/bestiary send helpers

**Data:** 2026-04-22 (sessao 29, batch 4d)
**Escopo:** helpers do cyclopedia (DA/DD), market (F6/F7/F8/F9), bestiary
(D5/D6/D7/D8/D9/B9), bosstiary (61/62/73/BD/E6), forge (86/88/89/8A), highscore
(B1) em `src/rust/server/protocol/protocolgame/send.rs`.
**Fonte C++:** `Updates/winter-update-2025/src/server/network/protocol/protocolgame.cpp`
**Meta:** >= 12 helpers auditados (auditados: 21).

---

## Resumo

| Severidade | Ocorrencias | Aplicado inline | Listado so |
|-----------:|:-----------:|:---------------:|:----------:|
| Critico (byte-level errado que cross-val nao pega) | 3 | 3 | 0 |
| Medio (divergencia tolerada, UX degradada) | 3 | 0 | 3 |
| Baixo (semantico) | 3 | 0 | 3 |
| Equivalentes | 12 | — | — |

**Fixes aplicados neste batch: 3.** Todos atacam bugs que produzem packet
malformado quando exercitado — cross-val atual nao pega porque os cases de
goldens nao abrem essas telas com payload denso (char inspection com HP > 65k,
market history enorme, cyclopedia offence/defence tabs).

---

## CRITICO 1 — `send_cyclopedia_character_offence_stats` enviava payload stub totalmente errado (FIX aplicado)

**Helper:** `send_cyclopedia_character_offence_stats` em `send.rs:4671`.
**C++:** `sendCyclopediaCharacterOffenceStats` em `protocolgame.cpp:4378-4557`.
**Opcode afetado:** 0xDA type 13.

### Antes (Rust — errado)

```rust
pub fn send_cyclopedia_character_offence_stats(msg: &mut OutputMessage) {
    msg.write_u8(0xDA);
    msg.write_u8(13);
    msg.write_u8(0x00); // no error
    msg.write_u16(0); // magic entries count        <-- INVENTADO
    msg.write_u8(0);  // healing entries count      <-- INVENTADO
    msg.write_u16(0); // experience entries count   <-- INVENTADO
}
```

C++ nao tem NENHUM desses campos. O payload real eh `addCyclopediaSkills x4`
(cada com 4-6 doubles), 4 doubles de onslaught, 1 double cleave, 7 u16 perfect
shot, 3 u16 flat damage, bloco de weapon (variavel). O client interpreta os 5
bytes de zero do stub como primeiros bytes de double/u16 e segue lendo lixo do
proximo pacote — UI trava ou renderiza dados aleatorios.

### Fix aplicado

```rust
pub fn send_cyclopedia_character_offence_stats(msg: &mut OutputMessage) {
    // Payload real em C++ eh denso. Stub com contagens zero NAO funciona.
    send_cyclopedia_character_no_data(msg, 13, 1);
}
```

Envia `0xDA 13 01` — error code 1 = "No data available at the moment", o client
exibe mensagem em vez de parsear lixo. Quando a implementacao real estiver
pronta, trocar por payload completo. **Listado para refactor dedicado.**

Mesma coisa aplicada a `send_cyclopedia_character_defence_stats` (DA type 14)
e `send_cyclopedia_character_misc_stats` (DA type 15) — payloads stub tambem
estavam inventados.

---

## CRITICO 2 — `send_market_browse_own_history` sem cap, client crash com historico grande (FIX aplicado)

**Helper:** `send_market_browse_own_history` em `send.rs:2970`.
**C++:** `sendMarketBrowseOwnHistory` em `protocolgame.cpp:5838-5886`.
**Opcode:** 0xF9 sub 0x01.

### Antes (Rust — sem cap)

```rust
msg.write_u32(buy_history.len() as u32);
for &(...) in buy_history { ... }
msg.write_u32(sell_history.len() as u32);
for &(...) in sell_history { ... }
```

### C++ referencia (cap dinamico)

```cpp
uint32_t buyOffersToSend = std::min<uint32_t>(
    buyOffers.size(), 810 + std::max<int32_t>(0, 810 - sellOffers.size()));
uint32_t sellOffersToSend = std::min<uint32_t>(
    sellOffers.size(), 810 + std::max<int32_t>(0, 810 - buyOffers.size()));
```

Total maximo ~1620 entries (se um lado tem 0, o outro pode ter 1620). Sem cap,
um player com historico gigante (ex.: bot de market) recebe packet de
megabytes, o client estoura buffer de decompressao zlib.

### Fix aplicado

Implementada a formula C++ com `saturating_sub` + `.take(cap)` no iter.

---

## CRITICO 3 — `send_cyclopedia_character_general_stats` sem clamp u16 em HP/Mana (FIX aplicado)

**Helper:** `send_cyclopedia_character_general_stats` em `send.rs:4141`.
**C++:** `sendCyclopediaCharacterGeneralStats` em `protocolgame.cpp:3789-3860`.
**Opcode:** 0xDA type 1.

### Antes (Rust)

```rust
msg.write_u32(creature.health.max(0) as u32);
msg.write_u32(creature.health_max.max(0) as u32);
msg.write_u32(creature.mana.max(0) as u32);
msg.write_u32(creature.mana_max.max(0) as u32);
```

### C++ referencia (clamp a 65535 dentro do u32)

```cpp
msg.add<uint32_t>(std::min<int32_t>(player->getHealth(), numeric_limits<uint16_t>::max()));
msg.add<uint32_t>(std::min<int32_t>(player->getMaxHealth(), numeric_limits<uint16_t>::max()));
```

**Impacto:** legacy quirk — apesar do campo ser 4 bytes, o valor e clamped a
0xFFFF no lado server. Player com HP > 65535 (builds endgame com Life Ring,
wheel HP bonus) teria cyclopedia general tab mostrando numero gigante no
Rust vs 65535 no C++. Como o client em si renderiza como u16, provavelmente
o overflow apresentava dados aleatorios.

### Fix aplicado

Helper `clamp_hpmana` aplicado nos 4 campos.

---

## MEDIO 1 — `send_monster_podium_window` formato errado para bestiary podium (NAO aplicado — helper nao e chamado)

**Helper:** `send_monster_podium_window` em `send.rs:4090`.
**C++:** `sendMonsterPodiumWindow` em `protocolgame.cpp:10347-10403`.
**Opcode:** 0xC2.

Rust sempre escreve 5 bytes extras (head/body/legs/feet/addons) por cada monstro.
C++ `sendPodiumDetails`:
- Se `!isBoss` (bestiary podium — `ITEM_PODIUM_*` exceto `PODIUM_OF_VIGOUR`):
  so `u16 raceId`.
- Se `isBoss`: `u16 raceId + string name + u16 lookType + 5 bytes outfit + mount`.

Rust tem um unico formato "boss-like". Se o helper for ativado para
bestiary, o client crasha porque recebe bytes a mais entre entries.

Tambem hardcoda `isBossPodium = 0x00`, `podiumVisible = 0x01`,
`hasBossSelected = 0x00`, `lookDirection = 0x02` — irreal se o item podium tem
boss selecionado.

**Status:** Helper nao eh chamado (`grep` mostra zero callsites). Fica como
zumbi. Quando for ligado, aplicar reescrita — **listado**. Opcodes 0xC2
atualmente vao via outro caminho em `game.rs` (ver `parseSetMonsterPodium`).

---

## MEDIO 2 — `send_bosstiary_slots` nao emite `sendBosstiarySlotsBytes` por slot

**Helper:** `send_bosstiary_slots` em `send.rs:4854`.
**C++:** `parseSendBosstiarySlots` em `protocolgame.cpp:10163-10296` +
helper `sendBosstiarySlotsBytes`.

Rust envia para slot 1: `isUnlocked(u8) + bossId(u32)`. Quando bossId != 0,
C++ adiciona `sendBosstiarySlotsBytes` com 6 campos (race, kill_count, bonus,
multiplier, inactive, remove_price). Rust pula esse bloco.

**Impacto:** players que tem boss assigned em slot 1 ou 2 verao o slot com
dados zerados (kill count = 0, sem bonus, sem cooldown). Nao crasha porque
bossId = 0 em ambos os slots do stub e o C++ tambem pula nesse caso.

**Status:** pre-condicao do stub eh `bossId = 0`. Quando implementar boss
tracking real, serializar sendBosstiarySlotsBytes. **Listar.**

---

## MEDIO 3 — `send_bestiary_charms` sem distincao unlocked/not-unlocked

**Helper:** `send_bestiary_charms` em `send.rs:3180`.
**C++:** `sendBestiaryCharms` em `protocolgame.cpp:3106-3178`.

C++ per-charm:
```cpp
if (charmUnlocked) {
    msg.addByte(tier);  // [0..3]
    if (raceId > 0) { addByte(1); add<u16>(raceId); add<u32>(removeCost); }
    else addByte(0);
} else {
    msg.addByte(0x00);  // tier default
    msg.addByte(0x00);  // hasRace = false
}
```

Rust assume que caller sempre passa `(id, tier, has_race, race_id, remove_cost)`
e serializa `tier + has_race + conditional`. Se charm nao unlocked, caller
precisa passar tier=0 + has_race=false para que os bytes fiquem iguais.
Semanticamente ok se caller cooperar. **Listar como wart.**

---

## BAIXO 1 — `send_cyclopedia_character_inspection` ordem de description diferente

Rust: `Level → Vocation → extras → Outfit`.
C++: `Character Title → Level → Vocation → Loyalty Title → Married → Prey N
    → Outfit`.

Mesmo numero de entries se caller passar o set correto, mas string order diff.
Client exibe todos (key=value), entao UI pode so ter ordem diferente na
lista — sem quebra funcional. **Listar.**

---

## BAIXO 2 — `send_market_enter` item count truncation

Rust `offers_count: u8`. C++ faz `min<u32>(count, 0xFF)` antes do cast. Se
caller passar > 255 silently wrap. Caller atual (`game.rs` no market_enter
handler) cap manualmente — mas bom validar. **OK na pratica, robustness wart.**

---

## BAIXO 3 — `send_highscores` nao clama `characters.len()` a u8::MAX

```rust
msg.write_u8(characters.len() as u8);  // overflow silent se > 255
```

C++ `msg.addByte(characters.size())` faz cast implicito. Mesma caracteristica.
Caller deve cap manualmente. **OK.**

---

## EQUIVALENTES

### EQ 1 — `send_bestiary_races` (0xD5)

u16 count + per-race: `string class_name + u16 total + u16 unlocked`. **Identico.**

### EQ 2 — `send_bestiary_overview` (0xD6)

u16 count + `(u16 race_id, u8 progress)`. **Identico.**

### EQ 3 — `send_bestiary_entry_changed` (0xD9)

Opcode + u16. **Identico.**

### EQ 4 — `send_bestiary_monster_data` (0xD7)

Header + loot + conditional core_stats (level>1) + advanced_stats (level>2).
Match C++ `addBestiaryTrackerBuffer` exatamente. **Identico.**

### EQ 5 — `send_refresh_monster_tracker` (0xB9)

Inclui correcao `completed ? 4 : 0` (antes havia um bug de `1` vs `4`).
**Identico ao C++.**

### EQ 6 — `send_bosstiary_cooldown_timer` (0xBD)

u16 count + `(u32 race_id, u64 cooldown_secs)`. **Identico.**

### EQ 7 — `send_bosstiary_entry_changed` (0xE6)

Opcode + u32 boss_id. **Identico.**

### EQ 8 — `send_bosstiary_data_packet` (0x61)

18 u16 thresholds/points hardcoded. **Identico ao C++ hardcoded values.**

### EQ 9 — `send_forge_result` (0x8A)

Fusion/transfer branching + convergence swap + bonus conditional bytes.
Match C++ exatamente (audit sessao 8). **Identico.**

### EQ 10 — `send_forge_history` (0x88)

`current_page + last_page + u8 count + entries(u32 ts + u8 action + string + u8)`.
**Identico.**

### EQ 11 — `send_market_enter` (0xF6)

Tier conditional + u16 items count (C++ ilimitado entro u16 max). **Identico.**

### EQ 12 — `send_market_detail` (0xF8)

26 string fields, ordem correta. **Identico** (algumas strings vazias onde C++
as popula com dados de ItemType — ver backlog 4b para augments/imbue).

---

## Checklist de helpers auditados (21)

| # | Helper | Area | Status |
|:-:|:-------|:-----|:------:|
| 1 | `send_cyclopedia_character_general_stats` (DA 1) | Cyclopedia | **CRITICO 3** fixed |
| 2 | `send_cyclopedia_character_recent_deaths` (DA 3) | Cyclopedia | EQUIV |
| 3 | `send_cyclopedia_character_recent_pvp_kills` (DA 4) | Cyclopedia | EQUIV |
| 4 | `send_cyclopedia_character_achievements` (DA 5) | Cyclopedia | EQUIV |
| 5 | `send_cyclopedia_character_inspection_full` (DA 9) | Cyclopedia | BAIXO 1 |
| 6 | `send_cyclopedia_character_badges` (DA 10) | Cyclopedia | EQUIV |
| 7 | `send_cyclopedia_character_titles` (DA 11) | Cyclopedia | EQUIV |
| 8 | `send_cyclopedia_character_offence_stats` (DA 13) | Cyclopedia | **CRITICO 1** fixed |
| 9 | `send_cyclopedia_character_defence_stats` (DA 14) | Cyclopedia | **CRITICO 1** fixed |
| 10 | `send_cyclopedia_character_misc_stats` (DA 15) | Cyclopedia | **CRITICO 1** fixed |
| 11 | `send_market_enter` (F6) | Market | BAIXO 2 |
| 12 | `send_market_detail` (F8) | Market | EQUIV |
| 13 | `send_market_browse_item` (F9 sub 3) | Market | EQUIV |
| 14 | `send_market_browse_own_offers` (F9 sub 2) | Market | EQUIV |
| 15 | `send_market_browse_own_history` (F9 sub 1) | Market | **CRITICO 2** fixed |
| 16 | `send_bestiary_charms` (D8) | Bestiary | MEDIO 3 |
| 17 | `send_bestiary_monster_data` (D7) | Bestiary | EQUIV |
| 18 | `send_bosstiary_slots` (62) | Bosstiary | MEDIO 2 |
| 19 | `send_bosstiary_data_packet` (61) | Bosstiary | EQUIV |
| 20 | `send_forge_result` (8A) | Forge | EQUIV |
| 21 | `send_highscores` (B1) | Highscore | BAIXO 3 |
| 22 | `send_monster_podium_window` (C2) | Podium | MEDIO 1 (zumbi) |

Daily Reward helpers: delegados ao modulo Lua (nao existem em `send.rs`).

## Fixes aplicados neste batch

- `send.rs:4671-4695` — `send_cyclopedia_character_offence/defence/misc_stats`
  trocados por `send_cyclopedia_character_no_data(type, 1)` (CRITICO 1).
- `send.rs:2977-3014` — `send_market_browse_own_history` com cap
  `min(size, 810 + max(0, 810 - other))` (CRITICO 2).
- `send.rs:4173-4180` — `send_cyclopedia_character_general_stats` clampa
  health/maxHealth/mana/maxMana a `u16::MAX` via helper `clamp_hpmana`
  (CRITICO 3).

## Backlog para sessoes futuras

1. Implementar `send_cyclopedia_character_offence_stats` real — requer
   `addCyclopediaSkills` helper + `getForgeSkillStat` + weapon type branching.
2. Implementar `send_cyclopedia_character_defence_stats` real — dodge, armor,
   mitigation com wheel/vocation factors, absorb table.
3. Implementar `send_cyclopedia_character_misc_stats` real — concoctions,
   regen, stamina bonuses.
4. `send_monster_podium_window` — distinguir bestiary (apenas raceId) vs
   bosstiary (raceId + name + lookType + outfit + mount).
5. `send_bosstiary_slots` — implementar `sendBosstiarySlotsBytes` real por
   slot com kill_count, bonus, multiplier, inactive, remove_price.
6. Shop currency name empty + sub_type guard (listado em 4c).
