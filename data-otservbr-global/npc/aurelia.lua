local internalNpcName = "Aurelia"
local npcType = Game.createNpcType(internalNpcName)
local npcConfig = {}

npcConfig.name = internalNpcName
npcConfig.description = internalNpcName

npcConfig.health = 100
npcConfig.maxHealth = npcConfig.health
npcConfig.walkInterval = 2000
npcConfig.walkRadius = 2

npcConfig.outfit = {
	lookType = 140,
	lookHead = 114,
	lookBody = 19,
	lookLegs = 95,
	lookFeet = 76,
	lookAddons = 0,
}

npcConfig.flags = {
	floorchange = false,
}

npcConfig.voices = {
	interval = 15000,
	chance = 50,
	{ text = "Welcome to my shop! I buy and sell equipment." },
}

local keywordHandler = KeywordHandler:new()
local npcHandler = NpcHandler:new(keywordHandler)

npcType.onThink = function(npc, interval)
	npcHandler:onThink(npc, interval)
end

npcType.onAppear = function(npc, creature)
	npcHandler:onAppear(npc, creature)
end

npcType.onDisappear = function(npc, creature)
	npcHandler:onDisappear(npc, creature)
end

npcType.onMove = function(npc, creature, fromPosition, toPosition)
	npcHandler:onMove(npc, creature, fromPosition, toPosition)
end

npcType.onSay = function(npc, creature, type, message)
	npcHandler:onSay(npc, creature, type, message)
end

npcType.onCloseChannel = function(npc, creature)
	npcHandler:onCloseChannel(npc, creature)
end

npcType.onBuyItem = function(npc, player, itemId, subType, amount, ignore, inBackpacks, totalCost)
	npc:sellItem(player, itemId, amount, subType, 0, ignore, inBackpacks)
end

npcType.onSellItem = function(npc, player, itemId, subtype, amount, ignore, name, totalCost)
	player:sendTextMessage(MESSAGE_TRADE, string.format("Sold %ix %s for %i gold.", amount, name, totalCost))
end

npcType.onCheckItem = function(npc, player, clientId, subType) end

npcConfig.shop = {
	-- Sells (NPC sells to player)
	{ itemName = "health potion", clientId = 266, buy = 50 },
	{ itemName = "mana potion", clientId = 268, buy = 56 },
	{ itemName = "rope", clientId = 3003, buy = 50, sell = 8 },
	{ itemName = "rapier", clientId = 3272, buy = 15 },
	{ itemName = "spear", clientId = 3277, buy = 10, sell = 3 },
	{ itemName = "mace", clientId = 3286, buy = 90, sell = 30 },
	{ itemName = "short sword", clientId = 3294, buy = 30, sell = 10 },
	{ itemName = "bone sword", clientId = 3338, buy = 75, sell = 20 },
	{ itemName = "bow", clientId = 3350, buy = 350 },
	{ itemName = "arrow", clientId = 3447, buy = 3 },
	{ itemName = "shovel", clientId = 3457, buy = 10, sell = 2 },
	{ itemName = "fish", clientId = 3578, buy = 5, sell = 2 },
	{ itemName = "white mushroom", clientId = 3723, buy = 6, sell = 2 },
	{ itemName = "the scorcher", clientId = 21348, buy = 250 },
	{ itemName = "the chiller", clientId = 21350, buy = 250 },
	{ itemName = "light stone shower rune", clientId = 21351, buy = 25 },
	{ itemName = "lightest missile rune", clientId = 21352, buy = 20 },
	{ itemName = "quiver", clientId = 35562, buy = 350 },
	{ itemName = "light jo staff", clientId = 50166, buy = 250 },
	-- Buys only (NPC buys from player)
	{ itemName = "giant shimmering pearl", clientId = 281, sell = 3000 },
	{ itemName = "giant shimmering pearl", clientId = 282, sell = 3000 },
	{ itemName = "empty potion flask", clientId = 285, sell = 5 },
	{ itemName = "small emerald", clientId = 3032, sell = 250 },
	{ itemName = "stealth ring", clientId = 3049, sell = 200 },
	{ itemName = "spellbook", clientId = 3059, sell = 30 },
	{ itemName = "snakebite rod", clientId = 3066, sell = 100 },
	{ itemName = "wand of vortex", clientId = 3074, sell = 100 },
	{ itemName = "sabre", clientId = 3273, sell = 12 },
	{ itemName = "axe", clientId = 3274, sell = 7 },
	{ itemName = "hatchet", clientId = 3276, sell = 25 },
	{ itemName = "longsword", clientId = 3285, sell = 51 },
	{ itemName = "throwing knife", clientId = 3298, sell = 2 },
	{ itemName = "bone club", clientId = 3337, sell = 5 },
	{ itemName = "templar scytheblade", clientId = 3345, sell = 200 },
	{ itemName = "brass armor", clientId = 3359, sell = 150 },
	{ itemName = "brass legs", clientId = 3372, sell = 49 },
	{ itemName = "soldier helmet", clientId = 3375, sell = 16 },
	{ itemName = "scale armor", clientId = 3377, sell = 75 },
	{ itemName = "charmer's tiara", clientId = 3407, sell = 900 },
	{ itemName = "steel shield", clientId = 3409, sell = 80 },
	{ itemName = "sentinel shield", clientId = 3444, sell = 120 },
	{ itemName = "salamander shield", clientId = 3445, sell = 280 },
	{ itemName = "small axe", clientId = 3462, sell = 5 },
	{ itemName = "ranger's cloak", clientId = 3571, sell = 150 },
	{ itemName = "meat", clientId = 3577, sell = 2 },
	{ itemName = "fire mushroom", clientId = 3731, sell = 200 },
	{ itemName = "lizard leather", clientId = 5876, sell = 150 },
	{ itemName = "lizard scale", clientId = 5881, sell = 120 },
	{ itemName = "wolf paw", clientId = 5897, sell = 70 },
	{ itemName = "bandana", clientId = 5917, sell = 150 },
	{ itemName = "magician's robe", clientId = 7991, sell = 150 },
	{ itemName = "mage hat", clientId = 7992, sell = 25 },
	{ itemName = "ranger legs", clientId = 8095, sell = 36 },
	{ itemName = "plain monk robe", clientId = 50257, sell = 1 },
	{ itemName = "simple jo staff", clientId = 51119, sell = 10 },
	{ itemName = "refined bow", clientId = 51760, sell = 150 },
	{ itemName = "charred mask", clientId = 52964, sell = 1500 },
	{ itemName = "gold tooth", clientId = 53002, sell = 120 },
	{ itemName = "lizard tail", clientId = 53003, sell = 95 },
	{ itemName = "infernoid ember", clientId = 53004, sell = 160 },
}

npcHandler:setMessage(MESSAGE_GREET, "Welcome to my shop, |PLAYERNAME|! I buy and sell equipment. Just ask me for a {trade}.")
npcHandler:setMessage(MESSAGE_FAREWELL, "Good bye, |PLAYERNAME|. Come back anytime!")
npcHandler:setMessage(MESSAGE_WALKAWAY, "Good bye!")

keywordHandler:addKeyword({ "name" }, StdModule.say, { npcHandler = npcHandler, text = "I am Aurelia, the equipment trader of Targuna." })
keywordHandler:addKeyword({ "job" }, StdModule.say, { npcHandler = npcHandler, text = "I buy and sell equipment. Just ask me for a {trade} to see my offers." })

npcHandler:addModule(FocusModule:new(), npcConfig.name, true, true, true)

npcType:register(npcConfig)
