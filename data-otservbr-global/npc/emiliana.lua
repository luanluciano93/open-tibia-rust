local internalNpcName = "Emiliana"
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
	lookHead = 95,
	lookBody = 114,
	lookLegs = 87,
	lookFeet = 76,
	lookAddons = 0,
}

npcConfig.flags = {
	floorchange = false,
}

npcConfig.voices = {
	interval = 15000,
	chance = 50,
	{ text = "What makes these fire walls disappear?" },
	{ text = "What are these weird plates down there?" },
	{ text = "Take care and drink enough water. That heat can kill." },
}

npcConfig.shop = {
	{ itemName = "bunch of turnips", clientId = 53073, buy = 1000 },
}

local keywordHandler = KeywordHandler:new()
local npcHandler = NpcHandler:new(keywordHandler)

npcType.onBuyItem = function(npc, player, itemId, subType, amount, ignore, inBackpacks, totalCost)
	npc:sellItem(player, itemId, amount, subType, 0, ignore, inBackpacks)
end

npcType.onSellItem = function(npc, player, itemId, subtype, amount, ignore, name, totalCost)
	player:sendTextMessage(MESSAGE_TRADE, string.format("Sold %ix %s for %i gold.", amount, name, totalCost))
end

npcType.onCheckItem = function(npc, player, clientId, subType) end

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

npcHandler:setMessage(MESSAGE_GREET, "Well well well, if that isn't the glorious |PLAYERNAME|!")
npcHandler:setMessage(MESSAGE_FAREWELL, "Take care out there, |PLAYERNAME|!")
npcHandler:setMessage(MESSAGE_WALKAWAY, "Take care!")

keywordHandler:addKeyword({ "name" }, StdModule.say, { npcHandler = npcHandler, text = "Nice to meet you, the name's Emiliana." })
keywordHandler:addKeyword({ "job" }, StdModule.say, { npcHandler = npcHandler, text = "I used to teach imbuing all around the tibian world, maybe someday you will meet up with Alibinius at Thais. Imbuement is such a powerful thing if done correctly." })
keywordHandler:addKeyword({ "imbuement" }, StdModule.say, { npcHandler = npcHandler, text = "Having the option to imbue astral power into your gear making it stronger, more potent and fitting for your style really can make a night and day difference. You should try it out for yourself someday as well." })
keywordHandler:addKeyword({ "targuna" }, StdModule.say, { npcHandler = npcHandler, text = "Such a pleasant little island, it's the perfect place to enjoy my peace and finally go after my hobbies again after travelling around Tibia for quite some time." })
keywordHandler:addKeyword({ "travel" }, StdModule.say, { npcHandler = npcHandler, text = "I'd say you got two options. You could travel with Matilda to Aragonia and see what the pirates are up to, or you could travel to Thais with Captain Indigo and get to see the beauty of the Tibian mainland." })
keywordHandler:addKeyword({ "matilda" }, StdModule.say, { npcHandler = npcHandler, text = "Isn't that his turtle? She once got me to Aragonia and back for free. It definitely wasn't the smoothest ride, but I won't complain for that price..." })
keywordHandler:addKeyword({ "indigo" }, StdModule.say, { npcHandler = npcHandler, text = "She owns the boat on the east of Targuna, which can take you straight to Thais, whenever you so desire. I heard if you hand her a ticket you get your ride free of charge. I tell you, that's a deal!" })
keywordHandler:addKeyword({ "aurelia" }, StdModule.say, { npcHandler = npcHandler, text = "Aurelia has a little shop just south of me, so whenever you might need new supplies or want to sell some stuff, I'd suggest paying her a visit." })
keywordHandler:addKeyword({ "shop" }, StdModule.say, { npcHandler = npcHandler, text = "Selling and buying supplies is all taken care of by our dearest Aurelia. You can find her at the south east side of Targuna, basically right south of my house." })
keywordHandler:addKeyword({ "aragonia" }, StdModule.say, { npcHandler = npcHandler, text = "That pirate island, yeah. Not going to be there anytime soon and I'd advise you to do the same, if you still want to leave alive. Those pirates are more dangerous than they might seem." })
keywordHandler:addKeyword({ "pirate" }, StdModule.say, { npcHandler = npcHandler, text = "Who? Sterling?! Well I'd say that's not a real pirate, though if you're talking about these pesky pirates on Aragonia, then these are definitely pirates to be scared of." })
keywordHandler:addKeyword({ "sterling" }, StdModule.say, { npcHandler = npcHandler, text = "He's not a real pirate honestly, I think part-time seems more fitting here, nevertheless he's a nice pirate to have around. If you ever feel the need to travel to Aragonia, you should talk to him about it." })
keywordHandler:addKeyword({ "camilla" }, StdModule.say, { npcHandler = npcHandler, text = "Our precious mayor Camilla takes care of every official request and everything representative in and around Targuna. She's rather new here, though we couldn't be better off with anyone else." })
keywordHandler:addKeyword({ "mayor" }, StdModule.say, { npcHandler = npcHandler, text = "The mayor of Targuna has historically been residing in the upper floors and room of the depot in the middle of the Island, so if there's ever a need to visit Camilla at her office, you'll know exactly where to look." })
keywordHandler:addKeyword({ "adrian" }, StdModule.say, { npcHandler = npcHandler, text = "Having Adrian as our financial advisor and helper here is surely nothing short of a blessing, so whenever you find yourself having little fortune in your pockets, pay him a visit and make sure you deposit it." })
keywordHandler:addKeyword({ "leonora" }, StdModule.say, { npcHandler = npcHandler, text = "Everybody has to use the post office and so do we here on Targuna. Leonora takes care of all the work, by making it able to send and receive parcels, letters and many other things." })
keywordHandler:addKeyword({ "post" }, StdModule.say, { npcHandler = npcHandler, text = "Leonora is responsible for all our parcel and letter service here on Targuna, you can find her at her office just north of us." })
keywordHandler:addKeyword({ "lizzie" }, StdModule.say, { npcHandler = npcHandler, text = "She told me about her research on ancient lizard groups... May sound interesting at first, but I wouldn't want to hear that again, I'll tell you that!" })
keywordHandler:addKeyword({ "lizard" }, StdModule.say, { npcHandler = npcHandler, text = "We once had a lizard problem at the north of the island, but I think it has been there for quite some time now. Maybe you could ask Lizzie about it, she's been researching them for some time now." })

npcHandler:addModule(FocusModule:new(), npcConfig.name, true, true, true)

npcType:register(npcConfig)
