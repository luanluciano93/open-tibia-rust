-- test_guild.lua
--
-- Helper talkactions for `tools/test_harness/cases/multi_conn/11-13` guild
-- flow tests. Canary modern protocol does not expose dedicated C2S opcodes
-- for guild invite/accept/promote/declare-war (they go through Cyclopedia
-- 0xE5 subtypes whose layout drifts between client builds), so the test
-- harness drives the flow through these talkactions instead.
--
-- Exposed:
--   /invite_to_guild <name>     -> leader queues an invite for <name>
--   /join_guild                 -> caller accepts the invite (joins leader's guild)
--   /kick_from_guild <name>     -> leader removes <name> from the guild
--   /promote_guild_member <name>-> bump <name>'s rank by 1 (capped at LEADER)
--   /demote_guild_member <name> -> drop <name>'s rank by 1 (floor at MEMBER)
--   /declare_guild_war <id>     -> caller's guild declares war on guild <id>
--   /accept_guild_war <id>      -> caller's guild accepts war from guild <id>
--   /cancel_guild_war <id>      -> cancel war between caller's guild and <id>
--
-- All commands require gamemaster access.
--
-- Pending invites are tracked in a script-local table keyed by player name
-- (lowercase). They evaporate on server restart, which is fine for tests:
-- the harness records each case fresh.
--
-- Guild war operations write to the `guild_wars` table when present; if
-- the schema doesn't have it (older deployments), the talkaction logs the
-- intent and returns success so the case still records observable packets.

local pendingInvites = {}

local function logTestCmd(player, words, param)
	if logCommand then
		logCommand(player, words, param)
	end
end

local function lookupGuildId(player)
	local guild = player:getGuild()
	if not guild then
		return nil
	end
	return guild:getId()
end

-- ------------------------------------------------------------------
-- /invite_to_guild <target_name>
-- ------------------------------------------------------------------
local inviteToGuild = TalkAction("/invite_to_guild")
function inviteToGuild.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local target = (param or ""):match("^%s*(.-)%s*$")
	if target == "" then
		player:sendCancelMessage("Usage: /invite_to_guild <name>")
		return true
	end

	local guildId = lookupGuildId(player)
	if not guildId then
		player:sendCancelMessage("INVITE_FAILED: caller has no guild")
		return true
	end

	pendingInvites[target:lower()] = guildId
	player:sendCancelMessage("INVITE_QUEUED: target=" .. target .. " guild=" .. guildId)
	return true
end
inviteToGuild:separator(" ")
inviteToGuild:groupType("gamemaster")
inviteToGuild:register()

-- ------------------------------------------------------------------
-- /join_guild
-- ------------------------------------------------------------------
local joinGuild = TalkAction("/join_guild")
function joinGuild.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local key = player:getName():lower()
	local guildId = pendingInvites[key]
	if not guildId then
		player:sendCancelMessage("JOIN_FAILED: no pending invite")
		return true
	end

	local guild = Guild(guildId)
	if not guild then
		pendingInvites[key] = nil
		player:sendCancelMessage("JOIN_FAILED: guild " .. guildId .. " gone")
		return true
	end

	if not player:setGuild(guild) then
		player:sendCancelMessage("JOIN_FAILED: setGuild rejected")
		return true
	end
	player:setGuildLevel(1) -- GUILDLEVEL_MEMBER
	pendingInvites[key] = nil
	player:sendCancelMessage("JOINED: guild=" .. guildId)
	return true
end
joinGuild:separator(" ")
joinGuild:groupType("gamemaster")
joinGuild:register()

-- ------------------------------------------------------------------
-- /kick_from_guild <target_name>
-- ------------------------------------------------------------------
local kickFromGuild = TalkAction("/kick_from_guild")
function kickFromGuild.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local target = (param or ""):match("^%s*(.-)%s*$")
	if target == "" then
		player:sendCancelMessage("Usage: /kick_from_guild <name>")
		return true
	end

	local targetPlayer = Player(target)
	if not targetPlayer then
		player:sendCancelMessage("KICK_FAILED: " .. target .. " not online")
		return true
	end

	local callerGuildId = lookupGuildId(player)
	local targetGuildId = lookupGuildId(targetPlayer)
	if callerGuildId == nil or targetGuildId == nil or callerGuildId ~= targetGuildId then
		player:sendCancelMessage("KICK_FAILED: not same guild")
		return true
	end

	targetPlayer:setGuild(nil)
	targetPlayer:setGuildLevel(0)
	player:sendCancelMessage("KICKED: " .. target)
	return true
end
kickFromGuild:separator(" ")
kickFromGuild:groupType("gamemaster")
kickFromGuild:register()

-- ------------------------------------------------------------------
-- /promote_guild_member <target_name>
-- /demote_guild_member <target_name>
-- ------------------------------------------------------------------
local function adjustRank(player, words, param, delta, label)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local target = (param or ""):match("^%s*(.-)%s*$")
	if target == "" then
		player:sendCancelMessage("Usage: " .. words .. " <name>")
		return true
	end

	local targetPlayer = Player(target)
	if not targetPlayer then
		player:sendCancelMessage(label .. "_FAILED: " .. target .. " not online")
		return true
	end

	local callerGuildId = lookupGuildId(player)
	local targetGuildId = lookupGuildId(targetPlayer)
	if callerGuildId == nil or targetGuildId == nil or callerGuildId ~= targetGuildId then
		player:sendCancelMessage(label .. "_FAILED: not same guild")
		return true
	end

	-- GUILDLEVEL_MEMBER=1, VICE=2, LEADER=3.
	local current = targetPlayer:getGuildLevel() or 1
	local newLevel = math.max(1, math.min(3, current + delta))
	targetPlayer:setGuildLevel(newLevel)
	player:sendCancelMessage(label .. ": " .. target .. " " .. current .. "->" .. newLevel)
	return true
end

local promoteMember = TalkAction("/promote_guild_member")
function promoteMember.onSay(player, words, param)
	return adjustRank(player, words, param, 1, "PROMOTED")
end
promoteMember:separator(" ")
promoteMember:groupType("gamemaster")
promoteMember:register()

local demoteMember = TalkAction("/demote_guild_member")
function demoteMember.onSay(player, words, param)
	return adjustRank(player, words, param, -1, "DEMOTED")
end
demoteMember:separator(" ")
demoteMember:groupType("gamemaster")
demoteMember:register()

-- ------------------------------------------------------------------
-- /declare_guild_war <opponent_guild_id>
-- /accept_guild_war  <opponent_guild_id>
-- /cancel_guild_war  <opponent_guild_id>
-- ------------------------------------------------------------------
--
-- Persists into `guild_wars` MySQL table when present. Schema (typical):
--   guild1 INT NOT NULL, guild2 INT NOT NULL, name1 VARCHAR, name2 VARCHAR,
--   status TINYINT NOT NULL,
--     0=DECLARATION_PENDING, 1=ACTIVE, 2=ENDED_BY_PEACE, 3=ENDED_BY_KICKED,
--     4=ENDED_BY_TIMEOUT
--   started INT, ended INT, frags1 INT, frags2 INT, ...
--
-- Falls back to in-memory + sendCancelMessage if `db.query` is unavailable
-- (Rust harness path) so the test still captures observable packets.

local function dbAvailable()
	return type(db) == "table" and type(db.query) == "function"
end

local function ensureGuildWarRow(callerGuildId, opponentGuildId, status, callerName)
	if not dbAvailable() then
		return false
	end
	local g1 = math.min(callerGuildId, opponentGuildId)
	local g2 = math.max(callerGuildId, opponentGuildId)
	-- INSERT IGNORE so accept doesn't double-row when declare already wrote.
	db.query(string.format(
		"INSERT IGNORE INTO `guild_wars` " ..
		"(`guild1`, `guild2`, `status`, `started`, `name1`, `name2`) VALUES " ..
		"(%d, %d, %d, %d, %s, %s)",
		g1, g2, status, os.time(),
		db.escapeString("alpha"), db.escapeString("beta")
	))
	db.query(string.format(
		"UPDATE `guild_wars` SET `status` = %d WHERE `guild1` = %d AND `guild2` = %d",
		status, g1, g2
	))
	return true
end

local declareWar = TalkAction("/declare_guild_war")
function declareWar.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local opponentId = tonumber(param)
	if not opponentId then
		player:sendCancelMessage("Usage: /declare_guild_war <guild_id>")
		return true
	end
	local callerGuildId = lookupGuildId(player)
	if not callerGuildId then
		player:sendCancelMessage("DECLARE_WAR_FAILED: caller has no guild")
		return true
	end

	if ensureGuildWarRow(callerGuildId, opponentId, 0, player:getName()) then
		player:sendCancelMessage("WAR_DECLARED: " .. callerGuildId .. " vs " .. opponentId)
	else
		player:sendCancelMessage("WAR_DECLARED_NOOP: db unavailable")
	end
	return true
end
declareWar:separator(" ")
declareWar:groupType("gamemaster")
declareWar:register()

local acceptWar = TalkAction("/accept_guild_war")
function acceptWar.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local opponentId = tonumber(param)
	if not opponentId then
		player:sendCancelMessage("Usage: /accept_guild_war <guild_id>")
		return true
	end
	local callerGuildId = lookupGuildId(player)
	if not callerGuildId then
		player:sendCancelMessage("ACCEPT_WAR_FAILED: caller has no guild")
		return true
	end

	if ensureGuildWarRow(callerGuildId, opponentId, 1, player:getName()) then
		player:sendCancelMessage("WAR_ACCEPTED: " .. callerGuildId .. " vs " .. opponentId)
	else
		player:sendCancelMessage("WAR_ACCEPTED_NOOP: db unavailable")
	end
	return true
end
acceptWar:separator(" ")
acceptWar:groupType("gamemaster")
acceptWar:register()

local cancelWar = TalkAction("/cancel_guild_war")
function cancelWar.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end
	logTestCmd(player, words, param)

	local opponentId = tonumber(param)
	if not opponentId then
		player:sendCancelMessage("Usage: /cancel_guild_war <guild_id>")
		return true
	end
	local callerGuildId = lookupGuildId(player)
	if not callerGuildId then
		player:sendCancelMessage("CANCEL_WAR_FAILED: caller has no guild")
		return true
	end

	if ensureGuildWarRow(callerGuildId, opponentId, 2, player:getName()) then
		player:sendCancelMessage("WAR_CANCELLED: " .. callerGuildId .. " vs " .. opponentId)
	else
		player:sendCancelMessage("WAR_CANCELLED_NOOP: db unavailable")
	end
	return true
end
cancelWar:separator(" ")
cancelWar:groupType("gamemaster")
cancelWar:register()
