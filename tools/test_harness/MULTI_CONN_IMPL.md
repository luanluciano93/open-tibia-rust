# Multi-connection implementation plan (MULTI_CONN_IMPL)

Design doc para **desbloquear os 16 casos em `cases/multi_conn/*`** (+ outros
casos party/guild/trade que hoje sao single-conn e capturam apenas caminho
MESSAGE_FAILURE).

Este documento complementa [`MULTI_CONN.md`](./MULTI_CONN.md), que ja
descreve a gramatica YAML e a semantica em alto nivel. A diferenca: aqui
inventariamos o que ja esta implementado, o que falta, e quebramos as
pendencias em sub-tasks executaveis (< 4h cada).

---

## 1. Resumo executivo

**Surpresa positiva**: grande parte da infra ja esta implementada. A leitura
linha-a-linha de `src/action.rs`, `src/main.rs`, `src/connection.rs` e
`src/golden.rs` mostra que:

- [x] Gramatica YAML V2 (`actors:`, `ScriptStep { actor, action }`) — **pronto**
- [x] `ConnectionPool` em `main.rs` (HashMap + order vec) — **pronto**
- [x] Record e replay ja iteram por `pool.get_mut(actor_id)` — **pronto**
- [x] Golden V2 com `login_burst_by_actor` + `GoldenActionRecord.actor` — **pronto**
- [x] Compat V1 transparente (`From<GoldenV1> for Golden`) — **pronto**
- [x] `Script::is_multi_actor()`, `resolve_actor()`, `DEFAULT_ACTOR_ID` — **pronto**
- [x] Opcodes necessarios (0xA3/A4/A5/A7/A9 party, 0x7D/7E/7F trade, 0x9B/9C guild, 0xAA/AB/AC channels) — **presentes em `action.rs`**
- [x] Script `record_multi_conn_demo.sh` para gravacao demo — **pronto**
- [x] 16 YAMLs em `cases/multi_conn/*.yaml` — **prontos**

O que **efetivamente bloqueia** os 16 MISSING:

1. **Resolucao dinamica de `creature_id` cross-actor** (sentinel 900001/900002/900100 nao eh substituido hoje).
2. **Seed DB ausente** de 2 chars (`th_hunter`, `th_combat` esta mas `th_hunter` nao).
3. **Talkactions de guild** (`/invite_to_guild`, `/join_guild`, `/kick_from_guild`, `/promote_guild_member`) — bloqueiam 3 casos (11-13).
4. **Config de teste** para `TRADE_TIMEOUT` (caso 10 — trade timeout).
5. **Gravacao real** dos goldens contra Canary (nunca foi executada; nao ha diretorio `goldens-canary-full/multi_conn/`).

Nenhum trabalho de rearquitetura novo eh necessario para os casos happy-path
(01, 02, 04, 05, 06, 14, 15, 16). Os outros 8 dependem de prep trabalho
externo ao harness.

**Estimativa total para desbloquear 16 MISSING**: **~12-18h de trabalho.**

---

## 2. Arquitetura atual (o que ja existe)

### 2.1. `src/action.rs` (2272 linhas)

```rust
pub const DEFAULT_ACTOR_ID: &str = "default";

pub struct ActorSpec { pub id, character, account, password }
pub struct ScriptStep { pub actor: Option<String>, #[serde(flatten)] pub action: Action }
pub struct Script {
    pub name, description,
    pub character: Option<String>,    // legacy
    pub start_at: Option<[u16; 3]>,
    pub actors: Vec<ActorSpec>,       // novo multi-conn
    pub actions: Vec<ScriptStep>,
}
impl Script {
    pub fn is_multi_actor(&self) -> bool { !self.actors.is_empty() }
    pub fn resolve_actor<'a>(&'a self, step: &'a ScriptStep) -> &'a str
}
```

Todos os 106 `Action::*` variants ja sao self-contained — nao tem estado
global. Uma mesma Action serializada por dois actors diferentes produz
payloads identicos; a unica diferenca esta em qual `Connection` envia.

### 2.2. `src/main.rs` — ConnectionPool ja funciona

```rust
struct ConnectionPool {
    order: Vec<String>,               // insertion order (primeiro = default)
    conns: HashMap<String, Connection>,
}
```

O loop principal de record/replay ja faz:
```rust
for (idx, step) in script.actions.iter().enumerate() {
    let actor_id = script.resolve_actor(step).to_string();
    // ...
    let conn = pool.get_mut(&actor_id)?;
    conn.send_raw(&payload).await?;
    let packets = conn.drain_packets(quiet).await?;
}
```

**Side-channel traffic** (packets que chegam em actor B enquanto A drena)
fica na fila do TCP socket do kernel — drenado na proxima acao de B. Nao
se perde. OK para 95% dos casos.

### 2.3. `src/golden.rs` — formato V2

```rust
pub struct Golden {
    pub version: u32,                            // = 2
    pub login_burst: Vec<GoldenPacket>,          // mirror do actor 0
    pub login_burst_by_actor: Vec<ActorLoginBurst>,   // novo
    pub actions: Vec<GoldenActionRecord>,        // cada um tem `actor: String`
}
```

Matching no replay: `description == g.description && normalize_actor_id(&g.actor) == wanted`.

### 2.4. Seed DB (`scripts/seed_test_db.sql`)

Chars presentes: `th_walker`, `th_item_tester`, `th_chatter`, `th_combat`.
**Falta**: `th_hunter`.

---

## 3. Gaps identificados

### Gap A — Resolucao de `creature_id` cross-actor (CRITICO)

**Problema**: os YAMLs referenciam ids sentinel (900001/900002/900100) para
apontar para o outro actor. `resolve_action_creature_id()` hoje so substitui
para Attack/Follow **usando o cid capturado de `/test_spawn_rat_near`** (um
unico valor global). Para multi-conn precisamos:

- Mapear `sentinel -> creature_id real` por actor.
- Capturar o cid de cada actor **do seu proprio login burst** (packet 0x64
  MAP_DESCRIPTION envia o cid do player).
- Estender `resolve_action_creature_id()` para conhecer
  `target_creature_id` em `TradeRequest`, `PartyInvite`, `PartyJoin`,
  `PartyRevoke`, `PartyPassLeadership`, `Follow`, `Attack`,
  `LookInBattleList`, `UseWithCreature`.

**Alternativa pragmatica (recomendada para V1)**: adicionar uma talkaction
`/test_whoami` no datapack que responde com uma mensagem 0xB4 no formato
`MY_CID:<n>`. Na bootstrap de cada actor, o harness manda `/test_whoami`
antes da primeira acao e armazena `actor_id -> cid`. Dai, substituicao fica:
- `900001` -> cid do primeiro actor declarado
- `900002` -> cid do segundo actor
- `900100` -> cid do primeiro monster spawn capturado (retrocompat).

### Gap B — `th_hunter` nao seeded

`scripts/seed_test_db.sql` nao cria `th_hunter`. Alguns YAMLs o usam.
Adicionar ao SQL na mesma pattern do `th_walker`.

### Gap C — Talkactions de guild

Casos 11, 12, 13 requerem `/invite_to_guild`, `/join_guild`,
`/kick_from_guild`, `/promote_guild_member`. **Portar estas 4 talkactions
ao datapack Canary C++ (`Updates\winter-update-2025\data\scripts\talkactions\gm\`)**, analogo ao que foi feito com
`/test_spawn_rat_near`, `/test_unlock_mount`, `/test_create_party` na
sessao 18. Depois disponibilizar no datapack Rust tambem.

### Gap D — Gravacao real dos goldens

Hoje nao existe `goldens-canary-full/multi_conn/`. Para cada dos 16 YAMLs,
rodar `record` contra Canary:
```bash
TARGET=canary ./scripts/record_multi_conn_demo.sh
# (adaptar o script para iterar sobre os 16 casos, ou usar record_missing.py)
```

### Gap E — Integration com `replay_all.py` / `crossval`

O script `replay_all.py` possivelmente filtra por `cases/*.yaml` ou
`cases/<cat>/*.yaml`. Precisa confirmar que `cases/multi_conn/*.yaml` eh
incluido, e que o dispatch para replay passa o binario o golden path
correto (`goldens-canary-full/multi_conn/<case>.golden`).

### Gap F (opcional, F2) — Side-channel drain determinismo

Hoje packets que chegam ao actor B enquanto A drena ficam na fila OS. Em
casos como party_invite, o invitee recebe 0xA4 (invite notification)
**enquanto** o leader ainda esta drenando. Na proxima acao do invitee, esse
0xA4 eh drenado — mas vem junto de qualquer resposta nova. Isso eh OK para
diff (o golden tambem gravou assim), mas fica fragil se a ordem Canary vs
Rust divergir por jitter.

Mitigacao futura: adicionar `Action::Drain { actor, quiet_ms }` explicito
entre passos cross-actor. **NAO obrigatorio para a V1.**

### Gap G (opcional) — Barrier sync para paralelismo real

Hoje tudo eh sequencial, um actor por vez. Algums bug (ex: party leader
starts combat, member sees both attack packets simultaneamente) so aparece
com paralelismo verdadeiro. **NAO esta no escopo dos 16 casos atuais.**

---

## 4. Sub-tasks (executaveis em <4h cada)

### Fase 1 — Desbloqueio basico (obrigatorio, ~6-8h total)

#### T1. Seed `th_hunter` no DB (30min)
- Arquivo: `tools/test_harness/scripts/seed_test_db.sql`
- Pattern: copiar bloco do `th_walker`, trocar nome + account.
- Validar: `mysql -u canary canary < seed_test_db.sql` sem erros.

#### T2. `/test_whoami` talkaction no Canary C++ e Rust (1-2h)
- Arquivo Canary: `Updates\winter-update-2025\data\scripts\talkactions\gm\test_whoami.lua`
- Arquivo Rust: mesmo path no datapack `data-otservbr-global`.
- Conteudo: `player:sendTextMessage(MESSAGE_STATUS_CONSOLE_ORANGE, "MY_CID:" .. player:getId())`
- Validar: logar char, `/test_whoami`, parsear 0xB4 com marker `MY_CID:`.

#### T3. Capturar actor_cids no bootstrap (2h)
- Arquivo: `tools/test_harness/src/main.rs`
- Mudancas:
  - Nova funcao `capture_actor_cid(conn, quiet) -> Result<u32>` — manda
    `/test_whoami`, scaneia resposta pro marker `MY_CID:<n>`, retorna.
  - Nova estrutura `ActorCidMap: HashMap<String, u32>` populada logo apos
    o login burst, antes de `bootstrap_start_at`.
  - Estender `scan_spawned_cid` (ja existente) com logica generica
    `scan_marker(&packets, marker: &str) -> Option<u32>`.
- Validar: `cargo build --release` + `cargo test` verde.

#### T4. Resolver sentinels cross-actor (2h)
- Arquivo: `tools/test_harness/src/main.rs`
- Mudancas:
  - Generalizar `resolve_action_creature_id()` para aceitar
    `actor_cids: &HashMap<String, u32>` + convencao:
    - `900001` -> cid do primeiro actor declarado (leader/buyer)
    - `900002` -> cid do segundo actor (invitee/seller)
    - `900003` -> cid do terceiro actor (raramente usado)
    - `900100` -> cid do monster capturado (retrocompat)
  - Estender pra todas as actions com `creature_id`:
    `Attack`, `Follow`, `PartyInvite`, `PartyJoin`, `PartyRevoke`,
    `PartyPassLeadership`, `LookInBattleList`, `UseWithCreature`,
    `TradeRequest.target_creature_id`.
- Validar: rodar `01_party_invite_real.yaml` end-to-end vs Canary + gerar golden.

#### T5. Gravar goldens vs Canary (1-2h)
- Adaptar `record_multi_conn_demo.sh` para iterar sobre `cases/multi_conn/*.yaml`.
- Salvar em `goldens-canary-full/multi_conn/<case>.golden`.
- Validar: 8 casos READY produzem golden valido.

#### T6. Adicionar multi_conn ao replay/crossval (30min)
- Arquivo: `tools/test_harness/scripts/replay_all.py`
- Verificar glob de cases; se nao inclui `multi_conn/`, adicionar.
- Validar: `python replay_all.py --category multi_conn` invoca os 16 casos.

### Fase 2 — Casos PARTIAL / BLOCKED (opcional, ~6-10h total)

#### T7. Portar 4 talkactions de guild (3-4h)
- `/invite_to_guild <name>`, `/join_guild`, `/kick_from_guild <name>`,
  `/promote_guild_member <name>`.
- Ambiente: Canary C++ + Rust datapack.
- Desbloqueia casos 11, 12.

#### T8. `TRADE_TIMEOUT` config override para caso 10 (1h)
- Opcao A: talkaction `/test_set_trade_timeout <ms>` que ajusta global.
- Opcao B: ajustar config.lua no ambiente de teste antes do run.
- Desbloqueia caso 10.

#### T9. Adicionar acao `GuildInvite`/`GuildAccept`/`GuildPromote`/`GuildDeclareWar` (2h)
- Arquivo: `tools/test_harness/src/action.rs`.
- Cada uma mapeia para um opcode C2S (ou Cyclopedia 0xE5 subtype).
- Consultar `parse.rs::CyclopediaCharacterInfo` pra payload.
- Desbloqueia caso 13.

#### T10. Resolver `last_channel_id` runtime para caso 15 (2h)
- Capturar id do private channel criado (packet 0xAD) no ConnectionPool.
- Sentinel `65535` -> cid capturado.
- Desbloqueia caso 15 completo.

### Fase 3 — Melhorias de robustez (nice-to-have, ~4-6h)

#### T11. Adicionar `Action::Drain { actor, quiet_ms }` (2h)
- Uso: forcar drenagem de side-channel entre acoes cross-actor.
- Evita flakiness em party_invite onde leader drena antes do invitee ver 0xA4.

#### T12. Barrier sync para paralelismo verdadeiro (F2, 4h+)
- Fora do escopo desta rodada.

---

## 5. Arquivos a modificar (por sub-task)

| Sub-task | Arquivo | Delta estimado |
|----------|---------|---------------:|
| T1 | `tools/test_harness/scripts/seed_test_db.sql` | +30 linhas |
| T2 | `Updates/winter-update-2025/data/scripts/talkactions/gm/test_whoami.lua` + `data-otservbr-global/.../test_whoami.lua` | +6 linhas cada |
| T3 | `tools/test_harness/src/main.rs` | +60 linhas |
| T4 | `tools/test_harness/src/main.rs` | +40 linhas (refactor de `resolve_action_creature_id`) |
| T5 | `tools/test_harness/scripts/record_multi_conn_all.sh` (novo) | +40 linhas |
| T6 | `tools/test_harness/scripts/replay_all.py` | +5 linhas |
| T7 | 4 arquivos Lua | +60 linhas total |
| T8 | 1 arquivo Lua + talkaction | +20 linhas |
| T9 | `tools/test_harness/src/action.rs` | +60 linhas |
| T10 | `tools/test_harness/src/main.rs` | +30 linhas |

**Total Fase 1**: ~180 linhas Rust + ~70 linhas Lua/SQL. **Baixo risco.**

---

## 6. Riscos

### R1. Race condition: invitee ve 0xA4 antes de ser "seu turno"
- **Probabilidade**: media. Canary e Rust podem emitir pacotes em ordens
  sutilmente diferentes.
- **Mitigacao**: `Action::Wait { ms: 300 }` entre acoes cross-actor ja esta
  nos YAMLs. Se flakiness aparecer, aumentar para 500ms.
- **Impacto**: golden diverge — DIVERGE esporadico. Nao crash.

### R2. Sequence counter drift em conexoes paralelas
- **Probabilidade**: baixa. Cada `Connection` tem `client_seq`/`server_seq`
  proprios — nao compartilham estado.
- **Mitigacao**: ja implementado em `connection.rs`. Verificado.

### R3. TCP port/duplicate-login flakes com 2+ conexoes
- **Probabilidade**: baixa. Cada conexao usa HTTP login + TCP distintos.
- **Mitigacao**: ja testado indiretamente (stress test com 100 bots rodou).

### R4. Drain quiet window interacoes multi-actor
- **Probabilidade**: media. Se actor A esta drenando com `quiet=400ms` e
  actor B tambem deveria receber packets, o timing entre `send_raw` e
  `drain_packets` pode capturar pacotes em cases erraticos.
- **Mitigacao**: cada actor drena **apenas seu socket** (ja garantido por
  `pool.get_mut(actor_id)`). Side-channel fica na fila OS do outro socket
  ate o proximo drain dele.
- **Impacto**: golden com ordem divergente — DIVERGE. Test-fix: aumentar
  quiet_ms, nao bug do servidor.

### R5. `/test_whoami` pode nao existir em prod canary — mensagens orphan
- **Probabilidade**: alta se nao implementado em T2.
- **Mitigacao**: checar talkaction registrada antes do run; fail-fast com
  mensagem clara.

### R6. Custo de manutencao: duplicacao de talkactions em 2 projetos
- **Probabilidade**: real. Canary C++ e Rust tem datapacks separados.
- **Mitigacao**: criar sub-diretorio `data-test/` com talkactions de teste
  exclusivas, symlink entre os dois projetos em ambientes de teste.

### R7. `creature_id` instavel entre runs
- **Probabilidade**: media. Canary aloca cids sequencialmente; se outro
  char loga primeiro, o cid muda.
- **Mitigacao**: `/test_whoami` **sempre** depois do login = valor correto,
  nao cacheado. O cid entra no payload apenas no momento da acao, nao no
  golden (que usa `match_desc` estavel).

### R8. Incompatibilidade de golden entre ordens de declaracao de actors
- **Probabilidade**: baixa. Ordem em `actors:` eh estavel (insertion order
  preservada em `ConnectionPool.order`).
- **Mitigacao**: documentar: NAO reordenar `actors:` apos gravar golden.

---

## 7. Ordem de execucao recomendada

Priorizar casos READY (8 de 16):

1. **T1** seed th_hunter (30min) -> desbloqueia casos 01, 02, 11, 14.
2. **T2** /test_whoami (1-2h) -> pre-requisito de T4.
3. **T3** capture actor_cids (2h) -> cola T2 ao pipeline.
4. **T4** resolver sentinels cross-actor (2h) -> agora 8 casos READY gravam ouro valido.
5. **T5** gravar goldens Canary (1-2h) -> primeiros MATCH em multi_conn.
6. **T6** replay integration (30min) -> crossval report mostra multi_conn.

**Checkpoint**: esperado 6-8 MATCH de 16 em ~8h.

7. T7 guild talkactions -> +3 casos.
8. T8 trade timeout -> +1 caso.
9. T9 guild actions -> +1 caso.
10. T10 channel id -> +1 caso.

**Checkpoint final**: 12-14 MATCH de 16 em ~16h.

Os 2-4 remanescentes sao F2 (barrier/paralelismo) e ficam para depois.

---

## 8. Definicao de "pronto"

Fase 1 considerada completa quando:
- [ ] `cargo build --release` (zero warnings)
- [ ] `cases/multi_conn/01_party_invite_real.yaml` records + replays MATCH vs Canary
- [ ] Pelo menos 6 dos 8 casos READY produzem goldens validos
- [ ] `crossval_full_report.md` mostra `multi_conn` com pelo menos 6 MATCH
- [ ] Regressao zero nos 388 MATCH atuais (99.7%)
- [ ] `MULTI_CONN.md` + este doc atualizados com status pos-execucao
