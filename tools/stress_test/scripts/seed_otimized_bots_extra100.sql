-- ============================================================================
-- seed_otimized_bots_extra100.sql — Add bots 201..300 (Fase 2 stress test)
-- ============================================================================
-- Idempotente: roda DELETE apenas para o range 201..300 antes de inserir.
-- NAO toca em StressBot 1..200 (soak em andamento).
--
-- Usage: mysql -u canary -pcanary canary < tools/stress_test/scripts/seed_otimized_bots_extra100.sql
-- ============================================================================

SET @PWD_HASH = SHA1('test1234');
SET @BOT_START = 201;
SET @BOT_END = 300;
SET @SPAWN_X = 32369;
SET @SPAWN_Y = 32241;
SET @SPAWN_Z = 7;

-- Cleanup apenas range 201..300 (preserva 1..200 do soak)
DELETE FROM player_items WHERE player_id IN (
    SELECT id FROM players p
    WHERE p.name LIKE 'StressBot %'
      AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
);
DELETE FROM players
WHERE name LIKE 'StressBot %'
  AND CAST(SUBSTRING(name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;
DELETE FROM accounts
WHERE email LIKE '%@stressbot.com'
  AND CAST(SUBSTRING_INDEX(email, '@', 1) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;

SELECT CONCAT('Cleaned bots ', @BOT_START, '..', @BOT_END) AS status;

DELIMITER //
DROP PROCEDURE IF EXISTS seed_stressbots_extra//
CREATE PROCEDURE seed_stressbots_extra()
BEGIN
    DECLARE i INT DEFAULT @BOT_START;
    DECLARE acct_id INT;
    DECLARE bot_name VARCHAR(64);
    DECLARE bot_email VARCHAR(64);
    DECLARE posx INT;
    DECLARE posy INT;

    WHILE i <= @BOT_END DO
        SET bot_name = CONCAT('StressBot ', i);
        SET bot_email = CONCAT(LPAD(i, 4, '0'), '@stressbot.com');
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
            '', UNIX_TIMESTAMP(), 0
        );

        IF i MOD 25 = 0 THEN
            SELECT CONCAT('  ', i, '/', @BOT_END, ' bots created...') AS progress;
        END IF;

        SET i = i + 1;
    END WHILE;
END//
DELIMITER ;

CALL seed_stressbots_extra();
DROP PROCEDURE IF EXISTS seed_stressbots_extra;

-- Equipment (igual aos primeiros 200)
INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 0, 1, 3387, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 0, 3, 2854, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 0, 4, 3366, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 0, 5, 16161, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 0, 6, 16116, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 0, 7, 3364, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 0, 8, 3079, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;

INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 3, 0, 2854, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END
UNION ALL
SELECT p.id, 3, 1, 2854, 1, '' FROM players p
  WHERE p.name LIKE 'StressBot %'
    AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;

INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 30, n.num, 23375, 100, ''
FROM players p
CROSS JOIN (
    SELECT 0 AS num UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4
    UNION SELECT 5 UNION SELECT 6 UNION SELECT 7 UNION SELECT 8 UNION SELECT 9
    UNION SELECT 10 UNION SELECT 11 UNION SELECT 12 UNION SELECT 13 UNION SELECT 14
    UNION SELECT 15 UNION SELECT 16 UNION SELECT 17 UNION SELECT 18 UNION SELECT 19
) n
WHERE p.name LIKE 'StressBot %'
  AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;

INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
SELECT p.id, 31, n.num, 237, 100, ''
FROM players p
CROSS JOIN (
    SELECT 0 AS num UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4
    UNION SELECT 5 UNION SELECT 6 UNION SELECT 7 UNION SELECT 8 UNION SELECT 9
    UNION SELECT 10 UNION SELECT 11 UNION SELECT 12 UNION SELECT 13 UNION SELECT 14
    UNION SELECT 15 UNION SELECT 16 UNION SELECT 17 UNION SELECT 18 UNION SELECT 19
) n
WHERE p.name LIKE 'StressBot %'
  AND CAST(SUBSTRING(p.name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;

SELECT '=== SUMMARY ===' AS info;
SELECT COUNT(*) AS total_extra_accounts FROM accounts
  WHERE email LIKE '%@stressbot.com'
    AND CAST(SUBSTRING_INDEX(email, '@', 1) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;
SELECT COUNT(*) AS total_extra_players FROM players
  WHERE name LIKE 'StressBot %'
    AND CAST(SUBSTRING(name, 11) AS UNSIGNED) BETWEEN @BOT_START AND @BOT_END;
SELECT COUNT(*) AS grand_total_players FROM players WHERE name LIKE 'StressBot %';
