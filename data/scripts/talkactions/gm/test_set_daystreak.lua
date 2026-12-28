-- /test_set_daystreak <streak>
--
-- Sets the caller's current day-streak + streak-level to a known value for
-- the `tools/test_harness` store_hireling suite. Case 07 (store_event_claim)
-- and any future daily-reward case need this pinned so the server-side
-- reward table walks a deterministic path on every record/replay pair.
--
-- Usage from test_harness YAML:
--     - type: say
--       text: "/test_set_daystreak 3"
--
-- Accepts an integer in 0..6 (the daily-reward table is weekly). Values
-- outside that range are clamped. Also zeroes the next-reward-time cooldown
-- so case 31 (shrine_collect_items) can be recorded repeatedly without
-- waiting 24h between runs.
--
-- The storage keys are the ones of `data/XML/dailyrewards.xml`.

local testSetDayStreak = TalkAction("/test_set_daystreak")

function testSetDayStreak.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local streak = tonumber(param)
	if not streak then
		player:sendCancelMessage("Usage: /test_set_daystreak <streak 0..6>")
		return true
	end

	if streak < 0 then
		streak = 0
	elseif streak > 6 then
		streak = 6
	end

	player:setStorageValue(14897, streak)
	player:kv():scoped("daily-reward"):set("streak", streak)
	player:setStorageValue(14899, 0)
	player:setDailyReward(DAILY_REWARD_NOTCOLLECTED)

	return true
end

testSetDayStreak:separator(" ")
testSetDayStreak:groupType("gamemaster")
testSetDayStreak:register()
