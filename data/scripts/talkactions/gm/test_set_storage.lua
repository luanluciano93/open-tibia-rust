-- /test_set_storage <storage_key> <value>
--
-- Set a deterministic storage value on the caller. Used by the
-- storage_quest harness cases so the same Say packet can prepare
-- identical state on Canary and Rust before the real assertion step.

local testSetStorage = TalkAction("/test_set_storage")

function testSetStorage.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end

	local storageKey = tonumber(parts[1])
	local value = tonumber(parts[2])
	if not storageKey or value == nil then
		player:sendCancelMessage("Usage: /test_set_storage <storage_key> <value>")
		return true
	end

	player:setStorageValue(storageKey, value)
	player:sendTextMessage(
		MESSAGE_STATUS_CONSOLE_BLUE,
		string.format("Storage %d set to %d.", storageKey, value)
	)
	return true
end

testSetStorage:separator(" ")
testSetStorage:groupType("gamemaster")
testSetStorage:register()
