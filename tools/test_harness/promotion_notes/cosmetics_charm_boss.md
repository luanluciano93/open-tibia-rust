# cosmetics / cyclopedia / prey_hunting — coincident-MATCH promotion notes

Escopo desta nota: 3 casos listados em `tools/test_harness/SCOREBOARD.md`
como MATCH-coincidente (ambos os servidores respondendo com frames
triviais por falta de pré-estado, ao invés de estarem realmente batendo
byte-a-byte em um estado rico). A regra primordial do scoreboard
("MATCH ≠ behavioral correctness") manda que cada um desses casos
seja refeito com pré-estado pinned de modo que ambas as paths sejam
efetivamente exercidas.

## Casos promovidos

### 1. `cases/cosmetics/21_toggle_mount_off.yaml`

**Antes:** `toggle_mount mounted=false` sem mount unlocked. No Rust o
`handle_toggle_mount` retorna early porque `unlocked_mounts.is_empty()`;
no Canary o dismount também vira no-op porque o player nem estava
montado. Ambos emitem um stream mínimo e o MATCH é coincidente.

**Depois:** Sequência de setup +  teste real:

1. `say "/test_unlock_mount 1"`  — tame mount id 1 (Widow Queen)
2. `say "/test_unlock_mount 17"` — tame mount id 17 (War Horse)
3. `toggle_mount mounted=true`   — Canary: monta o player; Rust: no-op
4. `toggle_mount mounted=false`  — Canary: dismount real; Rust: no-op

O golden agora tem bytes reais do lado Canary (outfit update, speed
reset). **Status esperado: DIVERGE** — ver seção "Status BLOCKED" mais
abaixo.

### 2. `cases/cyclopedia/30_bosstiary_slots.yaml`

**Antes:** `bosstiary_slots_request` contra `th_combat` fresco (zero
boss kills, slot1/slot2 em 0). Ambos replicam um frame 0x62 mínimo e o
MATCH é coincidente.

**Depois:** Três bosses unlocked antes do request:

1. `say "/test_bosstiary_unlock 210"` — The Evil Eye (NEMESIS)
2. `say "/test_bosstiary_unlock 46"`  — Black Knight (BANE)
3. `say "/test_bosstiary_unlock 130"` — placeholder de sobra
4. `bosstiary_slots_request`          — o caso real

Cada `/test_bosstiary_unlock` chama:
- `player:addBestiaryKillCount(raceId, 1000)` — funciona nos dois
- `player:setStorageValue(510000, raceId)`    — Rust slot-1 pin
- `player:setBossPoints(1500)`                 — Canary slot-2 unlock

**Status esperado: DIVERGE** — os dois servidores usam layouts de
armazenamento totalmente diferentes para slot data, então mesmo com
pré-estado rico nos dois lados o golden vai ser diferente. Isso ainda
é infinitamente melhor que o empty==empty anterior porque agora cada
handler está sendo atingido com input não-trivial, e o DIVERGE aponta
diretamente para o gap que precisa ser resolvido no Rust.

### 3. `cases/prey_hunting/33_charm_list_active.yaml`

**Antes:** `cyclopedia_character_info info_type=2` (COMBATSTATS) contra
`th_combat` fresco. O tail do frame carrega `charmPoints` e a tabela
`unlockedRunesBit`, ambos em 0 no seed default. Rust e Canary produzem
tails idênticos de zeros e o MATCH é coincidente.

**Depois:** Pipeline de 5 passos para forjar um estado de charm ativo:

1. `say "/test_charm_points 10000"`                    — funding Canary
2. `say "/test_charm_unlock 0"`                        — declara intent
3. `say "/test_bestiary_progress 21 2500"`             — rat completo
4. `bestiary_buy_charm action=0 charm_id=0`            — unlock Wound
5. `bestiary_buy_charm action=1 charm_id=0 race_id=21` — assign Wound→rat
6. `cyclopedia_character_info character_id=0 info_type=2` — o caso real

**Status esperado: DIVERGE** — no lado Canary o charm Wound fica
atribuído ao rat e o tail do COMBATSTATS carrega o bit correspondente
+ 400 (= 10000-10000+600, o saldo pós-unlock). No lado Rust charm
points nunca sobem de 0 (sem binding Lua), então o `bestiary_buy_charm
action=0` falha no gate de custo e nenhum rune é unlocked — o tail
sai zerado. O DIVERGE reflete exatamente o gap do Rust.

## Talkactions criadas

Todas em `data/scripts/talkactions/gm/`. Gate `groupType("gamemaster")`
via `getGroup():getAccess()` — mesma convenção de `test_teleport.lua`.

| Comando | API Canary | API open-tibia-rust | Status |
|--------|-----------|----------------|--------|
| `/test_unlock_mount <mount_id>` | `player:addMount(id)` → `Player::tameMount` | `player:addMount(id)` → `set_player_mount` (bitmask storage) | **BLOCKED** no Rust — `handle_toggle_mount` lê `unlocked_mounts: HashSet`, não o storage |
| `/test_charm_points <amount>` | `player:addCharmPoints(amount)` | *(faltando)* — `__index` fallback, stub no-op | **BLOCKED** no Rust |
| `/test_charm_unlock <charm_id>` | `player:addCharmPoints(10000)` para fund | *(faltando)* — stub no-op | **BLOCKED** no Rust |
| `/test_bosstiary_unlock <race_id>` | `addBestiaryKillCount` + `setBossPoints` | `addBestiaryKillCount` + `setStorageValue(510000, …)` | Parcial — layouts diferentes, DIVERGE esperado |
| `/test_bestiary_progress <race_id> <kills>` | `player:addBestiaryKillCount(raceId, kills)` | `player:addBestiaryKillCount(raceId, kills)` (refs.rs:2314) | **OK** — funciona nos dois |

## Procedimento de re-record

1. Copiar os 5 arquivos `data/scripts/talkactions/gm/test_*.lua` para o
   checkout Canary:
   ```
   cp data/scripts/talkactions/gm/test_unlock_mount.lua \
      ../canary-cpp/data/scripts/talkactions/gm/
   cp data/scripts/talkactions/gm/test_charm_points.lua \
      ../canary-cpp/data/scripts/talkactions/gm/
   cp data/scripts/talkactions/gm/test_charm_unlock.lua \
      ../canary-cpp/data/scripts/talkactions/gm/
   cp data/scripts/talkactions/gm/test_bosstiary_unlock.lua \
      ../canary-cpp/data/scripts/talkactions/gm/
   cp data/scripts/talkactions/gm/test_bestiary_progress.lua \
      ../canary-cpp/data/scripts/talkactions/gm/
   ```

2. Reiniciar Canary para recarregar o datapack.

3. Re-gravar **somente** os 3 YAMLs reescritos (não rodar o
   `record_all.sh` completo para evitar regravar goldens estáveis):

   ```
   cd tools/test_harness
   cargo run --release -- record \
       --case cases/cosmetics/21_toggle_mount_off.yaml \
       --oracle canary
   cargo run --release -- record \
       --case cases/cyclopedia/30_bosstiary_slots.yaml \
       --oracle canary
   cargo run --release -- record \
       --case cases/prey_hunting/33_charm_list_active.yaml \
       --oracle canary
   ```

   (Ou equivalente via `scripts/record_all.sh` com filtro por nome.)

4. Trocar para o Rust server (`./target/release/open-tibia-rust.exe`) e
   rodar o replay nos mesmos 3 arquivos. Verificar que o status sai
   de MATCH-coincidente para DIVERGE (esperado) ou MATCH real
   (improvável dado os gaps conhecidos).

## Status BLOCKED no Rust — detalhes

As 3 promoções resultam em DIVERGE (não MATCH) porque o lado Rust tem
gaps conhecidos que não podem ser endereçados sem mudanças em
`src/rust/**` (fora do escopo deste batch):

1. **Mount unlock não hidrata `Player::unlocked_mounts`**
   - `src/rust/game/game.rs:4940` — `handle_toggle_mount` lê
     `player.unlocked_mounts.is_empty()` e retorna early.
   - `src/rust/lua/refs.rs:2031` `player:addMount` escreve em storage
     bitmask (`PSTRG_MOUNTS_RANGE_START`), **não** em `unlocked_mounts`.
   - Fix ideal: hidratar `unlocked_mounts` a partir do storage no
     login, ou rotear a Lua binding por `Player::add_mount` que
     popula o HashSet diretamente.

2. **`Player::charm_points` não é exposto em Lua**
   - `src/rust/creatures/player/bestiary.rs:84` `charm_points: u32`.
   - Nenhum binding Lua em `player_functions.rs` ou `refs.rs` expõe
     leitura/escrita desse campo. Canary tem `luaPlayerAddCharmPoints`
     em `player_functions.cpp:654`.
   - Fix ideal: adicionar `add_method_mut("addCharmPoints", …)` em
     `refs.rs` delegando para `p.bestiary.charm_points += amount`.

3. **Bosstiary slot state usa layout diferente**
   - Rust usa storage keys 510000–510003 (`game.rs:4586`).
   - Canary usa `Player::bossIdSlot1/2`, `Player::bossPoints` com
     colunas dedicadas em `players` (ou `player_bosstiary_points`).
   - Também não há Lua bindings Rust para `getSlotBossId`,
     `setBossPoints`, etc.
   - Fix ideal: reescrever `handle_bosstiary_slots` para usar campos
     estruturados em vez de storage keys mágicos, e expor os setters
     em Lua.

Até esses 3 itens serem endereçados no Rust, os 3 casos promovidos
permanecem como DIVERGE — que ainda é progresso, porque cada divergence
aponta para um gap real e identificável, em vez de ser um empty==empty
que não prova nada.

## Cobertura

- 1 caso em `cases/cosmetics/` (`21_toggle_mount_off.yaml`)
- 1 caso em `cases/cyclopedia/` (`30_bosstiary_slots.yaml`)
- 1 caso em `cases/prey_hunting/` (`33_charm_list_active.yaml`)

Total: **3 YAMLs promovidos**, **5 talkactions novas**.

Subdirs tocados por **outros agentes** neste mesmo round de promoção
(fora deste escopo): `cases/store_hireling/` (Agent 1) e
`cases/edge_cases/` (Agent 3). Esta nota **não** documenta nada
desses dois subdirs.
