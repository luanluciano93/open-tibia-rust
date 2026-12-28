-- /test_bestiary_progress <race_id> <kills>
--
-- Add bestiary kills to the caller for a specific monster race.
-- Used to reach the kill threshold that charm-assign paths require
-- (sendBuyCharmRune action=1 checks the race has been "completed").
--
-- Goes through player:addBestiaryKill, so crossing a stage announces it and the
-- last one gives the charm points.
--
-- Argument format: "<race_id> <kills>" — whitespace or comma
-- separated, matching the style of /test_teleport.

local testBestiaryProgress = TalkAction("/test_bestiary_progress")

function testBestiaryProgress.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end
	if #parts ~= 2 then
		player:sendCancelMessage("Usage: /test_bestiary_progress <race_id> <kills>")
		return true
	end

	local raceId = tonumber(parts[1])
	local kills = tonumber(parts[2])
	if not raceId or raceId < 1 or not kills or kills < 0 then
		player:sendCancelMessage("Usage: /test_bestiary_progress <race_id> <kills>")
		return true
	end

	local monsterType = MonsterType(raceId)
	if not monsterType then
		player:sendCancelMessage("Unknown race id.")
		return true
	end
	player:addBestiaryKill(monsterType:name(), kills)
	return true
end

testBestiaryProgress:separator(" ")
testBestiaryProgress:groupType("gamemaster")
testBestiaryProgress:register()
