//! What a player gains and is shown outside combat: login packets of the
//! progress systems and the events other systems report to them.

use crate::creatures::monster::monster::{MonsterType, MONSTER_TYPES};
use crate::creatures::player::player::Player;
use crate::creatures::player::prey::PreyBonusType;
use crate::creatures::player::bestiary::race_index;
use crate::utils::definitions::CreatureId;
use crate::game::game::GameWorld;

impl Player {
    /// What only the own character shows when inspected: loyalty and preys.
    pub(crate) fn own_inspection_lines(&self) -> Vec<(String, String)> {
        let mut lines = Vec::new();
        if !self.progress.loyalty_title.is_empty() {
            lines.push(("Loyalty Title".to_string(), self.progress.loyalty_title.clone()));
        }
        for (index, slot) in self.prey.slots.iter().enumerate().filter(|(_, slot)| slot.is_occupied()) {
            let bonus = match slot.bonus_type {
                PreyBonusType::DamageBoost => "Damage",
                PreyBonusType::DamageReduction => "Defense",
                PreyBonusType::XpBonus => "Experience",
                PreyBonusType::ImprovedLoot => "Loot",
                PreyBonusType::None => continue,
            };
            let monster = race_index().creature(slot.monster_race);
            let name = monster.map_or("Unknown creature", |monster| monster.name.as_str());
            let left = u32::from(slot.seconds_left);
            let time = format!("{}:{:02}h", left / 3600, left % 3600 / 60);
            let text = format!("{name} (Improved {bonus} +{}%, remaining {time})", slot.bonus_value);
            lines.push((format!("Active Prey {}", index + 1), text));
        }
        lines
    }
}

impl GameWorld {
    /// Packets of the progress systems that need the player in the world.
    pub(crate) fn send_progress_on_login(&mut self, player_id: CreatureId) {
        if let Some(player) = self.players.get_mut(&player_id) {
            player.refresh_weapon_perks();
            player.load_badges();
            player.load_titles();
            player.check_new_titles();
        }
        self.add_weapon_proficiency_experience(player_id, 0);
        self.send_skills_update(player_id);
        self.send_wheel_spell_grades(player_id);
        self.send_gift_of_life_cooldown(player_id);
        self.send_monster_tracker(player_id, true);
        self.send_monster_tracker(player_id, false);
        self.send_bosstiary_cooldowns(player_id);
    }

    /// The skills advanced: they go to the client once, in the next second, and
    /// not at every advance. C++ `m_skillsDirty`.
    pub fn mark_skills_changed(&mut self, player_id: CreatureId) {
        if let Some(player) = self.players.get_mut(&player_id) {
            player.progress.skills_dirty = true;
        }
    }

    pub(crate) fn send_changed_skills(&mut self) {
        let mut changed = Vec::new();
        for (&player_id, player) in &mut self.players {
            if std::mem::take(&mut player.progress.skills_dirty) {
                changed.push(player_id);
            }
        }
        for player_id in changed {
            self.send_skills_update(player_id);
        }
    }

    /// Bestiary or bosstiary, by the kind of monster.
    pub(crate) fn count_monster_kill(&mut self, player_id: CreatureId, monster: &MonsterType) {
        if monster.is_any_boss() {
            self.count_bosstiary_kill(player_id, monster);
        } else {
            self.count_bestiary_kill(player_id, monster);
        }
    }

    /// Everything a player gains from having killed a monster except experience
    /// and loot. Call it while the monster is still in the world.
    /// C++ `Player::onKilledMonster`.
    pub fn on_monster_killed(&mut self, player_id: CreatureId, monster_id: CreatureId) {
        let Some(monster) = self.monsters.get(&monster_id) else {
            return;
        };
        let summoned = self
            .creatures
            .get(&monster_id)
            .is_some_and(|creature| creature.master.is_some());
        let kind = MONSTER_TYPES
            .get()
            .and_then(|types| types.get(&monster.type_name.to_lowercase()));
        let Some(kind) = kind.filter(|_| !summoned) else {
            return;
        };
        let (forge, soul_pit) = (monster.forge_classification, monster.soul_pit);
        let soul_pit_boss = soul_pit && monster.forge_stack == 40;
        if soul_pit {
            if soul_pit_boss {
                self.gain_proficiency_from_kill(player_id, kind, forge, true);
            }
            return;
        }
        self.count_monster_kill(player_id, kind);
        self.gain_proficiency_from_kill(player_id, kind, forge, false);
        self.count_task_kill(player_id, kind.race_id);
    }

    /// C++ `Player::addWeaponProficiencyExperience` with a monster.
    fn gain_proficiency_from_kill(
        &mut self,
        player_id: CreatureId,
        monster: &MonsterType,
        forge: u8,
        soul_pit_boss: bool,
    ) {
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if player.proficiency_weapon() == 0 {
            return;
        }
        let experience = Player::proficiency_for_kill(monster, forge, soul_pit_boss);
        let (life, mana) = (
            i32::from(player.weapon_perks.life_on_kill),
            i32::from(player.weapon_perks.mana_on_kill),
        );
        if life > 0 || mana > 0 {
            player.health = player.health.saturating_add(life).min(player.get_max_health());
            player.mana = player.mana.saturating_add(mana).min(player.get_max_mana());
            if let Some(creature) = self.creatures.get_mut(&player_id) {
                creature.health = player.health;
                creature.mana = player.mana;
            }
            crate::game::game::send_stats_update(self, player_id);
        }
        self.add_weapon_proficiency_experience(player_id, experience);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_advances_is_sent_once() {
        let mut world = GameWorld::default();
        world.players.insert(1, Player::new(1, 1));
        world.players.insert(2, Player::new(2, 2));
        world.mark_skills_changed(1);
        world.mark_skills_changed(1);
        assert!(world.players[&1].progress.skills_dirty);
        assert!(!world.players[&2].progress.skills_dirty);
        world.send_changed_skills();
        assert!(!world.players[&1].progress.skills_dirty);
    }
}
