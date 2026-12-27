-- /test_prepare_stash [item_id] [inventory_count] [stash_count]
--
-- Pin a deterministic stash/inventory state for the supply-stash
-- harness cases. The script clears the caller's existing copies of the
-- target item from inventory and stash, then seeds the requested
-- counts and enables the stash special menu.

local testPrepareStash = TalkAction("/test_prepare_stash")

local function removeAllInventoryItems(player, itemId)
	local removed = 0
	while player:removeItem(itemId, 1) do
		removed = removed + 1
	end
	return removed
end

function testPrepareStash.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end

	local itemId = tonumber(parts[1]) or 3028
	local inventoryCount = tonumber(parts[2]) or 10
	local stashCount = tonumber(parts[3]) or 0

	if itemId < 1 or inventoryCount < 0 or stashCount < 0 then
		player:sendCancelMessage("Usage: /test_prepare_stash [item_id] [inventory_count] [stash_count]")
		return true
	end

	player:setSpecialContainersAvailable(true, false, false)

	local existingStash = player:getStashItemCount(itemId)
	if existingStash > 0 then
		player:removeStashItem(itemId, existingStash)
	end

	removeAllInventoryItems(player, itemId)

	if inventoryCount > 0 and not player:addItem(itemId, inventoryCount) then
		player:sendCancelMessage("Failed to add inventory item " .. itemId)
		return true
	end

	if stashCount > 0 then
		player:addItemStash(itemId, stashCount)
	end

	player:sendTextMessage(
		MESSAGE_STATUS_CONSOLE_BLUE,
		string.format(
			"Prepared stash item %d (inventory=%d, stash=%d).",
			itemId,
			inventoryCount,
			stashCount
		)
	)
	return true
end

testPrepareStash:separator(" ")
testPrepareStash:groupType("gamemaster")
testPrepareStash:register()
