-- /test_refresh_daily_reward
--
-- Reset the 24h cooldown on the caller's daily reward so the next
-- `CollectDailyReward` call lands on the "available today" branch
-- instead of "come back tomorrow".
--
-- Used by `store_reward/*.yaml` test cases whose shrine/panel collect
-- step must fire server-side reward logic on every record/replay run.
--
-- Cross-server API surface:
--
--   * Canary C++ & canary-rust
--     - The daily reward module (`data/modules/scripts/daily_reward/`)
--       tracks the next-claim timestamp on storage key 14899 and the
--       anti-double-claim stamp on storage key 13412 (the
--       `DailyReward.storages.nextRewardTime` / `.avoidDouble`
--       constants). Zeroing both keys is exactly what
--       `/test_set_daystreak` already does for the streak path;
--       this helper isolates the cooldown-reset portion for cases
--       that do not care about the streak.
--
-- Storage keys mirror `DailyReward.storages` in
-- `data/modules/scripts/daily_reward/daily_reward.lua`:
--   * 14899 — nextRewardTime
--   * 13412 — avoidDouble (global, but also cleared on the player
--     side for safety)
--
-- We use the built-in `Player.setNextRewardTime(0)` helper from
-- `data/libs/functions/player.lua` when available, with a direct
-- `setStorageValue` fallback so this still works if the lib is not
-- loaded (e.g. headless test runner).

local testRefreshDailyReward = TalkAction("/test_refresh_daily_reward")

function testRefreshDailyReward.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	-- Prefer the official lib helper when present.
	if type(player.setNextRewardTime) == "function" then
		player:setNextRewardTime(0)
	else
		-- Fallback: write the storage key directly.
		player:setStorageValue(14899, 0)
	end

	-- Clear the "already claimed today" stamp too so the claim flow
	-- does not short-circuit on the avoidDouble check.
	player:setStorageValue(13412, 0)

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
		"Daily reward cooldown reset (nextRewardTime=0, avoidDouble=0).")

	return true
end

testRefreshDailyReward:separator(" ")
testRefreshDailyReward:groupType("gamemaster")
testRefreshDailyReward:register()
