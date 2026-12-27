-- /test_give_reward [item_id] [count]
--
-- Seed a reward item into the caller's reward chest so subsequent
-- reward-collection actions (death_pvp/14_reward_chest_collect_all)
-- have something to collect.
--
-- Default: item_id=2160 (crystal coin), count=5.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - player:getRewardChest() -> returns the reward chest Container.
--       Container:addItem(item) inserts the item. The next time the
--       client opens the reward chest UI, the item appears.
--
--   * canary-rust
--     - player:getRewardChest() -> depends on implementation in
--       refs.rs. If implemented, same behavior. If stubbed (returns
--       nil), the addItem call fails silently and the reward collection
--       case will DIVERGE (empty chest on Rust vs. populated on Canary).
--       This is a real divergence that exposes missing reward-chest
--       internals.
--
-- STATUS: Works on Canary; Rust may diverge if reward chest is not
-- fully implemented.

local testGiveReward = TalkAction("/test_give_reward")

function testGiveReward.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end

	local itemId = tonumber(parts[1]) or 2160    -- crystal coin
	local count  = tonumber(parts[2]) or 5

	if itemId < 1 or count < 1 then
		player:sendCancelMessage("Usage: /test_give_reward [item_id] [count]")
		return true
	end

	local chest = player:getRewardChest()
	if not chest then
		player:sendCancelMessage("Reward chest not available.")
		return true
	end

	local item = Game.createItem(itemId, count)
	if not item then
		player:sendCancelMessage("Failed to create item " .. itemId)
		return true
	end

	local ret = chest:addItemEx(item)
	if ret == RETURNVALUE_NOERROR then
		player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
			"Added " .. count .. "x item " .. itemId .. " to reward chest.")
	else
		player:sendCancelMessage("Failed to add item to reward chest (code " .. tostring(ret) .. ").")
	end

	return true
end

testGiveReward:separator(" ")
testGiveReward:groupType("gamemaster")
testGiveReward:register()
