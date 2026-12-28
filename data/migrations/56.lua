function onUpdateDatabase()
	logger.info("Updating database to version 56 (fixing constraints + delete cascade)")

	-- Version 45 gave every account the groups 1, 2 and 3. The key is only the id now, so repeated
	-- ids get new ones, in the list as well.
	dropForeignKey("account_vipgrouplist", "account_vipgrouplist_vipgroup_fk")
	if indexExists("account_vipgrouplist", "account_vipgrouplist_vipgroup_fk") then
		db.query("ALTER TABLE `account_vipgrouplist` DROP INDEX `account_vipgrouplist_vipgroup_fk`")
	end
	if primaryKey("account_vipgroups") ~= "id" then
		local repeated = db.storeQuery("SELECT `id` FROM `account_vipgroups` GROUP BY `id` HAVING COUNT(*) > 1 LIMIT 1")
		if repeated then
			Result.free(repeated)
			local renumbered = "(SELECT `id`, `account_id`, ROW_NUMBER() OVER (ORDER BY `account_id`, `id`) + (SELECT MAX(`id`) FROM `account_vipgroups`) AS `new_id` FROM `account_vipgroups`) `r`"
			db.query("START TRANSACTION")
			db.query("UPDATE `account_vipgrouplist` `l` INNER JOIN " .. renumbered .. " ON `r`.`id` = `l`.`vipgroup_id` AND `r`.`account_id` = `l`.`account_id` SET `l`.`vipgroup_id` = `r`.`new_id`")
			db.query("UPDATE `account_vipgroups` `g` INNER JOIN " .. renumbered .. " ON `r`.`id` = `g`.`id` AND `r`.`account_id` = `g`.`account_id` SET `g`.`id` = `r`.`new_id`")
			db.query("COMMIT")
		end
		db.query("ALTER TABLE `account_vipgroups` DROP PRIMARY KEY, ADD PRIMARY KEY (`id`)")
	end

	if primaryKey("player_taskhunt") ~= "player_id,slot" then
		db.query("ALTER TABLE `player_taskhunt` ADD PRIMARY KEY (`player_id`, `slot`)")
	end

	cascadeForeignKey("account_vipgroups", "account_vipgroups_accounts_fk", "account_id", "accounts", "id")
	cascadeForeignKey("account_vipgrouplist", "account_vipgrouplist_vipgroup_fk", "vipgroup_id", "account_vipgroups", "id")
	cascadeForeignKey("player_kills", "player_kills_players_fk", "player_id", "players", "id")
	cascadeForeignKey("player_prey", "player_prey_players_fk", "player_id", "players", "id")
	cascadeForeignKey("player_taskhunt", "player_taskhunt_players_fk", "player_id", "players", "id")
	cascadeForeignKey("player_bosstiary", "player_bosstiary_players_fk", "player_id", "players", "id")
	cascadeForeignKey("player_stash", "player_stash_players_fk", "player_id", "players", "id")
end
