-- ═══════════════════════════════════════════════════════════════════════
-- test_profile_bindings.lua — Lua binding PROFILING talkaction
--
-- Mede tempo de execucao de ~130 bindings Lua comuns chamando cada um
-- N vezes e reportando tempo medio em microsegundos.
--
-- NAO requer instrumentacao no Rust — usa apenas os.clock() do Lua.
-- Ideal para detectar regressoes de performance e encontrar bindings que
-- precisam de otimizacao (ex: lookups em RwLock sob hot loop).
--
-- Usage:
--   /test_profile_bindings           (N = 10000)
--   /test_profile_bindings 50000     (N customizado)
--   /test_profile_bindings fast      (N = 1000, smoke test rapido)
--
-- Output:
--   - Summary via sendTextMessage (top 10 mais lentos + total)
--   - Detalhe em lua_profile_results.txt (cwd do servidor)
--
-- Budgets sugeridos (por call):
--   <1us    — fast (getters simples sem lookup)
--   1-10us  — OK (userdata construction, world lookups cached)
--   10-50us — attention (operations com RwLock, string alloc)
--   >50us   — needs optimization (iterate collections, heavy IO)
-- ═══════════════════════════════════════════════════════════════════════

local talkAction = TalkAction("/test_profile_bindings")

-- ─────────────────────────────────────────────────────────────────────
-- Infraestrutura de benchmark
-- ─────────────────────────────────────────────────────────────────────

local function bench(fn, iterations)
    -- Warm-up (100 iteracoes) para JIT / cache de metatables
    for i = 1, 100 do
        pcall(fn)
    end

    local start = os.clock()
    local ok_count = 0
    for i = 1, iterations do
        if pcall(fn) then
            ok_count = ok_count + 1
        end
    end
    local elapsed = os.clock() - start

    -- Retorna: us por call, total seconds, ok count
    return (elapsed / iterations) * 1e6, elapsed, ok_count
end

local function categorize(us_per_call)
    if us_per_call < 1.0 then return "fast"
    elseif us_per_call < 10.0 then return "ok"
    elseif us_per_call < 50.0 then return "attention"
    else return "slow" end
end

-- ─────────────────────────────────────────────────────────────────────
-- Registro dos bindings a profilar
-- ─────────────────────────────────────────────────────────────────────
-- Cada entrada: {"ClassName:method", function() ... end}
-- A funcao nao deve retornar erro sob circunstancias normais.
-- Se o binding depender de estado (ex: target), configurar antes.
-- ─────────────────────────────────────────────────────────────────────

local function buildBindingList(player)
    local pos = player:getPosition()
    local list = {}

    local function add(name, fn)
        table.insert(list, {name = name, fn = fn})
    end

    -- ═══ Player getters simples (expectativa: <1us) ═══
    add("Player:getName",            function() return player:getName() end)
    add("Player:getId",              function() return player:getId() end)
    add("Player:getGuid",            function() return player:getGuid() end)
    add("Player:getLevel",           function() return player:getLevel() end)
    add("Player:getHealth",          function() return player:getHealth() end)
    add("Player:getMaxHealth",       function() return player:getMaxHealth() end)
    add("Player:getMana",            function() return player:getMana() end)
    add("Player:getMaxMana",         function() return player:getMaxMana() end)
    add("Player:getMagicLevel",      function() return player:getMagicLevel() end)
    add("Player:getExperience",      function() return player:getExperience() end)
    add("Player:getSex",             function() return player:getSex() end)
    add("Player:getSoul",            function() return player:getSoul() end)
    add("Player:getStamina",         function() return player:getStamina() end)
    add("Player:getCapacity",        function() return player:getCapacity() end)
    add("Player:getFreeCapacity",    function() return player:getFreeCapacity() end)
    add("Player:getPremiumDays",     function() return player:getPremiumDays() end)
    add("Player:isPremium",          function() return player:isPremium() end)
    add("Player:isPlayer",           function() return player:isPlayer() end)
    add("Player:isInGhostMode",      function() return player:isInGhostMode() end)
    add("Player:isPzLocked",         function() return player:isPzLocked() end)
    add("Player:getSkullTime",       function() return player:getSkullTime() end)
    add("Player:getIp",              function() return player:getIp() end)

    -- ═══ Player getters com lookup (expectativa: 1-10us) ═══
    add("Player:getPosition",        function() return player:getPosition() end)
    add("Player:getVocation",        function() return player:getVocation() end)
    add("Player:getGroup",           function() return player:getGroup() end)
    add("Player:getTown",            function() return player:getTown() end)
    add("Player:getOutfit",          function() return player:getOutfit() end)
    add("Player:getMoney",           function() return player:getMoney() end)
    add("Player:getBankBalance",     function() return player:getBankBalance() end)
    add("Player:getSkillLevel",      function() return player:getSkillLevel(SKILL_SWORD or 2) end)
    add("Player:getSkillPercent",    function() return player:getSkillPercent(SKILL_SWORD or 2) end)
    add("Player:getSkillTries",      function() return player:getSkillTries(SKILL_SWORD or 2) end)
    add("Player:getItemCount",       function() return player:getItemCount(2148) end)
    add("Player:getItemById",        function() return player:getItemById(2148, true) end)
    add("Player:getSlotItem",        function() return player:getSlotItem(CONST_SLOT_HEAD or 1) end)
    add("Player:hasBlessing",        function() return player:hasBlessing(1) end)
    add("Player:hasOutfit",          function() return player:hasOutfit(128, 0) end)
    add("Player:hasExhaustion",      function() return player:hasExhaustion("profile_bench") end)
    add("Player:getStorageValue",    function() return player:getStorageValue(999999) end)
    add("Player:getCondition",       function() return player:getCondition(CONDITION_INFIGHT or 1) end)

    -- ═══ Player setters (expectativa: 1-10us) ═══
    add("Player:setStorageValue",    function() return player:setStorageValue(999999, 42) end)
    add("Player:setExhaustion",      function() return player:setExhaustion("profile_bench", 0) end)

    -- ═══ Player sends (expectativa: 10-50us — escreve no output buffer) ═══
    add("Player:sendCancelMessage",  function() return player:sendCancelMessage("") end)
    add("Player:sendTextMessage",    function() return player:sendTextMessage(MESSAGE_STATUS_DEFAULT or 19, "") end)

    -- ═══ Creature methods ═══
    add("Creature:getName",          function() return player:getName() end)
    add("Creature:getDirection",     function() return player:getDirection() end)
    add("Creature:getSpeed",         function() return player:getSpeed() end)
    add("Creature:getBaseSpeed",     function() return player:getBaseSpeed() end)
    add("Creature:getHealth",        function() return player:getHealth() end)
    add("Creature:isCreature",       function() return player:isCreature() end)
    add("Creature:isPlayer",         function() return player:isPlayer() end)
    add("Creature:isMonster",        function() return player:isMonster() end)
    add("Creature:isNpc",            function() return player:isNpc() end)
    add("Creature:getTarget",        function() return player:getTarget() end)
    add("Creature:getFollowCreature",function() return player:getFollowCreature() end)

    -- ═══ Position userdata (expectativa: 5-50us — alocacao) ═══
    add("Position:new",              function() return Position(pos.x, pos.y, pos.z) end)
    add("Position:getDistance",      function() return pos:getDistance(pos) end)
    add("Position:sendMagicEffect",  function() return pos:sendMagicEffect(CONST_ME_POFF or 2) end)

    -- ═══ Tile lookup (expectativa: 5-50us) ═══
    add("Tile:new",                  function() return Tile(pos) end)
    add("Tile(pos):getGround",       function()
        local t = Tile(pos)
        if t then return t:getGround() end
    end)
    add("Tile(pos):getItemCount",    function()
        local t = Tile(pos)
        if t then return t:getItemCount() end
    end)
    add("Tile(pos):getCreatureCount",function()
        local t = Tile(pos)
        if t then return t:getCreatureCount() end
    end)
    add("Tile(pos):hasFlag",         function()
        local t = Tile(pos)
        if t then return t:hasFlag(TILESTATE_PROTECTIONZONE or 0x0001) end
    end)

    -- ═══ Game.* static (expectativa: varies) ═══
    add("Game.getGameState",         function() return Game.getGameState() end)
    add("Game.getWorldType",         function() return Game.getWorldType() end)
    add("Game.getPlayersOnline",     function() return Game.getPlayersOnline() end)
    add("Game.getMonsterCount",      function() return Game.getMonsterCount() end)
    add("Game.getNpcCount",          function() return Game.getNpcCount() end)
    add("Game.getPlayerCount",       function() return Game.getPlayerCount() end)
    add("Game.getExperienceStage",   function() return Game.getExperienceStage(1) end)
    add("Game.getTowns",             function() return Game.getTowns() end)
    add("Game.getHouses",            function() return Game.getHouses() end)

    -- ═══ Game.* que varrem colecoes (expectativa: >50us) ═══
    add("Game.getPlayers",           function() return Game.getPlayers() end)
    add("Game.getSpectators",        function() return Game.getSpectators(pos, false, true, 7, 7, 5, 5) end)

    -- ═══ ItemType lookup ═══
    add("ItemType:new(2148)",        function() return ItemType(2148) end)
    add("ItemType:getId",            function()
        local it = ItemType(2148)
        if it then return it:getId() end
    end)
    add("ItemType:getName",          function()
        local it = ItemType(2148)
        if it then return it:getName() end
    end)
    add("ItemType:getWeight",        function()
        local it = ItemType(2148)
        if it then return it:getWeight() end
    end)
    add("ItemType:getCapacity",      function()
        local it = ItemType(2148)
        if it then return it:getCapacity() end
    end)
    add("ItemType:isStackable",      function()
        local it = ItemType(2148)
        if it then return it:isStackable() end
    end)

    -- ═══ Vocation lookup ═══
    add("Vocation:new(1)",           function() return Vocation(1) end)
    add("Vocation:getId",            function()
        local v = Vocation(1)
        if v then return v:getId() end
    end)
    add("Vocation:getName",          function()
        local v = Vocation(1)
        if v then return v:getName() end
    end)

    -- ═══ Group lookup ═══
    add("Group:new(1)",              function() return Group(1) end)
    add("Group:getId",               function()
        local g = Group(1)
        if g then return g:getId() end
    end)

    -- ═══ Town lookup ═══
    add("Town:getId",                function()
        local t = player:getTown()
        if t then return t:getId() end
    end)
    add("Town:getName",              function()
        local t = player:getTown()
        if t then return t:getName() end
    end)

    -- ═══ Outfit table ops ═══
    add("Player:getOutfit.lookType", function()
        local o = player:getOutfit()
        if o then return o.lookType end
    end)

    -- ═══ String / formatting (baseline — zero custo Rust) ═══
    add("string.format(PASS)",       function() return string.format("%d/%d", 1, 2) end)
    add("tostring(number)",          function() return tostring(42) end)
    add("os.time",                   function() return os.time() end)

    -- ═══ Bank class (Lua-side wrapping) ═══
    add("Bank.balance(player)",      function() return Bank.balance(player) end)
    add("Bank.getBalance(player)",   function() return Bank.getBalance(player) end)

    -- ═══ KV store ═══
    add("Player:kv",                 function() return player:kv() end)

    -- ═══ Stats / combat caches ═══
    add("Player:getAttackSpeed",     function() return player:getAttackSpeed() end)
    add("Player:getBaseXpGain",      function() return player:getBaseXpGain() end)
    add("Player:getVoucherXpBoost",  function() return player:getVoucherXpBoost() end)
    add("Player:getStaminaXpBoost",  function() return player:getStaminaXpBoost() end)
    add("Player:getExpBoostStamina", function() return player:getExpBoostStamina() end)
    add("Player:getStoreXpBoost",    function() return player:getStoreXpBoost() end)

    -- ═══ Heavier queries (expectativa: slow) ═══
    add("Player:getBestiaryKillCount", function()
        return player:getBestiaryKillCount(1) -- rat raceid
    end)
    add("Player:getCharmPoints",     function() return player:getCharmPoints() end)
    add("Player:getBossPoints",      function() return player:getBossPoints() end)
    add("Player:getPreyStars",       function() return player:getPreyStars() end)

    return list
end

-- ─────────────────────────────────────────────────────────────────────
-- Main
-- ─────────────────────────────────────────────────────────────────────

function talkAction.onSay(player, words, param)
    local iterations = 10000
    if param == "fast" then
        iterations = 1000
    elseif tonumber(param) then
        iterations = math.max(100, math.min(1000000, math.floor(tonumber(param))))
    end

    player:sendTextMessage(
        MESSAGE_STATUS_CONSOLE_BLUE,
        string.format("Profile start: %d iterations per binding...", iterations)
    )

    local bindings = buildBindingList(player)
    local results = {}
    local total_elapsed = 0.0
    local total_calls = 0

    local global_start = os.clock()

    for _, b in ipairs(bindings) do
        local us, elapsed, ok = bench(b.fn, iterations)
        table.insert(results, {
            name = b.name,
            us_per_call = us,
            total_elapsed = elapsed,
            ok_count = ok,
            iterations = iterations,
            category = categorize(us),
        })
        total_elapsed = total_elapsed + elapsed
        total_calls = total_calls + iterations
    end

    local global_elapsed = os.clock() - global_start

    -- Sort top-slowest first
    table.sort(results, function(a, b) return a.us_per_call > b.us_per_call end)

    -- ── Summary via sendTextMessage ──────────────────────────────────
    local cat_counts = {fast = 0, ok = 0, attention = 0, slow = 0}
    for _, r in ipairs(results) do
        cat_counts[r.category] = cat_counts[r.category] + 1
    end

    player:sendTextMessage(
        MESSAGE_STATUS_CONSOLE_BLUE,
        string.format(
            "Profile done: %d bindings, %d calls in %.2fs (fast=%d ok=%d attention=%d slow=%d)",
            #results, total_calls, global_elapsed,
            cat_counts.fast, cat_counts.ok, cat_counts.attention, cat_counts.slow
        )
    )

    -- Top 10 mais lentos via chat
    local top_n = math.min(10, #results)
    for i = 1, top_n do
        local r = results[i]
        player:sendTextMessage(
            MESSAGE_STATUS_CONSOLE_ORANGE,
            string.format(
                "%2d. [%s] %s = %.2fus",
                i, r.category:upper(), r.name, r.us_per_call
            )
        )
    end

    -- ── Detail em lua_profile_results.txt ────────────────────────────
    local f, err = io.open("lua_profile_results.txt", "w")
    if f then
        f:write(string.format(
            "# Lua binding profile — %d iterations/binding, total %.2fs (%d calls)\n",
            iterations, global_elapsed, total_calls
        ))
        f:write(string.format(
            "# Categories: fast<1us  ok<10us  attention<50us  slow>=50us\n"
        ))
        for _, r in ipairs(results) do
            f:write(string.format(
                "PROFILE:%s:%.3fus:%s:ok=%d/%d\n",
                r.name, r.us_per_call, r.category, r.ok_count, r.iterations
            ))
        end
        f:write(string.format(
            "PROFILE:SUMMARY:calls=%d total_ms=%.0f bindings=%d fast=%d ok=%d attention=%d slow=%d\n",
            total_calls, global_elapsed * 1000.0, #results,
            cat_counts.fast, cat_counts.ok, cat_counts.attention, cat_counts.slow
        ))
        f:close()
        player:sendTextMessage(
            MESSAGE_STATUS_CONSOLE_BLUE,
            "Wrote lua_profile_results.txt — run profile_bindings.py to analyse."
        )
    else
        player:sendTextMessage(
            MESSAGE_STATUS_CONSOLE_RED,
            "Could not write lua_profile_results.txt: " .. tostring(err)
        )
    end

    return false
end

talkAction:separator(" ")
talkAction:groupType("gamemaster")
talkAction:register()
