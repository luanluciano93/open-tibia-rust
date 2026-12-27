-- /test_set_blessings [count]
--
-- Set blessing count for the calling player. Used by death_pvp
-- test cases that need the player to have blessings (or not)
-- before a death/PvP scenario.
--
-- Argument forms:
--   /test_set_blessings        → set all 8 blessings
--   /test_set_blessings 0      → remove all blessings
--   /test_set_blessings 5      → set blessings 1 through 5
--
-- Blessings in Tibia range from 1 to 8:
--   1: Adventurer's Blessing
--   2: Spiritual Shielding
--   3: Embrace of Tibia
--   4: Fire of the Suns
--   5: Wisdom of Solitude
--   6: Spark of the Phoenix
--   7: Twist of Fate (PvP blessing)
--   8: Heart of the Mountain
--
-- Cross-server API surface:
--
--   * Canary C++
--     - player:addBlessing(blessId, count) → sets the blessing.
--       The bless count is stored internally on the Player object.
--     - player:removeBlessing(blessId, count) → removes a blessing.
--
--   * canary-rust
--     - player:addBlessing(blessId, count) → same Lua binding via refs.rs.
--       Stored in the player's blessings array.
--
-- STATUS: Works on both servers. Blessing state is per-player and
-- deterministic.

local testSetBlessings = TalkAction("/test_set_blessings")

function testSetBlessings.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local count = tonumber(param)
	if count == nil then
		count = 8  -- default: all blessings
	end

	if count < 0 then count = 0 end
	if count > 8 then count = 8 end

	-- First remove all existing blessings
	for i = 1, 8 do
		if player:hasBlessing(i) then
			player:removeBlessing(i, 1)
		end
	end

	-- Then add the requested number
	for i = 1, count do
		player:addBlessing(i, 1)
	end

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
		"Blessings set to " .. count .. "/8.")

	return true
end

testSetBlessings:separator(" ")
testSetBlessings:groupType("gamemaster")
testSetBlessings:register()
