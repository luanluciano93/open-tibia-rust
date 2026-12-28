# Porte para a base Crystal Server

A referencia C++ do projeto passa a ser o [Crystal Server](https://github.com/zimbadev/crystalserver).
O codigo atual foi portado do Canary; este documento lista o que falta para seguir o Crystal.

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

A contagem da API Lua compara so os nomes, sem conferir comportamento. O Crystal e o Canary atual
tem cerca de 81% das linhas de C++ em comum, entao a maior parte do codigo portado continua valida.

## Etapas

- [x] **1. Referencias.** Crystal como base na documentacao; biblioteca, logs e metricas sem o nome
  do projeto antigo. Nenhum codigo do Crystal copiado.
- [x] **2. Licenca e configuracao.** `src/config/*.cpp|hpp` sao os do Crystal (GPL-3.0), as 88 chaves novas sao
  lidas e 24 delas ganharam efeito (ver "Configuracao"). Primeiro codigo GPL-3.0 a entrar.
- [x] **3. Schema.** Banco na versao 70 do Crystal. O servidor migra bancos antigos ao iniciar, inclusive
  os do Canary (ver "Banco de dados").
- [x] **4. Protocolo 15.25.** Commit `b3026cc4` e correcoes seguintes: posturas, Roda do Destino, magias
  e itens (ver "Protocolo 15.25"). Exige o client 15.25.
- [x] **5. Protocolo 15.30.** Commit `9d4f337a`, com `appearances.dat`, `items.xml` e as correcoes seguintes
  desses arquivos (ver "Protocolo 15.30"). Exige o client 15.30.
- [ ] **6. Correcoes de comportamento.** Triar os demais commits de `src/` desde o 15.24.
- [ ] **7. Diferencas anteriores ao 15.24.** Sistemas que o Crystal tem e o nosso codigo nao, a partir
  dos metodos Lua ausentes.
- [ ] **8. Datapack.** Migrar de `data-otservbr-global` para `data-global`, com o mapa `world`. Decidir
  o destino dos 558 arquivos que so existem aqui.
- [ ] **9. Validacao.** Regravar os goldens de `tools/test_harness/` contra o Crystal.

Cada etapa entra em PR proprio, com a suite completa passando.

## Configuracao

O servidor le `src/config/` do Crystal na compilacao: nomes, tipos e valores padrao vem de la, e o
Lua enxerga todas as chaves em `configKeys`. Ler a chave nao basta: o sistema por tras dela precisa
existir no codigo Rust.

**Com efeito (41 das 88 novas):** as 12 `echoWarden*`, `blockRespawn`, `walkThroughPlayers`, `unlockAllOutfits`,
`unlockAllMounts`, `unlockAllFamiliars`, `halfLossExp`, `halfLossSkill`, `halfLossMagicLevel`,
`fairFightTimeRange`, `blackSkulledDeathHealth`, `blackSkulledDeathMana`, `loginProtectionPeriod`,
`toggleMaxConnectionsByIP`, `maxIPConnections`, `uiActionsDelay`, `marketActionsDelay`,
`imbueActionsDelay`, `enableMarket`, `bountyTasksKillMultiplier`, `playerAlwaysLoginMounted`,
`toggleLearnSpells`, `spellNameInsteadOfWords`, `toggleCompressedMap`, `mysqlPoolSize`,
`worldId`, `worldLocation`, `togglePlayerLock`, `playerLockTimeout` e `logPlayersStatements`.

**Sem efeito ainda (47):** estao na ultima secao do `config.lua.dist`, com a etapa que traz cada uma.

**Diferencas mantidas em relacao ao Crystal** (`PROJECT_SPECS` e `PROJECT_DEFAULTS` em
`config_manager.rs`):

- `toggleServerIsRetroPVP`, `baseManaRegenInterval` e `location` continuam, porque o datapack atual
  le as duas primeiras e o Crystal declara a terceira sem carrega-la. Saem na etapa 8.
- Sem a chave no `config.lua`, o padrao segue o nosso em `dataPackDirectory`, `mapName`,
  `mysqlDatabase` e `statusProtocolPort`, e em `blockRespawn`, `halfLoss*` e `toggleLearnSpells`, que
  mudariam as regras de um servidor em uso. O `mysqlPoolSize` sem valor continua em 150, e o
  `worldId` sem valor e 1.
- As outras 13 chaves so nossas sairam: nenhum codigo Rust ou Lua as lia.

**Lacuna anterior ao porte:** das 340 chaves antigas, o codigo Rust usa 23 e os scripts Lua leem 106.
As demais sao lidas do arquivo e ignoradas, inclusive regras de combate, forja e casas. As taxas
(`rateExp`, `rateSkill`, `rateMagic`, `rateLoot`, `rateSpawn`) so aparecem na resposta de status no lado
Rust. Isso entra na etapa 7, junto com cada sistema.

## Banco de dados

O `schema.sql` e o do Crystal na versao 70. Bancos existentes sao migrados quando o servidor inicia;
`data/migrations/README.md` explica como, e o que fazer antes. **Faca backup: o MySQL nao desfaz
`ALTER TABLE`.**

**Tabelas novas:** `worlds`, `player_outfits`, `player_mounts`, `player_statements`, as do char bazaar e
as de pedidos de mercado do site. Estas duas ultimas existem, mas o sistema por tras delas vem nas
etapas 8 e 7.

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
- O evento de morte entrega ao Lua so a criatura e o assassino, fora da ordem que o `death.lua` espera:
  as mortes ficam gravadas como "field item". Ja era assim; entra na etapa 7.
- `db.storeQuery` devolve um resultado mesmo sem linhas, e no C++ devolve `false`. Scripts que testam
  `if resultId then` processam linhas que nao existem. Ja era assim; entra na etapa 7. As migracoes ja
  usam o comportamento do C++.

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

**Diferencas em relacao ao Crystal**

- Os saltos de uma magia em cadeia acontecem no mesmo tick. No Crystal ha um intervalo entre eles.
- A mana e gasta mesmo quando o script da magia devolve `false`.

**Falta no motor, entra na etapa 7**

- Runas nao sao executadas: so os scripts foram atualizados.
- Critico de magia, encantos (charms), mitigacao dos monstros e pacote de estatisticas de defesa.
- Condicoes de atributo so ligam um indicador, sem alterar valores, e cada combate aceita uma so.
  Bonus e penalidades temporarios das magias, como o do Shield Bash, ainda nao valem.
- Harmonia, serenidade e aura do monge; Sanctuary, Healing Link e a recarga do Focus Mastery.
- Aumentos de magia por grau na Roda do Destino.
- Areas diagonais proprias, dano dividido entre arma e elemento e `COMBAT_PARAM_TARGETCASTERORTOPMOST`.
- `needLearn` so vale com `toggleLearnSpells`.

**Falta no datapack, entra na etapa 8:** as magias `candy_horror_wave`, `lesser_ethereal_spear`,
`lesser_front_sweep` e `nibblemaw_wave`, e o comando `promotion.lua`.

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

**Falta no motor, entra na etapa 7**

- **Os perks de proficiencia nao tem efeito no combate:** a remodelagem cobra o po e grava o perk, e so.
- A janela da forja (0x87) nao existe, entao o pedido de saldos vazio (0xED) fica sem resposta.
- Mortes do Bestiario e pontos de encanto nao sao gravados. O premio do Echo Warden dura ate o jogador
  sair, mas a marca de "ja venceu" fica no KV e impede receber de novo.
- Titulos nao sao liberados sozinhos; o do mapa espera isso.
- Texto para denuncia responde para itens no chao e equipados, nao dentro de containers.
- Os avisos de grau de magia (0x60) e de gema revelada (0xC5) tem o pacote pronto, sem quem os envie: a Roda ainda
  nao tem grau por magia nem revelacao de gema.
- `CONST_ANI_WEAPONTYPE`: as magias que usam a arma como projetil saem sem projetil.

**Fica para a etapa 6:** luz das montarias, arredondamento dos bonus da Roda, dano das magias do monge e
social por conta (`835c0f50`). **Para a etapa 8:** mapa, monstros, NPCs e chefes do 15.30.

## Regras do porte

1. **Comentario que cita o Canary marca codigo ainda nao comparado com o Crystal.** Troque a citacao
   so depois de conferir o trecho em `../crystalserver/`. O que ainda cita Canary e o que falta.
2. **Os goldens gravados contra o Canary continuam rotulados assim** ate a etapa 9.
3. **Os creditos do Canary em `AUTHORS.md` sao permanentes**, porque o codigo deriva dele.
4. `CANARY_PROMETHEUS_BIND`, o projeto do compose (`canary-*`), o volume e o banco `canary` ficam com
   o nome atual: renomear faria uma instalacao existente subir com banco vazio. Se mudarem, precisa
   ser com migracao.

## Licenca

O Crystal e GPL-3.0 e este projeto era GPL-2.0. Com a etapa 2 entrou codigo do Crystal, e o conjunto
passou a ser GPL-3.0.

- No primeiro commit do Canary (26/04/2021), 174 de 179 arquivos de `src/` diziam "GPL 2 ou qualquer
  versao posterior", o que permite usa-los sob GPL-3.0.
- Em 30/12/2022 (`6d7c11d8f`) o aviso saiu dos cabecalhos, e o README do Canary hoje diz so "GPL-2.0".

**Em aberto:** se o codigo escrito no Canary depois disso pode ir para GPL-3.0. Vale perguntar aos
mantenedores do Canary e do Crystal **antes de tornar o repositorio publico**. Isto e um levantamento
do historico, nao um parecer juridico.
