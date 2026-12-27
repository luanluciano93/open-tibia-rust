# Negative tests — `cases/negative/`

Suite de testes **negativos** (combinatoriais) para o `test_harness`. Cada
caso aqui valida que o servidor **recusa** uma operação inválida com a
mensagem correta — em vez de executar silenciosamente.

## Por que isto importa

A bateria atual do test_harness (259/259 MATCH em v14) valida apenas o
"caminho positivo": o cliente envia um opcode válido e o servidor
responde com os pacotes esperados. Isso **não pega** os 7 bugs
encontrados pelo usuário na sessão 18 durante testes live:

1. Movimento através de parede / escada / teleporte sem validação
2. Itens equipados no slot errado (armor no amulet, weapon no feet)
3. Spells ofensivas em PZ sem rejeição explícita
4. Trade durante combate permitido silenciosamente
5. NPC trade fora de alcance aceito
6. Yell sem cooldown para players comuns
7. PM para player offline retornando echo ao sender

Todos esses bugs compartilham um padrão: **o servidor executa em vez de
recusar**. Um golden gravado contra o próprio Rust nunca os detecta
porque Rust e Rust concordam ("MATCH coincidente", ver
`SCOREBOARD.md` regra primordial). Já testes negativos com goldens
vindos do Canary C++ exigem rejeição explícita — qualquer execução
silenciosa produz `0x6D`/`0xAA` no Rust onde Canary produz `0xB4`
cancelamento, gerando um DIVERGE real.

## Como rodar

```bash
# Gravar goldens contra Canary C++ (exige Canary rodando na porta 7172)
cd tools/test_harness
./scripts/record_against_canary.sh cases/negative

# Replay contra open-tibia-rust (porta 7173)
./scripts/replay_all.sh cases/negative
```

Os casos **dependem de talkactions** (`/test_assert_*`) criados em
`data/scripts/talkactions/gm/test_assert_*.lua`. Essas talkactions
pinam estado determinístico (HP=0, mana=0, inventário vazio, group
demovido, etc.) antes do trigger do caso negativo.

## Convenções

- Personagem: `th_combat`, `th_item_tester`, `th_walker`, `th_chatter`
  conforme o domínio do teste.
- Seed de teleporte: `(32369, 32241, 7)` (temple de Thais) exceto
  quando o caso exige explicitamente outra localização (por ex.,
  `16_travel_without_gold.yaml` usa Captain Bluebear).
- Cada caso começa com `/test_teleport` para pinar posição.
- Sempre que o personagem seed é GM, o caso demove com
  `/test_assert_demote_tmp` antes do trigger e restaura depois.

## Lista de casos

| # | Arquivo | Categoria | Opcode alvo | Resultado esperado |
|---|---------|-----------|-------------|--------------------|
| 01 | walk_into_wall | Movement | 0x65 | 0xB4 ou silêncio — NUNCA 0x6D |
| 02 | autowalk_to_blocked | Movement | 0x65 (auto) | Parada antes da wall |
| 03 | teleport_to_pz_in_combat | Movement | 0x82 / teleport | 0xB4 YOUAREPZLOCKED |
| 04 | floor_change_without_ladder | Movement | 0x82 (use_item) | 0xB4 NOTPOSSIBLE |
| 05 | walk_during_dead | Movement | 0x65 | Silence ou 0xB4 |
| 06 | move_armor_to_amulet_slot | Inventory | 0x78 | 0xB4 CANNOTBEDRESSED |
| 07 | move_weapon_to_feet | Inventory | 0x78 | 0xB4 CANNOTBEDRESSED |
| 08 | move_stackable_to_nonstackable_slot | Inventory | 0x78 | 0xB4 CANNOTBEDRESSED |
| 09 | equip_locked_item | Inventory | 0x78 | 0xB4 vocation lock |
| 10 | overflow_stack | Inventory | 0x78 | 0xB4 NOTENOUGHROOM |
| 11 | cast_offensive_in_pz | Combat | 0x96 | 0xB4 ACTIONNOTPERMITTEDINPROTECTIONZONE |
| 12 | cast_without_mana | Combat | 0x96 | 0xB4 NOTENOUGHMANA |
| 13 | attack_invincible_creature | Combat | 0xA1 | 0xB4 invul / dano=0 |
| 14 | trade_during_combat | Combat | 0x7D | 0xB4 YOUMAYNOTTRADEDURINGFIGHT |
| 15 | trade_out_of_range | NPC | 0x7A | 0xB4 NOTPOSSIBLE |
| 16 | travel_without_gold | NPC | 0x96 (npc) | NPC msg "not enough money" |
| 17 | buy_cap_overflow | NPC | 0x7A | 0xB4 NOTENOUGHCAPACITY |
| 18 | yell_exhausted | Chat | 0x96 yell | 0xB4 YOUAREEXHAUSTED |
| 19 | private_to_offline | Chat | 0x96 private | 0xB4 APLAYERWITHTHISNAME |
| 20 | channel_without_access | Chat | 0x96 channel | 0xB4 NOTPOSSIBLE |

## Helpers Lua criados

Em `data/scripts/talkactions/gm/`:

- `test_assert_combat.lua`
  - `/test_assert_kill_self`
  - `/test_assert_drain_mana`
  - `/test_assert_no_mana_spent begin|verify`
  - `/test_assert_spawn_invul_rat`
- `test_assert_inventory.lua`
  - `/test_assert_give_armor`
  - `/test_assert_give_voc_locked_item`
  - `/test_assert_give_100_coins`
  - `/test_assert_drain_gold`
  - `/test_assert_max_cap`
- `test_assert_group.lua`
  - `/test_assert_demote_tmp [restore]`

## Como estender

1. Crie `21_<nome>.yaml` seguindo o formato existente.
2. Se precisar de estado determinístico, adicione um helper em
   `test_assert_*.lua` com prefixo `/test_assert_` e logging claro
   (`ASSERT_<NAME>_OK` / `ASSERT_<NAME>_FAIL`).
3. Nunca mescle um positivo e um negativo no mesmo YAML — a diff
   engine do harness não distingue as duas intenções.
4. Todo YAML negativo deve começar pela seção **description** com:
   - "NEGATIVE TEST:"
   - **Expected:** bloco listando o resultado em termos de opcodes
   - **Bugs this guards against:** lista concreta

## Validação sintática

```bash
python -c "import yaml, os; \
  [yaml.safe_load(open(os.path.join('tools/test_harness/cases/negative', f))) \
   for f in os.listdir('tools/test_harness/cases/negative') if f.endswith('.yaml')]"
```

Zero erros esperados.

## Integração futura: replay de `.oxr` (TibiaTrace)

O script `tools/test_harness/scripts/replay_oxr.py` é um **stub
inspector**. Ele parseia o formato OXR1 v2 (ver
`TibiaTrace/src/recorder/Recorder.cpp`) e imprime:

- Header (layout, game_port, client_version, login_url)
- Lista de frames (direction, timestamp_ms, opcode, len)
- Histograma de opcodes por direção

### Uso

```bash
python tools/test_harness/scripts/replay_oxr.py capture.oxr --hex --max 200
```

### Por que NÃO está implementado por inteiro

Replay completo requer:

1. **Reconstruir o handshake** — OXR1 v2 grava já decriptado, sem as
   chaves XTEA. Um replay precisaria gerar um novo handshake e
   recomputar XTEA no momento do replay.
2. **Traduzir cada C2S para uma `Action` do harness** — os opcodes
   capturados no Cipsoft real têm variações que nosso
   `tools/test_harness/src/action.rs` ainda não modela (ex.: opcodes
   internos do client que nunca são enviados por bots de teste).
3. **Sintetizar o golden S2C** — os frames S2C gravados formam o
   golden, mas a comparação atual da `diff.rs` espera que o golden
   esteja em formato próprio (YAML + binário), não em OXR1 puro.

### Roadmap proposto

- **Fase 1 (atual):** inspector read-only; útil para debugar
  crashes do client e identificar opcodes não-cobertos.
- **Fase 2:** conversor `oxr → cases/replay/*.yaml + *.bin` que
  materializa um caso do harness a partir de uma captura (usando o
  mapa C2S opcode→Action existente).
- **Fase 3:** engine de replay direto: conecta ao open-tibia-rust,
  injeta C2S com os timestamps relativos originais, intercepta S2C
  e diffa contra o stream gravado.

### Referências

- Formato OXR1: `TibiaTrace/src/recorder/Recorder.cpp` linhas 85–159
- XTEA handshake no client: `TibiaTrace/src/crypto/`
- Parse de opcodes: `TibiaTrace/src/parser/`
- Nosso `action.rs` cobre hoje 106/106 opcodes C2S — o replay
  cobre por design 100% dos opcodes observáveis via TibiaTrace.

## Histórico

- 2026-04-16 — Criação inicial (20 casos + 3 arquivos de helpers +
  stub de replay). Sessão 17 — resposta aos 7 bugs live da sessão 18.
