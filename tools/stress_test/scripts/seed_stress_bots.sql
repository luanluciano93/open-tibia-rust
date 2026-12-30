-- seed_stress_bots.sql
--
-- Populates the database with N accounts + chars named `stress_bot_NNN`
-- used by the stress_test harness.
--
-- Idempotent: drops + recreates only the stress_bot_* rows.
--
-- Usage:
--   mysql -u root -p crystalserver < tools/stress_test/scripts/seed_stress_bots.sql
--
-- Generates 300 bots by default. To change the count, edit the WHILE loop
-- bound below.
--
-- Password = "test" → SHA1 = a94a8fe5ccb19ba61c4c0873d391e987982fbbd3
--
-- Character layout (knight, level 50):
--   - One shared account per bot (1-to-1) so logins don't clash
--   - Starting position: Thais temple center 32369,32241,7 (players scatter naturally)
--   - group_id=1 (normal) so rate limiters and game rules apply as for real players
--
-- WARNING: stress test chars are created with group_id=1 (normal), not GM.
-- This exercises the real rate limiter, walking speed checks, etc. — which
-- is what we want to stress-test. If your DB has the `accounts` column
-- `premdays`, we set it to 0 (free account) because that's the common case
-- for production load.

-- =============================================================================
-- Cleanup
-- =============================================================================

DELETE FROM players WHERE name LIKE 'stress\_bot\_%';
DELETE FROM accounts WHERE name LIKE 'stress\_bot\_%' OR email LIKE 'stress\_bot\_%@test.local';

-- =============================================================================
-- Bulk insert via stored procedure
-- =============================================================================

DROP PROCEDURE IF EXISTS seed_stress_bots;

DELIMITER //
CREATE PROCEDURE seed_stress_bots(IN n INT)
BEGIN
    DECLARE i INT DEFAULT 1;
    DECLARE acc_id BIGINT;
    DECLARE padded VARCHAR(16);

    WHILE i <= n DO
        SET padded = LPAD(i, 3, '0');

        INSERT INTO accounts (name, email, password, `type`, premdays, creation)
        VALUES (
            CONCAT('stress_bot_', padded),
            CONCAT('stress_bot_', padded, '@test.local'),
            'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3', -- SHA1("test")
            1,   -- normal (not GM)
            0,   -- no premium
            UNIX_TIMESTAMP()
        );
        SET acc_id = LAST_INSERT_ID();

        -- Scatter bots across a 15x20 area around Thais temple so they
        -- don't all spawn on the same tile.
        INSERT INTO players (
            name, group_id, account_id, level, vocation,
            health, healthmax, mana, manamax,
            lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
            posx, posy, posz, town_id,
            conditions, cap, sex, lastlogin,
            skill_fist, skill_club, skill_sword,
            skill_axe, skill_dist, skill_shielding, skill_fishing
        ) VALUES (
            CONCAT('stress_bot_', padded),
            1,              -- group 1: normal player
            acc_id,
            50,             -- level 50 — enough HP/mana to avoid insta-death
            4,              -- knight (robust vocation for melee stress)
            500, 500, 300, 300,
            78, 78, 78, 78, 128, 0,
            32359 + (i % 15),       -- posx spread 15 tiles wide
            32235 + ((i / 15) % 20), -- posy spread 20 tiles tall
            7,
            1,
            '', 800, 1, UNIX_TIMESTAMP(),
            10, 10, 10, 10, 10, 10, 10
        );

        SET i = i + 1;
    END WHILE;
END//
DELIMITER ;

-- Change the argument below to seed a different count (default 300).
CALL seed_stress_bots(300);

DROP PROCEDURE seed_stress_bots;

-- =============================================================================
-- Final check
-- =============================================================================
SELECT COUNT(*) AS stress_bots_created FROM players WHERE name LIKE 'stress\_bot\_%';
