-- /test_cleanup_monsters [radius]
--
-- Remove all monsters within `radius` tiles of the caller (default 10).
-- Used by the test harness to clean up monsters left behind by previous
-- tests (e.g. rats spawned by /test_spawn_rat_near) before running the
-- next test case. Without this, lingering monster AI generates continuous
-- 0x6D/0x83 packets that prevent drain_packets from quiescing.
--
-- The monster is removed silently (no death animation, no loot, no XP).

local testCleanupMonsters = TalkAction("/test_cleanup_monsters")

function testCleanupMonsters.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local radius = tonumber(param) or 10
	if radius < 1 then radius = 1 end
	if radius > 50 then radius = 50 end

	local pos = player:getPosition()
	local count = 0

	-- Scan the area and remove all monsters
	for dx = -radius, radius do
		for dy = -radius, radius do
			local checkPos = Position(pos.x + dx, pos.y + dy, pos.z)
			local tile = Tile(checkPos)
			if tile then
				local creatures = tile:getCreatures()
				if creatures then
					for _, creature in ipairs(creatures) do
						if creature:isMonster() then
							creature:remove()
							count = count + 1
						end
					end
				end
			end
		end
	end

	return true
end

testCleanupMonsters:separator(" ")
testCleanupMonsters:groupType("gamemaster")
testCleanupMonsters:register()
