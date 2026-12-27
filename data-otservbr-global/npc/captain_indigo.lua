local internalNpcName = "Captain Indigo"
local npcType = Game.createNpcType(internalNpcName)
local npcConfig = {}

npcConfig.name = internalNpcName
npcConfig.description = internalNpcName

npcConfig.health = 100
npcConfig.maxHealth = npcConfig.health
npcConfig.walkInterval = 2000
npcConfig.walkRadius = 2

npcConfig.outfit = {
	lookType = 143,
	lookHead = 114,
	lookBody = 19,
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

-- Travel to Thais
-- Players with Sail Pass get free passage, otherwise 5000 gold
local function creatureSayCallback(npc, creature, type, message)
	local player = Player(creature)
	local playerId = player:getId()

	if not npcHandler:checkInteraction(npc, creature) then
		return false
	end

	if MsgContains(message, "thais") or MsgContains(message, "passage") or MsgContains(message, "travel") then
		npcHandler:say("Do you want to travel to Thais? The passage costs 5000 gold, unless you have a sail pass for free passage.", npc, creature)
		npcHandler:setTopic(playerId, 1)
	elseif npcHandler:getTopic(playerId) == 1 then
		if MsgContains(message, "yes") then
			-- Check for sail pass first (free passage)
			if player:getItemCount(53167) > 0 then
				npcHandler:say("Ah, you have a sail pass! Welcome aboard, free of charge. Hold tight!", npc, creature)
				player:teleportTo(Position(32369, 32241, 7)) -- Thais
				player:getPosition():sendMagicEffect(CONST_ME_TELEPORT)
			elseif player:removeMoneyBank(5000) then
				npcHandler:say("Here we go! Hold tight!", npc, creature)
				player:teleportTo(Position(32369, 32241, 7)) -- Thais
				player:getPosition():sendMagicEffect(CONST_ME_TELEPORT)
			else
				npcHandler:say("You don't have enough gold for the passage.", npc, creature)
			end
			npcHandler:setTopic(playerId, 0)
		else
			npcHandler:say("Maybe another time then.", npc, creature)
			npcHandler:setTopic(playerId, 0)
		end
	end
	return true
end

npcHandler:setMessage(MESSAGE_GREET, "Ahoy, |PLAYERNAME|! Need a {passage} to {Thais}?")
npcHandler:setMessage(MESSAGE_FAREWELL, "Fair winds, |PLAYERNAME|!")
npcHandler:setMessage(MESSAGE_WALKAWAY, "Fair winds!")

keywordHandler:addKeyword({ "name" }, StdModule.say, { npcHandler = npcHandler, text = "I am Captain Indigo." })
keywordHandler:addKeyword({ "job" }, StdModule.say, { npcHandler = npcHandler, text = "I am a ship captain. I offer {passage} to {Thais}." })

npcHandler:setCallback(CALLBACK_MESSAGE_DEFAULT, creatureSayCallback)
npcHandler:addModule(FocusModule:new(), npcConfig.name, true, true, true)

npcType:register(npcConfig)
