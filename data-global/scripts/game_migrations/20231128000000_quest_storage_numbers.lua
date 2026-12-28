-- Not in Crystal Server. A character that comes from the Canary datapack has its quest progress under numbers that
-- Crystal uses for something else: this moves each value to the number of the same quest step. What has no
-- equivalent is kept out of the way, at its number + PARKED, so nothing is lost.
-- The date in the name makes it run before the migrations that read storages.
-- It also gives the learned spells the names they have in Crystal.
local migration = Migration("20231128000000_quest_storage_numbers")

local PARKED = 900000000

-- first and last old number, first new number
local moved = {
	{ 45202, 45231, 45204 }, -- FerumbrasAscension
	{ 45232, 45233, 45202 }, -- FerumbrasAscension
	{ 45234, 45272, 45235 }, -- FerumbrasAscension
	{ 46030, 46030, 46117 }, -- TheSecretLibrary
	{ 46031, 46099, 46030 }, -- TheSecretLibrary
	{ 46801, 46801, 51015 }, -- GoldenOutfits
	{ 46860, 46871, 46852 }, -- GraveDanger
	{ 46872, 46872, 46874 }, -- GraveDanger
	{ 46875, 46875, 46868 }, -- GraveDanger
	{ 46878, 46878, 46872 }, -- GraveDanger
	{ 46883, 46883, 46866 }, -- GraveDanger
	{ 46887, 46887, 46870 }, -- GraveDanger
	{ 46888, 46888, 46877 }, -- GraveDanger
	{ 46890, 46890, 46875 }, -- GraveDanger
	{ 46892, 46892, 46878 }, -- HandOfTheInquisitionOutfits
	{ 46895, 46905, 50015 }, -- KilmareshQuest
	{ 46910, 46925, 50026 }, -- KilmareshQuest
	{ 46926, 46926, 50043 }, -- KilmareshQuest
}

local withoutEquivalent = "43310, 43311, 43312, 43313, 43314, 43315, 43316, 45799, 45988, 46852, 46853, 46854, 46855, 46856, 46857, 46858, 46859, 46874, 46877"

local renamedSpells = {
	["druid familiar"] = "summon druid familiar",
	["knight familiar"] = "summon knight familiar",
	["paladin familiar"] = "summon paladin familiar",
	["sorcerer familiar"] = "summon sorcerer familiar",
	["lightest magic missile"] = "practise magic missile",
	["practice healing"] = "practise healing",
}

-- Both datapacks have the first migration, only Crystal has the second one
local function playedOnCanaryDatapack()
	local done = KV.scoped("migrations")
	return done:get("20231128213158_move_hireling_data_to_kv") and not done:get("20241708485868_move_some_storages_to_kv")
end

function migration:onExecute()
	if not playedOnCanaryDatapack() then
		return
	end

	for old, new in pairs(renamedSpells) do
		db.query(string.format("UPDATE IGNORE `player_spells` SET `name` = %s WHERE `name` = %s", db.escapeString(new), db.escapeString(old)))
	end

	local where, cases = { "`key` IN (" .. withoutEquivalent .. ")" }, {}
	for _, range in ipairs(moved) do
		local first, last, new = unpack(range)
		where[#where + 1] = string.format("`key` BETWEEN %d AND %d", first, last)
		cases[#cases + 1] = string.format("WHEN `key` BETWEEN %d AND %d THEN `key` - %d", PARKED + first, PARKED + last, PARKED + first - new)
	end

	-- Two steps, because the old and the new numbers overlap
	if not db.query(string.format("UPDATE `player_storage` SET `key` = `key` + %d WHERE %s", PARKED, table.concat(where, " OR "))) then
		error("the quest storages were not moved")
	end
	if not db.query(string.format("UPDATE IGNORE `player_storage` SET `key` = CASE %s ELSE `key` END WHERE `key` >= %d", table.concat(cases, " "), PARKED)) then
		error("the quest storages were not moved")
	end
	logger.info("[Migration] Quest storages and spells moved to the numbers and names of Crystal Server.")
end

migration:register()
