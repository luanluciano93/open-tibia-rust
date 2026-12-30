-- /test_charm_points <amount>
--
-- Grant charm points to the caller so subsequent BestiaryBuyCharm
-- actions have enough currency to unlock/upgrade runes. Used by
-- prey_hunting/33_charm_list_active as a pre-state step.

local testCharmPoints = TalkAction("/test_charm_points")

function testCharmPoints.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local amount = tonumber(param)
	if not amount then
		player:sendCancelMessage("Usage: /test_charm_points <amount>")
		return true
	end

	player:addCharmPoints(amount)
	return true
end

testCharmPoints:separator(" ")
testCharmPoints:groupType("gamemaster")
testCharmPoints:register()
