-- ═══════════════════════════════════════════════════════════════════════
-- test_lua_inheritance.lua — INHERITANCE tests
--
-- Testa que Player/Monster/Npc herdam corretamente de Creature.
-- Muitos scripts Canary fazem `creature:isPlayer()` sem saber se o
-- target e Player, Monster ou Npc. Se o __index/inheritance estiver
-- quebrado, ZERO callbacks funcionam corretamente.
--
-- Usage:
--   /test_lua_inheritance
--
-- Output:
--   lua_inheritance_results.txt
-- ═══════════════════════════════════════════════════════════════════════

local talkAction = TalkAction("/test_lua_inheritance")

local results = {}

local function reportLine(status, detail)
    table.insert(results, { status = status, detail = detail or "" })
end

local function check(name, cond, detailOnFail)
    if cond then
        reportLine("PASS", name)
    else
        reportLine("FAIL", name .. (detailOnFail and (": " .. detailOnFail) or ""))
    end
end

local function checkCallable(name, method, self)
    if type(self[method]) == "function" or getmetatable(self) then
        local ok, result = pcall(function() return self[method](self) end)
        if ok then
            reportLine("PASS", name .. "=" .. tostring(result))
            return result
        else
            reportLine("FAIL", name .. " raised: " .. tostring(result))
        end
    else
        reportLine("FAIL", name .. " not callable")
    end
end

-- ═══════════════════════════════════════════════════════════════════════
-- TESTS
-- ═══════════════════════════════════════════════════════════════════════

function talkAction.onSay(player, words, param)
    if not player:getGroup():getAccess() then
        return false
    end

    results = {}

    -- ═══════════════════════════════════════════════════════════════════
    -- Player inherits from Creature
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- Player inherits Creature ---")

    -- Creature-level methods should work on Player
    local id = checkCallable("player:getId()", "getId", player)
    check("player:getId() is positive number",
        type(id) == "number" and id > 0,
        "id=" .. tostring(id))

    local name = checkCallable("player:getName()", "getName", player)
    check("player:getName() is non-empty string",
        type(name) == "string" and #name > 0,
        "name=" .. tostring(name))

    local hp = checkCallable("player:getHealth()", "getHealth", player)
    check("player:getHealth() is number",
        type(hp) == "number",
        "hp=" .. tostring(hp))

    local maxHp = checkCallable("player:getMaxHealth()", "getMaxHealth", player)
    check("player:getMaxHealth() > 0",
        type(maxHp) == "number" and maxHp > 0,
        "maxHp=" .. tostring(maxHp))

    local mp = checkCallable("player:getMana()", "getMana", player)
    check("player:getMana() is number",
        type(mp) == "number",
        "mp=" .. tostring(mp))

    local pos = checkCallable("player:getPosition()", "getPosition", player)
    check("player:getPosition() has x,y,z",
        type(pos) == "table" and pos.x and pos.y and pos.z ~= nil,
        "pos=" .. tostring(pos))

    local dir = checkCallable("player:getDirection()", "getDirection", player)
    check("player:getDirection() is number 0..3",
        type(dir) == "number" and dir >= 0 and dir <= 7,
        "dir=" .. tostring(dir))

    local speed = checkCallable("player:getSpeed()", "getSpeed", player)
    check("player:getSpeed() > 0",
        type(speed) == "number" and speed > 0,
        "speed=" .. tostring(speed))

    local outfit = checkCallable("player:getOutfit()", "getOutfit", player)
    check("player:getOutfit() returns table",
        type(outfit) == "table",
        "outfit=" .. tostring(outfit))

    -- Type discriminators — critical for if/else in scripts
    local isPlayer_ok, isPlayer = pcall(function() return player:isPlayer() end)
    check("player:isPlayer() == true",
        isPlayer_ok and isPlayer == true,
        "isPlayer=" .. tostring(isPlayer))

    local isMonster_ok, isMonster = pcall(function() return player:isMonster() end)
    check("player:isMonster() == false",
        isMonster_ok and isMonster == false,
        "isMonster=" .. tostring(isMonster))

    local isNpc_ok, isNpc = pcall(function() return player:isNpc() end)
    check("player:isNpc() == false",
        isNpc_ok and isNpc == false,
        "isNpc=" .. tostring(isNpc))

    local isCreature_ok, isCreature = pcall(function() return player:isCreature() end)
    check("player:isCreature() == true",
        isCreature_ok and isCreature == true,
        "isCreature=" .. tostring(isCreature))

    local isAlive_ok, isAlive = pcall(function() return player:isAlive() end)
    check("player:isAlive() == true",
        isAlive_ok and isAlive == true,
        "isAlive=" .. tostring(isAlive))

    -- Player-specific methods NOT on Creature
    reportLine("INFO", "--- Player-only methods ---")
    local hasGetLevel, level = pcall(function() return player:getLevel() end)
    check("player:getLevel() is number > 0",
        hasGetLevel and type(level) == "number" and level > 0,
        "level=" .. tostring(level))

    local hasGetExp, exp = pcall(function() return player:getExperience() end)
    check("player:getExperience() >= 0",
        hasGetExp and type(exp) == "number" and exp >= 0,
        "exp=" .. tostring(exp))

    local hasGetVoc, voc = pcall(function() return player:getVocation() end)
    check("player:getVocation() is number",
        hasGetVoc and type(voc) == "number",
        "voc=" .. tostring(voc))

    -- getGroup — returns userdata on many setups
    local hasGetGroup, group = pcall(function() return player:getGroup() end)
    check("player:getGroup() returns value",
        hasGetGroup and group ~= nil,
        "group=" .. tostring(group))

    -- ═══════════════════════════════════════════════════════════════════
    -- Monster inherits from Creature (if a monster is reachable)
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- Monster inherits Creature ---")

    local monster = nil
    local pos = player:getPosition()

    -- Procurar monstro via getSpectators em raio 7
    if Game and Game.getSpectators and pos then
        local ok, spectators = pcall(function()
            return Game.getSpectators(pos, false, false, 7, 7, 7, 7)
        end)
        if ok and type(spectators) == "table" then
            for _, c in ipairs(spectators) do
                local okMon, isMon = pcall(function() return c:isMonster() end)
                if okMon and isMon then
                    monster = c
                    break
                end
            end
        end
    end

    if monster then
        checkCallable("monster:getId()", "getId", monster)
        checkCallable("monster:getName()", "getName", monster)
        checkCallable("monster:getHealth()", "getHealth", monster)
        checkCallable("monster:getMaxHealth()", "getMaxHealth", monster)
        checkCallable("monster:getPosition()", "getPosition", monster)
        checkCallable("monster:getDirection()", "getDirection", monster)

        local ok_isM, isM = pcall(function() return monster:isMonster() end)
        check("monster:isMonster() == true",
            ok_isM and isM == true,
            "isMonster=" .. tostring(isM))

        local ok_isP, isP = pcall(function() return monster:isPlayer() end)
        check("monster:isPlayer() == false",
            ok_isP and isP == false,
            "isPlayer=" .. tostring(isP))

        local ok_isC, isC = pcall(function() return monster:isCreature() end)
        check("monster:isCreature() == true",
            ok_isC and isC == true,
            "isCreature=" .. tostring(isC))

        local ok_isN, isN = pcall(function() return monster:isNpc() end)
        check("monster:isNpc() == false",
            ok_isN and isN == false,
            "isNpc=" .. tostring(isN))
    else
        reportLine(
            "SKIP",
            "No monster in range — spawn one via /test_spawn_rat_near first"
        )
    end

    -- ═══════════════════════════════════════════════════════════════════
    -- Npc inherits from Creature (if an npc is reachable)
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- Npc inherits Creature ---")

    local npc = nil
    if Game and Game.getSpectators and pos then
        local ok, spectators = pcall(function()
            return Game.getSpectators(pos, true, false, 15, 15, 15, 15)
        end)
        if ok and type(spectators) == "table" then
            for _, c in ipairs(spectators) do
                local okNpc, isNpc = pcall(function() return c:isNpc() end)
                if okNpc and isNpc then
                    npc = c
                    break
                end
            end
        end
    end

    if npc then
        checkCallable("npc:getId()", "getId", npc)
        checkCallable("npc:getName()", "getName", npc)
        checkCallable("npc:getPosition()", "getPosition", npc)

        local ok_isN, isN = pcall(function() return npc:isNpc() end)
        check("npc:isNpc() == true",
            ok_isN and isN == true,
            "isNpc=" .. tostring(isN))

        local ok_isP, isP = pcall(function() return npc:isPlayer() end)
        check("npc:isPlayer() == false",
            ok_isP and isP == false,
            "isPlayer=" .. tostring(isP))

        local ok_isM, isM = pcall(function() return npc:isMonster() end)
        check("npc:isMonster() == false",
            ok_isM and isM == false,
            "isMonster=" .. tostring(isM))
    else
        reportLine(
            "SKIP",
            "No NPC in range — stand near a city NPC"
        )
    end

    -- ═══════════════════════════════════════════════════════════════════
    -- Creature fallback (Creature()-constructor returning generic)
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- Creature() lookup by id ---")

    if Creature then
        local playerId = player:getId()
        local ok_lookup, c = pcall(function() return Creature(playerId) end)
        if ok_lookup and c then
            local ok_eq, cid = pcall(function() return c:getId() end)
            check("Creature(player_id):getId() == player id",
                ok_eq and cid == playerId,
                "cid=" .. tostring(cid) .. " expected=" .. tostring(playerId))

            local ok_isP, isP = pcall(function() return c:isPlayer() end)
            check("Creature(player_id):isPlayer() == true",
                ok_isP and isP == true,
                "isPlayer=" .. tostring(isP))
        else
            reportLine(
                "FAIL",
                "Creature(player_id) returned nil or error"
            )
        end
    else
        reportLine("SKIP", "Creature global not defined")
    end

    -- ═══════════════════════════════════════════════════════════════════
    -- Summary
    -- ═══════════════════════════════════════════════════════════════════
    local passed, failed, info, skipped = 0, 0, 0, 0
    for _, r in ipairs(results) do
        if r.status == "PASS" then passed = passed + 1
        elseif r.status == "FAIL" then failed = failed + 1
        elseif r.status == "INFO" then info = info + 1
        elseif r.status == "SKIP" then skipped = skipped + 1
        end
    end

    local summary = string.format(
        "Inheritance tests: %d PASS / %d FAIL / %d SKIP",
        passed, failed, skipped
    )
    player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, summary)

    local f = io.open("lua_inheritance_results.txt", "w")
    if f then
        f:write(string.format(
            "# INHERITANCE TESTS — %d PASS / %d FAIL / %d SKIP\n",
            passed, failed, skipped
        ))
        for _, r in ipairs(results) do
            f:write(string.format("INHERITANCE_TEST:%s:%s\n", r.status, r.detail))
        end
        f:close()
    end

    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
