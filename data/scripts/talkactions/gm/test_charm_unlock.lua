-- /test_charm_unlock <charm_id>
--
-- Top up charm points generously so a subsequent BestiaryBuyCharm
-- action=0 payload for the given charm_id can succeed. Used as the
-- first setup step in prey_hunting/33_charm_list_active.

local testCharmUnlock = TalkAction("/test_charm_unlock")

function testCharmUnlock.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local charmId = tonumber(param)
	if not charmId or charmId < 0 then
		player:sendCancelMessage("Usage: /test_charm_unlock <charm_id>")
		return true
	end

	-- Major charm tier-0 cost is at most ~1000 charm points in the
	-- default datapack (Wound = 600). 10000 is plenty of headroom
	-- even if a future datapack raises the cost.
	player:addCharmPoints(10000)

	return true
end

testCharmUnlock:separator(" ")
testCharmUnlock:groupType("gamemaster")
testCharmUnlock:register()
