-- /test_bosstiary_unlock <boss_race_id>
--
-- Pre-seed boss kill progress and slot state so `sendBosstiarySlots`
-- emits non-empty bytes on both servers. Used by cyclopedia/
-- 30_bosstiary_slots as the first setup step.
--
-- Recommended raceId: 210 ("The Evil Eye") — NEMESIS rarity, only
-- 1 kill needed for level 1 per `io_bosstiary.hpp:47`. RARITY_BANE
-- races (e.g. Black Knight raceId 46) would need 25 kills for the
-- first level bump.

local testBosstiaryUnlock = TalkAction("/test_bosstiary_unlock")

function testBosstiaryUnlock.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local raceId = tonumber(param)
	if not raceId or raceId < 1 then
		player:sendCancelMessage("Usage: /test_bosstiary_unlock <boss_race_id>")
		return true
	end

	local monsterType = MonsterType(raceId)
	if not monsterType then
		player:sendCancelMessage("Unknown race id.")
		return true
	end
	player:addBosstiaryKill(monsterType:name(), 1000)

	-- Slot 2 unlocks with 1500 points.
	player:setBossPoints(1500)

	return true
end

testBosstiaryUnlock:separator(" ")
testBosstiaryUnlock:groupType("gamemaster")
testBosstiaryUnlock:register()
