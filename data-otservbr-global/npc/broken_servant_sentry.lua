local internalNpcName = "Broken Servant Sentry"
local npcType = Game.createNpcType(internalNpcName)
local npcConfig = {}

npcConfig.name = internalNpcName
npcConfig.description = internalNpcName

npcConfig.health = 100
npcConfig.maxHealth = npcConfig.health
npcConfig.walkInterval = 2000
npcConfig.walkRadius = 2

npcConfig.outfit = {
	lookType = 395,
	lookHead = 58,
	lookBody = 43,
	lookLegs = 38,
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

local function creatureSayCallback(npc, creature, type, message)
	local player = Player(creature)
	if not player then
		return false
	end
	local playerId = player:getId()

	if MsgContains(message, "slime") or MsgContains(message, "mould") or MsgContains(message, "fungus") or MsgContains(message, "sample") then
		if player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Outfit) < 1 then
			npcHandler:say("If. You. Bring. Slime. Fungus. Samples. Fro-Fro-Fro-Frrrr*chhhhchrk*From. Other. Tower. You. Must. Be. The. Master. Are. You. There. Master?", npc, creature)
			npcHandler:setTopic(playerId, 1)
		elseif player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Outfit) == 1 then
			npcHandler:say("If. You. Bring. Slime. Fungus. Samples. Fro-Fro-Fro-Frrrr*chhhhchrk*From. Other. Tower. You. Must. Be. The. Master. Are. You. There. Master?", npc, creature)
			npcHandler:setTopic(playerId, 3)
		end
	elseif MsgContains(message, "cap") or MsgContains(message, "mage") then
		if (player:getItemCount(12599) >= 1 and player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Outfit) == 2) and player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Addon1) < 1 then
			npcHandler:say({
				"Yo-Yo-Your*chhhrk*. Cap. Is. Slimed. I. Can. Clean. It. *chhhhrrrkchrk* ...",
				"Here. You. Are. chhhrrrrkchrk",
			}, npc, creature)
			player:removeItem(12599, 1)
			player:setStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Addon1, 1)
			player:addOutfitAddon(432, 1)
			player:addOutfitAddon(433, 1)
			npcHandler:setTopic(playerId, 0)
		elseif player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Addon1) == 1 then
			npcHandler:say("You already have this outfit!", npc, creature)
			npcHandler:setTopic(playerId, 0)
		end
	elseif MsgContains(message, "staff") or MsgContains(message, "spike") then
		if (player:getItemCount(12803) >= 1 and player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Outfit) == 2) and player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Addon2) < 1 then
			npcHandler:say({
				"Yo-Yo-Your*chhhrk*. Cap. Is. Slimed. I. Can. Clean. It. *chhhhrrrkchrk* ...",
				"Here. You. Are. *chhhrrrrkchrk*",
			}, npc, creature)
			player:removeItem(12803, 1)
			player:setStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Addon2, 1)
			player:addOutfitAddon(432, 2)
			player:addOutfitAddon(433, 2)
			npcHandler:setTopic(playerId, 0)
		elseif player:getStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Addon2) == 1 then
			npcHandler:say("You already have this outfit!", npc, creature)
			npcHandler:setTopic(playerId, 0)
		end
	elseif MsgContains(message, "yes") then
		if npcHandler:getTopic(playerId) == 1 then
			npcHandler:say("I. Greet. You. Ma-Ma-Ma-ster! Did. You. Bring. Mo-Mo-Mo-M*chhhhrrrk*ore. Samples. For. Me. To-To-To. Analyse-lyse-lyse?", npc, creature)
			npcHandler:setTopic(playerId, 2)
		elseif npcHandler:getTopic(playerId) == 2 then
			npcHandler:say("Thank. I. Will. Start. Analysing. No-No-No-No*chhrrrk*Now.", npc, creature)
			player:setStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Outfit, 1)
			player:setStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Questline, 1) --this for default start of Outfit and Addon Quests
			npcHandler:setTopic(playerId, 0)
		elseif npcHandler:getTopic(playerId) == 3 then
			npcHandler:say("I. Greet. You. Ma-Ma-Ma-ster! Did. You. Bring. Mo-Mo-Mo-M*chhhhrrrk*ore. Samples. For. Me. To-To-To. Analyse-lyse-lyse?", npc, creature)
			npcHandler:setTopic(playerId, 4)
		elseif (npcHandler:getTopic(playerId) == 4) and player:getItemCount(12601) >= 20 then
			npcHandler:say({
				"Please. Wait. I. Can. Not. Han-Han-Han*chhhhhrrrchrk*Handle. *chhhhrchrk* This. Is. Enough. Material. *chrrrchhrk* ...",
				"I. Have-ve-ve-veee*chrrrck*. Also. Cleaned. Your. Clothes. Master. It. Is. No-No-No*chhrrrrk*Now. Free. Of. Sample. Stains.",
			}, npc, creature)
			player:removeItem(12601, 20)
			player:setStorageValue(Storage.Quest.U9_1.ElementalistOutfits.Outfit, 2)
			player:addOutfit(432)
			player:addOutfit(433)
			npcHandler:setTopic(playerId, 0)
		else
			npcHandler:say("You do not have all the required items.", npc, creature)
			npcHandler:setTopic(playerId, 0)
		end
	end
	return true
end

npcHandler:setMessage(MESSAGE_GREET, "The Master is-is-is-is de-ad. Plea*chrrrrchk*se. Be. In. Mourning.")

npcHandler:setCallback(CALLBACK_MESSAGE_DEFAULT, creatureSayCallback)

npcHandler:addModule(FocusModule:new(), npcConfig.name, true, true, true)

-- npcType registering the npcConfig table
npcType:register(npcConfig)
