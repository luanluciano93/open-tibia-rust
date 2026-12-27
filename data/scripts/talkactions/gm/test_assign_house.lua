-- /test_assign_house <house_id>
-- Assigns the given house to the calling player. If the house is already
-- owned by someone else, clears the old owner first. Used by test_harness
-- to set up house editing / access list / transfer test prerequisites.

local talkAction = TalkAction("/test_assign_house")

function talkAction.onSay(player, words, param)
    if player:getGroup():getAccess() == false then
        return true
    end

    local houseId = tonumber(param)
    if not houseId then
        player:sendTextMessage(MESSAGE_STATUS_WARNING, "Usage: /test_assign_house <house_id>")
        return false
    end

    local house = House(houseId)
    if not house then
        player:sendTextMessage(MESSAGE_STATUS_WARNING, "House " .. houseId .. " not found.")
        return false
    end

    -- Clear previous owner if any
    local currentOwner = house:getOwnerGuid()
    if currentOwner and currentOwner > 0 and currentOwner ~= player:getGuid() then
        house:setOwnerGuid(0)
    end

    -- Assign to calling player
    house:setOwnerGuid(player:getGuid())

    -- Clear all access lists so test starts clean
    house:setAccessList(SUBOWNER_LIST, "")
    house:setAccessList(GUEST_LIST, "")

    player:sendTextMessage(MESSAGE_INFO_DESCR,
        "House " .. houseId .. " (" .. house:getName() .. ") assigned to " .. player:getName())
    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
