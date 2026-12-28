-- /test_refresh_daily_reward
--
-- Reset the 24h cooldown on the caller's daily reward so the next
-- `CollectDailyReward` call lands on the "available today" branch
-- instead of "come back tomorrow".
--
-- Used by `store_reward/*.yaml` test cases whose shrine/panel collect
-- step must fire server-side reward logic on every record/replay run.
--
-- The storage keys are the ones of `data/XML/dailyrewards.xml`:
--   * 14899 — nextRewardTime
--   * 13412 — avoidDouble

local testRefreshDailyReward = TalkAction("/test_refresh_daily_reward")

function testRefreshDailyReward.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	player:setStorageValue(14899, 0)
	player:setStorageValue(13412, 0)
	player:setDailyReward(DAILY_REWARD_NOTCOLLECTED)

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
		"Daily reward cooldown reset (nextRewardTime=0, avoidDouble=0).")

	return true
end

testRefreshDailyReward:separator(" ")
testRefreshDailyReward:groupType("gamemaster")
testRefreshDailyReward:register()
