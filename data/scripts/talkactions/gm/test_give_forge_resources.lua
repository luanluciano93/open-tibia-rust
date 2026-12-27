-- /test_give_forge_resources <dust> [slivers] [cores]
-- Sets the player's forge resource counts to exact values.
-- Storage keys match C++ Canary forge constants:
--   FORGE_DUST_KEY   = 500000
--   FORGE_SLIVER_KEY = 500001
--   FORGE_CORE_KEY   = 500002
-- Used by test_harness for forge fusion/transfer/conversion tests.

local FORGE_DUST_KEY = 500000
local FORGE_SLIVER_KEY = 500001
local FORGE_CORE_KEY = 500002

local talkAction = TalkAction("/test_give_forge_resources")

function talkAction.onSay(player, words, param)
    if player:getGroup():getAccess() == false then
        return true
    end

    local parts = param:split(",")
    if #parts == 0 then
        parts = param:split(" ")
    end

    local dust = tonumber(parts[1]) or 0
    local slivers = tonumber(parts[2]) or 0
    local cores = tonumber(parts[3]) or 0

    player:setStorageValue(FORGE_DUST_KEY, dust)
    player:setStorageValue(FORGE_SLIVER_KEY, slivers)
    player:setStorageValue(FORGE_CORE_KEY, cores)

    player:sendTextMessage(MESSAGE_INFO_DESCR,
        string.format("Forge resources set: dust=%d, slivers=%d, cores=%d", dust, slivers, cores))
    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
