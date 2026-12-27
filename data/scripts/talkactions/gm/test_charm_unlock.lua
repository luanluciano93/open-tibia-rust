-- /test_charm_unlock <charm_id>
--
-- Top up charm points generously so a subsequent BestiaryBuyCharm
-- action=0 payload for the given charm_id can succeed. Used as the
-- first setup step in prey_hunting/33_charm_list_active.
--
-- Cross-server API surface:
--   * Canary C++  : no direct "unlock charm" Lua method. The only
--                    path to flip an `unlockedRunesBit` is the
--                    0xE4 ClientCyclopediaBuyCharm C2S packet (which
--                    routes through IOBestiary::sendBuyCharmRune and
--                    debits charm points). This talkaction funds
--                    the caller's charm point pool so the C2S path
--                    taken by the test_harness YAML later on can
--                    succeed.
--   * canary-rust : charm points are not exposed in Lua at all, so
--                    this is effectively a no-op on Rust. The
--                    BestiaryBuyCharm payload sent by the YAML will
--                    still hit the Rust handler, which will fail
--                    the insufficient-points check.
--
-- The `charm_id` argument is logged and validated but not consumed
-- here directly — it is there so promotion_notes stay honest about
-- which rune the caller intends to unlock. The actual unlock is
-- performed by the `bestiary_buy_charm` action with action=0 in the
-- YAML right after this talkaction.
--
-- STATUS: Effective only on Canary. See
-- tools/test_harness/promotion_notes/cosmetics_charm_boss.md for
-- the full BLOCKED note on the Rust side.

local testCharmUnlock = TalkAction("/test_charm_unlock")

function testCharmUnlock.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local charmId = tonumber(param)
	if not charmId or charmId < 0 then
		player:sendCancelMessage("Usage: /test_charm_unlock <charm_id>")
		return true
	end

	-- Major charm tier-0 cost is at most ~1000 charm points in the
	-- default datapack (Wound = 600). 10000 is plenty of headroom
	-- even if a future datapack raises the cost.
	-- Canary: addCharmPoints → real; Rust: stub no-op.
	player:addCharmPoints(10000)

	return true
end

testCharmUnlock:separator(" ")
testCharmUnlock:groupType("gamemaster")
testCharmUnlock:register()
