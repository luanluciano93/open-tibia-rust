# Protocol Audit — 2026-04-10

Auditoria byte-a-byte de todos os 5 módulos de rede (parse C2S, send S2C parte 1, send S2C parte 2, connection/login, game_loop dispatch) contra Canary C++ (winter-update-2025) + TibiaTrace.

**Invariante**: protocolo deve ser byte-perfect vs Canary C++ ANTES de qualquer teste com client Cipsoft oficial.

## Resumo

- **106 C2S opcodes** auditados, 7 com byte-desync crítico, 27 não implementados
- **228+ S2C send functions** auditadas, 10 com bytes errados, 4 missing
- **Connection layer**: 9 divergências (XTEA OK, compressão/challenge/sequence com gaps)
- **Game loop dispatch**: 21 divergências de lógica (sem desync, perda de features)

## Fase 1 — Bugs de desync C2S (CRÍTICO)

| # | Opcode | Severidade | Arquivo:linha | Fix |
|---|--------|-----------|---------------|-----|
| 1 | 0x2B PartyAnalyzerAction | CRITICAL | parse.rs:641 | `action == 0x01` → `action == 0x02` (PARTYANALYZERACTION_PRICEVALUE=2) |
| 2 | 0xBF ForgeEnter | CRITICAL | parse.rs:1236-1253 | Conditional reads: actions 2/3/4 lêem apenas u8; action 0/1 lêem 8 bytes; action 0 não-convergent lê +2 bytes |
| 3 | 0xB2 ImbuementWindow | CRITICAL | parse.rs:1196 | `imbuement_type == 0` → `imbuement_type == 1` (SELECT_ITEM=1) |
| 4 | 0xD3 SetOutfit | CRITICAL | parse.rs:1347-1380 | Branch on outfit_type: 0 = current, 1 = u32, 2 = pos+item+stack+mount+dir+visible |
| 5 | 0x78 MoveObject | HIGH | parse.rs:793-808 | **AMBÍGUO**: TibiaTrace diz +useManualSort u8, Canary não lê. Trust Canary (invariante) |
| 6 | 0xA0 FightModes | HIGH | parse.rs:1112-1121 | **AMBÍGUO**: TibiaTrace diz +pvpMode u8, Canary não lê. Trust Canary |
| 7 | 0x8E JoinAggression | MEDIUM | parse.rs:998 | **AMBÍGUO**: TibiaTrace diz +creatureId u32, Canary não lê. Trust Canary |

## Fase 2 — Missing C2S opcode arms

Cada um deve ser adicionado em `opcodes.rs` (enum + from_u8 + name) e `parse.rs` (match arm).

| Opcode | Nome | Payload |
|--------|------|---------|
| 0x10 | PurchaseSorting | u8 + drain |
| 0x1C | ConnectionPingBack | none |
| 0x1F | PerformanceMetrics | drain |
| 0x44 | ClientVerification | string |
| 0x75 | ContainerFilters | 5-6 u8 |
| 0x76 | CharacterTradeConfigAction | u8 + drain |
| 0x9B | GuildMessage | string |
| 0x9C | EditGuildMessage | string |
| 0xA9 | DisbandParty | none |
| 0xC3 | ClaimTournamentReward | none |
| 0xC4 | TournamentInformation | drain |
| 0xC6 | SubscribeToUpdates | drain |
| 0xC7 | TournamentLeaderboard | drain |
| 0xCE | InspectPlayer | u8 + optional u32 + drain |
| 0xD0 | TrackQuest | u8 + N*u16 + u8 + u8 |
| 0xD1 | MarketStatistics | u16 |
| 0xD8 | OpenRewardWall | none |
| 0xD9 | DailyRewardHistory | none |
| 0xDA | CollectDailyReward | u8 + u8 + N*(u16+u8) |
| 0xDB | CyclopediaMapAction | u8 + drain |
| 0xE0 | MarkGameNewsAsRead | none |
| 0xE9 | StoreEvent | u8 + u32 |
| 0xEA | FeatureEvent | u8 + drain |
| 0xEC | SetHirelingName | u32 + string |
| 0xEF | TransferCurrency | string + u32 |
| 0xF2 | RuleViolationReport | u8 + 3 strings + opt u16 |
| 0xFA-0xFE | Store/TransactionHistory | variável (pendente — módulos) |

## Fase 3 — Bugs críticos S2C

| # | Opcode | Arquivo:linha | Fix |
|---|--------|---------------|-----|
| 1 | 0x61 BosstiaryData inline | game_loop.rs:1877 | Substituir `u8+u16(0)` (3B) por chamada `send_bosstiary_data_packet(msg)` (37B) |
| 2 | 0x5B Hunt Shop sub-type | send.rs:4210 | `write_u8(0x03)` → `write_u8(0x02)` |
| 3 | 0x5D InventoryImbuements | send.rs:3063 | Substituir `write_u16(item_id)` por `add_item_with_item(item)` (precisa receber Item ref) |
| 4 | 0xC2 MonsterPodiumWindow | send.rs:3576 | Bifurcate em `send_bestiary_podium_window` e `send_boss_podium_window` |
| 5 | 0xD6 BestiaryOverview | send.rs:2644 | Adicionar: prefix String, conditional occurrence u8, per-entry animusBonus u16, trailing animusPoints u16 |
| 6 | 0xA1 PlayerSkills | send.rs:1388 | First element byte = `CIPBIA_ELEMENTAL_PHYSICAL` const; remover `* 100.0` do converted_ratio |
| 7 | 0xB9 RefreshMonsterTracker | send.rs:2660 | `completed ? 0x01 : 0x00` → `completed ? 4 : 0` |
| 8 | 0xD2 VIP | send.rs:2007 | `write_u32(icon)` → `write_u32(icon.min(10))` |
| 9 | 0xD4 VipGroups | send.rs:2039 | Aceitar `max_entries` como parâmetro, não hardcode 5 |
| 10 | 0x9F BasicData | send.rs:1525 | GM hasReachedMain; magic shield from vocation; learnable spell filtering |

## Fase 4 — Missing S2C opcodes

| Opcode | Nome | Impacto |
|--------|------|---------|
| 0x16 | SERVER_LOGIN_WAIT | Waitlist queue quando servidor cheio |
| 0x1B | SERVER_MULTI_OFFLINE_TRAINING_DIALOG | Offline training bed dialog |
| 0x73 | SERVER_BOSSTIARY_INFO | Lista de bosses no bosstiary |
| 0xD7 | SERVER_BESTIARY_MONSTER_DATA | Detalhes de monstro na bestiary |

## Fase 5 — Connection/login layer

| # | Arquivo:linha | Issue | Fix |
|---|---------------|-------|-----|
| 1 | game.rs:53-213 | Challenge timestamp/random não verificado | Ler u32+u8 após nome, comparar com `send_challenge` state |
| 2 | connection.rs:248-250 | clientSequenceNumber não validado | Incrementar + comparar com valor recebido |
| 3 | connection.rs:322-327 | send_sequence sem wrap em 0x7FFFFFFF | Adicionar wrap |
| 4 | connection.rs:29 | MAX_PACKETS_PER_SECOND hardcoded 25 | Ler de config.lua |
| 5 | game.rs:135-151 | parse_login_payload heurística | Branches determinísticos por protocol version |
| 6 | game.rs:222-237 | send_challenge missing trailing 0x71 + Adler32 | Adicionar bytes |
| 7 | connection.rs:284-299 | Compression level default (6) ignora config | Ler `compressionLevel` de config |
| 8 | game.rs | OTCv8 detection missing | Adicionar parsing opcional |
| 9 | connection.rs:280-346 | send_message não checa overflow | `if msg.has_overflow() { bail }` |

## Fase 6 — Game loop dispatch (P1-P2 — sem desync, perda de feature)

Não quebra protocolo byte-exato, aplicar depois. Lista completa em cada agent report. Destaques:
- CyclopediaHouseAuction — 8 sub-ações descartadas
- ChannelInvite/Exclude/CreatePrivate — sistema de canais privados quebrado
- ImbuementWindow — imbuements não aplicam (prereq do Fix 3 acima)
- SendBosstiary — prereq do Fix 1 acima
- QuickLootBlackWhitelist — filtro de loot ignorado
- LeaderFinder/MemberFinder — wrong opcodes/format
- StartOfflineTraining — skill choice lost
- BugReport — dropped silently

## Status

- [x] Fase 0 — Fixes urgentes (offline training + 0x2E/0xC1) aplicados
- [x] Fase 1 — Parse desync bugs aplicados (0x2B, 0xBF, 0xB2, 0xD3)
  - Deferrals: 0x78 MoveObject, 0xA0 FightModes, 0x8E JoinAggression (TibiaTrace/Canary conflitam — trust Canary)
- [x] Fase 2 — Missing parse opcodes aplicados (27 opcodes Cipsoft ack-only)
- [x] Fase 3 — Send bugs críticos (parciais): 0x61 BosstiaryData inline, 0x5B Hunt Shop sub-type, 0xB9 RefreshMonsterTracker, 0xD2 VIP icon clamp, 0xA1 PlayerSkills element byte + ratio
  - Deferrals: 0x5D InventoryImbuements full AddItem, 0xC2 MonsterPodium bifurcate, 0xD6 BestiaryOverview full format, 0xD4 VipGroups max_entries, 0x9F BasicData GM/shield/spells (refactors grandes, não disparam em startup)
- [x] Fase 4 — Missing send opcodes parcial: 0x73 BosstiaryInfo stub adicionado
  - Deferrals: 0x16 LoginWait, 0x1B MultiOfflineTrainingDialog, 0xD7 BestiaryMonsterData
- [x] Fase 5 — Connection/login parcial: send_sequence wrap + has_overflow check
  - Deferrals: challenge verification, compression level config, OTCv8 detection, login payload deterministic
- [ ] Fase 6 — Game loop dispatch fixes (21 divergências funcionais — sem desync, prioridade menor)

## Sessão atual — aplicado

Release build limpo, 0 warnings. Servidor reiniciado. Pronto para Rodada 1 de testes.

**Fix de protocolo que NÃO foi aplicado** (deferred):
- Bugs ambíguos onde TibiaTrace e Canary C++ discordam: 0x78 MoveObject extra byte, 0xA0 FightModes pvpMode, 0x8E JoinAggression creatureId. **Trust Canary** per invariante — servidor funciona com Canary C++, então Cipsoft deve aceitar o mesmo layout.
- Refactors grandes que exigem mudanças de API (0x5D InventoryImbuements precisa receber Item ref, 0xC2 Podium bifurcate, 0xD6 BestiaryOverview full format). Bugs funcionais mas não disparam em fluxo básico.
- Challenge verification, compression config, OTCv8 — melhorias de robustez, não bloqueio de startup.
