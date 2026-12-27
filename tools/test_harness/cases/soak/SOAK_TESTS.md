# Soak Tests — State drift, autosave, memoria e baseline de performance

Testes de longa duracao (minutos a dezenas de minutos) que exercitam
comportamentos do server impossiveis de observar em cases curtos
(<30s). Bugs de **state drift** — timers nao re-armados, conditions que
vazam, decay queues que crescem sem bound, autosave que trava o game
loop — so aparecem em sessoes longas.

## Resumo

| # | Case | Runtime | Foco |
|---|------|---------|------|
| 01 | `01_condition_drift_20min.yaml` | ~20m | Poison 5min + 15min pos-expiry (condition drift) |
| 02 | `02_decay_cycle_10min.yaml` | ~10m | Ciclo completo de decay de items |
| 03 | `03_regen_cycle_5min.yaml` | ~5m | HP/mana regen 1 -> max |
| 04 | `04_respawn_cycle_15min.yaml` | ~15m | Kill + wait respawn |
| 05 | `05_autosave_tick12000.yaml` | ~12m | Autosave em idle, sem overrun |
| 06 | `06_autosave_with_activity.yaml` | ~12m | Autosave com dirty state variado |
| 07 | `07_autosave_consistency.yaml` | ~12m | Autosave + simula logout |
| 08 | `08_mem_50_monsters_spawn_kill.yaml` | ~1m | Stress: 50 spawns + kill + retain |
| 09 | `09_mem_channel_join_leave_100x.yaml` | ~1m | 100 join/leave channel |
| 10 | `10_mem_party_create_disband_50x.yaml` | <1m | 50 invite/disband |
| 11 | `11_baseline_idle_30min.yaml` | ~30m | Idle puro — baseline custo zero |
| 12 | `12_baseline_activity_30min.yaml` | ~30m | Atividade contínua — baseline carga |

**Runtime total sequencial: ~148 minutos (~2h 28min).**

## Objetivo

Os cases curtos do `test_harness` (259/259 MATCH) validam **protocolo
por-pacote**, mas nao cobrem:

- Timers que nao re-armam (condition fica presa para sempre).
- Queues que nao drenam (decay / respawn / scheduler leak).
- Memoria que cresce monotonicamente sob carga repetitiva.
- Autosave que trava o beat de 50ms (lag spike invisivel em cases
  curtos).
- Regen que overshoots ou trava em idle.

Soak tests rodam minutos a dezenas de minutos e capturam o
comportamento agregado — perfeito para detectar **state drift**.

## Ambiente

**Pre-requisitos do server:**

- Deve rodar por 30min+ sem reiniciar (para 11 e 12).
- `config.lua` com autosave em 10min (padrao) — NAO alterar para os
  soak tests rodarem como esperado.
- Memoria RSS monitorada (comparar antes vs depois = leak absoluto).

**Pre-requisitos de helpers (talkactions):**

Alguns cases dependem de helpers que podem nao estar registrados:

| Helper | Usado em | Obrigatorio? |
|--------|----------|--------------|
| `/test_spawn_rat_near` | 04, 08, 12 | **Sim** |
| `/test_cleanup_monsters N` | 01, 04, 08, 12 | **Sim** |
| `/test_apply_condition poison <seconds>` | 01 | Recomendado |
| `/test_apply_condition drain <seconds>` | 03 | Opcional (degrade gracefully) |
| `/test_set_storage KEY VALUE` | 06, 07 | Opcional |

Se helpers opcionais faltarem, o case ainda roda mas alguns
comportamentos especificos nao serao exercitados. O comentario YAML do
case explica o fallback.

**Chars de teste (criados antes):**

- `th_walker` — char generico, 1 HP ok para regen test, qualquer voc.
- `th_combat` — char com weapon equipada para attack em 04 e 12.
- `th_chatter` — char generico para channel test (09).

## Metricas a extrair do log do server

Durante a execucao de qualquer soak test, capturar do `RUST_LOG=info`:

1. **Tick duration** — grep por mensagens do tick.rs.
   - Desejado: avg < 5ms, p95 < 10ms, p99 < 20ms.
   - ALERTA: qualquer tick > 50ms durante autosave/GC indica overrun.

2. **Memory growth** — ler RSS do processo com ferramenta externa.
   - `tasklist /fi "imagename eq tibia_rust.exe"` no Windows.
   - `ps -o rss -p <pid>` em Linux/macOS.
   - Desejado delta: < 5 MB entre inicio e fim de um case idle 30min.

3. **Error count** — `grep -c "ERROR\|panic\|poisoned" server.log`.
   - Desejado: 0.

4. **Autosave count** — `grep -c "autosave" server.log`.
   - Esperado para 11: **3** (t+10, t+20, t+30).
   - Esperado para 05/06/07: **1**.
   - Esperado para 12: **3**.

5. **Queue sizes** — se instrumentado, logar size de:
   - `corpse_decay_queue`
   - `respawn_queue`
   - `scheduler` events
   - `monsters` HashMap
   - `spatial` index
   Apos cleanup no caso 08, todas devem voltar ao baseline.

## Como rodar

### Single case (manual)

```bash
# Da raiz do repo:
cargo run --release -p test_harness -- --case tools/test_harness/cases/soak/11_baseline_idle_30min.yaml
```

### Batch (todos)

```bash
# Rodar todos sequencialmente (leva ~2h 28min):
cargo run --release -p test_harness -- --dir tools/test_harness/cases/soak/
```

### Seletivo (so autosave)

```bash
for case in 05 06 07; do
  cargo run --release -p test_harness -- \
    --case tools/test_harness/cases/soak/${case}_*.yaml
done
```

## Como interpretar goldens

**IMPORTANTE:** soak tests capturam os packets reais durante a execucao.
Se o server emitir spam (ex.: 0xA0 stats a cada tick de regen), o
golden conterá centenas desses packets. Mudanças em comportamento
server-side produzem DIVERGE quando regravados.

Regra: **se o case usar a regravacao pra confirmar uma otimizacao, o
proximo run contra o server "fixado" DEVE produzir menos packets**.

## Limitacoes conhecidas

- `test_harness` nao suporta relogin mid-yaml — o caso 07
  documenta isso e testa apenas o lado WRITE do ciclo de autosave.
- 08 nao garante que os 50 rats foram spawnados (depende de tile livre
  ao redor). Golden captura o que o server conseguiu spawnar.
- 09 e 10 sao soak-por-volume, nao por duracao (<1min). Ainda assim
  classificam como soak por nao caberem no escopo de cases curtos.
- Baselines 11/12 produzem goldens grandes (~3MB cada) — considere
  gitignore deles ou usar golden comprimido.

## Proximas adicoes sugeridas

- `13_connection_ping_pong_1h.yaml` — 1h de ping/pong para validar
  rate limit sliding window nao drifta.
- `14_npc_shop_spam_30min.yaml` — 30min abrindo/fechando shop NPC para
  stress do ShopItem lookup cache.
- `15_vip_add_remove_500x.yaml` — stress VIP list system.
- `16_storage_churn_1000keys.yaml` — 1000 setStorage keys diferentes
  para testar HashMap growth e autosave throughput.
