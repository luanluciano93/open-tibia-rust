-- /test_advance_time <seconds>
--
-- STATUS: BLOCKED on both Canary C++ and canary-rust.
--
-- The Canary engine does not expose a way to fast-forward the server
-- clock at runtime. Time-based systems (item decay, imbuement expiry,
-- prey cooldowns, market offer expiry, forge rolls, daily reward
-- cooldown, etc.) all read from real `std::chrono::steady_clock` /
-- `OTSYS_TIME()` counters that cannot be rewound from Lua.
--
-- Options considered:
--   1. Overriding `os.time` — affects only Lua scripts, not engine
--      C++ systems that compare against `OTSYS_TIME()`.
--   2. Adjusting each time-based storage key individually — possible
--      but requires per-system talkactions (e.g.
--      `/test_reset_prey_cooldown`, `/test_refresh_daily_reward`).
--      Already implemented where needed.
--   3. Hooking `globalevents` to mass-tick — the event loop still
--      uses real time internally.
--
-- This talkaction therefore emits an informative error instead of
-- silently no-opping. Tests that need "fast-forward decay" should
-- either:
--   - Use the per-system helper (e.g. `/test_reset_prey_cooldown`).
--   - Document the dependency in the case header and skip the timing
--     assertion.
--
-- Used by:
--   * imbuement/05_imbuement_decay_expires.yaml — documented as
--     expected-BLOCKED in NEEDS_HELPERS.md.

local testAdvanceTime = TalkAction("/test_advance_time")

function testAdvanceTime.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local seconds = tonumber(param) or 0
	player:sendCancelMessage(
		"BLOCKED: /test_advance_time cannot fast-forward server time (" ..
		seconds ..
		"s requested). Use per-system helpers (e.g. /test_reset_prey_cooldown, " ..
		"/test_refresh_daily_reward) instead.")

	return true
end

testAdvanceTime:separator(" ")
testAdvanceTime:groupType("gamemaster")
testAdvanceTime:register()
