//! Protocol Game — Client->Server packet parsing (C2S).
//!
//! Conversao completa de C++ `protocolgame.cpp` (parsePacketFromDispatcher).
//! Opcodes validados contra TibiaTrace ClientOpcodes.hpp.
//! Branches oldProtocol IGNORADAS — somente protocolo mais recente (15.23+).

use super::opcodes::ClientOpcodes;
use crate::network::message::NetworkMessage;
use crate::utils::definitions::{CreatureId, Direction, Position};
use anyhow::Result;

// ════════════════════════════════════════════════════════════════════════════════
// GamePacket — todos os pacotes C2S possiveis
// ════════════════════════════════════════════════════════════════════════════════

/// Todos os pacotes do game protocol enviados pelo client (C->S).
/// Opcodes correspondem ao C++ Canary ProtocolGame::parsePacketFromDispatcher.
#[derive(Debug)]
pub enum GamePacket {
    // ── Conexao ────────────────────────────────────────────────────
    EnterGame, // 0x0F
    Logout,    // 0x14
    Ping,      // 0x1D
    PingBack,  // 0x1E

    // ── Movimento ──────────────────────────────────────────────────
    Walk(Direction), // 0x65-0x68, 0x6A-0x6D
    AutoWalk {
        directions: Vec<u8>,
    }, // 0x64
    StopAutoWalk,    // 0x69
    Turn(Direction), // 0x6F-0x72
    Teleport {
        pos: Position,
    }, // 0x73
    StartOfflineTraining {
        skill_type: u8,
    }, // 0x74

    // ── Tutorial / Vocation ────────────────────────────────────────
    TutorialChangeVocation {
        vocation_id: u8,
    }, // 0x6E

    // ── Items ──────────────────────────────────────────────────────
    HotkeyEquip {
        sprite_id: u16,
        tier: u8,
    }, // 0x77
    MoveObject {
        // 0x78
        from_pos: Position,
        from_sprite: u16,
        from_stack: u8,
        to_pos: Position,
        to_sprite: u16,
        to_stack: u8,
        count: u8,
    },
    UseItem {
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
        index: u8,
    }, // 0x82
    UseItemEx {
        // 0x83
        from_pos: Position,
        from_sprite: u16,
        from_stack: u8,
        to_pos: Position,
        to_sprite: u16,
        to_stack: u8,
    },
    UseWithCreature {
        // 0x84
        from_pos: Position,
        sprite_id: u16,
        from_stack: u8,
        creature_id: CreatureId,
    },
    RotateItem {
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    }, // 0x85
    ConfigureShowOffSocket {
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    }, // 0x86
    WrapableItem {
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    }, // 0x8B

    // ── Containers ─────────────────────────────────────────────────
    CloseContainer {
        cid: u8,
    }, // 0x87
    UpArrowContainer {
        cid: u8,
    }, // 0x88
    UpdateContainer {
        cid: u8,
    }, // 0xCA
    BrowseField {
        pos: Position,
    }, // 0xCB
    SeekInContainer {
        cid: u8,
        index: u16,
        primary_type: u8,
    }, // 0xCC

    // ── Text Window ────────────────────────────────────────────────
    TextWindow {
        window_text_id: u32,
        new_text: String,
    }, // 0x89
    HouseWindow {
        door_id: u8,
        id: u32,
        text: String,
    }, // 0x8A

    // ── Look ───────────────────────────────────────────────────────
    LookAt {
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    }, // 0x8C
    LookInBattleList {
        creature_id: CreatureId,
    }, // 0x8D
    InspectionObject {
        inspection_type: u8,
        data: InspectionData,
    }, // 0xCD

    // ── Quick Loot ─────────────────────────────────────────────────
    QuickLoot {
        variant: u8,
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
        loot_all_corpses: bool,
        auto_loot: bool,
    }, // 0x8F
    LootContainer {
        action: u8,
        data: Vec<u8>,
    }, // 0x90
    QuickLootBlackWhitelist {
        filter: u8,
        item_ids: Vec<u16>,
    }, // 0x91

    // ── Depot Search ───────────────────────────────────────────────
    /// 0x92 — request over the Cyclopedia map. Until 15.25 it opened the depot
    /// search; now a donation can come here, and anything else asks for the
    /// discovery data again.
    CyclopediaMapRequest {
        donation: Option<MapDonation>,
    }, // 0x92
    CloseDepotSearch, // 0x93
    DepotSearchItemRequest {
        item_id: u16,
        tier: u8,
    }, // 0x94
    OpenParentContainer {
        pos: Position,
    }, // 0x95
    RetrieveDepotSearch {
        item_id: u16,
        tier: u8,
        retrieve_type: u8,
    }, // 0x29

    // ── Chat ───────────────────────────────────────────────────────
    Say {
        speak_type: u8,
        receiver: String,
        channel_id: u16,
        text: String,
        /// Tile the client is aiming at (15.25), for spells cast on a position.
        aim_position: Option<Position>,
    }, // 0x96
    RequestChannels, // 0x97
    OpenChannel {
        channel_id: u16,
    }, // 0x98
    CloseChannel {
        channel_id: u16,
    }, // 0x99
    OpenPrivateChannel {
        receiver: String,
    }, // 0x9A
    CloseNpcChannel, // 0x9E
    CreatePrivateChannel, // 0xAA
    ChannelInvite {
        name: String,
    }, // 0xAB
    ChannelExclude {
        name: String,
    }, // 0xAC

    // ── NPC / Shop ─────────────────────────────────────────────────
    LookInShop {
        item_id: u16,
        count: u8,
    }, // 0x79
    PlayerBuyOnShop {
        item_id: u16,
        count: u8,
        amount: u16,
        ignore_cap: bool,
        in_backpacks: bool,
    }, // 0x7A
    PlayerSellOnShop {
        item_id: u16,
        count: u8,
        amount: u16,
        ignore_equipped: bool,
    }, // 0x7B
    CloseShop, // 0x7C
    Greet {
        npc_id: u32,
    }, // 0xEE

    // ── Trade ──────────────────────────────────────────────────────
    RequestTrade {
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
        player_id: u32,
    }, // 0x7D
    LookInTrade {
        counter_offer: bool,
        index: u8,
    }, // 0x7E
    AcceptTrade, // 0x7F
    CloseTrade,  // 0x80

    // ── Friend System ──────────────────────────────────────────────
    FriendSystemAction {
        state: u8,
        title_id: Option<u8>,
    }, // 0x81

    // ── Combat ─────────────────────────────────────────────────────
    /// Since 15.25 the client no longer sends an attack/balanced/defense mode.
    FightModes {
        chase_mode: u8,
        secure_mode: u8,
    }, // 0xA0
    Attack {
        creature_id: CreatureId,
    }, // 0xA1
    Follow {
        creature_id: CreatureId,
    }, // 0xA2
    CancelAttackAndFollow, // 0xBE
    SelectSpellAim {
        spells: Vec<(u16, u8)>,
    }, // 0xC8

    // ── Party ──────────────────────────────────────────────────────
    InviteToParty {
        creature_id: CreatureId,
    }, // 0xA3
    JoinParty {
        creature_id: CreatureId,
    }, // 0xA4
    RevokePartyInvite {
        creature_id: CreatureId,
    }, // 0xA5
    PassPartyLeadership {
        creature_id: CreatureId,
    }, // 0xA6
    LeaveParty, // 0xA7
    EnableSharedExp {
        enabled: bool,
    }, // 0xA8
    PartyAnalyzerAction {
        action: u8,
        prices: Vec<(u16, u64)>,
    }, // 0x2B

    // ── Team Finder ────────────────────────────────────────────────
    LeaderFinderWindow {
        action: u8,
        data: Vec<u8>,
    }, // 0x2C
    MemberFinderWindow {
        action: u8,
        leader_id: u32,
    }, // 0x2D

    // ── Cipsoft acknowledge-only (não existe no Canary/TFS ou comentado) ──
    /// 0x10 — PurchaseSorting. u8 enabled + drain. No-op.
    PurchaseSorting, // 0x10
    /// 0x1C — ConnectionPingBack. No payload. No-op.
    ConnectionPingBack, // 0x1C
    /// 0x1F — PerformanceMetrics. Drain remaining bytes. Telemetria Cipsoft.
    PerformanceMetrics, // 0x1F
    /// 0x2E — SetClientOptions. Option 0 = turn towards a refused step.
    SetClientOption { option: u8, enabled: bool }, // 0x2E
    /// 0x44 — ClientVerification. String identifier. No-op.
    ClientVerification, // 0x44
    /// 0x75 — ContainerFilters. 5-6 u8 bytes (cid, sortType, containersFirst, nested, manualSort, moveToObtain). No-op.
    ContainerFilters, // 0x75
    /// 0x76 — CharacterTradeConfigAction. u8 action + drain. No-op.
    CharacterTradeConfigAction, // 0x76
    /// 0x9B — the guild leader opens the message of the day editor.
    GetGuildMessage, // 0x9B
    /// 0x9C — the guild leader saves the message of the day.
    EditGuildMessage { message: String }, // 0x9C
    /// 0x9D — text of a readable item, for the report window.
    GetTextForReport { pos: Position, item_id: u16, stack_pos: u8 }, // 0x9D
    /// 0xC2 — boss difficulty window. Action 0 = start, 2 = preview.
    BossDifficultySelection { action: u8, difficulty: u16 }, // 0xC2
    /// 0xA9 — DisbandParty. No payload. No-op.
    DisbandParty, // 0xA9
    /// 0xC1 — CLIENT_OPERATION_SYSTEM_INFO. Cipsoft envia string com info do SO. No-op.
    OperationSystemInfo { info: String }, // 0xC1
    /// 0xC3 — ClaimTournamentReward. No payload. No-op (tournament removed).
    ClaimTournamentReward, // 0xC3
    /// 0xC4 — TournamentInformation. Drain remaining. No-op.
    TournamentInformation, // 0xC4
    /// 0xC6 — SubscribeToUpdates. Drain remaining. No-op.
    SubscribeToUpdates, // 0xC6
    /// 0xC7 — TournamentLeaderboard. Drain remaining. No-op.
    TournamentLeaderboard, // 0xC7
    /// 0xCE — InspectPlayer. u8 type + optional u32 targetId + drain. No-op.
    InspectPlayer, // 0xCE
    /// 0xD0 — TrackQuest. u8 count + N*u16 + u8 autoTrack + u8 autoUntrack.
    /// **DEPRECATED variant**: parse now emits `ModuleRecvbyte { 0xD0, raw }`
    /// so the Lua quest_tracker module receives the actual wire payload.
    /// Kept for backwards compatibility with downstream `match` arms.
    TrackQuest, // 0xD0
    /// 0xD1 — MarketStatistics. u16 itemId. No-op.
    MarketStatistics, // 0xD1
    /// 0xD8 — OpenRewardWall. No payload. No-op.
    OpenRewardWall, // 0xD8
    /// 0xD9 — DailyRewardHistory. No payload. No-op.
    DailyRewardHistory, // 0xD9
    /// 0xDA — CollectDailyReward. u8 bonusShrine + u8 count + N*(u16+u8).
    /// `bonus_shrine == 0` = shrine path, `== 1` = panel path.
    CollectDailyReward { bonus_shrine: u8 }, // 0xDA
    /// 0xDB — CyclopediaMapAction. Action 1 donates gold to an area.
    CyclopediaMapAction { donation: Option<MapDonation> }, // 0xDB
    /// 0xE0 — MarkGameNewsAsRead. No payload. No-op.
    MarkGameNewsAsRead, // 0xE0
    /// 0xE9 — StoreEvent. u8 eventType + u32 offerId.
    /// **DEPRECATED variant**: parse now emits `ModuleRecvbyte { 0xE9, raw }`
    /// so the Lua gamestore module receives the eventType+offerId payload.
    StoreEvent, // 0xE9
    /// 0xEA — FeatureEvent. Optional u8 + drain. No-op.
    FeatureEvent, // 0xEA
    /// 0xEC — SetHirelingName. u32 hirelingId + string name. No-op.
    SetHirelingName, // 0xEC
    /// 0xEF — TransferCurrency. string receiver + u32 amount.
    /// **DEPRECATED variant**: parse now emits `ModuleRecvbyte { 0xEF, raw }`
    /// so the Lua gamestore module receives the receiver+amount payload.
    TransferCurrency, // 0xEF
    /// 0xF2 — RuleViolationReport. u8 + 3 strings + optional u16. No-op.
    RuleViolationReport, // 0xF2

    // ── Outfit ─────────────────────────────────────────────────────
    RequestOutfit, // 0xD2
    /// 0xD3 SetOutfit — 3 variantes (outfit_type 0/1/2)
    /// 0 = Normal outfit change (com mount + familiar + random)
    /// 1 = Try outfit (skip u32 unknown value)
    /// 2 = ShowOff socket (podium com itemId + stackPos + direction + visible)
    SetOutfit {
        outfit_type: u8,
        look_type: u16,
        look_head: u8,
        look_body: u8,
        look_legs: u8,
        look_feet: u8,
        look_addons: u8,
        // Type 0 (normal) / Type 2 (showoff) — mount fields
        mount_id: u16,
        mount_head: u8,
        mount_body: u8,
        mount_legs: u8,
        mount_feet: u8,
        // Type 0 only
        is_mounted: bool,
        familiar: u16,
        random_mount: bool,
        // Type 2 (showoff socket) only
        show_off_pos: Option<Position>,
        show_off_item_id: u16,
        show_off_stack_pos: u8,
        show_off_direction: u8,
        show_off_visible: bool,
    },
    ToggleMount {
        mounted: bool,
    }, // 0xD4
    SetMonsterPodium {
        // 0x9F
        monster_race_id: u16,
        pos: Position,
        item_id: u16,
        stack_pos: u8,
        direction: u8,
        podium_visible: bool,
        monster_visible: bool,
    },

    // ── VIP ────────────────────────────────────────────────────────
    AddVip {
        name: String,
    }, // 0xDC
    RemoveVip {
        player_id: u32,
    }, // 0xDD
    EditVip {
        // 0xDE
        guid: u32,
        description: String,
        icon: u32,
        notify: bool,
        groups: Vec<u8>,
    },
    VipGroupAction {
        action: u8,
        data: Vec<u8>,
    }, // 0xDF

    // ── Imbuement ──────────────────────────────────────────────────
    ApplyImbuement {
        slot: u8,
        imbuement_id: u32,
    }, // 0xD5
    ClearImbuement {
        slot: u8,
    }, // 0xD6
    CloseImbuementWindow, // 0xD7
    ImbuementWindow {
        imbuement_type: u8,
        pos: Option<Position>,
        item_id: u16,
        stack_pos: u8,
    }, // 0xB2

    // ── Bestiary ───────────────────────────────────────────────────
    BestiarySendRaces, // 0xE1
    BestiarySendCreatures {
        search: u8,
        data: Vec<u8>,
    }, // 0xE2
    BestiarySendMonsterData {
        race_id: u16,
    }, // 0xE3
    SendBuyCharmRune {
        action: u8,
        charm_id: u8,
        race_id: u16,
    }, // 0xE4
    CyclopediaMonsterTracker {
        race_id: u16,
        button_type: u8,
    }, // 0x2A
    SoulSeals {
        race_id: u16,
    }, // 0xBA

    // ── Bosstiary ──────────────────────────────────────────────────
    SendBosstiary,      // 0xAE
    SendBosstiarySlots, // 0xAF
    BosstiarySlot {
        slot_id: u8,
        boss_id: u32,
    }, // 0xB0

    // ── Cyclopedia ─────────────────────────────────────────────────
    CyclopediaCharacterInfo {
        character_id: u32,
        info_type: u8,
        page: u16,
        entries_per_page: u16,
    }, // 0xE5
    CyclopediaHouseAuction {
        action_type: u8,
        data: Vec<u8>,
    }, // 0xAD
    Highscores {
        data: Vec<u8>,
    }, // 0xB1

    // ── Quest ──────────────────────────────────────────────────────
    QuestLog, // 0xF0
    QuestLine {
        quest_id: u16,
    }, // 0xF1

    // ── Market ─────────────────────────────────────────────────────
    MarketLeave, // 0xF4
    MarketBrowse {
        browse_id: u8,
        item_id: u16,
        tier: u8,
    }, // 0xF5
    MarketCreateOffer {
        // 0xF6
        offer_type: u8,
        item_id: u16,
        tier: u8,
        amount: u16,
        price: u64,
        anonymous: bool,
    },
    MarketCancelOffer {
        timestamp: u32,
        counter: u16,
    }, // 0xF7
    MarketAcceptOffer {
        timestamp: u32,
        counter: u16,
        amount: u16,
    }, // 0xF8

    // ── Modal ──────────────────────────────────────────────────────
    ModalWindowAnswer {
        window_id: u32,
        button: u8,
        choice: u8,
    }, // 0xF9

    // ── Prey ───────────────────────────────────────────────────────
    PreyAction {
        slot: u8,
        action: u8,
        data: Vec<u8>,
    }, // 0xEB

    // ── Forge ──────────────────────────────────────────────────────
    ForgeEnter {
        // 0xBF
        action_type: u8,
        convergence: bool,
        first_item: u16,
        tier: u8,
        second_item: u16,
        use_core: bool,
        reduce_tier_loss: bool,
    },
    ForgeBrowseHistory {
        page: u8,
    }, // 0xC0

    // ── Stash ──────────────────────────────────────────────────────
    StashWithdraw {
        action: u8,
        data: Vec<u8>,
    }, // 0x28

    // ── Wheel of Destiny ───────────────────────────────────────────
    OpenWheel {
        owner_id: u32,
    }, // 0x61
    SaveWheel {
        data: Vec<u8>,
    }, // 0x62
    WheelGemAction {
        data: Vec<u8>,
    }, // 0xE7

    // ── Inventory Imbuements ───────────────────────────────────────
    InventoryImbuements {
        tracker_open: bool,
    }, // 0x60

    // ── Resource ───────────────────────────────────────────────────
    SendResourceBalance {
        resource_type: Option<u8>,
    }, // 0xED

    // ── Bless ──────────────────────────────────────────────────────
    RequestBlessingWindow, // 0xCF

    // ── Bug Report ─────────────────────────────────────────────────
    BugReport {
        category: u8,
        message: String,
        position: Option<Position>,
    }, // 0xE6

    // ── Offer Description ──────────────────────────────────────────
    OfferDescription {
        offer_id: u32,
    }, // 0xE8

    // ── Reward Chest ───────────────────────────────────────────────
    RewardChestCollect {
        pos: Position,
        item_id: u16,
        stack_pos: u8,
    }, // 0xFF

    // ── Bounty Task (Winter Update 2025) ───────────────────────────
    BountyTaskAction {
        option: u8,
        data: Vec<u8>,
    }, // 0x5F

    // ── Weapon Proficiency (Summer Update 2025) ────────────────────
    WeaponProficiency {
        proficiency_type: u8,
        data: Vec<u8>,
    }, // 0xB3

    // ── Player Typing (OTCR) ───────────────────────────────────────
    PlayerTyping {
        typing: u8,
    }, // 0x38

    // ── Extended Opcode (OTClient) ─────────────────────────────────
    ExtendedOpcode {
        opcode: u8,
        buffer: String,
    }, // 0x32

    // ── Pacotes ignorados / no-op ──────────────────────────────────
    JoinAggression, // 0x8E
    UpdateTile,     // 0xC9
    GetObjectInfo {
        count: u8,
        data: Vec<u8>,
    }, // 0xF3

    // ── Module Recvbyte (opcodes dispatched to Lua modules) ──────
    /// Opcodes registrados em `data/modules/modules.xml` como `type="recvbyte"`.
    /// O payload inteiro (sem o opcode) é capturado em `raw_data` para ser
    /// repassado ao script Lua correspondente via `onRecvbyte(player, msg)`.
    ModuleRecvbyte {
        opcode: u8,
        raw_data: Vec<u8>,
    },

    // ── Desconhecido ───────────────────────────────────────────────
    Unknown {
        opcode: u8,
    },
}

/// Dados de inspecao variam conforme o tipo
#[derive(Debug)]
pub enum InspectionData {
    NormalObject { pos: Position },
    NpcTrade { item_id: u16, count: u8 },
    Cyclopedia { item_id: u16, count: u8 },
    Proficiency { item_id: u16, count: u8 },
    Unknown,
}

// ════════════════════════════════════════════════════════════════════════════════
// parse_packet — switch principal de C2S
// ════════════════════════════════════════════════════════════════════════════════

/// Optional tail of 0x96 (15.25): `[aimMode:u8]` and, when it is not zero,
/// `[x:u16][y:u16][z:u8][seq:u8]`. A short or absent tail means "no aimed tile".
fn read_say_aim(msg: &mut NetworkMessage) -> Result<Option<Position>> {
    if msg.remaining() == 0 || msg.read_u8()? == 0 || msg.remaining() < 6 {
        return Ok(None);
    }
    let position = Position::new(msg.read_u16()?, msg.read_u16()?, msg.read_u8()?);
    let _sequence = msg.read_u8()?;
    // x = 0 is how the client says "nothing under the cursor".
    Ok((position.x != 0 && position.z <= 15).then_some(position))
}

/// Gold given to an area of the Cyclopedia map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapDonation {
    pub area_id: u16,
    pub amount: u64,
}

impl MapDonation {
    fn new(area_id: u64, amount: u64) -> Option<Self> {
        ((1..1000).contains(&area_id) && amount > 0)
            .then_some(Self { area_id: area_id as u16, amount })
    }
}

/// Take a protobuf varint from the front of `data`.
fn take_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Body of 0x92, a protobuf message without a published schema. Donations come
/// as the top fields 5 (area) and 6 (amount), or as a submessage with the
/// fields 1 and 2 (C++ `parseCyclopediaMapAction`).
fn parse_map_request(mut body: &[u8]) -> Option<MapDonation> {
    fn read_numbers(data: &mut &[u8], wanted: [u64; 2]) -> [Option<u64>; 2] {
        let mut found = [None; 2];
        while let Some(tag) = take_varint(data) {
            if tag & 7 != 0 {
                break;
            }
            let Some(value) = take_varint(data) else { break };
            if let Some(index) = wanted.iter().position(|&field| field == tag >> 3) {
                found[index] = Some(value);
            }
        }
        found
    }

    let mut top = [None; 2];
    let mut nested = None;
    while !body.is_empty() {
        let mut rest = body;
        let Some(tag) = take_varint(&mut rest) else { break };
        match tag & 7 {
            0 => {
                let Some(value) = take_varint(&mut rest) else { break };
                match tag >> 3 {
                    5 => top[0] = Some(value),
                    6 => top[1] = Some(value),
                    _ => {}
                }
            }
            2 => {
                let Some(length) = take_varint(&mut rest) else { break };
                let Some((mut inner, after)) =
                    usize::try_from(length).ok().and_then(|length| rest.split_at_checked(length))
                else {
                    break;
                };
                if let [Some(area), Some(amount)] = read_numbers(&mut inner, [1, 2]) {
                    nested.get_or_insert((area, amount));
                }
                rest = after;
            }
            _ => break,
        }
        body = rest;
    }
    let (area, amount) = match top {
        [Some(area), Some(amount)] => (area, amount),
        _ => nested?,
    };
    MapDonation::new(area, amount)
}

/// Faz parse de um pacote do game protocol vindo do client.
/// Corresponde ao C++ ProtocolGame::parsePacketFromDispatcher().
pub fn parse_packet(msg: &mut NetworkMessage) -> Result<Option<GamePacket>> {
    if msg.remaining() == 0 {
        return Ok(None);
    }

    let opcode = msg.read_u8()?;

    // Log com nome do opcode se reconhecido
    if let Some(op) = ClientOpcodes::from_u8(opcode) {
        tracing::trace!("C2S opcode: {}", op);
    } else {
        tracing::warn!("C2S opcode desconhecido: 0x{:02X}", opcode);
    }

    let packet = match opcode {
        // ── Conexao ────────────────────────────────────────────────
        0x0F => GamePacket::EnterGame,
        0x14 => GamePacket::Logout,
        0x1D => GamePacket::Ping,
        0x1E => GamePacket::PingBack,

        // ── Stash (CLIENT_STASH_ACTION) ────────────────────────────
        0x28 => {
            let action = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::StashWithdraw { action, data }
        }

        // ── Depot Search Retrieve ──────────────────────────────────
        0x29 => {
            let item_id = msg.read_u16()?;
            // tier (u8) is conditional on upgradeClassification.
            // If remaining >= 2: has tier + retrieve_type. If == 1: only retrieve_type.
            let (tier, retrieve_type) = if msg.remaining() >= 2 {
                (msg.read_u8()?, msg.read_u8()?)
            } else {
                (0, msg.read_u8()?)
            };
            GamePacket::RetrieveDepotSearch {
                item_id,
                tier,
                retrieve_type,
            }
        }

        // ── Cyclopedia Monster Tracker ─────────────────────────────
        0x2A => {
            let race_id = msg.read_u16()?;
            let button_type = msg.read_u8()?;
            GamePacket::CyclopediaMonsterTracker {
                race_id,
                button_type,
            }
        }

        // ── Party Analyzer Action ──────────────────────────────────
        0x2B => {
            // Canary PARTYANALYZERACTION: RESET=0, PRICETYPE=1, PRICEVALUE=2
            // PRICEVALUE (2) sends the price list. PRICETYPE (1) names the price since
            // 15.30 (0 market, 1 leader); the server keeps no price type.
            let action = msg.read_u8()?;
            let mut prices = Vec::new();
            if action == 0x02 {
                let size = msg.read_u16()? as usize;
                for _ in 0..size {
                    if msg.remaining() >= 10 {
                        let item_id = msg.read_u16()?;
                        let price = msg.read_u64()?;
                        prices.push((item_id, price));
                    }
                }
            }
            if action == 0x01 && msg.remaining() >= 1 {
                let _ = msg.read_u8()?;
            }
            GamePacket::PartyAnalyzerAction { action, prices }
        }

        // ── Team Finder Leader ─────────────────────────────────────
        0x2C => {
            let action = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::LeaderFinderWindow { action, data }
        }

        // ── Team Finder Member ─────────────────────────────────────
        0x2D => {
            let action = msg.read_u8()?;
            let leader_id = if action != 0 && msg.remaining() >= 4 {
                msg.read_u32()?
            } else {
                0
            };
            GamePacket::MemberFinderWindow { action, leader_id }
        }

        // ── Set Client Options ─────────────────────────────────────
        0x2E => GamePacket::SetClientOption {
            option: msg.read_u8()?,
            enabled: msg.read_u8()? != 0,
        },

        // ── Extended Opcode (OTClient) ─────────────────────────────
        0x32 => {
            let opcode = msg.read_u8()?;
            let buffer = msg.read_string()?;
            GamePacket::ExtendedOpcode { opcode, buffer }
        }

        // ── Player Typing (OTCR) ──────────────────────────────────
        0x38 => {
            let typing = msg.read_u8()?;
            GamePacket::PlayerTyping { typing }
        }

        // ── Bounty Task (Winter Update 2025) ──────────────────────
        0x5F => {
            let option = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::BountyTaskAction { option, data }
        }

        // ── Inventory Imbuements ───────────────────────────────────
        0x60 => {
            let tracker_open = msg.read_u8()? != 0;
            GamePacket::InventoryImbuements { tracker_open }
        }

        // ── Wheel of Destiny ───────────────────────────────────────
        0x61 => {
            let owner_id = msg.read_u32()?;
            GamePacket::OpenWheel { owner_id }
        }
        0x62 => {
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::SaveWheel { data }
        }

        // ── AutoWalk ───────────────────────────────────────────────
        0x64 => {
            let count = msg.read_u8()? as usize;
            let mut directions = Vec::with_capacity(count);
            for _ in 0..count {
                directions.push(msg.read_u8()?);
            }
            // Client sends directions in reverse order (last-to-first)
            // Reverse to chronological order like C++ parseAutoWalk
            directions.reverse();
            GamePacket::AutoWalk { directions }
        }

        // ── Movimento cardinal ─────────────────────────────────────
        0x65 => GamePacket::Walk(Direction::North),
        0x66 => GamePacket::Walk(Direction::East),
        0x67 => GamePacket::Walk(Direction::South),
        0x68 => GamePacket::Walk(Direction::West),
        0x69 => GamePacket::StopAutoWalk,

        // ── Movimento diagonal ─────────────────────────────────────
        0x6A => GamePacket::Walk(Direction::NorthEast),
        0x6B => GamePacket::Walk(Direction::SouthEast),
        0x6C => GamePacket::Walk(Direction::SouthWest),
        0x6D => GamePacket::Walk(Direction::NorthWest),

        // ── Tutorial Change Vocation ───────────────────────────────
        0x6E => {
            let vocation_id = msg.read_u8()?;
            GamePacket::TutorialChangeVocation { vocation_id }
        }

        // ── Turn ───────────────────────────────────────────────────
        0x6F => GamePacket::Turn(Direction::North),
        0x70 => GamePacket::Turn(Direction::East),
        0x71 => GamePacket::Turn(Direction::South),
        0x72 => GamePacket::Turn(Direction::West),

        // ── Teleport (GM) ──────────────────────────────────────────
        0x73 => {
            let pos = msg.read_position()?;
            GamePacket::Teleport { pos }
        }

        // ── Start Offline Training ─────────────────────────────────
        0x74 => {
            // C++ parseStartOfflineTraining: reads skill type (0-5)
            let skill_type = msg.read_u8()?;
            GamePacket::StartOfflineTraining { skill_type }
        }

        // ── Hotkey Equip ───────────────────────────────────────────
        0x77 => {
            let sprite_id = msg.read_u16()?;
            // C++ tier is conditional on Item::items[itemId].upgradeClassification > 0
            let tier = if msg.remaining() >= 1 {
                msg.read_u8()?
            } else {
                0
            };
            GamePacket::HotkeyEquip { sprite_id, tier }
        }

        // ── Throw/Move Item ────────────────────────────────────────
        0x78 => {
            let from_pos = msg.read_position()?;
            let from_sprite = msg.read_u16()?;
            let from_stack = msg.read_u8()?;
            let to_pos = msg.read_position()?;
            let count = msg.read_u8()?;
            GamePacket::MoveObject {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                to_sprite: 0,
                to_stack: 0,
                count,
            }
        }

        // ── NPC Shop ───────────────────────────────────────────────
        0x79 => {
            let item_id = msg.read_u16()?;
            let count = msg.read_u8()?;
            GamePacket::LookInShop { item_id, count }
        }
        0x7A => {
            let item_id = msg.read_u16()?;
            let count = msg.read_u8()?;
            let amount = msg.read_u16()?; // novo protocolo: u16
            let ignore_cap = msg.read_u8()? != 0;
            let in_backpacks = msg.read_u8()? != 0;
            GamePacket::PlayerBuyOnShop {
                item_id,
                count,
                amount,
                ignore_cap,
                in_backpacks,
            }
        }
        0x7B => {
            let item_id = msg.read_u16()?;
            let count = msg.read_u8()?;
            let amount = msg.read_u16()?; // novo protocolo: u16
            let ignore_equipped = msg.read_u8()? != 0;
            GamePacket::PlayerSellOnShop {
                item_id,
                count,
                amount,
                ignore_equipped,
            }
        }
        0x7C => GamePacket::CloseShop,

        // ── Trade ──────────────────────────────────────────────────
        0x7D => {
            let pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            let player_id = msg.read_u32()?;
            GamePacket::RequestTrade {
                pos,
                sprite_id,
                stack_pos,
                player_id,
            }
        }
        0x7E => {
            let counter_offer = msg.read_u8()? != 0;
            let index = msg.read_u8()?;
            GamePacket::LookInTrade {
                counter_offer,
                index,
            }
        }
        0x7F => GamePacket::AcceptTrade,
        0x80 => GamePacket::CloseTrade,

        // ── Friend System ──────────────────────────────────────────
        0x81 => {
            let state = msg.read_u8()?;
            let title_id = if state == 0x0E && msg.remaining() >= 1 {
                Some(msg.read_u8()?)
            } else {
                None
            };
            GamePacket::FriendSystemAction { state, title_id }
        }

        // ── Use Item ───────────────────────────────────────────────
        0x82 => {
            let pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            let index = msg.read_u8()?;
            GamePacket::UseItem {
                pos,
                sprite_id,
                stack_pos,
                index,
            }
        }
        0x83 => {
            let from_pos = msg.read_position()?;
            let from_sprite = msg.read_u16()?;
            let from_stack = msg.read_u8()?;
            let to_pos = msg.read_position()?;
            let to_sprite = msg.read_u16()?;
            let to_stack = msg.read_u8()?;
            GamePacket::UseItemEx {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                to_sprite,
                to_stack,
            }
        }
        0x84 => {
            let from_pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let from_stack = msg.read_u8()?;
            let creature_id = msg.read_u32()?;
            GamePacket::UseWithCreature {
                from_pos,
                sprite_id,
                from_stack,
                creature_id,
            }
        }
        0x85 => {
            let pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            GamePacket::RotateItem {
                pos,
                sprite_id,
                stack_pos,
            }
        }

        // ── Configure ShowOff Socket ───────────────────────────────
        0x86 => {
            let pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            GamePacket::ConfigureShowOffSocket {
                pos,
                sprite_id,
                stack_pos,
            }
        }

        // ── Containers ─────────────────────────────────────────────
        0x87 => {
            let cid = msg.read_u8()?;
            GamePacket::CloseContainer { cid }
        }
        0x88 => {
            let cid = msg.read_u8()?;
            GamePacket::UpArrowContainer { cid }
        }

        // ── Text / House Window ────────────────────────────────────
        0x89 => {
            let window_text_id = msg.read_u32()?;
            let new_text = msg.read_string()?;
            GamePacket::TextWindow {
                window_text_id,
                new_text,
            }
        }
        0x8A => {
            let door_id = msg.read_u8()?;
            let id = msg.read_u32()?;
            let text = msg.read_string()?;
            GamePacket::HouseWindow { door_id, id, text }
        }

        // ── Wrapable Item ──────────────────────────────────────────
        0x8B => {
            let pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            GamePacket::WrapableItem {
                pos,
                sprite_id,
                stack_pos,
            }
        }

        // ── Look ───────────────────────────────────────────────────
        0x8C => {
            let pos = msg.read_position()?;
            let sprite_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            GamePacket::LookAt {
                pos,
                sprite_id,
                stack_pos,
            }
        }
        0x8D => {
            let creature_id = msg.read_u32()?;
            GamePacket::LookInBattleList { creature_id }
        }

        // ── Join Aggression (no-op) ────────────────────────────────
        0x8E => GamePacket::JoinAggression,

        // ── Quick Loot ─────────────────────────────────────────────
        0x8F => {
            // C++ parseQuickLoot: variant FIRST, then position
            let variant = msg.read_u8()?;
            let pos = msg.read_position()?;
            let (sprite_id, stack_pos, loot_all_corpses, auto_loot) = if variant == 2 {
                // variant 2 = loot player nearby (no extra fields)
                (0u16, 0u8, true, true)
            } else {
                let item_id = msg.read_u16()?;
                let sp = msg.read_u8()?;
                (item_id, sp, variant == 1, false)
            };
            GamePacket::QuickLoot {
                variant,
                pos,
                sprite_id,
                stack_pos,
                loot_all_corpses,
                auto_loot,
            }
        }
        0x90 => {
            let action = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::LootContainer { action, data }
        }
        0x91 => {
            // C++ parseQuickLootBlackWhitelist: reads ALL `size` items from the
            // wire even if size > 500 — sanity-cap is applied to the stored
            // vector but the wire bytes must be consumed in full to keep the
            // parser aligned with subsequent packets. Previous code looped
            // `size.min(500)` and silently left trailing bytes in the buffer.
            let filter = msg.read_u8()?;
            let size = msg.read_u16()? as usize;
            let cap = size.min(500);
            let mut item_ids = Vec::with_capacity(cap);
            for i in 0..size {
                let v = msg.read_u16()?;
                if i < cap {
                    item_ids.push(v);
                }
            }
            GamePacket::QuickLootBlackWhitelist { filter, item_ids }
        }

        // ── Depot Search ───────────────────────────────────────────
        0x92 => {
            let body = msg.read_bytes(msg.remaining())?;
            GamePacket::CyclopediaMapRequest { donation: parse_map_request(&body) }
        }
        0x93 => GamePacket::CloseDepotSearch,
        0x94 => {
            let item_id = msg.read_u16()?;
            // tier se item tem classification > 0 (simplificado: le se tem dados)
            let tier = if msg.remaining() >= 1 {
                msg.read_u8()?
            } else {
                0
            };
            GamePacket::DepotSearchItemRequest { item_id, tier }
        }
        0x95 => {
            let pos = msg.read_position()?;
            GamePacket::OpenParentContainer { pos }
        }

        // ── Chat / Say ─────────────────────────────────────────────
        0x96 => {
            let speak_type = msg.read_u8()?;
            // Mirror C++ Canary's `ProtocolGame::parseSay`:
            //   TALKTYPE_PRIVATE_TO (5) | TALKTYPE_PRIVATE_RED_TO (16) → read receiver, channelId=0
            //   TALKTYPE_CHANNEL_Y (7)  | TALKTYPE_CHANNEL_R1 (14)    → read channelId
            //   default                                                 → channelId=0, no extra fields
            //
            // Previously this matched 0x07/0x08 (CHANNEL_Y/CHANNEL_O) for
            // channel-id reads, but TALKTYPE_CHANNEL_O=8 is server→client
            // only; the client uses CHANNEL_R1=0x0E for red-channel messages.
            // The old code therefore mis-parsed red-channel chat (text fell
            // off-by-2 bytes) and dropped legitimate CHANNEL_O reflux when
            // mods relayed it. Sender-string variants 0x04/0x0A are also
            // server→client only and were spuriously consuming a string.
            let (receiver, channel_id) = match speak_type {
                0x05 | 0x10 => (msg.read_string()?, 0u16),
                0x07 | 0x0E => (String::new(), msg.read_u16()?),
                _ => (String::new(), 0u16),
            };
            let text = msg.read_string()?;
            let aim_position = read_say_aim(msg)?;
            GamePacket::Say {
                speak_type,
                receiver,
                channel_id,
                text,
                aim_position,
            }
        }
        0x97 => GamePacket::RequestChannels,
        0x98 => {
            let channel_id = msg.read_u16()?;
            GamePacket::OpenChannel { channel_id }
        }
        0x99 => {
            let channel_id = msg.read_u16()?;
            GamePacket::CloseChannel { channel_id }
        }
        0x9A => {
            let receiver = msg.read_string()?;
            GamePacket::OpenPrivateChannel { receiver }
        }
        0x9E => GamePacket::CloseNpcChannel,

        // ── Set Monster Podium ─────────────────────────────────────
        0x9F => {
            let monster_race_id = msg.read_u32()? as u16;
            let pos = msg.read_position()?;
            let item_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            let direction = msg.read_u8()?;
            let podium_visible = msg.read_u8()? != 0;
            let monster_visible = msg.read_u8()? != 0;
            GamePacket::SetMonsterPodium {
                monster_race_id,
                pos,
                item_id,
                stack_pos,
                direction,
                podium_visible,
                monster_visible,
            }
        }

        // ── Combat ─────────────────────────────────────────────────
        0xA0 => {
            // C++ parseFightModes (15.25): the leading fight mode byte is gone.
            let chase_mode = msg.read_u8()?;
            let secure_mode = msg.read_u8()?;
            GamePacket::FightModes {
                chase_mode,
                secure_mode,
            }
        }
        0xA1 => {
            let creature_id = msg.read_u32()?;
            GamePacket::Attack { creature_id }
        }
        0xA2 => {
            let creature_id = msg.read_u32()?;
            GamePacket::Follow { creature_id }
        }

        // ── Party ──────────────────────────────────────────────────
        0xA3 => {
            let creature_id = msg.read_u32()?;
            GamePacket::InviteToParty { creature_id }
        }
        0xA4 => {
            let creature_id = msg.read_u32()?;
            GamePacket::JoinParty { creature_id }
        }
        0xA5 => {
            let creature_id = msg.read_u32()?;
            GamePacket::RevokePartyInvite { creature_id }
        }
        0xA6 => {
            let creature_id = msg.read_u32()?;
            GamePacket::PassPartyLeadership { creature_id }
        }
        0xA7 => GamePacket::LeaveParty,
        0xA8 => {
            let enabled = msg.read_u8()? != 0;
            GamePacket::EnableSharedExp { enabled }
        }

        // ── Channel management ─────────────────────────────────────
        0xAA => GamePacket::CreatePrivateChannel,
        0xAB => {
            let name = msg.read_string()?;
            GamePacket::ChannelInvite { name }
        }
        0xAC => {
            let name = msg.read_string()?;
            GamePacket::ChannelExclude { name }
        }

        // ── Cyclopedia House Auction ───────────────────────────────
        0xAD => {
            let action_type = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::CyclopediaHouseAuction { action_type, data }
        }

        // ── Bosstiary ──────────────────────────────────────────────
        0xAE => GamePacket::SendBosstiary,
        0xAF => GamePacket::SendBosstiarySlots,
        0xB0 => {
            let slot_id = msg.read_u8()?;
            let boss_id = msg.read_u32()?;
            GamePacket::BosstiarySlot { slot_id, boss_id }
        }

        // ── Highscores ─────────────────────────────────────────────
        0xB1 => {
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::Highscores { data }
        }

        // ── Imbuement Window (Summer Update 2025) ──────────────────
        // C++ Imbuement_Window_t: CHOICE=0, SELECT_ITEM=1, SCROLL=2
        // Only SELECT_ITEM (1) reads pos+itemId+stackPos.
        0xB2 => {
            let imbuement_type = msg.read_u8()?;
            let (pos, item_id, stack_pos) = if imbuement_type == 1 {
                // SELECT_ITEM
                let p = msg.read_position()?;
                let id = msg.read_u16()?;
                let sp = msg.read_u8()?;
                (Some(p), id, sp)
            } else {
                (None, 0, 0)
            };
            GamePacket::ImbuementWindow {
                imbuement_type,
                pos,
                item_id,
                stack_pos,
            }
        }

        // ── Weapon Proficiency (Summer Update 2025) ────────────────
        0xB3 => {
            let proficiency_type = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::WeaponProficiency {
                proficiency_type,
                data,
            }
        }

        // ── Soul Seals ─────────────────────────────────────────────
        0xBA => {
            let race_id = msg.read_u16()?;
            GamePacket::SoulSeals { race_id }
        }

        // ── Cancel Attack/Follow ───────────────────────────────────
        0xBE => GamePacket::CancelAttackAndFollow,

        // ── Forge ──────────────────────────────────────────────────
        // C++ Canary ForgeAction_t: FUSION=0, TRANSFER=1, DUSTTOSLIVERS=2,
        //                           SLIVERSTOCORES=3, INCREASELIMIT=4
        // FUSION/TRANSFER read convergence+first_item+tier+second_item (6 bytes).
        // FUSION (non-convergence) additionally reads use_core + reduce_tier_loss (2 bytes).
        // DUSTTOSLIVERS/SLIVERSTOCORES/INCREASELIMIT read nothing extra.
        0xBF => {
            let action_type = msg.read_u8()?;
            let mut convergence = false;
            let mut first_item = 0u16;
            let mut tier = 0u8;
            let mut second_item = 0u16;
            let mut use_core = false;
            let mut reduce_tier_loss = false;

            if action_type == 0 || action_type == 1 {
                convergence = msg.read_u8()? != 0;
                first_item = msg.read_u16()?;
                tier = msg.read_u8()?;
                second_item = msg.read_u16()?;

                // FUSION non-convergence: 2 extra bytes
                if action_type == 0 && !convergence {
                    use_core = msg.read_u8()? != 0;
                    reduce_tier_loss = msg.read_u8()? != 0;
                }
            }
            GamePacket::ForgeEnter {
                action_type,
                convergence,
                first_item,
                tier,
                second_item,
                use_core,
                reduce_tier_loss,
            }
        }
        0xC0 => {
            let page = msg.read_u8()?;
            GamePacket::ForgeBrowseHistory { page }
        }

        // ── CLIENT_OPERATION_SYSTEM_INFO (Cipsoft, no-op) ──────────
        // Cipsoft envia string com nome do SO do cliente. Não catalogado em Canary/TFS.
        // Servidor consome os bytes e ignora.
        0xC1 => {
            let info = if msg.remaining() >= 2 {
                msg.read_string().unwrap_or_default()
            } else {
                String::new()
            };
            GamePacket::OperationSystemInfo { info }
        }

        // ── Select Spell Aim ───────────────────────────────────────
        0xC8 => {
            let size = msg.read_u8()? as usize;
            let mut spells = Vec::with_capacity(size.min(255));
            for _ in 0..size.min(255) {
                if msg.remaining() >= 3 {
                    let spell_id = msg.read_u16()?;
                    let aim = msg.read_u8()?;
                    spells.push((spell_id, aim));
                }
            }
            GamePacket::SelectSpellAim { spells }
        }

        // ── Update Tile (no-op) ────────────────────────────────────
        0xC9 => GamePacket::UpdateTile,

        // ── Update Container ───────────────────────────────────────
        0xCA => {
            let cid = msg.read_u8()?;
            GamePacket::UpdateContainer { cid }
        }

        // ── Browse Field ───────────────────────────────────────────
        0xCB => {
            let pos = msg.read_position()?;
            GamePacket::BrowseField { pos }
        }

        // ── Seek in Container ──────────────────────────────────────
        0xCC => {
            let cid = msg.read_u8()?;
            let index = msg.read_u16()?;
            let primary_type = msg.read_u8()?;
            GamePacket::SeekInContainer {
                cid,
                index,
                primary_type,
            }
        }

        // ── Inspection Object ──────────────────────────────────────
        0xCD => {
            let inspection_type = msg.read_u8()?;
            let data = match inspection_type {
                0 => InspectionData::NormalObject {
                    pos: msg.read_position()?,
                },
                1 => {
                    let item_id = msg.read_u16()?;
                    let count = msg.read_u8()?;
                    InspectionData::NpcTrade { item_id, count }
                }
                2 => {
                    let item_id = msg.read_u16()?;
                    let count = msg.read_u8()?;
                    InspectionData::Cyclopedia { item_id, count }
                }
                3 => {
                    let item_id = msg.read_u16()?;
                    let count = msg.read_u8()?;
                    InspectionData::Proficiency { item_id, count }
                }
                _ => InspectionData::Unknown,
            };
            GamePacket::InspectionObject {
                inspection_type,
                data,
            }
        }

        // ── Blessing Window ────────────────────────────────────────
        0xCF => GamePacket::RequestBlessingWindow,

        // ── Outfit ─────────────────────────────────────────────────
        0xD2 => GamePacket::RequestOutfit,
        // C++ parseSetOutfit: 3 variants baseadas em outfit_type.
        // 0 = Normal outfit change, 1 = Try outfit (u32 unknown), 2 = ShowOff socket/podium.
        //
        // 0xD3 conflito com modules.xml byte=211 (hireling_module) — RESOLVIDO
        // sessao 70. Quando `lua::environment::load_modules` registra um
        // handler recvbyte para 0xD3 (hireling_module.lua via modules.xml),
        // a flag `is_module_recvbyte_registered(0xD3)` vira true e a parse
        // layer emite `ModuleRecvbyte { opcode: 0xD3, raw_data }` em vez de
        // SetOutfit. O dispatcher Lua (game.rs::ModuleRecvbyte handler)
        // entao re-parseia os bytes via LuaNetworkMessage. Mirrors C++
        // `g_modules().getEventByRecvbyte(0xD3, false)` em parseSetOutfit.
        //
        // Sem modulo registrado (caso default), comportamento antigo:
        // parseamos os campos tipados de SetOutfit e despachamos via
        // PlayerToWorldMessage::SetOutfit.
        0xD3 if crate::lua::event_dispatch::is_module_recvbyte_registered(0xD3) => {
            let remaining = msg.remaining();
            let raw_data = if remaining > 0 {
                msg.read_bytes(remaining)?
            } else {
                Vec::new()
            };
            GamePacket::ModuleRecvbyte { opcode, raw_data }
        }
        0xD3 => {
            let outfit_type = msg.read_u8()?;
            let look_type = msg.read_u16()?;
            let look_head = msg.read_u8()?.min(132);
            let look_body = msg.read_u8()?.min(132);
            let look_legs = msg.read_u8()?.min(132);
            let look_feet = msg.read_u8()?.min(132);
            let look_addons = msg.read_u8()?;

            // Defaults
            let mut mount_id = 0u16;
            let mut mount_head = 0u8;
            let mut mount_body = 0u8;
            let mut mount_legs = 0u8;
            let mut mount_feet = 0u8;
            let mut is_mounted = false;
            let mut familiar = 0u16;
            let mut random_mount = false;
            let mut show_off_pos = None;
            let mut show_off_item_id = 0u16;
            let mut show_off_stack_pos = 0u8;
            let mut show_off_direction = 0u8;
            let mut show_off_visible = false;

            if outfit_type == 0 {
                // Normal outfit change
                mount_id = msg.read_u16()?;
                mount_head = msg.read_u8()?.min(132);
                mount_body = msg.read_u8()?.min(132);
                mount_legs = msg.read_u8()?.min(132);
                mount_feet = msg.read_u8()?.min(132);
                is_mounted = msg.read_u8()? != 0;
                familiar = msg.read_u16()?;
                random_mount = msg.read_u8()? != 0;
                // OTCR wings/aura/effects/shader skipped (Cipsoft client não envia)
            } else if outfit_type == 1 {
                // Try outfit — read and discard u32
                let _ = msg.read_u32()?;
            } else if outfit_type == 2 {
                // ShowOff socket (podium)
                let pos = msg.read_position()?;
                show_off_pos = Some(pos);
                show_off_item_id = msg.read_u16()?;
                show_off_stack_pos = msg.read_u8()?;
                mount_id = msg.read_u16()?;
                mount_head = msg.read_u8()?.min(132);
                mount_body = msg.read_u8()?.min(132);
                mount_legs = msg.read_u8()?.min(132);
                mount_feet = msg.read_u8()?.min(132);
                // Direction clamped 0 (NORTH) .. 3 (WEST)
                show_off_direction = msg.read_u8()?.min(3);
                show_off_visible = msg.read_u8()? != 0;
            }

            GamePacket::SetOutfit {
                outfit_type,
                look_type,
                look_head,
                look_body,
                look_legs,
                look_feet,
                look_addons,
                mount_id,
                mount_head,
                mount_body,
                mount_legs,
                mount_feet,
                is_mounted,
                familiar,
                random_mount,
                show_off_pos,
                show_off_item_id,
                show_off_stack_pos,
                show_off_direction,
                show_off_visible,
            }
        }
        0xD4 => {
            let mounted = msg.read_u8()? != 0;
            GamePacket::ToggleMount { mounted }
        }

        // ── Imbuement ──────────────────────────────────────────────
        0xD5 => {
            // C++ parseApplyImbuement: only slot + imbuementId (no protection_charm)
            let slot = msg.read_u8()?;
            let imbuement_id = msg.read_u32()?;
            GamePacket::ApplyImbuement {
                slot,
                imbuement_id,
            }
        }
        0xD6 => {
            let slot = msg.read_u8()?;
            GamePacket::ClearImbuement { slot }
        }
        0xD7 => GamePacket::CloseImbuementWindow,

        // ── VIP ────────────────────────────────────────────────────
        0xDC => {
            let name = msg.read_string()?;
            GamePacket::AddVip { name }
        }
        0xDD => {
            let player_id = msg.read_u32()?;
            GamePacket::RemoveVip { player_id }
        }
        0xDE => {
            let guid = msg.read_u32()?;
            let description = msg.read_string()?;
            // C++ parseEditVip: icon = std::min<uint32_t>(10, msg.get<uint32_t>())
            // (max icon id = 10 since 9.63).
            let icon = msg.read_u32()?.min(10);
            let notify = msg.read_u8()? != 0;
            let groups_count = msg.read_u8()? as usize;
            let mut groups = Vec::with_capacity(groups_count.min(50));
            for _ in 0..groups_count.min(50) {
                if msg.remaining() >= 1 {
                    groups.push(msg.read_u8()?);
                }
            }
            GamePacket::EditVip {
                guid,
                description,
                icon,
                notify,
                groups,
            }
        }
        0xDF => {
            let action = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::VipGroupAction { action, data }
        }

        // ── Bestiary ───────────────────────────────────────────────
        0xE1 => GamePacket::BestiarySendRaces,
        0xE2 => {
            let search = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::BestiarySendCreatures { search, data }
        }
        0xE3 => {
            let race_id = msg.read_u16()?;
            GamePacket::BestiarySendMonsterData { race_id }
        }
        0xE4 => {
            // C++ parseSendBuyCharmRune:
            //   const charmRune_t charmId = (action != 3) ? msg.getByte() : 0;
            //   const uint16_t raceId = (action == 1) ? msg.get<uint16_t>() : 0;
            // Guards `&& msg.remaining() >= N` masked malformed packets by
            // silently substituting 0 — let the read errors propagate so the
            // caller sees the protocol violation.
            let action = msg.read_u8()?;
            let charm_id = if action != 3 { msg.read_u8()? } else { 0 };
            let race_id = if action == 1 { msg.read_u16()? } else { 0 };
            GamePacket::SendBuyCharmRune {
                action,
                charm_id,
                race_id,
            }
        }

        // ── Cyclopedia Character Info ──────────────────────────────
        0xE5 => {
            let character_id = msg.read_u32()?;
            let info_type = msg.read_u8()?;
            let (page, entries_per_page) = match info_type {
                // RECENTDEATHS = 3, RECENTPVPKILLS = 4 per
                // Cipsoft / Canary `CYCLOPEDIA_CHARACTERINFO_*` enum.
                // C++ clamps: entriesPerPage min(30, max(5, val)), page max(1, val).
                // Previous code gated on {4,5} which was an off-by-one — the
                // test_harness cases in cases/cyclopedia/04_recent_deaths.yaml
                // exposed this via a length mismatch against the Canary golden.
                3 | 4 => {
                    let epp = msg.read_u16()?.max(5).min(30);
                    let p = msg.read_u16()?.max(1);
                    (p, epp)
                }
                _ => (0, 0),
            };
            GamePacket::CyclopediaCharacterInfo {
                character_id,
                info_type,
                page,
                entries_per_page,
            }
        }

        // ── Bug Report ─────────────────────────────────────────────
        0xE6 => {
            let category = msg.read_u8()?;
            let message = msg.read_string()?;
            let position = if category == 0 && msg.remaining() >= 5 {
                Some(msg.read_position()?)
            } else {
                None
            };
            GamePacket::BugReport {
                category,
                message,
                position,
            }
        }

        // ── Wheel Gem Action ───────────────────────────────────────
        // TODO(audit): handler in `game.rs::handle_wheel_gem_action` has the
        // action code mapping inverted (insert↔remove, reveal↔transfer per
        // C++ ProtocolGame::parseWheelGemAction). Parse layer here is
        // correct — owner of game.rs needs to fix the dispatch table.
        0xE7 => {
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::WheelGemAction { data }
        }

        // ── Offer Description ──────────────────────────────────────
        0xE8 => {
            let offer_id = msg.read_u32()?;
            GamePacket::OfferDescription { offer_id }
        }

        // ── Prey Action ────────────────────────────────────────────
        0xEB => {
            let slot = msg.read_u8()?;
            let action = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::PreyAction { slot, action, data }
        }

        // ── Resource Balance ───────────────────────────────────────
        0xED => {
            let resource_type = if msg.remaining() >= 1 {
                Some(msg.read_u8()?)
            } else {
                None
            };
            GamePacket::SendResourceBalance { resource_type }
        }

        // ── Greet NPC ──────────────────────────────────────────────
        0xEE => {
            let npc_id = msg.read_u32()?;
            GamePacket::Greet { npc_id }
        }

        // ── Quest ──────────────────────────────────────────────────
        0xF0 => GamePacket::QuestLog,
        0xF1 => {
            let quest_id = msg.read_u16()?;
            GamePacket::QuestLine { quest_id }
        }

        // ── GetObjectInfo (no-op) ──────────────────────────────────
        0xF3 => {
            let count = msg.read_u8()?;
            let mut data = Vec::new();
            while msg.remaining() > 0 {
                data.push(msg.read_u8()?);
            }
            GamePacket::GetObjectInfo { count, data }
        }

        // ── Market ─────────────────────────────────────────────────
        0xF4 => GamePacket::MarketLeave,
        0xF5 => {
            let browse_id = msg.read_u8()?;
            let mut item_id = 0u16;
            let mut tier = 0u8;
            // C++ parseMarketBrowse:
            //   if browseId == MARKETREQUEST_OWN_OFFERS (1)   -> playerBrowseMarketOwnOffers
            //   else if browseId == MARKETREQUEST_OWN_HISTORY (2) -> playerBrowseMarketOwnHistory
            //   else  -> read uint16 itemId + optional uint8 tier (item browse)
            // Therefore browse_id == 0 (and any value != 1/2) IS item-browse.
            // Previous `>= 3` gate dropped browse_id == 0 silently.
            if browse_id != 1 && browse_id != 2 && msg.remaining() >= 2 {
                item_id = msg.read_u16()?;
                // C++ reads tier only if upgradeClassification > 0
                let has_tier = crate::items::item_type::get_item_type(item_id)
                    .map(|it| it.upgrade_classification > 0)
                    .unwrap_or(false);
                if has_tier && msg.remaining() >= 1 {
                    tier = msg.read_u8()?;
                }
            }
            GamePacket::MarketBrowse {
                browse_id,
                item_id,
                tier,
            }
        }
        0xF6 => {
            let offer_type = msg.read_u8()?;
            let item_id = msg.read_u16()?;
            // tier is conditional on upgradeClassification.
            // Without tier: remaining = amount(2) + price(8) + anonymous(1) = 11
            // With tier: remaining = tier(1) + amount(2) + price(8) + anonymous(1) = 12
            let tier = if msg.remaining() > 11 {
                msg.read_u8()?
            } else {
                0
            };
            let amount = msg.read_u16()?;
            let price = msg.read_u64()?; // novo protocolo: u64
            let anonymous = msg.read_u8()? != 0;
            GamePacket::MarketCreateOffer {
                offer_type,
                item_id,
                tier,
                amount,
                price,
                anonymous,
            }
        }
        0xF7 => {
            let timestamp = msg.read_u32()?;
            let counter = msg.read_u16()?;
            GamePacket::MarketCancelOffer { timestamp, counter }
        }
        0xF8 => {
            let timestamp = msg.read_u32()?;
            let counter = msg.read_u16()?;
            let amount = msg.read_u16()?;
            GamePacket::MarketAcceptOffer {
                timestamp,
                counter,
                amount,
            }
        }

        // ── Modal Window Answer ────────────────────────────────────
        0xF9 => {
            let window_id = msg.read_u32()?;
            let button = msg.read_u8()?;
            let choice = msg.read_u8()?;
            GamePacket::ModalWindowAnswer {
                window_id,
                button,
                choice,
            }
        }

        // ── Reward Chest Collect ───────────────────────────────────
        0xFF => {
            let pos = msg.read_position()?;
            let item_id = msg.read_u16()?;
            let stack_pos = msg.read_u8()?;
            GamePacket::RewardChestCollect {
                pos,
                item_id,
                stack_pos,
            }
        }

        // ── Desconhecido ───────────────────────────────────────────
        // ── Cipsoft acknowledge-only opcodes ──────────────────────────
        // Lêem bytes para manter sincronia com o stream, mas não agem.
        0x10 => {
            // PurchaseSorting: u8 enabled + drain
            if msg.remaining() >= 1 { let _ = msg.read_u8()?; }
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::PurchaseSorting
        }
        0x1C => GamePacket::ConnectionPingBack,
        0x1F => {
            // PerformanceMetrics: variable telemetry blob, drain everything
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::PerformanceMetrics
        }
        0x44 => {
            // ClientVerification: string identifier
            let _ = msg.read_string().unwrap_or_default();
            GamePacket::ClientVerification
        }
        0x75 => {
            // ContainerFilters: 5-6 u8 bytes (cid, sortType, containersFirst, etc.)
            for _ in 0..6 {
                if msg.remaining() == 0 { break; }
                let _ = msg.read_u8()?;
            }
            GamePacket::ContainerFilters
        }
        0x76 => {
            // CharacterTradeConfigAction: u8 action + drain
            if msg.remaining() >= 1 { let _ = msg.read_u8()?; }
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::CharacterTradeConfigAction
        }
        0x9B => {
            let _ = msg.read_bytes(msg.remaining())?;
            GamePacket::GetGuildMessage
        }
        0x9C => {
            GamePacket::EditGuildMessage { message: msg.read_string()? }
        }
        0x9D => GamePacket::GetTextForReport {
            pos: msg.read_position()?,
            item_id: msg.read_u16()?,
            stack_pos: msg.read_u8()?,
        },
        0xC2 => {
            let _context = msg.read_u32()?;
            let action = msg.read_u8()?;
            let difficulty = if matches!(action, 0 | 2) && msg.remaining() >= 2 {
                msg.read_u16()?
            } else {
                0
            };
            let _ = msg.read_bytes(msg.remaining())?;
            GamePacket::BossDifficultySelection { action, difficulty }
        }
        0xA9 => GamePacket::DisbandParty,
        0xC3 => GamePacket::ClaimTournamentReward,
        0xC4 => {
            // TournamentInformation: drain
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::TournamentInformation
        }
        0xC6 => {
            // SubscribeToUpdates: drain
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::SubscribeToUpdates
        }
        0xC7 => {
            // TournamentLeaderboard: drain
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::TournamentLeaderboard
        }
        0xCE => {
            // InspectPlayer: u8 type + optional u32 targetId + drain
            if msg.remaining() >= 1 {
                let type_byte = msg.read_u8()?;
                if type_byte != 6 && type_byte != 7 && msg.remaining() >= 4 {
                    let _ = msg.read_u32()?;
                }
            }
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::InspectPlayer
        }
        0xD0 => {
            // TrackQuest (Quest Tracker module). The Lua module
            // `data/modules/scripts/quest_tracker/quest_tracker.lua`
            // re-parses the payload from a NetworkMessage, so we MUST
            // preserve the raw bytes — previously we drained-and-dropped
            // them, leaving the Lua handler with an empty buffer and
            // making track/untrack silently no-op for every player.
            // Wire format (validated against C++ Canary): u8 count,
            // N*u16 questIds, u8 autoTrack, u8 autoUntrack.
            let remaining = msg.remaining();
            let raw_data = if remaining > 0 {
                msg.read_bytes(remaining)?
            } else {
                Vec::new()
            };
            GamePacket::ModuleRecvbyte { opcode, raw_data }
        }
        0xD1 => {
            // MarketStatistics: u16 itemId
            if msg.remaining() >= 2 { let _ = msg.read_u16()?; }
            GamePacket::MarketStatistics
        }
        0xD8 => GamePacket::OpenRewardWall,
        0xD9 => GamePacket::DailyRewardHistory,
        0xDA => {
            // CollectDailyReward: u8 bonusShrine + u8 count + N*(u16+u8)
            let bonus_shrine = if msg.remaining() >= 1 { msg.read_u8()? } else { 0 };
            if msg.remaining() >= 1 {
                let count = msg.read_u8()?;
                for _ in 0..count {
                    if msg.remaining() < 3 { break; }
                    let _ = msg.read_u16()?;
                    let _ = msg.read_u8()?;
                }
            }
            GamePacket::CollectDailyReward { bonus_shrine }
        }
        0xDB => {
            let action = if msg.remaining() >= 1 { msg.read_u8()? } else { 0xFF };
            let donation = if action == 1 && msg.remaining() >= 6 {
                MapDonation::new(u64::from(msg.read_u16()?), u64::from(msg.read_u32()?))
            } else {
                None
            };
            let _ = msg.read_bytes(msg.remaining())?;
            GamePacket::CyclopediaMapAction { donation }
        }
        0xE0 => GamePacket::MarkGameNewsAsRead,
        0xE9 => {
            // StoreEvent (gamestore module). Wire payload (u8 eventType +
            // u32 offerId) is consumed by the Lua module handler — preserve
            // it so the dispatch sees the actual offer rather than nothing.
            // Previously this drained the bytes and the game_loop arm sent
            // an empty `raw_data: Vec::new()` to the world.
            let remaining = msg.remaining();
            let raw_data = if remaining > 0 {
                msg.read_bytes(remaining)?
            } else {
                Vec::new()
            };
            GamePacket::ModuleRecvbyte { opcode, raw_data }
        }
        0xEA => {
            // FeatureEvent: optional u8 + drain
            if msg.remaining() >= 1 { let _ = msg.read_u8()?; }
            while msg.remaining() > 0 { let _ = msg.read_u8()?; }
            GamePacket::FeatureEvent
        }
        0xEC => {
            // SetHirelingName: u32 hirelingId + string name
            if msg.remaining() >= 4 { let _ = msg.read_u32()?; }
            let _ = msg.read_string().unwrap_or_default();
            GamePacket::SetHirelingName
        }
        0xEF => {
            // TransferCurrency (gamestore module). Same problem as 0xE9:
            // the Lua module needs the raw payload (string receiver +
            // u32 amount) to know which player and how much to transfer.
            // Preserve the wire bytes for the module dispatcher instead
            // of forwarding an empty buffer.
            let remaining = msg.remaining();
            let raw_data = if remaining > 0 {
                msg.read_bytes(remaining)?
            } else {
                Vec::new()
            };
            GamePacket::ModuleRecvbyte { opcode, raw_data }
        }
        0xF2 => {
            // RuleViolationReport: u8 reason + 3 strings + optional u16
            if msg.remaining() >= 1 { let _ = msg.read_u8()?; }
            let _ = msg.read_string().unwrap_or_default();
            let _ = msg.read_string().unwrap_or_default();
            let _ = msg.read_string().unwrap_or_default();
            if msg.remaining() >= 2 { let _ = msg.read_u16()?; }
            GamePacket::RuleViolationReport
        }

        // ── Module Recvbyte (Store) ──────────────────────────────────
        // Opcodes registrados em data/modules/modules.xml como recvbyte.
        // Captura o payload inteiro para dispatch ao Lua module system.
        // 0xFA = OpenStore, 0xFB = RequestStoreOffers, 0xFC = BuyStoreOffer,
        // 0xFD = OpenTransactionHistory, 0xFE = RequestTransactionHistory.
        0xFA | 0xFB | 0xFC | 0xFD | 0xFE => {
            let remaining = msg.remaining();
            let raw_data = if remaining > 0 {
                msg.read_bytes(remaining)?
            } else {
                Vec::new()
            };
            GamePacket::ModuleRecvbyte { opcode, raw_data }
        }

        _ => GamePacket::Unknown { opcode },
    };

    Ok(Some(packet))
}

// ════════════════════════════════════════════════════════════════════════════════
// Testes
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::message::NetworkMessage;

    #[test]
    fn test_parse_walk_opcodes() {
        let mut msg = NetworkMessage::from_bytes(vec![0x65]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::Walk(Direction::North)));

        let mut msg = NetworkMessage::from_bytes(vec![0x66]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::Walk(Direction::East)));

        let mut msg = NetworkMessage::from_bytes(vec![0x6A]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::Walk(Direction::NorthEast)));

        let mut msg = NetworkMessage::from_bytes(vec![0x6D]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::Walk(Direction::NorthWest)));
    }

    #[test]
    fn test_parse_diagonal_stop() {
        let mut msg = NetworkMessage::from_bytes(vec![0x69]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::StopAutoWalk));
    }

    #[test]
    fn test_parse_logout() {
        let mut msg = NetworkMessage::from_bytes(vec![0x14]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::Logout));
    }

    #[test]
    fn test_parse_say() {
        let mut data = vec![0x96, 0x01]; // Say, speak_type=1 (normal say)
        data.extend_from_slice(&[0x05, 0x00]);
        data.extend_from_slice(b"hello");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Say { text, .. } => assert_eq!(text, "hello"),
            _ => panic!("Expected Say packet"),
        }
    }

    #[test]
    fn test_parse_attack() {
        let mut data = vec![0xA1];
        data.extend_from_slice(&42u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Attack { creature_id } => assert_eq!(creature_id, 42),
            _ => panic!("Expected Attack packet"),
        }
    }

    #[test]
    fn test_parse_modal_window() {
        let mut data = vec![0xF9];
        data.extend_from_slice(&100u32.to_le_bytes());
        data.push(1); // button
        data.push(2); // choice
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ModalWindowAnswer {
                window_id,
                button,
                choice,
            } => {
                assert_eq!(window_id, 100);
                assert_eq!(button, 1);
                assert_eq!(choice, 2);
            }
            _ => panic!("Expected ModalWindowAnswer"),
        }
    }

    #[test]
    fn test_parse_set_outfit() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        let mut data = vec![0xD3];
        data.push(0x00); // outfit_type normal
        data.extend_from_slice(&128u16.to_le_bytes()); // look_type
        data.extend_from_slice(&[78, 79, 79, 76, 0]); // head,body,legs,feet,addons
        data.extend_from_slice(&0u16.to_le_bytes()); // mount_id
        data.extend_from_slice(&[0, 0, 0, 0]); // mount colors
        data.push(0); // is_mounted
        data.extend_from_slice(&0u16.to_le_bytes()); // familiar
        data.push(0); // random_mount
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::SetOutfit {
                look_type,
                look_head,
                ..
            } => {
                assert_eq!(look_type, 128);
                assert_eq!(look_head, 78);
            }
            _ => panic!("Expected SetOutfit"),
        }
    }

    #[test]
    fn test_parse_fight_modes() {
        let data = vec![0xA0, 0x01, 0x00];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::FightModes {
                chase_mode,
                secure_mode,
            } => {
                assert_eq!(chase_mode, 1);
                assert_eq!(secure_mode, 0);
            }
            _ => panic!("Expected FightModes"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    fn parse_say_with_tail(tail: &[u8]) -> (Option<Position>, usize) {
        let mut data = vec![0x96, 0x01, 0x02, 0x00, b'h', b'i'];
        data.extend_from_slice(tail);
        let mut msg = NetworkMessage::from_bytes(data);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::Say { aim_position, .. } => (aim_position, msg.remaining()),
            _ => panic!("Expected Say"),
        }
    }

    #[test]
    fn test_parse_say_aim_tail() {
        // No tail (bots, older clients) and aim mode 0: no aimed tile.
        assert_eq!(parse_say_with_tail(&[]), (None, 0));
        assert_eq!(parse_say_with_tail(&[0x00]), (None, 0));
        // Aim mode 1 + position + sequence byte.
        assert_eq!(
            parse_say_with_tail(&[0x01, 0xE8, 0x03, 0xD0, 0x07, 0x07, 0x05]),
            (Some(Position::new(1000, 2000, 7)), 0)
        );
        // Truncated position: ignored instead of dropping the whole message.
        assert_eq!(parse_say_with_tail(&[0x01, 0xE8, 0x03]).0, None);
    }

    #[test]
    fn test_parse_empty_message() {
        let mut msg = NetworkMessage::from_bytes(vec![]);
        let result = parse_packet(&mut msg).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_parse_unknown_opcode() {
        // 0xFE is now ModuleRecvbyte, use a truly unknown opcode
        let mut msg = NetworkMessage::from_bytes(vec![0x01]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Unknown { opcode } => assert_eq!(opcode, 0x01),
            _ => panic!("Expected Unknown"),
        }
    }

    // ── ModuleRecvbyte (Store opcodes) ────────────────────────────

    #[test]
    fn test_parse_module_recvbyte_open_store() {
        // 0xFA = OpenStore — no payload
        let mut msg = NetworkMessage::from_bytes(vec![0xFA]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ModuleRecvbyte { opcode, raw_data } => {
                assert_eq!(opcode, 0xFA);
                assert!(raw_data.is_empty());
            }
            _ => panic!("Expected ModuleRecvbyte"),
        }
    }

    #[test]
    fn test_parse_module_recvbyte_with_payload() {
        // 0xFB = RequestStoreOffers — with payload bytes
        let mut data = vec![0xFB];
        data.extend_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ModuleRecvbyte { opcode, raw_data } => {
                assert_eq!(opcode, 0xFB);
                assert_eq!(raw_data, vec![0x01, 0x02, 0x03, 0x04]);
            }
            _ => panic!("Expected ModuleRecvbyte"),
        }
    }

    #[test]
    fn test_parse_module_recvbyte_all_store_opcodes() {
        // All five store opcodes (0xFA-0xFE) should parse as ModuleRecvbyte
        for opcode in [0xFA, 0xFB, 0xFC, 0xFD, 0xFE] {
            let mut msg = NetworkMessage::from_bytes(vec![opcode]);
            let packet = parse_packet(&mut msg).unwrap().unwrap();
            match packet {
                GamePacket::ModuleRecvbyte { opcode: op, .. } => {
                    assert_eq!(op, opcode);
                }
                _ => panic!("Expected ModuleRecvbyte for opcode 0x{:02X}", opcode),
            }
        }
    }

    // ── Sessao 70 — Gap 3: 0xD3 routing depends on module registry ──
    /// Sem modulo registrado, 0xD3 ainda parseia como SetOutfit (typed
    /// variant). Comportamento default — back-compat sem hireling_module.
    #[test]
    fn test_session70_opcode_d3_routes_to_set_outfit_when_no_module() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        // Garante registry vazio antes do teste (testes em paralelo
        // poderiam ter chamado register_module_recvbyte(0xD3)).
        crate::lua::event_dispatch::clear_module_recvbyte_registry();

        // Constroi um SetOutfit minimo: opcode + outfit_type + look_type
        // u16 + 5 u8s + outfit_type==0 path com mount fields.
        // Layout: 0xD3 | type=0 | look_type=128 (u16 LE) | head | body |
        //         legs | feet | addons | mount_id (u16) | mh | mb | ml |
        //         mf | is_mounted | familiar (u16) | random_mount.
        let data: Vec<u8> = vec![
            0xD3, // opcode
            0,    // outfit_type = 0 (Normal)
            128, 0, // look_type = 128 (u16 LE)
            10, 20, 30, 40, // head/body/legs/feet
            0,  // addons
            0, 0, // mount_id
            0, 0, 0, 0, // mount colors
            0,    // is_mounted
            0, 0, // familiar
            0,    // random_mount
        ];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::SetOutfit { look_type, .. } => {
                assert_eq!(look_type, 128, "look_type deve parsear corretamente");
            }
            other => panic!(
                "Expected SetOutfit when no module registered for 0xD3, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
    }

    /// Com modulo registrado (hireling_module via modules.xml), 0xD3
    /// roteia para `ModuleRecvbyte` preservando o payload bruto. Pos-test
    /// limpamos o registry para nao afetar outros tests.
    #[test]
    fn test_session70_opcode_d3_routes_to_module_when_registered() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        crate::lua::event_dispatch::clear_module_recvbyte_registry();
        crate::lua::event_dispatch::register_module_recvbyte(0xD3);

        // Payload arbitrario — module dispatcher reparseia via Lua.
        let data: Vec<u8> = vec![0xD3, 0xAA, 0xBB, 0xCC, 0xDD];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ModuleRecvbyte { opcode, raw_data } => {
                assert_eq!(opcode, 0xD3);
                assert_eq!(
                    raw_data,
                    vec![0xAA, 0xBB, 0xCC, 0xDD],
                    "payload bruto deve ser preservado para o Lua module"
                );
            }
            _ => panic!("Expected ModuleRecvbyte when 0xD3 module registered"),
        }

        crate::lua::event_dispatch::clear_module_recvbyte_registry();
    }

    // ── Ping / PingBack ────────────────────────────────────────────

    #[test]
    fn test_parse_ping() {
        let mut msg = NetworkMessage::from_bytes(vec![0x1D]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::Ping));
    }

    #[test]
    fn test_parse_ping_back() {
        let mut msg = NetworkMessage::from_bytes(vec![0x1E]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::PingBack));
    }

    // ── EnterGame ──────────────────────────────────────────────────

    #[test]
    fn test_parse_enter_game() {
        let mut msg = NetworkMessage::from_bytes(vec![0x0F]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::EnterGame));
    }

    // ── AutoWalk ───────────────────────────────────────────────────

    #[test]
    fn test_parse_autowalk() {
        let data = vec![0x64, 0x03, 0x01, 0x02, 0x03]; // 3 direcoes
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::AutoWalk { directions } => {
                assert_eq!(directions.len(), 3);
                assert_eq!(directions, vec![3, 2, 1]);
            }
            _ => panic!("Expected AutoWalk"),
        }
    }

    #[test]
    fn test_parse_autowalk_empty() {
        let data = vec![0x64, 0x00]; // 0 direcoes
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::AutoWalk { directions } => assert!(directions.is_empty()),
            _ => panic!("Expected AutoWalk"),
        }
    }

    // ── Turn ───────────────────────────────────────────────────────

    #[test]
    fn test_parse_turn_all_directions() {
        let cases = [
            (0x6F, Direction::North),
            (0x70, Direction::East),
            (0x71, Direction::South),
            (0x72, Direction::West),
        ];
        for (opcode, expected_dir) in cases {
            let mut msg = NetworkMessage::from_bytes(vec![opcode]);
            let packet = parse_packet(&mut msg).unwrap().unwrap();
            match packet {
                GamePacket::Turn(dir) => assert_eq!(dir, expected_dir, "Opcode 0x{:02X}", opcode),
                _ => panic!("Expected Turn for opcode 0x{:02X}", opcode),
            }
        }
    }

    // ── Teleport ───────────────────────────────────────────────────

    #[test]
    fn test_parse_teleport() {
        let mut data = vec![0x73];
        data.extend_from_slice(&100u16.to_le_bytes()); // x
        data.extend_from_slice(&200u16.to_le_bytes()); // y
        data.push(7); // z
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Teleport { pos } => {
                assert_eq!(pos, Position::new(100, 200, 7));
            }
            _ => panic!("Expected Teleport"),
        }
    }

    // ── ThrowItem ──────────────────────────────────────────────────

    #[test]
    fn test_parse_move_object() {
        let mut data = vec![0x78];
        // from_pos
        data.extend_from_slice(&50u16.to_le_bytes());
        data.extend_from_slice(&60u16.to_le_bytes());
        data.push(7);
        // from_sprite
        data.extend_from_slice(&1234u16.to_le_bytes());
        // from_stack
        data.push(3);
        // to_pos
        data.extend_from_slice(&70u16.to_le_bytes());
        data.extend_from_slice(&80u16.to_le_bytes());
        data.push(7);
        // count
        data.push(5);

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::MoveObject {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                to_sprite,
                to_stack,
                count,
            } => {
                assert_eq!(from_pos, Position::new(50, 60, 7));
                assert_eq!(from_sprite, 1234);
                assert_eq!(from_stack, 3);
                assert_eq!(to_pos, Position::new(70, 80, 7));
                assert_eq!(to_sprite, 0);
                assert_eq!(to_stack, 0);
                assert_eq!(count, 5);
            }
            _ => panic!("Expected MoveObject"),
        }
    }

    // ── UseItem ────────────────────────────────────────────────────

    #[test]
    fn test_parse_use_item() {
        let mut data = vec![0x82];
        data.extend_from_slice(&100u16.to_le_bytes());
        data.extend_from_slice(&200u16.to_le_bytes());
        data.push(7);
        data.extend_from_slice(&500u16.to_le_bytes()); // sprite_id
        data.push(2); // stack_pos
        data.push(0); // index
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::UseItem {
                pos,
                sprite_id,
                stack_pos,
                index,
            } => {
                assert_eq!(pos, Position::new(100, 200, 7));
                assert_eq!(sprite_id, 500);
                assert_eq!(stack_pos, 2);
                assert_eq!(index, 0);
            }
            _ => panic!("Expected UseItem"),
        }
    }

    // ── Party opcodes ──────────────────────────────────────────────

    #[test]
    fn test_parse_invite_to_party() {
        let mut data = vec![0xA3];
        data.extend_from_slice(&99u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::InviteToParty { creature_id } => assert_eq!(creature_id, 99),
            _ => panic!("Expected InviteToParty"),
        }
    }

    #[test]
    fn test_parse_leave_party() {
        let mut msg = NetworkMessage::from_bytes(vec![0xA7]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::LeaveParty));
    }

    #[test]
    fn test_parse_pass_party_leadership() {
        let mut data = vec![0xA6];
        data.extend_from_slice(&42u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::PassPartyLeadership { creature_id } => assert_eq!(creature_id, 42),
            _ => panic!("Expected PassPartyLeadership"),
        }
    }

    #[test]
    fn test_parse_enable_shared_exp() {
        let data = vec![0xA8, 0x01]; // enabled=true
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::EnableSharedExp { enabled } => assert!(enabled),
            _ => panic!("Expected EnableSharedExp"),
        }
    }

    // ── Container opcodes ──────────────────────────────────────────

    #[test]
    fn test_parse_close_container() {
        let data = vec![0x87, 0x05]; // cid=5
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::CloseContainer { cid } => assert_eq!(cid, 5),
            _ => panic!("Expected CloseContainer"),
        }
    }

    #[test]
    fn test_parse_up_arrow_container() {
        let data = vec![0x88, 0x02]; // cid=2
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::UpArrowContainer { cid } => assert_eq!(cid, 2),
            _ => panic!("Expected UpArrowContainer"),
        }
    }

    // ── VIP opcodes ────────────────────────────────────────────────

    #[test]
    fn test_parse_add_vip() {
        let mut data = vec![0xDC];
        data.extend_from_slice(&4u16.to_le_bytes()); // string len
        data.extend_from_slice(b"Test");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::AddVip { name } => assert_eq!(name, "Test"),
            _ => panic!("Expected AddVip"),
        }
    }

    #[test]
    fn test_parse_remove_vip() {
        let mut data = vec![0xDD];
        data.extend_from_slice(&42u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::RemoveVip { player_id } => assert_eq!(player_id, 42),
            _ => panic!("Expected RemoveVip"),
        }
    }

    // ── Quest opcodes ──────────────────────────────────────────────

    #[test]
    fn test_parse_quest_log() {
        let mut msg = NetworkMessage::from_bytes(vec![0xF0]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::QuestLog));
    }

    #[test]
    fn test_parse_quest_line() {
        let mut data = vec![0xF1];
        data.extend_from_slice(&123u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuestLine { quest_id } => assert_eq!(quest_id, 123),
            _ => panic!("Expected QuestLine"),
        }
    }

    // ── Market opcodes ─────────────────────────────────────────────

    #[test]
    fn test_parse_market_leave() {
        let mut msg = NetworkMessage::from_bytes(vec![0xF4]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::MarketLeave));
    }

    #[test]
    fn test_parse_market_cancel_offer() {
        let mut data = vec![0xF7];
        data.extend_from_slice(&1000u32.to_le_bytes()); // timestamp
        data.extend_from_slice(&5u16.to_le_bytes()); // counter
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::MarketCancelOffer { timestamp, counter } => {
                assert_eq!(timestamp, 1000);
                assert_eq!(counter, 5);
            }
            _ => panic!("Expected MarketCancelOffer"),
        }
    }

    #[test]
    fn test_parse_market_accept_offer() {
        let mut data = vec![0xF8];
        data.extend_from_slice(&2000u32.to_le_bytes()); // timestamp
        data.extend_from_slice(&3u16.to_le_bytes()); // counter
        data.extend_from_slice(&10u16.to_le_bytes()); // amount
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::MarketAcceptOffer {
                timestamp,
                counter,
                amount,
            } => {
                assert_eq!(timestamp, 2000);
                assert_eq!(counter, 3);
                assert_eq!(amount, 10);
            }
            _ => panic!("Expected MarketAcceptOffer"),
        }
    }

    // ── Chat channels ──────────────────────────────────────────────

    #[test]
    fn test_parse_request_channels() {
        let mut msg = NetworkMessage::from_bytes(vec![0x97]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::RequestChannels));
    }

    #[test]
    fn test_parse_open_channel() {
        let mut data = vec![0x98];
        data.extend_from_slice(&7u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::OpenChannel { channel_id } => assert_eq!(channel_id, 7),
            _ => panic!("Expected OpenChannel"),
        }
    }

    #[test]
    fn test_parse_close_channel() {
        let mut data = vec![0x99];
        data.extend_from_slice(&3u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::CloseChannel { channel_id } => assert_eq!(channel_id, 3),
            _ => panic!("Expected CloseChannel"),
        }
    }

    #[test]
    fn test_parse_close_npc_channel() {
        let mut msg = NetworkMessage::from_bytes(vec![0x9E]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::CloseNpcChannel));
    }

    // ── Follow / CancelAttack ──────────────────────────────────────

    #[test]
    fn test_parse_follow() {
        let mut data = vec![0xA2];
        data.extend_from_slice(&77u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Follow { creature_id } => assert_eq!(creature_id, 77),
            _ => panic!("Expected Follow"),
        }
    }

    #[test]
    fn test_parse_cancel_attack_and_follow() {
        let mut msg = NetworkMessage::from_bytes(vec![0xBE]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::CancelAttackAndFollow));
    }

    // ── Outfit ─────────────────────────────────────────────────────

    #[test]
    fn test_parse_request_outfit() {
        let mut msg = NetworkMessage::from_bytes(vec![0xD2]);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(packet, GamePacket::RequestOutfit));
    }

    #[test]
    fn test_parse_toggle_mount() {
        let data = vec![0xD4, 0x01]; // mounted=true
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ToggleMount { mounted } => assert!(mounted),
            _ => panic!("Expected ToggleMount"),
        }
    }

    // ── Walk all 8 directions ──────────────────────────────────────

    #[test]
    fn test_parse_walk_all_directions() {
        let cases = [
            (0x65, Direction::North),
            (0x66, Direction::East),
            (0x67, Direction::South),
            (0x68, Direction::West),
            (0x6A, Direction::NorthEast),
            (0x6B, Direction::SouthEast),
            (0x6C, Direction::SouthWest),
            (0x6D, Direction::NorthWest),
        ];
        for (opcode, expected_dir) in cases {
            let mut msg = NetworkMessage::from_bytes(vec![opcode]);
            let packet = parse_packet(&mut msg).unwrap().unwrap();
            match packet {
                GamePacket::Walk(dir) => assert_eq!(dir, expected_dir, "Opcode 0x{:02X}", opcode),
                _ => panic!("Expected Walk for opcode 0x{:02X}", opcode),
            }
        }
    }

    // ── No-op packets ──────────────────────────────────────────────

    #[test]
    fn test_parse_noop_packets() {
        // Pacotes simples sem payload
        let noops = [
            (0x8E, "JoinAggression"),
            (0xC9, "UpdateTile"),
            (0x92, "CyclopediaMapRequest"),
            (0x9B, "GetGuildMessage"),
            (0x93, "CloseDepotSearch"),
            (0xAE, "SendBosstiary"),
            (0xAF, "SendBosstiarySlots"),
            (0xE1, "BestiarySendRaces"),
            (0xAA, "CreatePrivateChannel"),
            (0xD7, "CloseImbuementWindow"),
            (0xCF, "RequestBlessingWindow"),
        ];
        for (opcode, name) in noops {
            let mut msg = NetworkMessage::from_bytes(vec![opcode]);
            let result = parse_packet(&mut msg);
            assert!(result.is_ok(), "Falhou para {name} (0x{opcode:02X})");
            assert!(
                result.unwrap().is_some(),
                "None para {name} (0x{opcode:02X})"
            );
        }
    }

    // ── 15.30 ──────────────────────────────────────────────────────

    fn parse(bytes: &[u8]) -> GamePacket {
        parse_packet(&mut NetworkMessage::from_bytes(bytes.to_vec())).unwrap().unwrap()
    }

    #[test]
    fn map_requests_find_the_donation() {
        let donation = |bytes: &[u8]| match parse(bytes) {
            GamePacket::CyclopediaMapRequest { donation }
            | GamePacket::CyclopediaMapAction { donation } => {
                donation.map(|d| (d.area_id, d.amount))
            }
            other => panic!("{other:?}"),
        };
        // 0xDB: action, area, amount, trailing byte
        assert_eq!(donation(&[0xDB, 1, 5, 0, 0x10, 0x27, 0, 0, 0]), Some((5, 10_000)));
        assert_eq!(donation(&[0xDB, 2]), None);
        assert_eq!(donation(&[0xDB, 1, 5, 0]), None);
        // 0x92: fields 5 and 6 at the top, or 1 and 2 inside a submessage
        assert_eq!(donation(&[0x92, 0x28, 7, 0x30, 0xAC, 0x02]), Some((7, 300)));
        assert_eq!(donation(&[0x92, 0x1A, 4, 0x08, 9, 0x10, 50]), Some((9, 50)));
        // Area out of range, nothing donated, cut message, length past the end
        assert_eq!(donation(&[0x92, 0x28, 0xE8, 0x07, 0x30, 1]), None);
        assert_eq!(donation(&[0x92, 0x28, 7, 0x30, 0]), None);
        assert_eq!(donation(&[0x92, 0x28, 7, 0x30, 0x80]), None);
        assert_eq!(donation(&[0x92, 0x1A, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 8, 1]), None);
        assert_eq!(donation(&[&[0x92][..], &[0xFF; 20][..]].concat()), None);
    }

    #[test]
    fn options_guild_message_report_and_boss_window() {
        assert!(matches!(
            parse(&[0x2E, 0, 1]),
            GamePacket::SetClientOption { option: 0, enabled: true }
        ));
        assert!(matches!(
            parse(&[0x9C, 2, 0, b'o', b'i']),
            GamePacket::EditGuildMessage { message } if message == "oi"
        ));
        assert!(matches!(
            parse(&[0x9D, 100, 0, 200, 0, 7, 9, 1, 3]),
            GamePacket::GetTextForReport { item_id: 265, stack_pos: 3, .. }
        ));
        assert!(matches!(
            parse(&[0xC2, 1, 0, 0, 0, 0, 12, 0, 0]),
            GamePacket::BossDifficultySelection { action: 0, difficulty: 12 }
        ));
        assert!(matches!(
            parse(&[0xC2, 1, 0, 0, 0, 1]),
            GamePacket::BossDifficultySelection { action: 1, difficulty: 0 }
        ));
    }

    // ── LookAt ─────────────────────────────────────────────────────

    #[test]
    fn test_parse_look_at() {
        let mut data = vec![0x8C];
        data.extend_from_slice(&150u16.to_le_bytes()); // x
        data.extend_from_slice(&250u16.to_le_bytes()); // y
        data.push(7); // z
        data.extend_from_slice(&999u16.to_le_bytes()); // sprite_id
        data.push(1); // stack_pos
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::LookAt {
                pos,
                sprite_id,
                stack_pos,
            } => {
                assert_eq!(pos, Position::new(150, 250, 7));
                assert_eq!(sprite_id, 999);
                assert_eq!(stack_pos, 1);
            }
            _ => panic!("Expected LookAt"),
        }
    }

    // ── Greet NPC ──────────────────────────────────────────────────

    #[test]
    fn test_parse_greet_npc() {
        let mut data = vec![0xEE];
        data.extend_from_slice(&555u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Greet { npc_id } => assert_eq!(npc_id, 555),
            _ => panic!("Expected Greet"),
        }
    }

    // ── Say com private message ────────────────────────────────────

    #[test]
    fn test_parse_say_private() {
        // TALKTYPE_PRIVATE_TO=5 is the legitimate client-emitted private
        // chat opcode; PRIVATE_FROM=4 is server→client only and should
        // NOT consume a receiver string (the default arm leaves it empty).
        let mut data = vec![0x96, 0x05]; // speak_type=5 (PRIVATE_TO)
                                         // receiver string
        data.extend_from_slice(&5u16.to_le_bytes());
        data.extend_from_slice(b"Admin");
        // text string
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(b"Hi");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Say {
                speak_type,
                receiver,
                text,
                ..
            } => {
                assert_eq!(speak_type, 0x05);
                assert_eq!(receiver, "Admin");
                assert_eq!(text, "Hi");
            }
            _ => panic!("Expected Say"),
        }
    }

    #[test]
    fn test_parse_say_channel_red_r1() {
        // TALKTYPE_CHANNEL_R1=14 (0x0E) is the red-channel flavor that the
        // client uses; it MUST read the channel id like CHANNEL_Y. Before
        // the fix, the parser branched on 0x07/0x08 and red-channel chat
        // was off-by-2 bytes (text length consumed channel id + 1).
        let mut data = vec![0x96, 0x0E]; // speak_type=14 (CHANNEL_R1)
        data.extend_from_slice(&7u16.to_le_bytes()); // channel_id=7
        data.extend_from_slice(&3u16.to_le_bytes());
        data.extend_from_slice(b"hey");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Say {
                speak_type,
                channel_id,
                text,
                receiver,
                ..
            } => {
                assert_eq!(speak_type, 0x0E);
                assert_eq!(channel_id, 7);
                assert_eq!(text, "hey");
                assert!(receiver.is_empty());
            }
            _ => panic!("Expected Say"),
        }
    }

    #[test]
    fn test_parse_say_private_red_to() {
        // TALKTYPE_PRIVATE_RED_TO=16 (0x10) is the GM red-private variant;
        // it consumes a receiver string just like PRIVATE_TO.
        let mut data = vec![0x96, 0x10];
        data.extend_from_slice(&5u16.to_le_bytes());
        data.extend_from_slice(b"Admin");
        data.extend_from_slice(&3u16.to_le_bytes());
        data.extend_from_slice(b"sup");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Say {
                speak_type,
                receiver,
                text,
                channel_id,
                ..
            } => {
                assert_eq!(speak_type, 0x10);
                assert_eq!(receiver, "Admin");
                assert_eq!(text, "sup");
                assert_eq!(channel_id, 0);
            }
            _ => panic!("Expected Say"),
        }
    }

    #[test]
    fn test_parse_say_channel() {
        let mut data = vec![0x96, 0x07]; // speak_type=7 (channel)
        data.extend_from_slice(&5u16.to_le_bytes()); // channel_id=5
                                                     // text
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(b"test");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Say {
                speak_type,
                channel_id,
                text,
                ..
            } => {
                assert_eq!(speak_type, 0x07);
                assert_eq!(channel_id, 5);
                assert_eq!(text, "test");
            }
            _ => panic!("Expected Say"),
        }
    }

    // ── Reward Chest Collect ───────────────────────────────────────

    #[test]
    fn test_parse_reward_chest_collect() {
        let mut data = vec![0xFF];
        data.extend_from_slice(&300u16.to_le_bytes());
        data.extend_from_slice(&400u16.to_le_bytes());
        data.push(8);
        data.extend_from_slice(&2000u16.to_le_bytes()); // item_id
        data.push(0); // stack_pos
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::RewardChestCollect {
                pos,
                item_id,
                stack_pos,
            } => {
                assert_eq!(pos, Position::new(300, 400, 8));
                assert_eq!(item_id, 2000);
                assert_eq!(stack_pos, 0);
            }
            _ => panic!("Expected RewardChestCollect"),
        }
    }

    // ── Extended Opcode (OTClient) ─────────────────────────────────

    #[test]
    fn test_parse_extended_opcode() {
        let mut data = vec![0x32, 0x01]; // opcode=1
        data.extend_from_slice(&6u16.to_le_bytes());
        data.extend_from_slice(b"foobar");
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ExtendedOpcode { opcode, buffer } => {
                assert_eq!(opcode, 1);
                assert_eq!(buffer, "foobar");
            }
            _ => panic!("Expected ExtendedOpcode"),
        }
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 33f — Regression tests para os 7 bugs corrigidos na sessao 9
    // ════════════════════════════════════════════════════════════════════
    //
    // Estes testes blindam contra regressao dos bugs de protocolo C2S
    // identificados em auditoria de producao. Cada teste documenta o
    // comportamento C++ esperado que foi violado pela implementacao
    // anterior. NAO ALTERAR sem revisar o C++ Canary correspondente.

    // ── BUG-S9-1: 0x74 StartOfflineTraining — falta ler skill_type ──
    #[test]
    fn test_parse_start_offline_training_reads_skill_type() {
        // C++ parseStartOfflineTraining: le 1 byte skill_type (0..=5).
        // Antes do fix da sessao 9, esse byte nao era lido — gerava desync
        // pois o proximo opcode seria interpretado a partir desse byte.
        for skill in 0u8..=5u8 {
            let bytes = vec![0x74, skill];
            let mut msg = NetworkMessage::from_bytes(bytes);
            let packet = parse_packet(&mut msg).unwrap().unwrap();
            match packet {
                GamePacket::StartOfflineTraining { skill_type } => {
                    assert_eq!(skill_type, skill, "skill_type {skill}");
                }
                _ => panic!("Expected StartOfflineTraining for skill={skill}"),
            }
            assert_eq!(msg.remaining(), 0, "consumiu exatamente 2 bytes");
        }
    }

    // ── BUG-S9-2: 0x77 HotkeyEquip — tier deve ser condicional ─────
    #[test]
    fn test_parse_hotkey_equip_without_tier() {
        // Item sem upgradeClassification: client envia apenas u16 sprite_id.
        // Total esperado: opcode(1) + sprite_id(2) = 3 bytes.
        let mut bytes = vec![0x77];
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::HotkeyEquip { sprite_id, tier } => {
                assert_eq!(sprite_id, 3210);
                assert_eq!(tier, 0, "sem byte de tier presente");
            }
            _ => panic!("Expected HotkeyEquip"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_hotkey_equip_with_tier() {
        // Item com upgradeClassification > 0: client envia sprite_id + tier u8.
        let mut bytes = vec![0x77];
        bytes.extend_from_slice(&4242u16.to_le_bytes());
        bytes.push(7); // tier
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::HotkeyEquip { sprite_id, tier } => {
                assert_eq!(sprite_id, 4242);
                assert_eq!(tier, 7);
            }
            _ => panic!("Expected HotkeyEquip"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    // ── BUG-S9-3: 0x8F QuickLoot — variant FIRST, depois position ──
    #[test]
    fn test_parse_quick_loot_variant_zero_normal() {
        // variant 0/1: variant + position + item_id u16 + stack_pos u8
        let mut bytes = vec![0x8F];
        bytes.push(0); // variant=0 (single corpse)
        bytes.extend_from_slice(&100u16.to_le_bytes()); // x
        bytes.extend_from_slice(&200u16.to_le_bytes()); // y
        bytes.push(7); // z
        bytes.extend_from_slice(&3030u16.to_le_bytes()); // item_id
        bytes.push(2); // stack_pos
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuickLoot {
                variant,
                pos,
                sprite_id,
                stack_pos,
                loot_all_corpses,
                auto_loot,
            } => {
                assert_eq!(variant, 0);
                assert_eq!(pos, Position::new(100, 200, 7));
                assert_eq!(sprite_id, 3030);
                assert_eq!(stack_pos, 2);
                assert!(!loot_all_corpses, "variant 0 nao loota tudo");
                assert!(!auto_loot);
            }
            _ => panic!("Expected QuickLoot"),
        }
    }

    #[test]
    fn test_parse_quick_loot_variant_one_loot_all() {
        // variant 1 = loot all corpses around target
        let mut bytes = vec![0x8F];
        bytes.push(1); // variant=1
        bytes.extend_from_slice(&50u16.to_le_bytes());
        bytes.extend_from_slice(&60u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&3060u16.to_le_bytes());
        bytes.push(0); // stack
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuickLoot {
                variant,
                loot_all_corpses,
                auto_loot,
                ..
            } => {
                assert_eq!(variant, 1);
                assert!(loot_all_corpses);
                assert!(!auto_loot);
            }
            _ => panic!("Expected QuickLoot"),
        }
    }

    #[test]
    fn test_parse_quick_loot_variant_two_player_nearby() {
        // variant 2 = loot player nearby (sem campos extras item_id/stack_pos)
        // Bug original: codigo lia item_id mesmo em variant 2 → leitura past-end
        let mut bytes = vec![0x8F];
        bytes.push(2); // variant=2
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(7);
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuickLoot {
                variant,
                pos,
                sprite_id,
                stack_pos,
                loot_all_corpses,
                auto_loot,
            } => {
                assert_eq!(variant, 2);
                assert_eq!(pos, Position::new(100, 100, 7));
                assert_eq!(sprite_id, 0, "variant 2 nao tem item_id");
                assert_eq!(stack_pos, 0, "variant 2 nao tem stack_pos");
                assert!(loot_all_corpses);
                assert!(auto_loot);
            }
            _ => panic!("Expected QuickLoot"),
        }
        assert_eq!(msg.remaining(), 0, "variant 2: nao consome bytes alem da pos");
    }

    // ── BUG-S9-4: 0xD5 ApplyImbuement — sem protection_charm ──
    #[test]
    fn test_parse_apply_imbuement_only_slot_and_id() {
        // C++: apenas slot u8 + imbuement_id u32. Total: opcode + 1 + 4 = 6.
        // Bug original: lia byte extra "protection_charm" inexistente,
        // causando off-by-one no proximo opcode.
        let mut bytes = vec![0xD5];
        bytes.push(3); // slot
        bytes.extend_from_slice(&0xDEADBEEFu32.to_le_bytes()); // imbuement_id
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ApplyImbuement { slot, imbuement_id } => {
                assert_eq!(slot, 3);
                assert_eq!(imbuement_id, 0xDEADBEEF);
            }
            _ => panic!("Expected ApplyImbuement"),
        }
        assert_eq!(msg.remaining(), 0, "consumiu exatamente 6 bytes total");
    }

    #[test]
    fn test_parse_clear_imbuement() {
        // 0xD6: apenas slot u8
        let bytes = vec![0xD6, 5];
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::ClearImbuement { slot } => assert_eq!(slot, 5),
            _ => panic!("Expected ClearImbuement"),
        }
    }

    // ── BUG-S9-5: 0xE5 CyclopediaCharacterInfo — clamp page+entries ──
    #[test]
    fn test_parse_cyclopedia_recent_deaths_clamps_low_values() {
        // info_type=3 (RECENTDEATHS): C++ clamps entries 5..=30, page >= 1.
        let mut bytes = vec![0xE5];
        bytes.extend_from_slice(&123u32.to_le_bytes()); // character_id
        bytes.push(3); // info_type=RECENTDEATHS
        bytes.extend_from_slice(&2u16.to_le_bytes()); // entries=2 → clamp 5
        bytes.extend_from_slice(&0u16.to_le_bytes()); // page=0 → clamp 1
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::CyclopediaCharacterInfo {
                character_id,
                info_type,
                page,
                entries_per_page,
            } => {
                assert_eq!(character_id, 123);
                assert_eq!(info_type, 3);
                assert_eq!(entries_per_page, 5, "entries clamped >= 5");
                assert_eq!(page, 1, "page clamped >= 1");
            }
            _ => panic!("Expected CyclopediaCharacterInfo"),
        }
    }

    #[test]
    fn test_parse_cyclopedia_recent_pvp_kills_clamps_high_values() {
        // info_type=4 (RECENTPVPKILLS): entries 100 → clamp 30.
        let mut bytes = vec![0xE5];
        bytes.extend_from_slice(&999u32.to_le_bytes());
        bytes.push(4); // info_type=RECENTPVPKILLS
        bytes.extend_from_slice(&100u16.to_le_bytes()); // entries=100 → 30
        bytes.extend_from_slice(&50u16.to_le_bytes()); // page=50 (sem upper clamp)
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::CyclopediaCharacterInfo {
                page,
                entries_per_page,
                ..
            } => {
                assert_eq!(entries_per_page, 30, "entries clamped <= 30");
                assert_eq!(page, 50, "page sem upper clamp");
            }
            _ => panic!("Expected CyclopediaCharacterInfo"),
        }
    }

    #[test]
    fn test_parse_cyclopedia_other_info_type_no_pagination() {
        // Outros info_types: page=0, entries_per_page=0, sem leitura extra.
        let mut bytes = vec![0xE5];
        bytes.extend_from_slice(&7u32.to_le_bytes());
        bytes.push(0); // BASEINFORMATION
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::CyclopediaCharacterInfo {
                page,
                entries_per_page,
                info_type,
                ..
            } => {
                assert_eq!(info_type, 0);
                assert_eq!(page, 0);
                assert_eq!(entries_per_page, 0);
            }
            _ => panic!("Expected CyclopediaCharacterInfo"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    // ── BUG-S9-6: 0x29 RetrieveDepotSearch — tier+retrieve_type cond ──
    #[test]
    fn test_parse_retrieve_depot_search_with_tier() {
        // Item com tier: opcode + item_id u16 + tier u8 + retrieve_type u8 = 5 bytes
        let mut bytes = vec![0x29];
        bytes.extend_from_slice(&5500u16.to_le_bytes()); // item_id
        bytes.push(3); // tier
        bytes.push(1); // retrieve_type
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::RetrieveDepotSearch {
                item_id,
                tier,
                retrieve_type,
            } => {
                assert_eq!(item_id, 5500);
                assert_eq!(tier, 3);
                assert_eq!(retrieve_type, 1);
            }
            _ => panic!("Expected RetrieveDepotSearch"),
        }
    }

    #[test]
    fn test_parse_retrieve_depot_search_without_tier() {
        // Item sem tier: opcode + item_id u16 + retrieve_type u8 = 4 bytes
        // Bug original: lia retrieve_type como tier, deixando 0 no retrieve_type.
        let mut bytes = vec![0x29];
        bytes.extend_from_slice(&3031u16.to_le_bytes()); // item_id
        bytes.push(2); // retrieve_type (sem tier antes)
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::RetrieveDepotSearch {
                item_id,
                tier,
                retrieve_type,
            } => {
                assert_eq!(item_id, 3031);
                assert_eq!(tier, 0, "sem tier byte presente");
                assert_eq!(retrieve_type, 2, "retrieve_type lido corretamente");
            }
            _ => panic!("Expected RetrieveDepotSearch"),
        }
    }

    // ── BUG-S9-7: 0xF6 MarketCreateOffer — tier condicional via remaining ──
    #[test]
    fn test_parse_market_create_offer_without_tier() {
        // Sem tier: offer_type + item_id + amount + price(u64) + anonymous = 14 bytes
        // remaining apos item_id = 11 (2+8+1) → nao le tier
        let mut bytes = vec![0xF6];
        bytes.push(1); // offer_type=BUY
        bytes.extend_from_slice(&3031u16.to_le_bytes()); // item_id
        bytes.extend_from_slice(&100u16.to_le_bytes()); // amount
        bytes.extend_from_slice(&1_000_000u64.to_le_bytes()); // price
        bytes.push(1); // anonymous=true
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::MarketCreateOffer {
                offer_type,
                item_id,
                tier,
                amount,
                price,
                anonymous,
            } => {
                assert_eq!(offer_type, 1);
                assert_eq!(item_id, 3031);
                assert_eq!(tier, 0, "remaining=11 → sem tier");
                assert_eq!(amount, 100);
                assert_eq!(price, 1_000_000);
                assert!(anonymous);
            }
            _ => panic!("Expected MarketCreateOffer"),
        }
    }

    #[test]
    fn test_parse_market_create_offer_with_tier() {
        // Com tier: offer_type + item_id + tier + amount + price + anonymous = 15 bytes
        // remaining apos item_id = 12 (1+2+8+1) → le tier
        let mut bytes = vec![0xF6];
        bytes.push(0); // offer_type=SELL
        bytes.extend_from_slice(&5500u16.to_le_bytes()); // item_id (item com tier)
        bytes.push(4); // tier
        bytes.extend_from_slice(&5u16.to_le_bytes()); // amount
        bytes.extend_from_slice(&50_000u64.to_le_bytes()); // price
        bytes.push(0); // anonymous=false
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::MarketCreateOffer {
                offer_type,
                tier,
                amount,
                price,
                anonymous,
                ..
            } => {
                assert_eq!(offer_type, 0);
                assert_eq!(tier, 4, "remaining=12 → tier lido");
                assert_eq!(amount, 5);
                assert_eq!(price, 50_000);
                assert!(!anonymous);
            }
            _ => panic!("Expected MarketCreateOffer"),
        }
    }

    // ════════════════════════════════════════════════════════════════════
    // Prioridade 2 — opcodes hot path / movement / combat / chat
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_attack_creature_id_zero_cancels() {
        // creature_id=0 cancela target (alias para CancelAttack).
        let mut bytes = vec![0xA1];
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Attack { creature_id } => assert_eq!(creature_id, 0),
            _ => panic!("Expected Attack"),
        }
    }

    #[test]
    fn test_parse_attack_max_creature_id() {
        // u32::MAX para garantir leitura em little-endian correta.
        let mut bytes = vec![0xA1];
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Attack { creature_id } => assert_eq!(creature_id, u32::MAX),
            _ => panic!("Expected Attack"),
        }
    }

    #[test]
    fn test_parse_use_item_ex() {
        // 0x83: from_pos + sprite + stack + to_pos + sprite + stack
        let mut bytes = vec![0x83];
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&2160u16.to_le_bytes()); // from_sprite (gold coin)
        bytes.push(0); // from_stack
        bytes.extend_from_slice(&110u16.to_le_bytes());
        bytes.extend_from_slice(&110u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&3000u16.to_le_bytes()); // to_sprite
        bytes.push(1); // to_stack
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::UseItemEx {
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                to_sprite,
                to_stack,
            } => {
                assert_eq!(from_pos, Position::new(100, 100, 7));
                assert_eq!(from_sprite, 2160);
                assert_eq!(from_stack, 0);
                assert_eq!(to_pos, Position::new(110, 110, 7));
                assert_eq!(to_sprite, 3000);
                assert_eq!(to_stack, 1);
            }
            _ => panic!("Expected UseItemEx"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_use_with_creature() {
        // 0x84: from_pos + sprite + stack + creature_id u32
        let mut bytes = vec![0x84];
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&2160u16.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&4242u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::UseWithCreature {
                creature_id,
                sprite_id,
                ..
            } => {
                assert_eq!(creature_id, 4242);
                assert_eq!(sprite_id, 2160);
            }
            _ => panic!("Expected UseWithCreature"),
        }
    }

    #[test]
    fn test_parse_rotate_item() {
        let mut bytes = vec![0x85];
        bytes.extend_from_slice(&50u16.to_le_bytes());
        bytes.extend_from_slice(&60u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&1234u16.to_le_bytes());
        bytes.push(2);
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::RotateItem {
                pos,
                sprite_id,
                stack_pos,
            } => {
                assert_eq!(pos, Position::new(50, 60, 7));
                assert_eq!(sprite_id, 1234);
                assert_eq!(stack_pos, 2);
            }
            _ => panic!("Expected RotateItem"),
        }
    }

    #[test]
    fn test_parse_set_outfit_try_outfit_skips_u32() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        // outfit_type=1 (try): pula u32 sem afetar mount fields
        let mut bytes = vec![0xD3];
        bytes.push(1); // try outfit
        bytes.extend_from_slice(&128u16.to_le_bytes());
        bytes.extend_from_slice(&[10, 20, 30, 40, 0]);
        bytes.extend_from_slice(&0xDEADBEEFu32.to_le_bytes()); // unknown skipped
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::SetOutfit {
                outfit_type,
                look_type,
                look_head,
                mount_id,
                is_mounted,
                ..
            } => {
                assert_eq!(outfit_type, 1);
                assert_eq!(look_type, 128);
                assert_eq!(look_head, 10);
                assert_eq!(mount_id, 0);
                assert!(!is_mounted);
            }
            _ => panic!("Expected SetOutfit"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_set_outfit_clamps_color_max_132() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        // Cores >= 133 sao clampadas para 132 (limite Tibia).
        let mut bytes = vec![0xD3];
        bytes.push(0);
        bytes.extend_from_slice(&500u16.to_le_bytes());
        bytes.push(200); // head -> 132
        bytes.push(133); // body -> 132
        bytes.push(50); // legs (no clamp)
        bytes.push(255); // feet -> 132
        bytes.push(3); // addons
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.push(0);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.push(0);
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::SetOutfit {
                look_head,
                look_body,
                look_legs,
                look_feet,
                ..
            } => {
                assert_eq!(look_head, 132);
                assert_eq!(look_body, 132);
                assert_eq!(look_legs, 50);
                assert_eq!(look_feet, 132);
            }
            _ => panic!("Expected SetOutfit"),
        }
    }

    #[test]
    fn test_parse_say_yell_no_receiver_no_channel() {
        // speak_type=0x03 (yell) ou outros tipos broadcast: nem receiver nem channel.
        let mut bytes = vec![0x96, 0x03];
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(b"YELL");
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::Say {
                speak_type,
                receiver,
                channel_id,
                text,
                ..
            } => {
                assert_eq!(speak_type, 0x03);
                assert_eq!(receiver, "");
                assert_eq!(channel_id, 0);
                assert_eq!(text, "YELL");
            }
            _ => panic!("Expected Say"),
        }
    }

    // ════════════════════════════════════════════════════════════════════
    // Prioridade 3 — variantes / branches / opcodes secundarios
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_open_private_channel() {
        let mut bytes = vec![0x9A];
        bytes.extend_from_slice(&5u16.to_le_bytes());
        bytes.extend_from_slice(b"Bobby");
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::OpenPrivateChannel { receiver } => assert_eq!(receiver, "Bobby"),
            _ => panic!("Expected OpenPrivateChannel"),
        }
    }

    #[test]
    fn test_parse_channel_invite_and_exclude() {
        // 0xAB invite
        let mut bytes = vec![0xAB];
        bytes.extend_from_slice(&3u16.to_le_bytes());
        bytes.extend_from_slice(b"Bob");
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ChannelInvite { name } => assert_eq!(name, "Bob"),
            _ => panic!("Expected ChannelInvite"),
        }
        // 0xAC exclude
        let mut bytes = vec![0xAC];
        bytes.extend_from_slice(&5u16.to_le_bytes());
        bytes.extend_from_slice(b"Alice");
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ChannelExclude { name } => assert_eq!(name, "Alice"),
            _ => panic!("Expected ChannelExclude"),
        }
    }

    #[test]
    fn test_parse_buy_item() {
        // 0x7A: item_id u16 + count u8 + amount u16 + ignore_cap u8 + in_backpacks u8
        let mut bytes = vec![0x7A];
        bytes.extend_from_slice(&2160u16.to_le_bytes()); // item_id
        bytes.push(0); // count (subtype/count)
        bytes.extend_from_slice(&50u16.to_le_bytes()); // amount
        bytes.push(1); // ignore_cap
        bytes.push(0); // in_backpacks
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::PlayerBuyOnShop {
                item_id,
                amount,
                ignore_cap,
                in_backpacks,
                ..
            } => {
                assert_eq!(item_id, 2160);
                assert_eq!(amount, 50);
                assert!(ignore_cap);
                assert!(!in_backpacks);
            }
            _ => panic!("Expected PlayerBuyOnShop"),
        }
    }

    #[test]
    fn test_parse_sell_item() {
        let mut bytes = vec![0x7B];
        bytes.extend_from_slice(&3000u16.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&25u16.to_le_bytes()); // amount u16
        bytes.push(0); // ignore_equipped
        let mut msg = NetworkMessage::from_bytes(bytes);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::PlayerSellOnShop {
                item_id,
                amount,
                ignore_equipped,
                ..
            } => {
                assert_eq!(item_id, 3000);
                assert_eq!(amount, 25);
                assert!(!ignore_equipped);
            }
            _ => panic!("Expected PlayerSellOnShop"),
        }
    }

    #[test]
    fn test_parse_close_shop() {
        let mut msg = NetworkMessage::from_bytes(vec![0x7C]);
        assert!(matches!(
            parse_packet(&mut msg).unwrap().unwrap(),
            GamePacket::CloseShop
        ));
    }

    #[test]
    fn test_parse_look_in_shop() {
        let mut bytes = vec![0x79];
        bytes.extend_from_slice(&2160u16.to_le_bytes());
        bytes.push(0);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LookInShop { item_id, count } => {
                assert_eq!(item_id, 2160);
                assert_eq!(count, 0);
            }
            _ => panic!("Expected LookInShop"),
        }
    }

    #[test]
    fn test_parse_request_trade() {
        let mut bytes = vec![0x7D];
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&2160u16.to_le_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&777u32.to_le_bytes()); // player_id
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::RequestTrade { player_id, .. } => assert_eq!(player_id, 777),
            _ => panic!("Expected RequestTrade"),
        }
    }

    #[test]
    fn test_parse_accept_close_trade() {
        let mut msg = NetworkMessage::from_bytes(vec![0x7F]);
        assert!(matches!(
            parse_packet(&mut msg).unwrap().unwrap(),
            GamePacket::AcceptTrade
        ));
        let mut msg = NetworkMessage::from_bytes(vec![0x80]);
        assert!(matches!(
            parse_packet(&mut msg).unwrap().unwrap(),
            GamePacket::CloseTrade
        ));
    }

    #[test]
    fn test_parse_join_party() {
        let mut bytes = vec![0xA4];
        bytes.extend_from_slice(&12345u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::JoinParty { creature_id } => assert_eq!(creature_id, 12345),
            _ => panic!("Expected JoinParty"),
        }
    }

    #[test]
    fn test_parse_revoke_party_invite() {
        let mut bytes = vec![0xA5];
        bytes.extend_from_slice(&88u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::RevokePartyInvite { creature_id } => assert_eq!(creature_id, 88),
            _ => panic!("Expected RevokePartyInvite"),
        }
    }

    #[test]
    fn test_parse_imbuement_window_choice_no_extra_fields() {
        // imbuement_type=0 (CHOICE): nao le pos/item_id/stack_pos
        let bytes = vec![0xB2, 0x00];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ImbuementWindow {
                imbuement_type,
                pos,
                item_id,
                stack_pos,
            } => {
                assert_eq!(imbuement_type, 0);
                assert!(pos.is_none());
                assert_eq!(item_id, 0);
                assert_eq!(stack_pos, 0);
            }
            _ => panic!("Expected ImbuementWindow"),
        }
    }

    #[test]
    fn test_parse_imbuement_window_select_item_reads_extra() {
        // imbuement_type=1 (SELECT_ITEM): pos + item_id + stack_pos
        let mut bytes = vec![0xB2, 0x01];
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&200u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        bytes.push(1);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ImbuementWindow {
                imbuement_type,
                pos,
                item_id,
                stack_pos,
            } => {
                assert_eq!(imbuement_type, 1);
                assert_eq!(pos.unwrap(), Position::new(100, 200, 7));
                assert_eq!(item_id, 3210);
                assert_eq!(stack_pos, 1);
            }
            _ => panic!("Expected ImbuementWindow"),
        }
    }

    #[test]
    fn test_parse_text_window() {
        let mut bytes = vec![0x89];
        bytes.extend_from_slice(&999u32.to_le_bytes()); // window_text_id
        bytes.extend_from_slice(&5u16.to_le_bytes());
        bytes.extend_from_slice(b"Hello");
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::TextWindow {
                window_text_id,
                new_text,
            } => {
                assert_eq!(window_text_id, 999);
                assert_eq!(new_text, "Hello");
            }
            _ => panic!("Expected TextWindow"),
        }
    }

    #[test]
    fn test_parse_house_window() {
        let mut bytes = vec![0x8A];
        bytes.push(2); // door_id
        bytes.extend_from_slice(&500u32.to_le_bytes());
        bytes.extend_from_slice(&3u16.to_le_bytes());
        bytes.extend_from_slice(b"foo");
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::HouseWindow { door_id, id, text } => {
                assert_eq!(door_id, 2);
                assert_eq!(id, 500);
                assert_eq!(text, "foo");
            }
            _ => panic!("Expected HouseWindow"),
        }
    }

    #[test]
    fn test_parse_seek_in_container() {
        let mut bytes = vec![0xCC];
        bytes.push(3); // cid
        bytes.extend_from_slice(&500u16.to_le_bytes()); // index
        bytes.push(1); // primary_type
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SeekInContainer {
                cid,
                index,
                primary_type,
            } => {
                assert_eq!(cid, 3);
                assert_eq!(index, 500);
                assert_eq!(primary_type, 1);
            }
            _ => panic!("Expected SeekInContainer"),
        }
    }

    #[test]
    fn test_parse_inspection_normal_object() {
        let mut bytes = vec![0xCD, 0x00];
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(7);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::InspectionObject {
                inspection_type,
                data: InspectionData::NormalObject { pos },
            } => {
                assert_eq!(inspection_type, 0);
                assert_eq!(pos, Position::new(100, 100, 7));
            }
            _ => panic!("Expected InspectionObject NormalObject"),
        }
    }

    #[test]
    fn test_parse_inspection_npc_trade() {
        let mut bytes = vec![0xCD, 0x01];
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        bytes.push(5);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::InspectionObject {
                inspection_type,
                data: InspectionData::NpcTrade { item_id, count },
            } => {
                assert_eq!(inspection_type, 1);
                assert_eq!(item_id, 3210);
                assert_eq!(count, 5);
            }
            _ => panic!("Expected InspectionObject NpcTrade"),
        }
    }

    #[test]
    fn test_parse_forge_fusion_non_convergence() {
        // FUSION (0) + non-convergence: action + conv + first + tier + second + use_core + reduce
        let mut bytes = vec![0xBF];
        bytes.push(0); // FUSION
        bytes.push(0); // convergence=false → le 2 bytes extras
        bytes.extend_from_slice(&3210u16.to_le_bytes()); // first_item
        bytes.push(2); // tier
        bytes.extend_from_slice(&3211u16.to_le_bytes()); // second_item
        bytes.push(1); // use_core
        bytes.push(0); // reduce_tier_loss
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ForgeEnter {
                action_type,
                convergence,
                first_item,
                tier,
                second_item,
                use_core,
                reduce_tier_loss,
            } => {
                assert_eq!(action_type, 0);
                assert!(!convergence);
                assert_eq!(first_item, 3210);
                assert_eq!(tier, 2);
                assert_eq!(second_item, 3211);
                assert!(use_core);
                assert!(!reduce_tier_loss);
            }
            _ => panic!("Expected ForgeEnter"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_forge_fusion_convergence_no_extras() {
        // FUSION + convergence: nao le use_core/reduce_tier_loss
        let mut bytes = vec![0xBF];
        bytes.push(0); // FUSION
        bytes.push(1); // convergence=true → SEM os 2 bytes extras
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        bytes.push(2);
        bytes.extend_from_slice(&3211u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ForgeEnter {
                convergence,
                use_core,
                reduce_tier_loss,
                ..
            } => {
                assert!(convergence);
                assert!(!use_core, "convergence: use_core nao lido (default)");
                assert!(!reduce_tier_loss);
            }
            _ => panic!("Expected ForgeEnter"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_forge_action_dust_to_slivers_no_payload() {
        // DUSTTOSLIVERS (2) / SLIVERSTOCORES (3) / INCREASELIMIT (4): no payload
        for action in [2u8, 3u8, 4u8] {
            let bytes = vec![0xBF, action];
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::ForgeEnter {
                    action_type,
                    first_item,
                    ..
                } => {
                    assert_eq!(action_type, action);
                    assert_eq!(first_item, 0, "action {action} sem payload");
                }
                _ => panic!("Expected ForgeEnter for action {action}"),
            }
        }
    }

    #[test]
    fn test_parse_bestiary_send_creatures() {
        let mut bytes = vec![0xE2, 0x05]; // search type=5
        bytes.extend_from_slice(&[0xAA, 0xBB, 0xCC]); // payload extra
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::BestiarySendCreatures { search, data } => {
                assert_eq!(search, 5);
                assert_eq!(data, vec![0xAA, 0xBB, 0xCC]);
            }
            _ => panic!("Expected BestiarySendCreatures"),
        }
    }

    #[test]
    fn test_parse_send_buy_charm_rune_action_one_with_race() {
        // action=1 le charm_id + race_id
        let mut bytes = vec![0xE4, 0x01];
        bytes.push(7); // charm_id
        bytes.extend_from_slice(&15u16.to_le_bytes()); // race_id
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SendBuyCharmRune {
                action,
                charm_id,
                race_id,
            } => {
                assert_eq!(action, 1);
                assert_eq!(charm_id, 7);
                assert_eq!(race_id, 15);
            }
            _ => panic!("Expected SendBuyCharmRune"),
        }
    }

    #[test]
    fn test_parse_send_buy_charm_rune_action_three_no_charm() {
        // action=3 nao le charm_id (campo gating)
        let bytes = vec![0xE4, 0x03];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SendBuyCharmRune {
                action,
                charm_id,
                race_id,
            } => {
                assert_eq!(action, 3);
                assert_eq!(charm_id, 0);
                assert_eq!(race_id, 0);
            }
            _ => panic!("Expected SendBuyCharmRune"),
        }
    }

    #[test]
    fn test_parse_player_typing() {
        let bytes = vec![0x38, 0x01];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::PlayerTyping { typing } => assert_eq!(typing, 1),
            _ => panic!("Expected PlayerTyping"),
        }
    }

    #[test]
    fn test_parse_join_aggression_no_payload() {
        // 0x8E acknowledge-only, ignorado
        let mut msg = NetworkMessage::from_bytes(vec![0x8E]);
        assert!(matches!(
            parse_packet(&mut msg).unwrap().unwrap(),
            GamePacket::JoinAggression
        ));
    }

    #[test]
    fn test_parse_friend_system_state_with_title_id() {
        // state=0x0E + title_id u8
        let bytes = vec![0x81, 0x0E, 0x07];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::FriendSystemAction { state, title_id } => {
                assert_eq!(state, 0x0E);
                assert_eq!(title_id, Some(7));
            }
            _ => panic!("Expected FriendSystemAction"),
        }
    }

    #[test]
    fn test_parse_friend_system_state_other_no_title() {
        // state=0x01 (qualquer != 0x0E): title_id = None
        let bytes = vec![0x81, 0x01];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::FriendSystemAction { state, title_id } => {
                assert_eq!(state, 0x01);
                assert!(title_id.is_none());
            }
            _ => panic!("Expected FriendSystemAction"),
        }
    }

    #[test]
    fn test_parse_select_spell_aim_multiple_spells() {
        // 0xC8: count u8 + N*(spell_id u16 + aim u8)
        let mut bytes = vec![0xC8];
        bytes.push(2); // 2 spells
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&200u16.to_le_bytes());
        bytes.push(2);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SelectSpellAim { spells } => {
                assert_eq!(spells.len(), 2);
                assert_eq!(spells[0], (100, 1));
                assert_eq!(spells[1], (200, 2));
            }
            _ => panic!("Expected SelectSpellAim"),
        }
    }

    #[test]
    fn test_parse_market_browse_history_no_extra_fields() {
        // browse_id 1 (own history) ou 2 (own offers): sem item_id/tier
        for id in [1u8, 2u8] {
            let bytes = vec![0xF5, id];
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::MarketBrowse {
                    browse_id,
                    item_id,
                    tier,
                } => {
                    assert_eq!(browse_id, id);
                    assert_eq!(item_id, 0, "browse {id}: sem item_id");
                    assert_eq!(tier, 0);
                }
                _ => panic!("Expected MarketBrowse"),
            }
        }
    }

    #[test]
    fn test_parse_market_browse_item_with_id() {
        // browse_id >= 3: le item_id (tier so se item registry tiver upgradeClassification)
        let mut bytes = vec![0xF5, 3];
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MarketBrowse {
                browse_id, item_id, ..
            } => {
                assert_eq!(browse_id, 3);
                assert_eq!(item_id, 3210);
            }
            _ => panic!("Expected MarketBrowse"),
        }
    }

    #[test]
    fn test_parse_bug_report_general_no_position() {
        // category=1 (general): sem position
        let mut bytes = vec![0xE6, 0x01];
        bytes.extend_from_slice(&5u16.to_le_bytes());
        bytes.extend_from_slice(b"oops!");
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::BugReport {
                category,
                message,
                position,
            } => {
                assert_eq!(category, 1);
                assert_eq!(message, "oops!");
                assert!(position.is_none());
            }
            _ => panic!("Expected BugReport"),
        }
    }

    #[test]
    fn test_parse_bug_report_map_with_position() {
        // category=0 (map) + position (5 bytes)
        let mut bytes = vec![0xE6, 0x00];
        bytes.extend_from_slice(&3u16.to_le_bytes());
        bytes.extend_from_slice(b"bug");
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&200u16.to_le_bytes());
        bytes.push(7);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::BugReport {
                category, position, ..
            } => {
                assert_eq!(category, 0);
                assert_eq!(position.unwrap(), Position::new(100, 200, 7));
            }
            _ => panic!("Expected BugReport"),
        }
    }

    #[test]
    fn test_parse_team_finder_member_action_zero_no_leader_id() {
        // action=0: nao le leader_id
        let bytes = vec![0x2D, 0x00];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 0);
                assert_eq!(leader_id, 0);
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_parse_team_finder_member_action_nonzero_with_leader() {
        let mut bytes = vec![0x2D, 0x02];
        bytes.extend_from_slice(&999u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 2);
                assert_eq!(leader_id, 999);
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_parse_party_analyzer_action_value_reads_prices() {
        // action=2 (PRICEVALUE): u16 size + N*(u16 item_id + u64 price)
        let mut bytes = vec![0x2B, 0x02];
        bytes.extend_from_slice(&2u16.to_le_bytes()); // 2 entries
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        bytes.extend_from_slice(&1000u64.to_le_bytes());
        bytes.extend_from_slice(&3211u16.to_le_bytes());
        bytes.extend_from_slice(&2500u64.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::PartyAnalyzerAction { action, prices } => {
                assert_eq!(action, 2);
                assert_eq!(prices.len(), 2);
                assert_eq!(prices[0], (3210, 1000));
                assert_eq!(prices[1], (3211, 2500));
            }
            _ => panic!("Expected PartyAnalyzerAction"),
        }
    }

    #[test]
    fn test_parse_party_analyzer_action_reset_no_prices() {
        // action=0 (RESET): nao le size/prices
        let bytes = vec![0x2B, 0x00];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::PartyAnalyzerAction { action, prices } => {
                assert_eq!(action, 0);
                assert!(prices.is_empty());
            }
            _ => panic!("Expected PartyAnalyzerAction"),
        }
    }

    #[test]
    fn test_parse_inventory_imbuements_tracker_open() {
        let bytes = vec![0x60, 0x01];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::InventoryImbuements { tracker_open } => assert!(tracker_open),
            _ => panic!("Expected InventoryImbuements"),
        }
    }

    #[test]
    fn test_parse_open_wheel() {
        let mut bytes = vec![0x61];
        bytes.extend_from_slice(&777u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::OpenWheel { owner_id } => assert_eq!(owner_id, 777),
            _ => panic!("Expected OpenWheel"),
        }
    }

    #[test]
    fn test_parse_resource_balance_with_type() {
        let bytes = vec![0xED, 0x05]; // resource_type=5
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SendResourceBalance { resource_type } => {
                assert_eq!(resource_type, Some(5));
            }
            _ => panic!("Expected SendResourceBalance"),
        }
    }

    #[test]
    fn test_parse_resource_balance_no_type() {
        // sem byte: resource_type = None
        let bytes = vec![0xED];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SendResourceBalance { resource_type } => assert!(resource_type.is_none()),
            _ => panic!("Expected SendResourceBalance"),
        }
    }

    #[test]
    fn test_parse_offer_description() {
        let mut bytes = vec![0xE8];
        bytes.extend_from_slice(&12345u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::OfferDescription { offer_id } => assert_eq!(offer_id, 12345),
            _ => panic!("Expected OfferDescription"),
        }
    }

    #[test]
    fn test_parse_browse_field() {
        let mut bytes = vec![0xCB];
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&200u16.to_le_bytes());
        bytes.push(7);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::BrowseField { pos } => assert_eq!(pos, Position::new(100, 200, 7)),
            _ => panic!("Expected BrowseField"),
        }
    }

    #[test]
    fn test_parse_open_parent_container() {
        let mut bytes = vec![0x95];
        bytes.extend_from_slice(&50u16.to_le_bytes());
        bytes.extend_from_slice(&60u16.to_le_bytes());
        bytes.push(7);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::OpenParentContainer { pos } => assert_eq!(pos, Position::new(50, 60, 7)),
            _ => panic!("Expected OpenParentContainer"),
        }
    }

    #[test]
    fn test_parse_update_container() {
        let bytes = vec![0xCA, 0x07];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::UpdateContainer { cid } => assert_eq!(cid, 7),
            _ => panic!("Expected UpdateContainer"),
        }
    }

    #[test]
    fn test_parse_depot_search_item_request() {
        // sem tier
        let mut bytes = vec![0x94];
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::DepotSearchItemRequest { item_id, tier } => {
                assert_eq!(item_id, 3210);
                assert_eq!(tier, 0);
            }
            _ => panic!("Expected DepotSearchItemRequest"),
        }
        // com tier
        let mut bytes = vec![0x94];
        bytes.extend_from_slice(&3210u16.to_le_bytes());
        bytes.push(4);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::DepotSearchItemRequest { tier, .. } => assert_eq!(tier, 4),
            _ => panic!("Expected DepotSearchItemRequest"),
        }
    }

    #[test]
    fn test_parse_collect_daily_reward_panel_path() {
        // bonus_shrine=1 (panel) + count + 0 entries
        let bytes = vec![0xDA, 0x01, 0x00];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::CollectDailyReward { bonus_shrine } => assert_eq!(bonus_shrine, 1),
            _ => panic!("Expected CollectDailyReward"),
        }
    }

    #[test]
    fn test_parse_set_monster_podium() {
        let mut bytes = vec![0x9F];
        bytes.extend_from_slice(&15u32.to_le_bytes()); // monster_race_id (parser le u32)
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.extend_from_slice(&100u16.to_le_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&3210u16.to_le_bytes()); // item_id
        bytes.push(1); // stack_pos
        bytes.push(2); // direction
        bytes.push(1); // podium_visible
        bytes.push(0); // monster_visible
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::SetMonsterPodium {
                monster_race_id,
                pos,
                item_id,
                stack_pos,
                direction,
                podium_visible,
                monster_visible,
            } => {
                assert_eq!(monster_race_id, 15);
                assert_eq!(pos, Position::new(100, 100, 7));
                assert_eq!(item_id, 3210);
                assert_eq!(stack_pos, 1);
                assert_eq!(direction, 2);
                assert!(podium_visible);
                assert!(!monster_visible);
            }
            _ => panic!("Expected SetMonsterPodium"),
        }
    }

    #[test]
    fn test_parse_tutorial_change_vocation() {
        let bytes = vec![0x6E, 0x03];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::TutorialChangeVocation { vocation_id } => {
                assert_eq!(vocation_id, 3);
            }
            _ => panic!("Expected TutorialChangeVocation"),
        }
    }

    #[test]
    fn test_parse_inspection_unknown_type_returns_unknown() {
        // Tipos > 3 caem em InspectionData::Unknown sem ler bytes extras.
        let bytes = vec![0xCD, 0xFF];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::InspectionObject {
                inspection_type,
                data: InspectionData::Unknown,
            } => {
                assert_eq!(inspection_type, 0xFF);
            }
            _ => panic!("Expected InspectionObject Unknown"),
        }
    }

    // ════════════════════════════════════════════════════════════════════
    // Sanity: garantir que parse nao vaza bytes do proximo opcode
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_consumes_exact_bytes_for_simple_opcodes() {
        // Cada opcode simples deve consumir apenas seus bytes — qualquer
        // sobra significa proximo opcode. Aqui vamos concatenar dois
        // opcodes e verificar que o segundo tambem parseia ok.
        let mut bytes = vec![0x14, 0x1D]; // Logout + Ping
        let mut msg = NetworkMessage::from_bytes(bytes.clone());
        let p1 = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(p1, GamePacket::Logout));
        let p2 = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(p2, GamePacket::Ping));
        assert_eq!(msg.remaining(), 0);

        // Variacao: Walk(N) + Walk(E)
        bytes = vec![0x65, 0x66];
        let mut msg = NetworkMessage::from_bytes(bytes);
        let p1 = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(p1, GamePacket::Walk(Direction::North)));
        let p2 = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(p2, GamePacket::Walk(Direction::East)));
    }

    #[test]
    fn test_parse_sequential_packets_skill_then_attack() {
        // StartOfflineTraining (sessao 9) seguido de Attack.
        // Se skill_type nao for lido, o byte 0xA1 sera consumido errado.
        let mut bytes = vec![0x74, 0x05]; // StartOfflineTraining skill=5
        bytes.push(0xA1); // Attack
        bytes.extend_from_slice(&42u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        let p1 = parse_packet(&mut msg).unwrap().unwrap();
        match p1 {
            GamePacket::StartOfflineTraining { skill_type } => assert_eq!(skill_type, 5),
            _ => panic!("Expected StartOfflineTraining"),
        }
        let p2 = parse_packet(&mut msg).unwrap().unwrap();
        match p2 {
            GamePacket::Attack { creature_id } => assert_eq!(creature_id, 42),
            _ => panic!("Expected Attack apos training (regression sessao 9)"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_sequential_apply_imbuement_then_logout() {
        // Apos D5 (slot+u32), nao deve sobrar byte para causar Logout fantasma.
        let mut bytes = vec![0xD5];
        bytes.push(2); // slot
        bytes.extend_from_slice(&100u32.to_le_bytes()); // imbuement_id
        bytes.push(0x14); // Logout
        let mut msg = NetworkMessage::from_bytes(bytes);
        let p1 = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(p1, GamePacket::ApplyImbuement { .. }));
        let p2 = parse_packet(&mut msg).unwrap().unwrap();
        assert!(matches!(p2, GamePacket::Logout));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Sessao 34c — Fase 5 unit tests (parse.rs gaps)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_edit_vip_full_payload() {
        // 0xDE EditVip — guid u32 + description string + icon u32 + notify u8 + groups_count u8 + N*u8.
        let mut data = vec![0xDE];
        data.extend_from_slice(&12345u32.to_le_bytes()); // guid
        let desc = "best friend";
        data.extend_from_slice(&(desc.len() as u16).to_le_bytes());
        data.extend_from_slice(desc.as_bytes());
        data.extend_from_slice(&7u32.to_le_bytes()); // icon
        data.push(1u8); // notify
        data.push(3u8); // groups_count
        data.push(10u8);
        data.push(20u8);
        data.push(30u8);

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::EditVip {
                guid,
                description,
                icon,
                notify,
                groups,
            } => {
                assert_eq!(guid, 12345);
                assert_eq!(description, "best friend");
                assert_eq!(icon, 7);
                assert!(notify);
                assert_eq!(groups, vec![10, 20, 30]);
            }
            _ => panic!("Expected EditVip"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_edit_vip_no_groups() {
        // EditVip com groups_count=0 deve devolver lista vazia (sem panic).
        let mut data = vec![0xDE];
        data.extend_from_slice(&1u32.to_le_bytes()); // guid
        data.extend_from_slice(&0u16.to_le_bytes()); // empty description
        data.extend_from_slice(&0u32.to_le_bytes()); // icon
        data.push(0u8); // notify=false
        data.push(0u8); // groups_count=0

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::EditVip {
                guid,
                description,
                icon,
                notify,
                groups,
            } => {
                assert_eq!(guid, 1);
                assert_eq!(description, "");
                assert_eq!(icon, 0);
                assert!(!notify);
                assert!(groups.is_empty());
            }
            _ => panic!("Expected EditVip"),
        }
    }

    #[test]
    fn test_parse_vip_group_action() {
        // 0xDF VipGroupAction — u8 action + drain remaining.
        let mut data = vec![0xDF];
        data.push(2u8); // action
        data.extend_from_slice(&[0xAA, 0xBB, 0xCC]); // payload arbitrario

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::VipGroupAction { action, data } => {
                assert_eq!(action, 2);
                assert_eq!(data, vec![0xAA, 0xBB, 0xCC]);
            }
            _ => panic!("Expected VipGroupAction"),
        }
    }

    #[test]
    fn test_parse_vip_group_action_no_payload() {
        // Apenas action, sem payload extra.
        let data = vec![0xDF, 0x01];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::VipGroupAction { action, data } => {
                assert_eq!(action, 1);
                assert!(data.is_empty());
            }
            _ => panic!("Expected VipGroupAction"),
        }
    }

    #[test]
    fn test_parse_quick_loot_black_whitelist() {
        // 0x91 — u8 filter + u16 size + N*u16 item_ids.
        let mut data = vec![0x91];
        data.push(1u8); // filter (1 = whitelist)
        data.extend_from_slice(&3u16.to_le_bytes()); // size
        data.extend_from_slice(&3031u16.to_le_bytes());
        data.extend_from_slice(&3032u16.to_le_bytes());
        data.extend_from_slice(&3035u16.to_le_bytes());

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuickLootBlackWhitelist { filter, item_ids } => {
                assert_eq!(filter, 1);
                assert_eq!(item_ids, vec![3031, 3032, 3035]);
            }
            _ => panic!("Expected QuickLootBlackWhitelist"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_quick_loot_black_whitelist_caps_at_500() {
        // Parser le todos os `size` u16s do wire (matching C++) mas armazena
        // somente os primeiros 500 (sanity cap contra DoS). Caso valido:
        // 600 declarado + 600 entregues — 500 armazenados, todos consumidos.
        let mut data = vec![0x91, 0u8];
        data.extend_from_slice(&600u16.to_le_bytes());
        for i in 0..600u16 {
            data.extend_from_slice(&i.to_le_bytes());
        }
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuickLootBlackWhitelist { filter, item_ids } => {
                assert_eq!(filter, 0);
                assert_eq!(item_ids.len(), 500, "cap de 500 aplicado");
                assert_eq!(item_ids[0], 0);
                assert_eq!(item_ids[499], 499);
            }
            _ => panic!("Expected QuickLootBlackWhitelist"),
        }
        // Todos os 600 u16s consumidos — wire alinhado para o proximo packet.
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_quick_loot_black_whitelist_truncated_errors() {
        // Wire malformed: declara 10 items mas entrega 3. Deve retornar Err
        // em vez de truncar silenciosamente — parser nao pode adivinhar onde
        // o proximo packet comeca se o stream nao corresponde ao tamanho
        // declarado (matching C++ msg.get<uint16_t> que nao tem fallback).
        let mut data = vec![0x91, 0u8];
        data.extend_from_slice(&10u16.to_le_bytes());
        for i in 0..3u16 {
            data.extend_from_slice(&i.to_le_bytes());
        }
        let mut msg = NetworkMessage::from_bytes(data);
        let result = parse_packet(&mut msg);
        assert!(
            result.is_err(),
            "Expected Err on truncated QuickLootBlackWhitelist payload, got {:?}",
            result
        );
    }

    #[test]
    fn test_parse_quick_loot_black_whitelist_empty() {
        // Filter sem items — size = 0.
        let mut data = vec![0x91, 0u8];
        data.extend_from_slice(&0u16.to_le_bytes()); // size = 0
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::QuickLootBlackWhitelist { filter, item_ids } => {
                assert_eq!(filter, 0);
                assert!(item_ids.is_empty());
            }
            _ => panic!("Expected QuickLootBlackWhitelist"),
        }
    }

    #[test]
    fn test_parse_wheel_gem_action_drains_payload() {
        // 0xE7 WheelGemAction — drain remaining para Vec<u8>.
        let mut data = vec![0xE7];
        let payload = [0x01u8, 0x02, 0x03, 0x04, 0xFF];
        data.extend_from_slice(&payload);
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::WheelGemAction { data } => assert_eq!(data, payload.to_vec()),
            _ => panic!("Expected WheelGemAction"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_wheel_gem_action_empty_payload() {
        // Payload vazio ainda deve produzir o packet (Vec vazio).
        let data = vec![0xE7];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::WheelGemAction { data } => assert!(data.is_empty()),
            _ => panic!("Expected WheelGemAction"),
        }
    }

    #[test]
    fn test_parse_operation_system_info_with_string() {
        // 0xC1 — Cipsoft envia string com info do SO.
        let info = "Windows 11 x64";
        let mut data = vec![0xC1];
        data.extend_from_slice(&(info.len() as u16).to_le_bytes());
        data.extend_from_slice(info.as_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::OperationSystemInfo { info: parsed } => {
                assert_eq!(parsed, "Windows 11 x64");
            }
            _ => panic!("Expected OperationSystemInfo"),
        }
    }

    #[test]
    fn test_parse_operation_system_info_no_payload() {
        // Sem string (remaining < 2): info vazia, no panic.
        let data = vec![0xC1];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::OperationSystemInfo { info } => assert!(info.is_empty()),
            _ => panic!("Expected OperationSystemInfo"),
        }
    }

    #[test]
    fn test_parse_set_outfit_type_two_show_off_socket() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        // 0xD3 com outfit_type=2 (ShowOff socket/podium).
        // Layout: type(1) look_type(2) head(1) body(1) legs(1) feet(1) addons(1)
        //         pos(5) item_id(2) stack_pos(1) mount_id(2) mount_head(1)
        //         mount_body(1) mount_legs(1) mount_feet(1) direction(1) visible(1)
        let mut data = vec![0xD3];
        data.push(2u8); // outfit_type = ShowOff
        data.extend_from_slice(&500u16.to_le_bytes()); // look_type
        data.push(10u8); // look_head
        data.push(20u8); // look_body
        data.push(30u8); // look_legs
        data.push(40u8); // look_feet
        data.push(3u8); // look_addons
        // Position
        data.extend_from_slice(&100u16.to_le_bytes()); // x
        data.extend_from_slice(&200u16.to_le_bytes()); // y
        data.push(7u8); // z
        data.extend_from_slice(&3000u16.to_le_bytes()); // show_off_item_id (podium)
        data.push(1u8); // show_off_stack_pos
        data.extend_from_slice(&50u16.to_le_bytes()); // mount_id
        data.push(11u8); // mount_head
        data.push(22u8); // mount_body
        data.push(33u8); // mount_legs
        data.push(44u8); // mount_feet
        data.push(2u8); // direction (0..=3 esperado, 2 = SOUTH)
        data.push(1u8); // visible

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::SetOutfit {
                outfit_type,
                look_type,
                look_head,
                look_body,
                look_legs,
                look_feet,
                look_addons,
                show_off_pos,
                show_off_item_id,
                show_off_stack_pos,
                show_off_direction,
                show_off_visible,
                mount_id,
                mount_head,
                mount_body,
                mount_legs,
                mount_feet,
                ..
            } => {
                assert_eq!(outfit_type, 2);
                assert_eq!(look_type, 500);
                assert_eq!(look_head, 10);
                assert_eq!(look_body, 20);
                assert_eq!(look_legs, 30);
                assert_eq!(look_feet, 40);
                assert_eq!(look_addons, 3);
                assert!(show_off_pos.is_some());
                let pos = show_off_pos.unwrap();
                assert_eq!(pos.x, 100);
                assert_eq!(pos.y, 200);
                assert_eq!(pos.z, 7);
                assert_eq!(show_off_item_id, 3000);
                assert_eq!(show_off_stack_pos, 1);
                assert_eq!(mount_id, 50);
                assert_eq!(mount_head, 11);
                assert_eq!(mount_body, 22);
                assert_eq!(mount_legs, 33);
                assert_eq!(mount_feet, 44);
                assert_eq!(show_off_direction, 2);
                assert!(show_off_visible);
            }
            _ => panic!("Expected SetOutfit type=2"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_set_outfit_type_two_clamps_direction_to_3() {
        let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
        // direction > 3 deve ser clamped a 3 (NORTH..WEST = 0..3).
        let mut data = vec![0xD3];
        data.push(2u8); // outfit_type = 2
        data.extend_from_slice(&100u16.to_le_bytes()); // look_type
        for _ in 0..5 { data.push(0u8); } // head/body/legs/feet/addons
        // Position
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.push(0u8);
        data.extend_from_slice(&0u16.to_le_bytes()); // item_id
        data.push(0u8); // stack_pos
        data.extend_from_slice(&0u16.to_le_bytes()); // mount_id
        for _ in 0..4 { data.push(0u8); } // mount colors
        data.push(99u8); // direction overflow — deve clampar a 3
        data.push(0u8); // visible=false

        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::SetOutfit { show_off_direction, show_off_visible, .. } => {
                assert_eq!(show_off_direction, 3, "direction deve ser clamped a 3");
                assert!(!show_off_visible);
            }
            _ => panic!("Expected SetOutfit"),
        }
    }

    #[test]
    fn test_parse_autowalk_max_directions_1024() {
        // Stress: AutoWalk com count=255 (max u8) — no panic, todas devem ser lidas.
        let count: u8 = 255;
        let mut data = vec![0x64, count];
        for i in 0..count {
            // direcao arbitraria (1-8)
            data.push((i % 8) + 1);
        }
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::AutoWalk { directions } => {
                assert_eq!(directions.len(), count as usize);
                // C++ paridade: client envia em ordem reversa, parser inverte
                // para chronological. Verificar que vetor tem todos elementos.
            }
            _ => panic!("Expected AutoWalk"),
        }
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_parse_autowalk_truncated_count_returns_error() {
        // Se count diz 10 mas so existem 3 directions, parser deve retornar
        // erro (read_u8 falha por past end). Documenta comportamento atual.
        let mut data = vec![0x64, 10u8];
        for _ in 0..3u8 {
            data.push(1u8);
        }
        let mut msg = NetworkMessage::from_bytes(data);
        let result = parse_packet(&mut msg);
        // Esperamos erro (past end). Se mudar para Ok com vetor truncado,
        // teste falha e documenta a mudanca.
        assert!(
            result.is_err(),
            "AutoWalk truncado deve retornar Err (count > bytes restantes)"
        );
    }

    #[test]
    fn test_parse_autowalk_zero_directions() {
        // count=0 — vetor vazio, sem panic.
        let data = vec![0x64, 0u8];
        let mut msg = NetworkMessage::from_bytes(data);
        let packet = parse_packet(&mut msg).unwrap().unwrap();
        match packet {
            GamePacket::AutoWalk { directions } => assert!(directions.is_empty()),
            _ => panic!("Expected AutoWalk"),
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fuzz / Property-based tests (Fase 8a — sessao 35a)
    // ════════════════════════════════════════════════════════════════════════
    //
    // Invariante central: `parse_packet` deve sempre retornar um Result
    // (Ok ou Err) para QUALQUER &[u8] de input — nunca pode panicar, fazer
    // overflow aritmetico, indexar fora de bounds, ou hangar em loop infinito.
    //
    // Cobertura: opcodes que tem maior chance de panico (autowalk com count
    // arbitrario, strings com length declarado, packets com nested loops,
    // outfit, fight modes, etc.).

    use proptest::prelude::*;

    /// Helper: roda parse_packet num input arbitrario e garante zero panics.
    fn assert_no_panic(input: &[u8]) {
        let mut msg = NetworkMessage::from_bytes(input.to_vec());
        // Result::Ok (parsed) ou Err (truncated/invalid) sao ambos validos.
        // O que nao queremos e panic.
        let _ = parse_packet(&mut msg);
    }

    proptest! {
        // proptest defaults: 256 cases per test
        #![proptest_config(ProptestConfig {
            cases: 256,
            max_shrink_iters: 64,
            .. ProptestConfig::default()
        })]

        /// Property: input vazio nao panica.
        #[test]
        fn prop_parse_empty_never_panics(_dummy in any::<u8>()) {
            assert_no_panic(&[]);
        }

        /// Property: qualquer single-byte opcode nao panica.
        /// Cobre todos os 256 valores possiveis do opcode byte.
        #[test]
        fn prop_parse_single_byte_never_panics(opcode in any::<u8>()) {
            assert_no_panic(&[opcode]);
        }

        /// Property: bytes arbitrarios apos qualquer opcode nao panicam.
        /// Esse e o caso mais geral — fuzz puro.
        #[test]
        fn prop_parse_arbitrary_input_never_panics(
            input in proptest::collection::vec(any::<u8>(), 0..512)
        ) {
            assert_no_panic(&input);
        }

        /// Property: AutoWalk (0x64) com qualquer count + directions arbitrarias.
        /// Stress no loop interno que le `count` directions.
        #[test]
        fn prop_parse_autowalk_never_panics(
            count in any::<u8>(),
            tail in proptest::collection::vec(any::<u8>(), 0..300)
        ) {
            let mut buf = vec![0x64u8, count];
            buf.extend_from_slice(&tail);
            assert_no_panic(&buf);
        }

        /// Property: Walk opcodes (0x65..=0x6D) nao panicam com qualquer payload.
        #[test]
        fn prop_parse_walk_opcodes_never_panic(
            opcode in 0x65u8..=0x6D,
            tail in proptest::collection::vec(any::<u8>(), 0..32)
        ) {
            let mut buf = vec![opcode];
            buf.extend_from_slice(&tail);
            assert_no_panic(&buf);
        }

        /// Property: Say (0x96) com speak_type + string length arbitrarios.
        /// String pode ter length declarado > bytes disponiveis — deve retornar Err.
        #[test]
        fn prop_parse_say_never_panics(
            speak_type in any::<u8>(),
            len_lo in any::<u8>(),
            len_hi in any::<u8>(),
            payload in proptest::collection::vec(any::<u8>(), 0..200)
        ) {
            let mut buf = vec![0x96u8, speak_type];
            // possivel channel_id (u16) ou receiver string — deixa o parser decidir
            buf.push(len_lo);
            buf.push(len_hi);
            buf.extend_from_slice(&payload);
            assert_no_panic(&buf);
        }

        /// Property: UseItem (0x82) com Position arbitraria.
        #[test]
        fn prop_parse_use_item_never_panics(
            tail in proptest::collection::vec(any::<u8>(), 0..32)
        ) {
            let mut buf = vec![0x82u8];
            buf.extend_from_slice(&tail);
            assert_no_panic(&buf);
        }

        /// Property: UseItemEx (0x83) — dois Positions seguidos.
        #[test]
        fn prop_parse_use_item_ex_never_panics(
            tail in proptest::collection::vec(any::<u8>(), 0..64)
        ) {
            let mut buf = vec![0x83u8];
            buf.extend_from_slice(&tail);
            assert_no_panic(&buf);
        }

        /// Property: Attack (0xA1) — creature_id u32.
        #[test]
        fn prop_parse_attack_never_panics(
            creature_id in any::<u32>()
        ) {
            let mut buf = vec![0xA1u8];
            buf.extend_from_slice(&creature_id.to_le_bytes());
            assert_no_panic(&buf);
        }

        /// Property: SetOutfit (0xD3) — varios outfit_type, todos os byte tails.
        #[test]
        fn prop_parse_set_outfit_never_panics(
            outfit_type in any::<u8>(),
            tail in proptest::collection::vec(any::<u8>(), 0..64)
        ) {
            let _registry = crate::lua::event_dispatch::lock_module_recvbyte_for_test();
            let mut buf = vec![0xD3u8, outfit_type];
            buf.extend_from_slice(&tail);
            assert_no_panic(&buf);
        }

        /// Property: STASH (0x28) — action + inner data arbitrario.
        #[test]
        fn prop_parse_stash_never_panics(
            action in any::<u8>(),
            tail in proptest::collection::vec(any::<u8>(), 0..200)
        ) {
            let mut buf = vec![0x28u8, action];
            buf.extend_from_slice(&tail);
            assert_no_panic(&buf);
        }

        /// Property: AddVip (0xDC) — string length e payload arbitrarios.
        #[test]
        fn prop_parse_add_vip_never_panics(
            str_len in any::<u16>(),
            payload in proptest::collection::vec(any::<u8>(), 0..256)
        ) {
            let mut buf = vec![0xDCu8];
            buf.extend_from_slice(&str_len.to_le_bytes());
            buf.extend_from_slice(&payload);
            assert_no_panic(&buf);
        }
    }

    // ────────────────────────────────────────────────────────────────────────
    // Edge-case unit tests para parsers (Fase 8a — sessao 35a)
    // ────────────────────────────────────────────────────────────────────────

    #[test]
    fn test_edge_empty_message_returns_ok_none() {
        // Mensagem vazia deve retornar Ok(None) (sem opcode → nada a fazer).
        let mut msg = NetworkMessage::from_bytes(vec![]);
        let result = parse_packet(&mut msg);
        assert!(result.is_ok());
        assert!(result.unwrap().is_none());
    }

    #[test]
    fn test_edge_truncated_attack_returns_err() {
        // Attack precisa u32 (4 bytes) mas so temos 2.
        let mut msg = NetworkMessage::from_bytes(vec![0xA1, 0x01, 0x02]);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_edge_truncated_say_string_returns_err() {
        // Say diz string de 100 bytes mas so temos 5.
        let mut data = vec![0x96, 0x01]; // opcode + speak_type=normal_say
        data.extend_from_slice(&100u16.to_le_bytes()); // length=100
        data.extend_from_slice(b"Hello"); // so 5 bytes
        let mut msg = NetworkMessage::from_bytes(data);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_edge_string_length_mismatch_oversized() {
        // AddVip com string length declarado u16::MAX e zero payload — deve falhar limpo.
        let mut data = vec![0xDC];
        data.extend_from_slice(&u16::MAX.to_le_bytes()); // length=65535
        let mut msg = NetworkMessage::from_bytes(data);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_edge_autowalk_count_zero_returns_empty() {
        // count=0 → vetor vazio + sem leitura adicional
        let mut msg = NetworkMessage::from_bytes(vec![0x64, 0]);
        let p = parse_packet(&mut msg).unwrap().unwrap();
        match p {
            GamePacket::AutoWalk { directions } => assert!(directions.is_empty()),
            _ => panic!("expected AutoWalk"),
        }
    }

    #[test]
    fn test_edge_autowalk_truncated_count_returns_err() {
        // count=255 mas so 5 directions presentes
        let mut data = vec![0x64, 255];
        data.extend(std::iter::repeat(1u8).take(5));
        let mut msg = NetworkMessage::from_bytes(data);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_edge_unknown_opcode_does_not_panic() {
        // Opcode 0xFF nao e mapeado — deve retornar Ok(Some(Unknown)) ou Err sem panic.
        let mut msg = NetworkMessage::from_bytes(vec![0xFFu8]);
        let _ = parse_packet(&mut msg); // ok ou err — apenas garantir que nao panica
    }

    #[test]
    fn test_edge_use_item_truncated_position_returns_err() {
        // UseItem precisa Position (5 bytes) + sprite_id (2) + stack_pos (1) + index (1)
        // Damos so 3 bytes.
        let mut msg = NetworkMessage::from_bytes(vec![0x82, 0x01, 0x02, 0x03]);
        assert!(parse_packet(&mut msg).is_err());
    }

    /// Smoke-test deterministico: 10000 inputs randomizados via SmallRng.
    /// Funciona como rede de seguranca extra independente do proptest.
    #[test]
    fn test_fuzz_loop_10k_iterations_no_panic() {
        use rand::{rngs::SmallRng, Rng, RngCore, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xCAFEBABE_DEADBEEF);
        for _ in 0..10_000 {
            let len = rng.gen_range(0..256);
            let mut buf = vec![0u8; len];
            rng.fill_bytes(&mut buf);
            let mut msg = NetworkMessage::from_bytes(buf);
            let _ = parse_packet(&mut msg);
        }
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 45 — Fase 9o: round-trip tests para 0x2C/0x2D/0x32
    // ════════════════════════════════════════════════════════════════════

    // Helper: round-trip decode an arbitrary hex-prefix; assertion that
    // parse + re-decode is stable.

    #[test]
    fn test_team_finder_leader_action_zero_empty_payload() {
        // 0x2C action=0 sem payload extra
        let bytes = vec![0x2C, 0x00];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LeaderFinderWindow { action, data } => {
                assert_eq!(action, 0);
                assert!(data.is_empty());
            }
            _ => panic!("Expected LeaderFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_leader_action_with_payload_consumes_all() {
        // 0x2C action=5 + 4 raw bytes — devem ir todos para `data`
        let bytes = vec![0x2C, 0x05, 0xAA, 0xBB, 0xCC, 0xDD];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LeaderFinderWindow { action, data } => {
                assert_eq!(action, 5);
                assert_eq!(data, vec![0xAA, 0xBB, 0xCC, 0xDD]);
            }
            _ => panic!("Expected LeaderFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_leader_action_max_byte() {
        // u8::MAX action — limites do tipo
        let bytes = vec![0x2C, 0xFF];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LeaderFinderWindow { action, data } => {
                assert_eq!(action, 0xFF);
                assert!(data.is_empty());
            }
            _ => panic!("Expected LeaderFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_leader_action_one_byte_payload() {
        let bytes = vec![0x2C, 0x10, 0x42];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LeaderFinderWindow { action, data } => {
                assert_eq!(action, 0x10);
                assert_eq!(data, vec![0x42]);
            }
            _ => panic!("Expected LeaderFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_member_action_zero_with_extra_bytes_no_read() {
        // action=0: nao deve ler leader_id mesmo se houver bytes extras.
        let bytes = vec![0x2D, 0x00, 0xAA, 0xBB, 0xCC, 0xDD];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 0);
                assert_eq!(leader_id, 0, "action=0 nao le leader_id");
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_member_action_nonzero_too_few_bytes_falls_back_to_zero() {
        // action=1 mas so 3 bytes seguem (precisa 4 para u32) → leader_id=0
        let bytes = vec![0x2D, 0x01, 0x00, 0x01, 0x02];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 1);
                assert_eq!(leader_id, 0, "remaining<4 nao le leader_id");
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_member_action_nonzero_with_max_leader_id() {
        let mut bytes = vec![0x2D, 0xFE];
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 0xFE);
                assert_eq!(leader_id, u32::MAX);
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_extended_opcode_zero_opcode_empty_string() {
        // opcode=0, string vazia (u16 size=0)
        let mut bytes = vec![0x32, 0x00];
        bytes.extend_from_slice(&0u16.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ExtendedOpcode { opcode, buffer } => {
                assert_eq!(opcode, 0);
                assert_eq!(buffer, "");
            }
            _ => panic!("Expected ExtendedOpcode"),
        }
    }

    #[test]
    fn test_extended_opcode_max_opcode_value() {
        let mut bytes = vec![0x32, 0xFF];
        bytes.extend_from_slice(&3u16.to_le_bytes());
        bytes.extend_from_slice(b"abc");
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ExtendedOpcode { opcode, buffer } => {
                assert_eq!(opcode, 0xFF);
                assert_eq!(buffer, "abc");
            }
            _ => panic!("Expected ExtendedOpcode"),
        }
    }

    #[test]
    fn test_extended_opcode_long_payload_512_bytes() {
        let payload = "x".repeat(512);
        let mut bytes = vec![0x32, 0x42];
        bytes.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes.extend_from_slice(payload.as_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ExtendedOpcode { opcode, buffer } => {
                assert_eq!(opcode, 0x42);
                assert_eq!(buffer.len(), 512);
                assert_eq!(buffer, payload);
            }
            _ => panic!("Expected ExtendedOpcode"),
        }
    }

    #[test]
    fn test_extended_opcode_cp1252_payload() {
        // The Tibia client encodes strings as Windows-1252, NOT UTF-8.
        // Send the equivalent CP-1252 byte sequence and verify the parser
        // upgrades it to a valid UTF-8 `String` losslessly.
        // "café résumé naïve ñ" ↔ CP-1252:
        //   c a f é   = 0x63 0x61 0x66 0xE9
        //   space     = 0x20
        //   r é s u m é = 0x72 0xE9 0x73 0x75 0x6D 0xE9
        //   space     = 0x20
        //   n a ï v e = 0x6E 0x61 0xEF 0x76 0x65
        //   space     = 0x20
        //   ñ        = 0xF1
        let cp1252_bytes: [u8; 19] = [
            0x63, 0x61, 0x66, 0xE9, 0x20,
            0x72, 0xE9, 0x73, 0x75, 0x6D, 0xE9, 0x20,
            0x6E, 0x61, 0xEF, 0x76, 0x65, 0x20,
            0xF1,
        ];
        let mut bytes = vec![0x32, 0x10];
        bytes.extend_from_slice(&(cp1252_bytes.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&cp1252_bytes);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ExtendedOpcode { opcode, buffer } => {
                assert_eq!(opcode, 0x10);
                assert_eq!(buffer, "café résumé naïve ñ");
                assert!(!buffer.contains('\u{FFFD}'),
                    "CP-1252 decode must not introduce replacement chars");
            }
            _ => panic!("Expected ExtendedOpcode"),
        }
    }

    #[test]
    fn test_extended_opcode_truncated_after_opcode_returns_err() {
        // Apos opcode (1B), faltam os 2B do u16 size.
        let bytes = vec![0x32, 0x05];
        let mut msg = NetworkMessage::from_bytes(bytes);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_extended_opcode_truncated_payload_returns_err() {
        // size=10 mas so 5 bytes apos.
        let mut bytes = vec![0x32, 0x07];
        bytes.extend_from_slice(&10u16.to_le_bytes());
        bytes.extend(vec![b'a'; 5]);
        let mut msg = NetworkMessage::from_bytes(bytes);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_team_finder_leader_action_large_payload_64_bytes() {
        let payload: Vec<u8> = (0..64u8).collect();
        let mut bytes = vec![0x2C, 0x07];
        bytes.extend_from_slice(&payload);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LeaderFinderWindow { action, data } => {
                assert_eq!(action, 0x07);
                assert_eq!(data.len(), 64);
                assert_eq!(data, payload);
            }
            _ => panic!("Expected LeaderFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_member_action_one_minimum_leader() {
        let mut bytes = vec![0x2D, 0x01];
        bytes.extend_from_slice(&1u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 1);
                assert_eq!(leader_id, 1);
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_leader_round_trip_idempotent_for_known_actions() {
        // Para todas action 0..=10 sem payload, parse deve retornar action exato e data=[].
        for action in 0u8..=10 {
            let bytes = vec![0x2C, action];
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::LeaderFinderWindow { action: a, data } => {
                    assert_eq!(a, action);
                    assert!(data.is_empty());
                }
                _ => panic!("Expected LeaderFinderWindow for action={}", action),
            }
        }
    }

    #[test]
    fn test_team_finder_member_round_trip_action_zero_thru_ten() {
        for action in 0u8..=10 {
            let mut bytes = vec![0x2D, action];
            // Inclui 4 bytes que so devem ser lidos quando action != 0
            bytes.extend_from_slice(&100u32.to_le_bytes());
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::MemberFinderWindow { action: a, leader_id } => {
                    assert_eq!(a, action);
                    if action == 0 {
                        assert_eq!(leader_id, 0);
                    } else {
                        assert_eq!(leader_id, 100);
                    }
                }
                _ => panic!("Expected MemberFinderWindow for action={}", action),
            }
        }
    }

    #[test]
    fn test_extended_opcode_each_first_byte_value_no_panic() {
        // Smoke: para opcode 0..=255 com string "ok", parse retorna o opcode.
        for opcode in 0u8..=255 {
            let mut bytes = vec![0x32, opcode];
            bytes.extend_from_slice(&2u16.to_le_bytes());
            bytes.extend_from_slice(b"ok");
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::ExtendedOpcode { opcode: o, buffer } => {
                    assert_eq!(o, opcode);
                    assert_eq!(buffer, "ok");
                }
                _ => panic!("Expected ExtendedOpcode"),
            }
        }
    }

    #[test]
    fn test_extended_opcode_string_with_nulls_preserved() {
        // strings podem conter \0 internos
        let mut bytes = vec![0x32, 0x01];
        let payload = b"a\0b\0c";
        bytes.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes.extend_from_slice(payload);
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::ExtendedOpcode { opcode, buffer } => {
                assert_eq!(opcode, 0x01);
                assert_eq!(buffer.len(), 5);
                assert_eq!(buffer.as_bytes(), payload);
            }
            _ => panic!("Expected ExtendedOpcode"),
        }
    }

    #[test]
    fn test_team_finder_member_action_two_with_min_leader_id() {
        let mut bytes = vec![0x2D, 0x02];
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::MemberFinderWindow { action, leader_id } => {
                assert_eq!(action, 2);
                assert_eq!(leader_id, 0);
            }
            _ => panic!("Expected MemberFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_leader_action_zero_with_extra_bytes_consumed() {
        // Mesmo com action=0, quaisquer bytes restantes vao para `data`.
        let bytes = vec![0x2C, 0x00, 0x11, 0x22];
        let mut msg = NetworkMessage::from_bytes(bytes);
        match parse_packet(&mut msg).unwrap().unwrap() {
            GamePacket::LeaderFinderWindow { action, data } => {
                assert_eq!(action, 0);
                assert_eq!(data, vec![0x11, 0x22]);
            }
            _ => panic!("Expected LeaderFinderWindow"),
        }
    }

    #[test]
    fn test_team_finder_leader_truncated_no_action_returns_err() {
        // Apenas o opcode, sem o byte action.
        let bytes = vec![0x2C];
        let mut msg = NetworkMessage::from_bytes(bytes);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_team_finder_member_truncated_no_action_returns_err() {
        let bytes = vec![0x2D];
        let mut msg = NetworkMessage::from_bytes(bytes);
        assert!(parse_packet(&mut msg).is_err());
    }

    #[test]
    fn test_extended_opcode_only_opcode_truncated_returns_err() {
        // Apos `0x32`, sem nenhum dado.
        let bytes = vec![0x32];
        let mut msg = NetworkMessage::from_bytes(bytes);
        assert!(parse_packet(&mut msg).is_err());
    }

    /// Property test: para u8 action arbitrario 0..256, leader_id arbitrario,
    /// a round-trip 0x2D parse SEMPRE retorna o mesmo (action, leader_id).
    #[test]
    fn test_property_team_finder_member_round_trip_all_action_values() {
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xDEADBEEF);
        for _ in 0..256 {
            let action: u8 = rng.gen();
            let leader_id: u32 = rng.gen();
            let mut bytes = vec![0x2D, action];
            bytes.extend_from_slice(&leader_id.to_le_bytes());
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::MemberFinderWindow { action: a, leader_id: lid } => {
                    assert_eq!(a, action);
                    let expected = if action == 0 { 0 } else { leader_id };
                    assert_eq!(lid, expected);
                }
                _ => panic!("Expected MemberFinderWindow"),
            }
        }
    }

    /// Property test: 0x32 ExtendedOpcode com string ASCII de tamanho arbitrario
    /// faz round-trip preservando opcode e payload.
    #[test]
    fn test_property_extended_opcode_round_trip_random_payloads() {
        use rand::{rngs::SmallRng, Rng, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xCAFEF00D);
        for _ in 0..256 {
            let opcode: u8 = rng.gen();
            let len: usize = rng.gen_range(0..200);
            let payload: String = (0..len)
                .map(|_| {
                    let c: u8 = rng.gen_range(b'a'..=b'z');
                    c as char
                })
                .collect();
            let mut bytes = vec![0x32, opcode];
            bytes.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            bytes.extend_from_slice(payload.as_bytes());
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::ExtendedOpcode { opcode: o, buffer } => {
                    assert_eq!(o, opcode);
                    assert_eq!(buffer, payload);
                }
                _ => panic!("Expected ExtendedOpcode"),
            }
        }
    }

    /// Property test: 0x2C LeaderFinderWindow com payloads aleatorios — `data`
    /// deve sempre conter exatamente os bytes apos action.
    #[test]
    fn test_property_team_finder_leader_consumes_remaining_bytes() {
        use rand::{rngs::SmallRng, Rng, RngCore, SeedableRng};
        let mut rng = SmallRng::seed_from_u64(0xFEEDFACE);
        for _ in 0..200 {
            let action: u8 = rng.gen();
            let len: usize = rng.gen_range(0..128);
            let mut payload = vec![0u8; len];
            rng.fill_bytes(&mut payload);
            let mut bytes = vec![0x2C, action];
            bytes.extend_from_slice(&payload);
            let mut msg = NetworkMessage::from_bytes(bytes);
            match parse_packet(&mut msg).unwrap().unwrap() {
                GamePacket::LeaderFinderWindow { action: a, data } => {
                    assert_eq!(a, action);
                    assert_eq!(data, payload);
                }
                _ => panic!("Expected LeaderFinderWindow"),
            }
        }
    }
}
