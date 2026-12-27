local mType = Game.createMonsterType("Lizard Swordmaster")
local monster = {}

monster.description = "a lizard swordmaster"
monster.experience = 80
monster.outfit = {
	lookType = 1929,
	lookHead = 117,
	lookBody = 4,
	lookLegs = 11,
	lookFeet = 6,
	lookAddons = 0,
	lookMount = 0,
}

monster.raceId = 2783
monster.Bestiary = {
	class = "Reptile",
	race = BESTY_RACE_REPTILE,
	toKill = 500,
	FirstUnlock = 25,
	SecondUnlock = 250,
	CharmsPoints = 15,
	Stars = 1,
	Occurrence = 0,
	Locations = "Hidden Lizard Temple.",
}

monster.health = 68
monster.maxHealth = 68
monster.race = "blood"
monster.corpse = 53089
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
	{ text = "My zzword will guide me!", yell = false },
	{ text = "Thizz will be your end!", yell = false },
}

monster.loot = {
	{ name = "gold coin", chance = 67170, maxCount = 22 },
	{ name = "health potion", chance = 14800 },
	{ name = "arrow", chance = 11570, maxCount = 14 },
	{ name = "lizard tail", chance = 5120 },
	{ name = "lizard leather", chance = 950 },
	{ name = "lizard scale", chance = 950 },
	{ name = "salamander shield", chance = 570 },
	{ name = "templar scytheblade", chance = 570 },
}

monster.attacks = {
	{ name = "melee", interval = 2000, chance = 100, minDamage = 0, maxDamage = -20 },
	{ name = "combat", interval = 2000, chance = 15, type = COMBAT_EARTHDAMAGE, minDamage = -5, maxDamage = -15, range = 1, effect = CONST_ME_SMALLPLANTS, target = true },
}

monster.defenses = {
	defense = 12,
	armor = 3,
	mitigation = 0.07,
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
