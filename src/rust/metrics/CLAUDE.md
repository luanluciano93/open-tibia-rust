# metrics/ — Metricas do Servidor

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Coleta de metricas de performance + Prometheus exporter. **1.104 linhas em 3 arquivos**.

## Estrutura

```
metrics/
├── mod.rs         — 645 LOC — ServerMetrics: contadores + dumper periodico (5s)
├── histogram.rs   — 254 LOC — Histograma lock-free (buckets log-espacados)
├── prometheus.rs  — 205 LOC — Mini-listener HTTP `/metrics` (formato Prometheus 0.0.4)
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `mod.rs` | `lib/metrics/metrics.hpp` (parcial) |
| `histogram.rs` | (sem equivalente direto C++) |
| `prometheus.rs` | (sem equivalente direto C++) |

## Status: 100%

ServerMetrics + histogramas (latency p50/p95/p99, packets/s, Lua GC, tokio queue).
Output `[metrics]` e logado periodicamente; consumivel por scripts externos.

## Prometheus exporter (prometheus.rs)

HTTP `/metrics` em formato Prometheus 0.0.4 sem deps adicionais (mini-listener TCP).
Habilitado via env:

```bash
CANARY_PROMETHEUS_BIND=127.0.0.1:9090 cargo run --release
curl http://127.0.0.1:9090/metrics
```

Metricas expostas:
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

Stack docker em `deploy/observability/` (Prometheus + Grafana com dashboards/provisioning).

## Regras

1. **Lock-free** — contadores via `AtomicU64`, histogramas via buckets atomicos
2. **Janela movel** no dumper periodico — nao acumula sem bound
3. Adicionar novos contadores em `ServerMetrics` + bump no dumper
4. **`players_online` sync** (commit `74abdf4c`): store sincroniza com `player_count()` por tick para corrigir drift
