# store_hireling — coincident-MATCH promotion notes

Escopo desta nota: os 7 casos de
`tools/test_harness/cases/store_hireling/01..07_*.yaml` que apareciam
como MATCH na run v3 do scoreboard mas eram **coincidentes** — Rust não
implementa handler nenhum da família 0xE8/0xE9/0xFA..0xFE, e Canary,
embora tenha os handlers Lua, entregava resposta vazia porque o player
de teste nunca estava no estado que o `gamestore.lua` exige (sem coins,
sem history, sem day-streak pinado). Um golden vazio bate com um replay
vazio; isso viola a regra primordial registrada em
`tools/test_harness/SCOREBOARD.md` ("MATCH ≠ behavioral correctness").

## Status pós-rewrite

**Os 7 casos continuam BLOCKED até a próxima sessão** — ver "Trabalho
pendente" abaixo. O que esta sessão entrega é o **pré-estado pinado via
talkactions de test**, que é a metade não-protocolar da promoção. A
metade restante (emitir o byte da opcode) depende de mudanças em
`tools/test_harness/src/action.rs` + (para 5 dos 7) do sistema de
módulos Lua do lado Rust, ambos **fora do escopo desta sessão**.

Nenhum golden foi regravado. Próxima sessão consolida ambas as metades
e roda `record_all.sh` somente em `cases/store_hireling/`.

## Casos promovidos (pré-estado adicionado)

Todos preservam `character: th_combat` e `start_at: [32369, 32241, 7]`
como seed inicial.

### 1. `cases/store_hireling/01_store_open_main.yaml`

**Opcode:** `0xFA SERVER_OPEN_STORE`

**Pré-estado adicionado (via `say`):**
1. `/test_clear_store_history` — wipe `store_history` + `daily_reward_history`
2. `/test_give_storecoins 5000` — pin `accounts.coins = 5000`
3. `/test_set_daystreak 3` — pin daily-reward widget ao dia 4/7

**Por quê:** `gamestore.lua::sendHomePage` emite o refresh de `0xEE
SERVER_COINS_BALANCE` com o valor atual de `getTibiaCoins()`. Sem
coins, o home page ainda responde, mas o banner de daily-reward varia
com o streak e as ofertas destacadas dependem do que o player já pode
comprar.

**Status:** BLOCKED — precisa de `open_store` action variant em
`action.rs` + modules system Lua no Rust.

### 2. `cases/store_hireling/02_store_browse_category.yaml`

**Opcode:** `0xFB SERVER_STORE_BROWSE_CATEGORY` (BROWSE_BY_CATEGORY)

**Pré-estado adicionado:**
1. `/test_clear_store_history`
2. `/test_give_storecoins 5000`

**Por quê:** A lista de ofertas de `"Premium Time"` é price-tagged
contra o balanço atual do player. Sem coins, os flags de "affordable"
flipam e o golden diverge entre runs.

**Status:** BLOCKED — precisa de `store_browse_category` action variant
+ modules system.

### 3. `cases/store_hireling/03_store_offer_description.yaml`

**Opcode:** `0xE8 SERVER_STORE_OFFER_DESCRIPTION_REQUEST`

**Pré-estado adicionado:**
1. `/test_clear_store_history`
2. `/test_give_storecoins 5000`

**Por quê:** `sendOfferDescription` inclui um bloco "Price / Coins
available" que depende do balanço atual. Parse do Rust já está wireado
(0xE8 → `GamePacket::OfferDescription`), mas o handler é no-op — só
falta `offer_description` action variant.

**Status:** BLOCKED — precisa APENAS de `offer_description` action
variant. Parse já existe.

### 4. `cases/store_hireling/04_store_purchase.yaml`

**Opcode:** `0xFC SERVER_STORE_BUY_OFFER`

**Pré-estado adicionado:**
1. `/test_clear_store_history` — o golden do 0xFE depois da compra
   precisa de ponto de partida zero.
2. `/test_give_storecoins 10000` — `canPayForOffer` bloqueia a compra
   se `getTibiaCoins() < price`.
3. `/test_set_daystreak 0` — algumas compras disparam refresh do
   daily-reward state; pinar o streak torna o refresh determinístico.

**Status:** BLOCKED — precisa de `store_purchase` action variant +
modules system.

### 5. `cases/store_hireling/05_store_request_transfer.yaml`

**Opcode:** `0xFD SERVER_STORE_REQUEST_TRANSFER`

**Pré-estado adicionado:**
1. `/test_clear_store_history`
2. `/test_give_transferable_coins 2000` — deduz de
   `accounts.coins_transferable`, bucket distinto do Tibia Coins
   principal. Sem isso, `canRemoveTransferableCoins` retorna false e o
   handler responde com `sendStoreError`.

**Status:** BLOCKED — precisa de `store_request_transfer` action
variant + modules system.

### 6. `cases/store_hireling/06_store_history.yaml`

**Opcode:** `0xFE SERVER_STORE_TRANSACTION_HISTORY`

**Pré-estado adicionado:**
1. `/test_clear_store_history` — força `store_history` a zero rows.

**Por quê:** A resposta é montada de
`SELECT * FROM store_history WHERE account_id = ?`. Sem wipe, o golden
flutua em função das compras que cases anteriores tenham executado.

**Observação:** O caso intencionalmente grava o happy-path da
**empty history** — golden deve ser um único 0xFE header com `count=0`.
Uma variante com linhas fake seria um segundo caso, fora do escopo.

**Status:** BLOCKED — precisa de `store_history` action variant +
modules system. Também precisa que o teste unit em `parse.rs:2080` seja
re-apontado para uma opcode realmente não usada (ex.: 0xBB) antes que
0xFE ganhe um branch real.

### 7. `cases/store_hireling/07_store_event_claim.yaml`

**Opcode:** `0xE9 SERVER_STORE_EVENT_CLAIM`

**Pré-estado adicionado:**
1. `/test_clear_store_history` — inclui `daily_reward_history`.
2. `/test_set_daystreak 3` — pin streak ao dia 4/7 + zero no cooldown
   `next_reward_time`.

**Por quê:** `gamestore.lua::parseStoreEventOfferClicked` dispara o
daily-reward claim path que depende do streak atual. Sem pinar, o
reward entregue depende de quanto tempo passou desde o último claim.

**Status:** BLOCKED — precisa APENAS de `store_event` action variant.
Parse do Rust já drena 0xE9 como no-op (`parse.rs:1897`). Handler
Rust continuará silencioso após a promoção; divergência esperada =
Canary emite 0x7F TextMessage + 0x94 DailyReward, Rust emite nada.

## Talkactions novas

Todas em `data/scripts/talkactions/gm/test_*.lua`, seguindo o padrão de
`test_teleport.lua`. Todas usam APIs que existem tanto no datapack
`winter-update-2025` (Canary C++) quanto no `open-tibia-rust` (o shim que
este projeto usa herda o mesmo arquivo de `data/libs/functions/player.lua`
para `setDayStreak`/`setStreakLevel`, e depende de bindings nativos C++
para `addTibiaCoins`/`addTransferableCoins`).

### `/test_give_storecoins <amount>`

- **Assinatura:** um argumento inteiro `amount` (não-negativo).
- **Efeito:** zera `player:getTibiaCoins()` e adiciona `amount` via
  `player:addTibiaCoins(amount)`. Account-scoped.
- **Usado por:** cases 01, 02, 03, 04.
- **Canary binding:** `PlayerFunctions::luaPlayerAddTibiaCoins`
  (`src/lua/functions/creatures/player/player_functions.cpp:3241`).

### `/test_give_transferable_coins <amount>`

- **Assinatura:** um argumento inteiro `amount` (não-negativo).
- **Efeito:** zera `getTransferableCoins()` e adiciona via
  `addTransferableCoins(amount)`. Bucket distinto do store balance
  normal.
- **Usado por:** caso 05.
- **Canary binding:** `PlayerFunctions::luaPlayerAddTransferableCoins`.

### `/test_set_daystreak <streak>`

- **Assinatura:** um argumento inteiro `streak` (clampeado em 0..6).
- **Efeito:** chama `Player.setDayStreak`, `Player.setStreakLevel` e
  `Player.setNextRewardTime(0)` para deixar o cooldown de claim a zero.
- **Usado por:** cases 01, 04, 07.
- **Base:** as três funções vivem em
  `data/libs/functions/player.lua` (idênticas no winter-update-2025 e
  no datapack rust), não são bindings C++.

### `/test_clear_store_history`

- **Assinatura:** sem argumentos.
- **Efeito:** `DELETE FROM store_history WHERE account_id = ?` e
  `DELETE FROM daily_reward_history WHERE player_id = ?`.
- **Usado por:** todos os 7 cases.
- **Base:** `db.query(...)` + `player:getAccountId()` /
  `player:getGuid()` — todos bindings standards em ambos os servidores.

## Trabalho pendente (próxima sessão)

Para efetivamente promover os 7 casos:

1. **Adicionar as 9 variantes em
   `tools/test_harness/src/action.rs`** — `OpenStore`,
   `StoreBrowseCategory`, `StorePurchase`, `StoreRequestTransfer`,
   `StoreHistory`, `OfferDescription`, `StoreEvent`, `SetHirelingName`
   (usado em 20, que já é WORKS TODAY via 0xEC drain), e
   `TransferCurrencyNamed` (usado em 40). O patch proposto completo
   com bodies de `describe()` + `serialize()` já está escrito em
   `tools/test_harness/cases/store_hireling/_README.md` seção
   "PATCH PROPOSAL for `tools/test_harness/src/action.rs`".

2. **Copiar os 4 `test_*.lua` novos para o checkout Canary:**

   ```
   cp data/scripts/talkactions/gm/test_give_storecoins.lua \
      data/scripts/talkactions/gm/test_give_transferable_coins.lua \
      data/scripts/talkactions/gm/test_set_daystreak.lua \
      data/scripts/talkactions/gm/test_clear_store_history.lua \
      ../canary-cpp/data/scripts/talkactions/gm/
   ```

   (O checkout Canary já reutiliza o mesmo datapack dir, então pode
   bastar rodar Canary apontando para `open-tibia-rust/data` via
   `dataPackDirectory` — confirmar no `config.lua` do checkout antes.)

3. **Uncommentar as 7 actions reais** nos YAMLs. Os stubs estão
   marcados com `# ─── Real action (BLOCKED: ...)` em cada arquivo
   — basta remover o comentário e ajustar qualquer placeholder (como
   `offer_id: 1`) com o valor real que o catalog do Canary emitir.

4. **Carregar o sistema de módulos no Rust** (apenas para 01, 02, 04,
   05, 06 — os cases `BLOCKED (double)`). CLAUDE.md sessão 11
   registrou a pendência:

   > Pendência maior: Store (opcodes 0xE8, 0xFA-0xFE) requer sistema
   > de modules (`data/modules/modules.xml` + Lua `onRecvbyte`) — C++
   > Canary tem os handlers comentados, store é 100% Lua-driven via
   > modules.

   Até isso ficar pronto, os 5 cases "double" não produzem nem golden
   contra Canary (porque o harness não consegue emitir o byte). Os
   outros dois (03, 07) já podem ser gravados assim que action.rs
   tiver as variantes.

5. **Re-record e re-replay somente de `cases/store_hireling/`:**

   ```bash
   cd tools/test_harness
   # Com Canary rodando + talkactions copiadas:
   bash scripts/record_all.sh cases/store_hireling/

   # Swap para Rust:
   taskkill //F //IM canary.exe
   cd ../.. && ./target/release/open-tibia-rust.exe --config config.lua &
   cd tools/test_harness
   bash scripts/replay_all.sh cases/store_hireling/
   ```

   Atualizar o bucket "Casos atuais com MATCH coincidente" em
   `SCOREBOARD.md` removendo os 7 entries de `store_hireling/*` que
   ficarem DIVERGE (= promovidos com sucesso).

## Cases que permanecem BLOCKED se o módulo Lua não chegar

Se a próxima sessão só conseguir cobrir o action.rs mas **não** o
sistema de módulos Lua, o resultado previsto é:

| Caso | Sem módulo Lua no Rust | Observação |
|------|------------------------|-----|
| 01 `store_open_main` | BLOCKED — Rust ainda não emite 0xFB categories | Adicionar entry explícito BLOCKED no header do YAML |
| 02 `store_browse_category` | BLOCKED — Rust não emite 0xFC offers | idem |
| 03 `store_offer_description` | **PROMOVIDO como DIVERGE** — Rust drena bytes, Canary responde real | ok |
| 04 `store_purchase` | BLOCKED — Rust não emite 0xFD complete-purchase | idem 01 |
| 05 `store_request_transfer` | BLOCKED — Rust não emite 0xFE history-entry | idem |
| 06 `store_history` | BLOCKED — Rust não emite 0xFD history reply | idem |
| 07 `store_event_claim` | **PROMOVIDO como DIVERGE** — parse Rust é no-op, Canary responde 0x7F/0x94 | ok |

Ou seja, na janela intermediária "só action.rs, sem modules", 03 e 07
já são casos de verificação real. Os outros 5 continuam BLOCKED e
devem ter um header `# status: BLOCKED-MODULES` explícito na próxima
sessão enquanto esperam o módulo Lua.
