# network/ — Buffers de Rede

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Buffers de leitura/escrita de pacotes. 2.131 linhas em 3 arquivos.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `mod.rs` | 11 | Re-exports |
| `message.rs` | 968 | `NetworkMessage` — read buffer para parsing C2S |
| `output.rs` | 1.282 | `OutputMessage` — write buffer para serialize S2C |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `message.rs` | `server/network/message/networkmessage.cpp` |
| `output.rs` | `server/network/message/outputmessage.cpp` |

## Nota arquitetural

A logica de protocolo (parse C2S, send S2C, XTEA, zlib, checksum, game_loop) vive
em `server/`. Este modulo contem apenas os buffers — leitura e escrita de
primitivos (`u8`/`u16`/`u32`/`u64`/`String`/`Position`/`addDouble`).

## Invariantes

1. **`addDouble`**: `precision(u8) + ((value * 10^precision) + 0x7FFFFFFF) as u32`.
2. **String length prefix**: `u16` little-endian.
3. **`OutputMessage` e o buffer de escrita**; flush, encrypt e compress sao
   responsabilidade do `server/connection/`.
4. **O buffer comeca com 256 bytes e cresce** ate os 65.500 do Crystal: quase todo pacote e pequeno. Toda escrita
   passa por `reserve`; depois do limite ela e descartada e liga o `overflow`.

## Status

- 100% das primitivas necessarias para o protocolo atual (106 C2S + 70 S2C).
- Cobertura de testes em `tools/test_harness/` compara pacote a pacote com o Crystal.
