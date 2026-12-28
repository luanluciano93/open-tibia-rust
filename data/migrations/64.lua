function onUpdateDatabase()
	logger.info("Updating database to version 64 (multiworld system)")

	db.query([[
		CREATE TABLE IF NOT EXISTS `worlds` (
			`id` int(3) UNSIGNED NOT NULL AUTO_INCREMENT,
			`name` varchar(80) NOT NULL,
			`type` enum('no-pvp','pvp','retro-pvp','pvp-enforced','retro-hardcore') NOT NULL,
			`motd` varchar(255) NOT NULL DEFAULT '',
			`location` enum('Europe','North America','South America','Oceania') NOT NULL,
			`ip` varchar(15) NOT NULL,
			`port` int(5) UNSIGNED NOT NULL,
			`port_status` int(6) UNSIGNED NOT NULL,
			`creation` int(11) NOT NULL DEFAULT 0,
			CONSTRAINT `worlds_pk` PRIMARY KEY (`id`),
			CONSTRAINT `worlds_unique` UNIQUE (`name`)
		) ENGINE=InnoDB DEFAULT CHARSET=utf8
	]])

	-- Everything that exists today belongs to world 1. The server replaces this row with the
	-- values of config.lua when it starts.
	db.query("INSERT IGNORE INTO `worlds` (`id`, `name`, `type`, `location`, `ip`, `port`, `port_status`) VALUES (1, 'Crystal', 'pvp', 'South America', '127.0.0.1', 7172, 7173)")

	local tables = { "server_config", "players_online", "players", "guilds", "houses", "house_lists", "account_viplist", "tile_store", "market_offers", "market_history" }
	for _, tableName in ipairs(tables) do
		local definition = "int(3) UNSIGNED NOT NULL DEFAULT 1"
		if columnExists(tableName, "world_id") then
			-- Older global datapacks had this column, usually with 0. Without a matching world the
			-- foreign key below would treat the rows as orphans and remove them.
			db.query(string.format("ALTER TABLE `%s` MODIFY `world_id` %s", tableName, definition))
			db.query(string.format("UPDATE `%s` SET `world_id` = 1 WHERE `world_id` NOT IN (SELECT `id` FROM `worlds`)", tableName))
		else
			addColumn(tableName, "world_id", definition)
		end
	end

	if primaryKey("server_config") ~= "world_id,config" then
		db.query("ALTER TABLE `server_config` DROP PRIMARY KEY, ADD PRIMARY KEY (`world_id`, `config`)")
	end

	if primaryKey("houses") ~= "id,world_id" then
		dropForeignKey("house_lists", "houses_list_house_fk")
		dropForeignKey("tile_store", "tile_store_account_fk")
		db.query("ALTER TABLE `houses` DROP PRIMARY KEY, ADD PRIMARY KEY (`id`, `world_id`)")
	end
	cascadeForeignKey("house_lists", "houses_list_house_fk", "house_id", "houses", "id")
	cascadeForeignKey("tile_store", "tile_store_account_fk", "house_id", "houses", "id")

	-- players_online is a MEMORY table: the server recreates its rows, and it holds no foreign keys.
	dropForeignKey("players_online", "players_online_players_fk")
	addIndex("players_online", "world_id", "`world_id`")
	for _, tableName in ipairs(tables) do
		if tableName ~= "players_online" then
			cascadeForeignKey(tableName, tableName .. "_worlds_fk", "world_id", "worlds", "id")
		end
	end

	db.query("DROP TRIGGER IF EXISTS `ondelete_players`")
	db.query([[
		CREATE TRIGGER `ondelete_players` BEFORE DELETE ON `players` FOR EACH ROW BEGIN
			UPDATE `houses` SET `owner` = 0 WHERE `owner` = OLD.`id` AND `world_id` = OLD.`world_id`;
		END
	]])
end
