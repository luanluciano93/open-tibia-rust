"""Quick re-seed for test characters lost during sessao 37b investigation.

Idempotent. Creates accounts + chars with explicit values, no SET @vars
(those don't propagate cleanly across cursor.execute calls in pymysql even
with MULTI_STATEMENTS).

Run once after the live DB has lost the th_* test rows. Reproduces the
exact contents of seed_test_db.sql for the multi-conn test set.
"""
import os
import pymysql
import sys

SHA1_TEST = 'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3'

ACCOUNTS = [
    ('th_testbot',     'th_testbot@test.local'),
    ('th_hunter',      'th_hunter@test.local'),
    ('th_chatter',     'th_chatter@test.local'),
    ('th_combat',      'th_combat@test.local'),
    ('th_item_tester', 'th_item_tester@test.local'),
]

# (char_name, account_name_to_link, posx)
# Each multi_conn pair char (chatter/combat/hunter/item_tester) gets a
# dedicated account so two chars can be logged in simultaneously without
# tripping Canary's duplicate-login check on a shared account.
# th_walker + th_door_user share th_testbot since they never appear together.
CHARS = [
    ('th_walker',      'th_testbot',     32369),
    ('th_door_user',   'th_testbot',     32370),
    ('th_item_tester', 'th_item_tester', 32371),
    ('th_chatter',     'th_chatter',     32372),
    ('th_combat',      'th_combat',      32373),
    ('th_hunter',      'th_hunter',      32374),
]


def reseed(conn):
    cur = conn.cursor()

    # Cleanup any lingering rows.
    cur.execute("DELETE FROM player_items WHERE player_id IN (SELECT id FROM players WHERE name LIKE 'th_%')")
    cur.execute("DELETE FROM guild_membership WHERE player_id IN (SELECT id FROM players WHERE name LIKE 'th_%')")
    cur.execute("DELETE FROM players WHERE name LIKE 'th_%'")
    cur.execute("DELETE FROM accounts WHERE name LIKE 'th_%' OR email LIKE 'th_%@test.local'")

    # Insert accounts, capture ids in dict.
    acc_ids = {}
    for name, email in ACCOUNTS:
        cur.execute(
            "INSERT INTO accounts (name, email, password, `type`, premdays, creation) "
            "VALUES (%s, %s, %s, 5, 999, UNIX_TIMESTAMP())",
            (name, email, SHA1_TEST),
        )
        acc_ids[name] = cur.lastrowid

    # Insert characters.
    char_ids = {}
    for name, acc_name, posx in CHARS:
        cur.execute(
            "INSERT INTO players ("
            "  name, group_id, account_id, level, vocation, "
            "  health, healthmax, mana, manamax, "
            "  lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons, "
            "  posx, posy, posz, town_id, "
            "  conditions, cap, sex, lastlogin, "
            "  skill_fist, skill_club, skill_sword, skill_axe, skill_dist, skill_shielding, skill_fishing, "
            "  world_id"
            ") VALUES ("
            "  %s, 6, %s, 100, 4, "
            "  500, 500, 500, 500, "
            "  78, 78, 78, 78, 128, 0, "
            "  %s, 32241, 7, 1, "
            "  '', 1000, 1, UNIX_TIMESTAMP(), "
            "  10, 10, 10, 10, 10, 10, 10, "
            "  1)",
            (name, acc_ids[acc_name], posx),
        )
        char_ids[name] = cur.lastrowid

    # Inventory for th_item_tester (matches /test_reset_inventory.lua).
    iid = char_ids['th_item_tester']
    cur.execute(
        "INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes) VALUES "
        "(%s, 0, 3, 1988, 1, ''), (%s, 0, 6, 2376, 1, '')",
        (iid, iid),
    )

    # Commit players + accounts before attempting guild seed; if guilds fail
    # we still want the test characters intact for everything else.
    conn.commit()

    # Test guilds for cases 11-13 (sessao 37b). Wrapped in its own try so a
    # FK/UNIQUE collision doesn't roll back the player rows.
    walker_id = char_ids['th_walker']
    combat_id = char_ids['th_combat']
    try:
        cur.execute("DELETE FROM guild_membership WHERE guild_id IN (100, 101)")
        cur.execute("DELETE FROM guilds WHERE id IN (100, 101)")
        cur.execute(
            "INSERT INTO guilds (id, level, name, ownerid, creationdata, motd, world_id) VALUES "
            "(100, 1, 'TH Test Alpha', %s, UNIX_TIMESTAMP(), 'test guild alpha', 1), "
            "(101, 1, 'TH Test Beta',  %s, UNIX_TIMESTAMP(), 'test guild beta',  1)",
            (walker_id, combat_id),
        )
        cur.execute("SELECT id FROM guild_ranks WHERE guild_id = 100 AND level = 3 LIMIT 1")
        alpha_row = cur.fetchone()
        cur.execute("SELECT id FROM guild_ranks WHERE guild_id = 101 AND level = 3 LIMIT 1")
        beta_row = cur.fetchone()
        if alpha_row and beta_row:
            cur.execute(
                "INSERT INTO guild_membership (player_id, guild_id, rank_id, nick) VALUES "
                "(%s, 100, %s, ''), (%s, 101, %s, '')",
                (walker_id, alpha_row[0], combat_id, beta_row[0]),
            )
        conn.commit()
        print("guilds seeded OK")
    except Exception as e:
        print(f"guild seed failed (chars still seeded): {e}")
        conn.rollback()

    return char_ids


if __name__ == '__main__':
    conn = pymysql.connect(
        host=os.environ.get('MYSQL_HOST', '127.0.0.1'),
        user=os.environ.get('MYSQL_USER', 'root'),
        password=os.environ.get('MYSQL_PASSWORD', ''),
        database=os.environ.get('MYSQL_DATABASE', 'canary'),
        port=int(os.environ.get('MYSQL_PORT', '3306')),
    )
    try:
        ids = reseed(conn)
        print(f"reseed OK: {len(ids)} chars")
        cur = conn.cursor()
        cur.execute("SELECT id, name FROM players WHERE name LIKE 'th_%' ORDER BY name")
        for r in cur.fetchall():
            print(f"  {r}")
        cur.execute("SELECT id, name, ownerid FROM guilds WHERE id IN (100, 101)")
        for r in cur.fetchall():
            print(f"  guild: {r}")
    finally:
        conn.close()
