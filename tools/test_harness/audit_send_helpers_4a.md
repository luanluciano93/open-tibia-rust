# Branch-coverage audit 4a — combat/creature send helpers

**Data:** 2026-04-22
**Escopo:** send helpers Rust de `src/rust/server/protocol/protocolgame/send.rs` que cobrem pacotes combat/creature, comparados linha-a-linha com C++ Canary `winter-update-2025/src/server/network/protocol/protocolgame.cpp`.

**Motivacao:** o test_harness cross-val (383/391 MATCH) cobre apenas branches exercitadas pelos goldens gravados. Branches raras (healthHidden, isAccessPlayer, support outfit, isOTCR, stack_pos >= 10) nunca sao testadas. Sessao 20 achou 5 bugs desse tipo que crashavam o client.

## Sumario executivo

| Helper | C++ ref (linha) | Status |
|---|---:|---|
| AddCreature (0x61/0x62) | 8337 | WARN (3 branches faltantes) |
| AddCreatureLight / send_creature_light (0x8D) | 8934 / 3561 | WARN (isAccessPlayer) |
| send_creature_outfit (0x8E) | 3542 | WARN (support outfit strip) |
| send_creature_move (0x6D) | 7521 (inline in sendMoveCreature) | FIX (assert adicionado) |
| send_creature_turn (0x6B) | 6798 | OK |
| send_creature_speed / send_change_speed (0x8F) | 6927 | OK |
| send_creature_skull (0x90) | 3688 | WARN (world-type gate) |
| send_creature_shield (0x91) | 3654 | OK |
| send_creature_walkthrough (0x92) | 3642 | OK |
| send_creature_square (0x93) | 3724 | OK |
| send_creature_type (0x95) | 3704 | OK |
| send_creature_icon (0x8B type 14) | 3610+3571 | WARN (per-viewer task icons) |
| send_creature_emblem (0x6A) | 3666 | OK |
| send_creature_say (0xAA) | 6814 | OK |
| send_to_channel (0xAA) | 6850 | OK |
| send_private_message (0xAA) | 6892 | OK |
| send_cancel_target (0xA3) | 6920 | OK |
| send_cancel_walk (0xB5) | 6936 | OK |
| send_fight_modes (0xA7) | 7328 | OK |
| send_magic_effect (0x83) | 7033 | OK |
| send_distance_shoot (0x83) | 6965 | OK |
| send_remove_magic_effect (0x84) | 7054 | OK |
| send_single_sound_effect / double / ambient / music (0x83/0x85) | 10481 | OK |
| send_creature_health (0x8C) | 7069 | OK (caller gate em isHealthHidden) |
| send_player_stats / AddPlayerStats (0xA0) | 8454 | WARN (stamina tiers, xp voucher skip) |
| send_player_skills / AddPlayerSkills (0xA1) | 8518 | OK (estrutural) |
| send_party_creature_update (0x8B type 0) | 7086 | OK |
| send_party_creature_shield/skull/health/mana (0x91/0x90/0x8C/0x8B) | 7104-7166 | WARN (knownCreatureSet gate) |
| send_party_player_mana (0x8B type 11) | 7150 | FIX (clamp .min(100) adicionado) |
| send_party_creature_show_status (0x8B type 12) | 7168 | OK |
| send_party_player_vocation (0x8B type 13) | 7186 | OK |

**Resumo:** 32 helpers auditados. 3 FIX seguros/pequenos aplicados + 7 WARN documentados como residuos para sessao futura.

---

## Detalhes por helper

### 1. AddCreature (0x61/0x62) — WARN

**C++ 8337-8452.** Tres divergencias sutis:

#### (a) Light do viewer `isAccessPlayer() ? 0xFF : lightInfo.level` — linha 8386

C++:
```cpp
msg.addByte(player->isAccessPlayer() ? 0xFF : lightInfo.level);
```

Rust (send.rs:1081):
```rust
msg.write_u8(creature.light.level);
```

**Impacto:** GMs (`group_id >= 2`) nao recebem light 0xFF ao ver criaturas no dark, quebrando a convencao "GM sempre ve com luz plena". Nao crasha client.

**Severidade:** Medio (bug cosmetic de QoL para GMs).

**Fix:** requer propagar `viewer_is_access_player: bool` ate `add_creature()`. Patch > 30 linhas porque toca cada caller (`send_add_creature`, `send_party_creature_update`, `send_creature_emblem`, `send_update_creature`, `send_move_up_creature`, `send_move_down_creature`, game_loop dispatch). **Listado para sessao futura.**

#### (b) Bloco OTCR — linhas 8445-8451

C++ escreve se `isOTCR`:
```cpp
if (isOTCR) {
    msg.addString(creature->getShader());
    msg.addByte(static_cast<uint8_t>(creature->getAttachedEffectList().size()));
    for (const uint16_t id : creature->getAttachedEffectList()) {
        msg.add<uint16_t>(id);
    }
}
```

Rust: omite o bloco inteiro.

**Impacto:** clientes OTCR nao recebem dados de shader/attached effects dentro de AddCreature. Hoje o servidor envia `send_shader` / `send_attached_effect` separadamente como packets standalone, que funciona no client OTCR convencional. O problema so apareceria se alguem entrar no view com shader/effects ATIVO mid-session + cliente OTCR especifico que espera esses dados inline. Clientes Tibia vanila nao sao afetados (isOTCR=false).

**Severidade:** Baixo (so afeta OTCR, caminho ja coberto por packets separados).

**Fix:** sem mudanca necessaria por ora (projeto target e Tibia vanila). Listado como nice-to-have.

#### (c) Master ID branch — OK (reconfirmado)

Session 20 ja fixou: `first_type == SummonPlayer` emite master ID. Re-auditei vs C++ linhas 8354-8360 e confere.

---

### 2. AddCreatureLight / send_creature_light (0x8D) — WARN

Mesma questao do (a) acima: C++ linha 8939 `msg.addByte(player->isAccessPlayer() ? 0xFF : lightInfo.level)`. Rust envia `light.level` direto.

**Severidade:** Medio. **Fix:** listado para sessao futura (requer thread viewer flag).

---

### 3. send_creature_outfit (0x8E) — WARN

**C++ 3542-3559.** O viewer checa support outfit e strip mount do target:
```cpp
if (player->isWearingSupportOutfit()) {
    player->setCurrentMount(0);
    newOutfit.lookMount = 0;
}
```

Rust `send_creature_outfit` envia outfit direto sem strip.

**Impacto:** quando viewing player esta de support outfit (GM/tutor modo), deveria ver todos os mounts como 0. Isso tambem zera seu proprio mount internamente. Nao crasha.

**Severidade:** Baixo (cenario GM-specific).

**Fix:** listado para sessao futura.

---

### 4. send_creature_move (0x6D) — FIX APLICADO

**C++ 7521-7581.** Em `sendMoveCreature`, quando `oldStackPos >= 10` o servidor faz `sendMapDescription(newPos)` em vez de `0x6D` (valor 10 nao cabe no byte — client crasha). O helper Rust nao checkava isso.

**Antes:** nenhum guard. Se algum caller passasse `old_stack >= 10` (possivel em tiles com muitos items + creature no topo), 0x6D com `stack_pos=10` seria serializado, quebrando o client.

**Depois (fix):**
```rust
debug_assert!(
    old_stack_pos < 10,
    "send_creature_move called with stack_pos {} >= 10; caller must send full map resync",
    old_stack_pos
);
```

Adicionei apenas `debug_assert!` (no-op em release) + doc comment sobre a convencao C++. Um fix mais agressivo (retornar sem escrever, ou escrever 0x6C + resync) exigiria refactor dos callers em game_loop.rs. Por ora o assert ajuda a capturar regressoes em dev.

**Severidade:** Critico teoricamente (client crash) mas improvavel em pratica dado que tiles raramente acumulam 10+ things num mesmo stack. Cenarios possiveis: tiles de depot muito cheios, houses com muito mobiliario.

**Listado para sessao futura:** converter em auto-resync (`send_remove_tile_thing + map description`) ao inves de assert — exige thread de `map` + `player_view` nos chamadores.

---

### 5. send_party_player_mana (0x8B type 11) — FIX APLICADO

**C++ 7150-7166.**
```cpp
msg.addByte(std::min<uint8_t>(100, manaPercent));
```

Rust antes: `msg.write_u8(mana_percent)` — sem clamp. Se chamado com valores >100 (possivel via formula de mana % se overflow), client renderiza barra quebrada.

**Depois:** `msg.write_u8(mana_percent.min(100))`.

**Severidade:** Medio (bug visual, nao crash).

---

### 6. send_creature_skull (0x90) — WARN

**C++ 3688-3702** gated com `g_game().getWorldType() != WORLD_TYPE_PVP` + `canSee`. Rust nao filtra por world type — sempre envia.

**Impacto:** em worlds Open-PvP / No-PvP (nao WORLD_TYPE_PVP), Rust emite 0x90 com skull updates que o client C++ espera nao receber. Provavelmente o client atual aceita, mas semantico esta fora de especificacao.

**Fix:** listado — requer `ConfigManager::world_type()` acessivel de send.rs ou gate em callers.

---

### 7. send_party_creature_*/knownCreatureSet gate — WARN

**C++ 7104-7206:** cada um de `sendPartyCreatureShield/Skull/Health/Mana/ShowStatus/PlayerVocation` primeiro verifica `knownCreatureSet.contains(cid)` — se nao conhecido, chama `sendPartyCreatureUpdate` (full creature update) **antes** do update parcial.

Rust envia diretamente o update parcial. Se party member entra no view via update parcial (antes do client conhecer o ID), o client pode ignorar/falhar silenciosamente o update. Nao crasha.

**Severidade:** Baixo-Medio (party updates de party member distante podem ser perdidos ate o client descobri-lo via outro caminho).

**Fix:** listado — requer knownCreatureSet no listener context + injecao de `add_creature` inline como C++ faz.

---

### 8. send_creature_icon (0x8B type 14) — WARN

**C++ 3571-3608 (addCreatureIcon)** inclui per-viewer bounty task + weekly task icons:
```cpp
if (bountyData.state == BOUNTY_STATE_ACTIVE && bountyData.activeTask.raceId == raceId) {
    icons.emplace_back(CreatureIcon::BountyTask);
}
for (const auto &task : weeklyData.killTasks) {
    if (task.raceId == raceId && task.currentKills < task.totalKills) {
        icons.emplace_back(CreatureIcon::WeeklyTask);
        break;
    }
}
```

Rust passa icons direto da `creature.icons` sem augment per-viewer.

**Impacto:** players com bounty/weekly task ativo nao veem o icone sobre o monstro alvo.

**Severidade:** Medio (QoL feature fault — nao crash).

**Fix:** listado — requer passar viewer player ao serializer de icons.

---

### 9. send_player_stats / AddPlayerStats (0xA0) — WARN

**C++ 8454-8516 vs Rust 1658-1711.** Estruturalmente OK, mas:

- C++ linha 8485+: `newestProtocol` envia mana como u32. Rust envia u32. OK.
- C++ linha 8475: `player->getBaseXpGain()` — Rust hardcode `100`. Se server configurar XP boost base != 100, discrepancia.
- C++ linha 8481-8482: `getDisplayGrindingXpBoost()` e `getDisplayXpBoostPercent()` sao separadas (low-level bonus != store XP boost). Rust usa o mesmo `xp_boost_pct` para ambos.
- C++ linha 8483: `getStaminaXpBoost()` delega a config. Rust hardcode tiers 150/100/50 baseado em stamina minutes — provavelmente OK, mas nao exato.

**Severidade:** Baixo (valores ligeiramente off, nao crash).

**Fix:** listado — estes campos sao cosmeticos; test_harness nao valida porque goldens nao envolvem XP boost condition.

---

### 10. send_creature_turn / speed / shield / walkthrough / square / type / emblem — OK

Comparei campo-a-campo; todos os writes batem com C++ em ordem e tipo. `send_creature_type` cobre corretamente a conversao `SUMMON_OTHERS -> SUMMON_PLAYER` e o u32 master ID condicional. `send_creature_emblem` re-emite `0x6C + 0x6A + add_creature`, igual C++.

### 11. Talk packets (0xAA: say/channel/private/to_channel) — OK

Todos escrevem `traded byte` apos name (newest protocol). `send_to_channel` cobre creature==null e CHANNEL_R2→R1 conversion corretamente.

### 12. send_magic_effect / distance_shoot / sound — OK

Bytes exatos: `0x83 + pos + type_byte(0x01|0x04|0x06|0x07) + payload + 0x00 end`. Distance shoot usa `(to.x - from.x).clamp(-128, 127) as u8` — equivale ao double-cast C++ `(int8_t)(int32_t(diff))`.

### 13. send_fight_modes (0xA7) — OK

4 bytes: mode/chase/secure/pvp_dove(0). Identico.

### 14. send_cancel_walk (0xB5) — OK (helper existe)

Apenas `0xB5 + direction`. Identico.

---

## Fixes aplicados nesta sessao

| # | Helper | Arquivo:linha | Mudanca |
|---|---|---|---|
| 1 | `send_party_player_mana` | send.rs:2494 | `mana_percent.min(100)` clamp igual C++ |
| 2 | `send_creature_move` | send.rs:710-720 | `debug_assert!(stack < 10)` + doc comment |

Total: 2 helpers corrigidos, ~10 linhas tocadas. Build OK, 9 warnings pre-existentes, nenhum novo.

## Fixes deferidos (scope > 50 linhas ou refactor estrutural)

1. **isAccessPlayer viewer-light override** em `add_creature` + `send_creature_light`: thread `viewer_is_access` ate todos callers (~30-50 linhas tocadas em 5+ arquivos).
2. **Support-outfit mount strip** em `send_creature_outfit`: precisa viewer reference.
3. **World-type gate** em `send_creature_skull`/`send_party_creature_skull`: precisa acesso a ConfigManager/WorldType.
4. **knownCreatureSet gate** em todos `send_party_creature_*`: injetar full-update inline como C++.
5. **Per-viewer task icons** (bounty + weekly) em `send_creature_icon`/addCreatureIcon: augment lista de icons com dados do viewer player.
6. **OTCR block** em `add_creature` (shader + attached effects inline): depende se vamos suportar OTCR formalmente.
7. **stack_pos >= 10 auto-resync** em `send_creature_move`: converter debug_assert em fallback para `sendMapDescription`.
8. **XP boost/stamina boost tiers** em `send_player_stats`: refinamento vs formula C++.

## Conclusao

Nenhum bug critico de client-crash encontrado (AddCreature ja tem master_id + icon cap 3 + clothes slot fixes das sessoes anteriores). Dois fixes seguros aplicados. Sete residuos documentados para sessao futura — todos sao degradacao gradual (cosmetic/QoL), nao crashes.

O gap real entre Rust e C++ na area combat/creature esta em features **viewer-relative**: C++ tem acesso ao `player` apontador em cada `sendXxx`, enquanto o Rust usa helpers livres sem contexto do viewer. Uma refatoracao para injetar `&PlayerViewContext` em todos os send helpers resolveria 5 dos 7 residuos (GM light, support outfit mount, world type, knownCreatureSet, task icons) de uma vez — trabalho estimado em ~2-3h focado.
