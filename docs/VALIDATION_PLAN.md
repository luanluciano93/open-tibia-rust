# Plano de Validacao Operacional — Open Tibia Rust

**Data:** 2026-05-20 (atualizado pos-hardening 14-17/05)
**Objetivo:** Autenticar que o Open Tibia Rust funciona 100% identico ao Canary C++
sob condicoes reais de producao.

> A base de referencia mudou para o Crystal Server ([CRYSTAL_PORT.md](CRYSTAL_PORT.md)). Este plano e os
> resultados abaixo valem para a base Canary 15.24. A comparacao de pacotes ja foi refeita contra o Crystal (etapa 9 do
> porte); soak, stress e migracao de banco real ainda nao.

**Pre-requisito:** o codigo esta estruturalmente completo:
- 192.198 LOC Rust, 157 arquivos / 5.489 scripts Lua
- 5661 unit tests PASS / 0 FAIL / 0 warnings
- 404/404 cross-val byte-a-byte vs C++ Canary (100%)
- 2659/2659 Lua bindings (100%)
- 106/106 C2S packets, 70/70 S2C variants
- Docker multi-stage + CI/CD GitHub Actions operacionais
- Prometheus exporter + dashboards Grafana (`deploy/observability/`)
- Hardening pos-soak v13 aplicado: panic hook, mutex poison recovery,
  6 fixes de SIGABRT/leak (lua_mem leak, generateLootRoll, pairs() snapshot,
  players_online drift, orphan monster idle-despawn, death cascade)

O que falta e **validacao operacional** — provar que funciona igual ao C++
sob carga real, com dados reais, e com o client real. Soak v14+ pos-hardening
e o proximo passo critico.

---

## Fase 1 — Resolver drain timeouts do soak test (BLOQUEANTE)

**Contexto:** soak com 200 bots rodou ~14h (08-09/05/2026) mas produziu ~3821
warnings de `drain > 2s`, indicando que o server nao processa pacotes rapido
o suficiente sob carga sustentada.

**Logs:** `tools/stress_test/soak24h/stdout.log`

### Diagnostico (09/05/2026)

**Root cause identificado:** O problema NAO e do server. O server opera corretamente
com batching (MAX_BATCH=512, COALESCE_WINDOW=15ms). O gargalo e do stress test:

- `drain_quiet_ms=150ms` — bot espera "silencio de 150ms" apos cada acao
- Com 200 bots caminhando, broadcasts chegam a cada ~15ms continuamente
- O drain loop nunca encontra 150ms de silencio → timeout de 2s

**Fix aplicado:** Stress test agora usa **probe mode** como default para multi-bot:
latencia = time-to-first-packet, drain pós-ação usa 20ms (flag `--legacy-drain`
restaura o comportamento antigo se necessario).

### Passos

1. ~~**Diagnosticar root cause**~~ — CONCLUIDO. Broadcast cross-bot no bot design.

2. ~~**Instrumentar metricas de tick**~~ — JA EXISTEM. `src/rust/metrics/mod.rs`
   possui histogramas de tick_duration, tcp_write, mpsc_wait, batch_size, etc.
   Output `[metrics]` logado periodicamente.

3. **Re-executar soak 200 bots / 24h:**

   **v2 (internal bot, probe mode):** rodou 36min antes do server reiniciar
   (causa: troca de DB no config.lua durante debug). 0 drain timeouts em 36min,
   247k actions a 114/s, p50=0ms. Probe mode validado.

   **v3 (external bot — otimized-bot-stress, gameplay fiel):** ATIVO desde
   09/05/2026 ~20:57 UTC-3. 200 bots com potions ativas, challenge-first
   compatibility fix habilitado. Comando:
   ```bash
   # via systemd-run no WSL (unit: soak-v3)
   canary-stress-bot 200 --host 127.0.0.1 --game-port 7173 \
       --login-url http://127.0.0.1:7778/login --no-tui \
       --duration 86400 --enable-walk --enable-attack --enable-spell
   ```

4. **Analisar relatorio** — confirmar 0 disconnects, RSS estavel, latencia OK.
   Logs em `tools/stress_test/soak24h/` (journalctl -u soak-v3).

### Criterio de sucesso

- [ ] 24h sem crescimento monotonico de RSS
- [ ] p95 latencia < 500ms
- [ ] 0 drain timeouts
- [ ] Decay queue size bounded
- [ ] Lua GC sem stalls > 100ms

---

## Fase 2 — Stress test 300 bots concorrentes (BLOQUEANTE)

**Contexto:** validar comportamento sob carga maxima alvo (300+ players
simultaneos). Pool MySQL foi raised para 50 conexoes na Sessao 67.

### Pre-requisitos

- Fase 1 concluida (soak 200 limpo)
- 300 bot accounts seedados no MySQL

### Passos

1. **Seed bots:**
   ```bash
   python tools/stress_test/scripts/seed_bots.py --count 300
   ```

2. **Executar stress:**
   ```bash
   cd tools/stress_test
   cargo run --release -- --bots 300 --duration 600 \
       --report reports/stress_300.json
   ```

3. **Analisar relatorio.**

### Criterio de sucesso

- [ ] Pool MySQL max_connections < 150
- [ ] TIME_WAIT estavel (nao cresce monotonicamente)
- [ ] p95 latencia < 1s sob carga
- [ ] 0 timeouts em login burst
- [ ] 0 actionsend errors
- [ ] Server nao crashou, sem panics

---

## Fase 3 — DB migration de Canary C++ existente (BLOQUEANTE)

**Contexto:** provar que um banco de dados de um servidor C++ Canary ativo
funciona no Open Tibia Rust. O servidor leva o banco para o schema 70 do Crystal ao
iniciar; os testes de `src/rust/database/schema_tests.rs` cobrem isso com dados criados
para o teste. Falta provar com um banco real, inclusive os BLOBs de items.attributes.

### Passos

1. **Dump do banco C++:**
   ```bash
   mysqldump --single-transaction canary > backup_pre_rust.sql
   ```

2. **Restaurar em staging:**
   ```bash
   mysql canary_staging < backup_pre_rust.sql
   ```

3. **Iniciar server Rust apontando para staging:**
   ```bash
   RUST_LOG=info cargo run --release -- --config config_staging.lua
   ```

4. **Validar round-trip de dados:**

### Criterio de sucesso

- [ ] Players logam normalmente (login flow completo)
- [ ] Items.attributes BLOBs round-trippam (`item_serialize_attr_canary`)
- [ ] Houses persistem owner + paid_until
- [ ] Wheel of Destiny grades preservados
- [ ] Bestiary kill counts preservados
- [ ] Imbuements ativos em items funcionam
- [ ] Depot, inbox, stash intactos
- [ ] Market offers ativas visíveis e funcionais
- [ ] Guild memberships + ranks preservados
- [ ] Storage values (quests progress) corretos

---

## Fase 4 — Teste com client real (RECOMENDADO)

**Contexto:** bots validam protocolo, mas o client CipSoft real e o teste
definitivo de que os pacotes S2C estao corretos (sem visual glitches, sem
dessincronia de estado).

### Pre-requisitos

- Fase 1 e 2 concluidas (server estavel sob carga)
- Client CipSoft configurado para conectar na porta do Rust (7173 ou 7273)
- Login HTTP funcionando (Znote AAC porta 80 ou nexus-login-server porta 7779)

### Passos

1. **Login completo:** HTTP login → game TCP handshake → character list →
   entrar no mundo

2. **Gameplay basico:**
   - Walk (8 direcoes + autowalk A*)
   - Subir/descer andares
   - Abrir/fechar containers (mochila, depot, inbox)
   - Equipar/desequipar items

3. **Combate:**
   - Atacar monstro melee
   - Usar spell (exori, exura)
   - Usar rune (SD, UH)
   - Matar monstro — verificar loot, XP
   - Morrer — verificar XP loss, blessings, corpo

4. **Interacao social:**
   - Chat (default, trade, world)
   - Private message
   - Party (convidar, entrar, sair, XP share)
   - Trade entre 2 players

5. **NPCs:**
   - Dialogo completo (hi → trade → buy → sell → bye)
   - Blessings NPC
   - Travel NPC (viagem entre cidades)

6. **Sistemas avancados:**
   - Cyclopedia (character info, items, map)
   - Bestiary (verificar tracking automatico)
   - Prey system (selecionar, bonus)
   - Forge (fusao)
   - Daily reward (shrine)

7. **Persistencia:**
   - Logout e re-login — verificar que tudo foi salvo
   - Esperar auto-save (10 min) e re-login
   - Verificar items, posicao, conditions, cooldowns

### Criterio de sucesso

- [ ] Login/logout sem erros
- [ ] Zero visual glitches no client
- [ ] Combate funciona identico ao C++
- [ ] NPCs respondem corretamente
- [ ] Todos os sistemas avancados funcionam
- [ ] Save/load preserva 100% do estado do player
- [ ] Nenhum "packet error" no client

---

## Fase 5 — TODOs/FIXMEs residuais (NAO BLOQUEANTE)

**Contexto:** 9 comentarios TODO/FIXME restantes no codigo. Nenhum causa crash
ou erro funcional, mas representam gaps menores de implementacao.

### Items

| # | Arquivo | Linha | Descricao | Severidade |
|---|---------|------:|-----------|------------|
| 1 | `lua/functions/combat_functions.rs` | 55 | Condition struct falta campos `soul_gain`/`soul_ticks` | LOW — noop logado |
| 2 | `lua/functions/network_functions.rs` | 529 | u64 alto em LuaJIT precisa string encoding | LOW — edge case |
| 3 | `lua/environment.rs` | 2823 | Investigar se vale forcar ambos nomes de binding | LOW — cosmético |
| 4 | `world/tile.rs` | 290 | Implementar `checkNpcCanWalkIntoTile` | MED — NPC pathfinding |
| 5 | `server/protocol/game_loop.rs` | 1170 | FIXME: guild_id/rank/nick sao owned strings | LOW — perf |
| 6 | `game/tick.rs` | 1443 | Player record tracking | LOW — feature |
| 7 | `game/combat_system.rs` | 2645 | Spell dispatch hooks pendentes | LOW — edge case |
| 8 | `game/decay_system.rs` | 3 | TODOs herdados da auditoria de decay | LOW — doc |
| 9 | `game/house_system.rs` | 203 | Referencia a TODO anterior em world/house.rs | LOW — doc |

### Procedimento

Para cada item:
1. Ler o C++ de referencia para entender o comportamento esperado
2. Implementar ou remover o TODO se for false positive
3. Rodar `cargo test --release` apos cada fix

### Criterio de sucesso

- [ ] 0 TODOs/FIXMEs restantes (ou convertidos em issues trackeadas)

---

## Fase 6 — Completar infra ops (NAO BLOQUEANTE para testes)

**Contexto:** infra basica (Docker + CI) esta pronta. Faltam componentes de
observabilidade e documentacao operacional para producao real.

### Items

| # | Item | Esforco | Saida esperada |
|---|------|---------|----------------|
| 1 | systemd unit file | S | `deploy/systemd/open-tibia-rust.service` |
| 2 | Prometheus exporter | M | Endpoint `/metrics` em `src/rust/metrics/` |
| 3 | Grafana dashboard | M | `deploy/grafana/open-tibia-rust-dashboard.json` |
| 4 | Runbook operacional | M | `docs/runbook.md` |
| 5 | config.lua reference | S | `docs/config_reference.md` |
| 6 | Pre-launch checklist | S | `docs/launch_checklist.md` |

### Metricas Prometheus alvo

```
otr_players_online              (gauge)
otr_tick_duration_seconds       (histogram)
otr_lua_call_duration_seconds   (histogram, label: binding)
otr_db_query_duration_seconds   (histogram, label: query)
otr_packets_processed_total     (counter, label: opcode)
otr_pool_connections            (gauge, label: state=active|idle)
otr_memory_rss_bytes            (gauge)
```

### Criterio de sucesso

- [ ] systemd unit funcional em Linux
- [ ] Prometheus scrapeando metricas do server
- [ ] Dashboard Grafana com paineis de players, tick, pool, memoria
- [ ] Runbook cobrindo: startup, shutdown, backup, restore, troubleshoot
- [ ] config.lua com todas ~20 keys documentadas
- [ ] Pre-launch checklist verificado

---

## Ordem de execucao e dependencias

```
Fase 1 (drain timeouts)
    │
    ▼
Fase 2 (stress 300)
    │
    ▼
Fase 3 (DB migration) ──────┐
    │                        │
    ▼                        ▼
Fase 4 (client real)    Fase 5 (TODOs)
    │                        │
    ▼                        ▼
Fase 6 (infra ops) ◄────────┘
    │
    ▼
 PRODUCAO
```

**Fases 1→2→3→4** sao sequenciais (cada uma depende da anterior).
**Fase 5** pode rodar em paralelo com 3 e 4.
**Fase 6** pode rodar em paralelo com tudo, mas so tem valor apos 1-3.

---

## Definition of Done — producao real

Todos os checkboxes abaixo marcados = pronto para deploy publico:

- [ ] Fase 1: soak 24h limpo (0 timeouts, RSS estavel, p95 < 500ms)
- [ ] Fase 2: stress 300 limpo (0 timeouts, p95 < 1s)
- [ ] Fase 3: DB migration round-trip completo
- [ ] Fase 4: client real sem glitches
- [ ] Fase 5: 0 TODOs/FIXMEs (ou trackeados em issues)
- [ ] Fase 6: observabilidade minima (Prometheus + runbook)
- [ ] CI verde no main por 1 semana consecutiva
- [ ] Deploy em servidor de baixo trafego (~50 players) por 1 semana

Apos tudo: migrar trafego completo.
