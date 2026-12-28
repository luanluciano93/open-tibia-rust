function onUpdateDatabase()
	logger.info("Updating database to version 66 (feat: player concurrency lock columns and index)")

	addColumn("players", "is_locked", "tinyint(1) NOT NULL DEFAULT '0'")
	addColumn("players", "locked_at", "bigint(20) NOT NULL DEFAULT '0'")
	addColumn("players", "lock_reason", "varchar(64) NOT NULL DEFAULT ''")
	addIndex("players", "idx_players_concurrency_lock", "`is_locked`, `locked_at`")
end
