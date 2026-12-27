local timers = {}

local function summonHungry(creature)
	local monster = Monster(creature)
	local organic = false
	if monster and monster:getName():lower() == "the baron from below" then
		local oldBossHealth = monster:getHealth()
		monster:setType("The Hungry Baron From Below")
		monster:addHealth(-(monster:getHealth() - oldBossHealth))
		monster:teleportTo(Position(33648, 32300, 15))
		local organicMatter = Game.createMonster("organic matter", Position(33647, 32300, 15), true, true)
		if not organicMatter then
			return false
		end
		if monster and monster:getName():lower() == "the hungry baron from below" then
			monster:addHealth(-(monster:getHealth() - oldBossHealth))
			monster:say("Gulp!", TALKTYPE_MONSTER_SAY)
			-- Snapshot primitives (Monster userdata can be GC'd before callback runs)
			local monsterId = monster:getId()
			local organicId = organicMatter and organicMatter:getId() or 0
			addEvent(function()
				local m = Monster(monsterId)
				if m then
					m:say("Gulp!", TALKTYPE_MONSTER_SAY)
				end
			end, 2 * 1000)
			addEvent(function()
				local m = Monster(monsterId)
				if not m then
					return
				end
				local organicCreature = Monster(organicId)
				local spectators = Game.getSpectators(Position(33648, 32303, 15), false, false, 20, 20, 20, 20)
				for _, checagem in pairs(spectators) do
					if checagem then
						if checagem:getName():lower() == "organic matter" then
							organic = true
						end
					end
				end
				if organic == true and organicCreature then
					local organicPosition = organicCreature:getPosition()
					organicCreature:remove()
					local hungryBossHealth = m:getHealth()
					m:setType("The Baron From Below")
					m:addHealth(-(m:getHealth() - hungryBossHealth))
					m:addHealth(math.random(10000, 30000))
					for i = 1, 4 do
						Game.createMonster("Aggressive Matter", organicPosition, true, false)
					end
				else
					local hungryBossHealth = m:getHealth()
					m:setType("The Baron From Below")
					m:addHealth(-(m:getHealth() - hungryBossHealth))
				end
			end, 10 * 1000)
		end
	end
	timers[creature] = false
end

local theBaronFromBelowThink = CreatureEvent("TheBaronFromBelowThink")
function theBaronFromBelowThink.onThink(creature)
	if not timers[creature:getId()] then
		timers[creature:getId()] = addEvent(summonHungry, 30 * 1000, creature:getId())
	end
	return true
end

theBaronFromBelowThink:register()

local organicMatterKill = CreatureEvent("OrganicMatterDeath")
function organicMatterKill.onDeath(creature)
	for i = 1, 4 do
		Game.createMonster("aggressive matter", creature:getPosition(), true, false)
	end
end

organicMatterKill:register()
