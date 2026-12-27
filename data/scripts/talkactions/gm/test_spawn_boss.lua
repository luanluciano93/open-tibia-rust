-- /test_spawn_boss <boss_name>
--
-- Spawn a named boss monster in one of the 8 tiles adjacent to the
-- caller. Used by boss_quest test cases (boss_enter_zone, boss_kill_reward,
-- bosstiary_cooldown) that need a live boss so the full kill → reward →
-- cooldown loop exercises real server code instead of simulating via
-- `/test_bosstiary_unlock` + `/test_populate_rewards`.
--
-- Derived from `test_spawn_rat_near.lua`:
--   * Tries the 8 adjacent tiles in a fixed order until `createMonster`
--     succeeds (handles blocked tiles near walls / other creatures).
--   * Passes `false, true` for the extended params so the monster spawns
--     immediately without aggro flood and without master-reference setup.
--   * Emits the `SPAWNED_CID:<id>` sentinel via `sendCancelMessage`
--     (0xB4) so the test_harness can dynamically resolve
--     `creature_id: 900001` placeholders in subsequent Attack/Follow
--     actions.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - `Game.createMonster(name, position, extended?, force?)` →
--       spawns the monster and returns the creature userdata if the
--       name matches an existing `MonsterType`.
--
--   * canary-rust
--     - Same binding exposed via `game_functions.rs::createMonster`
--       which constructs a Monster struct and inserts it into
--       GameWorld.
--
-- Contract (from NEEDS_HELPERS.md):
--   - Spawn a real monster created from `MonsterType(<name>)` adjacent
--     to the caller.
--   - Do NOT auto-aggress (rely on engine defaults; we only spawn, no
--     forced targeting).
--   - Error out with a cancel message if the name is not a known boss
--     or if all 8 adjacent tiles are blocked.

local testSpawnBoss = TalkAction("/test_spawn_boss")

function testSpawnBoss.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local bossName = param and param:match("^%s*(.-)%s*$") or ""
	if bossName == "" then
		player:sendCancelMessage("Usage: /test_spawn_boss <name>")
		return true
	end

	local pos = player:getPosition()

	-- Try adjacent tiles (N, E, W, S, NE, NW, SE, SW) until one succeeds.
	local offsets = {
		{ 0, -1 },  -- north (primary)
		{ 1,  0 },  -- east
		{-1,  0 },  -- west
		{ 0,  1 },  -- south
		{ 1, -1 },  -- northeast
		{-1, -1 },  -- northwest
		{ 1,  1 },  -- southeast
		{-1,  1 },  -- southwest
	}

	local boss = nil
	local spawnPos = nil
	for _, off in ipairs(offsets) do
		spawnPos = Position(pos.x + off[1], pos.y + off[2], pos.z)
		-- extended=false, force=true so the call does not silently
		-- fail on tile occupation; falls back to the next offset if
		-- the tile is truly blocked (wall, etc.).
		boss = Game.createMonster(bossName, spawnPos, false, true)
		if boss then
			break
		end
	end

	if boss then
		spawnPos:sendMagicEffect(CONST_ME_TELEPORT)
		local cid = boss:getId()
		player:sendCancelMessage(
			"SPAWNED_CID:" .. cid .. " " .. bossName .. " at (" ..
			spawnPos.x .. "," .. spawnPos.y .. "," .. spawnPos.z .. ")")
	else
		player:sendCancelMessage(
			"Could not spawn '" .. bossName ..
			"' (unknown MonsterType or all 8 adjacent tiles blocked)")
	end

	return true
end

testSpawnBoss:separator(" ")
testSpawnBoss:groupType("gamemaster")
testSpawnBoss:register()
