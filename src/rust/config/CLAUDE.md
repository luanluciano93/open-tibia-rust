# config/ — Configuracao (config.lua)

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Parser e manager de `config.lua`.

## Estrutura

```
config/
├── mod.rs              — re-exports
├── config_manager.rs   — parse do config.lua, valores padrao e leitura por chave
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `config_manager.rs` | `config/configmanager.cpp` |

## Status: leitura completa, uso parcial

Le as 413 chaves do Crystal (mais 2 nossas) e as entrega ao Lua. **Poucas tem efeito no codigo Rust**: a
lista e o que falta estao em `docs/CRYSTAL_PORT.md`, secao "Configuracao". Antes de dizer que uma chave
funciona, procure quem a usa.

## Regras

1. **NAO alterar formato de `config.lua`** — segue o do Crystal Server
2. **NAO editar `src/config/*.cpp|hpp`** — sao copias do Crystal. Diferencas nossas vao em `PROJECT_SPECS`
   (chaves) e `PROJECT_DEFAULTS` (valores padrao)
3. Para ler uma chave no jogo, use `crate::config::get_boolean` / `get_integer` / `get_unsigned`.
   `current_config()` clona a configuracao inteira
4. Keys desconhecidas retornam `false` ou `0` — nao panicam
5. Ligou uma chave: tire-a da ultima secao do `config.lua.dist` e atualize `docs/CRYSTAL_PORT.md`
