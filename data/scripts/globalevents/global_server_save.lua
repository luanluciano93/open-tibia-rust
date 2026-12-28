-- Map day names to os.date("%A") output for weekly task reset check
local weeklyResetDayMap = {
	["sunday"] = 1, ["monday"] = 2, ["tuesday"] = 3, ["wednesday"] = 4,
	["thursday"] = 5, ["friday"] = 6, ["saturday"] = 7,
}

local function ServerSave()
	if configManager.getBoolean(configKeys.GLOBAL_SERVER_SAVE_CLEAN_MAP) then
		cleanMap()
	end

	if configManager.getBoolean(configKeys.GLOBAL_SERVER_SAVE_CLOSE) then
		Game.setGameState(GAME_STATE_CLOSED)
	end
	if configManager.getBoolean(configKeys.GLOBAL_SERVER_SAVE_SHUTDOWN) then
		Game.setGameState(GAME_STATE_SHUTDOWN)
	end

	-- Update daily reward next server save timestamp
	UpdateDailyRewardGlobalStorage(DailyReward.storages.lastServerSave, os.time())

	-- Discovery donations: activate scheduled improved-respawn boosts for the next day
	if DiscoverySystem and DiscoverySystem.onServerSave then
		DiscoverySystem.onServerSave()
	end

	-- Reset raid daily counters
	for name, raid in pairs(Raid.registry) do
		raid.kv:set("checks-today", 0)
		raid.kv:set("last-check-date", os.date("%Y%m%d"))
	end

	-- Weekly task reset: mark all players for reward distribution on the configured reset day
	local resetDayStr = configManager.getString(configKeys.WEEKLY_TASKS_RESET_DAY):lower()
	local resetDayNum = weeklyResetDayMap[resetDayStr]
	local todayNum = tonumber(os.date("%w")) + 1 -- os.date("%w") is 0=Sunday, +1 to match our map (1=Sunday)
	if resetDayNum and todayNum == resetDayNum then
		db.query("UPDATE `player_weekly_tasks` SET `needs_reward` = 1 WHERE LENGTH(`kill_tasks`) > 0")
		logger.info("[ServerSave] Weekly task reset: marked all active players for reward distribution")
	end
end

local function ServerSaveWarning(time)
	-- Calculate remaining time, minus one minute
	local remainingTime = tonumber(time) - 60000
	if configManager.getBoolean(configKeys.GLOBAL_SERVER_SAVE_NOTIFY_MESSAGE) then
		local message = "Server is saving the game in " .. (remainingTime / 60000) .. " minute(s). Please logout."
		Webhook.sendMessage("Server save", message, WEBHOOK_COLOR_WARNING)
		Game.broadcastMessage(message, MESSAGE_GAME_HIGHLIGHT)
	end

	if remainingTime > 60000 then
		addEvent(ServerSaveWarning, 60000, remainingTime)
	else
		addEvent(ServerSave, 60000)
	end
end

local globalServerSave = GlobalEvent("GlobalServerSave")

-- Function that is called by the global events when it reaches the time configured
-- Interval is the time between the event start and the effective save, it will send a notify message every minute
function globalServerSave.onTime(interval)
	local remainingTime = configManager.getNumber(configKeys.GLOBAL_SERVER_SAVE_NOTIFY_DURATION) * 60000
	if configManager.getBoolean(configKeys.GLOBAL_SERVER_SAVE_NOTIFY_MESSAGE) then
		local message = "Server is saving the game in " .. (remainingTime / 60000) .. " minute(s). Please logout."
		Webhook.sendMessage("Server save", message, WEBHOOK_COLOR_WARNING)
		Game.broadcastMessage(message, MESSAGE_GAME_HIGHLIGHT)
	end

	-- Schedule the next warning event in 1 minute (60000 milliseconds)
	addEvent(ServerSaveWarning, 60000, remainingTime)
	return not configManager.getBoolean(configKeys.GLOBAL_SERVER_SAVE_SHUTDOWN)
end

globalServerSave:time(configManager.getString(configKeys.GLOBAL_SERVER_SAVE_TIME))
globalServerSave:register()
