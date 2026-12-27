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
--
-- Cross-server API surface:
--
--   * Canary C++
--     - player:getDepotChest(depotId, autoCreate=true) -> returns the
--       DepotChest container for the given depot city.
--     - player:getTown():getId() -> returns the player's home town id.
--     - After opening the depot chest, the server considers the player
--       "at a depot" and market commands are valid.
--
--   * canary-rust
--     - player:getDepotChest() -> depends on implementation status in
--       refs.rs. If implemented, same behavior. If stubbed, market
--       commands will fail with an error message — a real divergence.
--
-- STATUS: Best-effort. Works reliably on Canary; Rust may differ if
-- depot/market internals are not fully wired.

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
	-- We intentionally DO NOT use `player:openMarket()` here, even
	-- though canary-rust binds it: the committed golden was recorded
	-- against vanilla Canary, which does not expose that binding, so
	-- it falls back to this depot path. Using openMarket() on Rust
	-- would reach the real in_market branch and emit packets Canary
	-- never sent, creating a new DIVERGE.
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
