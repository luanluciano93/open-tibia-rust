-- seed_test_db.sql
--
-- Populates the database with a deterministic set of test accounts and characters
-- used by the integration test harness.
--
-- Runs idempotently: safe to execute multiple times. Drops + recreates only the
-- test rows (identified by name prefix `th_`).
--
-- Usage (RUN ONCE, on your existing DB):
--   mysql -u root -p <your_db_name> < scripts/seed_test_db.sql
--
-- IMPORTANT: record (Canary) and replay (Rust) never run at the same time, so
-- they can share the same database, same port, same Znote. Just make sure only
-- ONE server is up when you're using the harness. The `run.sh` helper automates
-- this (kills the other server before starting record/replay).
--
-- Password = "test" → SHA1 = a94a8fe5ccb19ba61c4c0873d391e987982fbbd3

-- =============================================================================
-- Cleanup: remove any stale test rows (re-seed)
-- =============================================================================

DELETE FROM players WHERE name LIKE 'th\_%';
DELETE FROM accounts WHERE name LIKE 'th\_%' OR email LIKE 'th\_%@test.local';
-- Note: multi-conn tests need SEPARATE accounts so two chars can log in at
-- the same time (Canary blocks 2 chars from ONE account via duplicate-login
-- check). `th_hunter` gets its own account below; other chars share
-- `th_testbot@test.local` when only a single char is active at a time.

-- =============================================================================
-- Test account
-- =============================================================================
-- Single shared account for all test chars. Password = "test" (hashed).
-- SHA1("test") = a94a8fe5ccb19ba61c4c0873d391e987982fbbd3
-- For Canary's argon2 we'd need a hashed value — adjust to your server's format.
-- For the Rust server with argon2 support, regenerate the hash once.

INSERT INTO accounts (name, email, password, `type`, premdays, creation)
VALUES (
    'th_testbot',
    'th_testbot@test.local',
    'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3', -- SHA1("test") — change for argon2 if needed
    5,   -- GM type (bypasses many restrictions)
    999, -- premium days
    UNIX_TIMESTAMP()
);

SET @account_id = LAST_INSERT_ID();

-- =============================================================================
-- Test characters
-- =============================================================================
-- Each character is used by a specific test case. Names are prefixed with `th_`
-- so they can be cleaned up by the DELETE at the top.
--
-- Positions are chosen within the OTServBR-Global map where terrain is:
-- - simple (no complex floor geometry)
-- - isolated (no nearby spawns that could interfere)
-- - accessible to all tests (we can teleport chars between cases)
--
-- Starting town: Thais temple (32369, 32241, 7) — safe area, flat terrain
-- Test chars spawn 1 tile apart so they can all log in without colliding.

-- Minimal template for each character
-- Fields: name, group_id (1=normal, 6=god), account_id, level, vocation,
--         health, mana, lookbody/legs/head/feet/type/addons, position, town

-- Character: th_walker
-- Purpose: tests that only involve walking/movement (no items needed)
INSERT INTO players (
    name, group_id, account_id, level, vocation,
    health, healthmax, mana, manamax,
    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
    posx, posy, posz, town_id,
    conditions, cap, sex, lastlogin, skill_fist, skill_club, skill_sword,
    skill_axe, skill_dist, skill_shielding, skill_fishing,
    world_id
) VALUES (
    'th_walker', 6, @account_id, 100, 4,
    500, 500, 500, 500,
    78, 78, 78, 78, 128, 0,
    32369, 32241, 7, 1,
    '', 1000, 1, UNIX_TIMESTAMP(), 10, 10, 10,
    10, 10, 10, 10,
    0
);

-- Character: th_door_user
-- Purpose: door interaction tests (positioned adjacent to a known test door)
INSERT INTO players (
    name, group_id, account_id, level, vocation,
    health, healthmax, mana, manamax,
    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
    posx, posy, posz, town_id,
    conditions, cap, sex, lastlogin, skill_fist, skill_club, skill_sword,
    skill_axe, skill_dist, skill_shielding, skill_fishing,
    world_id
) VALUES (
    'th_door_user', 6, @account_id, 100, 4,
    500, 500, 500, 500,
    78, 78, 78, 78, 128, 0,
    32370, 32241, 7, 1,
    '', 1000, 1, UNIX_TIMESTAMP(), 10, 10, 10,
    10, 10, 10, 10,
    0
);

-- Character: th_item_tester
-- Purpose: item use/move/equip/drop tests (starts with a small inventory)
INSERT INTO players (
    name, group_id, account_id, level, vocation,
    health, healthmax, mana, manamax,
    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
    posx, posy, posz, town_id,
    conditions, cap, sex, lastlogin, skill_fist, skill_club, skill_sword,
    skill_axe, skill_dist, skill_shielding, skill_fishing,
    world_id
) VALUES (
    'th_item_tester', 6, @account_id, 100, 4,
    500, 500, 500, 500,
    78, 78, 78, 78, 128, 0,
    32371, 32241, 7, 1,
    '', 1000, 1, UNIX_TIMESTAMP(), 10, 10, 10,
    10, 10, 10, 10,
    0
);

-- Character: th_chatter
-- Purpose: chat and channel tests
INSERT INTO players (
    name, group_id, account_id, level, vocation,
    health, healthmax, mana, manamax,
    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
    posx, posy, posz, town_id,
    conditions, cap, sex, lastlogin, skill_fist, skill_club, skill_sword,
    skill_axe, skill_dist, skill_shielding, skill_fishing,
    world_id
) VALUES (
    'th_chatter', 6, @account_id, 100, 4,
    500, 500, 500, 500,
    78, 78, 78, 78, 128, 0,
    32372, 32241, 7, 1,
    '', 1000, 1, UNIX_TIMESTAMP(), 10, 10, 10,
    10, 10, 10, 10,
    0
);

-- Character: th_combat
-- Purpose: combat tests against monsters (spawned via script)
INSERT INTO players (
    name, group_id, account_id, level, vocation,
    health, healthmax, mana, manamax,
    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
    posx, posy, posz, town_id,
    conditions, cap, sex, lastlogin, skill_fist, skill_club, skill_sword,
    skill_axe, skill_dist, skill_shielding, skill_fishing,
    world_id
) VALUES (
    'th_combat', 6, @account_id, 100, 4,
    500, 500, 500, 500,
    78, 78, 78, 78, 128, 0,
    32373, 32241, 7, 1,
    '', 1000, 1, UNIX_TIMESTAMP(), 10, 10, 10,
    10, 10, 10, 10,
    0
);

-- Character: th_hunter
-- Purpose: multi-connection tests (party invite/join/leave, trade, guild, PMs).
-- Lives on a SEPARATE account (th_hunter@test.local) so a YAML can drive
-- both th_hunter and th_walker logged in simultaneously on distinct sessions.
INSERT INTO accounts (name, email, password, `type`, premdays, creation)
VALUES (
    'th_hunter',
    'th_hunter@test.local',
    'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3', -- SHA1("test")
    5,
    999,
    UNIX_TIMESTAMP()
);
SET @hunter_account_id = LAST_INSERT_ID();

INSERT INTO players (
    name, group_id, account_id, level, vocation,
    health, healthmax, mana, manamax,
    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
    posx, posy, posz, town_id,
    conditions, cap, sex, lastlogin, skill_fist, skill_club, skill_sword,
    skill_axe, skill_dist, skill_shielding, skill_fishing,
    world_id
) VALUES (
    'th_hunter', 6, @hunter_account_id, 100, 4,
    500, 500, 500, 500,
    78, 78, 78, 78, 128, 0,
    32374, 32241, 7, 1,
    '', 1000, 1, UNIX_TIMESTAMP(), 10, 10, 10,
    10, 10, 10, 10,
    0
);

-- =============================================================================
-- Extra dedicated accounts for multi-connection tests (chatter, combat)
-- =============================================================================
-- Canary blocks 2 chars logging in on the same account (duplicate-login).
-- Cases 14/15 pair th_chatter with th_walker, and case 16 pairs th_combat
-- with th_hunter. We need SEPARATE accounts per pair. We create parallel
-- account rows for th_chatter and th_combat (their original records on
-- th_testbot are kept so single-conn cases with those chars keep working
-- — the character rows just point to the new account_id).

-- Dedicated account: th_chatter@test.local
INSERT INTO accounts (name, email, password, `type`, premdays, creation)
VALUES (
    'th_chatter',
    'th_chatter@test.local',
    'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3', -- SHA1("test")
    5,
    999,
    UNIX_TIMESTAMP()
);
SET @chatter_account_id = LAST_INSERT_ID();
-- Repoint th_chatter to its own account (was th_testbot's).
UPDATE players SET account_id = @chatter_account_id WHERE name = 'th_chatter';

-- Dedicated account: th_combat@test.local
INSERT INTO accounts (name, email, password, `type`, premdays, creation)
VALUES (
    'th_combat',
    'th_combat@test.local',
    'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3', -- SHA1("test")
    5,
    999,
    UNIX_TIMESTAMP()
);
SET @combat_account_id = LAST_INSERT_ID();
UPDATE players SET account_id = @combat_account_id WHERE name = 'th_combat';

-- =============================================================================
-- Seed inventory for th_item_tester
-- =============================================================================
-- Seed alinhado com `/test_reset_inventory.lua` (data/scripts/talkactions/gm/).
-- A talkaction e idempotente: se o slot ja tem o item esperado, NAO emite
-- 0x79/0x78 — comportamento que casa com o golden do Canary (0 packets).
--
-- Itens seedados (combinando com as SKIP_IF_MATCH entries do Lua):
--   * brown backpack (1988) no slot CONST_SLOT_BACKPACK (3)
--   * sword (2376)          no slot CONST_SLOT_LEFT (6)
--
-- Sem esses itens pre-seedados, a primeira chamada de /test_reset_inventory
-- emite 0x78 (add) — Canary tambem emite isso silenciosamente, mas timing
-- nao-determinism no capture window gera DIVERGE. Com o seed alinhado ao
-- estado pos-reset, zero packets em ambos os lados.
SET @iid := (SELECT id FROM players WHERE name = 'th_item_tester');
DELETE FROM player_items WHERE player_id = @iid;
INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes) VALUES
    (@iid, 0, 3, 1988, 1, ''),
    (@iid, 0, 6, 2376, 1, '');

-- =============================================================================
-- Test guilds for multi_conn cases 11/12/13 (sessao 37b)
-- =============================================================================
-- Provides two pre-seeded guilds so /invite_to_guild, /promote_guild_member,
-- and /declare_guild_war drive happy paths instead of MESSAGE_FAILURE.
--
-- Guild assignments:
--   100 "TH Test Alpha" -> th_walker (leader)
--   101 "TH Test Beta"  -> th_combat (leader)
-- th_hunter is initially un-affiliated (the invite target for case 11).
--
-- The trigger `oncreate_guilds` (schema.sql:422) auto-creates 3 ranks per
-- guild on INSERT (Leader=3, Vice-Leader=2, Member=1). Membership is wired
-- after that trigger fires.

SET @walker_player_id = (SELECT id FROM players WHERE name = 'th_walker' LIMIT 1);
SET @combat_player_id = (SELECT id FROM players WHERE name = 'th_combat' LIMIT 1);

-- Re-seeding is idempotent: drop stale state first.
DELETE FROM `guild_membership` WHERE player_id IN (@walker_player_id, @combat_player_id);
DELETE FROM `guilds` WHERE id IN (100, 101);

-- world_id is required on the OTServBR-Global schema (NOT NULL, no default).
INSERT INTO `guilds` (`id`, `level`, `name`, `ownerid`, `creationdata`, `motd`, `world_id`)
VALUES
    (100, 1, 'TH Test Alpha', @walker_player_id, UNIX_TIMESTAMP(), 'test guild alpha', 0),
    (101, 1, 'TH Test Beta',  @combat_player_id, UNIX_TIMESTAMP(), 'test guild beta',  0);

-- The trigger auto-populated 3 ranks per guild; pull each leader rank id.
SET @rank_alpha_leader = (SELECT id FROM guild_ranks WHERE guild_id = 100 AND level = 3 LIMIT 1);
SET @rank_beta_leader  = (SELECT id FROM guild_ranks WHERE guild_id = 101 AND level = 3 LIMIT 1);

INSERT INTO `guild_membership` (`player_id`, `guild_id`, `rank_id`, `nick`)
VALUES
    (@walker_player_id, 100, @rank_alpha_leader, ''),
    (@combat_player_id, 101, @rank_beta_leader,  '');

-- =============================================================================
-- Final check
-- =============================================================================
SELECT id, name, posx, posy, posz, level, vocation FROM players WHERE name LIKE 'th\_%';
SELECT g.id, g.name, p.name AS owner FROM guilds g JOIN players p ON p.id = g.ownerid WHERE g.id IN (100, 101);
