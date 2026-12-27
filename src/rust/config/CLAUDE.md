# config/ — Configuracao (config.lua)

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Parser e manager de `config.lua`. **1.129 linhas em 2 arquivos**.

## Estrutura

```
config/
├── mod.rs              — 11 LOC   — re-exports
├── config_manager.rs   — 1.118 LOC — ConfigManager: parse + get_string/get_number/get_boolean
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `config_manager.rs` | `config/configmanager.cpp` |

## Status: 100%

Cobre todas as keys de `config.lua` usadas no gameplay.

## Regras

1. **NAO alterar formato de `config.lua`** — segue o do Crystal Server; hoje ainda e o do Canary (etapa 2 do porte)
2. Acesso via `ConfigManager::get_string` / `get_number` / `get_boolean`
3. Keys desconhecidas retornam default — nao panicam
