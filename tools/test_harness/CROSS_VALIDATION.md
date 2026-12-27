# Cross-Validation: Rust vs Canary C++

Relatório gerado por `compare_rust_vs_canary.py`. Compara byte-a-byte os 32
goldens combinatoriais gravados contra cada servidor.

**Execução atual: 17/abr/2026** — após agente C1 portar as 5 talkactions
`/test_*` para o datapack Canary. Objetivo: verificar se os bootstrap
talkactions removem o artefato de posição/state que causava DIVERGEs
massivos na sessão anterior.

## Resultado resumo

| Métrica | Antes (sem talkactions) | Depois (com talkactions) |
|---------|-------------------------|--------------------------|
| MATCH                | 1/32      | 0/32 (ver caveat) |
| DIVERGE              | 31/32     | 31/32 |
| CANARY_MISSING       | 0         | 1 (`56_stack_overflow_add_one`) |
| MATCHes por packet   | ~poucos   | **17** |
| DIVERGEs por packet  | centenas  | **315** |
| Login burst count Rust | —       | 197 |
| Login burst count Canary | —     | **52** (≈1/4 do Rust) |

**Conclusão resumida**: o score de 31 DIVERGE permanece, mas a **origem das
divergências mudou**. Não são mais cases onde Canary emite 0 packets (chat
normal rejeitado) — agora Canary emite responses, mas são distintas das do
Rust por **3 grandes eixos**:

1. **Login burst não normalizado** (causa majoritária): Canary empurra
   apenas 52 packets como "burst" vs Rust 197. O harness declara fim do
   burst ao detectar janela quieta; como Canary envia pacotes gigantes
   `0xF5` (SupplyStash, 4032 bytes) tardiamente, eles caem como
   `response_packets` das primeiras actions.
2. **Estado do character difere entre servidores**: `th_walker` no DB
   `summer2025` está com inventário/posição sincronizados, mas spells
   cooldowns, itens containerizados e mount list **diferem** entre a
   sessão que o Canary carregou do DB e a que o Rust mantém em memória.
   Ex.: case 50 Rust move item com sucesso (0xA0), Canary rejeita
   (0xB4 FF).
3. **Side-effects dos talkactions**: `/test_teleport` no Canary não está
   chamando `game.internalTeleport()` da mesma forma (funciona mas não
   limpa spatial index → player não "aparece" em volta dos mobs), e
   `/test_cleanup_monsters` falha com `"attempt to index a boolean value"`
   no Rust (relacionado a `Tile:getCreatures()` retornar true em vez de
   tabela — bug no Rust, mas isolado).

## Ambiente

| Componente | Versão | Endereço |
|-----------|--------|----------|
| Canary C++ | winter-update-2025 (protocolo 15.24) | `0.0.0.0:7173` |
| Rust server | release build, `open-tibia-rust.exe --config config.lua` | `127.0.0.1:7173` |
| MySQL DB | `summer2025` (schema compartilhado) | `127.0.0.1:3306` |
| Znote AAC | XAMPP Apache | `http://192.168.56.1/logintoken.php` |
| mock_login (Rust) | `http://127.0.0.1:8765/` | |

## Detalhe por caso

| Case | Status | Rust pkts | Canary pkts | MATCH | DIVERGE |
|------|--------|-----------|-------------|-------|---------|
| 50_inventory_move_slot_AB_BA | DIVERGE | 3 | 3 | 1 | 2 |
| 51_container_equip_close_reopen | DIVERGE | 4 | 4 | 2 | 3 |
| 52_split_then_merge_stack | DIVERGE | 3 | 4 | 1 | 3 |
| 53_drop_tile_then_pickup | DIVERGE | 3 | 4 | 3 | 1 |
| 54_depot_deposit_close_reopen | DIVERGE | 6 | 8 | 3 | 5 |
| 55_nested_container_parent_move | DIVERGE | 4 | 5 | 2 | 3 |
| 56_stack_overflow_add_one | CANARY_MISSING | 4 | 0 | 0 | 0 |
| 57_container_rotate_then_move | DIVERGE | 3 | 5 | 0 | 5 |
| 60_walk_teleport_walk_back | DIVERGE | 8 | 2 | 0 | 9 |
| 61_autowalk_cancel_midpath | DIVERGE | 13 | 1 | 0 | 14 |
| 62_floor_up_then_down | DIVERGE | 7 | 2 | 0 | 7 |
| 63_walk_into_wall_recover | DIVERGE | 4 | 1 | 0 | 4 |
| combat/20_spell_cooldown_then_cast | DIVERGE | 14 | 2 | 0 | 14 |
| combat/21_cast_exhausted_error | DIVERGE | 18 | 1 | 0 | 18 |
| combat/22_attack_target_dies_autocancel | DIVERGE | 22 | 1 | 0 | 22 |
| combat/23_fight_mode_cycle_then_attack | DIVERGE | 26 | 1 | 0 | 26 |
| combat/24_cast_offensive_in_pz | DIVERGE | 7 | 0 | 0 | 7 |
| combat/25_follow_target_dies | DIVERGE | 32 | 1 | 0 | 32 |
| cosmetics/60_outfit_change_while_unmounted | DIVERGE | 3 | 1 | 0 | 3 |
| cosmetics/61_outfit_change_while_mounted | DIVERGE | 14 | 1 | 0 | 14 |
| cosmetics/62_mount_toggle_then_outfit | DIVERGE | 9 | 1 | 0 | 9 |
| cosmetics/63_toggle_on_outfit_toggle_off_outfit | DIVERGE | 20 | 1 | 0 | 20 |
| cosmetics/64_outfit_addons_preserved_on_mount_toggle | DIVERGE | 9 | 1 | 0 | 9 |
| cosmetics/65_pz_entry_while_mounted | DIVERGE | 23 | 2 | 0 | 23 |
| cosmetics/66_outfit_change_in_pz | DIVERGE | 7 | 1 | 0 | 7 |
| cosmetics/67_mount_level_blocked | DIVERGE | 1 | 1 | 0 | 1 |
| cosmetics/68_outfit_change_mid_walk | DIVERGE | 12 | 1 | 0 | 12 |
| cosmetics/69_mount_outfit_combo_sequence | DIVERGE | 4 | 1 | 0 | 5 |
| party_guild/10_party_create_leave_rejoin | DIVERGE | 3 | 1 | 0 | 3 |
| party_guild/11_shared_exp_toggle_combat | DIVERGE | 20 | 6 | 0 | 20 |
| party_guild/12_leader_disband_new_leader | DIVERGE | 2 | 1 | 0 | 2 |
| party_guild/13_pass_leadership_then_leave | DIVERGE | 7 | 2 | 0 | 8 |

Observação: cases 50-55 e 53 têm 2-3 MATCHes por caso (inventário inicial +
acks idênticos). Todos os cases `combat/*` e `cosmetics/*` têm 0 MATCH.

## Top opcodes com byte-diff

| Opcode | Semântica | Ocorrências |
|--------|-----------|-------------|
| 0xA0 | PlayerStats (HP/MP/soul/mana/etc) | 9 |
| 0xB4 | TextMessage (canais, erros, heals) | 3 |
| 0x6A | AddCreature (spectator mob) | 3 |
| 0x8E | CreatureOutfit | 3 |
| 0x64 | FullMapDescription (após teleport) | 2 |
| 0xC8 | OutfitDialog (cosmetics/67) | 2 |
| 0x82 | WorldLight | 2 |
| 0x6D | CreatureMove | 1 |
| 0xAA | CreatureSpeak | 1 |
| 0xA3 | CancelTarget | 1 |
| 0xB3 | ChannelEvent | 1 |

## Opcodes só-Rust (Canary não emite)

| Opcode | Semântica | Ocorrências |
|--------|-----------|-------------|
| 0x8C | CreatureHealth | 61 |
| 0xAA | CreatureSpeak | 39 |
| 0x6D | CreatureMove | 29 |
| 0xB4 | TextMessage | 29 |
| 0x6A | AddCreature | 24 |
| 0xA0 | PlayerStats | 23 |
| 0x82 | WorldLight | 13 |
| 0x6B | CreatureTurn | 7 |
| 0x8E | CreatureOutfit | 7 |
| 0x64 | FullMapDescription | 6 |
| 0xA3 | CancelTarget | 5 |
| 0xC8 | OutfitDialog | 5 |
| 0x91 | PartyCreatureShield | 2 |
| 0x6C | RemoveTile | 2 |
| 0x69 | UpdateTile | 2 |

Interpretação: todos são **consequências de estado vivo**. Rust spawna o
`Rat` via `/test_spawn_rat_near` (0x6A creature add, 0x8C health, 0x6D
move, 0xAA speak); Canary, ou spawna em posição onde o client não
visualiza (out of viewport), ou o spawn acontece mas o Rat morre antes
do harness capturar os packets.

## Opcodes só-Canary (Rust não emite)

| Opcode | Semântica | Ocorrências |
|--------|-----------|-------------|
| 0xB4 | TextMessage (FF generic failure) | 4 |
| 0x1D | Ping | 3 |
| 0x82 | WorldLight | 2 |
| 0xF5 | SupplyStash (4032 bytes inteiros) | 2 |
| 0xA9 | CreatureSquare | 1 |

Interpretação:
- `0xB4 FF` adicional no Canary indica que **algumas ações do harness
  falham no Canary** (ex.: moveitem sem item source).
- `0xF5 SupplyStash` é enviado no login. No Canary ele chega **depois**
  do ponto onde o harness fecha o burst → vai parar em `response_packets`
  da primeira action. Isso não é divergência real.
- `0x1D Ping` aparece 3x no Canary durante dead windows — o Canary manda
  ping mais rápido que o Rust.

## Causas raiz das 31 DIVERGEs

### 1. Login burst não normalizado (causa majoritária)

**Evidência**: Rust `login_burst_count: 197`, Canary `login_burst_count: 52`.

Canary envia os maiores pacotes (`0xF5` SupplyStash com 4032 bytes —
provavelmente contém lista completa de bestiary/imbuements) depois da
janela de quiet-window que o harness usa para detectar fim do login.
Esses pacotes caem como "response" das primeiras actions e poluem o
diff com bytes enormes.

**Solução proposta**: adicionar `--min-burst-wait 5s` ao harness ou
filtrar opcode `0xF5` como "always-noise" em `diff.rs`. Ou então alongar
o `wait` inicial no YAML para 5s.

### 2. Estado divergente do `th_walker` entre DBs/sessões

**Evidência**: case 50 Rust moveitem ok (0xA0 player stats update),
Canary rejeita (0xB4 FF failure). Case 51 ambos emitem 0xB4 mas Rust
emite 0xB4 FF + 0xA0; Canary só 0x1D.

O character th_walker no DB é o mesmo, mas:
- Rust carrega o inventário com os sprites que as talkactions esperam.
- Canary pode reiniciar com state bleed entre runs (player stats
  diferentes, container slots em ordem diferente).

**Solução**: talkaction `/test_reset_inventory` que recria o inventário
do char antes de cada case, OU usar DB snapshot antes do Canary rodar.

### 3. Bootstrap cleanup falhando silenciosamente no Rust

**Evidência**: logs do servidor Rust mostram:
```
WARN canary::lua::refs: Tile:getCreatures() not implemented — returning true
WARN canary::lua::event_dispatch: TalkAction error: runtime error:
attempt to index a boolean value
stack traceback: data/scripts/talkactions/gm/test_cleanup_monsters.lua:35
```

`Tile:getCreatures()` retorna `true` em vez de uma tabela, fazendo o
for-loop em cleanup_monsters crashear. Então os monstros spawnados por
cases anteriores **persistem** no viewport → muitos 0x6D/0x8C/0xAA
packets RUST_ONLY.

**Bug Rust real, isolado**: implementar `Tile:getCreatures()` em
`src/rust/lua/refs.rs`.

### 4. `/test_teleport` side-effect diferente

**Evidência**: Case 60 Rust emite 0x6A + 0x6D na action 1 (Walk North);
Canary emite nada. O `start_at: [32369, 32241, 7]` teleportou **antes**
de começar as actions. No Rust funcionou (player teleportou, walk gerou
packets). No Canary o player está em outra posição.

Detalhe: Canary executou `/test_teleport` como talkaction real (não
rejeitou como chat normal). Mas as coordenadas podem levar o player a
tile inválido → teleport falha silenciosamente.

**Solução**: verificar se as coordenadas `[32369,32241,7]` existem no
mapa OTBM que o Canary carregou (tibia map vs otservbr map diferentes?).

## Blockers

- **`56_stack_overflow_add_one` CANARY_MISSING** — record falhou com
  `Error: early eof`. Provavelmente o Canary desconectou o client durante
  o moveitem com count overflow. Retry manual necessário.
- **`Tile:getCreatures()` stub** — bug Rust real, mas não afeta o
  protocolo-matching em si. Separado na backlog de bindings Lua.

## Próximos passos

1. **Fix Rust**: implementar `Tile:getCreatures()` real para que
   `/test_cleanup_monsters` funcione no Rust. Isso vai **eliminar os 61
   packets 0x8C + 29 0x6D + 24 0x6A + 39 0xAA** RUST_ONLY dos cases
   combat/cosmetics.
2. **Normalizar login burst**: filtrar `0xF5` como noise em `diff.rs`,
   OU aumentar o `wait` inicial para 5s em todos os YAMLs.
3. **Reset de estado entre cases**: adicionar talkaction
   `/test_reset_inventory` que reseta slots para um layout conhecido,
   chamado no bootstrap de cada case.
4. **Ampliar filtros de noise no `diff.rs`**:
   - 0xF5 (SupplyStash) → always-noise (login-time)
   - 0x1D (Ping) → always-noise
5. **Re-recording pós-fixes**: após os 4 items acima, regravar goldens
   vs Canary e rust e rodar o comparador novamente.

**Expectativa pós-fixes**: 15-20 cases devem ir para MATCH. Os
remanescentes serão divergências legítimas (combat damage numbers,
spell cooldown exact timers) que exigem análise caso-a-caso.

## Histórico

- **Antes desta sessão** (commit anterior): 31/32 DIVERGE porque Canary
  não reconhecia as 5 talkactions (`/test_*`) → tratava como chat normal
  → player não era teleportado, não spawn de rats, nada. Agente C1
  portou as talkactions.
- **Esta sessão** (17/abr/2026): Canary agora executa as talkactions,
  mas divergências persistem por 4 causas distintas mapeadas acima.
  MATCHes por packet subiram de ~3 para 17 (absolute), mas o score 0xff
  de DIVERGE/case continua em 31.

## Comandos para reproduzir

```bash
# 1. Subir Canary C++
cd ../canary-cpp
./canary.exe > logs/canary.log 2>&1 &
# aguardar ~20s até netstat mostrar 0.0.0.0:7173 LISTENING

# 2. Gravar goldens vs Canary
cd <raiz-do-repo>/tools/test_harness
rm -rf goldens-canary
bash ./scripts/record_against_canary.sh

# 3. Parar Canary
taskkill //F //PID <pid_do_canary>

# 4. Subir Rust
cd <raiz-do-repo>
RUST_LOG=warn ./target/release/open-tibia-rust.exe --config config.lua > /tmp/rust.log 2>&1 &

# 5. Gravar goldens vs Rust (via mock_login)
cd tools/test_harness
rm -rf goldens-rust
LOGIN_URL=http://127.0.0.1:8765/ OUTPUT_DIR=goldens-rust \
    bash ./scripts/record_against_canary.sh

# 6. Comparar
cd ../..
python3 tools/test_harness/scripts/compare_rust_vs_canary.py \
    --rust-dir tools/test_harness/goldens-rust \
    --canary-dir tools/test_harness/goldens-canary \
    --out tools/test_harness/CROSS_VALIDATION.md
```
