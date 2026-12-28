function onUpdateDatabase()
	logger.info("Updating database to version 49 (feat: animus mastery (soulpit))")

	addColumn("players", "animus_mastery", "mediumblob DEFAULT NULL")
end
