-- /test_give_storecoins <amount>
--
-- Pins the caller's `accounts.coins` (GameStore "Tibia Coins" bucket) to a
-- known value for the `tools/test_harness` store_hireling suite. The store
-- module checks `player:getTibiaCoins()` before every 0xFC
-- purchase path, so without a non-zero balance the purchase flow short-
-- circuits into an error toast and the generated golden is meaningless.
--
-- Usage from test_harness YAML:
--     - type: say
--       text: "/test_give_storecoins 5000"
--
-- Because accounts.coins is account-scoped (not character-scoped), calling
-- this with one seed char affects every other character on the same test
-- account — that's intended for reproducible recordings.
--
-- Uses `Player:addTibiaCoins(n)` and `Player:getTibiaCoins()`, as in Crystal.

local testGiveStoreCoins = TalkAction("/test_give_storecoins")

function testGiveStoreCoins.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local amount = tonumber(param)
	if not amount or amount < 0 then
		player:sendCancelMessage("Usage: /test_give_storecoins <amount>")
		return true
	end

	local current = player:getTibiaCoins() or 0
	if current > 0 then
		player:removeTibiaCoins(current)
	end
	if amount > 0 then
		player:addTibiaCoins(amount)
	end

	return true
end

testGiveStoreCoins:separator(" ")
testGiveStoreCoins:groupType("gamemaster")
testGiveStoreCoins:register()
