-- /test_unlock_prey_slot <slot>
--
-- Force-unlock the given prey slot (0..2) for the caller regardless of
-- level / premium status so prey cases can exercise slot 2 flows on a
-- fresh seed character.
--
-- Used by prey_hunting/boss_quest test cases that pick
-- `slot: 2` on a character whose natural premium/level gate would keep
-- that slot Locked.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - player:preyThirdSlot(true) — toggles the KV flag that the prey
--       slot state machine checks when deciding whether slot 2 is
--       Locked vs Inactive.
--     - player:setStorageValue(PREY_UNLOCK_KEY, 1) — backup storage
--       key some datapacks use to override the unlock gate.
--
--   * canary-rust
--     - player:preyThirdSlot(true) — refs.rs:4707, sets
--       `player.prey_third_slot = true`. Does NOT transition the slot
--       state from Locked → Inactive on its own; the next prey handler
--       tick promotes it.
--     - player:setStorageValue(342030, 1) — Rust does not currently
--       read this key, but setting it is a safe no-op so the same
--       YAML runs on both servers.
--
-- Contract (from NEEDS_HELPERS.md):
--   - Force-unlock slot `<slot>` regardless of character level /
--     premium status. Slot 2 is Locked on fresh seeds and silently
--     errors when targeted.
--
-- Limitations:
--   - On canary-rust, slot 0/1 are already unlocked by default (state
--     starts at Inactive). For slot 2, `preyThirdSlot(true)` sets the
--     flag; the slot itself transitions on the next prey handler touch.
--   - We also zero the cooldown timestamp so an immediate reroll does
--     not hit the "too soon" branch.

local PREY_SLOT_COOLDOWN_KEYS = {
	[0] = 342000,
	[1] = 342010,
	[2] = 342020,
}
local PREY_UNLOCK_FLAG_KEY = 342030 -- datapack-level mirror of preyThirdSlot

local testUnlockPreySlot = TalkAction("/test_unlock_prey_slot")

function testUnlockPreySlot.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local slot = tonumber(param)
	if not slot or slot < 0 or slot > 2 then
		player:sendCancelMessage("Usage: /test_unlock_prey_slot <0|1|2>")
		return true
	end

	-- Zero the cooldown timestamp on the target slot so the next reroll
	-- is always free.
	local cdKey = PREY_SLOT_COOLDOWN_KEYS[slot]
	if cdKey then
		player:setStorageValue(cdKey, 0)
	end

	-- Slot 2 is the only one actually gated by the third-slot flag on
	-- fresh seed characters. For slot 0/1 this is a no-op.
	if slot == 2 then
		player:preyThirdSlot(true)
		player:setStorageValue(PREY_UNLOCK_FLAG_KEY, 1)
	end

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
		"Prey slot " .. slot .. " unlock attempted (cooldown reset + third-slot flag).")

	return true
end

testUnlockPreySlot:separator(" ")
testUnlockPreySlot:groupType("gamemaster")
testUnlockPreySlot:register()
