local mType = Game.createMonsterType("Sea Captain")
local monster = {}

monster.description = "a sea captain"
monster.experience = 280
monster.outfit = {
	lookType = 98,
	lookHead = 0,
	lookBody = 0,
	lookLegs = 0,
	lookFeet = 0,
	lookAddons = 0,
	lookMount = 0,
}

monster.raceId = 2780
monster.Bestiary = {
	class = "Human",
	race = BESTY_RACE_HUMAN,
	toKill = 500,
	FirstUnlock = 25,
	SecondUnlock = 250,
	CharmsPoints = 15,
	Stars = 2,
	Occurrence = 0,
	Locations = "Aragonia, Goroma.",
}

monster.health = 190
monster.maxHealth = 190
monster.race = "blood"
monster.corpse = 53083
monster.speed = 92
monster.manaCost = 0

monster.changeTarget = {
	interval = 4000,
	chance = 15,
}

monster.strategiesTarget = {
	nearest = 70,
	health = 10,
	damage = 10,
	random = 10,
}

monster.flags = {
	summonable = false,
	attackable = true,
	hostile = true,
	convinceable = false,
	pushable = false,
	rewardBoss = false,
	illusionable = false,
	canPushItems = true,
	canPushCreatures = true,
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
	{ text = "I am the captain now!", yell = false },
	{ text = "All hands on deck!", yell = true },
}

monster.loot = {
	{ name = "gold coin", chance = 100000, maxCount = 30 },
	{ name = "sailor's burn cure", chance = 100000 },
	{ name = "mana potion", chance = 31250, maxCount = 3 },
	{ name = "health potion", chance = 28750, maxCount = 4 },
	{ name = "gold tooth", chance = 18750 },
	{ name = "sabre", chance = 12500 },
	{ name = "rum flask", chance = 5000 },
	{ name = "pirate boots", chance = 1500 },
	{ name = "pirate backpack", chance = 1000 },
	{ name = "pirate bag", chance = 1000 },
	{ name = "pirate hat", chance = 1000 },
	{ name = "piggy bank", chance = 300 },
}

monster.attacks = {
	{ name = "melee", interval = 2000, chance = 100, minDamage = 0, maxDamage = -35 },
	{ name = "combat", interval = 2000, chance = 20, type = COMBAT_ICEDAMAGE, minDamage = -10, maxDamage = -25, range = 1, effect = CONST_ME_ICEATTACK, target = true },
}

monster.defenses = {
	defense = 18,
	armor = 4,
	mitigation = 0.15,
}

monster.elements = {
	{ type = COMBAT_PHYSICALDAMAGE, percent = 5 },
	{ type = COMBAT_ENERGYDAMAGE, percent = -5 },
	{ type = COMBAT_EARTHDAMAGE, percent = 0 },
	{ type = COMBAT_FIREDAMAGE, percent = 0 },
	{ type = COMBAT_LIFEDRAIN, percent = 0 },
	{ type = COMBAT_MANADRAIN, percent = 0 },
	{ type = COMBAT_DROWNDAMAGE, percent = 0 },
	{ type = COMBAT_ICEDAMAGE, percent = 5 },
	{ type = COMBAT_HOLYDAMAGE, percent = 5 },
	{ type = COMBAT_DEATHDAMAGE, percent = 0 },
}

monster.immunities = {
	{ type = "paralyze", condition = true },
	{ type = "outfit", condition = false },
	{ type = "invisible", condition = true },
	{ type = "bleed", condition = false },
}

mType:register(monster)
