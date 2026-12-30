-- /test_open_market
--
-- Force-open a market session for the calling player. Used by
-- houses_market/35_market_cancel_offer and 36_market_accept_offer
-- as a preamble step so subsequent MarketCreate/MarketCancel/
-- MarketAccept opcodes have a valid market session on the server.
--
-- The real market open flow requires the player to be at a depot and
-- send the MarketEnter C2S opcode (which checks depot proximity).
-- This talkaction bypasses that check by teleporting to a known depot
-- location and opening the depot chest, which triggers the server to
-- accept market commands.

local testOpenMarket = TalkAction("/test_open_market")

function testOpenMarket.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	-- Open the player's depot chest for their home town. This sets
	-- the internal "last depot id" on the player object, which is
	-- the gate check for subsequent market C2S packets.
	--
	-- `player:openMarket()` is not used on purpose: this follows the
	-- path of a player that opens the depot.
	local townId = player:getTown() and player:getTown():getId() or 8
	local depot = player:getDepotChest(townId, true)
	if depot then
		player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
			"Market session opened (depot " .. townId .. ").")
	else
		player:sendCancelMessage("Failed to open depot chest.")
	end

	return true
end

testOpenMarket:separator(" ")
testOpenMarket:groupType("gamemaster")
testOpenMarket:register()
