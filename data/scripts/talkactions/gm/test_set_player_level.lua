-- /test_set_player_level <level>
-- Sets the player's level to an exact value. Adjusts experience to match.
-- Used by test_harness for forge (requires 250+) and other level-gated tests.

local talkAction = TalkAction("/test_set_player_level")

function talkAction.onSay(player, words, param)
    if player:getGroup():getAccess() == false then
        return true
    end

    local level = tonumber(param)
    if not level or level < 1 or level > 5000 then
        player:sendTextMessage(MESSAGE_STATUS_WARNING,
            "Usage: /test_set_player_level <level> (1-5000)")
        return false
    end

    -- Calculate experience needed for target level
    -- Tibia XP formula: exp = (50/3) * (L^3 - 6*L^2 + 17*L - 12)
    local function getExpForLevel(l)
        return math.floor((50.0 / 3.0) * (l * l * l - 6 * l * l + 17 * l - 12))
    end

    local targetExp = getExpForLevel(level)
    local currentExp = player:getExperience()

    if targetExp > currentExp then
        player:addExperience(targetExp - currentExp, false)
    elseif targetExp < currentExp then
        player:removeExperience(currentExp - targetExp, false)
    end

    -- Force level update
    player:sendTextMessage(MESSAGE_INFO_DESCR,
        string.format("Level set to %d (exp=%d)", player:getLevel(), player:getExperience()))
    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
