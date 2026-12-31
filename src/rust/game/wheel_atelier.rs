//! Wheel of Destiny on the server side: the window (0x5F), the gem atelier
//! (0xE7), saving the wheel (0x62) and the bonuses that depend on what is
//! around the player. C++ `PlayerWheel` and `Game::playerWheelGemAction`.

use crate::creatures::player::player::ActionDelay;
use crate::creatures::player::wheel::{
    vocation_base, WheelMajor, WheelOnThink, VOCATION_DRUID, VOCATION_KNIGHT, VOCATION_MONK,
    VOCATION_PALADIN, VOCATION_SORCERER, WHEEL_SLOT_COUNT,
};
use crate::creatures::player::wheel_gems::{supreme_modifiers, WheelFragment, BASIC_MODIFIERS};
use crate::creatures::player::Player;
use crate::enums::network::Resource;
use crate::game::condition_system::ConditionType;
use crate::game::game::{send_stats_update, unix_now_ms, GameWorld, WorldToPlayerMessage};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_TRADE: u8 = 20;
const ITEM_DIVINE_EMPOWERMENT: u16 = 40450;
const EFFECT_SANCTUARY: u16 = 260;
/// The skills are sent again at most this often.
const CLIENT_UPDATE_INTERVAL: i64 = 2000;

/// Vocation ids of the client. C++ `Vocation_t::VOCATION_*_CIP`.
pub fn vocation_client_id(vocation_id: u8) -> u8 {
    match vocation_base(vocation_id) {
        VOCATION_KNIGHT => 1,
        VOCATION_PALADIN => 2,
        VOCATION_SORCERER => 3,
        VOCATION_DRUID => 4,
        VOCATION_MONK => 5,
        _ => 0,
    }
}

fn write_grades(msg: &mut OutputMessage, modifiers: &[u8], grades: &[u8]) {
    msg.write_u8(modifiers.len() as u8);
    for &id in modifiers {
        msg.write_u8(id);
        msg.write_u8(grades.get(usize::from(id)).copied().unwrap_or(0));
    }
}

fn write_wheel_window(msg: &mut OutputMessage, player: &Player, owner_id: u32, options: u8) {
    let vocation = player.vocation as u8;
    let wheel = &player.wheel;
    msg.write_u8(0x5F);
    msg.write_u32(owner_id);
    let can_use = player.can_open_wheel();
    msg.write_u8(u8::from(can_use));
    if !can_use {
        return;
    }
    msg.write_u8(options);
    msg.write_u8(vocation_client_id(vocation));
    msg.write_u16(wheel.level_points(player.level));
    msg.write_u16(wheel.extra_points(player.level));
    for slot in 1..WHEEL_SLOT_COUNT as u8 {
        msg.write_u16(wheel.get_slot_points(slot));
    }
    let scrolls: Vec<_> = wheel.unlocked_scrolls().collect();
    msg.write_u16(scrolls.len() as u16);
    for (item_id, points) in scrolls {
        msg.write_u16(item_id);
        msg.write_u8(points);
    }
    msg.write_u8(u8::from(wheel.monk_quest));
    msg.write_u16(wheel.extra_points_hunting);

    let active: Vec<_> = wheel.active_gems.iter().flatten().collect();
    msg.write_u8(active.len() as u8);
    for gem in active {
        msg.write_u16(wheel.gem_index(&gem.uuid));
    }
    msg.write_u16(wheel.revealed_gems.len() as u16);
    for (index, gem) in (0u16..).zip(&wheel.revealed_gems) {
        msg.write_u16(index);
        msg.write_u8(u8::from(gem.locked));
        msg.write_u8(gem.affinity);
        msg.write_u8(gem.quality);
        msg.write_u8(gem.basic_modifier1);
        if gem.quality >= 1 {
            msg.write_u8(gem.basic_modifier2);
        }
        if gem.quality >= 2 {
            msg.write_u8(gem.supreme_modifier);
        }
    }
    write_grades(msg, &BASIC_MODIFIERS, &wheel.basic_grades);
    write_grades(msg, &supreme_modifiers(vocation), &wheel.supreme_grades);
}

impl GameWorld {
    /// The checks every packet of the wheel goes through.
    fn wheel_action_allowed(&mut self, player_id: CreatureId) -> bool {
        if !crate::config::get_boolean("wheelSystemEnabled")
            || !self.can_do_action(player_id, ActionDelay::Ui)
        {
            return false;
        }
        self.start_action_delay(player_id, ActionDelay::Ui);
        true
    }

    pub(crate) fn handle_open_wheel(&mut self, player_id: CreatureId) {
        if !self.wheel_action_allowed(player_id) {
            return;
        }
        self.send_wheel_window(player_id);
    }

    /// 0x5F and the balances the window shows.
    pub(crate) fn send_wheel_window(&mut self, player_id: CreatureId) {
        let Some(position) = self.creatures.get(&player_id).map(|c| c.position) else { return };
        let options = self.wheel_options(position);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        player.refresh_monk_quest();
        let can_use = player.can_open_wheel();
        if can_use {
            player.add_initial_wheel_gems();
        }
        let mut msg = OutputMessage::new();
        if can_use {
            for resource in [
                Resource::Bank,
                Resource::InventoryMoney,
                Resource::LesserGems,
                Resource::RegularGems,
                Resource::GreaterGems,
                Resource::LesserFragment,
                Resource::GreaterFragment,
            ] {
                send::send_resource_balance(
                    &mut msg,
                    resource as u8,
                    player.resource_balance(resource),
                );
            }
        }
        write_wheel_window(&mut msg, player, player_id, options);
        self.send_raw(player_id, &msg);
    }

    /// 1 = points can be moved (near a temple, in a protection zone),
    /// 2 = points can only be added. C++ `PlayerWheel::getOptions`.
    pub(crate) fn wheel_options(&self, position: Position) -> u8 {
        const TEMPLE_RANGE: u16 = 10;
        let near_temple = self.house_system.towns.values().any(|town| {
            let temple = town.temple_position;
            temple.z == position.z
                && temple.x.abs_diff(position.x) <= TEMPLE_RANGE
                && temple.y.abs_diff(position.y) <= TEMPLE_RANGE
        });
        if near_temple && self.is_protection_zone(position) { 1 } else { 2 }
    }

    pub(crate) fn is_protection_zone(&self, position: Position) -> bool {
        self.map
            .read()
            .get_tile(&position)
            .is_some_and(|tile| tile.flags.protection_zone)
    }

    /// 0x62: 36 slot values and, for each gem domain, the index of its gem.
    /// C++ `PlayerWheel::saveSlotPointsOnPressSaveButton`.
    pub(crate) fn handle_save_wheel(&mut self, player_id: CreatureId, data: &[u8]) {
        const SLOTS: usize = WHEEL_SLOT_COUNT - 1;
        if !self.wheel_action_allowed(player_id) {
            return;
        }
        let Some(position) = self.creatures.get(&player_id).map(|c| c.position) else { return };
        let can_move_points = self.wheel_options(position) == 1;
        let Some(player) = self.players.get_mut(&player_id) else { return };
        if !player.can_open_wheel() || !player.wheel.loaded || data.len() < SLOTS * 2 {
            return;
        }
        player.refresh_monk_quest();
        let mut wanted = [0u16; SLOTS];
        for (points, bytes) in wanted.iter_mut().zip(data.chunks_exact(2)) {
            *points = u16::from_le_bytes([bytes[0], bytes[1]]);
        }
        // The client only offers to take points away near a temple.
        let removes = (1u8..)
            .zip(&wanted)
            .any(|(slot, &points)| points < player.wheel.get_slot_points(slot));
        let placed =
            (can_move_points || !removes) && player.wheel.place_points(&wanted, player.level);

        let mut gems = data[SLOTS * 2..].iter().copied();
        for affinity in 0..4u8 {
            match gems.next() {
                Some(0) | None => player.wheel.active_gems[usize::from(affinity)] = None,
                Some(_) => {
                    let mut byte = || gems.next().unwrap_or(0xFF);
                    let index = u16::from_le_bytes([byte(), byte()]);
                    player.wheel.activate_gem(affinity, index);
                }
            }
        }
        self.reload_player_wheel(player_id);
        if !placed {
            self.send_text_message(
                player_id,
                MESSAGE_TRADE,
                "Something went wrong, try relogging and try again",
            );
        }
        self.send_wheel_window(player_id);
    }

    /// 0xE7: action, parameter and, to improve a grade, the modifier.
    pub(crate) fn handle_wheel_gem_action(&mut self, player_id: CreatureId, data: &[u8]) {
        let &[action, param, ref rest @ ..] = data else { return };
        if !self.wheel_action_allowed(player_id) {
            return;
        }
        let Some(player) = self.players.get_mut(&player_id) else { return };
        if !player.can_open_wheel() || !player.wheel.loaded {
            return;
        }
        let index = u16::from(param);
        let changed = match action {
            0 => match player.destroy_wheel_gem(index) {
                Ok(changed) => changed,
                Err(()) => {
                    self.send_text_message(
                        player_id,
                        MESSAGE_FAILURE,
                        "An error has occurred, please contact your administrator.",
                    );
                    false
                }
            },
            1 => match player.reveal_wheel_gem(param) {
                Some(index) => {
                    let mut msg = OutputMessage::new();
                    send::send_gem_revealed(&mut msg, index);
                    self.send_raw(player_id, &msg);
                    true
                }
                None => false,
            },
            2 => player.switch_wheel_gem_domain(index),
            3 => player.toggle_wheel_gem_lock(index),
            4 => {
                let fragment = WheelFragment::from_u8(param);
                let improved = match (fragment, rest.first()) {
                    (Some(fragment), Some(&id)) => player.improve_wheel_modifier(fragment, id),
                    _ => false,
                };
                if improved {
                    self.after_wheel_change(player_id);
                }
                improved
            }
            _ => false,
        };
        if !changed {
            return;
        }
        if action != 3 {
            // Gems, fragments or coins left the backpack or came to it.
            self.refresh_held_windows(player_id);
            send_stats_update(self, player_id);
        }
        self.send_wheel_window(player_id);
    }

    /// Work out the bonuses again and tell the client. C++
    /// `PlayerWheel::loadPlayerBonusData`.
    pub(crate) fn reload_player_wheel(&mut self, player_id: CreatureId) {
        if let Some(player) = self.players.get_mut(&player_id) {
            player.reload_wheel();
            self.after_wheel_change(player_id);
        }
    }

    fn after_wheel_change(&mut self, player_id: CreatureId) {
        if let (Some(player), Some(creature)) =
            (self.players.get_mut(&player_id), self.creatures.get_mut(&player_id))
        {
            creature.health = creature.health.min(player.get_max_health());
            creature.mana = creature.mana.min(player.get_max_mana());
            player.health = creature.health;
            player.mana = creature.mana;
        }
        self.think_wheel(player_id, false);
        self.send_wheel_spell_grades(player_id);
        send_stats_update(self, player_id);
        self.send_skills_update(player_id);
        self.send_gift_of_life_cooldown(player_id);
    }

    pub(crate) fn send_skills_update(&self, player_id: CreatureId) {
        if let Some(player) = self.players.get(&player_id).cloned().map(Box::new) {
            self.send_to_player(player_id, WorldToPlayerMessage::SkillsUpdate { player });
        }
    }

    /// 0x60: grades of the spells on the wheel. C++ `sendSpellDataModifications`.
    pub(crate) fn send_wheel_spell_grades(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let mut grades: Vec<(u16, u32)> = player
            .wheel
            .selected_spells()
            .filter_map(|(name, grade)| {
                let spell = crate::game::spell_registry::find_spell_by_name(name)?;
                Some((spell.spell_id, u32::from(grade)))
            })
            .collect();
        if grades.is_empty() {
            return;
        }
        grades.sort_unstable();
        let mut msg = OutputMessage::new();
        send::send_spell_data_modification(&mut msg, &grades);
        self.send_raw(player_id, &msg);
    }

    /// 0x5E with the Gift of Life. C++ `PlayerWheel::sendGiftOfLifeCooldown`.
    pub(crate) fn send_gift_of_life_cooldown(&self, player_id: CreatureId) {
        let (Some(player), Some(creature)) =
            (self.players.get(&player_id), self.creatures.get(&player_id))
        else {
            return;
        };
        let mut msg = OutputMessage::new();
        msg.write_u8(0x5E);
        msg.write_u8(0x01); // Gift of Life
        msg.write_u8(0x00); // cooldown
        msg.write_u32(player.wheel.gift_of_life_cooldown.max(0) as u32);
        msg.write_u32(player.wheel.gift_of_life_total_cooldown());
        let running = creature.has_active_condition(ConditionType::InFight)
            && !self.is_protection_zone(creature.position);
        msg.write_u8(u8::from(running));
        self.send_raw(player_id, &msg);
    }

    /// Monsters next to the player, without the summons of players.
    pub(crate) fn monsters_next_to(&self, position: Position) -> u16 {
        self.spatial
            .get_in_range(&position, 1, 1)
            .into_iter()
            .filter_map(|id| self.creatures.get(&id))
            .filter(|creature| {
                creature.position.z == position.z
                    && creature.position.x.abs_diff(position.x) <= 1
                    && creature.position.y.abs_diff(position.y) <= 1
                    && self.monsters.contains_key(&creature.id)
                    && !creature.master.is_some_and(|master| self.players.contains_key(&master))
            })
            .count() as u16
    }

    /// Once a second for every player. C++ `PlayerWheel::onThink`.
    pub(crate) fn think_wheels(&mut self) {
        let players: Vec<CreatureId> = self
            .players
            .iter()
            .filter(|(_, player)| player.wheel.loaded)
            .map(|(&id, _)| id)
            .collect();
        for player_id in players {
            if let Some(player) = self.players.get_mut(&player_id) {
                let ready = player.wheel.get_on_think_timer(WheelOnThink::GiftOfLife as usize)
                    <= unix_now_ms() as i64;
                if player.wheel.gift_of_life_cooldown > 0 && ready {
                    player.wheel.gift_of_life_cooldown -= 1;
                }
            }
            self.think_wheel(player_id, false);
        }
    }

    /// Bonuses that depend on the surroundings. `force` checks them all now, as
    /// a spell script asks for.
    pub(crate) fn think_wheel(&mut self, player_id: CreatureId, force: bool) {
        let now = unix_now_ms() as i64;
        let (Some(player), Some(creature)) =
            (self.players.get(&player_id), self.creatures.get(&player_id))
        else {
            return;
        };
        let position = creature.position;
        let in_fight = creature.has_active_condition(ConditionType::InFight);
        let wheel = &player.wheel;
        let needs = |name: &str, timer: WheelOnThink| {
            wheel.instant(name) && (force || wheel.get_on_think_timer(timer as usize) < now)
        };
        if wheel.instant("Sanctuary")
            && wheel.get_on_think_timer(WheelOnThink::Sanctuary as usize) > now
        {
            self.send_to_player(
                player_id,
                WorldToPlayerMessage::MagicEffect { position, effect_id: EFFECT_SANCTUARY, actor: 0 },
            );
        }
        const PERKS: [&str; 5] = [
            "Battle Instinct",
            "Positional Tactics",
            "Ballistic Mastery",
            "Combat Mastery",
            "Divine Empowerment",
        ];
        let active = PERKS.iter().any(|name| wheel.instant(name));
        let idle = !in_fight || !active || self.is_protection_zone(position);

        let battle_instinct = needs("Battle Instinct", WheelOnThink::BattleInstinct);
        let positional_tactics = needs("Positional Tactics", WheelOnThink::PositionalTactics);
        let ballistic_mastery = needs("Ballistic Mastery", WheelOnThink::BallisticMastery);
        let combat_mastery = needs("Combat Mastery", WheelOnThink::CombatMastery);
        let empowerment = needs("Divine Empowerment", WheelOnThink::DivineEmpowerment);
        let check = !idle || force;
        let around = if check && (battle_instinct || positional_tactics) {
            self.monsters_next_to(position)
        } else {
            0
        };
        // Items on the map do not keep their owner here, so the field of another
        // paladin counts too.
        let on_empowerment = check
            && empowerment
            && self.map.read().get_tile(&position).is_some_and(|tile| {
                tile.items.iter().any(|item| item.type_id == ITEM_DIVINE_EMPOWERMENT)
            });
        let ammunition = player.wheel_ammunition();

        let Some(player) = self.players.get_mut(&player_id) else { return };
        let wheel = &mut player.wheel;
        let mut changed = false;
        if idle && wheel.major_stats.iter().any(|&value| value != 0) {
            wheel.major_stats = [0; WheelMajor::Damage as usize + 1];
            changed = true;
        }
        if check {
            changed |= battle_instinct && wheel.check_battle_instinct(around, now);
            changed |= positional_tactics && wheel.check_positional_tactics(around, now);
            changed |= ballistic_mastery && wheel.check_ballistic_mastery(ammunition, now);
            changed |= combat_mastery && wheel.check_combat_mastery(now);
            changed |= empowerment && wheel.check_divine_empowerment(on_empowerment, now);
        }
        wheel.pending_client_update |= changed;
        let due = force || wheel.last_client_update + CLIENT_UPDATE_INTERVAL <= now;
        if wheel.pending_client_update && due {
            wheel.pending_client_update = false;
            wheel.last_client_update = now;
            self.send_skills_update(player_id);
            send_stats_update(self, player_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::wheel::WheelGem;
    use crate::enums::creature::VocationType;

    #[test]
    fn the_client_has_its_own_vocation_ids() {
        assert_eq!(vocation_client_id(VocationType::EliteKnight as u8), 1);
        assert_eq!(vocation_client_id(VocationType::RoyalPaladin as u8), 2);
        assert_eq!(vocation_client_id(VocationType::Sorcerer as u8), 3);
        assert_eq!(vocation_client_id(VocationType::ExaltedMonk as u8), 5);
        assert_eq!(vocation_client_id(0), 0);
    }

    #[test]
    fn a_gem_only_carries_the_modifiers_of_its_quality() {
        crate::io::xml::VOCATIONS.get_or_init(|| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/XML/vocations.xml");
            crate::io::xml::load_vocations(&path).unwrap()
        });
        let mut player = Player::new(1, 1);
        player.vocation = VocationType::EliteKnight;
        player.level = 100;
        player.premium_ends = i64::MAX as _;
        for quality in 0..3 {
            player.wheel.revealed_gems.push(WheelGem {
                uuid: format!("{quality}"),
                locked: quality == 1,
                affinity: 2,
                quality,
                basic_modifier1: 3,
                basic_modifier2: 4,
                supreme_modifier: 6,
            });
        }
        player.wheel.active_gems[2] = Some(player.wheel.revealed_gems[1].clone());
        let mut msg = OutputMessage::new();
        write_wheel_window(&mut msg, &player, 77, 2);
        let bytes = msg.as_bytes();
        // Window, owner, usable, options, vocation, two u16 of points.
        assert_eq!(&bytes[..12], [0x5F, 77, 0, 0, 0, 1, 2, 1, 50, 0, 0, 0]);
        let gems = 12 + 36 * 2 + 2 + 1 + 2;
        let expected: &[u8] = &[
            1, 1, 0, // the active one
            3, 0, // how many
            0, 0, 0, 2, 0, 3, //
            1, 0, 1, 2, 1, 3, 4, //
            2, 0, 0, 2, 2, 3, 4, 6, //
            46,
        ];
        assert_eq!(&bytes[gems..gems + expected.len()], expected);
        assert_eq!(bytes.len(), gems + expected.len() + 46 * 2 + 1 + 23 * 2);
    }
}
