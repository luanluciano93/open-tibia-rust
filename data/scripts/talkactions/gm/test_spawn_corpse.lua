-- /test_spawn_corpse [x,y,z] [item_id]
--
-- Create a corpse item at a deterministic position. Used by
-- death_pvp/10-13 cases that test corpse-related actions (look at
-- corpse, open corpse container, quick loot).
--
-- Argument forms:
--   /test_spawn_corpse                   → 1 tile north, item 5964
--   /test_spawn_corpse 5964             → 1 tile north, specific item
--   /test_spawn_corpse 32373,32240,7    → specific position, item 5964
--   /test_spawn_corpse 32373,32240,7,5964 → specific position + item
--
-- Default item_id is 5964 (dead rat). The corpse is placed as a
-- ground item via Game.createItem, so it appears in the tile's item
-- stack and can be targeted by LookAt, UseItem, and QuickLoot.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - Game.createItem(itemId, count, position) -> creates the item
--       on the target tile. Works for any item type including corpses.
--       The corpse is a regular item with container attributes (it can
--       hold loot items if populated).
--
--   * canary-rust
--     - Game.createItem(itemId, count, position) -> same Lua binding.
--       Creates an Item struct and places it on the tile via
--       world.add_item_to_tile(). The tile update packet (0x69 or
--       0x6A) will fire — diff.rs filters these as background noise.
--
-- STATUS: Works on both servers. The corpse item_id and position are
-- deterministic; only the surrounding tile-update packets (which are
-- already filtered) will differ.

local testSpawnCorpse = TalkAction("/test_spawn_corpse")

function testSpawnCorpse.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end

	local corpsePos
	local itemId = 5964  -- default: dead rat

	if #parts == 0 then
		-- No args: 1 tile north of player, default item
		local pos = player:getPosition()
		corpsePos = Position(pos.x, pos.y - 1, pos.z)
	elseif #parts == 1 then
		-- Single number: item_id, 1 tile north
		itemId = tonumber(parts[1]) or 5964
		local pos = player:getPosition()
		corpsePos = Position(pos.x, pos.y - 1, pos.z)
	elseif #parts == 3 then
		-- Three numbers: x,y,z position, default item
		local x = tonumber(parts[1])
		local y = tonumber(parts[2])
		local z = tonumber(parts[3])
		if not (x and y and z) then
			player:sendCancelMessage("Usage: /test_spawn_corpse [x,y,z] [item_id]")
			return true
		end
		corpsePos = Position(x, y, z)
	elseif #parts >= 4 then
		-- Four+ numbers: x,y,z,item_id
		local x = tonumber(parts[1])
		local y = tonumber(parts[2])
		local z = tonumber(parts[3])
		itemId = tonumber(parts[4]) or 5964
		if not (x and y and z) then
			player:sendCancelMessage("Usage: /test_spawn_corpse [x,y,z] [item_id]")
			return true
		end
		corpsePos = Position(x, y, z)
	else
		player:sendCancelMessage("Usage: /test_spawn_corpse [x,y,z] [item_id]")
		return true
	end

	if itemId < 1 then
		player:sendCancelMessage("Invalid item_id.")
		return true
	end

	local corpse = Game.createItem(itemId, 1, corpsePos)
	if corpse then
		corpsePos:sendMagicEffect(CONST_ME_POFF)
	else
		player:sendCancelMessage("Failed to create corpse (id " .. itemId .. ") at " .. tostring(corpsePos))
	end

	return true
end

testSpawnCorpse:separator(" ")
testSpawnCorpse:groupType("gamemaster")
testSpawnCorpse:register()
