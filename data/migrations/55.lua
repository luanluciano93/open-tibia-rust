function onUpdateDatabase()
	logger.info("Updating database to version 55 (save outfits and mounts in database)")

	db.query([[
		CREATE TABLE IF NOT EXISTS `player_outfits` (
			`player_id` int(11) NOT NULL DEFAULT '0',
			`outfit_id` smallint(4) UNSIGNED NOT NULL DEFAULT '0',
			`addons` tinyint(1) UNSIGNED NOT NULL DEFAULT '0',
			CONSTRAINT `player_outfits_pk` PRIMARY KEY (`player_id`, `outfit_id`),
			CONSTRAINT `player_outfits_players_fk`
				FOREIGN KEY (`player_id`) REFERENCES `players` (`id`)
				ON DELETE CASCADE
		) ENGINE=InnoDB DEFAULT CHARSET=utf8
	]])

	db.query([[
		CREATE TABLE IF NOT EXISTS `player_mounts` (
			`player_id` int(11) NOT NULL DEFAULT '0',
			`mount_id` smallint(4) UNSIGNED NOT NULL DEFAULT '0',
			CONSTRAINT `player_mounts_pk` PRIMARY KEY (`player_id`, `mount_id`),
			CONSTRAINT `player_mounts_players_fk`
				FOREIGN KEY (`player_id`) REFERENCES `players` (`id`)
				ON DELETE CASCADE
		) ENGINE=InnoDB DEFAULT CHARSET=utf8
	]])

	addColumn("players", "currentmount", "smallint(5) UNSIGNED NOT NULL DEFAULT '0' AFTER `lookmountfeet`")

	-- Storages 10001000 - 10001499: looktype in the high 16 bits, addons in the low 8.
	-- An outfit found twice keeps the addons of both.
	db.query([[
		INSERT INTO `player_outfits` (`player_id`, `outfit_id`, `addons`)
		SELECT `player_id`, (`value` >> 16) & 65535 AS `outfit`, BIT_OR(`value` & 255)
		FROM `player_storage`
		WHERE `key` BETWEEN 10001000 AND 10001499 AND `value` >= 65536
		GROUP BY `player_id`, `outfit`
		ON DUPLICATE KEY UPDATE `addons` = `player_outfits`.`addons` | VALUES(`addons`)
	]])

	-- Storages 10002001 - 10002010: 31 mounts each, one bit per mount. Crystal's version of this
	-- file only finds the first mount of each storage and then deletes them all.
	for bit = 0, 30 do
		db.query(string.format(
			"INSERT IGNORE INTO `player_mounts` (`player_id`, `mount_id`) SELECT `player_id`, (`key` - 10002001) * 31 + %d FROM `player_storage` WHERE `key` BETWEEN 10002001 AND 10002010 AND `value` > 0 AND (`value` & %d) <> 0",
			bit + 1,
			2 ^ bit
		))
	end

	-- Storage 10002011: the mount in use, which Crystal's version also deletes.
	db.query("UPDATE `players` `p` INNER JOIN `player_storage` `s` ON `s`.`player_id` = `p`.`id` AND `s`.`key` = 10002011 SET `p`.`currentmount` = `s`.`value` WHERE `s`.`value` BETWEEN 1 AND 65535")

	db.query("DELETE FROM `player_storage` WHERE `key` BETWEEN 10001000 AND 10001499 OR `key` BETWEEN 10002001 AND 10002011")
end
