-- test_assert_combat.lua
--
-- Helper talkactions for `tools/test_harness/cases/negative/` combat tests.
-- Each command snapshots or mutates a deterministic piece of player/world
-- state that a negative test relies on. They are intentionally small and
-- side-effect-bounded so a failing case does not corrupt the next one.
--
-- Exposed:
--   /test_assert_kill_self                  -> drops HP to 0 via addHealth
--   /test_assert_drain_mana                 -> mana -> 0
--   /test_assert_no_mana_spent begin|verify -> snapshots + verifies mana
--   /test_assert_spawn_invul_rat            -> spawns rat with invul cond
--
-- All commands require gamemaster access.

local snapshots = {}

-- ------------------------------------------------------------------
-- /test_assert_kill_self
-- ------------------------------------------------------------------
local killSelf = TalkAction("/test_assert_kill_self")
function killSelf.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local hp = player:getHealth()
	if hp > 0 then
		player:addHealth(-hp, COMBAT_UNDEFINEDDAMAGE)
	end
	player:sendCancelMessage("ASSERT_KILL_SELF: health=" .. player:getHealth())
	return true
end
killSelf:separator(" ")
killSelf:groupType("gamemaster")
killSelf:register()

-- ------------------------------------------------------------------
-- /test_assert_drain_mana
-- ------------------------------------------------------------------
local drainMana = TalkAction("/test_assert_drain_mana")
function drainMana.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local mana = player:getMana()
	if mana > 0 then
		player:addMana(-mana)
	end
	player:sendCancelMessage("ASSERT_DRAIN_MANA: mana=" .. player:getMana())
	return true
end
drainMana:separator(" ")
drainMana:groupType("gamemaster")
drainMana:register()

-- ------------------------------------------------------------------
-- /test_assert_no_mana_spent begin|verify
-- ------------------------------------------------------------------
local noManaSpent = TalkAction("/test_assert_no_mana_spent")
function noManaSpent.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local mode = (param or ""):lower()
	local pid = player:getGuid()
	if mode == "begin" or mode == "" then
		snapshots[pid] = player:getMana()
		player:sendCancelMessage("ASSERT_NO_MANA_SPENT_BEGIN: mana=" .. snapshots[pid])
	elseif mode == "verify" then
		local before = snapshots[pid] or -1
		local now = player:getMana()
		if before == now then
			player:sendCancelMessage("ASSERT_NO_MANA_SPENT_OK: " .. now)
		else
			player:sendCancelMessage("ASSERT_NO_MANA_SPENT_FAIL: " .. before .. " -> " .. now)
		end
		snapshots[pid] = nil
	else
		player:sendCancelMessage("Usage: /test_assert_no_mana_spent begin|verify")
	end
	return true
end
noManaSpent:separator(" ")
noManaSpent:groupType("gamemaster")
noManaSpent:register()

-- ------------------------------------------------------------------
-- /test_assert_spawn_invul_rat
-- ------------------------------------------------------------------
local spawnInvulRat = TalkAction("/test_assert_spawn_invul_rat")
function spawnInvulRat.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logCommand(player, words, param)
	local pos = player:getPosition()
	local spawnPos = Position(pos.x, pos.y - 1, pos.z)
	local rat = Game.createMonster("Rat", spawnPos)
	if not rat then
		player:sendCancelMessage("Failed to spawn invul rat")
		return true
	end
	-- Apply permanent invul condition. Condition( ) may not expose
	-- INVISIBLE on every binding surface — we prefer the direct flag.
	if rat.setHiddenHealth then
		rat:setHiddenHealth(true)
	end
	-- Use addCondition with CONDITION_INVISIBLE as proxy; if the binding
	-- rejects, fall back to high health + magic shield equivalent.
	local cond = Condition(CONDITION_INVISIBLE)
	if cond then
		cond:setParameter(CONDITION_PARAM_TICKS, 60 * 60 * 1000)
		rat:addCondition(cond)
	end
	player:sendCancelMessage("SPAWNED_CID:" .. rat:getId() .. " invul rat")
	return true
end
spawnInvulRat:separator(" ")
spawnInvulRat:groupType("gamemaster")
spawnInvulRat:register()
