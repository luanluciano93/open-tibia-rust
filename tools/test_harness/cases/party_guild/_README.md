# party_guild cases

Spec-first social-system cases for the test harness. These files live only in
`tools/test_harness/cases/party_guild/` and intentionally do not edit
`src/**` or `tools/test_harness/src/**`.

## Status table

| File | Scope | Status | Notes |
|------|-------|--------|-------|
| `01_party_invite.yaml` | Party | BLOCKED | Needs second live player connection and runtime target cid. |
| `02_party_join.yaml` | Party | BLOCKED | Needs prior live invite and online leader. |
| `03_party_revoke_invite.yaml` | Party | BLOCKED | Needs outstanding live invite to revoke. |
| `04_party_leave.yaml` | Party | Single-conn | Requires pre-created party membership only. |
| `05_party_pass_leadership.yaml` | Party | BLOCKED | Needs party of 2 with online target member. |
| `06_party_disband.yaml` | Party | Single-conn (limited) | Current Rust parse/game_loop accept 0xA9 but do not dispatch real disband logic yet. |
| `07_party_shared_experience_toggle.yaml` | Party | Single-conn | Requires pre-created party and leader role. |
| `08_party_analyzer_reset.yaml` | Party | Single-conn | Requires existing party and leader role. |
| `09_party_analyzer_price.yaml` | Party | Single-conn | Requires existing party and leader role. |
| `20_guild_info_self.yaml` | Guild | Single-conn | Uses 0xE5 self info request (`character_id: 0`). |
| `21_guild_message_set.yaml` | Guild | Single-conn (limited) | 0x9B currently acks only in Rust. |
| `22_guild_message_edit.yaml` | Guild | Single-conn (limited) | 0x9C currently acks only in Rust. |
| `23_guild_channel_join.yaml` | Guild | Single-conn | Uses runtime guild channel id from current `game.rs` flow. |
| `24_guild_channel_speak.yaml` | Guild | Single-conn | Opens guild channel then speaks in it. |
| `30_channel_invite_player.yaml` | Private channel | BLOCKED | Needs target live connection to observe invite flow. |
| `31_channel_exclude_player.yaml` | Private channel | BLOCKED | Needs invited/joined live target before exclude is meaningful. |
| `32_create_private_channel.yaml` | Private channel | Single-conn | 0xAA create own private channel. |
| `40_trade_request.yaml` | Trade | BLOCKED | Needs second live player and deterministic offered item. |
| `41_trade_accept.yaml` | Trade | BLOCKED | Needs already-open live trade session. |
| `42_trade_look_offer.yaml` | Trade | BLOCKED | Needs already-open live trade session with visible offer item. |
| `43_trade_cancel.yaml` | Trade | BLOCKED | Needs already-open live trade session for both-side close packets. |
| `50_vip_add.yaml` | VIP | Single-conn | Name-based add path. |
| `51_vip_remove.yaml` | VIP | Single-conn | Needs actual VIP guid substituted before recording. |
| `52_vip_edit.yaml` | VIP | Single-conn | Uses exact parse.rs fields: guid/description/icon/notify/groups. |
| `60_mailbox_write_label.yaml` | Mailbox | Single-conn | Needs already-open text window from parcel/letter label. |

## Required setup

- Seed a deterministic test guild before recording guild cases.
- At minimum, `th_walker` and `th_combat` should belong to the same guild.
- For blocked multi-connection cases, both players must be online on the same world at the same time.
- For party single-connection cases (`04`, `06`, `07`, `08`, `09`), prepare the world first so the acting character is already in a party before the harness action runs.
- For mailbox `60_mailbox_write_label.yaml`, open the parcel/letter label first so the server emits `0x96 SERVER_EDIT_TEXT` and provides the runtime `window_text_id`.

## Useful talkactions

The two most useful setup helpers requested by this case pack are not present
in the current repo search results, but they are the right shape for
deterministic recording:

- `/test_add_to_guild <player>, <guild>`: recommended helper to put `th_walker`
  and `th_combat` into the same test guild before recording guild-channel and
  guild-message cases.
- `/test_create_party <leader>, <member>`: recommended helper to create the
  initial party state needed by single-connection party cases before the
  actual packet-under-test is sent.

Existing repo commands that are still useful during setup:

- `/spawn <monster>`
- `/teleport <x> <y> <z>` or `/tp <x> <y> <z>`
- `/pos`
- `/vip ...` (god helper for premium/vip-days administration, separate from
  the client-side VIP friend-list packets covered here)

## Known limitations

- `0xA9 DisbandParty` is now parsed, but current Rust `game_loop.rs` still
  treats it as acknowledge-only and does not call the real party disband path.
- `0x9B GuildMessage` and `0x9C EditGuildMessage` are parser-covered but
  currently ack-only in Rust.
- `0xAA/0xAB/0xAC` private-channel handling is intentionally shallow today:
  create returns a placeholder private channel, invite/exclude only parse a
  `name` string and do not carry `channel_id` in the current parser.
- `chat_system.rs` documents guild channels as `CHANNEL_GUILD_BASE + guild_id`,
  but current `game.rs` request/open-channel flow uses `channel_id = 0x0000`
  for guild chat and `channel_id = 1` for party chat. The YAMLs follow the
  current runtime behavior in `game.rs`.
- `EditVip` has no nickname field in current `parse.rs`; the exact payload is
  `guid + description + icon + notify + groups`.
- Mailbox label writing is `0x89 TextWindow`, not `0xD2`. `0xD2` is currently
  `RequestOutfit`.

## Covered C2S opcodes

- Party: `0x2B`, `0xA3`, `0xA4`, `0xA5`, `0xA6`, `0xA7`, `0xA8`, `0xA9`
- Guild/social: `0x96`, `0x98`, `0x9B`, `0x9C`, `0xE5`
- Private channels: `0xAA`, `0xAB`, `0xAC`
- Trade player-to-player: `0x7D`, `0x7E`, `0x7F`, `0x80`
- VIP friend list: `0xDC`, `0xDD`, `0xDE`
- Mailbox / parcel label text: `0x89`
