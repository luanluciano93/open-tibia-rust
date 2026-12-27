-- ═══════════════════════════════════════════════════════════════════════
-- test_lua_side_effects.lua — CROSS-BINDING side-effects
--
-- "A muda, B le, C verifica". Testa pares/trios de bindings que devem
-- ser consistentes entre si:
--   * addBlessing  →  hasBlessing, getBlessingCount
--   * addMount     →  hasMount
--   * addOutfit    →  hasOutfit
--   * learnSpell   →  hasLearnedSpell
--   * addItem      →  getItemCount
--   * addCondition →  hasCondition
--   * addItemStash →  getStashItemCount
--   * setName      →  getName (Creature)
--   * addHealth    →  getHealth (diff)
--   * addMana      →  getMana (diff)
--
-- Usage:
--   /test_lua_side_effects
--
-- Output:
--   lua_side_effects_results.txt
-- ═══════════════════════════════════════════════════════════════════════

local talkAction = TalkAction("/test_lua_side_effects")

local results = {}

local function reportLine(status, detail)
    table.insert(results, { status = status, detail = detail or "" })
end

local function assertEq(name, expected, actual)
    if expected == actual then
        reportLine("PASS", name .. "=" .. tostring(actual))
    else
        reportLine(
            "FAIL",
            name .. ": expected=" .. tostring(expected) .. " actual=" .. tostring(actual)
        )
    end
end

local function assertTrue(name, cond, detailOnFail)
    if cond then
        reportLine("PASS", name)
    else
        reportLine("FAIL", name .. (detailOnFail and (": " .. detailOnFail) or ""))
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

    -- ─── addBlessing → hasBlessing → getBlessingCount ──────────────────
    reportLine("INFO", "--- blessings ---")
    do
        local BLESS_ID = 5 -- Spark of Phoenix
        local ok, err = pcall(function()
            local countBefore = player:getBlessingCount(BLESS_ID) or 0
            player:addBlessing(BLESS_ID, 1)

            local hasIt = player:hasBlessing(BLESS_ID)
            assertTrue("hasBlessing(5) after addBlessing", hasIt == true,
                "hasIt=" .. tostring(hasIt))

            local countAfter = player:getBlessingCount(BLESS_ID) or 0
            assertTrue(
                "getBlessingCount(5) increased",
                countAfter > countBefore,
                string.format("before=%d after=%d", countBefore, countAfter)
            )
        end)
        if not ok then
            reportLine("FAIL", "blessing block pcall_error=" .. tostring(err))
        end
    end

    -- ─── removeBlessing → hasBlessing false ────────────────────────────
    do
        local ok = pcall(function()
            local BLESS_ID = 8 -- unlikely to be player default
            player:addBlessing(BLESS_ID, 3)
            local before = player:hasBlessing(BLESS_ID)
            player:removeBlessing(BLESS_ID, 99)
            local after = player:hasBlessing(BLESS_ID)
            assertTrue(
                "removeBlessing removes blessing",
                before == true and after == false,
                "before=" .. tostring(before) .. " after=" .. tostring(after)
            )
        end)
        if not ok then
            reportLine("FAIL", "removeBlessing pcall failed")
        end
    end

    -- ─── addMount → hasMount ───────────────────────────────────────────
    reportLine("INFO", "--- mounts ---")
    do
        local MOUNT_ID = 5 -- Donkey: safe low id
        local ok = pcall(function()
            player:addMount(MOUNT_ID)
            assertTrue(
                "hasMount(" .. MOUNT_ID .. ") after addMount",
                player:hasMount(MOUNT_ID),
                "hasMount returned false"
            )
        end)
        if not ok then
            reportLine("FAIL", "addMount block pcall failed")
        end
    end

    -- ─── removeMount → hasMount false ──────────────────────────────────
    do
        local MOUNT_ID = 6 -- Tiger Slug
        local ok = pcall(function()
            player:addMount(MOUNT_ID)
            local had = player:hasMount(MOUNT_ID)
            player:removeMount(MOUNT_ID)
            local still = player:hasMount(MOUNT_ID)
            assertTrue(
                "removeMount removes mount",
                had == true and still == false,
                "had=" .. tostring(had) .. " still=" .. tostring(still)
            )
        end)
        if not ok then
            reportLine("FAIL", "removeMount pcall failed")
        end
    end

    -- ─── addOutfit → hasOutfit ─────────────────────────────────────────
    reportLine("INFO", "--- outfits ---")
    do
        local OUTFIT = 129 -- Hunter
        local ok = pcall(function()
            player:addOutfit(OUTFIT, 0)
            assertTrue(
                "hasOutfit(" .. OUTFIT .. ", 0) after addOutfit",
                player:hasOutfit(OUTFIT, 0),
                "hasOutfit returned false"
            )
        end)
        if not ok then
            reportLine("FAIL", "addOutfit block pcall failed")
        end
    end

    -- ─── learnSpell → hasLearnedSpell ──────────────────────────────────
    reportLine("INFO", "--- spells ---")
    do
        local SPELL = "exura" -- Light Healing — exists em todos os datapacks
        local ok = pcall(function()
            player:learnSpell(SPELL)
            assertTrue(
                "hasLearnedSpell('exura') after learnSpell",
                player:hasLearnedSpell(SPELL),
                "hasLearnedSpell returned false"
            )
        end)
        if not ok then
            reportLine("FAIL", "learnSpell block pcall failed")
        end
    end

    -- ─── addItem → getItemCount ────────────────────────────────────────
    reportLine("INFO", "--- items ---")
    do
        local GOLD_ID = 2160 -- Gold coin
        local ok = pcall(function()
            local before = player:getItemCount(GOLD_ID, -1) or 0
            player:addItem(GOLD_ID, 3)
            local after = player:getItemCount(GOLD_ID, -1) or 0
            assertTrue(
                "getItemCount increased after addItem",
                after >= before + 3,
                string.format("before=%d after=%d", before, after)
            )
        end)
        if not ok then
            reportLine("FAIL", "addItem/getItemCount pcall failed")
        end
    end

    -- ─── addItemStash → getStashItemCount ──────────────────────────────
    do
        local ITEM = 3031 -- Gold coin (stash)
        local ok = pcall(function()
            local before = player:getStashItemCount(ITEM) or 0
            player:addItemStash(ITEM, 100)
            local after = player:getStashItemCount(ITEM) or 0
            assertTrue(
                "stash count increased after addItemStash",
                after >= before + 100,
                string.format("before=%d after=%d", before, after)
            )
        end)
        if not ok then
            reportLine("FAIL", "stash pcall failed")
        end
    end

    -- ─── addCondition → hasCondition ───────────────────────────────────
    reportLine("INFO", "--- conditions ---")
    do
        local ok = pcall(function()
            if not Condition then
                reportLine("SKIP", "Condition global not defined")
                return
            end
            local CONDITION_FIRE = 1 -- CONDITION_FIRE
            local cond = Condition(CONDITION_FIRE, 2 or nil, 0 or nil) -- type, id, sub
            if cond then
                if cond.setTicks then cond:setTicks(5000) end
                player:addCondition(cond)
                assertTrue(
                    "hasCondition(FIRE) after addCondition",
                    player:hasCondition(CONDITION_FIRE, 0),
                    "hasCondition returned false/nil"
                )
                player:removeCondition(CONDITION_FIRE, 0)
                local stillHas = player:hasCondition(CONDITION_FIRE, 0)
                assertTrue(
                    "hasCondition(FIRE) false after removeCondition",
                    stillHas == false,
                    "stillHas=" .. tostring(stillHas)
                )
            else
                reportLine("SKIP", "Condition() returned nil")
            end
        end)
        if not ok then
            reportLine("FAIL", "condition block pcall failed")
        end
    end

    -- ─── addHealth → getHealth delta ───────────────────────────────────
    reportLine("INFO", "--- health/mana delta ---")
    do
        local ok = pcall(function()
            local maxH = player:getMaxHealth()
            player:setHealth(math.max(1, maxH - 100)) -- leave headroom
            local before = player:getHealth()
            player:addHealth(50)
            local after = player:getHealth()
            assertTrue(
                "addHealth(+50) increases getHealth",
                after > before,
                string.format("before=%d after=%d", before, after)
            )
            -- Restaurar
            player:setHealth(maxH)
        end)
        if not ok then
            reportLine("FAIL", "addHealth pcall failed")
        end
    end

    -- ─── addMana → getMana delta ───────────────────────────────────────
    do
        local ok = pcall(function()
            local maxM = player:getMaxMana()
            if maxM == 0 then
                reportLine("SKIP", "addMana delta: maxMana=0")
                return
            end
            player:setMana(math.max(0, maxM - 50))
            local before = player:getMana()
            player:addMana(25)
            local after = player:getMana()
            assertTrue(
                "addMana(+25) increases getMana",
                after > before,
                string.format("before=%d after=%d", before, after)
            )
            -- Restaurar
            player:setMana(maxM)
        end)
        if not ok then
            reportLine("FAIL", "addMana pcall failed")
        end
    end

    -- ─── addForgeDusts → getForgeDusts delta ───────────────────────────
    reportLine("INFO", "--- forge dusts ---")
    do
        local ok = pcall(function()
            local before = player:getForgeDusts() or 0
            player:addForgeDusts(100)
            local after = player:getForgeDusts() or 0
            assertTrue(
                "getForgeDusts increased by >= 100 after addForgeDusts",
                after >= before + 100,
                string.format("before=%d after=%d", before, after)
            )
            player:removeForgeDusts(100)
            local final = player:getForgeDusts() or 0
            assertTrue(
                "removeForgeDusts reverts addForgeDusts",
                final == before,
                string.format("before=%d final=%d", before, final)
            )
        end)
        if not ok then
            reportLine("FAIL", "forge dust pcall failed")
        end
    end

    -- ─── addBestiaryKillCount → getBestiaryKillCount ───────────────────
    reportLine("INFO", "--- bestiary ---")
    do
        local ok = pcall(function()
            local RACE_ID = 1 -- Rat
            local before = player:getBestiaryKillCount(RACE_ID) or 0
            player:addBestiaryKillCount(RACE_ID, 5)
            local after = player:getBestiaryKillCount(RACE_ID) or 0
            assertTrue(
                "bestiary kill count increased",
                after >= before + 5,
                string.format("before=%d after=%d", before, after)
            )
        end)
        if not ok then
            reportLine("FAIL", "bestiary pcall failed")
        end
    end

    -- ─── setGuildNick → getGuildNick round-trip ────────────────────────
    reportLine("INFO", "--- guild nick ---")
    do
        local ok = pcall(function()
            local original = player:getGuildNick() or ""
            player:setGuildNick("SideEffectTestNick")
            local mid = player:getGuildNick()
            assertEq("setGuildNick/getGuildNick round-trip", "SideEffectTestNick", mid)
            player:setGuildNick(original)
        end)
        if not ok then
            reportLine("FAIL", "guild nick pcall failed")
        end
    end

    -- ─── setCapacity/getCapacity + setBankBalance/getBankBalance ──────
    reportLine("INFO", "--- capacity/bank round-trip ---")
    do
        local ok = pcall(function()
            local capBefore = player:getCapacity()
            player:setCapacity(capBefore + 10000)
            assertEq(
                "setCapacity+10000 visible in getCapacity",
                capBefore + 10000,
                player:getCapacity()
            )
            player:setCapacity(capBefore)

            local bankBefore = player:getBankBalance()
            player:setBankBalance(bankBefore + 50000)
            assertEq(
                "setBankBalance+50000 visible in getBankBalance",
                bankBefore + 50000,
                player:getBankBalance()
            )
            player:setBankBalance(bankBefore)
        end)
        if not ok then
            reportLine("FAIL", "capacity/bank pcall failed")
        end
    end

    -- ─── setStamina / getStamina round-trip ────────────────────────────
    do
        local ok = pcall(function()
            local staminaBefore = player:getStamina()
            player:setStamina(1500)
            assertEq("setStamina(1500) round-trip", 1500, player:getStamina())
            player:setStamina(staminaBefore)
        end)
        if not ok then
            reportLine("FAIL", "stamina pcall failed")
        end
    end

    -- ─── addSkillTries → getSkillTries delta ───────────────────────────
    reportLine("INFO", "--- skill tries ---")
    do
        local ok = pcall(function()
            local SKILL = 0 -- Fist
            local before = player:getSkillTries(SKILL) or 0
            player:addSkillTries(SKILL, 10)
            local after = player:getSkillTries(SKILL) or 0
            assertTrue(
                "addSkillTries increases getSkillTries",
                after >= before + 10,
                string.format("before=%d after=%d", before, after)
            )
        end)
        if not ok then
            reportLine("FAIL", "skill tries pcall failed")
        end
    end

    -- ═══════════════════════════════════════════════════════════════════
    -- Summary
    -- ═══════════════════════════════════════════════════════════════════
    local passed, failed, skipped = 0, 0, 0
    for _, r in ipairs(results) do
        if r.status == "PASS" then passed = passed + 1
        elseif r.status == "FAIL" then failed = failed + 1
        elseif r.status == "SKIP" then skipped = skipped + 1
        end
    end

    local summary = string.format(
        "Side-effect tests: %d PASS / %d FAIL / %d SKIP",
        passed, failed, skipped
    )
    player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE, summary)

    local f = io.open("lua_side_effects_results.txt", "w")
    if f then
        f:write(string.format(
            "# SIDE-EFFECT TESTS — %d PASS / %d FAIL / %d SKIP\n",
            passed, failed, skipped
        ))
        for _, r in ipairs(results) do
            f:write(string.format("SIDEEFFECT_TEST:%s:%s\n", r.status, r.detail))
        end
        f:close()
    end

    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
