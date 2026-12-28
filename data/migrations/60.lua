function onUpdateDatabase()
	logger.info("Updating database to version 60 (rename tracker_list column)")

	if columnExists("player_charms", "tracker list") then
		db.query("ALTER TABLE `player_charms` CHANGE COLUMN `tracker list` `tracker_list` BLOB NULL")
	end
end
