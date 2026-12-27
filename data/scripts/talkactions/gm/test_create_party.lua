-- /test_create_party
--
-- Create a party with the calling player as leader. Used by
-- party_guild/04_party_leave so the player is already in a party
-- before the LeaveParty (0xA7) opcode is sent.
--
-- Cross-server API surface:
--
--   * Canary C++
--     - Party(player) constructor creates a party with the caller as
--       leader. After construction, player:getParty() returns the new
--       party object. LeaveParty then triggers Party::disband() since
--       the leader is the only member.
--
--   * canary-rust
--     - Party(player) — depends on whether the Party class constructor
--       is exposed in refs.rs. If not, falls through to __index stub
--       → returns nil → party not created → LeaveParty sends "you are
--       not in a party" text message. This is a REAL DIVERGENCE that
--       exposes the Rust gap (missing Party Lua class), not a false
--       negative.
--
-- STATUS: Works on Canary; may fail silently on Rust if Party class
-- is not yet bound. The divergence is informative.

local testCreateParty = TalkAction("/test_create_party")

function testCreateParty.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	-- If already in a party, disband it first for a clean slate.
	-- Canary's Party:removeMember keeps a single-member party alive,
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
	-- enum in the Rust binding layer yet, and the Canary datapack
	-- happily accepts the literal.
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
