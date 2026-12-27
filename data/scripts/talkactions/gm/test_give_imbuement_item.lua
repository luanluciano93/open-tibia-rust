-- /test_give_imbuement_item <imbuement_id>
--
-- Stock the caller's inventory with the reagents + gold fee required
-- for the `<imbuement_id>` recipe from `data/XML/imbuements.xml` so
-- the `0xD5 ApplyImbuement` path deterministically hits the success
-- branch instead of short-circuiting on missing reagents / gold.
--
-- Used by:
--   * imbuement/01_apply_imbuement_success.yaml   (imbuement_id 11)
--   * imbuement/03_clear_imbuement.yaml           (imbuement_id 11)
--   * progression/21_imbuement_apply.yaml         (imbuement_id 11)
--
-- Contract (from NEEDS_HELPERS.md):
--   - Look up recipe `<imbuement_id>` (1-based index into the imbuement
--     list in imbuements.xml).
--   - Deliver all required items at the correct counts, plus enough
--     gold for the base "price" (see `<base>` tags) plus a protection
--     buffer.
--   - If the id is not catalogued here, still drop a generic pile of
--     gold + a few high-volume reagents so the flow at least does not
--     ERROR on the "insufficient gold" branch.
--
-- Recipe table derived from `data/XML/imbuements.xml` (1-based, in
-- document order):
--
--   id   | name                     | base   | items
--   -----+--------------------------+--------+--------------------------
--    1   | Strike (Basic)           |  7500  | 11444 x20
--    2   | Strike (Intricate)       | 60000  | 11444 x20, 10311 x25
--    3   | Strike (Powerful)        | 250000 | 11444 x20, 10311 x25, 22728 x5
--    4   | Reap (Basic)             |  7500  | 11484 x25
--    5   | Reap (Intricate)         | 60000  | 11484 x25, 9647 x20
--    6   | Reap (Powerful)          | 250000 | 11484 x25, 9647 x20, 10420 x5
--    7   | Venom (Basic)            |  7500  | 9686 x25
--    8   | Venom (Intricate)        | 60000  | 9686 x25, 9640 x20
--    9   | Venom (Powerful)         | 250000 | 9686 x25, 9640 x20, 21194 x2
--   10   | Electrify (Basic)        |  7500  | 18993 x25
--   11   | Electrify (Intricate)    | 60000  | 18993 x25, 21975 x5
--   12   | Electrify (Powerful)     | 250000 | 18993 x25, 21975 x5, 23508 x1
--
-- Bases (from <base> tags):
--   1 = Basic      price=7500
--   2 = Intricate  price=60000
--   3 = Powerful   price=250000
--
-- Cross-server API surface:
--
--   * Canary C++ & canary-rust
--     - player:addItem(itemId, count)
--     - player:addMoney(amount) — credits bank balance; the apply
--       handler debits from bank first if the caller has enough.
--
-- Fallback: if the id is unknown, drops a generic gold pile + 50
-- high-volume reagents so apply still advances past the money check.

local RECIPES = {
	[1]  = { items = { {11444, 20} },                                  gold =   7500 },
	[2]  = { items = { {11444, 20}, {10311, 25} },                     gold =  60000 },
	[3]  = { items = { {11444, 20}, {10311, 25}, {22728,  5} },        gold = 250000 },
	[4]  = { items = { {11484, 25} },                                  gold =   7500 },
	[5]  = { items = { {11484, 25}, { 9647, 20} },                     gold =  60000 },
	[6]  = { items = { {11484, 25}, { 9647, 20}, {10420,  5} },        gold = 250000 },
	[7]  = { items = { { 9686, 25} },                                  gold =   7500 },
	[8]  = { items = { { 9686, 25}, { 9640, 20} },                     gold =  60000 },
	[9]  = { items = { { 9686, 25}, { 9640, 20}, {21194,  2} },        gold = 250000 },
	[10] = { items = { {18993, 25} },                                  gold =   7500 },
	[11] = { items = { {18993, 25}, {21975,  5} },                     gold =  60000 },
	[12] = { items = { {18993, 25}, {21975,  5}, {23508,  1} },        gold = 250000 },
}

-- Protection buffer so the apply handler can also pay the protection
-- fee (the "removecost" on <base> is 15000 across all tiers).
local PROTECTION_BUFFER = 20000

-- Generic fallback when the recipe id is not catalogued. 50 of three
-- common reagents + a large gold pile is enough to cover almost every
-- recipe in imbuements.xml.
local FALLBACK = {
	items = { {11444, 50}, {11484, 50}, { 9686, 50} },
	gold  = 500000,
}

local testGiveImbuementItem = TalkAction("/test_give_imbuement_item")

function testGiveImbuementItem.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local imbId = tonumber(param)
	local recipe
	if imbId and RECIPES[imbId] then
		recipe = RECIPES[imbId]
	else
		recipe = FALLBACK
	end

	for _, entry in ipairs(recipe.items) do
		player:addItem(entry[1], entry[2])
	end
	player:addMoney(recipe.gold + PROTECTION_BUFFER)

	player:sendTextMessage(MESSAGE_STATUS_CONSOLE_BLUE,
		"Imbuement reagents delivered for id " .. tostring(imbId or "nil") ..
		" (gold " .. (recipe.gold + PROTECTION_BUFFER) .. ").")

	return true
end

testGiveImbuementItem:separator(" ")
testGiveImbuementItem:groupType("gamemaster")
testGiveImbuementItem:register()
