local mType = Game.createMonsterType("Lizard Executioner")
local monster = {}

monster.description = "a lizard executioner"
monster.experience = 90
monster.outfit = {
	lookType = 1929,
	lookHead = 114,
	lookBody = 57,
	lookLegs = 75,
	lookFeet = 75,
	lookAddons = 0,
	lookMount = 0,
}

monster.raceId = 2784
monster.Bestiary = {
	class = "Reptile",
	race = BESTY_RACE_REPTILE,
	toKill = 500,
	FirstUnlock = 25,
	SecondUnlock = 250,
	CharmsPoints = 15,
	Stars = 2,
	Occurrence = 0,
	Locations = "Hidden Lizard Temple.",
}

monster.health = 74
monster.maxHealth = 74
monster.race = "blood"
monster.corpse = 53091
monster.speed = 82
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
	{ text = "Zztab Zztab!", yell = false },
}

monster.loot = {
	{ name = "gold coin", chance = 61500, maxCount = 25 },
	{ name = "health potion", chance = 21870 },
	{ name = "lizard tail", chance = 4560 },
	{ name = "templar scytheblade", chance = 1820 },
	{ name = "hatchet", chance = 1590 },
	{ name = "salamander shield", chance = 1140 },
	{ name = "lizard scale", chance = 910 },
	{ name = "lizard leather", chance = 230 },
	{ name = "mace", chance = 230 },
}

monster.attacks = {
	{ name = "melee", interval = 2000, chance = 100, minDamage = 0, maxDamage = -25 },
	{ name = "combat", interval = 2000, chance = 15, type = COMBAT_EARTHDAMAGE, minDamage = -10, maxDamage = -25, range = 1, effect = CONST_ME_SMALLPLANTS, target = true },
}

monster.defenses = {
	defense = 14,
	armor = 3,
	mitigation = 0.10,
}

monster.elements = {
	{ type = COMBAT_PHYSICALDAMAGE, percent = 0 },
	{ type = COMBAT_ENERGYDAMAGE, percent = 0 },
	{ type = COMBAT_EARTHDAMAGE, percent = 20 },
	{ type = COMBAT_FIREDAMAGE, percent = -10 },
	{ type = COMBAT_LIFEDRAIN, percent = 0 },
	{ type = COMBAT_MANADRAIN, percent = 0 },
	{ type = COMBAT_DROWNDAMAGE, percent = 0 },
	{ type = COMBAT_ICEDAMAGE, percent = 0 },
	{ type = COMBAT_HOLYDAMAGE, percent = -10 },
	{ type = COMBAT_DEATHDAMAGE, percent = 0 },
}

monster.immunities = {
	{ type = "paralyze", condition = false },
	{ type = "outfit", condition = false },
	{ type = "invisible", condition = false },
	{ type = "bleed", condition = false },
}

mType:register(monster)
