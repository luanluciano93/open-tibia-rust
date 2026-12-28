//! Creature condition system.
//!
//! Stores buffs/debuffs directly on creatures and processes them once per game
//! tick. This is the active Rust-side condition pipeline used by the tick loop.

use crate::combat::{push_condition_tick, ConditionTick as PendingConditionTick};
use crate::creatures::player::player::Player;
use crate::enums::combat::ConditionType as LegacyConditionType;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::utils::definitions::{CreatureId, Position};

/// Supported creature conditions — covers all 37 C++ ConditionType_t values.
/// Uses a flat enum + ConditionParams instead of C++ polymorphic subclasses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionType {
    Poison,
    Fire,
    Energy,
    Bleeding,
    Cursed,
    Drown,
    Freeze,
    Dazzled,
    InFight,
    Haste,
    Paralyze,
    Invisible,
    Regeneration,
    ManaShield,
    // ── Tipos adicionais (antes não suportados) ──
    Outfit,
    Light,
    Drunk,
    Exhaust,
    Soul,
    Muted,
    ChannelMutedTicks,
    YellTicks,
    Attributes,
    ExhaustCombat,
    ExhaustHeal,
    Pacified,
    SpellCooldown,
    SpellGroupCooldown,
    Rooted,
    Feared,
    LesserHex,
    IntenseHex,
    GreaterHex,
    Bakragore,
    GoshnarTaint,
    Powerless,
}

/// Extended condition parameters for C++ subclass behavior.
/// Replaces the 13 polymorphic C++ Condition subclasses with a tagged union.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionParams {
    /// No extra params (ConditionGeneric, ConditionInvisible, etc.)
    None,
    /// ConditionDamage: list of (damage, interval_ticks) pairs for DoT
    DamageList {
        damage_list: Vec<(i32, u32)>,
        current_index: usize,
    },
    /// ConditionSpeed: speed modification with formula
    Speed {
        speed_delta: i32,
        /// min/max for formula-based speed (C++ ConditionSpeed)
        min_speed: i32,
        max_speed: i32,
    },
    /// ConditionAttributes: stat/skill modifications from equipment
    Attributes {
        /// Flat stat bonuses: [MaxHP, MaxMP, Soul, Magic, Cap]
        stats: [i32; 5],
        stats_percent: [i32; 5],
        skills: [i32; 13],
        /// Absorb/reflect percent per combat type
        absorb_percent: [i16; 14],
        increase_percent: [i16; 14],
        speed_bonus: i32,
    },
    /// ConditionOutfit: temporary outfit change
    OutfitChange { look_type: u16, look_type_ex: u16 },
    /// ConditionLight: creature light modification
    LightMod { level: u8, color: u8 },
    /// ConditionRegeneration: health/mana regen with custom rates
    Regen {
        health_gain: u32,
        health_ticks: u32,
        mana_gain: u32,
        mana_ticks: u32,
    },
    /// ConditionSoul: soul point recovery
    SoulRegen { soul_gain: u32, soul_ticks: u32 },
    /// ConditionSpellCooldown / ConditionSpellGroupCooldown
    Cooldown { spell_id: u16 },
    /// ConditionFeared: flee behavior
    Feared { flee_from: CreatureId },
    /// ConditionManaShield: absorb damage with mana
    ManaShieldData { capacity: u32, max_capacity: u32 },
}

impl ConditionType {
    pub fn from_legacy(value: LegacyConditionType) -> Option<Self> {
        match value {
            LegacyConditionType::Poison => Some(Self::Poison),
            LegacyConditionType::Fire => Some(Self::Fire),
            LegacyConditionType::Energy => Some(Self::Energy),
            LegacyConditionType::Bleeding => Some(Self::Bleeding),
            LegacyConditionType::Cursed => Some(Self::Cursed),
            LegacyConditionType::Drown => Some(Self::Drown),
            LegacyConditionType::Freezing => Some(Self::Freeze),
            LegacyConditionType::Dazzled => Some(Self::Dazzled),
            LegacyConditionType::InFight => Some(Self::InFight),
            LegacyConditionType::Haste => Some(Self::Haste),
            LegacyConditionType::Paralyze => Some(Self::Paralyze),
            LegacyConditionType::Invisible => Some(Self::Invisible),
            LegacyConditionType::Regeneration => Some(Self::Regeneration),
            LegacyConditionType::ManaShield => Some(Self::ManaShield),
            LegacyConditionType::Outfit => Some(Self::Outfit),
            LegacyConditionType::Light => Some(Self::Light),
            LegacyConditionType::Drunk => Some(Self::Drunk),
            LegacyConditionType::Exhaust => Some(Self::Exhaust),
            LegacyConditionType::Soul => Some(Self::Soul),
            LegacyConditionType::Muted => Some(Self::Muted),
            LegacyConditionType::ChannelMutedTicks => Some(Self::ChannelMutedTicks),
            LegacyConditionType::YellTicks => Some(Self::YellTicks),
            LegacyConditionType::Attributes => Some(Self::Attributes),
            LegacyConditionType::ExhaustCombat => Some(Self::ExhaustCombat),
            LegacyConditionType::ExhaustHeal => Some(Self::ExhaustHeal),
            LegacyConditionType::Pacified => Some(Self::Pacified),
            LegacyConditionType::SpellCooldown => Some(Self::SpellCooldown),
            LegacyConditionType::SpellGroupCooldown => Some(Self::SpellGroupCooldown),
            LegacyConditionType::Rooted => Some(Self::Rooted),
            LegacyConditionType::Feared => Some(Self::Feared),
            LegacyConditionType::LesserHex => Some(Self::LesserHex),
            LegacyConditionType::IntenseHex => Some(Self::IntenseHex),
            LegacyConditionType::GreaterHex => Some(Self::GreaterHex),
            LegacyConditionType::Bakragore => Some(Self::Bakragore),
            LegacyConditionType::GoshnarTaint => Some(Self::GoshnarTaint),
            LegacyConditionType::Powerless => Some(Self::Powerless),
            _ => None,
        }
    }

    pub const fn as_legacy(self) -> LegacyConditionType {
        match self {
            Self::Poison => LegacyConditionType::Poison,
            Self::Fire => LegacyConditionType::Fire,
            Self::Energy => LegacyConditionType::Energy,
            Self::Bleeding => LegacyConditionType::Bleeding,
            Self::Cursed => LegacyConditionType::Cursed,
            Self::Drown => LegacyConditionType::Drown,
            Self::Freeze => LegacyConditionType::Freezing,
            Self::Dazzled => LegacyConditionType::Dazzled,
            Self::InFight => LegacyConditionType::InFight,
            Self::Haste => LegacyConditionType::Haste,
            Self::Paralyze => LegacyConditionType::Paralyze,
            Self::Invisible => LegacyConditionType::Invisible,
            Self::Regeneration => LegacyConditionType::Regeneration,
            Self::ManaShield => LegacyConditionType::ManaShield,
            Self::Outfit => LegacyConditionType::Outfit,
            Self::Light => LegacyConditionType::Light,
            Self::Drunk => LegacyConditionType::Drunk,
            Self::Exhaust => LegacyConditionType::Exhaust,
            Self::Soul => LegacyConditionType::Soul,
            Self::Muted => LegacyConditionType::Muted,
            Self::ChannelMutedTicks => LegacyConditionType::ChannelMutedTicks,
            Self::YellTicks => LegacyConditionType::YellTicks,
            Self::Attributes => LegacyConditionType::Attributes,
            Self::ExhaustCombat => LegacyConditionType::ExhaustCombat,
            Self::ExhaustHeal => LegacyConditionType::ExhaustHeal,
            Self::Pacified => LegacyConditionType::Pacified,
            Self::SpellCooldown => LegacyConditionType::SpellCooldown,
            Self::SpellGroupCooldown => LegacyConditionType::SpellGroupCooldown,
            Self::Rooted => LegacyConditionType::Rooted,
            Self::Feared => LegacyConditionType::Feared,
            Self::LesserHex => LegacyConditionType::LesserHex,
            Self::IntenseHex => LegacyConditionType::IntenseHex,
            Self::GreaterHex => LegacyConditionType::GreaterHex,
            Self::Bakragore => LegacyConditionType::Bakragore,
            Self::GoshnarTaint => LegacyConditionType::GoshnarTaint,
            Self::Powerless => LegacyConditionType::Powerless,
        }
    }

    pub const fn icon_bit(self) -> Option<u64> {
        match self {
            Self::Poison => Some(1 << 0),
            Self::Fire => Some(1 << 1),
            Self::Energy => Some(1 << 2),
            Self::Drunk => Some(1 << 3),
            Self::ManaShield => Some(1 << 4),
            Self::Paralyze => Some(1 << 5),
            Self::Haste => Some(1 << 6),
            Self::InFight => Some(1 << 7),
            Self::Drown => Some(1 << 8),
            Self::Freeze => Some(1 << 9),
            Self::Dazzled => Some(1 << 10),
            Self::Cursed => Some(1 << 11),
            Self::Bleeding => Some(1 << 15),
            Self::LesserHex => Some(1 << 16),
            Self::IntenseHex => Some(1 << 17),
            Self::GreaterHex => Some(1 << 18),
            Self::Rooted => Some(1 << 19),
            Self::Feared => Some(1 << 20),
            Self::GoshnarTaint => Some(1 << 21),
            Self::Bakragore => Some(1 << 22),
            Self::Powerless => Some(1 << 23),
            _ => None,
        }
    }

    pub const fn effect_id(self) -> Option<u16> {
        // Visual effect IDs match C++ MagicEffectClasses (utils_definitions.hpp)
        // emitted by Game::combatGetTypeInfo for the corresponding CombatType_t
        // (see Combat::ConditionToDamageType in combat.cpp line 143).
        match self {
            Self::Bleeding => Some(1),    // CONST_ME_DRAWBLOOD (PHYSICAL/RACE_BLOOD)
            Self::Drown => Some(2),       // CONST_ME_LOSEENERGY (DROWNDAMAGE)
            Self::Energy => Some(12),     // CONST_ME_ENERGYHIT (ENERGYDAMAGE)
            Self::Fire => Some(16),       // CONST_ME_HITBYFIRE (FIREDAMAGE)
            Self::Poison => Some(9),      // CONST_ME_GREEN_RINGS (EARTHDAMAGE)
            Self::Cursed => Some(39),     // CONST_ME_SMALLCLOUDS (DEATHDAMAGE)
            Self::Dazzled => Some(40),    // CONST_ME_HOLYDAMAGE (HOLYDAMAGE)
            Self::Freeze => Some(44),     // CONST_ME_ICEATTACK (ICEDAMAGE)
            // Regeneration is HEALING — no built-in tick effect in C++.
            // Magical Vapor blue (CONST_ME_MAGIC_BLUE = 13) is the closest match.
            Self::Regeneration => Some(13),
            _ => None,
        }
    }

    /// Whether this is a damage-over-time condition.
    pub const fn is_damage(self) -> bool {
        matches!(
            self,
            Self::Poison
                | Self::Fire
                | Self::Energy
                | Self::Bleeding
                | Self::Cursed
                | Self::Drown
                | Self::Freeze
                | Self::Dazzled
        )
    }

    /// Whether this condition persists through save/load (DB storage).
    pub const fn is_persistent(self) -> bool {
        matches!(
            self,
            Self::Poison
                | Self::Fire
                | Self::Energy
                | Self::Bleeding
                | Self::Cursed
                | Self::Drown
                | Self::Freeze
                | Self::Dazzled
                | Self::Haste
                | Self::Paralyze
                | Self::Invisible
                | Self::Regeneration
                | Self::ManaShield
                | Self::Soul
                | Self::Outfit
                | Self::Light
                | Self::Attributes
        )
    }
}

/// A single buff/debuff active on a creature.
/// Replaces C++ polymorphic Condition subclasses with flat struct + ConditionParams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub condition_type: ConditionType,
    pub ticks_remaining: u32,
    pub tick_interval: u32,
    /// Negative values damage, positive values heal.
    pub param: i32,
    /// Negative values drain mana, positive values restore mana.
    pub mana_delta: i32,
    /// Positive values haste, negative values slow/paralyze (C++ speedDelta).
    pub speed_delta: i32,
    /// C++ ConditionId_t — used for equipment slot-based conditions.
    pub condition_id: i8,
    /// C++ Condition::subId — disambiguator for stacking conditions of the same
    /// type (e.g. multiple SpellCooldown rows keyed by spell id, or DOT stacks
    /// from different sources). 0 means "no sub_id" (legacy default).
    pub sub_id: u32,
    /// DOT lower bound — used for randomized periodic damage when both min and
    /// max are set (matches C++ `uniform_random(minDamage, maxDamage)` in
    /// `ConditionDamage::executeCondition`). When zero, `param` is the fixed
    /// per-tick value.
    pub min_value: i32,
    /// Extended parameters for advanced condition types.
    pub params: ConditionParams,
}

impl Condition {
    pub fn new(
        condition_type: ConditionType,
        ticks_remaining: u32,
        tick_interval: u32,
        param: i32,
    ) -> Self {
        Self {
            condition_type,
            ticks_remaining,
            tick_interval,
            param,
            mana_delta: 0,
            speed_delta: 0,
            condition_id: -1,
            sub_id: 0,
            min_value: 0,
            params: ConditionParams::None,
        }
    }

    pub fn with_sub_id(mut self, sub_id: u32) -> Self {
        self.sub_id = sub_id;
        self
    }

    pub fn with_min_value(mut self, min_value: i32) -> Self {
        self.min_value = min_value;
        self
    }

    pub fn with_mana_delta(mut self, mana_delta: i32) -> Self {
        self.mana_delta = mana_delta;
        self
    }

    pub fn with_speed_delta(mut self, speed_delta: i32) -> Self {
        self.speed_delta = speed_delta;
        self
    }

    pub fn with_condition_id(mut self, id: i8) -> Self {
        self.condition_id = id;
        self
    }

    pub fn with_params(mut self, params: ConditionParams) -> Self {
        self.params = params;
        self
    }

    /// Whether this condition should be removed on death.
    /// Most combat conditions are removed; persistent buffs/cooldowns may stay.
    pub fn is_removable_on_death(&self) -> bool {
        // C++ Condition::executeCondition (condition.cpp:479-500):
        // negar pelo conjunto NAO-removivel em vez de whitelist. Antes Rust
        // omitia Regeneration/ManaShield persistente E nao protegia
        // Muted/GoshnarTaint corretamente:
        //   - SpellCooldown / SpellGroupCooldown: nao removidos (cooldowns
        //     continuam apos respawn)
        //   - Muted: punicao GM deve persistir (sem isso player escapa
        //     de mute morrendo)
        //   - GoshnarTaint: mecanica de boss persistente
        // Conditions com `ticks_remaining == u32::MAX` representam C++
        // ticks=-1 (persistent) e tambem nao sao removidas.
        if self.ticks_remaining == u32::MAX {
            return false;
        }
        !matches!(
            self.condition_type,
            ConditionType::SpellCooldown
                | ConditionType::SpellGroupCooldown
                | ConditionType::Muted
                | ConditionType::GoshnarTaint
        )
    }

    /// Serialize condition to bytes for DB persistence.
    /// Format: [type:u8][ticks:u32][interval:u32][param:i32][mana:i32][speed:i16][id:i8]
    /// Total: 20 bytes per condition.
    pub fn serialize(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(20);
        buf.push(self.condition_type.as_legacy() as u8);
        buf.extend_from_slice(&self.ticks_remaining.to_le_bytes());
        buf.extend_from_slice(&self.tick_interval.to_le_bytes());
        buf.extend_from_slice(&self.param.to_le_bytes());
        buf.extend_from_slice(&self.mana_delta.to_le_bytes());
        buf.extend_from_slice(&(self.speed_delta.clamp(-32768, 32767) as i16).to_le_bytes());
        buf.push(self.condition_id as u8);
        buf
    }

    /// Deserialize condition from bytes (inverse of serialize).
    pub fn deserialize(data: &[u8]) -> Option<Self> {
        if data.len() < 20 {
            return None;
        }
        use crate::enums::combat::ConditionType as LegacyConditionType;
        let legacy_type = unsafe { std::mem::transmute::<u8, LegacyConditionType>(data[0]) };
        let condition_type = ConditionType::from_legacy(legacy_type)?;
        let ticks_remaining = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
        let tick_interval = u32::from_le_bytes([data[5], data[6], data[7], data[8]]);
        let param = i32::from_le_bytes([data[9], data[10], data[11], data[12]]);
        let mana_delta = i32::from_le_bytes([data[13], data[14], data[15], data[16]]);
        let speed_delta = i16::from_le_bytes([data[17], data[18]]) as i32;
        let condition_id = data[19] as i8;

        Some(Self {
            condition_type,
            ticks_remaining,
            tick_interval,
            param,
            mana_delta,
            speed_delta,
            condition_id,
            sub_id: 0,
            min_value: 0,
            params: ConditionParams::None,
        })
    }

    /// Serialize a list of conditions to a single blob.
    pub fn serialize_list(conditions: &[Condition]) -> Vec<u8> {
        let persistent: Vec<&Condition> = conditions
            .iter()
            .filter(|c| c.condition_type.is_persistent() && c.ticks_remaining > 0)
            .collect();
        let count = persistent.len() as u16;
        let mut buf = Vec::with_capacity(2 + persistent.len() * 20);
        buf.extend_from_slice(&count.to_le_bytes());
        for cond in persistent {
            buf.extend(cond.serialize());
        }
        buf
    }

    /// Deserialize a list of conditions from a blob.
    pub fn deserialize_list(data: &[u8]) -> Vec<Condition> {
        if data.len() < 2 {
            return Vec::new();
        }
        let count = u16::from_le_bytes([data[0], data[1]]) as usize;
        let mut conditions = Vec::with_capacity(count);
        let mut offset = 2;
        for _ in 0..count {
            if offset + 20 > data.len() {
                break;
            }
            if let Some(cond) = Condition::deserialize(&data[offset..offset + 20]) {
                conditions.push(cond);
            }
            offset += 20;
        }
        conditions
    }

    fn tick(&mut self) -> ConditionStep {
        // Sessao 61 audit (DOT semantics): claim era que DOTs aplicam metade
        // das vezes esperadas. Verificado vs C++ ConditionDamage::executeCondition
        // (condition.cpp:1981, accumulator-style: periodDamageTick += interval;
        // if periodDamageTick >= tickInterval: fire).
        //
        // Audit claim era INCORRETO. Para Condition::new(Poison, 400, 40, -5)
        // (chamado em combat_system.rs:3160), o decremento por server beat de
        // 400 -> 0 emite hit em ticks_remaining = 360, 320, 280, 240, 200, 160,
        // 120, 80, 40, 0 = 10 hits. Equivalente C++: 20000ms total / 2000ms
        // tickInterval = 10 doDamage. Semantica matches C++ periodDamage mode.
        //
        // Caveat: o modulo `% tick_interval` assume que ticks_remaining inicia
        // como multiplo de tick_interval (verdadeiro para todos production
        // callers em combat_system.rs). Se uma condition for criada com
        // ticks_remaining nao-multiplo, ela emite na primeira fronteira mas
        // possivelmente perde uma fronteira posterior — manter como-esta ate
        // que algum production caller use ratio nao-divisivel.
        if self.ticks_remaining == 0 {
            return ConditionStep {
                should_apply: false,
                expired: true,
            };
        }

        self.ticks_remaining = self.ticks_remaining.saturating_sub(1);

        // Soul conditions deliver soul_gain on the boundary even though
        // `param`/`mana_delta` are zero (those carry HP/mana deltas). The
        // SoulRegen variant in `params` carries the gain magnitude.
        let has_soul_gain = matches!(self.condition_type, ConditionType::Soul)
            && matches!(
                &self.params,
                ConditionParams::SoulRegen { soul_gain, .. } if *soul_gain > 0
            );

        ConditionStep {
            should_apply: (self.param != 0 || self.mana_delta != 0 || has_soul_gain)
                && self.tick_interval > 0
                && self.ticks_remaining % self.tick_interval == 0,
            expired: self.ticks_remaining == 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ConditionStep {
    should_apply: bool,
    expired: bool,
}

#[derive(Debug, Default)]
#[allow(dead_code)]
struct ConditionOutcome {
    position: Option<Position>,
    health_percent: u8,
    health_changed: bool,
    mana_changed: bool,
    is_player: bool,
    expired_any: bool,
    dead: bool,
    ticks: Vec<PendingConditionTick>,
    stats_update: Option<(Player, crate::creatures::creature::Creature)>,
}

/// Process all active conditions in the world for the current game tick.
pub fn process_conditions(world: &mut GameWorld) {
    // Only iterate creatures that actually hold conditions. Previous code
    // collected all 86K+ creature ids every tick and paid ~2 ms of pointless
    // HashMap iteration, because 99% of creatures (idle monsters on full
    // otservbr maps) carry zero conditions. Filtering inline still pays
    // the walk over the map, but avoids the O(N) Vec allocation and the
    // full `process_creature_conditions` hash-lookup + branch for empty
    // condition lists.
    let creature_ids: Vec<CreatureId> = world
        .creatures
        .iter()
        .filter(|(_, c)| !c.conditions.is_empty())
        .map(|(id, _)| *id)
        .collect();

    for creature_id in creature_ids {
        let outcome = process_creature_conditions(world, creature_id);
        let Some(outcome) = outcome else {
            continue;
        };

        let Some(position) = outcome.position else {
            continue;
        };

        if outcome.expired_any {
            world.refresh_creature_speed(creature_id);
        }

        for tick in outcome.ticks {
            push_condition_tick(tick.clone());
            if let Some(effect_id) = tick.effect {
                world.broadcast_in_range(
                    &position,
                    9,
                    7,
                    WorldToPlayerMessage::MagicEffect {
                        position,
                        effect_id,
                    },
                );
            }
        }

        if outcome.health_changed {
            world.broadcast_in_range(
                &position,
                9,
                7,
                WorldToPlayerMessage::CreatureHealth {
                    creature_id,
                    percent: outcome.health_percent,
                },
            );
        }

        if !outcome.dead {
            if let Some((player, creature)) = outcome.stats_update {
                world.send_to_player(
                    creature_id,
                    WorldToPlayerMessage::StatsUpdate { player, creature },
                );
            }
        }

        if outcome.dead {
            world.clear_conditions(creature_id);
            crate::game::combat_system::handle_death_by_condition(world, creature_id, &position);
            continue;
        }

        if outcome.is_player
            && outcome.expired_any
            && world.player_senders.contains_key(&creature_id)
        {
            let icons = world.build_condition_icons(creature_id);
            world.send_to_player(creature_id, WorldToPlayerMessage::IconsUpdate { icons });
        }
    }
}

fn process_creature_conditions(
    world: &mut GameWorld,
    creature_id: CreatureId,
) -> Option<ConditionOutcome> {
    let (
        position,
        health,
        mana,
        soul_delta,
        health_percent,
        is_player,
        expired_any,
        dead,
        ticks,
        health_changed,
        mana_changed,
        expired_conditions,
    ) = {
        let creature = world.creatures.get_mut(&creature_id)?;
        if creature.conditions.is_empty() {
            return None;
        }

        let mut expired_any = false;
        let mut health_delta = 0;
        let mut mana_delta = 0;
        let mut soul_delta: u32 = 0;
        let mut ticks = Vec::new();
        let old_health = creature.health;
        let old_mana = creature.mana;

        for condition in &mut creature.conditions {
            let step = condition.tick();
            if step.should_apply {
                // Soul regen: ConditionSoul grants `soul_gain` soul points per
                // boundary (mirrors C++ ConditionSoul::executeCondition). The
                // creature's `param` is typically zero for Soul conditions —
                // the gain comes from the dedicated SoulRegen params.
                if matches!(condition.condition_type, ConditionType::Soul) {
                    if let ConditionParams::SoulRegen { soul_gain, .. } = &condition.params {
                        soul_delta = soul_delta.saturating_add(*soul_gain);
                    }
                } else {
                    // DOT randomization: when min_value is set and differs
                    // from `param`, pick a uniform value in [min, param] each
                    // tick (matches C++ ConditionDamage uniform_random over
                    // [minDamage, maxDamage]). `param` carries the magnitude
                    // with sign: negative = damage, positive = heal.
                    let applied = if condition.min_value != 0
                        && condition.condition_type.is_damage()
                        && condition.param < 0
                    {
                        let max_mag = condition.param.unsigned_abs() as i32;
                        let min_mag = condition.min_value.abs().min(max_mag);
                        let chosen = if max_mag > min_mag {
                            // Avoid pulling in `rand` here; nano-time-based
                            // pseudo-random is sufficient for DOT jitter and
                            // already used elsewhere in the runtime.
                            let nano = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.subsec_nanos())
                                .unwrap_or(0);
                            let span = (max_mag - min_mag + 1) as u32;
                            let pick = nano.wrapping_rem(span) as i32;
                            min_mag + pick
                        } else {
                            min_mag
                        };
                        -chosen
                    } else {
                        condition.param
                    };
                    health_delta += applied;
                    mana_delta += condition.mana_delta;

                    ticks.push(PendingConditionTick {
                        creature_id,
                        condition_type: condition.condition_type.as_legacy(),
                        damage_or_heal: -applied,
                        effect: condition.condition_type.effect_id(),
                    });
                }
            }
            expired_any |= step.expired;
        }

        if health_delta != 0 {
            creature.health = (creature.health + health_delta).clamp(0, creature.health_max);
        }
        if mana_delta != 0 {
            creature.mana = (creature.mana + mana_delta).clamp(0, creature.mana_max);
        }

        // C++ Condition::endCondition (condition.cpp:2750+) restaura estado
        // ao expirar. Antes Rust apenas retain, perdendo dispatch — Outfit
        // (polymorph) NAO restaurava, Light buff persistia visualmente,
        // Attributes (stat bonuses) ficava permanente ate relog.
        // Coletamos as conditions removidas para dispatch fora do borrow.
        let mut expired_conditions: Vec<Condition> = Vec::new();
        creature.conditions.retain(|condition| {
            if condition.ticks_remaining == 0 {
                expired_conditions.push(condition.clone());
                false
            } else {
                true
            }
        });

        (
            creature.position,
            creature.health,
            creature.mana,
            soul_delta,
            creature.health_percent(),
            creature.is_player(),
            expired_any,
            creature.health <= 0,
            ticks,
            creature.health != old_health,
            creature.mana != old_mana,
            expired_conditions,
        )
    };
    // C++ Condition::endCondition handlers — dispatcham efeitos de fim de
    // condition (restaurar outfit/light/attributes). Feito apos liberar
    // o borrow mut do creature.
    for expired in &expired_conditions {
        match expired.condition_type {
            ConditionType::Outfit => {
                // Restaurar default outfit: o "default" e simplesmente o
                // current outfit do player struct (que NAO foi modificado
                // ao aplicar o polymorph — apenas o creature.outfit foi).
                // C++ Game::internalCreatureChangeOutfit(creature, default).
                if let Some(player) = world.players.get(&creature_id) {
                    let default_outfit = player.outfit;
                    if let Some(creature) = world.creatures.get_mut(&creature_id) {
                        creature.outfit = default_outfit;
                    }
                    let outfit = world.creatures.get(&creature_id).map(|c| c.outfit);
                    if let Some(outfit) = outfit {
                        let pos_now = world.creatures.get(&creature_id).map(|c| c.position);
                        if let Some(pos_now) = pos_now {
                            world.broadcast_in_range(
                                &pos_now,
                                9,
                                7,
                                WorldToPlayerMessage::CreatureOutfit { creature_id, outfit },
                            );
                        }
                    }
                }
            }
            ConditionType::Light => {
                // Restaurar light default. Player tem light_default;
                // Monster usa MonsterType.light. Default zerado e um fallback aceitavel.
                if let Some(creature) = world.creatures.get_mut(&creature_id) {
                    creature.light = crate::utils::definitions::LightInfo {
                        level: 0,
                        color: 0,
                    };
                }
                let shown = world.creatures.get(&creature_id).map(|c| (c.position, c.shown_light()));
                if let Some((pos_now, light)) = shown {
                    world.broadcast_in_range(
                        &pos_now,
                        9,
                        7,
                        WorldToPlayerMessage::CreatureLight {
                            creature_id,
                            level: light.level,
                            color: light.color,
                        },
                    );
                }
            }
            ConditionType::Attributes => {
                // C++ ConditionAttributes::endCondition (condition.cpp:1141+)
                // reverte stats/skills/absorb/increase/speed guardados ao
                // momento de aplicacao. Como os params do Condition sao
                // imutaveis pela duracao, podemos subtrair direto deles
                // sem precisar de snapshot separado.
                if let ConditionParams::Attributes {
                    stats,
                    stats_percent: _,
                    skills,
                    absorb_percent,
                    increase_percent,
                    speed_bonus,
                } = &expired.params
                {
                    let stats = *stats;
                    let skills = *skills;
                    let absorb_percent = *absorb_percent;
                    let increase_percent = *increase_percent;
                    let speed_bonus = *speed_bonus;
                    if let Some(player) = world.players.get_mut(&creature_id) {
                        // var_stats: [MaxHP, MaxMana, Soul, Magic, Cap]
                        for (slot, delta) in player.var_stats.iter_mut().zip(stats.iter()) {
                            *slot = slot.saturating_sub(*delta);
                        }
                        // skill bonuses
                        for (i, delta) in skills.iter().enumerate() {
                            if let Some(slot) = player.total_abilities.skills.get_mut(i) {
                                *slot = slot.saturating_sub(*delta);
                            }
                        }
                        // absorb/increase percent (i16) + speed bonus (i32)
                        for (i, delta) in absorb_percent.iter().enumerate() {
                            if let Some(slot) =
                                player.total_abilities.absorb_percent.get_mut(i)
                            {
                                *slot = slot.saturating_sub(*delta);
                            }
                        }
                        for (i, delta) in increase_percent.iter().enumerate() {
                            if let Some(slot) =
                                player.total_abilities.increase_percent.get_mut(i)
                            {
                                *slot = slot.saturating_sub(*delta);
                            }
                        }
                        player.total_abilities.speed =
                            player.total_abilities.speed.saturating_sub(speed_bonus);
                    }
                }
            }
            _ => {}
        }
    }

    let mut outcome = ConditionOutcome {
        position: Some(position),
        health_percent,
        health_changed,
        mana_changed,
        is_player,
        expired_any,
        dead,
        ticks,
        stats_update: None,
    };

    let mut soul_changed = false;
    if is_player {
        if let Some(player) = world.players.get_mut(&creature_id) {
            player.health = health;
            player.mana = mana;
            // Soul gain from ConditionSoul (mirrors C++ ConditionSoul::executeCondition).
            // ZONE_PROTECTION blocks soul regen in C++; mirror that by skipping
            // the change_soul call when the player is on a PZ tile.
            if soul_delta > 0 {
                let in_pz = world
                    .map
                    .read()
                    .get_tile(&player.position)
                    .map(|t| t.is_protection_zone())
                    .unwrap_or(false);
                if !in_pz {
                    let old_soul = player.soul;
                    player.change_soul(soul_delta as i32);
                    soul_changed = player.soul != old_soul;
                }
            }
        }

        if health_changed || mana_changed || soul_changed {
            if let (Some(player), Some(creature)) = (
                world.players.get(&creature_id).cloned(),
                world.creatures.get(&creature_id).cloned(),
            ) {
                outcome.stats_update = Some((player, creature));
            }
        }
    }

    Some(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{acquire_test_event_lock, clear_pending_events, drain_condition_ticks};
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;

    #[test]
    fn test_tick_applies_on_interval() {
        let mut condition = Condition::new(ConditionType::Poison, 4, 2, -5);

        let first = condition.tick();
        assert!(!first.should_apply);
        assert!(!first.expired);

        let second = condition.tick();
        assert!(second.should_apply);
        assert!(!second.expired);
    }

    #[test]
    fn test_tick_expires_on_zero() {
        let mut condition = Condition::new(ConditionType::Fire, 1, 1, -10);
        let tick = condition.tick();

        assert!(tick.should_apply);
        assert!(tick.expired);
        assert_eq!(condition.ticks_remaining, 0);
    }

    #[test]
    fn test_legacy_mapping() {
        let mapped = ConditionType::from_legacy(LegacyConditionType::Freezing);
        assert_eq!(mapped, Some(ConditionType::Freeze));
    }

    #[test]
    fn test_process_conditions_applies_damage_and_queues_event() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        let mut creature = Creature::new(1, "Rat".into(), CreatureType::Monster);
        creature.position = Position::new(100, 100, 7);
        creature.health = 20;
        creature.health_max = 20;
        creature
            .conditions
            .push(Condition::new(ConditionType::Poison, 2, 1, -5));
        world.add_creature(creature);

        process_conditions(&mut world);

        assert_eq!(world.creatures.get(&1).unwrap().health, 15);
        let ticks = drain_condition_ticks();
        assert_eq!(ticks.len(), 1);
        assert_eq!(ticks[0].damage_or_heal, 5);
        assert_eq!(ticks[0].condition_type, LegacyConditionType::Poison);
    }

    #[test]
    fn test_regeneration_restores_health_and_mana() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        let mut creature = Creature::new(2, "Sorcerer".into(), CreatureType::Player);
        creature.position = Position::new(100, 100, 7);
        creature.health = 40;
        creature.health_max = 100;
        creature.mana = 10;
        creature.mana_max = 60;
        creature
            .conditions
            .push(Condition::new(ConditionType::Regeneration, 2, 1, 7).with_mana_delta(5));
        world.add_creature(creature);

        let mut player = crate::creatures::player::player::Player::new(2, 1);
        player.health = 40;
        player.health_max = 100;
        player.mana = 10;
        player.mana_max = 60;
        world.players.insert(2, player);

        process_conditions(&mut world);

        let creature = world.creatures.get(&2).unwrap();
        assert_eq!(creature.health, 47);
        assert_eq!(creature.mana, 15);
        let player = world.players.get(&2).unwrap();
        assert_eq!(player.health, 47);
        assert_eq!(player.mana, 15);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Pure helpers — Condition struct + ConditionType
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_condition_type_is_damage_classifies_dot_correctly() {
        assert!(ConditionType::Poison.is_damage());
        assert!(ConditionType::Fire.is_damage());
        assert!(ConditionType::Energy.is_damage());
        assert!(ConditionType::Bleeding.is_damage());
        assert!(ConditionType::Drown.is_damage());
        assert!(ConditionType::Freeze.is_damage());
        assert!(ConditionType::Cursed.is_damage());
        assert!(ConditionType::Dazzled.is_damage());
        assert!(!ConditionType::Haste.is_damage());
        assert!(!ConditionType::Regeneration.is_damage());
        assert!(!ConditionType::ManaShield.is_damage());
    }

    #[test]
    fn test_condition_type_is_persistent_includes_buffs_and_dots() {
        // DOTs sao persistentes
        assert!(ConditionType::Poison.is_persistent());
        assert!(ConditionType::Fire.is_persistent());
        // Buffs principais
        assert!(ConditionType::Haste.is_persistent());
        assert!(ConditionType::ManaShield.is_persistent());
        assert!(ConditionType::Regeneration.is_persistent());
        // Combat-only / temporario
        assert!(!ConditionType::InFight.is_persistent());
        assert!(!ConditionType::Drunk.is_persistent());
        // Cooldowns nao persistem (resetam no save)
        assert!(!ConditionType::SpellCooldown.is_persistent());
        assert!(!ConditionType::SpellGroupCooldown.is_persistent());
    }

    #[test]
    fn test_condition_icon_bit_basic() {
        assert_eq!(ConditionType::Poison.icon_bit(), Some(1));
        assert_eq!(ConditionType::Fire.icon_bit(), Some(2));
        assert_eq!(ConditionType::Energy.icon_bit(), Some(4));
        assert_eq!(ConditionType::ManaShield.icon_bit(), Some(1 << 4));
        assert_eq!(ConditionType::Bleeding.icon_bit(), Some(1 << 15));
        // Tipos sem bit retornam None
        assert!(ConditionType::Outfit.icon_bit().is_none());
        assert!(ConditionType::Light.icon_bit().is_none());
    }

    #[test]
    fn test_condition_effect_id_visual_mapping() {
        // Aligned with C++ MagicEffectClasses (utils_definitions.hpp).
        assert_eq!(ConditionType::Fire.effect_id(), Some(16)); // CONST_ME_HITBYFIRE
        assert_eq!(ConditionType::Poison.effect_id(), Some(9)); // CONST_ME_GREEN_RINGS
        assert_eq!(ConditionType::Energy.effect_id(), Some(12)); // CONST_ME_ENERGYHIT
        assert_eq!(ConditionType::Freeze.effect_id(), Some(44)); // CONST_ME_ICEATTACK
        assert_eq!(ConditionType::Bleeding.effect_id(), Some(1)); // CONST_ME_DRAWBLOOD
        assert_eq!(ConditionType::Drown.effect_id(), Some(2)); // CONST_ME_LOSEENERGY
        assert_eq!(ConditionType::Cursed.effect_id(), Some(39)); // CONST_ME_SMALLCLOUDS
        assert_eq!(ConditionType::Dazzled.effect_id(), Some(40)); // CONST_ME_HOLYDAMAGE
        assert!(ConditionType::Haste.effect_id().is_none());
    }

    #[test]
    fn test_condition_legacy_roundtrip_for_main_types() {
        for ct in [
            ConditionType::Poison,
            ConditionType::Fire,
            ConditionType::Energy,
            ConditionType::Bleeding,
            ConditionType::Haste,
            ConditionType::ManaShield,
            ConditionType::Regeneration,
            ConditionType::InFight,
            ConditionType::Paralyze,
            ConditionType::Invisible,
        ] {
            let legacy = ct.as_legacy();
            assert_eq!(
                ConditionType::from_legacy(legacy),
                Some(ct),
                "round-trip falhou para {:?}",
                ct
            );
        }
    }

    #[test]
    fn test_condition_serialize_deserialize_roundtrip() {
        let original = Condition::new(ConditionType::Fire, 60, 10, -8)
            .with_mana_delta(2)
            .with_speed_delta(-15)
            .with_condition_id(5);
        let bytes = original.serialize();
        assert_eq!(bytes.len(), 20, "header de 20 bytes");

        let decoded = Condition::deserialize(&bytes).expect("decode OK");
        assert_eq!(decoded.condition_type, original.condition_type);
        assert_eq!(decoded.ticks_remaining, original.ticks_remaining);
        assert_eq!(decoded.tick_interval, original.tick_interval);
        assert_eq!(decoded.param, original.param);
        assert_eq!(decoded.mana_delta, original.mana_delta);
        assert_eq!(decoded.speed_delta, original.speed_delta);
        assert_eq!(decoded.condition_id, original.condition_id);
    }

    #[test]
    fn test_condition_serialize_list_filters_non_persistent() {
        let conditions = vec![
            Condition::new(ConditionType::Fire, 60, 10, -8), // persistente
            Condition::new(ConditionType::InFight, 50, 1, 0), // nao persistente
            Condition::new(ConditionType::Poison, 0, 1, -1), // ticks=0 → nao serializa
        ];
        let bytes = Condition::serialize_list(&conditions);
        // 2 bytes count + 1 condicao * 20 = 22 bytes
        assert_eq!(bytes.len(), 22);
        let count = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(count, 1);

        let decoded = Condition::deserialize_list(&bytes);
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].condition_type, ConditionType::Fire);
    }

    #[test]
    fn test_condition_deserialize_list_handles_empty_blob() {
        assert!(Condition::deserialize_list(&[]).is_empty());
        // Apenas count = 0
        let bytes = vec![0, 0];
        assert!(Condition::deserialize_list(&bytes).is_empty());
    }

    #[test]
    fn test_condition_is_removable_on_death_for_combat_dots() {
        assert!(Condition::new(ConditionType::Poison, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Fire, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Bleeding, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Haste, 5, 1, 0).is_removable_on_death());
        assert!(Condition::new(ConditionType::ManaShield, 5, 1, 0).is_removable_on_death());
        // Sessao 61 iter 12: semantica corrigida para C++ (condition.cpp:479-500)
        // — outfit polymorph, light buff e soul regen DEVEM ser removidos no death;
        // C++ death restaura default outfit/light/soul. Whitelist antiga estava errada.
        assert!(Condition::new(ConditionType::Outfit, 5, 1, 0).is_removable_on_death());
        assert!(Condition::new(ConditionType::Light, 5, 1, 0).is_removable_on_death());
        assert!(Condition::new(ConditionType::Soul, 5, 1, 0).is_removable_on_death());
        // Conditions C++ NAO removidas no death:
        assert!(!Condition::new(ConditionType::SpellCooldown, 5, 1, 0).is_removable_on_death());
        assert!(!Condition::new(ConditionType::SpellGroupCooldown, 5, 1, 0).is_removable_on_death());
        assert!(!Condition::new(ConditionType::Muted, 5, 1, 0).is_removable_on_death());
        assert!(!Condition::new(ConditionType::GoshnarTaint, 5, 1, 0).is_removable_on_death());
    }

    #[test]
    fn test_condition_tick_decrements_until_expires() {
        let mut c = Condition::new(ConditionType::Fire, 3, 1, -5);
        let s1 = c.tick();
        assert!(s1.should_apply);
        assert!(!s1.expired);
        assert_eq!(c.ticks_remaining, 2);

        let s2 = c.tick();
        assert!(s2.should_apply);
        assert!(!s2.expired);

        let s3 = c.tick();
        assert!(s3.should_apply);
        assert!(s3.expired);
        assert_eq!(c.ticks_remaining, 0);

        // Apos expirar, novo tick nao aplica e marca expired.
        let s4 = c.tick();
        assert!(!s4.should_apply);
        assert!(s4.expired);
    }

    #[test]
    fn test_condition_tick_no_apply_when_param_and_mana_are_zero() {
        // Mesmo com tick_interval ok, sem param nem mana_delta nao deve aplicar.
        let mut c = Condition::new(ConditionType::Haste, 4, 1, 0);
        let s = c.tick();
        assert!(!s.should_apply);
    }

    #[test]
    fn test_condition_with_mana_delta_builder() {
        let c = Condition::new(ConditionType::Regeneration, 4, 2, 5).with_mana_delta(3);
        assert_eq!(c.mana_delta, 3);
        assert_eq!(c.param, 5);
    }

    #[test]
    fn test_condition_with_params_builder() {
        let params = ConditionParams::Speed {
            speed_delta: 50,
            min_speed: 10,
            max_speed: 200,
        };
        let c = Condition::new(ConditionType::Haste, 10, 1, 0).with_params(params.clone());
        assert_eq!(c.params, params);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Fase 9q — testes adicionais (cobertura ampliada)
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_all_37_condition_types_legacy_roundtrip() {
        // Garante que o mapeamento legacy <-> novo enum eh bijetivo
        // para todos os 37 tipos suportados.
        let all_types = [
            ConditionType::Poison,
            ConditionType::Fire,
            ConditionType::Energy,
            ConditionType::Bleeding,
            ConditionType::Cursed,
            ConditionType::Drown,
            ConditionType::Freeze,
            ConditionType::Dazzled,
            ConditionType::InFight,
            ConditionType::Haste,
            ConditionType::Paralyze,
            ConditionType::Invisible,
            ConditionType::Regeneration,
            ConditionType::ManaShield,
            ConditionType::Outfit,
            ConditionType::Light,
            ConditionType::Drunk,
            ConditionType::Exhaust,
            ConditionType::Soul,
            ConditionType::Muted,
            ConditionType::ChannelMutedTicks,
            ConditionType::YellTicks,
            ConditionType::Attributes,
            ConditionType::ExhaustCombat,
            ConditionType::ExhaustHeal,
            ConditionType::Pacified,
            ConditionType::SpellCooldown,
            ConditionType::SpellGroupCooldown,
            ConditionType::Rooted,
            ConditionType::Feared,
            ConditionType::LesserHex,
            ConditionType::IntenseHex,
            ConditionType::GreaterHex,
            ConditionType::Bakragore,
            ConditionType::GoshnarTaint,
            ConditionType::Powerless,
        ];
        for ct in all_types {
            let legacy = ct.as_legacy();
            assert_eq!(
                ConditionType::from_legacy(legacy),
                Some(ct),
                "round-trip falhou para {:?}",
                ct
            );
        }
    }

    #[test]
    fn test_icon_bit_unique_for_displayed_conditions() {
        use std::collections::HashSet;
        let mut seen = HashSet::new();
        let displayable = [
            ConditionType::Poison,
            ConditionType::Fire,
            ConditionType::Energy,
            ConditionType::Drunk,
            ConditionType::ManaShield,
            ConditionType::Paralyze,
            ConditionType::Haste,
            ConditionType::InFight,
            ConditionType::Drown,
            ConditionType::Freeze,
            ConditionType::Dazzled,
            ConditionType::Cursed,
            ConditionType::Bleeding,
            ConditionType::LesserHex,
            ConditionType::IntenseHex,
            ConditionType::GreaterHex,
            ConditionType::Rooted,
            ConditionType::Feared,
            ConditionType::GoshnarTaint,
            ConditionType::Bakragore,
            ConditionType::Powerless,
        ];
        for ct in displayable {
            let bit = ct.icon_bit().unwrap_or_else(|| panic!("missing bit: {:?}", ct));
            assert!(seen.insert(bit), "bit duplicado em {:?}", ct);
        }
    }

    #[test]
    fn test_icon_bit_none_for_non_displayable() {
        // Conditions sem icone visivel
        for ct in [
            ConditionType::Outfit,
            ConditionType::Light,
            ConditionType::Soul,
            ConditionType::Regeneration,
            ConditionType::Muted,
            ConditionType::Attributes,
            ConditionType::SpellCooldown,
            ConditionType::SpellGroupCooldown,
            ConditionType::Exhaust,
        ] {
            assert!(ct.icon_bit().is_none(), "esperado None para {:?}", ct);
        }
    }

    #[test]
    fn test_effect_id_only_for_dot_visuals() {
        // Effect_id mapeado apenas para DOTs com sprite proprio
        for ct in [
            ConditionType::Bleeding,
            ConditionType::Drown,
            ConditionType::Energy,
            ConditionType::Regeneration,
            ConditionType::Fire,
            ConditionType::Poison,
            ConditionType::Cursed,
            ConditionType::Dazzled,
            ConditionType::Freeze,
        ] {
            assert!(ct.effect_id().is_some(), "esperado Some para {:?}", ct);
        }
        // Conditions sem effect visual
        for ct in [
            ConditionType::ManaShield,
            ConditionType::Haste,
            ConditionType::InFight,
            ConditionType::Outfit,
            ConditionType::Soul,
        ] {
            assert!(ct.effect_id().is_none(), "esperado None para {:?}", ct);
        }
    }

    #[test]
    fn test_condition_default_fields() {
        let c = Condition::new(ConditionType::Fire, 10, 1, -5);
        assert_eq!(c.mana_delta, 0);
        assert_eq!(c.speed_delta, 0);
        assert_eq!(c.condition_id, -1);
        assert!(matches!(c.params, ConditionParams::None));
    }

    #[test]
    fn test_with_speed_delta_builder() {
        let c = Condition::new(ConditionType::Haste, 100, 0, 0).with_speed_delta(80);
        assert_eq!(c.speed_delta, 80);
    }

    #[test]
    fn test_with_condition_id_builder() {
        let c = Condition::new(ConditionType::Attributes, 100, 0, 0).with_condition_id(7);
        assert_eq!(c.condition_id, 7);
    }

    #[test]
    fn test_serialize_clamps_speed_delta() {
        // speed_delta i32 deve ser clampeado em [-32768, 32767] (i16) na serializacao
        let c = Condition::new(ConditionType::Haste, 1, 0, 0).with_speed_delta(99_999);
        let bytes = c.serialize();
        let speed_back = i16::from_le_bytes([bytes[17], bytes[18]]);
        assert_eq!(speed_back, 32767);

        let c = Condition::new(ConditionType::Paralyze, 1, 0, 0).with_speed_delta(-99_999);
        let bytes = c.serialize();
        let speed_back = i16::from_le_bytes([bytes[17], bytes[18]]);
        assert_eq!(speed_back, -32768);
    }

    #[test]
    fn test_serialize_negative_condition_id_roundtrip() {
        let c = Condition::new(ConditionType::Fire, 10, 1, -5).with_condition_id(-1);
        let bytes = c.serialize();
        let decoded = Condition::deserialize(&bytes).unwrap();
        assert_eq!(decoded.condition_id, -1);
    }

    #[test]
    fn test_deserialize_truncated_returns_none() {
        // qualquer buffer com < 20 bytes deve retornar None
        for size in 0..20 {
            let buf = vec![0u8; size];
            assert!(
                Condition::deserialize(&buf).is_none(),
                "esperado None para tamanho {}",
                size
            );
        }
    }

    #[test]
    fn test_serialize_list_empty_conditions() {
        let bytes = Condition::serialize_list(&[]);
        // Apenas count=0 (2 bytes)
        assert_eq!(bytes.len(), 2);
        assert_eq!(bytes, vec![0, 0]);

        let decoded = Condition::deserialize_list(&bytes);
        assert!(decoded.is_empty());
    }

    #[test]
    fn test_serialize_list_skips_persistent_with_zero_ticks() {
        let conditions = vec![
            Condition::new(ConditionType::Fire, 0, 1, -8), // persistente mas ticks=0
            Condition::new(ConditionType::Haste, 5, 1, 0), // persistente, ticks > 0
        ];
        let bytes = Condition::serialize_list(&conditions);
        let count = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(count, 1, "apenas Haste deve ser serializado");
    }

    #[test]
    fn test_serialize_list_multiple_conditions() {
        let conditions = vec![
            Condition::new(ConditionType::Fire, 10, 2, -5),
            Condition::new(ConditionType::Energy, 20, 4, -3),
            Condition::new(ConditionType::Haste, 60, 0, 0).with_speed_delta(40),
        ];
        let bytes = Condition::serialize_list(&conditions);
        // 2 bytes count + 3 * 20
        assert_eq!(bytes.len(), 2 + 3 * 20);

        let decoded = Condition::deserialize_list(&bytes);
        assert_eq!(decoded.len(), 3);
        assert_eq!(decoded[0].condition_type, ConditionType::Fire);
        assert_eq!(decoded[1].condition_type, ConditionType::Energy);
        assert_eq!(decoded[2].condition_type, ConditionType::Haste);
        assert_eq!(decoded[2].speed_delta, 40);
    }

    #[test]
    fn test_deserialize_list_handles_truncated_payload() {
        // count=2 mas so 1 condition completa no buffer
        let mut bytes = vec![2u8, 0u8];
        let single =
            Condition::new(ConditionType::Fire, 10, 1, -5).serialize();
        bytes.extend(single);
        // Sem a segunda condition completa — deve parar no que conseguir parse
        let decoded = Condition::deserialize_list(&bytes);
        assert_eq!(decoded.len(), 1);
    }

    #[test]
    fn test_tick_interval_zero_never_applies() {
        // tick_interval=0 nao deve aplicar nunca
        let mut c = Condition::new(ConditionType::Fire, 10, 0, -5);
        for _ in 0..10 {
            let s = c.tick();
            assert!(!s.should_apply, "tick_interval=0 nunca aplica");
        }
        assert!(c.ticks_remaining == 0);
    }

    #[test]
    fn test_tick_with_only_mana_delta_applies() {
        // param=0 mas mana_delta != 0 deve aplicar
        let mut c =
            Condition::new(ConditionType::Regeneration, 4, 1, 0).with_mana_delta(3);
        let s = c.tick();
        assert!(s.should_apply, "mana_delta != 0 ja aciona apply");
    }

    #[test]
    fn test_tick_interval_3_applies_only_at_multiples() {
        // ticks=9, interval=3 → applies em ticks_remaining = 6, 3, 0
        let mut c = Condition::new(ConditionType::Poison, 9, 3, -1);
        let mut applied = Vec::new();
        for _ in 0..9 {
            let s = c.tick();
            if s.should_apply {
                applied.push(c.ticks_remaining);
            }
        }
        // Esperado em ticks_remaining = 6, 3, 0 (apos cada decremento)
        assert_eq!(applied, vec![6, 3, 0]);
    }

    #[test]
    fn test_is_damage_returns_false_for_buffs() {
        for ct in [
            ConditionType::Outfit,
            ConditionType::Light,
            ConditionType::Soul,
            ConditionType::SpellCooldown,
            ConditionType::Drunk,
            ConditionType::Pacified,
            ConditionType::Rooted,
            ConditionType::Feared,
            ConditionType::Powerless,
        ] {
            assert!(!ct.is_damage(), "{:?} nao deve ser damage", ct);
        }
    }

    #[test]
    fn test_is_persistent_excludes_combat_only_states() {
        for ct in [
            ConditionType::InFight,
            ConditionType::Drunk,
            ConditionType::Muted,
            ConditionType::Pacified,
            ConditionType::ExhaustCombat,
            ConditionType::ExhaustHeal,
            ConditionType::Exhaust,
            ConditionType::Rooted,
            ConditionType::Feared,
            ConditionType::SpellCooldown,
            ConditionType::SpellGroupCooldown,
        ] {
            assert!(!ct.is_persistent(), "{:?} nao deve persistir", ct);
        }
    }

    #[test]
    fn test_is_removable_on_death_for_combat_aux() {
        // Aux states de combate sao removidos na morte
        assert!(Condition::new(ConditionType::Drown, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Freeze, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Dazzled, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Cursed, 5, 1, -1).is_removable_on_death());
        assert!(Condition::new(ConditionType::Energy, 5, 1, -1).is_removable_on_death());
        // Sessao 61 iter 12: Attributes (stat/skill bonuses temporarios) tambem devem
        // ser removidos no death — C++ semantica é "negar pela blacklist" (so persistem
        // SpellCooldown/SpellGroupCooldown/Muted/GoshnarTaint + ticks=-1 persistent).
        assert!(Condition::new(ConditionType::Attributes, 5, 1, 0).is_removable_on_death());
        // Persistente via ticks=-1 (u32::MAX) NAO sao removidas:
        let mut persistent = Condition::new(ConditionType::Regeneration, 0, 1, 0);
        persistent.ticks_remaining = u32::MAX;
        assert!(!persistent.is_removable_on_death());
    }

    #[test]
    fn test_condition_clone_eq() {
        let c1 = Condition::new(ConditionType::Fire, 10, 2, -5)
            .with_mana_delta(3)
            .with_speed_delta(-10)
            .with_condition_id(2);
        let c2 = c1.clone();
        assert_eq!(c1, c2);

        let c3 = Condition::new(ConditionType::Fire, 10, 2, -5);
        assert_ne!(c1, c3);
    }

    #[test]
    fn test_condition_params_attributes_equality() {
        let p1 = ConditionParams::Attributes {
            stats: [10, 20, 30, 40, 50],
            stats_percent: [1, 2, 3, 4, 5],
            skills: [0; 13],
            absorb_percent: [0; 14],
            increase_percent: [0; 14],
            speed_bonus: 100,
        };
        let p2 = p1.clone();
        assert_eq!(p1, p2);
    }

    #[test]
    fn test_condition_params_outfit_change_eq() {
        let p1 = ConditionParams::OutfitChange {
            look_type: 128,
            look_type_ex: 0,
        };
        let p2 = p1.clone();
        let p3 = ConditionParams::OutfitChange {
            look_type: 129,
            look_type_ex: 0,
        };
        assert_eq!(p1, p2);
        assert_ne!(p1, p3);
    }

    #[test]
    fn test_condition_params_damage_list_initial_index() {
        let p = ConditionParams::DamageList {
            damage_list: vec![(-5, 1000), (-10, 1000), (-15, 2000)],
            current_index: 0,
        };
        if let ConditionParams::DamageList {
            damage_list,
            current_index,
        } = &p
        {
            assert_eq!(damage_list.len(), 3);
            assert_eq!(*current_index, 0);
            assert_eq!(damage_list[2].0, -15);
        } else {
            panic!("expected DamageList variant");
        }
    }

    #[test]
    fn test_condition_serialize_known_byte_layout() {
        // Format: [type:u8][ticks:u32][interval:u32][param:i32][mana:i32][speed:i16][id:i8]
        let c = Condition::new(ConditionType::Poison, 0x04030201, 0x08070605, -1)
            .with_mana_delta(-2)
            .with_speed_delta(0x4321)
            .with_condition_id(0x55);
        let bytes = c.serialize();
        assert_eq!(bytes.len(), 20);
        // ticks le bytes
        assert_eq!(&bytes[1..5], &[0x01, 0x02, 0x03, 0x04]);
        // interval le bytes
        assert_eq!(&bytes[5..9], &[0x05, 0x06, 0x07, 0x08]);
        // param=-1 i32 LE -> all 0xFF
        assert_eq!(&bytes[9..13], &[0xFF, 0xFF, 0xFF, 0xFF]);
        // speed 0x4321 i16 LE
        assert_eq!(&bytes[17..19], &[0x21, 0x43]);
        // condition_id 0x55
        assert_eq!(bytes[19], 0x55);
    }

    #[test]
    fn test_serialize_drops_params_field() {
        // Params nao sao persistidos pela serializacao binaria simples
        let c = Condition::new(ConditionType::Outfit, 10, 1, 0).with_params(
            ConditionParams::OutfitChange {
                look_type: 999,
                look_type_ex: 0,
            },
        );
        let bytes = c.serialize();
        let decoded = Condition::deserialize(&bytes).unwrap();
        // Params foi resetado para None
        assert!(matches!(decoded.params, ConditionParams::None));
    }

    #[test]
    fn test_tick_saturating_sub_at_zero_no_underflow() {
        let mut c = Condition::new(ConditionType::Fire, 0, 1, -5);
        let s = c.tick();
        // Comeca em zero — deve marcar expired sem decrementar abaixo
        assert!(s.expired);
        assert!(!s.should_apply);
        assert_eq!(c.ticks_remaining, 0);
    }

    #[test]
    fn test_long_haste_buff_doesnt_apply_damage() {
        // Haste com ticks alto e param=0 nao causa danos
        let mut c = Condition::new(ConditionType::Haste, 1000, 1, 0).with_speed_delta(80);
        for _ in 0..50 {
            let s = c.tick();
            assert!(!s.should_apply);
            assert!(!s.expired);
        }
    }

    #[test]
    fn test_persistent_filter_in_serialize_excludes_infight() {
        // InFight nao deve persistir
        let c = Condition::new(ConditionType::InFight, 60, 1, 0);
        let bytes = Condition::serialize_list(&[c]);
        // count = 0, length = 2
        assert_eq!(bytes.len(), 2);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sub-id / soul-gain / min-value field coverage
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_condition_default_sub_id_and_min_value() {
        let c = Condition::new(ConditionType::Poison, 4, 1, -5);
        assert_eq!(c.sub_id, 0);
        assert_eq!(c.min_value, 0);
    }

    #[test]
    fn test_with_sub_id_and_with_min_value_builders() {
        let c = Condition::new(ConditionType::Fire, 4, 1, -10)
            .with_sub_id(7)
            .with_min_value(3);
        assert_eq!(c.sub_id, 7);
        assert_eq!(c.min_value, 3);
    }

    #[test]
    fn test_creature_sub_id_roundtrip_via_creature_helpers() {
        // Two SpellCooldown rows on the same creature with distinct sub_ids
        // should both be queryable independently.
        let mut c = Creature::new(99, "Tester".into(), CreatureType::Player);
        c.conditions.push(
            Condition::new(ConditionType::SpellCooldown, 100, 1, 0).with_sub_id(101),
        );
        c.conditions.push(
            Condition::new(ConditionType::SpellCooldown, 200, 1, 0).with_sub_id(202),
        );

        // sub_id 0 = match any
        assert!(c.has_condition_subid(LegacyConditionType::SpellCooldown, 0));
        // exact matches
        assert!(c.has_condition_subid(LegacyConditionType::SpellCooldown, 101));
        assert!(c.has_condition_subid(LegacyConditionType::SpellCooldown, 202));
        // mismatched sub_id
        assert!(!c.has_condition_subid(LegacyConditionType::SpellCooldown, 999));

        // remove only sub_id 101 → 202 must remain.
        assert!(c.remove_condition_subid(LegacyConditionType::SpellCooldown, 101));
        assert!(!c.has_condition_subid(LegacyConditionType::SpellCooldown, 101));
        assert!(c.has_condition_subid(LegacyConditionType::SpellCooldown, 202));

        // remove with sub_id 0 nukes the rest.
        assert!(c.remove_condition_subid(LegacyConditionType::SpellCooldown, 0));
        assert!(!c.has_condition_subid(LegacyConditionType::SpellCooldown, 0));
    }

    #[test]
    fn test_soul_gain_tick_grants_soul_to_player() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        let mut creature =
            Creature::new(7, "Sorcerer".into(), CreatureType::Player);
        creature.position = Position::new(100, 100, 7);
        creature.health = 100;
        creature.health_max = 100;
        // Soul condition with gain=2 every 1 beat (interval=1) — should fire
        // immediately on first tick (4 → 3, 3%1==0 ⇒ apply).
        let mut soul_cond = Condition::new(ConditionType::Soul, 4, 1, 0);
        soul_cond.params = ConditionParams::SoulRegen {
            soul_gain: 2,
            soul_ticks: 1,
        };
        creature.conditions.push(soul_cond);
        world.add_creature(creature);

        let mut player = crate::creatures::player::player::Player::new(7, 1);
        player.health = 100;
        player.health_max = 100;
        player.soul = 50;
        player.cached_max_soul = 100;
        world.players.insert(7, player);

        process_conditions(&mut world);

        // Soul went up by 2; clamped at cached_max_soul=100.
        let p = world.players.get(&7).unwrap();
        assert_eq!(p.soul, 52);
    }

    #[test]
    fn test_min_value_jitter_keeps_dot_within_bounds() {
        // With min_value=2 and param=-10, every tick should pick a damage in
        // [2, 10] (i.e. health drops by between 2 and 10). Run a short tick
        // sequence and verify the cumulative drop respects the range.
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        let mut creature = Creature::new(11, "Rat".into(), CreatureType::Monster);
        creature.position = Position::new(100, 100, 7);
        creature.health = 1000;
        creature.health_max = 1000;
        creature.conditions.push(
            Condition::new(ConditionType::Poison, 3, 1, -10).with_min_value(2),
        );
        world.add_creature(creature);

        let before = world.creatures.get(&11).unwrap().health;
        process_conditions(&mut world);
        let after_one = world.creatures.get(&11).unwrap().health;
        let drop = before - after_one;
        // Each fire deals between 2 and 10 damage.
        assert!(drop >= 2 && drop <= 10, "drop={} out of [2,10]", drop);
    }
}
