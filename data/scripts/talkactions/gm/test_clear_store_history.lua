-- /test_clear_store_history
--
-- Wipes the caller account's `store_history` rows so every record/replay
-- of `tools/test_harness/cases/store_hireling/06_store_history.yaml` starts
-- from a deterministic empty page. The Canary gamestore module paginates
-- the 0xFE history response straight off `SELECT * FROM store_history`,
-- so without this reset the golden would drift every time a case earlier
-- in the run does a purchase.
--
-- Usage from test_harness YAML:
--     - type: say
--       text: "/test_clear_store_history"
--
-- Also clears `daily_reward_history` for the caller player because case
-- 07 (store_event_claim) + the daily-reward flow share the same "recent
-- events" widget in the store UI. Safe to run repeatedly.
--
-- Uses only `db.query(...)` and `player:getAccountId()` / `player:getGuid()`
-- — all standard bindings in both the Canary C++ and canary-rust Lua VMs.

local testClearStoreHistory = TalkAction("/test_clear_store_history")

function testClearStoreHistory.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local accountId = player:getAccountId()
	if accountId and accountId > 0 then
		db.query("DELETE FROM `store_history` WHERE `account_id` = " .. accountId)
	end

	local playerGuid = player:getGuid()
	if playerGuid and playerGuid > 0 then
		db.query("DELETE FROM `daily_reward_history` WHERE `player_id` = " .. playerGuid)
	end

	return true
end

testClearStoreHistory:separator(" ")
testClearStoreHistory:groupType("gamemaster")
testClearStoreHistory:register()
