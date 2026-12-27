# Porte para a base Crystal Server

A referencia C++ do projeto passa a ser o [Crystal Server](https://github.com/zimbadev/crystalserver).
O codigo atual foi portado do Canary; este documento lista o que falta para seguir o Crystal.

Medido em 27/12/2026 contra o Crystal `bd77467a` (protocolo 15.30).

## Ponto de partida

| Frente | Projeto | Crystal | Diferenca |
| --- | --- | --- | --- |
| Protocolo | 15.24 | 15.30 | 2 atualizacoes (15.25 e 15.30) |
| `src/` desde o 15.24 (`3b334ac5`) | - | 162 commits | +11.875 / -1.900 linhas em 167 arquivos |
| Chaves de configuracao | 340 | 413 | 325 em comum, 88 novas, 15 so nossas |
| Versao do schema | 56 | 70 | 7 tabelas novas |
| API Lua (nomes de metodo) | - | 1.151 | 295 nao encontrados no codigo Rust |
| Datapack global | 4.964 arquivos | 5.256 | 3.189 iguais, 1.217 diferentes, 558 so nossos, 850 so do Crystal |
| `data/` | 713 arquivos | 770 | 280 iguais, 324 diferentes, 109 so nossos, 166 so do Crystal |

A contagem da API Lua compara so os nomes, sem conferir comportamento. O Crystal e o Canary atual
tem cerca de 81% das linhas de C++ em comum, entao a maior parte do codigo portado continua valida.

## Etapas

- [x] **1. Referencias.** Crystal como base na documentacao; biblioteca, logs e metricas sem o nome
  do projeto antigo. Nenhum codigo do Crystal copiado.
- [ ] **2. Licenca e configuracao.** Trocar `src/config/*.cpp|hpp` pelos do Crystal e implementar as
  88 chaves novas. E o primeiro codigo GPL-3.0 a entrar (ver "Licenca").
- [ ] **3. Schema.** Levar o banco da versao 56 para a 70, com migracao testada em copia de banco.
- [ ] **4. Protocolo 15.25.** Commit `b3026cc4` (+1.220 / -230 linhas) e correcoes seguintes.
- [ ] **5. Protocolo 15.30.** Commit `9d4f337a` (+2.238 / -133) e correcoes seguintes, junto com
  `appearances.dat` e `items.xml`.
- [ ] **6. Correcoes de comportamento.** Triar os demais commits de `src/` desde o 15.24.
- [ ] **7. Diferencas anteriores ao 15.24.** Sistemas que o Crystal tem e o nosso codigo nao, a partir
  dos metodos Lua ausentes.
- [ ] **8. Datapack.** Migrar de `data-otservbr-global` para `data-global`, com o mapa `world`. Decidir
  o destino dos 558 arquivos que so existem aqui.
- [ ] **9. Validacao.** Regravar os goldens de `tools/test_harness/` contra o Crystal.

Cada etapa entra em PR proprio, com a suite completa passando. As etapas 4 e 5 mudam o client exigido.

## Regras do porte

1. **Comentario que cita o Canary marca codigo ainda nao comparado com o Crystal.** Troque a citacao
   so depois de conferir o trecho em `../crystalserver/`. O que ainda cita Canary e o que falta.
2. **Os goldens gravados contra o Canary continuam rotulados assim** ate a etapa 9.
3. **Os creditos do Canary em `AUTHORS.md` sao permanentes**, porque o codigo deriva dele.
4. `CANARY_PROMETHEUS_BIND`, o projeto do compose (`canary-*`), o volume e o banco `canary` ficam com
   o nome atual: renomear faria uma instalacao existente subir com banco vazio. Se mudarem, precisa
   ser com migracao.

## Licenca

O Crystal e GPL-3.0 e este projeto e GPL-2.0. A partir da etapa 2 o conjunto precisa ser GPL-3.0.

- No primeiro commit do Canary (26/04/2021), 174 de 179 arquivos de `src/` diziam "GPL 2 ou qualquer
  versao posterior", o que permite usa-los sob GPL-3.0.
- Em 30/12/2022 (`6d7c11d8f`) o aviso saiu dos cabecalhos, e o README do Canary hoje diz so "GPL-2.0".

**Em aberto:** se o codigo escrito no Canary depois disso pode ir para GPL-3.0. Vale perguntar aos
mantenedores do Canary e do Crystal **antes de tornar o repositorio publico**. Isto e um levantamento
do historico, nao um parecer juridico.
