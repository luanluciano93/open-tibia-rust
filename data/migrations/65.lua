function onUpdateDatabase()
	logger.info("Updating database to version 65 (feat: char bazaar auction flag on players)")

	addColumn("players", "charbazaar", "tinyint(1) NOT NULL DEFAULT '0'")
end
