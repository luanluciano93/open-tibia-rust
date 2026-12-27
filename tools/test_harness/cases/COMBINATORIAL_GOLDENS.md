# Combinatorial Goldens — recording notes

Status: **32 / 32 gravados OK** (sessao 16, 2026-04-16).

Goldens armazenados em `tools/test_harness/goldens/` seguindo a estrutura
relativa dos YAMLs em `tools/test_harness/cases/`. Cada golden tem um
`.golden.json` ao lado para inspecao humana.

## Importante: goldens AUTO-REFERENCIAIS

Estes 32 goldens foram gravados contra o **servidor Rust**, nao contra
Canary C++. Servem como:

- **Baseline de regressao**: se algum comportamento mudar entre builds,
  replay vai divergir e a mudanca fica visivel.
- **NAO validacao de correctness**: o fato do golden existir nao prova que
  o comportamento esta correto — apenas que e estavel.

Para promover qualquer destes casos a "validado contra Canary C++",
precisa re-gravar com `CANARY_BIN` em vez do Rust (ver `scripts/run.sh`).

## Como re-gravar

Todos de uma vez (ambiente precisa estar limpo):

```bash
# Em uma shell:
python tools/lua_audit/mock_login.py &

# Em outra:
RUST_LOG=warn ./target/release/open-tibia-rust.exe --config config.lua &

# Quando ambas portas (7173, 8765) subirem:
bash tools/test_harness/scripts/record_combinatorial.sh
```

Um caso especifico (substring match):

```bash
bash tools/test_harness/scripts/record_combinatorial.sh depot
bash tools/test_harness/scripts/record_combinatorial.sh cosmetics/65
```

## Tabela de cobertura

Pacotes contados = S2C response packets unicos capturados entre acoes.

### `cases/` (inventory + walk) — 12 casos

| Caso                                    | Bytes  | Pkts | Status |
|-----------------------------------------|-------:|-----:|:------:|
| 50 inventory_move_slot_AB_BA            |  4449  |  3   | OK     |
| 51 container_equip_close_reopen         |  4373  |  6   | OK     |
| 52 split_then_merge_stack               |  4493  |  3   | OK     |
| 53 drop_tile_then_pickup                |  4595  |  6   | OK     |
| 54 depot_deposit_close_reopen           |  8255  | 10   | OK     |
| 55 nested_container_parent_move         |  5456  |  6   | OK     |
| 56 stack_overflow_add_one               |  4428  |  3   | OK     |
| 57 container_rotate_then_move           |  4656  |  3   | OK     |
| 60 walk_teleport_walk_back              | 12813  |  9   | OK     |
| 61 autowalk_cancel_midpath              |  9447  | 16   | OK     |
| 62 floor_up_then_down                   | 12011  |  9   | OK     |
| 63 walk_into_wall_recover               |  6337  |  4   | OK     |

### `cases/cosmetics/` (outfit x mount matrix) — 10 casos

| Caso                                          | Bytes | Pkts | Status |
|-----------------------------------------------|------:|-----:|:------:|
| 60 outfit_change_while_unmounted              | 6217  |  1   | OK     |
| 61 outfit_change_while_mounted                | 6547  |  3   | OK     |
| 62 mount_toggle_then_outfit                   | 6437  |  2   | OK     |
| 63 toggle_on_outfit_toggle_off_outfit         | 6660  |  4   | OK     |
| 64 outfit_addons_preserved_on_mount_toggle    | 6522  |  5   | OK     |
| 65 pz_entry_while_mounted                     |12050  | 12   | OK     |
| 66 outfit_change_in_pz                        | 6470  |  2   | OK     |
| 67 mount_level_blocked                        | 6263  |  1   | OK     |
| 68 outfit_change_mid_walk                     | 6635  | 16   | OK     |
| 69 mount_outfit_combo_sequence                | 6744  |  7   | OK     |

### `cases/combat/` (cooldowns, auto-cancel) — 6 casos

| Caso                                | Bytes | Pkts | Status |
|-------------------------------------|------:|-----:|:------:|
| 20 spell_cooldown_then_cast         |  5831 |  45  | OK     |
| 21 cast_exhausted_error             |  6890 |  51  | OK     |
| 22 attack_target_dies_autocancel    | 14029 | 241  | OK     |
| 23 fight_mode_cycle_then_attack     | 10793 | 123  | OK     |
| 24 cast_offensive_in_pz             |  8361 |  37  | OK     |
| 25 follow_target_dies               | 12991 | 176  | OK     |

### `cases/party_guild/` — 4 casos (single-connection, limitado)

| Caso                                    | Bytes  | Pkts | Status |
|-----------------------------------------|-------:|-----:|:------:|
| 10 party_create_leave_rejoin            |  6487  |   3  | OK\*   |
| 11 shared_exp_toggle_combat             | 15567  | 352  | OK     |
| 12 leader_disband_new_leader            |  6674  |  11  | OK\*   |
| 13 pass_leadership_then_leave           |  6525  |   7  | OK\*   |

\* Gravado com sucesso, mas os YAMLs usam `/test_create_party` para
simular party sem precisar de 2 conexoes. A **cobertura real** de
sincronizacao entre players (propagacao de shared-exp, XP repartido,
morte de lider, etc.) fica aguardando o suporte multi-conn no
harness. Estes goldens capturam apenas o side effect *no lider*.

## Coordenadas placeholder — status

O briefing listou 3 YAMLs com coordenadas potencialmente problematicas:

| YAML                         | Placeholder citado           | Resultado |
|------------------------------|------------------------------|-----------|
| `54_depot_deposit_close_reopen` | `[32344, 32221, 7]`         | **OK** — gravou 10 packets, 8255B. Coordenada funciona. |
| `62_floor_up_then_down`         | coords de ladder/hole       | **OK** — gravou 9 packets, 12011B (contem 0x64 = map description, indica floor change). |
| `67_mount_level_blocked`        | estado fresh do char        | **OK** — gravou 1 packet (0xC8 outfit window). Com `th_walker` level 100, o mount talvez nao seja bloqueado; golden serve como baseline atual. Para re-validar com level real baixo, precisaria char dedicado `th_low_level`. |

Nenhuma correcao de coordenada foi necessaria. Se futuramente o mapa
OTBM mudar ou novos casos forem adicionados, validar por comparacao
com mapa em `data-otservbr-global/world/`.

## Novos arquivos criados nesta sessao

- `tools/test_harness/scripts/record_combinatorial.sh` — automacao
  idempotente para gravar os 32 goldens em sequencia.
- `tools/test_harness/cases/COMBINATORIAL_GOLDENS.md` (este arquivo).

## Nenhum helper Lua novo foi criado

Os 4 casos de party_guild/1x usam `/test_create_party` que ja existe
em `data/scripts/talkactions/gm/test_create_party.lua`. Nao foi
necessario estender.
