local mType = Game.createMonsterType("Herald of Fire")
local monster = {}

monster.description = "Herald of Fire"
monster.experience = 1350
monster.outfit = {
	lookType = 1931,
	lookHead = 0,
	lookBody = 0,
	lookLegs = 0,
	lookFeet = 0,
	lookAddons = 0,
	lookMount = 0,
}

monster.raceId = 2790
monster.Bestiary = {
	class = "Elemental",
	race = BESTY_RACE_ELEMENTAL,
	toKill = 1,
	FirstUnlock = 1,
	SecondUnlock = 1,
	CharmsPoints = 50,
	Stars = 3,
	Occurrence = 2,
	Locations = "Crimson Court.",
}

monster.health = 900
monster.maxHealth = 900
monster.race = "fire"
monster.corpse = 53103
monster.speed = 110
monster.manaCost = 0

monster.changeTarget = {
	interval = 4000,
	chance = 20,
}

monster.strategiesTarget = {
	nearest = 60,
	health = 20,
	damage = 10,
	random = 10,
}

monster.flags = {
	summonable = false,
	attackable = true,
	hostile = true,
	convinceable = false,
	pushable = false,
	rewardBoss = true,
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
	level = 6,
	color = 206,
}

monster.voices = {
	interval = 5000,
	chance = 10,
	{ text = "ASH AND EMBER PROTECT ME!!!", yell = true },
	{ text = "BUUUUUURN!!!!", yell = true },
	{ text = "I will burn you to a crisp!", yell = false },
	{ text = "Let me show you what real power feels like!", yell = false },
	{ text = "THERE IS NO ESCAPING!!!", yell = true },
	{ text = "You're nothing to me!", yell = false },
}

monster.loot = {
	-- Common (100%)
	{ name = "gold coin", chance = 100000, maxCount = 100 },
	{ name = "platinum coin", chance = 100000 },
	-- Common (60-66%)
	{ name = "small ruby", chance = 66230 },
	{ name = "infernoid ember", chance = 60270 },
	-- Common (31-42%)
	{ name = "health potion", chance = 41720, maxCount = 5 },
	{ name = "mana potion", chance = 41720, maxCount = 5 },
	{ name = "charred mask", chance = 31130 },
	-- Uncommon (5-9%)
	{ id = 12600, chance = 8610 }, -- coal
	{ name = "battle axe", chance = 6620 },
	{ id = 52864, chance = 6620 }, -- proficiency catalyst
	{ id = 36651, chance = 5300 }, -- pair of monk fists
	-- Semi-rare (4-5%)
	{ name = "battle hammer", chance = 4640 },
	{ name = "elvish bow", chance = 4640 },
	{ name = "wand of dragonbreath", chance = 4640 },
	{ name = "moonlight rod", chance = 3970 },
	{ name = "ratana", chance = 3970 },
}

monster.attacks = {
	{ name = "melee", interval = 2000, chance = 100, minDamage = 0, maxDamage = -25 },
	{ name = "combat", interval = 2000, chance = 25, type = COMBAT_FIREDAMAGE, minDamage = -10, maxDamage = -25, length = 5, spread = 0, effect = CONST_ME_FIREATTACK, target = false },
	{ name = "combat", interval = 2000, chance = 15, type = COMBAT_FIREDAMAGE, minDamage = -15, maxDamage = -30, radius = 4, effect = CONST_ME_FIREAREA, target = false },
}

monster.defenses = {
	defense = 25,
	armor = 15,
	{ name = "combat", interval = 2000, chance = 15, type = COMBAT_HEALING, minDamage = 10, maxDamage = 20, effect = CONST_ME_MAGIC_BLUE, target = false },
}

monster.elements = {
	{ type = COMBAT_PHYSICALDAMAGE, percent = 0 },
	{ type = COMBAT_ENERGYDAMAGE, percent = 0 },
	{ type = COMBAT_EARTHDAMAGE, percent = 0 },
	{ type = COMBAT_FIREDAMAGE, percent = 0 },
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
	{ type = "invisible", condition = true },
	{ type = "bleed", condition = false },
}

mType:register(monster)
