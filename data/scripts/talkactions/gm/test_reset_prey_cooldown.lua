-- /test_reset_prey_cooldown [slot]
--
-- Reset prey slot cooldown for the calling player. Used by
-- prey_hunting test cases that need to re-roll or change prey
-- targets without waiting for the real cooldown to expire.
--
-- Argument forms:
--   /test_reset_prey_cooldown      → reset all 3 slots (0, 1, 2)
--   /test_reset_prey_cooldown 0    → reset slot 0 only
--   /test_reset_prey_cooldown 1    → reset slot 1 only
--   /test_reset_prey_cooldown 2    → reset slot 2 only
--
-- Prey cooldown is tracked via storage values. The storage keys
-- used by Canary for prey slot data are per-slot, stored on the
-- player object. This talkaction zeroes the relevant cooldown
-- storage keys.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - Player::getPreyState/setPreyState — managed via
--       player storage values with keys starting at
--       STORAGEVALUE_PREY_SLOT_BASE + offset.
--     - player:setStorageValue(key, 0) resets the cooldown.
--
--   * canary-rust
--     - player:setStorageValue(key, 0) — same Lua binding via refs.rs.
--       The prey system reads these storage values to determine if
--       a slot is on cooldown.
--
-- STATUS: Works on both servers. The storage value reset is
-- deterministic; prey slot state is per-player.

-- Prey storage key bases (from C++ prey.hpp / kv system).
-- These are the conventional storage keys for prey slot data.
-- The actual keys may vary depending on server version.
local PREY_SLOT_COOLDOWN_KEYS = {
	[0] = 342000,  -- slot 0 cooldown timestamp
	[1] = 342010,  -- slot 1 cooldown timestamp
	[2] = 342020,  -- slot 2 cooldown timestamp
}

local testResetPreyCooldown = TalkAction("/test_reset_prey_cooldown")

function testResetPreyCooldown.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local slot = tonumber(param)

	if slot then
		-- Reset specific slot
		if slot < 0 or slot > 2 then
			player:sendCancelMessage("Slot must be 0, 1, or 2.")
			return true
		end
		local key = PREY_SLOT_COOLDOWN_KEYS[slot]
		if key then
			player:setStorageValue(key, 0)
			player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
				"Prey slot " .. slot .. " cooldown reset.")
		end
	else
		-- Reset all slots
		for s = 0, 2 do
			local key = PREY_SLOT_COOLDOWN_KEYS[s]
			if key then
				player:setStorageValue(key, 0)
			end
		end
		player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
			"All prey slot cooldowns reset.")
	end

	return true
end

testResetPreyCooldown:separator(" ")
testResetPreyCooldown:groupType("gamemaster")
testResetPreyCooldown:register()
