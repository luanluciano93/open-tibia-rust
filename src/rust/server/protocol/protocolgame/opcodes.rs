//! Protocol Game opcodes — C2S (Client) and S2C (Server).
//!
//! Enums validadas contra TibiaTrace ClientOpcodes.hpp / ServerOpcodes.hpp.
//! Somente protocolo mais recente (15.30+) — branches oldProtocol IGNORADAS.

// ════════════════════════════════════════════════════════════════════════════════
// Client -> Server (C2S) opcodes
// ════════════════════════════════════════════════════════════════════════════════

/// Opcodes de pacotes enviados pelo client ao server (C2S).
/// Mapeamento 1:1 com TibiaTrace ClientOpcodes.hpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ClientOpcodes {
    ClientPendingGame = 0x0A,
    ClientSecondaryLogin = 0x0B,
    ClientEnterGame = 0x0F,
    ClientPurchaseSorting = 0x10,
    ClientQuitGame = 0x14,
    ClientConnectionPingBack = 0x1C,
    ClientPing = 0x1D,
    ClientPingBack = 0x1E,
    ClientPerformanceMetrics = 0x1F,
    ClientStashAction = 0x28,
    ClientDepotSearchRetrieve = 0x29,
    ClientCyclopediaMonsterTracker = 0x2A,
    ClientPartyAnalyzerAction = 0x2B,
    ClientTeamFinderAssemble = 0x2C,
    ClientTeamFinderJoin = 0x2D,
    ClientSetClientOptions = 0x2E,
    ClientExtendedOpcode = 0x32,
    ClientPlayerTyping = 0x38,
    ClientVerification = 0x44, // Cipsoft: reads string identifier
    ClientTaskBoard = 0x5F,
    ClientImbuementDurations = 0x60,
    ClientOpenWheel = 0x61,
    ClientSaveWheel = 0x62,
    ClientAutoWalk = 0x64,
    ClientMoveNorth = 0x65,
    ClientMoveEast = 0x66,
    ClientMoveSouth = 0x67,
    ClientMoveWest = 0x68,
    ClientStop = 0x69,
    ClientMoveNorthEast = 0x6A,
    ClientMoveSouthEast = 0x6B,
    ClientMoveSouthWest = 0x6C,
    ClientMoveNorthWest = 0x6D,
    ClientTutorialChangeVocation = 0x6E,
    ClientTurnNorth = 0x6F,
    ClientTurnEast = 0x70,
    ClientTurnSouth = 0x71,
    ClientTurnWest = 0x72,
    ClientTeleport = 0x73,
    ClientStartOfflineTraining = 0x74, // Canary 15.24: u8 skillType (0=Fist,1=Club,2=Sword,3=Axe,4=Distance,5=Magic)
    ClientContainerFilters = 0x75, // Cipsoft: container sort/filter config
    ClientCharacterTradeConfigAction = 0x76,
    ClientEquipItem = 0x77,
    ClientMoveItem = 0x78,
    ClientInspectNpcTrade = 0x79,
    ClientBuyItem = 0x7A,
    ClientSellItem = 0x7B,
    ClientCloseNpcTrade = 0x7C,
    ClientRequestTrade = 0x7D,
    ClientInspectTrade = 0x7E,
    ClientAcceptTrade = 0x7F,
    ClientRejectTrade = 0x80,
    ClientFriendSystemAction = 0x81,
    ClientUseItem = 0x82,
    ClientUseItemWith = 0x83,
    ClientUseOnCreature = 0x84,
    ClientRotateItem = 0x85,
    ClientConfigureShowoffSocket = 0x86,
    ClientCloseContainer = 0x87,
    ClientUpContainer = 0x88,
    ClientEditText = 0x89,
    ClientEditList = 0x8A,
    ClientToggleWrapState = 0x8B,
    ClientLook = 0x8C,
    ClientLookCreature = 0x8D,
    ClientJoinAggression = 0x8E,
    ClientQuickLoot = 0x8F,
    ClientLootContainer = 0x90,
    ClientQuickLootBlackWhitelist = 0x91,
    ClientCyclopediaMapRequest = 0x92,
    ClientCloseDepotSearch = 0x93,
    ClientDepotSearchType = 0x94,
    ClientOpenParentContainer = 0x95,
    ClientTalk = 0x96,
    ClientRequestChannels = 0x97,
    ClientJoinChannel = 0x98,
    ClientLeaveChannel = 0x99,
    ClientPrivateChannel = 0x9A,
    ClientGuildMessage = 0x9B,
    ClientEditGuildMessage = 0x9C,
    ClientGetTextForReport = 0x9D,
    ClientCloseNpcChannel = 0x9E,
    ClientSetMonsterPodium = 0x9F,
    ClientSetTactics = 0xA0,
    ClientAttack = 0xA1,
    ClientFollow = 0xA2,
    ClientInviteToParty = 0xA3,
    ClientJoinParty = 0xA4,
    ClientRevokeInvitation = 0xA5,
    ClientPassLeadership = 0xA6,
    ClientLeaveParty = 0xA7,
    ClientShareExperience = 0xA8,
    ClientDisbandParty = 0xA9,
    ClientOpenOwnChannel = 0xAA,
    ClientInviteToChannel = 0xAB,
    ClientExcludeFromChannel = 0xAC,
    ClientCyclopediaHouseAction = 0xAD,
    ClientBosstiaryRequest = 0xAE,
    ClientBosstiarySlots = 0xAF,
    ClientBosstiarySlotAction = 0xB0,
    ClientHighscores = 0xB1,
    ClientImbuementWindow = 0xB2,
    ClientWeaponProficiency = 0xB3,
    ClientSoulSealsFight = 0xBA,
    ClientCancelAttackAndFollow = 0xBE,
    ClientForgeEnter = 0xBF,
    ClientForgeBrowseHistory = 0xC0,
    ClientOperationSystemInfo = 0xC1, // Cipsoft: reads string OS info — not in Canary/TFS
    ClientBossDifficultySelection = 0xC2,
    ClientClaimTournamentReward = 0xC3, // Cipsoft: tournament (legacy)
    ClientTournamentInformation = 0xC4, // Cipsoft: tournament info (legacy)
    ClientSubscribeToUpdates = 0xC6, // Cipsoft: updates subscription
    ClientTournamentLeaderboard = 0xC7, // Cipsoft: tournament leaderboard (legacy)
    ClientSelectSpellAim = 0xC8,
    ClientGetTransactionDetails = 0xC9,
    ClientUpdateExivaOptions = 0xCA,
    ClientBrowseField = 0xCB,
    ClientSeekInContainer = 0xCC,
    ClientInspectObject = 0xCD,
    ClientInspectPlayer = 0xCE,
    ClientBlessingsDialog = 0xCF,
    ClientTrackQuest = 0xD0,
    ClientMarketStatistics = 0xD1,
    ClientRequestOutfit = 0xD2,
    ClientSetOutfit = 0xD3,
    ClientMount = 0xD4,
    ClientApplyImbuement = 0xD5,
    ClientClearImbuement = 0xD6,
    ClientCloseImbuementWindow = 0xD7,
    ClientOpenRewardWall = 0xD8,
    ClientDailyRewardHistory = 0xD9,
    ClientCollectDailyReward = 0xDA,
    ClientCyclopediaMapAction = 0xDB,
    ClientVipAdd = 0xDC,
    ClientVipRemove = 0xDD,
    ClientVipEdit = 0xDE,
    ClientVipGroupAction = 0xDF,
    ClientMarkGameNewsAsRead = 0xE0,
    ClientBestiaryRaces = 0xE1,
    ClientBestiaryOverview = 0xE2,
    ClientBestiarySearch = 0xE3,
    ClientCyclopediaBuyCharm = 0xE4,
    ClientCyclopediaCharacterInfo = 0xE5,
    ClientBugReport = 0xE6,
    ClientWheelGemAction = 0xE7,
    ClientGetOfferDescription = 0xE8,
    ClientStoreEvent = 0xE9,
    ClientFeatureEvent = 0xEA,
    ClientPreyAction = 0xEB,
    ClientSetHirelingName = 0xEC,
    ClientResourceBalance = 0xED,
    ClientGreet = 0xEE,
    ClientTransferCurrency = 0xEF,
    ClientGetQuestLog = 0xF0,
    ClientGetQuestLine = 0xF1,
    ClientRuleViolationReport = 0xF2,
    ClientGetObjectInfo = 0xF3,
    ClientMarketLeave = 0xF4,
    ClientMarketBrowse = 0xF5,
    ClientMarketCreate = 0xF6,
    ClientMarketCancel = 0xF7,
    ClientMarketAccept = 0xF8,
    ClientAnswerModalDialog = 0xF9,
    ClientOpenStore = 0xFA,
    ClientRequestStoreOffers = 0xFB,
    ClientBuyStoreOffer = 0xFC,
    ClientOpenTransactionHistory = 0xFD,
    ClientGetTransactionHistory = 0xFE,
    ClientCollectAllReward = 0xFF,
}

impl ClientOpcodes {
    /// Converte u8 para ClientOpcodes, retornando None se nao reconhecido.
    pub fn from_u8(value: u8) -> Option<Self> {
        // SAFETY: repr(u8) garante layout, mas precisamos validar os gaps.
        // Usamos match explicito para evitar UB com valores entre variantes.
        match value {
            0x0A => Some(Self::ClientPendingGame),
            0x0B => Some(Self::ClientSecondaryLogin),
            0x0F => Some(Self::ClientEnterGame),
            0x10 => Some(Self::ClientPurchaseSorting),
            0x14 => Some(Self::ClientQuitGame),
            0x1C => Some(Self::ClientConnectionPingBack),
            0x1D => Some(Self::ClientPing),
            0x1E => Some(Self::ClientPingBack),
            0x1F => Some(Self::ClientPerformanceMetrics),
            0x28 => Some(Self::ClientStashAction),
            0x29 => Some(Self::ClientDepotSearchRetrieve),
            0x2A => Some(Self::ClientCyclopediaMonsterTracker),
            0x2B => Some(Self::ClientPartyAnalyzerAction),
            0x2C => Some(Self::ClientTeamFinderAssemble),
            0x2D => Some(Self::ClientTeamFinderJoin),
            0x2E => Some(Self::ClientSetClientOptions),
            0x32 => Some(Self::ClientExtendedOpcode),
            0x38 => Some(Self::ClientPlayerTyping),
            0x44 => Some(Self::ClientVerification),
            0x5F => Some(Self::ClientTaskBoard),
            0x60 => Some(Self::ClientImbuementDurations),
            0x61 => Some(Self::ClientOpenWheel),
            0x62 => Some(Self::ClientSaveWheel),
            0x64 => Some(Self::ClientAutoWalk),
            0x65 => Some(Self::ClientMoveNorth),
            0x66 => Some(Self::ClientMoveEast),
            0x67 => Some(Self::ClientMoveSouth),
            0x68 => Some(Self::ClientMoveWest),
            0x69 => Some(Self::ClientStop),
            0x6A => Some(Self::ClientMoveNorthEast),
            0x6B => Some(Self::ClientMoveSouthEast),
            0x6C => Some(Self::ClientMoveSouthWest),
            0x6D => Some(Self::ClientMoveNorthWest),
            0x6E => Some(Self::ClientTutorialChangeVocation),
            0x6F => Some(Self::ClientTurnNorth),
            0x70 => Some(Self::ClientTurnEast),
            0x71 => Some(Self::ClientTurnSouth),
            0x72 => Some(Self::ClientTurnWest),
            0x73 => Some(Self::ClientTeleport),
            0x74 => Some(Self::ClientStartOfflineTraining),
            0x75 => Some(Self::ClientContainerFilters),
            0x76 => Some(Self::ClientCharacterTradeConfigAction),
            0x77 => Some(Self::ClientEquipItem),
            0x78 => Some(Self::ClientMoveItem),
            0x79 => Some(Self::ClientInspectNpcTrade),
            0x7A => Some(Self::ClientBuyItem),
            0x7B => Some(Self::ClientSellItem),
            0x7C => Some(Self::ClientCloseNpcTrade),
            0x7D => Some(Self::ClientRequestTrade),
            0x7E => Some(Self::ClientInspectTrade),
            0x7F => Some(Self::ClientAcceptTrade),
            0x80 => Some(Self::ClientRejectTrade),
            0x81 => Some(Self::ClientFriendSystemAction),
            0x82 => Some(Self::ClientUseItem),
            0x83 => Some(Self::ClientUseItemWith),
            0x84 => Some(Self::ClientUseOnCreature),
            0x85 => Some(Self::ClientRotateItem),
            0x86 => Some(Self::ClientConfigureShowoffSocket),
            0x87 => Some(Self::ClientCloseContainer),
            0x88 => Some(Self::ClientUpContainer),
            0x89 => Some(Self::ClientEditText),
            0x8A => Some(Self::ClientEditList),
            0x8B => Some(Self::ClientToggleWrapState),
            0x8C => Some(Self::ClientLook),
            0x8D => Some(Self::ClientLookCreature),
            0x8E => Some(Self::ClientJoinAggression),
            0x8F => Some(Self::ClientQuickLoot),
            0x90 => Some(Self::ClientLootContainer),
            0x91 => Some(Self::ClientQuickLootBlackWhitelist),
            0x92 => Some(Self::ClientCyclopediaMapRequest),
            0x93 => Some(Self::ClientCloseDepotSearch),
            0x94 => Some(Self::ClientDepotSearchType),
            0x95 => Some(Self::ClientOpenParentContainer),
            0x96 => Some(Self::ClientTalk),
            0x97 => Some(Self::ClientRequestChannels),
            0x98 => Some(Self::ClientJoinChannel),
            0x99 => Some(Self::ClientLeaveChannel),
            0x9A => Some(Self::ClientPrivateChannel),
            0x9B => Some(Self::ClientGuildMessage),
            0x9C => Some(Self::ClientEditGuildMessage),
            0x9D => Some(Self::ClientGetTextForReport),
            0x9E => Some(Self::ClientCloseNpcChannel),
            0x9F => Some(Self::ClientSetMonsterPodium),
            0xA0 => Some(Self::ClientSetTactics),
            0xA1 => Some(Self::ClientAttack),
            0xA2 => Some(Self::ClientFollow),
            0xA3 => Some(Self::ClientInviteToParty),
            0xA4 => Some(Self::ClientJoinParty),
            0xA5 => Some(Self::ClientRevokeInvitation),
            0xA6 => Some(Self::ClientPassLeadership),
            0xA7 => Some(Self::ClientLeaveParty),
            0xA8 => Some(Self::ClientShareExperience),
            0xA9 => Some(Self::ClientDisbandParty),
            0xAA => Some(Self::ClientOpenOwnChannel),
            0xAB => Some(Self::ClientInviteToChannel),
            0xAC => Some(Self::ClientExcludeFromChannel),
            0xAD => Some(Self::ClientCyclopediaHouseAction),
            0xAE => Some(Self::ClientBosstiaryRequest),
            0xAF => Some(Self::ClientBosstiarySlots),
            0xB0 => Some(Self::ClientBosstiarySlotAction),
            0xB1 => Some(Self::ClientHighscores),
            0xB2 => Some(Self::ClientImbuementWindow),
            0xB3 => Some(Self::ClientWeaponProficiency),
            0xBA => Some(Self::ClientSoulSealsFight),
            0xBE => Some(Self::ClientCancelAttackAndFollow),
            0xBF => Some(Self::ClientForgeEnter),
            0xC0 => Some(Self::ClientForgeBrowseHistory),
            0xC1 => Some(Self::ClientOperationSystemInfo),
            0xC2 => Some(Self::ClientBossDifficultySelection),
            0xC3 => Some(Self::ClientClaimTournamentReward),
            0xC4 => Some(Self::ClientTournamentInformation),
            0xC6 => Some(Self::ClientSubscribeToUpdates),
            0xC7 => Some(Self::ClientTournamentLeaderboard),
            0xC8 => Some(Self::ClientSelectSpellAim),
            0xC9 => Some(Self::ClientGetTransactionDetails),
            0xCA => Some(Self::ClientUpdateExivaOptions),
            0xCB => Some(Self::ClientBrowseField),
            0xCC => Some(Self::ClientSeekInContainer),
            0xCD => Some(Self::ClientInspectObject),
            0xCE => Some(Self::ClientInspectPlayer),
            0xCF => Some(Self::ClientBlessingsDialog),
            0xD0 => Some(Self::ClientTrackQuest),
            0xD1 => Some(Self::ClientMarketStatistics),
            0xD2 => Some(Self::ClientRequestOutfit),
            0xD3 => Some(Self::ClientSetOutfit),
            0xD4 => Some(Self::ClientMount),
            0xD5 => Some(Self::ClientApplyImbuement),
            0xD6 => Some(Self::ClientClearImbuement),
            0xD7 => Some(Self::ClientCloseImbuementWindow),
            0xD8 => Some(Self::ClientOpenRewardWall),
            0xD9 => Some(Self::ClientDailyRewardHistory),
            0xDA => Some(Self::ClientCollectDailyReward),
            0xDB => Some(Self::ClientCyclopediaMapAction),
            0xDC => Some(Self::ClientVipAdd),
            0xDD => Some(Self::ClientVipRemove),
            0xDE => Some(Self::ClientVipEdit),
            0xDF => Some(Self::ClientVipGroupAction),
            0xE0 => Some(Self::ClientMarkGameNewsAsRead),
            0xE1 => Some(Self::ClientBestiaryRaces),
            0xE2 => Some(Self::ClientBestiaryOverview),
            0xE3 => Some(Self::ClientBestiarySearch),
            0xE4 => Some(Self::ClientCyclopediaBuyCharm),
            0xE5 => Some(Self::ClientCyclopediaCharacterInfo),
            0xE6 => Some(Self::ClientBugReport),
            0xE7 => Some(Self::ClientWheelGemAction),
            0xE8 => Some(Self::ClientGetOfferDescription),
            0xE9 => Some(Self::ClientStoreEvent),
            0xEA => Some(Self::ClientFeatureEvent),
            0xEB => Some(Self::ClientPreyAction),
            0xEC => Some(Self::ClientSetHirelingName),
            0xED => Some(Self::ClientResourceBalance),
            0xEE => Some(Self::ClientGreet),
            0xEF => Some(Self::ClientTransferCurrency),
            0xF0 => Some(Self::ClientGetQuestLog),
            0xF1 => Some(Self::ClientGetQuestLine),
            0xF2 => Some(Self::ClientRuleViolationReport),
            0xF3 => Some(Self::ClientGetObjectInfo),
            0xF4 => Some(Self::ClientMarketLeave),
            0xF5 => Some(Self::ClientMarketBrowse),
            0xF6 => Some(Self::ClientMarketCreate),
            0xF7 => Some(Self::ClientMarketCancel),
            0xF8 => Some(Self::ClientMarketAccept),
            0xF9 => Some(Self::ClientAnswerModalDialog),
            0xFA => Some(Self::ClientOpenStore),
            0xFB => Some(Self::ClientRequestStoreOffers),
            0xFC => Some(Self::ClientBuyStoreOffer),
            0xFD => Some(Self::ClientOpenTransactionHistory),
            0xFE => Some(Self::ClientGetTransactionHistory),
            0xFF => Some(Self::ClientCollectAllReward),
            _ => None,
        }
    }

    /// Retorna o nome legivel do opcode para logging.
    pub fn name(self) -> &'static str {
        match self {
            Self::ClientPendingGame => "CLIENT_PENDING_GAME",
            Self::ClientSecondaryLogin => "CLIENT_SECONDARY_LOGIN",
            Self::ClientEnterGame => "CLIENT_ENTER_GAME",
            Self::ClientPurchaseSorting => "CLIENT_PURCHASE_SORTING",
            Self::ClientQuitGame => "CLIENT_QUIT_GAME",
            Self::ClientConnectionPingBack => "CLIENT_CONNECTION_PING_BACK",
            Self::ClientPing => "CLIENT_PING",
            Self::ClientPingBack => "CLIENT_PING_BACK",
            Self::ClientPerformanceMetrics => "CLIENT_PERFORMANCE_METRICS",
            Self::ClientStashAction => "CLIENT_STASH_ACTION",
            Self::ClientDepotSearchRetrieve => "CLIENT_DEPOT_SEARCH_RETRIEVE",
            Self::ClientCyclopediaMonsterTracker => "CLIENT_CYCLOPEDIA_MONSTER_TRACKER",
            Self::ClientPartyAnalyzerAction => "CLIENT_PARTY_ANALYZER_ACTION",
            Self::ClientTeamFinderAssemble => "CLIENT_TEAM_FINDER_ASSEMBLE",
            Self::ClientTeamFinderJoin => "CLIENT_TEAM_FINDER_JOIN",
            Self::ClientSetClientOptions => "CLIENT_SET_CLIENT_OPTIONS",
            Self::ClientExtendedOpcode => "CLIENT_EXTENDED_OPCODE",
            Self::ClientPlayerTyping => "CLIENT_PLAYER_TYPING",
            Self::ClientVerification => "CLIENT_VERIFICATION",
            Self::ClientTaskBoard => "CLIENT_TASK_BOARD",
            Self::ClientImbuementDurations => "CLIENT_IMBUEMENT_DURATIONS",
            Self::ClientOpenWheel => "CLIENT_OPEN_WHEEL",
            Self::ClientSaveWheel => "CLIENT_SAVE_WHEEL",
            Self::ClientAutoWalk => "CLIENT_AUTO_WALK",
            Self::ClientMoveNorth => "CLIENT_MOVE_NORTH",
            Self::ClientMoveEast => "CLIENT_MOVE_EAST",
            Self::ClientMoveSouth => "CLIENT_MOVE_SOUTH",
            Self::ClientMoveWest => "CLIENT_MOVE_WEST",
            Self::ClientStop => "CLIENT_STOP",
            Self::ClientMoveNorthEast => "CLIENT_MOVE_NORTH_EAST",
            Self::ClientMoveSouthEast => "CLIENT_MOVE_SOUTH_EAST",
            Self::ClientMoveSouthWest => "CLIENT_MOVE_SOUTH_WEST",
            Self::ClientMoveNorthWest => "CLIENT_MOVE_NORTH_WEST",
            Self::ClientTutorialChangeVocation => "CLIENT_TUTORIAL_CHANGE_VOCATION",
            Self::ClientTurnNorth => "CLIENT_TURN_NORTH",
            Self::ClientTurnEast => "CLIENT_TURN_EAST",
            Self::ClientTurnSouth => "CLIENT_TURN_SOUTH",
            Self::ClientTurnWest => "CLIENT_TURN_WEST",
            Self::ClientTeleport => "CLIENT_TELEPORT",
            Self::ClientStartOfflineTraining => "CLIENT_START_OFFLINE_TRAINING",
            Self::ClientContainerFilters => "CLIENT_CONTAINER_FILTERS",
            Self::ClientCharacterTradeConfigAction => "CLIENT_CHARACTER_TRADE_CONFIG_ACTION",
            Self::ClientEquipItem => "CLIENT_EQUIP_ITEM",
            Self::ClientMoveItem => "CLIENT_MOVE_ITEM",
            Self::ClientInspectNpcTrade => "CLIENT_INSPECT_NPC_TRADE",
            Self::ClientBuyItem => "CLIENT_BUY_ITEM",
            Self::ClientSellItem => "CLIENT_SELL_ITEM",
            Self::ClientCloseNpcTrade => "CLIENT_CLOSE_NPC_TRADE",
            Self::ClientRequestTrade => "CLIENT_REQUEST_TRADE",
            Self::ClientInspectTrade => "CLIENT_INSPECT_TRADE",
            Self::ClientAcceptTrade => "CLIENT_ACCEPT_TRADE",
            Self::ClientRejectTrade => "CLIENT_REJECT_TRADE",
            Self::ClientFriendSystemAction => "CLIENT_FRIEND_SYSTEM_ACTION",
            Self::ClientUseItem => "CLIENT_USE_ITEM",
            Self::ClientUseItemWith => "CLIENT_USE_ITEM_WITH",
            Self::ClientUseOnCreature => "CLIENT_USE_ON_CREATURE",
            Self::ClientRotateItem => "CLIENT_ROTATE_ITEM",
            Self::ClientConfigureShowoffSocket => "CLIENT_CONFIGURE_SHOWOFF_SOCKET",
            Self::ClientCloseContainer => "CLIENT_CLOSE_CONTAINER",
            Self::ClientUpContainer => "CLIENT_UP_CONTAINER",
            Self::ClientEditText => "CLIENT_EDIT_TEXT",
            Self::ClientEditList => "CLIENT_EDIT_LIST",
            Self::ClientToggleWrapState => "CLIENT_TOGGLE_WRAP_STATE",
            Self::ClientLook => "CLIENT_LOOK",
            Self::ClientLookCreature => "CLIENT_LOOK_CREATURE",
            Self::ClientJoinAggression => "CLIENT_JOIN_AGGRESSION",
            Self::ClientQuickLoot => "CLIENT_QUICK_LOOT",
            Self::ClientLootContainer => "CLIENT_LOOT_CONTAINER",
            Self::ClientQuickLootBlackWhitelist => "CLIENT_QUICK_LOOT_BLACK_WHITELIST",
            Self::ClientCyclopediaMapRequest => "CLIENT_CYCLOPEDIA_MAP_REQUEST",
            Self::ClientCloseDepotSearch => "CLIENT_CLOSE_DEPOT_SEARCH",
            Self::ClientDepotSearchType => "CLIENT_DEPOT_SEARCH_TYPE",
            Self::ClientOpenParentContainer => "CLIENT_OPEN_PARENT_CONTAINER",
            Self::ClientTalk => "CLIENT_TALK",
            Self::ClientRequestChannels => "CLIENT_REQUEST_CHANNELS",
            Self::ClientJoinChannel => "CLIENT_JOIN_CHANNEL",
            Self::ClientLeaveChannel => "CLIENT_LEAVE_CHANNEL",
            Self::ClientPrivateChannel => "CLIENT_PRIVATE_CHANNEL",
            Self::ClientGuildMessage => "CLIENT_GUILD_MESSAGE",
            Self::ClientEditGuildMessage => "CLIENT_EDIT_GUILD_MESSAGE",
            Self::ClientGetTextForReport => "CLIENT_GET_TEXT_FOR_REPORT",
            Self::ClientCloseNpcChannel => "CLIENT_CLOSE_NPC_CHANNEL",
            Self::ClientSetMonsterPodium => "CLIENT_SET_MONSTER_PODIUM",
            Self::ClientSetTactics => "CLIENT_SET_TACTICS",
            Self::ClientAttack => "CLIENT_ATTACK",
            Self::ClientFollow => "CLIENT_FOLLOW",
            Self::ClientInviteToParty => "CLIENT_INVITE_TO_PARTY",
            Self::ClientJoinParty => "CLIENT_JOIN_PARTY",
            Self::ClientRevokeInvitation => "CLIENT_REVOKE_INVITATION",
            Self::ClientPassLeadership => "CLIENT_PASS_LEADERSHIP",
            Self::ClientLeaveParty => "CLIENT_LEAVE_PARTY",
            Self::ClientShareExperience => "CLIENT_SHARE_EXPERIENCE",
            Self::ClientDisbandParty => "CLIENT_DISBAND_PARTY",
            Self::ClientOpenOwnChannel => "CLIENT_OPEN_OWN_CHANNEL",
            Self::ClientInviteToChannel => "CLIENT_INVITE_TO_CHANNEL",
            Self::ClientExcludeFromChannel => "CLIENT_EXCLUDE_FROM_CHANNEL",
            Self::ClientCyclopediaHouseAction => "CLIENT_CYCLOPEDIA_HOUSE_ACTION",
            Self::ClientBosstiaryRequest => "CLIENT_BOSSTIARY_REQUEST",
            Self::ClientBosstiarySlots => "CLIENT_BOSSTIARY_SLOTS",
            Self::ClientBosstiarySlotAction => "CLIENT_BOSSTIARY_SLOT_ACTION",
            Self::ClientHighscores => "CLIENT_HIGHSCORES",
            Self::ClientImbuementWindow => "CLIENT_IMBUEMENT_WINDOW",
            Self::ClientWeaponProficiency => "CLIENT_WEAPON_PROFICIENCY",
            Self::ClientSoulSealsFight => "CLIENT_SOUL_SEALS_FIGHT",
            Self::ClientCancelAttackAndFollow => "CLIENT_CANCEL_ATTACK_AND_FOLLOW",
            Self::ClientForgeEnter => "CLIENT_FORGE_ENTER",
            Self::ClientForgeBrowseHistory => "CLIENT_FORGE_BROWSE_HISTORY",
            Self::ClientOperationSystemInfo => "CLIENT_OPERATION_SYSTEM_INFO",
            Self::ClientBossDifficultySelection => "CLIENT_BOSS_DIFFICULTY_SELECTION",
            Self::ClientClaimTournamentReward => "CLIENT_CLAIM_TOURNAMENT_REWARD",
            Self::ClientTournamentInformation => "CLIENT_TOURNAMENT_INFORMATION",
            Self::ClientSubscribeToUpdates => "CLIENT_SUBSCRIBE_TO_UPDATES",
            Self::ClientTournamentLeaderboard => "CLIENT_TOURNAMENT_LEADERBOARD",
            Self::ClientSelectSpellAim => "CLIENT_SELECT_SPELL_AIM",
            Self::ClientGetTransactionDetails => "CLIENT_GET_TRANSACTION_DETAILS",
            Self::ClientUpdateExivaOptions => "CLIENT_UPDATE_EXIVA_OPTIONS",
            Self::ClientBrowseField => "CLIENT_BROWSE_FIELD",
            Self::ClientSeekInContainer => "CLIENT_SEEK_IN_CONTAINER",
            Self::ClientInspectObject => "CLIENT_INSPECT_OBJECT",
            Self::ClientInspectPlayer => "CLIENT_INSPECT_PLAYER",
            Self::ClientBlessingsDialog => "CLIENT_BLESSINGS_DIALOG",
            Self::ClientTrackQuest => "CLIENT_TRACK_QUEST",
            Self::ClientMarketStatistics => "CLIENT_MARKET_STATISTICS",
            Self::ClientRequestOutfit => "CLIENT_REQUEST_OUTFIT",
            Self::ClientSetOutfit => "CLIENT_SET_OUTFIT",
            Self::ClientMount => "CLIENT_MOUNT",
            Self::ClientApplyImbuement => "CLIENT_APPLY_IMBUEMENT",
            Self::ClientClearImbuement => "CLIENT_CLEAR_IMBUEMENT",
            Self::ClientCloseImbuementWindow => "CLIENT_CLOSE_IMBUEMENT_WINDOW",
            Self::ClientOpenRewardWall => "CLIENT_OPEN_REWARD_WALL",
            Self::ClientDailyRewardHistory => "CLIENT_DAILY_REWARD_HISTORY",
            Self::ClientCollectDailyReward => "CLIENT_COLLECT_DAILY_REWARD",
            Self::ClientCyclopediaMapAction => "CLIENT_CYCLOPEDIA_MAP_ACTION",
            Self::ClientVipAdd => "CLIENT_VIP_ADD",
            Self::ClientVipRemove => "CLIENT_VIP_REMOVE",
            Self::ClientVipEdit => "CLIENT_VIP_EDIT",
            Self::ClientVipGroupAction => "CLIENT_VIP_GROUP_ACTION",
            Self::ClientMarkGameNewsAsRead => "CLIENT_MARK_GAME_NEWS_AS_READ",
            Self::ClientBestiaryRaces => "CLIENT_BESTIARY_RACES",
            Self::ClientBestiaryOverview => "CLIENT_BESTIARY_OVERVIEW",
            Self::ClientBestiarySearch => "CLIENT_BESTIARY_SEARCH",
            Self::ClientCyclopediaBuyCharm => "CLIENT_CYCLOPEDIA_BUY_CHARM",
            Self::ClientCyclopediaCharacterInfo => "CLIENT_CYCLOPEDIA_CHARACTER_INFO",
            Self::ClientBugReport => "CLIENT_BUG_REPORT",
            Self::ClientWheelGemAction => "CLIENT_WHEEL_GEM_ACTION",
            Self::ClientGetOfferDescription => "CLIENT_GET_OFFER_DESCRIPTION",
            Self::ClientStoreEvent => "CLIENT_STORE_EVENT",
            Self::ClientFeatureEvent => "CLIENT_FEATURE_EVENT",
            Self::ClientPreyAction => "CLIENT_PREY_ACTION",
            Self::ClientSetHirelingName => "CLIENT_SET_HIRELING_NAME",
            Self::ClientResourceBalance => "CLIENT_RESOURCE_BALANCE",
            Self::ClientGreet => "CLIENT_GREET",
            Self::ClientTransferCurrency => "CLIENT_TRANSFER_CURRENCY",
            Self::ClientGetQuestLog => "CLIENT_GET_QUEST_LOG",
            Self::ClientGetQuestLine => "CLIENT_GET_QUEST_LINE",
            Self::ClientRuleViolationReport => "CLIENT_RULE_VIOLATION_REPORT",
            Self::ClientGetObjectInfo => "CLIENT_GET_OBJECT_INFO",
            Self::ClientMarketLeave => "CLIENT_MARKET_LEAVE",
            Self::ClientMarketBrowse => "CLIENT_MARKET_BROWSE",
            Self::ClientMarketCreate => "CLIENT_MARKET_CREATE",
            Self::ClientMarketCancel => "CLIENT_MARKET_CANCEL",
            Self::ClientMarketAccept => "CLIENT_MARKET_ACCEPT",
            Self::ClientAnswerModalDialog => "CLIENT_ANSWER_MODAL_DIALOG",
            Self::ClientOpenStore => "CLIENT_OPEN_STORE",
            Self::ClientRequestStoreOffers => "CLIENT_REQUEST_STORE_OFFERS",
            Self::ClientBuyStoreOffer => "CLIENT_BUY_STORE_OFFER",
            Self::ClientOpenTransactionHistory => "CLIENT_OPEN_TRANSACTION_HISTORY",
            Self::ClientGetTransactionHistory => "CLIENT_GET_TRANSACTION_HISTORY",
            Self::ClientCollectAllReward => "CLIENT_COLLECT_ALL_REWARD",
        }
    }
}

impl std::fmt::Display for ClientOpcodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (0x{:02X})", self.name(), *self as u8)
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Server -> Client (S2C) opcodes
// ════════════════════════════════════════════════════════════════════════════════

/// Opcodes de pacotes enviados pelo server ao client (S2C).
/// Mapeamento 1:1 com TibiaTrace ServerOpcodes.hpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ServerOpcodes {
    ServerLoginOrPendingState = 0x0A,
    ServerGmActions = 0x0B,
    ServerEnterGame = 0x0F,
    ServerUpdateNeeded = 0x11,
    ServerLoginError = 0x14,
    /// 0x15 — FYIBox (sendFYIBox(message)) no C++ canary.
    /// Antes mislabeled como ServerLoginAdvice — corrigido na sessao 64.
    ServerFyiBox = 0x15,
    ServerLoginWait = 0x16,
    ServerLoginSuccess = 0x17,
    ServerSessionEnd = 0x18,
    ServerStoreButtonIndicators = 0x19,
    ServerBugReport = 0x1A,
    ServerMultiOfflineTrainingDialog = 0x1B,
    ServerNpcDialogOptions = 0x1C,
    ServerPingBack = 0x1D,
    ServerPing = 0x1E,
    ServerLoginChallenge = 0x1F,
    ServerDeath = 0x28,
    ServerSupplyStash = 0x29,
    ServerSpecialContainer = 0x2A,
    ServerPartyAnalyzer = 0x2B,
    ServerTeamFinderLeader = 0x2C,
    ServerTeamFinderList = 0x2D,
    ServerExtendedOpcode = 0x32,
    ServerAttachedEffect = 0x34,
    ServerDetachEffect = 0x35,
    ServerCreatureShader = 0x36,
    ServerMapShader = 0x37,
    ServerCreatureTyping = 0x38,
    ServerFeatures = 0x43,
    ServerTaskBoard = 0x5B,
    ServerWeaponProficiencyExperience = 0x5C,
    ServerImbuementDurations = 0x5D,
    ServerOpenWheel = 0x5F,
    ServerBosstiaryData = 0x61,
    ServerBosstiarySlots = 0x62,
    ServerSendClientCheck = 0x63,
    ServerMapDescription = 0x64,
    ServerMapMoveNorth = 0x65,
    ServerMapMoveEast = 0x66,
    ServerMapMoveSouth = 0x67,
    ServerMapMoveWest = 0x68,
    ServerUpdateTile = 0x69,
    ServerTileAddThing = 0x6A,
    ServerTileUpdateThing = 0x6B,
    ServerTileRemoveThing = 0x6C,
    ServerMoveCreature = 0x6D,
    ServerOpenContainer = 0x6E,
    ServerCloseContainer = 0x6F,
    ServerCreateContainer = 0x70,
    ServerChangeInContainer = 0x71,
    ServerDeleteInContainer = 0x72,
    ServerBosstiaryInfo = 0x73,
    ServerScreenshotAndBanner = 0x75,
    ServerItemInspection = 0x76,
    ServerSetInventory = 0x78,
    ServerDeleteInventory = 0x79,
    ServerOpenNpcTrade = 0x7A,
    ServerPlayerGoods = 0x7B,
    ServerCloseNpcTrade = 0x7C,
    ServerOwnTrade = 0x7D,
    ServerCounterTrade = 0x7E,
    ServerCloseTrade = 0x7F,
    ServerWorldLight = 0x82,
    ServerMagicEffect = 0x83,
    ServerAnimatedText = 0x84,
    ServerStartAndStopMusic = 0x85,
    ServerForgingData = 0x86,
    ServerTrappers = 0x87,
    ServerBrowseForgeHistory = 0x88,
    ServerCloseForgeWindow = 0x89,
    ServerForgeResult = 0x8A,
    ServerCreatureUpdateInfo = 0x8B,
    ServerCreatureData = 0x8C,
    ServerCreatureLight = 0x8D,
    ServerCreatureOutfit = 0x8E,
    ServerCreatureSpeed = 0x8F,
    ServerCreatureSkull = 0x90,
    ServerCreatureShield = 0x91,
    ServerCreatureWalkthrough = 0x92,
    ServerCreatureSquare = 0x93,
    ServerPlayerHelpers = 0x94,
    ServerCreatureType = 0x95,
    ServerEditText = 0x96,
    ServerEditList = 0x97,
    ServerSendGameNews = 0x98,
    ServerDepotSearchDetail = 0x99,
    ServerCloseDepotSearch = 0x9A,
    ServerSendBlessDialog = 0x9B,
    ServerBlessings = 0x9C,
    ServerPreset = 0x9D,
    ServerPremiumTrigger = 0x9E,
    ServerPlayerDataBasic = 0x9F,
    ServerPlayerStats = 0xA0,
    ServerPlayerSkills = 0xA1,
    ServerPlayerFlags = 0xA2,
    ServerCancelAttack = 0xA3,
    ServerSpellDelay = 0xA4,
    ServerSpellGroupDelay = 0xA5,
    ServerMultiUseDelay = 0xA6,
    ServerFightModes = 0xA7,
    ServerSetStoreDeepLink = 0xA8,
    ServerSendRestingAreaState = 0xA9,
    ServerTalk = 0xAA,
    ServerChannelsDialog = 0xAB,
    ServerChannel = 0xAC,
    ServerOpenPrivateChannel = 0xAD,
    ServerRuleViolationChannel = 0xAE,
    ServerExperienceTracker = 0xAF,
    ServerRuleViolationCancel = 0xB0,
    ServerHighscores = 0xB1,
    ServerCreatePrivateChannel = 0xB2,
    ServerClosePrivate = 0xB3,
    ServerTextMessage = 0xB4,
    ServerCancelWalk = 0xB5,
    ServerWalkWait = 0xB6,
    ServerUnjustifiedStats = 0xB7,
    ServerPvpSituations = 0xB8,
    ServerBestiaryRefreshTracker = 0xB9,
    ServerSoulSealsWindow = 0xBA,
    ServerTaskHuntingData = 0xBB,
    ServerBosstiaryCooldownTimer = 0xBD,
    ServerFloorChangeUp = 0xBE,
    ServerFloorChangeDown = 0xBF,
    ServerLootContainers = 0xC0,
    ServerMonkStatus = 0xC1,
    ServerMonsterPodiumWindow = 0xC2,
    ServerCyclopediaHouseAuctionMessage = 0xC3,
    ServerWeaponProficiencyInfo = 0xC4,
    ServerCyclopediaHousesInfo = 0xC6,
    ServerCyclopediaHouseList = 0xC7,
    ServerChooseOutfit = 0xC8,
    ServerUpdateExivaSettings = 0xCA,
    ServerSendUpdateImpactTracker = 0xCC,
    ServerSendItemsPrice = 0xCD,
    ServerSendUpdateSupplyTracker = 0xCE,
    ServerSendUpdateLootTracker = 0xCF,
    /// 0xD0 nao e usado pelo protocolo moderno (>= 13.x). Quest tracker hoje
    /// pega carona em Cyclopedia 0xDA. Mantido para compat de codigo legado.
    #[deprecated(note = "0xD0 unused in modern protocol; quest-tracker piggybacks on Cyclopedia 0xDA")]
    ServerQuestTracker = 0xD0,
    ServerKillTracker = 0xD1,
    ServerVipAdd = 0xD2,
    ServerVipState = 0xD3,
    ServerVipLogout = 0xD4,
    ServerBestiaryRaces = 0xD5,
    ServerBestiaryOverview = 0xD6,
    ServerBestiaryMonsterData = 0xD7,
    ServerBestiaryCharmsData = 0xD8,
    ServerBestiaryEntryChanged = 0xD9,
    ServerCyclopediaCharacterInfoData = 0xDA,
    ServerTutorial = 0xDC,
    ServerAddMarker = 0xDD,
    ServerCoinBalance = 0xDF,
    ServerStoreError = 0xE0,
    ServerRequestPurchaseData = 0xE1,
    /// 0xE6 — Bosstiary entry changed (sendBosstiaryEntryChanged) no C++ canary.
    /// Antes mislabeled como ServerSendPreyFreeRerolls — corrigido na sessao 64.
    ServerBosstiaryEntryChanged = 0xE6,
    ServerSendPreyTimeLeft = 0xE7,
    ServerSendPreyData = 0xE8,
    ServerSendPreyRerollPrice = 0xE9,
    ServerSendShowDescription = 0xEA,
    ServerSendImbuementWindow = 0xEB,
    ServerSendCloseImbuementWindow = 0xEC,
    ServerSendError = 0xED,
    ServerResourceBalance = 0xEE,
    ServerTibiaTime = 0xEF,
    ServerQuestList = 0xF0,
    ServerQuestLine = 0xF1,
    ServerCoinBalanceUpdating = 0xF2,
    ServerChannelEvent = 0xF3,
    ServerItemInfo = 0xF4,
    ServerPlayerInventory = 0xF5,
    ServerMarketEnter = 0xF6,
    ServerMarketLeave = 0xF7,
    ServerMarketDetail = 0xF8,
    ServerMarketBrowse = 0xF9,
    ServerModalDialog = 0xFA,
    ServerStore = 0xFB,
    ServerStoreOffers = 0xFC,
    ServerStoreTransactionHistory = 0xFD,
    ServerStoreCompletePurchase = 0xFE,
}

impl ServerOpcodes {
    /// Retorna o nome legivel do opcode para logging.
    #[allow(deprecated)] // ServerQuestTracker (0xD0) e legado mas precisa estar mapeado
    pub fn name(self) -> &'static str {
        match self {
            Self::ServerLoginOrPendingState => "SERVER_LOGIN_OR_PENDING_STATE",
            Self::ServerGmActions => "SERVER_GM_ACTIONS",
            Self::ServerEnterGame => "SERVER_ENTER_GAME",
            Self::ServerUpdateNeeded => "SERVER_UPDATE_NEEDED",
            Self::ServerLoginError => "SERVER_LOGIN_ERROR",
            Self::ServerFyiBox => "SERVER_FYI_BOX",
            Self::ServerLoginWait => "SERVER_LOGIN_WAIT",
            Self::ServerLoginSuccess => "SERVER_LOGIN_SUCCESS",
            Self::ServerSessionEnd => "SERVER_SESSION_END",
            Self::ServerStoreButtonIndicators => "SERVER_STORE_BUTTON_INDICATORS",
            Self::ServerBugReport => "SERVER_BUG_REPORT",
            Self::ServerMultiOfflineTrainingDialog => "SERVER_MULTI_OFFLINE_TRAINING_DIALOG",
            Self::ServerNpcDialogOptions => "SERVER_NPC_DIALOG_OPTIONS",
            Self::ServerPingBack => "SERVER_PING_BACK",
            Self::ServerPing => "SERVER_PING",
            Self::ServerLoginChallenge => "SERVER_LOGIN_CHALLENGE",
            Self::ServerDeath => "SERVER_DEATH",
            Self::ServerSupplyStash => "SERVER_SUPPLY_STASH",
            Self::ServerSpecialContainer => "SERVER_SPECIAL_CONTAINER",
            Self::ServerPartyAnalyzer => "SERVER_PARTY_ANALYZER",
            Self::ServerTeamFinderLeader => "SERVER_TEAM_FINDER_LEADER",
            Self::ServerTeamFinderList => "SERVER_TEAM_FINDER_LIST",
            Self::ServerExtendedOpcode => "SERVER_EXTENDED_OPCODE",
            Self::ServerAttachedEffect => "SERVER_ATTACHED_EFFECT",
            Self::ServerDetachEffect => "SERVER_DETACH_EFFECT",
            Self::ServerCreatureShader => "SERVER_CREATURE_SHADER",
            Self::ServerMapShader => "SERVER_MAP_SHADER",
            Self::ServerCreatureTyping => "SERVER_CREATURE_TYPING",
            Self::ServerFeatures => "SERVER_FEATURES",
            Self::ServerTaskBoard => "SERVER_TASK_BOARD",
            Self::ServerWeaponProficiencyExperience => "SERVER_WEAPON_PROFICIENCY_EXPERIENCE",
            Self::ServerImbuementDurations => "SERVER_IMBUEMENT_DURATIONS",
            Self::ServerOpenWheel => "SERVER_OPEN_WHEEL",
            Self::ServerBosstiaryData => "SERVER_BOSSTIARY_DATA",
            Self::ServerBosstiarySlots => "SERVER_BOSSTIARY_SLOTS",
            Self::ServerSendClientCheck => "SERVER_SEND_CLIENT_CHECK",
            Self::ServerMapDescription => "SERVER_MAP_DESCRIPTION",
            Self::ServerMapMoveNorth => "SERVER_MAP_MOVE_NORTH",
            Self::ServerMapMoveEast => "SERVER_MAP_MOVE_EAST",
            Self::ServerMapMoveSouth => "SERVER_MAP_MOVE_SOUTH",
            Self::ServerMapMoveWest => "SERVER_MAP_MOVE_WEST",
            Self::ServerUpdateTile => "SERVER_UPDATE_TILE",
            Self::ServerTileAddThing => "SERVER_TILE_ADD_THING",
            Self::ServerTileUpdateThing => "SERVER_TILE_UPDATE_THING",
            Self::ServerTileRemoveThing => "SERVER_TILE_REMOVE_THING",
            Self::ServerMoveCreature => "SERVER_MOVE_CREATURE",
            Self::ServerOpenContainer => "SERVER_OPEN_CONTAINER",
            Self::ServerCloseContainer => "SERVER_CLOSE_CONTAINER",
            Self::ServerCreateContainer => "SERVER_CREATE_CONTAINER",
            Self::ServerChangeInContainer => "SERVER_CHANGE_IN_CONTAINER",
            Self::ServerDeleteInContainer => "SERVER_DELETE_IN_CONTAINER",
            Self::ServerBosstiaryInfo => "SERVER_BOSSTIARY_INFO",
            Self::ServerScreenshotAndBanner => "SERVER_SCREENSHOT_AND_BANNER",
            Self::ServerItemInspection => "SERVER_ITEM_INSPECTION",
            Self::ServerSetInventory => "SERVER_SET_INVENTORY",
            Self::ServerDeleteInventory => "SERVER_DELETE_INVENTORY",
            Self::ServerOpenNpcTrade => "SERVER_OPEN_NPC_TRADE",
            Self::ServerPlayerGoods => "SERVER_PLAYER_GOODS",
            Self::ServerCloseNpcTrade => "SERVER_CLOSE_NPC_TRADE",
            Self::ServerOwnTrade => "SERVER_OWN_TRADE",
            Self::ServerCounterTrade => "SERVER_COUNTER_TRADE",
            Self::ServerCloseTrade => "SERVER_CLOSE_TRADE",
            Self::ServerWorldLight => "SERVER_WORLD_LIGHT",
            Self::ServerMagicEffect => "SERVER_MAGIC_EFFECT",
            Self::ServerAnimatedText => "SERVER_ANIMATED_TEXT",
            Self::ServerStartAndStopMusic => "SERVER_START_AND_STOP_MUSIC",
            Self::ServerForgingData => "SERVER_FORGING_DATA",
            Self::ServerTrappers => "SERVER_TRAPPERS",
            Self::ServerBrowseForgeHistory => "SERVER_BROWSE_FORGE_HISTORY",
            Self::ServerCloseForgeWindow => "SERVER_CLOSE_FORGE_WINDOW",
            Self::ServerForgeResult => "SERVER_FORGE_RESULT",
            Self::ServerCreatureUpdateInfo => "SERVER_CREATURE_UPDATE_INFO",
            Self::ServerCreatureData => "SERVER_CREATURE_DATA",
            Self::ServerCreatureLight => "SERVER_CREATURE_LIGHT",
            Self::ServerCreatureOutfit => "SERVER_CREATURE_OUTFIT",
            Self::ServerCreatureSpeed => "SERVER_CREATURE_SPEED",
            Self::ServerCreatureSkull => "SERVER_CREATURE_SKULL",
            Self::ServerCreatureShield => "SERVER_CREATURE_SHIELD",
            Self::ServerCreatureWalkthrough => "SERVER_CREATURE_WALKTHROUGH",
            Self::ServerCreatureSquare => "SERVER_CREATURE_SQUARE",
            Self::ServerPlayerHelpers => "SERVER_PLAYER_HELPERS",
            Self::ServerCreatureType => "SERVER_CREATURE_TYPE",
            Self::ServerEditText => "SERVER_EDIT_TEXT",
            Self::ServerEditList => "SERVER_EDIT_LIST",
            Self::ServerSendGameNews => "SERVER_SEND_GAME_NEWS",
            Self::ServerDepotSearchDetail => "SERVER_DEPOT_SEARCH_DETAIL",
            Self::ServerCloseDepotSearch => "SERVER_CLOSE_DEPOT_SEARCH",
            Self::ServerSendBlessDialog => "SERVER_SEND_BLESS_DIALOG",
            Self::ServerBlessings => "SERVER_BLESSINGS",
            Self::ServerPreset => "SERVER_PRESET",
            Self::ServerPremiumTrigger => "SERVER_PREMIUM_TRIGGER",
            Self::ServerPlayerDataBasic => "SERVER_PLAYER_DATA_BASIC",
            Self::ServerPlayerStats => "SERVER_PLAYER_STATS",
            Self::ServerPlayerSkills => "SERVER_PLAYER_SKILLS",
            Self::ServerPlayerFlags => "SERVER_PLAYER_FLAGS",
            Self::ServerCancelAttack => "SERVER_CANCEL_ATTACK",
            Self::ServerSpellDelay => "SERVER_SPELL_DELAY",
            Self::ServerSpellGroupDelay => "SERVER_SPELL_GROUP_DELAY",
            Self::ServerMultiUseDelay => "SERVER_MULTI_USE_DELAY",
            Self::ServerFightModes => "SERVER_FIGHT_MODES",
            Self::ServerSetStoreDeepLink => "SERVER_SET_STORE_DEEP_LINK",
            Self::ServerSendRestingAreaState => "SERVER_SEND_RESTING_AREA_STATE",
            Self::ServerTalk => "SERVER_TALK",
            Self::ServerChannelsDialog => "SERVER_CHANNELS_DIALOG",
            Self::ServerChannel => "SERVER_CHANNEL",
            Self::ServerOpenPrivateChannel => "SERVER_OPEN_PRIVATE_CHANNEL",
            Self::ServerRuleViolationChannel => "SERVER_RULE_VIOLATION_CHANNEL",
            Self::ServerExperienceTracker => "SERVER_EXPERIENCE_TRACKER",
            Self::ServerRuleViolationCancel => "SERVER_RULE_VIOLATION_CANCEL",
            Self::ServerHighscores => "SERVER_HIGHSCORES",
            Self::ServerCreatePrivateChannel => "SERVER_CREATE_PRIVATE_CHANNEL",
            Self::ServerClosePrivate => "SERVER_CLOSE_PRIVATE",
            Self::ServerTextMessage => "SERVER_TEXT_MESSAGE",
            Self::ServerCancelWalk => "SERVER_CANCEL_WALK",
            Self::ServerWalkWait => "SERVER_WALK_WAIT",
            Self::ServerUnjustifiedStats => "SERVER_UNJUSTIFIED_STATS",
            Self::ServerPvpSituations => "SERVER_PVP_SITUATIONS",
            Self::ServerBestiaryRefreshTracker => "SERVER_BESTIARY_REFRESH_TRACKER",
            Self::ServerSoulSealsWindow => "SERVER_SOUL_SEALS_WINDOW",
            Self::ServerTaskHuntingData => "SERVER_TASK_HUNTING_DATA",
            Self::ServerBosstiaryCooldownTimer => "SERVER_BOSSTIARY_COOLDOWN_TIMER",
            Self::ServerFloorChangeUp => "SERVER_FLOOR_CHANGE_UP",
            Self::ServerFloorChangeDown => "SERVER_FLOOR_CHANGE_DOWN",
            Self::ServerLootContainers => "SERVER_LOOT_CONTAINERS",
            Self::ServerMonkStatus => "SERVER_MONK_STATUS",
            Self::ServerMonsterPodiumWindow => "SERVER_MONSTER_PODIUM_WINDOW",
            Self::ServerCyclopediaHouseAuctionMessage => "SERVER_CYCLOPEDIA_HOUSE_AUCTION_MESSAGE",
            Self::ServerWeaponProficiencyInfo => "SERVER_WEAPON_PROFICIENCY_INFO",
            Self::ServerCyclopediaHousesInfo => "SERVER_CYCLOPEDIA_HOUSES_INFO",
            Self::ServerCyclopediaHouseList => "SERVER_CYCLOPEDIA_HOUSE_LIST",
            Self::ServerChooseOutfit => "SERVER_CHOOSE_OUTFIT",
            Self::ServerUpdateExivaSettings => "SERVER_UPDATE_EXIVA_SETTINGS",
            Self::ServerSendUpdateImpactTracker => "SERVER_SEND_UPDATE_IMPACT_TRACKER",
            Self::ServerSendItemsPrice => "SERVER_SEND_ITEMS_PRICE",
            Self::ServerSendUpdateSupplyTracker => "SERVER_SEND_UPDATE_SUPPLY_TRACKER",
            Self::ServerSendUpdateLootTracker => "SERVER_SEND_UPDATE_LOOT_TRACKER",
            Self::ServerQuestTracker => "SERVER_QUEST_TRACKER",
            Self::ServerKillTracker => "SERVER_KILL_TRACKER",
            Self::ServerVipAdd => "SERVER_VIP_ADD",
            Self::ServerVipState => "SERVER_VIP_STATE",
            Self::ServerVipLogout => "SERVER_VIP_LOGOUT",
            Self::ServerBestiaryRaces => "SERVER_BESTIARY_RACES",
            Self::ServerBestiaryOverview => "SERVER_BESTIARY_OVERVIEW",
            Self::ServerBestiaryMonsterData => "SERVER_BESTIARY_MONSTER_DATA",
            Self::ServerBestiaryCharmsData => "SERVER_BESTIARY_CHARMS_DATA",
            Self::ServerBestiaryEntryChanged => "SERVER_BESTIARY_ENTRY_CHANGED",
            Self::ServerCyclopediaCharacterInfoData => "SERVER_CYCLOPEDIA_CHARACTER_INFO_DATA",
            Self::ServerTutorial => "SERVER_TUTORIAL",
            Self::ServerAddMarker => "SERVER_ADD_MARKER",
            Self::ServerCoinBalance => "SERVER_COIN_BALANCE",
            Self::ServerStoreError => "SERVER_STORE_ERROR",
            Self::ServerRequestPurchaseData => "SERVER_REQUEST_PURCHASE_DATA",
            Self::ServerBosstiaryEntryChanged => "SERVER_BOSSTIARY_ENTRY_CHANGED",
            Self::ServerSendPreyTimeLeft => "SERVER_SEND_PREY_TIME_LEFT",
            Self::ServerSendPreyData => "SERVER_SEND_PREY_DATA",
            Self::ServerSendPreyRerollPrice => "SERVER_SEND_PREY_REROLL_PRICE",
            Self::ServerSendShowDescription => "SERVER_SEND_SHOW_DESCRIPTION",
            Self::ServerSendImbuementWindow => "SERVER_SEND_IMBUEMENT_WINDOW",
            Self::ServerSendCloseImbuementWindow => "SERVER_SEND_CLOSE_IMBUEMENT_WINDOW",
            Self::ServerSendError => "SERVER_SEND_ERROR",
            Self::ServerResourceBalance => "SERVER_RESOURCE_BALANCE",
            Self::ServerTibiaTime => "SERVER_TIBIA_TIME",
            Self::ServerQuestList => "SERVER_QUEST_LIST",
            Self::ServerQuestLine => "SERVER_QUEST_LINE",
            Self::ServerCoinBalanceUpdating => "SERVER_COIN_BALANCE_UPDATING",
            Self::ServerChannelEvent => "SERVER_CHANNEL_EVENT",
            Self::ServerItemInfo => "SERVER_ITEM_INFO",
            Self::ServerPlayerInventory => "SERVER_PLAYER_INVENTORY",
            Self::ServerMarketEnter => "SERVER_MARKET_ENTER",
            Self::ServerMarketLeave => "SERVER_MARKET_LEAVE",
            Self::ServerMarketDetail => "SERVER_MARKET_DETAIL",
            Self::ServerMarketBrowse => "SERVER_MARKET_BROWSE",
            Self::ServerModalDialog => "SERVER_MODAL_DIALOG",
            Self::ServerStore => "SERVER_STORE",
            Self::ServerStoreOffers => "SERVER_STORE_OFFERS",
            Self::ServerStoreTransactionHistory => "SERVER_STORE_TRANSACTION_HISTORY",
            Self::ServerStoreCompletePurchase => "SERVER_STORE_COMPLETE_PURCHASE",
        }
    }
}

impl std::fmt::Display for ServerOpcodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (0x{:02X})", self.name(), *self as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_client_opcode_roundtrip() {
        assert_eq!(
            ClientOpcodes::from_u8(0x0F),
            Some(ClientOpcodes::ClientEnterGame)
        );
        assert_eq!(
            ClientOpcodes::from_u8(0x14),
            Some(ClientOpcodes::ClientQuitGame)
        );
        assert_eq!(
            ClientOpcodes::from_u8(0x96),
            Some(ClientOpcodes::ClientTalk)
        );
        assert_eq!(
            ClientOpcodes::from_u8(0xFF),
            Some(ClientOpcodes::ClientCollectAllReward)
        );
        assert_eq!(ClientOpcodes::from_u8(0x01), None); // gap
    }

    #[test]
    fn test_server_opcode_names() {
        assert_eq!(
            ServerOpcodes::ServerMapDescription.name(),
            "SERVER_MAP_DESCRIPTION"
        );
        assert_eq!(
            ServerOpcodes::ServerPlayerStats.name(),
            "SERVER_PLAYER_STATS"
        );
        assert_eq!(
            format!("{}", ServerOpcodes::ServerPing),
            "SERVER_PING (0x1E)"
        );
    }

    #[test]
    fn test_client_opcode_value() {
        assert_eq!(ClientOpcodes::ClientEnterGame as u8, 0x0F);
        assert_eq!(ClientOpcodes::ClientMoveNorth as u8, 0x65);
        assert_eq!(ClientOpcodes::ClientAttack as u8, 0xA1);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Sessao 34c — Fase 5 unit tests (opcodes coverage)
    // ════════════════════════════════════════════════════════════════════════

    /// Lista canonica de todos os ClientOpcodes mapeados (must mirror match em
    /// `from_u8`). Usada para round-trip exaustivo + verificar que nada e
    /// silenciosamente perdido se uma variante for adicionada/removida.
    fn all_client_opcodes() -> &'static [(u8, ClientOpcodes)] {
        &[
            (0x0A, ClientOpcodes::ClientPendingGame),
            (0x0B, ClientOpcodes::ClientSecondaryLogin),
            (0x0F, ClientOpcodes::ClientEnterGame),
            (0x10, ClientOpcodes::ClientPurchaseSorting),
            (0x14, ClientOpcodes::ClientQuitGame),
            (0x1C, ClientOpcodes::ClientConnectionPingBack),
            (0x1D, ClientOpcodes::ClientPing),
            (0x1E, ClientOpcodes::ClientPingBack),
            (0x1F, ClientOpcodes::ClientPerformanceMetrics),
            (0x28, ClientOpcodes::ClientStashAction),
            (0x29, ClientOpcodes::ClientDepotSearchRetrieve),
            (0x2A, ClientOpcodes::ClientCyclopediaMonsterTracker),
            (0x2B, ClientOpcodes::ClientPartyAnalyzerAction),
            (0x2C, ClientOpcodes::ClientTeamFinderAssemble),
            (0x2D, ClientOpcodes::ClientTeamFinderJoin),
            (0x2E, ClientOpcodes::ClientSetClientOptions),
            (0x32, ClientOpcodes::ClientExtendedOpcode),
            (0x38, ClientOpcodes::ClientPlayerTyping),
            (0x44, ClientOpcodes::ClientVerification),
            (0x5F, ClientOpcodes::ClientTaskBoard),
            (0x60, ClientOpcodes::ClientImbuementDurations),
            (0x61, ClientOpcodes::ClientOpenWheel),
            (0x62, ClientOpcodes::ClientSaveWheel),
            (0x64, ClientOpcodes::ClientAutoWalk),
            (0x65, ClientOpcodes::ClientMoveNorth),
            (0x66, ClientOpcodes::ClientMoveEast),
            (0x67, ClientOpcodes::ClientMoveSouth),
            (0x68, ClientOpcodes::ClientMoveWest),
            (0x69, ClientOpcodes::ClientStop),
            (0x6A, ClientOpcodes::ClientMoveNorthEast),
            (0x6B, ClientOpcodes::ClientMoveSouthEast),
            (0x6C, ClientOpcodes::ClientMoveSouthWest),
            (0x6D, ClientOpcodes::ClientMoveNorthWest),
            (0x6E, ClientOpcodes::ClientTutorialChangeVocation),
            (0x6F, ClientOpcodes::ClientTurnNorth),
            (0x70, ClientOpcodes::ClientTurnEast),
            (0x71, ClientOpcodes::ClientTurnSouth),
            (0x72, ClientOpcodes::ClientTurnWest),
            (0x73, ClientOpcodes::ClientTeleport),
            (0x74, ClientOpcodes::ClientStartOfflineTraining),
            (0x75, ClientOpcodes::ClientContainerFilters),
            (0x76, ClientOpcodes::ClientCharacterTradeConfigAction),
            (0x77, ClientOpcodes::ClientEquipItem),
            (0x78, ClientOpcodes::ClientMoveItem),
            (0x79, ClientOpcodes::ClientInspectNpcTrade),
            (0x7A, ClientOpcodes::ClientBuyItem),
            (0x7B, ClientOpcodes::ClientSellItem),
            (0x7C, ClientOpcodes::ClientCloseNpcTrade),
            (0x7D, ClientOpcodes::ClientRequestTrade),
            (0x7E, ClientOpcodes::ClientInspectTrade),
            (0x7F, ClientOpcodes::ClientAcceptTrade),
            (0x80, ClientOpcodes::ClientRejectTrade),
            (0x81, ClientOpcodes::ClientFriendSystemAction),
            (0x82, ClientOpcodes::ClientUseItem),
            (0x83, ClientOpcodes::ClientUseItemWith),
            (0x84, ClientOpcodes::ClientUseOnCreature),
            (0x85, ClientOpcodes::ClientRotateItem),
            (0x86, ClientOpcodes::ClientConfigureShowoffSocket),
            (0x87, ClientOpcodes::ClientCloseContainer),
            (0x88, ClientOpcodes::ClientUpContainer),
            (0x89, ClientOpcodes::ClientEditText),
            (0x8A, ClientOpcodes::ClientEditList),
            (0x8B, ClientOpcodes::ClientToggleWrapState),
            (0x8C, ClientOpcodes::ClientLook),
            (0x8D, ClientOpcodes::ClientLookCreature),
            (0x8E, ClientOpcodes::ClientJoinAggression),
            (0x8F, ClientOpcodes::ClientQuickLoot),
            (0x90, ClientOpcodes::ClientLootContainer),
            (0x91, ClientOpcodes::ClientQuickLootBlackWhitelist),
            (0x92, ClientOpcodes::ClientCyclopediaMapRequest),
            (0x93, ClientOpcodes::ClientCloseDepotSearch),
            (0x94, ClientOpcodes::ClientDepotSearchType),
            (0x95, ClientOpcodes::ClientOpenParentContainer),
            (0x96, ClientOpcodes::ClientTalk),
            (0x97, ClientOpcodes::ClientRequestChannels),
            (0x98, ClientOpcodes::ClientJoinChannel),
            (0x99, ClientOpcodes::ClientLeaveChannel),
            (0x9A, ClientOpcodes::ClientPrivateChannel),
            (0x9B, ClientOpcodes::ClientGuildMessage),
            (0x9C, ClientOpcodes::ClientEditGuildMessage),
            (0x9D, ClientOpcodes::ClientGetTextForReport),
            (0x9E, ClientOpcodes::ClientCloseNpcChannel),
            (0x9F, ClientOpcodes::ClientSetMonsterPodium),
            (0xA0, ClientOpcodes::ClientSetTactics),
            (0xA1, ClientOpcodes::ClientAttack),
            (0xA2, ClientOpcodes::ClientFollow),
            (0xA3, ClientOpcodes::ClientInviteToParty),
            (0xA4, ClientOpcodes::ClientJoinParty),
            (0xA5, ClientOpcodes::ClientRevokeInvitation),
            (0xA6, ClientOpcodes::ClientPassLeadership),
            (0xA7, ClientOpcodes::ClientLeaveParty),
            (0xA8, ClientOpcodes::ClientShareExperience),
            (0xA9, ClientOpcodes::ClientDisbandParty),
            (0xAA, ClientOpcodes::ClientOpenOwnChannel),
            (0xAB, ClientOpcodes::ClientInviteToChannel),
            (0xAC, ClientOpcodes::ClientExcludeFromChannel),
            (0xAD, ClientOpcodes::ClientCyclopediaHouseAction),
            (0xAE, ClientOpcodes::ClientBosstiaryRequest),
            (0xAF, ClientOpcodes::ClientBosstiarySlots),
            (0xB0, ClientOpcodes::ClientBosstiarySlotAction),
            (0xB1, ClientOpcodes::ClientHighscores),
            (0xB2, ClientOpcodes::ClientImbuementWindow),
            (0xB3, ClientOpcodes::ClientWeaponProficiency),
            (0xBA, ClientOpcodes::ClientSoulSealsFight),
            (0xBE, ClientOpcodes::ClientCancelAttackAndFollow),
            (0xBF, ClientOpcodes::ClientForgeEnter),
            (0xC0, ClientOpcodes::ClientForgeBrowseHistory),
            (0xC1, ClientOpcodes::ClientOperationSystemInfo),
            (0xC2, ClientOpcodes::ClientBossDifficultySelection),
            (0xC3, ClientOpcodes::ClientClaimTournamentReward),
            (0xC4, ClientOpcodes::ClientTournamentInformation),
            (0xC6, ClientOpcodes::ClientSubscribeToUpdates),
            (0xC7, ClientOpcodes::ClientTournamentLeaderboard),
            (0xC8, ClientOpcodes::ClientSelectSpellAim),
            (0xC9, ClientOpcodes::ClientGetTransactionDetails),
            (0xCA, ClientOpcodes::ClientUpdateExivaOptions),
            (0xCB, ClientOpcodes::ClientBrowseField),
            (0xCC, ClientOpcodes::ClientSeekInContainer),
            (0xCD, ClientOpcodes::ClientInspectObject),
            (0xCE, ClientOpcodes::ClientInspectPlayer),
            (0xCF, ClientOpcodes::ClientBlessingsDialog),
            (0xD0, ClientOpcodes::ClientTrackQuest),
            (0xD1, ClientOpcodes::ClientMarketStatistics),
            (0xD2, ClientOpcodes::ClientRequestOutfit),
            (0xD3, ClientOpcodes::ClientSetOutfit),
            (0xD4, ClientOpcodes::ClientMount),
            (0xD5, ClientOpcodes::ClientApplyImbuement),
            (0xD6, ClientOpcodes::ClientClearImbuement),
            (0xD7, ClientOpcodes::ClientCloseImbuementWindow),
            (0xD8, ClientOpcodes::ClientOpenRewardWall),
            (0xD9, ClientOpcodes::ClientDailyRewardHistory),
            (0xDA, ClientOpcodes::ClientCollectDailyReward),
            (0xDB, ClientOpcodes::ClientCyclopediaMapAction),
            (0xDC, ClientOpcodes::ClientVipAdd),
            (0xDD, ClientOpcodes::ClientVipRemove),
            (0xDE, ClientOpcodes::ClientVipEdit),
            (0xDF, ClientOpcodes::ClientVipGroupAction),
            (0xE0, ClientOpcodes::ClientMarkGameNewsAsRead),
            (0xE1, ClientOpcodes::ClientBestiaryRaces),
            (0xE2, ClientOpcodes::ClientBestiaryOverview),
            (0xE3, ClientOpcodes::ClientBestiarySearch),
            (0xE4, ClientOpcodes::ClientCyclopediaBuyCharm),
            (0xE5, ClientOpcodes::ClientCyclopediaCharacterInfo),
            (0xE6, ClientOpcodes::ClientBugReport),
            (0xE7, ClientOpcodes::ClientWheelGemAction),
            (0xE8, ClientOpcodes::ClientGetOfferDescription),
            (0xE9, ClientOpcodes::ClientStoreEvent),
            (0xEA, ClientOpcodes::ClientFeatureEvent),
            (0xEB, ClientOpcodes::ClientPreyAction),
            (0xEC, ClientOpcodes::ClientSetHirelingName),
            (0xED, ClientOpcodes::ClientResourceBalance),
            (0xEE, ClientOpcodes::ClientGreet),
            (0xEF, ClientOpcodes::ClientTransferCurrency),
            (0xF0, ClientOpcodes::ClientGetQuestLog),
            (0xF1, ClientOpcodes::ClientGetQuestLine),
            (0xF2, ClientOpcodes::ClientRuleViolationReport),
            (0xF3, ClientOpcodes::ClientGetObjectInfo),
            (0xF4, ClientOpcodes::ClientMarketLeave),
            (0xF5, ClientOpcodes::ClientMarketBrowse),
            (0xF6, ClientOpcodes::ClientMarketCreate),
            (0xF7, ClientOpcodes::ClientMarketCancel),
            (0xF8, ClientOpcodes::ClientMarketAccept),
            (0xF9, ClientOpcodes::ClientAnswerModalDialog),
            (0xFA, ClientOpcodes::ClientOpenStore),
            (0xFB, ClientOpcodes::ClientRequestStoreOffers),
            (0xFC, ClientOpcodes::ClientBuyStoreOffer),
            (0xFD, ClientOpcodes::ClientOpenTransactionHistory),
            (0xFE, ClientOpcodes::ClientGetTransactionHistory),
            (0xFF, ClientOpcodes::ClientCollectAllReward),
        ]
    }

    #[test]
    fn client_opcode_roundtrip_exhaustive() {
        // Para cada variante mapeada: from_u8(repr) == Some(variant) && variant as u8 == repr
        for &(byte, variant) in all_client_opcodes() {
            assert_eq!(
                ClientOpcodes::from_u8(byte),
                Some(variant),
                "from_u8(0x{byte:02X}) deveria devolver {variant:?}"
            );
            assert_eq!(
                variant as u8, byte,
                "variant {variant:?} deveria serializar como 0x{byte:02X}"
            );
        }
    }

    #[test]
    fn client_opcode_count_matches_protocol_spec() {
        // 158 opcodes mapeados (161 entradas no enum -> mas Cipsoft tem gaps).
        // Sentinel: se alguem adiciona/remove sem atualizar o teste, falha aqui.
        assert_eq!(
            all_client_opcodes().len(),
            169,
            "Adicionou/removeu opcode? atualize all_client_opcodes() e este sentinel."
        );
    }

    #[test]
    fn client_opcode_full_byte_space_known_vs_unknown() {
        // Varre 0..=0xFF: cada byte deve ser known (na lista) OU unknown (None).
        // Verifica que nao ha "buracos silenciosos" em from_u8 (ex: variante
        // existe no enum mas falta no match).
        let known: std::collections::HashSet<u8> =
            all_client_opcodes().iter().map(|(b, _)| *b).collect();
        for b in 0u8..=0xFF {
            let result = ClientOpcodes::from_u8(b);
            if known.contains(&b) {
                assert!(
                    result.is_some(),
                    "0x{b:02X} esta na lista canonica mas from_u8 devolveu None"
                );
            } else {
                assert!(
                    result.is_none(),
                    "0x{b:02X} NAO esta na lista canonica mas from_u8 devolveu Some({result:?})"
                );
            }
        }
    }

    #[test]
    fn client_opcode_known_gaps_return_none() {
        // Gaps especificos da spec Cipsoft que sabidamente nao existem.
        let gaps = [
            0x00, 0x01, 0x02, 0x09, 0x0C, 0x0D, 0x0E, // pre-pending region
            0x11, 0x12, 0x13, // 0x14 = quit, 0x15 = nothing
            0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, // 0x1C-0x1F sao o cluster ping
            0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, // 0x28+ stash etc.
            0x2F, 0x30, 0x31, // 0x32 = extended
            0x33, 0x34, 0x35, 0x36, 0x37, // 0x38 = typing
            0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43,
            0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F,
            0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
            0x5B, 0x5C, 0x5D, 0x5E, // 0x5F = task board
            0x63, // 0x64 = autowalk (0x74 agora mapeado para ClientStartOfflineTraining)
            0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, // 0xBA = soul seals
            0xBB, 0xBC, 0xBD, // 0xBE = cancel atk
            0xC5, // 0xC6 = subscribe
        ];
        for b in gaps {
            assert_eq!(
                ClientOpcodes::from_u8(b),
                None,
                "gap 0x{b:02X} deveria devolver None"
            );
        }
    }

    #[test]
    fn client_opcode_walk_cluster() {
        // 0x65-0x68 cardinais, 0x6A-0x6D diagonais, 0x69 stop.
        assert_eq!(ClientOpcodes::from_u8(0x65), Some(ClientOpcodes::ClientMoveNorth));
        assert_eq!(ClientOpcodes::from_u8(0x66), Some(ClientOpcodes::ClientMoveEast));
        assert_eq!(ClientOpcodes::from_u8(0x67), Some(ClientOpcodes::ClientMoveSouth));
        assert_eq!(ClientOpcodes::from_u8(0x68), Some(ClientOpcodes::ClientMoveWest));
        assert_eq!(ClientOpcodes::from_u8(0x69), Some(ClientOpcodes::ClientStop));
        assert_eq!(ClientOpcodes::from_u8(0x6A), Some(ClientOpcodes::ClientMoveNorthEast));
        assert_eq!(ClientOpcodes::from_u8(0x6B), Some(ClientOpcodes::ClientMoveSouthEast));
        assert_eq!(ClientOpcodes::from_u8(0x6C), Some(ClientOpcodes::ClientMoveSouthWest));
        assert_eq!(ClientOpcodes::from_u8(0x6D), Some(ClientOpcodes::ClientMoveNorthWest));
    }

    #[test]
    fn client_opcode_turn_cluster() {
        assert_eq!(ClientOpcodes::from_u8(0x6F), Some(ClientOpcodes::ClientTurnNorth));
        assert_eq!(ClientOpcodes::from_u8(0x70), Some(ClientOpcodes::ClientTurnEast));
        assert_eq!(ClientOpcodes::from_u8(0x71), Some(ClientOpcodes::ClientTurnSouth));
        assert_eq!(ClientOpcodes::from_u8(0x72), Some(ClientOpcodes::ClientTurnWest));
    }

    #[test]
    fn client_opcode_combat_cluster() {
        // 0xA0 set tactics, 0xA1 attack, 0xA2 follow, 0xBE cancel attack/follow.
        assert_eq!(ClientOpcodes::from_u8(0xA0), Some(ClientOpcodes::ClientSetTactics));
        assert_eq!(ClientOpcodes::from_u8(0xA1), Some(ClientOpcodes::ClientAttack));
        assert_eq!(ClientOpcodes::from_u8(0xA2), Some(ClientOpcodes::ClientFollow));
        assert_eq!(ClientOpcodes::from_u8(0xBE), Some(ClientOpcodes::ClientCancelAttackAndFollow));
    }

    #[test]
    fn client_opcode_party_cluster() {
        // 0xA3-0xA9 todo party flow.
        for (b, expected) in [
            (0xA3, ClientOpcodes::ClientInviteToParty),
            (0xA4, ClientOpcodes::ClientJoinParty),
            (0xA5, ClientOpcodes::ClientRevokeInvitation),
            (0xA6, ClientOpcodes::ClientPassLeadership),
            (0xA7, ClientOpcodes::ClientLeaveParty),
            (0xA8, ClientOpcodes::ClientShareExperience),
            (0xA9, ClientOpcodes::ClientDisbandParty),
        ] {
            assert_eq!(ClientOpcodes::from_u8(b), Some(expected));
        }
    }

    #[test]
    fn client_opcode_chat_cluster() {
        // 0x96 say, 0x97 channels list, 0x98/0x99 join/leave, 0x9A private.
        assert_eq!(ClientOpcodes::from_u8(0x96), Some(ClientOpcodes::ClientTalk));
        assert_eq!(ClientOpcodes::from_u8(0x97), Some(ClientOpcodes::ClientRequestChannels));
        assert_eq!(ClientOpcodes::from_u8(0x98), Some(ClientOpcodes::ClientJoinChannel));
        assert_eq!(ClientOpcodes::from_u8(0x99), Some(ClientOpcodes::ClientLeaveChannel));
        assert_eq!(ClientOpcodes::from_u8(0x9A), Some(ClientOpcodes::ClientPrivateChannel));
    }

    #[test]
    fn client_opcode_market_cluster() {
        // 0xF4-0xF8 market operations.
        assert_eq!(ClientOpcodes::from_u8(0xF4), Some(ClientOpcodes::ClientMarketLeave));
        assert_eq!(ClientOpcodes::from_u8(0xF5), Some(ClientOpcodes::ClientMarketBrowse));
        assert_eq!(ClientOpcodes::from_u8(0xF6), Some(ClientOpcodes::ClientMarketCreate));
        assert_eq!(ClientOpcodes::from_u8(0xF7), Some(ClientOpcodes::ClientMarketCancel));
        assert_eq!(ClientOpcodes::from_u8(0xF8), Some(ClientOpcodes::ClientMarketAccept));
    }

    #[test]
    fn client_opcode_store_cluster() {
        // 0xFA-0xFE store/transactions.
        assert_eq!(ClientOpcodes::from_u8(0xFA), Some(ClientOpcodes::ClientOpenStore));
        assert_eq!(ClientOpcodes::from_u8(0xFB), Some(ClientOpcodes::ClientRequestStoreOffers));
        assert_eq!(ClientOpcodes::from_u8(0xFC), Some(ClientOpcodes::ClientBuyStoreOffer));
        assert_eq!(ClientOpcodes::from_u8(0xFD), Some(ClientOpcodes::ClientOpenTransactionHistory));
        assert_eq!(ClientOpcodes::from_u8(0xFE), Some(ClientOpcodes::ClientGetTransactionHistory));
    }

    #[test]
    fn client_opcode_vip_cluster() {
        // 0xDC-0xDF VIP operations.
        assert_eq!(ClientOpcodes::from_u8(0xDC), Some(ClientOpcodes::ClientVipAdd));
        assert_eq!(ClientOpcodes::from_u8(0xDD), Some(ClientOpcodes::ClientVipRemove));
        assert_eq!(ClientOpcodes::from_u8(0xDE), Some(ClientOpcodes::ClientVipEdit));
        assert_eq!(ClientOpcodes::from_u8(0xDF), Some(ClientOpcodes::ClientVipGroupAction));
    }

    #[test]
    fn client_opcode_imbuement_cluster() {
        assert_eq!(ClientOpcodes::from_u8(0xB2), Some(ClientOpcodes::ClientImbuementWindow));
        assert_eq!(ClientOpcodes::from_u8(0xD5), Some(ClientOpcodes::ClientApplyImbuement));
        assert_eq!(ClientOpcodes::from_u8(0xD6), Some(ClientOpcodes::ClientClearImbuement));
        assert_eq!(ClientOpcodes::from_u8(0xD7), Some(ClientOpcodes::ClientCloseImbuementWindow));
    }

    #[test]
    fn client_opcode_outfit_cluster() {
        assert_eq!(ClientOpcodes::from_u8(0xD2), Some(ClientOpcodes::ClientRequestOutfit));
        assert_eq!(ClientOpcodes::from_u8(0xD3), Some(ClientOpcodes::ClientSetOutfit));
        assert_eq!(ClientOpcodes::from_u8(0xD4), Some(ClientOpcodes::ClientMount));
    }

    #[test]
    fn client_opcode_quick_loot_cluster() {
        // 0x8F single quickloot, 0x90 loot container, 0x91 black/whitelist.
        assert_eq!(ClientOpcodes::from_u8(0x8F), Some(ClientOpcodes::ClientQuickLoot));
        assert_eq!(ClientOpcodes::from_u8(0x90), Some(ClientOpcodes::ClientLootContainer));
        assert_eq!(ClientOpcodes::from_u8(0x91), Some(ClientOpcodes::ClientQuickLootBlackWhitelist));
    }

    #[test]
    fn client_opcode_extreme_values() {
        // 0x00 e 0xFF (extremos do byte space).
        assert_eq!(ClientOpcodes::from_u8(0x00), None);
        assert_eq!(
            ClientOpcodes::from_u8(0xFF),
            Some(ClientOpcodes::ClientCollectAllReward)
        );
        // 0x0A e o menor valor mapeado.
        assert_eq!(
            ClientOpcodes::from_u8(0x0A),
            Some(ClientOpcodes::ClientPendingGame)
        );
    }

    #[test]
    fn client_opcode_name_format_is_screaming_snake() {
        // Sanity: nome deve estar em SCREAMING_SNAKE_CASE para todos.
        for &(_, variant) in all_client_opcodes() {
            let name = variant.name();
            assert!(name.starts_with("CLIENT_"), "{name} deve comecar com CLIENT_");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()),
                "{name} contem caracteres invalidos (esperado SCREAMING_SNAKE_CASE)"
            );
            assert!(!name.is_empty(), "name vazio para {variant:?}");
        }
    }

    #[test]
    fn client_opcode_display_format() {
        // Display = "<NAME> (0xXX)".
        let s = format!("{}", ClientOpcodes::ClientAttack);
        assert_eq!(s, "CLIENT_ATTACK (0xA1)");
        let s = format!("{}", ClientOpcodes::ClientPing);
        assert_eq!(s, "CLIENT_PING (0x1D)");
        let s = format!("{}", ClientOpcodes::ClientCollectAllReward);
        assert_eq!(s, "CLIENT_COLLECT_ALL_REWARD (0xFF)");
    }

    #[test]
    fn client_opcode_copy_eq_hash_traits() {
        // Verifica que os traits derivados funcionam (serao usados em HashSets/maps).
        let a = ClientOpcodes::ClientAttack;
        let b = a; // Copy
        assert_eq!(a, b); // PartialEq
        let mut set = std::collections::HashSet::new();
        set.insert(a);
        assert!(set.contains(&b)); // Hash
    }

    // ── ServerOpcodes coverage ────────────────────────────────────────────

    #[test]
    fn server_opcode_values_match_protocol() {
        // Sanity sobre alguns S2C opcodes criticos.
        assert_eq!(ServerOpcodes::ServerLoginOrPendingState as u8, 0x0A);
        assert_eq!(ServerOpcodes::ServerEnterGame as u8, 0x0F);
        assert_eq!(ServerOpcodes::ServerMapDescription as u8, 0x64);
        assert_eq!(ServerOpcodes::ServerPlayerStats as u8, 0xA0);
        assert_eq!(ServerOpcodes::ServerTextMessage as u8, 0xB4);
        assert_eq!(ServerOpcodes::ServerStoreCompletePurchase as u8, 0xFE);
    }

    #[test]
    fn server_opcode_names_screaming_snake() {
        // Sample alguns para verificar consistencia (Display + name).
        let samples = [
            (ServerOpcodes::ServerLoginOrPendingState, "SERVER_LOGIN_OR_PENDING_STATE"),
            (ServerOpcodes::ServerMapDescription, "SERVER_MAP_DESCRIPTION"),
            (ServerOpcodes::ServerPlayerStats, "SERVER_PLAYER_STATS"),
            (ServerOpcodes::ServerTextMessage, "SERVER_TEXT_MESSAGE"),
            (ServerOpcodes::ServerStore, "SERVER_STORE"),
        ];
        for (op, expected) in samples {
            assert_eq!(op.name(), expected);
            assert!(format!("{}", op).contains(expected));
        }
    }

    #[test]
    fn server_opcode_display_format() {
        let s = format!("{}", ServerOpcodes::ServerPing);
        assert_eq!(s, "SERVER_PING (0x1E)");
        let s = format!("{}", ServerOpcodes::ServerEnterGame);
        assert_eq!(s, "SERVER_ENTER_GAME (0x0F)");
    }

    #[test]
    fn server_opcode_copy_eq_hash_traits() {
        let a = ServerOpcodes::ServerPlayerStats;
        let b = a;
        assert_eq!(a, b);
        let mut set = std::collections::HashSet::new();
        set.insert(a);
        assert!(set.contains(&b));
    }

    // ── Fase 9r: ampliacao de coverage ─────────────────────────────────

    #[test]
    fn client_opcode_pending_login_cluster() {
        // 0x0A pending, 0x0B secondary login, 0x0F enter game.
        assert_eq!(ClientOpcodes::from_u8(0x0A), Some(ClientOpcodes::ClientPendingGame));
        assert_eq!(ClientOpcodes::from_u8(0x0B), Some(ClientOpcodes::ClientSecondaryLogin));
        assert_eq!(ClientOpcodes::from_u8(0x0F), Some(ClientOpcodes::ClientEnterGame));
    }

    #[test]
    fn client_opcode_ping_cluster() {
        // 0x1C-0x1F ping operations.
        assert_eq!(ClientOpcodes::from_u8(0x1C), Some(ClientOpcodes::ClientConnectionPingBack));
        assert_eq!(ClientOpcodes::from_u8(0x1D), Some(ClientOpcodes::ClientPing));
        assert_eq!(ClientOpcodes::from_u8(0x1E), Some(ClientOpcodes::ClientPingBack));
        assert_eq!(ClientOpcodes::from_u8(0x1F), Some(ClientOpcodes::ClientPerformanceMetrics));
    }

    #[test]
    fn client_opcode_npc_trade_cluster() {
        // 0x79-0x7C NPC trade ops.
        assert_eq!(ClientOpcodes::from_u8(0x79), Some(ClientOpcodes::ClientInspectNpcTrade));
        assert_eq!(ClientOpcodes::from_u8(0x7A), Some(ClientOpcodes::ClientBuyItem));
        assert_eq!(ClientOpcodes::from_u8(0x7B), Some(ClientOpcodes::ClientSellItem));
        assert_eq!(ClientOpcodes::from_u8(0x7C), Some(ClientOpcodes::ClientCloseNpcTrade));
    }

    #[test]
    fn client_opcode_player_trade_cluster() {
        // 0x7D-0x80 player trade ops.
        assert_eq!(ClientOpcodes::from_u8(0x7D), Some(ClientOpcodes::ClientRequestTrade));
        assert_eq!(ClientOpcodes::from_u8(0x7E), Some(ClientOpcodes::ClientInspectTrade));
        assert_eq!(ClientOpcodes::from_u8(0x7F), Some(ClientOpcodes::ClientAcceptTrade));
        assert_eq!(ClientOpcodes::from_u8(0x80), Some(ClientOpcodes::ClientRejectTrade));
    }

    #[test]
    fn client_opcode_use_cluster() {
        // 0x82 use, 0x83 use with, 0x84 use on creature.
        assert_eq!(ClientOpcodes::from_u8(0x82), Some(ClientOpcodes::ClientUseItem));
        assert_eq!(ClientOpcodes::from_u8(0x83), Some(ClientOpcodes::ClientUseItemWith));
        assert_eq!(ClientOpcodes::from_u8(0x84), Some(ClientOpcodes::ClientUseOnCreature));
    }

    #[test]
    fn client_opcode_container_cluster() {
        // 0x87 close, 0x88 up parent, 0x95 open parent, 0xCC seek.
        assert_eq!(ClientOpcodes::from_u8(0x87), Some(ClientOpcodes::ClientCloseContainer));
        assert_eq!(ClientOpcodes::from_u8(0x88), Some(ClientOpcodes::ClientUpContainer));
        assert_eq!(ClientOpcodes::from_u8(0x95), Some(ClientOpcodes::ClientOpenParentContainer));
        assert_eq!(ClientOpcodes::from_u8(0xCC), Some(ClientOpcodes::ClientSeekInContainer));
    }

    #[test]
    fn client_opcode_depot_search_cluster() {
        // 0x29 retrieve, 0x92 open, 0x93 close, 0x94 type.
        assert_eq!(ClientOpcodes::from_u8(0x29), Some(ClientOpcodes::ClientDepotSearchRetrieve));
        assert_eq!(ClientOpcodes::from_u8(0x92), Some(ClientOpcodes::ClientCyclopediaMapRequest));
        assert_eq!(ClientOpcodes::from_u8(0x93), Some(ClientOpcodes::ClientCloseDepotSearch));
        assert_eq!(ClientOpcodes::from_u8(0x94), Some(ClientOpcodes::ClientDepotSearchType));
    }

    #[test]
    fn client_opcode_inspect_cluster() {
        // 0xCD inspect object, 0xCE inspect player.
        assert_eq!(ClientOpcodes::from_u8(0xCD), Some(ClientOpcodes::ClientInspectObject));
        assert_eq!(ClientOpcodes::from_u8(0xCE), Some(ClientOpcodes::ClientInspectPlayer));
    }

    #[test]
    fn client_opcode_daily_reward_cluster() {
        // 0xD8-0xDA daily reward.
        assert_eq!(ClientOpcodes::from_u8(0xD8), Some(ClientOpcodes::ClientOpenRewardWall));
        assert_eq!(ClientOpcodes::from_u8(0xD9), Some(ClientOpcodes::ClientDailyRewardHistory));
        assert_eq!(ClientOpcodes::from_u8(0xDA), Some(ClientOpcodes::ClientCollectDailyReward));
    }

    #[test]
    fn client_opcode_bestiary_cluster() {
        // 0xE1-0xE4 bestiary + buy charm.
        assert_eq!(ClientOpcodes::from_u8(0xE1), Some(ClientOpcodes::ClientBestiaryRaces));
        assert_eq!(ClientOpcodes::from_u8(0xE2), Some(ClientOpcodes::ClientBestiaryOverview));
        assert_eq!(ClientOpcodes::from_u8(0xE3), Some(ClientOpcodes::ClientBestiarySearch));
        assert_eq!(ClientOpcodes::from_u8(0xE4), Some(ClientOpcodes::ClientCyclopediaBuyCharm));
    }

    #[test]
    fn client_opcode_bosstiary_cluster() {
        // 0xAE-0xB0 bosstiary.
        assert_eq!(ClientOpcodes::from_u8(0xAE), Some(ClientOpcodes::ClientBosstiaryRequest));
        assert_eq!(ClientOpcodes::from_u8(0xAF), Some(ClientOpcodes::ClientBosstiarySlots));
        assert_eq!(ClientOpcodes::from_u8(0xB0), Some(ClientOpcodes::ClientBosstiarySlotAction));
    }

    #[test]
    fn client_opcode_quest_cluster() {
        // 0xD0 track, 0xF0 log, 0xF1 line.
        assert_eq!(ClientOpcodes::from_u8(0xD0), Some(ClientOpcodes::ClientTrackQuest));
        assert_eq!(ClientOpcodes::from_u8(0xF0), Some(ClientOpcodes::ClientGetQuestLog));
        assert_eq!(ClientOpcodes::from_u8(0xF1), Some(ClientOpcodes::ClientGetQuestLine));
    }

    #[test]
    fn client_opcode_forge_cluster() {
        // 0xBF, 0xC0 forge.
        assert_eq!(ClientOpcodes::from_u8(0xBF), Some(ClientOpcodes::ClientForgeEnter));
        assert_eq!(ClientOpcodes::from_u8(0xC0), Some(ClientOpcodes::ClientForgeBrowseHistory));
    }

    #[test]
    fn client_opcode_distinct_no_two_share_byte() {
        // Property: cada byte mapeia para exatamente um variant (bijetiva no domínio).
        let mut seen: std::collections::HashMap<u8, ClientOpcodes> = std::collections::HashMap::new();
        for &(byte, op) in all_client_opcodes() {
            assert!(
                !seen.contains_key(&byte),
                "byte 0x{byte:02X} mapeado por {:?} e {:?}",
                seen.get(&byte),
                op
            );
            seen.insert(byte, op);
        }
    }

    #[test]
    fn client_opcode_all_distinct_no_two_share_variant() {
        // Property: cada variant ocorre uma unica vez.
        let mut seen: std::collections::HashSet<ClientOpcodes> = std::collections::HashSet::new();
        for &(_, op) in all_client_opcodes() {
            assert!(seen.insert(op), "variant {op:?} listada duas vezes");
        }
    }

    // ── ServerOpcodes — coverage adicional ────────────────────────────

    #[test]
    fn server_opcode_login_cluster_values() {
        assert_eq!(ServerOpcodes::ServerLoginOrPendingState as u8, 0x0A);
        assert_eq!(ServerOpcodes::ServerGmActions as u8, 0x0B);
        assert_eq!(ServerOpcodes::ServerEnterGame as u8, 0x0F);
        assert_eq!(ServerOpcodes::ServerLoginError as u8, 0x14);
        assert_eq!(ServerOpcodes::ServerFyiBox as u8, 0x15);
        assert_eq!(ServerOpcodes::ServerLoginWait as u8, 0x16);
        assert_eq!(ServerOpcodes::ServerLoginSuccess as u8, 0x17);
    }

    #[test]
    fn server_opcode_session_end_value() {
        assert_eq!(ServerOpcodes::ServerSessionEnd as u8, 0x18);
    }

    #[test]
    fn server_opcode_ping_cluster_values() {
        assert_eq!(ServerOpcodes::ServerPingBack as u8, 0x1D);
        assert_eq!(ServerOpcodes::ServerPing as u8, 0x1E);
        assert_eq!(ServerOpcodes::ServerLoginChallenge as u8, 0x1F);
    }

    #[test]
    fn server_opcode_map_move_cluster_values() {
        // Map moves devem ser consecutivos.
        let n = ServerOpcodes::ServerMapMoveNorth as u8;
        let e = ServerOpcodes::ServerMapMoveEast as u8;
        let s = ServerOpcodes::ServerMapMoveSouth as u8;
        let w = ServerOpcodes::ServerMapMoveWest as u8;
        assert_eq!(e, n + 1);
        assert_eq!(s, n + 2);
        assert_eq!(w, n + 3);
    }

    #[test]
    fn server_opcode_market_cluster_values() {
        assert_eq!(ServerOpcodes::ServerMarketEnter as u8, 0xF6);
        assert_eq!(ServerOpcodes::ServerMarketLeave as u8, 0xF7);
        assert_eq!(ServerOpcodes::ServerMarketDetail as u8, 0xF8);
        assert_eq!(ServerOpcodes::ServerMarketBrowse as u8, 0xF9);
    }

    #[test]
    fn server_opcode_store_cluster_values() {
        assert_eq!(ServerOpcodes::ServerStore as u8, 0xFB);
        assert_eq!(ServerOpcodes::ServerStoreOffers as u8, 0xFC);
        assert_eq!(ServerOpcodes::ServerStoreTransactionHistory as u8, 0xFD);
        assert_eq!(ServerOpcodes::ServerStoreCompletePurchase as u8, 0xFE);
    }

    #[test]
    fn server_opcode_creature_update_cluster() {
        // 0x8C creature update info, 0x8D light, 0x8E outfit, 0x8F speed,
        // 0x90 skull, 0x91 shield. Verifica os valores documentados.
        assert_eq!(ServerOpcodes::ServerCreatureLight as u8, 0x8D);
        assert_eq!(ServerOpcodes::ServerCreatureOutfit as u8, 0x8E);
        assert_eq!(ServerOpcodes::ServerCreatureSpeed as u8, 0x8F);
        assert_eq!(ServerOpcodes::ServerCreatureSkull as u8, 0x90);
        assert_eq!(ServerOpcodes::ServerCreatureShield as u8, 0x91);
    }

    #[test]
    fn server_opcode_text_message_value_b4() {
        // Valor classico do TextMessage (filtro de noise no test_harness).
        assert_eq!(ServerOpcodes::ServerTextMessage as u8, 0xB4);
    }

    #[test]
    fn server_opcode_extended_value_32() {
        assert_eq!(ServerOpcodes::ServerExtendedOpcode as u8, 0x32);
    }

    #[test]
    fn server_opcode_partial_eq_distinct_variants() {
        // Sanity sobre variantes diferentes.
        assert_ne!(ServerOpcodes::ServerPing, ServerOpcodes::ServerPingBack);
        assert_ne!(ServerOpcodes::ServerStore, ServerOpcodes::ServerStoreOffers);
        assert_ne!(ServerOpcodes::ServerLoginError, ServerOpcodes::ServerLoginSuccess);
    }

    #[test]
    fn server_opcode_name_starts_with_server_prefix() {
        // Sample varios; todos deveriam comecar com SERVER_.
        let samples = [
            ServerOpcodes::ServerLoginOrPendingState,
            ServerOpcodes::ServerEnterGame,
            ServerOpcodes::ServerMapDescription,
            ServerOpcodes::ServerPlayerStats,
            ServerOpcodes::ServerTalk,
            ServerOpcodes::ServerStore,
            ServerOpcodes::ServerVipAdd,
            ServerOpcodes::ServerSendError,
        ];
        for op in samples {
            let name = op.name();
            assert!(name.starts_with("SERVER_"), "{name} nao tem prefixo SERVER_");
            assert!(
                name.chars().all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()),
                "{name} contem chars invalidos"
            );
        }
    }

    #[test]
    fn server_opcode_display_includes_hex_byte() {
        // Display sempre inclui "(0xXX)" no fim.
        let s = format!("{}", ServerOpcodes::ServerLoginSuccess);
        assert!(s.contains("(0x"));
        assert!(s.ends_with(")"));
    }

    #[test]
    fn server_opcode_vip_cluster_consecutive() {
        // VIP add/state/logout devem ser distintos.
        let add = ServerOpcodes::ServerVipAdd as u8;
        let state = ServerOpcodes::ServerVipState as u8;
        let logout = ServerOpcodes::ServerVipLogout as u8;
        assert_ne!(add, state);
        assert_ne!(state, logout);
        assert_ne!(add, logout);
    }

    #[test]
    fn server_opcode_resource_balance_value_ee() {
        assert_eq!(ServerOpcodes::ServerResourceBalance as u8, 0xEE);
    }

    #[test]
    fn server_opcode_modal_dialog_value_fa() {
        assert_eq!(ServerOpcodes::ServerModalDialog as u8, 0xFA);
    }

    #[test]
    fn server_opcode_quest_list_line_values() {
        assert_eq!(ServerOpcodes::ServerQuestList as u8, 0xF0);
        assert_eq!(ServerOpcodes::ServerQuestLine as u8, 0xF1);
    }

    #[test]
    fn client_opcode_from_u8_for_all_variants_is_deterministic() {
        // Chamar from_u8 multiplas vezes para o mesmo byte deve produzir o mesmo
        // resultado (no shared mutable state).
        for &(byte, expected) in all_client_opcodes() {
            for _ in 0..3 {
                assert_eq!(ClientOpcodes::from_u8(byte), Some(expected));
            }
        }
    }

    #[test]
    fn client_opcode_name_method_idempotent() {
        // Chamar name() varias vezes devolve a mesma string ('static).
        let op = ClientOpcodes::ClientAttack;
        let n1 = op.name();
        let n2 = op.name();
        assert_eq!(n1, n2);
        // 'static lifetime — ponteiros devem ser identicos
        assert_eq!(n1.as_ptr(), n2.as_ptr());
    }
}
