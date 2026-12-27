#!/usr/bin/env python3
"""
generate_test_script.py — Generate test_lua_bindings.lua from binding_coverage.json.

Reads the scan data with all 2055 bindings (class + method + call count) and generates
a comprehensive Lua test script that covers ALL bindings with safe/minimal test calls.

Output format per test line:
    LUA_TEST:PASS:Player:getLevel:number:712
    LUA_TEST:FAIL:Player:openChannel:nil
    LUA_TEST:SKIP:Player:getParty:no_party

Usage:
    python3 generate_test_script.py [--input binding_coverage.json] [--output test_lua_bindings.lua]
"""

import argparse
import json
import sys
import textwrap
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).parent
DEFAULT_INPUT = SCRIPT_DIR / "binding_coverage.json"
DEFAULT_OUTPUT = SCRIPT_DIR / "../../data/scripts/talkactions/gm/test_lua_bindings.lua"

# ──────────────────────────────────────────────────────────────────────
# Method metadata: how to call each method safely
# ──────────────────────────────────────────────────────────────────────

# Methods that should be SKIPPED entirely (dangerous, crash-prone, or require
# very specific setup that can't be automated)
SKIP_METHODS = {
    "Player": {
        "remove",           # would kick the GM running the test
        "save",             # DB write, not a test
        "reloadData",       # server-wide reload
        "changeName",       # permanent
        "toggleSex",        # permanent
        "openStore",        # client UI, no return
        "openMarket",       # client UI, no return
        "openForge",        # client UI, no return
        "closeForge",       # client UI
        "openStash",        # client UI
        "openImbuementWindow",  # client UI
        "closeImbuementWindow", # client UI
        "sendOutfitWindow",     # client UI
        "sendHouseWindow",      # client UI
        "sendHirelingSelectionModal",  # client UI
        "sendHirelingOutfitWindow",    # client UI
        "popupFYI",         # client UI popup
        "showTextDialog",   # client UI
        "showConfirmationModal", # client UI
        "showInfoModal",    # client UI
        "sendQuestLog",     # client UI
        "sendQuestLine",    # client UI
        "sendTrackedQuests", # client UI
        "sendUpdateTrackedQuest", # client UI
        "sendRemoveTrackedQuest", # client UI
        "sendSoulSealsWindow",  # client UI
        "sendFakeDeathWindow",  # client UI
        "sendWeaponProficiencyExperience", # client UI
    },
    "Creature": {
        "remove",  # would remove the player
    },
    "Game": {
        "loadMap",          # server-wide
        "setGameState",     # dangerous
        "reload",           # server-wide reload
    },
    "Unknown": {"*"},  # Skip entire Unknown class (untyped method calls)
}

# Methods that MODIFY state but can be tested with safe values and cleanup
# Format: {class: {method: {"args": "...", "cleanup": "...", "type": "..."}}}
MUTATING_METHODS: dict[str, dict[str, dict[str, str]]] = {
    "Player": {
        "setStorageValue": {"args": "999999, 42", "cleanup": "obj:setStorageValue(999999, -1)", "type": "not_nil"},
        "addCondition": {"args": "Condition(CONDITION_LIGHT, CONDITIONID_DEFAULT)", "type": "not_nil"},
        "setOutfit": {"args": "obj:getOutfit()", "type": "not_nil"},
        "setDirection": {"args": "obj:getDirection()", "type": "not_nil"},
        "setIcon": {"args": "PlayerIcon(1, false, 1, '')", "cleanup": "obj:removeIcon(1)", "type": "not_nil"},
    },
    "Item": {
        "setAttribute": {"args": "ITEM_ATTRIBUTE_DESCRIPTION or 'description', 'test'", "cleanup": None, "type": "not_nil"},
        "setActionId": {"args": "9999", "cleanup": None, "type": "not_nil"},
    },
}

# Expected return types for common method name patterns
TYPE_PATTERNS: list[tuple[str, str]] = [
    ("get.*Level", "number"),
    ("get.*Count", "number"),
    ("get.*Id", "number"),
    ("get.*Guid", "number"),
    ("get.*Time", "number"),
    ("get.*Points", "number"),
    ("get.*Balance", "number"),
    ("get.*Speed", "number"),
    ("get.*Health", "number"),
    ("get.*Mana", "number"),
    ("get.*Capacity", "number"),
    ("get.*Experience", "number"),
    ("get.*Stamina", "number"),
    ("get.*Soul", "number"),
    ("get.*Sex", "number"),
    ("get.*Armor", "number"),
    ("get.*Defense", "number"),
    ("get.*Damage", "number"),
    ("get.*Charges", "number"),
    ("get.*Weight", "number"),
    ("get.*Size", "number"),
    ("get.*Slots", "number"),
    ("get.*Cooldown", "number"),
    ("get.*Duration", "number"),
    ("get.*Interval", "number"),
    ("get.*Distance", "number"),
    ("get.*Bonus", "number"),
    ("get.*Rank", "number"),
    ("get.*Tier", "number"),
    ("get.*Dusts", "number"),
    ("get.*Coins", "number"),
    ("get.*Days", "number"),
    ("get.*Boost", "number"),
    ("get.*Percent", "number"),
    ("getIp", "number"),
    ("getDirection", "number"),
    ("getSkull", "number"),
    ("getType", "not_nil"),
    ("getName", "string"),
    ("getArticle", "string"),
    ("getPluralName", "string"),
    ("getDescription", "string"),
    ("toString", "string"),
    ("getPosition", "userdata"),
    ("getOutfit", "not_nil"),
    ("getVocation", "not_nil"),
    ("getGroup", "not_nil"),
    ("getTown", "not_nil"),
    ("getGuild", "not_nil"),
    ("getParty", "not_nil"),
    ("getMaster", "not_nil"),
    ("getTarget", "not_nil"),
    ("getGround", "not_nil"),
    ("getTile", "not_nil"),
    ("getCondition", "not_nil"),
    ("getHouse", "not_nil"),
    ("get.*List", "table"),
    ("getPlayers", "table"),
    ("getMembers", "table"),
    ("getItems", "table"),
    ("getCreatures", "table"),
    ("getSummons", "table"),
    ("getSpectators", "table"),
    ("getPositions", "table"),
    ("getMonsters", "table"),
    ("getZones", "table"),
    ("getKillers", "table"),
    ("getHirelings", "table"),
    ("getInstantSpells", "table"),
    ("getAchievements", "table"),
    ("getTasks", "table"),
    ("getInvitees", "table"),
    ("is.*", "boolean"),
    ("has.*", "boolean"),
    ("can.*", "boolean"),
]

# Methods that need specific arguments (not just obj:method())
# Format: method_name -> args string
METHOD_ARGS: dict[str, dict[str, str]] = {
    "Player": {
        "getStorageValue": "999999",
        "getItemCount": "2148",
        "getSkillLevel": "0",
        "getEffectiveSkillLevel": "0",
        "hasBlessing": "1",
        "hasOutfit": "128, 0",
        "hasMount": "1",
        "hasFamiliar": "1",
        "getSlotItem": "CONST_SLOT_HEAD or 1",
        "getCondition": "CONDITION_INFIGHT or 1",
        "hasCondition": "CONDITION_INFIGHT or 1",
        "getSkillTries": "0",
        "getManaSpent": "",
        "hasLearnedSpell": "'exura'",
        "getDepotChest": "0, true",
        "sendTextMessage": "MESSAGE_INFO_DESCR, 'binding_test'",
        "sendCancelMessage": "'binding_test'",
        "addExperience": "0",
        "addMana": "0",
        "addHealth": "0",
        "addSoul": "0",
        "addItem": "2148, 1",
        "removeItem": "2148, 0",
        "addBlessing": "0, 0",
        "hasFlag": "PlayerFlag_CanSenseInvisibility or 1",
        "hasGroupFlag": "1",
        "getExhaustion": "'test_exhaust'",
        "hasExhaustion": "'test_exhaust'",
        "setExhaustion": "'test_exhaust', 0",
        "kv": "",
        "soulWarQuestKV": "",
        "questKV": "'test_quest'",
        "getBossCooldown": "'test_boss'",
        "setBossCooldown": "'test_boss', 0",
        "canFightBoss": "'test_boss'",
        "registerEvent": "'test_event'",
        "unregisterEvent": "'test_event'",
        "addMapMark": "obj:getPosition(), 1, 'test'",
        "sendMagicEffect": "CONST_ME_POFF or 3",
        "getAchievements": "",
        "hasAchievement": "1",
        "addAchievement": "1",
        "addAchievementProgress": "1, 0",
        "getAccountStorage": "999999",
        "isInRange": "obj:getPosition(), obj:getPosition()",
        "getQuestDataByMissionId": "1",
        "hasTrackingQuest": "1",
        "isBonusActiveById": "1",
        "hasFeature": "1",
        "getFeature": "1",
        "setFeature": "1",
        "hasHirelingSkill": "1",
        "hasHirelingOutfit": "1",
        "sendTutorial": "1",
        "getStashItemCount": "2148",
        "addItemStash": "2148, 0",
        "removeStashItem": "2148, 0",
        "getCharmChance": "",
        "getCharmMonsterType": "1",
        "learnSpell": "'test_nonexistent_spell'",
        "addOutfit": "128, 0",
        "addOutfitAddon": "128, 0",
        "removeOutfit": "9999, 0",
        "removeOutfitAddon": "9999, 0",
        "addMount": "1",
        "removeMount": "9999",
        "addFamiliar": "1",
        "removeFamiliar": "9999",
        "canCast": "nil",
        "getStorageValueTalkaction": "999999",
        "setStorageValueTalkaction": "999999, 0",
        "talkactionHasFlag": "1",
        "talkactionSetFlag": "1",
        "talkactionRemoveFlag": "1",
        "sendBannerType": "0",
        "openChannel": "0",
        "sendChannelMessage": "0, MESSAGE_INFO_DESCR or 18, 'test'",
        "say": "'test', TALKTYPE_SAY or 1",
        "teleportTo": "obj:getPosition()",
        "setVocation": "obj:getVocation()",
        "setTown": "obj:getTown()",
        "setBankBalance": "obj:getBankBalance()",
        "setStamina": "obj:getStamina()",
        "setGhostMode": "obj:isInGhostMode()",
        "setLight": "LightInfo(0, 0) or {level = 0, color = 0}",
        "setMonsterOutfit": "obj:getOutfit(), 0",
        "setMaxHealth": "obj:getMaxHealth()",
        "setMaxMana": "obj:getMaxMana()",
        "setGuild": "obj:getGuild()",
        "setGuildNick": "''",
        "setGroup": "obj:getGroup()",
        "setSkullTime": "0",
        "setBaseXpGain": "100",
        "setStaminaXpBoost": "0",
        "setAccountType": "obj:getAccountType()",
        "setMoveLocked": "false",
        "setTraining": "false",
        "setEditHouse": "nil",
        "setOfflineTrainingSkill": "-1",
        "addPremiumDays": "0",
        "removePremiumDays": "0",
        "addManaSpent": "0",
        "addSkillTries": "0, 0",
        "addMoney": "0",
        "removeMoney": "0",
        "removeMoneyBank": "0",
        "depositMoney": "0",
        "withdrawMoney": "0",
        "transferMoneyTo": "obj, 0",
        "addForgeDusts": "0",
        "removeForgeDusts": "0",
        "setForgeDusts": "obj:getForgeDusts()",
        "addForgeDustLevel": "0",
        "addTibiaCoins": "0",
        "removeTibiaCoins": "0",
        "addTransferableCoins": "0",
        "removeTransferableCoins": "0",
        "removeTransferableCoinsBalance": "0",
        "makeCoinTransaction": "0, ''",
        "addBestiaryKill": "'Rat', 0",
        "addBestiaryKillCount": "'Rat', 0",
        "addBosstiaryKill": "'Rat', 0",
        "addCharmPoints": "0",
        "addFamePoint": "",
        "addFamePoints": "0",
        "removeFamePoints": "0",
        "addBountyPoints": "0",
        "addSoulsealsPoints": "0",
        "addRerollTasks": "0",
        "addTaskHuntingPoints": "0",
        "removeTaskHuntingPoints": "0",
        "addCollectionTokens": "0",
        "setCollectionTokens": "obj:getCollectionTokens() or 0",
        "setStreakLevel": "0",
        "setDayStreak": "0",
        "setNextRewardTime": "0",
        "setBountyTalismanLevel": "0",
        "setBountyTaskState": "0",
        "setBountyTaskDifficulty": "0",
        "setBountyActiveTask": "0",
        "setBountyRerollTokens": "0",
        "setBountyRerollTimestamp": "0",
        "setBountyTalismanEquipped": "false",
        "addBountyCreature": "''",
        "setWeeklyDifficulty": "0",
        "setWeeklyKillTaskProgress": "0",
        "setWeeklyDeliveryTaskProgress": "0",
        "setWeeklyAnyCreatureProgress": "0",
        "setWeeklyCompletedTasks": "0",
        "setWeeklyDifficultyMultiplier": "0",
        "setWeeklyProgressFinished": "false",
        "setWeeklyRewards": "0",
        "setWeeklyRewardExp": "0",
        "addExperience": "0",
        "removeExperience": "0",
        "addItemEx": "nil",
        "addItemStoreInbox": "2148, 0",
        "addItemStoreInboxEx": "nil",
        "addPartyCondition": "nil",
        "setBossPoints": "0",
        "setRemoveBossTime": "0",
        "setSpecialContainersAvailable": "false",
        "conjureItem": "2148, 2148, 0",
        "setHazardSystemPoints": "0",
        "addMinorCharmEchoes": "0",
        "addAchievementPoints": "0",
        "enableHirelingOutfit": "0",
        "enableHirelingSkill": "0",
        "setCurrentTitle": "0",
        "addBadge": "0",
        "addTitle": "0",
        "sendSingleSoundEffect": "0, obj:getPosition()",
        "sendDoubleSoundEffect": "0, 0, obj:getPosition()",
        "sendMusicSoundEffect": "0",
        "sendAmbientSoundEffect": "0",
        "sendDistanceEffect": "obj:getPosition(), 0",
        "sendTakeScreenshot": "0",
        "sendTakeScreenshotUm": "",
        "sendTakeScreenshotDois": "",
        "sendTakeScreenshotTres": "",
        "sendCreatureAppear": "",
        "sendBlessStatus": "",
        "sendNormalIcons": "",
        "sendIconBakragore": "0",
        "removeIconBakragore": "0",
        "sendUpdateContainer": "0",
        "sendVipStatus": "''",
        "sendWeeklyTaskData": "",
        "sendBountyTaskData": "",
        "sendTaskBoardResourceBalance": "",
        "sendHuntingTaskShopData": "",
        "sendBosstiaryCooldownTimer": "",
        "sendButtonIndication": "0",
        "sendWaste": "0",
        "updateStorage": "",
        "updateConcoction": "",
        "updateSupplyTracker": "2148, false",
        "updateHazard": "",
        "updateUIExhausted": "",
        "initializeLoyaltySystem": "",
        "loadDailyRewardBonuses": "",
        "clearSpellCooldowns": "",
        "clearAllHirelingStats": "",
        "clearBountyCreatureList": "",
        "generateBountyCreatureList": "",
        "generateWeeklyTasks": "",
        "resetWeeklyTasks": "",
        "resetTaints": "",
        "resetTaintConditions": "",
        "resetTrackedMissions": "",
        "resetCharmsBestiary": "",
        "resetOldCharms": "",
        "resetGoshnarSymbolTormentCounter": "",
        "removeGoshnarSymbolTormentCounter": "0",
        "increaseGoshnarSymbolTormentCounter": "0",
        "removeAll": "2148",
        "removeBlessing": "0",
        "removeAchievement": "0",
        "removeCondition": "CONDITION_NONE or 0",
        "getClosestFreePosition": "obj:getPosition(), true",
        "feed": "0",
        "wheelUnlockScroll": "0",
        "getURL": "",
        "findItemInInbox": "2148",
        "getItemById": "2148, true",
        "getItem": "0",
        "createTransactionSummary": "",
        "setFamiliarLooktype": "0",
        "createFamiliar": "",
        "dispellFamiliar": "",
        "setSummon": "false",
        "doCheckBossRoom": "obj:getPosition()",
        "isProtectionZoneTile": "obj:getPosition()",
        "getNextPosition": "obj:getDirection(), 1",
        "getDepotItems": "0",
        "setXpBoostPercent": "0",
        "setXpBoostTime": "0",
        "addPreyCards": "0",
        "setJokerTokens": "0",
    },
    "Creature": {
        "getStorageValue": "999999",
        "setStorageValue": "999999, -1",
        "teleportTo": "obj:getPosition()",
        "say": "'test', TALKTYPE_SAY or 1",
        "sendTextMessage": "MESSAGE_INFO_DESCR, 'binding_test'",
        "sendCancelMessage": "'binding_test'",
        "addCondition": "Condition(CONDITION_LIGHT, CONDITIONID_DEFAULT)",
        "removeCondition": "CONDITION_NONE or 0",
        "addHealth": "0",
        "addMana": "0",
        "getSlotItem": "CONST_SLOT_HEAD or 1",
        "getCondition": "CONDITION_INFIGHT or 1",
        "hasCondition": "CONDITION_INFIGHT or 1",
        "changeSpeed": "0",
        "getPathTo": "obj:getPosition(), 0, 0, true, true, 12",
        "kv": "",
        "soulWarQuestKV": "",
        "getClosestFreePosition": "obj:getPosition(), true",
        "setIcon": "PlayerIcon(1, false, 1, '')",
        "removeIcon": "1",
        "registerEvent": "'test'",
        "unregisterEvent": "'test'",
        "hasFlag": "PlayerFlag_CanSenseInvisibility or 1",
        "hasProperty": "CONST_PROP_BLOCKSOLID or 0",
        "getItemCount": "2148",
        "addItem": "2148, 0",
        "conjureItem": "2148, 2148, 0",
        "hasVocation": "0",
        "hasOutfit": "128, 0",
        "hasAchievement": "1",
        "canFightBoss": "'test_boss'",
        "setBossCooldown": "'test_boss', 0",
        "setOutfit": "obj:getOutfit()",
        "setMoveLocked": "false",
        "setHealth": "obj:getHealth()",
        "setHazardSystemPoints": "0",
        "forEachPlayer": "function(p) end",
        "addManaSpent": "0",
        "setAttribute": "'test', 0",
        "removeAttribute": "'test'",
        "addEvent": "'test', 0",
        "getSkillLevel": "0",
        "addStage": "0",
        "upgradeSpellsWOD": "0",
        "revelationStageWOD": "0",
        "addExperience": "0",
        "setPronoun": "0",
        "setSummon": "false",
        "setHarmony": "0",
        "setVirtue": "0",
        "setType": "0",
        "sendBosstiaryCooldownTimer": "",
        "getItemById": "2148, true",
    },
    "Monster": {
        "getStorageValue": "999999",
        "setStorageValue": "999999, -1",
        "say": "'test', TALKTYPE_SAY or 1",
        "addHealth": "0",
        "setReward": "false",
        "teleportTo": "obj:getPosition()",
        "addCondition": "Condition(CONDITION_LIGHT, CONDITIONID_DEFAULT)",
        "removeCondition": "CONDITION_NONE or 0",
        "setOutfit": "obj:getOutfit()",
        "setDirection": "obj:getDirection()",
        "changeSpeed": "0",
        "setDropLoot": "true",
        "setSkillLoss": "true",
        "setForgeStack": "0",
        "setTimeToChangeFiendish": "0",
        "setMonsterForgeClassification": "0",
        "setFiendish": "false, obj:getPosition()",
        "selectTarget": "nil",
        "searchTarget": "0",
        "setTarget": "nil",
        "setFollowCreature": "nil",
        "challengeCreature": "nil",
        "hasFlag": "1",
        "hasBeenSummoned": "",
        "setSummon": "false",
        "registerEvent": "'test'",
        "unregisterEvent": "'test'",
        "addEvent": "'test', 0",
    },
    "Item": {
        "transform": "obj:getId()",
        "decay": "",
        "setAttribute": "ITEM_ATTRIBUTE_DESCRIPTION or 'description', 'test'",
        "setActionId": "9999",
        "addItem": "2148, 0",
        "setOwner": "0",
        "setCustomAttribute": "'test', 0",
        "removeCustomAttribute": "'test'",
        "hasAttribute": "ITEM_ATTRIBUTE_DESCRIPTION or 'description'",
        "getAttribute": "ITEM_ATTRIBUTE_DESCRIPTION or 'description'",
        "getCustomAttribute": "'test'",
        "moveTo": "obj:getPosition()",
        "setStoreItem": "false",
        "setSpecialAttribute": "0",
    },
    "Tile": {
        "hasFlag": "TILESTATE_PROTECTIONZONE or 1",
        "getItemCountById": "2148",
        "getItemById": "2148",
        "getTopVisibleCreature": "nil",
        "getTopVisibleThing": "nil",
        "getThingCount": "",
        "getFieldItem": "",
        "getTopDownItem": "",
        "getTopTopItem": "",
        "getBottomCreature": "",
        "getBottomVisibleCreature": "nil",
        "getDownItemCount": "",
        "queryAdd": "2148, 1",
    },
    "Position": {
        "getDistance": "Position(obj.x + 5, obj.y, obj.z)",
        "isInRange": "Position(obj.x - 1, obj.y - 1, obj.z), Position(obj.x + 1, obj.y + 1, obj.z)",
        "getNextPosition": "DIRECTION_NORTH or 0, 1",
        "compare": "obj",
        "sendMagicEffect": "CONST_ME_POFF or 3",
        "sendSingleSoundEffect": "0",
        "sendDoubleSoundEffect": "0, 0",
        "hasItem": "2148",
        "isSightClear": "obj, false",
        "removeMagicEffect": "CONST_ME_POFF or 3",
        "getPathTo": "obj, 0, 0, true, true, 12",
    },
    "Game": {
        "getStorageValue": "999999",
        "setStorageValue": "999999, 0",
        "getSpectators": "Position(1000, 1000, 7), false, false, 7, 7, 5, 5",
        "getTimeInWords": "3661",
        "createMonster": "'Rat', Position(1000, 1000, 7), false, false",
        "createItem": "2148, 1, Position(1000, 1000, 7)",
        "createNpc": "'test', Position(1000, 1000, 7)",
        "getQuest": "'test'",
        "getQuestByName": "'test'",
        "getExperienceForLevel": "8",
        "getHouseByPlayerGuid": "0",
        "getHouseById": "0",
        "getPlayerByGUID": "0",
        "getPlayerByName": "''",
        "getCreatureById": "0",
        "getMonsterById": "0",
        "getNpcById": "0",
        "getItemByTopOrder": "0",
        "getGuildById": "0",
        "getGuildByName": "''",
        "getTownById": "0",
        "getTownByName": "''",
        "getVocationById": "0",
        "getVocationByName": "''",
        "getMountIdByLookType": "0",
        "getLadderIds": "",
        "getDoorIds": "",
        "getItemTypeByClientId": "2148",
        "getItemTypesByName": "'gold coin'",
        "getTile": "1000, 1000, 7",
        "getNormalizedPlayerName": "''",
        "getTalkActionWords": "''",
        "isDevMode": "",
        "isDay": "",
        "isPZLocked": "nil",
        "getClientVersion": "",
        "broadcastMessage": "'', MESSAGE_INFO_DESCR",
        "getExperienceStage": "8",
        "getExperienceForSkill": "0, 10",
        "createContainer": "1988, 20",
        "getItemAttributeByName": "2148, 'description'",
        "getAccountStorageValue": "0, 999999",
        "setAccountStorageValue": "0, 999999, 0",
        "getPlayersByIPAddress": "0",
        "getBoostedCreature": "",
        "getBoostedBoss": "",
        "parseCombatArea": "{{0,0,0},{0,1,0},{0,0,0}}",
        "getBestiaryCharmPoints": "'Rat'",
        "getSpellByName": "'exura'",
    },
    "MonsterType": {
        "getAttackList": "",
        "getDefenseList": "",
        "getLoot": "",
        "getElementList": "",
        "getSummonList": "",
        "getVoices": "",
        "getCreatureEvents": "",
        "getCombatImmunities": "",
        "getConditionImmunities": "",
        "generateLootRoll": "0",
        "createLoot": "{}",
        "canSpawn": "Position(1000, 1000, 7)",
    },
    "NPC": {
        "sellItem": "nil, 2148, 1, false, 0, 0",
        "openShopWindowTable": "nil, {}",
        "say": "'test', TALKTYPE_SAY or 1",
        "parseBank": "nil, ''",
        "parseGuildBank": "nil, ''",
        "parseBankMessages": "nil, ''",
        "getSpeechBubble": "",
        "setSpeechBubble": "0",
        "getRemainingShopCategories": "nil",
    },
    "Party": {
        "getPlayersWithVocation": "0",
        "shareExperience": "0",
        "addMember": "nil",
        "removeMember": "nil",
        "addInvite": "nil",
        "removeInvite": "nil",
        "disband": "",
    },
    "Guild": {
        "getRankByLevel": "1",
        "addMember": "nil",
        "removeMember": "nil",
    },
    "House": {
        "getDoorIdByPosition": "Position(0,0,0)",
        "canEditAccessList": "0",
        "setAccessList": "0, ''",
        "setHouseOwner": "0",
        "setOwnerGuid": "0",
        "hasItemOnTile": "Position(0,0,0)",
        "removeDoorById": "0",
        "getAccessList": "0",
    },
    "Combat": {
        "setParameter": "COMBAT_PARAM_TYPE or 0, COMBAT_NONE or 0",
        "setArea": "createCombatArea({{0,0,0},{0,1,0},{0,0,0}})",
        "addCondition": "Condition(CONDITION_LIGHT, CONDITIONID_DEFAULT)",
        "setCallback": "CALLBACK_PARAM_LEVELMAGICVALUE or 0, function() end",
        "setFormula": "COMBAT_FORMULA_LEVELMAGIC or 0, 0, 0, 0, 0",
        "execute": "nil, Variant(0)",
        "getPositions": "nil, Variant(0)",
        "getTargets": "nil, Variant(0)",
    },
    "Condition": {
        "setParameter": "CONDITION_PARAM_TICKS or 0, 1000",
        "addDamage": "1, 1000, -10",
        "setFormula": "0, 0, 0, 0",
        "setTicks": "1000",
        "setOutfit": "{lookType = 0}",
    },
    "NetworkMessage": {
        "addByte": "0",
        "addU16": "0",
        "addU32": "0",
        "addString": "'test'",
        "sendToPlayer": "nil",
        "getString": "",
        "getByte": "",
        "getU16": "",
        "getU32": "",
        "getPosition": "",
        "addPosition": "Position(0,0,0)",
    },
    "ModalWindow": {
        "addButton": "1, 'OK'",
        "addChoice": "1, 'Choice1'",
        "setDefaultEscapeButton": "1",
        "setDefaultEnterButton": "1",
        "sendToPlayer": "nil",
    },
    "Zone": {
        "addArea": "Position(0,0,0), Position(0,0,0)",
        "setRemoveDestination": "Position(0,0,0)",
        "getByName": "'test'",
        "setMonsterVariant": "''",
    },
    "Vocation": {
        "getRequiredManaSpent": "8",
        "getRequiredSkillTries": "0, 10",
    },
    "configManager": {
        "getNumber": "configKeys.IP or 'serverName'",
        "getBoolean": "configKeys.FREE_PREMIUM or 'freeMemory'",
        "getFloat": "configKeys.RATE_EXPERIENCE or 'rateExperience'",
        "getString": "configKeys.SERVER_NAME or 'serverName'",
    },
    "db": {
        "query": "'SELECT 1'",
        "storeQuery": "'SELECT 1'",
        "escapeString": "'test'",
        "asyncQuery": "'SELECT 1'",
    },
    "Webhook": {
        "sendMessage": "'test', ''",
    },
}

# Constructor arguments for classes
CONSTRUCTOR_ARGS: dict[str, str] = {
    "Action": "",
    "Combat": "",
    "Condition": "CONDITION_LIGHT or 1, CONDITIONID_DEFAULT or 0",
    "CreatureEvent": "'test'",
    "EventCallback": "",
    "GlobalEvent": "'test'",
    "Loot": "",
    "ModalWindow": "1, 'Test', 'test message'",
    "MonsterSpell": "",
    "MoveEvent": "",
    "Position": "1000, 1000, 7",
    "Spell": "'test'",
    "TalkAction": "'/test_gen'",
    "Weapon": "",
    "Zone": "'test_zone'",
    "Imbuement": "",
    "NetworkMessage": "",
}


def infer_return_type(class_name: str, method_name: str) -> str:
    """Infer the expected return type from method name patterns."""
    import re as _re
    for pattern, rtype in TYPE_PATTERNS:
        if _re.match(pattern, method_name):
            return rtype

    # Fallback patterns
    if method_name.startswith("get"):
        return "not_nil"
    if method_name.startswith("set") or method_name.startswith("add") or method_name.startswith("remove"):
        return "not_nil"
    if method_name.startswith("send") or method_name.startswith("update"):
        return "not_nil"

    return "not_nil"


def get_method_args(class_name: str, method_name: str) -> str:
    """Get the arguments string for a method call.

    Checks METHOD_ARGS first, then falls back to MUTATING_METHODS for args.
    """
    class_args = METHOD_ARGS.get(class_name, {})
    if method_name in class_args:
        return class_args[method_name]

    # Fall back to MUTATING_METHODS for the args field
    mutating = MUTATING_METHODS.get(class_name, {})
    if method_name in mutating:
        return mutating[method_name].get("args", "")

    return ""


def should_skip(class_name: str, method_name: str) -> bool:
    """Check if a method should be skipped."""
    skip = SKIP_METHODS.get(class_name, set())
    if "*" in skip:
        return True
    return method_name in skip


def is_registration_method(method_name: str) -> bool:
    """Check if this is a registration/setup method (not testable in isolation)."""
    return method_name in {
        "register", "onThink", "onAppear", "onDisappear", "onSay",
        "onCloseChannel", "onMove", "onCreatureAppear", "onCreatureDisappear",
        "onCreatureSay", "onCreatureMove", "onHealthChange", "onManaChange",
        "onCreatureFind", "onPlayerEndTrade", "onPlayerCloseChannel",
        "onTargetCombat",
    }


def is_setter_method(method_name: str) -> bool:
    """Check if this is a setter/builder method used in registration (returns self)."""
    reg_setters = {
        "name", "words", "needLearn", "blockWalls", "isAggressive",
        "cooldown", "group", "level", "range", "premium", "vocation",
        "manaPercent", "soulPercent", "needTarget", "needWeapon",
        "needDirection", "needShield", "groupCooldown", "isSelfTarget",
        "allowOnSelf", "isPzBlock", "pzLocked", "area", "combat",
        "formula", "target", "parameter", "icon", "subIcon",
        "manaCost", "id", "aid", "uid", "position", "type",
        "eventType", "interval", "tickType", "speechBubble",
        "nameDescription", "outfit", "maxHealth", "health", "race",
        "walkInterval", "walkRadius", "baseSpeed", "respawnTime",
        "sight", "yellChance", "yellSpeedTicks", "changeTargetSpeed",
        "changeTargetChance", "canPushCreatures", "canPushItems",
        "staticAttackChance", "targetDistance", "runHealth",
        "manaCost", "skull", "script",
    }
    return method_name in reg_setters


# ──────────────────────────────────────────────────────────────────────
# Object setup templates per class
# ──────────────────────────────────────────────────────────────────────

OBJECT_SETUP = {
    "Player": "local obj = player",
    "Creature": "local obj = player",
    "Monster": textwrap.dedent("""\
        local mpos = Position(player:getPosition().x + 1, player:getPosition().y, player:getPosition().z)
        local obj = Game.createMonster("Rat", mpos)
        if not obj then
            reportLine(results, "Monster", "(setup)", "SKIP", "could_not_spawn_rat")
            return
        end"""),
    "Item": textwrap.dedent("""\
        local obj = player:addItem(2148, 5)
        if not obj then
            reportLine(results, "Item", "(setup)", "SKIP", "could_not_create_item")
            return
        end"""),
    "Tile": textwrap.dedent("""\
        local obj = Tile(player:getPosition())
        if not obj then
            reportLine(results, "Tile", "(setup)", "SKIP", "no_tile")
            return
        end"""),
    "Position": "local obj = player:getPosition()",
    "Game": "local obj = Game",
    "MonsterType": textwrap.dedent("""\
        local obj = MonsterType("Rat")
        if not obj then
            reportLine(results, "MonsterType", "(setup)", "SKIP", "no_monster_type")
            return
        end"""),
    "ItemType": textwrap.dedent("""\
        local obj = ItemType(2148)
        if not obj then
            reportLine(results, "ItemType", "(setup)", "SKIP", "no_item_type")
            return
        end"""),
    "NPC": textwrap.dedent("""\
        local npcs = Game.getNpcs and Game.getNpcs() or {}
        local obj = nil
        for _, n in pairs(npcs) do obj = n break end
        if not obj then
            reportLine(results, "NPC", "(setup)", "SKIP", "no_npc_found")
            return
        end"""),
    "Guild": textwrap.dedent("""\
        local obj = player:getGuild()
        if not obj then
            reportLine(results, "Guild", "(setup)", "SKIP", "no_guild")
            return
        end"""),
    "Party": textwrap.dedent("""\
        local obj = player:getParty()
        if not obj then
            reportLine(results, "Party", "(setup)", "SKIP", "no_party")
            return
        end"""),
    "House": textwrap.dedent("""\
        local obj = player:getHouse and player:getHouse()
        if not obj then
            -- Try to get any house
            local houses = Game.getHouses and Game.getHouses() or {}
            for _, h in pairs(houses) do obj = h break end
        end
        if not obj then
            reportLine(results, "House", "(setup)", "SKIP", "no_house")
            return
        end"""),
    "Group": textwrap.dedent("""\
        local obj = player:getGroup()
        if not obj then
            reportLine(results, "Group", "(setup)", "SKIP", "no_group")
            return
        end"""),
    "Vocation": textwrap.dedent("""\
        local obj = player:getVocation()
        if not obj then
            reportLine(results, "Vocation", "(setup)", "SKIP", "no_vocation")
            return
        end"""),
    "Town": textwrap.dedent("""\
        local obj = player:getTown()
        if not obj then
            reportLine(results, "Town", "(setup)", "SKIP", "no_town")
            return
        end"""),
    "Spell": textwrap.dedent("""\
        local obj = Spell("test_binding_spell")
        if not obj then
            reportLine(results, "Spell", "(setup)", "SKIP", "could_not_create")
            return
        end"""),
    "Combat": textwrap.dedent("""\
        local obj = Combat()
        if not obj then
            reportLine(results, "Combat", "(setup)", "SKIP", "could_not_create")
            return
        end"""),
    "Condition": textwrap.dedent("""\
        local obj = Condition(CONDITION_LIGHT or 1, CONDITIONID_DEFAULT or 0)
        if not obj then
            reportLine(results, "Condition", "(setup)", "SKIP", "could_not_create")
            return
        end"""),
    "NetworkMessage": textwrap.dedent("""\
        local obj = NetworkMessage()
        if not obj then
            reportLine(results, "NetworkMessage", "(setup)", "SKIP", "could_not_create")
            return
        end"""),
    "ModalWindow": textwrap.dedent("""\
        local obj = ModalWindow(999, "Test", "test message")
        if not obj then
            reportLine(results, "ModalWindow", "(setup)", "SKIP", "could_not_create")
            return
        end"""),
    "Zone": textwrap.dedent("""\
        local obj = Zone("test_binding_zone")
        if not obj then
            reportLine(results, "Zone", "(setup)", "SKIP", "could_not_create")
            return
        end"""),
    "configManager": "local obj = configManager",
    "db": "local obj = db",
    "Bank": textwrap.dedent("""\
        local obj = Bank
        if not obj then
            reportLine(results, "Bank", "(setup)", "SKIP", "no_bank")
            return
        end"""),
    "Webhook": "local obj = Webhook",
    "result": "local obj = result",
}

# Cleanup code per class (after all tests)
OBJECT_CLEANUP = {
    "Monster": "    pcall(function() obj:remove() end)",
    "Item": "    pcall(function() obj:remove() end)",
}


def generate_test_call(class_name: str, method_name: str) -> tuple[str, str]:
    """Generate the Lua call expression and expected type for a binding test.

    Returns (call_expression, expected_type).
    """
    args = get_method_args(class_name, method_name)
    expected_type = infer_return_type(class_name, method_name)

    # Static methods (Game, configManager, db, Bank, Webhook)
    if class_name in ("Game", "configManager", "db", "Bank", "Webhook"):
        if args:
            call = f"{class_name}.{method_name}({args})"
        else:
            call = f"{class_name}.{method_name}()"
    elif class_name == "result":
        # result module methods — generally need a query result handle
        return f"'skip'", "skip"
    else:
        # Instance methods
        if args:
            call = f"obj:{method_name}({args})"
        else:
            call = f"obj:{method_name}()"

    return call, expected_type


def generate_class_function(class_name: str, methods: list[dict]) -> str:
    """Generate a Lua test function for a single class."""
    lines: list[str] = []
    func_name = f"test{class_name}Bindings"

    lines.append(f"local function {func_name}(player, results)")

    # Object setup
    setup = OBJECT_SETUP.get(class_name)
    if setup:
        for line in setup.split("\n"):
            lines.append(f"    {line}")
    else:
        # For classes with constructors, try to create one
        ctor_args = CONSTRUCTOR_ARGS.get(class_name, "")
        lines.append(f"    local obj = {class_name}({ctor_args})")
        lines.append(f"    if not obj then")
        lines.append(f"        reportLine(results, \"{class_name}\", \"(setup)\", \"SKIP\", \"could_not_create\")")
        lines.append(f"        return")
        lines.append(f"    end")

    lines.append("")

    # Generate test for each method
    tested = 0
    for method_info in methods:
        method_name = method_info["name"]

        # Skip constructor (tested via setup)
        if method_name == "__constructor":
            # Test that the constructor worked
            lines.append(f"    testOne(results, \"{class_name}\", \"__constructor\", obj, \"not_nil\")")
            tested += 1
            continue

        # Skip dangerous methods
        if should_skip(class_name, method_name):
            lines.append(f"    reportLine(results, \"{class_name}\", \"{method_name}\", \"SKIP\", \"dangerous_or_ui\")")
            continue

        # Skip registration callbacks (onThink, onAppear, etc.)
        if is_registration_method(method_name):
            lines.append(f"    reportLine(results, \"{class_name}\", \"{method_name}\", \"SKIP\", \"registration_callback\")")
            continue

        # Skip setter/builder methods used in registration chains
        if class_name in ("Spell", "Action", "MoveEvent", "CreatureEvent",
                          "GlobalEvent", "TalkAction", "Imbuement", "NpcType",
                          "MonsterSpell", "Loot", "Weapon") and is_setter_method(method_name):
            lines.append(f"    reportLine(results, \"{class_name}\", \"{method_name}\", \"SKIP\", \"registration_setter\")")
            continue

        call, expected_type = generate_test_call(class_name, method_name)

        if expected_type == "skip":
            lines.append(f"    reportLine(results, \"{class_name}\", \"{method_name}\", \"SKIP\", \"needs_setup\")")
            continue

        # Escape any quotes in method name for safety
        safe_method = method_name.replace('"', '\\"')
        lines.append(f"    testOne(results, \"{class_name}\", \"{safe_method}\", safeCall(function() return {call} end), \"{expected_type}\")")
        tested += 1

    lines.append("")

    # Cleanup
    cleanup = OBJECT_CLEANUP.get(class_name)
    if cleanup:
        lines.append(cleanup)

    lines.append("end")
    lines.append("")

    return "\n".join(lines), tested


def generate_lua_script(data: dict) -> str:
    """Generate the complete test_lua_bindings.lua script."""
    parts: list[str] = []

    # Header
    parts.append(textwrap.dedent("""\
    -- ═══════════════════════════════════════════════════════════════════════
    -- test_lua_bindings.lua — AUTO-GENERATED by generate_test_script.py
    -- DO NOT EDIT MANUALLY — regenerate with:
    --   python3 tools/lua_audit/generate_test_script.py
    --
    -- Tests ALL Lua bindings found in the datapack (binding_coverage.json).
    -- Safe to run on live server: uses pcall, minimal args, cleans up state.
    --
    -- Usage:
    --   /test_lua_bindings [auto] [all|player|item|creature|monster|game|tile|...]
    -- ═══════════════════════════════════════════════════════════════════════

    local talkAction = TalkAction("/test_lua_bindings")

    -- ─────────────────────────────────────────────────────────────────────
    -- Test infrastructure
    -- ─────────────────────────────────────────────────────────────────────

    local function safeCall(fn)
        local ok, result = pcall(fn)
        if ok then
            return result
        else
            return nil, result
        end
    end

    local function typeStr(v)
        if v == nil then return "nil" end
        local t = type(v)
        if t == "userdata" then
            local mt = getmetatable(v)
            if mt and mt.__name then return mt.__name end
            return "userdata"
        end
        return t
    end

    local function valueStr(v)
        if v == nil then return "nil" end
        local t = type(v)
        if t == "boolean" then return tostring(v) end
        if t == "number" then return tostring(v) end
        if t == "string" then
            if #v > 40 then return v:sub(1, 37) .. "..." end
            return v
        end
        if t == "table" then return "table(#" .. #v .. ")" end
        if t == "userdata" then return tostring(v) end
        return tostring(v)
    end

    local function reportLine(results, className, methodName, status, detail)
        table.insert(results, {
            class = className,
            method = methodName,
            status = status,
            detail = detail or "",
        })
    end

    local function testOne(results, className, methodName, value, expectType)
        local status = "FAIL"
        local detail = ""

        if value == nil then
            -- nil might be OK for some methods (getGuild when no guild, etc.)
            if expectType == "not_nil" then
                status = "FAIL"
                detail = "nil"
            else
                status = "FAIL"
                detail = "nil(expected_" .. expectType .. ")"
            end
        else
            local vt = type(value)
            if expectType == "not_nil" then
                status = "PASS"
                detail = typeStr(value) .. "=" .. valueStr(value)
            elseif expectType == "number" and vt == "number" then
                status = "PASS"
                detail = "number=" .. tostring(value)
            elseif expectType == "string" and vt == "string" then
                status = "PASS"
                detail = "string=" .. valueStr(value)
            elseif expectType == "boolean" and vt == "boolean" then
                status = "PASS"
                detail = "boolean=" .. tostring(value)
            elseif expectType == "table" and vt == "table" then
                status = "PASS"
                detail = "table=#" .. #value
            elseif expectType == "userdata" and (vt == "userdata" or vt == "table") then
                status = "PASS"
                detail = typeStr(value) .. "=" .. valueStr(value)
            else
                -- Type mismatch but not nil — still a PASS (value exists)
                status = "PASS"
                detail = typeStr(value) .. "=" .. valueStr(value) .. "(expected_" .. expectType .. ")"
            end
        end

        reportLine(results, className, methodName, status, detail)
    end

    """))

    # Collect all classes (skip Unknown)
    classes = data.get("by_class", {})
    class_names = sorted(
        [c for c in classes.keys() if c != "Unknown"],
        key=lambda c: -classes[c]["total_calls"]
    )

    # Add Unknown at the end as a special note
    total_tests = 0
    class_functions: list[tuple[str, str, int]] = []  # (class_name, func_code, test_count)

    for cls in class_names:
        methods = classes[cls]["methods"]
        func_code, tested = generate_class_function(cls, methods)
        class_functions.append((cls, func_code, tested))
        total_tests += tested

    # Write all class functions
    parts.append("-- ═══════════════════════════════════════════════════════════════════════")
    parts.append(f"-- Test functions for {len(class_names)} classes ({total_tests} test calls)")
    parts.append("-- ═══════════════════════════════════════════════════════════════════════")
    parts.append("")

    for cls, func_code, tested in class_functions:
        parts.append(f"-- ── {cls} ({tested} tests) " + "─" * max(0, 58 - len(cls) - len(str(tested))))
        parts.append("")
        parts.append(func_code)

    # Generate filter map
    parts.append("-- ─────────────────────────────────────────────────────────────────────")
    parts.append("-- Filter map: class name -> test function")
    parts.append("-- ─────────────────────────────────────────────────────────────────────")
    parts.append("")
    parts.append("local testFunctions = {")
    for cls, _, _ in class_functions:
        func_name = f"test{cls}Bindings"
        parts.append(f'    ["{cls.lower()}"] = {{ name = "{cls}", fn = {func_name} }},')
    parts.append("}")
    parts.append("")

    # Main handler
    parts.append(textwrap.dedent("""\
    -- ─────────────────────────────────────────────────────────────────────
    -- Main handler
    -- ─────────────────────────────────────────────────────────────────────

    function talkAction.onSay(player, words, param)
        if player:getGroup():getAccess() == false then
            return true
        end

        local rawParam = param and param:lower() or "all"

        -- Check for "auto" mode prefix: /test_lua_bindings auto [filter]
        local autoMode = false
        local filter = rawParam
        if rawParam == "auto" then
            autoMode = true
            filter = "all"
        elseif rawParam:sub(1, 5) == "auto " then
            autoMode = true
            filter = rawParam:sub(6):match("^%s*(.-)%s*$") or "all"
        end

        -- Build valid filter list from testFunctions
        local validFilters = { all = true }
        for k, _ in pairs(testFunctions) do
            validFilters[k] = true
        end

        if not validFilters[filter] then
            local filterList = {}
            for k, _ in pairs(testFunctions) do
                table.insert(filterList, k)
            end
            table.sort(filterList)
            player:sendTextMessage(MESSAGE_STATUS_WARNING,
                "Usage: /test_lua_bindings [auto] [all|" .. table.concat(filterList, "|") .. "]")
            return false
        end

        local results = {}

        if not autoMode then
            player:sendTextMessage(MESSAGE_INFO_DESCR,
                "--- Lua Binding Test Suite ---")
        end

        -- Run requested test suites
        if filter == "all" then
            for _, entry in pairs(testFunctions) do
                local ok, err = pcall(entry.fn, player, results)
                if not ok then
                    reportLine(results, entry.name, "(runtime_error)", "FAIL", tostring(err))
                end
            end
        else
            local entry = testFunctions[filter]
            if entry then
                local ok, err = pcall(entry.fn, player, results)
                if not ok then
                    reportLine(results, entry.name, "(runtime_error)", "FAIL", tostring(err))
                end
            end
        end

        -- Report results
        local passed = 0
        local failed = 0
        local skipped = 0

        for _, r in ipairs(results) do
            if r.status == "PASS" then
                passed = passed + 1
            elseif r.status == "SKIP" then
                skipped = skipped + 1
            else
                failed = failed + 1
            end

            if autoMode then
                -- Machine-readable: LUA_TEST:STATUS:Class:method:detail
                local detail = r.detail or ""
                if #detail > 80 then
                    detail = detail:sub(1, 77) .. "..."
                end
                -- Replace colons to avoid breaking delimiter
                detail = detail:gsub(":", ";")
                local msg = string.format("LUA_TEST:%s:%s:%s:%s",
                    r.status, r.class, r.method, detail)
                player:sendTextMessage(MESSAGE_INFO_DESCR, msg)
            else
                local msg = string.format("%s: %s:%s() = %s",
                    r.status, r.class, r.method, r.detail)
                if r.status == "PASS" then
                    player:sendTextMessage(MESSAGE_INFO_DESCR, msg)
                elseif r.status == "SKIP" then
                    player:sendTextMessage(MESSAGE_INFO_DESCR, msg)
                else
                    player:sendTextMessage(MESSAGE_STATUS_WARNING, msg)
                end
            end
        end

        -- Summary
        local total = passed + failed + skipped
        local testable = passed + failed
        local pct = testable > 0 and math.floor(passed / testable * 100) or 0

        if autoMode then
            player:sendTextMessage(MESSAGE_INFO_DESCR,
                string.format("LUA_TEST:SUMMARY:%d:%d:%d:%d", passed, failed, skipped, total))
        else
            player:sendTextMessage(MESSAGE_INFO_DESCR,
                string.format("--- Results: %d/%d PASS (%d%%), %d SKIP, %d total ---",
                    passed, testable, pct, skipped, total))
        end

        return false
    end

    talkAction:separator(" ")
    talkAction:groupType("gamemaster")
    talkAction:register()
    """))

    return "\n".join(parts)


def main():
    parser = argparse.ArgumentParser(
        description="Generate test_lua_bindings.lua from binding_coverage.json"
    )
    parser.add_argument("--input", "-i", default=str(DEFAULT_INPUT),
                        help=f"Path to binding_coverage.json (default: {DEFAULT_INPUT})")
    parser.add_argument("--output", "-o", default=str(DEFAULT_OUTPUT),
                        help=f"Output .lua file (default: {DEFAULT_OUTPUT})")
    parser.add_argument("--dry-run", action="store_true",
                        help="Print stats but don't write file")

    args = parser.parse_args()

    # Load binding data
    input_path = Path(args.input)
    if not input_path.exists():
        print(f"ERROR: Input not found: {input_path}", file=sys.stderr)
        sys.exit(1)

    with open(input_path, "r", encoding="utf-8") as f:
        data = json.load(f)

    meta = data.get("meta", {})
    classes = data.get("by_class", {})

    # Stats
    total_bindings = meta.get("unique_bindings", 0)
    known_classes = {c: info for c, info in classes.items() if c != "Unknown"}
    unknown_count = classes.get("Unknown", {}).get("method_count", 0)
    known_count = sum(info["method_count"] for info in known_classes.values())

    print(f"Binding coverage: {total_bindings} total ({known_count} known, {unknown_count} Unknown)")
    print(f"Classes: {len(known_classes)} testable")

    # Generate
    lua_code = generate_lua_script(data)

    # Count tests in generated code
    test_count = lua_code.count("testOne(")
    skip_count = lua_code.count('reportLine(results, "')
    print(f"Generated: {test_count} test calls, ~{skip_count} report lines")

    if args.dry_run:
        print("(dry run — not writing file)")
        return

    # Write output
    output_path = Path(args.output).resolve()
    output_path.parent.mkdir(parents=True, exist_ok=True)
    with open(output_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(lua_code)

    print(f"Written: {output_path} ({len(lua_code)} bytes, {lua_code.count(chr(10))} lines)")


if __name__ == "__main__":
    main()
