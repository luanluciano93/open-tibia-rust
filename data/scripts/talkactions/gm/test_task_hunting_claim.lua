-- /test_task_hunting_claim <slot>
--
-- Placeholder claim helper for the harness fallback case. The real
-- task-hunting claim opcode is not wired through the harness, so we
-- deliberately lock in a deterministic error-style FYI branch.

local testTaskHuntingClaim = TalkAction("/test_task_hunting_claim")

function testTaskHuntingClaim.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local slot = tonumber((param or ""):match("^%s*(%d+)%s*$"))
	if slot == nil then
		player:sendCancelMessage("Usage: /test_task_hunting_claim <slot>")
		return true
	end

	player:popupFYI(string.format(
		"Task hunting reward is not claimable for slot %d in the harness placeholder.",
		slot
	))
	return true
end

testTaskHuntingClaim:separator(" ")
testTaskHuntingClaim:groupType("gamemaster")
testTaskHuntingClaim:register()
