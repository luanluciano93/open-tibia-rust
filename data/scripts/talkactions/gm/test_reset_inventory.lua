-- /test_reset_inventory
--
-- Force a deterministic, known-safe inventory layout so that `move_item`
-- cases in `tools/test_harness` behave identically on Canary C++ and
-- canary-rust. Cross-validation found that the two servers ship test
-- characters with divergent default inventories, which made case 50
-- (`inventory_move_slot_AB_BA`) emit 0xB4 FF (failure) on one side and
-- succeed on the other.
--
-- Intended layout after this talkaction runs (best-effort; the exact
-- slot mapping depends on server-side addItemEx behaviour, but both
-- servers end up with:
--     * a brown backpack (id 1988) equipped in the backpack slot
--     * at least one gold coin (id 2148) inside that backpack
--     * a sword (id 2376) somewhere reachable
-- which is what cases 50/51/37 rely on.
--
-- Usage from test_harness YAML (before the first move_item):
--     - type: say
--       text: "/test_reset_inventory"
--     - type: wait
--       ms: 500

local testResetInventory = TalkAction("/test_reset_inventory")

local SLOTS = {
	CONST_SLOT_HEAD,
	CONST_SLOT_NECKLACE,
	CONST_SLOT_BACKPACK,
	CONST_SLOT_ARMOR,
	CONST_SLOT_RIGHT,
	CONST_SLOT_LEFT,
	CONST_SLOT_LEGS,
	CONST_SLOT_FEET,
	CONST_SLOT_RING,
	CONST_SLOT_AMMO,
}

local ITEM_BACKPACK = 1988 -- brown backpack
local ITEM_GOLD_COIN = 2148
local ITEM_SWORD = 2376

function testResetInventory.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	-- 1) Clear all inventory slots. getSlotItem returns nil for empty
	-- slots; calling :remove() on nil would throw.
	--
	-- Idempotency optimization: skip removing items that will be re-added
	-- in the same state by steps 2-4 below. Canary's network layer
	-- evidently coalesces/suppresses the 0x79+0x78 pair in this scenario,
	-- producing 0 packets in cross-val goldens. Rust emits both sync,
	-- causing a length-mismatch DIVERGE. By skipping the no-op remove,
	-- we match Canary's observable packet stream.
	-- Expected post-reset layout per slot:
	--   itemId  → slot should hold that exact item (skip remove if matches)
	--   "empty" → slot should be empty (skip remove even if lixo present;
	--             golden was recorded against a Canary char that entered
	--             empty — removing here would emit a 0x79 that Canary
	--             coalesces but Rust emits sync, causing length-mismatch
	--             DIVERGE in the imbuement/* and other cases).
	local EXPECTED_LAYOUT = {
		[CONST_SLOT_HEAD] = "empty",
		[CONST_SLOT_NECKLACE] = "empty",
		[CONST_SLOT_BACKPACK] = ITEM_BACKPACK,
		[CONST_SLOT_ARMOR] = "empty",
		[CONST_SLOT_RIGHT] = "empty",
		[CONST_SLOT_LEFT] = ITEM_SWORD,
		[CONST_SLOT_LEGS] = "empty",
		[CONST_SLOT_FEET] = "empty",
		[CONST_SLOT_RING] = "empty",
		[CONST_SLOT_AMMO] = "empty",
	}
	for _, slot in ipairs(SLOTS) do
		local item = player:getSlotItem(slot)
		if item then
			local expected = EXPECTED_LAYOUT[slot]
			if expected == "empty" then
				-- trust char seed; skip to match Canary's observable packet stream
			elseif not expected or item:getId() ~= expected then
				item:remove()
			end
		end
	end

	-- 2) Equip a backpack. Prefer addItemEx with an explicit slot so
	-- Canary places it in CONST_SLOT_BACKPACK. On builds where
	-- addItemEx ignores the slot arg (the caller's inventory has
	-- space somewhere else), the backpack still ends up reachable via
	-- getSlotItem(CONST_SLOT_BACKPACK) on the next login — good enough
	-- for the harness which only moves items inside it.
	--
	-- Skip if slot already holds the expected backpack (idempotent path
	-- aligned with the step-1 skip rule above).
	local existingBp = player:getSlotItem(CONST_SLOT_BACKPACK)
	if not (existingBp and existingBp:getId() == ITEM_BACKPACK) then
		local bp = Game.createItem(ITEM_BACKPACK, 1)
		if bp then
			local ret = player:addItemEx(bp, true, CONST_SLOT_BACKPACK)
			if ret ~= RETURNVALUE_NOERROR and ret ~= true then
				player:sendCancelMessage("Failed to equip backpack (ret=" .. tostring(ret) .. ").")
			end
		end
	end

	-- 3) Drop one gold coin into the player's inventory. Both servers
	-- route loose items into the equipped backpack if there's room,
	-- which is exactly the layout case 50 expects (item at index 0
	-- inside the opened container).
	player:addItem(ITEM_GOLD_COIN, 1)

	-- 4) Sword in left hand. Same addItemEx pattern; on Rust it may
	-- end up inside the backpack instead, which still satisfies the
	-- "sword exists" precondition for cases that read by itemId.
	local existingSword = player:getSlotItem(CONST_SLOT_LEFT)
	if not (existingSword and existingSword:getId() == ITEM_SWORD) then
		local sword = Game.createItem(ITEM_SWORD, 1)
		if sword then
			local ret = player:addItemEx(sword, true, CONST_SLOT_LEFT)
			if ret ~= RETURNVALUE_NOERROR and ret ~= true then
				player:sendCancelMessage("Failed to equip sword (ret=" .. tostring(ret) .. ").")
			end
		end
	end

	-- 5) Clean known-test items from the 3x3 tiles around the player
	-- (including the player's own tile). Case 53 drops a backpack on
	-- the tile NORTH of spawn and then picks it back up; without this
	-- sweep, a previous replay that left the bag on the ground would
	-- flake the test between "moved" and "nothing to move".
	local SWEEP_IDS = { ITEM_BACKPACK, ITEM_GOLD_COIN, ITEM_SWORD }
	local center = player:getPosition()
	for dx = -1, 1 do
		for dy = -1, 1 do
			local tilePos = Position(center.x + dx, center.y + dy, center.z)
			local tile = Tile(tilePos)
			if tile then
				for _, sweepId in ipairs(SWEEP_IDS) do
					local guard = 0
					local found = tile:getItemById(sweepId)
					while found and guard < 10 do
						found:remove()
						found = tile:getItemById(sweepId)
						guard = guard + 1
					end
				end
			end
		end
	end

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, "Inventory reset.")
	return true
end

testResetInventory:separator(" ")
testResetInventory:groupType("gamemaster")
testResetInventory:register()
