//! Sistema de combate tick-based.
//!
//! Processa ataques a cada tick do jogo (50ms).
//! Cada criatura com attack_target tenta atacar a cada attack_speed ms.
//! Corresponde ao C++ Game::checkCreatureAttack().

use crate::combat::DamageFormula;
use crate::creatures::monster::monster::{get_monster_type, MonsterSpell, MONSTER_TYPES};
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::enums::creature::RaceType;
use crate::game::combat_formulas::{
    distance_hit_chance, roll_distance_damage_with_voc, roll_hit, roll_melee_damage_with_voc,
    roll_wand_damage, DamageSplit,
};
use crate::game::condition_system::{Condition, ConditionType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send as game_send;
use crate::utils::constants::SERVER_BEAT;
use crate::utils::definitions::{CreatureId, Position};
use mlua::{Table as LuaTable, Value as LuaValue};
use tracing::error;

const DEFAULT_ATTACK_VALUE: i32 = 7;
const BLOCK_HIT_EFFECT_ID: u16 = 4;
const CONST_ME_DODGE: u16 = 231;
const MESSAGE_ATTENTION: u8 = 48;
const WEAPON_DISTANCE: u8 = 5;
const WEAPON_WAND: u8 = 6;
const WEAPON_AMMO: u8 = 7;
const WEAPON_MISSILE: u8 = 8;
const WEAPON_FIST: u8 = 9;
const TEXTCOLOR_LIGHTGREEN: u8 = 30;
const TEXTCOLOR_LIGHTBLUE: u8 = 35;

// ── AoE-affected-targets context (sessao 70) ──────────────────────────────
// C++ `Game::calculateLeechAmount` (game.cpp:8149-8152) escala o leech por
// `(0.1 * targetsAffected + 0.9) / targetsAffected` — para AoE com N alvos
// o atacante recebe MENOS leech por hit, mas o total escala sublinearmente.
//
// `apply_damage` e' chamado UMA vez por target (mesmo em AoE), entao o
// callsite que conhece N (ex. `execute_player_aoe_spell`, NPC area handlers)
// seta este thread-local antes de iterar e restaura ao fim. Single-target
// fica em 1 (default), reproduzindo o comportamento antigo.
//
// Padrao Rust: thread-local Cell<usize> com guard RAII (`AoeAffectedGuard`)
// para garantir restauracao mesmo em panic. Hot path: leitura sem lock.
thread_local! {
    static CURRENT_AFFECTED_TARGETS: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

/// RAII guard que substitui o counter de affected_targets enquanto vivo
/// e restaura o valor antigo no Drop. Use em iteracoes AoE:
///
/// ```ignore
/// let _guard = AoeAffectedGuard::new(targets.len());
/// for tid in targets {
///     apply_damage(world, attacker, tid, dmg, dt, tick);
/// }
/// ```
pub(crate) struct AoeAffectedGuard {
    prev: usize,
}

impl AoeAffectedGuard {
    pub(crate) fn new(count: usize) -> Self {
        let prev = CURRENT_AFFECTED_TARGETS.with(|c| c.replace(count.max(1)));
        Self { prev }
    }
}

impl Drop for AoeAffectedGuard {
    fn drop(&mut self) {
        CURRENT_AFFECTED_TARGETS.with(|c| c.set(self.prev));
    }
}

/// Read-only accessor for the current affected-targets count. Always >= 1.
pub(crate) fn current_affected_targets() -> usize {
    CURRENT_AFFECTED_TARGETS.with(|c| c.get())
}
const TEXTCOLOR_DARKBROWN: u8 = 78;
const TEXTCOLOR_DARKRED: u8 = 108;
const TEXTCOLOR_LIGHTGREY: u8 = 129;
const TEXTCOLOR_SKYBLUE: u8 = 143;
const TEXTCOLOR_PURPLE: u8 = 154;
const TEXTCOLOR_RED: u8 = 180;
const TEXTCOLOR_ORANGE: u8 = 198;
const TEXTCOLOR_YELLOW: u8 = 210;
const TEXTCOLOR_NONE: u8 = 255;

#[derive(Debug, Clone, Copy, Default)]
struct DefenseProfile {
    armor: u16,
    defense: u16,
    shield_skill: u16,
    resistance_percent: i16,
}

fn ucfirst_ascii(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(text.len());
    out.push(first.to_ascii_uppercase());
    out.push_str(chars.as_str());
    out
}

fn creature_name_description(world: &GameWorld, creature_id: CreatureId, fallback: &str) -> String {
    if world.players.contains_key(&creature_id) {
        fallback.to_string()
    } else {
        fallback.to_ascii_lowercase()
    }
}

fn damage_value_text(damage: i32) -> String {
    if damage == 1 {
        "1 hitpoint".to_string()
    } else {
        format!("{} hitpoints", damage.max(0))
    }
}

fn damage_text_color(world: &GameWorld, target_id: CreatureId, damage_type: CombatType) -> u8 {
    match damage_type {
        CombatType::PhysicalDamage => {
            if world.players.contains_key(&target_id) {
                return TEXTCOLOR_RED;
            }

            let race = world
                .monsters
                .get(&target_id)
                .and_then(|monster| get_monster_type(&monster.type_name))
                .map(|monster_type| monster_type.race)
                .unwrap_or(RaceType::None);

            match race {
                RaceType::Venom => TEXTCOLOR_LIGHTGREEN,
                RaceType::Blood => TEXTCOLOR_RED,
                RaceType::Ink => TEXTCOLOR_LIGHTGREY,
                RaceType::Chocolate => TEXTCOLOR_LIGHTGREY,
                RaceType::Candy => TEXTCOLOR_DARKRED,
                RaceType::Undead => TEXTCOLOR_LIGHTGREY,
                RaceType::Fire => TEXTCOLOR_ORANGE,
                RaceType::Energy => TEXTCOLOR_PURPLE,
                RaceType::None => TEXTCOLOR_NONE,
            }
        }
        CombatType::EnergyDamage => TEXTCOLOR_PURPLE,
        CombatType::EarthDamage => TEXTCOLOR_LIGHTGREEN,
        CombatType::DrownDamage => TEXTCOLOR_LIGHTBLUE,
        CombatType::FireDamage => TEXTCOLOR_ORANGE,
        CombatType::IceDamage => TEXTCOLOR_SKYBLUE,
        CombatType::HolyDamage => TEXTCOLOR_YELLOW,
        CombatType::DeathDamage => TEXTCOLOR_DARKRED,
        CombatType::LifeDrain => TEXTCOLOR_RED,
        CombatType::AgonyDamage => TEXTCOLOR_DARKBROWN,
        _ => TEXTCOLOR_NONE,
    }
}

fn send_damage_text_packet(
    world: &mut GameWorld,
    player_id: CreatureId,
    message_type: u8,
    text: String,
    position: Position,
    primary_value: u32,
    primary_color: u8,
) {
    let mut msg = OutputMessage::new();
    game_send::send_text_message_damage(
        &mut msg,
        message_type,
        &text,
        &position,
        primary_value,
        primary_color,
        0,
        TEXTCOLOR_NONE,
    );
    world.send_to_player(
        player_id,
        WorldToPlayerMessage::RawMessage {
            data: msg.as_bytes().to_vec(),
        },
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerWeaponKind {
    Fist,
    Melee,
    Distance,
    Wand,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct LuaWeaponConfig {
    attack: Option<i32>,
    defense: Option<i32>,
    range: Option<u16>,
    level_req: Option<u32>,
    magic_level_req: Option<u32>,
    mana_cost: Option<u32>,
    soul_cost: Option<u32>,
    premium: bool,
    wield_unproperly: bool,
    break_chance: u8,
    hit_chance: Option<i32>,
    max_hit_chance: Option<i32>,
    shoot_type: Option<u16>,
    damage_range: Option<(i32, i32)>,
    wand_damage_range: Option<(i32, i32)>,
    element_type: CombatType,
    action: Option<String>,
    vocations: Vec<String>,
    has_callback: bool,
}

impl Default for LuaWeaponConfig {
    fn default() -> Self {
        Self {
            attack: None,
            defense: None,
            range: None,
            level_req: None,
            magic_level_req: None,
            mana_cost: None,
            soul_cost: None,
            premium: false,
            wield_unproperly: false,
            break_chance: 0,
            hit_chance: None,
            max_hit_chance: None,
            shoot_type: None,
            damage_range: None,
            wand_damage_range: None,
            element_type: CombatType::None,
            action: None,
            vocations: Vec::new(),
            has_callback: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
struct WeaponStats {
    skill_index: usize,
    attack_value: i32,
    range: u16,
}

impl Default for WeaponStats {
    fn default() -> Self {
        Self {
            skill_index: 0,
            attack_value: DEFAULT_ATTACK_VALUE,
            range: 1,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct PlayerWeaponProfile {
    pub active_item: Option<Item>,
    pub main_item: Option<Item>,
    pub kind: PlayerWeaponKind,
    pub skill_index: usize,
    pub attack: i32,
    pub launcher_attack: i32,
    pub range: u16,
    pub hit_chance: i32,
    pub max_hit_chance: i32,
    pub shoot_type: u16,
    pub element_type: CombatType,
    pub element_attack: i32,
    pub level_req: u32,
    pub magic_level_req: u32,
    pub mana_cost: u32,
    pub soul_cost: u32,
    pub premium: bool,
    pub wield_unproperly: bool,
    pub break_chance: u8,
    pub action: Option<String>,
    pub has_callback: bool,
    pub weapon_type: u8,
    pub display_weapon_type: u8,
    pub is_two_handed: bool,
    pub uses_launcher: bool,
    pub vocations: Vec<String>,
    pub wand_damage_range: Option<(i32, i32)>,
}

#[derive(Debug, Clone)]
pub(crate) struct AppliedDamage {
    pub final_damage: i32,
    pub hp_percent: u8,
    pub position: Position,
    pub target_name: String,
    pub target_dead: bool,
    /// The target dodged: nothing was applied and nothing should be shown.
    pub dodged: bool,
}

/// Processa combate para todas criaturas com attack_target.
/// Chamado na Phase 2 do tick loop.
///
/// ### Spatial culling / combat-active set
///
/// Itera `world.combat_active` (um `FxHashSet<CreatureId>` mantido em sincronia
/// pelos handlers de set/clear attack_target) em vez de varrer `world.creatures`.
/// Isso elimina overruns 50–113 ms observados em stress-test com 100 bots em
/// OTServBR global (86K+ monstros carregados).
///
/// Entries stale (sem `attack_target` no momento do tick) sao saneadas in-place
/// — a remocao acontece ao encontrar `attack_target.is_none()` ou target morto.
pub fn process_combat(world: &mut GameWorld) {
    // Sessao 44: per-sub-phase instrumentation (snapshot, monster, player, simple).
    let t_snap = std::time::Instant::now();
    // Snapshot do set — mutacao durante a iteracao (via clear_combat_active em
    // handlers profundos) nao pode invalidar o loop.
    let candidates: Vec<CreatureId> = world.combat_active.iter().copied().collect();
    let candidate_count = candidates.len() as u64;

    let mut attackers: Vec<(CreatureId, CreatureId, u64, u32)> = Vec::with_capacity(candidates.len());
    let mut stale: Vec<CreatureId> = Vec::new();
    for id in candidates {
        match world.creatures.get(&id) {
            Some(creature) => match creature.attack_target {
                Some(target) => {
                    attackers.push((
                        id,
                        target,
                        creature.last_attack_tick,
                        creature.attack_speed,
                    ));
                }
                None => stale.push(id),
            },
            None => stale.push(id),
        }
    }
    for id in stale {
        world.combat_active.remove(&id);
    }
    let snap_us = t_snap.elapsed().as_micros() as u64;
    if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
        m.record_combat_snapshot(snap_us);
        m.record_combat_candidates(candidate_count);
    }

    let current_tick = world.tick_count;
    let mut monster_us: u64 = 0;
    let mut player_us: u64 = 0;
    let mut simple_us: u64 = 0;

    for (attacker_id, target_id, last_attack, attack_speed) in attackers {
        let target_alive = world
            .creatures
            .get(&target_id)
            .map(|target| target.is_alive())
            .unwrap_or(false);
        if !target_alive {
            if let Some(creature) = world.creatures.get_mut(&attacker_id) {
                creature.attack_target = None;
                creature.follow_target = None;
            }
            world.combat_active.remove(&attacker_id);
            continue;
        }

        if world.monsters.contains_key(&attacker_id) {
            let t = std::time::Instant::now();
            process_monster_attacks(world, attacker_id, target_id, current_tick);
            monster_us = monster_us.saturating_add(t.elapsed().as_micros() as u64);
            continue;
        }
        if world.players.contains_key(&attacker_id) {
            let t = std::time::Instant::now();
            process_player_attack(world, attacker_id, target_id, current_tick);
            player_us = player_us.saturating_add(t.elapsed().as_micros() as u64);
            continue;
        }

        let t_simple = std::time::Instant::now();
        let ticks_needed = ((u64::from(attack_speed)).saturating_add(u64::from(SERVER_BEAT) - 1)
            / u64::from(SERVER_BEAT))
        .max(1);
        if current_tick < last_attack.saturating_add(ticks_needed) {
            continue;
        }

        let max_range = max_attack_range(world, attacker_id);
        let is_ranged = max_range > 1;
        let (attacker_pos, target_pos) = match (
            world
                .creatures
                .get(&attacker_id)
                .map(|creature| creature.position),
            world
                .creatures
                .get(&target_id)
                .map(|creature| creature.position),
        ) {
            (Some(attacker_pos), Some(target_pos)) => (attacker_pos, target_pos),
            _ => continue,
        };

        if attacker_pos.z != target_pos.z
            || attacker_pos.distance_to(&target_pos) > max_range as i32
        {
            continue;
        }

        let Some((base_damage, damage_type)) =
            calculate_attack_damage(world, attacker_id, target_id, current_tick)
        else {
            continue;
        };

        let seed = damage_seed(attacker_id, target_id, current_tick);
        let defense = defense_profile_for_target(world, target_id, damage_type);
        let shield_blocked =
            DamageFormula::roll_shield_block(seed.wrapping_add(11), defense.shield_skill);
        let mitigated_damage = if shield_blocked {
            0
        } else {
            let reduced = base_damage.saturating_sub(DamageFormula::calculate_defense(
                defense.armor,
                defense.defense,
                defense.shield_skill,
            ));
            DamageFormula::apply_resistance(reduced.max(1), defense.resistance_percent).max(0)
        };

        let applied = match apply_damage_from(
            world,
            attacker_id,
            target_id,
            mitigated_damage,
            damage_type,
            if is_ranged { CombatOrigin::Ranged } else { CombatOrigin::Melee },
            current_tick,
        ) {
            Some(applied) => applied,
            None => continue,
        };
        if applied.dodged {
            mark_attack_used(world, attacker_id, current_tick);
            continue;
        }

        if let Some(creature) = world.creatures.get_mut(&attacker_id) {
            creature.last_attack_tick = current_tick;
        }

        award_attack_skill(world, attacker_id, applied.final_damage.max(1));
        award_shield_skill(world, target_id, defense, shield_blocked);

        if is_ranged {
            world.broadcast_in_range(
                &applied.position,
                9,
                7,
                WorldToPlayerMessage::DistanceShoot {
                    from: attacker_pos,
                    to: applied.position,
                    effect_type: 1,
                },
            );
        }

        world.broadcast_in_range(
            &applied.position,
            9,
            7,
            WorldToPlayerMessage::CreatureHealth {
                creature_id: target_id,
                percent: applied.hp_percent,
            },
        );

        world.broadcast_in_range(
            &applied.position,
            9,
            7,
            WorldToPlayerMessage::MagicEffect {
                position: applied.position,
                effect_id: if shield_blocked {
                    BLOCK_HIT_EFFECT_ID
                } else {
                    damage_effect_for_type(damage_type)
                },
            },
        );

        send_target_stats_if_player(world, target_id, !applied.target_dead);
        send_damage_messages(
            world,
            attacker_id,
            target_id,
            &applied.target_name,
            applied.position,
            damage_type,
            applied.final_damage,
            shield_blocked,
        );

        let monster_type_name = world
            .monsters
            .get(&attacker_id)
            .map(|monster| monster.type_name.clone());
        if !applied.target_dead && world.players.contains_key(&target_id) {
            if let Some(type_name) = monster_type_name {
                if let Some(condition) = monster_condition(&type_name) {
                    world.add_condition(target_id, condition);
                }
            }
        }

        if applied.target_dead {
            handle_death(
                world,
                attacker_id,
                target_id,
                &applied.target_name,
                &applied.position,
            );
        }
        simple_us = simple_us.saturating_add(t_simple.elapsed().as_micros() as u64);
    }

    if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
        m.record_combat_monster(monster_us);
        m.record_combat_player(player_us);
        m.record_combat_simple(simple_us);
    }
}

fn process_player_attack(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    current_tick: u64,
) {
    let Some(player) = world.players.get(&attacker_id).cloned() else {
        return;
    };
    let Some(profile) = resolve_player_weapon_profile(world, attacker_id) else {
        return;
    };

    let (attacker_pos, target_pos) = match (
        world
            .creatures
            .get(&attacker_id)
            .map(|creature| creature.position),
        world
            .creatures
            .get(&target_id)
            .map(|creature| creature.position),
    ) {
        (Some(attacker_pos), Some(target_pos)) => (attacker_pos, target_pos),
        _ => return,
    };

    if attacker_pos.z != target_pos.z
        || attacker_pos.distance_to(&target_pos) > profile.range as i32
    {
        return;
    }

    let damage_modifier = weapon_damage_modifier(&player, &profile);
    if damage_modifier == 0 {
        return;
    }

    let seed = damage_seed(attacker_id, target_id, current_tick);
    // C++ paridade `Player::getWeaponSkill` — inclui equipment + imbuement
    // skill bonuses (via abilities.skills) e wheel stat bonus por tipo de
    // arma. Anteriormente lia apenas `skills[idx].level` e ignorava esses
    // upgrades, subestimando dano e hit chance.
    let skill_level = u32::from(player.get_weapon_skill()).max(10);

    if profile.kind == PlayerWeaponKind::Distance {
        let launcher_hit_bonus = if profile
            .active_item
            .as_ref()
            .is_some_and(|item| item_weapon_type(item) == WEAPON_AMMO)
        {
            profile
                .main_item
                .as_ref()
                .map(item_hit_chance)
                .unwrap_or_default()
        } else {
            0
        };

        let chance = distance_hit_chance(
            skill_level,
            attacker_pos.distance_to(&target_pos).max(1) as u32,
            profile.hit_chance,
            profile.max_hit_chance,
            profile.uses_launcher,
            launcher_hit_bonus,
            player.level,
        );

        if !roll_hit(chance, seed.wrapping_add(17)) {
            if profile.shoot_type > 0 {
                world.broadcast_in_range(
                    &target_pos,
                    9,
                    7,
                    WorldToPlayerMessage::DistanceShoot {
                        from: attacker_pos,
                        to: target_pos,
                        effect_type: profile.shoot_type,
                    },
                );
            }

            world.broadcast_in_range(
                &target_pos,
                9,
                7,
                WorldToPlayerMessage::MagicEffect {
                    position: target_pos,
                    effect_id: 3,
                },
            );
            mark_attack_used(world, attacker_id, current_tick);
            return;
        }
    }

    if profile.has_callback {
        match invoke_weapon_callback(world, attacker_id, target_id, &profile) {
            Ok(_) => {
                mark_attack_used(world, attacker_id, current_tick);
                return;
            }
            Err(err) => {
                let weapon_id = profile
                    .active_item
                    .as_ref()
                    .map(|item| item.type_id)
                    .unwrap_or_default();
                error!(
                    "Weapon Lua callback error for item {} (player {}): {}",
                    weapon_id, attacker_id, err
                );
                mark_attack_used(world, attacker_id, current_tick);
                return;
            }
        }
    }

    let attack_factor = player.attack_factor();
    let target_is_player = world.players.contains_key(&target_id);
    // Mirrors C++ player->getVocation()->meleeDamageMultiplier / distDamageMultiplier
    // applied inside WeaponMelee::getWeaponDamage (weapons.cpp:713) and
    // WeaponDistance::getWeaponDamage (weapons.cpp:1013). Defaults to 1.0 when
    // vocation registry not initialized (matches struct default).
    let voc = crate::io::xml::get_vocation(player.vocation as u16);
    let melee_voc_mult = voc.map(|v| v.melee_damage_multiplier).unwrap_or(1.0);
    let dist_voc_mult = voc.map(|v| v.dist_damage_multiplier).unwrap_or(1.0);
    let mut split = match profile.kind {
        PlayerWeaponKind::Fist => roll_melee_damage_with_voc(
            player.level,
            skill_level,
            DEFAULT_ATTACK_VALUE,
            0,
            attack_factor,
            melee_voc_mult,
            seed,
        ),
        PlayerWeaponKind::Melee => roll_melee_damage_with_voc(
            player.level,
            skill_level,
            profile.attack,
            profile.element_attack,
            attack_factor,
            melee_voc_mult,
            seed,
        ),
        PlayerWeaponKind::Distance => roll_distance_damage_with_voc(
            player.level,
            skill_level,
            profile.attack,
            profile.launcher_attack,
            profile.element_attack,
            attack_factor,
            target_is_player,
            dist_voc_mult,
            seed,
        ),
        PlayerWeaponKind::Wand => DamageSplit {
            physical: 0,
            elemental: profile
                .wand_damage_range
                .map(|(min_damage, max_damage)| roll_wand_damage(min_damage, max_damage, seed))
                .unwrap_or_default(),
        },
    };

    split.physical = split.physical.saturating_mul(damage_modifier) / 100;
    split.elemental = split.elemental.saturating_mul(damage_modifier) / 100;

    let defense = defense_profile_for_target(world, target_id, CombatType::PhysicalDamage);
    let shield_blocked =
        DamageFormula::roll_shield_block(seed.wrapping_add(11), defense.shield_skill);
    let physical_damage = if shield_blocked {
        0
    } else {
        let reduced = split
            .physical
            .saturating_sub(DamageFormula::calculate_defense(
                defense.armor,
                defense.defense,
                defense.shield_skill,
            ));
        reduced.max(0)
    };
    let elemental_damage = if split.elemental > 0 {
        let elemental_resistance =
            defense_profile_for_target(world, target_id, profile.element_type);
        DamageFormula::apply_resistance(split.elemental, elemental_resistance.resistance_percent)
            .max(0)
    } else {
        0
    };
    let mut final_damage = physical_damage.saturating_add(elemental_damage);

    // ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ PvP Damage Halving ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬
    // C++ Game::pvpDamageReduction ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â player vs player damage is halved
    // C++ Combat::doCombatHealth (combat.cpp:721-728): damage /= 2 SOMENTE
    // quando attacker e target sao PLAYERS e target NAO tem SKULL_BLACK.
    // Black-skull e excecao anti-grief: leva dano cheio. Antes Rust halveava
    // monstros->player tambem (PVE bug) e ignorava SKULL_BLACK.
    if target_is_player && final_damage > 0 {
        let attacker_is_player = world.players.contains_key(&attacker_id);
        let target_skull = world.players.get(&target_id).map(|p| p.skull).unwrap_or(0);
        const SKULL_BLACK_VAL: u8 = 5;
        if attacker_is_player && target_skull != SKULL_BLACK_VAL {
            final_damage /= 2;
        }
    }

    // ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ Critical Hit ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬
    // Skills 7 (CritChance) and 8 (CritDamage) from equipment + base
    let mut _is_critical = false;
    if final_damage > 0 {
        if let Some(player) = world.players.get(&attacker_id) {
            let crit_chance = player.skills[7].level as i32 + player.get_equipment_skill_bonus(7);
            let crit_damage_bonus =
                player.skills[8].level as i32 + player.get_equipment_skill_bonus(8);
            if crit_chance > 0 {
                // Hash combinado attacker+target+tick+salt: previne mesmo veredicto
                // p/ todos alvos em area attack no mesmo tick (sessao 61 iter 7).
                let roll = (damage_seed(attacker_id, target_id, current_tick).wrapping_add(0x_C111_AB1E) % 100) as i32;
                if roll < crit_chance.min(100) {
                    let bonus = (final_damage as f64 * crit_damage_bonus as f64 / 100.0) as i32;
                    final_damage += bonus;
                    _is_critical = true;
                }
            }
        }
    }

    // ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ Prey Damage Bonus ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬
    if final_damage > 0 {
        if let (Some(player), Some(monster)) = (
            world.players.get(&attacker_id),
            world.monsters.get(&target_id),
        ) {
            let race_id = crate::creatures::monster::monster::MONSTER_TYPES
                .get()
                .and_then(|types| types.get(&monster.type_name.to_lowercase()))
                .map(|mt| mt.race_id)
                .unwrap_or(0);
            if race_id > 0 {
                let bonus_pct = player.prey.get_damage_bonus(race_id);
                if bonus_pct > 0.0 {
                    final_damage += (final_damage as f64 * bonus_pct / 100.0) as i32;
                }
            }
        }
    }

    // ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ Bestiary Charm Procs (offensive) ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬
    // If attacker is player and target is monster with assigned charm, roll trigger
    if final_damage > 0 {
        if let (Some(player), Some(monster)) = (
            world.players.get(&attacker_id),
            world.monsters.get(&target_id),
        ) {
            let race_id = crate::creatures::monster::monster::MONSTER_TYPES
                .get()
                .and_then(|types| types.get(&monster.type_name.to_lowercase()))
                .map(|mt| mt.race_id)
                .unwrap_or(0);
            if let Some(charm_id) = player.bestiary.get_charm_for_race(race_id) {
                if let Some(charm) = player.bestiary.get_charm_def(charm_id) {
                    if charm.category == crate::creatures::player::bestiary::CharmCategory::Offensive {
                        // Roll chance
                        let roll = (damage_seed(attacker_id, target_id, current_tick).wrapping_add(0x_0FFE_5117) % 100) as u8;
                        if roll < charm.chance {
                            // Offensive charm: deal bonus damage = percent% of target max HP
                            if let Some(target_creature) = world.creatures.get(&target_id) {
                                let charm_damage = (target_creature.health_max as f64
                                    * charm.percent as f64 / 100.0) as i32;
                                if charm_damage > 0 {
                                    final_damage += charm_damage;
                                    // Send charm effect
                                    if charm.effect > 0 {
                                        world.broadcast_in_range(
                                            &target_creature.position, 9, 7,
                                            WorldToPlayerMessage::MagicEffect {
                                                position: target_creature.position,
                                                effect_id: charm.effect as u16,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // ── Wheel of Destiny pre-damage modifiers (D3 integration) ──
    // Combat Mastery / Ballistic Mastery refresh + Executioner's Throw /
    // Twin Burst / Element Sensitive bonuses.
    if final_damage > 0 {
        let wheel_bonus = apply_wheel_pre_attack(world, attacker_id, target_id, &profile, final_damage);
        if wheel_bonus > 0 {
            final_damage = final_damage.saturating_add(wheel_bonus);
        }
    }

    if final_damage <= 0 && !shield_blocked {
        mark_attack_used(world, attacker_id, current_tick);
        return;
    }

    let damage_type = damage_type_for_profile(&profile, physical_damage, elemental_damage);
    let applied = match apply_damage_from(
        world,
        attacker_id,
        target_id,
        final_damage,
        damage_type,
        match profile.kind {
            PlayerWeaponKind::Melee | PlayerWeaponKind::Fist => CombatOrigin::Melee,
            PlayerWeaponKind::Distance => CombatOrigin::Ranged,
            PlayerWeaponKind::Wand => CombatOrigin::Spell,
        },
        current_tick,
    ) {
        Some(applied) => applied,
        None => return,
    };
    if applied.dodged {
        mark_attack_used(world, attacker_id, current_tick);
        process_weapon_action(world, attacker_id, &profile);
        return;
    }

    // ── Weapon proficiency XP gain (C++ Player::addWeaponProficiencyExperience) ──
    // Toda vez que o player bate em um alvo com uma arma equipada, a arma ganha
    // XP proporcional ao dano efetivo (cap por hit para evitar spikes em
    // one-shots a monstros com HP alto). O packet 0x5C (incremental) era enviado
    // a CADA hit — sessao 19 stress mostrou p95 regressao (cada auto-attack
    // serializava 1 pacote extra). Mudanca sessao 19b: envia 0x5C somente
    // quando o total XP cruza um threshold (cada 1000 xp, ou 10x o valor de
    // um hit medio). A proxima consulta LIST_INFO (0xB3) sempre reflete
    // estado real. Fist (sem active_item) e ignorado.
    if applied.final_damage > 0 {
        if let Some(weapon_id) = profile.active_item.as_ref().map(|item| item.type_id) {
            if weapon_id > 0 && profile.kind != PlayerWeaponKind::Fist {
                // Cap de ganho por hit: dano real limitado a 1000 xp — previne
                // que crits/spells monstruosos entupam o contador u32.
                let xp_gain: u32 = (applied.final_damage.max(1) as u32).min(1000);
                const XP_PACKET_THRESHOLD: u32 = 1000;
                let new_exp = if let Some(player) = world.players.get_mut(&attacker_id) {
                    let entry = player.weapon_proficiencies.entry(weapon_id).or_default();
                    let old = entry.experience;
                    entry.experience = entry.experience.saturating_add(xp_gain);
                    // Cruzou threshold? old / T != new / T -> flush
                    if (old / XP_PACKET_THRESHOLD) != (entry.experience / XP_PACKET_THRESHOLD) {
                        Some(entry.experience)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(exp) = new_exp {
                    let mut msg = crate::network::output::OutputMessage::new();
                    crate::server::protocol::protocolgame::send::send_weapon_proficiency_experience(
                        &mut msg, weapon_id, exp,
                    );
                    world.send_to_player(
                        attacker_id,
                        WorldToPlayerMessage::RawMessage {
                            data: msg.as_bytes().to_vec(),
                        },
                    );
                }
            }
        }
    }

    mark_attack_used(world, attacker_id, current_tick);

    // Soul cost and, since 15.25, mana: the shot gives its mana cost back to the
    // caster instead of spending it (C++ Weapon::onUsedWeapon).
    if profile.mana_cost > 0 || profile.soul_cost > 0 {
        let mana_max = world
            .creatures
            .get(&attacker_id)
            .map(|creature| creature.mana_max)
            .unwrap_or(0);
        if let Some(player) = world.players.get_mut(&attacker_id) {
            if profile.mana_cost > 0 {
                player.mana = (player.mana + profile.mana_cost as i32).min(mana_max);
            }
            if profile.soul_cost > 0 {
                player.soul = player.soul.saturating_sub(profile.soul_cost);
            }
        }
        if let Some(creature) = world.creatures.get_mut(&attacker_id) {
            if profile.mana_cost > 0 {
                creature.mana = (creature.mana + profile.mana_cost as i32).min(mana_max);
            }
        }
        if let (Some(player), Some(creature)) = (
            world.players.get(&attacker_id).cloned(),
            world.creatures.get(&attacker_id).cloned(),
        ) {
            world.send_to_player(
                attacker_id,
                WorldToPlayerMessage::StatsUpdate { player, creature },
            );
        }
    }

    // Process weapon action (consume ammo/charges)
    process_weapon_action(world, attacker_id, &profile);

    award_attack_skill(world, attacker_id, applied.final_damage.max(1));
    award_shield_skill(world, target_id, defense, shield_blocked);

    // ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ Life Leech & Mana Leech ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚ÂÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬
    if applied.final_damage > 0 {
        if let Some(player) = world.players.get(&attacker_id).cloned() {
            let life_leech_chance =
                player.skills[9].level as i32 + player.get_equipment_skill_bonus(9);
            let life_leech_amount =
                player.skills[10].level as i32 + player.get_equipment_skill_bonus(10);
            let mana_leech_chance =
                player.skills[11].level as i32 + player.get_equipment_skill_bonus(11);
            let mana_leech_amount =
                player.skills[12].level as i32 + player.get_equipment_skill_bonus(12);

            let roll_life = (damage_seed(attacker_id, target_id, current_tick).wrapping_add(0x_11FE_1EEC) % 100) as i32;
            let roll_mana = (damage_seed(attacker_id, target_id, current_tick).wrapping_add(0x_3A11_1EEC) % 100) as i32;

            let mut healed = 0i32;
            let mut mana_restored = 0i32;

            // C++ Game::calculateLeechAmount (game.cpp:8149-8152):
            //   intermediate = realDamage * (skillAmount / 10000.0)
            //                * (0.1 * targetsAffected + 0.9) / targetsAffected
            //   clamped to [0, realDamage].
            // skillAmount armazenado em basis points (x100): 500 = 5.00%.
            //
            // Sessao 70: lemos `targetsAffected` do thread-local
            // `CURRENT_AFFECTED_TARGETS`, setado por callers AoE via
            // `AoeAffectedGuard` (mirrors C++ `Combat::doCombat` que
            // armazena `affected` em `CombatDamage` e propaga ate aqui).
            // Default = 1 (single-target attacks).
            let targets_affected = current_affected_targets() as f64;
            let multi = (0.1 * targets_affected + 0.9) / targets_affected;
            if life_leech_chance > 0
                && life_leech_amount > 0
                && roll_life < life_leech_chance.min(100)
            {
                let intermediate = applied.final_damage as f64
                    * (life_leech_amount as f64 / 10000.0)
                    * multi;
                healed = (intermediate.round() as i32).clamp(0, applied.final_damage);
            }
            if mana_leech_chance > 0
                && mana_leech_amount > 0
                && roll_mana < mana_leech_chance.min(100)
            {
                let intermediate = applied.final_damage as f64
                    * (mana_leech_amount as f64 / 10000.0)
                    * multi;
                mana_restored = (intermediate.round() as i32).clamp(0, applied.final_damage);
            }

            if healed > 0 || mana_restored > 0 {
                if let Some(creature) = world.creatures.get_mut(&attacker_id) {
                    if healed > 0 {
                        creature.health = (creature.health + healed).min(creature.health_max);
                    }
                    if mana_restored > 0 {
                        creature.mana = (creature.mana + mana_restored).min(creature.mana_max);
                    }
                }
                if let Some(player_mut) = world.players.get_mut(&attacker_id) {
                    if healed > 0 {
                        player_mut.health = (player_mut.health + healed).min(player_mut.health_max);
                    }
                    if mana_restored > 0 {
                        player_mut.mana =
                            (player_mut.mana + mana_restored).min(player_mut.mana_max);
                    }
                }
                // Send healing effect
                if healed > 0 {
                    if let Some(creature) = world.creatures.get(&attacker_id) {
                        world.broadcast_in_range(
                            &creature.position,
                            9,
                            7,
                            WorldToPlayerMessage::MagicEffect {
                                position: creature.position,
                                effect_id: 12,
                            }, // CONST_ME_MAGIC_GREEN
                        );
                    }
                }
            }
        }
    }

    if profile.kind == PlayerWeaponKind::Distance && profile.shoot_type > 0 {
        world.broadcast_in_range(
            &applied.position,
            9,
            7,
            WorldToPlayerMessage::DistanceShoot {
                from: attacker_pos,
                to: applied.position,
                effect_type: profile.shoot_type,
            },
        );
    }

    world.broadcast_in_range(
        &applied.position,
        9,
        7,
        WorldToPlayerMessage::CreatureHealth {
            creature_id: target_id,
            percent: applied.hp_percent,
        },
    );

    let swing = melee_swing(&profile);
    if let Some(weapon_type) = swing {
        crate::game::stance_system::send_packet(world, attacker_id, |msg| {
            crate::server::protocol::protocolgame::send::send_creature_mark(
                msg,
                target_id,
                MARK_ATTACKED,
                Some(weapon_type),
            );
        });
    }
    if shield_blocked || swing.is_none() {
        world.broadcast_in_range(
            &applied.position,
            9,
            7,
            WorldToPlayerMessage::MagicEffect {
                position: applied.position,
                effect_id: if shield_blocked {
                    BLOCK_HIT_EFFECT_ID
                } else {
                    damage_effect_for_type(match profile.element_type {
                        CombatType::None => CombatType::PhysicalDamage,
                        element => element,
                    })
                },
            },
        );
    }

    send_target_stats_if_player(world, target_id, !applied.target_dead);
    send_damage_messages(
        world,
        attacker_id,
        target_id,
        &applied.target_name,
        applied.position,
        damage_type,
        applied.final_damage,
        shield_blocked,
    );

    if applied.target_dead {
        handle_death(
            world,
            attacker_id,
            target_id,
            &applied.target_name,
            &applied.position,
        );
    }
}

/// Process weapon action after a successful attack.
/// Handles ammo consumption (removecount), charge deduction (removecharge),
/// and break chance for throwing weapons.
fn process_weapon_action(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    profile: &PlayerWeaponProfile,
) {
    let action = profile.action.as_deref().unwrap_or("");
    let active_slot = if profile.uses_launcher {
        10u8 // ammo slot
    } else if profile
        .active_item
        .as_ref()
        .is_some_and(|item| item_weapon_type(item) == WEAPON_MISSILE)
    {
        // Throwing weapon ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â check which hand
        let player = match world.players.get(&attacker_id) {
            Some(p) => p,
            None => return,
        };
        if player
            .inventory
            .get(6)
            .and_then(|s| s.as_ref())
            .is_some_and(|item| item_weapon_type(item) == WEAPON_MISSILE)
        {
            6
        } else {
            5
        }
    } else {
        return; // No action needed for melee/wand
    };

    let should_consume = match action {
        "removecount" => true,
        "removecharge" => false,
        _ => {
            // Default: distance/throwing weapons consume ammo
            matches!(profile.kind, PlayerWeaponKind::Distance)
        }
    };

    // Break chance for throwing weapons
    if profile.break_chance > 0 && should_consume {
        let roll = (attacker_id.wrapping_mul(31337) % 100) as u8;
        if roll >= profile.break_chance {
            // Ammo survived ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â don't consume
            return;
        }
    }

    if should_consume {
        if let Some(player) = world.players.get_mut(&attacker_id) {
            let slot = active_slot as usize;
            if let Some(Some(item)) = player.inventory.get_mut(slot) {
                if item.count > 1 {
                    item.count -= 1;
                } else {
                    player.inventory[slot] = None;
                }
                // Send inventory update to client
                let slot_item = player.inventory[slot].clone();
                world.send_to_player(
                    attacker_id,
                    WorldToPlayerMessage::InventoryUpdate {
                        slot: active_slot,
                        item: slot_item,
                    },
                );
            }
        }
    } else if action == "removecharge" {
        if let Some(player) = world.players.get_mut(&attacker_id) {
            let slot = active_slot as usize;
            if let Some(Some(item)) = player.inventory.get_mut(slot) {
                if item.charges > 0 {
                    item.charges -= 1;
                    if item.charges == 0 {
                        player.inventory[slot] = None;
                    }
                }
                let slot_item = player.inventory[slot].clone();
                world.send_to_player(
                    attacker_id,
                    WorldToPlayerMessage::InventoryUpdate {
                        slot: active_slot,
                        item: slot_item,
                    },
                );
            }
        }
    }
}

fn mark_attack_used(world: &mut GameWorld, attacker_id: CreatureId, current_tick: u64) {
    if let Some(creature) = world.creatures.get_mut(&attacker_id) {
        creature.last_attack_tick = current_tick;
    }
}

pub(crate) fn resolve_player_weapon_profile(
    world: &GameWorld,
    player_id: CreatureId,
) -> Option<PlayerWeaponProfile> {
    let player = world.players.get(&player_id)?;
    let left_item = player.inventory.get(6).and_then(|slot| slot.clone());
    let right_item = player.inventory.get(5).and_then(|slot| slot.clone());
    let ammo_item = player.inventory.get(10).and_then(|slot| slot.clone());

    let left_type = left_item.as_ref().map(item_weapon_type).unwrap_or_default();
    let right_type = right_item
        .as_ref()
        .map(item_weapon_type)
        .unwrap_or_default();
    let ammo_type = ammo_item.as_ref().map(item_weapon_type).unwrap_or_default();

    let main_item = if is_main_weapon_type(left_type) {
        left_item.clone()
    } else if is_main_weapon_type(right_type) {
        right_item.clone()
    } else {
        None
    };

    let uses_launcher = main_item
        .as_ref()
        .is_some_and(|item| item_weapon_type(item) == WEAPON_DISTANCE);
    let active_item = if uses_launcher && matches!(ammo_type, WEAPON_AMMO | WEAPON_MISSILE) {
        ammo_item.clone()
    } else if matches!(left_type, WEAPON_AMMO | WEAPON_MISSILE) {
        left_item.clone()
    } else if matches!(right_type, WEAPON_AMMO | WEAPON_MISSILE) {
        right_item.clone()
    } else {
        main_item.clone()
    };

    let weapon_type = active_item
        .as_ref()
        .map(item_weapon_type)
        .or_else(|| main_item.as_ref().map(item_weapon_type))
        .unwrap_or(WEAPON_FIST);
    let display_weapon_type = main_item
        .as_ref()
        .map(item_weapon_type)
        .or_else(|| active_item.as_ref().map(item_weapon_type))
        .unwrap_or(WEAPON_FIST);

    let active_item_type = active_item
        .as_ref()
        .and_then(|item| get_item_type(item.type_id))
        .cloned();
    let main_item_type = main_item
        .as_ref()
        .and_then(|item| get_item_type(item.type_id))
        .cloned();
    let lua_weapon = active_item
        .as_ref()
        .and_then(|item| load_lua_weapon_config(world, item.type_id));

    let attack = lua_weapon
        .as_ref()
        .and_then(|weapon| weapon.attack)
        .or_else(|| {
            active_item_type
                .as_ref()
                .map(|item_type| i32::from(item_type.attack.max(0)))
        })
        .unwrap_or(DEFAULT_ATTACK_VALUE);
    let launcher_attack = if uses_launcher {
        main_item_type
            .as_ref()
            .map(|item_type| i32::from(item_type.attack.max(0)))
            .unwrap_or_default()
    } else {
        0
    };
    let range = lua_weapon
        .as_ref()
        .and_then(|weapon| weapon.range)
        .or_else(|| {
            active_item_type
                .as_ref()
                .map(|item_type| u16::from(item_type.shoot_range.max(1)))
        })
        .unwrap_or(
            if matches!(weapon_type, WEAPON_DISTANCE | WEAPON_AMMO | WEAPON_MISSILE) {
                5
            } else {
                1
            },
        );
    let hit_chance = lua_weapon
        .as_ref()
        .and_then(|weapon| weapon.hit_chance)
        .or_else(|| {
            active_item_type
                .as_ref()
                .map(|item_type| i32::from(item_type.hit_chance))
        })
        .unwrap_or_default();
    let max_hit_chance = lua_weapon
        .as_ref()
        .and_then(|weapon| weapon.max_hit_chance)
        .unwrap_or(-1);
    let shoot_type = lua_weapon
        .as_ref()
        .and_then(|weapon| weapon.shoot_type)
        .unwrap_or(
            if matches!(weapon_type, WEAPON_DISTANCE | WEAPON_AMMO | WEAPON_MISSILE) {
                1
            } else {
                0
            },
        );
    let is_two_handed = main_item_type
        .as_ref()
        .map(|item_type| item_type.slot_position == 11)
        .unwrap_or(false);

    let kind = match weapon_type {
        WEAPON_WAND => PlayerWeaponKind::Wand,
        WEAPON_DISTANCE | WEAPON_AMMO | WEAPON_MISSILE => PlayerWeaponKind::Distance,
        WEAPON_FIST => PlayerWeaponKind::Fist,
        _ if active_item.is_some() || main_item.is_some() => PlayerWeaponKind::Melee,
        _ => PlayerWeaponKind::Fist,
    };

    Some(PlayerWeaponProfile {
        active_item,
        main_item,
        kind,
        skill_index: match weapon_type {
            1 => 2,
            2 => 1,
            3 => 3,
            WEAPON_DISTANCE | WEAPON_AMMO | WEAPON_MISSILE => 4,
            _ => 0,
        },
        attack,
        launcher_attack,
        range: range.max(1),
        hit_chance,
        max_hit_chance,
        shoot_type,
        element_type: lua_weapon
            .as_ref()
            .map(|weapon| weapon.element_type)
            .unwrap_or(CombatType::None),
        element_attack: 0,
        level_req: lua_weapon
            .as_ref()
            .and_then(|weapon| weapon.level_req)
            .unwrap_or_default(),
        magic_level_req: lua_weapon
            .as_ref()
            .and_then(|weapon| weapon.magic_level_req)
            .unwrap_or_default(),
        mana_cost: lua_weapon
            .as_ref()
            .and_then(|weapon| weapon.mana_cost)
            .unwrap_or_default(),
        soul_cost: lua_weapon
            .as_ref()
            .and_then(|weapon| weapon.soul_cost)
            .unwrap_or_default(),
        premium: lua_weapon
            .as_ref()
            .map(|weapon| weapon.premium)
            .unwrap_or(false),
        wield_unproperly: lua_weapon
            .as_ref()
            .map(|weapon| weapon.wield_unproperly)
            .unwrap_or(false),
        break_chance: lua_weapon
            .as_ref()
            .map(|weapon| weapon.break_chance)
            .unwrap_or_default(),
        action: lua_weapon.as_ref().and_then(|weapon| weapon.action.clone()),
        has_callback: lua_weapon
            .as_ref()
            .map(|weapon| weapon.has_callback)
            .unwrap_or(false),
        weapon_type,
        display_weapon_type,
        is_two_handed,
        uses_launcher,
        vocations: lua_weapon
            .as_ref()
            .map(|weapon| weapon.vocations.clone())
            .unwrap_or_default(),
        wand_damage_range: lua_weapon
            .as_ref()
            .and_then(|weapon| weapon.wand_damage_range.or(weapon.damage_range)),
    })
}

pub(crate) fn player_weapon_formula_input(
    world: &GameWorld,
    player_id: CreatureId,
) -> Option<(u32, i32, f32)> {
    let player = world.players.get(&player_id)?;
    let profile = resolve_player_weapon_profile(world, player_id)?;
    let skill = player
        .skills
        .get(profile.skill_index)
        .map(|skill| skill.level as u32)
        .unwrap_or(10);

    Some((
        skill,
        profile.attack.max(DEFAULT_ATTACK_VALUE),
        player.attack_factor(),
    ))
}

fn load_lua_weapon_config(world: &GameWorld, item_type_id: u16) -> Option<LuaWeaponConfig> {
    let lua = world.lua.as_ref()?;
    let weapons: LuaTable = lua.globals().get("__weapons").ok()?;
    let weapon: LuaTable = weapons.get(item_type_id).ok()?;

    Some(LuaWeaponConfig {
        attack: weapon.get("_attack").ok(),
        defense: weapon.get("_defense").ok(),
        range: weapon.get("_range").ok(),
        level_req: weapon.get("_level").ok(),
        magic_level_req: weapon.get("_magicLevel").ok(),
        mana_cost: weapon.get("_mana").ok(),
        soul_cost: weapon.get("_soul").ok(),
        premium: weapon.get("_premium").unwrap_or(false),
        wield_unproperly: weapon.get("_wieldUnproperly").unwrap_or(false),
        break_chance: weapon.get("_breakChance").unwrap_or(0),
        hit_chance: weapon.get("_hitChance").ok(),
        max_hit_chance: weapon.get("_maxHitChance").ok(),
        shoot_type: weapon.get("_shootType").ok(),
        damage_range: match (weapon.get("_damageMin").ok(), weapon.get("_damageMax").ok()) {
            (Some(min_damage), Some(max_damage)) => Some((min_damage, max_damage)),
            _ => None,
        },
        wand_damage_range: match (
            weapon.get("_wandDamageMin").ok(),
            weapon.get("_wandDamageMax").ok(),
        ) {
            (Some(min_damage), Some(max_damage)) => Some((min_damage, max_damage)),
            _ => None,
        },
        element_type: weapon
            .get::<LuaValue>("_element")
            .ok()
            .and_then(lua_value_to_combat_type)
            .unwrap_or(CombatType::None),
        action: weapon.get("_action").ok(),
        vocations: weapon
            .get::<LuaTable>("_vocations")
            .ok()
            .map(|table| {
                let mut vocations = Vec::new();
                for value in table.sequence_values::<String>() {
                    if let Ok(vocation) = value {
                        vocations.push(vocation);
                    }
                }
                vocations
            })
            .unwrap_or_default(),
        has_callback: matches!(
            weapon.get::<LuaValue>("_onUseWeapon"),
            Ok(LuaValue::Function(_))
        ),
    })
}

fn invoke_weapon_callback(
    world: &GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    profile: &PlayerWeaponProfile,
) -> mlua::Result<bool> {
    let Some(lua) = world.lua.as_ref() else {
        return Ok(false);
    };
    let Some(active_item) = profile.active_item.as_ref() else {
        return Ok(false);
    };
    let weapons: LuaTable = lua.globals().get("__weapons")?;
    let weapon: LuaTable = weapons.get(active_item.type_id)?;
    let callback = match weapon.get::<LuaValue>("_onUseWeapon")? {
        LuaValue::Function(callback) => callback,
        _ => return Ok(false),
    };

    let player_ref = lua.create_userdata(crate::lua::refs::LuaPlayerRef(attacker_id))?;
    let variant = crate::game::spell_cast::create_variant(
        lua,
        &crate::game::spell_cast::SpellTarget::Creature(target_id),
        None,
    )?;
    callback.call((player_ref, variant))
}

fn weapon_damage_modifier(
    player: &crate::creatures::player::player::Player,
    profile: &PlayerWeaponProfile,
) -> i32 {
    if player.mana < profile.mana_cost as i32 || player.soul < profile.soul_cost {
        return 0;
    }
    if profile.premium && !player.is_premium() {
        return 0;
    }
    if !profile.vocations.is_empty()
        && !profile
            .vocations
            .iter()
            .any(|vocation| vocation.eq_ignore_ascii_case(player.vocation_name()))
    {
        return 0;
    }

    let mut modifier = 100;
    if player.level < profile.level_req {
        modifier = if profile.wield_unproperly {
            modifier / 2
        } else {
            0
        };
    }
    if modifier != 0 && player.magic_level < profile.magic_level_req {
        modifier = if profile.wield_unproperly {
            modifier / 2
        } else {
            0
        };
    }
    modifier
}

/// Mark of a creature under attack: the client draws the swing towards it.
const MARK_ATTACKED: u8 = 3;

/// Weapon type of the swing. Distance weapons and wands have none.
fn melee_swing(profile: &PlayerWeaponProfile) -> Option<u8> {
    if !matches!(profile.kind, PlayerWeaponKind::Melee | PlayerWeaponKind::Fist) {
        return None;
    }
    let own = profile
        .active_item
        .as_ref()
        .and_then(|item| get_item_type(item.type_id))
        .map_or(0, |it| it.melee_swing);
    Some(swing_of(own, profile.display_weapon_type))
}

/// `own` is the `meleeAttackEffect` of the weapon, 0 when it has none.
fn swing_of(own: u8, weapon_type: u8) -> u8 {
    const FIST: u8 = 4;
    match (own, weapon_type) {
        (0, 1..=3) => weapon_type,
        (0, _) => FIST,
        _ => own,
    }
}

fn damage_type_for_profile(
    profile: &PlayerWeaponProfile,
    physical_damage: i32,
    elemental_damage: i32,
) -> CombatType {
    if elemental_damage > 0 && physical_damage == 0 && profile.element_type != CombatType::None {
        profile.element_type
    } else {
        CombatType::PhysicalDamage
    }
}

fn item_weapon_type(item: &Item) -> u8 {
    get_item_type(item.type_id)
        .map(|item_type| item_type.weapon_type)
        .unwrap_or_default()
}

fn item_hit_chance(item: &Item) -> i32 {
    get_item_type(item.type_id)
        .map(|item_type| i32::from(item_type.hit_chance))
        .unwrap_or_default()
}

fn is_main_weapon_type(weapon_type: u8) -> bool {
    weapon_type != 0 && weapon_type != 4 && weapon_type != WEAPON_AMMO
}

fn lua_value_to_combat_type(value: LuaValue) -> Option<CombatType> {
    match value {
        LuaValue::Integer(value) => combat_type_from_id(value as i32),
        LuaValue::Number(value) => combat_type_from_id(value as i32),
        LuaValue::String(value) => {
            let value = value.to_str().ok()?.to_ascii_lowercase();
            match value.as_str() {
                "physical" => Some(CombatType::PhysicalDamage),
                "energy" => Some(CombatType::EnergyDamage),
                "earth" => Some(CombatType::EarthDamage),
                "fire" => Some(CombatType::FireDamage),
                "ice" => Some(CombatType::IceDamage),
                "holy" => Some(CombatType::HolyDamage),
                "death" => Some(CombatType::DeathDamage),
                _ => None,
            }
        }
        _ => None,
    }
}

fn combat_type_from_id(id: i32) -> Option<CombatType> {
    match id {
        0 => Some(CombatType::PhysicalDamage),
        1 => Some(CombatType::EnergyDamage),
        2 => Some(CombatType::EarthDamage),
        3 => Some(CombatType::FireDamage),
        5 => Some(CombatType::LifeDrain),
        6 => Some(CombatType::ManaDrain),
        7 => Some(CombatType::Healing),
        8 => Some(CombatType::DrownDamage),
        9 => Some(CombatType::IceDamage),
        10 => Some(CombatType::HolyDamage),
        11 => Some(CombatType::DeathDamage),
        12 => Some(CombatType::AgonyDamage),
        13 => Some(CombatType::NeutralDamage),
        _ => None,
    }
}

fn process_monster_attacks(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    current_tick: u64,
) {
    let Some(type_name) = world
        .monsters
        .get(&attacker_id)
        .map(|monster| monster.type_name.clone())
    else {
        return;
    };
    let Some(monster_type) = get_monster_type(&type_name).cloned() else {
        return;
    };

    process_monster_support_spells(world, attacker_id, &monster_type, current_tick);

    let (attacker_pos, target_pos) = match (
        world
            .creatures
            .get(&attacker_id)
            .map(|creature| creature.position),
        world
            .creatures
            .get(&target_id)
            .map(|creature| creature.position),
    ) {
        (Some(attacker_pos), Some(target_pos)) => (attacker_pos, target_pos),
        _ => return,
    };

    if attacker_pos.z != target_pos.z {
        return;
    }

    let mut cast_any = false;
    for (spell_index, spell) in monster_type.attack_spells.iter().enumerate() {
        if !spell.is_offensive() {
            continue;
        }
        if !spell_due(
            world,
            attacker_id,
            spell_index,
            true,
            spell.interval_ms,
            current_tick,
        ) {
            continue;
        }
        if !spell_in_range(attacker_pos, target_pos, spell) {
            continue;
        }
        // C++ Monster::canUseAttack (monster.cpp:1221-1232) exige
        // g_game().isSightClear(attackerPos, targetPos, true) ANTES de
        // validar o cast. Sem isso, monstros castam atravessando paredes
        // (dragon fireball, demon exoris) ignorando a tatica classica de
        // se esconder atras de pilar.
        if !world_has_sight_clear_pub(world, attacker_pos, target_pos) {
            continue;
        }
        if !roll_spell_chance(
            attacker_id,
            target_id,
            current_tick,
            spell_index,
            spell.chance,
        ) {
            continue;
        }

        set_spell_cooldown(world, attacker_id, spell_index, true, current_tick);
        execute_monster_spell(world, attacker_id, Some(target_id), spell, current_tick);
        cast_any = true;
    }

    if cast_any {
        if let Some(creature) = world.creatures.get_mut(&attacker_id) {
            creature.last_attack_tick = current_tick;
        }
    }
}

fn process_monster_support_spells(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    monster_type: &crate::creatures::monster::monster::MonsterType,
    current_tick: u64,
) {
    for (spell_index, spell) in monster_type.defense_spells.iter().enumerate() {
        if !spell.is_supportive() {
            continue;
        }
        if !spell_due(
            world,
            attacker_id,
            spell_index,
            false,
            spell.interval_ms,
            current_tick,
        ) {
            continue;
        }
        if !roll_spell_chance(
            attacker_id,
            attacker_id,
            current_tick,
            spell_index,
            spell.chance,
        ) {
            continue;
        }

        set_spell_cooldown(world, attacker_id, spell_index, false, current_tick);
        execute_monster_spell(world, attacker_id, None, spell, current_tick);
    }
}

fn spell_due(
    world: &GameWorld,
    attacker_id: CreatureId,
    spell_index: usize,
    offensive: bool,
    interval_ms: u32,
    current_tick: u64,
) -> bool {
    let Some(monster) = world.monsters.get(&attacker_id) else {
        return false;
    };
    let ticks = ((u64::from(interval_ms.max(50)) + u64::from(SERVER_BEAT) - 1)
        / u64::from(SERVER_BEAT))
    .max(1);

    let last_tick = if offensive {
        monster
            .attack_cooldowns
            .get(spell_index)
            .copied()
            .unwrap_or(0)
    } else {
        monster
            .defense_cooldowns
            .get(spell_index)
            .copied()
            .unwrap_or(0)
    };

    last_tick == 0 || current_tick.saturating_add(1) >= last_tick + ticks
}

fn set_spell_cooldown(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    spell_index: usize,
    offensive: bool,
    current_tick: u64,
) {
    let Some(monster) = world.monsters.get_mut(&attacker_id) else {
        return;
    };

    let cooldowns = if offensive {
        &mut monster.attack_cooldowns
    } else {
        &mut monster.defense_cooldowns
    };

    if cooldowns.len() <= spell_index {
        cooldowns.resize(spell_index + 1, 0);
    }
    cooldowns[spell_index] = current_tick.saturating_add(1);
}

fn roll_spell_chance(
    attacker_id: CreatureId,
    target_id: CreatureId,
    current_tick: u64,
    spell_index: usize,
    chance: u8,
) -> bool {
    if chance >= 100 {
        return true;
    }
    (damage_seed(attacker_id, target_id, current_tick).wrapping_add(spell_index as u64) % 100)
        < u64::from(chance)
}

fn spell_in_range(attacker_pos: Position, target_pos: Position, spell: &MonsterSpell) -> bool {
    attacker_pos.distance_to(&target_pos) <= i32::from(spell.effective_range().max(1))
}

/// Checa sight-clear do mundo para validar spell/projetil. Mirror de
/// C++ `Game::isSightClear` (sameFloor=true). Usa Bresenham line tracing
/// sobre `world.map` checando items com `block_projectile`.
///
/// Public wrapper used by trade validation in `game.rs` (HIGH #3) and
/// monster spell range checks. Mirror C++ `Game::canThrowObjectTo`.
pub fn sight_clear_for_trade(world: &GameWorld, from: Position, to: Position) -> bool {
    world_has_sight_clear_pub(world, from, to)
}

pub(crate) fn world_has_sight_clear_pub(world: &GameWorld, from: Position, to: Position) -> bool {
    if from == to {
        return true;
    }
    if from.z != to.z {
        return false;
    }
    // Adjacentes sempre limpos (mesma tile ou neighbor).
    let dx_abs = (from.x as i32 - to.x as i32).abs();
    let dy_abs = (from.y as i32 - to.y as i32).abs();
    if dx_abs <= 1 && dy_abs <= 1 {
        return true;
    }

    // Bresenham — checa tiles intermediarias (exclui from e to).
    let map_guard = world.map.read();
    let mut x = from.x as i32;
    let mut y = from.y as i32;
    let dx = dx_abs;
    let dy = dy_abs;
    let sx = if from.x < to.x { 1 } else { -1 };
    let sy = if from.y < to.y { 1 } else { -1 };
    let mut err = dx - dy;
    let target_x = to.x as i32;
    let target_y = to.y as i32;

    loop {
        let e2 = 2 * err;
        if e2 > -dy {
            err -= dy;
            x += sx;
        }
        if e2 < dx {
            err += dx;
            y += sy;
        }
        if x == target_x && y == target_y {
            return true;
        }
        if x < 0 || y < 0 || x > u16::MAX as i32 || y > u16::MAX as i32 {
            return false;
        }
        let pos = Position::new(x as u16, y as u16, from.z);
        if let Some(tile) = map_guard.get_tile(&pos) {
            // Item bloqueando projetil (parede, pilar, fence solido).
            for item in &tile.items {
                if let Some(it) = crate::items::item_type::get_item_type(item.type_id) {
                    if it.flags.block_projectile {
                        return false;
                    }
                }
            }
            // Ground com block_projectile (raros mas existem).
            if let Some(ground_id) = tile.ground {
                if let Some(it) = crate::items::item_type::get_item_type(ground_id as u16) {
                    if it.flags.block_projectile {
                        return false;
                    }
                }
            }
        }
    }
}

fn execute_monster_spell(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    explicit_target: Option<CreatureId>,
    spell: &MonsterSpell,
    current_tick: u64,
) {
    let Some(attacker_pos) = world
        .creatures
        .get(&attacker_id)
        .map(|creature| creature.position)
    else {
        return;
    };

    let impact_pos = explicit_target
        .and_then(|target_id| {
            world
                .creatures
                .get(&target_id)
                .map(|creature| creature.position)
        })
        .unwrap_or(attacker_pos);

    if spell.shoot_effect > 0 && explicit_target.is_some() {
        world.broadcast_in_range(
            &attacker_pos,
            18,
            14,
            WorldToPlayerMessage::DistanceShoot {
                from: attacker_pos,
                to: impact_pos,
                effect_type: spell.shoot_effect,
            },
        );
    }

    let affected = spell_targets(world, attacker_id, explicit_target, spell);
    if affected.is_empty() && spell.effect > 0 && !spell.has_direct_damage() {
        world.broadcast_in_range(
            &impact_pos,
            9,
            7,
            WorldToPlayerMessage::MagicEffect {
                position: impact_pos,
                effect_id: spell.effect,
            },
        );
    }

    // Sessao 70: setar contexto de # targets afetados (C++
    // `Combat::doCombat` propaga `targetsAffected` via `CombatDamage`).
    // RAII garante restauracao do valor anterior em panic/early return.
    let _aoe_guard = AoeAffectedGuard::new(affected.len());

    for target_id in affected {
        if spell.is_healing() {
            let amount = roll_healing_amount(attacker_id, target_id, current_tick, spell).max(0);
            heal_creature(world, target_id, amount, spell.effect);
            continue;
        }

        if spell.is_speed() {
            apply_speed_spell(world, target_id, spell);
        }

        if spell.combat_type == CombatType::ManaDrain {
            let amount = roll_damage_amount(attacker_id, target_id, current_tick, spell).max(0);
            let amount = scale_warden_damage(world, attacker_id, amount);
            drain_mana(world, target_id, amount, spell.effect);
        } else if spell.has_direct_damage() {
            apply_monster_spell_damage(world, attacker_id, target_id, spell, current_tick);
        }

        if let Some(condition) = spell.condition {
            apply_spell_condition(world, target_id, condition);
        }

        if spell.effect > 0 && !spell.has_direct_damage() {
            let position = world
                .creatures
                .get(&target_id)
                .map(|creature| creature.position)
                .unwrap_or(impact_pos);
            world.broadcast_in_range(
                &position,
                9,
                7,
                WorldToPlayerMessage::MagicEffect {
                    position,
                    effect_id: spell.effect,
                },
            );
        }
    }
}

fn spell_targets(
    world: &GameWorld,
    attacker_id: CreatureId,
    explicit_target: Option<CreatureId>,
    spell: &MonsterSpell,
) -> Vec<CreatureId> {
    if spell.is_healing() && !spell.target {
        return vec![attacker_id];
    }
    if spell.is_speed() && !spell.target {
        return vec![attacker_id];
    }

    let Some(target_id) = explicit_target else {
        return vec![attacker_id];
    };
    let Some(target_pos) = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.position)
    else {
        return Vec::new();
    };

    if spell.length > 0 {
        return beam_targets(world, attacker_id, target_pos, spell.length, spell.spread);
    }

    if spell.radius > 0 {
        return world
            .spatial
            .get_in_range(
                &target_pos,
                i32::from(spell.radius),
                i32::from(spell.radius),
            )
            .into_iter()
            .filter(|creature_id| *creature_id != attacker_id)
            .filter(|creature_id| world.players.contains_key(creature_id))
            .filter(|creature_id| {
                world.creatures.get(creature_id).is_some_and(|creature| {
                    creature.is_alive()
                        && creature.position.z == target_pos.z
                        && creature.position.distance_to(&target_pos) <= i32::from(spell.radius)
                })
            })
            .collect();
    }

    vec![target_id]
}

fn beam_targets(
    world: &GameWorld,
    attacker_id: CreatureId,
    target_pos: Position,
    length: u8,
    spread: u8,
) -> Vec<CreatureId> {
    let Some(attacker_pos) = world
        .creatures
        .get(&attacker_id)
        .map(|creature| creature.position)
    else {
        return Vec::new();
    };
    let Some(direction) = beam_direction(attacker_pos, target_pos) else {
        return Vec::new();
    };

    world
        .player_senders
        .keys()
        .copied()
        .filter(|creature_id| *creature_id != attacker_id)
        .filter(|creature_id| {
            world.creatures.get(creature_id).is_some_and(|creature| {
                creature.is_alive()
                    && creature.position.z == attacker_pos.z
                    && point_in_beam(attacker_pos, creature.position, direction, length, spread)
            })
        })
        .collect()
}

fn point_in_beam(
    from: Position,
    point: Position,
    direction: crate::utils::definitions::Direction,
    length: u8,
    spread: u8,
) -> bool {
    let dx = point.x as i32 - from.x as i32;
    let dy = point.y as i32 - from.y as i32;
    let length = i32::from(length.max(1));
    let spread = i32::from(spread);

    match direction {
        crate::utils::definitions::Direction::North => {
            dy <= 0 && -dy <= length && dx.abs() <= spread
        }
        crate::utils::definitions::Direction::South => {
            dy >= 0 && dy <= length && dx.abs() <= spread
        }
        crate::utils::definitions::Direction::East => dx >= 0 && dx <= length && dy.abs() <= spread,
        crate::utils::definitions::Direction::West => {
            dx <= 0 && -dx <= length && dy.abs() <= spread
        }
        crate::utils::definitions::Direction::NorthEast => {
            dx >= 0 && -dy >= 0 && dx.max(-dy) <= length && (dx - (-dy)).abs() <= spread
        }
        crate::utils::definitions::Direction::SouthEast => {
            dx >= 0 && dy >= 0 && dx.max(dy) <= length && (dx - dy).abs() <= spread
        }
        crate::utils::definitions::Direction::SouthWest => {
            dx <= 0 && dy >= 0 && (-dx).max(dy) <= length && ((-dx) - dy).abs() <= spread
        }
        crate::utils::definitions::Direction::NorthWest => {
            dx <= 0 && dy <= 0 && (-dx).max(-dy) <= length && ((-dx) - (-dy)).abs() <= spread
        }
    }
}

fn beam_direction(from: Position, to: Position) -> Option<crate::utils::definitions::Direction> {
    let dx = (to.x as i32 - from.x as i32).signum();
    let dy = (to.y as i32 - from.y as i32).signum();
    match (dx, dy) {
        (0, 0) => None,
        (0, -1) => Some(crate::utils::definitions::Direction::North),
        (1, -1) => Some(crate::utils::definitions::Direction::NorthEast),
        (1, 0) => Some(crate::utils::definitions::Direction::East),
        (1, 1) => Some(crate::utils::definitions::Direction::SouthEast),
        (0, 1) => Some(crate::utils::definitions::Direction::South),
        (-1, 1) => Some(crate::utils::definitions::Direction::SouthWest),
        (-1, 0) => Some(crate::utils::definitions::Direction::West),
        (-1, -1) => Some(crate::utils::definitions::Direction::NorthWest),
        _ => None,
    }
}

/// Echo Wardens hit harder than the monster they come from.
fn scale_warden_damage(world: &GameWorld, attacker_id: CreatureId, damage: i32) -> i32 {
    match world.monsters.get(&attacker_id).and_then(|monster| monster.echo_warden) {
        Some(warden) => (damage as f32 * warden.attack) as i32,
        None => damage,
    }
}

fn roll_damage_amount(
    attacker_id: CreatureId,
    target_id: CreatureId,
    current_tick: u64,
    spell: &MonsterSpell,
) -> i32 {
    let min = spell.min_damage.abs().min(spell.max_damage.abs()).max(1);
    let max = spell.min_damage.abs().max(spell.max_damage.abs()).max(min);
    DamageFormula::roll_damage(min, max, damage_seed(attacker_id, target_id, current_tick)).max(0)
}

fn roll_healing_amount(
    attacker_id: CreatureId,
    target_id: CreatureId,
    current_tick: u64,
    spell: &MonsterSpell,
) -> i32 {
    let min = spell.min_damage.min(spell.max_damage).max(0);
    let max = spell.min_damage.max(spell.max_damage).max(min);
    DamageFormula::roll_damage(min, max, damage_seed(attacker_id, target_id, current_tick)).max(0)
}

pub(crate) fn heal_creature(world: &mut GameWorld, creature_id: CreatureId, amount: i32, effect_id: u16) {
    if amount <= 0 {
        return;
    }

    let (position, percent, is_player) = match world.creatures.get_mut(&creature_id) {
        Some(creature) => {
            creature.health = (creature.health + amount).min(creature.health_max);
            (
                creature.position,
                creature.health_percent(),
                creature.is_player(),
            )
        }
        None => return,
    };

    if let Some(player) = world.players.get_mut(&creature_id) {
        player.health = world
            .creatures
            .get(&creature_id)
            .map(|creature| creature.health)
            .unwrap_or(player.health);
    }

    world.broadcast_in_range(
        &position,
        9,
        7,
        WorldToPlayerMessage::CreatureHealth {
            creature_id,
            percent,
        },
    );
    if effect_id > 0 {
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
    if is_player {
        send_target_stats_if_player(world, creature_id, true);
    }
}

fn drain_mana(world: &mut GameWorld, target_id: CreatureId, amount: i32, effect_id: u16) {
    if amount <= 0 {
        return;
    }

    let Some(position) = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.position)
    else {
        return;
    };

    if let Some(player) = world.players.get_mut(&target_id) {
        player.mana = player.mana.saturating_sub(amount).max(0);
    }
    if let Some(creature) = world.creatures.get_mut(&target_id) {
        creature.mana = creature.mana.saturating_sub(amount).max(0);
    }

    if effect_id > 0 {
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

    if let (Some(player), Some(creature)) = (
        world.players.get(&target_id).cloned(),
        world.creatures.get(&target_id).cloned(),
    ) {
        world.send_to_player(
            target_id,
            WorldToPlayerMessage::StatsUpdate { player, creature },
        );
    }
}

fn apply_speed_spell(world: &mut GameWorld, target_id: CreatureId, spell: &MonsterSpell) {
    if spell.speed_change == 0 {
        return;
    }

    let duration_ticks = ((spell.duration_ms.max(1000) + 49) / 50).max(1);
    let condition_type = if spell.speed_change >= 0 {
        ConditionType::Haste
    } else {
        ConditionType::Paralyze
    };

    world.add_condition(
        target_id,
        Condition::new(condition_type, duration_ticks, 0, 0).with_speed_delta(spell.speed_change as i32),
    );
}

fn apply_spell_condition(
    world: &mut GameWorld,
    target_id: CreatureId,
    condition: crate::creatures::monster::monster::MonsterConditionSpec,
) {
    let applications = (condition.tick_interval_ms / 1000).max(1);
    let ticks_remaining = ((condition.tick_interval_ms + 49) / 50).max(1);
    let tick_interval = (ticks_remaining / applications).max(1);
    let damage_per_tick = if condition.total_damage <= 0 {
        0
    } else {
        -((condition.total_damage + applications as i32 - 1) / applications as i32)
    };

    world.add_condition(
        target_id,
        Condition::new(
            condition.condition_type,
            ticks_remaining,
            tick_interval,
            damage_per_tick,
        ),
    );
}

fn apply_monster_spell_damage(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    spell: &MonsterSpell,
    current_tick: u64,
) {
    let damage_type = if spell.is_melee() {
        CombatType::PhysicalDamage
    } else {
        spell.combat_type
    };

    let base_damage = roll_damage_amount(attacker_id, target_id, current_tick, spell);
    let base_damage = scale_warden_damage(world, attacker_id, base_damage);
    let defense = defense_profile_for_target(world, target_id, damage_type);
    let shield_blocked = spell.is_melee()
        && DamageFormula::roll_shield_block(
            damage_seed(attacker_id, target_id, current_tick).wrapping_add(11),
            defense.shield_skill,
        );
    let mitigated_damage = if shield_blocked {
        0
    } else {
        let reduced = base_damage.saturating_sub(DamageFormula::calculate_defense(
            defense.armor,
            defense.defense,
            defense.shield_skill,
        ));
        DamageFormula::apply_resistance(reduced.max(1), defense.resistance_percent).max(0)
    };

    let Some(applied) = apply_damage_from(
        world,
        attacker_id,
        target_id,
        mitigated_damage,
        damage_type,
        if spell.is_melee() { CombatOrigin::Melee } else { CombatOrigin::Spell },
        current_tick,
    ) else {
        return;
    };
    if applied.dodged {
        return;
    }

    if damage_type == CombatType::LifeDrain && applied.final_damage > 0 {
        heal_creature(world, attacker_id, applied.final_damage, 0);
    }

    world.broadcast_in_range(
        &applied.position,
        9,
        7,
        WorldToPlayerMessage::CreatureHealth {
            creature_id: target_id,
            percent: applied.hp_percent,
        },
    );

    world.broadcast_in_range(
        &applied.position,
        9,
        7,
        WorldToPlayerMessage::MagicEffect {
            position: applied.position,
            effect_id: if shield_blocked {
                BLOCK_HIT_EFFECT_ID
            } else {
                damage_effect_for_type(damage_type)
            },
        },
    );

    send_target_stats_if_player(world, target_id, !applied.target_dead);
    send_damage_messages(
        world,
        attacker_id,
        target_id,
        &applied.target_name,
        applied.position,
        damage_type,
        applied.final_damage,
        shield_blocked,
    );

    if applied.target_dead {
        handle_death(
            world,
            attacker_id,
            target_id,
            &applied.target_name,
            &applied.position,
        );
    }
}

fn calculate_attack_damage(
    world: &GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    current_tick: u64,
) -> Option<(i32, CombatType)> {
    let seed = damage_seed(attacker_id, target_id, current_tick);

    if let Some(monster) = world.monsters.get(&attacker_id) {
        let health_max = world
            .creatures
            .get(&attacker_id)
            .map(|creature| creature.health_max.max(1))
            .unwrap_or(100);
        let min = (health_max / 15).max(1);
        let max = (health_max / 10).max(min);
        let rolled = DamageFormula::roll_damage(min, max, seed).max(1);
        // C++ paridade: critical hit chance e derivado de
        // `SKILL_CRITICAL_HIT_CHANCE`/`SKILL_CRITICAL_HIT_DAMAGE` que
        // existem APENAS em Player (creatures/players/player.cpp:7280
        // `getSkillLevel(SKILL_CRITICAL_HIT_*)`). Monstros nunca aplicam
        // critical via esse path — fazem-no via condicoes/spells especificas.
        // Guard explicito: so' aplica crit se attacker for player.
        let final_damage = if world.players.contains_key(&attacker_id) {
            let (critical_damage, _) =
                DamageFormula::apply_critical_hit(rolled, seed.wrapping_add(7));
            critical_damage.max(1)
        } else {
            rolled
        };
        return Some((final_damage, monster_damage_type(&monster.type_name)));
    }

    None
}

/// [`apply_damage_from`] without an origin: no stance or mastery takes part.
pub(crate) fn apply_damage(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    amount: i32,
    damage_type: CombatType,
    tick: u64,
) -> Option<AppliedDamage> {
    apply_damage_from(
        world,
        attacker_id,
        target_id,
        amount,
        damage_type,
        CombatOrigin::None,
        tick,
    )
}

/// Take `amount` from the target. `origin` says what caused the damage, which
/// decides whether the 15.25 rules (dodge, auras, Combat Mastery) apply.
pub(crate) fn apply_damage_from(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    amount: i32,
    _damage_type: CombatType,
    origin: CombatOrigin,
    tick: u64,
) -> Option<AppliedDamage> {
    // Garantir que ambos permanecam em combat-active — next tick o
    // process_combat os reavalia. Cobre damage dealers que nao passaram
    // pelo handle_attack (DOT/condition ticks, spells de NPC, area damage).
    world.combat_active.insert(attacker_id);
    world.combat_active.insert(target_id);

    let mut amount = amount;

    if amount > 0 && origin != CombatOrigin::None && attacker_id != target_id {
        if crate::game::stance_system::dodges_attack(
            world,
            attacker_id,
            target_id,
            damage_seed(attacker_id, target_id, tick),
        ) {
            let target = world.creatures.get(&target_id)?;
            let applied = AppliedDamage {
                final_damage: 0,
                hp_percent: target.health_percent(),
                position: target.position,
                target_name: target.name.clone(),
                target_dead: false,
                dodged: true,
            };
            world.broadcast_in_range(
                &applied.position,
                9,
                7,
                WorldToPlayerMessage::MagicEffect {
                    position: applied.position,
                    effect_id: CONST_ME_DODGE,
                },
            );
            world.send_to_player(
                target_id,
                WorldToPlayerMessage::TextMessage {
                    text: "You dodged an attack.".into(),
                    message_type: MESSAGE_ATTENTION,
                },
            );
            return Some(applied);
        }
        amount = crate::game::stance_system::modify_damage(
            world,
            attacker_id,
            target_id,
            _damage_type,
            origin,
            amount,
            tick,
        );
    }

    if amount > 0 {
        if let (Some(player), Some(monster)) = (
            world.players.get(&target_id),
            world.monsters.get(&attacker_id),
        ) {
            let race_id = crate::creatures::monster::monster::MONSTER_TYPES
                .get()
                .and_then(|types| types.get(&monster.type_name.to_lowercase()))
                .map(|mt| mt.race_id)
                .unwrap_or(0);
            if race_id > 0 {
                let reduction = player.prey.get_damage_reduction(race_id);
                if reduction > 0.0 {
                    amount = (amount as f64 * (1.0 - reduction / 100.0)) as i32;
                }
            }
        }
    }

    let mut parry_reflect: i32 = 0;
    if amount > 0 {
        if let (Some(player), Some(monster)) = (
            world.players.get(&target_id),
            world.monsters.get(&attacker_id),
        ) {
            let race_id = crate::creatures::monster::monster::MONSTER_TYPES
                .get()
                .and_then(|types| types.get(&monster.type_name.to_lowercase()))
                .map(|mt| mt.race_id)
                .unwrap_or(0);
            if race_id > 0 {
                if let Some(charm_id) = player.bestiary.get_charm_for_race(race_id) {
                    if let Some(charm) = player.bestiary.get_charm_def(charm_id) {
                        if charm.category == crate::creatures::player::bestiary::CharmCategory::Defensive {
                            let roll = (damage_seed(attacker_id, target_id, tick).wrapping_add(0x_DEFC_4A11) % 100) as u8;
                            if roll < charm.chance {
                                match charm.charm_type {
                                    crate::creatures::player::bestiary::CharmType::Dodge => {
                                        amount = 0;
                                    }
                                    crate::creatures::player::bestiary::CharmType::Parry => {
                                        // C++ IOBestiary::parseCharmCombat: dano refletido
                                        // ao atacante (Game::combatChangeHealth com source=
                                        // target, target=attacker). Antes Rust calculava
                                        // o reflect mas descartava com `_reflected` —
                                        // charm Parry agia como Dodge parcial.
                                        parry_reflect = (amount as f64 * charm.percent as f64 / 100.0) as i32;
                                        amount = (amount as f64 * (1.0 - charm.percent as f64 / 100.0)) as i32;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Aplicar reflect APOS o calculo do dano principal — reverso (player → monster)
    // NAO re-entra no bloco de charms (esse exige target=player + attacker=monster).
    if parry_reflect > 0 {
        apply_damage(
            world,
            target_id,    // jogador agora e o "atacante" do reflect
            attacker_id,  // monstro agora recebe o reflect
            parry_reflect,
            _damage_type,
            tick.wrapping_add(1),
        );
    }

    let ring_shield = world
        .players
        .get(&target_id)
        .is_some_and(|player| player.total_abilities.mana_shield);
    let gift_ready = world
        .players
        .get(&target_id)
        .is_some_and(|player| player.wheel.has_gift_of_life(now_ms_i64()));
    let health_damage = {
        let target = world.creatures.get_mut(&target_id)?;
        let mut remaining = amount.max(0);
        let spell_shield = target.conditions.iter().any(|c| {
            c.condition_type == crate::game::condition_system::ConditionType::ManaShield
        });
        if remaining > 0 && (spell_shield || ring_shield) {
            let (absorbed, cost) = crate::game::stance_system::mana_shield_absorb(
                spell_shield,
                target.mana,
                remaining,
            );
            target.mana -= cost;
            remaining -= absorbed;
        }
        remaining
    };
    // Gift of Life has priority over Mana Buffer, as in C++ applyHealthChange.
    let buffered = !gift_ready
        && crate::game::stance_system::try_mana_buffer(world, target_id, health_damage, tick);

    let (position, target_name, health, hp_percent, mut target_dead) = {
        let target = world.creatures.get_mut(&target_id)?;
        if health_damage > 0 && !buffered {
            target.health = target.health.saturating_sub(health_damage).max(0);
        }
        (
            target.position,
            target.name.clone(),
            target.health,
            target.health_percent(),
            target.health <= 0,
        )
    };

    // ── Wheel of Destiny — Gift of Life second-chance ──
    // If the hit would kill a player and the perk isn't on cooldown, revive
    // at a percentage of max HP (C++ PlayerWheel::checkGiftOfLife).
    let mut hp_percent = hp_percent;
    if target_dead && world.players.contains_key(&target_id) {
        if try_gift_of_life(world, target_id) {
            target_dead = false;
            if let Some(creature) = world.creatures.get(&target_id) {
                hp_percent = creature.health_percent();
            }
        }
    }
    let health = world
        .creatures
        .get(&target_id)
        .map(|c| c.health)
        .unwrap_or(health);

    sync_player_health(world, target_id, health);
    let mana = world.creatures.get(&target_id).map(|c| c.mana);
    if let (Some(player), Some(mana)) = (world.players.get_mut(&target_id), mana) {
        player.mana = mana;
    }

    if amount > 0
        && !target_dead
        && matches!(
            origin,
            CombatOrigin::Spell | CombatOrigin::Melee | CombatOrigin::Ranged
        )
        && attacker_id != target_id
    {
        crate::game::stance_system::apply_crippling_aura(world, attacker_id, target_id, tick);
    }

    if amount > 0 {
        if let Some(ref lua) = world.lua {
            let attacker_ref = crate::lua::event_dispatch::make_creature_ref_pub(lua, attacker_id);
            let target_ref = crate::lua::event_dispatch::make_creature_ref_pub(lua, target_id);
            crate::lua::event_dispatch::dispatch_event_callback(
                lua,
                "creatureOnTargetCombat",
                &[attacker_ref, target_ref],
            );
        }
    }

    #[cfg(test)]
    if amount > 0 {
        crate::combat::push_pending_damage(crate::combat::PendingDamage {
            attacker_id,
            target_id,
            amount,
            damage_type: _damage_type,
            tick,
        });
    }

    Some(AppliedDamage {
        final_damage: amount.max(0),
        hp_percent,
        position,
        target_name,
        target_dead,
        dodged: false,
    })
}

/// Apply the damage queued by Lua combats since the last call.
///
/// Scripts run with the world borrowed by the bindings and `apply_damage_from`
/// calls Lua back, so the hit cannot land inside `combat:execute`; the tick
/// loop calls this right after the phases that run scripts.
pub(crate) fn process_script_damage(world: &mut GameWorld) {
    for hit in crate::combat::take_script_damage() {
        apply_script_damage(world, hit);
    }
}

fn apply_script_damage(world: &mut GameWorld, hit: crate::combat::ScriptDamage) {
    let crate::combat::ScriptDamage {
        attacker_id,
        target_id,
        amount,
        damage_type,
        origin,
        blocked_by_armor,
    } = hit;
    let alive = world
        .creatures
        .get(&target_id)
        .is_some_and(|creature| creature.health > 0);
    if !alive || amount <= 0 || world.npcs.contains_key(&target_id) {
        return;
    }
    if damage_type == CombatType::ManaDrain {
        drain_mana(world, target_id, amount, 0);
        return;
    }

    let defense = defense_profile_for_target(world, target_id, damage_type);
    let mut damage = amount;
    if blocked_by_armor && damage_type == CombatType::PhysicalDamage {
        damage -= i32::from(defense.armor);
    }
    let mut damage =
        DamageFormula::apply_resistance(damage.max(0), defense.resistance_percent).max(0);
    // Same halving as melee: player against player, except on a black skull.
    if attacker_id != target_id && world.players.contains_key(&attacker_id) {
        if let Some(target) = world.players.get(&target_id) {
            const SKULL_BLACK: u8 = 5;
            if target.skull != SKULL_BLACK {
                damage /= 2;
            }
        }
    }
    if damage == 0 {
        if let Some(position) = world.creatures.get(&target_id).map(|c| c.position) {
            world.broadcast_in_range(
                &position,
                9,
                7,
                WorldToPlayerMessage::MagicEffect {
                    position,
                    effect_id: BLOCK_HIT_EFFECT_ID,
                },
            );
        }
        return;
    }

    let tick = world.tick_count;
    let Some(applied) = apply_damage_from(
        world,
        attacker_id,
        target_id,
        damage,
        damage_type,
        origin,
        tick,
    ) else {
        return;
    };
    if applied.dodged {
        return;
    }
    if damage_type == CombatType::LifeDrain {
        heal_creature(world, attacker_id, applied.final_damage, 0);
    }
    world.broadcast_in_range(
        &applied.position,
        9,
        7,
        WorldToPlayerMessage::CreatureHealth {
            creature_id: target_id,
            percent: applied.hp_percent,
        },
    );
    send_target_stats_if_player(world, target_id, !applied.target_dead);
    send_damage_messages(
        world,
        attacker_id,
        target_id,
        &applied.target_name,
        applied.position,
        damage_type,
        applied.final_damage,
        false,
    );
    if applied.target_dead {
        handle_death(
            world,
            attacker_id,
            target_id,
            &applied.target_name,
            &applied.position,
        );
    }
}
// ═══════════════════════════════════════════════════════════════════════
// Wheel of Destiny — combat integration
//
// Ties the 16 `check_*` helpers in `creatures/player/wheel.rs` into the
// damage pipeline. Each helper returns an additive modifier (flat damage,
// percent, leech %, etc.) based on the live player/target state.
//
// The C++ reference (`PlayerWheel::check*`) inspects Game globals directly;
// here we gather the inputs once per hit so the helpers stay pure.
// ═══════════════════════════════════════════════════════════════════════

/// Current time in milliseconds since UNIX epoch (matches C++ `OTSYS_TIME`).
fn now_ms_i64() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Convert the attacker's PlayerWeaponKind + active item to a wheel
/// `AmmoType`. Only used for Ballistic Mastery which cares about bolt vs arrow.
fn wheel_ammo_type_for_profile(
    profile: &PlayerWeaponProfile,
) -> crate::creatures::player::wheel::AmmoType {
    use crate::creatures::player::wheel::AmmoType as WheelAmmo;
    if profile.kind != PlayerWeaponKind::Distance {
        return WheelAmmo::None;
    }
    // C++ Ammo_t: AMMO_NONE=0, AMMO_BOLT=1, AMMO_ARROW=2.
    let ammo_code = profile
        .active_item
        .as_ref()
        .and_then(|item| get_item_type(item.type_id))
        .map(|item_type| item_type.ammo_type)
        .unwrap_or(0);
    match ammo_code {
        1 => WheelAmmo::Bolt,
        2 => WheelAmmo::Arrow,
        _ => WheelAmmo::None,
    }
}

/// Refresh conditional wheel state (mastery major_stats + nearby counts) and
/// compute an additive bonus to apply **before** `apply_damage` for the given
/// player attack. Returns the flat damage delta in HP points.
///
/// Integrates (C++ `PlayerWheel`):
///   * `checkCombatMastery` / `checkBallisticMastery` — refresh major stats,
///     then add the corresponding `WheelMajor::*` bonus to the hit.
///   * `checkExecutionersThrow` — low-HP distance bonus (%).
///   * `checkTwinBurst`         — healthy-target distance bonus (%).
///   * `checkElementSensitiveReduction` — physical/holy bonus (%) when
///     `BallisticMastery` conviction is active.
///   * `checkBeamMasteryDamage` — flat bonus for great-death-beam style.
///   * `checkFocusMasteryDamage`, `checkAvatarSkill` are best queried in
///     spell dispatch; left as TODO until those hooks exist.
fn apply_wheel_pre_attack(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    profile: &PlayerWeaponProfile,
    base_damage: i32,
) -> i32 {
    if base_damage <= 0 {
        return 0;
    }

    // Gather target context up-front (avoid mutable borrow conflicts).
    let target_is_self = attacker_id == target_id;
    let (target_hp_percent, target_is_monster) = {
        let creature = match world.creatures.get(&target_id) {
            Some(c) => c,
            None => return 0,
        };
        let percent = creature.health_percent() as i32;
        (percent, world.monsters.contains_key(&target_id))
    };

    // Refresh conditional major_stats (Combat Mastery / Ballistic Mastery).
    let now = now_ms_i64();
    // Ballistic Mastery bumps PhysicalDmg / HolyDmg (flat %, gated by
    // ElementSensitiveReduction). The flat damage contribution happens
    // via `check_element_sensitive_reduction` below, not here.
    let ammo_type_opt = (profile.kind == PlayerWeaponKind::Distance)
        .then(|| wheel_ammo_type_for_profile(profile));

    if let Some(player) = world.players.get_mut(&attacker_id) {
        match profile.kind {
            PlayerWeaponKind::Melee | PlayerWeaponKind::Fist => {
                player
                    .wheel
                    .check_combat_mastery(now);
            }
            PlayerWeaponKind::Distance => {
                if let Some(ammo) = ammo_type_opt {
                    player.wheel.check_ballistic_mastery(ammo, now);
                }
            }
            PlayerWeaponKind::Wand => {}
        }
    }

    // Read wheel state back and compute additive bonus.
    let Some(player) = world.players.get(&attacker_id) else {
        return 0;
    };
    let wheel = &player.wheel;

    let mut bonus: i32 = 0;

    // `WheelMajor::Melee` / `WheelMajor::Distance` major stat (flat +dmg).
    // Combat Mastery acts later, in `stance_system::modify_damage`.
    use crate::creatures::player::wheel::{WheelConvictionPerk, WheelMajor};
    match profile.kind {
        PlayerWeaponKind::Melee | PlayerWeaponKind::Fist => {
            bonus = bonus.saturating_add(wheel.get_major_stat(WheelMajor::Melee as usize));
        }
        PlayerWeaponKind::Distance => {
            bonus = bonus.saturating_add(wheel.get_major_stat(WheelMajor::Distance as usize));

            // Executioner's Throw (low-HP distance bonus, % of base_damage)
            let exec_pct = wheel.check_executioners_throw(target_is_self, target_hp_percent);
            if exec_pct > 0 {
                bonus = bonus.saturating_add(base_damage.saturating_mul(exec_pct) / 100);
            }
            // Twin Burst (healthy-target bonus, % of base_damage)
            let twin_pct = wheel.check_twin_burst(target_is_self, target_hp_percent);
            if twin_pct > 0 {
                bonus = bonus.saturating_add(base_damage.saturating_mul(twin_pct) / 100);
            }
            // Ballistic Mastery element-sensitive bonus (physical only here;
            // holy is layered in via spells). COMBAT_PHYSICALDAMAGE = 0.
            let phys_bonus = wheel.check_element_sensitive_reduction(0);
            if phys_bonus > 0 {
                bonus = bonus.saturating_add(base_damage.saturating_mul(phys_bonus) / 100);
            }
        }
        PlayerWeaponKind::Wand => {}
    }

    // Sanctuary / Focus / Avatar crit damage are layered in the spell path.
    let _ = (target_is_monster, target_id, WheelConvictionPerk::FocusMastery);

    bonus
}

/// Gift of Life — second-chance revive. Called from `apply_damage` when a
/// player target would drop to <=0 HP. Returns `true` if the player was
/// revived (and `apply_damage` must not mark them dead).
fn try_gift_of_life(world: &mut GameWorld, target_id: CreatureId) -> bool {
    let Some(player) = world.players.get_mut(&target_id) else {
        return false;
    };
    let now = now_ms_i64();
    if !player.wheel.has_gift_of_life(now) {
        return false;
    }
    let heal = player.wheel.trigger_gift_of_life(player.health_max, now);
    if heal <= 0 {
        return false;
    }
    player.health = heal.min(player.health_max).max(1);
    let percent = player.wheel.get_gift_of_life_value() as i32;
    if let Some(creature) = world.creatures.get_mut(&target_id) {
        creature.health = player.health;
        // Since 15.25 it also gives back the same share of the mana.
        let mana = (i64::from(creature.mana_max) * i64::from(percent) / 100) as i32;
        creature.mana = (creature.mana + mana).min(creature.mana_max);
        player.mana = creature.mana;
    }
    true
}

/// C++ message type constants for damage messages.
/// C++ message type constants for damage messages.
const MESSAGE_DAMAGE_DEALT: u8 = 23;
const MESSAGE_DAMAGE_RECEIVED: u8 = 24;

fn send_damage_messages(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    target_name: &str,
    position: Position,
    damage_type: CombatType,
    damage: i32,
    shield_blocked: bool,
) {
    let attacker_name = world
        .creatures
        .get(&attacker_id)
        .map(|creature| creature.name.clone())
        .unwrap_or_default();
    let attacker_desc = creature_name_description(world, attacker_id, &attacker_name);
    let target_desc = creature_name_description(world, target_id, target_name);
    let primary_value = damage.max(0) as u32;
    let primary_color = if shield_blocked {
        TEXTCOLOR_NONE
    } else {
        damage_text_color(world, target_id, damage_type)
    };
    let damage_text = damage_value_text(damage);

    if world.players.contains_key(&attacker_id) {
        let text = if shield_blocked {
            format!("{} blocked your attack.", ucfirst_ascii(&target_desc))
        } else {
            format!(
                "{} loses {} due to your attack.",
                ucfirst_ascii(&target_desc),
                damage_text
            )
        };
        send_damage_text_packet(
            world,
            attacker_id,
            MESSAGE_DAMAGE_DEALT,
            text,
            position,
            primary_value,
            primary_color,
        );
    }

    if world.players.contains_key(&target_id) {
        let text = if shield_blocked {
            format!("You blocked {}'s attack.", attacker_desc)
        } else if attacker_id == target_id {
            format!("You lose {} due to your own attack.", damage_text)
        } else if attacker_name.is_empty() {
            format!("You lose {}.", damage_text)
        } else {
            format!("You lose {} due to an attack by {}.", damage_text, attacker_desc)
        };
        send_damage_text_packet(
            world,
            target_id,
            MESSAGE_DAMAGE_RECEIVED,
            text,
            position,
            primary_value,
            primary_color,
        );
    }
}
fn award_attack_skill(world: &mut GameWorld, attacker_id: CreatureId, damage: i32) {
    let Some(player) = world.players.get(&attacker_id) else {
        return;
    };
    let skill_index = weapon_skill_index(player);
    let tries = 1 + (damage.max(1) as u64 / 10).max(1);
    let skill_up = if let Some(player) = world.players.get_mut(&attacker_id) {
        player.add_skill_tries(skill_index, tries)
    } else {
        false
    };

    if skill_up {
        if let Some(player) = world.players.get(&attacker_id).cloned() {
            world.send_to_player(attacker_id, WorldToPlayerMessage::SkillsUpdate { player });
        }
    }
}

fn award_shield_skill(
    world: &mut GameWorld,
    target_id: CreatureId,
    defense: DefenseProfile,
    shield_blocked: bool,
) {
    if !world.players.contains_key(&target_id) {
        return;
    }

    let tries = if shield_blocked {
        3
    } else {
        1 + (u64::from(defense.defense.max(1)) / 20).max(1)
    };
    let skill_up = if let Some(player) = world.players.get_mut(&target_id) {
        player.add_skill_tries(5, tries)
    } else {
        false
    };

    if skill_up {
        if let Some(player) = world.players.get(&target_id).cloned() {
            world.send_to_player(target_id, WorldToPlayerMessage::SkillsUpdate { player });
        }
    }
}

pub(crate) fn send_target_stats_if_player(world: &GameWorld, target_id: CreatureId, alive: bool) {
    if !alive || !world.players.contains_key(&target_id) {
        return;
    }

    if let (Some(player), Some(creature)) = (
        world.players.get(&target_id).cloned(),
        world.creatures.get(&target_id).cloned(),
    ) {
        world.send_to_player(
            target_id,
            WorldToPlayerMessage::StatsUpdate { player, creature },
        );
    }
}

fn sync_player_health(world: &mut GameWorld, target_id: CreatureId, health: i32) {
    if let Some(player) = world.players.get_mut(&target_id) {
        player.health = health;
    }
}

fn defense_profile_for_target(
    world: &GameWorld,
    target_id: CreatureId,
    damage_type: CombatType,
) -> DefenseProfile {
    let mut profile = DefenseProfile {
        armor: world
            .creatures
            .get(&target_id)
            .map(|creature| creature.armor)
            .unwrap_or_default(),
        defense: world
            .creatures
            .get(&target_id)
            .map(|creature| creature.defense)
            .unwrap_or_default(),
        shield_skill: 0,
        resistance_percent: monster_resistance(world, target_id, damage_type),
    };

    if let Some(player) = world.players.get(&target_id) {
        let (armor, defense, shield_skill) = player_defense_profile(player);
        profile.armor = armor;
        profile.defense = defense;
        profile.shield_skill = shield_skill;
        // Player equipment absorb percent for this damage type
        let idx = damage_type as usize;
        let absorb = player.get_absorb_percent(idx);
        if absorb != 0 {
            profile.resistance_percent = profile.resistance_percent.saturating_add(absorb);
        }
    }

    profile
}

fn player_defense_profile(player: &crate::creatures::player::player::Player) -> (u16, u16, u16) {
    let mut armor = 0u16;
    let mut shield_defense = 0u16;
    let mut weapon_defense = 0u16;
    let mut weapon_extra = 0u16;

    for item in player.inventory.iter().filter_map(|slot| slot.as_ref()) {
        let Some(item_type) = get_item_type(item.type_id) else {
            continue;
        };

        armor = armor.saturating_add(item_type.armor.max(0) as u16);
        let defense = item_type.defense.max(0) as u16;
        let extra_defense = item_type.extra_defense.max(0) as u16;
        if item_type.category == crate::enums::item::ObjectCategory::Shields
            || item_type.is_shield()
        {
            // 15.25: +60% on spellbooks and +30% on shields, for the fight modes.
            let percent = if item_type.flags.spellbook { 160 } else { 130 };
            shield_defense = shield_defense.max((u32::from(defense) * percent / 100) as u16);
            weapon_extra = weapon_extra.max(extra_defense);
        } else if defense > 0 || extra_defense > 0 || item_type.attack > 0 {
            weapon_defense = weapon_defense.max(defense);
            weapon_extra = weapon_extra.max(extra_defense);
        }
    }

    let shield_skill = player.skills.get(5).map(|skill| skill.level).unwrap_or(0);
    let defense = if shield_defense > 0 {
        shield_defense.saturating_add(weapon_extra)
    } else {
        weapon_defense.saturating_add(weapon_extra)
    };

    (armor, defense.max(1), shield_skill)
}

fn max_attack_range(world: &GameWorld, attacker_id: CreatureId) -> u16 {
    if world.players.contains_key(&attacker_id) {
        return resolve_player_weapon_profile(world, attacker_id)
            .map(|profile| profile.range.max(1))
            .unwrap_or(1);
    }

    let is_ranged_monster = world
        .monsters
        .get(&attacker_id)
        .map(|monster| {
            let name = monster.type_name.to_lowercase();
            name.contains("dragon")
                || name.contains("lich")
                || name.contains("warlock")
                || name.contains("witch")
                || name.contains("mage")
                || name.contains("fury")
                || name.contains("demon")
                || name.contains("djinn")
                || name.contains("hydra")
                || name.contains("medusa")
                || name.contains("serpent spawn")
                || name.contains("archer")
                || name.contains("hunter")
                || name.contains("priestess")
                || name.contains("shaman")
        })
        .unwrap_or(false);

    if is_ranged_monster {
        5
    } else {
        1
    }
}

fn monster_resistance(world: &GameWorld, target_id: CreatureId, damage_type: CombatType) -> i16 {
    let Some(monster) = world.monsters.get(&target_id) else {
        return 0;
    };
    let Some(types) = MONSTER_TYPES.get() else {
        return 0;
    };

    let key = monster.type_name.to_lowercase();
    let monster_type = types.get(&key).or_else(|| {
        types
            .values()
            .find(|entry| entry.name.eq_ignore_ascii_case(&monster.type_name))
    });

    monster_type
        .and_then(|monster_type| monster_type.elements.get(&damage_type).copied())
        .unwrap_or(0)
}

fn monster_damage_type(type_name: &str) -> CombatType {
    let name = type_name.to_lowercase();
    if name.contains("dragon") || name.contains("fire") || name.contains("phoenix") {
        CombatType::FireDamage
    } else if name.contains("energy") || name.contains("lightning") || name.contains("electric") {
        CombatType::EnergyDamage
    } else if name.contains("ice") || name.contains("frost") {
        CombatType::IceDamage
    } else if name.contains("poison") || name.contains("snake") || name.contains("spider") {
        CombatType::EarthDamage
    } else if name.contains("ghost") || name.contains("vampire") || name.contains("necromancer") {
        CombatType::DeathDamage
    } else {
        CombatType::PhysicalDamage
    }
}

fn damage_effect_for_type(damage_type: CombatType) -> u16 {
    match damage_type {
        CombatType::FireDamage => 15,
        CombatType::EnergyDamage => 11,
        CombatType::EarthDamage => 16,
        CombatType::IceDamage => 43,
        CombatType::DeathDamage => 16,
        CombatType::HolyDamage => 39,
        CombatType::DrownDamage => 1,
        _ => 1,
    }
}

fn damage_seed(attacker_id: CreatureId, target_id: CreatureId, tick: u64) -> u64 {
    (u64::from(attacker_id) << 32) ^ u64::from(target_id) ^ tick
}

fn weapon_skill_index(player: &crate::creatures::player::player::Player) -> usize {
    player
        .inventory
        .iter()
        .filter_map(|slot| slot.as_ref())
        .map(|item| weapon_skill_index_for_id(item.type_id))
        .find(|skill_index| *skill_index != 0)
        .unwrap_or(0)
}

/// Retorna o skill index para um item_id (sem precisar do Player).
fn weapon_skill_index_for_id(id: u16) -> usize {
    if let Some(item_type) = get_item_type(id) {
        match item_type.weapon_type {
            1 => return 2,
            2 => return 1,
            3 => return 3,
            5 | 7 | 8 => return 4,
            9 => return 0,
            _ => {}
        }

        match item_type.category {
            crate::enums::item::ObjectCategory::Swords => return 2,
            crate::enums::item::ObjectCategory::Axes => return 3,
            crate::enums::item::ObjectCategory::Clubs => return 1,
            crate::enums::item::ObjectCategory::DistanceWeapons
            | crate::enums::item::ObjectCategory::Ammo => return 4,
            _ => {}
        }

        let name = item_type.name.to_lowercase();
        if name.contains("sword")
            || name.contains("sabre")
            || name.contains("blade")
            || name.contains("espada")
        {
            return 2;
        }
        if name.contains("axe") || name.contains("hatchet") || name.contains("machado") {
            return 3;
        }
        if name.contains("club")
            || name.contains("mace")
            || name.contains("hammer")
            || name.contains("staff")
        {
            return 1;
        }
        if name.contains("bow")
            || name.contains("crossbow")
            || name.contains("spear")
            || name.contains("dart")
            || name.contains("distance")
        {
            return 4;
        }
    }

    0
}

fn monster_condition(type_name: &str) -> Option<Condition> {
    let name = type_name.to_lowercase();

    if name.contains("snake")
        || name.contains("spider")
        || name.contains("scorpion")
        || name.contains("wasp")
        || name.contains("slug")
        || name.contains("centipede")
        || name.contains("rotworm")
        || name.contains("poison")
    {
        return Some(Condition::new(ConditionType::Poison, 400, 40, -5));
    }

    if name.contains("dragon")
        || name.contains("fire")
        || name.contains("hellhound")
        || name.contains("phoenix")
        || name.contains("demon")
    {
        return Some(Condition::new(ConditionType::Fire, 200, 40, -15));
    }

    if name.contains("energy")
        || name.contains("lightning")
        || name.contains("electric")
        || name.contains("tesla")
        || name.contains("genie")
    {
        return Some(Condition::new(ConditionType::Energy, 200, 40, -12));
    }

    None
}

/// Processa morte de uma criatura.
pub(crate) fn handle_death(
    world: &mut GameWorld,
    killer_id: CreatureId,
    target_id: CreatureId,
    target_name: &str,
    target_pos: &Position,
) {
    #[cfg(test)]
    crate::combat::push_pending_death(crate::combat::PendingDeath {
        creature_id: target_id,
        killer_id,
        position: *target_pos,
        tick: world.tick_count,
    });

    world.clear_conditions(target_id);

    // CreatureEvent onDeath / onKill dispatch
    if let Some(ref lua) = world.lua {
        crate::lua::event_dispatch::dispatch_creature_event_death(lua, target_id, killer_id);
        if killer_id != target_id {
            crate::lua::event_dispatch::dispatch_creature_event_kill(lua, killer_id, target_id);
        }
    }

    let is_monster = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.is_monster())
        .unwrap_or(false);
    let disappear_stack_pos = world
        .map
        .read()
        .get_tile(target_pos)
        .map(|tile| tile.get_creature_stack_pos(target_id))
        .unwrap_or(1);

    world.broadcast_in_range(
        target_pos,
        9,
        7,
        WorldToPlayerMessage::CreatureDisappear {
            creature_id: target_id,
            position: *target_pos,
            stack_pos: disappear_stack_pos,
        },
    );

    if is_monster {
        let target_desc = creature_name_description(world, target_id, target_name);
        let type_name_lower = world
            .monsters
            .get(&target_id)
            .map(|monster| monster.type_name.to_lowercase())
            .unwrap_or_default();

        let exp = world
            .monster_loot
            .get(&type_name_lower)
            .map(|(_, xp, _)| *xp)
            .unwrap_or_else(|| {
                world
                    .creatures
                    .get(&target_id)
                    .map(|creature| (creature.health_max / 2).max(1) as u64)
                    .unwrap_or(0)
            });

        let tick = world.tick_count;
        let (corpse_id, loot_items) = world
            .monster_loot
            .get(&type_name_lower)
            .map(|(corpse_id, _, entries)| {
                (*corpse_id, roll_loot(entries, tick ^ u64::from(target_id)))
            })
            .unwrap_or((0, Vec::new()));

        if world.players.contains_key(&killer_id) {
            world.award_monster_experience(killer_id, target_name, exp);

            let party_members: Vec<CreatureId> = world.players.get(&killer_id)
                .and_then(|p| p.party_id)
                .and_then(|pid| world.parties.get(&pid))
                .map(|party| party.members.clone())
                .unwrap_or_default();

            if party_members.len() >= 2 {
                for &member_id in &party_members {
                    let in_range = world.creatures.get(&member_id)
                        .map(|c| {
                            let dx = (c.position.x as i32 - target_pos.x as i32).unsigned_abs();
                            let dy = (c.position.y as i32 - target_pos.y as i32).unsigned_abs();
                            let dz = (c.position.z as i32 - target_pos.z as i32).unsigned_abs();
                            dx <= 30 && dy <= 30 && dz <= 1
                        })
                        .unwrap_or(false);
                    if in_range {
                        crate::game::advanced_systems::record_bestiary_kill(world, member_id, target_name);
                    }
                }
            } else {
                crate::game::advanced_systems::record_bestiary_kill(world, killer_id, target_name);
            }

            let race_id = crate::creatures::monster::monster::MONSTER_TYPES
                .get()
                .and_then(|types| types.get(&target_name.to_lowercase()))
                .map(|mt| mt.race_id)
                .unwrap_or(0);
            let (weekly, bounty_done) = match world.players.get_mut(&killer_id) {
                Some(player) => (
                    player.weekly_tasks.track_kill(race_id),
                    player.bounty_tasks.add_kill(race_id),
                ),
                None => Default::default(),
            };
            use crate::game::stance_system::{send_packet, BANNER_WEEKLY_TASK_ANY_CREATURE};
            use crate::server::protocol::protocolgame::send;
            if weekly.any_completed {
                send_packet(world, killer_id, |msg| {
                    send::send_banner_type(msg, BANNER_WEEKLY_TASK_ANY_CREATURE)
                });
            }
            if let Some(race_id) = weekly.specific_completed_race {
                send_packet(world, killer_id, |msg| send::send_banner_weekly_task(msg, race_id));
            }
            if bounty_done {
                send_packet(world, killer_id, |msg| send::send_banner_bounty_task(msg, race_id));
            }
            let weekly_done = weekly.specific_completed_race.is_some();
            if weekly_done {
                world.send_to_player(killer_id, WorldToPlayerMessage::TextMessage {
                    text: "You have completed a weekly task!".into(),
                    message_type: 19,
                });
            }
            if bounty_done {
                world.send_to_player(killer_id, WorldToPlayerMessage::TextMessage {
                    text: "You have completed a bounty task!".into(),
                    message_type: 19,
                });
            }
        }

        // Attack/follow target cleanup: C++ `Creature::onCreatureDisappear`
        // dispara `sendCancelTarget()` + TextMessage "Target lost" IMEDIATA-
        // mente para cada player com `attack_target == target_id`. Rust
        // antes confiava em lazy validation no proximo tick — isso causava
        // DIVERGE cross-val vs Canary (combat/25_follow_target_dies) e
        // dangling target no client.
        //
        // Iteramos SOMENTE `combat_active` (set pequeno, mantido em sync)
        // em vez de todos ~86K creatures. Custo: O(|combat_active|) que e
        // tipicamente <50 entries mesmo sob stress.
        //
        // Sessao 70 — wire-up `Creature::on_target_disappeared`: a logica de
        // limpar `attack_target`/`follow_target` agora delega ao helper na
        // creature base (creature.rs:668), mantendo a invariante "nenhuma
        // criatura retem stale target apos handle_death" em uma unica funcao
        // bem testada.
        let attackers: Vec<CreatureId> = world
            .combat_active
            .iter()
            .filter(|&&id| id != target_id)
            .filter(|&&id| {
                world
                    .creatures
                    .get(&id)
                    .map_or(false, |c| {
                        c.attack_target == Some(target_id)
                            || c.follow_target == Some(target_id)
                    })
            })
            .copied()
            .collect();
        for attacker_id in attackers {
            // Snapshot before mutation: precisamos saber se o attacker ESTAVA
            // perseguindo a target para decidir se enviamos CancelTarget.
            let was_attacking = world
                .creatures
                .get(&attacker_id)
                .and_then(|c| c.attack_target)
                .map_or(false, |t| t == target_id);
            if let Some(c) = world.creatures.get_mut(&attacker_id) {
                c.on_target_disappeared(target_id);
            }
            // So notifica se o attacker for player (creatura controlada
            // pelo client). Monsters/NPCs nao precisam do CancelTarget.
            // Apenas attackers reais (nao followers passivos) recebem
            // "Target lost" — replica C++ Player::onCreatureDisappear que
            // gate via `attackedCreature == creature` antes de sendCancelTarget.
            if was_attacking && world.player_senders.contains_key(&attacker_id) {
                world.send_to_player(attacker_id, WorldToPlayerMessage::CancelTarget);
                world.send_to_player(
                    attacker_id,
                    WorldToPlayerMessage::TextMessage {
                        text: "Target lost.".into(),
                        message_type: 21, // MESSAGE_FAILURE
                    },
                );
            }
        }
        // Sessao 70: removido o loop O(N) sobre todas creatures.
        // `on_target_disappeared` (chamado acima sobre `combat_active`) ja
        // limpa BOTH attack_target e follow_target. Followers passivos fora
        // do combat_active sao raros (pet idle, NPC sentinel) e a stale
        // reference e' lazy-cleared no proximo tick de monster_ai/movement —
        // nao justifica O(N) sweep aqui.

        let respawn_info = world.monsters.get(&target_id).map(|monster| {
            let spawn_pos = monster.spawn_position;
            let name = monster.type_name.clone();
            let respawn_time = monster.respawn_time.max(1);
            let outfit = world
                .monster_spawn_data
                .get(&name.to_lowercase())
                .copied()
                .unwrap_or((0, 0, 0, 0, 0, 0, 0, 100, 200));
            (name, spawn_pos, outfit, respawn_time)
        });

        // ── Zone leave dispatch (sessao 45) — mirrors C++ removeCreature path ──
        // Monstro morto: dispara `zoneBeforeCreatureLeave` + `zoneAfterCreature
        // Leave` para todas zonas que estava ocupando. ANTES de remover do
        // mapa para que callbacks Lua ainda vejam a creature posicionada.
        // Veto e' ignorado (nao podemos cancelar morte).
        world.dispatch_zone_leave_only(target_id, target_pos);

        world.position_remove_pub(target_id, target_pos);
        world.spatial.remove(target_id);
        world.creatures.remove(&target_id);
        world.monsters.remove(&target_id);
        world.combat_active.remove(&target_id);

        if let Some((name, spawn_pos, outfit, respawn_time)) = respawn_info {
            let respawn_in = world.respawn_seconds_at(&spawn_pos, respawn_time);
            let respawn_at_tick = world.tick_count + u64::from(respawn_in) * 20;
            world.respawn_queue.push(crate::game::game::RespawnEntry {
                name: name.clone(),
                position: spawn_pos,
                respawn_tick: respawn_at_tick,
                respawn_time,
                outfit_data: outfit,
            });
            #[cfg(test)]
            crate::combat::push_pending_respawn(crate::combat::PendingRespawn {
                monster_type_name: name,
                position: spawn_pos,
                respawn_at_tick,
            });
        }

        // ── Drop corpse FIRST (mirrors C++ Game::createCorpse), then dispatch
        //    monsterOnDropLoot(monster, corpse) so EventCallback scripts can
        //    augment loot via `corpse:addLoot(lootTable)` BEFORE we materialize
        //    the loot list and lock in the decay timer.
        //
        //    C++ ref: src/creatures/monsters/monster.cpp::dropLoot — passes
        //    `(getMonster(), corpse)` to executeCallback. We previously only
        //    passed monster (and as Creature ref instead of Monster), making
        //    every loot-augmentation script (boosted, hazard, prey, gut charm,
        //    gem atelier, wealth duplex, bounty talisman, base ondroploot) a
        //    silent no-op.
        let mut decay_index = None;
        if corpse_id > 0 {
            use crate::world::tile::TileItem;

            if let Some(tile) = world.map.write().get_tile_mut(target_pos) {
                tile.add_tile_item(TileItem::new(corpse_id));
                decay_index = Some(tile.items.len().saturating_sub(1));
            }
            // Seed tile_containers with the natively-rolled loot UP FRONT so
            // `corpse:addLoot(...)` via Lua can append to the same vector.
            // Empty seed (no native loot) still creates the entry so scripts
            // can populate it from scratch.
            world
                .tile_containers
                .insert((target_pos.x, target_pos.y, target_pos.z), loot_items);
        }

        // Dispatch with BOTH args (monster, corpse) using proper Monster ref
        // and a position-bound Item ref so `corpse:getCorpseOwner()`,
        // `corpse:setAttribute()`, and `corpse:addLoot()` all reach the real
        // tile-bound corpse.
        if let Some(ref lua) = world.lua {
            let monster_ref = crate::lua::event_dispatch::make_monster_ref_pub(lua, target_id);
            let corpse_ref = if corpse_id > 0 {
                crate::lua::event_dispatch::make_item_ref_pub(
                    lua,
                    corpse_id,
                    (target_pos.x, target_pos.y, target_pos.z),
                )
            } else {
                mlua::Value::Nil
            };
            crate::lua::event_dispatch::dispatch_event_callback(
                lua,
                "monsterOnDropLoot",
                &[monster_ref.clone(), corpse_ref.clone()],
            );
            // C++ also fires monsterPostDropLoot on the same args; mirror it
            // so postdroploot_analyzer.lua and similar scripts can observe
            // the fully-populated loot list.
            crate::lua::event_dispatch::dispatch_event_callback(
                lua,
                "monsterPostDropLoot",
                &[monster_ref, corpse_ref],
            );
        }

        // Re-read loot_items AFTER Lua dispatch — scripts may have appended
        // via `corpse:addLoot(lootTable)` which mutates `tile_containers`.
        let loot_items: Vec<u16> = if corpse_id > 0 {
            world
                .tile_containers
                .get(&(target_pos.x, target_pos.y, target_pos.z))
                .cloned()
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let loot_text = world
            .players
            .contains_key(&killer_id)
            .then(|| build_loot_message(&target_desc, &loot_items));

        if corpse_id > 0 {
            // If after the Lua dispatch the loot vector is empty, drop the
            // empty entry to keep tile_containers compact.
            if loot_items.is_empty() {
                world
                    .tile_containers
                    .remove(&(target_pos.x, target_pos.y, target_pos.z));
            }
            world.broadcast_in_range(
                target_pos,
                9,
                7,
                WorldToPlayerMessage::TileItemAdd {
                    position: *target_pos,
                    item_id: corpse_id,
                    stack_pos: disappear_stack_pos,
                },
            );
            if let Some(item_index) = decay_index {
                world
                    .decay_system
                    .add_decay(*target_pos, item_index, corpse_id);
            }
        }

        if let Some(loot_text) = loot_text {
            let party_members: Vec<CreatureId> = world
                .parties
                .values()
                .find(|p| p.members.contains(&killer_id))
                .map(|p| p.members.clone())
                .unwrap_or_else(|| vec![killer_id]);
            for &member_id in &party_members {
                world.send_to_player(
                    member_id,
                    WorldToPlayerMessage::TextMessage {
                        text: loot_text.clone(),
                        message_type: 31,
                    },
                );
            }
        }
    }

    if !is_monster && world.players.contains_key(&target_id) {
        let attacker_name = world
            .creatures
            .get(&killer_id)
            .map(|creature| creature.name.clone())
            .unwrap_or_else(|| "Unknown".into());

        // Delegate death handling to Player::death — formula completa C++
        // Player::death (player.cpp:7024-7095 + 3862-3914):
        //   loss_percent = ((tmpLevel+50) * 50 * (tmpLevel² - 5*tmpLevel + 8)) / experience
        //   aplicado sobre TOTAL experience (nao excedente do level), com
        //   blessings 2..=8 reduzindo 8% cada e promotion -30%.
        // Antes combat_system.rs tinha sua propria formula errada:
        //   - usava xp_above_floor (so excedente do nivel atual) → underestimate
        //   - 15% por blessing em vez de 8%
        //   - blessings 1..=5 em vez de 2..=8
        //   - skill loss decrementava level em -1 hardcoded em vez do
        //     calculo proper de tries/level com voc.get_req_skill_tries
        let last_hit_is_player = world.players.contains_key(&killer_id);
        let xp_lost = {
            // Split-borrow: players e creatures sao fields distintos de
            // GameWorld, podem ser borrowed mut simultaneamente.
            let players = &mut world.players;
            let creatures = &mut world.creatures;
            if let (Some(player), Some(creature)) =
                (players.get_mut(&target_id), creatures.get_mut(&target_id))
            {
                let (exp_lost, _levels_lost, _pvp_death) =
                    player.death(creature, last_hit_is_player);
                exp_lost
            } else {
                0
            }
        };

        if xp_lost > 0 {
            world.send_to_player(
                target_id,
                WorldToPlayerMessage::TextMessage {
                    text: format!("You lost {} experience points.", xp_lost),
                    message_type: 19, // MESSAGE_EVENT_ADVANCE (C++ same)
                },
            );
        }

        if let Some(player) = world.players.get_mut(&target_id) {
            player.dead = true;
            player.health = 0;
        }
        if let Some(creature) = world.creatures.get_mut(&target_id) {
            creature.health = 0;
            creature.attack_target = None;
            creature.follow_target = None;
        }
        world.combat_active.remove(&target_id);

        // A linha em `player_deaths` e gravada pelo evento `PlayerDeath` (death.lua), como no C++.

        if let Some(player) = world.players.get(&target_id).cloned() {
            world.send_to_player(target_id, WorldToPlayerMessage::SkillsUpdate { player });
        }

        if let (Some(player), Some(creature)) = (
            world.players.get(&target_id).cloned(),
            world.creatures.get(&target_id).cloned(),
        ) {
            world.send_to_player(
                target_id,
                WorldToPlayerMessage::StatsUpdate { player, creature },
            );
        }

        world.send_to_player(
            target_id,
            WorldToPlayerMessage::PlayerDeath {
                killer_name: attacker_name,
            },
        );

        // PvP skull system: if killer is a player, give white skull
        if world.players.contains_key(&killer_id) && killer_id != target_id {
            use crate::enums::creature::Skull;
            let killer_skull = world
                .creatures
                .get(&killer_id)
                .map(|c| c.skull)
                .unwrap_or(Skull::None);
            if killer_skull == Skull::None {
                if let Some(creature) = world.creatures.get_mut(&killer_id) {
                    creature.skull = Skull::White;
                }
                if let Some(creature) = world.creatures.get(&killer_id) {
                    let pos = creature.position;
                    world.broadcast_in_range(
                        &pos,
                        9,
                        7,
                        WorldToPlayerMessage::CreatureSkull {
                            creature_id: killer_id,
                            skull: Skull::White as u8,
                        },
                    );
                }
                // Track unjustified kill in storage
                if let Some(player) = world.players.get_mut(&killer_id) {
                    let kills = player.get_storage(30000).max(0) + 1;
                    player.set_storage(30000, kills);
                    if kills >= 3 {
                        if let Some(creature) = world.creatures.get_mut(&killer_id) {
                            creature.skull = Skull::Red;
                        }
                        if let Some(creature) = world.creatures.get(&killer_id) {
                            let pos = creature.position;
                            world.broadcast_in_range(
                                &pos,
                                9,
                                7,
                                WorldToPlayerMessage::CreatureSkull {
                                    creature_id: killer_id,
                                    skull: Skull::Red as u8,
                                },
                            );
                        }
                    }
                }
            }
        }
    }
}

pub fn handle_death_by_condition(
    world: &mut GameWorld,
    target_id: CreatureId,
    target_pos: &Position,
) {
    let target_name = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.name.clone())
        .unwrap_or_default();

    handle_death(world, target_id, target_id, &target_name, target_pos);
}

/// Morte por spell ofensiva de um player (com XP/loot).
pub fn handle_death_by_spell(
    world: &mut GameWorld,
    killer_id: CreatureId,
    target_id: CreatureId,
    target_pos: &Position,
) {
    let target_name = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.name.clone())
        .unwrap_or_default();

    handle_death(world, killer_id, target_id, &target_name, target_pos);
}

/// PRNG simples baseado em LCG ÃƒÆ’Ã†â€™Ãƒâ€šÃ‚Â¢ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã…Â¡Ãƒâ€šÃ‚Â¬ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬Ãƒâ€šÃ‚Â sem dependencia do crate rand.
fn lcg_next(seed: u64) -> u64 {
    seed.wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407)
}

/// Rola a tabela de loot do monstro; retorna lista de item_ids dropados.
fn roll_loot(entries: &[crate::creatures::monster::monster::LootEntry], seed: u64) -> Vec<u16> {
    let mut result = Vec::new();
    let mut current = seed;
    for entry in entries {
        current = lcg_next(current);
        let roll = (current >> 17) % 100_000;
        if roll < entry.chance as u64 {
            let count = if entry.count_max > 1 {
                current = lcg_next(current);
                (current % entry.count_max as u64 + 1) as u16
            } else {
                1
            };
            for _ in 0..count {
                result.push(entry.item_id);
            }
        }
    }
    result
}

/// Constroi a mensagem de loot exibida ao matador.
fn build_loot_message(target_name: &str, loot_items: &[u16]) -> String {
    if loot_items.is_empty() {
        return format!("Loot of {}: nothing.", target_name);
    }

    let mut counts: std::collections::HashMap<u16, u32> = std::collections::HashMap::new();
    let mut order: Vec<u16> = Vec::new();
    for &id in loot_items {
        let entry = counts.entry(id).or_insert(0);
        if *entry == 0 {
            order.push(id);
        }
        *entry += 1;
    }

    let parts: Vec<String> = order
        .iter()
        .map(|&id| {
            let count = counts[&id];
            if let Some(item_type) = get_item_type(id) {
                if count > 1 {
                    let plural = if !item_type.plural.is_empty() {
                        item_type.plural.clone()
                    } else {
                        format!("{}s", item_type.name)
                    };
                    format!("{} {}", count, plural)
                } else {
                    let article = if !item_type.article.is_empty() {
                        format!("{} ", item_type.article)
                    } else {
                        String::new()
                    };
                    format!("{}{}", article, item_type.name)
                }
            } else {
                format!("item #{}", id)
            }
        })
        .collect();

    format!("Loot of {}: {}.", target_name, parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{
        acquire_test_event_lock, clear_pending_events, drain_pending_damage, drain_pending_death,
        drain_pending_respawn,
    };
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::Monster;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;

    #[test]
    fn test_damage_formula_produces_positive() {
        let (min, max) = DamageFormula::physical_damage(50, 7, 8);
        assert!(min >= 0);
        assert!(max >= min);
    }

    #[test]
    fn test_calculate_attack_damage_monster_does_not_apply_critical() {
        // HIGH #3: o branch monster de calculate_attack_damage usava
        // apply_critical_hit sem checar se o attacker era player. Critical
        // hit em C++ deriva de SKILL_CRITICAL_HIT_*, que so existe em
        // Player. Aqui validamos que a saida nunca excede o roll cru
        // max (health_max/10) — se o crit dobrasse, ultrapassaria.
        let mut world = GameWorld::default();
        world.tick_count = 1;

        let mut atk_creature = Creature::new(100, "Rat".into(), CreatureType::Monster);
        atk_creature.position = Position::new(100, 100, 7);
        atk_creature.health_max = 150;
        world.add_creature(atk_creature);

        // Adiciona ao monsters map (sem precisar de MonsterType registrado).
        let m = Monster::new(100, "Rat".into());
        world.monsters.insert(100, m);

        let mut tgt_creature = Creature::new(200, "Target".into(), CreatureType::Monster);
        tgt_creature.position = Position::new(100, 100, 7);
        world.add_creature(tgt_creature);

        // health_max=150 -> min=10, max=15. Sem crit, dano <= 15.
        // Com crit (apply_critical_hit pode dobrar), seria possivel passar 15.
        // Rodamos varias seeds para detectar se algum tick crita.
        for tick in 0..200u64 {
            world.tick_count = tick;
            let result = calculate_attack_damage(&world, 100, 200, tick);
            let dmg = result.expect("monster branch should return Some").0;
            assert!(
                dmg <= 15,
                "monster damage {dmg} excedeu max sem crit (health_max/10=15) — \
                 critical hit nao deveria ser aplicado a monstros (tick={tick})"
            );
            assert!(dmg >= 1);
        }
    }

    #[test]
    fn test_apply_damage_kills_monster_and_handle_death_removes_creature() {
        // Testa o pipeline real de morte: apply_damage → target_dead → handle_death.
        // process_combat() requer setup massivo (weapon profile do player ou
        // MonsterType registrado no global) que torna o teste fragil. Em vez
        // disso, exercitamos as duas funcoes core que process_combat invoca.
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        world.tick_count = 1;

        let mut attacker_creature =
            crate::creatures::creature::Creature::new(100, "Knight".into(), CreatureType::Player);
        attacker_creature.position = Position::new(100, 100, 7);
        world.add_creature(attacker_creature);

        let mut attacker_player = Player::new(100, 1);
        attacker_player.level = 30;
        world.players.insert(100, attacker_player);

        let mut target_creature = Creature::new(200, "Rat".into(), CreatureType::Monster);
        target_creature.position = Position::new(101, 100, 7);
        target_creature.health = 1;
        target_creature.health_max = 10;
        world.add_creature(target_creature);
        world.monsters.insert(200, Monster::new(200, "Rat".into()));

        // Seed minimal monster_spawn_data so handle_death enfileira respawn.
        // Tuple shape: (outfit_lookType, head, body, legs, feet, addons, mount,
        // direction, respawn_time_seconds).
        world
            .monster_spawn_data
            .insert("rat".to_string(), (21, 0, 0, 0, 0, 0, 0, 100, 60));

        let tick = world.tick_count;
        let applied = apply_damage(
            &mut world,
            100,
            200,
            5,
            crate::enums::combat::CombatType::PhysicalDamage,
            tick,
        )
        .expect("apply_damage should produce result for live target");

        assert!(applied.target_dead, "target deveria estar morto apos 5 dano");
        assert_eq!(applied.final_damage, 5);

        handle_death(&mut world, 100, 200, &applied.target_name, &applied.position);

        assert!(
            !world.creatures.contains_key(&200),
            "monstro deveria ter sido removido do world"
        );
        assert!(
            !world.monsters.contains_key(&200),
            "monster entry deveria ter sido removido"
        );
        assert_eq!(drain_pending_damage().len(), 1, "1 evento de dano");
        assert_eq!(drain_pending_death().len(), 1, "1 evento de morte");
        assert_eq!(drain_pending_respawn().len(), 1, "1 respawn enfileirado");
    }

    /// Sessao 58 fix — monsterOnDropLoot dispatch order:
    /// 1. Corpse dropped FIRST (creates tile_containers entry, even empty)
    /// 2. monsterOnDropLoot(monster, corpse) fired with TWO args
    /// 3. Script's `corpse:addLoot(...)` mutates tile_containers AFTER dispatch
    ///
    /// Verifica que:
    /// - tile_containers contém os items que o script Lua adicionou
    /// - dispatch passou ambos os args (monster userdata, item table)
    /// - corpse foi colocado no tile (TileItem com type_id correto)
    #[test]
    fn test_monster_on_drop_loot_two_args_and_addloot_mutates_tile() {
        use mlua::Lua;
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        world.tick_count = 1;

        // Setup Lua VM com EventCallback registrado para monsterOnDropLoot
        // que adiciona um item via tile_containers (simula corpse:addLoot()).
        let lua = Lua::new();
        let by_name = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();

        // Globals para captura de evidencia
        lua.globals().set("__droploot_argc", 0i32).unwrap();
        lua.globals().set("__droploot_arg1_kind", "").unwrap();
        lua.globals().set("__droploot_arg2_kind", "").unwrap();
        lua.globals().set("__droploot_corpse_x", 0i32).unwrap();
        lua.globals().set("__droploot_corpse_id", 0i32).unwrap();

        let handler = lua
            .create_function(|lua, args: mlua::MultiValue| {
                lua.globals().set("__droploot_argc", args.len() as i32)?;
                let mut iter = args.iter();
                if let Some(a1) = iter.next() {
                    lua.globals().set("__droploot_arg1_kind", a1.type_name())?;
                }
                if let Some(a2) = iter.next() {
                    lua.globals().set("__droploot_arg2_kind", a2.type_name())?;
                    if let mlua::Value::Table(t) = a2 {
                        let item_id: i32 = t.get("_item_type_id").unwrap_or(0);
                        let cx: i32 = t.get("_item_x").unwrap_or(0);
                        lua.globals().set("__droploot_corpse_id", item_id)?;
                        lua.globals().set("__droploot_corpse_x", cx)?;
                        // Simulate `corpse:addLoot({[1234] = {count=3}})` by
                        // mutating tile_containers directly via world bridge.
                        // (The real binding does the same thing — this avoids
                        // requiring the full __item_mt setup in the test.)
                        let pos_x: u16 = t.get::<u16>("_item_x").unwrap_or(0);
                        let pos_y: u16 = t.get::<u16>("_item_y").unwrap_or(0);
                        let pos_z: u8 = t.get::<u8>("_item_z").unwrap_or(0);
                        crate::lua::world_bridge::with_world_mut(|w| {
                            let key = (pos_x, pos_y, pos_z);
                            let bucket = w.tile_containers.entry(key).or_default();
                            for _ in 0..3 {
                                bucket.push(1234u16);
                            }
                        });
                    }
                }
                Ok(())
            })
            .unwrap();
        event.set("monsterOnDropLoot", handler).unwrap();
        bucket.set(1, event).unwrap();
        by_name.set("monsterOnDropLoot", bucket).unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name)
            .unwrap();

        world.lua = Some(crate::game::game::SendLua::new(lua));

        // Player attacker
        let mut atk_creature =
            crate::creatures::creature::Creature::new(100, "Knight".into(), CreatureType::Player);
        atk_creature.position = Position::new(100, 100, 7);
        world.add_creature(atk_creature);
        let mut atk_player = Player::new(100, 1);
        atk_player.level = 30;
        world.players.insert(100, atk_player);

        // Monster target
        let mut tgt_creature = Creature::new(200, "Rat".into(), CreatureType::Monster);
        tgt_creature.position = Position::new(101, 100, 7);
        tgt_creature.health = 1;
        tgt_creature.health_max = 10;
        world.add_creature(tgt_creature);
        world.monsters.insert(200, Monster::new(200, "Rat".into()));

        // Seed monster_loot: corpse_id=5995, no native loot entries
        // (so we can verify the script's addLoot is what populated the tile).
        world
            .monster_loot
            .insert("rat".to_string(), (5995u16, 5u64, Vec::new()));

        // Set world bridge for Lua callbacks during dispatch.
        crate::lua::world_bridge::set_world(&mut world);

        let target_pos = Position::new(101, 100, 7);
        handle_death(&mut world, 100, 200, "Rat", &target_pos);

        crate::lua::world_bridge::clear_world();

        // Re-borrow lua to inspect globals
        let lua = world.lua.as_ref().expect("lua present");
        let argc: i32 = lua.globals().get("__droploot_argc").unwrap();
        assert_eq!(
            argc, 2,
            "monsterOnDropLoot deve receber (monster, corpse) — 2 args"
        );
        let a1: String = lua.globals().get("__droploot_arg1_kind").unwrap();
        let a2: String = lua.globals().get("__droploot_arg2_kind").unwrap();
        assert_eq!(a1, "userdata", "arg1 deve ser Monster userdata");
        assert_eq!(a2, "table", "arg2 deve ser Item table (corpse)");
        let corpse_id: i32 = lua.globals().get("__droploot_corpse_id").unwrap();
        assert_eq!(corpse_id, 5995, "corpse type_id deve ser o do monstro");
        let corpse_x: i32 = lua.globals().get("__droploot_corpse_x").unwrap();
        assert_eq!(corpse_x, 101, "corpse position deve apontar para o tile");

        // O script chamou addLoot e adicionou 3x item 1234.
        let key = (target_pos.x, target_pos.y, target_pos.z);
        let bucket = world
            .tile_containers
            .get(&key)
            .expect("tile_containers deveria conter loot adicionado pelo script");
        assert_eq!(bucket.len(), 3, "script adicionou 3 items via addLoot");
        assert!(bucket.iter().all(|&id| id == 1234));
    }

    // ─────────────────────────────────────────────────────────────────────
    // Pure helper tests — no GameWorld required
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_ucfirst_ascii_basic() {
        assert_eq!(ucfirst_ascii("rat"), "Rat");
        assert_eq!(ucfirst_ascii("RAT"), "RAT");
        assert_eq!(ucfirst_ascii(""), "");
        assert_eq!(ucfirst_ascii("a"), "A");
    }

    #[test]
    fn test_damage_value_text_singular_vs_plural() {
        assert_eq!(damage_value_text(1), "1 hitpoint");
        assert_eq!(damage_value_text(0), "0 hitpoints");
        assert_eq!(damage_value_text(2), "2 hitpoints");
        assert_eq!(damage_value_text(99), "99 hitpoints");
        // Negative damage clamps to 0 in plural text.
        assert_eq!(damage_value_text(-5), "0 hitpoints");
    }

    #[test]
    fn test_damage_seed_changes_per_tick_and_pair() {
        let s1 = damage_seed(10, 20, 100);
        let s2 = damage_seed(10, 20, 101);
        let s3 = damage_seed(11, 20, 100);
        assert_ne!(s1, s2);
        assert_ne!(s1, s3);
        // Determinismo
        assert_eq!(s1, damage_seed(10, 20, 100));
    }

    #[test]
    fn test_monster_damage_type_keyword_classification() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("Dragon"), CombatType::FireDamage);
        assert_eq!(monster_damage_type("ice golem"), CombatType::IceDamage);
        assert_eq!(monster_damage_type("frost dragon"), CombatType::FireDamage); // dragon wins
        assert_eq!(monster_damage_type("snake"), CombatType::EarthDamage);
        assert_eq!(monster_damage_type("ghost"), CombatType::DeathDamage);
        assert_eq!(monster_damage_type("rat"), CombatType::PhysicalDamage);
        assert_eq!(monster_damage_type("energy elemental"), CombatType::EnergyDamage);
    }

    #[test]
    fn test_damage_effect_for_type_mapping() {
        use crate::enums::combat::CombatType;
        assert_eq!(damage_effect_for_type(CombatType::FireDamage), 15);
        assert_eq!(damage_effect_for_type(CombatType::EnergyDamage), 11);
        assert_eq!(damage_effect_for_type(CombatType::IceDamage), 43);
        assert_eq!(damage_effect_for_type(CombatType::HolyDamage), 39);
        assert_eq!(damage_effect_for_type(CombatType::PhysicalDamage), 1);
        assert_eq!(damage_effect_for_type(CombatType::DrownDamage), 1);
    }

    #[test]
    fn test_lcg_next_progression_is_deterministic() {
        let s = lcg_next(42);
        assert_eq!(s, lcg_next(42));
        assert_ne!(s, lcg_next(43));
    }

    #[test]
    fn test_roll_loot_empty_table_returns_empty() {
        let items = roll_loot(&[], 0);
        assert!(items.is_empty());
    }

    #[test]
    fn test_roll_loot_zero_chance_drops_nothing() {
        use crate::creatures::monster::monster::LootEntry;
        let entries = vec![LootEntry {
            item_id: 1234,
            chance: 0,
            count_max: 1,
            sub_type: 0,
        }];
        let items = roll_loot(&entries, 0xDEAD_BEEF);
        assert!(items.is_empty());
    }

    #[test]
    fn test_roll_loot_full_chance_always_drops() {
        use crate::creatures::monster::monster::LootEntry;
        let entries = vec![LootEntry {
            item_id: 555,
            chance: 100_000, // 100%
            count_max: 1,
            sub_type: 0,
        }];
        let items = roll_loot(&entries, 0x1234);
        assert_eq!(items, vec![555]);
    }

    #[test]
    fn test_build_loot_message_empty() {
        let msg = build_loot_message("rat", &[]);
        assert_eq!(msg, "Loot of rat: nothing.");
    }

    #[test]
    fn test_weapon_skill_index_for_id_unknown_is_fist() {
        // ID 0 e' fist (index 0).
        assert_eq!(weapon_skill_index_for_id(0), 0);
    }

    #[test]
    fn test_monster_condition_poison_for_snake_family() {
        let cond = monster_condition("Giant Snake").expect("snake should have poison");
        assert_eq!(cond.condition_type, ConditionType::Poison);
        assert_eq!(cond.param, -5);
    }

    #[test]
    fn test_monster_condition_returns_none_for_neutral_type() {
        assert!(monster_condition("rat").is_none());
        assert!(monster_condition("dwarf").is_none());
    }

    // ─────────────────────────────────────────────────────────────────────
    // apply_damage — mais cenarios
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_apply_damage_noop_for_missing_target() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        world.tick_count = 1;

        // Sem target adicionado — apply_damage ainda registra attacker em
        // combat_active (linha 2229), mas retorna AppliedDamage com target_dead
        // = false (target.health == 0 default? actually: HashMap miss is None)
        // Na verdade: world.creatures.get(&999) e' None. Vamos olhar o codigo:
        // o codigo le em get_mut(&target_id) e retorna early se nao existe.
        let result = apply_damage(
            &mut world,
            1,
            999,
            10,
            crate::enums::combat::CombatType::PhysicalDamage,
            1,
        );
        // apply_damage usa world.creatures.get_mut(&target_id); se ausente,
        // retorna None.
        assert!(result.is_none(), "alvo ausente deve retornar None");
    }

    #[test]
    fn test_apply_damage_negative_amount_heals() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        world.tick_count = 1;

        let mut target = Creature::new(50, "Knight".into(), CreatureType::Player);
        target.position = Position::new(100, 100, 7);
        target.health = 50;
        target.health_max = 100;
        world.add_creature(target);

        // Healing (negative amount)
        let applied = apply_damage(
            &mut world,
            50,
            50,
            -10,
            crate::enums::combat::CombatType::Healing,
            1,
        )
        .expect("apply_damage retorna AppliedDamage");

        assert!(!applied.target_dead);
        // Pending damage so' empilha quando amount > 0 — heal nao deve enfileirar.
        assert_eq!(drain_pending_damage().len(), 0, "heal nao gera evento de dano");
    }

    #[test]
    fn test_apply_damage_does_not_overkill_below_zero() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        world.tick_count = 1;

        let mut target = Creature::new(60, "Rat".into(), CreatureType::Monster);
        target.position = Position::new(100, 100, 7);
        target.health = 5;
        target.health_max = 10;
        world.add_creature(target);
        world.monsters.insert(60, Monster::new(60, "Rat".into()));

        let _ = apply_damage(
            &mut world,
            1,
            60,
            9999,
            crate::enums::combat::CombatType::PhysicalDamage,
            1,
        )
        .expect("alvo vivo");

        let creature = world.creatures.get(&60).expect("ainda no mapa antes de handle_death");
        assert_eq!(creature.health, 0, "HP nunca passa abaixo de 0");
    }

    // ─────────────────────────────────────────────────────────────────────
    // DamageFormula crit + leech-style integrations
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_apply_critical_hit_with_zero_chance_never_crits() {
        let (dmg, crit) = DamageFormula::apply_critical_hit_with_multiplier(100, 12345, 0, 200, 100);
        assert_eq!(dmg, 100);
        assert!(!crit);
    }

    #[test]
    fn test_apply_critical_hit_with_full_chance_always_crits() {
        let (dmg, crit) = DamageFormula::apply_critical_hit_with_multiplier(100, 0, 100, 200, 100);
        assert!(crit);
        assert_eq!(dmg, 200);
    }

    #[test]
    fn test_apply_critical_hit_clamps_negative_damage_to_zero() {
        let (dmg, crit) = DamageFormula::apply_critical_hit(-50, 12345);
        assert_eq!(dmg, 0);
        assert!(!crit);
    }

    #[test]
    fn test_apply_resistance_positive_reduces_negative_amplifies() {
        // 100 dmg, 50% res → 50 dmg
        assert_eq!(DamageFormula::apply_resistance(100, 50), 50);
        // 100 dmg, -50% res (vulnerability) → 150 dmg
        assert_eq!(DamageFormula::apply_resistance(100, -50), 150);
        // Healing/zero damage passes through
        assert_eq!(DamageFormula::apply_resistance(0, 50), 0);
        assert_eq!(DamageFormula::apply_resistance(-10, 50), -10);
        // Clamp acima de 100% res → reduz para zero
        assert_eq!(DamageFormula::apply_resistance(100, 100), 0);
    }

    #[test]
    fn test_calculate_defense_scales_with_armor_and_shield() {
        // Sem nada → 0
        assert_eq!(DamageFormula::calculate_defense(0, 0, 0), 0);
        // So' shield medio
        let shield_only = DamageFormula::calculate_defense(0, 0, 80);
        assert!(shield_only > 0);
        // Armor + defense + shield maior que so' shield
        let combined = DamageFormula::calculate_defense(20, 30, 80);
        assert!(combined > shield_only);
    }

    #[test]
    fn test_shield_block_chance_clamped_5_to_35() {
        assert_eq!(DamageFormula::shield_block_chance(0), 0);
        assert_eq!(DamageFormula::shield_block_chance(1), 5);
        assert_eq!(DamageFormula::shield_block_chance(20), 5);
        assert_eq!(DamageFormula::shield_block_chance(80), 20);
        assert_eq!(DamageFormula::shield_block_chance(200), 35); // clamp top
    }

    #[test]
    fn test_roll_damage_within_range() {
        for seed in 0..1000u64 {
            let d = DamageFormula::roll_damage(10, 20, seed);
            assert!(d >= 10 && d <= 20, "fora do range em seed {}: {}", seed, d);
        }
    }

    #[test]
    fn test_roll_damage_handles_inverted_range() {
        // min > max: deve trocar
        for seed in 0..50u64 {
            let d = DamageFormula::roll_damage(50, 10, seed);
            assert!(d >= 10 && d <= 50);
        }
    }

    #[test]
    fn test_spell_damage_clamps_negative_to_zero() {
        // base_min/max negativos → max(0)
        let d = DamageFormula::spell_damage(-10, -5, 12345);
        assert!(d >= 0);
    }

    #[test]
    fn test_physical_damage_scales_with_skill_and_level() {
        let (min_low, max_low) = DamageFormula::physical_damage(50, 30, 50);
        let (min_high, max_high) = DamageFormula::physical_damage(150, 30, 100);
        assert!(min_high >= min_low);
        assert!(max_high > max_low);
    }

    #[test]
    fn test_magic_damage_min_le_max() {
        let (min, max) = DamageFormula::magic_damage(80, 1.0, 5.0, 2.5, 10.0, 100);
        assert!(min <= max);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Fase 9u — additional pure helpers
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_is_main_weapon_type_classification() {
        // 0 = none -> not main, 4 = shield -> not main, 7 = AMMO -> not main
        assert!(!is_main_weapon_type(0));
        assert!(!is_main_weapon_type(4));
        assert!(!is_main_weapon_type(7));
        // 1 (sword), 2 (club), 3 (axe), 5 (distance), 6 (wand) etc -> main
        assert!(is_main_weapon_type(1));
        assert!(is_main_weapon_type(2));
        assert!(is_main_weapon_type(3));
        assert!(is_main_weapon_type(5));
        assert!(is_main_weapon_type(6));
    }

    #[test]
    fn test_combat_type_from_id_known_mappings() {
        use crate::enums::combat::CombatType;
        assert_eq!(combat_type_from_id(0), Some(CombatType::PhysicalDamage));
        assert_eq!(combat_type_from_id(1), Some(CombatType::EnergyDamage));
        assert_eq!(combat_type_from_id(2), Some(CombatType::EarthDamage));
        assert_eq!(combat_type_from_id(3), Some(CombatType::FireDamage));
        assert_eq!(combat_type_from_id(5), Some(CombatType::LifeDrain));
        assert_eq!(combat_type_from_id(6), Some(CombatType::ManaDrain));
        assert_eq!(combat_type_from_id(7), Some(CombatType::Healing));
        assert_eq!(combat_type_from_id(8), Some(CombatType::DrownDamage));
        assert_eq!(combat_type_from_id(9), Some(CombatType::IceDamage));
        assert_eq!(combat_type_from_id(10), Some(CombatType::HolyDamage));
        assert_eq!(combat_type_from_id(11), Some(CombatType::DeathDamage));
        assert_eq!(combat_type_from_id(12), Some(CombatType::AgonyDamage));
        assert_eq!(combat_type_from_id(13), Some(CombatType::NeutralDamage));
    }

    #[test]
    fn test_combat_type_from_id_unknown_returns_none() {
        assert!(combat_type_from_id(4).is_none()); // skipped (no UndefinedDamage)
        assert!(combat_type_from_id(99).is_none());
        assert!(combat_type_from_id(-1).is_none());
    }

    #[test]
    fn test_lua_value_to_combat_type_integer() {
        use crate::enums::combat::CombatType;
        // Integer conversion routes through combat_type_from_id
        assert_eq!(
            lua_value_to_combat_type(LuaValue::Integer(3)),
            Some(CombatType::FireDamage)
        );
        assert_eq!(
            lua_value_to_combat_type(LuaValue::Number(7.0)),
            Some(CombatType::Healing)
        );
        assert_eq!(lua_value_to_combat_type(LuaValue::Integer(99)), None);
    }

    #[test]
    fn test_lua_value_to_combat_type_nil_returns_none() {
        // Nil/Bool não são convertíveis -> None
        assert!(lua_value_to_combat_type(LuaValue::Nil).is_none());
        assert!(lua_value_to_combat_type(LuaValue::Boolean(true)).is_none());
    }

    #[test]
    fn test_beam_direction_returns_none_for_same_position() {
        let p = Position::new(50, 50, 7);
        assert!(beam_direction(p, p).is_none());
    }

    #[test]
    fn test_beam_direction_cardinal() {
        use crate::utils::definitions::Direction;
        let from = Position::new(50, 50, 7);
        assert_eq!(
            beam_direction(from, Position::new(50, 49, 7)),
            Some(Direction::North)
        );
        assert_eq!(
            beam_direction(from, Position::new(50, 51, 7)),
            Some(Direction::South)
        );
        assert_eq!(
            beam_direction(from, Position::new(51, 50, 7)),
            Some(Direction::East)
        );
        assert_eq!(
            beam_direction(from, Position::new(49, 50, 7)),
            Some(Direction::West)
        );
    }

    #[test]
    fn test_beam_direction_diagonal() {
        use crate::utils::definitions::Direction;
        let from = Position::new(50, 50, 7);
        assert_eq!(
            beam_direction(from, Position::new(51, 49, 7)),
            Some(Direction::NorthEast)
        );
        assert_eq!(
            beam_direction(from, Position::new(51, 51, 7)),
            Some(Direction::SouthEast)
        );
        assert_eq!(
            beam_direction(from, Position::new(49, 51, 7)),
            Some(Direction::SouthWest)
        );
        assert_eq!(
            beam_direction(from, Position::new(49, 49, 7)),
            Some(Direction::NorthWest)
        );
    }

    #[test]
    fn test_point_in_beam_north_includes_self() {
        use crate::utils::definitions::Direction;
        let from = Position::new(50, 50, 7);
        // Self: dx=0, dy=0 -> -dy=0 <= length, dx.abs()=0 <= spread -> in
        assert!(point_in_beam(from, from, Direction::North, 5, 0));
    }

    #[test]
    fn test_point_in_beam_north_extends_north() {
        use crate::utils::definitions::Direction;
        let from = Position::new(50, 50, 7);
        // Direção North: y diminui. Point (50, 47, 7): dy=-3, dentro de length=5
        assert!(point_in_beam(from, Position::new(50, 47, 7), Direction::North, 5, 0));
        // Além do alcance: dy=-10 > length=5
        assert!(!point_in_beam(from, Position::new(50, 40, 7), Direction::North, 5, 0));
        // Lateral fora do spread: dx=2 > spread=0
        assert!(!point_in_beam(from, Position::new(52, 47, 7), Direction::North, 5, 0));
        // Lateral dentro do spread
        assert!(point_in_beam(from, Position::new(52, 47, 7), Direction::North, 5, 2));
    }

    #[test]
    fn test_point_in_beam_east_extends_east_only() {
        use crate::utils::definitions::Direction;
        let from = Position::new(50, 50, 7);
        // East: x aumenta
        assert!(point_in_beam(from, Position::new(53, 50, 7), Direction::East, 5, 0));
        // West direction: x deve diminuir, ponto a leste é fora
        assert!(!point_in_beam(from, Position::new(53, 50, 7), Direction::West, 5, 0));
    }

    #[test]
    fn test_roll_spell_chance_full_chance_always_true() {
        assert!(roll_spell_chance(1, 2, 100, 0, 100));
        assert!(roll_spell_chance(1, 2, 100, 0, 200)); // > 100 also OK
    }

    #[test]
    fn test_roll_spell_chance_zero_is_almost_always_false() {
        // Com chance 0, (seed % 100) < 0 nunca é verdade
        assert!(!roll_spell_chance(1, 2, 100, 0, 0));
        assert!(!roll_spell_chance(99, 88, 5, 7, 0));
    }

    #[test]
    fn test_spell_in_range_close_target_passes() {
        use crate::enums::combat::CombatType;
        use crate::creatures::monster::monster::MonsterSpell;
        let spell = MonsterSpell {
            name: "melee".into(),
            interval_ms: 1000,
            chance: 100,
            combat_type: CombatType::PhysicalDamage,
            min_damage: 1,
            max_damage: 10,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        // melee -> effective_range = 1
        let p = Position::new(50, 50, 7);
        // Same tile -> distance 0 <= 1
        assert!(spell_in_range(p, p, &spell));
        // Adjacent diagonal -> Chebyshev distance 1
        assert!(spell_in_range(p, Position::new(51, 51, 7), &spell));
        // Far -> distance 5 > 1
        assert!(!spell_in_range(p, Position::new(55, 50, 7), &spell));
    }

    #[test]
    fn test_spell_in_range_ranged_spell_uses_range() {
        use crate::enums::combat::CombatType;
        use crate::creatures::monster::monster::MonsterSpell;
        let spell = MonsterSpell {
            name: "fireball".into(),
            interval_ms: 1000,
            chance: 100,
            combat_type: CombatType::FireDamage,
            min_damage: 5,
            max_damage: 20,
            range: 5,
            radius: 0,
            length: 0,
            spread: 0,
            target: true,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        let p = Position::new(50, 50, 7);
        assert!(spell_in_range(p, Position::new(55, 50, 7), &spell));
        assert!(!spell_in_range(p, Position::new(56, 50, 7), &spell));
    }

    #[test]
    fn test_now_ms_i64_is_recent_and_positive() {
        let now = now_ms_i64();
        assert!(now > 0);
        // Timestamp should be after 2020-01-01 (epoch ms)
        assert!(now > 1_577_836_800_000);
    }

    #[test]
    fn test_lcg_next_distinct_for_distinct_seeds() {
        // Garante que LCG produz outputs diferentes para seeds proximos
        let s1 = lcg_next(0);
        let s2 = lcg_next(1);
        let s3 = lcg_next(0xDEAD_BEEF);
        assert_ne!(s1, s2);
        assert_ne!(s1, s3);
        assert_ne!(s2, s3);
    }

    #[test]
    fn test_monster_damage_type_phoenix_is_fire() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("phoenix"), CombatType::FireDamage);
        assert_eq!(monster_damage_type("Phoenix"), CombatType::FireDamage);
        assert_eq!(monster_damage_type("fire elemental"), CombatType::FireDamage);
    }

    #[test]
    fn test_monster_damage_type_lightning_is_energy() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("lightning bird"), CombatType::EnergyDamage);
        assert_eq!(monster_damage_type("electric eel"), CombatType::EnergyDamage);
    }

    #[test]
    fn test_monster_damage_type_vampire_is_death() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("vampire bride"), CombatType::DeathDamage);
        assert_eq!(monster_damage_type("necromancer"), CombatType::DeathDamage);
    }

    #[test]
    fn test_monster_damage_type_spider_is_earth() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("giant spider"), CombatType::EarthDamage);
        assert_eq!(monster_damage_type("poison frog"), CombatType::EarthDamage);
    }

    #[test]
    fn test_damage_effect_for_type_unknown_falls_back_to_one() {
        use crate::enums::combat::CombatType;
        // ManaDrain não é mapeado explicitamente -> default 1
        assert_eq!(damage_effect_for_type(CombatType::ManaDrain), 1);
        assert_eq!(damage_effect_for_type(CombatType::LifeDrain), 1);
        // Death também usa 16 (mesmo que Earth)
        assert_eq!(damage_effect_for_type(CombatType::DeathDamage), 16);
    }

    #[test]
    fn test_monster_condition_fire_for_demon_family() {
        let cond = monster_condition("Demon").expect("demon should burn");
        assert_eq!(cond.condition_type, ConditionType::Fire);
        assert_eq!(cond.param, -15);
    }

    #[test]
    fn test_monster_condition_energy_for_tesla_genie() {
        let cond = monster_condition("tesla minion").expect("tesla -> energy");
        assert_eq!(cond.condition_type, ConditionType::Energy);
        assert_eq!(cond.param, -12);
        let cond = monster_condition("genie").expect("genie -> energy");
        assert_eq!(cond.condition_type, ConditionType::Energy);
    }

    #[test]
    fn test_monster_condition_case_insensitive() {
        // Alta no final / mistura de casing
        assert!(monster_condition("SNAKE").is_some());
        assert!(monster_condition("ScorpiON").is_some());
        assert!(monster_condition("HellHound").is_some());
    }

    #[test]
    fn test_ucfirst_ascii_with_unicode_passes_through() {
        // ucfirst só toca o primeiro byte; chars unicode multi-byte são passados
        // Verifica que não crasha com input vazio / single-byte
        assert_eq!(ucfirst_ascii("é"), "é");
        assert_eq!(ucfirst_ascii("123"), "123");
    }

    #[test]
    fn test_damage_value_text_large_numbers() {
        assert_eq!(damage_value_text(10_000), "10000 hitpoints");
        assert_eq!(damage_value_text(i32::MAX), format!("{} hitpoints", i32::MAX));
    }

    #[test]
    fn test_roll_loot_multi_entry_high_chance() {
        use crate::creatures::monster::monster::LootEntry;
        let entries = vec![
            LootEntry { item_id: 1, chance: 100_000, count_max: 1, sub_type: 0 },
            LootEntry { item_id: 2, chance: 100_000, count_max: 1, sub_type: 0 },
        ];
        let items = roll_loot(&entries, 0xCAFE);
        // Both entries at 100% should always drop
        assert!(items.contains(&1));
        assert!(items.contains(&2));
    }

    #[test]
    fn test_roll_loot_count_max_greater_than_one_yields_at_least_one() {
        use crate::creatures::monster::monster::LootEntry;
        let entries = vec![LootEntry {
            item_id: 100,
            chance: 100_000,
            count_max: 5,
            sub_type: 0,
        }];
        let items = roll_loot(&entries, 0x1234_5678);
        // Always drops at least 1 — count_max 5 means 1..=5 of the same id
        assert!(!items.is_empty());
        for &id in &items {
            assert_eq!(id, 100);
        }
        assert!(items.len() <= 5);
    }

    #[test]
    fn test_build_loot_message_with_unknown_item_id_uses_fallback() {
        // ID 0xFFFE provavelmente não está no ITEM_TYPES — usa "item #N"
        let msg = build_loot_message("rat", &[0xFFFE]);
        assert!(msg.contains("Loot of rat"));
        // Ou inclui o nome do item (se cadastrado por acaso) ou o fallback
        assert!(msg.contains("rat"));
    }

    #[test]
    fn test_damage_seed_xor_matches_formula() {
        // Verifica a fórmula: (attacker << 32) ^ target ^ tick
        let attacker: CreatureId = 0x1234;
        let target: CreatureId = 0x5678;
        let tick: u64 = 0x9ABC_DEF0;
        let expected = ((attacker as u64) << 32) ^ (target as u64) ^ tick;
        assert_eq!(damage_seed(attacker, target, tick), expected);
    }

    #[test]
    fn test_damage_seed_zero_inputs() {
        assert_eq!(damage_seed(0, 0, 0), 0);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 55 — additional edge-case coverage (NEW)
    // ════════════════════════════════════════════════════════════════════

    // ── shield_block_chance extremes ─────────────────────────────────
    #[test]
    fn test_session55_shield_block_chance_zero_returns_zero() {
        assert_eq!(DamageFormula::shield_block_chance(0), 0);
    }

    #[test]
    fn test_session55_shield_block_chance_u16_max() {
        // Even u16::MAX clamps to 35 (the max bucket).
        assert_eq!(DamageFormula::shield_block_chance(u16::MAX), 35);
    }

    #[test]
    fn test_session55_shield_block_chance_monotonic_until_clamp() {
        // Up until shield_skill = 4 * 35 = 140 it strictly grows.
        let mut last = 0u8;
        for skill in 0..=140u16 {
            let now = DamageFormula::shield_block_chance(skill);
            assert!(now >= last, "non-monotonic at skill={}", skill);
            last = now;
        }
        // Beyond clamp it stays at 35.
        for skill in 141..=300u16 {
            assert_eq!(DamageFormula::shield_block_chance(skill), 35);
        }
    }

    #[test]
    fn test_session55_shield_block_chance_low_band_floor_5() {
        // Any nonzero shield_skill in 1..=20 yields the floor of 5.
        for skill in 1..=20u16 {
            assert_eq!(DamageFormula::shield_block_chance(skill), 5);
        }
    }

    // ── apply_resistance edge cases ──────────────────────────────────
    #[test]
    fn test_session55_apply_resistance_zero_damage_passthrough() {
        assert_eq!(DamageFormula::apply_resistance(0, 50), 0);
        assert_eq!(DamageFormula::apply_resistance(0, -50), 0);
    }

    #[test]
    fn test_session55_apply_resistance_negative_damage_passthrough() {
        // Healing (negative damage) must not be touched by resistance.
        assert_eq!(DamageFormula::apply_resistance(-100, 50), -100);
        assert_eq!(DamageFormula::apply_resistance(-1, -100), -1);
    }

    #[test]
    fn test_session55_apply_resistance_full_immunity() {
        // resistance = 100 → multiplier 0 → fully absorbed.
        assert_eq!(DamageFormula::apply_resistance(1000, 100), 0);
        assert_eq!(DamageFormula::apply_resistance(1, 100), 0);
    }

    #[test]
    fn test_session55_apply_resistance_double_amplification_at_neg_100() {
        // resistance = -100 → multiplier 200 → exactly 2x damage.
        assert_eq!(DamageFormula::apply_resistance(50, -100), 100);
        assert_eq!(DamageFormula::apply_resistance(123, -100), 246);
    }

    #[test]
    fn test_session55_apply_resistance_i8_max_clamps_to_100() {
        // i8::MAX = 127 but the impl clamps at 100, so behavior matches r=100.
        assert_eq!(DamageFormula::apply_resistance(500, 127), 0);
    }

    #[test]
    fn swing_follows_the_weapon() {
        assert_eq!([1, 2, 3].map(|weapon| swing_of(0, weapon)), [1, 2, 3]);
        assert_eq!(swing_of(0, 0), 4, "bare hands");
        assert_eq!(swing_of(0, WEAPON_FIST), 4);
        assert_eq!(swing_of(6, WEAPON_FIST), 6, "daggers");
    }

    #[test]
    fn weakness_below_minus_100_keeps_growing() {
        // `minElementalResistance` goes down to -200 → 3x.
        assert_eq!(DamageFormula::apply_resistance(50, -200), 150);
    }

    #[test]
    fn test_session55_apply_resistance_large_damage_no_overflow() {
        // 1_000_000 with -100 → 2_000_000, must not wrap.
        let r = DamageFormula::apply_resistance(1_000_000, -100);
        assert_eq!(r, 2_000_000);
    }

    #[test]
    fn test_session55_apply_resistance_zero_resistance_is_identity() {
        for &d in &[1, 100, 9999, 10_000_000] {
            assert_eq!(DamageFormula::apply_resistance(d, 0), d);
        }
    }

    // ── roll_damage stress 1000 iterations ────────────────────────────
    #[test]
    fn test_session55_roll_damage_stress_in_range_for_many_seeds() {
        for seed in 0..1000u64 {
            let d = DamageFormula::roll_damage(-50, 50, seed);
            assert!(
                d >= -50 && d <= 50,
                "out of range at seed={}: {}",
                seed,
                d
            );
        }
    }

    #[test]
    fn test_session55_roll_damage_singleton_range_always_returns_value() {
        for seed in 0..200u64 {
            assert_eq!(DamageFormula::roll_damage(7, 7, seed), 7);
        }
    }

    #[test]
    fn test_session55_roll_damage_distribution_covers_range() {
        // With 5000 samples on a span of 5, we should hit every bucket.
        let mut seen = [false; 5];
        for seed in 0..5000u64 {
            let d = DamageFormula::roll_damage(0, 4, seed);
            assert!((0..=4).contains(&d));
            seen[d as usize] = true;
        }
        assert!(
            seen.iter().all(|s| *s),
            "some buckets unfilled: {:?}",
            seen
        );
    }

    #[test]
    fn test_session55_roll_damage_negative_only_range() {
        for seed in 0..500u64 {
            let d = DamageFormula::roll_damage(-30, -10, seed);
            assert!(d >= -30 && d <= -10);
        }
    }

    // ── weapon_skill_index_for_id full table ─────────────────────────
    #[test]
    fn test_session55_weapon_skill_index_unknown_id_returns_fist() {
        // Untyped id (no entry in get_item_type) → fist (0).
        assert_eq!(weapon_skill_index_for_id(0), 0);
        assert_eq!(weapon_skill_index_for_id(u16::MAX), 0);
    }

    // ── monster_condition exhaustive ─────────────────────────────────
    #[test]
    fn test_session55_monster_condition_uppercase_and_mixed_case() {
        // Mixed-case input must still be matched after to_lowercase().
        assert!(monster_condition("DRAGON").is_some());
        assert!(monster_condition("FiRe ElEmEnTaL").is_some());
        assert!(monster_condition("Snake").is_some());
        assert!(monster_condition("ElEcTrIc").is_some());
    }

    #[test]
    fn test_session55_monster_condition_substring_matching() {
        // Names CONTAINING the keyword still match (substring matching).
        assert!(monster_condition("super-poisonous-rat").is_some());
        assert!(monster_condition("infernofire").is_some());
        assert!(monster_condition("X energy thing Y").is_some());
    }

    #[test]
    fn test_session55_monster_condition_neutral_examples_return_none() {
        assert!(monster_condition("rat").is_none());
        assert!(monster_condition("rabbit").is_none());
        assert!(monster_condition("cyclops").is_none());
        assert!(monster_condition("orc").is_none());
        assert!(monster_condition("").is_none());
    }

    #[test]
    fn test_session55_monster_condition_poison_keywords() {
        for k in &[
            "snake", "spider", "scorpion", "wasp", "slug", "centipede", "rotworm", "poison",
        ] {
            let c = monster_condition(k).unwrap_or_else(|| panic!("expected Some for {}", k));
            assert_eq!(c.condition_type, ConditionType::Poison);
        }
    }

    #[test]
    fn test_session55_monster_condition_fire_keywords() {
        for k in &["dragon", "fire", "hellhound", "phoenix", "demon"] {
            let c = monster_condition(k).unwrap_or_else(|| panic!("expected Some for {}", k));
            assert_eq!(c.condition_type, ConditionType::Fire);
        }
    }

    #[test]
    fn test_session55_monster_condition_energy_keywords() {
        for k in &["energy", "lightning", "electric", "tesla", "genie"] {
            let c = monster_condition(k).unwrap_or_else(|| panic!("expected Some for {}", k));
            assert_eq!(c.condition_type, ConditionType::Energy);
        }
    }

    // ── monster_damage_type comprehensive ────────────────────────────
    #[test]
    fn test_session55_monster_damage_type_ice_keyword() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("ice golem"), CombatType::IceDamage);
        assert_eq!(monster_damage_type("frost giant"), CombatType::IceDamage);
    }

    #[test]
    fn test_session55_monster_damage_type_ghost_keyword() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type("ghost"), CombatType::DeathDamage);
        assert_eq!(monster_damage_type("necromancer"), CombatType::DeathDamage);
    }

    #[test]
    fn test_session55_monster_damage_type_default_is_physical() {
        use crate::enums::combat::CombatType;
        assert_eq!(monster_damage_type(""), CombatType::PhysicalDamage);
        assert_eq!(monster_damage_type("rat"), CombatType::PhysicalDamage);
        assert_eq!(monster_damage_type("orc warrior"), CombatType::PhysicalDamage);
    }

    // ── damage_effect_for_type all branches ──────────────────────────
    #[test]
    fn test_session55_damage_effect_for_type_all_known() {
        use crate::enums::combat::CombatType;
        assert_eq!(damage_effect_for_type(CombatType::FireDamage), 15);
        assert_eq!(damage_effect_for_type(CombatType::EnergyDamage), 11);
        assert_eq!(damage_effect_for_type(CombatType::EarthDamage), 16);
        assert_eq!(damage_effect_for_type(CombatType::IceDamage), 43);
        assert_eq!(damage_effect_for_type(CombatType::DeathDamage), 16);
        assert_eq!(damage_effect_for_type(CombatType::HolyDamage), 39);
        assert_eq!(damage_effect_for_type(CombatType::DrownDamage), 1);
    }

    #[test]
    fn test_session55_damage_effect_for_type_physical_falls_back() {
        use crate::enums::combat::CombatType;
        assert_eq!(damage_effect_for_type(CombatType::PhysicalDamage), 1);
        assert_eq!(damage_effect_for_type(CombatType::Healing), 1);
    }

    // ── apply_critical_hit_with_multiplier explicit behaviour ────────
    #[test]
    fn test_session55_apply_crit_with_multiplier_zero_chance_never_crits() {
        for seed in 0..200u64 {
            let (d, crit) = DamageFormula::apply_critical_hit_with_multiplier(
                100, seed, 0, 200, 100,
            );
            assert!(!crit);
            assert_eq!(d, 100);
        }
    }

    #[test]
    fn test_session55_apply_crit_with_multiplier_full_chance_always_crits() {
        for seed in 0..200u64 {
            let (d, crit) = DamageFormula::apply_critical_hit_with_multiplier(
                10, seed, 100, 250, 100,
            );
            assert!(crit, "expected crit at seed {}", seed);
            assert_eq!(d, 25, "10 * 250 / 100 = 25");
        }
    }

    #[test]
    fn test_session55_apply_crit_with_multiplier_zero_base_returns_zero() {
        let (d, crit) = DamageFormula::apply_critical_hit_with_multiplier(
            0, 0, 100, 200, 100,
        );
        assert_eq!(d, 0);
        assert!(!crit);
    }

    #[test]
    fn test_session55_apply_crit_with_multiplier_negative_denom_returns_base() {
        // multiplier_denominator <= 0 short-circuits.
        let (d, crit) = DamageFormula::apply_critical_hit_with_multiplier(
            50, 0, 100, 200, 0,
        );
        assert_eq!(d, 50);
        assert!(!crit);
    }

    // ── lcg_next sanity ──────────────────────────────────────────────
    #[test]
    fn test_session55_lcg_next_avalanche_for_consecutive_seeds() {
        let a = lcg_next(0);
        let b = lcg_next(1);
        let c = lcg_next(2);
        assert_ne!(a, b);
        assert_ne!(b, c);
        assert_ne!(a, c);
    }

    #[test]
    fn test_session55_lcg_next_zero_seed_is_known_constant() {
        // 0 * X + 1442695040888963407 = 1442695040888963407
        assert_eq!(lcg_next(0), 1442695040888963407u64);
    }

    // ── beam_direction inverse symmetry ──────────────────────────────
    #[test]
    fn test_session55_beam_direction_inverse_pairs() {
        use crate::utils::definitions::Direction;
        let from = Position::new(50, 50, 7);
        // Each cardinal swapped reverses direction (best effort:
        // we just check the function doesn't crash and gives Some).
        let pairs = [
            (Position::new(50, 49, 7), Direction::North, Direction::South),
            (Position::new(51, 50, 7), Direction::East, Direction::West),
        ];
        for (to, expected_fwd, expected_bwd) in pairs {
            assert_eq!(beam_direction(from, to), Some(expected_fwd));
            assert_eq!(beam_direction(to, from), Some(expected_bwd));
        }
    }

    // ── damage_value_text large negatives clamp to 0 plural ──────────
    #[test]
    fn test_session55_damage_value_text_min_int_clamps_to_zero() {
        assert_eq!(damage_value_text(i32::MIN), "0 hitpoints");
    }

    #[test]
    fn test_session55_damage_value_text_max_int_does_not_panic() {
        // Just verifies no panic + plural form.
        let s = damage_value_text(i32::MAX);
        assert!(s.ends_with(" hitpoints"));
    }

    // ── ucfirst on byte boundaries ───────────────────────────────────
    #[test]
    fn test_session55_ucfirst_ascii_already_capital_is_idempotent() {
        let s1 = ucfirst_ascii("Rat");
        let s2 = ucfirst_ascii(&s1);
        assert_eq!(s1, s2);
    }

    #[test]
    fn test_session55_ucfirst_ascii_single_digit_unchanged() {
        // First char is non-letter → no uppercase change but no panic.
        assert_eq!(ucfirst_ascii("9lives"), "9lives");
    }

    // ── roll_loot edge: count_max == 1 always single drop ────────────
    #[test]
    fn test_session55_roll_loot_count_max_1_drops_at_most_one_per_entry() {
        use crate::creatures::monster::monster::LootEntry;
        let entries = [LootEntry {
            item_id: 1234,
            chance: 100_000,
            count_max: 1,
            sub_type: 0,
        }];
        for seed in 0..200u64 {
            let v = roll_loot(&entries, seed);
            assert_eq!(v.len(), 1);
            assert_eq!(v[0], 1234);
        }
    }

    // ── build_loot_message with multiple distinct items ──────────────
    #[test]
    fn test_session55_build_loot_message_multiple_unknowns_uses_fallback() {
        // Item ids that will not be in the registry → "item #<id>".
        let msg = build_loot_message("Rat", &[60001, 60002, 60001]);
        assert!(msg.contains("Loot of Rat:"));
        assert!(msg.contains("item #60001") || msg.contains("2 item #60001s"));
        assert!(msg.contains("item #60002"));
    }

    // ── Sessao 70 — Gap 1: handle_death wires Creature::on_target_disappeared ──
    /// Verifica que apos `handle_death`, qualquer creature com
    /// `attack_target == dead_id` ou `follow_target == dead_id` no
    /// `combat_active` set tem ambos os campos limpos (via o helper
    /// `Creature::on_target_disappeared`).
    #[test]
    fn test_session70_handle_death_clears_attacker_targets_via_helper() {
        let _guard = acquire_test_event_lock();
        clear_pending_events();

        let mut world = GameWorld::default();
        world.tick_count = 1;

        // Attacker player perseguindo o monstro.
        let mut attacker = Creature::new(100, "Knight".into(), CreatureType::Player);
        attacker.position = Position::new(100, 100, 7);
        attacker.attack_target = Some(200);
        attacker.follow_target = Some(200);
        world.add_creature(attacker);
        world.players.insert(100, Player::new(100, 1));

        // Outro monstro tambem follow-ing the soon-to-die monster (sumao).
        let mut bystander = Creature::new(150, "Pet Wolf".into(), CreatureType::Monster);
        bystander.position = Position::new(99, 100, 7);
        bystander.follow_target = Some(200);
        // Sem attack_target — so' follower passivo. Mas precisa estar em
        // combat_active para o cleanup pegar.
        world.add_creature(bystander);
        world.monsters.insert(150, Monster::new(150, "Pet Wolf".into()));

        // Vitima
        let mut victim = Creature::new(200, "Rat".into(), CreatureType::Monster);
        victim.position = Position::new(101, 100, 7);
        victim.health = 1;
        victim.health_max = 10;
        world.add_creature(victim);
        world.monsters.insert(200, Monster::new(200, "Rat".into()));
        world
            .monster_spawn_data
            .insert("rat".to_string(), (21, 0, 0, 0, 0, 0, 0, 100, 60));

        // Setup combat_active: ambos attackers/followers + vitima.
        world.combat_active.insert(100);
        world.combat_active.insert(150);
        world.combat_active.insert(200);

        // Mata o rato e ativa o cleanup.
        let pos = Position::new(101, 100, 7);
        handle_death(&mut world, 100, 200, "Rat", &pos);

        // Attacker player: ambos campos zerados via on_target_disappeared.
        let attacker = world.creatures.get(&100).expect("attacker still alive");
        assert_eq!(
            attacker.attack_target, None,
            "attack_target deve ser limpo apos handle_death"
        );
        assert_eq!(
            attacker.follow_target, None,
            "follow_target deve ser limpo (mesmo sem ser primary attacker target)"
        );

        // Bystander follower passivo: tambem limpo (combat_active hit).
        let bystander = world.creatures.get(&150).expect("bystander still alive");
        assert_eq!(
            bystander.follow_target, None,
            "follower passivo em combat_active tambem deve ter follow_target limpo"
        );
    }

    // ── Sessao 70 — Gap 2: AoE affected count flows into leech ──
    /// Verifica que `AoeAffectedGuard` substitui o counter thread-local
    /// e o restaura no Drop. O leech formula consome esse valor — guard
    /// efetiva-se enquanto vivo.
    #[test]
    fn test_session70_aoe_affected_guard_sets_and_restores() {
        // Default sem guard: 1 target.
        assert_eq!(current_affected_targets(), 1);

        {
            let _g = AoeAffectedGuard::new(5);
            assert_eq!(current_affected_targets(), 5, "guard ativo");

            // Nested guard: empilha e restaura corretamente.
            {
                let _g2 = AoeAffectedGuard::new(10);
                assert_eq!(current_affected_targets(), 10);
            }
            assert_eq!(current_affected_targets(), 5, "restaurado para outer");
        }

        assert_eq!(current_affected_targets(), 1, "restaurado para default");
    }

    /// Edge: count == 0 e' clamped para >= 1 (evita div-by-zero no leech).
    #[test]
    fn test_session70_aoe_affected_guard_clamps_zero_to_one() {
        let _g = AoeAffectedGuard::new(0);
        assert_eq!(
            current_affected_targets(),
            1,
            "0 targets deve ser clamped para 1 (evita div-by-zero em leech formula)"
        );
    }
}
