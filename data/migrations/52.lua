function onUpdateDatabase()
	logger.info("Updating database to version 52 (feat: support to 14.11)")

	dropColumns("player_charms", {
		"rune_wound",
		"rune_enflame",
		"rune_poison",
		"rune_freeze",
		"rune_zap",
		"rune_curse",
		"rune_cripple",
		"rune_parry",
		"rune_dodge",
		"rune_adrenaline",
		"rune_numb",
		"rune_cleanse",
		"rune_bless",
		"rune_scavenge",
		"rune_gut",
		"rune_low_blow",
		"rune_divine",
		"rune_vamp",
		"rune_void",
	})

	if columnExists("player_charms", "player_guid") then
		db.query([[
			ALTER TABLE `player_charms`
			MODIFY COLUMN `charm_points` SMALLINT NOT NULL DEFAULT '0',
			MODIFY COLUMN `UsedRunesBit` INT NOT NULL DEFAULT '0',
			MODIFY COLUMN `UnlockedRunesBit` INT NOT NULL DEFAULT '0',
			MODIFY COLUMN `charm_expansion` BOOLEAN NOT NULL DEFAULT FALSE,
			CHANGE COLUMN `player_guid` `player_id` int(11) NOT NULL
		]])
	end
	cascadeForeignKey("player_charms", "player_charms_players_fk", "player_id", "players", "id")

	addColumn("player_charms", "max_charm_points", "SMALLINT NOT NULL DEFAULT '0'")
	addColumn("player_charms", "charms", "BLOB NULL")
	addColumn("player_charms", "minor_charm_echoes", "SMALLINT NOT NULL DEFAULT '0'")
	-- The initial echoes are given once. This column comes last, so that it marks them as given.
	if not columnExists("player_charms", "max_minor_charm_echoes") then
		db.query("UPDATE `player_charms` `pc` INNER JOIN `players` `p` ON `pc`.`player_id` = `p`.`id` SET `pc`.`minor_charm_echoes` = 100 WHERE `p`.`vocation` >= 5")
		addColumn("player_charms", "max_minor_charm_echoes", "SMALLINT NOT NULL DEFAULT '0'")
		db.query("UPDATE `player_charms` SET `max_minor_charm_echoes` = `minor_charm_echoes`")
	end
end
