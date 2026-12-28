function onUpdateDatabase()
	logger.info("Updating database to version 53 (fix: player_charms foreign key with ON DELETE CASCADE)")

	cascadeForeignKey("player_charms", "player_charms_players_fk", "player_id", "players", "id")
end
