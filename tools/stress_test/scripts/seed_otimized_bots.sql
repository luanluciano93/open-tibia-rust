-- ============================================================================
-- seed_otimized_bots.sql — Seed accounts for otimized-bot-stress
-- ============================================================================
-- Format: email = 0001@stressbot.com, password = SHA1("test1234")
-- Characters: "StressBot 1", "StressBot 2", ..., level 1000 EK
-- Spawn: Thais area (32369, 32241, 7) — near rotworms/trolls
--
-- Usage: mysql -u root -p crystalserver < tools/stress_test/scripts/seed_otimized_bots.sql
-- ============================================================================

-- SHA1("test1234") = 16d7a4fca7442dda3ad93c9a726597e4
-- Actually: SELECT SHA1('test1234') = '16d7a4fca7442dda3ad93c9a726597e4'
SET @PWD_HASH = SHA1('test1234');
SET @BOT_COUNT = 200;
SET @SPAWN_X = 32369;
SET @SPAWN_Y = 32241;
SET @SPAWN_Z = 7;

-- Cleanup existing
DELETE FROM player_items WHERE player_id IN (SELECT id FROM players WHERE name LIKE 'StressBot %');
DELETE FROM players WHERE name LIKE 'StressBot %';
DELETE FROM accounts WHERE email LIKE '%@stressbot.com';

SELECT CONCAT('Cleaned up existing StressBot rows') AS status;

-- Create accounts and players via procedure
DELIMITER //
DROP PROCEDURE IF EXISTS seed_stressbots//
CREATE PROCEDURE seed_stressbots()
BEGIN
    DECLARE i INT DEFAULT 1;
    DECLARE acct_id INT;
    DECLARE bot_name VARCHAR(64);
    DECLARE bot_email VARCHAR(64);
    DECLARE posx INT;
    DECLARE posy INT;

    WHILE i <= @BOT_COUNT DO
        SET bot_name = CONCAT('StressBot ', i);
        SET bot_email = CONCAT(LPAD(i, 4, '0'), '@stressbot.com');
        -- Scatter bots in a 20x20 grid around spawn point
        SET posx = @SPAWN_X + (i MOD 20) - 10;
        SET posy = @SPAWN_Y + (FLOOR(i / 20) MOD 20) - 10;

        INSERT INTO accounts (name, email, password, type, premdays, creation)
        VALUES (bot_email, bot_email, @PWD_HASH, 1, 365, UNIX_TIMESTAMP());
        SET acct_id = LAST_INSERT_ID();

        INSERT INTO players (
            name, group_id, account_id, level, vocation,
            experience, health, healthmax, mana, manamax,
            lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
            maglevel, skill_fist, skill_club, skill_sword, skill_axe,
            skill_dist, skill_shielding, skill_fishing,
            skill_critical_hit_chance, skill_critical_hit_damage,
            skill_life_leech_chance, skill_life_leech_amount,
            skill_mana_leech_chance, skill_mana_leech_amount,
            posx, posy, posz, cap, soul, sex, town_id,
            conditions, lastlogin, world_id
        ) VALUES (
            bot_name, 1, acct_id, 1000, 4,
            150881960800, 15065, 15065, 5000, 5000,
            116, 114, 95, 120, 128, 0,
            10, 50, 120, 120, 120,
            30, 110, 10,
            10, 50, 100, 5, 100, 3,
            posx, posy, @SPAWN_Z, 25270, 100, 1, 1,
            '', UNIX_TIMESTAMP(), 1
        );

        IF i MOD 50 = 0 THEN
            SELECT CONCAT('  ', i, '/', @BOT_COUNT, ' bots created...') AS progress;
        END IF;

        SET i = i + 1;
    END WHILE;
END//
DELIMITER ;

CALL seed_stressbots();
DROP PROCEDURE IF EXISTS seed_stressbots;

-- Equipment: Demon Helmet, MPA, Crystalline Axe, Prismatic Shield, Golden Legs, BoH, Backpack
INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 0, 1, 3387, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 0, 3, 2854, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 0, 4, 3366, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 0, 5, 16161, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 0, 6, 16116, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 0, 7, 3364, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 0, 8, 3079, 1, '' FROM players p WHERE p.name LIKE 'StressBot %';

-- Sub-backpacks for potions
INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 3, 0, 2854, 1, '' FROM players p WHERE p.name LIKE 'StressBot %'
UNION ALL
SELECT p.id, 3, 1, 2854, 1, '' FROM players p WHERE p.name LIKE 'StressBot %';

-- Supreme Health Potions (20 stacks x 100 in sub-bp 0)
INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 30, n.num, 23375, 100, ''
FROM players p
CROSS JOIN (
    SELECT 0 AS num UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4
    UNION SELECT 5 UNION SELECT 6 UNION SELECT 7 UNION SELECT 8 UNION SELECT 9
    UNION SELECT 10 UNION SELECT 11 UNION SELECT 12 UNION SELECT 13 UNION SELECT 14
    UNION SELECT 15 UNION SELECT 16 UNION SELECT 17 UNION SELECT 18 UNION SELECT 19
) n
WHERE p.name LIKE 'StressBot %';

-- Strong Mana Potions (20 stacks x 100 in sub-bp 1)
INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 31, n.num, 237, 100, ''
FROM players p
CROSS JOIN (
    SELECT 0 AS num UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4
    UNION SELECT 5 UNION SELECT 6 UNION SELECT 7 UNION SELECT 8 UNION SELECT 9
    UNION SELECT 10 UNION SELECT 11 UNION SELECT 12 UNION SELECT 13 UNION SELECT 14
    UNION SELECT 15 UNION SELECT 16 UNION SELECT 17 UNION SELECT 18 UNION SELECT 19
) n
WHERE p.name LIKE 'StressBot %';

-- Verification
SELECT '=== SUMMARY ===' AS info;
SELECT COUNT(*) AS total_accounts FROM accounts WHERE email LIKE '%@stressbot.com';
SELECT COUNT(*) AS total_players FROM players WHERE name LIKE 'StressBot %';
SELECT name, level, vocation, skill_axe, health, mana, posx, posy, posz
FROM players WHERE name LIKE 'StressBot %' ORDER BY id LIMIT 3;
