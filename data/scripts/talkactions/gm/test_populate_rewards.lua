-- /test_populate_rewards <item_id> [count] [num_slots]
-- Pre-populates the player's reward chest via storage keys 80000..80999.
-- Each slot stores one item_id. The collect handler reads these keys and
-- moves the items to the depot inbox.
-- Used by test_harness for reward chest collection tests.
--
-- Default: item 2160 (crystal coin), count 1, 3 slots.

local REWARD_STORAGE_BASE = 80000

local talkAction = TalkAction("/test_populate_rewards")

function talkAction.onSay(player, words, param)
    if player:getGroup():getAccess() == false then
        return true
    end

    local parts = param:split(",")
    if #parts < 1 or parts[1] == "" then
        parts = param:split(" ")
    end
    if #parts < 1 or parts[1] == "" then
        parts = {"2160"}
    end

    local itemId = tonumber(parts[1]) or 2160
    local count = tonumber(parts[2]) or 1
    local numSlots = tonumber(parts[3]) or 3

    -- Clear existing reward storage (first 100 slots)
    for i = 0, 99 do
        player:setStorageValue(REWARD_STORAGE_BASE + i, -1)
    end

    -- Populate requested slots
    for i = 0, numSlots - 1 do
        player:setStorageValue(REWARD_STORAGE_BASE + i, itemId)
    end

    player:sendTextMessage(MESSAGE_INFO_DESCR,
        string.format("Reward chest populated: %d slots of item %d (count=%d each)",
            numSlots, itemId, count))
    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
