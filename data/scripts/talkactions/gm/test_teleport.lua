-- /test_teleport <x>,<y>,<z>
--
-- Deterministic teleport for the `tools/test_harness` integration test suite.
-- Moves the caller to an absolute position so golden recordings start from a
-- known state and are replayable against either Canary C++ or canary-rust.
--
-- Usage from test_harness YAML:
--     - type: say
--       text: "/test_teleport 32369,32240,7"
--
-- The seed chars (th_walker, th_door_user, th_item_tester, th_chatter,
-- th_combat) are all gamemaster-tier, so the :groupType("gamemaster") guard
-- lets them run the command while keeping it out of reach of regular players.

local testTeleport = TalkAction("/test_teleport")

function testTeleport.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	-- Accept "x,y,z" with optional whitespace around the commas. Split on
	-- commas and whitespace instead of a single-shot regex so a stray byte
	-- or wrapping doesn't silently kill the parse.
	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end
	if #parts ~= 3 then
		player:sendCancelMessage("Usage: /test_teleport x,y,z")
		return true
	end
	local x = tonumber(parts[1])
	local y = tonumber(parts[2])
	local z = tonumber(parts[3])
	if not (x and y and z) then
		player:sendCancelMessage("Usage: /test_teleport x,y,z")
		return true
	end

	local dest = Position(x, y, z)
	local origin = player:getPosition()

	-- Idempotent: if we're already at the destination, treat it as a
	-- success. Canary's Game::internalTeleport returns
	-- RETURNVALUE_CONTACTADMINISTRATOR when newPos == currentPos, which
	-- makes teleportTo() return false. The harness uses /test_teleport as
	-- a bootstrap "pin the player to this tile" command, so landing on
	-- the same tile must not be reported as a failure.
	if origin.x == dest.x and origin.y == dest.y and origin.z == dest.z then
		return true
	end

	if player:teleportTo(dest) then
		origin:sendMagicEffect(CONST_ME_POFF)
		dest:sendMagicEffect(CONST_ME_TELEPORT)
	else
		player:sendCancelMessage("Teleport failed (target tile blocked?).")
	end

	return true
end

testTeleport:separator(" ")
testTeleport:groupType("gamemaster")
testTeleport:register()
