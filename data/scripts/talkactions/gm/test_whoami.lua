-- /test_whoami
--
-- Reports the calling player's runtime creature_id via a 0xB4
-- (sendCancelMessage) text packet that the test_harness multi-conn
-- bootstrap captures to resolve the 900001/900002/900003 sentinels
-- in YAMLs like cases/multi_conn/01_party_invite_real.yaml.
--
-- Output format: "MY_CID:<decimal>"
--
-- Rationale: each actor connects on its own TCP socket with its own
-- login burst. The creature_id of the player itself is embedded in the
-- 0x64 MAP_DESCRIPTION packet, but parsing that deeply is fragile.
-- A dedicated talkaction keeps the capture self-contained and stable.
--
-- Cross-server API: identical implementation on Canary C++ and
-- canary-rust (both support player:getId() and sendCancelMessage()).

local testWhoami = TalkAction("/test_whoami")

function testWhoami.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local cid = player:getId()
	player:sendCancelMessage("MY_CID:" .. cid)
	return true
end

testWhoami:separator(" ")
testWhoami:groupType("gamemaster")
testWhoami:register()
