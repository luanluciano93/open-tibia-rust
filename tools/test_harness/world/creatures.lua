-- Creatures that stand still and always do the same, for the test cases.

local function monster(name, health, loot)
	local mType = Game.createMonsterType(name)
	mType:register({
		description = "a " .. name:lower(),
		experience = 50,
		outfit = { lookType = 21 },
		health = health,
		maxHealth = health,
		race = "blood",
		corpse = 5964,
		speed = 0,
		manaCost = 0,
		changeTarget = { interval = 4000, chance = 0 },
		flags = {
			summonable = false,
			attackable = true,
			hostile = false,
			convinceable = false,
			pushable = false,
			rewardBoss = false,
			illusionable = false,
			canPushItems = false,
			canPushCreatures = false,
			staticAttackChance = 90,
			targetDistance = 1,
			runHealth = 0,
			healthHidden = false,
			isBlockable = false,
		},
		light = { level = 0, color = 0 },
		loot = loot,
		attacks = {},
		defenses = { defense = 0, armor = 0, mitigation = 0 },
	})
end

monster("Harness Target", 100000, {})
monster("Harness Prey", 1, { { name = "gold coin", chance = 100000 } })

local npcType = Game.createNpcType("Harness Trader")
npcType.onThink = function() end
npcType.onSay = function(npc, creature, type, message)
	if message:lower() == "trade" then
		npc:openShopWindow(creature)
	elseif message:lower() == "hi" then
		npc:setPlayerInteraction(creature:getId(), 1)
		npc:say("Hello " .. creature:getName() .. ".", TALKTYPE_PRIVATE_NP, false, creature)
	end
end
npcType.onBuyItem = function(npc, player, itemId, subType, amount, ignore, inBackpacks)
	npc:sellItem(player, itemId, amount, subType, 0, ignore, inBackpacks)
end
npcType.onSellItem = function(_, player, _, _, amount, _, name, totalCost)
	player:sendTextMessage(MESSAGE_TRADE, string.format("Sold %ix %s for %i gold.", amount, name, totalCost))
end
npcType.onCheckItem = function() end
npcType:register({
	name = "Harness Trader",
	description = "Harness Trader",
	health = 100,
	maxHealth = 100,
	walkInterval = 0,
	walkRadius = 0,
	outfit = { lookType = 133, lookHead = 19, lookBody = 76, lookLegs = 60, lookFeet = 1 },
	flags = { floorchange = false },
	shop = {
		{ itemName = "health potion", clientId = 266, buy = 50 },
		{ itemName = "rope", clientId = 3003, buy = 50, sell = 15 },
		{ itemName = "vial", clientId = 2874, sell = 5 },
	},
})
