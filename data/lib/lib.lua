-- lib.lua — Core library loaded by global.lua
-- Defines global utilities needed by all scripts.
-- In Canary C++, this was built into the engine. In Rust, we provide it as a Lua file.

-- Result/DB query result (used by compat.lua)
-- In Canary C++, this is populated by db.storeQuery()
Result = {
	getNumber = function(self, ...) return 0 end,
	getString = function(self, ...) return "" end,
	getStream = function(self, ...) return "" end,
	getDataInt = function(self, ...) return 0 end,
	getDataLong = function(self, ...) return 0 end,
	getDataString = function(self, ...) return "" end,
	getDataStream = function(self, ...) return "" end,
	free = function(self) end,
	next = function(self) return false end,
}
result = Result

-- String helper
function string.starts(str, start)
	return str:sub(1, #start) == start
end

function string.trim(str)
	return str:match("^%s*(.-)%s*$")
end

function string.split(str, sep)
	local res = {}
	for part in str:gmatch("[^" .. sep .. "]+") do
		table.insert(res, part)
	end
	return res
end

-- Table helpers
function table.contains(t, value)
	for _, v in pairs(t) do
		if v == value then return true end
	end
	return false
end

function table.find(t, value)
	for k, v in pairs(t) do
		if v == value then return k end
	end
	return nil
end

function table.count(t)
	local count = 0
	for _ in pairs(t) do count = count + 1 end
	return count
end

function table.maxn(t)
	local max = 0
	for k in pairs(t) do
		if type(k) == "number" and k > max then max = k end
	end
	return max
end

-- isInArray (legacy compat)
function isInArray(array, value)
	return table.contains(array, value)
end

-- Position helper — SO registrar se o Rust nao registrou como callable table
if type(Position) ~= "table" then
	function Position(x, y, z)
		if type(x) == "table" then
			return { x = x.x or 0, y = x.y or 0, z = x.z or 0 }
		end
		return { x = x or 0, y = y or 0, z = z or 0 }
	end
end

-- Dummy functions — SO registrar se o Rust nao registrou
if not addEvent then
	function addEvent(callback, delay, ...) return 0 end
end
if not stopEvent then
	function stopEvent(eventId) end
end
-- EventCallback ja registrado pelo Rust, nao sobrescrever

-- Storage helpers — usar auto-vivifying table para Storage.Quest.xxx.yyy
if not Storage or type(Storage) ~= "table" or not getmetatable(Storage) then
	local function AutoVivify()
		return setmetatable({}, {
			__index = function(self, key)
				local t = AutoVivify()
				rawset(self, key, t)
				return t
			end,
			__call = function(self, ...) return 0 end,
		})
	end
	Storage = AutoVivify()
end
PlayerStorageKeys = PlayerStorageKeys or {}
GlobalStorageKeys = GlobalStorageKeys or {}
GlobalStorage = {
	get = function(key) return 0 end,
	set = function(key, value) end,
}
-- kv ja registrado pelo Rust com metatable, nao sobrescrever
if not kv then
	KV = {
		get = function(key) return nil end,
		set = function(key, value) end,
		scoped = function(scope)
			return {
				get = function(key) return nil end,
				set = function(key, value) end,
			}
		end,
	}
end

-- KV() callable fallback for legacy scripts that expect an instance-like
-- object. Per-scope KV instances are created via player:kvScope() in Rust;
-- this keeps `KV(prefix)` callable so binding tests and old scripts that
-- assume a constructor do not error out.
if type(KV) ~= "function" and (type(KV) ~= "table" or not (getmetatable(KV) and getmetatable(KV).__call)) then
	local _kv_static = KV
	KV = setmetatable({}, {
		__call = function(_, prefix)
			return setmetatable({_prefix = prefix or ""}, {__index = function() return nil end})
		end,
		__index = function(_, k)
			if type(_kv_static) == "table" then return _kv_static[k] end
			return nil
		end,
	})
end

-- toKey utility (59 scripts need this)
function toKey(str)
	if type(str) == "number" then return str end
	if type(str) == "string" then return str:lower():gsub("%s+", "_") end
	return tostring(str)
end

-- TOWNS_LIST (populated from map towns)
TOWNS_LIST = {}

-- CustomDoorTable (for door scripts)
CustomDoorTable = {}

-- Variant — used for combat targeting/parameters
Variant = setmetatable({}, {
	__call = function(self, ...) return {} end,
	__index = function(t, k) return function(...) return {} end end,
})

-- NumberVariant — common variant type
function NumberVariant(n) return { type = "number", value = n or 0 } end
function StringVariant(s) return { type = "string", value = s or "" } end
function PositionVariant(pos) return { type = "position", value = pos or Position(0,0,0) } end

-- createConditionObject — cria instancias Condition
function createConditionObject(condType, ...)
	return Condition(condType, ...)
end

-- logger — SO registrar se o Rust nao registrou
if not logger then
	logger = {
		info = function(...) end,
		warn = function(...) end,
		error = function(...) end,
		debug = function(...) end,
		trace = function(...) end,
	}
end

-- Classes do jogo — o Rust registra os principals via mlua.
-- Aqui adicionamos fallback para classes que o Rust ainda nao registra
-- ou que precisam de metodos estaticos extras.

local function makeGameClass(name)
	local cls = {}
	local mt = {
		__call = function(self, ...)
			return setmetatable({}, { __index = function(t, k) return function(...) return nil end end })
		end,
		__index = function(t, k)
			return function(...) return nil end
		end,
	}
	return setmetatable(cls, mt)
end

-- So aplicar fallback se o global NAO foi registrado pelo Rust
Teleport = Teleport or makeGameClass("Teleport")
ItemClassification = ItemClassification or makeGameClass("ItemClassification")
SoulPit = SoulPit or makeGameClass("SoulPit")
NpcType = NpcType or makeGameClass("NpcType")
MonsterType = MonsterType or makeGameClass("MonsterType")
SoulWarQuest = SoulWarQuest or {}
Outfit = Outfit or makeGameClass("Outfit")

-- Garantir callable: o Rust pode registrar globais como tabelas regulares
-- (sem __call). Para classes que scripts esperam invocar via construtor —
-- ex: `NpcType("rat")` em data-otservbr-global/npc/*.lua — adicionamos um
-- __call fallback que delega ao registerNpcType (se existir) e devolve uma
-- tabela com __index para a classe original.
local function ensureCallable(name)
	local cls = _G[name]
	if cls == nil then return end
	local mt = getmetatable(cls)
	if mt and type(mt.__call) == "function" then return end
	if type(cls) == "function" then return end
	local newMt = mt or {}
	newMt.__call = function(_, arg)
		return setmetatable({_name = arg or ""}, {
			__index = function(_, k)
				if type(cls) == "table" then return cls[k] end
				return nil
			end,
			__newindex = function(self, k, v) rawset(self, k, v) end,
		})
	end
	setmetatable(cls, newMt)
end
ensureCallable("NpcType")
ensureCallable("MonsterType")
ensureCallable("Teleport")
ensureCallable("ItemClassification")
ensureCallable("SoulPit")
ensureCallable("Outfit")

-- As classes principais ja sao registradas pelo Rust como tabelas callable+indexaveis.
-- Nao precisamos de fallback aqui — Player, Creature, Item, Tile, Monster, Npc, Container,
-- Guild, Party, Town, House, Vocation ja estao disponiveis.

-- ── Lua 5.4 compat ─────────────────────────────────────────────
-- Em Lua 5.1/LuaJIT, unpack era global. Em Lua 5.4, so table.unpack.
if not unpack then
	unpack = table.unpack
end

-- ── SPEECHBUBBLE enums (usados por NPC scripts) ────────────────
SPEECHBUBBLE_NONE = SPEECHBUBBLE_NONE or 0
SPEECHBUBBLE_NORMAL = SPEECHBUBBLE_NORMAL or 1
SPEECHBUBBLE_TRADE = SPEECHBUBBLE_TRADE or 2
SPEECHBUBBLE_QUEST = SPEECHBUBBLE_QUEST or 3
SPEECHBUBBLE_QUESTTRADER = SPEECHBUBBLE_QUESTTRADER or 4
SPEECHBUBBLE_TRAVELER = SPEECHBUBBLE_TRAVELER or 5
SPEECHBUBBLE_HIRELING = SPEECHBUBBLE_HIRELING or 7

-- ── Stubs para funcoes globais usadas por scripts ──────────────
if not addOutfitCondition then
	function addOutfitCondition(condition, outfit) end
end

-- WorldBoard (usado por world_changes e NPC scripts)
if not WorldBoard then
	WorldBoard = {}
end

-- ── NPC library (npcHandler, KeywordHandler, etc.) ─────────────
-- O npclib DEVE ser carregado ANTES dos NPC scripts (data-otservbr-global/npc/)
-- mas DEPOIS dos libs (data/libs/) que definem Blessings, getFormattedWorldTime, etc.
-- CORE_DIRECTORY e "data" (setado pelo Rust antes de carregar global.lua)
-- Limpar stubs Rust para que o npclib possa definir as classes reais
-- (o npclib usa "if X == nil then" para verificar se precisa definir)
NpcHandler = nil
KeywordHandler = nil
KeywordNode = nil
StdModule = nil
FocusModule = nil
Modules = nil

-- Carregar npclib diretamente (CORE_DIRECTORY = "data")
dofile("data/npclib/npc.lua")
dofile("data/npclib/npc_system/npc_handler.lua")
dofile("data/npclib/npc_system/keyword_handler.lua")
dofile("data/npclib/npc_system/modules.lua")
dofile("data/npclib/npc_system/custom_modules.lua")
dofile("data/npclib/npc_system/bank_system.lua")
