# Auditoria de performance (12/2026)

O servidor foi medido sob carga com um profiler (`perf`), e os pontos mais caros foram corrigidos. O tick do jogo roda em
uma thread so: enquanto ela couber em um nucleo, com folga, ninguem sente atraso.

## Resultado

Mesma maquina, mesmo mapa (19,6 milhoes de tiles, 90 mil monstros). Cada modo foi jogado em tres cenarios (lugares e acoes
diferentes), cada um nas duas versoes, com 20 s medidos com todos os bots dentro. Media dos tres:

| | Antes | Depois |
|---|---:|---:|
| **Caca**: 200 bots espalhados entre os monstros, soltando magias de area | | |
| Uso do nucleo pela thread do jogo | 58,9% | 27,1% |
| Uso de CPU do processo inteiro (100% = um nucleo) | 75,2% | 38,2% |
| Ticks que passaram de 50 ms (soma) | 85 | 2 |
| Erros de script no log (soma) | 509 | 0 |
| **Cidade**: 250 bots juntos no templo de Thais | | |
| Uso do nucleo pela thread do jogo | 21,8% | 5,0% |
| Uso de CPU do processo inteiro | 48,7% | 16,9% |
| Pior tick (o pior dos tres) | 9.871 ms | 927 ms |
| **Partida** | | |
| Ate aceitar jogadores | 21 a 40 s | 7 a 13 s |
| Memoria com os bots dentro | 4,5 GB | 2,5 GB |

A maquina rodava outros programas, entao os numeros variam de uma rodada para outra. A latencia vista pelos bots quase nao
mudou, porque ja era baixa (media de 1 ms): o ganho e de folga, para caber mais gente.

## O jogo continua o mesmo

- **Mapa**: os 19.590.058 tiles, as casas, as zonas e os itens lidos sao identicos, e 2.715 caminhos calculados tambem.
- **Pacotes** (`tools/test_harness/`): antes e depois, os mesmos 81 de 95 casos iguais ao Crystal no dia da medida. Dos
  outros 14, 10 sao de login e mudam com a data (os pontos de lealdade contam os dias da conta).
- **Monstros**: seis cenarios de caca nas duas versoes, contando o que os jogadores receberam. Passos: -1,3% (erro padrao
  1,5); golpes: -0,5% (1,5). A diferenca muda de sinal de um cenario para outro.

**Prova longa**: 200 bots cacando por 15 minutos. Ninguem caiu, a memoria ficou entre 2,49 e 2,54 GB, a do Lua entre 92 e
101 MB, e a thread do jogo em 25,5% de um nucleo.

## O que custava caro

| Onde | O que acontecia | O que mudou |
|---|---|---|
| Mapa (`world/tile_store.rs`) | Uma tabela hash com 18 milhoes de tiles | Setores de 16x16 achados por indice |
| Leitura do mapa (`io/otbm.rs`) | O arquivo inteiro virava uma arvore na memoria antes de virar mapa | Cada area vai para o mapa assim que e lida |
| Condicoes | Todo tick olhava as 90 mil criaturas | Uma lista de quem tem condicao |
| IA dos monstros | Cada monstro copiava o seu tipo, e procurava caminho mesmo sem poder andar | Usa o tipo sem copiar; so procura caminho quando pode dar o passo |
| Caminho entre andares | Olhava os 18 milhoes de tiles para achar uma escada | Olha so os tiles em volta |
| Mensagens | Cada pacote reservava e zerava 65 KB | Comeca com 256 bytes e cresce |
| Configuracao | Ler uma chave podia copiar a configuracao inteira | `with_config` le sem copiar |
| Chave e valor (`kv`) | Listar as chaves de um jogador passava por todas; cada `player:kv()` criava sete funcoes Lua | Chaves em ordem; os metodos sao um so para todos |
| Forja | A escolha de cada fiendish relia todos os monstros (um tick de 350 ms) | Le uma vez so |
| Tipos de item e de monstro, magias por nome | Hash lento, copia do nome, busca em lista | Hash rapido e indices |

## Defeitos achados no caminho

- Uma condicao com dano dada por um script (afogamento, por exemplo) chamava os eventos de vida sem o mundo disponivel: o
  script recebia `nil` e falhava. O primeiro dano agora sai logo depois do script (`LateScript::ConditionHit`).
- Monstro que lanca uma runa (`soulfire rune`, `sudden death rune`...) usava a magia que **cria** a runa e dava erro. Agora
  a runa vem primeiro, como no `Spells::getSpellByName` do Crystal, e vai sempre para o alvo, mesmo a de area
  (`thunderstorm rune`), como no `RuneSpell::castSpell`.

## Testado e deixado de fora

No Crystal, o monstro parado no seu lugar e sem jogador a vista (11 passos) sai da lista de quem pensa. Aqui ele continua
passeando um pouco fora da tela. Igualar foi testado e nao deu ganho que se medisse, entao ficou para uma mudanca de
comportamento a parte.

## Medir de novo

**Use varios `--seed`.** A mesma semente e a mesma partida: repetir uma so chegou a mostrar 7% menos passos de monstros, uma
diferenca que sumiu com seis partidas diferentes.

Ver `tools/stress_test/STRESS_TEST.md`: `scatter_bots.py` espalha os bots entre os monstros e `--hunt` faz eles atacarem.
Para o `perf` mostrar os nomes das funcoes, compile com `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`
e `RUSTFLAGS="-C force-frame-pointers=yes"`.

## O que sobra

- As entradas no jogo ainda sao a parte mais cara de um tick (muitas de uma vez passam de 50 ms).
- A gravacao periodica segurou o tick por 353 ms com 200 jogadores.
- Teleportar por script (`teleportTo`) pode chamar eventos sem o mundo disponivel: 10 erros em um instante da prova longa,
  junto da troca de mapa de Soul War. E o mesmo tipo de defeito das condicoes, em codigo que esta auditoria nao mudou.
- O coletor de lixo do Lua custa perto de 10% do tick na caca: o caminho e criar menos objetos por golpe nos scripts.
- `find_path` usa tabelas hash para marcar os tiles visitados; uma grade fixa seria mais rapida.
