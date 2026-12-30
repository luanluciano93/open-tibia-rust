-- /test_populate_prey_list <slot>
--
-- Seed a deterministic 9-monster grid on the specified prey slot and
-- mark the slot as `PreyDataState_Selection` so subsequent
-- MonsterSelection / Option actions land on the happy path instead of
-- erroring on an empty list.
--
-- Used by prey_hunting/01_prey_select_creature.yaml and
-- prey_hunting/04_prey_bonus_select.yaml from sessão 19.

local PREY_SLOT_MONSTER_LIST_BASE = 342100 -- slot 0..2 = 342100+slot*16 + idx
local PREY_SLOT_STATE_BASE        = 342200 -- slot state (3 = Selection)
local PREY_SLOT_RACE_BASE         = 342300 -- slot selected race id (mirror)

local DETERMINISTIC_LIST = { 40, 49, 59, 54, 22, 32, 14, 19, 3 }
local STATE_SELECTION = 3

local testPopulatePreyList = TalkAction("/test_populate_prey_list")

function testPopulatePreyList.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local slot = tonumber(param)
	if not slot or slot < 0 or slot > 2 then
		player:sendCancelMessage("Usage: /test_populate_prey_list <0|1|2>")
		return true
	end

	-- Unlock the third slot if needed (no-op for slot 0/1).
	if slot == 2 then
		player:preyThirdSlot(true)
	end

	-- Stamp the 9 monster race ids on the conventional storage keys.
	-- Layout: base + slot*16 + idx  (16 slots per list reserves room
	-- for extended grids in future revisions; only idx 0..8 are used).
	for idx = 1, #DETERMINISTIC_LIST do
		local key = PREY_SLOT_MONSTER_LIST_BASE + slot * 16 + (idx - 1)
		player:setStorageValue(key, DETERMINISTIC_LIST[idx])
	end

	-- Mark slot state as Selection.
	player:setStorageValue(PREY_SLOT_STATE_BASE + slot, STATE_SELECTION)
	-- Clear any previously selected race so the selection action is
	-- visible in the first MonsterSelection packet.
	player:setStorageValue(PREY_SLOT_RACE_BASE + slot, 0)

	-- Keep the cooldown at 0 so reroll is immediate.
	local cdKey = ({ [0] = 342000, [1] = 342010, [2] = 342020 })[slot]
	if cdKey then
		player:setStorageValue(cdKey, 0)
	end

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
		"Prey slot " .. slot .. " seeded with " .. #DETERMINISTIC_LIST ..
		" monsters, state=Selection.")

	return true
end

testPopulatePreyList:separator(" ")
testPopulatePreyList:groupType("gamemaster")
testPopulatePreyList:register()
