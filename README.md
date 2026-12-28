# Open Tibia Rust

<p align="center">
  <strong>Servidor Open Tibia escrito em Rust</strong><br>
  Base C++ de referencia: <a href="https://github.com/zimbadev/crystalserver">Crystal Server</a>. Protocolo atual 15.30. <strong>Projeto em beta.</strong>
</p>

<p align="center">
  <a href="https://github.com/luanluciano93/open-tibia-rust/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/luanluciano93/open-tibia-rust/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/luanluciano93/open-tibia-rust/actions/workflows/datapack-startup.yml"><img alt="Datapack startup" src="https://github.com/luanluciano93/open-tibia-rust/actions/workflows/datapack-startup.yml/badge.svg?branch=main"></a>
  <img alt="Linguagem" src="https://img.shields.io/badge/Rust-1.85+-orange?logo=rust">
  <img alt="Licenca" src="https://img.shields.io/badge/license-GPL--3.0-blue">
  <img alt="Status" src="https://img.shields.io/badge/status-beta-yellow">
  <img alt="LOC" src="https://img.shields.io/badge/lines-186.9k%20Rust-informational">
  <img alt="Tests" src="https://img.shields.io/badge/tests-4199%20PASS-brightgreen">
  <img alt="Cross-val" src="https://img.shields.io/badge/cross--val%2015.24-404%2F404%20byte--match-brightgreen">
  <img alt="Lua" src="https://img.shields.io/badge/lua%20API-1.389%2F1.390-brightgreen">
</p>

---

## O que e este projeto?

O **Open Tibia Rust** e um **servidor de jogo** para o MMORPG [Tibia](https://www.tibia.com/). Ele permite que jogadores se conectem usando o client oficial da CipSoft e joguem em servidores privados (conhecidos como **Open Tibia Servers** ou **OT Servers**).

### O que e um Open Tibia Server?

Tibia e um MMORPG criado em 1997 pela CipSoft. A comunidade **Open Tibia** desenvolve servidores alternativos que replicam a mecanica do jogo original, permitindo que qualquer pessoa hospede seu proprio mundo com regras customizadas. Este projeto segue o [Crystal Server](https://github.com/zimbadev/crystalserver), escrito em C++.

### Por que reescrever em Rust?

- **Seguranca de memoria**: codigo Rust seguro elimina em tempo de compilacao classes inteiras de bugs, como use-after-free, double-free e data races.
- **Concorrencia**: rede, banco e tarefas pesadas rodam fora do game loop, com acesso ao estado verificado pelo compilador.
- **Ferramental**: build, testes e dependencias em um unico comando (`cargo`).

Rust nao impede tudo: erros de logica, panics e crescimento de memoria ainda sao possiveis, e alguns ja foram encontrados e corrigidos nos testes de carga (ver [plan.md](plan.md)). Ainda nao ha benchmark comparativo publicado contra servidores em C++.

> **Base de referencia**: o projeto passou a seguir o Crystal Server em 12/2026. O codigo partiu do Canary 15.24 e ja usa o protocolo 15.30; o que falta portar esta em [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md).
>
> **Origem**: port do Canary C++ do OpenTibiaBR, a partir do fork `canary_newhaven` (`perf: refactor imbuement decay`, 5 Fev 2026). Creditos completos em [AUTHORS.md](AUTHORS.md).

---

## Arquitetura

### Visao Geral

```
┌──────────────────────────────────────────────────────────────┐
│                      CLIENTS (Tibia)                         │
│              Conectam via TCP na porta 7173                  │
└──────────────────┬───────────────────────────────────────────┘
                   │ Pacotes binarios encriptados (XTEA + RSA)
                   ▼
┌──────────────────────────────────────────────────────────────┐
│                    CAMADA DE REDE                             │
│  ┌─────────┐  ┌──────────┐  ┌──────────┐  ┌──────────────┐  │
│  │  Tokio   │  │  XTEA    │  │  zlib    │  │   Parser     │  │
│  │ (async)  │  │ decrypt  │  │ decomp.  │  │  C2S (106)   │  │
│  └─────────┘  └──────────┘  └──────────┘  └──────────────┘  │
└──────────────────┬───────────────────────────────────────────┘
                   │ Comandos parseados (ex: "mover norte", "atacar")
                   ▼
┌──────────────────────────────────────────────────────────────┐
│                    GAME LOOP (50ms tick)                      │
│                                                              │
│  Processa TODOS os comandos dos jogadores a cada 50ms        │
│  (20 vezes por segundo), garantindo sincronia do mundo.      │
│                                                              │
│  ┌──────────────────────────────────────────────────────┐    │
│  │              GameWorld (estado global)                │    │
│  │  • Mapa: 18.2M tiles        • 86.762 criaturas      │    │
│  │  • Players online            • Items no mundo        │    │
│  │  • Combate, NPCs, Casas      • Quests, Guilds       │    │
│  └──────────────────────────────────────────────────────┘    │
└──────────────────┬───────────────────────────────────────────┘
                   │ Eventos de jogo (monstro morreu, player subiu level)
                   ▼
┌──────────────────────────────────────────────────────────────┐
│                     LUA SCRIPTING                            │
│                                                              │
│  5.634 scripts Lua controlam TODO o conteudo do jogo:        │
│  • Spells, monsters, NPCs, quests, items, eventos           │
│  • API do Crystal Server: 1.389 dos 1.390 metodos           │
│  • Scripts existentes funcionam sem mudar                   │
│                                                              │
│  Exemplos:                                                   │
│    data/scripts/spells/attack/exori.lua                      │
│    data/scripts/monsters/dragons/dragon.lua                  │
│    data/scripts/npcs/travel/captain_blueclaw.lua             │
└──────────────────────────────────────────────────────────────┘
                   │
                   ▼
┌──────────────────────────────────────────────────────────────┐
│                      BANCO DE DADOS                          │
│                                                              │
│  MySQL (56 tabelas, consultas async)                         │
│  Armazena: contas, personagens, items, guilds, casas,       │
│  mercado, storage, kills, bans, etc.                        │
│                                                              │
│  Auto-save a cada 10 minutos.                               │
└──────────────────────────────────────────────────────────────┘
```

### Fluxo de um Pacote

Quando o jogador clica para andar, acontece o seguinte:

1. O **client** envia um pacote binario encriptado via TCP
2. O **servidor** decripta com XTEA (128-bit, 32 rounds)
3. O pacote e descomprimido com **zlib** (se >= 128 bytes)
4. O **parser** le o opcode (1 byte) e os dados do comando
5. O **game loop** processa o comando (valida posicao, obstaculos, etc.)
6. Se o Lua precisa intervir (ex: piso especial), o **script** e chamado
7. O servidor monta pacotes de **resposta** (S2C) para todos os jogadores proximos
8. As respostas sao comprimidas, encriptadas e enviadas de volta

---

## Tecnologias Utilizadas

### Linguagem e Runtime

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| [**Rust**](https://www.rust-lang.org/) | Linguagem de programacao do servidor | Seguranca de memoria sem garbage collector, performance proxima a C++ |
| [**Tokio**](https://tokio.rs/) | Runtime async (I/O nao-bloqueante) | Permite 10.000+ conexoes simultaneas em poucos threads |
| [**mimalloc**](https://github.com/microsoft/mimalloc) | Alocador de memoria customizado | 20-30% mais rapido que o alocador padrao em workloads de servidor |

### Scripting

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| [**mlua**](https://github.com/mlua-rs/mlua) | Bindings Rust para Lua | Integra LuaJIT (Linux) ou Lua 5.4 (Windows) de forma segura |
| **LuaJIT** / **Lua 5.4** | Engine de scripts | A mesma linguagem dos scripts do Crystal e do Canary |

### Banco de Dados

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| [**sqlx**](https://github.com/launchbadge/sqlx) | Driver MySQL async | Queries assincronas sem bloquear o game loop |
| **MySQL** | Banco relacional | Schema do Crystal; bancos do Canary sao migrados ao iniciar |

### Criptografia e Protocolo

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| **XTEA** | Criptografia simetrica dos pacotes de jogo | Protocolo exigido pelo client Tibia (128-bit, 32 rounds) |
| [**rsa**](https://crates.io/crates/rsa) | Criptografia assimetrica no login | Troca segura da chave XTEA durante o handshake |
| [**argon2**](https://crates.io/crates/argon2) | Hash de senhas | Algoritmo moderno e seguro para armazenar senhas (producao) |
| **SHA1** | Hash de senhas legado | Compatibilidade com bancos existentes (modo desenvolvimento) |
| [**flate2**](https://crates.io/crates/flate2) | Compressao zlib | Comprime pacotes grandes (>= 128 bytes) para economizar banda |
| **Adler32** | Checksum de pacotes | Verificacao de integridade no login |

### Estruturas de Dados e Performance

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| [**fxhash**](https://crates.io/crates/fxhash) | HashMap rapido | Hash nao-criptografico 2-5x mais rapido para lookups internos |
| [**dashmap**](https://crates.io/crates/dashmap) | HashMap concorrente | Acesso thread-safe sem mutex global |
| [**parking_lot**](https://crates.io/crates/parking_lot) | Mutex/RwLock otimizados | Locks mais rapidos e menores que os da stdlib |

### Parsing e Serialization

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| [**prost**](https://crates.io/crates/prost) | Protobuf | Decodifica `appearances.dat` (sprites e metadados de items) |
| [**quick-xml**](https://crates.io/crates/quick-xml) | Parser XML | Le `items.xml`, `monsters/*.xml`, `stages.xml`, etc. |
| [**serde**](https://serde.rs/) | Serialization framework | Converte structs Rust para/de JSON e outros formatos |

### Observabilidade

| Tecnologia | O que faz | Por que foi escolhida |
|------------|-----------|----------------------|
| [**tracing**](https://crates.io/crates/tracing) | Logging estruturado | Logs com niveis (info, warn, error), filtro por modulo (`RUST_LOG`) |
| [**clap**](https://crates.io/crates/clap) | Parser de argumentos CLI | `--config config.lua`, flags de debug, etc. |

---

## Estrutura do Projeto

```
open-tibia-rust/
│
├── Cargo.toml                 # Dependencias e configuracao do build Rust
├── config.lua                 # Configuracao do servidor (portas, rates, features)
├── schema.sql                 # Schema MySQL — tabelas de contas, players, items, etc.
│
├── data/                      # Datapack principal (conteudo do jogo)
│   ├── scripts/               #   Scripts Lua de gameplay
│   │   ├── spells/            #     Magias (exori, exura, etc.)
│   │   ├── monsters/          #     Comportamento de monstros
│   │   ├── npcs/              #     Dialogos e lojas de NPCs
│   │   ├── actions/           #     Itens usaveis (alavancas, portas, etc.)
│   │   ├── movements/         #     Pisos especiais (teleports, dano, etc.)
│   │   ├── talkactions/       #     Comandos de chat (/heal, /town, etc.)
│   │   ├── creaturescripts/   #     Eventos de criaturas (morte, login, etc.)
│   │   └── globalevents/      #     Eventos do servidor (boss raids, etc.)
│   ├── items/                 #   items.xml — definicoes de todos os items
│   ├── monster/               #   XMLs com stats de monstros
│   ├── npc/                   #   XMLs com dados de NPCs
│   └── world/                 #   Mapas OTBM e spawns
│
├── data-global/               # Datapack global, o do Crystal Server
│
└── src/rust/                  # Codigo-fonte Rust (297 arquivos, 186.9k linhas)
    ├── main.rs                #   Ponto de entrada do servidor
    ├── lib.rs                 #   Modulo raiz
    │
    ├── lua/                   #   [41.756 LOC] Motor de scripting
    │   ├── environment.rs     #     Inicializa a VM Lua, carrega scripts
    │   ├── refs.rs            #     Gerencia referencias Lua↔Rust
    │   ├── functions/         #     Classes do Lua (Player, Creature, Item, etc.)
    │   ├── event_dispatch.rs  #     Dispatch de eventos para scripts Lua
    │   └── macros.rs          #     Macros utilitarios (lua_nil_index_fallback!, lua_getters!)
    │
    ├── game/                  #   [59.603 LOC] Nucleo do jogo
    │   ├── game.rs            #     GameWorld — estado global do mundo
    │   ├── tick.rs            #     Loop principal (50ms tick)
    │   ├── hit.rs             #     Um golpe: do valor sorteado ao dano
    │   ├── spell_cast.rs      #     Magias e runas
    │   ├── weapon_attack.rs   #     Ataque com arma
    │   ├── monster_ai.rs      #     Inteligencia artificial dos monstros
    │   ├── npc_shop.rs        #     Lojas dos NPCs
    │   ├── item_system.rs     #     Inventario, containers, usar e mover itens
    │   ├── house_system.rs    #     Casas — portas e listas de acesso
    │   └── ...                #     +88 arquivos, um por sistema
    │
    ├── server/                #   [25.317 LOC] Camada de rede
    │   ├── connection.rs      #     Gerencia conexoes TCP individuais
    │   ├── protocol/protocolgame/parse.rs  # Parser de 106 pacotes C2S (client→server)
    │   ├── protocol/protocolgame/send.rs   # Construtor de 70 pacotes S2C (server→client)
    │   └── ...                #     +13 arquivos (login, status, carga do personagem, etc.)
    │
    ├── creatures/             #   [20.615 LOC] Entidades vivas
    │   ├── player/player.rs   #     Struct Player (stats, inventario, skills)
    │   ├── monster/monster.rs #     Struct Monster (AI, loot, spells)
    │   ├── npc/npc.rs         #     Struct NPC (dialogo, shop)
    │   └── ...                #     +36 arquivos (wheel, bestiary, forge, prey, tarefas)
    │
    ├── io/                    #   [7.666 LOC] Parsers de arquivo
    │   ├── otbm.rs            #     Parser do mapa OTBM
    │   ├── xml.rs             #     Parser de items.xml, monsters/*.xml, etc.
    │   └── appearances.rs     #     Parser de appearances.dat (protobuf)
    │
    ├── items/                 #   [8.019 LOC] Sistema de items
    │   ├── item.rs            #     Struct Item (id, count, attributes)
    │   ├── container.rs       #     Containers (mochilas, baus)
    │   └── item_type.rs       #     ItemType (definicoes de items.xml)
    │
    ├── database/              #   [7.556 LOC] Persistencia
    │   ├── queries.rs         #     Consultas MySQL async
    │   ├── connection.rs      #     Pool de conexoes, helpers
    │   └── retry.rs           #     Deadlock retry helper (MySQL 1213/1205/40001)
    │
    ├── world/                 #   [4.819 LOC] Mundo e mapa
    │   ├── map.rs             #     Map (18.2M tiles, load OTBM)
    │   ├── tile.rs            #     Tile (items, criaturas, flags)
    │   └── pathfinding.rs     #     A* pathfinding (autowalk, AI)
    │
    ├── network/               #   [2.131 LOC] Buffers de mensagem
    ├── enums/                 #   [1.600 LOC] Enumeracoes
    ├── utils/                 #   [1.442 LOC] Tipos auxiliares (Position, Direction)
    ├── crypto/                #   [1.370 LOC] XTEA, RSA, SHA1, Argon2id PHC
    ├── protobuf/              #   [1.205 LOC] Structs geradas (appearances.dat)
    ├── config/                #   [1.270 LOC] Parser de config.lua
    ├── metrics/               #   [1.098 LOC] Metricas + histogramas + Prometheus exporter
    └── combat/                #   [250 LOC] Areas e sorteios do combate
```

---

## Compatibilidade

O objetivo e ser um **substituto direto** do Crystal Server em C++: mesmos formatos, mesma API e mesmo protocolo binario. O codigo foi portado do Canary 15.24, onde essa compatibilidade foi medida; no 15.30 ela ainda nao foi conferida com o client oficial. A migracao de um banco real ainda nao foi validada.

| Componente | Compativel? | Detalhes |
|------------|:-----------:|---------|
| **Client Tibia** | Parcial | Protocolo 15.30, ainda sem teste com o client oficial. No 15.24, 404/404 casos do harness eram identicos byte-a-byte ao Canary C++ (05/2026) |
| **Scripts Lua** | Sim | 5.634 scripts carregam; 1.389 dos 1.390 metodos do Crystal, com alguns ainda sem efeito (ver [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md)) |
| **Banco MySQL** | Sim | Schema do Crystal na versao 70 (56 tabelas); migracao testada com dados criados para isso, nao com um banco real |
| **Mapas OTBM** | Sim | Parser identico, carrega mapas existentes |
| **Items/Monsters XML** | Sim | Mesmos formatos de datapack |
| **config.lua** | Sim | Todas as chaves do Crystal sao lidas; as poucas sem efeito estao no fim do `config.lua.dist` |
| **Znote AAC** | Sim | Login HTTP pela porta 80 (padrao) |

**Faca backup antes de testar**: use uma copia do banco, nunca o banco de um servidor em producao.

---

## Status Atual (12/2026) — Beta

### Metricas Gerais

| Metrica | Valor |
|---------|-------|
| Linhas de Rust | 186.926 (297 arquivos) |
| Scripts Lua | 5.634 |
| Pacotes C2S (client → server) | 106/106 (100%) |
| Variantes S2C (server → client) | 70/70 (100%) |
| Metodos Lua do Crystal | 1.389 de 1.390 |
| Tabelas do banco | 56 |
| Warnings de compilacao | 0 |
| Testes | **4.199 PASS / 0 FAIL** |
| Cross-val byte-a-byte vs C++ Canary | 404/404 no protocolo 15.24; falta refazer contra o Crystal |
| `unimplemented!()` no codigo | 0 |

### Sistemas Implementados

<details>
<summary><strong>Sistemas implementados (clique para expandir)</strong></summary>

| Sistema | Descricao |
|---------|-----------|
| Login XTEA/RSA + SHA1/Argon2 | Autenticacao segura com criptografia completa |
| Mapa OTBM | 18.2 milhoes de tiles carregados (~2 min load) |
| Movimento | 8 direcoes, troca de andar, protection zone, autowalk com A* |
| Combate | Melee, distancia, magia, area, PvP, secure mode, skulls |
| Spells | 815 magias via Lua, cooldowns, grupos, callbacks |
| Conditions | Veneno, fogo, haste, regeneracao, paralyze, invisibilidade, mana shield |
| Monster AI | Selecao de alvo, fuga, spells, respawn, pathfinding A* |
| Morte | Loot, perda de XP, blessings, corpo como container |
| NPCs | Dialogo, lojas, buy/sell, blessings, viagem via Lua |
| Items | Decay, stackable, containers, transform, comida, charges |
| Armas | Registry, custo mana/soul, consumo de municao, chance de quebra |
| Rune spells | Dispatch Lua, target por posicao ou criatura |
| Trade | Troca entre jogadores, aceitar/recusar, swap de items |
| Casas | Propriedade, aluguel, portas, listas de acesso, camas |
| Banco de dados async | Save/load de player, items, storage, spells, depot, inbox, market, stash |
| Chat | Canais, PM, guild/party, eventos de canal |
| Outfits/Mounts | Janela de customizacao, familiars |
| Party | Convite, entrada, saida, XP compartilhado |
| Skull/PK | Skulls branca/vermelha, kills injustificados, penalidades |
| Bestiary | Tracking automatico de kills, categorias, rewards |
| Forge | Fusao com chance, sistema de tiers |
| Imbuements | Aplicar/remover/slots, decay em tempo real |
| Prey System | Selecao de presa, bonus, rerolls, free timer |
| Wheel of Destiny | 16 revelation perks, gems, quality system |
| Bosstiary | Tracking de bosses, pontos, rewards |
| Cyclopedia | Character info, item details, mapa |
| Guild | Criacao, membros, ranks, guerra, MOTD |
| Market | Criar/cancelar/aceitar ofertas, historico |
| Daily Rewards | Shrine, coletar, streaks |

</details>

---

## Build e Execucao

### Pre-requisitos

- **Rust** estavel recente ([instalar](https://rustup.rs/)) e um compilador C (LuaJIT e compilado junto)
- **MySQL** 8.0+ (ou MariaDB 10.5+)
- **Git** (para clonar o repositorio)

### Configurar o Banco de Dados

```bash
# Criar o banco e importar o schema
mysql -u root -p -e "CREATE DATABASE canary;"
mysql -u root -p canary < schema.sql
```

### Compilar e Rodar

```bash
# Clonar o repositorio
git clone https://github.com/luanluciano93/open-tibia-rust.git
cd open-tibia-rust

# Criar a configuracao e ajustar mysqlUser/mysqlPass/mysqlDatabase
cp config.lua.dist config.lua

# Baixar o mapa global (nao versionado aqui por causa do tamanho)
curl -L -o data-global/world/world.otbm \
  https://raw.githubusercontent.com/zimbadev/crystalserver/bd77467a86b2ca79cf00df254fc768a04c67cbf8/data-global/world/world.otbm

# Compilar em modo release (otimizado)
cargo build --release

# Rodar o servidor
RUST_LOG=info cargo run --release -- --config config.lua

# Rodar os testes
cargo test
```

### Configuracao

Edite o `config.lua` para ajustar portas, rates, e features do servidor. O formato e as chaves sao os do Crystal Server; as que nao mudam nada aqui estao no fim do arquivo. Com `mysqlDatabaseBackup = true` o servidor grava uma copia do banco ao fechar, e precisa do `mysqldump` instalado.

### Servicos auxiliares (Docker)

Dois wrappers sobem componentes externos ao engine (os repositorios NexusAAC e
nexus-login-server ainda sao privados; qualquer login HTTP compativel com o Canary serve), multi-instancia
(rodam dev + staging em paralelo no mesmo host):

| Wrapper | Funcao | Upstream | Porta default |
|---------|--------|----------|--------------:|
| [`deploy/nexus/`](deploy/nexus/README.md) | Site + AAC + admin | [NexusAAC](https://github.com/luanluciano93/NexusAAC) | 8090 / 8453 |
| [`deploy/login/`](deploy/login/README.md) | Login HTTP/JSON em Go | [nexus-login-server](https://github.com/luanluciano93/nexus-login-server) | 7779 |

```bash
# Subir AAC
./deploy/nexus/up.sh

# Subir login HTTP (integrado a network do AAC pra DNS interno do MariaDB)
./deploy/login/up.sh
```

Cada wrapper consome um checkout upstream compartilhado (configurado no `.env`).
Ambos usam `INSTANCE` + porta parametrizada para multi-instancia, e o login
opcionalmente se junta a network do NexusAAC via `NEXUS_NETWORK`.

---

## Status de Producao

**Beta: ainda nao recomendado para producao.** Os testes de carga (200 a 400 bots, ate
~14h) revelaram crashes e vazamento de memoria, corrigidos em maio/2026. A repeticao de 24h
apos as correcoes esta pendente, e nao houve validacao com jogadores reais. Antes de usar
em servidor publico:

1. **Soak test 24h+** com pool de bots — verificar que RSS estabiliza, p95 latencia se
   mantem, decay queue nao cresce monotonicamente.
2. **Stress 300 bots concorrentes** — confirmar que pool de conexoes MySQL aguenta,
   TIME_WAIT estabiliza, sem timeouts de login.
3. **DB migration test** — restaurar o dump de um servidor existente, deixar o servidor migrar,
   logar players e verificar items, houses, wheel, imbuements, bestiary. A migracao foi testada com
   dados criados para isso, nao com o banco de um servidor real.

Procedimentos detalhados em `AUDIT_FINAL.md` §3. Roadmap completo das proximas etapas
(Docker, CI/CD, Prometheus, runbook) em `plan.md`.

A ferramenta de stress test esta em `tools/stress_test/` (ja inclui seed de bots e
geracao de relatorios JSON).

---

## Portas de Rede

| Servico | Porta | Protocolo | Descricao |
|---------|-------|-----------|-----------|
| **Game Server** | 7173 | TCP | Conexao principal do client Tibia |
| **Status** | 7171 | TCP | Informacoes do servidor (online, players) |
| **HTTP Login** | 80 | HTTP | Login via Znote AAC (website) |
| **MySQL** | 3306 | TCP | Banco de dados (interno) |

---

## Detalhes Tecnicos do Protocolo

Para desenvolvedores ou curiosos sobre como o client se comunica com o servidor:

```
Client → TCP (porta 7173) → [Header 2B tamanho][Checksum 4B][XTEA decrypt]
  → [zlib decompress se >= 128 bytes] → [Opcode 1B][Data variavel]
  → parse.rs → game_loop.rs → game.rs → send.rs → Client
```

| Parametro | Valor |
|-----------|-------|
| Criptografia | XTEA 128-bit, 32 rounds, delta `0x61C88647` |
| Compressao | zlib raw (window -15), aplicada em pacotes >= 128 bytes |
| Checksum login | Adler32 |
| Checksum jogo | Sequence counter incremential |
| Numeros decimais | `precision(u8) + ((value * 10^precision) + 0x7FFFFFFF) as u32` |

---

## Constantes do Servidor

| Constante | Valor | Descricao |
|-----------|-------|-----------|
| Server tick | 50ms | O mundo atualiza 20 vezes por segundo |
| Decay check | 250ms | Items temporarios sao verificados 4x por segundo |
| Auto-save | 10 min | Todos os jogadores sao salvos automaticamente |
| Lua GC | 10 min | Garbage collector do Lua roda periodicamente |

---

## FAQ

**P: Posso usar meus scripts Lua do Canary C++?**
R: Na maior parte sim. A API seguida e a do Crystal, que descende da do Canary: 1.389 dos 1.390 metodos existem, e os 5.634 scripts do datapack carregam. Os metodos que ainda nao fazem nada estao em [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md).

**P: Preciso migrar meu banco de dados?**
R: O servidor migra ao iniciar, a partir de bancos do Canary (ate a versao 57) ou do Crystal. Faca backup e teste antes em uma copia: a migracao nao tem volta. Detalhes em `data/migrations/README.md`.

**P: Qual client e compativel?**
R: O client oficial da CipSoft, versao 15.30, a mesma do Crystal Server.

**P: Funciona em Windows?**
R: Sim. Em Windows usa Lua 5.4 (dev); em Linux usa LuaJIT (producao).

**P: Quantos jogadores suporta?**
R: Ainda nao sabemos. Foi testado com ate 400 bots simultaneos; falta teste de longa duracao e com jogadores reais.

---

## Licenca

Este projeto e licenciado sob a [GPL-3.0](LICENSE), a licenca do Crystal Server, que ele segue
desde 12/2026. O codigo deriva do Canary C++, publicado sob GPL-2.0. Autores e projetos de origem em [AUTHORS.md](AUTHORS.md).

Tibia e marca registrada da CipSoft GmbH. Este projeto nao e afiliado a CipSoft nem
endossado por ela.
