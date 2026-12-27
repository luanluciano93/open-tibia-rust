# houses_market cases

Economia persistente — houses, depot, stash, market e parcel/mailbox.

Todos os casos aqui assumem o char `th_walker` (GM group_id=6, level 100,
seeded em `(32369, 32241, 7)` na porta do templo de Thais). GM bypassa
checks de premium/level/access, mas NÃO bypassa validações de posse
(owner_guid, stash count, bank balance). Vários casos requerem setup
prévio de DB / tiles — a tabela abaixo lista cada pré-requisito.

## Opcode map (correções ao prompt da task)

O prompt da task usou alguns rótulos de opcode errados. Os YAMLs foram
escritos contra os opcodes reais do protocolo Canary (os mesmos que
`src/rust/server/protocol/protocolgame/parse.rs` decodifica). Correções:

| Prompt disse        | Opcode real | Nome correto                     |
|---------------------|-------------|----------------------------------|
| 0xAA HouseWindowWrite | **0x8A**  | HouseWindow (0xAA = CreatePrivateChannel) |
| 0x94 StashAction    | **0x28**    | StashAction / StashWithdraw      |
| 0x28 OpenDepotSearch (item_id) | **0x94** | DepotSearchItemRequest |
| 0x2A CloseDepotSearch | **0x93**  | CloseDepotSearch (0x2A = CyclopediaMonsterTracker) |
| 0xF4 MarketBrowse action=enter | **0xF5** | MarketBrowse (0xF4 = MarketLeave) |
| 0xF5 MarketLeave    | **0xF4**    | MarketLeave                      |

Nada mais foi renomeado — os opcodes 0xAD, 0xF6, 0xF7, 0xF8, 0x29, 0x92,
0x95 já estavam corretos no prompt.

## Seed requirements

### Test house

A maioria dos casos de `houses` (01, 02, 04, 05) não depende do char
estar fisicamente dentro de uma house — o flow é Cyclopedia-driven
(0xAD) ou assume que a janela de access list já foi aberta por um passo
anterior. Mesmo assim, o oráculo Canary precisa saber de uma house
conhecida para retornar dados reais. Convenções usadas nos YAMLs:

- **Seed house ID**: `1` (primeira house carregada do OTBM — em
  OTServBR-Global isso é tipicamente "Thais small #1" ou equivalente;
  depende do OTBM shipado no repositório).
- **Seed house door position**: a ser definida pelo operador ao
  record — os YAMLs usam `window_id = 1`/`2` como convenção
  determinística (tanto Canary quanto Rust alocam o primeiro
  `PlayerEditInfo` a partir de 1 no inicio do processo).
- **Para case 04 place bid**: o OTBM shipado precisa ter pelo menos
  uma house com `owner_guid = 0` e `bid = 0` para estar em leilão.
  O teste usa `house_id = 1`, `bid = 50_000`.
- **Para case 05 transfer accept**: o seed DB precisa ter uma
  `house_transfer` pendente destinada ao GUID de `th_walker`. Em
  ambiente greenfield isso não existe — o teste vai divergir cedo
  (mensagem "no pending transfer"), que é exatamente o oráculo
  desejado para detectar regressões futuras no handler de transfer.

> **TODO para o operador**: fixar o ID e a posição da house de teste
> no seed SQL antes do primeiro record, e atualizar esta seção com a
> posição exata (Canary C++ `HouseTile::getPosition()`).

### Depot chest position

Thais temple depot room fica em torno de `(32344, 32224, 7)` no OTBM
shipado. Os YAMLs usam essa coordenada como placeholder para:

- `10_depot_open.yaml` — depot chest (sprite 3502, stack_pos=1)
- `21_stash_deposit_item.yaml` — posição da "integrity check" byte (não
  é usada pelo handler Rust, apenas enviada na wire)

**Todas as posições `(32344-32346, 32224, 7)` são aproximações do
depot room de Thais.** O operador deve ajustar ao fazer record
comparando com um screenshot do depot real.

Distância de `th_walker` spawn (`32369, 32241, 7`) até o depot:
- ~25 tiles sudoeste
- Operator needs to teleport th_walker pre-record, ou adicionar um
  autowalk prefix aos YAMLs (fora de escopo por simplicidade — caso
  `04_open_door.yaml` já documentou esse mesmo TODO).

### Stash items

`21_stash_deposit_item.yaml` e `22_stash_withdraw_item.yaml` usam
**gold nugget** (client id 3028, stackable, ware_id > 0 no items.xml
shipado). `23_stash_deposit_all.yaml` usa **platinum coin** (client id
3035, stackable, ware_id > 0).

Requisito: `th_walker` precisa ter:
- `>= 10` gold nuggets no inventory para `21` funcionar
- `>= 5` gold nuggets no stash antes de `22` (ou rodar 21 antes de 22)
- `>= 20` platinum coins dropadas no tile `(32345, 32224, 7)` para `23`

Modo mais simples: uma talkaction `/additem 3028 100` + `/additem 3035 100`
rodada como setup manual antes do record. Com GM group a talkaction
existe (`data/scripts/talkactions/gm/`).

### Market — item de alto volume

`32_market_browse_item.yaml`, `33_market_create_sell_offer.yaml` usam
**dragon slayer** (client id 7402). Por quê:

- Não tem tier classification (`upgrade_classification = 0` no items.xml),
  exercitando o branch "sem tier" de `parseMarketCreateOffer` /
  `parseMarketBrowse`.
- Volume de trading historicamente alto em servers populados
  → estatísticas do market são não-triviais → mais bytes no response
  → mais oportunidades de encontrar desync.

`34_market_create_buy_offer.yaml` usa **mana potion** (client id 7620)
por razões parecidas, mais barato para exercitar o path de BUY offer
sem consumir toda a seed balance.

**Requisito pré-test**:
- `th_walker` precisa ter `>= 5` dragon slayers no stash antes de 33.
- `th_walker` precisa ter `>= 5_000 gold` em bank balance antes de 34.
- Para 35/36, é preciso pré-inserir um offer em `market_offers` com
  `(timestamp=1700000000, counter=1, itemtype=7402, amount=5,
   price=1500000, sale=1, player_id=<th_walker.guid>, tier=0)` — senão
  o server vai responder "offer not found" (oráculo ainda é útil,
  mas o teste real é com offer existente).

### Bank balance para house auction

`04_cyclopedia_house_auction_place_bid.yaml` tenta bidear 50_000 gold.
Seed DB precisa ter `th_walker.balance >= 50_000`. O seed atual em
`scripts/seed_test_db.sql` NÃO define `balance` — é preciso adicionar
uma coluna `balance = 1000000` no INSERT ou rodar um update antes do
record.

Para `34_market_create_buy_offer.yaml`, apenas `5_000` gold são
necessários — o mesmo balance de `1_000_000` cobre tudo.

### Parcel / mailbox (case 40)

- **Parcel sprite**: 2595 (generic parcel em OTServBR-Global).
- **Pre-condition**: `th_walker` tem um parcel no slot 0 do backpack
  principal (cid=0), já endereçado via `0x89 TextWindow` para `th_walker`
  ele mesmo (self-send é o teste mais simples — deposita no próprio
  depot inbox).
- **Mailbox tile**: placeholder `(32346, 32224, 7)`. A mailbox real em
  Thais temple fica ao lado do depot room; o operator ajusta a posição
  ao fazer record.
- **0x89 TextWindow** não está em action.rs e está fora do escopo deste
  batch. O teste assume que o label do parcel foi escrito manualmente
  ou via talkaction (`/addparcel <target>`). Para cobrir o flow end-to-end,
  criar um novo batch de "parcel addressing" com um novo action type
  `text_window_write` em uma sessão futura.

## PATCH PROPOSAL — action.rs

Os YAMLs acima usam 10 novos action types que ainda não existem em
`tools/test_harness/src/action.rs`. Segue o patch textual proposto.
**Não aplicar agora** — o usuário proibiu mexer em `src/**` e
`tools/test_harness/src/**` neste batch.

### 1. Novas variants do enum `Action`

```rust
// Adicionar ao enum Action em action.rs:

/// Write the text of a house access list (0x8A HouseWindow). Sent by
/// the client in response to the server's 0xBE SERVER_OPEN_HOUSE_WINDOW.
/// `door_id` = 0 for the guest list, non-zero for per-door sub-owner
/// lists. `window_id` is the runtime id the server issued in the OpenWindow
/// packet — the harness hardcodes deterministic values (1, 2, ...) and
/// relies on both servers using the same seeded allocation order.
HouseWindowWrite {
    door_id: u8,
    window_id: u32,
    text: String,
},

/// Cyclopedia house auction sub-action (0xAD CyclopediaHouseAuction).
/// `action` selects the sub-command (0=LIST, 1=BID, 2=MOVE_OUT,
/// 3=TRANSFER, 4=TRANSFER_ACCEPT, 5=TRANSFER_REJECT, 6=CANCEL_MOVE_OUT,
/// 7=CANCEL_TRANSFER). `data` is the raw payload after the action byte,
/// written in the YAML as a hex string like "01 00 00 00 50 C3 ...".
/// Whitespace in the string is ignored, case-insensitive.
CyclopediaHouseAuction {
    action: u8,
    #[serde(default, deserialize_with = "deserialize_hex_bytes")]
    data: Vec<u8>,
},

/// Stash action (0x28 StashAction / StashWithdraw).
/// action values: 0=STOW_ITEM, 1=STOW_CONTAINER, 2=STOW_STACK,
/// 3=WITHDRAW. Fields used depend on action:
///  - STOW_* (0/1/2): pos, sprite_id, stack_pos, count (u8)
///  - WITHDRAW (3):   item_id, count (u32), stack_pos
/// All fields are always deserialized (defaulting to zero) so the same
/// variant covers both flavors; `to_payload` emits the right layout
/// based on `action`.
StashAction {
    action: u8,
    #[serde(default)]
    pos: [u16; 3],
    #[serde(default)]
    sprite_id: u16,
    #[serde(default)]
    item_id: u16,
    #[serde(default)]
    stack_pos: u8,
    #[serde(default)]
    count: u32,
},

/// Market browse (0xF5 MarketBrowse). browse_id 0=own offers,
/// 1=own history, >=2 = category/item browse (reads item_id and
/// optional tier on the wire).
MarketBrowse {
    browse_id: u8,
    #[serde(default)]
    item_id: u16,
    #[serde(default)]
    tier: u8,
},

/// Market leave (0xF4 MarketLeave). No payload.
MarketLeave,

/// Market create offer (0xF6 MarketCreateOffer). tier is serialized
/// on the wire only when the item's upgrade_classification > 0 — the
/// harness caller decides based on the item id. The YAML always passes
/// a tier (defaulting to 0); `to_payload` takes an optional flag
/// `emit_tier: bool` inferred from a side table of tiered items, OR
/// unconditionally emits the byte and relies on parse.rs's `remaining()`
/// guard to handle both widths. Current parse.rs code in
/// `src/rust/server/protocol/protocolgame/parse.rs:1718` uses the
/// remaining-byte heuristic, so always emitting tier=0 is safe IFF
/// the item is non-tier; tiered items MUST set the right byte or
/// the price field slides by 1.
MarketCreateOffer {
    offer_type: u8,          // 0=BUY, 1=SELL
    item_id: u16,
    #[serde(default)]
    tier: u8,
    amount: u16,
    price: u64,
    #[serde(default)]
    anonymous: bool,
},

/// Market cancel offer (0xF7 MarketCancelOffer).
MarketCancelOffer {
    timestamp: u32,
    counter: u16,
},

/// Market accept offer (0xF8 MarketAcceptOffer).
MarketAcceptOffer {
    timestamp: u32,
    counter: u16,
    amount: u16,
},

/// Depot search item request (0x94 DepotSearchItemRequest). The task
/// prompt called this "OpenDepotSearch" but the 0x92 open-depot-search
/// packet has NO payload — this is the per-item drill-down packet.
DepotSearchItemRequest {
    item_id: u16,
    #[serde(default)]
    tier: u8,
},

/// Close depot search (0x93 CloseDepotSearch). No payload.
CloseDepotSearch,

/// Retrieve depot search (0x29 RetrieveDepotSearch). tier is
/// conditional on upgrade_classification (see parse.rs:672-687);
/// retrieve_type: 0=first stack, 1=all stacks, 2=inbox only.
RetrieveDepotSearch {
    item_id: u16,
    #[serde(default)]
    tier: u8,
    retrieve_type: u8,
},
```

### 2. `describe()` arms (cosmético)

```rust
Action::HouseWindowWrite { door_id, window_id, text } => format!(
    "HouseWindowWrite(door={}, window={}, text={:?})",
    door_id, window_id, text
),
Action::CyclopediaHouseAuction { action, data } => format!(
    "CyclopediaHouseAuction(action={}, data_len={})",
    action, data.len()
),
Action::StashAction { action, sprite_id, item_id, count, .. } => format!(
    "StashAction(action={}, item={}, sprite={}, count={})",
    action,
    if *action == 3 { *item_id } else { *sprite_id },
    sprite_id,
    count
),
Action::MarketBrowse { browse_id, item_id, tier } => format!(
    "MarketBrowse(browse={}, item={}, tier={})",
    browse_id, item_id, tier
),
Action::MarketLeave => "MarketLeave".to_string(),
Action::MarketCreateOffer { offer_type, item_id, amount, price, anonymous, tier } => format!(
    "MarketCreateOffer(type={}, item={}, tier={}, amt={}, price={}, anon={})",
    offer_type, item_id, tier, amount, price, anonymous
),
Action::MarketCancelOffer { timestamp, counter } => format!(
    "MarketCancelOffer(ts={}, counter={})", timestamp, counter
),
Action::MarketAcceptOffer { timestamp, counter, amount } => format!(
    "MarketAcceptOffer(ts={}, counter={}, amt={})", timestamp, counter, amount
),
Action::DepotSearchItemRequest { item_id, tier } => format!(
    "DepotSearchItemRequest(item={}, tier={})", item_id, tier
),
Action::CloseDepotSearch => "CloseDepotSearch".to_string(),
Action::RetrieveDepotSearch { item_id, tier, retrieve_type } => format!(
    "RetrieveDepotSearch(item={}, tier={}, retrieve_type={})",
    item_id, tier, retrieve_type
),
```

### 3. `to_payload()` arms — wire format exato

Cada arm abaixo espelha EXATAMENTE o formato que `parse.rs` decodifica.
Offsets verificados contra `src/rust/server/protocol/protocolgame/parse.rs`
nas seguintes linhas:

- 0x8A HouseWindow        → parse.rs:1026
- 0xAD CyclopediaHouseAuction → parse.rs:1230
- 0x28 StashAction        → parse.rs:663
- 0xF4 MarketLeave        → parse.rs:1700
- 0xF5 MarketBrowse       → parse.rs:1701
- 0xF6 MarketCreateOffer  → parse.rs:1718
- 0xF7 MarketCancelOffer  → parse.rs:1741
- 0xF8 MarketAcceptOffer  → parse.rs:1746
- 0x94 DepotSearchItemRequest → parse.rs:1109
- 0x93 CloseDepotSearch   → parse.rs:1108
- 0x29 RetrieveDepotSearch → parse.rs:673

```rust
Action::HouseWindowWrite { door_id, window_id, text } => {
    msg.add_u8(0x8A);
    msg.add_u8(*door_id);
    msg.add_u32(*window_id);
    msg.add_string(text);
}
Action::CyclopediaHouseAuction { action, data } => {
    msg.add_u8(0xAD);
    msg.add_u8(*action);
    msg.add_bytes(data); // append raw payload bytes verbatim
}
Action::StashAction {
    action, pos, sprite_id, item_id, stack_pos, count,
} => {
    msg.add_u8(0x28);
    msg.add_u8(*action);
    match *action {
        0 | 1 | 2 => {
            // STOW_ITEM / STOW_CONTAINER / STOW_STACK:
            //   [u16 x][u16 y][u8 z][u16 sprite_id][u8 stack_pos][u8 count]
            msg.add_u16(pos[0]);
            msg.add_u16(pos[1]);
            msg.add_u8(pos[2] as u8);
            msg.add_u16(*sprite_id);
            msg.add_u8(*stack_pos);
            msg.add_u8(*count as u8);
        }
        3 => {
            // WITHDRAW: [u16 item_id][u32 count][u8 stack_pos]
            msg.add_u16(*item_id);
            msg.add_u32(*count);
            msg.add_u8(*stack_pos);
        }
        _ => bail!("StashAction: unknown action {}", action),
    }
}
Action::MarketBrowse { browse_id, item_id, tier } => {
    msg.add_u8(0xF5);
    msg.add_u8(*browse_id);
    // parse.rs: if browse_id >= 2 && remaining >= 2 { read item_id + optional tier }
    if *browse_id >= 2 {
        msg.add_u16(*item_id);
        // Always emit tier; parse.rs reads it with a `remaining() >= 1` guard.
        // For non-tier items the server ignores it. For tiered items the
        // caller must set the correct value.
        msg.add_u8(*tier);
    }
}
Action::MarketLeave => {
    msg.add_u8(0xF4);
}
Action::MarketCreateOffer {
    offer_type, item_id, tier, amount, price, anonymous,
} => {
    msg.add_u8(0xF6);
    msg.add_u8(*offer_type);
    msg.add_u16(*item_id);
    // parse.rs uses `remaining() > 11` to decide whether to read tier.
    // To stay byte-exact for both tiered and non-tiered items, always
    // emit the tier byte. Non-tier items: parse sees 12 remaining and
    // consumes the byte as tier (value=0) — equivalent to the old
    // "no tier" path since the server only uses tier when looking up
    // the upgrade row. For tiered items the caller sets the byte.
    //
    // CAVEAT: this diverges from the real Cipsoft client, which only
    // emits tier when upgrade_classification > 0. If a non-tier item
    // test records against Canary with this payload, Canary's parse
    // will read our tier=0 as tier and then the 11 remaining bytes as
    // amount(2)+price(8)+anon(1) — matching. But a RECORDING against
    // Cipsoft client would omit the byte. For record-vs-Canary this
    // is safe; for replay-vs-Rust it's safe; for fuzz-vs-Cipsoft it
    // would produce a 1-byte shift. Mark this limitation in the case.
    msg.add_u8(*tier);
    msg.add_u16(*amount);
    msg.add_u64(*price);
    msg.add_u8(if *anonymous { 1 } else { 0 });
}
Action::MarketCancelOffer { timestamp, counter } => {
    msg.add_u8(0xF7);
    msg.add_u32(*timestamp);
    msg.add_u16(*counter);
}
Action::MarketAcceptOffer { timestamp, counter, amount } => {
    msg.add_u8(0xF8);
    msg.add_u32(*timestamp);
    msg.add_u16(*counter);
    msg.add_u16(*amount);
}
Action::DepotSearchItemRequest { item_id, tier } => {
    msg.add_u8(0x94);
    msg.add_u16(*item_id);
    // Always emit; parse.rs reads with `remaining() >= 1`.
    msg.add_u8(*tier);
}
Action::CloseDepotSearch => {
    msg.add_u8(0x93);
}
Action::RetrieveDepotSearch { item_id, tier, retrieve_type } => {
    msg.add_u8(0x29);
    msg.add_u16(*item_id);
    // parse.rs logic: `if remaining >= 2 { tier + retrieve_type } else { retrieve_type }`.
    // For deterministic byte output always emit tier, making remaining
    // always == 2 after item_id read. Non-tier items get tier=0 and the
    // server path in handle_retrieve_depot_search ignores tier lookup.
    msg.add_u8(*tier);
    msg.add_u8(*retrieve_type);
}
```

### 4. `deserialize_hex_bytes` helper

Usada pelo `CyclopediaHouseAuction::data` para aceitar strings hex
com whitespace opcional:

```rust
fn deserialize_hex_bytes<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Vec<u8>, D::Error> {
    use serde::de::Error;
    let raw = String::deserialize(de)?;
    let stripped: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if stripped.len() % 2 != 0 {
        return Err(D::Error::custom("hex string must have even length"));
    }
    (0..stripped.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&stripped[i..i + 2], 16).map_err(D::Error::custom))
        .collect()
}
```

### 5. OutputMessage `add_bytes` (if not present yet)

```rust
// src/network/message.rs
pub fn add_bytes(&mut self, bytes: &[u8]) {
    self.buffer.extend_from_slice(bytes);
}
```

Se já existe (os outros YAMLs não usam), pular este passo.

## C2S opcodes cobertos por este batch

| Opcode | Nome                        | Casos                                    |
|--------|-----------------------------|------------------------------------------|
| 0x8A   | HouseWindow                 | 01, 02                                   |
| 0xAD   | CyclopediaHouseAuction      | 03, 04, 05                               |
| 0x82   | UseItem (reused)            | 10                                       |
| 0x94   | DepotSearchItemRequest      | 11                                       |
| 0x29   | RetrieveDepotSearch         | 12                                       |
| 0x93   | CloseDepotSearch            | 13                                       |
| 0x28   | StashAction                 | 20, 21, 22, 23                           |
| 0xF5   | MarketBrowse                | 30, 31, 32                               |
| 0xF6   | MarketCreateOffer           | 33, 34                                   |
| 0xF7   | MarketCancelOffer           | 35                                       |
| 0xF8   | MarketAcceptOffer           | 36                                       |
| 0xF4   | MarketLeave                 | 37                                       |
| 0x78   | ThrowItem/MoveObject (reused)| 40                                      |

Casos 10 e 40 não precisam de novos actions — usam `use_item` e
`move_item` que já existem em `action.rs`. Os demais 15 casos dependem
do patch proposal acima.

## Casos ainda não cobertos (fora de escopo deste batch)

- **0x89 TextWindow** — escrever endereço em parcel label. Pré-req
  para um flow de parcel end-to-end sem setup manual.
- **0x92 OpenDepotSearch** — embora já parseado, o fluxo completo
  "open → search → retrieve → close" foi consolidado em `use_item`
  no case 10 (que aciona o server-side open sem precisar do packet
  dedicado).
- **0xBE SERVER_OPEN_HOUSE_WINDOW** — é S2C, não entra no patch de
  actions. Relevante para normalização de goldens se o window_id
  nunca ficar determinístico.
- **Market statistics (0xD1)** — já handled server-side ao responder
  0xF7 SERVER_MARKET_BROWSE_ITEM (case 32). Sem C2S dedicado.
- **House auction move-out initiation (action=2, action=3, action=6,
  action=7)** — adicionáveis como casos 06, 07 trivialmente depois do
  patch.
