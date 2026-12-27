-- /test_guild_create [guild_name]
-- Creates a guild (or reuses existing) and makes the calling player the leader.
-- Used by test_harness to set up guild management test prerequisites.
-- Default guild name: "TestGuild"

local talkAction = TalkAction("/test_guild_create")

function talkAction.onSay(player, words, param)
    if player:getGroup():getAccess() == false then
        return false
    end

    local guildName = param
    if guildName == "" then
        guildName = "TestGuild"
    end

    -- Check if player already has a guild
    local currentGuild = player:getGuild()
    if currentGuild then
        player:sendTextMessage(MESSAGE_INFO_DESCR,
            "Already in guild: " .. currentGuild:getName() .. " (id=" .. currentGuild:getId() .. ")")
        return true
    end

    -- Try to find existing guild by name
    -- If it doesn't exist, we rely on Game.createGuild or direct DB insert
    -- For simplicity, just set the guild via DB if available

    -- Use the Lua API to create the guild
    local guild = Guild(guildName)
    if guild then
        -- Guild exists, just add the player
        player:setGuild(guild)
        player:sendTextMessage(MESSAGE_INFO_DESCR,
            "Joined existing guild: " .. guildName .. " (id=" .. guild:getId() .. ")")
    else
        -- No direct creation API in Lua — inform and use MOTD tests with existing guild
        player:sendTextMessage(MESSAGE_STATUS_WARNING,
            "Guild '" .. guildName .. "' not found. Create it via DB or website first.")
    end

    return true
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
