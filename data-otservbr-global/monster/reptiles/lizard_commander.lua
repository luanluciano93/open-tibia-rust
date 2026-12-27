local mType = Game.createMonsterType("Lizard Commander")
local monster = {}

monster.description = "a lizard commander"
monster.experience = 240
monster.outfit = {
	lookType = 1930,
	lookHead = 117,
	lookBody = 6,
	lookLegs = 11,
	lookFeet = 79,
	lookAddons = 0,
	lookMount = 0,
}

monster.raceId = 2785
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

monster.health = 160
monster.maxHealth = 160
monster.race = "blood"
monster.corpse = 53093
monster.speed = 88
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
	canWalkOnEnergy = true,
	canWalkOnFire = false,
	canWalkOnPoison = true,
}

monster.light = {
	level = 0,
	color = 0,
}

monster.voices = {
	interval = 5000,
	chance = 10,
	{ text = "Way to zzlow!", yell = false },
}

monster.loot = {
	{ name = "gold coin", chance = 71790, maxCount = 25 },
	{ name = "dragon necklace", chance = 48720 },
	{ name = "health potion", chance = 30770, maxCount = 4 },
	{ name = "mana potion", chance = 30770, maxCount = 3 },
	{ name = "lizard tail", chance = 25640 },
	{ name = "scale armor", chance = 7690 },
	{ name = "small emerald", chance = 3000 },
	{ name = "green dragon leather", chance = 1500 },
	{ name = "lizard scale", chance = 1500 },
}

monster.attacks = {
	{ name = "melee", interval = 2000, chance = 100, minDamage = 0, maxDamage = -30 },
	{ name = "combat", interval = 2000, chance = 20, type = COMBAT_EARTHDAMAGE, minDamage = -10, maxDamage = -25, range = 1, effect = CONST_ME_SMALLPLANTS, target = true },
}

monster.defenses = {
	defense = 18,
	armor = 4,
	mitigation = 0.15,
}

monster.elements = {
	{ type = COMBAT_PHYSICALDAMAGE, percent = 0 },
	{ type = COMBAT_ENERGYDAMAGE, percent = 0 },
	{ type = COMBAT_EARTHDAMAGE, percent = 15 },
	{ type = COMBAT_FIREDAMAGE, percent = -10 },
	{ type = COMBAT_LIFEDRAIN, percent = 0 },
	{ type = COMBAT_MANADRAIN, percent = 0 },
	{ type = COMBAT_DROWNDAMAGE, percent = 0 },
	{ type = COMBAT_ICEDAMAGE, percent = -5 },
	{ type = COMBAT_HOLYDAMAGE, percent = -5 },
	{ type = COMBAT_DEATHDAMAGE, percent = 0 },
}

monster.immunities = {
	{ type = "paralyze", condition = true },
	{ type = "outfit", condition = false },
	{ type = "invisible", condition = true },
	{ type = "bleed", condition = false },
}

mType:register(monster)
