-- ═══════════════════════════════════════════════════════════════════════
-- test_lua_edge_cases.lua — EDGE CASE tests (nil/negative/huge/empty/overflow)
--
-- Enfase: o servidor NUNCA deve crashar com argumentos inesperados.
-- Todos os testes rodam sob pcall; esperamos que o pior caso seja um
-- Lua error claro (retornando false/nil do pcall), NAO um panic no Rust.
--
-- Usage:
--   /test_lua_edge_cases
--
-- Output:
--   lua_edge_cases_results.txt
-- ═══════════════════════════════════════════════════════════════════════

local talkAction = TalkAction("/test_lua_edge_cases")

local results = {}

local function reportLine(status, detail)
    table.insert(results, { status = status, detail = detail or "" })
end

-- "no crash" significa: chamada nao derruba o servidor.
-- Lua error (pcall retornando false) e ACEITAVEL — chamada retornar false/nil tambem.
local function expectNoCrash(name, fn)
    local ok, err = pcall(fn)
    if ok then
        reportLine("PASS", name .. ": no_crash (returned)")
    else
        -- Lua error e aceitavel — servidor rejeitou input
        local msg = tostring(err)
        if #msg > 60 then msg = msg:sub(1, 57) .. "..." end
        reportLine("PASS", name .. ": no_crash (rejected: " .. msg .. ")")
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

    -- Snapshot para restaurar
    local snap = {
        cap        = player:getCapacity(),
        bank       = player:getBankBalance(),
        health     = player:getHealth(),
        maxHealth  = player:getMaxHealth(),
        mana       = player:getMana(),
        maxMana    = player:getMaxMana(),
        stamina    = player:getStamina(),
    }

    -- ═══════════════════════════════════════════════════════════════════
    -- NIL arguments
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- nil arguments ---")

    expectNoCrash("addItem_nil", function() return player:addItem(nil) end)
    expectNoCrash("addItem_nil_count", function() return player:addItem(2160, nil) end)
    expectNoCrash("setStorageValue_nil_key", function() return player:setStorageValue(nil, 1) end)
    expectNoCrash("setStorageValue_nil_val", function() return player:setStorageValue(99000, nil) end)
    expectNoCrash("addBlessing_nil", function() return player:addBlessing(nil, 1) end)
    expectNoCrash("teleportTo_nil", function() return player:teleportTo(nil) end)
    expectNoCrash("teleportTo_empty_table", function() return player:teleportTo({}) end)
    expectNoCrash("sendTextMessage_nil_args", function() return player:sendTextMessage(nil, nil) end)
    expectNoCrash("addExperience_nil", function() return player:addExperience(nil, false) end)

    -- ═══════════════════════════════════════════════════════════════════
    -- NEGATIVE values (unsigned-typed args)
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- negative values ---")

    expectNoCrash("setCapacity_negative", function() return player:setCapacity(-1) end)
    expectNoCrash("setBankBalance_negative", function() return player:setBankBalance(-1000) end)
    expectNoCrash("addExperience_negative", function() return player:addExperience(-1000000, false) end)
    expectNoCrash("removeExperience_negative", function() return player:removeExperience(-1000, false) end)
    expectNoCrash("setStamina_negative", function() return player:setStamina(-1) end)
    expectNoCrash("addItem_negative_count", function() return player:addItem(2160, -5) end)
    expectNoCrash("setMana_negative", function() return player:setMana(-100) end)
    expectNoCrash("setHealth_negative", function() return player:setHealth(-50) end)
    expectNoCrash("addMana_huge_negative", function() return player:addMana(-2147483647) end)
    expectNoCrash("setStorageValue_huge_negative_key", function()
        return player:setStorageValue(-2147483648, 1)
    end)

    -- Restaurar apos testes de negative
    player:setCapacity(snap.cap)
    player:setBankBalance(snap.bank)
    player:setStamina(snap.stamina)
    player:setHealth(math.min(snap.health, snap.maxHealth))
    player:setMana(math.min(snap.mana, snap.maxMana))

    -- ═══════════════════════════════════════════════════════════════════
    -- HUGE / overflow numbers
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- huge/overflow numbers ---")

    expectNoCrash("setCapacity_u32_max", function() return player:setCapacity(4294967295) end)
    expectNoCrash("setCapacity_above_u32_max", function() return player:setCapacity(2^34) end)
    expectNoCrash("setBankBalance_u64_max", function()
        return player:setBankBalance(9223372036854775807)
    end)
    expectNoCrash("addExperience_huge", function()
        return player:addExperience(9000000000, false)
    end)
    expectNoCrash("setStorageValue_i32_max_key", function()
        return player:setStorageValue(2147483647, 2147483647)
    end)
    expectNoCrash("addItem_huge_count", function()
        return player:addItem(2160, 999999999)
    end)
    expectNoCrash("setStamina_huge", function() return player:setStamina(65535) end)
    expectNoCrash("setStamina_u16_overflow", function() return player:setStamina(70000) end)

    -- Restaurar
    player:setCapacity(snap.cap)
    player:setBankBalance(snap.bank)
    player:setStamina(snap.stamina)

    -- ═══════════════════════════════════════════════════════════════════
    -- ZERO boundary
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- zero boundary ---")

    expectNoCrash("setCapacity_zero", function() return player:setCapacity(0) end)
    expectNoCrash("setBankBalance_zero", function() return player:setBankBalance(0) end)
    expectNoCrash("setStamina_zero", function() return player:setStamina(0) end)
    expectNoCrash("setMana_zero", function() return player:setMana(0) end)
    expectNoCrash("setHealth_zero", function() return player:setHealth(0) end)
    expectNoCrash("addItem_zero_count", function() return player:addItem(2160, 0) end)
    expectNoCrash("addExperience_zero", function() return player:addExperience(0, false) end)

    -- Restaurar
    player:setCapacity(snap.cap)
    player:setBankBalance(snap.bank)
    player:setStamina(snap.stamina)
    player:setHealth(math.min(snap.health, snap.maxHealth))
    player:setMana(math.min(snap.mana, snap.maxMana))

    -- ═══════════════════════════════════════════════════════════════════
    -- EMPTY strings / VERY LONG strings
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- empty / long strings ---")

    expectNoCrash("sendTextMessage_empty", function()
        return player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, "")
    end)
    expectNoCrash("sendTextMessage_1k", function()
        return player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, string.rep("x", 1000))
    end)
    expectNoCrash("sendTextMessage_10k", function()
        return player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, string.rep("x", 10000))
    end)
    expectNoCrash("sendCancelMessage_empty", function()
        return player:sendCancelMessage("")
    end)
    expectNoCrash("sendCancelMessage_long", function()
        return player:sendCancelMessage(string.rep("x", 5000))
    end)
    expectNoCrash("setGuildNick_empty", function()
        return player:setGuildNick("")
    end)
    expectNoCrash("setGuildNick_long", function()
        return player:setGuildNick(string.rep("N", 500))
    end)
    expectNoCrash("popupFYI_empty", function()
        return player:popupFYI("")
    end)
    expectNoCrash("popupFYI_long", function()
        return player:popupFYI(string.rep("y", 5000))
    end)
    expectNoCrash("say_empty", function()
        return player:say("", 1, false, nil, nil)
    end)
    expectNoCrash("learnSpell_empty", function()
        return player:learnSpell("")
    end)
    expectNoCrash("learnSpell_nonexistent", function()
        return player:learnSpell("NoSuchSpellXYZ")
    end)

    -- ═══════════════════════════════════════════════════════════════════
    -- INVALID ID lookups
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- invalid ID lookups ---")

    expectNoCrash("getSlotItem_invalid_slot", function() return player:getSlotItem(255) end)
    expectNoCrash("getSlotItem_slot_zero", function() return player:getSlotItem(0) end)
    expectNoCrash("hasBlessing_invalid_id", function() return player:hasBlessing(99) end)
    expectNoCrash("hasMount_invalid_id", function() return player:hasMount(65535) end)
    expectNoCrash("hasOutfit_invalid", function() return player:hasOutfit(0, 0) end)
    expectNoCrash("hasOutfit_u16_max", function() return player:hasOutfit(65535, 0) end)
    expectNoCrash("getSkillLevel_invalid", function() return player:getSkillLevel(-1) end)
    expectNoCrash("getSkillLevel_huge", function() return player:getSkillLevel(127) end)
    expectNoCrash("addItem_invalid_item_id", function() return player:addItem(0, 1) end)
    expectNoCrash("addItem_huge_item_id", function() return player:addItem(65535, 1) end)
    expectNoCrash("canLearnSpell_empty", function() return player:canLearnSpell("") end)
    expectNoCrash("hasLearnedSpell_nonexistent", function()
        return player:hasLearnedSpell("DefinitelyNotASpell")
    end)

    -- ═══════════════════════════════════════════════════════════════════
    -- INVALID teleport positions
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- invalid teleport positions ---")

    expectNoCrash("teleport_z_negative", function()
        return player:teleportTo({ x = 1000, y = 1000, z = -1 })
    end)
    expectNoCrash("teleport_z_huge", function()
        return player:teleportTo({ x = 1000, y = 1000, z = 255 })
    end)
    expectNoCrash("teleport_x_zero", function()
        return player:teleportTo({ x = 0, y = 0, z = 7 })
    end)
    expectNoCrash("teleport_huge_pos", function()
        return player:teleportTo({ x = 65535, y = 65535, z = 15 })
    end)

    -- ═══════════════════════════════════════════════════════════════════
    -- POSITION edge cases
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- Position edge cases ---")

    if Position then
        expectNoCrash("Position_zero", function() return Position(0, 0, 0) end)
        expectNoCrash("Position_huge", function() return Position(65535, 65535, 15) end)
        expectNoCrash("Position_negative", function() return Position(-1, -1, -1) end)
    end

    -- ═══════════════════════════════════════════════════════════════════
    -- GAME global edge cases
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- Game edge cases ---")

    if Game then
        expectNoCrash("Game.getCreatureById_zero", function()
            return Game.getCreatureById(0)
        end)
        expectNoCrash("Game.getCreatureById_huge", function()
            return Game.getCreatureById(4294967295)
        end)
        expectNoCrash("Game.createItem_invalid_id", function()
            return Game.createItem(0, 1)
        end)
        expectNoCrash("Game.createItem_huge_count", function()
            return Game.createItem(2160, 999999999)
        end)
    end

    -- ═══════════════════════════════════════════════════════════════════
    -- WRONG type arguments
    -- ═══════════════════════════════════════════════════════════════════
    reportLine("INFO", "--- wrong types ---")

    expectNoCrash("setCapacity_string", function() return player:setCapacity("abc") end)
    expectNoCrash("setCapacity_bool", function() return player:setCapacity(true) end)
    expectNoCrash("setCapacity_table", function() return player:setCapacity({}) end)
    expectNoCrash("addExperience_string", function() return player:addExperience("xp", false) end)
    expectNoCrash("sendTextMessage_num_instead_str", function()
        return player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, 12345)
    end)
    expectNoCrash("teleportTo_number", function() return player:teleportTo(42) end)

    -- Restaurar estado
    player:setCapacity(snap.cap)
    player:setBankBalance(snap.bank)
    player:setStamina(snap.stamina)
    player:setHealth(math.min(snap.health, snap.maxHealth))
    player:setMana(math.min(snap.mana, snap.maxMana))

    -- ═══════════════════════════════════════════════════════════════════
    -- Summary
    -- ═══════════════════════════════════════════════════════════════════
    local passed, failed = 0, 0
    for _, r in ipairs(results) do
        if r.status == "PASS" then
            passed = passed + 1
        elseif r.status == "FAIL" then
            failed = failed + 1
        end
    end

    local summary = string.format(
        "Edge case tests: %d PASS / %d FAIL (server did not crash = PASS)",
        passed, failed
    )
    player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, summary)

    local f = io.open("lua_edge_cases_results.txt", "w")
    if f then
        f:write(string.format(
            "# EDGE CASE TESTS — %d PASS / %d FAIL\n",
            passed, failed
        ))
        for _, r in ipairs(results) do
            f:write(string.format("EDGE_TEST:%s:%s\n", r.status, r.detail))
        end
        f:close()
    end

    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
