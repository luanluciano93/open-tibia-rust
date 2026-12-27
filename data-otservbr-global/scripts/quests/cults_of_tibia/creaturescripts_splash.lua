local splash = CreatureEvent("Splash")

function splash.onThink(creature)
	local hp = (creature:getHealth() / creature:getMaxHealth()) * 100
	if hp < 85.0 then
		-- Snapshot primitives (Creature userdata can be GC'd before callback runs)
		local cid = creature:getId()
		addEvent(function(creatureId)
			local monsterPos = Position(33160, 31945, 15)
			local c = Creature(creatureId)
			if not c then
				return
			end
			Game.createMonster("liquor spirit", monsterPos)
			c:say("SPLASH!", TALKTYPE_MONSTER_YELL)
			c:addHealth(c:getMaxHealth() - c:getHealth())
			return true
		end, 100, cid)
	end
end

splash:register()
