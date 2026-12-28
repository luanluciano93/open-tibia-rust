function onUpdateDatabase()
	logger.info("Updating database to version 54 (feat: support to 15.00)")

	addColumn("players", "virtue", "int(10) UNSIGNED NOT NULL DEFAULT '0'")
	addColumn("players", "harmony", "int(10) UNSIGNED NOT NULL DEFAULT '0'")
end
