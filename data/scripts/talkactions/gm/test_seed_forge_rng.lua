-- /test_seed_forge_rng <seed>
--
-- STATUS: BLOCKED on both Canary C++ and canary-rust.
--
-- Neither engine exposes the forge RNG state to Lua. Canary uses a
-- global `normal_random(min, max)` backed by a thread-local
-- `std::mt19937` that is seeded once at boot and never re-seeded.
-- canary-rust follows the same pattern in `crate::utils::rng` with a
-- `thread_rng` that is process-scoped.
--
-- Options considered:
--   1. Exposing a `Game.setRngSeed(n)` binding — would require
--      reaching into every rng call-site (not just forge) and risks
--      affecting other systems mid-recording.
--   2. Forcing fusion success via a cheat talkaction — would bypass
--      the actual RNG roll path, making the golden meaningless.
--   3. Re-recording until the RNG happens to match — flaky by
--      definition; the whole point of this helper would be to avoid
--      that.
--
-- For forge cases where determinism matters, the test_harness should
-- either:
--   - Capture whatever outcome the RngForge produces and accept
--     run-to-run drift for re-records.
--   - Use helpers that bypass RNG entirely (e.g.
--     `/test_give_forge_resources`, `/test_give_tiered_item`) to
--     skip past the RNG-dependent step.
--
-- This talkaction therefore emits an informative error instead of
-- silently no-opping.

local testSeedForgeRng = TalkAction("/test_seed_forge_rng")

function testSeedForgeRng.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local seed = tonumber(param) or 0
	player:sendCancelMessage(
		"BLOCKED: /test_seed_forge_rng cannot force RNG seed " .. seed ..
		". Use /test_give_tiered_item or /test_give_forge_resources to " ..
		"bypass RNG-dependent steps.")

	return true
end

testSeedForgeRng:separator(" ")
testSeedForgeRng:groupType("gamemaster")
testSeedForgeRng:register()
