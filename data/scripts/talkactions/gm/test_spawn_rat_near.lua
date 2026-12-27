-- /test_spawn_rat_near [distance]
--
-- Spawn a Rat monster at a deterministic position relative to the caller.
-- Used by combat test cases (attack, follow, spell, chase) that need a
-- live PvE target before the actual action sequence begins.
--
-- Distance is in tiles north of the player (default 1).  Combat/02
-- (distance attack) uses `/test_spawn_rat_near 4` for a ranged target.
--
-- On success, sends a status message containing "SPAWNED_CID:<id>" that
-- the test_harness captures automatically to resolve creature_id: 900001
-- placeholders in subsequent Attack/Follow actions.
--
-- Fallback: if the primary position (north) is blocked, tries east, west,
-- south, northeast, northwest, southeast, southwest at the same distance.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - Game.createMonster("Rat", position) -> spawns the monster and
--       returns the creature userdata. Works reliably; the Rat spawns
--       immediately on the target tile (no pathfinding walk-in).
--
--   * canary-rust
--     - Game.createMonster("Rat", position) -> same Lua binding
--       (refs.rs), creates Monster struct and inserts into GameWorld.
--       Creature ID will differ from Canary's — that's fine, the diff
--       engine already normalizes creature-ID fields.

local testSpawnRatNear = TalkAction("/test_spawn_rat_near")

function testSpawnRatNear.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local dist = tonumber(param) or 1
	if dist < 1 then dist = 1 end
	if dist > 20 then dist = 20 end

	local pos = player:getPosition()

	-- Try primary direction (north), then fall back to adjacent directions
	local offsets = {
		{0, -dist},   -- north (primary)
		{dist, 0},    -- east
		{-dist, 0},   -- west
		{0, dist},    -- south
		{dist, -dist}, -- northeast
		{-dist, -dist}, -- northwest
		{dist, dist},  -- southeast
		{-dist, dist}, -- southwest
	}

	local rat = nil
	local spawnPos = nil
	for _, off in ipairs(offsets) do
		spawnPos = Position(pos.x + off[1], pos.y + off[2], pos.z)
		rat = Game.createMonster("Rat", spawnPos)
		if rat then
			break
		end
	end

	if rat then
		spawnPos:sendMagicEffect(CONST_ME_TELEPORT)
		-- Report creature_id for test_harness dynamic capture.
		-- Uses sendCancelMessage (0xB4 type 0x15) which flushes immediately.
		-- The harness scans 0xB4 text packets for "SPAWNED_CID:" prefix.
		local cid = rat:getId()
		player:sendCancelMessage(
			"SPAWNED_CID:" .. cid .. " Rat at (" ..
			spawnPos.x .. "," .. spawnPos.y .. "," .. spawnPos.z .. ")")
	else
		player:sendCancelMessage("Failed to spawn Rat near player (tried 8 positions)")
	end

	return true
end

testSpawnRatNear:separator(" ")
testSpawnRatNear:groupType("gamemaster")
testSpawnRatNear:register()
