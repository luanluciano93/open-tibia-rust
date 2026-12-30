-- /test_unlock_mount <mount_id>
--
-- Grant ownership of a mount to the caller for the `tools/test_harness`
-- integration test suite. Used to pin pre-state for cosmetics cases
-- that need a pre-owned mount (e.g. cosmetics/21_toggle_mount_off).

local testUnlockMount = TalkAction("/test_unlock_mount")

function testUnlockMount.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local mountId = tonumber(param)
	if not mountId or mountId < 1 then
		player:sendCancelMessage("Usage: /test_unlock_mount <mount_id>")
		return true
	end

	player:addMount(mountId)
	return true
end

testUnlockMount:separator(" ")
testUnlockMount:groupType("gamemaster")
testUnlockMount:register()
