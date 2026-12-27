# Branch-coverage audit 4c — UI/shop/hireling/channel send helpers

**Data:** 2026-04-22 (sessao 29, batch 4c)
**Escopo:** `send_shop*`, `send_sale_item_list`, `send_close_shop`, `send_modal_window`, `send_trade_*`, `send_channel*`, `send_open_private_channel`, `send_create_private_channel`, `send_close_private`, `send_channel_event`, `send_channels_dialog`, `send_text_window`, `send_house_window`, `send_item_inspection`.
**Fonte Rust:** `src/rust/server/protocol/protocolgame/send.rs`
**Fonte C++:** `Updates/winter-update-2025/src/server/network/protocol/protocolgame.cpp`
**Meta:** >= 12 helpers auditados (auditados: 14).

---

## Resumo

| Severidade | Ocorrencias | Aplicado inline | Listado so |
|-----------:|:-----------:|:---------------:|:----------:|
| Critico (byte-level errado que cross-val nao pega) | 0 | — | — |
| Medio (divergencia mas tolerada pelo client) | 3 | 0 | 3 |
| Baixo (comportamento semanticamente diferente, bytes iguais) | 4 | 0 | 4 |
| Equivalente | 7 | — | — |

**Fixes aplicados neste batch: 0.** Todos os helpers dessa area foram reescritos nas
sessoes 10–16 contra o protocolo real, entao os bytes "no caminho quente" (abrir shop,
abrir trade, canal de chat, modal, book/door write) estao OK. Os residuos abaixo sao
edge-cases que exigem refactor de interface do caller.

---

## MEDIO 1 — `OpenShop` handler escreve "gold coin" onde C++ envia empty string

**Local:** `src/rust/server/protocol/game_loop.rs:2929-2945` (handler inline, NAO
usa `send_shop` do `send.rs`).
**C++:** `sendShop` em `protocolgame.cpp:5317-5357`.

```rust
// Rust (game_loop.rs:2933):
msg.write_u16(0); // currency (gold)
msg.write_string("gold coin"); // currency name  <-- errado
```

```cpp
// C++ (protocolgame.cpp:5324-5325):
msg.add<uint16_t>(npc->getCurrency());
msg.addString(std::string()); // Currency name — SEMPRE vazio
```

**Impacto:** Header do pacote 0xFE envia currency *name* = `"gold coin"` (bytes
`09 00 67 6F 6C 64 20 63 6F 69 6E`) onde o C++ envia `00 00` (empty). Isso
afeta diff de byte-level em todos os shops. Na UI o client provavelmente cai em
`"gold coin"` como default quando currency name e vazio, por isso visual esta
igual, mas o cross-val vai divergir. Alem disso Rust sempre hardcoda `currency=0`,
ignorando NPCs com currency customizada (rashid coins, tokens).

**Fix listado** (refactor do handler em game_loop.rs para passar currency real
do NPC e enviar empty string). Nao aplicado aqui porque depende de
`Npc.currency` field que pode nao existir.

---

## MEDIO 2 — `OpenShop` handler nao zera sub_type para nao-splash/nao-fluid

**Local:** `src/rust/server/protocol/game_loop.rs:2937-2943` e
`src/rust/server/protocol/protocolgame/send.rs:2346-2353` (`send_shop`).
**C++:** `AddShopItem` em `protocolgame.cpp:9562-9586`.

```rust
// Rust: escreve sub_type vindo do caller, sem conditional
msg.write_u8(item.sub_type);
```

```cpp
// C++: so escreve sub_type se eh splash/fluidContainer, senao 0x00
if (it.isSplash() || it.isFluidContainer()) {
    msg.addByte(static_cast<uint8_t>(shopBlock.itemSubType));
} else {
    msg.addByte(0x00);
}
```

**Impacto:** shopitens com campo `sub_type` != 0 que nao sao potions/water emitem
byte garbage que o client pode interpretar como charge count. Provavelmente
nao pega porque o loader Lua ja zera sub_type para items normais, mas
teoricamente quebravel. **Listar.**

---

## MEDIO 3 — `AddHiddenShopItem` nao existe em Rust

**C++:** `AddHiddenShopItem` em `protocolgame.cpp:9552-9560` envia 6 campos
zerados para items que o player NAO tem e que o shop tem como "hidden sell".

Rust nao tem a ideia de "hidden sell item" — todos os shop items aparecem
sempre. Se um NPC tem `hidden_sell = true` e o player nao tem item no
inventario, o C++ esconde (envia empty item), o Rust mostra. Feature missing.

**Impacto:** UX no shop de NPCs com hidden sell (ex.: NPC que compra items
raros mas so se player tem) — o Rust sempre mostra, player fica confuso
tentando vender item que nao possui. Nao afeta byte-level de casos normais.
**Listar.**

---

## BAIXO 1 — `send_channels_dialog` limita a 255, C++ tambem — ambos fazem cast implicito

```rust
msg.write_u8(channels.len().min(255) as u8);
```

```cpp
msg.addByte(list.size());   // size_t → uint8_t cast implicito
```

Mesmo comportamento, forma diferente. **Nenhuma acao necessaria.**

---

## BAIXO 2 — `send_channel` sempre envia `invited` count, C++ depende de ponteiro

C++:
```cpp
if (invitedUsers) { msg.add<uint16_t>(size); for (...) addString; }
else { msg.add<uint16_t>(0x00); }
```

Rust chama com `&[&str]` (slice). Se `invited` for empty slice, escreve `0x00`.
Equivalente (0x00 em ambos). **OK.**

---

## BAIXO 3 — `send_create_private_channel` hardcoda 1 user (owner) + 0 invited

C++ itera `channelUsers->size()` + `invitedUsers->size()`. No momento da criacao
so existe o owner mesmo, entao os valores hardcoded (1,0) sao corretos. Mas se
a API mudar e um private channel for criado com members pre-invited, Rust
envia numero errado. **Listar como wart.**

---

## BAIXO 4 — `send_channel_event` evento id eh u8 em Rust, enum em C++

Rust: `event: u8` generico (0/1/2 = join/leave/invite).
C++: `enumToValue(ChannelEvent_t)`.

Caller Rust precisa saber o mapping. Nao-issue do send helper em si. **OK.**

---

## EQUIVALENTES

### EQ 1 — `send_sale_item_list` (0x7B)

Rust cap 65535 items, u16 por count. C++ tambem (`numeric_limits<uint16_t>::max`).
Nao filtra items com `sellPrice == 0` (C++ filtra), mas o caller Rust em
`game.rs::send_shop_sale_list` **ja filtra antes** e passa so items vendiveis.
**OK.**

### EQ 2 — `send_trade_item_request` / `_real` (0x7D/0x7E)

`send_trade_item_request` (variante legada com `&[u16]`) cap 255 items.
`send_trade_item_request_real` (variante nova com `&[Item]`) tambem cap 255 e
usa `add_item_with_item`. C++ flatten recursivo de container — Rust espera
que o caller faca o flatten. Listagem do flatten esta em
`game.rs::create_trade_request` (nao auditado aqui). **OK se caller flatten
OK.**

### EQ 3 — `send_close_trade` (0x7F)

Opcode solto, sem payload. **Identico.**

### EQ 4 — `send_close_shop` (0x7C)

Opcode solto. **Identico.**

### EQ 5 — `send_modal_window` (0xFA)

Rust serializa 7 campos na mesma ordem do C++. Sem oldProtocol branch no C++
(modal window nao existia antes). **Identico.**

### EQ 6 — `send_text_window` (0x96)

Rust aceita `(window_id, item_id, max_len, text, writer, date)`.
C++ tem duas overloads (com Item* e com itemId+text). Rust essentially covers
overload #2. Overload #1 (book escrito) precisa re-ler DATE/WRITER/TEXT
attributes do Item — feito pelo caller.
Rust adiciona `showTraded = 0x00` no novo protocolo (match C++).
**Identico nos bytes, caller eh responsavel pelo conteudo.**

### EQ 7 — `send_house_window` (0x97)

4 bytes fixos: `0x97 | 0x00 | u32 id | string text`. **Identico.**

---

## Checklist de helpers auditados (14)

| # | Helper Rust | Status |
|:-:|:------------|:------:|
| 1 | `send_shop` (inline em game_loop:2929) | MEDIO 1+2 |
| 2 | `send_sale_item_list` (7B) | EQUIV |
| 3 | `send_close_shop` (7C) | EQUIV |
| 4 | `send_trade_item_request` / `_real` (7D/7E) | EQUIV |
| 5 | `send_close_trade` (7F) | EQUIV |
| 6 | `send_modal_window` (FA) | EQUIV |
| 7 | `send_channel` (AC) | EQUIV |
| 8 | `send_channels_dialog` (AB) | BAIXO 1 |
| 9 | `send_open_private_channel` (AD) | EQUIV |
| 10 | `send_create_private_channel` (B2) | BAIXO 3 |
| 11 | `send_close_private` (B3) | EQUIV |
| 12 | `send_channel_event` (F3) | BAIXO 4 |
| 13 | `send_text_window` (96) | EQUIV |
| 14 | `send_house_window` (97) | EQUIV |
| 15 | `send_item_inspection` (76) | ver batch 4b BAIXO 3 |

**Hireling helpers nao existem no Rust** — delegados ao modulo Lua. Ver
`src/rust/lua/functions/environment.rs::load_modules`. Stores tambem.

## Backlog para sessoes futuras

1. **Shop currency real** do NPC — atualizar `WorldToPlayerMessage::OpenShop` para
   incluir `currency: u16` + `currency_name: String`; serializar empty string
   quando nao customizada.
2. **Shop sub_type guard** — zerar se nao eh splash/fluidContainer.
3. **Hidden shop items** — implementar flag `hidden_sell` + `AddHiddenShopItem`.
4. **Private channel com invited pre-criados** — trocar hardcode `(1, 0)` por
   params reais.
