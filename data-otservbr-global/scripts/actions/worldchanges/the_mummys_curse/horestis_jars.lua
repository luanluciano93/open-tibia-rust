local bossName = "Horestis"
local bossPosition = { x = 32943, y = 32791, z = 12 }
local Poswall1 = { x = 32941, y = 32754, z = 12 }
local Poswall2 = { x = 32942, y = 32754, z = 12 }
local Poswall3 = { x = 32943, y = 32754, z = 12 }
local Poswall4 = { x = 32944, y = 32754, z = 12 }
local failMessages = { "Waaaaaah", "You are too afraid to destroy this object" }

function createWall() --creates walls
	Game.createItem(1603, 1, Poswall1)
	Game.createItem(1603, 1, Poswall2)
	Game.createItem(1603, 1, Poswall3)
	Game.createItem(1603, 1, Poswall4)
end

local horestisJars = Action()

function horestisJars.onUse(player, item, fromPosition, itemEx, toPosition)
	if not player then
		return false
	end
	local exaustedSeconds = 1
	local chances = math.random(10)

	if item.actionid == 50006 then
		if item.itemid == 12511 then
			if player:getStorageValue(Storage.TheMummysCurse.Time1) <= os.time() then
				if chances == 1 then
					item:transform(12506)
					Game.setStorageValue(GlobalStorage.TheMummysCurse, 1)
				else
					player:say(failMessages[math.random(#failMessages)], TALKTYPE_MONSTER_SAY)
					player:getPosition():sendMagicEffect(CONST_ME_POFF)
					player:setStorageValue(Storage.TheMummysCurse.Time1, os.time() + exaustedSeconds * 1800)
				end
			else
				player:sendCancelMessage("You need wait 30 minutes to use again.")
			end
		end
	elseif item.actionid == 50007 then
		if item.itemid == 12511 then
			if Game.getStorageValue(GlobalStorage.TheMummysCurse) == 1 then
				if player:getStorageValue(Storage.TheMummysCurse.Time2) <= os.time() then
					if chances == 1 then
						item:transform(12506)
						Game.setStorageValue(GlobalStorage.TheMummysCurse, 2)
					else
						player:say(failMessages[math.random(#failMessages)], TALKTYPE_MONSTER_SAY)
						player:getPosition():sendMagicEffect(CONST_ME_POFF)
						player:setStorageValue(Storage.TheMummysCurse.Time2, os.time() + exaustedSeconds * 1800)
					end
				else
					player:sendCancelMessage("You need wait 30 minutes to use again.")
				end
			else
				player:sendCancelMessage("You need to break the first jar.")
			end
		end
	elseif item.actionid == 50008 then
		if item.itemid == 12511 then
			if Game.getStorageValue(GlobalStorage.TheMummysCurse) == 2 then
				if player:getStorageValue(Storage.TheMummysCurse.Time3) <= os.time() then
					if chances == 1 then
						item:transform(12506)
						Game.setStorageValue(GlobalStorage.TheMummysCurse, 3)
					else
						player:say(failMessages[math.random(#failMessages)], TALKTYPE_MONSTER_SAY)
						player:getPosition():sendMagicEffect(CONST_ME_POFF)
						player:setStorageValue(Storage.TheMummysCurse.Time3, os.time() + exaustedSeconds * 1800)
					end
				else
					player:sendCancelMessage("You need wait 30 minutes to use again.")
				end
			else
				player:sendCancelMessage("You need to break the second jar.")
			end
		end
	elseif item.actionid == 50009 then
		if item.itemid == 12511 then
			if Game.getStorageValue(GlobalStorage.TheMummysCurse) == 3 then
				if player:getStorageValue(Storage.TheMummysCurse.Time4) <= os.time() then
					if chances == 1 then
						item:transform(12506)
						Game.setStorageValue(GlobalStorage.TheMummysCurse, 4)
					else
						player:say(failMessages[math.random(#failMessages)], TALKTYPE_MONSTER_SAY)
						player:getPosition():sendMagicEffect(CONST_ME_POFF)
						player:setStorageValue(Storage.TheMummysCurse.Time4, os.time() + exaustedSeconds * 1800)
					end
				else
					player:sendCancelMessage("You need wait 30 minutes to use again.")
				end
			else
				player:sendCancelMessage("You need to break the third jar.")
			end
		end
	elseif item.actionid == 50010 then
		if item.itemid == 12511 then
			if Game.getStorageValue(GlobalStorage.TheMummysCurse) == 4 then
				item:transform(12506)
				-- Remover Barreira e Sumonar Boss
				local tile1 = Tile(Position({ x = 32941, y = 32754, z = 12 }))
				if tile1 then
					local it = tile1:getItemById(3514)
					if it then it:remove(1) end
				end
				local tile2 = Tile(Position({ x = 32942, y = 32754, z = 12 }))
				if tile2 then
					local it = tile2:getItemById(3514)
					if it then it:remove(1) end
				end
				local tile3 = Tile(Position({ x = 32943, y = 32754, z = 12 }))
				if tile3 then
					local it = tile3:getItemById(3514)
					if it then it:remove(1) end
				end
				local tile4 = Tile(Position({ x = 32944, y = 32754, z = 12 }))
				if tile4 then
					local it = tile4:getItemById(3514)
					if it then it:remove(1) end
				end
				player:say("The horestis tomb was broken, the boss of the tomb will be reborn in 45 seconds. The barrier will be built from here 2 minutes.", TALKTYPE_MONSTER_SAY)
				Game.createMonster(bossName, bossPosition)
				addEvent(Game.createMonster, 45 * 1000, "Horestis", { x = 32942, y = 32765, z = 12 })

				addEvent(createWall, 61000 + 6 * 20 * 1800)
				addEvent(Game.createItem, 20 * 60 * 1000, 3514, { x = 32941, y = 32754, z = 12 })
				addEvent(Game.createItem, 20 * 60 * 1000, 3514, { x = 32942, y = 32754, z = 12 })
				addEvent(Game.createItem, 20 * 60 * 1000, 3514, { x = 32943, y = 32754, z = 12 })
				addEvent(Game.createItem, 20 * 60 * 1000, 3514, { x = 32944, y = 32754, z = 12 })
			else
				player:sendCancelMessage("You need to break the fourth jar.")
			end
		end
	end
	return true
end

horestisJars:aid(50006, 50007, 50008, 50009, 50010)
horestisJars:register()
