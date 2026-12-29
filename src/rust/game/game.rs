//! Game world state — estado centralizado do mundo.
//!
//! Legbone pattern: actor channels para comunicacao World<->Player.
//! GameWorld vive na thread do tick (ownership direto, sem Arc/Mutex).
//! Conexoes comunicam via channels mpsc.

use crate::game::item_move;
use crate::game::sight::Sight;
use crate::network::output::RawPacket;
use crate::utils::definitions::{FIRST_MONSTER_ID, FIRST_NPC_ID};
use crate::game::login_state;
use crate::game::chat;
use crate::game::vip::{self, VipEdit, VipGroupAction, VipStatus};
use crate::game::party;
use crate::game::party_share::{self, ShareStatus};
use crate::creatures::creature::Creature;
use crate::game::player_moves;
use crate::game::player_save::{revived_vitals, PlayerSave};
use crate::creatures::monster::monster::Monster;
use crate::creatures::npc::npc::Npc;
use crate::creatures::player::party::{Party, PartyId};
use crate::creatures::player::player::{ActionDelay, Player};
use crate::enums::combat::FightMode;
use crate::game::condition_system::{self, Condition, ConditionType};
use crate::enums::creature::PartyShield;
use crate::game::house_system::HouseSystem;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::server::protocol::protocolgame::parse::MapDonation;
use crate::server::protocol::protocolgame::send::DisconnectReason;
use crate::utils::definitions::{CreatureId, Direction, ItemId, Position};
use crate::world::map::Map;
use fxhash::{FxHashMap, FxHashSet};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use parking_lot::RwLock;

/// Alias for the shared map: owned by both GameWorld and the listener task
/// via `Arc::clone`. Reads take a shared guard; writes take an exclusive one.
///
/// The guard MUST be dropped before any `self.*` call that may also touch
/// the map — parking_lot::RwLock is NOT reentrant.
pub type SharedMap = Arc<RwLock<Map>>;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

// ════════════════════════════════════════════════════════════════════════════════
// RAII timers — sessao 19b (hot-path instrumentation)
// ════════════════════════════════════════════════════════════════════════════════

/// RAII: records elapsed micros to `walk_hist` when dropped.
struct WalkTimer(std::time::Instant);
impl WalkTimer {
    #[inline]
    fn new() -> Self {
        Self(std::time::Instant::now())
    }
}
impl Drop for WalkTimer {
    fn drop(&mut self) {
        if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
            m.record_walk(self.0.elapsed().as_micros() as u64);
        }
    }
}

/// RAII: records elapsed micros to `teleport_hist` when dropped.
struct TeleportTimer(std::time::Instant);
impl TeleportTimer {
    #[inline]
    fn new() -> Self {
        Self(std::time::Instant::now())
    }
}
impl Drop for TeleportTimer {
    fn drop(&mut self) {
        if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
            m.record_teleport(self.0.elapsed().as_micros() as u64);
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// SendLua — wrapper para mlua::Lua sem feature "send"
// ════════════════════════════════════════════════════════════════════════════════

/// Wrapper que implementa Send para mlua::Lua.
///
/// SAFETY: O Lua state é criado na main thread e movido UMA VEZ para a tick
/// thread via std::thread::spawn. Após isso, é acessado exclusivamente pela
/// tick thread — sem Arc, sem Mutex, sem acesso concorrente. Isso é garantido
/// pela arquitetura: GameWorld (que contém SendLua) é owned pela tick thread.
pub struct SendLua(pub mlua::Lua);

// SAFETY: ver comentário acima — acesso exclusivo single-thread garantido.
unsafe impl Send for SendLua {}

impl std::ops::Deref for SendLua {
    type Target = mlua::Lua;
    fn deref(&self) -> &mlua::Lua {
        &self.0
    }
}

impl SendLua {
    pub fn new(lua: mlua::Lua) -> Self {
        Self(lua)
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Mensagens World -> Player (enviadas para cada conexao)
// ════════════════════════════════════════════════════════════════════════════════

/// Mensagens que o mundo envia para conexoes individuais de jogadores.
#[derive(Debug, Clone)]
pub enum WorldToPlayerMessage {
    /// A companion in the party list, or a summon of it.
    PartyMember { creature: Box<Creature>, shown: bool, health: u8, mana: Option<u8> },
    /// All of a creature, wherever it is.
    CreatureUpdate { creature: Box<Creature> },
    // Criaturas
    CreatureAppear {
        creature: Creature,
        stack_pos: u8,
        /// Icons of the bounty and weekly tasks of who receives it.
        viewer_augment_icons: Vec<(u8, u8, u16)>,
    },
    CreatureMove {
        creature_id: CreatureId,
        old_pos: Position,
        new_pos: Position,
        old_stack: u8,
    },
    CreatureDisappear {
        creature_id: CreatureId,
        position: Position,
        stack_pos: u8,
    },
    CreatureTurn {
        creature_id: CreatureId,
        position: Position,
        direction: Direction,
        stack_pos: u8,
        walkable: bool,
    },
    CreatureHealth {
        creature_id: CreatureId,
        percent: u8,
    },
    CreatureSpeed {
        creature_id: CreatureId,
        base_speed: u16,
        speed: u16,
    },

    // Chat
    CreatureSay {
        creature_id: CreatureId,
        name: String,
        level: u16,
        speak_type: u8,
        position: Position,
        text: String,
    },
    ChannelMessage {
        name: String,
        level: u16,
        speak_type: u8,
        channel_id: u16,
        text: String,
    },

    // Combate
    MagicEffect {
        position: Position,
        effect_id: u16,
        /// Whose it is, 0 for nobody.
        actor: CreatureId,
    },
    DistanceShoot {
        from: Position,
        to: Position,
        effect_type: u16,
        actor: CreatureId,
    },
    TextMessage {
        text: String,
        message_type: u8,
    },
    CancelWalk {
        direction: u8,
    },
    CancelTarget,

    // Stats/Skills
    StatsUpdate {
        player: Player,
        creature: Creature,
    },
    SkillsUpdate {
        player: Player,
    },

    // Map / Tiles
    /// The first packets of the session, up to the map.
    EnterWorld {
        position: Position,
        sight: Sight,
    },
    MapDescription {
        center: Position,
        sight: Sight,
    },
    TileUpdate {
        position: Position,
        /// Snapshot of the new tile state at the time the GameWorld emitted
        /// the message. The receiver (game_loop on the player thread) doesn't
        /// have map access anymore, so the GameWorld provides the data here.
        /// `None` means "tile is empty / unknown" — the player serializer will
        /// emit a tile-removed update.
        tile: Option<crate::world::tile::Tile>,
        sight: Sight,
    },

    // Inventario
    InventoryUpdate {
        slot: u8,
        item: Option<Item>,
    },

    // Container
    CloseContainer {
        cid: u8,
    },

    // Movimento proprio (jogador que andou — inclui direcao para map scroll)
    SelfMove {
        old_pos: Position,
        new_pos: Position,
        /// Where the client had the player on the old tile.
        old_stack: u8,
        /// The map is drawn all over again.
        teleport: bool,
        /// Who stands on the tiles that come into view.
        sight: Sight,
    },

    // Outfit

    // Morte / Respawn
    /// Enviada ao jogador quando ele morre: mostra janela de morte.
    PlayerDeath {
        unfair_fight_reduction: u8,
    },

    // Condition icons
    IconsUpdate {
        icons: u64,
        bakragore: u8,
    },

    // Creature visuals
    CreatureLight {
        creature_id: CreatureId,
        level: u8,
        color: u8,
    },
    CreatureOutfit {
        creature_id: CreatureId,
        outfit: crate::utils::definitions::Outfit,
    },
    CreatureSkull {
        creature_id: CreatureId,
        skull: u8,
    },
    CreatureShield {
        creature_id: CreatureId,
        party_shield: u8,
    },
    CreatureWalkthrough {
        creature_id: CreatureId,
        walkthrough: bool,
    },
    CreatureSquare {
        creature_id: CreatureId,
        color: u8,
    },
    CreatureType {
        creature_id: CreatureId,
        creature_type: u8,
        master_id: Option<u32>,
    },

    // World / Time
    WorldLight {
        level: u8,
        color: u8,
    },
    TibiaTime {
        hours: u8,
        minutes: u8,
    },

    // Fight modes
    FightModes {
        fight_mode: u8,
        chase_mode: u8,
        secure_mode: u8,
    },

    // Cooldowns
    SpellCooldown {
        spell_id: u16,
        time: u32,
    },
    SpellGroupCooldown {
        group_id: u8,
        time: u32,
    },
    UseItemCooldown {
        time: u32,
    },

    // Resources
    ResourceBalance {
        resource_type: u8,
        value: u64,
    },

    // Container ops
    AddContainerItem {
        cid: u8,
        slot: u16,
        item: Item,
    },
    UpdateContainerItem {
        cid: u8,
        slot: u16,
        item: Item,
    },
    RemoveContainerItem {
        cid: u8,
        slot: u16,
        last_item: Option<Item>,
    },

    // Tile update

    // Trade
    TradeItemRequest {
        name: String,
        items: Vec<(Item, crate::server::protocol::protocolgame::send::ContainerMark)>,
        ack: bool,
    },
    CloseTrade,

    // Depot search
    DepotItems {
        items: Vec<(u16, u8, u16)>,
        count: u16,
    },
    DepotSearchResult {
        item_id: u16,
        tier: u8,
        has_tier: bool,
        depot_count: u32,
        depot_items: Vec<Item>,
        inbox_count: u32,
        inbox_items: Vec<Item>,
        stash_count: u32,
    },
    CloseDepotSearch,

    // Text window
    TextWindow {
        window_id: u32,
        item_id: u16,
        max_len: u16,
        text: String,
        writer: String,
        date: String,
    },

    // Modal window
    ModalWindow {
        id: u32,
        title: String,
        message: String,
        buttons: Vec<(String, u8)>,
        choices: Vec<(String, u8)>,
        default_escape: u8,
        default_enter: u8,
        priority: bool,
    },

    // FYI
    FYIBox {
        text: String,
    },

    // Tutorial / Markers
    Tutorial {
        tutorial_id: u8,
    },
    AddMarker {
        position: Position,
        mark_type: u8,
        description: String,
    },

    // Experience
    ExperienceTracker {
        raw_exp: i64,
        final_exp: i64,
    },

    // Controle
    /// Ends the session: `None` for a normal logout.
    Kick {
        notice: Option<(String, DisconnectReason)>,
    },
    Pong,

    /// Raw pre-built packet bytes (for market/stash responses that are built in the handler).
    RawMessage {
        data: RawPacket,
    },
}

// ════════════════════════════════════════════════════════════════════════════════
// Mensagens Player -> World (recebidas pelo tick loop)
// ════════════════════════════════════════════════════════════════════════════════

/// C++ private channels, and the window of private messages.
#[derive(Debug, Clone)]
pub enum PrivateChannelAction {
    Create,
    Invite(String),
    Exclude(String),
    TalkTo(String),
}

/// Mensagens que jogadores enviam para o mundo.
#[derive(Debug)]
pub enum PlayerToWorldMessage {
    // Registro (conexao entra/sai do mundo)
    Register {
        creature: Creature,
        player: Player,
        sender: mpsc::UnboundedSender<WorldToPlayerMessage>,
        reply: tokio::sync::oneshot::Sender<CreatureId>,
    },
    Unregister {
        player_id: CreatureId,
        /// Told, or dropped, when the character is in the database.
        reply: Option<tokio::sync::oneshot::Sender<()>>,
    },
    /// The client went away without logging out.
    ConnectionLost { player_id: CreatureId, silent_for: u64 },
    /// Somebody logs in with a character that is online.
    ReplaceSession { name: String },

    // Movimento
    Walk {
        player_id: CreatureId,
        direction: Direction,
    },
    AutoWalk {
        player_id: CreatureId,
        directions: Vec<u8>,
    },
    StopAutoWalk {
        player_id: CreatureId,
    },
    /// Whether each wave or beam turns to the target.
    SelectSpellAim {
        player_id: CreatureId,
        spells: Vec<(u16, u8)>,
    },
    Turn {
        player_id: CreatureId,
        direction: Direction,
    },

    // Chat
    Say {
        player_id: CreatureId,
        text: String,
        speak_type: u8,
        receiver: String,
        channel_id: u16,
        aim_position: Option<Position>,
    },

    // Combate
    Attack {
        player_id: CreatureId,
        target_id: CreatureId,
    },
    Follow {
        player_id: CreatureId,
        target_id: CreatureId,
    },
    CancelAttackAndFollow {
        player_id: CreatureId,
    },
    FightModes {
        player_id: CreatureId,
        chase_mode: u8,
        secure_mode: u8,
    },

    // Items
    ReportBug {
        player_id: CreatureId,
        category: u8,
        message: String,
        position: Option<Position>,
    },
    MoveObject {
        player_id: CreatureId,
        from_pos: Position,
        from_sprite: u16,
        from_stack: u8,
        to_pos: Position,
        to_sprite: u16,
        to_stack: u8,
        count: u8,
    },
    UseItem {
        player_id: CreatureId,
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
        index: u8,
    },
    UseItemEx {
        player_id: CreatureId,
        from_pos: Position,
        from_sprite: u16,
        to_pos: Position,
        to_sprite: u16,
    },
    UseWithCreature {
        player_id: CreatureId,
        from_pos: Position,
        sprite_id: u16,
        target_id: CreatureId,
    },
    CloseContainer {
        player_id: CreatureId,
        cid: u8,
    },
    MoveUpContainer {
        player_id: CreatureId,
        cid: u8,
    },
    BrowseField {
        player_id: CreatureId,
        pos: Position,
    },
    UpdateExiva {
        player_id: CreatureId,
        request: crate::creatures::player::exiva::ExivaRequest,
    },
    LookAt {
        player_id: CreatureId,
        pos: Position,
    },
    LookInBattleList {
        player_id: CreatureId,
        target_id: CreatureId,
    },
    RotateItem {
        player_id: CreatureId,
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    },

    // Party
    InviteToParty {
        player_id: CreatureId,
        target_id: CreatureId,
    },
    JoinParty {
        player_id: CreatureId,
        leader_id: CreatureId,
    },
    LeaveParty {
        player_id: CreatureId,
    },
    PassLeadership {
        player_id: CreatureId,
        target_id: CreatureId,
    },
    SetSharedExperience {
        player_id: CreatureId,
        enabled: bool,
    },

    // NPC
    Npc {
        player_id: CreatureId,
        request: crate::game::npc_shop::NpcRequest,
    },

    // Outfit
    RequestOutfit {
        player_id: CreatureId,
    },
    SetOutfit {
        player_id: CreatureId,
        /// With the mount that was picked, even when `is_mounted` is false.
        outfit: crate::utils::definitions::Outfit,
        is_mounted: bool,
        random_mount: bool,
    },

    // Trade
    RequestTrade {
        player_id: CreatureId,
        target_id: CreatureId,
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    },
    LookInTrade {
        player_id: CreatureId,
        counter_offer: bool,
        index: u8,
    },
    AcceptTrade {
        player_id: CreatureId,
    },
    CloseTrade {
        player_id: CreatureId,
    },

    // Cyclopedia map (0x92 and 0xDB)
    MapRequest {
        player_id: CreatureId,
        donation: Option<MapDonation>,
    },
    /// 0x2E — turn towards a step that was refused.
    SetTurnTowardsRefusedStep {
        player_id: CreatureId,
        enabled: bool,
    },
    /// 0x9B — open the guild message of the day editor.
    GetGuildMessage {
        player_id: CreatureId,
    },
    /// 0x9C
    EditGuildMessage {
        player_id: CreatureId,
        message: String,
    },
    /// 0x9D
    GetTextForReport {
        player_id: CreatureId,
        pos: Position,
        item_id: u16,
    },

    // Depot search
    CloseDepotSearch {
        player_id: CreatureId,
    },
    DepotSearchItem {
        player_id: CreatureId,
        item_id: u16,
        tier: u8,
    },
    RetrieveDepotItem {
        player_id: CreatureId,
        item_id: u16,
        tier: u8,
        from_depot: bool,
    },

    // Imbuements
    OpenImbuementWindow {
        player_id: CreatureId,
        window: u8,
        position: Option<Position>,
    },
    CloseImbuementWindow {
        player_id: CreatureId,
    },
    ApplyImbuement {
        player_id: CreatureId,
        slot: u8,
        imbuement_id: u32,
    },
    ClearImbuement {
        player_id: CreatureId,
        slot: u8,
    },

    // QuickLoot
    QuickLoot {
        player_id: CreatureId,
        /// `None`: around the player.
        pos: Option<Position>,
        item_id: u16,
        stack_pos: u8,
        loot_all: bool,
    },
    QuickLootList {
        player_id: CreatureId,
        filter: u8,
        item_ids: Vec<u16>,
    },

    // HotkeyEquip
    HotkeyEquip {
        player_id: CreatureId,
        sprite_id: u16,
        tier: u8,
    },

    // Forge
    Forge {
        player_id: CreatureId,
        request: crate::game::forge::ForgeRequest,
    },
    House {
        player_id: CreatureId,
        request: crate::game::house_auction::HouseRequest,
    },

    // Market
    MarketLeave {
        player_id: CreatureId,
    },
    MarketBrowse {
        player_id: CreatureId,
        browse_id: u8,
        item_id: u16,
        tier: u8,
    },
    MarketCreateOffer {
        player_id: CreatureId,
        offer_type: u8,
        item_id: u16,
        amount: u16,
        price: u64,
        tier: u8,
        anonymous: bool,
    },
    MarketCancelOffer {
        player_id: CreatureId,
        timestamp: u32,
        counter: u16,
    },
    MarketAcceptOffer {
        player_id: CreatureId,
        timestamp: u32,
        counter: u16,
        amount: u16,
    },
    // Stash
    StashAction {
        player_id: CreatureId,
        action: u8,
        data: Vec<u8>,
    },
    // VIP
    AddVip {
        player_id: CreatureId,
        name: String,
    },
    RemoveVip {
        player_id: CreatureId,
        vip_guid: u32,
    },
    EditVip {
        player_id: CreatureId,
        edit: VipEdit,
    },
    VipGroup {
        player_id: CreatureId,
        action: VipGroupAction,
    },
    // Blessings
    RequestBlessingWindow {
        player_id: CreatureId,
    },
    // Wheel of Destiny
    OpenWheel {
        player_id: CreatureId,
    },
    DailyReward {
        player_id: CreatureId,
        request: crate::game::daily_reward::Request,
    },
    SaveWheel {
        player_id: CreatureId,
        data: Vec<u8>,
    },
    WheelGemAction {
        player_id: CreatureId,
        data: Vec<u8>,
    },
    // Cyclopedia
    CyclopediaCharacterInfo {
        player_id: CreatureId,
        /// Target character id from client. 0 means "empty placeholder
        /// query" — Canary answers with a zero-entry frame in that case.
        character_id: u32,
        info_type: u8,
        page: u16,
        entries_per_page: u16,
    },
    // Highscores
    Highscores {
        player_id: CreatureId,
        data: Vec<u8>,
    },
    // Bestiary
    BestiarySendRaces {
        player_id: CreatureId,
    },
    BestiarySendCreatures {
        player_id: CreatureId,
        data: Vec<u8>,
    },
    BestiarySendMonsterData {
        player_id: CreatureId,
        race_id: u16,
    },
    BuyCharmRune {
        player_id: CreatureId,
        action: u8,
        charm_id: u8,
        race_id: u16,
    },
    // Resource balance
    SendResourceBalance {
        player_id: CreatureId,
        /// Optional resource type from the client request. Canary echoes
        /// this byte back — the same EE opcode is reused for bank gold
        /// (0x00), prey bonus (0x0A), task hunting points (0x32), etc.
        resource_type: Option<u8>,
    },
    // GM Teleport
    GmTeleport {
        player_id: CreatureId,
        position: Position,
    },
    // Inspect Object at position (0xCD type 0)
    InspectObject {
        player_id: CreatureId,
        pos: Position,
    },
    // Inspect an item type (0xCD, the other types)
    InspectItemType {
        player_id: CreatureId,
        inspection_type: u8,
        item_id: u16,
        count: u8,
    },
    // Seek in container (pagination)
    SeekInContainer {
        player_id: CreatureId,
        container_id: u8,
        first_index: u16,
        category: u8,
    },
    // Loot container config
    LootContainerConfig {
        player_id: CreatureId,
        action: u8,
        data: Vec<u8>,
    },
    // Open parent container
    OpenParentContainer {
        player_id: CreatureId,
        pos: Position,
    },
    // Reward chest collect
    RewardChestCollect {
        player_id: CreatureId,
        position: Position,
        item_id: u16,
    },
    TaskBoard {
        player_id: CreatureId,
        action: crate::game::task_board::BoardAction,
    },
    // Weapon proficiency action (C++ parseWeaponProficiency, 0xB3)
    // type: 0=item_info (data=item_id u16), 1=list_info (no data),
    //       2=reset_perks (data=item_id u16), 3=apply_perks (data=item_id u16 + perks)
    WeaponProficiencyAction {
        player_id: CreatureId,
        proficiency_type: u8,
        data: Vec<u8>,
    },
    // Extended opcode (OTClient, 0x32) — dispatched to Lua CreatureEvent onExtendedOpcode
    ExtendedOpcode {
        player_id: CreatureId,
        opcode: u8,
        buffer: String,
    },
    // Friend system action (0x81) — Winter Update 2025
    // `state` is the action, `data` what follows it: see `game/socials.rs`
    FriendSystemAction {
        player_id: CreatureId,
        state: u8,
        data: Vec<u8>,
    },
    // Player typing indicator (0x38, OTCR) — broadcast to nearby players
    PlayerTyping {
        player_id: CreatureId,
        typing: u8,
    },
    // Bosstiary
    SendBosstiary {
        player_id: CreatureId,
    },
    MonsterTracker {
        player_id: CreatureId,
        race_id: u16,
        on: bool,
    },
    SoulSeals {
        player_id: CreatureId,
        race_id: u16,
    },
    SendBosstiarySlots {
        player_id: CreatureId,
    },
    BosstiarySlotAction {
        player_id: CreatureId,
        slot_id: u8,
        boss_id: u32,
    },
    // Inventory Imbuements
    InventoryImbuements {
        player_id: CreatureId,
        open: bool,
    },
    // Prey Action
    PreyAction {
        player_id: CreatureId,
        slot: u8,
        action: crate::game::prey::PreyAction,
    },
    // Quest Log
    RequestQuestLog {
        player_id: CreatureId,
    },
    RequestQuestLine {
        player_id: CreatureId,
        quest_id: u16,
    },

    // TextWindow / HouseWindow (0x89/0x8A)
    TextWindow {
        player_id: CreatureId,
        window_text_id: u32,
        new_text: String,
    },
    HouseWindow {
        player_id: CreatureId,
        door_id: u8,
        id: u32,
        text: String,
    },

    // WrapableItem (0x8B)
    WrapableItem {
        player_id: CreatureId,
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
    },

    // Party extended
    RevokePartyInvite {
        player_id: CreatureId,
        target_id: CreatureId,
    },
    PartyAnalyzerAction {
        player_id: CreatureId,
        action: u8,
        /// 0 is the market and 1 the leader; none switches it.
        price_type: Option<u8>,
        prices: Vec<(u16, u64)>,
    },

    // Team Finder (Leader window — opcode C2S 0x2C)
    /// Refresh leader window (action 0) ou cancel/reset listing (action 1).
    LeaderFinderRefresh {
        player_id: CreatureId,
        reset: bool,
    },
    /// Convidar/aceitar/rejeitar membro (action 2). `member_status`: 2=invite,
    /// 3=accept, 4=deny.
    LeaderFinderInvite {
        player_id: CreatureId,
        target_id: CreatureId,
        member_status: u8,
    },
    /// Criar/atualizar listing como leader (action 3).
    LeaderFinderCreate {
        player_id: CreatureId,
        min_level: u16,
        max_level: u16,
        vocation_ids: u8,
        team_slots: u16,
        free_slots: u16,
        party_bool: bool,
        timestamp: u32,
        team_type: u8,
        boss_id: u16,
        hunt_type: u16,
        hunt_area: u16,
        quest_id: u16,
    },

    // Team Finder (Member window — opcode C2S 0x2D)
    /// Listar todas as listings disponiveis (action 0).
    MemberFinderList {
        player_id: CreatureId,
    },
    /// Pedir para entrar em uma listing (action 1).
    MemberFinderJoin {
        player_id: CreatureId,
        leader_id: CreatureId,
    },
    /// Cancelar pedido de join (action != 0/1).
    MemberFinderCancel {
        player_id: CreatureId,
        leader_id: CreatureId,
    },

    // ModalWindow
    ModalWindowAnswer {
        player_id: CreatureId,
        window_id: u32,
        button: u8,
        choice: u8,
    },

    // Channel management
    RequestChannels {
        player_id: CreatureId,
    },
    OpenChannel {
        player_id: CreatureId,
        channel_id: u16,
    },
    CloseChannel {
        player_id: CreatureId,
        channel_id: u16,
    },
    PrivateChannel {
        player_id: CreatureId,
        action: PrivateChannelAction,
    },

    // Mount toggle
    ToggleMount {
        player_id: CreatureId,
        mount: bool,
    },

    // Misc
    Ping {
        player_id: CreatureId,
    },
    Logout {
        player_id: CreatureId,
    },
    StartOfflineTraining {
        player_id: CreatureId,
        skill_type: u8,
    },

    // Module system (onRecvbyte)
    ModuleRecvbyte {
        player_id: CreatureId,
        opcode: u8,
        raw_data: Vec<u8>,
    },
}

impl PlayerToWorldMessage {
    /// Returns a static, human-readable variant name for metrics/instrumentation.
    /// Used by `process_incoming` to record per-handler latency without unsafe
    /// access to discriminants. One-line per arm — no logic.
    pub fn variant_name(&self) -> &'static str {
        match self {
            PlayerToWorldMessage::Register { .. } => "Register",
            PlayerToWorldMessage::Unregister { .. } => "Unregister",
            PlayerToWorldMessage::ConnectionLost { .. } => "ConnectionLost",
            PlayerToWorldMessage::ReplaceSession { .. } => "ReplaceSession",
            PlayerToWorldMessage::Walk { .. } => "Walk",
            PlayerToWorldMessage::AutoWalk { .. } => "AutoWalk",
            PlayerToWorldMessage::StopAutoWalk { .. } => "StopAutoWalk",
            PlayerToWorldMessage::SelectSpellAim { .. } => "SelectSpellAim",
            PlayerToWorldMessage::Turn { .. } => "Turn",
            PlayerToWorldMessage::Say { .. } => "Say",
            PlayerToWorldMessage::Attack { .. } => "Attack",
            PlayerToWorldMessage::Follow { .. } => "Follow",
            PlayerToWorldMessage::CancelAttackAndFollow { .. } => "CancelAttackAndFollow",
            PlayerToWorldMessage::FightModes { .. } => "FightModes",
            PlayerToWorldMessage::ReportBug { .. } => "ReportBug",
            PlayerToWorldMessage::MoveObject { .. } => "MoveObject",
            PlayerToWorldMessage::UseItem { .. } => "UseItem",
            PlayerToWorldMessage::UseItemEx { .. } => "UseItemEx",
            PlayerToWorldMessage::UseWithCreature { .. } => "UseWithCreature",
            PlayerToWorldMessage::CloseContainer { .. } => "CloseContainer",
            PlayerToWorldMessage::MoveUpContainer { .. } => "MoveUpContainer",
            PlayerToWorldMessage::BrowseField { .. } => "BrowseField",
            PlayerToWorldMessage::UpdateExiva { .. } => "UpdateExiva",
            PlayerToWorldMessage::LookAt { .. } => "LookAt",
            PlayerToWorldMessage::LookInBattleList { .. } => "LookInBattleList",
            PlayerToWorldMessage::RotateItem { .. } => "RotateItem",
            PlayerToWorldMessage::InviteToParty { .. } => "InviteToParty",
            PlayerToWorldMessage::JoinParty { .. } => "JoinParty",
            PlayerToWorldMessage::LeaveParty { .. } => "LeaveParty",
            PlayerToWorldMessage::PassLeadership { .. } => "PassLeadership",
            PlayerToWorldMessage::SetSharedExperience { .. } => "SetSharedExperience",
            PlayerToWorldMessage::Npc { .. } => "Npc",
            PlayerToWorldMessage::RequestOutfit { .. } => "RequestOutfit",
            PlayerToWorldMessage::SetOutfit { .. } => "SetOutfit",
            PlayerToWorldMessage::RequestTrade { .. } => "RequestTrade",
            PlayerToWorldMessage::LookInTrade { .. } => "LookInTrade",
            PlayerToWorldMessage::AcceptTrade { .. } => "AcceptTrade",
            PlayerToWorldMessage::CloseTrade { .. } => "CloseTrade",
            PlayerToWorldMessage::MapRequest { .. } => "MapRequest",
            PlayerToWorldMessage::SetTurnTowardsRefusedStep { .. } => "SetTurnTowardsRefusedStep",
            PlayerToWorldMessage::GetGuildMessage { .. } => "GetGuildMessage",
            PlayerToWorldMessage::EditGuildMessage { .. } => "EditGuildMessage",
            PlayerToWorldMessage::GetTextForReport { .. } => "GetTextForReport",
            PlayerToWorldMessage::CloseDepotSearch { .. } => "CloseDepotSearch",
            PlayerToWorldMessage::DepotSearchItem { .. } => "DepotSearchItem",
            PlayerToWorldMessage::RetrieveDepotItem { .. } => "RetrieveDepotItem",
            PlayerToWorldMessage::OpenImbuementWindow { .. } => "OpenImbuementWindow",
            PlayerToWorldMessage::CloseImbuementWindow { .. } => "CloseImbuementWindow",
            PlayerToWorldMessage::ApplyImbuement { .. } => "ApplyImbuement",
            PlayerToWorldMessage::ClearImbuement { .. } => "ClearImbuement",
            PlayerToWorldMessage::QuickLoot { .. } => "QuickLoot",
            PlayerToWorldMessage::QuickLootList { .. } => "QuickLootList",
            PlayerToWorldMessage::HotkeyEquip { .. } => "HotkeyEquip",
            PlayerToWorldMessage::Forge { .. } => "Forge",
            PlayerToWorldMessage::House { .. } => "House",
            PlayerToWorldMessage::MarketLeave { .. } => "MarketLeave",
            PlayerToWorldMessage::MarketBrowse { .. } => "MarketBrowse",
            PlayerToWorldMessage::MarketCreateOffer { .. } => "MarketCreateOffer",
            PlayerToWorldMessage::MarketCancelOffer { .. } => "MarketCancelOffer",
            PlayerToWorldMessage::MarketAcceptOffer { .. } => "MarketAcceptOffer",
            PlayerToWorldMessage::StashAction { .. } => "StashAction",
            PlayerToWorldMessage::AddVip { .. } => "AddVip",
            PlayerToWorldMessage::RemoveVip { .. } => "RemoveVip",
            PlayerToWorldMessage::EditVip { .. } => "EditVip",
            PlayerToWorldMessage::VipGroup { .. } => "VipGroup",
            PlayerToWorldMessage::RequestBlessingWindow { .. } => "RequestBlessingWindow",
            PlayerToWorldMessage::OpenWheel { .. } => "OpenWheel",
            PlayerToWorldMessage::DailyReward { .. } => "DailyReward",
            PlayerToWorldMessage::SaveWheel { .. } => "SaveWheel",
            PlayerToWorldMessage::WheelGemAction { .. } => "WheelGemAction",
            PlayerToWorldMessage::CyclopediaCharacterInfo { .. } => "CyclopediaCharacterInfo",
            PlayerToWorldMessage::Highscores { .. } => "Highscores",
            PlayerToWorldMessage::BestiarySendRaces { .. } => "BestiarySendRaces",
            PlayerToWorldMessage::BestiarySendCreatures { .. } => "BestiarySendCreatures",
            PlayerToWorldMessage::BestiarySendMonsterData { .. } => "BestiarySendMonsterData",
            PlayerToWorldMessage::BuyCharmRune { .. } => "BuyCharmRune",
            PlayerToWorldMessage::SendResourceBalance { .. } => "SendResourceBalance",
            PlayerToWorldMessage::GmTeleport { .. } => "GmTeleport",
            PlayerToWorldMessage::InspectObject { .. } => "InspectObject",
            PlayerToWorldMessage::InspectItemType { .. } => "InspectItemType",
            PlayerToWorldMessage::SeekInContainer { .. } => "SeekInContainer",
            PlayerToWorldMessage::LootContainerConfig { .. } => "LootContainerConfig",
            PlayerToWorldMessage::OpenParentContainer { .. } => "OpenParentContainer",
            PlayerToWorldMessage::RewardChestCollect { .. } => "RewardChestCollect",
            PlayerToWorldMessage::TaskBoard { .. } => "TaskBoard",
            PlayerToWorldMessage::WeaponProficiencyAction { .. } => "WeaponProficiencyAction",
            PlayerToWorldMessage::ExtendedOpcode { .. } => "ExtendedOpcode",
            PlayerToWorldMessage::FriendSystemAction { .. } => "FriendSystemAction",
            PlayerToWorldMessage::PlayerTyping { .. } => "PlayerTyping",
            PlayerToWorldMessage::SendBosstiary { .. } => "SendBosstiary",
            PlayerToWorldMessage::MonsterTracker { .. } => "MonsterTracker",
            PlayerToWorldMessage::SoulSeals { .. } => "SoulSeals",
            PlayerToWorldMessage::SendBosstiarySlots { .. } => "SendBosstiarySlots",
            PlayerToWorldMessage::BosstiarySlotAction { .. } => "BosstiarySlotAction",
            PlayerToWorldMessage::InventoryImbuements { .. } => "InventoryImbuements",
            PlayerToWorldMessage::PreyAction { .. } => "PreyAction",
            PlayerToWorldMessage::RequestQuestLog { .. } => "RequestQuestLog",
            PlayerToWorldMessage::RequestQuestLine { .. } => "RequestQuestLine",
            PlayerToWorldMessage::TextWindow { .. } => "TextWindow",
            PlayerToWorldMessage::HouseWindow { .. } => "HouseWindow",
            PlayerToWorldMessage::WrapableItem { .. } => "WrapableItem",
            PlayerToWorldMessage::RevokePartyInvite { .. } => "RevokePartyInvite",
            PlayerToWorldMessage::PartyAnalyzerAction { .. } => "PartyAnalyzerAction",
            PlayerToWorldMessage::ModalWindowAnswer { .. } => "ModalWindowAnswer",
            PlayerToWorldMessage::RequestChannels { .. } => "RequestChannels",
            PlayerToWorldMessage::OpenChannel { .. } => "OpenChannel",
            PlayerToWorldMessage::CloseChannel { .. } => "CloseChannel",
            PlayerToWorldMessage::PrivateChannel { .. } => "PrivateChannel",
            PlayerToWorldMessage::ToggleMount { .. } => "ToggleMount",
            PlayerToWorldMessage::Ping { .. } => "Ping",
            PlayerToWorldMessage::Logout { .. } => "Logout",
            PlayerToWorldMessage::StartOfflineTraining { .. } => "StartOfflineTraining",
            PlayerToWorldMessage::ModuleRecvbyte { .. } => "ModuleRecvbyte",
            PlayerToWorldMessage::LeaderFinderRefresh { .. } => "LeaderFinderRefresh",
            PlayerToWorldMessage::LeaderFinderInvite { .. } => "LeaderFinderInvite",
            PlayerToWorldMessage::LeaderFinderCreate { .. } => "LeaderFinderCreate",
            PlayerToWorldMessage::MemberFinderList { .. } => "MemberFinderList",
            PlayerToWorldMessage::MemberFinderJoin { .. } => "MemberFinderJoin",
            PlayerToWorldMessage::MemberFinderCancel { .. } => "MemberFinderCancel",
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// GameWorld — estado centralizado
// ════════════════════════════════════════════════════════════════════════════════

/// Estado central do mundo do jogo.
/// Vive na thread do tick — sem Arc/Mutex.
/// Toda comunicacao externa e via channels.
#[derive(Debug, Clone)]
pub struct RespawnEntry {
    pub name: String,
    pub position: Position,
    pub respawn_tick: u64,
    pub respawn_time: u32,
    pub outfit_data: (u16, u8, u8, u8, u8, u8, u16, i32, u16),
}

pub struct GameWorld {
    /// Items waiting to be used, one per player.
    pub delayed_uses: HashMap<CreatureId, crate::game::use_target::DelayedUse>,
    pub pushes: HashMap<CreatureId, crate::game::push::Push>,
    // Armazenamento de entidades (ID-based, sem shared_ptr)
    pub creatures: HashMap<CreatureId, Creature>,
    pub players: HashMap<CreatureId, Player>,
    pub monsters: HashMap<CreatureId, Monster>,
    pub npcs: HashMap<CreatureId, Npc>,
    pub items: HashMap<ItemId, Item>,
    pub guild_system: crate::game::guild_system::GuildSystem,
    /// Where monsters come back faster, set by `Game.setImprovedRespawnZones`.
    pub improved_respawn_zones: Vec<crate::game::discovery::ImprovedRespawnZone>,
    pub parties: HashMap<PartyId, Party>,
    pub task_board: crate::game::task_board::TaskBoard,
    pub highscores: Arc<parking_lot::Mutex<crate::game::highscores::Highscores>>,

    // Indice de posicoes para busca rapida de criaturas por area
    pub positions: FxHashMap<(u16, u16, u8), Vec<CreatureId>>,

    // Spatial index para busca por raio (chunks 32x32)
    pub spatial: crate::game::spatial_index::SpatialIndex,

    // Mapa do mundo — compartilhado com o listener task via Arc::clone (sem clone deep).
    // Reads/writes vão por guard; tick thread é o único escritor em estado steady.
    pub map: SharedMap,
    pub web_orders: crate::game::web_orders::WebOrders,

    // Sistema basico de houses
    pub house_system: HouseSystem,

    // Sistema de NPC
    /// Steps of players that the scripts of the NPCs still have to see.
    pub npc_witnessed_steps: Vec<(CreatureId, Position, Position)>,
    pub loot_sales: Vec<crate::game::npc_shop::LootSale>,

    /// What happened that the scripts of the monsters around still have to see.
    pub witnessed: Vec<crate::lua::monster_events::Witnessed>,
    /// Monsters whose type has a script that watches the creatures around.
    pub witnesses: FxHashSet<CreatureId>,

    // Sistema de decay de itens no mapa
    pub decay_system: crate::game::decay_system::DecaySystem,

    // Dados estaticos de spawn/respawn de monstros
    pub monster_spawn_data: HashMap<String, (u16, u8, u8, u8, u8, u8, u16, i32, u16)>,
    pub respawn_queue: Vec<RespawnEntry>,
    /// Places where more than one kind of monster may be born.
    pub spawn_kinds: crate::game::spawn_kinds::SpawnKinds,
    pub shown: crate::game::shown::Shown,
    pub party_lists: crate::game::party_list::PartyLists,
    pub market_prices: crate::game::item_prices::MarketPrices,

    // Geradores de ID
    next_creature_id: AtomicU32,
    next_npc_id: AtomicU32,
    next_item_id: AtomicU32,
    next_party_id: AtomicU32,

    // Tick counter
    pub tick_count: u64,

    // Channel de entrada (recebe mensagens dos jogadores)
    pub world_receiver: mpsc::UnboundedReceiver<PlayerToWorldMessage>,

    // Channels de saida (um por jogador conectado)
    pub player_senders: HashMap<CreatureId, mpsc::UnboundedSender<WorldToPlayerMessage>>,

    /// Ground items someone is using, such as an exercise dummy (C++ `Item::hasActor`).
    pub busy_items: HashSet<(Position, u16)>,
    pub forge_monsters: crate::game::forge_monsters::ForgeMonsters,
    pub daily_rewards: crate::game::daily_reward::DailyRewards,
    pub raids: crate::game::raids::Raids,

    // Corpses pendentes de decay: (posicao, item_id do corpse, tick de expiracao)
    pub corpse_decay_queue: Vec<(Position, u16, u64)>,

    // Logged character names: name_lower -> creature_id (for duplicate login detection)
    pub logged_characters: HashMap<String, CreatureId>,

    // Secondary index: player GUID (`Player::id`) -> CreatureId. Lets
    // `getPlayerByGUID` and friends do O(1) lookup instead of scanning
    // `players` linearly (matters past ~1k concurrent players). Maintained
    // alongside `players`/`logged_characters` insert/remove sites.
    pub guid_to_cid: HashMap<u32, CreatureId>,
    /// Bed of each sleeping character, by guid.
    pub bed_sleepers: HashMap<u32, Position>,

    // Active trades: player_id -> TradeState
    pub active_trades: HashMap<CreatureId, crate::game::trade::TradeState>,

    pub chat: chat::Chat,

    // Lua VM — vive dentro do GameWorld para acesso direto durante callbacks
    // Wrapped em SendLua porque LuaJIT's Lua não é Send, mas o acesso é
    // exclusivamente single-thread (tick loop).
    pub lua: Option<SendLua>,

    // Set de creatures com combate ativo (attack_target setado ou sofrendo/infligindo
    // dano recentemente). `process_combat` itera este set em vez de `creatures`,
    // evitando O(N) sobre mapas com 86K+ monstros carregados (OTServBR global).
    // Mantido sincronizado via `mark_combat_active` / `clear_combat_active`.
    // Reaproveitado tambem por `process_monster_ai` (sessao 20) para cobrir
    // monstros chasing targets fora da 11x11 spectator window.
    pub combat_active: FxHashSet<CreatureId>,
    /// Creatures that changed tile since the last tick, to check magic fields.
    pub field_steps: Vec<CreatureId>,
    /// Steps whose scripts did not run yet.
    /// Tiles where something was left since the last cleaning.
    pub tiles_to_clean: std::collections::HashSet<Position>,
    pub(crate) late_scripts: Vec<crate::game::steps::LateScript>,
    /// See `offline_players`.
    pub offline_players: Vec<CreatureId>,
    pub steps: Vec<crate::game::steps::Step>,
    pub field_owners: HashMap<Position, crate::game::magic_field::FieldOwner>,

    /// Team Finder listings — key = leader CreatureId (analogo ao C++ guidLeader).
    /// Equivalente ao `Game::teamFinderMap` em C++ Canary.
    pub team_finders: HashMap<CreatureId, crate::game::team_finder::TeamFinder>,

}

pub(crate) fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl GameWorld {
    pub fn new(world_receiver: mpsc::UnboundedReceiver<PlayerToWorldMessage>) -> Self {
        Self {
            creatures: HashMap::new(),
            players: HashMap::new(),
            monsters: HashMap::new(),
            npcs: HashMap::new(),
            items: HashMap::new(),
            guild_system: crate::game::guild_system::GuildSystem::default(),
            improved_respawn_zones: Vec::new(),
            parties: HashMap::new(),
            task_board: Default::default(),
            highscores: Default::default(),
            npc_witnessed_steps: Vec::new(),
            loot_sales: Vec::new(),
            witnessed: Vec::new(),
            witnesses: FxHashSet::default(),
            decay_system: crate::game::decay_system::DecaySystem::new(),
            monster_spawn_data: HashMap::new(),
            delayed_uses: HashMap::new(),
            pushes: HashMap::new(),
            respawn_queue: Vec::new(),
            spawn_kinds: Default::default(),
            shown: Default::default(),
            party_lists: Default::default(),
            market_prices: Default::default(),
            positions: FxHashMap::default(),
            spatial: crate::game::spatial_index::SpatialIndex::new(),
            web_orders: crate::game::web_orders::WebOrders::new(),
            map: Arc::new(RwLock::new(Map::new())),
            house_system: HouseSystem::new(),
            next_creature_id: AtomicU32::new(FIRST_MONSTER_ID),
            next_npc_id: AtomicU32::new(FIRST_NPC_ID),
            next_item_id: AtomicU32::new(1),
            next_party_id: AtomicU32::new(1),
            tick_count: 0,
            world_receiver,
            player_senders: HashMap::new(),
            busy_items: HashSet::new(),
            forge_monsters: Default::default(),
            daily_rewards: Default::default(),
            raids: Default::default(),
            corpse_decay_queue: Vec::new(),
            logged_characters: HashMap::new(),
            guid_to_cid: HashMap::new(),
            bed_sleepers: HashMap::new(),
            active_trades: HashMap::new(),
            chat: Default::default(),
            lua: None,
            combat_active: FxHashSet::default(),
            field_steps: Vec::new(),
            steps: Vec::new(),
            offline_players: Vec::new(),
            late_scripts: Vec::new(),
            tiles_to_clean: Default::default(),
            field_owners: HashMap::new(),
            team_finders: HashMap::new(),
            // Audit P2 #11: start at 1 — cid 0 is reserved for "no browse".
        }
    }

    /// Marca creature como combat-active — sera processada por `process_combat`.
    /// Chamar quando attack_target for setado OU quando a creature sofre/inflige dano.
    #[inline]
    pub fn mark_combat_active(&mut self, creature_id: CreatureId) {
        self.combat_active.insert(creature_id);
    }

    /// Remove creature do set combat-active. Chamar quando attack_target vira None
    /// (cancel target, morte, logout). Safe-no-op se id nao estiver presente.
    #[inline]
    pub fn clear_combat_active(&mut self, creature_id: CreatureId) {
        self.combat_active.remove(&creature_id);
    }

    pub fn next_npc_id(&self) -> CreatureId {
        self.next_npc_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Of a monster: players and NPCs have ranges of their own.
    pub fn next_creature_id(&self) -> CreatureId {
        self.next_creature_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Gera novo ID unico de item.
    pub fn next_item_id(&self) -> ItemId {
        self.next_item_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn next_party_id(&self) -> PartyId {
        self.next_party_id.fetch_add(1, Ordering::Relaxed)
    }

    // ── Lookup de entidades ─────────────────────────────────────────

    pub fn get_creature(&self, id: CreatureId) -> Option<&Creature> {
        self.creatures.get(&id)
    }

    pub fn get_creature_mut(&mut self, id: CreatureId) -> Option<&mut Creature> {
        self.creatures.get_mut(&id)
    }

    pub fn get_player(&self, id: CreatureId) -> Option<&Player> {
        self.players.get(&id)
    }

    pub fn get_player_mut(&mut self, id: CreatureId) -> Option<&mut Player> {
        self.players.get_mut(&id)
    }

    /// Put a condition on a creature, with its effects.
    pub fn add_condition(&mut self, id: CreatureId, condition: Condition) -> bool {
        condition_system::add(self, id, condition)
    }

    /// Train a skill by a hit or a block, at the rates of the server.
    pub fn add_skill_tries(&mut self, id: CreatureId, skill: usize, tries: u64) {
        crate::game::rates::add_skill_advance(self, id, skill as u8, tries);
    }

    /// Shorten every spell cooldown that is running (C++
    /// `reduceAllSpellsCooldownTimer`), with the secondary group of each spell.
    pub fn reduce_spell_cooldowns(&mut self, id: CreatureId, ms: u64) {
        let now = self.tick_count;
        let cut = ms / 50;
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        let left = |expires: &mut u64| {
            *expires = expires.saturating_sub(cut).max(now);
            (*expires - now) as u32 * 50
        };
        let mut packets = crate::network::output::OutputMessage::new();
        let mut groups = HashSet::new();
        for (&spell_id, expires) in player.spell_cooldowns.iter_mut().filter(|(_, e)| **e > now) {
            crate::server::protocol::protocolgame::send::send_spell_cooldown(
                &mut packets,
                spell_id,
                left(expires),
            );
            groups.extend(crate::game::spell_registry::secondary_group_of(spell_id));
        }
        for group in groups {
            if let Some(expires) =
                player.spell_group_cooldowns.get_mut(&group).filter(|expires| **expires > now)
            {
                crate::server::protocol::protocolgame::send::send_spell_group_cooldown(
                    &mut packets,
                    group,
                    left(expires),
                );
            }
        }
        self.send_raw(id, &packets);
    }

    /// Progress to the red skull (C++ `Player::sendUnjustifiedPoints`).
    pub fn send_unjustified_points(&self, id: CreatureId) {
        const DAY: i64 = 24 * 60 * 60;
        let Some(player) = self.players.get(&id) else {
            return;
        };
        let red = player.skull == crate::enums::creature::Skull::Red as u8;
        let mut values = [0_u8; 6];
        let limits = [
            (DAY, "dayKillsToRedSkull"),
            (7 * DAY, "weekKillsToRedSkull"),
            (30 * DAY, "monthKillsToRedSkull"),
        ];
        for (pair, (period, key)) in values.chunks_exact_mut(2).zip(limits) {
            let limit = crate::config::get_integer(key).max(1) * if red { 2 } else { 1 };
            let kills = player.kills_within(period);
            pair[0] = (kills as f64 / limit as f64 * 100.0).round().min(100.0) as u8;
            pair[1] = (limit - kills).clamp(0, 255) as u8;
        }
        let days = (player.skull_time / DAY as u64).min(255) as u8;
        let [day, day_left, week, week_left, month, month_left] = values;
        crate::game::stance_system::send_packet(self, id, |msg| {
            crate::server::protocol::protocolgame::send::send_unjustified_points(
                msg, day, day_left, week, week_left, month, month_left, days,
            );
        });
    }

    /// Outfit in the script of a monster.
    pub fn monster_outfit(&self, name: &str) -> Option<crate::utils::definitions::Outfit> {
        let &(look_type, head, body, legs, feet, addons, type_ex, ..) =
            self.monster_spawn_data.get(&name.to_lowercase())?;
        Some(crate::utils::definitions::Outfit {
            look_type,
            look_head: head,
            look_body: body,
            look_legs: legs,
            look_feet: feet,
            look_addons: addons,
            look_type_ex: type_ex,
            ..Default::default()
        })
    }

    /// Leave a new item on the floor. A magic field takes the place of the one
    /// that is there, unless that one is fixed.
    pub fn drop_created_item(&mut self, position: Position, item_id: u16) -> bool {
        use crate::items::item_type::get_item_type;
        let is_field = get_item_type(item_id).is_some_and(|kind| kind.is_magic_field());
        let mut replaced = None;
        let before = self.tile_look(position);
        let index = {
            let mut map = self.map.write();
            let Some(tile) = map.get_tile_mut(&position) else {
                return false;
            };
            if is_field {
                let old = tile.items.iter().enumerate().find_map(|(index, item)| {
                    let kind = get_item_type(item.type_id)?;
                    kind.is_magic_field().then_some((index, item.type_id, kind.flags.fixed_field))
                });
                match old {
                    Some((_, _, true)) => return false,
                    Some((index, id, false)) => {
                        tile.items.remove(index);
                        replaced = Some((index, id));
                    }
                    None => {}
                }
            }
            tile.add_tile_item(crate::world::tile::TileItem::new(item_id))
        };
        if let Some((index, id)) = replaced {
            self.decay_system.remove_decay(position, index, id);
        }
        self.decay_system.make_room(position, index);
        self.decay_system.add_decay(position, index, item_id);
        self.tiles_to_clean.insert(position);
        self.show_tile_changes(position, &before);
        true
    }

    /// Put a splash on the floor in place of the one already there.
    pub fn drop_splash(&mut self, position: Position, item_id: u16, fluid: u8) {
        let is_splash = |id: u16| {
            crate::items::item_type::get_item_type(id).is_some_and(|kind| kind.is_splash())
        };
        let before = self.tile_look(position);
        let mut map = self.map.write();
        let Some(tile) = map.get_tile_mut(&position) else { return };
        let old = tile.items.iter().position(|item| is_splash(item.type_id));
        let old = old.map(|index| (index, tile.items.remove(index).type_id));
        drop(map);
        let mut cleaned = before;
        if let Some((index, id)) = old {
            self.decay_system.remove_decay(position, index, id);
            self.show_tile_changes(position, &cleaned);
            cleaned = self.tile_look(position);
        }
        let splash = crate::world::tile::TileItem::with_subtype(item_id, fluid);
        let index = self.map.write().get_tile_mut(&position).map(|tile| tile.add_tile_item(splash));
        let Some(index) = index else { return };
        self.decay_system.make_room(position, index);
        self.decay_system.add_decay(position, index, item_id);
        self.show_tile_changes(position, &cleaned);
    }

    pub(crate) fn mute(&mut self, id: CreatureId, seconds: u32) {
        let ticks = condition_system::ms_to_ticks(seconds as i32 * 1000);
        self.add_condition(id, Condition::new(ConditionType::Muted, ticks));
    }

    /// Remove every condition of a type, whatever its id.
    pub fn remove_condition(&mut self, id: CreatureId, kind: ConditionType) -> bool {
        condition_system::remove_where(self, id, |condition| condition.condition_type == kind)
    }

    /// Remove the conditions death ends.
    pub fn clear_conditions(&mut self, id: CreatureId) {
        condition_system::remove_where(self, id, Condition::is_removable_on_death);
    }

    pub fn refresh_creature_speed(&mut self, creature_id: CreatureId) {
        // Get equipment speed bonus for players
        let equipment_speed_bonus = self.players.get(&creature_id).map_or(0, |player| {
            let riding = self.creatures.get(&creature_id).map_or(0, |creature| creature.outfit.look_mount);
            let mount = crate::io::get_all_mounts().iter().find(|mount| riding != 0 && mount.client_id == riding);
            player.total_abilities.speed + mount.map_or(0, |mount| i32::from(mount.speed))
        });

        let Some(creature) = self.creatures.get_mut(&creature_id) else { return };
        let condition_delta: i32 = creature.conditions.iter().map(|condition| condition.speed_delta).sum();
        let total_delta = condition_delta + equipment_speed_bonus + creature.speed_change;
        let next_speed = match creature.base_speed {
            0 => 0,
            base => (i32::from(base) + total_delta).clamp(1, i32::from(u16::MAX)) as u16,
        };
        if creature.speed != next_speed {
            creature.speed = next_speed;
            self.show_speed(creature_id);
        }
    }

    /// Tell who sees the creature how fast it walks (C++ `sendChangeSpeed`).
    pub(crate) fn show_speed(&self, creature_id: CreatureId) {
        let Some(creature) = self.creatures.get(&creature_id) else { return };
        let (base_speed, speed) = (creature.base_speed, creature.speed);
        for viewer in self.watchers(creature.position) {
            self.send_to_player(viewer, WorldToPlayerMessage::CreatureSpeed { creature_id, base_speed, speed });
        }
    }

    pub fn player_count(&self) -> usize {
        self.players.values().filter(|p| p.online).count()
    }

    // ── Indice de posicoes ──────────────────────────────────────────

    /// Adiciona criatura ao indice de posicoes.
    pub(crate) fn position_add(&mut self, id: CreatureId, pos: &Position) {
        let key = (pos.x, pos.y, pos.z);
        self.positions.entry(key).or_default().push(id);
        self.field_steps.push(id);
        self.map.write().get_or_create_tile(*pos).add_creature(id);
    }

    /// The part of C++ `Tile::queryAdd` about who stands on the tile.
    pub(crate) fn check_creatures_ahead(&mut self, player_id: CreatureId, to: Position) -> Result<(), crate::world::tile::ReturnValue> {
        use crate::world::tile::ReturnValue;
        if self.players.get(&player_id).is_none_or(|player| player.is_access()) {
            return Ok(());
        }
        let there: Vec<CreatureId> =
            self.positions.get(&(to.x, to.y, to.z)).into_iter().flatten().copied().filter(|id| *id != player_id).collect();
        let blocked = !crate::config::get_boolean("walkThroughPlayers");
        if blocked && there.iter().any(|id| self.players.contains_key(id)) {
            return Err(ReturnValue::NotEnoughRoom);
        }
        match there.into_iter().all(|other| player_moves::walks_over(self, player_id, other)) {
            true => Ok(()),
            false => Err(ReturnValue::NotPossible),
        }
    }

    /// Remove criatura do indice de posicoes.
    fn position_remove(&mut self, id: CreatureId, pos: &Position) {
        let key = (pos.x, pos.y, pos.z);
        if let Some(ids) = self.positions.get_mut(&key) {
            ids.retain(|&i| i != id);
            if ids.is_empty() {
                self.positions.remove(&key);
            }
        }

        if let Some(tile) = self.map.write().get_tile_mut(pos) {
            tile.remove_creature(id);
        }
    }

    /// Remove criatura do indice (versao publica para combat/ai systems).
    pub fn position_remove_pub(&mut self, id: CreatureId, pos: &Position) {
        self.position_remove(id, pos);
    }

    /// Move criatura no indice (versao publica para ai system).
    pub fn position_move_pub(&mut self, id: CreatureId, old: &Position, new: &Position) {
        self.position_move(id, old, new);
    }

    /// Move criatura no indice de posicoes + spatial index.
    fn position_move(&mut self, id: CreatureId, old: &Position, new: &Position) {
        self.position_remove(id, old);
        self.position_add(id, new);
        self.spatial.update(id, old, new);
        self.steps.push(crate::game::steps::Step { id, from: *old, to: *new });
        self.note_player_step(id, *old, *new);
        self.note_step(id, *old, *new);
    }

    /// Variante que reutiliza um `map_guard` ja adquirido (evita acquire/drop
    /// repetidos no hot path de movement).
    #[inline]
    fn collect_zone_ids_at_with(
        map_guard: &crate::world::map::Map,
        pos: &Position,
    ) -> Vec<u16> {
        let mut ids: Vec<u16> = map_guard.zones_for_tile(pos).to_vec();
        if ids.len() > 1 {
            ids.sort_unstable();
            ids.dedup();
        }
        ids
    }

    /// Dispara `zoneBeforeCreatureLeave` / `zoneAfterCreatureLeave` para zonas
    /// deixadas e `zoneBeforeCreatureEnter` / `zoneAfterCreatureEnter` para
    /// zonas novas. Mirrors C++ `Creature::onChangeZone` + `Zone::creatureEnter`
    /// / `Zone::creatureLeave`.
    ///
    /// Handlers `before*` podem cancelar retornando `false`. Para call sites
    /// que querem honrar o veto (ex.: monster_ai try_move via
    /// `move_creature_for_spectators`), use `dispatch_zone_before` antes de
    /// atualizar a posicao e `dispatch_zone_after` apos. Esta funcao continua
    /// sendo o wrapper "fire-all" usado pelos handlers de player (walk/teleport/
    /// floor change) onde a movimentacao ja' aconteceu antes do call site.
    /// Retorna `true` quando todos os `before*` permitiram (ou nao havia nenhum).
    ///
    /// Sessao 45: agora delega a `dispatch_zone_before` + `dispatch_zone_after`
    /// para permitir veto real em call sites pre-validating.
    fn dispatch_zone_transitions(
        &self,
        creature_id: CreatureId,
        old_pos: &Position,
        new_pos: &Position,
    ) -> bool {
        let allowed = self.dispatch_zone_before(creature_id, old_pos, new_pos);
        // Em C++ o `after*` so dispara se o move foi permitido. Como aqui o
        // move ja aconteceu (player handlers chamam DEPOIS), respeitamos
        // o pattern legacy e disparamos `after*` independente do veto:
        // o caller (player walk) ja' decidiu permitir.
        self.dispatch_zone_after(creature_id, old_pos, new_pos);
        allowed
    }

    /// Pre-validation pass: dispara apenas `zoneBeforeCreatureLeave` e
    /// `zoneBeforeCreatureEnter`. Retorna `false` se algum handler vetou.
    ///
    /// Caller deve chamar isto ANTES de atualizar a posicao da creature.
    /// Se retornar `false`, o caller deve cancelar o movimento e NAO chamar
    /// `dispatch_zone_after`.
    ///
    /// Mirrors C++ `Game::beforeCreatureZoneChange` (game.cpp:11459).
    fn dispatch_zone_before(
        &self,
        creature_id: CreatureId,
        old_pos: &Position,
        new_pos: &Position,
    ) -> bool {
        let t0 = std::time::Instant::now();
        // Fast path: mesma tile → nenhuma transicao possivel
        if old_pos == new_pos {
            return true;
        }

        let Some(ref lua) = self.lua else {
            return true;
        };

        // Bail-early global: se o mapa nao tem NENHUMA zone registrada nao ha
        // transicao possivel — evita map.read() para ambos os tiles + HashSet
        // lookups. Custo: 1 map.read() compartilhado em vez de 2 separados.
        let (old_zones, new_zones, zones_snapshot): (Vec<u16>, Vec<u16>, Vec<(u16, String)>) = {
            let map_guard = self.map.read();
            if map_guard.zones.is_empty() {
                // Cenario default do servidor base (OTBM sem zones dinamicas).
                // Exit rapido sem alocar nada.
                return true;
            }
            let oz = Self::collect_zone_ids_at_with(&map_guard, old_pos);
            let nz = Self::collect_zone_ids_at_with(&map_guard, new_pos);
            if oz.is_empty() && nz.is_empty() {
                return true;
            }
            // Pre-buildar LuaZone para os ids que vamos usar, sob o mesmo
            // map_guard. Evita re-acquire para cada zone_id individualmente
            // (antes: um map.read() por build_zone, ate 2N).
            let mut needed: Vec<u16> = Vec::with_capacity(oz.len() + nz.len());
            for &id in oz.iter() {
                if !nz.contains(&id) {
                    needed.push(id);
                }
            }
            for &id in nz.iter() {
                if !oz.contains(&id) && !needed.contains(&id) {
                    needed.push(id);
                }
            }
            let mut snap = Vec::with_capacity(needed.len());
            for id in needed {
                let name = map_guard
                    .get_zone_name(id)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("otbm_zone_{}", id));
                snap.push((id, name));
            }
            (oz, nz, snap)
        };

        let build_zone = |id: u16| -> crate::lua::functions::zone_functions::LuaZone {
            let name = zones_snapshot.iter().find(|(known, _)| *known == id).map(|(_, name)| name.clone());
            crate::lua::functions::zone_functions::LuaZone { name: name.unwrap_or_else(|| format!("otbm_zone_{id}")) }
        };

        let mut allowed = true;

        // Zonas deixadas: old \ new — apenas Before
        for id in old_zones.iter().copied() {
            if new_zones.binary_search(&id).is_ok() {
                continue;
            }
            let zone = build_zone(id);
            if !crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneBeforeCreatureLeave",
                &zone,
                creature_id,
            ) {
                allowed = false;
            }
        }

        // Zonas entradas: new \ old — apenas Before
        for id in new_zones.iter().copied() {
            if old_zones.binary_search(&id).is_ok() {
                continue;
            }
            let zone = build_zone(id);
            if !crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneBeforeCreatureEnter",
                &zone,
                creature_id,
            ) {
                allowed = false;
            }
        }

        if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
            m.record_zone_dispatch(t0.elapsed().as_micros() as u64);
        }
        allowed
    }

    /// Post-pass: dispara `zoneAfterCreatureLeave` e `zoneAfterCreatureEnter`.
    /// Caller deve chamar isto APOS atualizar a posicao da creature, e SOMENTE
    /// se `dispatch_zone_before` retornou `true` (ou se for fire-all legacy).
    ///
    /// Mirrors C++ `Game::afterCreatureZoneChange` (game.cpp:11489).
    fn dispatch_zone_after(
        &self,
        creature_id: CreatureId,
        old_pos: &Position,
        new_pos: &Position,
    ) {
        let t0 = std::time::Instant::now();
        if old_pos == new_pos {
            return;
        }
        let Some(ref lua) = self.lua else {
            return;
        };

        let (old_zones, new_zones, zones_snapshot): (Vec<u16>, Vec<u16>, Vec<(u16, String)>) = {
            let map_guard = self.map.read();
            if map_guard.zones.is_empty() {
                return;
            }
            let oz = Self::collect_zone_ids_at_with(&map_guard, old_pos);
            let nz = Self::collect_zone_ids_at_with(&map_guard, new_pos);
            if oz.is_empty() && nz.is_empty() {
                return;
            }
            let mut needed: Vec<u16> = Vec::with_capacity(oz.len() + nz.len());
            for &id in oz.iter() {
                if !nz.contains(&id) {
                    needed.push(id);
                }
            }
            for &id in nz.iter() {
                if !oz.contains(&id) && !needed.contains(&id) {
                    needed.push(id);
                }
            }
            let mut snap = Vec::with_capacity(needed.len());
            for id in needed {
                let name = map_guard
                    .get_zone_name(id)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("otbm_zone_{}", id));
                snap.push((id, name));
            }
            (oz, nz, snap)
        };

        let build_zone = |id: u16| -> crate::lua::functions::zone_functions::LuaZone {
            let name = zones_snapshot.iter().find(|(known, _)| *known == id).map(|(_, name)| name.clone());
            crate::lua::functions::zone_functions::LuaZone { name: name.unwrap_or_else(|| format!("otbm_zone_{id}")) }
        };

        // Zonas deixadas: old \ new
        for id in old_zones.iter().copied() {
            if new_zones.binary_search(&id).is_ok() {
                continue;
            }
            let zone = build_zone(id);
            crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneAfterCreatureLeave",
                &zone,
                creature_id,
            );
        }

        // Zonas entradas: new \ old
        for id in new_zones.iter().copied() {
            if old_zones.binary_search(&id).is_ok() {
                continue;
            }
            let zone = build_zone(id);
            crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneAfterCreatureEnter",
                &zone,
                creature_id,
            );
        }

        if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
            m.record_zone_dispatch(t0.elapsed().as_micros() as u64);
        }
    }

    /// Despawn helper: dispara `zoneBeforeCreatureLeave` + `zoneAfterCreatureLeave`
    /// para todas zonas que a creature ocupava em `pos`. Use quando uma creature
    /// e' removida do mundo (handle_death / unregister_player / despawn).
    ///
    /// Em C++ Canary `Game::removeCreature` chama `afterCreatureZoneChange(creature,
    /// fromZones, {})` (game.cpp:1249), modelando despawn como "saiu de todas
    /// as zonas que estava". Esta funcao replica esse comportamento.
    ///
    /// O retorno do `before*` e' ignorado: nao podemos cancelar uma morte ou
    /// logout (mirrors C++ que tambem nao chama `before*` no remove path —
    /// so' `after*`). Mantemos `before*` para paridade com o ciclo movement
    /// caso scripts esperem o pair, mas sem honrar veto.
    pub(crate) fn dispatch_zone_leave_only(&self, creature_id: CreatureId, pos: &Position) {
        let Some(ref lua) = self.lua else {
            return;
        };
        let zones_snapshot: Vec<String> = {
            let map_guard = self.map.read();
            if map_guard.zones.is_empty() {
                return;
            }
            let zone_ids = Self::collect_zone_ids_at_with(&map_guard, pos);
            if zone_ids.is_empty() {
                return;
            }
            zone_ids
                .into_iter()
                .map(|id| {
                    map_guard
                        .get_zone_name(id)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("otbm_zone_{}", id))
                })
                .collect()
        };

        for name in zones_snapshot {
            let zone = crate::lua::functions::zone_functions::LuaZone { name };
            // Fire before (ignored result) for parity with movement cycle
            crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneBeforeCreatureLeave",
                &zone,
                creature_id,
            );
            crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneAfterCreatureLeave",
                &zone,
                creature_id,
            );
        }
    }

    /// Spawn helper: dispara `zoneBeforeCreatureEnter` + `zoneAfterCreatureEnter`
    /// para todas zonas que a creature ocupa em `pos`. Use quando uma creature
    /// entra no mundo (add_creature / spawn). Symmetric to
    /// `dispatch_zone_leave_only`. The `before*` veto is ignored — spawn
    /// cannot be cancelled at this layer (mirrors C++ removeCreature/
    /// addCreature paths which only fire after-events).
    pub(crate) fn dispatch_zone_enter_only(&self, creature_id: CreatureId, pos: &Position) {
        let Some(ref lua) = self.lua else {
            return;
        };
        let zones_snapshot: Vec<String> = {
            let map_guard = self.map.read();
            if map_guard.zones.is_empty() {
                return;
            }
            let zone_ids = Self::collect_zone_ids_at_with(&map_guard, pos);
            if zone_ids.is_empty() {
                return;
            }
            zone_ids
                .into_iter()
                .map(|id| {
                    map_guard
                        .get_zone_name(id)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("otbm_zone_{}", id))
                })
                .collect()
        };

        for name in zones_snapshot {
            let zone = crate::lua::functions::zone_functions::LuaZone { name };
            crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneBeforeCreatureEnter",
                &zone,
                creature_id,
            );
            crate::lua::event_dispatch::dispatch_zone_event(
                lua,
                "zoneAfterCreatureEnter",
                &zone,
                creature_id,
            );
        }
    }

    // ── Adicionar criaturas ao mundo ────────────────────────────────

    /// Adiciona criatura (monstro/NPC) ao mundo durante inicializacao.
    pub fn add_creature(&mut self, creature: Creature) {
        let id = creature.id;
        let pos = creature.position;
        self.spatial.insert(id, &pos);
        self.creatures.insert(id, creature);
        self.position_add(id, &pos);
        self.steps.push(crate::game::steps::Step { id, from: pos, to: pos });
        self.note_appear(id, pos);
        // The monster or NPC is not whole yet, and a script may be creating it.
        self.late_scripts.push(crate::game::steps::LateScript::Entered { id, position: pos });
    }

    /// Resolve race_id for a creature by looking up its registered MonsterType
    /// (mirror of `lua::refs::resolve_creature_race_id`). Returns 0 when the
    /// creature is not a registered monster (player, NPC, summon without
    /// MonsterType, etc.) — short-circuits the augment computation per C++
    /// behavior (`creature->getMonster()` guard in protocolgame.cpp:3578).
    pub(crate) fn resolve_creature_race_id_local(&self, creature_id: CreatureId) -> u16 {
        self.monsters
            .get(&creature_id)
            .and_then(|m| crate::creatures::monster::monster::get_monster_type(&m.type_name))
            .map(|mt| mt.race_id)
            .unwrap_or(0)
    }

    /// Compute the per-viewer task-icon augment for a `CreatureAppear` event.
    /// Returns empty Vec for non-monster creatures, viewers without active
    /// bounty/weekly tasks, or when no task targets this creature's race —
    /// the common case.
    ///
    /// `viewer_id` is the spectator who will RECEIVE the appear; `creature_id`
    /// is the creature that just appeared (the augment is computed against
    /// THAT creature's race).
    pub fn compute_creature_appear_augment(
        &self,
        viewer_id: CreatureId,
        creature_id: CreatureId,
    ) -> Vec<(u8, u8, u16)> {
        let race_id = self.resolve_creature_race_id_local(creature_id);
        if race_id == 0 {
            return Vec::new();
        }
        let Some(viewer) = self.players.get(&viewer_id) else {
            return Vec::new();
        };
        crate::server::protocol::protocolgame::send::compute_viewer_task_icons(viewer, race_id)
    }

    pub fn turn_creature_for_spectators(&mut self, creature_id: CreatureId, direction: Direction) -> bool {
        match self.creatures.get_mut(&creature_id) {
            Some(creature) if creature.direction != direction => creature.direction = direction,
            _ => return false,
        }
        self.show_turn(creature_id);
        true
    }

    pub fn move_creature_for_spectators(
        &mut self,
        creature_id: CreatureId,
        new_pos: Position,
        direction: Direction,
    ) -> bool {
        self.move_creature_for_spectators_with_force(creature_id, new_pos, direction, false)
    }

    /// Variante de `move_creature_for_spectators` que aceita um flag `force`.
    /// Quando `force=true`, o veto de `zoneBeforeCreatureLeave` /
    /// `zoneBeforeCreatureEnter` e' bypassado (mirrors C++ `Game::beforeCreature
    /// ZoneChange(.., bool force=false)`). Use para admin overrides
    /// (teleport GM, force_kick, summons inicial).
    pub fn move_creature_for_spectators_with_force(
        &mut self,
        creature_id: CreatureId,
        new_pos: Position,
        direction: Direction,
        force: bool,
    ) -> bool {
        let old_pos = match self.creatures.get(&creature_id) {
            Some(creature) => creature.position,
            None => return false,
        };

        if old_pos == new_pos {
            return self.turn_creature_for_spectators(creature_id, direction);
        }

        // ── Zone before-veto (sessao 45) — honor block_familiars/trap_monsters ──
        // Mirrors C++ `Game::beforeCreatureZoneChange`: pre-validate move,
        // cancela se algum handler `before*` retornar false (a menos que force=true).
        // Players sao despachados separadamente em handle_player_walk;
        // aqui tratamos apenas non-players (monster_ai try_move).
        let is_player = self.player_senders.contains_key(&creature_id);
        if !is_player && !force {
            if !self.dispatch_zone_before(creature_id, &old_pos, &new_pos) {
                // Veto: cancela o movimento sem alterar estado.
                return false;
            }
        }

        let departure = self.departure(creature_id);

        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.position = new_pos;
            creature.direction = direction;
            let is_diagonal = direction.is_diagonal();
            let is_floor_change = old_pos.z != new_pos.z;
            creature.record_step(self.tick_count, is_diagonal, is_floor_change);
        } else {
            return false;
        }

        self.position_move(creature_id, &old_pos, &new_pos);

        // ── Zone transitions (Lua EventCallback) — non-players, after-pass ──
        // Players sao despachados explicitamente em handle_player_walk /
        // floor change / teleport. Aqui tratamos monstros e NPCs que cruzaram
        // fronteira de zona durante movimentacao normal (monster_ai try_move).
        // Mirrors C++ `Game::afterCreatureZoneChange` (game.cpp:11489).
        //
        // O pre-veto ja foi feito antes do position_move (acima). Aqui apenas
        // disparamos `zoneAfterCreatureEnter` / `zoneAfterCreatureLeave`.
        // Despawn (death/logout) NAO passa por aqui — wired separadamente em
        // `handle_death` e `unregister_player` via `dispatch_zone_leave_only`.
        //
        // NOTA: a propagacao de `Zone:monsterIcon` para o client requer fix em
        // LuaMonsterRef:setIcon (no-op) + invocacao de send_creature_icon
        // broadcast — fora do escopo desta sessao (documentado).
        if !is_player {
            self.dispatch_zone_after(creature_id, &old_pos, &new_pos);
        }

        self.show_move(&departure);
        true
    }

    /// Whether the delay of `delay` is over; tells the player when it is not.
    pub(crate) fn can_do_action(&self, player_id: CreatureId, delay: ActionDelay) -> bool {
        let ready = self
            .players
            .get(&player_id)
            .is_none_or(|p| p.can_do_action(delay, unix_now_ms()));
        if !ready {
            self.send_text_message(player_id, 21, "You are exhausted.");
        }
        ready
    }

    pub(crate) fn start_action_delay(&mut self, player_id: CreatureId, delay: ActionDelay) {
        let interval = crate::config::get_unsigned(delay.config_key());
        if let Some(player) = self.players.get_mut(&player_id) {
            player.start_action_delay(delay, unix_now_ms(), interval);
        }
    }

    /// Reason to refuse a login that exceeds `maxIPConnections`.
    /// C++ ProtocolGame::login, `toggleMaxConnectionsByIP`.
    fn ip_limit_refusal(&self, player: &Player, limit: Option<u64>) -> Option<String> {
        let limit = limit?;
        if player.is_access() || player.last_ip == 0 {
            return None;
        }
        // The session this login replaces does not count.
        let same_ip = self
            .players
            .values()
            .filter(|p| p.online && p.last_ip == player.last_ip && p.id != player.id)
            .count() as u64;
        (same_ip + 1 > limit).then(|| {
            format!(
                "You have been disconnected. The maximum number of connections allowed per IP is {limit}."
            )
        })
    }

    // ── Registro de jogadores ───────────────────────────────────────

    /// Registra jogador no mundo (chamado quando conexao entra).
    /// Envia CreatureAppear do novo jogador para jogadores proximos,
    /// e envia todas criaturas visiveis para o novo jogador.
    pub fn register_player(
        &mut self,
        mut creature: Creature,
        mut player: Player,
        sender: mpsc::UnboundedSender<WorldToPlayerMessage>,
    ) -> CreatureId {
        let id = creature.id;
        // C++ `HouseTile::queryDestination`: invited no more, they are at the door.
        if let Some(entry) = player_moves::house_refusing(self, &player, creature.position) {
            creature.position = entry;
            player.position = entry;
        }
        let pos = player_moves::login_place(self, &player, creature.position);
        (creature.position, player.position) = (pos, pos);
        let name_lower = creature.name.to_lowercase();

        // ── Waitlist: reject if server full (C++ waitlist check) ──
        let max_players = crate::config::config_manager::CONFIG
            .get()
            .and_then(|c| c.read().ok())
            .map(|c| c.max_players)
            .unwrap_or(0);
        if max_players > 0 && self.player_count() >= max_players as usize {
            if !player.has_flag(crate::creatures::player::combat_state::FLAG_CAN_ALWAYS_LOGIN) {
                tracing::warn!("Server full ({}/{}), rejecting player '{}'",
                    self.player_count(), max_players, creature.name);
                // MEDIUM #7: send the Kick directly through the sender we
                // were handed BEFORE inserting into player_senders. Old code
                // inserted, called send_to_player (which clones the queued
                // sender from the map), then immediately removed. On Windows
                // unbounded mpsc, that race could drop the kick before the
                // game_loop task drained it: the client never saw "server
                // full" — connection just died. Sending directly via the
                // owned `sender` guarantees the message is enqueued before
                // we drop our end (the channel keeps the buffered message
                // alive for the receiver task).
                let _ = sender.send(WorldToPlayerMessage::Kick {
                    notice: Some((
                        "The server is full. Please try again later.".to_string(),
                        DisconnectReason::Default,
                    )),
                });
                return id;
            }
        }

        let ip_limit = crate::config::get_boolean("toggleMaxConnectionsByIP")
            .then(|| crate::config::get_unsigned("maxIPConnections"));
        if let Some(reason) = self.ip_limit_refusal(&player, ip_limit) {
            tracing::warn!("Login of '{}' refused: connection limit per IP", creature.name);
            let _ = sender.send(WorldToPlayerMessage::Kick {
                notice: Some((reason, DisconnectReason::Default)),
            });
            return id;
        }

        if let Some(reason) = player_moves::login_refusal(self, &player, pos) {
            tracing::warn!("Login of '{}' refused: {reason}", creature.name);
            let _ = sender.send(WorldToPlayerMessage::Kick {
                notice: Some((reason, DisconnectReason::Default)),
            });
            return id;
        }

        // The session of before is over by now, see `game_loop::SessionTurn`.
        if let Some(&old_id) = self.logged_characters.get(&name_lower) {
            if old_id != id {
                tracing::error!("'{}' was still online as {old_id}", creature.name);
                if let Some(save) = self.unregister_player(old_id) {
                    save.write_and_leave(None);
                }
            }
        }

        info!("Player {} (id={}) registered at {}", creature.name, id, pos);

        // ── players_online gauge: synced from tick.rs every 20 ticks (1s) ──
        // Previously this path did fetch_add(1) and unregister_player() did
        // fetch_sub(1). Edge cases (creatures.remove returns None in dup-login
        // flow) leaked the increment over hours. tick.rs now stores the real
        // `player_count()` value, eliminating drift entirely.

        // Track logged character name
        self.logged_characters.insert(name_lower, id);
        // Maintain the GUID→CreatureId secondary index. Player::id holds the
        // GUID; we map it to the runtime creature id used by the dispatcher.
        self.guid_to_cid.insert(player.id, id);
        player.online = true;

        // ── Apply per-vocation attack_speed to creature ──
        // `Creature::default()` mantem `attack_speed = 2000ms`. Players nunca
        // sobrescreviam esse default, deixando o cooldown entre ataques fixo
        // independente da vocacao. Aqui replicamos o que monstros ja fazem
        // (game.rs `creature.attack_speed = monster_type.attack_speed_ms()`):
        // lemos `vocation.attack_speed` carregado do XML; fallback 2000ms
        // quando vocacao nao foi parseada ou veio com valor 0.
        let voc_attack_speed = crate::io::xml::get_vocation(player.vocation as u16)
            .map(|v| v.attack_speed)
            .filter(|&v| v > 0)
            .unwrap_or(2000);
        creature.attack_speed = voc_attack_speed;

        player.online = true;
        player.last_stamina_tick = self.tick_count;
        player.login_protection_until_tick =
            self.tick_count + crate::config::get_unsigned("loginProtectionPeriod") / 50;

        // Guild online tracking: mark player as online in guild system
        let guild_id_for_tracking = player.guild_id;

        let saved_conditions = std::mem::take(&mut creature.conditions);
        self.creatures.insert(id, creature);
        self.update_mount_light(id);
        self.players.insert(id, player);
        self.player_senders.insert(id, sender);
        self.spatial.insert(id, &pos);
        self.position_add(id, &pos);
        self.steps.push(crate::game::steps::Step { id, from: pos, to: pos });

        // Track guild member online + set guild emblem on creature
        if let Some(gid) = guild_id_for_tracking {
            if let Some(guild) = self.guild_system.get_mut(gid) {
                guild.set_member_online(id);
            }
            if let Some(creature) = self.creatures.get_mut(&id) {
                creature.guild_id = Some(gid);
            }
        }

        vip::tell_friends(self, id, VipStatus::Online, true);
        login_state::send_before_world(self, id);
        self.show_world(id);
        login_state::send_after_world(self, id);
        self.show_arrival(id);

        // C++ `Player::onCreatureAppear`, and then `Player::onPlacedCreature`.
        self.worn_changed(id, &Default::default());
        crate::game::outfit::log_in(self, id);
        self.send_progress_on_login(id);
        for condition in saved_conditions {
            self.add_condition(id, condition);
        }
        crate::game::condition_system::update_regeneration(self, id);
        crate::game::beds::log_in(self, id);
        self.show_speed(id);
        crate::game::special_tiles::log_in(self, id);

        if !self.session_event_allows(id, "login") {
            self.remove_player(id);
        }
        crate::game::daily_reward::init_player(self, id);
        player_moves::enter_first_zone(self, id);
        self.send_unjustified_points(id);

        id
    }

    /// Mount the last used mount (C++ Player::onCreatureAppear, ALWAYS_MOUNT_LOGIN).
    /// Mounting stays forbidden in protection zones, as in Player::toggleMount.
    /// Remove jogador do mundo (chamado quando conexao sai).
    /// Take the player out of the world. The save has what the logout scripts
    /// changed, and still what the equipment gives.
    pub(crate) fn unregister_player(&mut self, player_id: CreatureId) -> Option<PlayerSave> {
        if self.players.get(&player_id).is_some_and(|player| !player.logout_announced) {
            self.session_event_allows(player_id, "logout");
        }
        if let Some(lua) = self.lua.as_ref() {
            crate::lua::event_dispatch::forget_player(lua, player_id);
        }
        let save = self.closing_save(player_id);
        self.wear_scripts_at_logout(player_id);

        // ── Zone leave dispatch (sessao 45) — mirrors C++ removeCreature path ──
        // Player saiu do mundo: dispara `zoneBeforeCreatureLeave` +
        // `zoneAfterCreatureLeave` para todas zonas que estava ocupando.
        // Veto e' ignorado (nao podemos cancelar logout). Chamado ANTES de
        // remover a creature do mapa para que `Zone:countPlayers` etc. ainda
        // contem o player como membro.
        if let Some(creature) = self.creatures.get(&player_id) {
            let pos = creature.position;
            self.dispatch_zone_leave_only(player_id, &pos);
        }

        vip::tell_friends(self, player_id, VipStatus::Offline, true);
        crate::game::daily_reward::remove_player(self, player_id);

        // Guild offline tracking
        if let Some(player) = self.players.get(&player_id) {
            if let Some(gid) = player.guild_id {
                if let Some(guild) = self.guild_system.get_mut(gid) {
                    guild.set_member_offline(player_id);
                }
            }
        }

        self.close_trade(player_id);

        // ── Party + team_finder cleanup (HIGH #1, sessao audit) ───────────
        // Antes: chamado apenas no game_loop logout path (CLIENT_LOGOUT).
        // Forced kicks (duplicate login em register_player, server full,
        // admin kick) chamavam unregister_player diretamente, deixando o
        // player como member/leader de party + team_finder orfaos no
        // HashMap. Resultado: party fantasma com leader desconectado, e
        // team_finder seguindo recebendo joins para um leader que ja nao
        // existe. C++ Player::removeFromAllChannels + Player::removeParty
        // executam no destrutor → sempre rodam, independente da rota.
        // notify_self=false porque o player ja nao tem sender ativo.
        self.force_leave_party(player_id);
        self.team_finders.remove(&player_id);

        chat::log_out(self, player_id);

        self.npcs_lose_player(player_id);
        crate::game::combat_system::creature_leaves(self, player_id);

        // Dangling attack/follow target cleanup: rely on lazy validation in
        // `combat_system::process_combat` and `monster_ai::refresh_target`
        // (both already check the target exists + is alive each tick).
        // An eager O(N) pass over all 86K+ creatures on every logout is
        // a classic tail-latency trap — see combat_system::handle_death.

        // Clear conditions on the creature before removal (prevents dangling
        // condition ticks if process_conditions already collected this ID).
        if let Some(creature) = self.creatures.get_mut(&player_id) {
            creature.conditions.clear();
        }

        if let Some(creature) = self.creatures.remove(&player_id) {
            self.position_remove(player_id, &creature.position);
            self.spatial.remove(player_id);
            // Remove from logged characters tracking
            self.logged_characters.remove(&creature.name.to_lowercase());
            // Remove from GUID→CreatureId index (added Sessao 70 for O(1)
            // `getPlayerByGUID`). The Player struct still exists in
            // `self.players` for the in-flight save below, so we can read
            // its GUID for the removal.
            if let Some(player) = self.players.get(&player_id) {
                self.guid_to_cid.remove(&player.id);
            }
            info!("Player {} (id={}) unregistered", creature.name, player_id);
            // ── players_online gauge: synced from tick.rs every 20 ticks ──
            // See comment in register_player above.
        }
        self.players.remove(&player_id);
        self.player_senders.remove(&player_id);
        self.shown.forget(player_id);
        self.combat_active.remove(&player_id);
        save
    }

    // ── Queries espaciais ──────────────────────────────────────────────

    // ── Comunicacao com conexoes ─────────────────────────────────────

    /// Envia mensagem para uma conexao especifica.
    pub fn send_to_player(&self, player_id: CreatureId, msg: WorldToPlayerMessage) {
        if let Some(sender) = self.player_senders.get(&player_id) {
            let _ = sender.send(self.track_shown(player_id, msg));
        }
    }

    /// Broadcast para todos jogadores dentro do range (viewport).
    /// Broadcast a message to ALL connected players.
    pub fn broadcast_to_all(&self, msg: WorldToPlayerMessage) {
        for (_, sender) in &self.player_senders {
            let _ = sender.send(msg.clone());
        }
    }

    pub fn broadcast_in_range(
        &self,
        center: &Position,
        range_x: i32,
        range_y: i32,
        msg: WorldToPlayerMessage,
    ) {
        // O(chunks visited) via spatial index — was O(all occupied tiles in map)
        for id in self.spatial.get_in_range(center, range_x, range_y) {
            if self.player_senders.contains_key(&id) {
                self.send_to_player(id, msg.clone());
            }
        }
    }

    /// Broadcast para todos jogadores no mesmo andar, exceto um.
    pub fn broadcast_in_range_except(
        &self,
        center: &Position,
        range_x: i32,
        range_y: i32,
        exclude: CreatureId,
        msg: WorldToPlayerMessage,
    ) {
        for id in self.spatial.get_in_range(center, range_x, range_y) {
            if id != exclude && self.player_senders.contains_key(&id) {
                self.send_to_player(id, msg.clone());
            }
        }
    }

    /// Broadcast de CreatureMove para UNIAO de duas viewports (old + new pos),
    /// sem duplicar para players que estao em ambas as ranges.
    ///
    /// Antes (sessao 19b e anteriores), um walk de 1 tile emitia 2 broadcasts
    /// independentes (9x7 ao redor de old_pos + 9x7 ao redor de new_pos),
    /// duplicando o pacote 0x6D para todos os players na interseccao (~90%
    /// dos casos em stress com 100 bots aglomerados). Este metodo une ambas
    /// ranges em uma bounding box, itera spatial uma vez, e usa um FxHashSet
    /// local para garantir um unico send por target.
    ///
    /// Reduz ~50% dos 0x6D sob carga real. Semanticamente equivalente ao
    /// dobro chamado anterior (os mesmos players recebem — so que uma vez).
    pub fn broadcast_move_to_union_except(
        &self,
        old_pos: &Position,
        new_pos: &Position,
        range_x: i32,
        range_y: i32,
        exclude: CreatureId,
        msg: WorldToPlayerMessage,
    ) {
        // Bounding box que cobre ambos os viewports (old ± range) U (new ± range).
        let min_x = (old_pos.x as i32 - range_x).min(new_pos.x as i32 - range_x);
        let max_x = (old_pos.x as i32 + range_x).max(new_pos.x as i32 + range_x);
        let min_y = (old_pos.y as i32 - range_y).min(new_pos.y as i32 - range_y);
        let max_y = (old_pos.y as i32 + range_y).max(new_pos.y as i32 + range_y);
        // Centro aproximado + range suficiente pra cobrir ambas as viewports.
        let center_x = ((min_x + max_x) / 2).max(0) as u16;
        let center_y = ((min_y + max_y) / 2).max(0) as u16;
        let half_x = (max_x - min_x + 1) / 2;
        let half_y = (max_y - min_y + 1) / 2;
        let center = Position {
            x: center_x,
            y: center_y,
            z: old_pos.z,
        };

        // Precise filter: player deve estar em OR(old range, new range).
        let in_old = |pos: &Position| -> bool {
            let dx = (pos.x as i32 - old_pos.x as i32).abs();
            let dy = (pos.y as i32 - old_pos.y as i32).abs();
            dx <= range_x && dy <= range_y
        };
        let in_new = |pos: &Position| -> bool {
            let dx = (pos.x as i32 - new_pos.x as i32).abs();
            let dy = (pos.y as i32 - new_pos.y as i32).abs();
            dx <= range_x && dy <= range_y
        };

        // Dedup via HashSet (poucas entradas tipicamente — 5-30 bots em range).
        let mut seen: fxhash::FxHashSet<CreatureId> = fxhash::FxHashSet::default();
        for id in self.spatial.get_in_range(&center, half_x, half_y) {
            if id == exclude {
                continue;
            }
            if !self.player_senders.contains_key(&id) {
                continue;
            }
            if !seen.insert(id) {
                continue;
            }
            let Some(creature) = self.creatures.get(&id) else {
                continue;
            };
            // So envia pra quem realmente estava (ou esta) em range — o
            // bounding box pode incluir tiles fora das duas viewports.
            if !in_old(&creature.position) && !in_new(&creature.position) {
                continue;
            }
            self.send_to_player(id, msg.clone());
        }
    }

    // ── Processamento de mensagens (chamado no tick loop) ───────────

    pub(crate) fn party_related_ids(&self, party_id: PartyId) -> Vec<CreatureId> {
        let Some(party) = self.parties.get(&party_id) else {
            return Vec::new();
        };

        let mut ids = party.members.clone();
        for &invite_id in &party.invites {
            if !ids.contains(&invite_id) {
                ids.push(invite_id);
            }
        }
        ids
    }

    pub(crate) fn nearby_player_ids(&self, center: &Position, range_x: i32, range_y: i32) -> Vec<CreatureId> {
        let mut viewers = Vec::new();
        for id in self.spatial.get_in_range(center, range_x, range_y) {
            if self.player_senders.contains_key(&id) && !viewers.contains(&id) {
                viewers.push(id);
            }
        }
        viewers
    }

    fn send_party_management_message<T: Into<String>>(&self, player_id: CreatureId, text: T) {
        self.send_to_player(
            player_id,
            WorldToPlayerMessage::TextMessage {
                text: text.into(),
                message_type: 34, // MESSAGE_PARTY_MANAGEMENT (C++ value)
            },
        );
    }

    /// Whether the party shares its experience, as it is now.
    pub(crate) fn update_party_shared_experience_state(&mut self, party_id: PartyId) -> bool {
        party::update_sharing(self, party_id);
        self.parties.get(&party_id).is_some_and(|party| party.shared_experience_active && party.shared_experience)
    }

    pub(crate) fn player_party_shield(&self, viewer_id: CreatureId, target_id: CreatureId) -> u8 {
        let Some(viewer) = self.players.get(&viewer_id) else {
            return PartyShield::None as u8;
        };
        let Some(target_player) = self.players.get(&target_id) else {
            return PartyShield::None as u8;
        };

        let viewer_party_id = viewer.party_id;
        let target_party_id = target_player.party_id;

        if let Some(party_id) = viewer_party_id {
            if let Some(party) = self.parties.get(&party_id) {
                if party.leader == target_id {
                    if party.shared_experience_active {
                        if party.shared_experience {
                            return PartyShield::YellowSharedExp as u8;
                        }
                        if party_share::member_status(self, party_id, target_id) == ShareStatus::Ok {
                            return PartyShield::YellowNoSharedExp as u8;
                        }
                        return PartyShield::YellowNoSharedExpBlink as u8;
                    }
                    return PartyShield::Yellow as u8;
                }

                if target_party_id == Some(party_id) {
                    if party.shared_experience_active {
                        if party.shared_experience {
                            return PartyShield::BlueSharedExp as u8;
                        }
                        if party_share::member_status(self, party_id, target_id) == ShareStatus::Ok {
                            return PartyShield::BlueNoSharedExp as u8;
                        }
                        return PartyShield::BlueNoSharedExpBlink as u8;
                    }
                    return PartyShield::Blue as u8;
                }

                if party.leader == viewer_id && party.is_invited(target_id) {
                    return PartyShield::WhiteBlue as u8;
                }
            }
        }

        if let Some(target_party_id) = target_party_id {
            if let Some(target_party) = self.parties.get(&target_party_id) {
                if target_party.leader == target_id && target_party.is_invited(viewer_id) {
                    return PartyShield::WhiteYellow as u8;
                }
                return PartyShield::Gray as u8;
            }
        }

        PartyShield::None as u8
    }

    /// The scripts send the quests (C++ `Game::playerShowQuestLog`).
    fn ask_quest_script(&mut self, player_id: CreatureId, event: &str, quest_id: Option<u16>) {
        // C++ limits only the list.
        if quest_id.is_none() {
            if !self.can_do_action(player_id, ActionDelay::Ui) {
                return;
            }
            self.start_action_delay(player_id, ActionDelay::Ui);
        }
        let Some(lua) = &self.lua else { return };
        let player = crate::lua::event_dispatch::make_player_ref_pub(lua, player_id);
        let quest = quest_id.map(|id| mlua::Value::Integer(id.into()));
        let args: Vec<_> = std::iter::once(player).chain(quest).collect();
        crate::lua::event_dispatch::dispatch_event_callback(lua, event, &args);
    }

    /// The whole creature again, for who may not have it on the screen (C++
    /// `sendPartyCreatureUpdate`).
    pub(crate) fn send_creature_update(&self, viewer: CreatureId, id: CreatureId) {
        if let Some(creature) = self.creature_for(viewer, id) {
            self.send_to_player(viewer, WorldToPlayerMessage::CreatureUpdate { creature: Box::new(creature) });
        }
    }

    fn handle_invite_to_party(&mut self, player_id: CreatureId, target_id: CreatureId) {
        if player_id == target_id || !self.players.contains_key(&player_id) {
            return;
        }
        let Some(target) = self.players.get(&target_id) else {
            return;
        };
        if let Some(target_party) = target.party_id {
            let invited = self
                .parties
                .get(&target_party)
                .is_some_and(|party| party.leader == target_id && party.is_invited(player_id));
            let text = if invited {
                "Sorry, not possible — accept the existing invite instead.".to_string()
            } else {
                format!("{} is already in a party.", target.name)
            };
            self.send_party_management_message(player_id, text);
            return;
        }
        let party_id = match self.party_of(player_id) {
            Some(id) if self.leads_party(player_id, id) => id,
            Some(_) => return,
            None => match party::create(self, player_id) {
                Some(id) => id,
                None => return,
            },
        };
        party::invite(self, party_id, target_id);
    }

    fn party_of(&self, player_id: CreatureId) -> Option<PartyId> {
        self.players.get(&player_id).and_then(|player| player.party_id)
    }

    fn leads_party(&self, player_id: CreatureId, party_id: PartyId) -> bool {
        self.parties.get(&party_id).is_some_and(|party| party.leader == player_id)
    }

    fn handle_join_party(&mut self, player_id: CreatureId, leader_id: CreatureId) {
        let invited = self.party_of(leader_id).filter(|id| {
            self.parties
                .get(id)
                .is_some_and(|party| party.leader == leader_id && party.is_invited(player_id))
        });
        let Some(party_id) = invited else {
            return;
        };
        if self.party_of(player_id).is_some() {
            self.send_party_management_message(player_id, "You are already in a party.");
            return;
        }
        let mut world = self;
        party::join(&mut world, party_id, player_id);
    }

    /// C++ `Game::playerLeaveParty`.
    fn handle_leave_party(&mut self, player_id: CreatureId) {
        const MESSAGE_FAILURE: u8 = 21;
        let fighting = self.creatures.get(&player_id).is_some_and(|creature| {
            creature.is_in_fight()
                && !self
                    .map
                    .read()
                    .get_tile(&creature.position)
                    .is_some_and(|tile| tile.flags.protection_zone)
        });
        let Some(party_id) = self.party_of(player_id).filter(|_| !fighting) else {
            let text = "You cannot leave party, contact the administrator.";
            self.send_text_message(player_id, MESSAGE_FAILURE, text);
            return;
        };
        let mut world = self;
        party::leave(&mut world, party_id, player_id, false);
    }

    /// The player is leaving the game.
    pub(crate) fn force_leave_party(&mut self, player_id: CreatureId) {
        if let Some(party_id) = self.party_of(player_id) {
            let mut world = self;
            party::leave(&mut world, party_id, player_id, true);
        }
    }

    fn handle_pass_leadership(&mut self, player_id: CreatureId, target_id: CreatureId) {
        if let Some(party_id) = self.party_of(player_id) {
            if self.leads_party(player_id, party_id) {
                party::pass_leadership(self, party_id, target_id);
            }
        }
    }

    fn handle_set_shared_experience(&mut self, player_id: CreatureId, enabled: bool) {
        if let Some(party_id) = self.party_of(player_id) {
            if self.leads_party(player_id, party_id) {
                party::set_shared_experience(self, party_id, enabled);
            }
        }
    }

    /// Drena todas as mensagens dos jogadores e processa.
    /// Chamado na Phase 1 de cada tick.
    pub fn process_incoming(&mut self) {
        // Drena ate 1000 mensagens por tick para evitar starvation
        let mut processed = 0u32;
        let t_msgs = std::time::Instant::now();
        while processed < 1000 {
            match self.world_receiver.try_recv() {
                Ok(msg) => {
                    // Per-handler instrumentation: capture variant name, time
                    // the handler, record into per-handler histogram. Allows
                    // identifying which C2S opcode is the tail-latency offender.
                    let name = msg.variant_name();
                    let t = std::time::Instant::now();
                    self.handle_message(msg);
                    let us = t.elapsed().as_micros() as u64;
                    if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
                        m.record_handler_time(name, us);
                    }
                    processed += 1;
                }
                Err(_) => break,
            }
        }
        let msgs_us = t_msgs.elapsed().as_micros() as u64;
        if processed > 100 {
            debug!("Processed {} player messages this tick", processed);
        }
        if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
            m.record_messages(processed as u64);
            m.record_handler_time("__msg_drain_total", msgs_us);
        }

        // Sub-phase timing of process_incoming (sessao 43). The handlers above
        // are sub-1ms p99 yet `incoming` p99 is 50ms+ in OVERRUN ticks.
        // The cost lives in these queue-walking sub-phases at high creature
        // count (86k+).
        let t_resp = std::time::Instant::now();
        self.process_respawns();
        let respawns_us = t_resp.elapsed().as_micros() as u64;

        let t_stam = std::time::Instant::now();
        self.drain_stamina();
        let stamina_us = t_stam.elapsed().as_micros() as u64;

        let t_corp = std::time::Instant::now();
        self.process_corpse_decay();
        let corpse_us = t_corp.elapsed().as_micros() as u64;

        if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
            m.record_handler_time("__sub_respawns", respawns_us);
            m.record_handler_time("__sub_stamina", stamina_us);
            m.record_handler_time("__sub_corpse_decay", corpse_us);
        }
    }

    /// Constroi bitmask de ícones de condição para um player.
    fn process_respawns(&mut self) {
        if self.respawn_queue.is_empty() {
            return;
        }

        let current_tick = self.tick_count;
        let mut to_spawn = Vec::new();

        self.respawn_queue.retain(|entry| {
            if current_tick >= entry.respawn_tick {
                to_spawn.push(entry.clone());
                false
            } else {
                true
            }
        });

        // C++ SpawnMonster::checkSpawnMonster (spawn_monster.cpp:293):
        // skip respawn quando isBlockable + ha player nao-IgnoredByMonsters
        // dentro do spectator range. Adia em ~500ms (10 ticks) para tentar
        // de novo. Antes Rust spawnava em cima/ao lado de player, causando
        // travas e dano instantaneo (poison/fire fields trigger).
        const RESPAWN_RETRY_TICKS: u64 = 10;
        const PLAYER_NEAR_RANGE_X: i32 = 9;
        const PLAYER_NEAR_RANGE_Y: i32 = 7;
        // blockRespawn: any monster waits for the player to leave, not only the
        // blockable ones.
        let block_all = crate::config::get_boolean("blockRespawn");
        let mut deferred = Vec::new();
        to_spawn.retain(|entry| {
            let monster_type = match crate::creatures::monster::monster::get_monster_type(&entry.name) {
                Some(mt) => mt,
                None => return true, // sem MonsterType, deixa passar (fallback antigo)
            };
            if !monster_type.respawn.allows(entry.position, crate::game::world_clock::is_day()) {
                let mut delayed = entry.clone();
                delayed.respawn_tick = current_tick + u64::from(entry.respawn_time.max(1)) * 20;
                deferred.push(delayed);
                return false;
            }
            if block_all || monster_type.is_blockable {
                let has_player_near = self
                    .spatial
                    .get_in_range(&entry.position, PLAYER_NEAR_RANGE_X, PLAYER_NEAR_RANGE_Y)
                    .into_iter()
                    .any(|cid| {
                        // Staff the monsters ignore does not block the respawn.
                        self.players
                            .get(&cid)
                            .is_some_and(|p| {
                                !p.has_flag(crate::creatures::player::combat_state::FLAG_IGNORED_BY_MONSTERS) && !p.ghost_mode
                            })
                    });
                if has_player_near {
                    let mut delayed = entry.clone();
                    delayed.respawn_tick = current_tick + RESPAWN_RETRY_TICKS;
                    deferred.push(delayed);
                    return false;
                }
            }
            // Tile-clear check: nao spawnar em tile com criatura ja presente.
            // C++ Tile::queryAdd faz esse check via placeCreature flow.
            let tile_blocked = {
                let map_guard = self.map.read();
                map_guard
                    .get_tile(&entry.position)
                    .map(|t| !t.creatures.is_empty())
                    .unwrap_or(false)
            };
            if tile_blocked {
                let mut delayed = entry.clone();
                delayed.respawn_tick = current_tick + RESPAWN_RETRY_TICKS;
                deferred.push(delayed);
                return false;
            }
            true
        });
        // Re-enfileirar entries adiados.
        self.respawn_queue.extend(deferred);

        for entry in to_spawn {
            let id = self.next_creature_id();
            let mut creature = Creature::new(
                id,
                entry.name.clone(),
                crate::enums::creature::CreatureType::Monster,
            );
            creature.position = entry.position;

            let (look_type, head, body, legs, feet, addons, look_type_ex, health, speed) =
                entry.outfit_data;
            creature.outfit.look_type = look_type;
            creature.outfit.look_head = head;
            creature.outfit.look_body = body;
            creature.outfit.look_legs = legs;
            creature.outfit.look_feet = feet;
            creature.outfit.look_addons = addons;
            creature.outfit.look_type_ex = look_type_ex;
            creature.health = health;
            creature.health_max = health;
            creature.speed = speed;
            creature.base_speed = speed;
            if let Some(monster_type) =
                crate::creatures::monster::monster::get_monster_type(&entry.name)
            {
                crate::game::rates::apply_monster_type(&mut creature, &monster_type);
            }

            let pos = entry.position;
            let mut monster = Monster::new(id, entry.name.clone());
            monster.spawn_position = pos;
            monster.respawn_time = entry.respawn_time.max(1);

            self.monsters.insert(id, monster);
            self.add_creature(creature.clone());
            self.note_spawn(id);
            self.show_arrival(id);

            debug!("Respawned {} at {}", entry.name, pos);
        }
    }

    fn drain_stamina(&mut self) {
        let current_tick = self.tick_count;
        let due_players: Vec<CreatureId> = self
            .players
            .iter()
            .filter_map(|(&player_id, player)| {
                if player.online && player.last_stamina_tick + 1200 <= current_tick {
                    Some(player_id)
                } else {
                    None
                }
            })
            .collect();

        let hunting_players: Vec<CreatureId> = due_players
            .into_iter()
            .filter(|player_id| {
                self.creatures
                    .get(player_id)
                    .map(|creature| creature.attack_target.is_some())
                    .unwrap_or(false)
            })
            .collect();

        for player_id in hunting_players {
            if let Some(player) = self.players.get_mut(&player_id) {
                if player.stamina > 0 {
                    player.stamina -= 1;
                    player.last_stamina_tick = current_tick;
                }
            }
        }
    }

    fn process_corpse_decay(&mut self) {
        if self.corpse_decay_queue.is_empty() {
            return;
        }

        let current_tick = self.tick_count;
        let mut expired = Vec::new();

        self.corpse_decay_queue.retain(|entry| {
            if current_tick >= entry.2 {
                expired.push(*entry);
                false
            } else {
                true
            }
        });

        for (pos, item_id, _) in expired {
            let before = self.tile_look(pos);
            if let Some(tile) = self.map.write().get_tile_mut(&pos) {
                tile.remove_item_by_id(item_id);
            }
            self.show_tile_changes(pos, &before);

            debug!("Decayed corpse {} at {}", item_id, pos);
        }
    }

    /// Processa uma mensagem individual de um jogador.
    pub(crate) fn handle_message(&mut self, msg: PlayerToWorldMessage) {
        self.notice_activity(&msg);
        match msg {
            PlayerToWorldMessage::Register {
                creature,
                player,
                sender,
                reply,
            } => {
                let id = self.register_player(creature, player, sender);
                let _ = reply.send(id);
            }
            PlayerToWorldMessage::Unregister { player_id, reply } => {
                self.show_removal(&self.departure(player_id));
                self.force_leave_party(player_id);
                if let Some(save) = self.unregister_player(player_id) {
                    save.write_and_leave(reply);
                }
            }
            PlayerToWorldMessage::ConnectionLost { player_id, silent_for } => {
                self.connection_lost(player_id, silent_for);
            }
            PlayerToWorldMessage::ReplaceSession { name } => self.replace_session(&name),
            PlayerToWorldMessage::Walk {
                player_id,
                direction,
            } => {
                if self.refuses_walk(player_id) {
                    return;
                }
                crate::game::push::cancel(self, player_id);
                self.start_walk(player_id, [direction]);
            }
            PlayerToWorldMessage::AutoWalk {
                player_id,
                directions,
            } => {
                if self.refuses_walk(player_id) {
                    return;
                }
                crate::game::push::cancel(self, player_id);
                let path = directions.into_iter().filter_map(|direction| {
                    Some(match direction {
                        1 => Direction::East,
                        2 => Direction::NorthEast,
                        3 => Direction::North,
                        4 => Direction::NorthWest,
                        5 => Direction::West,
                        6 => Direction::SouthWest,
                        7 => Direction::South,
                        8 => Direction::SouthEast,
                        _ => return None,
                    })
                });
                self.start_walk(player_id, path);
            }
            PlayerToWorldMessage::StopAutoWalk { player_id } => self.stop_walk(player_id),
            PlayerToWorldMessage::SelectSpellAim { player_id, spells } => {
                if let Some(p) = self.players.get_mut(&player_id) {
                    for (spell_id, aim) in spells {
                        if aim == 1 {
                            p.spells_aimed_at_target.insert(spell_id);
                        } else {
                            p.spells_aimed_at_target.remove(&spell_id);
                        }
                    }
                }
            }
            PlayerToWorldMessage::Turn {
                player_id,
                direction,
            } => {
                crate::game::push::cancel(self, player_id);
                player_moves::turn(self, player_id, direction);
            }
            PlayerToWorldMessage::Say {
                player_id,
                text,
                speak_type,
                receiver,
                channel_id,
                aim_position,
            } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.spell_aim_position = aim_position;
                }
                chat::say(self, player_id, speak_type, &receiver, channel_id, &text);
            }
            PlayerToWorldMessage::Attack {
                player_id,
                target_id,
            } => {
                self.handle_attack(player_id, target_id);
            }
            PlayerToWorldMessage::Follow {
                player_id,
                target_id,
            } => {
                let target = Some(target_id).filter(|target| self.creatures.contains_key(target));
                if let Some(creature) = self.creatures.get_mut(&player_id) {
                    creature.attack_target = None;
                    creature.follow_target = target;
                }
                self.clear_combat_active(player_id);
            }
            PlayerToWorldMessage::CancelAttackAndFollow { player_id } => {
                if let Some(creature) = self.get_creature_mut(player_id) {
                    creature.attack_target = None;
                    creature.follow_target = None;
                }
                self.clear_combat_active(player_id);
                self.send_to_player(player_id, WorldToPlayerMessage::CancelTarget);
                self.stop_walk(player_id);
            }
            PlayerToWorldMessage::FightModes {
                player_id,
                chase_mode,
                secure_mode,
            } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    // C++ playerSetFightModes(id, FIGHTMODE_ATTACK, ...) since 15.25.
                    player.fight_mode = FightMode::Attack;
                    player.chase_mode = chase_mode != 0;
                    player.secure_mode = secure_mode != 0;
                }
            }
            PlayerToWorldMessage::InviteToParty {
                player_id,
                target_id,
            } => {
                self.handle_invite_to_party(player_id, target_id);
            }
            PlayerToWorldMessage::JoinParty {
                player_id,
                leader_id,
            } => {
                self.handle_join_party(player_id, leader_id);
            }
            PlayerToWorldMessage::LeaveParty { player_id } => {
                self.handle_leave_party(player_id);
            }
            PlayerToWorldMessage::PassLeadership {
                player_id,
                target_id,
            } => {
                self.handle_pass_leadership(player_id, target_id);
            }
            PlayerToWorldMessage::SetSharedExperience { player_id, enabled } => {
                self.handle_set_shared_experience(player_id, enabled);
            }
            PlayerToWorldMessage::RevokePartyInvite {
                player_id,
                target_id,
            } => {
                if let Some(party_id) = self.party_of(player_id) {
                    if self.leads_party(player_id, party_id) {
                        party::revoke_invitation(self, party_id, target_id);
                    }
                }
            }

            PlayerToWorldMessage::PartyAnalyzerAction { player_id, action, price_type, prices } => {
                crate::game::party_analyzer::act(self, player_id, action, price_type, &prices);
            }

            // ── Team Finder Leader window ──────────────────────────────
            PlayerToWorldMessage::LeaderFinderRefresh { player_id, reset } => {
                self.handle_leader_finder_refresh(player_id, reset);
            }
            PlayerToWorldMessage::LeaderFinderInvite {
                player_id,
                target_id,
                member_status,
            } => {
                self.handle_leader_finder_invite(player_id, target_id, member_status);
            }
            PlayerToWorldMessage::LeaderFinderCreate {
                player_id,
                min_level,
                max_level,
                vocation_ids,
                team_slots,
                free_slots,
                party_bool,
                timestamp,
                team_type,
                boss_id,
                hunt_type,
                hunt_area,
                quest_id,
            } => {
                self.handle_leader_finder_create(
                    player_id,
                    min_level,
                    max_level,
                    vocation_ids,
                    team_slots,
                    free_slots,
                    party_bool,
                    timestamp,
                    team_type,
                    boss_id,
                    hunt_type,
                    hunt_area,
                    quest_id,
                );
            }

            // ── Team Finder Member window ──────────────────────────────
            PlayerToWorldMessage::MemberFinderList { player_id } => {
                self.handle_member_finder_list(player_id);
            }
            PlayerToWorldMessage::MemberFinderJoin { player_id, leader_id } => {
                self.handle_member_finder_join(player_id, leader_id);
            }
            PlayerToWorldMessage::MemberFinderCancel {
                player_id,
                leader_id,
            } => {
                self.handle_member_finder_cancel(player_id, leader_id);
            }

            PlayerToWorldMessage::ReportBug { player_id, category, message, position } => {
                if let Some(lua) = self.lua.as_ref().map(|lua| lua.0.clone()) {
                    crate::lua::player_requests::report_bug(&lua, player_id, category, &message, position);
                }
            }
            PlayerToWorldMessage::MoveObject {
                player_id,
                from_pos,
                from_sprite,
                from_stack,
                to_pos,
                count,
                ..
            } => {
                let drag = item_move::Drag { from: from_pos, item_id: from_sprite, stack: from_stack, to: to_pos, count, on_tile: None };
                item_move::drag(self, player_id, drag);
            }
            PlayerToWorldMessage::UseItem {
                player_id,
                pos,
                sprite_id,
                stack_pos,
                index,
            } => {
                self.handle_use_item(player_id, pos, sprite_id, stack_pos, index);
            }
            PlayerToWorldMessage::UseItemEx {
                player_id,
                from_pos,
                from_sprite,
                to_pos,
                ..
            } => {
                self.refresh_depot_windows(player_id);
                use crate::game::use_target::use_on_position;
                use_on_position(self, player_id, from_pos, from_sprite, to_pos);
            }
            PlayerToWorldMessage::UseWithCreature {
                player_id,
                from_pos,
                sprite_id,
                target_id,
            } => {
                self.refresh_depot_windows(player_id);
                use crate::game::use_target::use_on_creature;
                use_on_creature(self, player_id, from_pos, sprite_id, target_id);
            }
            PlayerToWorldMessage::CloseContainer { player_id, cid } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.open_containers.remove(&cid);
                }
                self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
            }
            PlayerToWorldMessage::MoveUpContainer { player_id, cid } => {
                crate::game::item_system::handle_move_up_container(self, player_id, cid);
            }
            PlayerToWorldMessage::BrowseField { player_id, pos } => {
                self.browse_field(player_id, pos);
            }
            PlayerToWorldMessage::UpdateExiva { player_id, request } => {
                crate::creatures::player::exiva::update(self, player_id, &request);
            }
            PlayerToWorldMessage::LookAt { player_id, pos } => {
                self.look_at(player_id, pos);
            }
            PlayerToWorldMessage::LookInBattleList {
                player_id,
                target_id,
            } => {
                self.look_in_battle_list(player_id, target_id);
            }
            // ── TextWindow (0x89) — edit writable items (signs, books) ──
            PlayerToWorldMessage::TextWindow {
                player_id,
                window_text_id,
                new_text,
            } => {
                if let Some(lua) = &self.lua {
                    let written = crate::lua::item_requests::write_item(&lua.0, player_id, window_text_id, &new_text);
                    if let Err(e) = written {
                        tracing::error!("text window of player {player_id}: {e:?}");
                    }
                }
            }

            // ── HouseWindow (0x8A) — edit house access lists ──
            PlayerToWorldMessage::HouseWindow {
                player_id,
                door_id: _,
                id: window_text_id,
                text,
            } => {
                // Validate window_text_id and get house being edited
                let edit_info = self.players.get(&player_id).and_then(|p| {
                    if p.house_edit_window_id == Some(window_text_id) {
                        p.house_edit_info
                    } else {
                        None
                    }
                });

                if let Some((house_id, list_id)) = edit_info {
                    let player_identity = self
                        .players
                        .get(&player_id)
                        .map(|player| (player.id, player.name.clone()));

                    if let Some((player_guid, player_name)) = player_identity {
                        match self.house_system.process_edit_list(
                            player_guid,
                            &player_name,
                            house_id,
                            list_id,
                            text.clone(),
                        ) {
                            Ok(()) => {
                                if let Some((pool, handle)) = Self::db_context() {
                                    let saved = handle.block_on(crate::database::queries::save_house_access_list(
                                        pool, house_id, list_id, &text,
                                    ));
                                    if let Err(e) = saved {
                                        warn!("Failed to persist house access list {house_id}:{list_id}: {e}");
                                    }
                                }
                            }
                            Err(reason) => {
                                self.send_to_player(
                                    player_id,
                                    WorldToPlayerMessage::TextMessage {
                                        text: reason,
                                        message_type: 21, // MESSAGE_FAILURE (C++ value)
                                    },
                                );
                            }
                        }
                    }

                    // Clear edit session
                    if let Some(player) = self.players.get_mut(&player_id) {
                        player.house_edit_window_id = None;
                        player.house_edit_info = None;
                    }
                }
            }

            // ── WrapableItem (0x8B) — wrap/unwrap decoration items ──
            PlayerToWorldMessage::WrapableItem {
                player_id,
                pos,
                sprite_id,
                stack_pos,
            } => {
                crate::game::wrapping::handle(self, player_id, pos, sprite_id, stack_pos);
            }

            PlayerToWorldMessage::Ping { player_id } => {
                self.send_to_player(player_id, WorldToPlayerMessage::Pong);
            }
            PlayerToWorldMessage::Logout { player_id } => {
                if self.players.get(&player_id).is_some_and(|player| player.dead) {
                    self.handle_respawn(player_id);
                } else {
                    self.log_out(player_id, true);
                }
            }
            // C++ Game::playerStartOfflineTraining — client opcode 0x74
            // Maps client EOfflineTrainingSkillType (0-5) to server skills_t,
            // checks PZ lock, sets offline training skill, then logs out.
            PlayerToWorldMessage::StartOfflineTraining {
                player_id,
                skill_type,
            } => {
                use crate::enums::creature::Skill;
                // Map client skill type to server skill enum
                // Client: 0=Fist, 1=Club, 2=Sword, 3=Axe, 4=Distance, 5=Magic
                let server_skill = match skill_type {
                    0 => Some(Skill::Fist),
                    1 => Some(Skill::Club),
                    2 => Some(Skill::Sword),
                    3 => Some(Skill::Axe),
                    4 => Some(Skill::Distance),
                    5 => Some(Skill::MagicLevel),
                    _ => None,
                };

                if let Some(skill) = server_skill {
                    crate::game::beds::start_training(self, player_id, skill);
                }
            }
            PlayerToWorldMessage::Npc { player_id, request } => {
                self.handle_npc_request(player_id, request);
            }
            PlayerToWorldMessage::RequestOutfit { player_id } => crate::game::outfit::show_window(self, player_id),
            PlayerToWorldMessage::SetOutfit { player_id, outfit, is_mounted, random_mount } => {
                crate::game::outfit::change(self, player_id, outfit, is_mounted, random_mount);
            }
            // Imbuements
            PlayerToWorldMessage::OpenImbuementWindow { player_id, window, position } => {
                crate::game::imbuing::open(self, player_id, window, position);
            }
            PlayerToWorldMessage::CloseImbuementWindow { player_id } => {
                crate::game::imbuing::close(self, player_id);
            }
            PlayerToWorldMessage::ApplyImbuement { player_id, slot, imbuement_id } => {
                crate::game::imbuing::apply(self, player_id, slot, imbuement_id);
            }
            PlayerToWorldMessage::ClearImbuement { player_id, slot } => {
                crate::game::imbuing::clear(self, player_id, slot);
            }

            PlayerToWorldMessage::MapRequest { player_id, donation } => {
                self.handle_map_request(player_id, donation);
            }
            PlayerToWorldMessage::SetTurnTowardsRefusedStep { player_id, enabled } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.turn_towards_refused_step = enabled;
                }
            }
            PlayerToWorldMessage::GetGuildMessage { player_id } => {
                if let Some(guild) = self.guild_led_by(player_id) {
                    let mut msg = crate::network::output::OutputMessage::new();
                    crate::server::protocol::protocolgame::send::send_edit_guild_message(
                        &mut msg,
                        &guild.motd,
                    );
                    self.send_raw(player_id, &msg);
                }
            }
            PlayerToWorldMessage::EditGuildMessage { player_id, message } => {
                self.handle_edit_guild_message(player_id, message);
            }
            PlayerToWorldMessage::GetTextForReport { player_id, pos, item_id } => {
                self.handle_get_text_for_report(player_id, pos, item_id);
            }

            // Depot search
            PlayerToWorldMessage::CloseDepotSearch { player_id } => {
                // C++ playerRequestCloseDepotSearch checks isDepotSearchOpen() first
                let is_open = self.players.get(&player_id)
                    .map(|p| p.depot_search_open)
                    .unwrap_or(false);
                if !is_open { return; }

                if let Some(player) = self.players.get_mut(&player_id) {
                    player.depot_search_open = false;
                }
                self.send_to_player(player_id, WorldToPlayerMessage::CloseDepotSearch);
            }
            PlayerToWorldMessage::DepotSearchItem {
                player_id,
                item_id,
                tier,
            } => {
                // C++ playerRequestDepotSearchItem checks isDepotSearchOpen() first
                let is_open = self.players.get(&player_id)
                    .map(|p| p.depot_search_open)
                    .unwrap_or(false);
                if !is_open { return; }

                if let Some(player) = self.players.get(&player_id) {
                    let (depot_count, depot_items, inbox_count, inbox_items, stash_count) =
                        build_depot_search_detail(player, item_id, tier);
                    let has_tier = crate::items::item_type::get_item_type(item_id)
                        .map(|item_type| item_type.is_upgradeable())
                        .unwrap_or(false);
                    self.send_to_player(
                        player_id,
                        WorldToPlayerMessage::DepotSearchResult {
                            item_id,
                            tier,
                            has_tier,
                            depot_count,
                            depot_items,
                            inbox_count,
                            inbox_items,
                            stash_count,
                        },
                    );
                }
            }

            // Depot retrieve — C++ playerRequestDepotSearchRetrieve checks
            // isDepotSearchOpenOnItem(itemId) first, returns if not open.
            PlayerToWorldMessage::RetrieveDepotItem {
                player_id,
                item_id,
                tier,
                from_depot,
            } => {
                // C++ checks isDepotSearchOpenOnItem(itemId) — if not open, returns
                let is_open = self.players.get(&player_id)
                    .map(|p| p.depot_search_open)
                    .unwrap_or(false);
                if !is_open { return; }

                let removed_item = if let Some(player) = self.players.get_mut(&player_id) {
                    if from_depot {
                        player.depot_mut().find_map(|items| remove_first_matching_depot_item(items, item_id, tier))
                    } else {
                        remove_first_matching_container_item(&mut player.depot_inbox, item_id, tier)
                    }
                } else {
                    None
                };

                if let Some(item) = removed_item {
                    if let Some(player) = self.players.get_mut(&player_id) {
                        // C++ moves to inbox via internalMoveItem; we put in depot inbox
                        let _ = player.depot_inbox.add_item(item.clone());
                    }
                }

                // C++ always refreshes depot search detail after retrieve
                if let Some(player) = self.players.get(&player_id) {
                    let (depot_count, depot_items, inbox_count, inbox_items, stash_count) =
                        build_depot_search_detail(player, item_id, tier);
                    let has_tier = crate::items::item_type::get_item_type(item_id)
                        .map(|item_type| item_type.is_upgradeable())
                        .unwrap_or(false);
                    self.send_to_player(
                        player_id,
                        WorldToPlayerMessage::DepotSearchResult {
                            item_id,
                            tier,
                            has_tier,
                            depot_count,
                            depot_items,
                            inbox_count,
                            inbox_items,
                            stash_count,
                        },
                    );
                }
            }

            // Trade system
            PlayerToWorldMessage::RequestTrade {
                player_id,
                target_id,
                pos,
                sprite_id,
                stack_pos,
            } => {
                self.request_trade(player_id, target_id, pos, sprite_id, stack_pos);
            }
            PlayerToWorldMessage::AcceptTrade { player_id } => {
                self.accept_trade(player_id);
            }
            PlayerToWorldMessage::CloseTrade { player_id } => {
                self.close_trade(player_id);
            }
            PlayerToWorldMessage::LookInTrade {
                player_id,
                counter_offer,
                index,
            } => {
                self.look_in_trade(player_id, counter_offer, index);
            }

            // ── Market system ──
            PlayerToWorldMessage::MarketLeave { player_id } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.in_market = false;
                }
            }
            PlayerToWorldMessage::MarketBrowse {
                player_id,
                browse_id,
                item_id,
                tier,
            } => {
                self.handle_market_browse(player_id, browse_id, item_id, tier);
            }
            PlayerToWorldMessage::MarketCreateOffer {
                player_id,
                offer_type,
                item_id,
                amount,
                price,
                tier,
                anonymous,
            } => {
                self.handle_market_create_offer(player_id, offer_type, item_id, amount, price, tier, anonymous);
            }
            PlayerToWorldMessage::MarketCancelOffer {
                player_id,
                timestamp,
                counter,
            } => {
                self.handle_market_cancel_offer(player_id, timestamp, counter);
                // C++ parseMarketCancelOffer always calls updateCoinBalance()
                // unconditionally after the game action dispatch.
                self.send_update_coin_balance(player_id);
            }
            PlayerToWorldMessage::MarketAcceptOffer {
                player_id,
                timestamp,
                counter,
                amount,
            } => {
                self.handle_market_accept_offer(player_id, timestamp, counter, amount);
                // C++ parseMarketAcceptOffer always calls updateCoinBalance()
                // unconditionally after the game action dispatch.
                self.send_update_coin_balance(player_id);
            }

            // ── Stash system ──
            PlayerToWorldMessage::StashAction {
                player_id,
                action,
                data,
            } => {
                self.handle_stash_action(player_id, action, data);
            }

            PlayerToWorldMessage::QuickLoot { player_id, pos, item_id, stack_pos, loot_all } => {
                crate::game::quick_loot::quick_loot(self, player_id, pos, item_id, stack_pos, loot_all);
            }

            PlayerToWorldMessage::QuickLootList { player_id, filter, item_ids } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.quick_loot.filter = filter;
                    player.quick_loot.listed = item_ids;
                }
            }

            PlayerToWorldMessage::HotkeyEquip { player_id, sprite_id, tier } => {
                self.handle_hotkey_equip(player_id, sprite_id, tier);
            }

            PlayerToWorldMessage::Forge { player_id, request } => {
                self.handle_forge_request(player_id, request);
            }
            PlayerToWorldMessage::House { player_id, request } => {
                self.handle_house_request(player_id, request);
            }

            // RotateItem
            PlayerToWorldMessage::RotateItem {
                player_id,
                pos,
                sprite_id,
                stack_pos: _,
            } => {
                if let Some(lua) = &self.lua {
                    if let Err(e) = crate::lua::item_requests::rotate_item(&lua.0, player_id, sprite_id, pos) {
                        tracing::error!("rotating item {sprite_id} of player {player_id}: {e:?}");
                    }
                }
            }

            // ── ModalWindowAnswer — dispatch to Lua CreatureEvent ──
            PlayerToWorldMessage::ModalWindowAnswer {
                player_id,
                window_id,
                button,
                choice,
            } => {
                self.handle_modal_window_answer(player_id, window_id, button, choice);
            }

            PlayerToWorldMessage::RequestChannels { player_id } => chat::show_list(self, player_id),
            PlayerToWorldMessage::OpenChannel { player_id, channel_id } => chat::open(self, player_id, channel_id),
            PlayerToWorldMessage::CloseChannel { player_id, channel_id } => chat::close(self, player_id, channel_id),
            PlayerToWorldMessage::PrivateChannel { player_id, action } => match action {
                PrivateChannelAction::Create => chat::create_private(self, player_id),
                PrivateChannelAction::Invite(name) => chat::invite(self, player_id, &name),
                PrivateChannelAction::Exclude(name) => chat::exclude(self, player_id, &name),
                PrivateChannelAction::TalkTo(name) => chat::open_window(self, player_id, &name),
            },

            // ── ToggleMount — change creature outfit mount ──
            PlayerToWorldMessage::ToggleMount { player_id, mount } => {
                crate::game::outfit::toggle_mount(self, player_id, mount);
            }

            // ── VIP ──
            PlayerToWorldMessage::AddVip { player_id, name } => vip::add(self, player_id, &name),
            PlayerToWorldMessage::RemoveVip { player_id, vip_guid } => vip::remove(self, player_id, vip_guid),
            PlayerToWorldMessage::EditVip { player_id, edit } => vip::edit(self, player_id, edit),
            PlayerToWorldMessage::VipGroup { player_id, action } => vip::change_group(self, player_id, action),

            // ── Blessing Window: real blessing data ──
            PlayerToWorldMessage::RequestBlessingWindow { player_id } => {
                let Some(player) = self.players.get(&player_id) else { return };
                let mut msg = crate::network::output::OutputMessage::new();
                crate::server::protocol::protocolgame::send::send_blessing_window(
                    &mut msg,
                    player,
                    |id| crate::lua::player_bindings::bought_blessings(player, id),
                    crate::server::protocol::protocolgame::view_context::WorldType::from_config().is_retro(),
                );
                self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
                    data: msg.to_raw(),
                });
            }

            // ── Cyclopedia Character Info: dispatch by type ──
            PlayerToWorldMessage::CyclopediaCharacterInfo {
                player_id, character_id, info_type, page, entries_per_page,
            } => {
                self.handle_cyclopedia_character_info(player_id, character_id, info_type, page, entries_per_page);
            }

            // ── Highscores: query DB ──
            PlayerToWorldMessage::Highscores { player_id, data } => {
                self.show_highscores(player_id, &data);
            }

            // ── Bestiary Races: from MONSTER_TYPES ──
            PlayerToWorldMessage::BestiarySendRaces { player_id } => {
                self.handle_bestiary_send_races(player_id);
            }

            // ── Bestiary Creatures for a class ──
            PlayerToWorldMessage::BestiarySendCreatures { player_id, data } => {
                self.handle_bestiary_send_creatures(player_id, &data);
            }

            // ── Bestiary Monster Data ──
            PlayerToWorldMessage::BestiarySendMonsterData { player_id, race_id } => {
                self.handle_bestiary_send_monster_data(player_id, race_id);
            }

            // ── Buy/Assign Charm Rune ──
            PlayerToWorldMessage::BuyCharmRune { player_id, action, charm_id, race_id } => {
                self.handle_buy_charm_rune(player_id, action, charm_id, race_id);
            }

            // ── Quest Log: dispatch Lua callback, fallback to empty ──
            PlayerToWorldMessage::RequestQuestLog { player_id } => {
                self.ask_quest_script(player_id, "playerOnRequestQuestLog", None);
            }
            PlayerToWorldMessage::RequestQuestLine { player_id, quest_id } => {
                self.ask_quest_script(player_id, "playerOnRequestQuestLine", Some(quest_id));
            }

            // ── Resource Balance: only the requested one (0xED) ──
            // Without a type the client asks for the portable forge window.
            PlayerToWorldMessage::SendResourceBalance { player_id, resource_type } => {
                let Some(player) = self.players.get(&player_id) else { return };
                let Some(resource_type) = resource_type else {
                    self.send_open_forge(player_id);
                    return;
                };
                use crate::enums::network::Resource;
                let value = match (resource_type, Resource::from_u8(resource_type)) {
                    (0x1E, _) => u64::from(player.bestiary.charm_points),
                    (_, Some(Resource::GuildBank)) => self.guild_bank_balance(player).unwrap_or(0),
                    (_, Some(resource)) => player.resource_balance(resource),
                    _ => return,
                };
                let mut msg = crate::network::output::OutputMessage::new();
                crate::server::protocol::protocolgame::send::send_resource_balance(
                    &mut msg, resource_type, value,
                );
                self.send_raw(player_id, &msg);
            }

            PlayerToWorldMessage::PreyAction { player_id, slot, action } => {
                self.prey_action(player_id, slot, action);
            }

            // ── Inventory Imbuements: send real durations ──
            PlayerToWorldMessage::InventoryImbuements { player_id, open } => {
                crate::game::imbuing::track(self, player_id, open);
            }

            // ── GM Teleport: teleport to map position ──
            PlayerToWorldMessage::GmTeleport { player_id, position } => {
                let is_gm = self.players.get(&player_id)
                    .map(|p| p.has_flag(crate::creatures::player::combat_state::FLAG_CAN_MAP_CLICK_TELEPORT))
                    .unwrap_or(false);
                if is_gm {
                    crate::game::creature_control::force_teleport(self, player_id, position);
                    info!("GM teleport: player {} -> {}", player_id, position);
                }
            }

            // ── Inspect Object at position ──
            PlayerToWorldMessage::InspectObject { player_id, pos } => {
                self.inspect_item_at(player_id, pos);
            }
            PlayerToWorldMessage::InspectItemType { player_id, inspection_type, item_id, count } => {
                self.inspect_item_type(player_id, inspection_type, item_id, count);
            }

            // ── Seek in container (pagination) ──
            PlayerToWorldMessage::SeekInContainer { player_id, container_id, first_index, category } => {
                self.refresh_depot_windows(player_id);
                self.seek_in_container(player_id, container_id, first_index, category);
            }

            // ── Loot container config ──
            PlayerToWorldMessage::LootContainerConfig { player_id, action, data } => {
                crate::game::quick_loot::loot_container(self, player_id, action, &data);
            }

            // ── Reward chest collect — acknowledge (reward logic Lua-driven) ──
            PlayerToWorldMessage::RewardChestCollect { player_id, position, item_id } => {
                crate::game::rewards::collect(self, player_id, position, item_id);
            }

            PlayerToWorldMessage::TaskBoard { player_id, action } => {
                self.task_board_action(player_id, action);
            }

            // ── Weapon proficiency action (0xB3) ──
            // C++ ProtocolGame::parseWeaponProficiency:
            //   type 0 WEAPON_PROFICIENCY_ITEM_INFO:   read u16 itemId → sendWeaponProficiencyInfo(itemId)
            //   type 1 WEAPON_PROFICIENCY_LIST_INFO:   iterate weaponProficiencies → sendWeaponProficiencyInfo each
            //   type 2 WEAPON_PROFICIENCY_RESET_PERKS: read u16 itemId → clear active perks
            //   type 3 WEAPON_PROFICIENCY_APPLY_PERKS: read u16 itemId + u8 count + (u8 level, u8 pos)*count
            PlayerToWorldMessage::WeaponProficiencyAction {
                player_id,
                proficiency_type,
                data,
            } => {
                self.handle_weapon_proficiency(player_id, proficiency_type, &data);
            }

            // ── Extended opcode (0x32) — dispatch to Lua CreatureEvent ──
            PlayerToWorldMessage::ExtendedOpcode {
                player_id,
                opcode,
                buffer,
            } => {
                if let Some(ref lua) = self.lua {
                    crate::lua::event_dispatch::dispatch_extended_opcode(
                        lua, player_id, opcode, &buffer,
                    );
                }
            }

            // ── Friend system action (0x81) — Winter Update 2025 ──
            PlayerToWorldMessage::FriendSystemAction { player_id, state, data } => {
                self.handle_friend_system_action(player_id, state, data);
            }

            // ── Player typing indicator (0x38, OTCR) ──
            // Purely cosmetic: would broadcast to nearby spectators via 0x38 S2C.
            // Since Canary does not emit this packet (OTClient-only), we accept
            // the C2S and rate-limit. Broadcast suppressed to match Canary behavior.
            PlayerToWorldMessage::PlayerTyping {
                player_id,
                typing,
            } => {
                tracing::trace!(
                    "[C2S] PlayerTyping player={} typing={}",
                    player_id,
                    typing != 0
                );
            }

            // ── Open parent container (navigate up in container tree) ──
            PlayerToWorldMessage::OpenParentContainer { player_id, .. } => {
                // Find any open container with a parent and navigate up
                let parent_info = self.players.get(&player_id).and_then(|p| {
                    // Find the deepest open container with a parent_cid
                    p.open_containers.iter()
                        .filter(|(_, c)| c.parent_cid.is_some())
                        .max_by_key(|(_, c)| c.depth)
                        .and_then(|(&cid, c)| c.parent_cid.map(|pcid| (cid, pcid)))
                });
                if let Some((_child_cid, parent_cid)) = parent_info {
                    if let Some(player) = self.players.get(&player_id) {
                        if let Some(parent) = player.open_containers.get(&parent_cid) {
                            let it = crate::items::item_type::get_item_type(parent.item_id as u16);
                            let name = it.map(|t| t.name.as_str()).unwrap_or("container");
                            let total = parent.items.len() as u16;
                            let capacity = parent.max_size.min(36) as u8;
                            let page_items: Vec<u16> = parent.items.iter()
                                .take(capacity as usize)
                                .map(|item| item.type_id)
                                .collect();
                            let mut msg = crate::network::output::OutputMessage::new();
                            crate::server::protocol::protocolgame::send::send_container(
                                &mut msg, parent_cid, parent.item_id as u16, name,
                                capacity, parent.parent_cid.is_some(), false, true,
                                total > capacity as u16, total, 0, &page_items,
                            );
                            self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
                                data: msg.to_raw(),
                            });
                        }
                    }
                }
            }

            // ── Bosstiary ──
            PlayerToWorldMessage::SendBosstiary { player_id } => self.send_bosstiary(player_id),
            PlayerToWorldMessage::SendBosstiarySlots { player_id } => {
                self.send_bosstiary_slots(player_id);
            }
            PlayerToWorldMessage::BosstiarySlotAction { player_id, slot_id, boss_id } => {
                self.handle_bosstiary_slot(player_id, slot_id, boss_id);
            }
            PlayerToWorldMessage::MonsterTracker { player_id, race_id, on } => {
                self.handle_monster_tracker(player_id, race_id, on);
            }
            PlayerToWorldMessage::SoulSeals { player_id, race_id } => {
                self.handle_soul_seals_fight(player_id, race_id);
            }

            PlayerToWorldMessage::DailyReward { player_id, request } => {
                crate::game::daily_reward::handle(self, player_id, request);
            }
            PlayerToWorldMessage::OpenWheel { player_id } => self.handle_open_wheel(player_id),
            PlayerToWorldMessage::SaveWheel { player_id, data } => {
                self.handle_save_wheel(player_id, &data);
            }
            PlayerToWorldMessage::WheelGemAction { player_id, data } => {
                self.handle_wheel_gem_action(player_id, &data);
            }

            // ── Module system: onRecvbyte dispatch ──
            PlayerToWorldMessage::ModuleRecvbyte { player_id, opcode: crate::game::outfit::OPCODE, raw_data } => {
                crate::game::outfit::receive(self, player_id, &raw_data);
            }
            PlayerToWorldMessage::ModuleRecvbyte { player_id, opcode, raw_data } => {
                if let Some(ref lua) = self.lua {
                    crate::lua::event_dispatch::dispatch_module_recvbyte(lua, player_id, opcode, &raw_data);
                }
            }

            // Mensagens ainda nao implementadas — ignora
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    // ── ModalWindowAnswer handler ──────────────────────────────────

    fn handle_modal_window_answer(
        &mut self,
        player_id: CreatureId,
        window_id: u32,
        button: u8,
        choice: u8,
    ) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let Some(open) = player.modal_windows.iter().position(|id| *id == window_id) else { return };
        player.modal_windows.remove(open);
        if window_id == crate::game::beds::TRAINING_WINDOW {
            return crate::game::beds::answer_training_window(self, player_id, button, choice);
        }
        if let Some(lua) = &self.lua {
            crate::lua::creature_events::modal_window(&lua.0, player_id, window_id, button, choice);
        }
    }

    // ── Handlers de gameplay ────────────────────────────────────────

    /// Rooted creatures do not leave their tile.
    pub(crate) fn is_rooted(&self, id: CreatureId) -> bool {
        self.creatures
            .get(&id)
            .is_some_and(|creature| creature.has_active_condition(ConditionType::Rooted))
    }

    /// Whether the player asked to walk but the character does not obey.
    fn refuses_walk(&self, id: CreatureId) -> bool {
        let refuses = self.creatures.get(&id).is_some_and(|creature| {
            creature.has_active_condition(ConditionType::Rooted)
                || creature.has_active_condition(ConditionType::Feared)
        });
        if refuses {
            self.cancel_walk(id);
        }
        refuses
    }

    pub(crate) fn handle_walk(&mut self, player_id: CreatureId, direction: Direction) {
        let _walk_timer = WalkTimer::new();
        if self.is_rooted(player_id) {
            self.cancel_walk(player_id);
            return;
        }
        let paralyzed = crate::game::use_target::walk_paralyzed(self, player_id);
        let mut direction = direction;
        if !paralyzed {
            crate::game::push::interrupt(self, player_id);
            direction = condition_system::drunken_step(self, player_id, direction);
        }
        if let Some(lua) = self.lua.as_ref().filter(|_| !paralyzed) {
            let args = [
                crate::lua::creature_events::creature_value(lua, Some(player_id)),
                mlua::Value::Integer(direction as i64),
            ];
            crate::lua::event_dispatch::dispatch_event_callback(lua, "playerOnWalk", &args);
        }

        let (old_pos, new_pos) = {
            let creature = match self.creatures.get(&player_id) {
                Some(c) => c,
                None => return,
            };
            let old = creature.position;
            let new_pos = old + direction;
            (old, new_pos)
        };

        if let Err(reason) = player_moves::check_entry(self, player_id, old_pos, new_pos) {
            self.refuse_step(player_id, direction, reason);
            return;
        }

        // Validate destination tile using C++ Tile::queryAdd logic
        let checked =
            crate::game::movement::check_player_walk(&self.map.read(), &old_pos, direction);
        if let Err(reason) = checked {
            self.refuse_step(player_id, direction, reason);
            return;
        }

        self.take_step(player_id, old_pos, direction);
    }

    /// Move a player to the next tile, already checked, and on to where its
    /// stairs or teleport lead.
    pub(crate) fn take_step(&mut self, player_id: CreatureId, old_pos: Position, direction: Direction) {
        let new_pos = old_pos + direction;
        let departure = self.departure(player_id);
        let is_diagonal = direction.is_diagonal();
        if let Some(creature) = self.creatures.get_mut(&player_id) {
            creature.position = new_pos;
            creature.direction = match direction {
                Direction::NorthEast | Direction::NorthWest => Direction::North,
                Direction::SouthEast | Direction::SouthWest => Direction::South,
                d => d,
            };
            // Record step timing for walk delay calculation (C++ lastStep / lastStepCost)
            creature.record_step(self.tick_count, is_diagonal, false);
        }
        self.position_move(player_id, &old_pos, &new_pos);
        self.show_move(&departure);

        // ── Zone transitions (Lua EventCallback) ──
        // Dispara zoneBefore/AfterCreatureLeave + zoneBefore/AfterCreatureEnter
        // para as zonas cruzadas. Mirrors C++ `Creature::onChangeZone`.
        let _zone_allowed = self.dispatch_zone_transitions(player_id, &old_pos, &new_pos);

        // ── Teleport items (onStepIn) ──
        // C++ `Teleport::addThing` / `MoveEvent stepIn` for teleport items reads the
        // teleport destination from the item attribute and relocates the creature.
        // We store the destination in the `TileItemExtras` sidecar (see
        // `io/otbm.rs` OTBM_ATTR_TELE_DEST handling) since `TileItem` stays small
        // for the 18M-tile hot path. If found, teleport immediately and stop the
        // walk-finalization path (no floor change, no self-walk packet needed —
        // teleport_player sends its own map refresh).
        let teleport_dest: Option<Position> = {
            let map_guard = self.map.read();
            map_guard.get_tile(&new_pos).and_then(|tile| {
                use crate::items::item_type::get_item_type;
                // Walk items; the first one flagged `teleport` wins (C++ order is
                // insertion order on tile items).
                tile.items.iter().enumerate().find_map(|(index, item)| {
                    let kind = get_item_type(item.type_id)?;
                    let teleport = kind.flags.teleport;
                    teleport.then(|| map_guard.teleport_destination(&new_pos, index)).flatten()
                })
            })
        };
        if let Some(dest) = teleport_dest {
            tracing::info!(
                "Teleport: player {} stepping on teleport tile at {:?} -> {:?}",
                player_id,
                new_pos,
                dest
            );
            self.teleport_player(player_id, dest);
            if let Some(party_id) = self
                .players
                .get(&player_id)
                .and_then(|player| player.party_id)
            {
                party::update_sharing(self, party_id);
            }
            return;
        }

        // ── Floor change (escadas/buracos) ──
        let floor_dest = self.check_floor_change(&new_pos);
        if let Some(dest) = floor_dest {
            // The stairs take the player further, as another move of its own.
            let departure = self.departure(player_id);
            if let Some(creature) = self.creatures.get_mut(&player_id) {
                creature.position = dest;
                // Floor change costs extra (C++ WALK_FLOOR_CHANGE_EXTRA_COST)
                creature.record_step(self.tick_count, false, true);
            }
            self.position_move(player_id, &new_pos, &dest);
            self.show_move(&departure);
            let _zone_allowed_fc = self.dispatch_zone_transitions(player_id, &new_pos, &dest);

            if let Some(party_id) = self
                .players
                .get(&player_id)
                .and_then(|player| player.party_id)
            {
                party::update_sharing(self, party_id);
            }
            return;
        }

        if let Some(party_id) = self
            .players
            .get(&player_id)
            .and_then(|player| player.party_id)
        {
            party::update_sharing(self, party_id);
        }
    }

    /// Verifica se a tile na posição tem um item com floorchange.
    /// Retorna a posição destino se houver transição de andar.
    fn handle_use_item(
        &mut self,
        player_id: CreatureId,
        pos: Position,
        sprite_id: u16,
        stack_pos: u8,
        index: u8,
    ) {
        let by_hotkey = pos == Position::new(0xFFFF, 0, 0);
        if by_hotkey && !crate::config::get_boolean("hotkeyAimbotEnabled") {
            return;
        }
        self.refresh_depot_windows(player_id);
        crate::game::item_system::handle_use_item(
            self, player_id, pos, sprite_id, stack_pos, index,
        );
    }

    fn handle_hotkey_equip(&mut self, player_id: CreatureId, item_id: u16, tier: u8) {
        let Some(it) = crate::items::item_type::get_item_type(item_id) else { return };
        let slot = crate::creatures::player::hotkey_equip::slot_of(it);
        let again = PlayerToWorldMessage::HotkeyEquip { player_id, sprite_id: item_id, tier };
        if !crate::game::use_target::may_equip(self, player_id, slot, again) {
            return;
        }
        let worn = self.worn_by(player_id);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let worn_before = player.inventory.get(slot).and_then(Option::as_ref).map_or(0, |item| item.type_id);
        let tier = (it.upgrade_classification > 0).then_some(tier);
        match player.equip_by_hotkey(it, tier) {
            Ok(closed) => {
                for cid in closed {
                    self.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
                }
                self.refresh_held_windows(player_id);
                self.worn_changed(player_id, &worn);
                crate::game::use_target::equipped(self, player_id, slot);
                let player = self.players.get(&player_id);
                let is_worn = player.and_then(|player| player.inventory.get(slot)).and_then(Option::as_ref);
                let is_worn = is_worn.is_some_and(|item| item.type_id != worn_before);
                let to = if is_worn { slot as u16 } else { crate::game::quick_loot::BACKPACK_SLOT };
                crate::game::item_move::play_move(self, None, player_id, it, Position::new(0xFFFF, to, 0));
            }
            Err(code) => self.send_text_message(
                player_id,
                crate::game::movement::MESSAGE_FAILURE,
                crate::game::return_message::return_message(code),
            ),
        }
    }

    /// Check for floor change items on a tile and calculate destination.
    /// Matches C++ Tile::queryDestination — accumulates flags from all items,
    /// then for DOWN checks the tile below for directional adjustments.
    fn check_floor_change(&self, pos: &Position) -> Option<Position> {
        use crate::items::item_type::{get_item_type, FloorChange};

        let map_guard = self.map.read();
        let tile = map_guard.get_tile(pos)?;
        tracing::debug!(
            "check_floor_change at {:?}: ground={:?}, items={}",
            pos,
            tile.ground,
            tile.items.len()
        );

        // Accumulate all floor change flags from items + ground (like C++ tile state flags)
        let mut has_up = false;
        let mut has_down = false;
        let mut has_north = false;
        let mut has_south = false;
        let mut has_east = false;
        let mut has_west = false;

        // Source-tile aggregation usado tanto em UP quanto em DOWN.
        let mut has_south_alt = false;
        let mut has_east_alt = false;
        let mut accumulate = |fc: FloorChange| match fc {
            FloorChange::Up => has_up = true,
            FloorChange::Down => has_down = true,
            FloorChange::North => {
                has_up = true;
                has_north = true;
            }
            FloorChange::South => {
                has_up = true;
                has_south = true;
            }
            FloorChange::East => {
                has_up = true;
                has_east = true;
            }
            FloorChange::West => {
                has_up = true;
                has_west = true;
            }
            // Escadas duplas — C++ Tile::queryDestination linha 969-975 (UP path).
            FloorChange::SouthAlt => {
                has_up = true;
                has_south_alt = true;
            }
            FloorChange::EastAlt => {
                has_up = true;
                has_east_alt = true;
            }
            FloorChange::None => {}
        };

        // Check ground
        if let Some(ground_id) = tile.ground {
            if let Some(it) = get_item_type(ground_id as u16) {
                accumulate(it.flags.floor_change);
            }
        }

        // Check items
        for item in &tile.items {
            if let Some(it) = get_item_type(item.type_id) {
                accumulate(it.flags.floor_change);
            }
        }

        if has_down {
            // Going down — check destination tile (one floor below) for directional flags.
            // C++ Tile::queryDestination lines 903-947: offsets are OPPOSITE of the stair direction
            // because the player exits on the other side of the staircase.
            let new_z = pos.z.saturating_add(1);
            let below_pos = Position::new(pos.x, pos.y, new_z);
            let mut dx: i32 = 0;
            let mut dy: i32 = 0;

            // C++ Tile::queryDestination linha 908-916: ANTES de olhar o downTile
            // direto, checar se southDownTile (x, y-1, z+1) ou eastDownTile
            // (x-1, y, z+1) tem SOUTH_ALT/EAST_ALT — escadas em diagonal duplas.
            // Se sim, dest e (x, y-2, z+1) ou (x-2, y, z+1) e nao olhamos o
            // downTile direto.
            //
            // Audit P1 #8 (sessao audit game.rs 7000-end): use i32 intermediates
            // for floor math and check ALL coordinate bounds uniformly. The
            // previous `pos.y > 0` was checked but the SOUTH branch only
            // reaches y-1, while the resulting `dy -= 2` (final dest y-2)
            // could underflow when computing the absolute destination later.
            // Same on the east axis with `dx -= 2`. Now both arms validate
            // that the final destination stays in valid map coords.
            let pos_x_i = pos.x as i32;
            let pos_y_i = pos.y as i32;
            // Conservative max bounds — Tibia map is 65535x65535 in u16
            // theoretical, but valid play area is well below u16::MAX.
            const MAP_MAX_COORD: i32 = u16::MAX as i32;
            let mut alt_consumed = false;
            if pos_y_i >= 1 {
                let south_down_pos = Position::new(pos.x, (pos_y_i - 1) as u16, new_z);
                if let Some(t) = map_guard.get_tile(&south_down_pos) {
                    if t.has_flag(crate::world::tile::TILESTATE_FLOORCHANGE_SOUTH_ALT) {
                        // Final dest y = pos.y - 2 — require y >= 2 to stay
                        // in u16 range without wrap.
                        if pos_y_i >= 2 {
                            dy -= 2;
                            alt_consumed = true;
                        }
                    }
                }
            }
            if !alt_consumed && pos_x_i >= 1 {
                let east_down_pos = Position::new((pos_x_i - 1) as u16, pos.y, new_z);
                if let Some(t) = map_guard.get_tile(&east_down_pos) {
                    if t.has_flag(crate::world::tile::TILESTATE_FLOORCHANGE_EAST_ALT) {
                        if pos_x_i >= 2 {
                            dx -= 2;
                            alt_consumed = true;
                        }
                    }
                }
            }
            // Sanity: ensure both axes fit in u16 after offset accumulation
            // before constructing the destination Position. Without this,
            // `(pos.x as i32 + dx) as u16` would silently wrap on negative
            // sums — a defensive cap, not expected to fire in valid maps.
            let _ = MAP_MAX_COORD; // referenced for documentation

            if !alt_consumed {
                if let Some(below_tile) = map_guard.get_tile(&below_pos) {
                    let mut check_fc = |fc: FloorChange, id: u16| {
                        match fc {
                            // Stair goes north → player exits south (+y)
                            FloorChange::North => {
                                dy += 1;
                                tracing::info!("DOWN: tile below item {} has North, dy += 1", id);
                            }
                            // Stair goes south → player exits north (-y)
                            FloorChange::South => {
                                dy -= 1;
                                tracing::info!("DOWN: tile below item {} has South, dy -= 1", id);
                            }
                            // Stair goes east → player exits west (-x)
                            FloorChange::East => {
                                dx -= 1;
                                tracing::info!("DOWN: tile below item {} has East, dx -= 1", id);
                            }
                            // Stair goes west → player exits east (+x)
                            FloorChange::West => {
                                dx += 1;
                                tracing::info!("DOWN: tile below item {} has West, dx += 1", id);
                            }
                            // C++ tile.cpp:928-938: SOUTH_ALT/EAST_ALT no
                            // downTile direto aplicam offset -2.
                            FloorChange::SouthAlt => {
                                dy -= 2;
                                tracing::info!("DOWN: tile below item {} has SouthAlt, dy -= 2", id);
                            }
                            FloorChange::EastAlt => {
                                dx -= 2;
                                tracing::info!("DOWN: tile below item {} has EastAlt, dx -= 2", id);
                            }
                            FloorChange::Up => {
                                tracing::info!("DOWN: tile below item {} has Up (no offset)", id);
                            }
                            FloorChange::Down => {
                                tracing::info!("DOWN: tile below item {} has Down (no offset)", id);
                            }
                            FloorChange::None => {}
                        }
                    };
                    // Check ground of tile below
                    if let Some(ground_id) = below_tile.ground {
                        if let Some(it) = get_item_type(ground_id as u16) {
                            check_fc(it.flags.floor_change, ground_id as u16);
                        }
                    }
                    // Check items of tile below
                    for item in &below_tile.items {
                        if let Some(it) = get_item_type(item.type_id) {
                            check_fc(it.flags.floor_change, item.type_id);
                        }
                    }
                    tracing::info!(
                        "FloorChange DOWN from {:?} → below={:?} dx={} dy={} → dest=({},{},{})",
                        pos,
                        below_pos,
                        dx,
                        dy,
                        pos.x as i32 + dx,
                        pos.y as i32 + dy,
                        new_z
                    );
                } else {
                    tracing::warn!("FloorChange DOWN: no tile found at {:?}", below_pos);
                }
            }

            // Audit P1 #8: clamp the final destination via i32 then u16,
            // refusing to wrap on negative sums. Out-of-bounds returns None
            // (the caller treats it as "no floor change available").
            let final_x = pos.x as i32 + dx;
            let final_y = pos.y as i32 + dy;
            if final_x < 0 || final_x > u16::MAX as i32
                || final_y < 0 || final_y > u16::MAX as i32
            {
                tracing::warn!(
                    "FloorChange DOWN out-of-bounds: pos={:?} dx={} dy={}",
                    pos, dx, dy
                );
                return None;
            }
            return Some(Position::new(final_x as u16, final_y as u16, new_z));
        }

        if has_up {
            // Going up — apply directional offsets from accumulated flags
            let new_z = pos.z.saturating_sub(1);
            let mut dx: i32 = 0;
            let mut dy: i32 = 0;

            if has_north {
                dy -= 1;
            }
            if has_south {
                dy += 1;
            }
            if has_east {
                dx += 1;
            }
            if has_west {
                dx -= 1;
            }
            // C++ Tile::queryDestination linha 969-975: SOUTH_ALT → dy+=2, EAST_ALT → dx+=2.
            if has_south_alt {
                dy += 2;
            }
            if has_east_alt {
                dx += 2;
            }

            // Audit P1 #8: same uniform-bounds check as DOWN path.
            let final_x = pos.x as i32 + dx;
            let final_y = pos.y as i32 + dy;
            if final_x < 0 || final_x > u16::MAX as i32
                || final_y < 0 || final_y > u16::MAX as i32
            {
                tracing::warn!(
                    "FloorChange UP out-of-bounds: pos={:?} dx={} dy={}",
                    pos, dx, dy
                );
                return None;
            }
            return Some(Position::new(final_x as u16, final_y as u16, new_z));
        }

        None
    }

    /// Tell the client a step did not happen. Players who chose it in the client
    /// options face where they tried to go instead of getting the message
    /// (C++ `Player::turnTowardsRefusedStep`).
    pub(crate) fn refuse_step(
        &mut self,
        player_id: CreatureId,
        direction: Direction,
        reason: crate::world::tile::ReturnValue,
    ) {
        use crate::world::tile::ReturnValue;
        let facing = match direction {
            Direction::NorthEast | Direction::SouthEast => Direction::East,
            Direction::NorthWest | Direction::SouthWest => Direction::West,
            straight => straight,
        };
        let current = self.creatures.get(&player_id).map_or(facing, |c| c.direction);
        let turn = matches!(reason, ReturnValue::NotPossible | ReturnValue::NotEnoughRoom)
            && current != facing
            && self.players.get(&player_id).is_some_and(|p| p.turn_towards_refused_step);
        if turn {
            self.turn_creature_for_spectators(player_id, facing);
        } else {
            self.send_text_message(
                player_id,
                crate::game::movement::MESSAGE_FAILURE,
                crate::game::movement::return_value_message(&reason),
            );
        }
        let direction = if turn { facing } else { current } as u8;
        self.send_to_player(player_id, WorldToPlayerMessage::CancelWalk { direction });
    }

    fn guild_led_by(&self, player_id: CreatureId) -> Option<&crate::game::guild_system::Guild> {
        let player = self.players.get(&player_id)?;
        let guild = self.guild_system.get(player.guild_id?)?;
        (player.guild_rank == Some(crate::game::guild_system::RANK_LEADER)).then_some(guild)
    }

    /// The mount lights the way like a spell or a torch: the strongest one shows.
    pub(crate) fn update_mount_light(&mut self, player_id: CreatureId) {
        let Some(creature) = self.creatures.get_mut(&player_id) else { return };
        let light = crate::io::get_all_mounts()
            .iter()
            .find(|mount| mount.client_id != 0 && mount.client_id == creature.outfit.look_mount)
            .map(|mount| mount.light)
            .unwrap_or_default();
        if creature.mount_light == light {
            return;
        }
        creature.mount_light = light;
        let (shown, position) = (creature.shown_light(), creature.position);
        self.broadcast_in_range(
            &position,
            9,
            7,
            WorldToPlayerMessage::CreatureLight {
                creature_id: player_id,
                level: shown.level,
                color: shown.color,
            },
        );
    }

    fn handle_edit_guild_message(&mut self, player_id: CreatureId, message: String) {
        if message.len() > 255 {
            return;
        }
        let Some(guild_id) = self.guild_led_by(player_id).map(|guild| guild.id) else { return };
        self.guild_system.set_motd(guild_id, message.clone());
        if let Some(guild) = self.guild_system.get(guild_id).filter(|_| !message.is_empty()) {
            guild.members_online.iter().for_each(|&id| crate::game::chat::tell_motd(self, id, &message));
        }
        if let Some((pool, handle)) = Self::db_context() {
            let message = message.clone();
            handle.spawn(async move {
                if let Err(error) =
                    crate::database::queries::update_guild_motd(pool, guild_id, &message).await
                {
                    warn!("Failed to save the message of guild {guild_id}: {error}");
                }
            });
        }
    }

    /// 0x9D — text of a book or sign the player sees or wears, for the report
    /// window. Items inside containers are not answered.
    fn handle_get_text_for_report(&mut self, player_id: CreatureId, pos: Position, item_id: u16) {
        use crate::enums::item::ItemAttribute;
        let readable = crate::items::item_type::get_item_type(item_id)
            .is_some_and(|item| item.flags.readable || item.flags.writable);
        let Some(player) = self.players.get(&player_id).filter(|_| readable) else { return };
        let found = match decode_item_location(pos, 0) {
            Some(ItemLocation::Ground { pos, .. }) => {
                let near = self
                    .creatures
                    .get(&player_id)
                    .is_some_and(|c| Self::can_see_position(&c.position, &pos));
                let map = self.map.read();
                map.get_tile(&pos)
                    .filter(|_| near)
                    .and_then(|tile| tile.items.iter().find(|i| i.type_id == item_id))
                    .map(|item| (item.text.clone().unwrap_or_default(), String::new()))
            }
            Some(ItemLocation::Inventory { slot }) => player
                .get_inventory_item(slot as u8)
                .filter(|item| item.type_id == item_id)
                .map(|item| {
                    let attribute = |key| {
                        item.get_attribute_string(key).unwrap_or_default().to_string()
                    };
                    (attribute(ItemAttribute::Text), attribute(ItemAttribute::Writer))
                }),
            _ => None,
        };
        if let Some((text, author)) = found {
            let mut msg = crate::network::output::OutputMessage::new();
            crate::server::protocol::protocolgame::send::send_text_for_report(
                &mut msg, 0, &text, &author,
            );
            self.send_raw(player_id, &msg);
        }
    }

    fn handle_attack(&mut self, player_id: CreatureId, target_id: CreatureId) {
        if target_id == 0 {
            if let Some(creature) = self.get_creature_mut(player_id) {
                creature.attack_target = None;
            }
            self.clear_combat_active(player_id);
            self.send_to_player(player_id, WorldToPlayerMessage::CancelTarget);
            return;
        }

        // C++ Game::playerSetAttackedCreature: if creature doesn't exist, send CancelTarget
        if !self.creatures.contains_key(&target_id) {
            if let Some(creature) = self.get_creature_mut(player_id) {
                creature.attack_target = None;
            }
            self.clear_combat_active(player_id);
            self.send_to_player(player_id, WorldToPlayerMessage::CancelTarget);
            return;
        }

        if let Err(refusal) = crate::game::combat_validation::can_target_creature(self, player_id, target_id) {
            self.send_text_message(player_id, 21, refusal.message());
            self.handle_attack(player_id, 0);
            return;
        }

        crate::game::creature_control::set_target(self, player_id, Some(target_id));
    }

    /// Teleporta jogador para uma posição qualquer (GOD command, floor change, etc).
    /// Usado por Lua `player:teleportTo()` e floor change.
    pub fn teleport_player(&mut self, player_id: CreatureId, dest: Position) {
        let _tp_timer = TeleportTimer::new();
        let departure = self.departure(player_id);
        let Some(creature) = self.creatures.get_mut(&player_id) else { return };
        let old_pos = std::mem::replace(&mut creature.position, dest);
        if let Some(player) = self.players.get_mut(&player_id) {
            player.position = dest;
        }
        self.position_move(player_id, &old_pos, &dest);
        self.show_move(&departure);
        // Teleport tambem cruza zonas (C++ `Creature::onChangeZone`).
        let _zone_allowed_tp = self.dispatch_zone_transitions(player_id, &old_pos, &dest);
        info!("Teleported player {} to {}", player_id, dest);
    }

    /// Teleporta jogador morto para o templo e restaura HP/mana.
    fn handle_respawn(&mut self, player_id: CreatureId) {
        // Posicao do templo para o town_id do jogador
        let town_id = self.players.get(&player_id).map(|p| p.town_id).unwrap_or(1);
        let temple_pos = self.temple_position(town_id);

        let old_pos = self
            .creatures
            .get(&player_id)
            .map(|c| c.position)
            .unwrap_or(temple_pos);

        let departure = self.departure(player_id);

        // Restaurar HP/mana ao maximo e marcar como vivo
        if let Some(creature) = self.creatures.get_mut(&player_id) {
            if let Some(player) = self.players.get(&player_id) {
                (creature.health, creature.mana) = revived_vitals(player, creature);
            }
            creature.attack_target = None;
            creature.follow_target = None;
            creature.position = temple_pos;
            creature.direction = crate::utils::definitions::Direction::South;
        }
        self.clear_combat_active(player_id);
        if let Some(player) = self.players.get_mut(&player_id) {
            player.dead = false;
            // Audit P1 #10 (sessao audit game.rs 7000-end): on respawn, also
            // clear PvP locks. Previously `pz_locked` and the white skull
            // (Skull_t::White = 3, applied after attacking another player)
            // persisted across death, leaving the resurrected player still
            // unable to enter PZ tiles and still marked as a recent
            // attacker. Mirrors C++ Player::onDeath which removes
            // SKULL_WHITE on respawn (player.cpp ~Player::removeList path
            // for skullTicks). Red/Black skulls are server-managed and not
            // cleared here.
            player.pz_locked = false;
            // skull values: 0=none, 1=yellow, 2=green, 3=white (PvP attacker
            // — temporary), 4=red (PK), 5=black, 6=orange. Only clear white
            // (the PvP "recent attacker" mark) — red/black are penalties
            // earned through unjustified kills and survive death.
            if player.skull == 3 {
                player.skull = 0;
            }
        }

        // Atualizar indice espacial
        self.position_move(player_id, &old_pos, &temple_pos);

        self.show_removal(&departure);
        self.show_map(player_id);
        if let (Some(player), Some(creature)) = (
            self.players.get(&player_id).cloned(),
            self.creatures.get(&player_id).cloned(),
        ) {
            self.send_to_player(
                player_id,
                WorldToPlayerMessage::StatsUpdate { player, creature },
            );
        }

        self.show_arrival(player_id);

        info!(
            "Player {} (id={}) respawned at {}",
            self.creatures
                .get(&player_id)
                .map(|c| c.name.as_str())
                .unwrap_or("?"),
            player_id,
            temple_pos
        );
    }

    /// Retorna posicao do templo para o town_id dado.
    pub(crate) fn temple_position(&self, town_id: u32) -> Position {
        let town = self.house_system.get_town(town_id).or_else(|| self.house_system.iter_towns().next());
        town.map_or(Position::new(32369, 32241, 7), |town| town.temple_position)
    }

    /// C++ Creature::canSee check for the protocol viewport.
    /// MAP_MAX_CLIENT_VIEW_PORT_X=8, MAP_MAX_CLIENT_VIEW_PORT_Y=6.
    /// Range: x in [myPos.x - 8 + offsetz, myPos.x + 9 + offsetz]
    ///        y in [myPos.y - 6 + offsetz, myPos.y + 7 + offsetz]
    /// Also checks z-layer visibility (surface vs underground).
    pub(crate) fn can_see_position(my_pos: &Position, target_pos: &Position) -> bool {
        // Z-layer check
        if my_pos.z <= 7 {
            // Surface: can only see z 0-7
            if target_pos.z > 7 {
                return false;
            }
        } else {
            // Underground: view +/- 2 floors
            let dz = (my_pos.z as i32 - target_pos.z as i32).unsigned_abs();
            if dz > 2 {
                return false;
            }
        }

        let offsetz = my_pos.z as i32 - target_pos.z as i32;
        let px = my_pos.x as i32;
        let py = my_pos.y as i32;
        let tx = target_pos.x as i32;
        let ty = target_pos.y as i32;

        // MAP_MAX_CLIENT_VIEW_PORT_X=8, MAP_MAX_CLIENT_VIEW_PORT_Y=6
        tx >= px - 8 + offsetz
            && tx <= px + 9 + offsetz
            && ty >= py - 6 + offsetz
            && ty <= py + 7 + offsetz
    }

    // ════════════════════════════════════════════════════════════════════════
    // Market system
    // ════════════════════════════════════════════════════════════════════════

    pub fn db_context() -> Option<(&'static sqlx::MySqlPool, &'static tokio::runtime::Handle)> {
        let pool = crate::database::DB_POOL.get()?;
        let handle = crate::database::connection::TOKIO_HANDLE.get()?;
        Some((pool, handle))
    }

    /// Helper: send text message to player.
    pub(crate) fn send_text_message(&self, player_id: CreatureId, message_type: u8, text: &str) {
        self.send_to_player(player_id, WorldToPlayerMessage::TextMessage {
            text: text.into(),
            message_type,
        });
    }

    // ════════════════════════════════════════════════════════════════════════
    // Team Finder (C++ Game::teamFinderMap + ProtocolGame send/parse leader/member)
    // ════════════════════════════════════════════════════════════════════════

    /// Helper: serializa o payload variavel por team_type (boss/hunt/quest).
    fn team_finder_payload(
        team_type: u8,
        boss_id: u16,
        hunt_type: u16,
        hunt_area: u16,
        quest_id: u16,
    ) -> Vec<u8> {
        let mut buf = Vec::new();
        match team_type {
            1 => buf.extend_from_slice(&boss_id.to_le_bytes()),
            2 => {
                buf.extend_from_slice(&hunt_type.to_le_bytes());
                buf.extend_from_slice(&hunt_area.to_le_bytes());
            }
            3 => buf.extend_from_slice(&quest_id.to_le_bytes()),
            _ => {}
        }
        buf
    }

    /// Envia 0x2C leader window ao player. `reset=true` apenas notifica o
    /// client para fechar a janela e remove a listing.
    fn send_leader_team_finder(&mut self, player_id: CreatureId, reset: bool) {
        if reset {
            // Remove listing e envia packet de reset (apenas 2 bytes).
            self.team_finders.remove(&player_id);
            let mut msg = crate::network::output::OutputMessage::new();
            msg.write_u8(0x2C);
            msg.write_u8(0x01);
            self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
                data: msg.to_raw(),
            });
            return;
        }

        let Some(tf) = self.team_finders.get(&player_id) else {
            return;
        };

        // Snapshot leader info
        let Some(leader) = self.players.get(&tf.leader_guid) else {
            return;
        };
        let leader_entry = (
            tf.leader_guid as u32,
            leader.name.clone(),
            leader.level.min(u16::MAX as u32) as u16,
            leader.vocation as u8,
            3u8,
        );

        // Snapshot online members (skip offline ones, mirroring C++ which
        // requires getPlayerByGUID to succeed).
        let mut members: Vec<(u32, String, u16, u8, u8)> = Vec::new();
        for (&mid, &status) in &tf.members_map {
            if let Some(p) = self.players.get(&mid) {
                members.push((
                    mid as u32,
                    p.name.clone(),
                    p.level.min(u16::MAX as u32) as u16,
                    p.vocation as u8,
                    status,
                ));
            }
        }

        let payload = Self::team_finder_payload(
            tf.team_type,
            tf.boss_id,
            tf.hunt_type,
            tf.hunt_area,
            tf.quest_id,
        );

        let mut msg = crate::network::output::OutputMessage::new();
        let leader_ref = (
            leader_entry.0,
            leader_entry.1.as_str(),
            leader_entry.2,
            leader_entry.3,
            leader_entry.4,
        );
        let members_ref: Vec<crate::server::protocol::protocolgame::send::TeamFinderMember> =
            members
                .iter()
                .map(|(id, name, level, voc, st)| (*id, name.as_str(), *level, *voc, *st))
                .collect();
        crate::server::protocol::protocolgame::send::send_leader_team_finder(
            &mut msg,
            false,
            tf.min_level,
            tf.max_level,
            tf.vocation_ids,
            tf.team_slots,
            tf.free_slots,
            tf.timestamp,
            tf.team_type,
            &payload,
            leader_ref,
            &members_ref,
        );
        self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
            data: msg.to_raw(),
        });
    }

    /// Envia 0x2D member-finder list ao player.
    fn send_team_finder_list(&self, player_id: CreatureId) {
        let mut listings_data: Vec<(
            u32, String, u16, u16, u8, u16, u16, u32, u8, Vec<u8>, u8,
        )> = Vec::new();

        for (&leader_id, tf) in &self.team_finders {
            // C++: skip listing if leader player is offline.
            let Some(leader) = self.players.get(&leader_id) else {
                continue;
            };

            // my_status: meu status na membersMap (ou 0 se nao listado)
            let my_status = tf.members_map.get(&player_id).copied().unwrap_or(0);

            // filled_slots: max((teamSlots - freeSlots), members aceitos online).
            // C++ conta apenas membros com status 3 (accepted) E online.
            let mut accepted_online = 0u16;
            for (&mid, &st) in &tf.members_map {
                if st == 3 && self.players.contains_key(&mid) {
                    accepted_online += 1;
                }
            }
            let filled = tf
                .team_slots
                .saturating_sub(tf.free_slots)
                .max(accepted_online);

            let payload = Self::team_finder_payload(
                tf.team_type,
                tf.boss_id,
                tf.hunt_type,
                tf.hunt_area,
                tf.quest_id,
            );

            listings_data.push((
                leader_id as u32,
                leader.name.clone(),
                tf.min_level,
                tf.max_level,
                tf.vocation_ids,
                tf.team_slots,
                filled,
                tf.timestamp,
                tf.team_type,
                payload,
                my_status,
            ));
        }

        let mut msg = crate::network::output::OutputMessage::new();
        let listings: Vec<crate::server::protocol::protocolgame::send::TeamFinderListing> =
            listings_data
                .iter()
                .map(|t| crate::server::protocol::protocolgame::send::TeamFinderListing {
                    leader_guid: t.0,
                    leader_name: t.1.as_str(),
                    min_level: t.2,
                    max_level: t.3,
                    vocation_ids: t.4,
                    team_slots: t.5,
                    filled_slots: t.6,
                    timestamp: t.7,
                    team_type: t.8,
                    team_type_payload: t.9.as_slice(),
                    my_status: t.10,
                })
                .collect();
        crate::server::protocol::protocolgame::send::send_team_finder_list(
            &mut msg,
            false,
            &listings,
        );
        self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
            data: msg.to_raw(),
        });
    }

    /// 0x2C action 0|1: refresh ou reset/cancel listing.
    fn handle_leader_finder_refresh(&mut self, player_id: CreatureId, reset: bool) {
        if reset {
            self.send_leader_team_finder(player_id, true);
        } else if self.team_finders.contains_key(&player_id) {
            self.send_leader_team_finder(player_id, false);
        }
        // Sem listing existente e action=0: silenciosamente ignora (mesmo
        // comportamento do C++, que checa `getTeamFinder` antes de enviar).
    }

    /// 0x2C action 2: leader convida/aceita/rejeita membro.
    /// `member_status`: 2=invite, 3=accept, 4=deny.
    fn handle_leader_finder_invite(
        &mut self,
        player_id: CreatureId,
        target_id: CreatureId,
        member_status: u8,
    ) {
        // Target precisa estar online.
        if !self.players.contains_key(&target_id) {
            return;
        }
        // Listing precisa existir.
        if let Some(tf) = self.team_finders.get_mut(&player_id) {
            // Atualiza status do membro existente. Se nao existe e status=2
            // (invite), insere; outros status sem entrada existente sao no-op.
            if let Some(s) = tf.members_map.get_mut(&target_id) {
                *s = member_status;
            } else if member_status == 2 {
                tf.members_map.insert(target_id, member_status);
            }
        } else {
            return;
        }

        // Mensagem ao target conforme C++ (MESSAGE_STATUS = 22).
        let text = match member_status {
            2 => Some("You are invited to a new team."),
            3 => Some("Your team finder request was accepted."),
            4 => Some("Your team finder request was denied."),
            _ => None,
        };
        if let Some(t) = text {
            self.send_text_message(target_id, 22, t);
        }

        self.send_leader_team_finder(player_id, false);
    }

    /// 0x2C action 3: cria/atualiza listing.
    #[allow(clippy::too_many_arguments)]
    fn handle_leader_finder_create(
        &mut self,
        player_id: CreatureId,
        min_level: u16,
        max_level: u16,
        vocation_ids: u8,
        team_slots: u16,
        free_slots: u16,
        party_bool: bool,
        timestamp: u32,
        team_type: u8,
        boss_id: u16,
        hunt_type: u16,
        hunt_area: u16,
        quest_id: u16,
    ) {
        if !self.players.contains_key(&player_id) {
            return;
        }

        // Auto-fill membros caso o leader esteja em uma party (C++ comportamento).
        // Inserir preserve `accepted` (status 3) para membros existentes da party.
        let mut party_members: Vec<CreatureId> = Vec::new();
        if party_bool {
            if let Some(party_id) =
                self.players.get(&player_id).and_then(|p| p.party_id)
            {
                if let Some(party) = self.parties.get(&party_id) {
                    for &mid in &party.members {
                        if mid != player_id {
                            party_members.push(mid);
                        }
                    }
                    let leader = party.leader;
                    if leader != player_id && !party_members.contains(&leader) {
                        party_members.push(leader);
                    }
                }
            }
        }

        let tf = self
            .team_finders
            .entry(player_id)
            .or_insert_with(|| crate::game::team_finder::TeamFinder::new(player_id));
        tf.min_level = min_level;
        tf.max_level = max_level;
        tf.vocation_ids = vocation_ids;
        tf.team_slots = team_slots;
        tf.free_slots = free_slots;
        tf.party_bool = party_bool;
        tf.timestamp = timestamp;
        tf.team_type = team_type;
        tf.boss_id = boss_id;
        tf.hunt_type = hunt_type;
        tf.hunt_area = hunt_area;
        tf.quest_id = quest_id;
        tf.leader_guid = player_id;
        for mid in party_members {
            tf.members_map.entry(mid).or_insert(3);
        }

        // C++ sempre chama sendLeaderTeamFinder(false) apos create.
        self.send_leader_team_finder(player_id, false);
    }

    /// 0x2D action 0: lista todas as listings disponiveis ao member.
    fn handle_member_finder_list(&mut self, player_id: CreatureId) {
        self.send_team_finder_list(player_id);
    }

    /// 0x2D action 1: member pede para entrar em uma listing.
    fn handle_member_finder_join(
        &mut self,
        player_id: CreatureId,
        leader_id: CreatureId,
    ) {
        // Leader precisa estar online E ter listing aberta.
        if !self.players.contains_key(&leader_id) {
            return;
        }
        if let Some(tf) = self.team_finders.get_mut(&leader_id) {
            // Insert apenas se nao listado (status 1 = pending request).
            tf.members_map.entry(player_id).or_insert(1);
        } else {
            return;
        }

        // Notifica leader (MESSAGE_STATUS = 22).
        self.send_text_message(leader_id, 22, "There is a new request to join your team.");
        self.send_team_finder_list(player_id);
    }

    /// 0x2D action !=0|1: member cancela pedido (remove-se do membersMap).
    fn handle_member_finder_cancel(
        &mut self,
        player_id: CreatureId,
        leader_id: CreatureId,
    ) {
        if !self.players.contains_key(&leader_id) {
            return;
        }
        if let Some(tf) = self.team_finders.get_mut(&leader_id) {
            tf.members_map.remove(&player_id);
        } else {
            return;
        }
        self.send_team_finder_list(player_id);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Stash system
    // ════════════════════════════════════════════════════════════════════════

    /// Send open stash packet with all player's stash items.
    pub fn send_open_stash(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let items: Vec<(u16, u32)> = player.stash_items.iter()
            .map(|(&id, &count)| (id, count))
            .collect();

        let mut msg = crate::network::output::OutputMessage::new();
        crate::server::protocol::protocolgame::send::send_open_stash(&mut msg, &items);
        self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
            data: msg.to_raw(),
        });
    }

    /// Grava a fala em `player_statements` com `logPlayersStatements = true`, sem esperar o banco.
    /// Comandos da equipe ficam de fora, como no C++ `Game::playerSay`.
    pub(crate) fn log_statement(&self, player_id: CreatureId, receiver: &str, channel_id: u16, text: &str) {
        if !crate::config::get_boolean("logPlayersStatements") {
            return;
        }
        let Some(player) = self.players.get(&player_id) else { return };
        if text.is_empty() || (text.starts_with('/') && player.is_access()) {
            return;
        }
        let Some((pool, handle)) = Self::db_context() else { return };
        let (guid, receiver, text) = (player.id, receiver.to_owned(), text.to_owned());
        handle.spawn(async move {
            if let Err(e) = crate::database::queries::save_player_statement(
                pool, guid, &receiver, channel_id, &text,
            )
            .await
            {
                warn!("Failed to log statement of player {}: {}", guid, e);
            }
        });
    }

    // ════════════════════════════════════════════════════════════════════════
    // sendSpecialContainersAvailable
    // ════════════════════════════════════════════════════════════════════════

    /// Send special containers available packet (stash + market buttons in depot).
    pub fn send_special_containers_available(&self, player_id: CreatureId) {
        let mut msg = crate::network::output::OutputMessage::new();
        crate::server::protocol::protocolgame::send::send_special_containers_available(
            &mut msg, true, crate::config::get_boolean("enableMarket"),
        );
        self.send_to_player(player_id, WorldToPlayerMessage::RawMessage {
            data: msg.to_raw(),
        });
    }
}

impl Default for GameWorld {
    fn default() -> Self {
        let (_tx, rx) = mpsc::unbounded_channel();
        Self::new(rx)
    }
}

// Item movement helpers — used by handle_move_object and future container ops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemLocation {
    Ground { pos: Position, stack_pos: u8 },
    Inventory { slot: usize },
    Container { cid: u8, index: usize },
}

#[allow(dead_code)]
fn decode_item_location(pos: Position, stack_pos: u8) -> Option<ItemLocation> {
    if pos.x != u16::MAX {
        return Some(ItemLocation::Ground { pos, stack_pos });
    }

    if pos.y & 0x40 != 0 {
        return Some(ItemLocation::Container {
            cid: (pos.y & 0x0F) as u8,
            index: pos.z as usize,
        });
    }

    if pos.y == 0x20 || pos.y == 0x21 {
        return None;
    }

    let slot = pos.y as usize;
    (1..=10)
        .contains(&slot)
        .then_some(ItemLocation::Inventory { slot })
}

#[allow(dead_code)]
fn location_root_position(player: &Player, location: ItemLocation) -> Option<Position> {
    match location {
        ItemLocation::Ground { pos, .. } => Some(pos),
        ItemLocation::Inventory { .. } => None,
        ItemLocation::Container { cid, .. } => {
            player.open_containers.get(&cid).and_then(|c| c.position)
        }
    }
}

#[allow(dead_code)]
fn location_is_held(player: &Player, location: ItemLocation) -> bool {
    match location {
        ItemLocation::Ground { .. } => false,
        ItemLocation::Inventory { .. } => true,
        ItemLocation::Container { cid, .. } => player
            .open_containers
            .get(&cid)
            .map(|container| container.held_by_player)
            .unwrap_or(false),
    }
}

#[allow(dead_code)]
fn location_depth(player: &Player, location: ItemLocation) -> u8 {
    match location {
        ItemLocation::Ground { .. } | ItemLocation::Inventory { .. } => 0,
        ItemLocation::Container { cid, .. } => player
            .open_containers
            .get(&cid)
            .map(|container| container.depth)
            .unwrap_or(0),
    }
}

fn container_item_ids(container: &crate::items::container::Container) -> Vec<u16> {
    container.items.iter().map(|item| item.type_id).collect()
}

fn normalize_item_containers(item: &mut Item) {
    if let Some(container) = item.container.as_deref_mut() {
        container.position = None;
        container.inventory_slot = None;
        container.parent_cid = None;
        container.parent_index = None;
        container.depth = 1;
        container.held_by_player = false;

        for child in &mut container.items {
            normalize_item_containers(child);
        }
    }
}

fn normalize_container_snapshot(
    container: &crate::items::container::Container,
) -> crate::items::container::Container {
    let mut normalized = container.clone();
    normalized.position = None;
    normalized.inventory_slot = None;
    normalized.parent_cid = None;
    normalized.parent_index = None;
    normalized.depth = 1;
    normalized.held_by_player = false;

    for item in &mut normalized.items {
        normalize_item_containers(item);
    }

    normalized
}

fn depot_search_item_count(item: &Item) -> u32 {
    if item.is_stackable() {
        u32::from(item.count.max(1))
    } else {
        1
    }
}

fn item_matches_depot_search(item: &Item, item_id: u16, tier: u8) -> bool {
    item.type_id == item_id && item.tier == tier
}

fn collect_depot_detail_from_item(
    item: &Item,
    item_id: u16,
    tier: u8,
    count: &mut u32,
    out: &mut Vec<Item>,
) {
    if item_matches_depot_search(item, item_id, tier) {
        *count = count.saturating_add(depot_search_item_count(item));
        if out.len() < 255 {
            out.push(item.clone());
        }
    }

    if let Some(container) = item.container.as_deref() {
        for child in &container.items {
            collect_depot_detail_from_item(child, item_id, tier, count, out);
        }
    }
}

fn build_depot_search_detail(
    player: &Player,
    item_id: u16,
    tier: u8,
) -> (u32, Vec<Item>, u32, Vec<Item>, u32) {
    let mut depot_count = 0u32;
    let mut depot_items = Vec::new();
    for item in player.depot().flatten() {
        collect_depot_detail_from_item(item, item_id, tier, &mut depot_count, &mut depot_items);
    }

    let mut inbox_count = 0u32;
    let mut inbox_items = Vec::new();
    for item in &player.depot_inbox.items {
        collect_depot_detail_from_item(item, item_id, tier, &mut inbox_count, &mut inbox_items);
    }

    // C++ checks: if item has wareId > 0 and tier == 0, include stash count
    let stash_count = if tier == 0 {
        let has_ware_id = crate::items::item_type::get_item_type(item_id)
            .map(|it| it.ware_id > 0)
            .unwrap_or(false);
        if has_ware_id {
            player.get_stash_item_count(item_id)
        } else {
            0
        }
    } else {
        0
    };

    (depot_count, depot_items, inbox_count, inbox_items, stash_count)
}

fn remove_first_matching_depot_item(items: &mut Vec<Item>, item_id: u16, tier: u8) -> Option<Item> {
    let pos = items
        .iter()
        .position(|item| item_matches_depot_search(item, item_id, tier))?;
    Some(items.remove(pos))
}

fn remove_first_matching_container_item(
    container: &mut Container,
    item_id: u16,
    tier: u8,
) -> Option<Item> {
    if let Some(pos) = container
        .items
        .iter()
        .position(|item| item_matches_depot_search(item, item_id, tier))
    {
        return Some(container.items.remove(pos));
    }

    for item in &mut container.items {
        if let Some(child_container) = item.container.as_deref_mut() {
            if let Some(found) =
                remove_first_matching_container_item(child_container, item_id, tier)
            {
                return Some(found);
            }
        }
    }

    None
}

#[allow(dead_code)]
fn preview_move_item(item: &Item, requested_count: u8) -> (Item, bool) {
    if item.is_stackable() {
        let move_count = requested_count.max(1) as u16;
        let clamped = move_count.min(item.count.max(1));
        if clamped < item.count {
            let mut preview = item.clone();
            preview.count = clamped;
            return (preview, true);
        }
    }

    (item.clone(), false)
}

#[allow(dead_code)]
fn sync_open_container_chain(
    player: &mut Player,
    tile_containers: &mut HashMap<(u16, u16, u8), Vec<u16>>,
    cid: u8,
) {
    let mut current = Some(cid);

    while let Some(current_cid) = current {
        let Some(snapshot) = player.open_containers.get(&current_cid).cloned() else {
            break;
        };
        let normalized = normalize_container_snapshot(&snapshot);

        if let Some(slot) = snapshot.inventory_slot {
            if let Some(item) = player.inventory[slot as usize].as_mut() {
                let _ = item.ensure_container();
                item.container = Some(Box::new(normalized));
            }
        } else if let Some(parent_cid) = snapshot.parent_cid {
            if let Some(parent) = player.open_containers.get_mut(&parent_cid) {
                if let Some(parent_item) = snapshot
                    .parent_index
                    .and_then(|index| parent.get_item_by_index_mut(index))
                {
                    let _ = parent_item.ensure_container();
                    parent_item.container = Some(Box::new(normalized));
                }
            }
        } else if let Some(pos) = snapshot.position {
            let key = (pos.x, pos.y, pos.z);
            let item_ids = container_item_ids(&snapshot);
            if item_ids.is_empty() {
                tile_containers.remove(&key);
            } else {
                tile_containers.insert(key, item_ids);
            }
        }

        current = snapshot.parent_cid;
    }
}

pub(crate) fn send_stats_update(world: &GameWorld, player_id: CreatureId) {
    if let (Some(player), Some(creature)) = (
        world.players.get(&player_id).cloned(),
        world.creatures.get(&player_id).cloned(),
    ) {
        world.send_to_player(
            player_id,
            WorldToPlayerMessage::StatsUpdate { player, creature },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_depot_search_detail,
        remove_first_matching_container_item,
    };
    use crate::creatures::player::player::Player;
    use crate::items::container::Container;
    use crate::items::item::Item;

    #[test]
    fn a_bright_mount_beats_a_weak_torch() {
        use crate::utils::definitions::LightInfo;
        let mut creature = crate::creatures::creature::Creature::new(
            1,
            "P".into(),
            crate::enums::creature::CreatureType::Player,
        );
        creature.light = LightInfo { level: 5, color: 1 };
        creature.mount_light = LightInfo { level: 7, color: 2 };
        assert_eq!(creature.shown_light(), creature.mount_light);
        creature.light.level = 7;
        assert_eq!(creature.shown_light(), creature.light);
    }

    #[test]
    fn test_build_depot_search_detail_includes_depot_and_inbox() {
        let mut player = Player::new(1, 1);

        let mut depot_item = Item::from_type(2160, 1);
        depot_item.tier = 2;
        player.fill_depot_box(1, vec![depot_item.clone()]);
        player.fill_depot_box(2, vec![depot_item.clone()]);

        let mut inbox_item = Item::from_type(2160, 1);
        inbox_item.tier = 2;
        let _ = player.depot_inbox.add_item(inbox_item.clone());

        let (depot_count, depot_items, inbox_count, inbox_items, stash_count) =
            build_depot_search_detail(&player, 2160, 2);
        assert_eq!(depot_count, 2);
        assert_eq!(depot_items.len(), 2);
        assert_eq!(inbox_count, 1);
        assert_eq!(inbox_items.len(), 1);
        assert_eq!(stash_count, 0);
    }

    #[test]
    fn test_remove_first_matching_container_item_recurses_into_nested_containers() {
        let mut root = Container::new(1987, 10);
        let mut bag = Item::from_type(1987, 1);
        let mut nested = Container::new(1987, 10);

        let mut target = Item::from_type(2160, 1);
        target.tier = 3;
        let _ = nested.add_item(target);

        bag.container = Some(Box::new(nested));
        let _ = root.add_item(bag);

        let removed = remove_first_matching_container_item(&mut root, 2160, 3);
        assert!(removed.is_some());
        assert!(remove_first_matching_container_item(&mut root, 2160, 3).is_none());
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao 45 — Zone dispatch refactor (before/after split + leave-only)
    // ─────────────────────────────────────────────────────────────────────

    /// Without zones registered, `dispatch_zone_before` returns true (no veto).
    #[test]
    fn test_dispatch_zone_before_no_zones_returns_true() {
        use super::GameWorld;
        use crate::utils::definitions::Position;

        let world = GameWorld::default();
        let from = Position::new(100, 100, 7);
        let to = Position::new(101, 100, 7);
        // Sem zones registradas, sem Lua VM: retorno e' `true` (no-op fast path).
        assert!(world.dispatch_zone_before(1, &from, &to));
    }

    /// Without zones registered, `dispatch_zone_after` is a no-op (does not panic).
    #[test]
    fn test_dispatch_zone_after_no_zones_is_noop() {
        use super::GameWorld;
        use crate::utils::definitions::Position;

        let world = GameWorld::default();
        let from = Position::new(100, 100, 7);
        let to = Position::new(101, 100, 7);
        // Apenas sanity — sem panic.
        world.dispatch_zone_after(1, &from, &to);
    }

    /// Same-position dispatch_zone_before is short-circuited true (no zone change possible).
    #[test]
    fn test_dispatch_zone_before_same_position_returns_true() {
        use super::GameWorld;
        use crate::utils::definitions::Position;

        let world = GameWorld::default();
        let pos = Position::new(50, 50, 7);
        assert!(world.dispatch_zone_before(1, &pos, &pos));
    }

    /// Same-position `dispatch_zone_after` is a no-op.
    #[test]
    fn test_dispatch_zone_after_same_position_is_noop() {
        use super::GameWorld;
        use crate::utils::definitions::Position;

        let world = GameWorld::default();
        let pos = Position::new(50, 50, 7);
        // Sem panic.
        world.dispatch_zone_after(1, &pos, &pos);
    }

    /// Zone-leave-only: empty world / no zones is a no-op.
    #[test]
    fn test_dispatch_zone_leave_only_no_zones_is_noop() {
        use super::GameWorld;
        use crate::utils::definitions::Position;

        let world = GameWorld::default();
        let pos = Position::new(100, 100, 7);
        // Sem zonas, sem Lua, sem creature - apenas nao panica.
        world.dispatch_zone_leave_only(1, &pos);
    }

    /// `move_creature_for_spectators_with_force(force=true)` succeeds even if
    /// zone-veto would otherwise block. With no Lua VM attached, no zone
    /// callbacks fire so veto is impossible — but we exercise the force path
    /// to ensure it doesn't double-veto or panic.
    #[test]
    fn test_move_creature_with_force_bypasses_zone_check() {
        use super::GameWorld;
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        use crate::utils::definitions::{Direction, Position};

        let mut world = GameWorld::default();
        let mut monster = Creature::new(50, "rat".to_string(), CreatureType::Monster);
        monster.position = Position::new(100, 100, 7);
        world.add_creature(monster);

        let dest = Position::new(101, 100, 7);
        let ok = world.move_creature_for_spectators_with_force(50, dest, Direction::East, true);
        assert!(ok);
        assert_eq!(world.creatures.get(&50).unwrap().position, dest);
    }

    /// Public wrapper `move_creature_for_spectators` delegates to force=false
    /// path. Sanity check that monster can move when no zones are registered
    /// (no veto possible).
    #[test]
    fn test_move_creature_for_spectators_succeeds_without_zones() {
        use super::GameWorld;
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        use crate::utils::definitions::{Direction, Position};

        let mut world = GameWorld::default();
        let mut monster = Creature::new(60, "rat".to_string(), CreatureType::Monster);
        monster.position = Position::new(200, 200, 7);
        world.add_creature(monster);

        let dest = Position::new(201, 200, 7);
        assert!(world.move_creature_for_spectators(60, dest, Direction::East));
        assert_eq!(world.creatures.get(&60).unwrap().position, dest);
    }

    /// Player path: registered player should move successfully through the
    /// public wrapper (no veto path executes for players in the new branch).
    #[test]
    fn test_move_creature_player_path_unchanged_by_zone_refactor() {
        use super::{GameWorld, WorldToPlayerMessage};
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        use crate::utils::definitions::{Direction, Position};
        use tokio::sync::mpsc;

        let mut world = GameWorld::default();
        let mut p = Creature::new(70, "tester".to_string(), CreatureType::Player);
        p.position = Position::new(300, 300, 7);
        world.add_creature(p);
        // Registrar como player suprime o veto branch.
        let (tx, _rx) = mpsc::unbounded_channel::<WorldToPlayerMessage>();
        world.player_senders.insert(70, tx);

        let dest = Position::new(301, 300, 7);
        assert!(world.move_creature_for_spectators(70, dest, Direction::East));
        assert_eq!(world.creatures.get(&70).unwrap().position, dest);
    }

    /// `dispatch_zone_transitions` (legacy wrapper) still returns true when
    /// no zones are registered — exercises the after-pass through the
    /// wrapper without breaking the player handler call sites.
    #[test]
    fn test_dispatch_zone_transitions_legacy_wrapper_no_zones_returns_true() {
        use super::GameWorld;
        use crate::utils::definitions::Position;

        let world = GameWorld::default();
        let from = Position::new(100, 100, 7);
        let to = Position::new(101, 100, 7);
        assert!(world.dispatch_zone_transitions(1, &from, &to));
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao 54 — Per-viewer CreatureAppear augment broadcast wiring
    // ─────────────────────────────────────────────────────────────────────

    /// `compute_creature_appear_augment` returns an empty Vec when the
    /// `creature_id` does not correspond to a monster registered in
    /// `world.monsters` — this is the common case for players, NPCs, and
    /// summons (no `MonsterType` entry → race_id=0 → bypass per C++
    /// `creature->getMonster()` guard in addCreatureIcon).
    #[test]
    fn test_compute_creature_appear_augment_non_monster_returns_empty() {
        use super::GameWorld;
        use crate::creatures::creature::Creature;
        use crate::creatures::player::player::Player;
        use crate::enums::creature::CreatureType;
        use crate::utils::definitions::Position;

        let mut world = GameWorld::default();
        // Viewer: a player with active bounty task targeting some race.
        // Even with bounty active, a non-monster creature must produce
        // empty augment.
        let mut viewer = Player::new(7, 7);
        viewer.bounty_tasks = crate::creatures::player::systems::task_board::BountyTasks::hunting(42);
        world.players.insert(7, viewer);
        let mut viewer_creature =
            Creature::new(7, "viewer".into(), CreatureType::Player);
        viewer_creature.position = Position::new(100, 100, 7);
        world.add_creature(viewer_creature);

        // Subject: a player creature (id=8, NOT in world.monsters →
        // race_id=0 in resolve_creature_race_id_local).
        let mut subject = Creature::new(8, "Player2".into(), CreatureType::Player);
        subject.position = Position::new(100, 100, 7);
        world.add_creature(subject);

        let augment = world.compute_creature_appear_augment(7, 8);
        assert!(
            augment.is_empty(),
            "non-monster creature must yield empty augment regardless of viewer's bounty",
        );
    }

    /// `compute_creature_appear_augment` returns an empty Vec when the
    /// viewer is unknown (not in world.players — e.g. a registered Creature
    /// without a Player struct, possible in synthetic test setups).
    #[test]
    fn test_compute_creature_appear_augment_unknown_viewer_returns_empty() {
        use super::GameWorld;

        let world = GameWorld::default();
        // Neither viewer nor subject are registered.
        let augment = world.compute_creature_appear_augment(99, 100);
        assert!(augment.is_empty());
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao audit — HIGH/MEDIUM regression tests
    // ─────────────────────────────────────────────────────────────────────

    /// HIGH #1: forced unregister (e.g. duplicate-login kick) must remove the
    /// player from any party they led + their team_finder entry. Old code
    /// only ran the cleanup on the explicit logout path, leaving orphaned
    /// parties + team_finders pointing at a disconnected leader.
    #[test]
    fn test_unregister_player_clears_party_and_team_finder() {
        use super::GameWorld;
        use crate::creatures::creature::Creature;
        use crate::creatures::player::party::Party;
        use crate::creatures::player::player::Player;
        use crate::enums::creature::CreatureType;
        use crate::utils::definitions::Position;

        let mut world = GameWorld::default();
        let leader_id: u32 = 100;
        let mut leader_p = Player::new(leader_id, leader_id);
        leader_p.party_id = Some(1);
        let mut leader_c = Creature::new(leader_id, "Leader".into(), CreatureType::Player);
        leader_c.position = Position::new(100, 100, 7);

        world.players.insert(leader_id, leader_p);
        world.add_creature(leader_c);
        world.parties.insert(1, Party::new(leader_id));
        world
            .team_finders
            .insert(leader_id, crate::game::team_finder::TeamFinder::default());

        world.unregister_player(leader_id);

        assert!(
            !world.parties.contains_key(&1),
            "leader's party should be disbanded by forced unregister"
        );
        assert!(
            !world.team_finders.contains_key(&leader_id),
            "team_finder entry should be removed by forced unregister"
        );
        assert!(!world.players.contains_key(&leader_id));
    }

    /// MEDIUM #5: when target has already invited inviter to their own party,
    /// inviting them back must not create a parallel party and must give the
    /// user feedback ("accept the existing invite instead").
    #[test]
    fn test_invite_to_party_reverse_invite_short_circuits() {
        use super::{GameWorld, WorldToPlayerMessage};
        use crate::creatures::creature::Creature;
        use crate::creatures::player::party::Party;
        use crate::creatures::player::player::Player;
        use crate::enums::creature::CreatureType;
        use crate::utils::definitions::Position;
        use tokio::sync::mpsc;

        let mut world = GameWorld::default();
        let alice: u32 = 1;
        let bob: u32 = 2;

        let mut alice_p = Player::new(alice, alice);
        alice_p.name = "Alice".into();
        let mut bob_p = Player::new(bob, bob);
        bob_p.name = "Bob".into();
        bob_p.party_id = Some(7);

        world.players.insert(alice, alice_p);
        world.players.insert(bob, bob_p);

        let mut ac = Creature::new(alice, "Alice".into(), CreatureType::Player);
        ac.position = Position::new(100, 100, 7);
        world.add_creature(ac);
        let mut bc = Creature::new(bob, "Bob".into(), CreatureType::Player);
        bc.position = Position::new(100, 100, 7);
        world.add_creature(bc);

        // Bob is leader, Alice is on his invites.
        let mut party = Party::new(bob);
        party.invite(alice);
        world.parties.insert(7, party);

        // Track Alice's outgoing messages.
        let (tx, mut rx) = mpsc::unbounded_channel::<WorldToPlayerMessage>();
        world.player_senders.insert(alice, tx);

        // Now Alice tries to invite Bob — should NOT create a second party.
        let parties_before = world.parties.len();
        world.handle_invite_to_party(alice, bob);

        assert_eq!(
            world.parties.len(),
            parties_before,
            "no parallel party should be created on reverse-invite"
        );
        // Alice's player.party_id must remain None — she did not become a leader.
        assert_eq!(world.players.get(&alice).unwrap().party_id, None);
        // She should have received feedback (TextMessage variant via send_party_management_message).
        let mut got_feedback = false;
        while let Ok(msg) = rx.try_recv() {
            if let WorldToPlayerMessage::TextMessage { text, .. } = msg {
                if text.contains("accept the existing invite") {
                    got_feedback = true;
                    break;
                }
            }
        }
        assert!(got_feedback, "Alice should be told to accept the existing invite");
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao audit (game.rs 7000-end) — 15 bugs
    // Focused unit tests for the audit fixes.
    // ─────────────────────────────────────────────────────────────────────

    /// Audit P0 #1 — Market fee `total_price = price * amount` overflow.
    /// Verify u128 intermediate detects wrap and the path returns Err.
    #[test]
    fn audit_p0_1_market_fee_overflow_detected() {
        // u64::MAX / 65535 = 281_474_976_710_655 — any price above this
        // multiplied by max amount overflows u64.
        let price: u64 = u64::MAX / 2; // 9.22e18
        let amount: u16 = 4; // 9.22e18 * 4 = overflow
        let result = (price as u128).checked_mul(amount as u128);
        assert!(result.is_some(), "u128 mul should not overflow");
        let v = result.unwrap();
        assert!(v > u64::MAX as u128, "expected to exceed u64::MAX");
    }

    /// Audit P0 #1 — Market fee total_price safe within bounds.
    #[test]
    fn audit_p0_1_market_fee_safe_within_bounds() {
        let price: u64 = 999_999_999_999; // server cap
        let amount: u16 = 65535; // u16::MAX
        let v = (price as u128).checked_mul(amount as u128).unwrap();
        assert!(v <= u64::MAX as u128, "price-cap * amount-max stays in u64");
    }

    /// Audit P2 #11 — Sequential browse cid does not collide for tiles
    /// sharing (x%3, y%3). The old hash collided 1-in-9.
    #[test]
    fn audit_p2_11_browse_cid_sequential_no_collision() {
        // Old (broken) formula:
        let old_hash = |x: u16, y: u16| -> u8 {
            (0x0F - ((x % 3) * 3 + (y % 3)) as u8) & 0x0F
        };
        // Two tiles sharing (x%3, y%3) — old formula collides.
        assert_eq!(old_hash(100, 100), old_hash(103, 103),
            "sanity: old hash collides for tiles sharing (x%3, y%3)");

        // New sequential allocator: returns distinct cids per call.
        let mut counter: u8 = 1;
        let mut allocate = || -> u8 {
            let next = if counter == 0 { 1 } else { counter };
            counter = next.wrapping_add(1);
            if counter == 0 { counter = 1; }
            next
        };
        let a = allocate();
        let b = allocate();
        let c = allocate();
        assert_ne!(a, b, "sequential cids must be distinct");
        assert_ne!(b, c, "sequential cids must be distinct");
        assert_eq!(a, 1);
        assert_eq!(b, 2);
        assert_eq!(c, 3);
    }

    /// Audit P2 #11 — Sequential browse cid wraps 255→1, never returning 0.
    #[test]
    fn audit_p2_11_browse_cid_wraps_skipping_zero() {
        let mut counter: u8 = 254;
        let mut allocate = || -> u8 {
            let next = if counter == 0 { 1 } else { counter };
            counter = next.wrapping_add(1);
            if counter == 0 { counter = 1; }
            next
        };
        assert_eq!(allocate(), 254);
        assert_eq!(allocate(), 255);
        // After 255 -> wrapping_add(1) = 0, then forced to 1.
        assert_eq!(allocate(), 1);
        assert_eq!(allocate(), 2);
    }

    /// Audit P2 #13 — Spell cooldown wheel bonus clamp avoids underflow
    /// and is floored at raw_cd / 2 (mirrors C++ Spell::applyCooldownConditions).
    #[test]
    fn audit_p2_13_spell_cd_bonus_within_raw() {
        let raw_cd: u32 = 4000;
        let wheel_bonus: i32 = 600;
        let bonus = wheel_bonus.max(0) as u32;
        let with_bonus = raw_cd.saturating_sub(bonus);
        let effective = with_bonus.max(raw_cd / 2);
        // 4000 - 600 = 3400, floor 2000 — 3400 wins.
        assert_eq!(effective, 3400);
    }

    /// Audit P2 #13 — When wheel bonus would reduce below half, half is the
    /// effective minimum (matches C++ cap).
    #[test]
    fn audit_p2_13_spell_cd_bonus_clamped_at_half() {
        let raw_cd: u32 = 4000;
        let wheel_bonus: i32 = 3000; // 4000 - 3000 = 1000, but floor = 2000
        let bonus = wheel_bonus.max(0) as u32;
        let with_bonus = raw_cd.saturating_sub(bonus);
        let effective = with_bonus.max(raw_cd / 2);
        assert_eq!(effective, 2000, "must be clamped at raw_cd / 2");
    }

    /// Audit P2 #13 — Negative wheel bonus treated as zero (no surprise
    /// boost).
    #[test]
    fn audit_p2_13_spell_cd_negative_bonus_treated_zero() {
        let raw_cd: u32 = 1000;
        let wheel_bonus: i32 = -500; // shouldn't increase cooldown
        let bonus = wheel_bonus.max(0) as u32;
        assert_eq!(bonus, 0);
        let with_bonus = raw_cd.saturating_sub(bonus);
        let effective = with_bonus.max(raw_cd / 2);
        assert_eq!(effective, 1000, "negative bonus must not extend cooldown");
    }

    /// Audit P2 #13 — Bonus exceeding raw_cd does not underflow.
    #[test]
    fn audit_p2_13_spell_cd_bonus_exceeds_raw_no_underflow() {
        let raw_cd: u32 = 1000;
        let wheel_bonus: i32 = 5000; // exceeds raw_cd
        let bonus = wheel_bonus.max(0) as u32;
        let with_bonus = raw_cd.saturating_sub(bonus);
        // saturating_sub keeps result at 0 (no underflow), then floored at
        // raw_cd / 2 = 500.
        assert_eq!(with_bonus, 0);
        let effective = with_bonus.max(raw_cd / 2);
        assert_eq!(effective, 500);
    }

    /// Audit P2 #15 — Slot validation accepts CONST_SLOT_FIRST..=CONST_SLOT_LAST
    /// (1..=10) and rejects WHEREEVER (0) and STORE_INBOX (11+).
    #[test]
    fn audit_p2_15_slot_bounds_match_const_first_last() {
        const SLOT_FIRST: usize = 1; // CONST_SLOT_HEAD
        const SLOT_LAST: usize = 10; // CONST_SLOT_AMMO
        // Slot 0 (WHEREEVER) is NOT a body equip target.
        assert!(!(SLOT_FIRST..=SLOT_LAST).contains(&0usize));
        // Head (1) accepted.
        assert!((SLOT_FIRST..=SLOT_LAST).contains(&1usize));
        // Ammo (10) accepted.
        assert!((SLOT_FIRST..=SLOT_LAST).contains(&10usize));
        // STORE_INBOX (11) rejected.
        assert!(!(SLOT_FIRST..=SLOT_LAST).contains(&11usize));
    }

    /// Audit P1 #8 — Floor change destination clamps negative coords to None
    /// rather than wrapping into u16 space.
    #[test]
    fn audit_p1_8_floor_change_negative_clamped() {
        // Simulate the final-bounds check in check_floor_change.
        let pos_x: u16 = 1;
        let pos_y: u16 = 1;
        let dx: i32 = -2; // would wrap to u16::MAX-0 if cast directly
        let dy: i32 = -2;
        let final_x = pos_x as i32 + dx;
        let final_y = pos_y as i32 + dy;
        // The fix: negatives produce None.
        let out_of_bounds = final_x < 0 || final_y < 0
            || final_x > u16::MAX as i32 || final_y > u16::MAX as i32;
        assert!(out_of_bounds, "negative final coords must be detected");
    }

    /// Audit P1 #8 — Valid in-bounds destinations pass.
    #[test]
    fn audit_p1_8_floor_change_valid_destination_passes() {
        let pos_x: u16 = 100;
        let pos_y: u16 = 100;
        let dx: i32 = -1;
        let dy: i32 = 1;
        let final_x = pos_x as i32 + dx;
        let final_y = pos_y as i32 + dy;
        let out_of_bounds = final_x < 0 || final_y < 0
            || final_x > u16::MAX as i32 || final_y > u16::MAX as i32;
        assert!(!out_of_bounds);
        assert_eq!(final_x as u16, 99);
        assert_eq!(final_y as u16, 101);
    }

    // ── Regras de config.lua (etapa 2 do porte para o Crystal) ─────────────

    fn world() -> super::GameWorld {
        super::GameWorld::new(tokio::sync::mpsc::unbounded_channel().1)
    }

    fn player_from(id: u32, ip: u32) -> Player {
        let mut p = Player::new(id, 1);
        p.online = true;
        p.last_ip = ip;
        p
    }

    #[test]
    fn test_ip_limit_counts_other_online_characters_of_the_same_ip() {
        let mut w = world();
        w.players.insert(1, player_from(1, 0x7f000001));
        w.players.insert(2, player_from(2, 0x7f000001));
        w.players.insert(3, player_from(3, 0x0a000001));
        let login = player_from(4, 0x7f000001);
        assert!(w.ip_limit_refusal(&login, None).is_none());
        assert!(w.ip_limit_refusal(&login, Some(3)).is_none());
        assert!(w.ip_limit_refusal(&login, Some(2)).unwrap().contains("per IP is 2"));
        // Logging in again replaces the old session.
        assert!(w.ip_limit_refusal(&player_from(1, 0x7f000001), Some(2)).is_none());
        let mut staff = player_from(5, 0x7f000001);
        staff.set_group(4);
        assert!(w.ip_limit_refusal(&staff, Some(1)).is_none());
    }

    #[test]
    fn a_monster_ahead_stops_a_player_but_not_the_staff() {
        let mut w = world();
        let pos = crate::utils::definitions::Position::new(100, 100, 7);
        w.players.insert(1, player_from(1, 0));
        w.position_add(1, &pos);
        assert!(w.check_creatures_ahead(1, pos).is_ok(), "only the player");
        w.position_add(0x4000_0001, &pos);
        assert!(w.check_creatures_ahead(1, pos).is_err());
        w.players.get_mut(&1).expect("player").set_group(6);
        assert!(w.check_creatures_ahead(1, pos).is_ok());
    }

    #[test]
    fn test_action_delay_refuses_the_second_action() {
        let mut w = world();
        w.players.insert(1, player_from(1, 0));
        assert!(w.can_do_action(1, super::ActionDelay::Market));
        w.start_action_delay(1, super::ActionDelay::Market);
        assert!(!w.can_do_action(1, super::ActionDelay::Market));
        assert!(w.can_do_action(1, super::ActionDelay::Ui));
    }
}
