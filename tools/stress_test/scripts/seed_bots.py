#!/usr/bin/env python3
"""Seed stress_bot_* accounts + chars into the server MySQL database.

Reads MySQL credentials from config.lua, wipes any existing
`stress_bot_*` rows (idempotent), then bulk-inserts N bots using
pymysql.

Usage:
    python3 tools/stress_test/scripts/seed_bots.py --count 300
    python3 tools/stress_test/scripts/seed_bots.py --count 100 --config config.lua

Each bot:
  - account: name=stress_bot_NNN, email=stress_bot_NNN@test.local, password=sha1("test")
  - char:    same name, knight (voc 4), level 50, scattered around Thais temple

Password SHA1("test") = a94a8fe5ccb19ba61c4c0873d391e987982fbbd3
"""
import argparse
import hashlib
import re
import sys
import time
from pathlib import Path

try:
    import pymysql
except ImportError:
    print("ERROR: pymysql not installed. Run: pip install pymysql", file=sys.stderr)
    sys.exit(2)


def parse_config_lua(path: Path) -> dict:
    """Extract mysql* fields from config.lua."""
    text = path.read_text(encoding="utf-8", errors="ignore")
    cfg = {}
    for key in ("mysqlHost", "mysqlUser", "mysqlPass", "mysqlDatabase", "mysqlPort"):
        # match: key = "value"  OR  key = 1234
        m = re.search(rf'{key}\s*=\s*"([^"]*)"', text)
        if m:
            cfg[key] = m.group(1)
            continue
        m = re.search(rf'{key}\s*=\s*(\d+)', text)
        if m:
            cfg[key] = int(m.group(1))
    return cfg


def sha1_password(p: str) -> str:
    return hashlib.sha1(p.encode()).hexdigest()


def seed(conn, count: int, start_id: int = 1, password: str = "test") -> int:
    """Delete existing stress_bot_* rows and re-insert `count` fresh bots."""
    pwd_hash = sha1_password(password)
    now = int(time.time())

    with conn.cursor() as cur:
        print("Cleaning up existing stress_bot_* rows...")
        cur.execute("DELETE FROM players WHERE name LIKE 'stress\\_bot\\_%'")
        players_deleted = cur.rowcount
        cur.execute(
            "DELETE FROM accounts WHERE name LIKE 'stress\\_bot\\_%' "
            "OR email LIKE 'stress\\_bot\\_%@test.local'"
        )
        accounts_deleted = cur.rowcount
        print(f"  deleted: {accounts_deleted} accounts, {players_deleted} players")

        created = 0
        for i in range(start_id, start_id + count):
            padded = f"{i:03d}"
            name = f"stress_bot_{padded}"
            email = f"{name}@test.local"

            cur.execute(
                """INSERT INTO accounts
                   (name, email, password, type, premdays, creation)
                   VALUES (%s, %s, %s, %s, %s, %s)""",
                (name, email, pwd_hash, 1, 0, now),
            )
            account_id = cur.lastrowid

            posx = 32359 + (i % 15)
            posy = 32235 + ((i // 15) % 20)

            cur.execute(
                """INSERT INTO players
                   (name, group_id, account_id, level, vocation,
                    health, healthmax, mana, manamax,
                    lookbody, lookfeet, lookhead, looklegs, looktype, lookaddons,
                    posx, posy, posz, town_id,
                    conditions, cap, sex, lastlogin,
                    skill_fist, skill_club, skill_sword,
                    skill_axe, skill_dist, skill_shielding, skill_fishing,
                    world_id)
                   VALUES
                   (%s, %s, %s, %s, %s,
                    %s, %s, %s, %s,
                    %s, %s, %s, %s, %s, %s,
                    %s, %s, %s, %s,
                    %s, %s, %s, %s,
                    %s, %s, %s,
                    %s, %s, %s, %s,
                    %s)""",
                (
                    name, 1, account_id, 50, 4,
                    500, 500, 300, 300,
                    78, 78, 78, 78, 128, 0,
                    posx, posy, 7, 1,
                    b'', 800, 1, now,
                    10, 10, 10,
                    10, 10, 10, 10,
                    1,
                ),
            )
            created += 1
            if created % 50 == 0:
                print(f"  {created}/{count} bots inserted...")
                conn.commit()

    conn.commit()
    return created


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--count", type=int, default=300, help="Number of bots to create")
    parser.add_argument("--start-id", type=int, default=1, help="First bot id (default 1)")
    parser.add_argument("--password", default="test", help="Shared password (hashed SHA1)")
    parser.add_argument(
        "--config",
        type=Path,
        default=Path(__file__).resolve().parents[3] / "config.lua",
        help="Path to config.lua (auto-detected relative to this script)",
    )
    args = parser.parse_args()

    if not args.config.exists():
        print(f"ERROR: config.lua not found at {args.config}", file=sys.stderr)
        sys.exit(1)

    cfg = parse_config_lua(args.config)
    required = ("mysqlHost", "mysqlUser", "mysqlPass", "mysqlDatabase")
    missing = [k for k in required if k not in cfg]
    if missing:
        print(f"ERROR: missing {missing} in {args.config}", file=sys.stderr)
        sys.exit(1)

    print(f"Connecting to MySQL {cfg['mysqlHost']}:{cfg.get('mysqlPort', 3306)} "
          f"db={cfg['mysqlDatabase']} user={cfg['mysqlUser']}")

    conn = pymysql.connect(
        host=cfg["mysqlHost"],
        user=cfg["mysqlUser"],
        password=str(cfg["mysqlPass"]),
        database=cfg["mysqlDatabase"],
        port=int(cfg.get("mysqlPort", 3306)),
        charset="utf8mb4",
        autocommit=False,
    )

    try:
        created = seed(conn, args.count, args.start_id, args.password)
        print(f"\nDone: {created} bots created.")

        # Sanity check
        with conn.cursor() as cur:
            cur.execute("SELECT COUNT(*) FROM players WHERE name LIKE 'stress\\_bot\\_%'")
            total = cur.fetchone()[0]
            cur.execute("SELECT COUNT(*) FROM accounts WHERE name LIKE 'stress\\_bot\\_%'")
            total_acc = cur.fetchone()[0]
            print(f"DB now has {total_acc} accounts and {total} player chars matching stress_bot_%.")
    finally:
        conn.close()


if __name__ == "__main__":
    main()
