-- test_assert_inventory.lua
--
-- Helper talkactions for `tools/test_harness/cases/negative/` inventory
-- tests. All commands require gamemaster access.
--
-- Exposed:
--   /test_assert_give_armor              -> plate armor (2487) into backpack
--   /test_assert_give_voc_locked_item    -> voc-locked item (8851) into bp
--   /test_assert_give_100_coins          -> 100 gold coins stack + 1 loose
--   /test_assert_drain_gold              -> removes all gold coins
--   /test_assert_max_cap                 -> clamps max_cap to 100 oz

local ITEM_PLATE_ARMOR = 2487
local ITEM_ROYAL_CROSSBOW = 8851
local ITEM_GOLD_COIN = 2148

-- ------------------------------------------------------------------
-- /test_assert_give_armor
-- ------------------------------------------------------------------
local giveArmor = TalkAction("/test_assert_give_armor")
function giveArmor.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local bp = player:getSlotItem(CONST_SLOT_BACKPACK)
	if not bp then
		player:sendCancelMessage("Need backpack first; run /test_reset_inventory")
		return true
	end
	local armor = Game.createItem(ITEM_PLATE_ARMOR, 1)
	if armor then
		bp:addItem(ITEM_PLATE_ARMOR, 1)
	end
	player:sendCancelMessage("ASSERT_GIVE_ARMOR: id=" .. ITEM_PLATE_ARMOR)
	return true
end
giveArmor:separator(" ")
giveArmor:groupType("gamemaster")
giveArmor:register()

-- ------------------------------------------------------------------
-- /test_assert_give_voc_locked_item
-- ------------------------------------------------------------------
local giveVocLocked = TalkAction("/test_assert_give_voc_locked_item")
function giveVocLocked.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local bp = player:getSlotItem(CONST_SLOT_BACKPACK)
	if not bp then
		player:sendCancelMessage("Need backpack first; run /test_reset_inventory")
		return true
	end
	bp:addItem(ITEM_ROYAL_CROSSBOW, 1)
	player:sendCancelMessage("ASSERT_GIVE_VOC_LOCKED: id=" .. ITEM_ROYAL_CROSSBOW)
	return true
end
giveVocLocked:separator(" ")
giveVocLocked:groupType("gamemaster")
giveVocLocked:register()

-- ------------------------------------------------------------------
-- /test_assert_give_100_coins
-- ------------------------------------------------------------------
local give100Coins = TalkAction("/test_assert_give_100_coins")
function give100Coins.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local bp = player:getSlotItem(CONST_SLOT_BACKPACK)
	if not bp then
		player:sendCancelMessage("Need backpack first; run /test_reset_inventory")
		return true
	end
	-- Stack of 100 in slot 0 of bp
	bp:addItem(ITEM_GOLD_COIN, 100)
	-- Loose stack of 1 in slot 1 of bp
	bp:addItem(ITEM_GOLD_COIN, 1)
	player:sendCancelMessage("ASSERT_GIVE_100_COINS: ok")
	return true
end
give100Coins:separator(" ")
give100Coins:groupType("gamemaster")
give100Coins:register()

-- ------------------------------------------------------------------
-- /test_assert_drain_gold
-- ------------------------------------------------------------------
local drainGold = TalkAction("/test_assert_drain_gold")
function drainGold.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local money = (player.getMoney and player:getMoney()) or 0
	if money > 0 and player.removeMoney then
		player:removeMoney(money)
	end
	-- Fallback: walk inventory and remove gold/plat/crystal coins
	local coinIds = {2148, 2152, 2160}
	for _, id in ipairs(coinIds) do
		local it = player:getItemById(id, true)
		while it do
			it:remove()
			it = player:getItemById(id, true)
		end
	end
	if player.getBankBalance then
		-- leave bank alone; test is about carried gold
	end
	player:sendCancelMessage("ASSERT_DRAIN_GOLD: ok")
	return true
end
drainGold:separator(" ")
drainGold:groupType("gamemaster")
drainGold:register()

-- ------------------------------------------------------------------
-- /test_assert_max_cap
-- ------------------------------------------------------------------
local maxCap = TalkAction("/test_assert_max_cap")
function maxCap.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	-- Some bindings use setCapacity, others setMaxCapacity. Try both.
	if player.setCapacity then
		player:setCapacity(10000)  -- 100 oz in 0.01-oz units if used
	end
	if player.setMaxCapacity then
		player:setMaxCapacity(100)
	end
	local capStr = (player.getCapacity and tostring(player:getCapacity())) or "?"
	player:sendCancelMessage("ASSERT_MAX_CAP: cap=" .. capStr)
	return true
end
maxCap:separator(" ")
maxCap:groupType("gamemaster")
maxCap:register()
