//! Action script — a sequence of player actions the bot executes against both servers.
//!
//! Each action serializes to a raw C→S payload (opcode + fields). The runner sends
//! the same bytes to both servers and diffs the responses.

use anyhow::{bail, Result};
use serde::Deserialize;

use crate::network::message::OutputMessage;

/// High-level action the bot can perform. Each variant serializes to one C→S packet.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Wait N milliseconds before next action (no packet sent). Used to let the
    /// world settle (autowalk, decay, etc.).
    Wait { ms: u64 },

    /// Walk one tile in the given direction. Opcodes 0x65-0x68, 0x6A-0x6D.
    Walk { dir: Direction },

    /// Auto-walk along a pre-computed path (0x64). The path is given in
    /// chronological order (first step first); the wire format reverses it
    /// because the client sends directions last-to-first (see
    /// `parse.rs::parseAutoWalk` — it calls `directions.reverse()` on receive).
    AutoWalk { path: Vec<Direction> },

    /// Stop auto-walking (0x69). Sent when the client cancels an in-progress
    /// pathfind — for the test harness, useful to clear the walk queue mid-run.
    StopAutoWalk,

    /// Use an item (0x82). Works on ground items and on virtual positions:
    ///   - inventory slot: `pos=[0xFFFF, slot, 0]` (slot 1..=11)
    ///   - container item: `pos=[0xFFFF, 0x40|cid, slot]`
    /// Used for doors, levers, ladders, opening containers, drinking potions.
    UseItem {
        pos: [u16; 3],
        sprite_id: u16,
        stack_pos: u8,
    },

    /// Use an item on another item (0x83 UseItemEx). Covers rune casting on
    /// items, key-on-door, pouring fluids between containers, cooking, etc.
    /// Both positions accept the same ground/inventory/container virtual
    /// addressing as `UseItem`.
    UseItemEx {
        from_pos: [u16; 3],
        from_sprite: u16,
        from_stack: u8,
        to_pos: [u16; 3],
        to_sprite: u16,
        to_stack: u8,
    },

    /// Use an item targeting a creature (0x84). Health/mana potions targeting
    /// self, runes thrown at creatures, food fed to pets.
    UseWithCreature {
        from_pos: [u16; 3],
        sprite_id: u16,
        from_stack: u8,
        creature_id: u32,
    },

    /// Drag/drop or split a stack (0x78 ThrowItem/MoveObject). `from_pos` and
    /// `to_pos` accept ground, inventory (`[0xFFFF, slot, 0]`) and container
    /// (`[0xFFFF, 0x40|cid, slot]`) virtual positions. `count` controls stack
    /// split — use the full stack size for non-stackables, a partial value to
    /// split a stack, or `0xFF` as a sentinel for "move whole stack".
    MoveItem {
        from_pos: [u16; 3],
        from_sprite: u16,
        from_stack: u8,
        to_pos: [u16; 3],
        count: u8,
    },

    /// Rotate an item in place (0x85). Applies to furniture, parcels, podiums
    /// and any item with a rotate-to transform.
    RotateItem {
        pos: [u16; 3],
        sprite_id: u16,
        stack_pos: u8,
    },

    /// Close an open container by its client-side id (0x87).
    CloseContainer { cid: u8 },

    /// Hotkey-equip an item (0x77). Client sends this when the player presses
    /// the equip hotkey bound to an item. `tier` should be 0 for non-tier
    /// items (the server only reads the conditional byte when the item's
    /// `upgradeClassification > 0`).
    HotkeyEquip { sprite_id: u16, tier: u8 },

    /// Look at a position (0x8C). Harmless, returns a text message.
    LookAt {
        pos: [u16; 3],
        sprite_id: u16,
        stack_pos: u8,
    },

    /// Turn without moving (0x6F-0x72).
    Turn { dir: Direction },

    /// Say something (0x96). The `channel` field is a flexible discriminator
    /// that maps YAML to the correct C++ speak_type:
    ///
    ///   channel: 0 | "local"       → 0x01 TALKTYPE_SAY       (just text)
    ///   channel: "whisper"          → 0x02 TALKTYPE_WHISPER   (just text)
    ///   channel: "yell"             → 0x03 TALKTYPE_YELL      (just text)
    ///   channel: "private", target  → 0x04 TALKTYPE_PRIVATE_TO (receiver + text)
    ///   channel: "npc"              → 0x0A TALKTYPE_NPC_TO    (just text)
    ///   channel: N > 0              → 0x07 TALKTYPE_CHANNEL_Y (channel_id N + text)
    ///   channel: "joined_id"        → same as N above, using the last JoinChannel id
    ///
    /// parse.rs:1125 reads speak_type then conditionally reads receiver (for
    /// 0x04/0x0A) or channel_id (for 0x07/0x08); anything else jumps straight
    /// to text. The old `Say { channel: u16 }` shape was buggy: it always wrote
    /// the u16 before the string, producing 2 stray bytes for plain local say.
    Say {
        #[serde(default)]
        channel: Option<SayChannel>,
        #[serde(default)]
        target: Option<String>,
        text: String,
    },

    /// Request the list of channels the player can join (0x97).
    RequestChannels,

    /// Join / open a channel by id (0x98 + u16).
    JoinChannel { channel_id: u16 },

    /// Leave / close a channel by id (0x99 + u16).
    LeaveChannel { channel_id: u16 },

    /// Inspect a creature via the battle list (0x8D + u32).
    ///
    /// The test harness has no built-in name→creature_id lookup yet, so the
    /// YAML may specify either a concrete `creature_id` (fast path) or a
    /// symbolic `target: <name>`. Symbolic targets currently serialize as 0
    /// and emit a warning — hardcode the id until the harness learns to
    /// track creatures from the login burst.
    LookInBattleList {
        #[serde(default)]
        creature_id: Option<u32>,
        #[serde(default)]
        target: Option<String>,
    },

    /// File a rule violation report (0xF2). Parser layout:
    ///   u8 reason + 3 strings (target, comment, translation) + optional u16 statement_id
    RuleViolation {
        #[serde(default)]
        reason: u8,
        #[serde(default)]
        target: String,
        #[serde(default)]
        comment: String,
        #[serde(default)]
        translation: String,
        #[serde(default)]
        statement_id: Option<u16>,
    },

    /// Attack a creature (0xA1 + u32 creature_id). creature_id 0 cancels.
    Attack { creature_id: u32 },

    /// Follow a creature (0xA2 + u32 creature_id). creature_id 0 cancels.
    Follow { creature_id: u32 },

    /// Change chase/secure modes (0xA0 + 2 u8).
    /// fight_mode: accepted for the old cases, ignored since 15.25.
    /// chase_mode: 0 stand, 1 follow. secure_mode: 0 off, 1 on.
    FightMode {
        #[serde(default)]
        fight_mode: u8,
        chase_mode: u8,
        secure_mode: u8,
    },

    /// Buy item from the currently-open shop window (0x7A).
    /// Layout: item_id u16, count u8, amount u16, ignore_cap u8, in_backpacks u8.
    BuyItem {
        item_id: u16,
        #[serde(default)]
        count: u8,
        #[serde(default = "one_u16")]
        amount: u16,
        #[serde(default)]
        ignore_cap: bool,
        #[serde(default)]
        in_backpacks: bool,
    },

    /// Sell item to the currently-open shop window (0x7B).
    /// Layout: item_id u16, count u8, amount u16, ignore_equipped u8.
    SellItem {
        item_id: u16,
        #[serde(default)]
        count: u8,
        #[serde(default = "one_u16")]
        amount: u16,
        #[serde(default)]
        ignore_equipped: bool,
    },

    /// Close the currently-open shop window (0x7C, no payload).
    CloseShop,

    // ─── Cyclopedia / Bestiary / Bosstiary / Highscores ───────────

    /// Cyclopedia character info (0xE5). Layout: u32 character_id, u8
    /// info_type, and when info_type ∈ {3,4} (RECENTDEATHS, RECENTPVPKILLS)
    /// additional u16 entries_per_page + u16 page.
    ///
    /// WARNING: the current Rust parse.rs has an off-by-one and gates
    /// pagination on {4,5} instead of {3,4}. The YAML side stays faithful
    /// to C++/Cipsoft semantics (3,4) so the test_harness exposes the bug.
    CyclopediaCharacterInfo {
        #[serde(default)]
        character_id: u32,
        info_type: u8,
        #[serde(default)]
        entries_per_page: u16,
        #[serde(default)]
        page: u16,
    },

    /// Bestiary races list request (0xE1, no payload).
    BestiaryRaces,

    /// Bestiary creatures-in-class request (0xE2).
    /// Layout: u8 search (0 or 1) + string race_class (search=0 case only).
    BestiaryCreatures {
        #[serde(default)]
        search: u8,
        #[serde(default)]
        race_class: String,
    },

    /// Bestiary monster data by race id (0xE3 + u16).
    BestiaryMonsterData { race_id: u16 },

    /// Bestiary / Cyclopedia charm rune buy action (0xE4).
    /// Layout: u8 action + optional u8 charm_id (if action != 3) +
    /// optional u16 race_id (if action == 1).
    BestiaryBuyCharm {
        action: u8,
        #[serde(default)]
        charm_id: u8,
        #[serde(default)]
        race_id: u16,
    },

    /// Bosstiary main catalog request (0xAE, no payload).
    BosstiaryRequest,

    /// Bosstiary slots panel request (0xAF, no payload).
    BosstiarySlotsRequest,

    /// Bosstiary slot select (0xB0 + u8 slot + u32 boss_id).
    BosstiarySlotSelect { slot: u8, boss_id: u32 },

    /// Request highscores page (0xB1). Canary parses it as raw bytes;
    /// the wire layout defined in C++ is:
    ///   u8 highscore_type, u8 category, u32 vocation,
    ///   string world, u8 worldType (0), u8 battlEye (0),
    ///   [u16 page only when highscore_type == 0],
    ///   u8 entries_per_page
    RequestHighscores {
        #[serde(default)]
        highscore_type: u8,
        #[serde(default)]
        category: u8,
        #[serde(default = "u32_max")]
        vocation: u32,
        #[serde(default)]
        world: String,
        #[serde(default = "one_u16")]
        page: u16,
        #[serde(default = "twenty_u8")]
        entries_per_page: u8,
    },

    /// Inspect object (0xCD). Layout: u8 inspection_type + variant body.
    ///   type 0 (NormalObject)   → Position (5 bytes)
    ///   type 1 (NpcTrade)        → u16 item_id + u8 count
    ///   type 2 (Cyclopedia)      → u16 item_id + u8 count
    ///   type 3 (Proficiency)     → u16 item_id + u8 count
    InspectObject {
        inspection_type: u8,
        #[serde(default)]
        pos: Option<[u16; 3]>,
        #[serde(default)]
        item_id: u16,
        #[serde(default)]
        count: u8,
    },

    // ─── Progression: Wheel / Forge / Imbuements ──────────────────

    /// Open the Wheel of Destiny window (0x61 + u32 owner_id).
    WheelOpen { owner_id: u32 },

    /// Save wheel point distribution (0x62). Payload is a sequence of
    /// (u8 slot_id, u16 LE points) tuples.
    WheelSavePoints { slots: Vec<WheelSlotPoints> },

    /// Wheel gem action (0xE7). Variable-length raw blob starting with
    /// the action byte and followed by action-specific hex data.
    WheelGem {
        action: u8,
        #[serde(default)]
        data_hex: String,
    },

    /// Forge entry point (0xBF). Covers FUSION=0, TRANSFER=1,
    /// DUSTTOSLIVERS=2, SLIVERSTOCORES=3, INCREASELIMIT=4.
    /// Actions 2..=4 read ONLY the action byte.
    /// Action 0 non-convergent reads 2 extra bytes (use_core, reduce_tier_loss).
    ForgeEnter {
        action_type: u8,
        #[serde(default)]
        convergence: bool,
        #[serde(default)]
        first_item: u16,
        #[serde(default)]
        tier: u8,
        #[serde(default)]
        second_item: u16,
        #[serde(default)]
        use_core: bool,
        #[serde(default)]
        reduce_tier_loss: bool,
    },

    /// Forge browse history (0xC0 + u8 page).
    ForgeBrowseHistory { page: u8 },

    /// Imbuement window (0xB2). Layout: u8 imbuement_type, and when
    /// type == 1 (SELECT_ITEM) additional Position + u16 item_id + u8 stack_pos.
    ImbuementWindow {
        imbuement_type: u8,
        #[serde(default)]
        pos: Option<[u16; 3]>,
        #[serde(default)]
        item_id: u16,
        #[serde(default)]
        stack_pos: u8,
    },

    /// Apply an imbuement to a slot on the cached imbuement item
    /// (0xD5 + u8 slot + u32 imbuement_id). Session 9 removed the bogus
    /// protection_charm byte — current layout is exactly these 5 bytes.
    ApplyImbuement { slot: u8, imbuement_id: u32 },

    /// Clear an imbuement slot on the cached item (0xD6 + u8 slot).
    ClearImbuement { slot: u8 },

    // ─── Houses / Depot / Stash / Market ──────────────────────────

    /// House window write (0x8A). Layout: u8 door_id + u32 window_id + string text.
    /// `window_id` is the runtime id the server handed out via the matching
    /// 0xBE SERVER_OPEN_HOUSE_WINDOW packet — it has to be echoed back verbatim.
    HouseWindowWrite {
        door_id: u8,
        window_id: u32,
        #[serde(default)]
        text: String,
    },

    /// Cyclopedia house auction (0xAD). The parser reads a single u8 `action`
    /// byte followed by opaque bytes consumed by the handler. YAML provides
    /// the trailing bytes as whitespace-tolerant hex in `data`.
    CyclopediaHouseAuction {
        action: u8,
        #[serde(default)]
        data: String,
    },

    /// Stash withdraw / deposit (0x28).
    /// Layout is a u8 action + structured payload depending on action:
    ///   0 STOW_ITEM / 1 STOW_CONTAINER / 2 STOW_STACK → Position + u16 sprite_id + u8 stack_pos
    ///   3 WITHDRAW                                    → u16 item_id + u32 count
    ///
    /// parse.rs:663 drains the trailing bytes blindly so any of these layouts
    /// reaches the handler intact; the semantic shape here matches the C++
    /// client and the datapack Lua handler.
    StashAction {
        action: u8,
        #[serde(default)]
        pos: Option<[u16; 3]>,
        #[serde(default)]
        sprite_id: u16,
        #[serde(default)]
        stack_pos: u8,
        #[serde(default)]
        item_id: u16,
        #[serde(default)]
        count: u32,
    },

    /// Open depot search for an item (0x94 + u16 item_id + optional u8 tier).
    DepotSearchItemRequest {
        item_id: u16,
        #[serde(default)]
        tier: u8,
    },

    /// Close depot search (0x93, no payload).
    CloseDepotSearch,

    /// Retrieve item from depot search (0x29 + u16 item_id +
    /// optional u8 tier + u8 retrieve_type).
    RetrieveDepotSearch {
        item_id: u16,
        #[serde(default)]
        tier: u8,
        retrieve_type: u8,
    },

    /// Leave market (0xF4, no payload).
    MarketLeave,

    /// Browse market (0xF5 + u8 browse_id + optional u16 item_id +
    /// optional u8 tier when browse_id >= 2).
    MarketBrowse {
        browse_id: u8,
        #[serde(default)]
        item_id: u16,
        #[serde(default)]
        tier: u8,
    },

    /// Create market offer (0xF6).
    /// Layout: u8 offer_type + u16 item_id + optional u8 tier +
    ///         u16 amount + u64 price + u8 anonymous.
    MarketCreateOffer {
        offer_type: u8,
        item_id: u16,
        #[serde(default)]
        tier: u8,
        amount: u16,
        price: u64,
        #[serde(default)]
        anonymous: bool,
    },

    /// Cancel market offer (0xF7 + u32 timestamp + u16 counter).
    MarketCancelOffer { timestamp: u32, counter: u16 },

    /// Accept market offer (0xF8 + u32 timestamp + u16 counter + u16 amount).
    MarketAcceptOffer {
        timestamp: u32,
        counter: u16,
        amount: u16,
    },

    // ─── Party / Guild / Trade P2P / VIP ──────────────────────────

    /// Party: invite a creature (0xA3 + u32).
    PartyInvite { creature_id: u32 },

    /// Party: join an existing party (0xA4 + u32).
    PartyJoin { creature_id: u32 },

    /// Party: revoke an invite you sent (0xA5 + u32).
    PartyRevoke { creature_id: u32 },

    /// Party: pass leadership to another member (0xA6 + u32).
    PartyPassLeadership { creature_id: u32 },

    /// Party: leave current party (0xA7, no payload).
    PartyLeave,

    /// Party: toggle shared experience (0xA8 + u8).
    PartyShareExperience { enable: bool },

    /// Party: disband (0xA9, no payload).
    DisbandParty,

    /// Party analyzer action (0x2B + u8 action + optional list of
    /// (u16 item_id, u64 price) when action == 0x02 PRICEVALUE).
    PartyAnalyzerAction {
        action: u8,
        #[serde(default)]
        prices: Vec<PartyAnalyzerPrice>,
    },

    /// Guild: set MOTD (0x9B + string).
    GuildMessage { text: String },

    /// Guild: edit MOTD (0x9C + string).
    EditGuildMessage { text: String },

    /// Player-to-player trade request (0x7D + Position + u16 sprite_id +
    /// u8 stack_pos + u32 target_creature_id).
    ///
    /// The wire field is called `player_id` in parse.rs but the YAML side
    /// uses `target_creature_id` to match the test harness convention for
    /// any creature reference.
    TradeRequest {
        pos: [u16; 3],
        sprite_id: u16,
        stack_pos: u8,
        target_creature_id: u32,
    },

    /// Inspect an item in an open trade window (0x7E + u8 counter_offer + u8 index).
    TradeLook { counter_offer: bool, index: u8 },

    /// Accept an open trade (0x7F, no payload).
    TradeAccept,

    /// Cancel an open trade (0x80, no payload).
    TradeCancel,

    /// VIP: add by name (0xDC + string).
    AddVip { name: String },

    /// VIP: remove by player GUID (0xDD + u32).
    RemoveVip { player_id: u32 },

    /// VIP: edit VIP entry (0xDE + u32 guid + string description +
    /// u32 icon + u8 notify + u8 groups_count + N×u8 group_id).
    EditVip {
        guid: u32,
        #[serde(default)]
        description: String,
        #[serde(default)]
        icon: u32,
        #[serde(default)]
        notify: bool,
        #[serde(default)]
        groups: Vec<u8>,
    },

    /// Create a private channel (0xAA, no payload).
    CreatePrivateChannel,

    /// Invite a player to the current private channel (0xAB + string).
    ChannelInvite { name: String },

    /// Exclude a player from the current private channel (0xAC + string).
    ChannelExclude { name: String },

    /// Write text window / mailbox label (0x89 + u32 window_text_id + string).
    TextWindowWrite {
        window_text_id: u32,
        #[serde(default)]
        new_text: String,
    },

    // ─── Death / PvP / Blessings / Reward Chest ───────────────────

    /// Request resource balance (0xED + optional u8 resource_type).
    /// The prompt mentioned 0xDD — the real opcode is 0xED per parse.rs:1667.
    RequestResourceBalance {
        #[serde(default)]
        resource_type: u8,
    },

    /// Open the Daily Reward wall (0xD8, no payload).
    OpenRewardWall,

    /// Read the daily reward history (0xD9, no payload).
    DailyRewardHistory,

    /// Collect the current daily reward (0xDA).
    /// Layout: u8 reward_type + u8 count + N×(u16 item_id, u8 amount).
    ///
    /// `reward_type` is called `bonus_shrine` in parse.rs / the Rust handler
    /// but the Cipsoft client always sends 0 (shrine) or 1 (panel) here, so
    /// the YAML side keeps the semantic name.
    ///
    /// `slot_id` is a harness-only field validated against `items.len()` —
    /// it is NOT written to the wire (parse.rs expects `count = items.len()`).
    CollectDailyReward {
        #[serde(default)]
        reward_type: u8,
        #[serde(default)]
        slot_id: Option<u8>,
        #[serde(default)]
        items: Vec<DailyRewardItem>,
    },

    /// Quick loot an item / corpse (0x8F).
    /// Layout: u8 variant + Position. For variant ∈ {0,1} also u16 sprite_id + u8 stack_pos.
    /// Variant 2 is "loot nearby players" (corpse-wide, no item specifics).
    QuickLoot {
        variant: u8,
        pos: [u16; 3],
        #[serde(default)]
        sprite_id: u16,
        #[serde(default)]
        stack_pos: u8,
    },

    /// Collect items from an open reward chest (0xFF + Position + u16 item_id + u8 stack_pos).
    RewardChestCollect {
        pos: [u16; 3],
        item_id: u16,
        #[serde(default)]
        stack_pos: u8,
    },

    /// Join aggression against a creature (0x8E). Canary currently parses
    /// this with NO payload — the TibiaTrace sniffer suggests a u32 creature_id
    /// follows, but parse.rs trusts the Canary layout. If the divergence is
    /// observed at runtime, change this variant to carry `creature_id: u32`.
    JoinAggression,

    // ─── Prey / Task Hunting / Charms ─────────────────────────────

    /// Prey slot action (0xEB). parse.rs:1660 drains the trailing bytes, so
    /// this variant emits an action-specific payload matching the C++
    /// `IOPrey::parsePreyAction` branches:
    ///   action 0 ListReroll            → no extra bytes
    ///   action 1 BonusReroll           → no extra bytes
    ///   action 2 MonsterSelection      → u8 index
    ///   action 3 ListAll_Cards         → no extra bytes
    ///   action 4 ListAll_Selection     → u16 race_id
    ///   action 5 Option                → u8 option
    PreyAction {
        slot: u8,
        action: u8,
        #[serde(default)]
        index: u8,
        #[serde(default)]
        option: u8,
        #[serde(default)]
        race_id: u16,
    },

    // ─── Store / GameStore / Hireling / Transfer Currency ─────────
    //
    // These opcodes (0xFA-0xFE) are NOT implemented in parse.rs today. The
    // Rust server will drop the connection on receipt. YAMLs that use them
    // are marked BLOCKED in the store_hireling batch and exist as spec-first
    // placeholders. The variants are added here so the YAMLs still parse
    // cleanly — replay will report ERROR until the handlers ship.

    /// Open Store panel (0xFA + u8 service_type).
    OpenStore {
        #[serde(default)]
        service_type: u8,
    },

    /// Browse a store category (0xFB + variable payload).
    /// We accept the trailing bytes as hex to avoid locking in a shape.
    StoreBrowseCategory {
        #[serde(default)]
        data_hex: String,
    },

    /// Purchase a store offer (0xFC + variable payload).
    StorePurchase {
        #[serde(default)]
        data_hex: String,
    },

    /// Request currency transfer through store (0xFD + string + u32).
    StoreRequestTransfer {
        #[serde(default)]
        recipient: String,
        #[serde(default)]
        amount: u32,
    },

    /// Store transaction history (0xFE + u8 entries_per_page).
    StoreHistory {
        #[serde(default = "twenty_u8")]
        entries_per_page: u8,
    },

    /// Request offer description (0xE8 + u32 offer_id). parse.rs:1654 OK.
    OfferDescription { offer_id: u32 },

    /// Store event action (0xE9 + u8 event_type + u32 offer_id).
    /// parse.rs:1897 drains — this variant emits the structured shape.
    StoreEvent {
        #[serde(default)]
        event_type: u8,
        #[serde(default)]
        offer_id: u32,
    },

    /// Set a hireling name (0xEC + u32 hireling_id + string). parse.rs:1909 drains.
    SetHirelingName {
        #[serde(default)]
        hireling_id: u32,
        name: String,
    },

    /// Transfer currency to another player (0xEF + string + u32).
    /// parse.rs:1915 drains. Named to avoid colliding with MarketCreateOffer.
    TransferCurrencyNamed {
        receiver: String,
        amount: u32,
    },

    // ─── UI Modals / Text Windows / Wrap Item / Browse Field ──────

    /// Answer a modal window (0xF9 + u32 window_id + u8 button + u8 choice).
    ModalWindowAnswer {
        window_id: u32,
        #[serde(default)]
        button: u8,
        #[serde(default)]
        choice: u8,
    },

    /// Wrap/unwrap an item on the ground or in a container (0x8B +
    /// Position + u16 sprite_id + u8 stack_pos).
    WrapItem {
        pos: [u16; 3],
        sprite_id: u16,
        #[serde(default)]
        stack_pos: u8,
    },

    /// Browse a tile / field (0xCB + Position). Right-click "Browse Field".
    BrowseField { pos: [u16; 3] },

    // ─── Cosmetics: Outfit / Mount / Podium / Show-off socket ─────

    /// Request the outfit window (0xD2, no payload).
    RequestOutfit,

    /// Set outfit (0xD3). The wire format has 3 variants keyed off
    /// `outfit_type` that read very different fields — modelling all of
    /// them as structured enums would blow up the YAML surface. Instead the
    /// YAML provides the full post-opcode payload as hex and the test
    /// harness emits it verbatim. Saner callers can still use the Rust
    /// helpers to build the hex.
    SetOutfit {
        #[serde(default)]
        outfit_type: u8,
        #[serde(default)]
        payload_hex: String,
    },

    /// Toggle mount (0xD4 + u8 mounted).
    ToggleMount { mounted: bool },

    /// Set monster / boss podium display (0x9F). Layout per parse.rs:
    ///   Position + u16 sprite_id + u8 stack_pos + u16 race_id +
    ///   u8 direction + u8 podium_visible + u8 monster_visible
    /// The YAML exposes `is_visible` and the serializer writes both bytes
    /// with the same value so podium and monster share the flag.
    SetMonsterPodium {
        pos: [u16; 3],
        sprite_id: u16,
        #[serde(default)]
        stack_pos: u8,
        race_id: u16,
        #[serde(default)]
        direction: u8,
        #[serde(default)]
        is_visible: bool,
    },

    /// Configure show-off socket (0x86 + Position + u16 sprite_id + u8 stack_pos).
    /// Server-side is ack-only today — acts as a no-op sink.
    ConfigureShowOffSocket {
        pos: [u16; 3],
        sprite_id: u16,
        #[serde(default)]
        stack_pos: u8,
    },

    // ─── Connection / Telemetry / Misc ack-only opcodes ───────────

    /// Connection ping-back from client (0x1C, no payload).
    ConnectionPingBack,

    /// Performance metrics telemetry (0x1F + raw bytes).
    PerformanceMetrics {
        #[serde(default)]
        data_hex: String,
    },

    /// Purchase sorting toggle (0x10 + u8 enabled).
    PurchaseSorting { enabled: bool },

    /// Client verification identifier (0x44 + string).
    ClientVerification { identifier: String },

    /// Clean logout (0x14, no payload).
    Logout,

    /// Cyclopedia map action (0xDB + u8 action + raw bytes).
    CyclopediaMapAction {
        action: u8,
        #[serde(default)]
        data_hex: String,
    },

    /// Mark game news as read (0xE0, no payload).
    MarkGameNewsAsRead,

    /// Socials (0x81 + u8 action + raw bytes).
    FriendSystem {
        data_hex: String,
    },

    /// Feature event (0xEA + raw bytes).
    FeatureEvent {
        #[serde(default)]
        data_hex: String,
    },

    /// Get object info (0xF3 + u8 count + raw bytes per object).
    GetObjectInfo {
        count: u8,
        #[serde(default)]
        data_hex: String,
    },

    /// Subscribe to updates (0xC6 + raw bytes).
    SubscribeToUpdates {
        #[serde(default)]
        data_hex: String,
    },

    /// Tournament information request (0xC4 + raw bytes).
    TournamentInformation {
        #[serde(default)]
        data_hex: String,
    },

    /// Claim tournament reward (0xC3, no payload).
    ClaimTournamentReward,

    /// Inspect another player (0xCE + u8 inspection_type +
    /// optional u32 creature_id + raw bytes).
    /// Types 6 and 7 skip the creature_id field.
    InspectPlayer {
        inspection_type: u8,
        #[serde(default)]
        creature_id: u32,
        #[serde(default)]
        data_hex: String,
    },

    /// Ping (0x1D). Keep-alive — no-op response.
    Ping,

    // ─── Quest Log ───────────────────────────────────────────────

    /// Request quest log (0xF0, no payload). Returns the list of tracked
    /// quests for the character.
    QuestLog,

    /// Request details of a specific quest line (0xF1 + u16 quest_id).
    QuestLine { quest_id: u16 },
}

/// One entry in a CollectDailyReward payload. YAML may spell the count
/// field as either `count` or `amount` — both decode to the same wire byte.
#[derive(Debug, Clone, Deserialize)]
pub struct DailyRewardItem {
    pub item_id: u16,
    #[serde(alias = "count")]
    pub amount: u8,
}

fn one_u16() -> u16 { 1 }
fn twenty_u8() -> u8 { 20 }
fn u32_max() -> u32 { 0xFFFF_FFFF }

/// YAML-friendly discriminator for the Say action's channel field.
/// Accepts either a string keyword or a numeric channel id.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum SayChannel {
    Name(String),
    Id(u16),
}

/// One entry in a WheelSavePoints slot distribution.
#[derive(Debug, Clone, Deserialize)]
pub struct WheelSlotPoints {
    pub slot: u8,
    pub points: u16,
}

/// One (item_id, price) pair used in PartyAnalyzerAction with action=PRICEVALUE.
#[derive(Debug, Clone, Deserialize)]
pub struct PartyAnalyzerPrice {
    pub item_id: u16,
    pub price: u64,
}

/// Decode a whitespace-tolerant hex string into raw bytes. Used by the
/// opaque-payload actions (StashAction, WheelGem, CyclopediaHouseAuction)
/// where the C2S wire contains action-specific variable data that isn't
/// worth modeling per-action.
fn decode_hex(s: &str) -> Result<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() % 2 != 0 {
        bail!("hex string must have an even number of digits: {:?}", s);
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        out.push(
            u8::from_str_radix(&clean[i..i + 2], 16)
                .map_err(|e| anyhow::anyhow!("invalid hex byte {:?}: {}", &clean[i..i + 2], e))?,
        );
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    North,
    East,
    South,
    West,
    NorthEast,
    SouthEast,
    SouthWest,
    NorthWest,
}

impl Action {
    /// Human-readable one-line description for diff reports.
    pub fn describe(&self) -> String {
        match self {
            Action::Wait { ms } => format!("Wait({} ms)", ms),
            Action::Walk { dir } => format!("Walk({:?})", dir),
            Action::AutoWalk { path } => format!("AutoWalk({} steps)", path.len()),
            Action::StopAutoWalk => "StopAutoWalk".to_string(),
            Action::UseItem { pos, sprite_id, stack_pos } => format!(
                "UseItem(pos=[{},{},{}], sprite={}, stack={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos
            ),
            Action::UseItemEx {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                to_sprite,
                to_stack,
            } => format!(
                "UseItemEx(from=[{},{},{}] sprite={} stack={} → to=[{},{},{}] sprite={} stack={})",
                from_pos[0], from_pos[1], from_pos[2], from_sprite, from_stack,
                to_pos[0], to_pos[1], to_pos[2], to_sprite, to_stack
            ),
            Action::UseWithCreature {
                from_pos,
                sprite_id,
                from_stack,
                creature_id,
            } => format!(
                "UseWithCreature(from=[{},{},{}] sprite={} stack={} → cid={})",
                from_pos[0], from_pos[1], from_pos[2], sprite_id, from_stack, creature_id
            ),
            Action::MoveItem {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                count,
            } => format!(
                "MoveItem(from=[{},{},{}] sprite={} stack={} → to=[{},{},{}] count={})",
                from_pos[0], from_pos[1], from_pos[2], from_sprite, from_stack,
                to_pos[0], to_pos[1], to_pos[2], count
            ),
            Action::RotateItem { pos, sprite_id, stack_pos } => format!(
                "RotateItem(pos=[{},{},{}], sprite={}, stack={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos
            ),
            Action::CloseContainer { cid } => format!("CloseContainer(cid={})", cid),
            Action::HotkeyEquip { sprite_id, tier } => {
                format!("HotkeyEquip(sprite={}, tier={})", sprite_id, tier)
            }
            Action::LookAt { pos, sprite_id, stack_pos } => format!(
                "LookAt(pos=[{},{},{}], sprite={}, stack={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos
            ),
            Action::Turn { dir } => format!("Turn({:?})", dir),
            Action::Say { channel, target, text } => {
                let ch = match channel {
                    Some(SayChannel::Name(n)) => n.clone(),
                    Some(SayChannel::Id(n)) => n.to_string(),
                    None => "local".to_string(),
                };
                let tgt = target.as_deref().map(|t| format!(" → {}", t)).unwrap_or_default();
                format!("Say(ch={}{}, {:?})", ch, tgt, text)
            }
            Action::RequestChannels => "RequestChannels".to_string(),
            Action::JoinChannel { channel_id } => format!("JoinChannel({})", channel_id),
            Action::LeaveChannel { channel_id } => format!("LeaveChannel({})", channel_id),
            Action::LookInBattleList { creature_id, target } => match (creature_id, target) {
                (Some(cid), _) => format!("LookInBattleList(cid={})", cid),
                (None, Some(t)) => format!("LookInBattleList(target={:?})", t),
                (None, None) => "LookInBattleList(unresolved)".to_string(),
            },
            Action::RuleViolation { reason, target, comment, .. } => {
                format!("RuleViolation(reason={}, target={:?}, comment={:?})", reason, target, comment)
            }
            Action::Attack { creature_id } => format!("Attack(cid={})", creature_id),
            Action::Follow { creature_id } => format!("Follow(cid={})", creature_id),
            Action::FightMode { fight_mode, chase_mode, secure_mode } => {
                format!("FightMode(fight={}, chase={}, secure={})", fight_mode, chase_mode, secure_mode)
            }
            Action::BuyItem { item_id, count, amount, ignore_cap, in_backpacks } => format!(
                "BuyItem(item={}, count={}, amount={}, ignore_cap={}, in_bp={})",
                item_id, count, amount, ignore_cap, in_backpacks
            ),
            Action::SellItem { item_id, count, amount, ignore_equipped } => format!(
                "SellItem(item={}, count={}, amount={}, ignore_equipped={})",
                item_id, count, amount, ignore_equipped
            ),
            Action::CloseShop => "CloseShop".to_string(),

            // ── Cyclopedia / Bestiary / Bosstiary / Highscores ────
            Action::CyclopediaCharacterInfo { character_id, info_type, entries_per_page, page } => {
                format!(
                    "CyclopediaCharacterInfo(char={}, type={}, epp={}, page={})",
                    character_id, info_type, entries_per_page, page
                )
            }
            Action::BestiaryRaces => "BestiaryRaces".to_string(),
            Action::BestiaryCreatures { search, race_class } => {
                format!("BestiaryCreatures(search={}, class={:?})", search, race_class)
            }
            Action::BestiaryMonsterData { race_id } => {
                format!("BestiaryMonsterData(race_id={})", race_id)
            }
            Action::BestiaryBuyCharm { action, charm_id, race_id } => {
                format!("BestiaryBuyCharm(action={}, charm={}, race={})", action, charm_id, race_id)
            }
            Action::BosstiaryRequest => "BosstiaryRequest".to_string(),
            Action::BosstiarySlotsRequest => "BosstiarySlotsRequest".to_string(),
            Action::BosstiarySlotSelect { slot, boss_id } => {
                format!("BosstiarySlotSelect(slot={}, boss={})", slot, boss_id)
            }
            Action::RequestHighscores {
                highscore_type, category, vocation, world, page, entries_per_page,
            } => format!(
                "RequestHighscores(type={}, cat={}, voc={}, world={:?}, page={}, epp={})",
                highscore_type, category, vocation, world, page, entries_per_page
            ),
            Action::InspectObject { inspection_type, pos, item_id, count } => format!(
                "InspectObject(type={}, pos={:?}, item={}, count={})",
                inspection_type, pos, item_id, count
            ),

            // ── Progression ───────────────────────────────────────
            Action::WheelOpen { owner_id } => format!("WheelOpen(owner={})", owner_id),
            Action::WheelSavePoints { slots } => format!("WheelSavePoints({} slots)", slots.len()),
            Action::WheelGem { action, data_hex } => {
                format!("WheelGem(action={}, data={} bytes)", action, data_hex.len() / 2)
            }
            Action::ForgeEnter {
                action_type, convergence, first_item, tier, second_item,
                use_core, reduce_tier_loss,
            } => format!(
                "ForgeEnter(type={}, conv={}, first={}@T{}, second={}, core={}, reduceLoss={})",
                action_type, convergence, first_item, tier, second_item, use_core, reduce_tier_loss
            ),
            Action::ForgeBrowseHistory { page } => format!("ForgeBrowseHistory(page={})", page),
            Action::ImbuementWindow { imbuement_type, pos, item_id, stack_pos } => format!(
                "ImbuementWindow(type={}, pos={:?}, item={}, stack={})",
                imbuement_type, pos, item_id, stack_pos
            ),
            Action::ApplyImbuement { slot, imbuement_id } => {
                format!("ApplyImbuement(slot={}, id={})", slot, imbuement_id)
            }
            Action::ClearImbuement { slot } => format!("ClearImbuement(slot={})", slot),

            // ── Houses / Depot / Stash / Market ───────────────────
            Action::HouseWindowWrite { door_id, window_id, text } => {
                format!("HouseWindowWrite(door={}, window={}, text={:?})", door_id, window_id, text)
            }
            Action::CyclopediaHouseAuction { action, data } => {
                format!("CyclopediaHouseAuction(action={}, data={} hex)", action, data.len())
            }
            Action::StashAction { action, item_id, count, sprite_id, .. } => {
                format!(
                    "StashAction(action={}, item={}, count={}, sprite={})",
                    action, item_id, count, sprite_id
                )
            }
            Action::DepotSearchItemRequest { item_id, tier } => {
                format!("DepotSearchItemRequest(item={}, tier={})", item_id, tier)
            }
            Action::CloseDepotSearch => "CloseDepotSearch".to_string(),
            Action::RetrieveDepotSearch { item_id, tier, retrieve_type } => format!(
                "RetrieveDepotSearch(item={}, tier={}, retrieve_type={})",
                item_id, tier, retrieve_type
            ),
            Action::MarketLeave => "MarketLeave".to_string(),
            Action::MarketBrowse { browse_id, item_id, tier } => {
                format!("MarketBrowse(browse={}, item={}, tier={})", browse_id, item_id, tier)
            }
            Action::MarketCreateOffer {
                offer_type, item_id, tier, amount, price, anonymous,
            } => format!(
                "MarketCreateOffer(type={}, item={}, tier={}, amount={}, price={}, anon={})",
                offer_type, item_id, tier, amount, price, anonymous
            ),
            Action::MarketCancelOffer { timestamp, counter } => {
                format!("MarketCancelOffer(ts={}, counter={})", timestamp, counter)
            }
            Action::MarketAcceptOffer { timestamp, counter, amount } => format!(
                "MarketAcceptOffer(ts={}, counter={}, amount={})",
                timestamp, counter, amount
            ),

            // ── Party / Guild / Trade P2P / VIP ───────────────────
            Action::PartyInvite { creature_id } => format!("PartyInvite(cid={})", creature_id),
            Action::PartyJoin { creature_id } => format!("PartyJoin(cid={})", creature_id),
            Action::PartyRevoke { creature_id } => format!("PartyRevoke(cid={})", creature_id),
            Action::PartyPassLeadership { creature_id } => {
                format!("PartyPassLeadership(cid={})", creature_id)
            }
            Action::PartyLeave => "PartyLeave".to_string(),
            Action::PartyShareExperience { enable } => {
                format!("PartyShareExperience(enable={})", enable)
            }
            Action::DisbandParty => "DisbandParty".to_string(),
            Action::PartyAnalyzerAction { action, prices } => {
                format!("PartyAnalyzerAction(action={}, prices={})", action, prices.len())
            }
            Action::GuildMessage { text } => format!("GuildMessage({:?})", text),
            Action::EditGuildMessage { text } => format!("EditGuildMessage({:?})", text),
            Action::TradeRequest { pos, sprite_id, stack_pos, target_creature_id } => format!(
                "TradeRequest(pos=[{},{},{}], sprite={}, stack={}, target={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos, target_creature_id
            ),
            Action::TradeLook { counter_offer, index } => {
                format!("TradeLook(counter={}, index={})", counter_offer, index)
            }
            Action::TradeAccept => "TradeAccept".to_string(),
            Action::TradeCancel => "TradeCancel".to_string(),
            Action::AddVip { name } => format!("AddVip({:?})", name),
            Action::RemoveVip { player_id } => format!("RemoveVip(id={})", player_id),
            Action::EditVip { guid, description, icon, notify, groups } => format!(
                "EditVip(guid={}, desc={:?}, icon={}, notify={}, groups={:?})",
                guid, description, icon, notify, groups
            ),
            Action::CreatePrivateChannel => "CreatePrivateChannel".to_string(),
            Action::ChannelInvite { name } => format!("ChannelInvite({:?})", name),
            Action::ChannelExclude { name } => format!("ChannelExclude({:?})", name),
            Action::TextWindowWrite { window_text_id, new_text } => {
                format!("TextWindowWrite(id={}, text={:?})", window_text_id, new_text)
            }

            // ── Death / PvP / Blessings / Reward Chest ────────────
            Action::RequestResourceBalance { resource_type } => {
                format!("RequestResourceBalance(type={})", resource_type)
            }
            Action::OpenRewardWall => "OpenRewardWall".to_string(),
            Action::DailyRewardHistory => "DailyRewardHistory".to_string(),
            Action::CollectDailyReward { reward_type, items, .. } => {
                format!("CollectDailyReward(type={}, items={})", reward_type, items.len())
            }
            Action::QuickLoot { variant, pos, sprite_id, stack_pos } => format!(
                "QuickLoot(variant={}, pos=[{},{},{}], sprite={}, stack={})",
                variant, pos[0], pos[1], pos[2], sprite_id, stack_pos
            ),
            Action::RewardChestCollect { pos, item_id, stack_pos } => format!(
                "RewardChestCollect(pos=[{},{},{}], item={}, stack={})",
                pos[0], pos[1], pos[2], item_id, stack_pos
            ),
            Action::JoinAggression => "JoinAggression".to_string(),

            // ── Prey / Task Hunting / Charms ──────────────────────
            Action::PreyAction { slot, action, index, option, race_id } => format!(
                "PreyAction(slot={}, action={}, index={}, option={}, race={})",
                slot, action, index, option, race_id
            ),

            // ── Store / Hireling ──────────────────────────────────
            Action::OpenStore { service_type } => format!("OpenStore(service={})", service_type),
            Action::StoreBrowseCategory { data_hex } => {
                format!("StoreBrowseCategory({} hex)", data_hex.len())
            }
            Action::StorePurchase { data_hex } => {
                format!("StorePurchase({} hex)", data_hex.len())
            }
            Action::StoreRequestTransfer { recipient, amount } => {
                format!("StoreRequestTransfer(to={:?}, amount={})", recipient, amount)
            }
            Action::StoreHistory { entries_per_page } => {
                format!("StoreHistory(epp={})", entries_per_page)
            }
            Action::OfferDescription { offer_id } => {
                format!("OfferDescription(offer={})", offer_id)
            }
            Action::StoreEvent { event_type, offer_id } => {
                format!("StoreEvent(type={}, offer={})", event_type, offer_id)
            }
            Action::SetHirelingName { hireling_id, name } => {
                format!("SetHirelingName(id={}, name={:?})", hireling_id, name)
            }
            Action::TransferCurrencyNamed { receiver, amount } => {
                format!("TransferCurrencyNamed(to={:?}, amount={})", receiver, amount)
            }

            // ── UI Modals / Text Windows / Wrap / Browse ──────────
            Action::ModalWindowAnswer { window_id, button, choice } => format!(
                "ModalWindowAnswer(win={}, button={}, choice={})",
                window_id, button, choice
            ),
            Action::WrapItem { pos, sprite_id, stack_pos } => format!(
                "WrapItem(pos=[{},{},{}], sprite={}, stack={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos
            ),
            Action::BrowseField { pos } => {
                format!("BrowseField(pos=[{},{},{}])", pos[0], pos[1], pos[2])
            }

            // ── Cosmetics: outfit / mount / podium ────────────────
            Action::RequestOutfit => "RequestOutfit".to_string(),
            Action::SetOutfit { outfit_type, payload_hex } => {
                format!("SetOutfit(type={}, payload={} hex)", outfit_type, payload_hex.len())
            }
            Action::ToggleMount { mounted } => format!("ToggleMount({})", mounted),
            Action::SetMonsterPodium {
                pos, sprite_id, stack_pos, race_id, direction, is_visible,
            } => format!(
                "SetMonsterPodium(pos=[{},{},{}], sprite={}, stack={}, race={}, dir={}, visible={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos, race_id, direction, is_visible
            ),
            Action::ConfigureShowOffSocket { pos, sprite_id, stack_pos } => format!(
                "ConfigureShowOffSocket(pos=[{},{},{}], sprite={}, stack={})",
                pos[0], pos[1], pos[2], sprite_id, stack_pos
            ),

            // ── Connection / Telemetry / Misc ──────────────────────
            Action::ConnectionPingBack => "ConnectionPingBack".to_string(),
            Action::PerformanceMetrics { data_hex } => {
                format!("PerformanceMetrics({} hex)", data_hex.len())
            }
            Action::PurchaseSorting { enabled } => format!("PurchaseSorting({})", enabled),
            Action::ClientVerification { identifier } => {
                format!("ClientVerification({:?})", identifier)
            }
            Action::Logout => "Logout".to_string(),
            Action::CyclopediaMapAction { action, data_hex } => {
                format!("CyclopediaMapAction(action={}, {} hex)", action, data_hex.len())
            }
            Action::MarkGameNewsAsRead => "MarkGameNewsAsRead".to_string(),
            Action::FriendSystem { data_hex } => {
                format!("FriendSystem({} hex)", data_hex.len())
            }
            Action::FeatureEvent { data_hex } => {
                format!("FeatureEvent({} hex)", data_hex.len())
            }
            Action::GetObjectInfo { count, data_hex } => {
                format!("GetObjectInfo(count={}, {} hex)", count, data_hex.len())
            }
            Action::SubscribeToUpdates { data_hex } => {
                format!("SubscribeToUpdates({} hex)", data_hex.len())
            }
            Action::TournamentInformation { data_hex } => {
                format!("TournamentInformation({} hex)", data_hex.len())
            }
            Action::ClaimTournamentReward => "ClaimTournamentReward".to_string(),
            Action::InspectPlayer { inspection_type, creature_id, data_hex } => format!(
                "InspectPlayer(type={}, cid={}, {} hex)",
                inspection_type, creature_id, data_hex.len()
            ),

            Action::Ping => "Ping".to_string(),

            // ── Quest Log ────────────────────────────────────────
            Action::QuestLog => "QuestLog".to_string(),
            Action::QuestLine { quest_id } => format!("QuestLine(quest={})", quest_id),
        }
    }

    /// Serialize this action into the C→S payload bytes (opcode + fields).
    /// Returns `None` for actions that don't send a packet (e.g. Wait).
    pub fn to_payload(&self) -> Result<Option<Vec<u8>>> {
        let mut msg = OutputMessage::new();
        match self {
            Action::Wait { .. } => return Ok(None),
            Action::Walk { dir } => {
                let op = match dir {
                    Direction::North => 0x65,
                    Direction::East => 0x66,
                    Direction::South => 0x67,
                    Direction::West => 0x68,
                    Direction::NorthEast => 0x6A,
                    Direction::SouthEast => 0x6B,
                    Direction::SouthWest => 0x6C,
                    Direction::NorthWest => 0x6D,
                };
                msg.add_u8(op);
            }
            Action::AutoWalk { path } => {
                if path.len() > 255 {
                    bail!("AutoWalk path exceeds 255 steps (server MAX_PATH_SIZE ~ 128)");
                }
                msg.add_u8(0x64);
                msg.add_u8(path.len() as u8);
                // Client sends directions in reverse chronological order.
                // parse.rs reverses them back before dispatching to the world.
                // The raw direction bytes (1..=8) match
                // `game.rs::PlayerToWorldMessage::AutoWalk` lookup table:
                //   1=East, 2=NorthEast, 3=North, 4=NorthWest,
                //   5=West, 6=SouthWest, 7=South, 8=SouthEast
                for dir in path.iter().rev() {
                    let raw: u8 = match dir {
                        Direction::East => 1,
                        Direction::NorthEast => 2,
                        Direction::North => 3,
                        Direction::NorthWest => 4,
                        Direction::West => 5,
                        Direction::SouthWest => 6,
                        Direction::South => 7,
                        Direction::SouthEast => 8,
                    };
                    msg.add_u8(raw);
                }
            }
            Action::StopAutoWalk => {
                msg.add_u8(0x69);
            }
            Action::UseItem { pos, sprite_id, stack_pos } => {
                msg.add_u8(0x82);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
                msg.add_u8(0xFF); // index (hotkey/ui slot, 0xFF for ground click)
            }
            Action::UseItemEx {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                to_sprite,
                to_stack,
            } => {
                msg.add_u8(0x83);
                msg.add_u16(from_pos[0]);
                msg.add_u16(from_pos[1]);
                msg.add_u8(from_pos[2] as u8);
                msg.add_u16(*from_sprite);
                msg.add_u8(*from_stack);
                msg.add_u16(to_pos[0]);
                msg.add_u16(to_pos[1]);
                msg.add_u8(to_pos[2] as u8);
                msg.add_u16(*to_sprite);
                msg.add_u8(*to_stack);
            }
            Action::UseWithCreature {
                from_pos,
                sprite_id,
                from_stack,
                creature_id,
            } => {
                msg.add_u8(0x84);
                msg.add_u16(from_pos[0]);
                msg.add_u16(from_pos[1]);
                msg.add_u8(from_pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*from_stack);
                msg.add_u32(*creature_id);
            }
            Action::MoveItem {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                count,
            } => {
                // 0x78 ThrowItem/MoveObject:
                // [Position:5][sprite:2][from_stack:1][Position:5][count:1]
                msg.add_u8(0x78);
                msg.add_u16(from_pos[0]);
                msg.add_u16(from_pos[1]);
                msg.add_u8(from_pos[2] as u8);
                msg.add_u16(*from_sprite);
                msg.add_u8(*from_stack);
                msg.add_u16(to_pos[0]);
                msg.add_u16(to_pos[1]);
                msg.add_u8(to_pos[2] as u8);
                msg.add_u8(*count);
            }
            Action::RotateItem { pos, sprite_id, stack_pos } => {
                msg.add_u8(0x85);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
            }
            Action::CloseContainer { cid } => {
                msg.add_u8(0x87);
                msg.add_u8(*cid);
            }
            Action::HotkeyEquip { sprite_id, tier } => {
                // 0x77 HotkeyEquip: [sprite:2][tier:1]
                // The server only reads `tier` when upgradeClassification>0,
                // but sending it unconditionally is safe — parse.rs guards the
                // read with `remaining() >= 1`.
                msg.add_u8(0x77);
                msg.add_u16(*sprite_id);
                msg.add_u8(*tier);
            }
            Action::LookAt { pos, sprite_id, stack_pos } => {
                msg.add_u8(0x8C);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
            }
            Action::Turn { dir } => {
                let op = match dir {
                    Direction::North => 0x6F,
                    Direction::East => 0x70,
                    Direction::South => 0x71,
                    Direction::West => 0x72,
                    _ => bail!("Turn only supports cardinal directions (N/E/S/W)"),
                };
                msg.add_u8(op);
            }
            Action::Say { channel, target, text } => {
                // Resolve the channel descriptor to a (speak_type, extra) tuple
                // matching parse.rs:1127. Extra is the u16 channel_id when
                // applicable, or 0 otherwise.
                let (speak_type, resolved_channel_id) = match channel {
                    None => (0x01u8, 0u16),
                    Some(SayChannel::Name(n)) => match n.as_str() {
                        "local" | "say" => (0x01, 0),
                        "whisper" => (0x02, 0),
                        "yell" => (0x03, 0),
                        // Real OTClient encodes PrivateTo as 0x05 for protocol
                        // >= 1055 (Canary's parseSay only routes 0x05/0x10 to
                        // playerSpeakTo). Sending 0x04 produces a no-op on
                        // Canary while Rust accepts both 0x04 and 0x05 — that
                        // mismatch is what kept multi_conn/14 from matching
                        // the recorded golden in cross-val.
                        "private" | "pm" | "private_to" => (0x05, 0),
                        "npc" | "npc_to" => (0x0A, 0),
                        "channel_r" | "channel_red" | "gm" => (0x08, 0),
                        "joined_id" => bail!(
                            "Say channel 'joined_id' needs stateful resolution \
                             — hardcode the concrete channel id in the YAML"
                        ),
                        other => bail!("unknown Say channel keyword: {:?}", other),
                    },
                    Some(SayChannel::Id(0)) => (0x01, 0),
                    Some(SayChannel::Id(n)) => (0x07, *n), // channel yellow by id
                };
                msg.add_u8(0x96);
                msg.add_u8(speak_type);
                match speak_type {
                    0x04 | 0x05 | 0x0A => {
                        // private (4=PRIVATE_FROM, 5=PRIVATE_TO per OTClient
                        // 1055+ encoding) / npc_to need receiver string first.
                        // 0x0A NPC_TO is historically sent WITHOUT a receiver
                        // by real clients (NPCs auto-select the nearest focus),
                        // but parse.rs reads the string unconditionally.
                        let receiver = target.clone().unwrap_or_default();
                        msg.add_string(&receiver);
                    }
                    0x07 | 0x08 => {
                        // channel speak: channel_id first
                        msg.add_u16(resolved_channel_id);
                    }
                    _ => {}
                }
                msg.add_string(text);
            }
            Action::RequestChannels => {
                msg.add_u8(0x97);
            }
            Action::JoinChannel { channel_id } => {
                msg.add_u8(0x98);
                msg.add_u16(*channel_id);
            }
            Action::LeaveChannel { channel_id } => {
                msg.add_u8(0x99);
                msg.add_u16(*channel_id);
            }
            Action::LookInBattleList { creature_id, target } => {
                let cid = match (creature_id, target) {
                    (Some(c), _) => *c,
                    (None, Some(name)) => {
                        tracing::warn!(
                            "LookInBattleList: symbolic target {:?} resolves to 0 \
                             — hardcode creature_id until the harness tracks names",
                            name
                        );
                        0
                    }
                    (None, None) => bail!("LookInBattleList needs creature_id or target"),
                };
                msg.add_u8(0x8D);
                msg.add_u32(cid);
            }
            Action::RuleViolation {
                reason,
                target,
                comment,
                translation,
                statement_id,
            } => {
                msg.add_u8(0xF2);
                msg.add_u8(*reason);
                msg.add_string(target);
                msg.add_string(comment);
                msg.add_string(translation);
                if let Some(sid) = statement_id {
                    msg.add_u16(*sid);
                }
            }
            Action::Attack { creature_id } => {
                msg.add_u8(0xA1);
                msg.add_u32(*creature_id);
            }
            Action::Follow { creature_id } => {
                msg.add_u8(0xA2);
                msg.add_u32(*creature_id);
            }
            // The fight mode left the packet in 15.25.
            Action::FightMode { fight_mode: _, chase_mode, secure_mode } => {
                msg.add_u8(0xA0);
                msg.add_u8(*chase_mode);
                msg.add_u8(*secure_mode);
            }
            Action::BuyItem {
                item_id,
                count,
                amount,
                ignore_cap,
                in_backpacks,
            } => {
                msg.add_u8(0x7A);
                msg.add_u16(*item_id);
                msg.add_u8(*count);
                msg.add_u16(*amount);
                msg.add_u8(if *ignore_cap { 1 } else { 0 });
                msg.add_u8(if *in_backpacks { 1 } else { 0 });
            }
            Action::SellItem {
                item_id,
                count,
                amount,
                ignore_equipped,
            } => {
                msg.add_u8(0x7B);
                msg.add_u16(*item_id);
                msg.add_u8(*count);
                msg.add_u16(*amount);
                msg.add_u8(if *ignore_equipped { 1 } else { 0 });
            }
            Action::CloseShop => {
                msg.add_u8(0x7C);
            }

            // ── Cyclopedia / Bestiary / Bosstiary / Highscores ────
            Action::CyclopediaCharacterInfo {
                character_id, info_type, entries_per_page, page,
            } => {
                // parse.rs:1603 — u32 char_id + u8 type, and when type ∈ {3,4}
                // (RECENTDEATHS/RECENTPVPKILLS per C++ semantics) add u16 epp + u16 page.
                // NOTE: Rust parse.rs currently gates on {4,5} — that is a known
                // off-by-one bug. We still emit the canonical Cipsoft layout
                // so the harness exposes the bug.
                msg.add_u8(0xE5);
                msg.add_u32(*character_id);
                msg.add_u8(*info_type);
                if matches!(*info_type, 3 | 4) {
                    msg.add_u16(*entries_per_page);
                    msg.add_u16(*page);
                }
            }
            Action::BestiaryRaces => {
                msg.add_u8(0xE1);
            }
            Action::BestiaryCreatures { search, race_class } => {
                msg.add_u8(0xE2);
                msg.add_u8(*search);
                if *search == 0 {
                    msg.add_string(race_class);
                }
            }
            Action::BestiaryMonsterData { race_id } => {
                msg.add_u8(0xE3);
                msg.add_u16(*race_id);
            }
            Action::BestiaryBuyCharm { action, charm_id, race_id } => {
                // parse.rs:1583 — action is required; charm_id unless action==3;
                // race_id only when action==1.
                msg.add_u8(0xE4);
                msg.add_u8(*action);
                if *action != 3 {
                    msg.add_u8(*charm_id);
                }
                if *action == 1 {
                    msg.add_u16(*race_id);
                }
            }
            Action::BosstiaryRequest => {
                msg.add_u8(0xAE);
            }
            Action::BosstiarySlotsRequest => {
                msg.add_u8(0xAF);
            }
            Action::BosstiarySlotSelect { slot, boss_id } => {
                msg.add_u8(0xB0);
                msg.add_u8(*slot);
                msg.add_u32(*boss_id);
            }
            Action::RequestHighscores {
                highscore_type, category, vocation, world, page, entries_per_page,
            } => {
                // C++ format: u8 type + u8 category + u32 vocation + string world
                //   + u8 worldType(0) + u8 battlEye(0)
                //   + [u16 page only when type==0]
                //   + u8 epp
                msg.add_u8(0xB1);
                msg.add_u8(*highscore_type);
                msg.add_u8(*category);
                msg.add_u32(*vocation);
                msg.add_string(world);
                msg.add_u8(0); // worldType (any)
                msg.add_u8(0); // battlEye
                if *highscore_type == 0 {
                    msg.add_u16(*page);
                }
                msg.add_u8(*entries_per_page);
            }
            Action::InspectObject { inspection_type, pos, item_id, count } => {
                msg.add_u8(0xCD);
                msg.add_u8(*inspection_type);
                match *inspection_type {
                    0 => {
                        let p = pos.ok_or_else(|| {
                            anyhow::anyhow!("InspectObject type=0 NormalObject requires `pos`")
                        })?;
                        msg.add_u16(p[0]);
                        msg.add_u16(p[1]);
                        msg.add_u8(p[2] as u8);
                    }
                    1 | 2 | 3 => {
                        msg.add_u16(*item_id);
                        msg.add_u8(*count);
                    }
                    other => bail!("InspectObject type {} not supported", other),
                }
            }

            // ── Progression ───────────────────────────────────────
            Action::WheelOpen { owner_id } => {
                msg.add_u8(0x61);
                msg.add_u32(*owner_id);
            }
            Action::WheelSavePoints { slots } => {
                msg.add_u8(0x62);
                for sp in slots {
                    msg.add_u8(sp.slot);
                    msg.add_u16(sp.points);
                }
            }
            Action::WheelGem { action, data_hex } => {
                msg.add_u8(0xE7);
                msg.add_u8(*action);
                for byte in decode_hex(data_hex)? {
                    msg.add_u8(byte);
                }
            }
            Action::ForgeEnter {
                action_type, convergence, first_item, tier, second_item,
                use_core, reduce_tier_loss,
            } => {
                msg.add_u8(0xBF);
                msg.add_u8(*action_type);
                if *action_type == 0 || *action_type == 1 {
                    msg.add_u8(if *convergence { 1 } else { 0 });
                    msg.add_u16(*first_item);
                    msg.add_u8(*tier);
                    msg.add_u16(*second_item);
                    if *action_type == 0 && !*convergence {
                        msg.add_u8(if *use_core { 1 } else { 0 });
                        msg.add_u8(if *reduce_tier_loss { 1 } else { 0 });
                    }
                }
            }
            Action::ForgeBrowseHistory { page } => {
                msg.add_u8(0xC0);
                msg.add_u8(*page);
            }
            Action::ImbuementWindow { imbuement_type, pos, item_id, stack_pos } => {
                msg.add_u8(0xB2);
                msg.add_u8(*imbuement_type);
                if *imbuement_type == 1 {
                    let p = pos.ok_or_else(|| {
                        anyhow::anyhow!("ImbuementWindow type=1 (SELECT_ITEM) requires `pos`")
                    })?;
                    msg.add_u16(p[0]);
                    msg.add_u16(p[1]);
                    msg.add_u8(p[2] as u8);
                    msg.add_u16(*item_id);
                    msg.add_u8(*stack_pos);
                }
            }
            Action::ApplyImbuement { slot, imbuement_id } => {
                msg.add_u8(0xD5);
                msg.add_u8(*slot);
                msg.add_u32(*imbuement_id);
            }
            Action::ClearImbuement { slot } => {
                msg.add_u8(0xD6);
                msg.add_u8(*slot);
            }

            // ── Houses / Depot / Stash / Market ───────────────────
            Action::HouseWindowWrite { door_id, window_id, text } => {
                msg.add_u8(0x8A);
                msg.add_u8(*door_id);
                msg.add_u32(*window_id);
                msg.add_string(text);
            }
            Action::CyclopediaHouseAuction { action, data } => {
                msg.add_u8(0xAD);
                msg.add_u8(*action);
                for byte in decode_hex(data)? {
                    msg.add_u8(byte);
                }
            }
            Action::StashAction { action, pos, sprite_id, stack_pos, item_id, count } => {
                // parse.rs:663 drains raw bytes. Action-specific layout:
                //   0,1,2 STOW_* → Position + u16 sprite_id + u8 stack_pos
                //   3     WITHDRAW → u16 item_id + u32 count
                msg.add_u8(0x28);
                msg.add_u8(*action);
                match *action {
                    0 | 1 | 2 => {
                        let p = pos.ok_or_else(|| {
                            anyhow::anyhow!("StashAction STOW_* (action {}) requires `pos`", action)
                        })?;
                        msg.add_u16(p[0]);
                        msg.add_u16(p[1]);
                        msg.add_u8(p[2] as u8);
                        msg.add_u16(*sprite_id);
                        msg.add_u8(*stack_pos);
                    }
                    3 => {
                        msg.add_u16(*item_id);
                        msg.add_u32(*count);
                    }
                    other => bail!("StashAction action {} not supported", other),
                }
            }
            Action::DepotSearchItemRequest { item_id, tier } => {
                msg.add_u8(0x94);
                msg.add_u16(*item_id);
                msg.add_u8(*tier);
            }
            Action::CloseDepotSearch => {
                msg.add_u8(0x93);
            }
            Action::RetrieveDepotSearch { item_id, tier, retrieve_type } => {
                // parse.rs:673 — when remaining >= 2 reads tier + retrieve_type,
                // otherwise only retrieve_type. We always emit both (tier=0 when
                // the YAML omits it) because Canary and our parse both accept this.
                msg.add_u8(0x29);
                msg.add_u16(*item_id);
                msg.add_u8(*tier);
                msg.add_u8(*retrieve_type);
            }
            Action::MarketLeave => {
                msg.add_u8(0xF4);
            }
            Action::MarketBrowse { browse_id, item_id, tier } => {
                msg.add_u8(0xF5);
                msg.add_u8(*browse_id);
                if *browse_id >= 2 {
                    msg.add_u16(*item_id);
                    msg.add_u8(*tier);
                }
            }
            Action::MarketCreateOffer {
                offer_type, item_id, tier, amount, price, anonymous,
            } => {
                // parse.rs:1718 — always emit tier byte (the parser uses a
                // remaining() > 11 check to decide whether to read it;
                // sending tier=0 for non-classified items is safe).
                msg.add_u8(0xF6);
                msg.add_u8(*offer_type);
                msg.add_u16(*item_id);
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

            // ── Party / Guild / Trade P2P / VIP ───────────────────
            Action::PartyInvite { creature_id } => {
                msg.add_u8(0xA3);
                msg.add_u32(*creature_id);
            }
            Action::PartyJoin { creature_id } => {
                msg.add_u8(0xA4);
                msg.add_u32(*creature_id);
            }
            Action::PartyRevoke { creature_id } => {
                msg.add_u8(0xA5);
                msg.add_u32(*creature_id);
            }
            Action::PartyPassLeadership { creature_id } => {
                msg.add_u8(0xA6);
                msg.add_u32(*creature_id);
            }
            Action::PartyLeave => {
                msg.add_u8(0xA7);
            }
            Action::PartyShareExperience { enable } => {
                msg.add_u8(0xA8);
                msg.add_u8(if *enable { 1 } else { 0 });
            }
            Action::DisbandParty => {
                msg.add_u8(0xA9);
            }
            Action::PartyAnalyzerAction { action, prices } => {
                msg.add_u8(0x2B);
                msg.add_u8(*action);
                if *action == 0x02 {
                    msg.add_u16(prices.len() as u16);
                    for p in prices {
                        msg.add_u16(p.item_id);
                        msg.add_u64(p.price);
                    }
                }
            }
            Action::GuildMessage { text } => {
                msg.add_u8(0x9B);
                msg.add_string(text);
            }
            Action::EditGuildMessage { text } => {
                msg.add_u8(0x9C);
                msg.add_string(text);
            }
            Action::TradeRequest { pos, sprite_id, stack_pos, target_creature_id } => {
                msg.add_u8(0x7D);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
                msg.add_u32(*target_creature_id);
            }
            Action::TradeLook { counter_offer, index } => {
                msg.add_u8(0x7E);
                msg.add_u8(if *counter_offer { 1 } else { 0 });
                msg.add_u8(*index);
            }
            Action::TradeAccept => {
                msg.add_u8(0x7F);
            }
            Action::TradeCancel => {
                msg.add_u8(0x80);
            }
            Action::AddVip { name } => {
                msg.add_u8(0xDC);
                msg.add_string(name);
            }
            Action::RemoveVip { player_id } => {
                msg.add_u8(0xDD);
                msg.add_u32(*player_id);
            }
            Action::EditVip { guid, description, icon, notify, groups } => {
                msg.add_u8(0xDE);
                msg.add_u32(*guid);
                msg.add_string(description);
                msg.add_u32(*icon);
                msg.add_u8(if *notify { 1 } else { 0 });
                msg.add_u8(groups.len() as u8);
                for g in groups {
                    msg.add_u8(*g);
                }
            }
            Action::CreatePrivateChannel => {
                msg.add_u8(0xAA);
            }
            Action::ChannelInvite { name } => {
                msg.add_u8(0xAB);
                msg.add_string(name);
            }
            Action::ChannelExclude { name } => {
                msg.add_u8(0xAC);
                msg.add_string(name);
            }
            Action::TextWindowWrite { window_text_id, new_text } => {
                msg.add_u8(0x89);
                msg.add_u32(*window_text_id);
                msg.add_string(new_text);
            }

            // ── Death / PvP / Blessings / Reward Chest ────────────
            Action::RequestResourceBalance { resource_type } => {
                msg.add_u8(0xED);
                msg.add_u8(*resource_type);
            }
            Action::OpenRewardWall => {
                msg.add_u8(0xD8);
            }
            Action::DailyRewardHistory => {
                msg.add_u8(0xD9);
            }
            Action::CollectDailyReward { reward_type, slot_id, items } => {
                // parse.rs:1873 reads u8 reward_type (alias bonus_shrine) + u8 count +
                // N*(u16 item_id + u8 amount). If the YAML provided a `slot_id`,
                // validate it matches items.len() (the agent's convention — in
                // the real Cipsoft client that byte IS the count).
                if let Some(sid) = slot_id {
                    if *sid as usize != items.len() {
                        bail!(
                            "CollectDailyReward.slot_id ({}) must equal items.len() ({}) \
                             — that byte is the item count on the wire",
                            sid,
                            items.len()
                        );
                    }
                }
                msg.add_u8(0xDA);
                msg.add_u8(*reward_type);
                msg.add_u8(items.len() as u8);
                for it in items {
                    msg.add_u16(it.item_id);
                    msg.add_u8(it.amount);
                }
            }
            Action::QuickLoot { variant, pos, sprite_id, stack_pos } => {
                // parse.rs:1065 — variant FIRST, then Position, then conditional u16+u8.
                msg.add_u8(0x8F);
                msg.add_u8(*variant);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                if *variant != 2 {
                    msg.add_u16(*sprite_id);
                    msg.add_u8(*stack_pos);
                }
            }
            Action::RewardChestCollect { pos, item_id, stack_pos } => {
                msg.add_u8(0xFF);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*item_id);
                msg.add_u8(*stack_pos);
            }
            Action::JoinAggression => {
                // Canary-faithful: no payload. TibiaTrace hints at a u32
                // creature_id; change to carry a field if the real wire
                // proves to have it.
                msg.add_u8(0x8E);
            }

            // ── Prey / Task Hunting / Charms ──────────────────────
            Action::PreyAction { slot, action, index, option, race_id } => {
                msg.add_u8(0xEB);
                msg.add_u8(*slot);
                msg.add_u8(*action);
                match *action {
                    2 => msg.add_u8(*index),            // MonsterSelection
                    4 => msg.add_u16(*race_id),         // ListAll_Selection
                    5 => msg.add_u8(*option),            // Option
                    _ => {}                              // ListReroll / BonusReroll / ListAll_Cards
                }
            }

            // ── Store / Hireling (most opcodes not yet in parse.rs) ─
            Action::OpenStore { service_type } => {
                msg.add_u8(0xFA);
                msg.add_u8(*service_type);
            }
            Action::StoreBrowseCategory { data_hex } => {
                msg.add_u8(0xFB);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::StorePurchase { data_hex } => {
                msg.add_u8(0xFC);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::StoreRequestTransfer { recipient, amount } => {
                msg.add_u8(0xFD);
                msg.add_string(recipient);
                msg.add_u32(*amount);
            }
            Action::StoreHistory { entries_per_page } => {
                msg.add_u8(0xFE);
                msg.add_u8(*entries_per_page);
            }
            Action::OfferDescription { offer_id } => {
                msg.add_u8(0xE8);
                msg.add_u32(*offer_id);
            }
            Action::StoreEvent { event_type, offer_id } => {
                msg.add_u8(0xE9);
                msg.add_u8(*event_type);
                msg.add_u32(*offer_id);
            }
            Action::SetHirelingName { hireling_id, name } => {
                msg.add_u8(0xEC);
                msg.add_u32(*hireling_id);
                msg.add_string(name);
            }
            Action::TransferCurrencyNamed { receiver, amount } => {
                msg.add_u8(0xEF);
                msg.add_string(receiver);
                msg.add_u32(*amount);
            }

            // ── UI Modals / Text Windows / Wrap / Browse ──────────
            Action::ModalWindowAnswer { window_id, button, choice } => {
                msg.add_u8(0xF9);
                msg.add_u32(*window_id);
                msg.add_u8(*button);
                msg.add_u8(*choice);
            }
            Action::WrapItem { pos, sprite_id, stack_pos } => {
                msg.add_u8(0x8B);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
            }
            Action::BrowseField { pos } => {
                msg.add_u8(0xCB);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
            }

            // ── Cosmetics: outfit / mount / podium ────────────────
            Action::RequestOutfit => {
                msg.add_u8(0xD2);
            }
            Action::SetOutfit { outfit_type, payload_hex } => {
                msg.add_u8(0xD3);
                msg.add_u8(*outfit_type);
                for b in decode_hex(payload_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::ToggleMount { mounted } => {
                msg.add_u8(0xD4);
                msg.add_u8(if *mounted { 1 } else { 0 });
            }
            Action::SetMonsterPodium {
                pos, sprite_id, stack_pos, race_id, direction, is_visible,
            } => {
                msg.add_u8(0x9F);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
                msg.add_u16(*race_id);
                msg.add_u8(*direction);
                let vis_byte = if *is_visible { 1 } else { 0 };
                msg.add_u8(vis_byte); // podium_visible
                msg.add_u8(vis_byte); // monster_visible
            }
            Action::ConfigureShowOffSocket { pos, sprite_id, stack_pos } => {
                msg.add_u8(0x86);
                msg.add_u16(pos[0]);
                msg.add_u16(pos[1]);
                msg.add_u8(pos[2] as u8);
                msg.add_u16(*sprite_id);
                msg.add_u8(*stack_pos);
            }

            // ── Connection / Telemetry / Misc ──────────────────────
            Action::ConnectionPingBack => {
                msg.add_u8(0x1C);
            }
            Action::PerformanceMetrics { data_hex } => {
                msg.add_u8(0x1F);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::PurchaseSorting { enabled } => {
                msg.add_u8(0x10);
                msg.add_u8(if *enabled { 1 } else { 0 });
            }
            Action::ClientVerification { identifier } => {
                msg.add_u8(0x44);
                msg.add_string(identifier);
            }
            Action::Logout => {
                msg.add_u8(0x14);
            }
            Action::CyclopediaMapAction { action, data_hex } => {
                msg.add_u8(0xDB);
                msg.add_u8(*action);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::MarkGameNewsAsRead => {
                msg.add_u8(0xE0);
            }
            Action::FriendSystem { data_hex } => {
                msg.add_u8(0x81);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::FeatureEvent { data_hex } => {
                msg.add_u8(0xEA);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::GetObjectInfo { count, data_hex } => {
                msg.add_u8(0xF3);
                msg.add_u8(*count);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::SubscribeToUpdates { data_hex } => {
                msg.add_u8(0xC6);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::TournamentInformation { data_hex } => {
                msg.add_u8(0xC4);
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }
            Action::ClaimTournamentReward => {
                msg.add_u8(0xC3);
            }
            Action::InspectPlayer { inspection_type, creature_id, data_hex } => {
                msg.add_u8(0xCE);
                msg.add_u8(*inspection_type);
                // Types 6 and 7 skip the creature_id field per parse.rs:1846.
                if !matches!(*inspection_type, 6 | 7) {
                    msg.add_u32(*creature_id);
                }
                for b in decode_hex(data_hex)? {
                    msg.add_u8(b);
                }
            }

            Action::Ping => {
                msg.add_u8(0x1D);
            }

            // ── Quest Log ────────────────────────────────────────
            Action::QuestLog => {
                msg.add_u8(0xF0);
            }
            Action::QuestLine { quest_id } => {
                msg.add_u8(0xF1);
                msg.add_u16(*quest_id);
            }
        }
        Ok(Some(msg.into_bytes()))
    }
}

/// Default actor id used when a script declares no `actors:` list (legacy
/// single-connection form). All legacy cases run against this implicit actor.
pub const DEFAULT_ACTOR_ID: &str = "default";

/// Declaration of one character/connection participating in a multi-connection
/// test case. Only present in YAMLs that use the new `actors:` form.
#[derive(Debug, Clone, Deserialize)]
pub struct ActorSpec {
    /// Short id used to refer to this actor from `action.actor:` fields
    /// (e.g. "leader", "invitee"). Must be unique within the `actors:` list.
    pub id: String,
    /// Character name to log in as. Required.
    pub character: String,
    /// Account name (email). Optional — falls back to the harness CLI
    /// `--account` flag when omitted.
    #[serde(default)]
    pub account: Option<String>,
    /// Account password. Optional — falls back to the harness CLI
    /// `--password` flag when omitted.
    #[serde(default)]
    pub password: Option<String>,
}

/// One step in a script: an action plus the id of the actor that runs it.
///
/// `#[serde(flatten)]` lets us write the action fields inline with the
/// optional `actor:` tag, matching the legacy single-conn shape when
/// `actor:` is omitted:
///
///     - type: wait           # legacy shape, still works
///       ms: 500
///
///     - actor: leader        # new multi-conn shape
///       type: say
///       text: "hi"
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptStep {
    /// Actor id that executes this action. When absent, the harness runs
    /// the action against the first declared actor (or `DEFAULT_ACTOR_ID`
    /// in legacy mode).
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Script {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Name of the character this script expects to log in as. When set, the
    /// harness uses this instead of the --character CLI flag. Allows each test
    /// case to pin itself to a specific seed char (e.g. `th_door_user`).
    ///
    /// Mutually exclusive with `actors:` — if both are present, `actors:`
    /// takes precedence and a warning is logged.
    #[serde(default)]
    pub character: Option<String>,
    /// Starting position for this test case. When set, the harness sends a
    /// `/test_teleport x,y,z` talkaction after login but BEFORE the first
    /// action, and drops the response packets. This pins every record and
    /// replay to the same deterministic spawn so tests don't drift just
    /// because the previous case moved the character around.
    ///
    /// In multi-actor mode, `start_at` applies to the **first actor only**.
    /// Each other actor can set its own start position with an actor-tagged
    /// `/test_teleport` talkaction in `actions:`.
    ///
    /// The teleport is NOT written to the golden — it is a pre-execution
    /// bootstrap step, conceptually part of the login burst.
    #[serde(default)]
    pub start_at: Option<[u16; 3]>,
    /// List of characters that log in and drive this test case. When
    /// present, every action should be tagged with `actor: <id>`. When
    /// absent, a single implicit actor (`DEFAULT_ACTOR_ID`) is built
    /// from the top-level `character:` + the CLI flags, keeping the
    /// 259 legacy cases working unchanged.
    #[serde(default)]
    pub actors: Vec<ActorSpec>,
    pub actions: Vec<ScriptStep>,
}

impl Script {
    pub fn from_yaml(source: &str) -> Result<Self> {
        Ok(serde_yaml::from_str(source)?)
    }

    /// Returns true when this script declares multiple actors (new form).
    pub fn is_multi_actor(&self) -> bool {
        !self.actors.is_empty()
    }

    /// Resolve the actor id for a step. In multi-actor mode, falls back to
    /// the first declared actor. In legacy mode, always returns
    /// `DEFAULT_ACTOR_ID`.
    pub fn resolve_actor<'a>(&'a self, step: &'a ScriptStep) -> &'a str {
        if let Some(id) = step.actor.as_deref() {
            return id;
        }
        if let Some(first) = self.actors.first() {
            return first.id.as_str();
        }
        DEFAULT_ACTOR_ID
    }
}
