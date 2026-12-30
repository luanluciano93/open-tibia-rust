# protobuf/ — appearances.dat structs

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Codigo gerado para `appearances.dat` parsing. 1.205 linhas em 1 arquivo.

## Estrutura

```
protobuf/
├── mod.rs  — 1.205 LOC — Structs geradas do appearances.proto (Appearances, Appearance, FrameGroup, SpriteInfo, etc.)
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `mod.rs` | `protobuf/appearances.pb.h` / `appearances.pb.cc` (gerado pelo `protoc`) |

## Status: 100%

Gerado a partir de `appearances.proto` do Crystal. Cobre todos os tipos referenciados
pelo loader em `io/`. Usado em vez de `items.otb` — mais novo e mais rico.

## Regras

1. **Nao editar manualmente** — regerar a partir do `.proto` se schema mudar
2. Loader em `io/appearances.rs` consome essas structs
