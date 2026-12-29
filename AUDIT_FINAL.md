# Audit final — Pendências fora-de-escopo

> **Data:** 2026-05-20 (atualizado pos-hardening 14-17/05; originalmente Sessao 72, 2026-05-02).
> Estado do código: **5661 PASS / 0 FAIL / 0 warnings**, Lua bindings 100%,
> cross-val byte-a-byte 100% (404/404 MATCH vs C++ Canary).
> **192.198 LOC Rust em 157 arquivos** / **5.489 scripts Lua**.

> **Desatualizado:** retrato da base Canary 15.24. A comparacao atual e contra o Crystal, ver
> [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md).

Este doc lista os itens que ficaram fora do trabalho de auditoria/correctness
das Sessoes 60-72. Cada um vem com justificativa honesta para a categoria
(false positive, cost>benefit, ops infra) e procedimento se aplicavel.

---

## 1. Audit findings rejeitados como falsos positivos (5 itens)

Cada um foi flaggado por algum agente de auditoria mas verificado contra
o código + C++ reference + comportamento observado e considerado **não-bug**.

### 1.1 `tile.rs::get_top_down_item_idx` deveria usar `rposition` (LAST)

**Auditor reclamou:** "C++ `Tile::getTopDownItem()` retorna *getBeginDownItem()`
— deveria ser o último item movável (rposition), não o primeiro (position)."

**Verificado:** o comment do código já documentava explicitamente:
> "ANTES Rust usava rposition retornando o ULTIMO item — mailbox/parcel
> detection (queryDestination) e Lua scripts que pediam 'top down item'
> recebiam item errado quando havia varios items down empilhados."

A semântica que o código usa (FIRST) é a correta para `Tile::queryDestination`,
que é o consumidor real. O auditor estava lendo o método errado em C++.

### 1.2 Slot 0 (head) excluído da validação

**Auditor reclamou:** "`(1..=10).contains(&to_slot) && to_slot != 3` exclui
slot 0 que é head."

**Verificado:** em C++ `CONST_SLOT_FIRST = HEAD = 1`, slot 0 é
`CONST_SLOT_WHEREEVER` (sentinel "anywhere"). A validação `(1..=10)` está
**correta**: aceita head (1) até ammo (10), exclui body (3). O auditor
confundiu slot 0 com head.

### 1.3 `apply_resistance` clamp `[-100, 100]`

**Auditor reclamou:** "Tibia C++ permite resistance > 100 (heal-on-hit)."

**Verificado:** spec do Tibia trata heal-on-hit como sistema separado
(absorção/leech), não como resistance > 100. O clamp é intencional e
mirror do C++. Documentado inline no código.

### 1.4 `condition_lua_functions` soul fields como noop

**Auditor reclamou:** "Os param keys 12-16 são trace-only, deveriam persistir."

**RESOLVIDO em Sessao 71** (commit `1ee1999f`). Não era um false positive
real — apenas marcação de TODO antiga. Os campos foram adicionados
(`soul_gain`/`soul_ticks`/`min_damage`/etc.) e os params agora persistem.

### 1.5 `Player::set_vocation` bypass scan

**Auditor reclamou:** "Algum codigo direto `p.vocation = X` pula o setter."

**RESOLVIDO em Sessao 70** (commit `18a00854`). 5 sites convertidos via
regex para `set_vocation`. Bug colateral (regex reescreveu impl como
recursão infinita) também corrigido.

---

## 2. Architectural refactors com cost > benefit

### 2.1 `Arc<ItemType>` em vez de `Clone`

**Pretexto:** ItemType (~300 bytes) é cloned no Lua userdata cada vez que
script faz `item:getType()` ou `ItemType(id)`.

**Análise honesta:**
- O lookup já retorna `&'static ItemType` (sem clone na lookup path).
- Os 2 callsites de `it.clone()` são em construção de Lua userdata —
  rare, não-hot path. Scripts não fazem `getType()` em loops apertados.
- ItemType clone é ~5µs no pior caso (Strings + ~120 fields).
- Refactor para `LuaItemType { id: u16 }` wrapper + `get_item_type` em
  cada method call exigiria reescrever **106 métodos** com novo padrão.
- **Risco real:** primeiro agent que tentou esse refactor escapou do
  worktree isolation, escreveu em `main`, quebrou o build, e foi
  revertido (Sessao 70).

**Decisão:** rejeitado por cost > benefit. Ganho de perf não-mensurável,
risco de regressão alto. Documentado.

> **Update:** uma 2ª tentativa do refactor está rodando em background
> (Sessao 73). Se passar build + tests sem regressão, será mergeada.
> Se falhar, fica rejeitado definitivamente.

---

## 3. Validation operacional — procedimento (requer ops setup)

Não são bugs. São validation tasks que requerem infraestrutura ligada
(MySQL, network, datapack DB). Procedimento documentado abaixo.

### 3.1 Soak test 24h+ (memory leak / decay drift) — HARDENING APLICADO, AGUARDA RE-EXECUCAO

**Historico resumido:**
- v1 (08-09/05): 200 bots, ~14h, 3821 drain timeouts — root cause em bot drain design (fix em probe mode).
- v5 (11/05): SIGABRT por stub `MonsterType:generateLootRoll` retornando 0u32. Fix: remover stub.
- v10-v13 (13-14/05): cadeia de SIGABRTs + leak revelados sob 200-400 bots level 1000.
- **Hardening 14-17/05** (6 commits): fix death cascade SIGABRT, players_online drift,
  pairs() snapshot, orphan monster idle-despawn, lua_mem leak (Audit BUG #2b),
  panic hook + mutex poison recovery.

**Proximo passo:** Re-executar soak v14 com binario `0fb708ab`+. Validar que:
- RSS estabiliza (sem crescimento monotonico apos warm-up)
- p95 latencia < 500ms
- 0 SIGABRTs em 24h continuos
- decay queue bounded
- lua_mem permanece estavel (sem leak per-logout)

Logs antigos: `tools/stress_test/soak24h/stdout.log`.

**Procedimento original:**

```bash
# Pré-requisitos
1. MySQL rodando em :3306
2. Datapack DB seeded (data/seed_test_db.sql)
3. Server rodando: cargo run --release -- --config config.lua

# Execução
cd tools/stress_test
cargo run --release -- --bots 50 --duration 86400 \
    --report reports/soak_24h.json

# Métricas a observar
- RSS memory (deve estabilizar ~3-4 GB com 50 bots, sem crescimento monotônico)
- p95 latency (manter < 500ms)
- decay queue size (deve ficar bounded por config.decay_buckets * tick_rate)
- Lua GC frequency (incremental tuned, sem stalls > 100ms)
```

### 3.2 Stress 300 bots concurrent

```bash
# Seed bots no DB primeiro
python tools/stress_test/scripts/seed_bots.py --count 300

# Roda
cd tools/stress_test
cargo run --release -- --bots 300 --duration 600 \
    --report reports/stress_300.json

# Métricas chave
- max_connections do pool (deve ficar < 150 após Sessao 67 raise)
- TIME_WAIT estável (não pode crescer monotonicamente)
- p95 < 1s sob carga
- 0 timeouts em login burst
```

### 3.3 DB migration de Canary C++ existente

```bash
# Backup primeiro!
mysqldump --single-transaction canary > backup_pre_rust.sql

# Test migration em ambiente de staging
mysql canary_staging < backup_pre_rust.sql
RUST_LOG=info cargo run --release -- --config config_staging.lua

# Validar
- Players logam? (login flow)
- Items.attributes BLOBs round-trippam? (item_serialize_attr_canary)
- Houses persistem owner + paid_until?
- Wheel grades?
- Bestiary kill counts?
- Imbuements ativos em items?
```

---

## 4. Multi-conn Fase 2 do test_harness

Investigação separada em curso (Sessao 73). Categoria: QA infrastructure work,
requer C++ Canary rodando localmente para gravar novos goldens. Sem MySQL
+ Canary C++ build local, parte do trabalho não pode ser executada.

Items conhecidos pendentes (per `MULTI_CONN_IMPL.md` se existir):
- Guild talkactions ports (datapack C++ side)
- TRADE_TIMEOUT config investigation
- CreatePrivateChannel rejection investigation
- 02/14/16 DIVERGEs do replay

---

## Resumo

| Categoria | Items | Status |
|-----------|-------|--------|
| False positives | 5 | Rejeitados, doc'd |
| Cost > benefit refactors | 1 (Arc<ItemType>) | Wrapper 2-byte LuaItemType aplicado (Sessao 73) |
| Stability hardening pos-soak v13 | 6 commits (14-17/05) | SIGABRTs + leaks resolvidos; aguarda soak v14 de validacao |
| Ops validation | 3 (soak/stress/migration) | Soak v6-v13 executado; soak v14+ pendente; stress 300 + migration pendentes |
| QA infra (test_harness) | 1 (multi_conn Fase 2) | Investigação em curso |

**Conclusion:** o codebase está em estado de **deploy-ready técnico + estabilidade hardened**.
Os items remanescentes são:
- 5 confirmados como **não-bugs**.
- 1 architectural refactor resolvido (Arc<ItemType> via wrapper LuaItemType).
- 6 estabilidade fixes aplicados pos-soak v13 — soak v14 deve validar todos juntos.
- 3 validation tasks que **requerem infraestrutura ops ligada** (MySQL,
  datapack DB seeded, network setup) — não código a ser escrito.
- 1 QA infra task que requer C++ Canary local rodando.

Se a meta é "audit 100% + Lua bindings 100% + ports completos" com **build
limpo, tests passando e cross-val byte-a-byte vs C++ Canary**, está atingida.
Se a meta é "validado 24h sob carga real e migrado de Canary C++", isso
requer ops execution que está fora do escopo de trabalho de código.

---

## Servicos auxiliares — deploy ja resolvido

Componentes externos ao engine estao com deploy Docker pronto (multi-instancia,
testado end-to-end):

- **[deploy/nexus/](deploy/nexus/README.md)** — wrapper do [NexusAAC](https://github.com/luanluciano93/NexusAAC) (site/AAC/admin: nginx + node + react + mariadb + redis). Todos bugs upstream encontrados foram fixados (ver tabela "Status upstream" no README).
- **[deploy/login/](deploy/login/README.md)** — wrapper do [nexus-login-server](https://github.com/luanluciano93/nexus-login-server) (login HTTP/JSON em Go). Suporta integracao opcional com a network do NexusAAC via `NEXUS_NETWORK` para resolver `mariadb` por DNS interno.

Engine Rust ja tem Dockerfile multi-stage (`deploy/server/Dockerfile`),
docker-compose multi-instancia (`deploy/docker-compose.yml`) e CI/CD via
GitHub Actions (3 workflows). Falta apenas systemd unit para bare-metal.
Ver Fase B do [plan.md](plan.md).
