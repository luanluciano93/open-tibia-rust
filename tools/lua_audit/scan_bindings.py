#!/usr/bin/env python3
"""
scan_bindings.py - Scanner de uso de bindings Lua no datapack.

Varre recursivamente data/scripts/ e data-otservbr-global/ procurando chamadas
de metodos Lua (player:getLevel(), Game.createMonster(), etc.) e gera:
  - binding_usage.txt      : relatorio legivel ordenado por frequencia
  - binding_coverage.json  : dados estruturados para automacao

Uso:
  python tools/lua_audit/scan_bindings.py [--root <projeto>] [--out <dir>]
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path

# ---------------------------------------------------------------------------
# Padroes de chamada de metodo/funcao Lua
# ---------------------------------------------------------------------------

# Variaveis comuns que indicam a classe do objeto
VARIABLE_CLASS_MAP = {
    # Player
    "player": "Player", "caster": "Player",
    "attacker": "Player", "killer": "Player", "owner": "Player",
    "leader": "Player", "member": "Player", "inviter": "Player",
    "invitee": "Player", "buyer": "Player", "seller": "Player",
    "sender": "Player", "receiver": "Player",
    "targetPlayer": "Player", "nplayer": "Player", "playerKiller": "Player",
    "mostDamageKiller": "Player", "mostdamagekiller": "Player",
    "lasthitkiller": "Player", "lastHitKiller": "Player",
    "pid": "Player", "cid": "Player", "playerId": "Player",
    "online": "Player",  # from Game.getPlayerByName loops
    # Creature (pode ser Player/Monster/NPC)
    "creature": "Creature", "self": "Creature",
    "target": "Creature", "master": "Creature",
    "spectator": "Creature", "spec": "Creature", "specCreature": "Creature",
    "topCreature": "Creature", "creatureTarget": "Creature",
    # Monster
    "monster": "Monster", "summon": "Monster",
    "boss": "Monster", "mid": "Monster",
    "targetMonster": "Monster",
    # NPC
    "npc": "NPC",
    # Item
    "item": "Item", "corpse": "Item", "reward": "Item",
    "loot": "Item", "container": "Item", "depot": "Item",
    "bag": "Item", "backpack": "Item", "equipment": "Item",
    "inbox": "Item", "decoKit": "Item", "leverItem": "Item",
    "tileItem": "Item", "lootObject": "Item", "itemEx": "Item",
    "moveitem": "Item", "tileitem": "Item", "item2": "Item",
    "thing": "Item", "inspectedThing": "Item",
    "trap": "Item", "stone": "Item", "basin": "Item",
    "vortex": "Item", "teleport": "Item", "stair": "Item",
    "entrance": "Item", "glyph": "Item",
    # Tile
    "tile": "Tile", "toTile": "Tile", "fromTile": "Tile",
    "ground": "Tile", "playerTile": "Tile", "sqm": "Tile",
    # Position
    "pos": "Position", "position": "Position",
    "fromPos": "Position", "toPos": "Position",
    "fromPosition": "Position", "toPosition": "Position",
    "centerPos": "Position", "targetPos": "Position",
    "frompos": "Position", "topos": "Position",
    "destination": "Position", "playerPosition": "Position",
    "spawnPos": "Position", "newpos": "Position",
    # Combat
    "combat": "Combat", "combat1": "Combat", "combat2": "Combat",
    "combatPhysical": "Combat", "combatEnergy": "Combat",
    "combatEarth": "Combat", "combatLargeRing": "Combat",
    "initCombat": "Combat", "randomCombat": "Combat",
    # Condition
    "condition": "Condition", "cond": "Condition",
    "condition2": "Condition", "meleeCondition": "Condition",
    "distanceCondition": "Condition", "defenseCondition": "Condition",
    # Spell
    "spell": "Spell", "conjureRune": "Spell",
    # Action / lever (Action-based)
    "action": "Action", "lever": "Action",
    # MoveEvent
    "moveevent": "MoveEvent", "moveEvent": "MoveEvent",
    "movements_enter_omruc_room": "MoveEvent",
    # TalkAction
    "talkAction": "TalkAction", "talkaction": "TalkAction",
    # CreatureEvent
    "creatureEvent": "CreatureEvent", "creatureevent": "CreatureEvent",
    "monsterCallback": "CreatureEvent",
    # GlobalEvent
    "globalEvent": "GlobalEvent", "globalevent": "GlobalEvent",
    "raid": "GlobalEvent",
    # Group
    "group": "Group",
    # Guild
    "guild": "Guild",
    # Party
    "party": "Party",
    # Vocation
    "vocation": "Vocation", "voc": "Vocation",
    # House
    "house": "House",
    # Town
    "town": "Town",
    # MonsterType
    "mType": "MonsterType", "monsterType": "MonsterType", "mtype": "MonsterType",
    "mt": "MonsterType",
    # NpcType
    "npcType": "NpcType",
    # ItemType
    "itemType": "ItemType", "iType": "ItemType", "it": "ItemType",
    # Rune (extends Spell)
    "rune": "Spell",
    # Weapon
    "weapon": "Weapon",
    # ModalWindow
    "window": "ModalWindow", "modal": "ModalWindow",
    # Loot
    "lootItem": "Loot",
    # MonsterSpell
    "monsterSpell": "MonsterSpell",
    # NetworkMessage
    "msg": "NetworkMessage", "message": "NetworkMessage",
    # OutputMessage
    "outputMsg": "OutputMessage",
    # Imbuement
    "imbuement": "Imbuement",
    # Zone
    "zone": "Zone",
    # NPC handler system (Canary Lua NPC framework)
    "npcHandler": "NpcHandler", "NpcHandler": "NpcHandler",
    "keywordHandler": "KeywordHandler", "KeywordHandler": "KeywordHandler",
    "FocusModule": "FocusModule",
    # KV store
    "kv": "KV", "kvSoulWar": "KV", "soulWarQuest": "KV",
    # Encounter system
    "encounter": "Encounter", "Encounter": "Encounter",
    # Hireling
    "hireling": "Hireling", "Hireling": "Hireling",
    # EventCallback
    "callback": "EventCallback",
    # Misc Lua patterns
    "param": "string", "name": "string", "str": "string",
    "source": "string", "ret": "string", "response": "string",
    "monsterName": "string", "skill": "string",
    # Keyword children (NPC subsystem)
    "travelKeyword": "KeywordNode", "stoneKeyword": "KeywordNode",
    "blessKeyword": "KeywordNode", "stakeKeyword": "KeywordNode",
    "travelNode": "KeywordNode", "keyword": "KeywordNode",
    "node1": "KeywordNode", "normalTravel": "KeywordNode",
    "missionGuide": "KeywordNode",
    # Table/set patterns
    "Set": "table", "monsters": "table", "variant": "table",
    "hazard": "table", "migration": "table", "charm": "table",
    # Misc objects
    "obj": "_dynamic",  # needs assignment tracking
    "machineOn": "Action",
    "teleportBoss": "Action",
    "ForgeMonster": "CreatureEvent",
    "Concoction": "table",
    # Single-letter vars commonly used in Canary scripts
    "p": "_dynamic",    # usually Player(cid) - assignment tracking will resolve
    "c": "_dynamic",    # usually Creature(cid) - assignment tracking will resolve
    "h": "_dynamic",    # usually House
    "v": "_dynamic",    # usually Vocation
    "i": "_dynamic",    # usually loop index (number)
    "t": "_dynamic",    # usually Tile or table
    "s": "_dynamic",    # usually string or table
    # Variables named after events/registrations
    "event": "_dynamic",  # CreatureEvent/MoveEvent/etc - assignment tracking
    "movement": "MoveEvent", "movementEnter": "MoveEvent",
    "movementExit": "MoveEvent", "exit": "MoveEvent",
    "deathEvent": "CreatureEvent",
    "talk": "TalkAction",
    "serverstartup": "GlobalEvent",
    # NPC child keywords
    "child": "KeywordNode", "childTravelNode": "KeywordNode",
    "node2": "KeywordNode", "node": "KeywordNode",
    "ring": "KeywordNode",  # in NPC scripts usually addChildKeyword results
    # Zone
    "zn": "Zone",
    # KV
    "kvBurning": "KV", "soulWarKV": "KV",
    # ModalWindow
    "modalWindow": "ModalWindow", "ModalWindow": "ModalWindow",
    "firstSealCloseMw": "ModalWindow",
    # Combat sub-objects (from Combat() constructor)
    "FamiliarHaste": "Combat",
    "cursed": "Combat", "berserk": "Combat", "mastermind": "Combat",
    "bullseye": "Combat", "antidote": "Combat", "transcendence": "Combat",
    "diamondArrow": "Combat", "burstArrow": "Combat", "poisonArrow": "Combat",
    "viperStar": "Combat", "fire": "Combat", "poison": "Combat",
    "poisonMod": "Combat", "drowning": "Combat", "swimming": "Combat",
    "exhaust": "Combat", "dawnportWeapon": "Combat",
    "clawOfTheNoxiousSpawn": "Combat", "bountyTalisman": "Combat",
    # Items (more specific names)
    "key": "Item", "lamp": "Item", "crystal": "Item",
    "bellow": "Item", "drawbridge": "Item", "form": "Item",
    "treasureChest": "Item", "basinOne": "Item", "basinTwo": "Item",
    "basinThree": "Item", "basinFour": "Item",
    "destroy": "Item", "closingDoor": "Item",
    "sacrificeTeleport": "Item", "bossTeleport": "Item",
    "converter": "Item", "guardian": "Item",
    "spheres": "Item", "vortexCrackler": "Item",
    "corymChests": "Item", "sewer": "Item", "riddle": "Item",
    "bla": "Item",  # used as dummy item var
    "power1": "Item", "wall": "Item", "walls": "Item",
    # Position extras
    "dicerCounter": "Position", "shrineEntrance": "Position",
    "magicEffect": "Position",
    # Creature extras
    "spy": "Creature", "tar": "Creature",
    "candidate": "Creature", "nictros": "Creature",
    "bossId": "Creature", "baeloc": "Creature",
    "myFamiliar": "Creature", "summon_t": "Creature",
    # MonsterType
    "newMonsterType": "MonsterType", "targetType": "MonsterType",
    # Callback / Action misc
    "callback": "EventCallback", "ladder": "Action",
    "beginTask": "Action",
    # String patterns
    "raceName": "string", "cName": "string", "type": "string",
    "looktype": "string",
    # Number/misc (not bindings)
    "var": "table",
    "BIT": "table",
    "setTaint": "table",
    "parent": "_dynamic",  # assignment tracking
    # Quest-specific KV
    "missionGuide": "KeywordNode",
    "mission4LostHerbs": "KeywordNode",
}

# Classes chamadas como static (ClassName.method())
STATIC_CLASSES = [
    "Game", "Creature", "Player", "Monster", "Npc",
    "Item", "ItemType", "MonsterType", "NpcType",
    "Position", "Combat", "Condition", "ModalWindow",
    "Spell", "Action", "MoveEvent", "TalkAction",
    "CreatureEvent", "GlobalEvent", "Vocation",
    "Guild", "Party", "Group", "House", "Town",
    "Weapon", "Zone", "Imbuement", "Loot",
    "MonsterSpell", "NetworkMessage", "OutputMessage",
    "EventCallback", "Webhook", "Bank",
    "configManager", "db", "result",
    "Encounter", "Hireling", "KV",
]

# Construtores (ClassName(...))
CONSTRUCTORS = [
    "Position", "Combat", "Condition", "ModalWindow",
    "Spell", "Action", "MoveEvent", "TalkAction",
    "CreatureEvent", "GlobalEvent", "Weapon",
    "MonsterSpell", "Loot", "Imbuement", "Zone",
    "EventCallback", "Encounter", "BossLever",
    "Player", "Creature", "Monster", "Tile",
    "Npc", "ItemType", "MonsterType", "NpcType",
    "Vocation", "Guild", "Party", "Group",
    "House", "Town", "NetworkMessage",
]

# Regex para chamada de metodo: variavel:metodo(
RE_METHOD_CALL = re.compile(r'\b(\w+):(\w+)\s*\(')

# Regex para chamada estatica: Classe.metodo(
RE_STATIC_CALL = re.compile(r'\b(' + '|'.join(re.escape(c) for c in STATIC_CLASSES) + r')\.(\w+)\s*\(')

# Regex para construtores: ClassName(
RE_CONSTRUCTOR = re.compile(r'\b(' + '|'.join(re.escape(c) for c in CONSTRUCTORS) + r')\s*\(')

# Regex para chamada encadeada simples: var:method1():method2(
# Capturamos a segunda chamada apos o primeiro :method()
RE_CHAINED = re.compile(r':(\w+)\s*\([^)]*\)\s*:(\w+)\s*\(')

# ---------------------------------------------------------------------------
# Assignment tracking patterns
# ---------------------------------------------------------------------------

# local var = ClassName(...)
RE_ASSIGN_CONSTRUCTOR = re.compile(
    r'local\s+(\w+)\s*=\s*(' +
    '|'.join(re.escape(c) for c in CONSTRUCTORS) +
    r')\s*\('
)

# local var = Game.createMonster/createNpc/createItem/...
RE_ASSIGN_GAME_CREATE = re.compile(
    r'local\s+(\w+)\s*=\s*Game\.(create\w+|getPlayer\w*|getCreature\w*|getMonster\w*|getNpc\w*)\s*\('
)

# local var = expr:getMethod()  -- return type hints
# Matches both simple (var:method()) and chained (Tile(pos):method()) patterns
RE_ASSIGN_METHOD_RETURN = re.compile(
    r'local\s+(\w+)\s*=\s*[^=\n]+?:(get\w+|add\w+|create\w+|kv|soulWarQuestKV|pulsatingEnergyKV)\s*\('
)

# local var = Tile(pos)
RE_ASSIGN_TILE = re.compile(r'local\s+(\w+)\s*=\s*Tile\s*\(')

# for _, var in ipairs/pairs(spectators) do
RE_FOR_LOOP_VAR = re.compile(
    r'for\s+[\w_,\s]+,\s*(\w+)\s+in\s+[ip]pairs\s*\(\s*(\w+)\s*\)'
)

# ---------------------------------------------------------------------------
# Function parameter inference
# ---------------------------------------------------------------------------

# Standard Canary callback signatures
CALLBACK_PARAM_TYPES = {
    "onUse": {
        0: "Player",    # player
        1: "Item",      # item
        2: "Position",  # fromPosition
        3: "Creature",  # target (can be Item too, but Creature is more common)
        4: "Position",  # toPosition
    },
    "onSay": {
        0: "Player",    # player
    },
    "onStepIn": {
        0: "Creature",  # creature
        1: "Item",      # item
        2: "Position",  # position
        3: "Position",  # fromPosition
    },
    "onStepOut": {
        0: "Creature",  # creature
        1: "Item",      # item
        2: "Position",  # position
        3: "Position",  # fromPosition
    },
    "onAddItem": {
        0: "Item",      # moveitem
        1: "Item",      # tileitem
        2: "Position",  # position
    },
    "onRemoveItem": {
        0: "Item",      # moveitem
        1: "Item",      # tileitem
        2: "Position",  # position
    },
    "onDeath": {
        0: "Creature",  # creature
        1: "Item",      # corpse
        2: "Creature",  # killer
        3: "Creature",  # mostDamageKiller
    },
    "onKill": {
        0: "Creature",  # creature (killer)
        1: "Creature",  # target
    },
    "onLogin": {
        0: "Player",    # player
    },
    "onLogout": {
        0: "Player",    # player
    },
    "onThink": {
        0: "Creature",  # creature (or interval for GlobalEvent)
    },
    "onAppear": {
        0: "Creature",  # creature
    },
    "onDisappear": {
        0: "Creature",  # creature
    },
    "onMove": {
        0: "Creature",  # creature
    },
    "onCloseChannel": {
        0: "Creature",  # creature
    },
    "onMoveItem": {
        0: "Player",    # player
        1: "Item",      # item
    },
    "onEquip": {
        0: "Player",    # player
        1: "Item",      # item
        2: "Position",  # position
    },
    "onDeEquip": {
        0: "Player",    # player
        1: "Item",      # item
        2: "Position",  # position
    },
    "onHealthChange": {
        0: "Creature",  # creature
        1: "Creature",  # attacker
    },
    "onManaChange": {
        0: "Creature",  # creature
        1: "Creature",  # attacker
    },
    "onTargetCombat": {
        0: "Creature",  # creature
        1: "Creature",  # target
    },
    "onHear": {
        0: "NPC",       # npc
        1: "Creature",  # creature
    },
    "onBuyItem": {
        0: "Player",    # player
    },
    "onSellItem": {
        0: "Player",    # player
    },
    "onTradeRequest": {
        0: "Player",    # player
        1: "Creature",  # target
    },
    "onLook": {
        0: "Player",    # player
    },
    "onExtendedOpcode": {
        0: "Player",    # player
    },
    "onTextEdit": {
        0: "Player",    # player
        1: "Item",      # item
    },
    "onRotateItem": {
        0: "Player",    # player
        1: "Item",      # item
    },
    "onModalWindow": {
        0: "Player",    # player
    },
    "onDropLoot": {
        0: "Monster",   # monster
        1: "Item",      # corpse
    },
    "onSpawn": {
        0: "Monster",   # monster
        1: "Position",  # position
    },
}

# Regex to capture function signatures
RE_FUNCTION_SIG = re.compile(
    r'function\s+\w+\.(on\w+)\s*\(([^)]*)\)'
)
RE_FUNCTION_LOCAL = re.compile(
    r'(?:local\s+)?function\s+(on\w+)\s*\(([^)]*)\)'
)

# Return type hints for method calls used in assignments
RETURN_TYPE_HINTS = {
    # Methods that return specific types
    "getGroup": "Group",
    "getGuild": "Guild",
    "getParty": "Party",
    "getVocation": "Vocation",
    "getPosition": "Position",
    "getHouse": "House",
    "getTown": "Town",
    "getTile": "Tile",
    "getContainer": "Item",
    "getItem": "Item",
    "getTopCreature": "Creature",
    "getTopVisibleCreature": "Creature",
    "getTarget": "Creature",
    "getMaster": "Creature",
    "getMonsterType": "MonsterType",
    "getNpcType": "NpcType",
    "getItemType": "ItemType",
    "getType": "ItemType",
    "getSlotItem": "Item",
    "addItem": "Item",
    "createItem": "Item",
    "getTopDownItem": "Item",
    "getTopTopItem": "Item",
    "getItemById": "Item",
    "getItemByType": "Item",
    "getItemByTopOrder": "Item",
    "getCorpseOwner": "Player",
    "getLeader": "Player",
    "getOwner": "Player",
    "getGround": "Item",
    "addChildKeyword": "KeywordNode",
    "addKeyword": "KeywordNode",
    "addAliasKeyword": "KeywordNode",
    "addGreetKeyword": "KeywordNode",
    "addFarewellKeyword": "KeywordNode",
    "addSpellKeyword": "KeywordNode",
    # Game.create* methods
    "createMonster": "Monster",
    "createNpc": "NPC",
    "createItem": "Item",
    "createTile": "Tile",
    # Game.get* methods
    "getPlayerByName": "Player",
    "getPlayerByGUID": "Player",
    "getCreatureByName": "Creature",
    "getMonsterByName": "Monster",
    "getNpcByName": "NPC",
    "getHouseByName": "House",
    "getHouseById": "House",
    "getTownByName": "Town",
    "getTownById": "Town",
    "getGuildByName": "Guild",
    "getGuildById": "Guild",
    # KV methods
    "kv": "KV",
    "soulWarQuestKV": "KV",
    "pulsatingEnergyKV": "KV",
    "scoped": "KV",
}

# Map Game.create*/get* to types
GAME_CREATE_TYPES = {
    "createMonster": "Monster",
    "createNpc": "NPC",
    "createItem": "Item",
    "createTile": "Tile",
    "getPlayerByName": "Player",
    "getPlayerByGUID": "Player",
    "getCreatureByName": "Creature",
    "getMonsterByName": "Monster",
    "getNpcByName": "NPC",
    "getPlayers": "Player",  # returns list but loop var will be Player
    "getSpectators": "Creature",  # returns list of creatures
}

# ---------------------------------------------------------------------------
# File path context inference
# ---------------------------------------------------------------------------

def infer_self_type_from_path(filepath: str) -> str:
    """Infer what 'self' likely refers to based on file path."""
    fp = filepath.replace("\\", "/").lower()

    if "/monster/" in fp or "/monsters/" in fp:
        return "Monster"
    if "/npc/" in fp or "/npcs/" in fp:
        return "NPC"
    if "/creaturescripts/" in fp:
        return "Creature"
    if "/actions/" in fp or "/talkactions/" in fp:
        return "Player"
    if "/movements/" in fp:
        return "Creature"
    if "/spells/" in fp:
        return "Spell"

    return "Creature"  # default for self


# ---------------------------------------------------------------------------
# Lua standard library methods (not bindings)
# ---------------------------------------------------------------------------

LUA_STRING_METHODS = {
    "lower", "upper", "sub", "gsub", "find", "match", "gmatch",
    "rep", "reverse", "byte", "char", "format", "len", "dump",
    "split", "trim", "titleCase",  # custom extensions in Canary
}

LUA_TABLE_METHODS = {
    "insert", "remove", "sort", "concat", "unpack", "pack",
    "move", "create",
}

# These are not bindings - skip them
SKIP_AS_NOT_BINDINGS = {
    "string", "table", "math", "io", "os", "debug",
    "coroutine", "package", "bit", "utf8",
}


def classify_variable(varname: str) -> str:
    """Classifica uma variavel pelo nome, retornando a classe provavel."""
    lower = varname.lower()

    # Busca direta
    if varname in VARIABLE_CLASS_MAP:
        return VARIABLE_CLASS_MAP[varname]

    # Busca case-insensitive
    for key, cls in VARIABLE_CLASS_MAP.items():
        if key.lower() == lower:
            return cls

    # Heuristicas por sufixo/prefixo
    if lower.endswith("player") or lower.startswith("player"):
        return "Player"
    if lower.endswith("monster") or lower.startswith("monster"):
        return "Monster"
    if lower.endswith("npc"):
        return "NPC"
    if lower.endswith("item") or lower.startswith("item"):
        return "Item"
    if lower.endswith("tile") or lower.startswith("tile"):
        return "Tile"
    if lower.endswith("pos") or lower.endswith("position"):
        return "Position"
    if lower.endswith("creature") or lower.startswith("creature"):
        return "Creature"
    if lower.endswith("condition") or lower.startswith("condition"):
        return "Condition"
    if lower.endswith("combat") or lower.startswith("combat"):
        return "Combat"
    if lower.endswith("spell") or lower.startswith("spell"):
        return "Spell"
    if lower.endswith("house") or lower.startswith("house"):
        return "House"
    if lower.endswith("town") or lower.startswith("town"):
        return "Town"
    if lower.endswith("guild") or lower.startswith("guild"):
        return "Guild"
    if lower.endswith("party") or lower.startswith("party"):
        return "Party"
    if lower.endswith("vocation") or lower.startswith("vocation"):
        return "Vocation"
    if lower.endswith("zone") or lower.startswith("zone"):
        return "Zone"
    if lower.endswith("keyword") or lower.startswith("keyword"):
        return "KeywordNode"
    if lower.endswith("handler"):
        return "NpcHandler"
    if lower.endswith("lever"):
        return "Action"
    if lower.endswith("action"):
        return "Action"

    return "Unknown"


def strip_comments(content: str) -> str:
    """Remove comentarios Lua de um arquivo."""
    lines = []
    in_block_comment = False
    for line in content.split("\n"):
        stripped = line.strip()

        # Block comments: --[[ ... ]]
        if in_block_comment:
            if "]]" in line:
                in_block_comment = False
            continue
        if stripped.startswith("--[["):
            if "]]" not in stripped[4:]:
                in_block_comment = True
            continue
        # Single line comments
        if stripped.startswith("--"):
            continue
        # Remove inline comments (mas cuidado com strings)
        comment_pos = line.find("--")
        if comment_pos > 0:
            # Heuristica simples: se -- esta fora de strings
            before = line[:comment_pos]
            if before.count('"') % 2 == 0 and before.count("'") % 2 == 0:
                line = before
        lines.append(line)

    return "\n".join(lines)


def build_local_type_map(code: str, filepath: str) -> dict:
    """
    Builds a mapping of variable names -> inferred types from assignments
    and function parameters in a single file.
    """
    type_map = {}

    # 1. Constructor assignments: local var = ClassName(...)
    for m in RE_ASSIGN_CONSTRUCTOR.finditer(code):
        varname = m.group(1)
        cls = m.group(2)
        # Map constructor class names to types
        ctor_types = {
            "Player": "Player", "Creature": "Creature",
            "Monster": "Monster", "Npc": "NPC", "NPC": "NPC",
            "Item": "Item", "Tile": "Tile",
            "Position": "Position", "Combat": "Combat",
            "Condition": "Condition", "ModalWindow": "ModalWindow",
            "Spell": "Spell", "Action": "Action",
            "MoveEvent": "MoveEvent", "TalkAction": "TalkAction",
            "CreatureEvent": "CreatureEvent", "GlobalEvent": "GlobalEvent",
            "Weapon": "Weapon", "Zone": "Zone",
            "Imbuement": "Imbuement", "Loot": "Loot",
            "MonsterSpell": "MonsterSpell", "EventCallback": "EventCallback",
            "Encounter": "Encounter", "BossLever": "Action",
            "ItemType": "ItemType", "MonsterType": "MonsterType",
            "NpcType": "NpcType", "Vocation": "Vocation",
            "Guild": "Guild", "Party": "Party", "Group": "Group",
            "House": "House", "Town": "Town",
            "NetworkMessage": "NetworkMessage",
        }
        if cls in ctor_types:
            type_map[varname] = ctor_types[cls]

    # 2. Game.create*/get* assignments
    for m in RE_ASSIGN_GAME_CREATE.finditer(code):
        varname = m.group(1)
        method = m.group(2)
        if method in GAME_CREATE_TYPES:
            type_map[varname] = GAME_CREATE_TYPES[method]

    # 3. Method return type assignments: local var = expr:getMethod()
    for m in RE_ASSIGN_METHOD_RETURN.finditer(code):
        varname = m.group(1)
        method = m.group(2)
        if method in RETURN_TYPE_HINTS:
            type_map[varname] = RETURN_TYPE_HINTS[method]

    # 4. Tile(pos) assignments
    for m in RE_ASSIGN_TILE.finditer(code):
        varname = m.group(1)
        type_map[varname] = "Tile"

    # 5. Function parameter inference from callback signatures
    for regex in (RE_FUNCTION_SIG, RE_FUNCTION_LOCAL):
        for m in regex.finditer(code):
            event_name = m.group(1)
            params_str = m.group(2).strip()
            if not params_str:
                continue
            params = [p.strip() for p in params_str.split(",")]

            if event_name in CALLBACK_PARAM_TYPES:
                param_types = CALLBACK_PARAM_TYPES[event_name]
                for i, param in enumerate(params):
                    if i in param_types and param not in type_map:
                        # Don't override explicit assignments
                        if param not in VARIABLE_CLASS_MAP:
                            type_map[param] = param_types[i]

    # 6. For loop variable inference from spectators pattern
    for m in RE_FOR_LOOP_VAR.finditer(code):
        loop_var = m.group(1)
        source_var = m.group(2)
        # spectators from Game.getSpectators -> Creature
        if "spectator" in source_var.lower():
            type_map[loop_var] = "Creature"

    # 7. Infer 'self' from file path
    self_type = infer_self_type_from_path(filepath)
    if "self" not in type_map:
        type_map["self"] = self_type

    return type_map


# ---------------------------------------------------------------------------
# Method-based type inference (last resort)
# ---------------------------------------------------------------------------

# Methods that are unique/distinctive to specific classes
# Only include methods that are unambiguous (exist in only one class)
METHOD_TO_CLASS = {
    # Creature-only methods
    "teleportTo": "Creature",
    "isMonster": "Creature",
    "isPlayer": "Creature",
    "isCreature": "Creature",
    "isNpc": "Creature",
    "getHealth": "Creature",
    "getMaxHealth": "Creature",
    "addHealth": "Creature",
    "sendTextMessage": "Creature",
    "sendChannelMessage": "Creature",
    "sendMagicEffect": "Position",  # Position:sendMagicEffect more common
    "getStorageValue": "Creature",
    "setStorageValue": "Creature",
    "registerEvent": "Creature",
    "unregisterEvent": "Creature",
    "getPreyLootPercentage": "Player",
    "canFightBoss": "Player",
    "setBossCooldown": "Player",
    "updateKillTracker": "Player",
    "hasBlessing": "Player",
    "getSex": "Player",
    "getEmptySlots": "Player",
    # Item-only methods
    "transform": "Item",
    "decay": "Item",
    "setAttribute": "Item",
    "setActionId": "Item",
    "getCorpseId": "MonsterType",
    "getClientId": "ItemType",
    "isWalkable": "Tile",
    "hasProperty": "Item",
    "getItem": "Item",  # could be Tile:getItem too
    "addItemEx": "Item",
    # Tile
    "hasFlag": "Tile",
    "isItem": "Item",  # Creature:isItem? no, Thing:isItem
    # Position
    "toPosition": "Position",
    # ModalWindow
    "addButton": "ModalWindow",
    "addChoice": "ModalWindow",
    "setDefaultEnterButton": "ModalWindow",
    "setDefaultEscapeButton": "ModalWindow",
    "sendToPlayer": "ModalWindow",
    "setTitle": "ModalWindow",
    "setMessage": "ModalWindow",
    "removeButton": "ModalWindow",
    "callButton": "ModalWindow",
    "clearButtons": "ModalWindow",
    "removeChoice": "ModalWindow",
    "callChoice": "ModalWindow",
    "clearChoices": "ModalWindow",
    "setDefaultCallback": "ModalWindow",
    # Combat
    "setParameter": "Combat",
    "setArea": "Combat",
    "setFormula": "Combat",
    "addArea": "Zone",  # Zone:addArea
    "subtractArea": "Zone",  # Zone:subtractArea
    "refresh": "Zone",
    "removePlayers": "Zone",
    "setPositions": "Zone",
    # Encounter
    "executeSpawn": "Encounter",
    "addAnimusMastery": "Encounter",
    "removeInvulnerable": "Encounter",
    "spawnMonsterIndex": "Encounter",
    "addMonster": "Encounter",
    # Registration
    "register": "Action",  # most common: Action:register()
    # KeywordNode
    "addChildKeyword": "KeywordNode",
    "addChildKeywordNode": "KeywordNode",
    "addChildShop": "KeywordNode",
    "addAliasKeyword": "KeywordNode",
    # KV
    "getDemotion": "KV",
    # Queue-like
    "enqueue": "table",
    "dequeue": "table",
    "peek": "table",
    "contains": "table",
    "isEmpty": "table",
    "isVip": "table",
    # File ops
    "write": "file",
    "read": "file",
    "close": "file",
    # Misc
    "autoAdvance": "table",
    "updateFlag": "table",
    "updateNumber": "table",
    "getNumber": "table",
    "active": "table",
    "raceId": "table",
    "start": "table",
    "finish": "table",
    "iter": "table",
    "clear": "table",
    "create": "table",
    "size": "table",
    "getSize": "Item",
    "getParameters": "table",
}


def infer_type_from_method(method: str) -> str:
    """
    Last-resort inference: try to guess the class from the method name.
    Returns None if the method is ambiguous.
    """
    return METHOD_TO_CLASS.get(method)


def scan_file(filepath: str) -> dict:
    """
    Escaneia um arquivo Lua e retorna dict de { (class, method): count }.
    """
    counts = defaultdict(int)

    try:
        with open(filepath, "r", encoding="utf-8", errors="replace") as f:
            content = f.read()
    except (IOError, OSError):
        return counts

    code = strip_comments(content)

    # Build local type map from assignments and parameters
    local_types = build_local_type_map(code, filepath)

    # Palavras-chave Lua a ignorar
    lua_keywords = {
        "function", "local", "return", "if", "then",
        "else", "elseif", "end", "for", "while", "do",
        "repeat", "until", "and", "or", "not", "in",
    }

    # 1. Chamadas de metodo: var:method(
    for match in RE_METHOD_CALL.finditer(code):
        varname = match.group(1)
        method = match.group(2)

        # Ignorar palavras-chave Lua
        if varname in lua_keywords:
            continue

        # Ignorar modulos Lua standard
        if varname in SKIP_AS_NOT_BINDINGS:
            continue

        # Check if the method is a string method called on a string var
        # (name:lower(), param:split(), etc.)
        if method in LUA_STRING_METHODS:
            # If variable is known as string, classify as string
            var_cls = local_types.get(varname) or classify_variable(varname)
            if var_cls in ("string", "Unknown", "_dynamic"):
                counts[("string", method)] += 1
                continue
            # Otherwise it might be a real binding on a known type
            counts[(var_cls, method)] += 1
            continue

        # Try local type map first (from assignment tracking)
        cls = local_types.get(varname)
        if cls and cls != "_dynamic":
            counts[(cls, method)] += 1
            continue

        # Fall through to global variable name classification
        cls = classify_variable(varname)

        # If still Unknown or _dynamic, try method-based inference
        if cls in ("Unknown", "_dynamic"):
            inferred = infer_type_from_method(method)
            if inferred:
                cls = inferred
            elif cls == "_dynamic":
                cls = "Unknown"  # normalize _dynamic -> Unknown for reporting

        counts[(cls, method)] += 1

    # 2. Chamadas estaticas: Class.method(
    for match in RE_STATIC_CALL.finditer(code):
        cls = match.group(1)
        method = match.group(2)
        counts[(cls, method)] += 1

    # 3. Construtores: ClassName(
    for match in RE_CONSTRUCTOR.finditer(code):
        cls = match.group(1)
        counts[(cls, "__constructor")] += 1

    # 4. Chamadas encadeadas: a:getX():getY(
    for match in RE_CHAINED.finditer(code):
        method1 = match.group(1)
        method2 = match.group(2)
        # O resultado de method1 define o tipo para method2
        if method1 in RETURN_TYPE_HINTS:
            cls2 = RETURN_TYPE_HINTS[method1]
            counts[(cls2, method2)] += 1

    return counts


def scan_directory(dirpath: str) -> dict:
    """Escaneia todos os .lua recursivamente."""
    total = defaultdict(int)
    file_count = 0

    for root, _dirs, files in os.walk(dirpath):
        for fname in files:
            if not fname.endswith(".lua"):
                continue
            fpath = os.path.join(root, fname)
            file_count += 1
            for key, count in scan_file(fpath).items():
                total[key] += count

    return total, file_count


def generate_report(all_counts: dict, file_count: int, output_dir: str):
    """Gera binding_usage.txt e binding_coverage.json."""

    # Agrupar por classe
    by_class = defaultdict(list)
    for (cls, method), count in all_counts.items():
        by_class[cls].append((method, count))

    # Ordenar cada classe por frequencia
    for cls in by_class:
        by_class[cls].sort(key=lambda x: -x[1])

    # Totais
    total_calls = sum(all_counts.values())
    total_unique = len(all_counts)
    unique_classes = len(by_class)

    # Count unknowns
    unknown_unique = len(by_class.get("Unknown", []))
    unknown_calls = sum(c for _, c in by_class.get("Unknown", []))

    # --- binding_usage.txt ---
    txt_path = os.path.join(output_dir, "binding_usage.txt")
    with open(txt_path, "w", encoding="utf-8") as f:
        f.write("=" * 78 + "\n")
        f.write("  LUA BINDING USAGE REPORT\n")
        f.write("=" * 78 + "\n")
        f.write(f"  Lua files scanned : {file_count}\n")
        f.write(f"  Total method calls: {total_calls}\n")
        f.write(f"  Unique bindings   : {total_unique}\n")
        f.write(f"  Classes found     : {unique_classes}\n")
        f.write(f"  Unknown bindings  : {unknown_unique} ({unknown_calls} calls)\n")
        f.write("=" * 78 + "\n\n")

        # Ordem de classes (mais importantes primeiro)
        class_order = [
            "Player", "Creature", "Item", "Monster", "NPC", "Tile",
            "Game", "Position", "Combat", "Condition", "Spell",
            "Action", "MoveEvent", "TalkAction", "CreatureEvent",
            "GlobalEvent", "ItemType", "MonsterType", "NpcType",
            "Group", "Guild", "Party", "Vocation", "House", "Town",
            "Weapon", "ModalWindow", "EventCallback", "Zone",
            "Loot", "MonsterSpell", "NetworkMessage", "OutputMessage",
            "Imbuement", "Webhook", "Bank", "configManager", "db", "result",
            # Non-binding categories (Lua NPC framework, KV, etc.)
            "NpcHandler", "KeywordHandler", "KeywordNode", "FocusModule",
            "KV", "Encounter", "Hireling",
            "string", "table",
        ]

        # Primeiro listar classes conhecidas, depois Unknown
        seen = set()
        for cls in class_order:
            if cls in by_class:
                seen.add(cls)
                methods = by_class[cls]
                class_total = sum(c for _, c in methods)
                f.write("-" * 78 + "\n")
                f.write(f"  {cls} ({len(methods)} methods, {class_total} calls)\n")
                f.write("-" * 78 + "\n")
                for method, count in methods:
                    bar = "#" * min(count, 50)
                    f.write(f"  {count:6d}  {cls}:{method}()  {bar}\n")
                f.write("\n")

        # Classes nao listadas
        for cls in sorted(by_class.keys()):
            if cls in seen:
                continue
            methods = by_class[cls]
            class_total = sum(c for _, c in methods)
            f.write("-" * 78 + "\n")
            f.write(f"  {cls} ({len(methods)} methods, {class_total} calls)\n")
            f.write("-" * 78 + "\n")
            for method, count in methods:
                bar = "#" * min(count, 50)
                f.write(f"  {count:6d}  {cls}:{method}()  {bar}\n")
            f.write("\n")

        # TOP 50 global (todas as classes)
        f.write("=" * 78 + "\n")
        f.write("  TOP 50 BINDINGS (ALL CLASSES)\n")
        f.write("=" * 78 + "\n")
        all_sorted = sorted(all_counts.items(), key=lambda x: -x[1])
        for i, ((cls, method), count) in enumerate(all_sorted[:50]):
            f.write(f"  {i+1:3d}. {count:6d}  {cls}:{method}()\n")

    # --- binding_coverage.json ---
    json_path = os.path.join(output_dir, "binding_coverage.json")
    coverage = {
        "meta": {
            "files_scanned": file_count,
            "total_calls": total_calls,
            "unique_bindings": total_unique,
            "classes_found": unique_classes,
            "unknown_unique": unknown_unique,
            "unknown_calls": unknown_calls,
        },
        "by_class": {},
        "all_bindings": [],
    }

    for cls in sorted(by_class.keys()):
        methods = by_class[cls]
        coverage["by_class"][cls] = {
            "method_count": len(methods),
            "total_calls": sum(c for _, c in methods),
            "methods": [{"name": m, "calls": c} for m, c in methods],
        }

    all_sorted = sorted(all_counts.items(), key=lambda x: -x[1])
    for (cls, method), count in all_sorted:
        coverage["all_bindings"].append({
            "class": cls,
            "method": method,
            "calls": count,
        })

    with open(json_path, "w", encoding="utf-8") as f:
        json.dump(coverage, f, indent=2, ensure_ascii=False)

    return txt_path, json_path


def main():
    parser = argparse.ArgumentParser(
        description="Scan Lua datapack for binding usage."
    )
    parser.add_argument(
        "--root", default=None,
        help="Project root directory (default: auto-detect)"
    )
    parser.add_argument(
        "--out", default=None,
        help="Output directory (default: tools/lua_audit/)"
    )
    args = parser.parse_args()

    # Auto-detect root
    if args.root:
        root = Path(args.root)
    else:
        # Tentar encontrar a raiz do projeto
        script_dir = Path(__file__).resolve().parent
        root = script_dir.parent.parent  # tools/lua_audit/ -> tools/ -> project root
        if not (root / "data").exists():
            root = Path.cwd()

    output_dir = args.out or str(root / "tools" / "lua_audit")
    os.makedirs(output_dir, exist_ok=True)

    # Diretorios do datapack
    data_dirs = [
        root / "data" / "scripts",
        root / "data-otservbr-global",
        root / "data" / "libs",
    ]

    print(f"Project root: {root}")
    print(f"Output dir  : {output_dir}")
    print()

    all_counts = defaultdict(int)
    total_files = 0

    for dpath in data_dirs:
        if not dpath.exists():
            print(f"  SKIP (not found): {dpath}")
            continue
        counts, fcount = scan_directory(str(dpath))
        total_files += fcount
        for key, count in counts.items():
            all_counts[key] += count
        print(f"  Scanned: {dpath.name:30s}  ({fcount} files)")

    print()
    print(f"Total files scanned: {total_files}")
    print(f"Unique bindings    : {len(all_counts)}")
    print(f"Total method calls : {sum(all_counts.values())}")
    print()

    txt_path, json_path = generate_report(all_counts, total_files, output_dir)

    print(f"Report: {txt_path}")
    print(f"JSON  : {json_path}")

    # Resumo por classe
    by_class = defaultdict(int)
    by_class_unique = defaultdict(int)
    for (cls, _method), count in all_counts.items():
        by_class[cls] += count
        by_class_unique[cls] += 1

    print()
    print(f"{'Class':20s} {'Unique':>8s} {'Calls':>8s}")
    print("-" * 40)
    for cls in sorted(by_class.keys(), key=lambda c: -by_class[c]):
        print(f"{cls:20s} {by_class_unique[cls]:8d} {by_class[cls]:8d}")


if __name__ == "__main__":
    main()
