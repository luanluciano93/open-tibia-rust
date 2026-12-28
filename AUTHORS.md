# Autores e creditos

O **Open Tibia Rust** e mantido por Luan Luciano ([@luanluciano93](https://github.com/luanluciano93)).

## Obra derivada

Este projeto e um port para Rust do **Canary**, modificado a partir de 26/03/2026. Os dados de
jogo (`data/`, `data-global/`) e o `config.lua.dist` tambem vieram dele. Hoje seguem os do Crystal
Server, que descende do mesmo projeto, assim como o `schema.sql`.

> Canary - A free and open-source MMORPG server emulator
> Copyright (c) 2019-present OpenTibiaBR <opentibiabr@outlook.com>
> https://github.com/opentibiabr/canary
> Contribuidores: https://github.com/opentibiabr/canary/graphs/contributors

O ponto de partida foi o fork `canary_newhaven`, da organizacao `tibia-otimized`.

O Canary, por sua vez, descende de:

- [OTServBR-Global](https://github.com/opentibiabr/otservbr-global)
- [The Forgotten Server](https://github.com/otland/forgottenserver), de Mark Samman e contribuidores
- OpenTibia, o projeto original da comunidade

Todos sob GPL-2.0. Este repositorio usa a GPL-3.0 (ver [LICENSE](LICENSE)) desde que passou a incluir
codigo do Crystal Server; a situacao dessa mudanca esta em [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md#licenca).

## Base de referencia

Desde 12/2026 o projeto segue o [Crystal Server](https://github.com/zimbadev/crystalserver), de zimbadev e contribuidores
(GPL-3.0). Vem dele os arquivos em `src/config/`, copiados sem alteracao do commit `bd77467a`, o `schema.sql` e as
migracoes `data/migrations/48.lua` em diante, com alteracoes, o datapack (`data/` e `data-global/`), com as
diferencas listadas em [docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md#etapa-8), parte do `config.lua.dist` e as regras que as chaves novas ligam. O andamento esta em
[docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md).

## Marcas

Tibia e marca registrada da CipSoft GmbH. Este projeto nao e afiliado a CipSoft nem endossado
por ela.
