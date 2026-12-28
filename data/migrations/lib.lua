-- Helpers for the migrations. The server loads this file before the numbered ones.
-- MySQL cannot roll back ALTER TABLE, so a migration that stopped halfway runs again
-- from the top: every step has to check whether it was already done.

local function hasRow(query, ...)
	local result = db.storeQuery(string.format(query, ...))
	if not result then
		return false
	end
	Result.free(result)
	return true
end

function tableExists(tableName)
	return hasRow("SELECT 1 FROM `information_schema`.`TABLES` WHERE `TABLE_SCHEMA` = DATABASE() AND `TABLE_NAME` = '%s'", tableName)
end

function columnExists(tableName, columnName)
	return hasRow("SELECT 1 FROM `information_schema`.`COLUMNS` WHERE `TABLE_SCHEMA` = DATABASE() AND `TABLE_NAME` = '%s' AND `COLUMN_NAME` = '%s'", tableName, columnName)
end

function indexExists(tableName, indexName)
	return hasRow("SELECT 1 FROM `information_schema`.`STATISTICS` WHERE `TABLE_SCHEMA` = DATABASE() AND `TABLE_NAME` = '%s' AND `INDEX_NAME` = '%s'", tableName, indexName)
end

-- Columns of the primary key, in order: "id,world_id". Empty when there is none.
function primaryKey(tableName)
	local result = db.storeQuery(string.format("SELECT `COLUMN_NAME` AS `name` FROM `information_schema`.`STATISTICS` WHERE `TABLE_SCHEMA` = DATABASE() AND `TABLE_NAME` = '%s' AND `INDEX_NAME` = 'PRIMARY' ORDER BY `SEQ_IN_INDEX`", tableName))
	local columns = {}
	if result then
		repeat
			columns[#columns + 1] = Result.getString(result, "name")
		until not Result.next(result)
		Result.free(result)
	end
	return table.concat(columns, ",")
end

function addColumn(tableName, columnName, definition)
	if not columnExists(tableName, columnName) then
		db.query(string.format("ALTER TABLE `%s` ADD COLUMN `%s` %s", tableName, columnName, definition))
	end
end

function dropColumns(tableName, columnNames)
	for _, columnName in ipairs(columnNames) do
		if columnExists(tableName, columnName) then
			db.query(string.format("ALTER TABLE `%s` DROP COLUMN `%s`", tableName, columnName))
		end
	end
end

function addIndex(tableName, indexName, columns)
	if not indexExists(tableName, indexName) then
		db.query(string.format("ALTER TABLE `%s` ADD INDEX `%s` (%s)", tableName, indexName, columns))
	end
end

function dropForeignKey(tableName, keyName)
	if hasRow("SELECT 1 FROM `information_schema`.`TABLE_CONSTRAINTS` WHERE `TABLE_SCHEMA` = DATABASE() AND `TABLE_NAME` = '%s' AND `CONSTRAINT_NAME` = '%s' AND `CONSTRAINT_TYPE` = 'FOREIGN KEY'", tableName, keyName) then
		db.query(string.format("ALTER TABLE `%s` DROP FOREIGN KEY `%s`", tableName, keyName))
	end
end

-- Makes `tableName`.`columnName` follow `parentTable`.`parentColumn` with ON DELETE CASCADE.
-- Rows whose parent is gone are removed first: the key could not be created with them,
-- and they are what the cascade would have removed.
function cascadeForeignKey(tableName, keyName, columnName, parentTable, parentColumn)
	local result = db.storeQuery(string.format(
		"SELECT `k`.`CONSTRAINT_NAME` AS `name`, `r`.`DELETE_RULE` AS `rule` FROM `information_schema`.`KEY_COLUMN_USAGE` `k` "
			.. "INNER JOIN `information_schema`.`REFERENTIAL_CONSTRAINTS` `r` ON `r`.`CONSTRAINT_SCHEMA` = `k`.`CONSTRAINT_SCHEMA` AND `r`.`TABLE_NAME` = `k`.`TABLE_NAME` AND `r`.`CONSTRAINT_NAME` = `k`.`CONSTRAINT_NAME` "
			.. "WHERE `k`.`TABLE_SCHEMA` = DATABASE() AND `k`.`TABLE_NAME` = '%s' AND `k`.`COLUMN_NAME` = '%s' AND `k`.`REFERENCED_TABLE_NAME` = '%s'",
		tableName,
		columnName,
		parentTable
	))
	if result then
		local name, rule = Result.getString(result, "name"), Result.getString(result, "rule")
		Result.free(result)
		if rule == "CASCADE" then
			return
		end
		dropForeignKey(tableName, name)
	end

	db.query(string.format("DELETE `child` FROM `%s` `child` LEFT JOIN `%s` `parent` ON `parent`.`%s` = `child`.`%s` WHERE `parent`.`%s` IS NULL", tableName, parentTable, parentColumn, columnName, parentColumn))
	db.query(string.format("ALTER TABLE `%s` ADD CONSTRAINT `%s` FOREIGN KEY (`%s`) REFERENCES `%s` (`%s`) ON DELETE CASCADE", tableName, keyName, columnName, parentTable, parentColumn))
end
