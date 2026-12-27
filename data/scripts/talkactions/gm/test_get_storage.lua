-- /test_get_storage <storage_key>
--
-- Read back a deterministic storage value from the caller. The output
-- string is intentionally short and stable for record/replay use.

local testGetStorage = TalkAction("/test_get_storage")

function testGetStorage.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local storageKey = tonumber((param or ""):match("^%s*(-?%d+)%s*$"))
	if not storageKey then
		player:sendCancelMessage("Usage: /test_get_storage <storage_key>")
		return true
	end

	local value = player:getStorageValue(storageKey)
	player:sendTextMessage(
		MESSAGE_STATUS_CONSOLE_BLUE,
		string.format("Storage %d = %d.", storageKey, value)
	)
	return true
end

testGetStorage:separator(" ")
testGetStorage:groupType("gamemaster")
testGetStorage:register()
