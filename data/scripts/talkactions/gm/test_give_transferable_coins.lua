-- /test_give_transferable_coins <amount>
--
-- Pins the caller's `accounts.coins_transferable` bucket to a known value
-- for `tools/test_harness/cases/store_hireling/05_store_request_transfer`.
-- The 0xFD `parseRequestTransferableCoins` path in gamestore.lua deducts
-- from the transferable-only sub-bucket, which is distinct from the main
-- Tibia Coins balance pinned by `/test_give_storecoins`.
--
-- Usage from test_harness YAML:
--     - type: say
--       text: "/test_give_transferable_coins 1000"
--
-- Backed by `Player:addTransferableCoins(n)` / `Player:getTransferableCoins()`
-- — both declared in Canary C++ under PlayerFunctions and available in
-- canary-rust via the same binding names.

local testGiveTransferableCoins = TalkAction("/test_give_transferable_coins")

function testGiveTransferableCoins.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local amount = tonumber(param)
	if not amount or amount < 0 then
		player:sendCancelMessage("Usage: /test_give_transferable_coins <amount>")
		return true
	end

	local current = player:getTransferableCoins() or 0
	if current > 0 then
		player:removeTransferableCoins(current)
	end
	if amount > 0 then
		player:addTransferableCoins(amount)
	end

	return true
end

testGiveTransferableCoins:separator(" ")
testGiveTransferableCoins:groupType("gamemaster")
testGiveTransferableCoins:register()
