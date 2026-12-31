# test_harness

Compara, pacote a pacote, o que o nosso servidor manda ao client com o que o
[Crystal Server](https://github.com/zimbadev/crystalserver) manda. Os dois recebem os mesmos comandos, no mesmo
mapa e com os mesmos personagens.

```bash
cd tools/test_harness
cargo run --release -- compare goldens <gravacao> --known known.txt
```

`goldens/` guarda o que o Crystal mandou (commit `bd77467a`, protocolo 15.30). Nenhum valor ali foi escrito a mao.

## Como funciona

1. `cases/*.yaml` descreve os personagens e os passos de cada caso. `seed` cria o SQL dos personagens.
2. `run.sh` cria um banco novo, sobe um servidor com o nosso datapack e o mundo de `world/`, que so tem um alvo,
   uma presa e um vendedor, todos parados, e manda os passos.
3. O servidor escreve cada pacote com a linha de codigo de cada campo. No nosso, isso e o recurso `packet-trace`;
   no Crystal, o patch `crystal/trace.patch`. Os bytes que chegam pela rede sao conferidos com esse registro.
4. `join` junta gravacoes do Crystal. O campo que muda de uma para outra (hora, dano sorteado) nao e comparado, e o
   pacote que falta em alguma delas passa a ser opcional.
5. `compare` mostra cada diferenca com a linha do C++ e a linha do Rust que escreveram o campo.

### O que conta como igual

- **Eventos** (falas, efeitos, movimentos, textos): cada um tem de chegar, com os mesmos bytes. A ordem entre
  opcodes diferentes e livre; entre pacotes do mesmo opcode, nao.
- **Estados** (atributos, icones, saldos, luz, itens carregados, busca no depot): vale o que o client sabe no fim do passo. O Crystal
  repete muitos deles.
- **Skills** saem uma vez por segundo, entao sao comparadas no fim do caso.
- **Dano e cura** sao sorteados: so importa se houve ou nao.
- **Ids de criatura** sao traduzidos: a mesma criatura tem de ter sempre o mesmo id.
- **O que sai pelo relogio** (hora do mundo, area descoberta, recorde de jogadores) so precisa ser algo que o Crystal
  tambem manda.

`known.txt` lista os casos que continuam diferentes e o motivo. Um caso da lista que ficar igual tambem e apontado.

## Gravar o nosso servidor

Precisa de um MariaDB ou MySQL e de cerca de 9 GB de memoria, por causa do mapa.

```bash
cargo build --release --features packet-trace          # na raiz do repositorio
export HARNESS_DB_PORT=3306 HARNESS_DB_PASSWORD=<senha>
./run.sh ../../target/release/open-tibia-rust /tmp/nosso
cargo run --release -- compare goldens /tmp/nosso --known known.txt
```

Golpes, presas e lugares sao sorteados. Com mais de uma gravacao (`compare goldens /tmp/a /tmp/b`), basta o caso
ser igual em uma delas.

| Variavel | Uso |
| --- | --- |
| `HARNESS_DB`, `HARNESS_DB_HOST`, `HARNESS_DB_PORT`, `HARNESS_DB_PASSWORD` | O banco. **Ele e apagado e criado de novo a cada gravacao** |
| `HARNESS_SQL` | Como chegar ao banco sem o client `mysql`, como `docker exec -i <container> mariadb -uroot -p...` |
| `HARNESS_PORT` | Porta do jogo; a seguinte tambem e usada |
| `HARNESS_BIN` | Binario pronto do `test_harness` |
| `HARNESS_SOURCE` | Fontes de onde o servidor foi compilado, se nao forem as do repositorio |
| `HARNESS_KEEP` | Guarda a pasta da execucao, com o log do servidor |

`--only "nome"` grava so alguns casos e `--part 1/3` divide a gravacao entre servidores.

## Gravar o Crystal de novo

So quando um caso muda ou a base do Crystal avanca.

```bash
crystal/build.sh /tmp/crystal                          # mais de uma hora na primeira vez
bin=/tmp/crystal/src/build/linux-release/bin/crystalserver
for n in 1 2 3; do ./run.sh $bin /tmp/crystal-$n; done
cargo run --release -- join /tmp/crystal-1 /tmp/crystal-2 /tmp/crystal-3 --out goldens
```

Grave tudo com a mesma divisao (`--part`) nos dois servidores: alguns casos veem o que o caso anterior deixou, como
o lado para onde o vendedor olha.

O patch muda uma resposta do Crystal: o `0x92` vazio, com o depot aberto, abre a busca no depot. Sem isso nada a abre no
15.30 (ver "Busca no depot" em `docs/CRYSTAL_PORT.md`).

## Escrever um caso

```yaml
- name: melee
  players: [{ pos: [33065, 32406, 7], items: [[6, 108, 3264, 1]] }]
  steps:
    - { do: attack, send: "a1 id:Harness_Target u32:0" }
    - { do: stop, wait: 2100, send: "a1 u32:0 u32:0" }
```

- `send` e o pacote do client, em hexadecimal; `u16:`, `u32:`, `pos:`, `slot:`, `box:`, `id:` e textos entre aspas
  ajudam (ver `encode` em `src/case.rs`). `say` fala no canal local.
- `by` escolhe o personagem, `wait` espera antes do passo, `quiet` espera mais pela resposta, `at_once` junta o passo
  com o seguinte e `setup` nao compara o passo.
- O pacote tem de estar completo, com a posicao certa na pilha do tile: o Crystal confere.
- Deixe 1 segundo entre acoes de janela e entre usos de item. O Crystal adia a acao que chega cedo, e a que foi
  adiada as vezes falha: a tarefa se apaga enquanto roda (`Player::setNextActionTask` dentro de `createPlayerTask`).
