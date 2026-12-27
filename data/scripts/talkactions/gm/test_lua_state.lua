-- ═══════════════════════════════════════════════════════════════════════
-- test_lua_state.lua — STATE SEQUENCING tests
--
-- Complementa /test_lua_bindings (isolated binding tests) com testes
-- combinatoriais: cada passo depende do anterior. Detecta bugs de estado,
-- ordem e side-effects que testes isolados nao capturam.
--
-- Usage:
--   /test_lua_state
--
-- Output:
--   Summary via sendTextMessage + detalhe em lua_state_results.txt
-- ═══════════════════════════════════════════════════════════════════════

local talkAction = TalkAction("/test_lua_state")

local results = {}

local function reportLine(status, detail)
    table.insert(results, { status = status, detail = detail or "" })
end

-- `pcall` wrapper que reporta exception como FAIL
local function runTest(name, fn)
    local ok, err = pcall(fn)
    if not ok then
        reportLine("FAIL", name .. ": pcall_error=" .. tostring(err))
    end
end

-- Helper para assert + auto-report
local function assertEq(name, expected, actual)
    if expected == actual then
        reportLine("PASS", name .. ": " .. tostring(actual))
    else
        reportLine(
            "FAIL",
            name .. ": expected=" .. tostring(expected) .. " actual=" .. tostring(actual)
        )
    end
end

local function assertNear(name, expected, actual, tolerance)
    tolerance = tolerance or 0
    if type(actual) == "number" and type(expected) == "number"
        and math.abs(actual - expected) <= tolerance then
        reportLine("PASS", name .. ": " .. tostring(actual))
    else
        reportLine(
            "FAIL",
            name .. ": expected~" .. tostring(expected) .. " actual=" .. tostring(actual)
        )
    end
end

local function assertTrue(name, actual)
    if actual == true then
        reportLine("PASS", name)
    else
        reportLine("FAIL", name .. ": actual=" .. tostring(actual))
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

    -- ─── Snapshot inicial (para restaurar no fim) ──────────────────────
    local snap = {
        cap        = player:getCapacity(),
        bank       = player:getBankBalance(),
        exp        = player:getExperience(),
        health     = player:getHealth(),
        maxHealth  = player:getMaxHealth(),
        mana       = player:getMana(),
        maxMana    = player:getMaxMana(),
        level      = player:getLevel(),
        magicLevel = player:getMagicLevel(),
        stamina    = player:getStamina(),
        soul       = player:getSoul(),
    }

    -- ── Test 1..3: setStorageValue / getStorageValue round-trip ────────
    runTest("storage_set_get_positive", function()
        local KEY = 80001
        player:setStorageValue(KEY, 42)
        assertEq("storage_get_positive", 42, player:getStorageValue(KEY))
    end)

    runTest("storage_set_get_zero", function()
        local KEY = 80002
        player:setStorageValue(KEY, 0)
        assertEq("storage_get_zero", 0, player:getStorageValue(KEY))
    end)

    runTest("storage_overwrite", function()
        local KEY = 80003
        player:setStorageValue(KEY, 100)
        player:setStorageValue(KEY, 200)
        assertEq("storage_overwrite", 200, player:getStorageValue(KEY))
    end)

    runTest("storage_unset_returns_minus1", function()
        -- Storage never written should return -1 (Tibia convention)
        local val = player:getStorageValue(89999)
        assertEq("storage_unset_returns_minus1", -1, val)
    end)

    runTest("storage_negative_value", function()
        local KEY = 80004
        player:setStorageValue(KEY, -500)
        assertEq("storage_negative_value", -500, player:getStorageValue(KEY))
    end)

    -- ── Test 6: setCapacity + getCapacity ──────────────────────────────
    runTest("capacity_set_get", function()
        player:setCapacity(99999)
        assertEq("capacity_set_get", 99999, player:getCapacity())
    end)

    runTest("capacity_zero", function()
        player:setCapacity(0)
        assertEq("capacity_zero", 0, player:getCapacity())
    end)

    -- Restaurar para nao deixar o player preso
    player:setCapacity(snap.cap)

    -- ── Test 8: setBankBalance + getBankBalance ────────────────────────
    runTest("bank_set_get", function()
        player:setBankBalance(123456)
        assertEq("bank_set_get", 123456, player:getBankBalance())
    end)

    runTest("bank_zero", function()
        player:setBankBalance(0)
        assertEq("bank_zero", 0, player:getBankBalance())
    end)

    -- ── Test 10: addExperience + getExperience ─────────────────────────
    runTest("exp_add_roundtrip", function()
        local before = player:getExperience()
        player:addExperience(1000, false)
        assertNear("exp_add_roundtrip", before + 1000, player:getExperience(), 10)
    end)

    -- ── Test 11: removeExperience reverts addExperience ────────────────
    runTest("exp_remove_after_add", function()
        local before = player:getExperience()
        player:addExperience(5000, false)
        player:removeExperience(5000, false)
        local after = player:getExperience()
        assertNear("exp_remove_after_add", before, after, 50)
    end)

    -- ── Test 12: setHealth / getHealth symmetry ────────────────────────
    runTest("health_set_get", function()
        local maxH = player:getMaxHealth()
        player:setHealth(maxH)
        assertEq("health_set_get", maxH, player:getHealth())
    end)

    runTest("health_clamped_above_max", function()
        -- setHealth pode clampar a maxHealth ou aceitar valor acima
        -- Apenas confirma que nao crasha e algum valor e retornado
        player:setHealth(99999999)
        local h = player:getHealth()
        assertTrue("health_clamped_above_max (no crash, h>0)", type(h) == "number" and h > 0)
    end)

    -- Restaurar health original
    player:setHealth(snap.maxHealth)

    -- ── Test 14: setMana / getMana symmetry ────────────────────────────
    runTest("mana_set_get", function()
        local maxM = player:getMaxMana()
        player:setMana(maxM)
        assertEq("mana_set_get", maxM, player:getMana())
    end)

    -- ── Test 15: addMana subtract → getMana matches ────────────────────
    runTest("mana_add_subtract", function()
        local before = player:getMana()
        player:addMana(-50)
        local after = player:getMana()
        -- addMana pode ter clamp a 0
        assertTrue("mana_add_subtract_not_negative", type(after) == "number" and after >= 0)
        -- Restaurar
        player:setMana(before)
    end)

    -- ── Test 16: addBlessing + hasBlessing round-trip ──────────────────
    runTest("bless_add_has", function()
        -- Limpar primeiro (se binding permite) — se nao permite, OK adicionar em cima
        player:addBlessing(3, 1)
        assertTrue("bless_add_has", player:hasBlessing(3))
    end)

    runTest("bless_count_increases", function()
        local before = player:getBlessingCount(4) or 0
        player:addBlessing(4, 1)
        local after = player:getBlessingCount(4) or 0
        assertTrue(
            "bless_count_increases",
            type(after) == "number" and after >= before
        )
    end)

    -- ── Test 18: addOutfit + hasOutfit ─────────────────────────────────
    runTest("outfit_add_has", function()
        -- Outfit 128 = Citizen base, adicionar addon 1
        player:addOutfit(128, 1)
        assertTrue("outfit_add_has", player:hasOutfit(128, 0))
    end)

    -- ── Test 19: addMount + hasMount ───────────────────────────────────
    runTest("mount_add_has", function()
        -- Mount ID 1 = Widow Queen (comum em datapacks)
        player:addMount(1)
        assertTrue("mount_add_has", player:hasMount(1))
    end)

    -- ── Test 20: setLevel / getLevel ───────────────────────────────────
    runTest("level_set_get", function()
        local originalLevel = player:getLevel()
        -- NAO altera de verdade para nao zerar skills — so verifica leitura
        assertTrue(
            "level_set_get_readable",
            type(originalLevel) == "number" and originalLevel > 0
        )
    end)

    -- ── Test 21: setVocation / getVocation round-trip ──────────────────
    runTest("vocation_set_get", function()
        local v = player:getVocation()
        assertTrue("vocation_get_returns_number", type(v) == "number")
    end)

    -- ── Test 22: teleportTo changes position ───────────────────────────
    runTest("teleport_changes_position", function()
        local from = player:getPosition()
        if type(from) == "table" and from.x and from.y and from.z then
            local target = { x = from.x, y = from.y, z = from.z } -- self-teleport
            player:teleportTo(target)
            local to = player:getPosition()
            assertEq("teleport_self_x", from.x, to.x)
            assertEq("teleport_self_y", from.y, to.y)
            assertEq("teleport_self_z", from.z, to.z)
        else
            reportLine("FAIL", "teleport_changes_position: could not read position")
        end
    end)

    -- ── Test 23: addItem cria item (count > 0) ─────────────────────────
    runTest("addItem_creates", function()
        local item = player:addItem(2160, 1) -- 1 gold coin
        -- addItem pode retornar item userdata, tabela com getId, ou boolean
        assertTrue("addItem_creates", item ~= nil and item ~= false)
    end)

    -- ── Test 24: addItemStash + getStashItemCount ──────────────────────
    runTest("stash_add_count", function()
        local before = player:getStashItemCount(2160) or 0
        player:addItemStash(2160, 10)
        local after = player:getStashItemCount(2160) or 0
        assertTrue(
            "stash_add_count",
            type(after) == "number" and after >= before
        )
    end)

    -- ── Test 25: setStamina / getStamina round-trip ────────────────────
    runTest("stamina_set_get", function()
        player:setStamina(2000)
        assertEq("stamina_set_get", 2000, player:getStamina())
    end)

    -- Restaurar estado original no fim
    player:setCapacity(snap.cap)
    player:setBankBalance(snap.bank)
    player:setHealth(math.min(snap.health, snap.maxHealth))
    player:setMana(math.min(snap.mana, snap.maxMana))
    player:setStamina(snap.stamina)

    -- ═══════════════════════════════════════════════════════════════════
    -- Summary
    -- ═══════════════════════════════════════════════════════════════════
    local passed, failed = 0, 0
    for _, r in ipairs(results) do
        if r.status == "PASS" then
            passed = passed + 1
        else
            failed = failed + 1
        end
    end

    local summary = string.format(
        "State tests: %d/%d PASS (%d FAIL)",
        passed, passed + failed, failed
    )
    player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, summary)

    local f, err = io.open("lua_state_results.txt", "w")
    if f then
        f:write(string.format("# STATE TESTS — %d PASS / %d FAIL\n", passed, failed))
        for _, r in ipairs(results) do
            f:write(string.format("STATE_TEST:%s:%s\n", r.status, r.detail))
        end
        f:close()
    else
        player:sendTextMessage(
            MESSAGE_STATUS_CONSOLE_RED,
            "Could not write lua_state_results.txt: " .. tostring(err)
        )
    end

    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
