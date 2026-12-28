# Open Tibia Rust — Roadmap

**Data:** 2026-05-20
**Estado:** deploy-ready tecnico + estabilidade hardened (15-17/05), validacao operacional em re-execucao.

---

> **Prioridade atual: porte para o Crystal Server** (protocolo 15.30). Etapas e diferencas em
> [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md). As fases abaixo foram escritas para a base Canary 15.24.

## Snapshot atual

| Camada | Status | Detalhe |
|--------|--------|---------|
| **Codigo** | Verde | 186.9k LOC (297 arquivos), 0 warnings, 4.199 testes PASS, 0 `unimplemented!()` |
| **Protocolo** | Verde | 106/106 C2S, 70/70 S2C. O cross-val 404/404 e do 15.24 contra o Canary; o 15.30 ainda nao foi comparado |
| **Lua bindings** | Verde | 1.389 dos 1.390 metodos do Crystal; os sem efeito estao em `docs/CRYSTAL_PORT.md` |
| **Testes ao vivo** | Verde | Test harness 259/259 self-replay; replay vs C++ Canary 100% (3 SKIPs documentados) |
| **Estabilidade** | Verde | Panic hook + mutex poison recovery + 4 SIGABRT fixes (15-17/05); lua_mem leak fix; orphan monster idle-despawn |
| **Validacao operacional** | Amarelo | Soak v6-v13 executado (200-400 bots, ate ~12h); soak v14+ pos-hardening pendente; stress 300 e DB migration pendentes |
| **Deploy automation** | Verde | Engine: Dockerfile multi-stage + docker-compose + CI (3 workflows). Aux: deploy/nexus + deploy/login prontos |
| **Observabilidade** | Verde | Prometheus exporter + dashboards Grafana (deploy/observability/); histogramas internos + p50/p95/p99 |
| **Documentacao ops** | Amarelo | docs/VALIDATION_PLAN.md publicado; runbook + launch_checklist sao pendentes (referenciados como concluidos em Fase C, mas arquivos nao existem ainda) |

> Detalhes de pendencias fora-de-escopo, false positives e cost > benefit refactors estao em `AUDIT_FINAL.md`.

---

## Como ler este roadmap

Quatro fases prioritizadas. **A e B sao gargalo para producao real**; C e D agregam valor mas nao bloqueiam.

| Fase | Bloqueia producao? | Effort total | Tipo |
|------|:---:|:---:|------|
| **A — Validacao operacional** | SIM | ~3-4 sem | Ops + Testing |
| **B — Deployment automation** | Recomendado | ~2-3 dias | DevOps |
| **C — Observabilidade + runbooks** | Nao | ~2 sem | Ops + Docs |
| **D — Refactors / nice-to-have** | Nao | ~4-6 sem | Codigo |

Cada item: **titulo** | **effort** (S/M/L) | **tipo** | **bloqueio**.

---

## Fase A — Validacao operacional (BLOQUEANTE)

Sem isso, nao ha base empirica para garantir comportamento sob carga real. Procedimentos
detalhados em `AUDIT_FINAL.md` §3. Bot externo: `otimized-bot-stress` (WSL2).

### A1. Soak test 24h+ — L — Ops/Testing — EM EXECUCAO

Pool de 200 bots concorrente por 24h. Metricas a observar:
- RSS memory deve estabilizar (sem crescimento monotonico apos warm-up)
- p95 latencia < 500ms
- Decay queue size bounded por `config.decay_buckets * tick_rate`
- Lua GC frequency (incremental tuned, sem stalls > 100ms)
- TIME_WAIT estavel
- Sem panics, sem deadlocks de pool MySQL

**Pre-requisitos:** MySQL up, datapack DB seeded, 200 bot accounts seedados.

**Historico:**
- v1 (08-09/05): 200 bots, ~14h, 3821 drain timeouts → root cause: bot drain design
  (quiet_window 150ms impossivel sob broadcast constante de 200 bots)
- v2 (09/05): fix aplicado — probe mode como default (time-to-first-packet + 20ms swallow).
  Smoke test 200 bots / 5 min: ZERO timeouts, p95=0ms. Soak 24h lancado — rodou
  36min antes de reinicio do server (troca de DB durante debug). 0 drain timeouts.
- v3 (09/05 ~20:57 BRT): **bot externo (otimized-bot-stress)** — gameplay fiel com
  potions, attack, walk, spells. 200 bots. Fix de protocolo: challenge-first mode
  para bots que nao enviam server name.
  Pre-teste 2min: 200/200 login OK, 0 disc, 18.7k potions, avg latency 0.3ms.
- v4 (11/05 ~17:39 BRT): 200 bots, 86400s (24h). systemd unit `soak-v4`.
  200/200 login OK em ~55s, 0 erros. Sem appearances.dat — bots nao andavam.
- v5 (11/05 ~19:34 BRT): 200 bots, 86400s (24h). systemd unit `soak-v5`.
  Com `--appearances-dat` — bots andam, exploram, A* pathfinding ativo.
  hp=185/185 mana=35/35 parseados corretamente.
  **CRASH** apos ~12h: SIGABRT no game-tick thread. Root cause: stub nativo
  `MonsterType:generateLootRoll` em `refs.rs` retornava `0u32` (number) ao inves
  de delegar para implementacao Lua que retorna table. Quando monstro morria,
  `ondroploot__base.lua:25` chamava `pairs(0)` → Lua error → SIGABRT.
  **Fix:** removido stub nativo de `refs.rs:8980-8987` para que `__index` fallback
  alcance `_G.MonsterType.generateLootRoll` (Lua). Stub em `monster_functions.rs`
  alterado para retornar `{}` (table) em vez de `0u32`.
- v6 (12/05 ~22:25 BRT): 200 bots, 86400s (24h). systemd unit `soak-v6`.
  Rebuild com fix do generateLootRoll + `.dockerignore` (build context 10GB → 7.8MB).
  Server rodando em Docker (deploy/docker-compose.yml), game port 7273 (host) → 7173 (container).
  Login server: nexus-login-server Docker na porta 7779, DB `rust2026`.
  200 contas bot seedadas no formato `NNNN@stressbot.com`, password `test` (SHA1).
  200/200 login OK, 0 erros. Bots ativos com walk, attack, spell.

- v10 (13/05 01:54 BRT): 200 bots, soak completo. **2 SIGABRT** (~3h e 9min depois)
  no game-tick thread, sem panic Rust explicito. Padrao: proximo a operacoes de
  save (duplicate-login race, autosave de house tiles). Adicionado em commit
  `0d8bdd9a`: panic hook global com `Backtrace::force_capture()` em main.rs,
  RUST_BACKTRACE=full no docker-compose.yml, recovery de PoisonError em
  `scheduler.lock()` em tick.rs.

- v11 (13/05 22:08 BRT): 200 bots com binario `0d8bdd9a`. Smoke test 30min:
  players=200, tick=3ms, lua_mem=60MB, 0 crashes, 0 panics. Parado para v12.

- v12 (13/05 22:49 BRT): **400 bots distribuidos** em 400 spawn coords unicas
  de monstros 1-2 estrelas (Trivial/Easy bestiary): Rotworm, Larva, Orc Warrior,
  Rat, Ghoul, etc. Seed: `gen_seed_400.py` parseia
  `data-otservbr-global/world/otservbr-monster.xml` (9.7MB) e filtra por
  `Stars = 1 ou 2` em arquivos `data-otservbr-global/monster/*.lua`. Resultado:
  223 monstros qualificados, 18868 spawn areas, 15991 em z=4..11. tick_last=4ms,
  lua_mem=62.5MB em 30min. 0 crashes apesar do dobro de carga vs v10.

- v13 (14/05 ~02:43 BRT): 400 bots **level 1000 sorcerer maglevel 85**
  (configuracao IDEAL para stress test) + equip + 1.4M HP potions + 1.4M Mana
  potions + 1.4M Sudden Death runes pre-seedados. Flags:
  `--enable-walk --enable-attack --enable-spell --enable-chase --enable-chat
  --chat-pool realistic --enable-heal --enable-potions --enable-rune-use
  --attack-spell-pool 'exori vis,exori flam,exori,...'`. Resultado: UseWithCreature
  saltou de 82/5s (v12) -> 838/5s (v13) = **+700% diversidade de pacotes**.
  Tick estavel 11-19ms. Revelou cadeia de SIGABRTs e leak de lua_mem que
  motivaram fase de hardening 14-17/05.

**Hardening cycle pos-soak v13 (14-17/05/2026):**

Cada SIGABRT/leak observado em v13 virou um commit isolado de fix. Soak v14+
deve re-validar todas as fixes simultaneamente.

| Commit | Data | Bug | Root cause |
|--------|------|-----|------------|
| `9f08f718` | 14/05 14:07 | SIGABRT em death cascade | `Creature`/`Monster` stubs no Lua dispatch + `db.escapeString` sem aspas |
| `74abdf4c` | 14/05 19:24 | `players_online` drift | metric store nao sincronizava com `player_count()` por tick |
| `09a8adda` | 14/05 22:25 | Stubs varios no fluxo Lua/game (PR #4) | Stubs antigos sem implementacao real |
| `e96851a2` | 14/05 22:33 | SIGABRT em game-tick | `pairs()` em tabela mutada concorrentemente — agora snapshot antes do handler |
| `3ef567ef` | 16/05 11:57 | Creature accumulation ilimitada | Monstros orfaos sem `idle-despawn` — adiciona timer |
| `0fb708ab` | 17/05 12:55 | `lua_mem` leak por logout (Audit BUG #2b) | per-cid registry state nao purgada em logout — agora purge no `on_logout` |

Apos 0fb708ab, soak v14 (200-400 bots, 24h+) e o proximo passo critico para
confirmar que RSS estabiliza e que nenhum SIGABRT remanescente aparece.

**Configuracao IDEAL de bots para stress test (a partir de v13):**

| Campo | Valor | Por que |
|-------|-------|---------|
| `level` | **1000** | Libera TODOS os spells/runes do jogo; dano alto = combate efetivo |
| `maglevel` | **85** | Necessario para Sudden Death rune ter dano real; permite SD/UH/exevo gran mas vis |
| `vocation` | 1 (Sorcerer) | Cobre mais spell paths que Knight; bots sao caster-friendly |
| `health/mana` | 1000/1000 | Suficiente para sustentar combate prolongado |
| `experience` | 4.2 bilhoes | ~level 1000 sorcerer; nao reseta level no save |
| `cap` | 10000 | Permite carregar potions/runes/gear sem hit de carry-cap |
| Posicao | spawn de monstro 1-2 estrelas | Garante combate imediato sem pathfinding longo |

**Mantras:**
- Level 8-100 = bots inuteis para stress test: nao conseguem usar runes,
  spells caros, ou potions de nivel medio (Strong Mana, Supreme HP).
- Level 1000 = max stress: cada bot e uma "fabrica" de pacotes 0x84
  (USE_ON_CREATURE rune) + 0x83 (UseItemWith potion) + 0x96 (cast spell).
- Vocation 1 (Sorcerer) preferido sobre 4 (Knight): caster paths sao
  mais usados pelo player base real e cobrem mais codigo do servidor.

**Seed scripts:**
- `gen_seed_400.py` — gera 400 bots level 1000 distribuidos em
  spawns de monstros 1-2 estrelas do bestiary
- `scripts/equip_bots.sql` (otimized-bot-stress) — gear Knight lvl 1000
  (bots tem cap 10000, equipa parcial; gera packets de UnequipItem)
- `scripts/setup_potions.sql` — 2000 Supreme HP + 2000 Strong Mana por bot
- `scripts/setup_runes.sql` — 2000 Sudden Death runes por bot
- Rodar nesta ordem com bots **OFFLINE** (server parado ou bots logged out).

**Flags ideais do bot stress (a partir de v13):**
```bash
--enable-walk --enable-attack --enable-spell --enable-chase \
--enable-chat --chat-pool realistic \
--enable-heal --heal-spell 'exura san' \
--enable-potions --health-potion-id 23375 --mana-potion-id 237 \
--enable-rune-use --rune-id 3155 \
--attack-spell-pool 'exori vis,exori flam,exori,exori min,exori mort,exori frigo,exori gran,exori mas'
```

**Comando (v6 — bot externo via WSL systemd):**
```bash
sudo systemd-run --unit=soak-v6 \
    ../otimized-bot-stress/target/release/canary-stress-bot 200 \
    --host 127.0.0.1 --game-port 7273 \
    --login-url http://127.0.0.1:7779/login \
    --appearances-dat ../otimized-bot-stress/data/appearances.dat \
    --no-tui --duration 86400 \
    --password test \
    --enable-walk --enable-attack --enable-spell
# Monitorar: sudo journalctl -u soak-v6 -f
```

**Infraestrutura v6 (Docker stack, test setup):**
- Server: Docker container via `deploy/docker-compose.yml`, port 7273:7173
- Login server: Docker container `login-tibia-rust`, port 7779, DB `rust2026`
- DB: `canary-dev-mariadb-1` (NexusAAC stack), DB `rust2026`, 314 contas (200 bots + 114 existentes)
- Bot accounts: `0001@stressbot.com` a `0200@stressbot.com`, password SHA1("test")
- MySQL: `max_connections=300` (raised durante teste; default 151 satura
  com 200+ players)

**Infraestrutura v5 (historico, NAO mais ativa):**
- Login server: `nexus-login-server` nativo na porta 7778 (systemd unit `login-rust`),
  DB `canary`, retorna `externalport=7173`
- Port forward: `socat TCP-LISTEN:7173,fork TCP:172.29.176.1:7173` (WSL→Windows
  gateway). Necessario porque o servidor roda no Windows e o bot no WSL
- Server bind: `ip = "0.0.0.0"` em config.lua (override de teste)

**Acao pos-soak:**
1. Reverter `ip = "127.0.0.1"` em config.lua
2. Documentar `max_connections` em deploy/server/ docs (300 = upper bound do
  alvo de carga; ajustar se subir de 300 para 500+)
3. Migrar para binario Linux nativo (eliminar socat, ip 0.0.0.0, firewall):
  build em `/tmp/canary-linux-build/release/open-tibia-rust` (no WSL).
  Vantagem: server e bot no mesmo namespace de rede, conexao via 127.0.0.1
  direto, sem overhead.

### A2. Stress test 300 bots concorrentes — L — Ops/Testing

Validar comportamento sob carga maxima alvo (300+ players). Pos-Sessao 67 o pool MySQL
foi raised para 50 conexoes.

**Pre-requisitos:** seed 300 bot accounts, server rodando.

**Comando (otimized-bot-stress via WSL):**
```bash
# Seed bots via scripts SQL em otimized-bot-stress/scripts/
# No WSL:
canary-stress-bot 300 \
    --host 127.0.0.1 --game-port 7173 \
    --login-url http://127.0.0.1:7778/login \
    --no-tui --duration 600 \
    --enable-walk --enable-attack --enable-spell
```

**Metricas chave:**
- max_connections do pool < 150
- TIME_WAIT estavel (nao cresce monotonicamente)
- p95 < 1s sob carga
- 0 timeouts em login burst
- 0 actionsend errors

### A3. DB migration de Canary C++ existente — M — Ops/Testing

Garantir compatibilidade com instalacoes existentes. Schema MySQL e identico, mas BLOBs
de items.attributes precisam round-trippar.

**Procedimento:**
```bash
mysqldump --single-transaction canary > backup_pre_rust.sql
mysql canary_staging < backup_pre_rust.sql
RUST_LOG=info cargo run --release -- --config config_staging.lua
```

**Validar:**
- Players logam (login flow)
- Items.attributes BLOBs round-trippam (`item_serialize_attr_canary`)
- Houses persistem owner + paid_until
- Wheel grades preservados
- Bestiary kill counts preservados
- Imbuements ativos em items

### A4. Bug-fix iteration loop — variavel — Codigo

Cada execucao de A1/A2/A3 pode revelar gaps que requerem fix de codigo. Reservar
margem para 2-3 ciclos de iteracao.

**Criterio de saida da Fase A:** soak 24h sem regressao de RSS/p95 + stress 300 sem
timeouts + migration test passando round-trip completo.

---

## Fase B — Deployment automation (RECOMENDADO)

### Status servicos auxiliares (ja prontos)

Componentes externos ao engine ja tem deploy Docker multi-instancia funcional:

- **[deploy/nexus/](deploy/nexus/README.md)** — wrapper do [NexusAAC](https://github.com/luanluciano93/NexusAAC) (site/AAC/admin). End-to-end testado, todos bugs upstream fixados.
- **[deploy/login/](deploy/login/README.md)** — wrapper do [nexus-login-server](https://github.com/luanluciano93/nexus-login-server) (login HTTP/JSON). Suporta integracao opcional com a network do NexusAAC para DNS interno (`DB_HOST=mariadb`).

Ambos seguem padrao project-name-agnostic: `INSTANCE` + `*_HTTP_PORT` no `.env` permitem rodar dev/staging em paralelo no mesmo host.

### B1. Dockerfile multi-stage (engine) — S — DevOps — CONCLUIDO

`deploy/server/Dockerfile` multi-stage: Rust bookworm build → runtime minimo.

### B2. docker-compose.yml — S — DevOps — CONCLUIDO

`deploy/docker-compose.yml` + `deploy/docker-compose.dev.yml` (hot-reload).
Stack: open-tibia-rust + MySQL. Multi-instancia via `INSTANCE` + offset de portas.
Helper: `deploy/up.sh`.

### B3. systemd unit file — S — Ops — PENDENTE

Deploy bare-metal (Linux). Restart policy, journald logging, user/group dedicados,
hardening (ProtectSystem, NoNewPrivileges, PrivateTmp). Em ambientes Docker o
docker-compose ja cobre orchestracao; o systemd unit e relevante para bare-metal.

**Saida prevista:** `deploy/systemd/open-tibia-rust.service` + `deploy/systemd/README.md`.

### B4. GitHub Actions CI/CD — M — DevOps — CONCLUIDO

3 workflows ativos em `.github/workflows/`:
- `ci.yml`: cargo build + test + clippy
- `datapack-startup.yml`: valida que server inicia com datapack completo
- `coverage.yml`: cobertura de codigo

### B5. .dockerignore + build cache — S — DevOps — CONCLUIDO

`deploy/server/.dockerignore` exclui `target/`, logs, etc.

---

## Fase C — Observabilidade + runbooks

### C1. Prometheus exporter — M — Infra — IMPLEMENTADO (basico)

Modulo `src/rust/metrics/prometheus.rs` expoe HTTP `/metrics` em formato
Prometheus 0.0.4. Mini-listener TCP sem deps adicionais. Habilitado via env:

```bash
CANARY_PROMETHEUS_BIND=127.0.0.1:9090 cargo run --release
curl http://127.0.0.1:9090/metrics
```

Metricas atuais:
- Counters: `otr_tick_total`, `otr_messages_processed_total`,
  `otr_tcp_writes_total{,_gt_20ms,_gt_100ms,_gt_500ms}`,
  `otr_lua_gc_manual_total`, `otr_tick_wall_gap_gt_{100ms,1s}_total`
- Gauges: `otr_players_online`, `otr_creatures_active`,
  `otr_uptime_seconds`, `otr_lua_memory_kb`, `otr_tokio_*`,
  `otr_phase_{incoming,combat,conditions,monster_ai,scheduler}_seconds`
- Summaries (count + p50/p95/p99 + mean + max): `otr_tcp_write`,
  `otr_mpsc_queue_wait`, `otr_lua_gc_collect`, `otr_world_msg_handle`,
  `otr_tick_wall_gap`, `otr_walk`, `otr_teleport`,
  `otr_zone_dispatch`, `otr_incoming`

**TODO (refinamento):**
- Per-opcode counter (`otr_packets_processed_total{opcode="..."}`)
- Per-handler quantiles (handler_hists ja existe internamente)
- DB query duration (precisa instrumentar `database/queries/*`)
- Pool connections gauge (sqlx::Pool::size() expoe)
- RSS memory bytes (libc/winapi nativo)

### C2. Grafana dashboard template — M — Infra — IMPLEMENTADO (basico)

JSON dashboard com paineis padrao: players, tick latency, pool MySQL, memoria, throughput
de pacotes.

**Saida:** `deploy/observability/grafana/dashboards/overview.json`,
provisioning em `deploy/observability/grafana/provisioning/` (datasources + dashboards),
stack via `deploy/observability/docker-compose.yml`.

### C3. Runbook operacional — M — Docs — PENDENTE

`docs/runbook.md` deve cobrir (proposto):
- Startup (cold/warm/dry-run) com sequencia de fases internas
- Graceful shutdown (SIGTERM handling, sequencia interna, shutdown forcado)
- Autosave (config de intervalo)
- Backup MySQL (manual, cron, tabelas criticas)
- Restore + recovery (completo, parcial, pos-crash)
- Migration checklist (Canary C++ → Rust) com pre/pos validacao e rollback
- Troubleshooting (8+ cenarios: startup, login, lag, crash, pool, TIME_WAIT, SIGABRT, lua_mem leak)
- Debug flags (RUST_LOG por subsistema)
- Prometheus metrics (setup, metricas disponiveis em `deploy/observability/`)
- Deploy Docker (stack, comandos, volumes, backup)

Material parcial ja existe (deploy/INFRASTRUCTURE.md, deploy/README.md, deploy/observability/),
mas a consolidacao em runbook unico nao foi escrita.

### C4. config.lua reference completo — S — Docs — PENDENTE

Documento dedicado com keys de `config.lua` (~30 entradas em 7 categorias:
rede, MySQL, rates, world type, features toggle, datapack, global save). Hoje
o `config.lua.dist` tem comentarios inline; falta visao consolidada.

### C5. Pre-launch checklist — S — Docs — PENDENTE

`docs/launch_checklist.md` previsto — sign-off com checkboxes para:
validacao operacional (A1-A3), deploy automation (B1-B5), observabilidade (C1-C2),
infraestrutura de producao (servidor, MySQL, firewall, DNS, login server, config),
backup/recovery, monitoramento, e tabela Go/No-Go.

---

## Fase D — Refactors / nice-to-have (NAO BLOQUEANTE)

### D1. Multi-conn Fase 2 do test_harness — M — QA

Cobrir cases de interacao multi-player (guild talkactions, trade, private channels).
Requer C++ Canary local rodando para gravar novos goldens.

Items conhecidos pendentes:
- Guild talkactions ports (datapack C++)
- TRADE_TIMEOUT config investigation
- CreatePrivateChannel rejection (case 15)
- 02/14/16 DIVERGEs do replay

### D2. Combat correctness audits — L — Codigo

Findings HIGH identificados em auditoria mas com cost > impact imediato:
- PvP damage halving formula edge case
- Leech 100x cap sob extreme stat builds
- XP loss on death formula corner case

Nao causam crash; afetam balanceamento.

### D3. Monster AI hardening — M — Codigo

- PZ aggro edge case (monster dropa target ao entrar PZ)
- Respawn blocking quando area cheia
- Pathfinding cross-floor com creature obstrucao

### D4. Datapack updates — variavel — Conteudo

O datapack e o do Crystal `bd77467a`, com as diferencas listadas na "Etapa 8" de `docs/CRYSTAL_PORT.md`. Atualizacoes
do Crystal podem ser trazidas comparando `data/` e `data-global/` com esse commit.

### D5. Performance polish — M — Codigo

Items identificados mas com ganho marginal:
- Arc<ItemType> retry (concluido em Sessao 73 via wrapper 2-byte LuaItemType)
- Spatial index granularity (16x16 → adaptive)
- Lua GC tuning sob workloads especificos

### D6. Protocol detection follow-up — S — Codigo — CONCLUIDO (refactor 26-27/05)

**Historico.** O `game.rs:handle_game_login_inner` original usava heuristica
de "todos os bytes em 0x20..=0x7E" para distinguir entre dois caminhos de
protocolo (server-name prefix vs length-prefixed). Heuristica gerava 16.719
panics em stress 300 quando o XTEA-encrypted login do bot calhava de comecar
com `0x01 0x00...` (cai em "old protocol", `packet_len = 1`, panica em
`&payload[0..4]`).

**Fix imediato (`game.rs:144`).** `packet_len == 0` -> `packet_len < 4`. Fechou
boundary check pendente. Pos-fix: 0 panics em stress 300. Mas era band-aid.

**Refactor (26-27/05).** Substituido pela detecao C++-equivalente:
1. Envia challenge primeiro (mimick `Connection::accept` + dispatcher async
   do `sendLoginChallenge`).
2. Le 2 bytes.
3. Aplica `parseProxyIdentification` literal: `byte[1] != 0x00 AND
   case_insensitive(bytes[0..2]) == config.serverName[0..2]` -> proxy ID;
   senao -> standard login packet com block_count header.
4. Removida a branch "old protocol" (byte-length raw) que era exclusiva do
   Rust e nao existe no C++ Canary.

**Arquitetura.** `connection.rs::read_first_message` agora delega para
`read_first_message_body(prefix, header_tail)` que e tambem usado por
`read_first_message_with_prefix(prefix)`. Permite reaproveitar os 2 bytes
ja lidos durante o peek de detecao de proxy ID sem re-read.

**Validacao.** Build limpo, 5662 unit tests pass, stress 300 (10min) com
0 panics e bots castando spells de Knight (Front Sweep, Berserk, Whirlwind
Throw, etc).

**Follow-up opcional.** Avaliar se a branch "proxy identification" e
necessaria (open-tibia-rust e single-server, sem gateway) e potencialmente
remover. Manter por enquanto para compatibilidade com clients que enviem
prefix.

---

## Definition of Done — producao real

Para sign-off de "production ready operacional":

- [ ] **A1** soak 24h: RSS estavel, p95 < 500ms, decay queue bounded (pos-hardening 15-17/05)
- [ ] **A2** stress 300 bots: 0 timeouts, p95 < 1s, pool MySQL < 150 conns
- [ ] **A3** DB migration: round-trip completo de instalacao Canary C++ existente
- [x] **B1+B2+B5** deploy automation Docker (Dockerfile multi-stage, compose, .dockerignore) — concluido
- [ ] **B3** systemd unit file para bare-metal — pendente
- [x] **B4** GitHub Actions CI/CD (3 workflows ativos) — concluido
- [ ] **B4** CI verde no main por 1 semana — monitorar estabilidade pos-hardening
- [x] **C1** Prometheus exporter funcional (`src/rust/metrics/prometheus.rs` + `deploy/observability/`)
- [x] **C2** Grafana dashboards basico (`deploy/observability/grafana/dashboards/overview.json` + provisioning)
- [ ] **C3** runbook operacional (`docs/runbook.md`) — pendente
- [ ] **C4** config.lua reference dedicado — pendente
- [ ] **C5** pre-launch checklist (`docs/launch_checklist.md`) — pendente

Apos isso: deploy em servidor publico de baixo trafego (~50 players) por 1 semana
antes de migrar trafego completo.

---

## Como contribuir

- **Fase A**: requer ambiente com MySQL + datapack seedado. Resultado e relatorio JSON +
  analise. Nao e codigo na maioria dos casos.
- **Fase B**: requer Linux + Docker. Nao e codigo Rust.
- **Fase C**: codigo Rust pequeno (exporter Prometheus) + docs + JSON Grafana.
- **Fase D**: codigo Rust em sub-areas especificas. Cada item tem `src/rust/<modulo>/CLAUDE.md`
  com contexto.

**Antes de comecar qualquer item:** ler `CLAUDE.md` raiz, este roadmap, e o `CLAUDE.md`
do modulo afetado. Ao fechar item: marcar checkbox aqui + atualizar doc do modulo.

---

## Apendice: arquivos referenciados

| Arquivo | Conteudo |
|---------|----------|
| `CLAUDE.md` | Visao geral, regras globais, ponteiros |
| `AUDIT_FINAL.md` | Pendencias fora-de-escopo, false positives, ops procedures |
| `README.md` | Overview publico do projeto |
| `docs/archive/PROTOCOL_AUDIT.md` | Audit historico do protocolo (referencia tecnica) |
| `src/rust/<modulo>/CLAUDE.md` | Doc por modulo (estrutura, gaps especificos) |
| `otimized-bot-stress` (WSL externo) | Bot pool tokio para soak/stress (ate 3000 bots) |
| `tools/test_harness/` | Replay byte-a-byte vs C++ Canary |
| `tools/lua_audit/` | Auditoria de bindings Lua |
| `tools/fuzz/` | Fuzzer cargo-fuzz no parser C2S |
