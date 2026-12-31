# Porte para a base Crystal Server

A referencia C++ do projeto passa a ser o [Crystal Server](https://github.com/zimbadev/crystalserver).
Este documento lista o que mudou e o que falta para seguir o Crystal.

Medido em 27/12/2026 contra o Crystal `bd77467a` (protocolo 15.30).

## Ponto de partida

| Frente | Projeto | Crystal | Diferenca |
| --- | --- | --- | --- |
| Protocolo | 15.24 | 15.30 | 2 atualizacoes, 15.25 e 15.30 (antes da etapa 4) |
| `src/` desde o 15.24 (`3b334ac5`) | - | 162 commits | +11.875 / -1.900 linhas em 167 arquivos |
| Chaves de configuracao | 340 | 413 | 325 em comum, 88 novas, 15 so nossas (antes da etapa 2) |
| Versao do schema | 56 | 70 | 7 tabelas novas |
| API Lua (nomes de metodo) | - | 1.151 | 295 nao encontrados no codigo Rust |
| Datapack global | 4.964 arquivos | 5.256 | 3.189 iguais, 1.217 diferentes, 558 so nossos, 850 so do Crystal |
| `data/` | 713 arquivos | 770 | 280 iguais, 324 diferentes, 109 so nossos, 166 so do Crystal |

A contagem da API Lua compara so os nomes, sem conferir comportamento. O Crystal e a base
anterior tem cerca de 81% das linhas de C++ em comum, entao a maior parte do codigo portado continua valida.

## Etapas

- [x] **1. Referencias.** Crystal como base na documentacao; biblioteca, logs e metricas sem o nome
  do projeto antigo. Nenhum codigo do Crystal copiado.
- [x] **2. Licenca e configuracao.** `src/config/*.cpp|hpp` sao os do Crystal (GPL-3.0), as 88 chaves novas sao
  lidas e 24 delas ganharam efeito (ver "Configuracao"). Primeiro codigo GPL-3.0 a entrar.
- [x] **3. Schema.** Banco na versao 70 do Crystal. O servidor migra bancos antigos ao iniciar, inclusive
  os da base anterior (ver "Banco de dados").
- [x] **4. Protocolo 15.25.** Commit `b3026cc4` e correcoes seguintes: posturas, Roda do Destino, magias
  e itens (ver "Protocolo 15.25"). Exige o client 15.25.
- [x] **5. Protocolo 15.30.** Commit `9d4f337a`, com `appearances.dat`, `items.xml` e as correcoes seguintes
  desses arquivos (ver "Protocolo 15.30"). Exige o client 15.30.
- [x] **6. Correcoes de comportamento.** Os 162 commits de `src/` desde o 15.24 triados: o que cabia no
  Rust entrou, o resto tem etapa marcada (ver "Correcoes de comportamento").
- [x] **7. Diferencas anteriores ao 15.24.** Sistemas que o Crystal tem e o nosso codigo nao tinha. Dos 1.390
  metodos Lua do Crystal, so 1 nao existe aqui (ver "Etapa 7").
- [x] **8. Datapack.** `data/` e `data-global/` sao os do Crystal, com o mapa `world` (ver "Etapa 8").
- [x] **9. Validacao.** Cada pacote comparado com o que o Crystal manda, em 95 casos (ver "Etapa 9"). Falta o teste
  com o client oficial.

Cada etapa entra em PR proprio, com a suite completa passando.

## Configuracao

O servidor le `src/config/` do Crystal na compilacao: nomes, tipos e valores padrao vem de la, e o
Lua enxerga todas as chaves em `configKeys`. Ler a chave nao basta: o sistema por tras dela precisa
existir no codigo Rust.

Com a etapa 7, toda chave que o C++ do Crystal usa tem efeito aqui, menos estas, que ficam na ultima secao do
`config.lua.dist`:

| Chave | Motivo |
| --- | --- |
| `maxContainerDepth` | O limite e fixo, 16 niveis. No C++ ela so evita um ciclo de ponteiros |
| `maxPacketsPerSecond` | O limite de pacotes por conexao e outro, em `server/connection.rs` |
| `toggleSaveAsync` | A gravacao ja acontece sempre fora da thread do mundo |
| `taskHunting*` | O quadro de tarefas substituiu as tarefas de caca antigas |
| `showScriptsLogInConsole`, `convertUnsafeScripts` | Ferramentas de desenvolvimento do C++ |
| `metricsEnableOstream`, `metricsOstreamInterval` | As metricas ja vao para o log |
| `memoryConst`, `temporaryConst`, `parallelism`, `passwordType` | A senha aceita SHA1 e Argon2 sem configurar |
| `allowOldProtocol` | So o protocolo mais recente e aceito |
| `defaultPriority` | So vale no Windows |

Outras 15 chaves o proprio Crystal le e nunca usa (`advancedPartyProtection`, `toggleGuildWars`, `storeCoinType`,
`pushDistanceDelay`...). As que so os scripts leem valem o que o script fizer com elas.

**Diferencas mantidas em relacao ao Crystal** (`PROJECT_SPECS` e `PROJECT_DEFAULTS` em
`config_manager.rs`):

- Sem a chave no `config.lua`, o padrao segue o nosso em
  `mysqlDatabase` e `statusProtocolPort`, e em `blockRespawn`, `halfLoss*` e `toggleLearnSpells`, que
  mudariam as regras de um servidor em uso. O `mysqlPoolSize` sem valor continua em 150, e o
  `worldId` sem valor e 1.
- As outras 13 chaves so nossas sairam: nenhum codigo Rust ou Lua as lia.

## Banco de dados

O `schema.sql` e o do Crystal na versao 70. Bancos existentes sao migrados quando o servidor inicia;
`data/migrations/README.md` explica como, e o que fazer antes. **Faca backup: o MySQL nao desfaz
`ALTER TABLE`.**

**Tabelas novas:** `worlds`, `player_outfits`, `player_mounts`, `player_statements`, as do char bazaar e
as de pedidos de mercado do site. O sistema por tras das duas ultimas veio na etapa 7.

**O que mudou no servidor**

- Outfits, montarias e montaria em uso saem de `player_storage` para tabelas proprias. Em memoria
  continuam nas storages reservadas, que os scripts leem.
- Personagens, casas, guildas, mercado, VIP e online sao filtrados por `world_id`.
- Personagem com `is_locked = 1` nao entra ate o bloqueio cair ou passar o `playerLockTimeout`.
- `players_online` passou a ser gravada: antes o comando usava uma coluna que nao existe.
- O mercado e o saldo das guildas liam colunas `UNSIGNED` com o tipo errado: abrir o mercado derrubaria
  a thread do mundo, e o saldo da guilda carregava sempre 0.

**Diferencas mantidas em relacao ao Crystal**

- O `config.lua` manda em nome, tipo, IP e portas do mundo. No Crystal quem manda e a tabela `worlds`.
- Uma migracao que falha para o servidor. No Crystal o erro vai para o log e a versao avanca.
- A 55 do Crystal perde as montarias e a montaria em uso; a nossa preserva. A 62 dele esquece a coluna
  `players.soulseals_points`, e a 56 deixa `account_vipgroups` sem a chave que o `schema.sql` tem.
- O god do `schema.sql` tem `type` 6, o valor de `ACCOUNT_TYPE_GOD`. O `schema.sql` do Crystal grava 5.
- `player_deaths.participants` nao existe no Crystal. Em banco migrado a coluna fica, com os textos
  antigos, e nada novo e gravado nela.

**Limites conhecidos**

- Dois mundos no mesmo banco: a chave de `house_lists` nao inclui `world_id` (igual no Crystal), entao as
  listas de duas casas de mesmo numero se sobrescrevem. Use um banco por mundo ate resolver.
- Bancos abaixo da versao 46 nao foram testados: nao ha schema antigo no historico do Crystal.

## Protocolo 15.25

O client exigido passou a ser o **15.25**. O 15.24 nao entra mais.

**O que entrou**

- Pacotes: modos de luta removidos, posturas, alvo da mira no pacote de fala, banners novos e recursos
  de moedas.
- Posturas de cada vocacao e virtudes do monge, gravadas no KV e restauradas ao entrar.
- Roda do Destino com os valores do 15.25, poder base das magias e grupos de recarga novos.
- 16 magias, 5 flechas de tempestade e os scripts de magias, runas, pocoes, lojas e party alterados.
- `appearances.dat`, `proficiencies.json` e os itens do 15.25 em `items.xml`.

**Defeitos antigos corrigidos**, porque as magias novas dependem deles:

- O dano de `combat:execute`, `doTargetCombat*` e `doAreaCombat*` era calculado e descartado.
- Todas as magias usavam a formula da ultima carregada, porque o callback era guardado pelo nome.
- Callbacks de alvo, de tile e de cadeia nunca rodavam, e `setFormula` nao tinha efeito.
- Magias ignoravam vocacao, nivel magico, alcance e zona de protecao. As com parametro nao funcionavam.
- `player:setVocation(Vocation)` gravava vocacao 0. O `login.lua` faz isso com todo personagem
  promovido sem premium, que perdia a vocacao ao entrar.
- O KV do jogador usava o id da sessao no lugar do `guid`, entao os dados se perdiam ao sair.
- As tarefas de caca comparavam o nome da criatura, nao o `raceId`, e nao contavam mortes.

O que faltava no motor (runas, criticos, charms, mitigacao, condicoes de atributo, harmonia do monge, graus das
magias e areas diagonais) veio na etapa 7.

## Protocolo 15.30

O client exigido passou a ser o **15.30**. O 15.25 nao entra mais.

**O que entrou**

- Pacotes com formato novo: icones de criatura, alvo cancelado, bencaos, saldos de recursos, po da forja,
  Bestiario, encantos e proficiencia de arma.
- Mapa da Cyclopedia: descoberta de areas (`discovery_system.lua`) e doacoes que melhoram o respawn.
- Echo Wardens: portal, chefe com vida e ataque multiplicados, e pontos de encanto na primeira morte.
- Remodelagem dos perks de proficiencia (0xB3), com custo em po e gravada em `weapon_proficiencies`.
- Mensagem da guilda (0x9B e 0x9C), texto para denuncia (0x9D) e janela de dificuldade de chefe (0xC2).
- `appearances.dat`, `proficiencies.json`, 709 entradas novas no `items.xml`, 24 pergaminhos de encantamento e 2
  montarias.

**Defeitos antigos corrigidos**

- Efeitos visuais e projeteis dos scripts: os numeros em Lua estavam um abaixo dos do client, entao saia
  o efeito errado, e 111 constantes nao existiam.
- O KV descartava da memoria as chaves alem de 1.024 e nao as relia do banco: o valor parecia apagado.
- O jogador nao recebia aviso ao descobrir uma criatura ou liberar uma etapa dela no Bestiario.

**Diferencas em relacao ao Crystal**

- O id 250 de montaria continua sendo o Reliable Ram, porque os jogadores ja a tem gravada por ele. No Crystal o
  250 passou a ser o Jaracal, que aqui e o 252.
- A flecha `froststorm arrow` (53171) continua no `items.xml`. O Crystal a apagou, mas a loja dele ainda a vende.
- As camas `sickbed` (50205 a 50216) mantem os atributos completos que ja tinhamos.

O que faltava no motor (perks no combate, Bestiario e charms gravados, titulos, grau das magias, revelacao de
gemas e projetil da arma) veio na etapa 7. O texto para denuncia ainda responde so para itens no chao e
equipados, nao dentro de containers.

## Correcoes de comportamento

Os 162 commits de `src/` entre `3b334ac5` (15.24) e `c9f82d5e` foram lidos um a um. Cada um tem um
destino na tabela do fim da secao.

**O que entrou**

- **Roda do Destino:** pontos extras com sinal, contados so com a Roda disponivel; perder nivel devolve
  o excedente; bonus somados em fracao e arredondados so na leitura; Gift of Life recarrega certo.
- **Market:** as regras do Crystal para criar, aceitar e cancelar (limites, inbox, saldo, historico).
- **Stash:** so perto do deposito e com premium, quantidade conferida; o item so sai do stash depois
  de caber no inventario.
- **Login:** recusa e queda mostram o motivo no client; a resposta ao desafio e conferida; a sessao
  anterior so cai depois da senha certa.
- **Combate corpo a corpo:** o golpe usa o efeito da arma (0x93). `multiplyElementalProtection` decide
  entre multiplicar e somar as protecoes.
- **Social por conta** (`game/socials.rs`): amigos, convites, bloqueios, perfil, privacidade por grupo e
  distintivos. Inspecionar outro personagem na Cyclopedia depende da permissao dele.
- **Relogio do mundo** (`game/world_clock.rs`): um dia por hora real, com amanhecer e anoitecer; scripts
  podem fixar a luz e mudar a hora.
- **Tipos de item:** `ITEM_TYPE_*` com os numeros do Crystal, `itemType:getType()` e
  `tile:getItemByType()`.
- **Equipar pela barra de acoes** (`creatures/player/hotkey_equip.rs`): procura na mochila inteira, tira
  o que ocupa a mao e nao muda nada quando falta espaco.
- Luz das montarias; chefes fora da prey e das tarefas; tarefas semanais por estrelas; compra em NPC em
  64 bits com o banco; casa com o mesmo dono nao e esvaziada; KV gravado na hora.

**Defeitos antigos corrigidos no caminho**

- Equipar pela barra tirava o item so da janela aberta: ele continuava na mochila, duplicado.
- As janelas de container nao acompanhavam mudancas do inventario feitas por fora delas.
- `itemType:getType()` devolvia o grupo do item, e `tile:getItemByType()` respondia sempre `true`.
- Entrar em luta por script durava 50 minutos, nao 60 segundos.
- `onTime` dos scripts seguia o relogio do Tibia, nao o da maquina.
- Monges apareciam sem vocacao na Cyclopedia.

**Destino de cada commit**

| Destino | Commits |
| --- | --- |
| Portado nesta etapa | `6264d3be` `5d05d145` `92a61d17` `29a29671` `fe92e5f9` `ca35c1d1` `34cbec0c` `cfc0c5c4` `baf0aab9` `2071cadc` `44831a6f` `0ec8fc93` `1bff5f77` `c00fd4b0` `67ac667b` `3d41fb7d` `34b832e2` `c9f82d5e` `41adc7ed` `c79ea9ac` `b2b95bb4` `e2052b08` `dc6c5e2d` `2b59b15e` `05f48360` `cfa2ead2` `ddfdb797` `c33bc7fa` `75e9c72e` `a5b81921` `2df06803` `835c0f50` `21271277` `49799db0` |
| Ja valia no Rust | `ebd1171b` `5d77412d` `1b2e4b7c` `7fa09eaa` `d67f5392` `daaa7769` `291cd5cb` `b9073dd6` `d053b176` `11217901` `85a02a9b` `7be8658e` `4452200c` `7c6c3308` `6c8f639b` `d2b8ca26` `ceab1f75` `3a999327` `8c6c3e51` `ebbea977` `5e89bf83` `0b7b59b9` `955b4705` `c933144e` `b2ac00d7` `b8268351` `8ce23e6d` `638d22b7` `a7350014` `7c8bc2f4` `99d1b478` `ecb81182` `5a42cf2f` `e7092bb0` |
| Entrou nas etapas 2 a 5 | `b3026cc4` `9d4f337a` `6be8396b` `ff7ede59` `a89d7c55` `c3cb4c94` `b9c5ea4c` `836ddf08` `d70722fe` `e7d661f5` `b7db0ece` `2908aa02` `e27d6dd1` `e3ebc085` `c4fcce7e` `f515cc97` |
| Etapa 7: entrou com o sistema | `a9b18e79` `89de8abf` `49f6bbbb` `3de9a5f3` `82978a12` `14d00955` `e1d677c2` `9f096777` `37e251eb` `b3d82f77` `baee24e5` `5b68e141` `eba7b12b` `05c9ee53` `05f51a5a` `217e56ec` `0b1b4c83` `c7fce326` `28363a98` `92b998a8` `25e86843` `90605d64` `96d13eff` `37d0d543` `8634fa27` `ba21c6a1` `ace5bb99` `9bddc571` `0913c325` `5dd4098a` `63b93e2c` `44ef5363` `0cda1fe1` `35fb760b` `02892f1a` `6b572010` `8c74e4c4` |
| Etapa 8: serve ao datapack | `7860e6a5` `a9badcb7` |
| So existe no C++ (memoria, desempenho, build) | `08936ebd` `32bf2233` `f0b953e1` `3a5a3676` `15819164` `2c2e1f77` `7da8d13d` `d3601822` `521632c7` `96391dc5` `13bd2c4d` `bb0ff3b7` `201189f8` `66b1d688` `75f2dad2` `69fd2ba2` `c44920a2` `170009f4` `4ec61be4` `ad5510a2` `1c8415f8` `ae4975ef` `a799654c` `b883f019` `056c094f` `ffe06b63` `a7982c79` `28d04b1d` `be02437c` `97a3d85c` `2bc3a9b1` `b5abc88f` `d8a353e7` `8def9d85` `fc0d53b9` `0c0f1aca` `3a298c2b` `90ac0eb7` `0d11b79a` |

## Etapa 7

A maior etapa do porte. Boa parte do que existia no Rust era imitacao: respondia ao client, mas sem a regra do
C++ por tras. Cada sistema foi comparado com `../crystalserver/` e reescrito quando divergia.

Os pacotes foram comparados com os do Crystal na etapa 9. O teste com o client oficial ainda falta.

### Combate

- **Um caminho so para dano e cura** (`game/hit.rs`): bloqueio, armadura, absorcao, critico, fatal, ganho de vida e
  mana, reflexo, charms, encantamentos e tiers. Substitui formulas inventadas.
- **Ataque com arma** (`game/weapon_attack.rs`): municao, cargas, quebra, armas com script, cadeia de alvos e
  velocidade por vocacao.
- **Magias e runas** (`game/spell_cast.rs`, `cast.rs`, `use_target.rs`): requisitos, grupos de recarga, areas,
  cadeias com intervalo, runas pelo script e tempos entre usos.
- **Monstros** (`game/monster_attack.rs`, `monster_targets.rs`, `monster_creation.rs`): ataques e defesas do
  datapack, invocacoes, imunidades, troca de alvo e fuga.
- **Condicoes** (`game/condition_*.rs`): atributos, dano por tempo, velocidade e luz, gravadas no banco no formato
  do C++.
- **Monge** (`game/monk.rs`): harmonia, serenidade e virtudes. **Tiers** (`game/tier_triggers.rs`): Onslaught,
  Ruse, Momentum, Transcendence e Amplification.
- **PvP** (`game/combat_validation.rs`): modos de luta, zonas, caveiras, mortes injustas gravadas em
  `player_kills` e tempo para perder a caveira.
- **Hazard**: o sistema existia, mas ficava sempre desligado por um nome de chave errado.

### Personagem

- **Progresso** (`creatures/player/progress.rs`, `database/progress.rs`): proficiencia de armas, Bestiario,
  Bosstiario, charms, Roda do Destino com gemas, titulos, distintivos, lealdade, animus mastery, soul seals e
  conquistas, tudo gravado junto.
- **Prey** (`game/prey.rs`) e **quadro de tarefas** (`game/task_board.rs`): bounty, tarefas semanais, entregas e loja.
- **Sessao** (`game/session.rs`, `player_moves.rs`): um personagem por vez, saida so fora de luta, queda por
  inatividade, login duplicado, limites por conta e `onlyPremiumAccount`.
- **Gravacao unica** (`game/player_save.rs`): o jogador inteiro em uma transacao, ao sair, ao salvar e ao desligar.
- **Encantamentos** (`game/imbuing.rs`): janela, materiais, pergaminhos, etcher, rastreador e tempo de uso.
- **Banimentos** (`database/bans.rs`): conta, IP e nome bloqueado. Login pela sessao do site, com `authType = "session"`.
- **Equipar** (`game/equipment.rs`): requisitos, troca de lugar, aneis e amuletos que se transformam e gastam.
- **Roupas e montarias** (`game/outfit.rs`): so as que o jogador tem. **Regeneracao** por vocacao e comida.
- **Highscores** (`game/highscores.rs`), **olhar e inspecionar** (`game/look.rs`) e **exiva** (`player/exiva.rs`).

### Mundo

- **Agendador de eventos**, **taxas**, **morte e loot**, **quick loot**, **party**, **raids em XML**, **criaturas da
  forja**, **recompensa diaria** e **guildas pelo jogo**.
- **Passos** (`game/steps.rs`, `push.rs`): empurrar criaturas e itens, zonas, casas, campos, portas de nivel e o que
  cada monstro aceita pisar. O que cai na agua, na lixeira, no teleporte ou no correio segue a regra do C++
  (`game/floor_takers.rs`).
- **Spawns**: monstros diurnos e noturnos, varios no mesmo lugar por peso (`game/spawn_kinds.rs`), volta ao ponto de
  origem. **Invocacoes** acompanham o dono ou se perdem (`game/summons.rs`).
- **Camas e treino offline** (`game/beds.rs`), **bau de recompensa** (`game/rewards.rs`), **embrulho de moveis**
  (`game/wrapping.rs`) e **tiles especiais** (`game/special_tiles.rs`).
- **Servidor**: consulta de status completa, recorde de jogadores, copia do banco ao fechar (`mysqlDatabaseBackup`),
  otimizacao das tabelas ao iniciar e sinais do sistema: SIGTERM fecha gravando, SIGUSR1 grava, SIGHUP recarrega.
- **Party**: vida e mana dos companheiros (`game/party_list.rs`) e o analisador de caca (`game/party_analyzer.rs`).

### Economia

- **Loja de NPC**, **forja**, **leilao, aluguel e transferencia de casas**, **pedidos de mercado do site**,
  **char bazaar**, **moedas** e **troca entre jogadores** (`game/trade.rs`).
- **Deposito com as 20 caixas** (`depotBoxes`), com stash e mercado dentro do armario. **Stash**: esvazia containers, e
  o que se retira vai para a mochila.
- **Precos dos itens** (`game/item_prices.rs`): media do mercado, ou o preco dos NPCs.
- O char bazaar cria o leilao pelo client. Os lances e a entrega sao do site: precisa das tabelas do MyAAC e das
  colunas `accounts.key` e `players.created`.

### Scripts

- **API Lua**: 1.389 dos 1.390 metodos do Crystal. Falta so `Condition:__gc`, que o Rust nao precisa. Alguns existem
  e ainda nao fazem nada: ver "Ainda falta".
- **Datapack carregado na ordem do Crystal** (`lua/datapack.rs`), com as bibliotecas dele no lugar das nossas imitacoes.
- **Eventos com os argumentos certos**: criaturas, combate, passos, itens, zonas, login e logout que pode recusar.
- **Erros aparecem**: `logger`, `Spdlog` e `debug.traceback` eram mudos.
- **Webhook do Discord** (`lua/webhook.rs`): fila com intervalo, e `discordWebhookURL` como destino padrao.

### Defeitos antigos corrigidos

Os que mais mudam um servidor em uso:

- Casas e containers perdiam tier, encantamentos e atributos ao salvar. O que o C++ gravou em `tile_store` nao
  era lido, e uma linha quebrada impedia todas as casas de carregar.
- Texto de itens, itens da loja e atributos proprios se perdiam a cada gravacao do jogador. `player:save()` apagava as
  condicoes. A gravacao automatica e o desligamento nao gravavam itens.
- Um login duplicado, ou o desligamento, sobrescrevia o personagem com os dados de quando ele entrou.
- As cinco migracoes de jogadores offline do datapack nao achavam ninguem e se marcavam como feitas.
- Monstros e NPCs dos arquivos de spawn nasciam no andar errado.
- Qualquer jogador entrava em qualquer casa, e vestia qualquer roupa e montaria.
- Um pacote forjado podia usar qualquer item pelo numero.
- Trocar itens entre jogadores nunca se completava, e o correio nunca chegava.
- As caixas do deposito viravam uma so ao gravar.
- Encantamentos nunca tinham efeito: eram gravados em um lugar e lidos de outro. A janela abria vazia.
- Trocar qualquer equipamento apagava o escudo de mana.
- `/ipban` nao impedia ninguem de entrar, nem o banimento permanente da conta ou o nome bloqueado.
- `docker stop` e o systemd encerravam o servidor sem gravar ninguem.
- `mysqlDatabaseBackup = true` nao fazia copia nenhuma, sem avisar.
- A consulta de status nao entendia o pedido dos sites, e limitava por 5.000 segundos, nao milissegundos.

### Diferencas mantidas em relacao ao Crystal

- **Titulos e charms:** titulos de bestiario por classe e de chefes seguem a descricao; o C++ os compara com o numero
  errado e nunca os entrega. Os de roupa pedem a roupa de um sexo, nao dos dois. `Charm(id)` devolve o charm (no C++
  e sempre `nil`).
- **Prey e quadro de tarefas:** a escolha pelo Bestiario recusa criatura desconhecida, e slots fechados recusam tudo.
  As entregas comparam quantidades antes de mudar algo.
- **Highscores:** as categorias de bounty e de tarefas semanais funcionam; a consulta do C++ falha.
- **Saida:** erro no script de login ou logout nao derruba o jogador. O personagem leiloado fica onde saiu.
- **Deposito:** um so para todas as cidades. A lista da espera de `maxPlayers` e uma recusa simples. A busca de itens
  do deposito nao abre: no 15.30, o proprio Crystal nao tem mais como abri-la.
- **Stash:** um container so e esvaziado se estiver com o jogador, nao dentro do deposito.
- **Colar e anel pela barra de acoes:** o tempo entre trocas vale, mas sem o aviso depois de uma troca que deu certo.
- **Guilda:** dispersar tira os membros online na hora, e `Game.createGuild` nao repete cargos.
- **Encantamentos:** `toggleImbuementShrineStorage` esconde os que o personagem ainda nao liberou; no C++ a condicao
  consulta sempre a storage 0 ou 1.
- **SIGHUP** recarrega so o que `Game.reload` recarrega.
- **Pedido do site:** precisa apontar para uma oferta do proprio vendedor. Erro interno vira `FAILED`.
- **Forja:** o icone das criaturas vai pelo 0x8B, nao pelo reenvio da criatura.

### Ainda falta

- **Lua sem efeito:** `player:addCustomOutfit`, `removeCustomOutfit`, `getDepotLocker`, `reloadGuildWarList`
  e `setMapShader`. O datapack chama `sendWaste`, que nem o Crystal tem. Um metodo desconhecido devolve `true` em
  silencio em algumas classes. `Game.reload` recarrega so configuracao, eventos, modulos e raids.
- **Combate:** ganho de vida e mana conta mesmo com a barra cheia, `Weapon:extraElement` e guardado e nao usado, e os
  sons dos tiles e dos charms.
- **Mundo:** quick loot nao anda ate um corpo longe nem trata corpo de recompensa; piscina de natacao; podio com
  roupa; NPCs que nao podem ser empurrados.
- **IP banido:** a coluna `ip_bans.ip` tem sinal, como no Crystal, e IP com o ultimo octeto acima de 127 nao cabe: o
  `/ipban` falha para ele.
- **Client:** o resumo da loja na Cyclopedia vai com zeros, assim como os bonus de experiencia da loja no 0xA0.

## Etapa 8

`data/` e `data-global/` passaram a ser os do Crystal `bd77467a`. **Regra: vale o arquivo do Crystal.** O nosso so fica
onde corrige um defeito, traz algo que o Crystal nao tem ou protege o que os jogadores ja gravaram.

### Trocar um servidor em uso

Faca uma copia do banco antes: o primeiro inicio muda dados dos jogadores.

1. No `config.lua`: `dataPackDirectory = "data-global"` e `mapName = "world"`.
2. Baixe o mapa (53 MB, fora do git) com o comando do `README.md`. As casas ficam em `world-house.xml`.
3. Tire `toggleServerIsRetroPVP` e `baseManaRegenInterval`. `location` virou `worldLocation`. PvP retro agora e
   `worldType = "retro-pvp"` ou `"retro-hardcore"`.
4. `toggleMapCustom` vem desligado, como no Crystal. Quem usa os mapas extras precisa ligar.

Sem a pasta do datapack, o servidor para no inicio e diz o que falta.

### O que muda para os jogadores

- **Missoes:** parte das missoes usa outro numero de storage no Crystal. A migracao
  `data-global/scripts/game_migrations/20231128000000_quest_storage_numbers.lua` move o progresso de Ferumbras
  Ascension, Secret Library, Golden Outfits, Grave Danger, Hand of the Inquisition e Kilmaresh. Numeros sem
  equivalente nao se perdem: ficam guardados em numero + 900000000. So roda em banco usado com o datapack antigo.
- **Magias:** seis mudaram de nome (as quatro de familiar, `practise healing` e `practise magic missile`). A mesma
  migracao renomeia as que os personagens aprenderam.
- **Loot:** saiu `custom_monster_loot.lua`, que fazia todo monstro soltar de 1 a 10 do item 6526. Nao existe no Crystal.
- **Monstros, NPCs, chefes, spawns e casas** sao os do Crystal.

### O que ficou nosso

- **`items.xml`:** 61 itens que o Crystal nao define e os atributos das camas `sickbed`.
- **`mounts.xml`:** os ids 233 a 239, 250 e 252, que os jogadores ja tem gravados. A loja foi ajustada a eles.
- **Bounty talisman:** o servidor cuida dele, entao os scripts do Crystal para isso sairam.
- **NPCs:** 87 com baloes e opcoes de dialogo. Yasir compra 27 produtos a mais, e Cledwyn, Gorn e John
  vendem itens a mais.
- **Roupas e montarias por item:** Rootwalker (48514 e 48515) e a montaria do item 48424.
- **Defeitos do Crystal corrigidos aqui:** soulpit, laco sem fim na luta do Magma Bubble, charm de esfolar errado em
  `skinning.lua` e a limpeza de `players_online`, que afetava todos os mundos.
- `data/migrations/`, os comandos `test_*.lua` e a marcacao automatica de missoes no rastreador.

### Defeitos corrigidos no servidor

- Eventos periodicos (`onThink`) rodavam duas vezes e ja no inicio; agora esperam o intervalo e o recebem.
- Um login gravava centenas de chaves do KV ao mesmo tempo, uma conexao por chave. O banco recusava parte delas e o
  valor se perdia. Agora uma fila grava em lotes, tenta de novo se o banco cair e e esvaziada ao desligar.
- A janela de bencaos mostrava valores fixos.
- `player:getStoreInbox()` nao tinha os metodos de container, e o recibo do banco nao chegava ao correio.
- `getWorldType` e a penalidade de morte nao conheciam os mundos retro.

### Avisos que vem do Crystal

O servidor inicia sem erro de Lua. Restam avisos do proprio datapack: `getStorageValueByName` obsoleto,
`actions_scissors.lua` sem id livre, `onItemMoved` e `onChangeHazard` ligados sem funcao, e o unique id 25031 repetido.

## Etapa 9

Os 404 casos antigos eram da base anterior, 15.24. No lugar deles, `tools/test_harness/` tem 95 casos gravados no proprio Crystal
`bd77467a`: login, movimento, itens, conversa, party e guilda, personagem, trocas e mercado, combate, NPC, comandos de GM,
morte e depot. Como gravar, o que conta como igual e os casos que ainda diferem: `tools/test_harness/README.md` e `known.txt`.

### Defeitos corrigidos

A comparacao achou erros que os testes unitarios nao viam. Os que mais mudam um servidor em uso:

- **NPCs nunca andavam**, tinham velocidade zero e ignoravam a direcao do arquivo de spawn.
- **Pocoes nao se gastavam.**
- **Skills de combate** ignoravam a taxa do `config.lua`, e o jogador nao via o avanco nem a porcentagem. O nivel de
  magia tinha o mesmo problema.
- **Caveiras** nunca apareciam em mundo PvP. Renovar o tempo de luta tirava o bloqueio de zona de protecao.
- **Ids de monstros criados durante o jogo** podiam repetir os de jogadores.
- **Monstros de velocidade zero** andavam sem parar.
- **Janelas:** a de um item no chao ficava aberta quando o jogador ia embora, a de um container movido nao o acompanhava,
  e o item pego do chao continuava na janela do tile.
- **Login em tile ocupado** punha dois personagens no mesmo lugar.
- **Virar-se** nao aparecia para os outros. O diario de missoes nao avisava que mudou.
- **Lua:** `Player(guid)` devolvia `nil`, `Mount()` vinha vazio, e a recarga de magias pelos scripts nao funcionava.
- **Olhar:** o peso nao somava o conteudo, e o cargo da guilda saia errado.
- **Sangue** nao trocava a poca menor. Relatos de erro do client (`Player:onReportBug`) eram ignorados.

Depois da etapa 9, ao fazer a busca no depot:

- **Itens se duplicavam pelas janelas:** bastava fechar a mochila de fora e mover um item da de dentro, ou abrir o mesmo
  container em duas janelas. Valia tambem para o depot.
- **Pocoes e outros itens gastos por script** ficavam inteiros quando usados de uma janela do depot ou de um container no
  chao.
- **O que saia do stash ou do bau de recompensa sumia** se a mochila estivesse aberta.
- **Do 17o espaco em diante** de um container, nenhum item podia ser movido.
- **O depot continuava aberto** depois que o jogador se afastava dele.
- **As bencaos 7 e 8** nao contavam na morte de quem usa o client oficial do Windows, e o OTClient era reconhecido
  pelo numero errado.

O login, o mapa, o movimento, as janelas de itens, os canais, a party, a lista VIP e as paginas da Cyclopedia foram
refeitos para mandar o que o Crystal manda.

### Defeitos do Crystal que nao copiamos

- **Acao adiada:** a acao de janela que chega cedo demais e adiada, mas a tarefa se apaga enquanto roda
  (`Player::setNextActionTask(nullptr)` dentro de `createPlayerTask`). As vezes o movimento falha sem motivo.
- **Container de loot:** ao abrir pela janela de quick loot, o numero da janela e o byte baixo do id do item.

### Busca no depot

No Crystal 15.30 ela existe, mas nao abre: o pacote que a abria (`0x92`) virou o pedido do mapa da Cyclopedia, e nada mais
chama `parseOpenDepotSearch`. O nosso servidor abre a busca quando o `0x92` vem vazio e ha uma janela do depot aberta; nos
outros casos responde o mapa, como o Crystal. **Falta confirmar com o client oficial** o que ele manda ao apertar o botao.

As gravacoes de `cases/12_depot.yaml` sairam do Crystal com essa mesma regra no `0x92`, que esta em `crystal/trace.patch`.
Um numero e diferente de proposito: a soma de um item no depot e no stash passa de 65.535 e volta a zero no Crystal; aqui
ela para em 65.535.

### O que a comparacao nao cobre

- **Client oficial 15.30**, carga com muitos jogadores e migracao de um banco real.
- **Pedidos que o servidor aceita e ainda nao atende:** podios, `InspectPlayer`, estatisticas do mercado, encaixes de
  exibicao, nome de hireling, troca de vocacao do tutorial e acompanhar missao.
  `Creature:onChangeOutfit` e `Player:onChangeHazard` nao sao chamados.
- **O que so aparece com sorte ou tempo:** golpes criticos raros, sorteio de presas e lugares de nascimento.

## Regras do porte

1. **Comentario cita o Crystal, e so depois de conferir o trecho em `../crystalserver/`.** Em 30/12/2026 os que citavam
   a base anterior foram conferidos: funcoes, constantes e textos citados. Isso nao e uma comparacao de todo o codigo.
2. **Uma referencia do harness so vem do Crystal gravado**, nunca do que o nosso servidor manda.
3. **Os creditos do Canary em `AUTHORS.md` sao permanentes**, porque o codigo deriva dele.
4. **O nome Canary fica so** nos creditos, na secao Licenca, na conversao de bancos dele (`data/migrations/`) e nos
   arquivos do Crystal que ja o citam.
5. **Nomes padrao desde 30/12/2026:** banco `crystalserver`, compose `otr-<instancia>` e `OTR_PROMETHEUS_BIND`. Quem
   subiu o compose antes disso precisa copiar o banco: com o nome novo, ele comeca vazio.

## Licenca

O Crystal e GPL-3.0 e este projeto era GPL-2.0. Com a etapa 2 entrou codigo do Crystal, e o conjunto
passou a ser GPL-3.0.

- No primeiro commit do Canary (26/04/2021), 174 de 179 arquivos de `src/` diziam "GPL 2 ou qualquer
  versao posterior", o que permite usa-los sob GPL-3.0.
- Em 30/12/2022 (`6d7c11d8f`) o aviso saiu dos cabecalhos, e o README do Canary hoje diz so "GPL-2.0".
- Em 29/08/2025 um mantenedor do Canary respondeu que arquivo sem o aviso "ou posterior" deve ser tratado como
  so GPL-2.0 ([canary#3668](https://github.com/opentibiabr/canary/issues/3668)).
- Em 22/12/2026 o Crystal confirmou a GPL-3.0 e trocou o arquivo `LICENSE`, que ainda era o da versao 2
  ([crystalserver#1195](https://github.com/zimbadev/crystalserver/issues/1195)).

**Em aberto:** o uso, sob GPL-3.0, do que foi escrito no Canary depois de 30/12/2022. Este repositorio e publico
desde 30/12/2026 com essa questao em aberto. Quem tiver direitos sobre algum trecho e discordar do uso pode abrir
uma [issue](https://github.com/luanluciano93/open-tibia-rust/issues). Isto e um levantamento do historico, nao um
parecer juridico.
