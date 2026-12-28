-- Canary and Crystal share the migrations up to 47 and number the next ones differently:
-- 48 is the house auction in Canary and the player statements in Crystal. The server runs
-- this file before 48 and then Crystal's own 48 onwards, which skip what is already there.
-- `canaryVersion` is the version the database had when it left the Canary numbering.
function onUpdateDatabase(canaryVersion)
	logger.info("Preparing the database for the Crystal migrations")

	-- Until Canary 54 the gods were type 5, which is now the community manager.
	if canaryVersion < 54 then
		db.query("UPDATE `accounts` SET `type` = 6 WHERE `type` = 5")
	end

	-- Crystal has no list of death participants. The texts stay, but new rows do not need one.
	if columnExists("player_deaths", "participants") then
		db.query("ALTER TABLE `player_deaths` MODIFY `participants` TEXT NULL DEFAULT NULL")
	end

	-- Canary 53 moved the forge history to milliseconds and made it unique. Crystal uses seconds.
	addIndex("forge_history", "player_id", "`player_id`")
	if indexExists("forge_history", "unique_player_done_at") then
		db.query("ALTER TABLE `forge_history` DROP INDEX `unique_player_done_at`")
	end
	db.query("UPDATE `forge_history` SET `done_at` = `done_at` DIV 1000 WHERE `done_at` >= 1000000000000")
end
