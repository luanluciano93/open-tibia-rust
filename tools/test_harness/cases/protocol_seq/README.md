# Protocol sequence cases

These YAMLs do not test WHETHER Rust sends the same packets as Canary —
that's what every other directory does. They test **in what ORDER**
those packets are emitted after a compound action.

Packet order matters because the Cipsoft client animates state changes
incrementally. Examples of client-visible bugs that only surface as
ordering violations:

- Mana bar updates BEFORE the cast effect plays → casting feels
  "laggy".
- Corpse appears BEFORE the dying effect plays → no death animation.
- Loot line appears BEFORE the corpse is placed → the client shows a
  loot message pointing at an empty tile for one frame.
- Inventory update arrives AFTER the stats packet → the client briefly
  shows the new attack value while the slot is still visually empty.

## Cases

| # | File | Action | Key ordering invariant |
|---|------|--------|------------------------|
| 01 | `01_cast_spell_sequence.yaml` | Cast `exori` adjacent to rat | say echo → cast effect → mana → exhaust → hit effect → damage text → target HP |
| 02 | `02_attack_monster_sequence.yaml` | Melee kill a rat | per-swing: effect → damage text → HP; on death: final HP → death effect → remove → corpse → loot |
| 03 | `03_use_item_sequence.yaml` | Drink small health potion | inventory remove → inventory add (vial) → heal effect → HP update → stats → text |
| 04 | `04_walk_npc_interaction.yaml` | Walk toward Quentin + "hi" | walk → map strip → our `hi` echo → NPC response |
| 05 | `05_equip_item_sequence.yaml` | Hotkey-equip a sword | source slot → target slot → skills → stats (→ light if applicable) |
| 06 | `06_mount_toggle_sequence.yaml` | Mount on → mount off | outfit → (light) → stats; reversed on dismount |
| 07 | `07_logout_sequence.yaml` | Ctrl+L logout | save/confirm → creature removal → EOF |

## How the harness verifies ordering

The golden recording captures every S2C packet in arrival order. The
comparator performs an ORDERED diff: identical packets in a DIFFERENT
order is still a DIVERGE. That means the goldens directly fail any
implementation that reorders emission.

### Handling noise

Some packets are inherently asynchronous (creature movement from other
monsters, periodic ping, viewport churn). The harness already noise-
filters these in `diff.rs`. When adding a new ordering test, verify
that no expected packet is on the noise list — otherwise the assertion
will silently weaken.

## How to expand

1. Pick an action that produces 3+ S2C packets (simple request/reply
   pairs are already covered elsewhere).
2. Write down the EXPECTED order in the YAML description. This is the
   spec: if the test later diverges, the description tells the next
   engineer what the invariant was.
3. Keep wait windows generous enough that the entire sequence lands
   before drain — truncation would be indistinguishable from
   reordering.
4. Avoid actions that spawn background effects (condition damage,
   regeneration ticks) during the wait window — they interleave with
   the packets of interest and pollute the golden.

## Relationship to existing cases

Many cases under `combat/`, `cosmetics/`, etc. already test the
content of these packet sets. `protocol_seq/` is intentionally
duplicative on content but narrower in purpose: only the ORDER matters.
Keep the scenarios minimal so the golden's size stays small and the
ordering invariant stays readable.

## What a diverge looks like

Typical failure output when ordering regresses:

```
--- golden   (canary)
+++ actual   (rust)
@@
 [2] 0x83  MagicEffect(pos=caster, id=12)
-[3] 0xA0  PlayerStats(mana=...)
-[4] 0xA3  PlayerConditions(exhaust=on)
+[3] 0xA3  PlayerConditions(exhaust=on)
+[4] 0xA0  PlayerStats(mana=...)
 [5] 0x83  MagicEffect(pos=target, id=3)
```

Same packets, different order → the client sees the exhaust flag before
the mana cost lands, which can produce a misleading "not enough mana"
message when the player retries. The YAML description tells you that
mana must precede exhaust and you can open `game.rs` / `combat_system.rs`
to find the swap.
