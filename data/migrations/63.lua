function onUpdateDatabase()
	logger.info("Updating database to version 63 (fix: player_weekly_tasks weekly_progress_finished column)")

	addColumn("player_weekly_tasks", "weekly_progress_finished", "tinyint NOT NULL DEFAULT 0 AFTER `needs_reward`")
end
