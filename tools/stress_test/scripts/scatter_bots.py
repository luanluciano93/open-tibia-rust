#!/usr/bin/env python3
"""SQL that puts the bots of seed_stress_bots.sql among the monsters of the map.

    python3 scatter_bots.py ../../data-global/world/world-monster.xml 200 [seed] | mysql ...

The bots become strong enough to last. Run the bots with --hunt.
"""
import random
import sys
import xml.etree.ElementTree as ET

path, count = sys.argv[1], int(sys.argv[2])
places = []
for area in ET.parse(path).getroot():
    x, y, z = (int(area.get("center" + axis)) for axis in "xyz")
    places += [(x + int(m.get("x")), y + int(m.get("y")), z) for m in area]
random.seed(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
print("UPDATE players SET level = 400, health = 5000000, healthmax = 5000000, mana = 5000000, manamax = 5000000,"
      " skill_sword = 100, skill_shielding = 100 WHERE name LIKE 'stress\\_bot\\_%';")
for number, (x, y, z) in enumerate(random.sample(places, count), 1):
    print(f"UPDATE players SET posx = {x}, posy = {y}, posz = {z} WHERE name = 'stress_bot_{number:03}';")
