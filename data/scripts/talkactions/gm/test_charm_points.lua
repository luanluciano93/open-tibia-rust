-- /test_charm_points <amount>
--
-- Grant charm points to the caller so subsequent BestiaryBuyCharm
-- actions have enough currency to unlock/upgrade runes. Used by
-- prey_hunting/33_charm_list_active as a pre-state step.
--
-- Cross-server API surface:
--   * Canary C++  : player:addCharmPoints(amount) — real, delegates
--                    to IOBestiary::addCharmPoints (Player +=).
--                    Supports negative amounts (debit branch for
--                    unlock flow).
--   * canary-rust : NO Lua binding for charmPoints. Falls through to
--                    the Player __index stub in refs.rs:2606 → warn
--                    "Player:addCharmPoints() not implemented" and
--                    returns nil (safe, no crash).
--
-- STATUS: Canary-only effective. Rust-side charm_points remains 0,
-- so BestiaryBuyCharm unlock on Rust will emit sendFYIBox error and
-- Canary will emit the success packet — a REAL DIVERGENCE that
-- exposes the Rust gap. Still an improvement over MATCH-coincidental
-- since both handlers are actually hit with real state inputs.

local testCharmPoints = TalkAction("/test_charm_points")

function testCharmPoints.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local amount = tonumber(param)
	if not amount then
		player:sendCancelMessage("Usage: /test_charm_points <amount>")
		return true
	end

	player:addCharmPoints(amount)
	return true
end

testCharmPoints:separator(" ")
testCharmPoints:groupType("gamemaster")
testCharmPoints:register()
