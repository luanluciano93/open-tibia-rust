function onUpdateDatabase()
	logger.info("Updating database to version 59 (player charms change to INT size)")

	for _, columnName in ipairs({ "charm_points", "minor_charm_echoes", "max_charm_points", "max_minor_charm_echoes" }) do
		db.query(string.format("UPDATE `player_charms` SET `%s` = 0 WHERE `%s` < 0", columnName, columnName))
		db.query(string.format("ALTER TABLE `player_charms` MODIFY COLUMN `%s` int(10) UNSIGNED NOT NULL DEFAULT 0", columnName))
	end
end
