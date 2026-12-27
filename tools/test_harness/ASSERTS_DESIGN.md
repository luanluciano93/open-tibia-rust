# Opt-in Asserts Design for `test_harness`

This document specifies a docs-only design for per-test, opt-in packet asserts in the YAML script schema. The goal is to let combat-oriented cases validate opcodes such as `0x83`, `0x8C`, and `0x84` without regressing the stability of walk / inventory / ambient-world cases that currently depend on global background-noise filtering.

Important note about the current tree:

- `diff.rs` already documents the exact extension this design proposes.
- The current `matches!` list in `is_background_noise()` definitely filters `0x8C` and `0x84`.
- The surrounding comment also treats `0x83` as part of the same noise bucket, but the code does not currently include `0x83` in the `matches!` arm. The design below still covers `0x83`, because combat and potion-style tests need the same opt-in mechanism there.
- `require_opcodes` in this design is defined over the S2C streams that are diffed. It is not a C2S assertion facility.

## 1. Problem

The current conflict is structural:

- `tools/test_harness/src/diff.rs` applies `is_background_noise(opcode)` globally while building every `NormalizedStream`.
- That global filter exists for a good reason: walk tests and other "ambient world" tests flap if the diff sees monster churn, spontaneous tile updates, health ticks, animated text, or other server-side noise not causally tied to the action under test.
- But the same global filter is too blunt for combat tests, where those packets are not noise at all; they are the behavior being validated.

Today that means the harness is forced into an impossible compromise:

- Walk / inventory / simple interaction cases want `0x83` / `0x8C` / `0x84` hidden so nearby monsters do not make the diff unstable.
- Combat / healing / spell cases want those exact opcodes visible, because the correct burst is "effect + damage / health change + follow-up packet(s)".

`cases/02_walk_north.yaml` is the stable-case example. It only wants to verify the movement response. If nearby creatures tick while the player walks, `0x6A` / `0x8C` / `0x84` style traffic should stay invisible to the diff.

`cases/combat/01_attack_melee_kill.yaml` is the opposite example. Its own description says it is intended to capture "the first melee hit / kill burst". For a meaningful combat golden, the harness should be able to see a burst like:

- `0x83` magic effect
- `0x84` animated damage text
- later combat-related packets such as `0xA3` / `0xAA`

The exact labels of the trailing opcodes are less important than the shape of the problem: the front of the burst is where the hit is proven, and that is the part the global noise filter is currently hiding.

So the failure mode is:

- global filtering keeps walk tests stable
- the same filtering makes combat tests under-specified
- the harness can still report MATCH even when it never validated the combat-significant packets

This violates the README rule that MATCH must reflect a real exercised condition, not a coincidental one.

## 2. Proposed YAML Schema

Add an optional top-level `asserts` block to `Script`:

```yaml
name: attack_melee_kill
character: th_combat
start_at: [32369, 32241, 7]

# NEW: per-test override of background-noise filtering
asserts:
  require_opcodes: [0x83, 0x84]
  ignore_opcodes: [0xEF]
  clear_default_filter: false

actions:
  - type: attack
    creature_id: 900001
```

### Field semantics

`asserts`:

- Optional.
- Omitted means current behavior remains exactly as-is.

`require_opcodes`:

- Optional list of S2C opcodes that must appear in both compared streams after assert-aware filtering.
- If an opcode in this list is absent from Canary's response stream, the case should DIVERGE because the golden did not actually exercise what the YAML claims to assert.
- If an opcode in this list is absent from Rust's response stream, the case should DIVERGE because Rust failed to reproduce a required behavior.
- Presence means "at least one occurrence" in v1.
- Any opcode listed here must override the default background-noise filter; otherwise the feature is useless for combat.

`ignore_opcodes`:

- Optional list of additional S2C opcodes to drop for this case only.
- This extends the default `is_background_noise` list.
- It is intended for very targeted per-case suppression, not for replacing the default filter wholesale.

`clear_default_filter`:

- Optional boolean, default `false`.
- When `true`, disables the built-in background-noise filter for this case.
- This is the escape hatch for packet-audit cases that want the full burst.
- It should be rare, because it intentionally re-opens the door to flapping packets.

### Precedence rules

Recommended precedence:

1. `require_opcodes` wins over everything else.
2. `ignore_opcodes` applies next.
3. `clear_default_filter: true` disables the built-in filter list.
4. Otherwise use the current built-in `is_background_noise` list.

That yields the intended behavior:

```rust
should_filter(opcode, asserts):
    if opcode in asserts.require_opcodes:
        return false
    if opcode in asserts.ignore_opcodes:
        return true
    if asserts.clear_default_filter:
        return false
    return default_is_background_noise(opcode)
```

This makes the three knobs composable:

- "Keep defaults, but require combat packets" -> use `require_opcodes`
- "Keep defaults, but drop one more noisy packet" -> use `ignore_opcodes`
- "Show me everything except a tiny local ignore list" -> use `clear_default_filter: true` plus `ignore_opcodes`

## 3. Necessary Code Changes

### 3a. `tools/test_harness/src/action.rs`

What changes:

- Add `pub asserts: Option<AssertSpec>` to `Script`.
- Add a new `AssertSpec` type that deserializes from YAML.
- Keep `Script::from_yaml()` unchanged apart from the new schema being accepted.

Recommended Rust shape:

- `Script.asserts` should be `Option<AssertSpec>`.
- Inside `AssertSpec`, prefer concrete defaulted fields rather than nested `Option<Vec<u8>>`, because YAML-optional plus `#[serde(default)]` is simpler to consume at runtime.

Pseudocode:

```rust
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AssertSpec {
    #[serde(default)]
    pub require_opcodes: Vec<u8>,

    #[serde(default)]
    pub ignore_opcodes: Vec<u8>,

    #[serde(default)]
    pub clear_default_filter: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Script {
    pub name: String,

    #[serde(default)]
    pub description: String,

    #[serde(default)]
    pub character: Option<String>,

    #[serde(default)]
    pub start_at: Option<[u16; 3]>,

    #[serde(default)]
    pub asserts: Option<AssertSpec>,

    pub actions: Vec<Action>,
}
```

Optional follow-up helper methods:

```rust
impl AssertSpec {
    pub fn requires(&self, opcode: u8) -> bool {
        self.require_opcodes.contains(&opcode)
    }

    pub fn ignores(&self, opcode: u8) -> bool {
        self.ignore_opcodes.contains(&opcode)
    }
}
```

### 3b. `tools/test_harness/src/diff.rs`

What changes:

- Split the current "default noise list" from the per-test decision logic.
- Change `is_background_noise(opcode)` into an assert-aware decision function.
- Change `NormalizedStream::from_packets()` to accept the script's `AssertSpec`.

Recommended shape:

- Keep one helper that expresses today's global default list.
- Add a second helper that applies `AssertSpec` precedence on top.

Pseudocode:

```rust
use crate::action::AssertSpec;

fn default_is_background_noise(opcode: u8) -> bool {
    matches!(
        opcode,
        0x82 | 0x8D | 0xEF
        | 0x6A | 0x6B | 0x6C
        | 0x8C | 0x8E | 0x8F | 0x90 | 0x91 | 0x92 | 0x93 | 0x94 | 0x95
        | 0x83 | 0x84
    )
}

fn is_background_noise(opcode: u8, asserts: Option<&AssertSpec>) -> bool {
    if let Some(asserts) = asserts {
        if asserts.require_opcodes.contains(&opcode) {
            return false;
        }
        if asserts.ignore_opcodes.contains(&opcode) {
            return true;
        }
        if asserts.clear_default_filter {
            return false;
        }
    }

    default_is_background_noise(opcode)
}

impl NormalizedStream {
    pub fn from_packets(packets: &[ServerPacket], asserts: Option<&AssertSpec>) -> Self {
        let mut bytes = Vec::new();
        let mut packet_offsets = Vec::with_capacity(packets.len() + 1);
        let mut opcodes = Vec::with_capacity(packets.len());

        for pkt in packets {
            let opcode = pkt.opcode();
            if is_background_noise(opcode, asserts) {
                continue;
            }

            packet_offsets.push(bytes.len());
            opcodes.push(opcode);
            bytes.extend_from_slice(&normalize_packet(&pkt.bytes));
        }

        packet_offsets.push(bytes.len());
        Self { bytes, packet_offsets, opcodes }
    }
}
```

Important implementation note:

- The current code/comment mismatch around `0x83` must be reconciled here.
- If the intended default policy is "combat effects are noise unless a test opts in", then `0x83` should join the default filter list at the same time this assert-aware wrapper is added.
- If the team decides not to filter `0x83` by default after all, then the comment should be corrected, but `require_opcodes` should still support `0x83` as an explicit presence assertion.

### 3c. `tools/test_harness/src/main.rs` (`run_replay`)

What changes:

- Thread `script.asserts.as_ref()` into stream construction.
- Keep `diff()` focused on byte comparison.
- Add a post-diff "required opcode presence" validation step.
- Treat missing required opcodes as DIVERGE, not just WARN, because the case failed to exercise or reproduce the claimed behavior.

Recommended flow:

1. Build both normalized streams with assert-aware filtering.
2. Run byte diff exactly as today.
3. Independently validate `require_opcodes`.
4. If either check fails, report divergence.

Pseudocode:

```rust
fn validate_required_opcodes(
    asserts: Option<&AssertSpec>,
    canary: &NormalizedStream,
    rust: &NormalizedStream,
) -> Vec<(u8, bool, bool)> {
    let Some(asserts) = asserts else {
        return Vec::new();
    };

    let mut missing = Vec::new();

    for &opcode in &asserts.require_opcodes {
        let in_canary = canary.opcodes.contains(&opcode);
        let in_rust = rust.opcodes.contains(&opcode);

        if !in_canary || !in_rust {
            missing.push((opcode, in_canary, in_rust));
        }
    }

    missing
}

async fn run_replay(args: ReplayArgs) -> Result<()> {
    let script = load_script(&args.script)?;
    let asserts = script.asserts.as_ref();

    // ... existing setup omitted ...

    for (idx, act) in script.actions.iter().enumerate() {
        // ... send action, collect packets ...

        let rust_stream = NormalizedStream::from_packets(&packets, asserts);
        let canary_stream = stream_from_golden(&golden_record.response_packets, asserts);

        let diff_result = diff(&canary_stream, &rust_stream);
        let missing_required = validate_required_opcodes(asserts, &canary_stream, &rust_stream);

        let diff_failed = !matches!(diff_result, DiffResult::Match);
        let require_failed = !missing_required.is_empty();

        if diff_failed || require_failed {
            total_divergences += 1;

            if diff_failed {
                error!("{}", format_report(&desc, &canary_stream, &rust_stream, &diff_result));
            }

            if require_failed {
                error!("{}", format_required_opcode_report(&desc, &missing_required));
            }

            if !args.continue_on_diff {
                std::process::exit(2);
            }

            continue;
        }

        info!("match");
    }

    Ok(())
}
```

Recommended semantics for missing required opcodes:

- Missing in Canary stream: DIVERGE. The golden did not actually cover the asserted behavior, so the case is invalid or needs re-recording / promotion.
- Missing in Rust stream: DIVERGE. Rust failed to reproduce a required packet.
- A WARN-only policy is too weak for replay mode because it lets false-positive MATCH survive.

No golden format change is required:

- `GoldenPacket` already stores normalized but unfiltered packet bytes.
- `stream_from_golden()` already rebuilds a stream from those stored packets at replay time.
- That means existing goldens can immediately benefit from assert-aware filtering and required-opcode checks.

### 3d. Should `NormalizedStream::from_packets()` accept an extra parameter?

Decision: yes. Pass `AssertSpec` down into `NormalizedStream::from_packets()` and into `stream_from_golden()`. Do not move filtering into `diff()`.

Why this is the cleaner design:

- `NormalizedStream` owns the filtered byte stream, packet boundaries, and opcode list. Those three pieces must stay in sync.
- If filtering moved into `diff()`, it would either:
  - need to rebuild a second filtered stream internally, duplicating stream-construction logic, or
  - compare filtered bytes against stale `packet_offsets` / `opcodes`, which would make reports misleading.
- `main.rs` already has the natural place to pass per-script config into both sides of stream construction.

Recommended helper signature changes:

```rust
impl NormalizedStream {
    pub fn from_packets(
        packets: &[ServerPacket],
        asserts: Option<&AssertSpec>,
    ) -> Self
}

fn stream_from_golden(
    packets: &[GoldenPacket],
    asserts: Option<&AssertSpec>,
) -> NormalizedStream {
    let synthetic = packets
        .iter()
        .map(|p| ServerPacket {
            bytes: p.bytes.clone(),
            recv_instant_ms: 0,
        })
        .collect::<Vec<_>>();

    NormalizedStream::from_packets(&synthetic, asserts)
}
```

Net effect:

- `diff()` remains a pure "compare two already-shaped streams" function.
- All filter policy stays centralized in one place.
- `require_opcodes` can be checked directly against `NormalizedStream.opcodes`, which now reflects the same per-test filter policy on both sides.

## 4. Migration

Do not blanket-add asserts to every case in `cases/combat/`.

Only tests whose purpose is "verify hit / effect / damage / corpse-appearance / specific reply frame" should opt in. Target-selection-only cases such as `combat/03_follow_creature.yaml`, `combat/04_cancel_attack.yaml`, `combat/09_fight_mode_cycle.yaml`, or `combat/10_change_chase_mode.yaml` do not gain much from a damage-effect assert and may become noisier for no benefit.

### Immediate, low-risk candidates

These cases already describe a response whose meaning depends on the currently-hidden packet class.

`tools/test_harness/cases/combat/01_attack_melee_kill.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x83, 0x84]

actions:
```

`tools/test_harness/cases/combat/02_attack_distance.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x83, 0x84]

actions:
```

`tools/test_harness/cases/combat/05_spell_exori_instant.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x83, 0x84]

actions:
```

`tools/test_harness/cases/combat/07_spell_sd_rune_self.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x83, 0x84]

actions:
```

`tools/test_harness/cases/39_use_health_potion_self.yaml`

```yaml
character: th_item_tester
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x83]

actions:
```

Why this one is a good fit:

- its own description explicitly expects `0x83 MagicEffect`
- without an assert, the case can still MATCH while never proving the heal effect happened

### Promotion candidates that intentionally force stronger coverage

These are good candidates if the team wants to promote the case from "command accepted" to "specific reply frame definitely appeared".

`tools/test_harness/cases/death_pvp/12_quick_loot_single_corpse.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x6A]

actions:
```

`tools/test_harness/cases/death_pvp/13_quick_loot_all_nearby.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0x6A]

actions:
```

Important caveat for both quick-loot cases:

- `require_opcodes: [0x6A]` only makes sense if the action burst actually includes corpse appearance / tile-add behavior.
- If the corpse is entirely pre-seeded before the action and no `0x6A` is sent during the asserted burst, these asserts should fail on purpose and force the case to be rebuilt around the stronger scenario.

`tools/test_harness/cases/cyclopedia/04_cyclopedia_character_recent_deaths.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0xDA]

actions:
```

`tools/test_harness/cases/cyclopedia/05_cyclopedia_character_recent_pvp_kills.yaml`

```yaml
character: th_combat
start_at: [32369, 32241, 7]

asserts:
  require_opcodes: [0xDA]

actions:
```

Why `0xDA`, not `0xE5`:

- `0xE5` is the outgoing C2S request opcode.
- `require_opcodes` in this design is defined on the compared S2C response streams.
- These Cyclopedia cases already document that the server reply frame is `0xDA`.

### Cases that probably should not opt in

Examples:

- `tools/test_harness/cases/02_walk_north.yaml`
- `tools/test_harness/cases/03_walk_cardinal.yaml`
- purely ack-only or control-only cases where spontaneous world traffic is exactly what the default filter is suppressing

Those should continue relying on the default background-noise filter, because their success condition is not "did I see a combat effect packet".

## 5. Risks / Edge Cases

### If `require_opcodes` asks for something in the default noise list

This must override the default filter.

Otherwise the main reason for the feature disappears: combat tests would request `0x83` / `0x84` / `0x8C`, but the stream builder would keep deleting them before validation.

### If Canary sends an opcode 5 times and Rust sends it 4 times

V1 recommendation:

- `require_opcodes` only asserts presence, not count.
- The byte-level diff should still catch most count / ordering mismatches once the opcode is no longer filtered.

Why presence-only is enough for v1:

- if the opcode stays in the compared stream, an extra or missing occurrence usually produces a packet-count mismatch or a byte divergence naturally
- adding count semantics now increases scope and API surface

Future extension if needed:

```yaml
asserts:
  require_opcodes: [0x83]
  require_opcode_counts:
    0x83: 1
    0x84: 1
```

That is explicitly out of scope for the first implementation.

### If the same opcode appears in both `require_opcodes` and `ignore_opcodes`

This is a contradictory YAML.

Recommended behavior:

- ideally reject it during script load or a post-parse validator
- if the first implementation does not add validation, `require_opcodes` must win

### Backward compatibility

Cases that do not define `asserts` should behave exactly as they do today.

That includes:

- same filtering behavior
- same diff behavior
- same golden compatibility

### Existing goldens

No golden migration should be needed.

Reason:

- record mode stores normalized packets, not pre-filtered streams
- replay rebuilds `NormalizedStream` from stored packets every time
- therefore a new per-test filter policy can be applied retroactively to existing goldens

### C2S versus S2C confusion

This design only asserts on the response streams already compared by the harness.

So:

- `require_opcodes: [0xDA]` is valid for a Cyclopedia reply
- `require_opcodes: [0xE5]` is not, because `0xE5` is the outgoing request

If the project later wants to assert outgoing payload opcodes too, that should be a separate feature, not overloaded into `require_opcodes`.

### `clear_default_filter: true` is intentionally dangerous

It is useful for packet-audit cases, but it will make walk and ambient-world tests much more sensitive to nearby monster churn.

That is expected behavior, not a bug.

The intended normal path is:

- keep the default filter on
- opt back in to the few opcodes the case genuinely cares about

## 6. Implementation Estimate

Approximate code size:

- `tools/test_harness/src/action.rs`: 15-25 LOC
  - `AssertSpec`
  - `Script.asserts`
- `tools/test_harness/src/diff.rs`: 30-50 LOC
  - split default filter helper
  - add assert-aware `is_background_noise`
  - thread `asserts` through `NormalizedStream::from_packets`
- `tools/test_harness/src/main.rs`: 40-70 LOC
  - pass `script.asserts.as_ref()`
  - update `stream_from_golden()`
  - add required-opcode validation + reporting

Expected implementation time:

- coding: about 2-3 hours
- replay validation on representative cases: about 1-2 hours
- total: roughly 3-5 hours

Pre-requisites:

- none
- no golden format bump required
- no schema migration for existing YAMLs required because `asserts` is optional

Recommended implementation order:

1. Add `AssertSpec` and YAML parsing in `action.rs`.
2. Make `NormalizedStream::from_packets()` assert-aware in `diff.rs`.
3. Thread the spec through `run_replay()` and `stream_from_golden()`.
4. Add required-opcode validation and reporting.
5. Promote a small set of cases first:
   - `combat/01_attack_melee_kill`
   - `combat/02_attack_distance`
   - `39_use_health_potion_self`
6. Only then expand to stronger promotion candidates such as quick-loot corpse-appearance cases.
