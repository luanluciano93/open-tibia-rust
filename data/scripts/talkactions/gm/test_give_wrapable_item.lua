-- /test_give_wrapable_item [x,y,z] [item_id]
--
-- Place a wrapable decoration item at a deterministic position.
-- Used by ui_modals/20_wrap_item and 21_unwrap_item test cases.
--
-- Argument forms:
--   /test_give_wrapable_item                → 1 tile east, item 3912
--   /test_give_wrapable_item 3912          → 1 tile east, specific item
--   /test_give_wrapable_item 32370,32241,7 → specific position, item 3912
--   /test_give_wrapable_item 32370,32241,7,3912 → specific position + item
--
-- Default item_id is 3912 (trophy stand — a common wrapable decoration).
-- The item is placed on the tile via Game.createItem so it appears in the
-- tile's item stack and can be targeted by WrapableItem (0x8B).
--
-- Cross-server API surface:
--
--   * Canary C++
--     - Game.createItem(itemId, count, position) -> creates the item
--       on the target tile. The wrapable flag is determined by
--       ItemType::wrapKitId / isWrapContainer in items.xml.
--
--   * canary-rust
--     - Game.createItem(itemId, count, position) -> same Lua binding.
--       The wrap/unwrap logic depends on item_system.rs checking the
--       ItemType attributes.
--
-- STATUS: Works on both servers. The tile update packets (0x69/0x6A)
-- are already filtered by diff.rs as background noise.

local testGiveWrapableItem = TalkAction("/test_give_wrapable_item")

function testGiveWrapableItem.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end

	local targetPos
	local itemId = 3912  -- default: trophy stand (wrapable decoration)

	if #parts == 0 then
		-- No args: 1 tile east of player, default item
		local pos = player:getPosition()
		targetPos = Position(pos.x + 1, pos.y, pos.z)
	elseif #parts == 1 then
		-- Single number: item_id, 1 tile east
		itemId = tonumber(parts[1]) or 3912
		local pos = player:getPosition()
		targetPos = Position(pos.x + 1, pos.y, pos.z)
	elseif #parts == 3 then
		-- Three numbers: x,y,z position, default item
		local x = tonumber(parts[1])
		local y = tonumber(parts[2])
		local z = tonumber(parts[3])
		if not (x and y and z) then
			player:sendCancelMessage("Usage: /test_give_wrapable_item [x,y,z] [item_id]")
			return true
		end
		targetPos = Position(x, y, z)
	elseif #parts >= 4 then
		-- Four+ numbers: x,y,z,item_id
		local x = tonumber(parts[1])
		local y = tonumber(parts[2])
		local z = tonumber(parts[3])
		itemId = tonumber(parts[4]) or 3912
		if not (x and y and z) then
			player:sendCancelMessage("Usage: /test_give_wrapable_item [x,y,z] [item_id]")
			return true
		end
		targetPos = Position(x, y, z)
	else
		player:sendCancelMessage("Usage: /test_give_wrapable_item [x,y,z] [item_id]")
		return true
	end

	if itemId < 1 then
		player:sendCancelMessage("Invalid item_id.")
		return true
	end

	local item = Game.createItem(itemId, 1, targetPos)
	if item then
		targetPos:sendMagicEffect(CONST_ME_POFF)
		player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
			"Placed wrapable item " .. itemId .. " at " .. tostring(targetPos))
	else
		player:sendCancelMessage("Failed to create item " .. itemId .. " at " .. tostring(targetPos))
	end

	return true
end

testGiveWrapableItem:separator(" ")
testGiveWrapableItem:groupType("gamemaster")
testGiveWrapableItem:register()
