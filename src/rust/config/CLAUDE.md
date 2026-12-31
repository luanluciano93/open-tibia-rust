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

## Status: completo

Le as 413 chaves do Crystal e as entrega ao Lua. As que nao tem efeito aqui estao em `docs/CRYSTAL_PORT.md`,
secao "Configuracao".

## Regras

1. **NAO alterar formato de `config.lua`** — segue o do Crystal Server
2. **NAO editar `src/config/*.cpp|hpp`** — sao copias do Crystal. Diferencas nossas vao em `PROJECT_SPECS`
   (chaves) e `PROJECT_DEFAULTS` (valores padrao)
3. Para ler uma chave no jogo, use `crate::config::get_boolean` / `get_integer` / `get_unsigned`.
   Para o resto, `with_config(|config| ..)`: `current_config()` clona a configuracao inteira
4. Keys desconhecidas retornam `false` ou `0` — nao panicam
5. Ligou uma chave: tire-a da ultima secao do `config.lua.dist` e atualize `docs/CRYSTAL_PORT.md`
