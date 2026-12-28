function onUpdateDatabase()
	logger.info("Updating database to version 50 (House Auction)")

	dropColumns("houses", { "bid", "bid_end", "last_bid", "highest_bidder" })
	addColumn("houses", "bidder", "int(11) NOT NULL DEFAULT '0'")
	addColumn("houses", "bidder_name", "varchar(255) NOT NULL DEFAULT ''")
	addColumn("houses", "highest_bid", "int(11) NOT NULL DEFAULT '0'")
	addColumn("houses", "internal_bid", "int(11) NOT NULL DEFAULT '0'")
	addColumn("houses", "bid_end_date", "int(11) NOT NULL DEFAULT '0'")
	addColumn("houses", "state", "smallint(5) UNSIGNED NOT NULL DEFAULT '0'")
	addColumn("houses", "transfer_status", "tinyint(1) DEFAULT '0'")
	addColumn("accounts", "house_bid_id", "int(11) NOT NULL DEFAULT '0'")
end
