# combat/ — Areas e Sorteios do Combate

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

So o que nao depende do mundo. **250 LOC, 3 arquivos**. As regras do combate ficam em `game/` (`hit.rs`, `cast.rs`,
`weapon_attack.rs`, `condition_system.rs`).

| Arquivo | LOC | Funcao | C++ |
|---------|----:|--------|-----|
| `area.rs` | 195 | Tiles que uma magia alcanca (`AreaCombat`), por direcao | `creatures/combat/combat.cpp` |
| `random.rs` | 47 | Numeros aleatorios das formulas | `utils/tools.cpp` |

## Regras

1. **Nada aqui le ou muda o mundo**: funcoes puras, testadas sem mapa.
2. **Sorteio de formula** passa por `random.rs`, que segue a distribuicao do C++.
