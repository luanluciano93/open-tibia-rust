-- /test_task_hunting_pick <slot> <monster>
--
-- Placeholder task-hunting helper for the harness fallback cases.
-- The real client opcode is not wired through the harness today, so
-- this script emits a deterministic FYI payload instead of trying to
-- mutate internal slot state through server-specific Lua bindings.

local testTaskHuntingPick = TalkAction("/test_task_hunting_pick")

function testTaskHuntingPick.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local slotText, monster = (param or ""):match("^%s*(%d+)%s+(.+)%s*$")
	local slot = tonumber(slotText)
	if slot == nil or not monster or monster == "" then
		player:sendCancelMessage("Usage: /test_task_hunting_pick <slot> <monster>")
		return true
	end

	player:popupFYI(string.format(
		"Task hunting pick placeholder.\nSlot: %d\nMonster: %s",
		slot,
		monster
	))
	return true
end

testTaskHuntingPick:separator(" ")
testTaskHuntingPick:groupType("gamemaster")
testTaskHuntingPick:register()
