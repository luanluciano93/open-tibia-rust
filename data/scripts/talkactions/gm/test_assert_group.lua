-- test_assert_group.lua
--
-- Helper talkaction for `tools/test_harness/cases/negative/` chat tests
-- that need to temporarily strip GM access. Without this, GM-group
-- players bypass yell cooldowns and channel-access checks, producing
-- "MATCH coincidente" on negative tests.
--
-- Usage:
--   /test_assert_demote_tmp         -> demote to normal player group (1)
--   /test_assert_demote_tmp restore -> restore previous group
--
-- Only the caller's in-memory group is touched; DB is not updated.

local snapshots = {}

local demoteTmp = TalkAction("/test_assert_demote_tmp")
function demoteTmp.onSay(player, words, param)
	-- Intentionally skip the getAccess() guard for the RESTORE branch
	-- because by then the player has been demoted. We re-check for the
	-- demote branch.
	logCommand(player, words, param)
	local mode = (param or ""):lower()
	local pid = player:getGuid()

	if mode == "" or mode == "demote" then
		if not player:getGroup():getAccess() then
			-- Already non-GM; no-op
			player:sendCancelMessage("ASSERT_DEMOTE_NOOP")
			return true
		end
		snapshots[pid] = player:getGroup():getId()
		-- Group id 1 = normal player in stock Canary
		if player.setGroup then
			local g = Group(1)
			if g then
				player:setGroup(g)
			end
		end
		player:sendCancelMessage("ASSERT_DEMOTE_OK: was=" .. snapshots[pid])
		return true
	elseif mode == "restore" then
		local prev = snapshots[pid]
		if not prev then
			player:sendCancelMessage("ASSERT_DEMOTE_NOTHING_TO_RESTORE")
			return true
		end
		if player.setGroup then
			local g = Group(prev)
			if g then
				player:setGroup(g)
			end
		end
		snapshots[pid] = nil
		player:sendCancelMessage("ASSERT_DEMOTE_RESTORED: group=" .. prev)
		return true
	end

	player:sendCancelMessage("Usage: /test_assert_demote_tmp [restore]")
	return true
end
demoteTmp:separator(" ")
-- Register without a group guard so the RESTORE branch can run post-demote.
demoteTmp:register()
