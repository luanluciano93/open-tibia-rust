function onUpdateDatabase()
	logger.info("Updating database to version 58 (weapon proficiencies)")

	addColumn("players", "weapon_proficiencies", "mediumblob DEFAULT NULL")
end
