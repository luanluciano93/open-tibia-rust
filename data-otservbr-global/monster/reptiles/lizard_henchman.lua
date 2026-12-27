local mType = Game.createMonsterType("Lizard Henchman")
local monster = {}

monster.description = "a lizard henchman"
monster.experience = 70
monster.outfit = {
	lookType = 1927,
	lookHead = 117,
	lookBody = 4,
	lookLegs = 56,
	lookFeet = 11,
	lookAddons = 0,
	lookMount = 0,
}

monster.raceId = 2781
monster.Bestiary = {
	class = "Reptile",
	race = BESTY_RACE_REPTILE,
	toKill = 500,
	FirstUnlock = 25,
	SecondUnlock = 250,
	CharmsPoints = 15,
	Stars = 1,
	Occurrence = 0,
	Locations = "Targuna, Hidden Lizard Temple.",
}

monster.health = 50
monster.maxHealth = 50
monster.race = "blood"
monster.corpse = 53085
monster.speed = 76
monster.manaCost = 0

monster.changeTarget = {
	interval = 4000,
	chance = 10,
}

monster.strategiesTarget = {
	nearest = 100,
}

monster.flags = {
	summonable = false,
	attackable = true,
	hostile = true,
	convinceable = false,
	pushable = false,
	rewardBoss = false,
	illusionable = true,
	canPushItems = true,
	canPushCreatures = false,
	staticAttackChance = 90,
	targetDistance = 1,
	runHealth = 0,
	healthHidden = false,
	isBlockable = false,
	canWalkOnEnergy = false,
	canWalkOnFire = false,
	canWalkOnPoison = false,
}

monster.light = {
	level = 0,
	color = 0,
}

monster.voices = {
	interval = 5000,
	chance = 10,
	{ text = "For the clan!", yell = false },
}

monster.loot = {
	{ name = "gold coin", chance = 70860, maxCount = 15 },
	{ name = "arrow", chance = 19240, maxCount = 14 },
	{ name = "health potion", chance = 16860 },
	{ name = "spear", chance = 11140 },
	{ name = "sail pass", chance = 10000 },
	{ name = "lizard tail", chance = 3810 },
	{ id = 3457, chance = 1140 }, -- shovel
	{ name = "lizard scale", chance = 1330 },
	{ name = "lizard leather", chance = 950 },
	{ name = "sentinel shield", chance = 480 },
}

monster.attacks = {
	{ name = "melee", interval = 2000, chance = 100, minDamage = 0, maxDamage = -15 },
	{ name = "combat", interval = 2000, chance = 10, type = COMBAT_EARTHDAMAGE, minDamage = -3, maxDamage = -10, range = 1, effect = CONST_ME_SMALLPLANTS, target = true },
}

monster.defenses = {
	defense = 8,
	armor = 2,
	mitigation = 0.07,
}

monster.elements = {
	{ type = COMBAT_PHYSICALDAMAGE, percent = 0 },
	{ type = COMBAT_ENERGYDAMAGE, percent = 0 },
	{ type = COMBAT_EARTHDAMAGE, percent = 15 },
	{ type = COMBAT_FIREDAMAGE, percent = -15 },
	{ type = COMBAT_LIFEDRAIN, percent = 0 },
	{ type = COMBAT_MANADRAIN, percent = 0 },
	{ type = COMBAT_DROWNDAMAGE, percent = 0 },
	{ type = COMBAT_ICEDAMAGE, percent = 20 },
	{ type = COMBAT_HOLYDAMAGE, percent = 0 },
	{ type = COMBAT_DEATHDAMAGE, percent = 0 },
}

monster.immunities = {
	{ type = "paralyze", condition = false },
	{ type = "outfit", condition = false },
	{ type = "invisible", condition = false },
	{ type = "bleed", condition = false },
}

mType:register(monster)
