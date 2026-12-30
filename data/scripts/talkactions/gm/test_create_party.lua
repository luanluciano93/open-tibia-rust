-- /test_create_party
--
-- Create a party with the calling player as leader. Used by
-- party_guild/04_party_leave so the player is already in a party
-- before the LeaveParty (0xA7) opcode is sent.

local testCreateParty = TalkAction("/test_create_party")

function testCreateParty.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	-- If already in a party, disband it first for a clean slate.
	-- Party:removeMember keeps a single-member party alive,
	-- so calling Party(player) afterwards would hit the "already in a
	-- party" branch and return nil. Disband forces a fresh start.
	local existing = player:getParty()
	if existing then
		if existing.disband then
			existing:disband()
		else
			existing:removeMember(player)
		end
	end

	-- Create a fresh party with the caller as leader.
	-- Note: use numeric message class (4 = CONSOLE_BLUE) directly
	-- because MESSAGE_STATUS_CONSOLE_BLUE is not exposed as a Lua
	-- enum in the Rust binding layer yet, and the
	-- literal works.
	local party = Party(player)
	if party then
		player:sendTextMessage(4, "Party created. You are the leader.")
	else
		player:sendCancelMessage("Failed to create party.")
	end

	return true
end

testCreateParty:separator(" ")
testCreateParty:groupType("gamemaster")
testCreateParty:register()
