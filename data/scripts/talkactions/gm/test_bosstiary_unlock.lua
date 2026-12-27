-- /test_bosstiary_unlock <boss_race_id>
--
-- Pre-seed boss kill progress and slot state so `sendBosstiarySlots`
-- emits non-empty bytes on both servers. Used by cyclopedia/
-- 30_bosstiary_slots as the first setup step.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - player:addBestiaryKillCount(raceId, count) → updates
--       Player::bestiaryKills map. IOBosstiary::getBossCurrentLevel
--       reads this same map, so after enough kills the boss
--       "finishes" at level 1 and shows up in getBosstiaryFinished.
--     - player:setBossPoints(points) → direct setter on
--       Player::bossPoints, unlocks slot 2 at >= 1500 points.
--
--   * canary-rust
--     - player:addBestiaryKillCount(raceId, count) → works
--       (refs.rs:2314, writes to PlayerBestiary::entries).
--     - player:setStorageValue(510000, raceId) → Rust's
--       handle_bosstiary_slots reads slot1 bossId from storage
--       key 510000 (game.rs:4586). Canary ignores that storage
--       key for its bosstiary flow (it uses Player::bossIdSlotOne
--       via dedicated DB columns), so the call is safe and no-op
--       on Canary.
--     - player:setBossPoints(...) → stubbed __index fallback,
--       safe no-op on Rust.
--
-- STATUS: Both servers get some state, but via different storage
-- layouts. The replies WILL DIVERGE — Canary will fill slot1 with
-- real boss data (race, kill_count, level bonus, remove price) and
-- possibly unlock slot2 via boss points, while Rust fills slot1
-- with raceId only + zero kill_count and keeps slot2 locked.
-- This is expected and still an exercise of both handlers (not a
-- MATCH-coincidental no-op).
--
-- Recommended raceId: 210 ("The Evil Eye") — NEMESIS rarity, only
-- 1 kill needed for level 1 per `io_bosstiary.hpp:47`. RARITY_BANE
-- races (e.g. Black Knight raceId 46) would need 25 kills for the
-- first level bump.

local testBosstiaryUnlock = TalkAction("/test_bosstiary_unlock")

function testBosstiaryUnlock.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local raceId = tonumber(param)
	if not raceId or raceId < 1 then
		player:sendCancelMessage("Usage: /test_bosstiary_unlock <boss_race_id>")
		return true
	end

	-- Cross-server path: raise the raw bestiary kill counter for this
	-- race. On Canary this drives the bosstiary level check (1000
	-- kills is way above the NEMESIS/ARCHFOE/BANE level-1 gates).
	player:addBestiaryKillCount(raceId, 1000)

	-- Rust-only path: pin slot 1 to this boss race id. Rust's
	-- handle_bosstiary_slots reads slot assignment from player
	-- storage key 510000, not from any bosstiary-specific table.
	-- Canary does not use this storage key, so it's a safe no-op
	-- on Canary.
	player:setStorageValue(510000, raceId)

	-- Canary-only path: award boss points so slot 2 unlocks
	-- (>= 1500 in Canary C++ sendBosstiarySlots:10177). Falls
	-- through to a nil-returning stub on Rust.
	player:setBossPoints(1500)

	return true
end

testBosstiaryUnlock:separator(" ")
testBosstiaryUnlock:groupType("gamemaster")
testBosstiaryUnlock:register()
