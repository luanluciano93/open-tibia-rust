-- /test_bestiary_progress <race_id> <kills>
--
-- Set the caller's bestiary kill counter for a specific monster race.
-- Used to reach the kill threshold that charm-assign paths require
-- (sendBuyCharmRune action=1 checks the race has been "completed").
--
-- Cross-server API surface:
--   * Canary C++  : player:addBestiaryKillCount(raceId, count) →
--                    Player::bestiaryKills map (same backing store
--                    used by IOBestiary::getKillStatus and all
--                    cyclopedia bestiary queries).
--   * canary-rust : player:addBestiaryKillCount(raceId, count) →
--                    refs.rs:2314, writes to PlayerBestiary::entries
--                    directly. Note that Rust's path here does NOT
--                    call PlayerBestiary::add_kill (which would also
--                    award charm points at the third threshold), it
--                    only increments the raw counter — this matches
--                    Canary's addBestiaryKillCount which also skips
--                    side effects.
--
-- STATUS: Works on both servers via the same method. This is the
-- canonical cross-server state pinner for bestiary kill state.
--
-- Argument format: "<race_id> <kills>" — whitespace or comma
-- separated, matching the style of /test_teleport.

local testBestiaryProgress = TalkAction("/test_bestiary_progress")

function testBestiaryProgress.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local parts = {}
	for chunk in string.gmatch(param or "", "[^,%s]+") do
		parts[#parts + 1] = chunk
	end
	if #parts ~= 2 then
		player:sendCancelMessage("Usage: /test_bestiary_progress <race_id> <kills>")
		return true
	end

	local raceId = tonumber(parts[1])
	local kills = tonumber(parts[2])
	if not raceId or raceId < 1 or not kills or kills < 0 then
		player:sendCancelMessage("Usage: /test_bestiary_progress <race_id> <kills>")
		return true
	end

	player:addBestiaryKillCount(raceId, kills)
	return true
end

testBestiaryProgress:separator(" ")
testBestiaryProgress:groupType("gamemaster")
testBestiaryProgress:register()
