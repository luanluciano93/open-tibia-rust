local internalNpcName = "Lizzie"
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
	lookHead = 57,
	lookBody = 38,
	lookLegs = 95,
	lookFeet = 76,
	lookAddons = 0,
}

npcConfig.flags = {
	floorchange = false,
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

npcHandler:setMessage(MESSAGE_GREET, "Hey there. I need your help urgently, we have to save Targuna!")
npcHandler:setMessage(MESSAGE_FAREWELL, "Goodbye!")
npcHandler:setMessage(MESSAGE_WALKAWAY, "Goodbye!")

keywordHandler:addKeyword({ "name" }, StdModule.say, { npcHandler = npcHandler, text = "It's Lizzie, with double z." })
keywordHandler:addKeyword({ "job" }, StdModule.say, { npcHandler = npcHandler, text = "Well, short and simple - I research many types of lizards." })
keywordHandler:addKeyword({ "targuna" }, StdModule.say, { npcHandler = npcHandler, text = "What a beautiful place it has become over the years. Especially after we constructed more buildings and opened more stores and offices, in order to make sure that every visitor has their need fulfilled." })
keywordHandler:addKeyword({ "indigo" }, StdModule.say, { npcHandler = npcHandler, text = "She's done quite the traveling to get here, if I remember correctly she started her journey somewhere in Ankrahmun, had to deal with something in Svargrond and ended up here on Targuna. What a journey!" })
keywordHandler:addKeyword({ "captain" }, StdModule.say, { npcHandler = npcHandler, text = "The boat on the south side of this island can bring you to Thais and back to Targuna. You should talk to the Captain whenever you're ready for the Tibian Mainland." })
keywordHandler:addKeyword({ "travel" }, StdModule.say, { npcHandler = npcHandler, text = "We have a few main travel options here, you can travel with Captain Indigo to Thais or use the turtle to travel to Aragonia. Though I keep forgetting the turtle's name..." })
keywordHandler:addKeyword({ "turtle" }, StdModule.say, { npcHandler = npcHandler, text = "What turtle? I do research on lizards." })
keywordHandler:addKeyword({ "aragonia" }, StdModule.say, { npcHandler = npcHandler, text = "That pirate island?! I wouldn't want to mess with them, no thank you!" })
keywordHandler:addKeyword({ "pirate" }, StdModule.say, { npcHandler = npcHandler, text = "Nothing in this world will bring me close to any of these dangerous pirates on Aragonia. But if we're talking about Sterling, well then I have another opinion..." })
keywordHandler:addKeyword({ "sterling" }, StdModule.say, { npcHandler = npcHandler, text = "He's great, I always enjoyed the after hours while fishing on the beach in the south. You can really talk about a lot with him, he's always open for adventures." })
keywordHandler:addKeyword({ "adrian" }, StdModule.say, { npcHandler = npcHandler, text = "At the bank you can deposit your well earned money, withdraw from your already existing fortune and even make transactions for other things in the tibian world." })
keywordHandler:addKeyword({ "bank" }, StdModule.say, { npcHandler = npcHandler, text = "Adrian has been doing all of our finances for quite some time now. The bank can be found right next to us, you can spot it easily with the sign next to it." })
keywordHandler:addKeyword({ "aurelia" }, StdModule.say, { npcHandler = npcHandler, text = "Aurelia is taking care of all supplies that come in on a regular basis from Thais. She sells these in her shop south of the depot." })
keywordHandler:addKeyword({ "shop" }, StdModule.say, { npcHandler = npcHandler, text = "The shop is right here, you can resupply and freshen up before heading into battle, Aurelia will take care of all these needs." })
keywordHandler:addKeyword({ "camilla" }, StdModule.say, { npcHandler = npcHandler, text = "Our mayor Camilla can be found in the upper levels of the depot. Once you're done with my mission you can make a report on my research and your findings." })
keywordHandler:addKeyword({ "mayor" }, StdModule.say, { npcHandler = npcHandler, text = "The mayor was elected unanimously, Camilla does such a great job of representing our island and us as citizens." })
keywordHandler:addKeyword({ "emiliana" }, StdModule.say, { npcHandler = npcHandler, text = "Isn't she the imbuement expert?! I heard she made quite the fortune with that and then settled down here on Targuna. I bet she has a lot to tell." })
keywordHandler:addKeyword({ "leonora" }, StdModule.say, { npcHandler = npcHandler, text = "Leonora runs the post office here in Targuna. Everything related to parcels and letters can be done in the post office." })
keywordHandler:addKeyword({ "post" }, StdModule.say, { npcHandler = npcHandler, text = "If there's ever a need to send a letter or a parcel, Leonora has you covered. Her office is in the northern part of the island." })
keywordHandler:addKeyword({ "morla" }, StdModule.say, { npcHandler = npcHandler, text = "Who? I don't know anybody of that name..." })

npcHandler:addModule(FocusModule:new(), npcConfig.name, true, true, true)

npcType:register(npcConfig)
