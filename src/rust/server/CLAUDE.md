# server/ — Rede, Protocolo e Game Loop

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Camada TCP, parse C2S (106 opcodes), build S2C (70 variants), dispatch para `GameWorld`. **23.810 LOC, 17 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `connection.rs` | 1.580 | Conexao TCP: buffers, XTEA, contador de sequencia, limite de pacotes | `server/network/connection/connection.cpp` |
| `tcp_listener.rs` | 210 | Accept loop, `TCP_NODELAY`, espera apos erro | `server/server.cpp` |
| `protocol/game.rs` | 413 | Login no jogo: desafio, senha ou sessao do site, banimentos | `protocolgame.cpp` (`onRecvFirstMessage`, `login`) |
| `protocol/character_load.rs` | 372 | O personagem como o banco o tem, para o login e para scripts | `io/functions/iologindata_load_player.cpp` |
| `protocol/game_loop.rs` | 2.893 | Loop de um jogador: entrada, pacotes para o `GameWorld`, saida | `protocolgame.cpp` (`parsePacket`) |
| `protocol/login.rs` | 429 | Login e lista de personagens | `protocollogin.cpp` |
| `protocol/status.rs` | 428 | Consulta de status (7171) | `protocolstatus.cpp` |
| `protocol/protocolgame/parse.rs` | 5.660 | Pacotes do client | `protocolgame.cpp` (`parse*`) |
| `protocol/protocolgame/send.rs` | 8.592 | Pacotes para o client | `protocolgame.cpp` (`send*`) |
| `protocol/protocolgame/character_pages.rs` | 497 | Paginas do personagem na Cyclopedia (0xDA) | `protocolgame.cpp` (`sendCyclopediaCharacter*`) |
| `protocol/protocolgame/task_board.rs`, `protocol/protocolgame/skills.rs` | 342 | Janelas do quadro de tarefas (0x5B) e de skills (0xA1) | `protocolgame.cpp` |
| `protocol/protocolgame/opcodes.rs` | 1.744 | Opcodes | — |
| `protocol/protocolgame/view_context.rs` | 517 | `PlayerViewContext`: o que muda conforme quem ve | (`player->...` no C++) |

## Fluxo de Dados

```
Client -> TCP (7173) -> connection.rs read
  -> [Header 2B][Checksum 4B][XTEA decrypt] -> [zlib decompress] -> [Opcode 1B][Data]
  -> parse.rs (decodifica campos)
  -> game_loop.rs (decide: handler local ou dispatch a GameWorld)
  -> game.rs (GameWorld processa, gera Option<OutputMessage>)
  -> send.rs (constroi resposta)
  -> [XTEA encrypt][zlib compress][Header] -> TCP -> Client
```

## Parametros de protocolo

| Parametro | Valor |
|-----------|-------|
| Game TCP | 7173 |
| Status | 7171 |
| HTTP login | 80 |
| XTEA | 128-bit, 32 rounds, delta `0x61C88647` |
| Compressao | zlib raw (window bits -15), threshold >= 128 bytes |
| Checksum | Adler32 (login), sequence counter (game) |
| `addDouble` | `precision(u8) + ((value * 10^precision) + 0x7FFFFFFF) as u32` |
| Limite de pacotes | 500 por segundo, em janela de 5 s: acima disso o pacote e descartado, e acima de 750 a conexao cai |

## C2S e S2C

- **106 C2S opcodes** parseados. ~60 dispatch ao `GameWorld` via `PlayerToWorldMessage`; ~46 handlers locais (acknowledge/cosmetic/sem world mutation); 0 sem handler.
- **70 S2C variants**, 228+ helpers `send_*`. Implementacoes minimas (cyclopedia combat stats, item inspection NPC, take screenshot) espelham C++ que tambem envia minimo.

## PlayerViewContext

`view_context.rs` introduz `PlayerViewContext` — snapshot do estado do viewer (isAccessPlayer, support outfit, world type) consumido por helpers `send_*` que em C++ resolvem inline com `player->...`. Centraliza branches viewer-dependent.

Helpers ja refatorados:
- `send_creature_light` (0x8D) — GM recebe luz 0xFF no proprio CID
- `send_creature_outfit` (0x8E) — viewer em support outfit ve mount=0 nos alvos
- `send_creature_skull` (0x90) — skip silencioso em WORLD_TYPE_PVP (paridade `protocolgame.cpp:3688`)
- `send_party_creature_skull` — delega, herda gate

Helpers com residuos: `add_creature` light/OTCR shader, `send_creature_icon` augment per-viewer, `send_party_creature_*` (knownCreatureSet gate).

## Listener hardening

- `connection.rs::build_pool_options()` (em `database/`) configura pool: max 150 (ou `mysqlPoolSize`), acquire 10s, idle 10min, lifetime 30min, `test_before_acquire(true)`.
- TCP `accept` -> `set_nodelay(true)`, 100ms backoff em accept errors (defesa EMFILE spin loop).
- Spawn task: `conn.close().await` envia `shutdown(SD_BOTH)` explicito (fix Windows CLOSE_WAIT accumulation).
- `game_loop.rs` Unregister reply: `tokio::time::timeout(10s, save_rx)` (era await ilimitado).
- Login lento NAO consome rate budget: `conn.reset_rate_limit()` apos player entrar no game.
- **ThrottlePolicy** (commit `653a9ac3`, suon-inspired): rate limit raised 200->500 com drop at soft, kick at hard limit em `connection.rs`. Reduz disconnect injusto em bursts legitimos mantendo defesa contra flood.

## Module routing (Lua)

Opcodes que conflitam com handlers tipados (ex: 0xD3 SetOutfit vs hireling_module) sao gated por `lua::event_dispatch::is_module_recvbyte_registered(opcode)` antes de parsear. Quando modulo Lua registrou via `modules.xml`, o opcode emite `ModuleRecvbyte { opcode, raw_data }` em vez do variant tipado. Mirrors C++ `g_modules().getEventByRecvbyte(opcode, false)`. 0xCA e o painel de restricoes de exiva (`creatures/player/exiva.rs`), nos dois sentidos.

Implementacao via `MODULE_RECVBYTE_OPCODES: Mutex<Option<HashSet<u8>>>` em `lua/event_dispatch.rs` — helper sincrono `is_module_recvbyte_registered` consultado da parse layer sem precisar acesso ao Lua state.

## Invariantes

1. **Login e HTTP** porta 80 (Znote AAC), NAO TCP 7171.
2. **Protocolo mais recente apenas** — ignorar `oldProtocol`.
3. **Game port = 7173** (nao 7172).
4. **Sequence counter por conexao** apos login — qualquer reset corrompe o stream do client.
5. **Limite de pacotes** e nosso, nao o `maxPacketsPerSecond` do Crystal (25): com ele, andar rapido derrubava jogadores.
6. **C2S handlers**: condicionais baseados em `remaining()` ou `upgradeClassification > 0` — clients de versoes diferentes do mesmo protocolo enviam tier byte ou nao.
7. **`view_context` centraliza viewer state** — nao consultar `world.players[viewer]` inline em helpers `send_*`. Refatorar para usar `PlayerViewContext` quando adicionar branch novo.
8. **Quem entra no jogo passa por `finalize_login`**: IP banido, senha (ou sessao, com `authType = "session"`), nome bloqueado, conta
   banida e personagem travado, nesta ordem. O IP guarda o primeiro octeto no byte mais baixo, como no C++.
9. **`PlayerToWorldMessage`** e o unico canal C2S->game. Handlers locais em `game_loop.rs` sao para opcodes que nao mutam world state.

## Regras

1. **Bytes em duvida**: consultar TibiaTrace (sniffer) `../TibiaTrace/` — parsers C2S/S2C completos em `src/parser/`, opcodes em `src/protocol/`.
2. **Adicionar opcode novo**: parse.rs (decode) -> opcodes.rs (enum) -> game_loop.rs (dispatch) -> game.rs (handler) -> send.rs (resposta).
3. **NAO confundir tier byte com remaining bytes** — usar `msg.remaining()` checks por opcode.
4. **Build encryption**: XTEA frame + zlib threshold = 128 bytes. Nao habilitar zlib em frame menor (overhead negativo).
