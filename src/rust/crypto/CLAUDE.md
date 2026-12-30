# crypto/ — XTEA, RSA, SHA1, Argon2, Adler32

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Criptografia para protocolo de rede e auth. **1.370 linhas em 5 arquivos**.

## Estrutura

```
crypto/
├── mod.rs         — 13 LOC  — re-exports
├── xtea.rs        — 372 LOC — XTEA encrypt/decrypt (128-bit, 32 rounds, delta 0x61C88647)
├── rsa_cipher.rs  — 474 LOC — RSA decrypt para login key exchange
├── argon.rs       — 386 LOC — Argon2id PHC + SHA1 canonico + verify_phc legacy
├── checksum.rs    — 125 LOC — Adler32 (login) + sequence counter (game)
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `xtea.rs` | `security/xtea.cpp` |
| `rsa_cipher.rs` | `security/rsa.cpp` |
| `argon.rs` | `security/argon.cpp` (Argon2) + auth SHA1 path |
| `checksum.rs` | `utils/tools.cpp` (adler32) + protocol sequence |

## Status: 100%

XTEA / RSA / SHA1 / Argon2 / Adler32 todos completos.

**Auth de senha** segue o padrao OT classico unificado entre engine (open-tibia-rust /
Falcon C++), login HTTP (nexus-login-server) e AAC (NexusAAC):

- **SHA1 hex** e o formato canonico — gravado em todos os fluxos de criacao
  (registro, change-password, seed). Comparacao direta string-vs-string em
  `database/queries.rs::authenticate_session`.
- **Argon2id PHC** (`$argon2id$v=19$m=...$salt$hash`) e leitura legacy: contas
  criadas pelo NexusAAC ou login-server antes da padronizacao continuam
  autenticando via `argon::verify_phc()`. Sem rehash automatico — manter
  conviv encia ate migracao manual.

`argon.rs` exporta dois caminhos:
- `ArgonHasher::verify` — formato curto do Crystal (`$salt$hash`, 2 partes)
- `verify_phc` — formato PHC completo (5 partes), usado pra interop com
  os servicos Go.

## Regras

1. **Sem `unsafe`** em todo o modulo
2. **SHA1** e o caminho default para novos hashes (padrao OT classico, alinhado
   com Falcon C++ / Znote AAC). Argon2id PHC mantido como leitura legacy via
   `verify_phc`. Ver `feedback_argon_production.md` (historico) e o spec
   atualizado em `plan.md`.
3. **XTEA**: 128-bit, 32 rounds, delta `0x61C88647`, modo block (8 bytes)
4. **Adler32**: usado no header de login; game usa sequence counter
