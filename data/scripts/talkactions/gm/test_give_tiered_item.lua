-- /test_give_tiered_item <item_id> <tier> [count]
-- Creates an item with a specific forge tier and adds it to the player's backpack.
-- Used by test_harness for forge fusion/transfer tests that require tiered input items.

local talkAction = TalkAction("/test_give_tiered_item")

function talkAction.onSay(player, words, param)
    if player:getGroup():getAccess() == false then
        return true
    end

    local parts = param:split(",")
    if #parts < 2 then
        parts = param:split(" ")
    end

    local itemId = tonumber(parts[1])
    local tier = tonumber(parts[2])
    local count = tonumber(parts[3]) or 1

    if not itemId or not tier then
        player:sendTextMessage(MESSAGE_STATUS_WARNING,
            "Usage: /test_give_tiered_item <item_id> <tier> [count]")
        return false
    end

    for i = 1, count do
        local item = Game.createItem(itemId, 1)
        if item then
            if tier > 0 then
                item:setAttribute(ITEM_ATTRIBUTE_TIER, tier)
            end
            local ret = player:addItemEx(item)
            if ret ~= RETURNVALUE_NOERROR then
                player:sendTextMessage(MESSAGE_STATUS_WARNING,
                    "Could not add item: " .. Game.getReturnMessage(ret))
                return false
            end
        else
            player:sendTextMessage(MESSAGE_STATUS_WARNING,
                "Invalid item id: " .. itemId)
            return false
        end
    end

    player:sendTextMessage(MESSAGE_INFO_DESCR,
        string.format("Added %dx item %d at tier %d", count, itemId, tier))
    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
