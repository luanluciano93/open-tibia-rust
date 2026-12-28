function onUpdateDatabase()
	logger.info("Updating database to version 61 (feat: accounts email + password indexes)")

	db.query("ALTER TABLE `accounts` MODIFY `password` VARCHAR(255) NOT NULL")
	addIndex("accounts", "accounts_email", "`email`")
	addIndex("accounts", "accounts_password", "`password`")
end
