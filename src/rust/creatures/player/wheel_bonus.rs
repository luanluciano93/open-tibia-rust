//! What the points of the wheel are worth: dedication, conviction and
//! revelation perks. C++ `IOWheel` + `PlayerWheel::loadPlayerBonusData`.

use super::wheel::*;

/// Bonus revelation points of each stage. C++ `WheelStagePointsEnum_t`.
const STAGE_POINTS: [u16; 3] = [250, 500, 1000];

/// Value of the damage and healing stats per stage of a domain.
const STAGE_DAMAGE: [i32; 4] = [0, 4, 9, 20];

/// Grades of a spell. C++ `WheelSpellGrade_t`.
const GRADE_REGULAR: u8 = 1;
const GRADE_UPGRADED: u8 = 2;
const GRADE_MAX: u8 = 3;

const FOCUS_SPELLS: &[&str] = &["Eternal Winter", "Hell's Core", "Rage of the Skies", "Wrath of Nature"];
const SPECIAL_SPELLS: &[&str] = &[
    "Strong Energy Strike",
    "Strong Flame Strike",
    "Strong Ice Strike",
    "Strong Terra Strike",
    "Ultimate Energy Strike",
    "Ultimate Flame Strike",
    "Ultimate Ice Strike",
    "Ultimate Terra Strike",
];
const FORKED_SPELLS: &[&str] = &["Forked Glacier", "Forked Thorns"];

/// Life, mana, capacity and mitigation given by each point of a slot.
enum Dedication {
    HealthAndMana,
    Health,
    Mana,
    Capacity,
    Mitigation,
}

/// What a full slot gives besides its dedication perk.
enum Conviction {
    /// One of the two instants of the vocation (inner and outer 200 slots).
    Instant { first: bool },
    ManaLeech,
    LifeLeech,
    Skill,
    Vessel(WheelGemAffinity),
    /// Spell of the vocation, by position in its table.
    Spell(usize),
}

/// The 36 slots. C++ `IOWheel::initializeMapData`.
fn slot_perks(slot: u8) -> (Dedication, Conviction) {
    use Conviction::{Instant, LifeLeech, ManaLeech, Skill, Spell, Vessel};
    use Dedication::{Capacity, Health, HealthAndMana, Mana, Mitigation};
    use WheelGemAffinity::{Blue, Green, Purple, Red};
    match slot {
        1 => (HealthAndMana, Instant { first: true }),
        2 => (Mitigation, ManaLeech),
        3 => (Health, Vessel(Green)),
        4 => (Mana, Skill),
        5 => (Health, Vessel(Red)),
        6 => (HealthAndMana, Spell(0)),
        7 => (Mitigation, Vessel(Green)),
        8 => (Health, Spell(1)),
        9 => (Mana, LifeLeech),
        10 => (Capacity, Vessel(Red)),
        11 => (Mana, Spell(2)),
        12 => (Health, ManaLeech),
        13 => (Health, Spell(3)),
        14 => (Mana, Skill),
        15 => (Capacity, Vessel(Green)),
        16 => (Mitigation, Spell(4)),
        17 => (Capacity, LifeLeech),
        18 => (Mana, Vessel(Red)),
        19 => (Mitigation, Vessel(Blue)),
        20 => (Health, ManaLeech),
        21 => (Mana, Spell(0)),
        22 => (Health, Vessel(Purple)),
        23 => (Mitigation, Skill),
        24 => (Capacity, Spell(1)),
        25 => (Capacity, LifeLeech),
        26 => (Mitigation, Spell(2)),
        27 => (Health, Vessel(Blue)),
        28 => (Mitigation, ManaLeech),
        29 => (Capacity, Spell(3)),
        30 => (Mana, Vessel(Purple)),
        31 => (HealthAndMana, Spell(4)),
        32 => (Capacity, Vessel(Blue)),
        33 => (Mitigation, Skill),
        34 => (Capacity, Vessel(Purple)),
        35 => (Mana, LifeLeech),
        _ => (HealthAndMana, Instant { first: false }),
    }
}

/// Slots of each domain, by `WheelGemAffinity`.
const DOMAIN_SLOTS: [[u8; 9]; 4] = [
    [1, 2, 3, 7, 8, 9, 13, 14, 15],
    [4, 5, 6, 10, 11, 12, 16, 17, 18],
    [19, 20, 21, 25, 26, 27, 31, 32, 33],
    [22, 23, 24, 28, 29, 30, 34, 35, 36],
];

/// Spells a vocation improves on its wheel, in the order of `Conviction::Spell`.
fn vocation_spells(vocation: u8, index: usize) -> &'static [&'static str] {
    let table: [&[&str]; 5] = match vocation {
        VOCATION_KNIGHT => [
            &["Front Sweep"],
            &["Groundshaker"],
            &["Shield Slam"],
            &["Intense Wound Cleansing"],
            &["Fierce Berserk"],
        ],
        VOCATION_PALADIN => [
            &["Ethereal Barrage"],
            &["Strong Ethereal Spear"],
            &["Divine Dazzle"],
            &["Divine Barrage"],
            &["Divine Caldera"],
        ],
        VOCATION_MONK => [
            &["Thousand Fist Blows"],
            &["Mass Spirit Mend"],
            &["Mystic Repulse"],
            &["Chained Penance"],
            &["Flurry of Blows"],
        ],
        VOCATION_SORCERER => [
            FOCUS_SPELLS,
            SPECIAL_SPELLS,
            &["Death Echo"],
            &["Energy Wave"],
            &["Great Fire Wave"],
        ],
        VOCATION_DRUID => [
            &["Strong Ice Wave"],
            &["Mass Healing"],
            FORKED_SPELLS,
            &["Terra Wave"],
            &["Heal Friend"],
        ],
        _ => return &[],
    };
    table.get(index).copied().unwrap_or(&[])
}

/// What one grade of a spell adds. C++ `IOWheel::initialize*Spells`, with the
/// cooldowns in milliseconds and the leech in hundredths of a percent.
fn spell_grade_bonus(name: &str, grade: u8) -> WheelSpellBonus {
    let none = WheelSpellBonus::default;
    let damage = |damage| WheelSpellBonus { damage, ..none() };
    let heal = |heal| WheelSpellBonus { heal, ..none() };
    let cooldown = |seconds: i32| WheelSpellBonus { cooldown: seconds * 1000, ..none() };
    let mana_cost = |mana_cost| WheelSpellBonus { mana_cost, ..none() };
    let life_leech = |percent: i32| WheelSpellBonus { life_leech: percent * 100, ..none() };
    let targets = |additional_target| WheelSpellBonus { additional_target, ..none() };
    let area = || WheelSpellBonus { area: true, ..none() };
    let regular = grade == GRADE_REGULAR;
    let pick = |first: WheelSpellBonus, second: WheelSpellBonus| if regular { first } else { second };

    let name = name.to_lowercase();
    let is_in = |group: &[&str]| group.iter().any(|spell| spell.eq_ignore_ascii_case(&name));
    if is_in(FOCUS_SPELLS) {
        return pick(
            damage(5.0),
            WheelSpellBonus { cooldown: 4000, secondary_group_cooldown: 4000, ..none() },
        );
    }
    if is_in(SPECIAL_SPELLS) {
        return pick(cooldown(4), damage(50.0));
    }
    if is_in(FORKED_SPELLS) {
        return pick(cooldown(2), targets(1));
    }
    match name.as_str() {
        "strong ice wave" => pick(damage(6.0), area()),
        "mass healing" => pick(heal(4.0), area()),
        "terra wave" => pick(damage(6.5), life_leech(10)),
        "heal friend" => pick(heal(4.0), heal(6.0)),
        "front sweep" => pick(damage(40.0), area()),
        "groundshaker" => pick(cooldown(2), damage(12.5)),
        "shield slam" => {
            pick(life_leech(15), WheelSpellBonus { damage_reduction: 25, ..none() })
        }
        "intense wound cleansing" => pick(heal(125.0), cooldown(300)),
        "fierce berserk" => pick(mana_cost(30), damage(10.0)),
        "ethereal barrage" => {
            pick(life_leech(10), WheelSpellBonus { critical_chance: 10, ..none() })
        }
        "strong ethereal spear" => pick(cooldown(2), damage(380.0)),
        "divine dazzle" => {
            pick(targets(2), WheelSpellBonus { duration: 4, cooldown: 8000, ..none() })
        }
        "divine barrage" => pick(damage(10.0), damage(15.0)),
        "divine caldera" => pick(mana_cost(20), damage(8.5)),
        "death echo" => pick(cooldown(2), damage(8.0)),
        "energy wave" => pick(area(), damage(10.0)),
        "great fire wave" => pick(
            WheelSpellBonus { critical_damage: 15.0, critical_chance: 10, ..none() },
            damage(5.0),
        ),
        "mass spirit mend" => pick(heal(8.0), cooldown(4)),
        "mystic repulse" => pick(cooldown(6), damage(40.0)),
        "chained penance" => pick(targets(1), targets(1)),
        "flurry of blows" => pick(area(), damage(15.0)),
        "thousand fist blows" => {
            pick(WheelSpellBonus { critical_damage: 40.0, ..none() }, cooldown(6))
        }
        _ => none(),
    }
}

/// The revelation perks of a vocation, by domain (red, blue, purple).
fn vocation_revelations(vocation: u8) -> Option<[WheelRevelationPerk; 3]> {
    use WheelRevelationPerk as R;
    Some(match vocation {
        VOCATION_KNIGHT => [R::ExecutionersThrow, R::CombatMastery, R::AvatarOfSteel],
        VOCATION_PALADIN => [R::DivineGrenade, R::DivineEmpowerment, R::AvatarOfLight],
        VOCATION_MONK => [R::SpiritualOutburst, R::Ascetic, R::AvatarOfBalance],
        VOCATION_SORCERER => [R::BeamMastery, R::DrainBody, R::AvatarOfStorm],
        VOCATION_DRUID => [R::BlessingOfTheGrove, R::TwinBurst, R::AvatarOfNature],
        _ => return None,
    })
}

/// Names the scripts use for the perks.
fn conviction_by_name(name: &str) -> Option<WheelConvictionPerk> {
    use WheelConvictionPerk as C;
    Some(match name {
        "Battle Instinct" => C::BattleInstinct,
        "Battle Healing" => C::BattleHealing,
        "Positional Tactics" => C::PositionalTactics,
        "Ballistic Mastery" => C::BallisticMastery,
        "Healing Link" => C::HealingLink,
        "Runic Mastery" => C::RunicMastery,
        "Focus Mastery" => C::FocusMastery,
        "Guiding Presence" => C::GuidingPresence,
        "Sanctuary" => C::Sanctuary,
        _ => return None,
    })
}

fn revelation_by_name(name: &str) -> Option<WheelRevelationPerk> {
    use WheelRevelationPerk as R;
    Some(match name {
        "Beam Mastery" => R::BeamMastery,
        "Combat Mastery" => R::CombatMastery,
        "Gift of Life" => R::GiftOfLife,
        "Blessing of the Grove" => R::BlessingOfTheGrove,
        "Drain Body" => R::DrainBody,
        "Divine Empowerment" => R::DivineEmpowerment,
        "Divine Grenade" => R::DivineGrenade,
        "Twin Burst" => R::TwinBurst,
        "Executioner's Throw" => R::ExecutionersThrow,
        "Avatar of Light" => R::AvatarOfLight,
        "Avatar of Nature" => R::AvatarOfNature,
        "Avatar of Steel" => R::AvatarOfSteel,
        "Avatar of Storm" => R::AvatarOfStorm,
        "Avatar of Balance" => R::AvatarOfBalance,
        "Ascetic" => R::Ascetic,
        "Spiritual Outburst" => R::SpiritualOutburst,
        _ => return None,
    })
}

impl PlayerWheel {
    /// Work out every bonus again from the points, the gems and the grades.
    /// C++ `PlayerWheel::loadPlayerBonusData`.
    pub fn recalculate(&mut self, vocation_id: u8) {
        let vocation = vocation_base(vocation_id);
        self.reset_bonus_data();
        self.selected_spells.clear();
        self.creatures_nearby = 0;
        self.set_on_think_timer(WheelOnThink::FocusMastery as usize, 0);

        self.apply_slots(vocation);
        self.process_active_gems(vocation_id);
        self.apply_revelations(vocation);
    }

    /// Nothing the wheel gives applies, but the points stay.
    pub fn clear_bonuses(&mut self) {
        self.reset_bonus_data();
        self.selected_spells.clear();
    }

    fn apply_slots(&mut self, vocation: u8) {
        let (health, mana, capacity, skill, first, second) = match vocation {
            VOCATION_KNIGHT => (
                3, 1, 5,
                WheelStat::Melee,
                WheelConvictionPerk::BattleInstinct,
                WheelConvictionPerk::BattleHealing,
            ),
            VOCATION_PALADIN => (
                2, 3, 4,
                WheelStat::Distance,
                WheelConvictionPerk::PositionalTactics,
                WheelConvictionPerk::BallisticMastery,
            ),
            VOCATION_MONK => (
                2, 2, 5,
                WheelStat::Fist,
                WheelConvictionPerk::GuidingPresence,
                WheelConvictionPerk::Sanctuary,
            ),
            VOCATION_SORCERER => (
                1, 6, 2,
                WheelStat::Magic,
                WheelConvictionPerk::RunicMastery,
                WheelConvictionPerk::FocusMastery,
            ),
            VOCATION_DRUID => (
                1, 6, 2,
                WheelStat::Magic,
                WheelConvictionPerk::HealingLink,
                WheelConvictionPerk::RunicMastery,
            ),
            _ => return,
        };
        // Thousandths of a percent, so that the sum does not lose fractions.
        let mut mitigation = 0;
        for slot in 1..WHEEL_SLOT_COUNT as u8 {
            let points = self.get_slot_points(slot);
            if points == 0 {
                continue;
            }
            let value = i32::from(points);
            let (dedication, conviction) = slot_perks(slot);
            match dedication {
                Dedication::HealthAndMana => {
                    self.add_stat(WheelStat::Health, value * health);
                    self.add_stat(WheelStat::Mana, value * mana);
                }
                Dedication::Health => self.add_stat(WheelStat::Health, value * health),
                Dedication::Mana => self.add_stat(WheelStat::Mana, value * mana),
                Dedication::Capacity => self.add_stat(WheelStat::Capacity, value * capacity),
                Dedication::Mitigation => mitigation += value * 75,
            }
            if points < super::wheel_points::slot_max_points(slot) {
                continue;
            }
            match conviction {
                Conviction::Instant { first: is_first } => {
                    let perk = if is_first { first } else { second };
                    self.set_conviction_perk(perk as usize, true);
                }
                Conviction::ManaLeech => self.add_stat(WheelStat::ManaLeech, 25),
                Conviction::LifeLeech => self.add_stat(WheelStat::LifeLeech, 75),
                Conviction::Skill => self.add_stat(skill, 1),
                Conviction::Vessel(domain) => self.vessel_resonances[domain as usize] += 1,
                Conviction::Spell(index) => {
                    for spell in vocation_spells(vocation, index) {
                        self.upgrade_spell(spell);
                    }
                }
            }
        }
        self.add_stat(WheelStat::Mitigation, mitigation / 10);
    }

    /// Stage of a domain, from its points, gems and maxed modifiers.
    /// C++ `PlayerWheel::getPlayerSliceStage`.
    fn domain_stage(&self, domain: WheelGemAffinity) -> u8 {
        let points: u16 = DOMAIN_SLOTS[domain as usize]
            .iter()
            .map(|&slot| self.get_slot_points(slot))
            .sum();
        let points = points
            .saturating_add(self.bonus_revelation_points[domain as usize])
            .saturating_add(self.mods_max_grade);
        STAGE_POINTS.iter().filter(|&&needed| points >= needed).count() as u8
    }

    fn apply_revelations(&mut self, vocation: u8) {
        use WheelGemAffinity::{Blue, Green, Purple, Red};
        let Some([red, blue, purple]) = vocation_revelations(vocation) else { return };
        for (domain, perk) in [
            (Green, WheelRevelationPerk::GiftOfLife),
            (Red, red),
            (Blue, blue),
            (Purple, purple),
        ] {
            let stage = self.domain_stage(domain);
            if stage == 0 {
                continue;
            }
            self.set_revelation_perk(perk as usize, stage);
            self.add_stat(WheelStat::Damage, STAGE_DAMAGE[usize::from(stage)]);
            self.add_stat(WheelStat::Healing, STAGE_DAMAGE[usize::from(stage)]);
            self.apply_revelation_spells(perk, stage);
        }
    }

    /// Spells a revelation perk teaches, and what stages 2 and 3 give them.
    fn apply_revelation_spells(&mut self, perk: WheelRevelationPerk, stage: u8) {
        use WheelRevelationPerk as R;
        let cooldown = |seconds: i32| WheelSpellBonus { cooldown: seconds * 1000, ..Default::default() };
        let avatar = cooldown(30 * 60);
        // Spells, how many times they go up, bonus of stage 2 and of stage 3.
        let (spells, grades, second, third): (&[&str], u8, WheelSpellBonus, WheelSpellBonus) = match perk {
            R::ExecutionersThrow => (&["Executioner's Throw"], stage, cooldown(4), cooldown(4)),
            R::DivineGrenade => (&["Divine Grenade"], stage, cooldown(6), cooldown(4)),
            R::SpiritualOutburst => (&["Spiritual Outburst"], stage, cooldown(4), cooldown(4)),
            R::BeamMastery => {
                let bonus = WheelSpellBonus { damage: 6.0, ..cooldown(2) };
                (&["Great Death Beam"], stage, bonus.clone(), bonus)
            }
            R::TwinBurst => {
                let bonus = WheelSpellBonus { secondary_group_cooldown: 4000, ..cooldown(4) };
                (&["Terra Burst", "Ice Burst"], stage, bonus.clone(), bonus)
            }
            R::DivineEmpowerment => (&["Divine Empowerment"], stage + 1, cooldown(4), cooldown(4)),
            R::AvatarOfSteel => (&["Avatar of Steel"], stage, avatar.clone(), avatar),
            R::AvatarOfLight => (&["Avatar of Light"], stage, avatar.clone(), avatar),
            R::AvatarOfBalance => (&["Avatar of Balance"], stage, avatar.clone(), avatar),
            R::AvatarOfStorm => (&["Avatar of Storm"], stage, avatar.clone(), avatar),
            R::AvatarOfNature => (&["Avatar of Nature"], stage, avatar.clone(), avatar),
            _ => return,
        };
        for spell in spells {
            for _ in 0..grades {
                self.upgrade_spell(spell);
            }
            if stage >= 2 {
                self.add_spell_bonus(spell, second.clone());
            }
            if stage >= 3 {
                self.add_spell_bonus(spell, third.clone());
            }
        }
    }

    /// C++ `PlayerWheel::upgradeSpell`. The wheel also teaches the spell, see
    /// [`Self::teaches_spell`].
    pub fn upgrade_spell(&mut self, name: &str) {
        let grade = self.selected_spells.entry(name.to_lowercase()).or_insert(0);
        *grade = (*grade + 1).min(GRADE_MAX);
    }

    /// C++ `PlayerWheel::downgradeSpell`.
    pub fn downgrade_spell(&mut self, name: &str) {
        let name = name.to_lowercase();
        match self.selected_spells.get_mut(&name) {
            Some(grade) if *grade > GRADE_REGULAR => *grade -= 1,
            _ => {
                self.selected_spells.remove(&name);
            }
        }
    }

    /// Grade of a spell: 0 none, 1 regular, 2 upgraded, 3 max (only the spells
    /// of revelation perks get there). C++ `PlayerWheel::getSpellUpgrade`.
    pub fn spell_grade(&self, name: &str) -> u8 {
        self.selected_spells.get(&name.to_lowercase()).copied().unwrap_or(0)
    }

    /// Whether the wheel makes this spell available, learned or not.
    pub fn teaches_spell(&self, name: &str) -> bool {
        self.spell_grade(name) > 0
    }

    /// Lower case names and grades of the spells on the wheel.
    pub fn selected_spells(&self) -> impl Iterator<Item = (&str, u8)> {
        self.selected_spells.iter().map(|(name, &grade)| (name.as_str(), grade))
    }

    /// What the grade of a spell gives, both grades added up. C++
    /// `Spell::getWheelOfDestinyBoost(boost, getSpellUpgrade(name))`. The gems and
    /// revelation perks are apart, in [`Self::get_spell_bonus`].
    pub fn spell_grade_boost(&self, name: &str, boost: WheelSpellBoostType) -> i32 {
        let grade = self.spell_grade(name).min(GRADE_UPGRADED);
        (GRADE_REGULAR..=grade)
            .map(|grade| spell_grade_bonus(name, grade).boost(boost))
            .sum()
    }

    /// C++ `PlayerWheel::getSpellAdditionalArea`.
    pub fn spell_additional_area(&self, name: &str) -> bool {
        let grade = self.spell_grade(name);
        grade <= GRADE_UPGRADED
            && (GRADE_REGULAR..=grade).any(|grade| spell_grade_bonus(name, grade).area)
    }

    /// C++ `PlayerWheel::getSpellAdditionalTarget`: only what the current grade
    /// itself gives.
    pub fn spell_additional_target(&self, name: &str) -> i32 {
        match self.spell_grade(name) {
            grade @ GRADE_REGULAR..=GRADE_UPGRADED => spell_grade_bonus(name, grade).additional_target,
            _ => 0,
        }
    }

    /// In seconds. C++ `PlayerWheel::getSpellAdditionalDuration`.
    pub fn spell_additional_duration(&self, name: &str) -> i32 {
        match self.spell_grade(name) {
            grade @ GRADE_REGULAR..=GRADE_UPGRADED => spell_grade_bonus(name, grade).duration,
            _ => 0,
        }
    }

    /// Stage of a revelation perk, 0 to 3. C++ `PlayerWheel::getStage`.
    pub fn stage(&self, perk: WheelRevelationPerk) -> u8 {
        self.get_revelation_perk(perk as usize)
    }

    /// Stage of a perk by name; a conviction perk is 0 or 1.
    pub fn stage_by_name(&self, name: &str) -> u8 {
        match revelation_by_name(name) {
            Some(perk) => self.stage(perk),
            None => u8::from(self.instant(name)),
        }
    }

    /// Whether a perk is active, by name. C++ `PlayerWheel::getInstant`.
    pub fn instant(&self, name: &str) -> bool {
        match conviction_by_name(name) {
            Some(perk) => self.has_conviction_perk(perk as usize),
            None => revelation_by_name(name).is_some_and(|perk| self.stage(perk) > 0),
        }
    }

    /// C++ `PlayerWheel::setSpellInstant`: a revelation perk goes up one stage.
    pub fn set_instant(&mut self, name: &str, active: bool) {
        if let Some(perk) = conviction_by_name(name) {
            self.set_conviction_perk(perk as usize, active);
        } else if let Some(perk) = revelation_by_name(name) {
            let stage = if active { self.stage(perk).saturating_add(1) } else { 0 };
            self.set_revelation_perk(perk as usize, stage);
        }
    }

    /// A major stat, while the perk it comes from is active. C++
    /// `PlayerWheel::getMajorStatConditional`.
    pub fn major_if(&self, perk: &str, major: WheelMajor) -> i32 {
        if self.instant(perk) { self.get_major_stat(major as usize) } else { 0 }
    }

    /// Bonus of the avatar that is up, from the spell or from the forge.
    /// C++ `PlayerWheel::checkAvatarSkill`.
    pub fn avatar_skill(&self, skill: WheelAvatarSkill, now_ms: i64) -> i32 {
        use WheelRevelationPerk as R;
        let avatar = [
            R::AvatarOfLight,
            R::AvatarOfSteel,
            R::AvatarOfNature,
            R::AvatarOfStorm,
            R::AvatarOfBalance,
        ]
        .into_iter()
        .find(|&avatar| self.stage(avatar) > 0);
        self.check_avatar_skill(
            skill,
            avatar,
            self.get_on_think_timer(WheelOnThink::AvatarSpell as usize) > now_ms,
            self.get_on_think_timer(WheelOnThink::AvatarForge as usize) > now_ms,
        )
    }

    /// Cooldown reduction of the wheel for a spell, in milliseconds: its grade,
    /// the gems and the revelation perks.
    pub fn spell_cooldown_reduction(&self, name: &str) -> i32 {
        self.spell_grade_boost(name, WheelSpellBoostType::Cooldown)
            + self.get_spell_bonus(name, WheelSpellBoostType::Cooldown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(slots: &[u8]) -> PlayerWheel {
        let mut wheel = PlayerWheel::default();
        for &slot in slots {
            wheel.set_slot_points(slot, super::super::wheel_points::slot_max_points(slot));
        }
        wheel
    }

    #[test]
    fn each_point_gives_what_the_vocation_gets() {
        let mut wheel = PlayerWheel::default();
        wheel.set_slot_points(15, 10); // capacity
        wheel.set_slot_points(8, 10); // health
        wheel.set_slot_points(9, 10); // mana
        wheel.set_slot_points(2, 40); // mitigation
        wheel.recalculate(VOCATION_KNIGHT);
        assert_eq!(wheel.get_stat(WheelStat::Capacity), 50);
        assert_eq!(wheel.get_stat(WheelStat::Health), 30);
        assert_eq!(wheel.get_stat(WheelStat::Mana), 10);
        assert_eq!(wheel.get_stat(WheelStat::Mitigation), 300);
        assert_eq!(wheel.get_mitigation_multiplier(), 3.0);
        // The promoted vocation counts as its base.
        wheel.recalculate(5);
        assert_eq!(wheel.get_stat(WheelStat::Mana), 60);
    }

    #[test]
    fn conviction_perks_need_the_whole_slot() {
        let mut wheel = PlayerWheel::default();
        wheel.set_slot_points(1, 199);
        wheel.recalculate(VOCATION_KNIGHT);
        assert!(!wheel.instant("Battle Instinct"));
        wheel.set_slot_points(1, 200);
        wheel.recalculate(VOCATION_KNIGHT);
        assert!(wheel.instant("Battle Instinct"));
        wheel.recalculate(VOCATION_DRUID);
        assert!(!wheel.instant("Battle Instinct"));
        assert!(wheel.instant("Healing Link"));
    }

    #[test]
    fn a_spell_reaches_the_second_grade_with_both_slots() {
        let mut wheel = full(&[8]);
        wheel.recalculate(VOCATION_KNIGHT);
        assert_eq!(wheel.spell_grade("Groundshaker"), 1);
        assert_eq!(wheel.spell_grade_boost("groundshaker", WheelSpellBoostType::Cooldown), 2000);
        assert_eq!(wheel.spell_grade_boost("groundshaker", WheelSpellBoostType::Damage), 0);

        let mut wheel = full(&[8, 24]);
        wheel.recalculate(VOCATION_KNIGHT);
        assert_eq!(wheel.spell_grade("Groundshaker"), 2);
        assert_eq!(wheel.spell_grade_boost("Groundshaker", WheelSpellBoostType::Cooldown), 2000);
        assert_eq!(wheel.spell_grade_boost("Groundshaker", WheelSpellBoostType::Damage), 13);
    }

    #[test]
    fn area_stays_and_targets_belong_to_the_grade() {
        let mut wheel = PlayerWheel::default();
        wheel.upgrade_spell("Energy Wave");
        wheel.upgrade_spell("Energy Wave");
        assert!(wheel.spell_additional_area("Energy Wave"));
        wheel.upgrade_spell("Divine Dazzle");
        assert_eq!(wheel.spell_additional_target("Divine Dazzle"), 2);
        wheel.upgrade_spell("Divine Dazzle");
        assert_eq!(wheel.spell_additional_target("Divine Dazzle"), 0);
        assert_eq!(wheel.spell_additional_duration("Divine Dazzle"), 4);
        wheel.downgrade_spell("Divine Dazzle");
        wheel.downgrade_spell("Divine Dazzle");
        assert!(!wheel.teaches_spell("Divine Dazzle"));
    }

    #[test]
    fn revelation_stages_come_from_the_domain() {
        // Green 200 and one of 50: 250 points.
        let mut wheel = full(&[1, 15]);
        wheel.recalculate(VOCATION_KNIGHT);
        assert_eq!(wheel.stage(WheelRevelationPerk::GiftOfLife), 1);
        assert_eq!(wheel.get_stat(WheelStat::Damage), 4);

        // Red domain without points: what the gems add counts too.
        wheel.mods_max_grade = 250;
        wheel.recalculate(VOCATION_KNIGHT);
        assert_eq!(wheel.stage(WheelRevelationPerk::GiftOfLife), 2);
        assert_eq!(wheel.stage(WheelRevelationPerk::ExecutionersThrow), 1);
        assert_eq!(wheel.spell_grade("Executioner's Throw"), 1);
    }

    #[test]
    fn the_domain_slots_cover_the_wheel_once() {
        let mut slots: Vec<u8> = DOMAIN_SLOTS.iter().flatten().copied().collect();
        slots.sort_unstable();
        assert_eq!(slots, (1..=36).collect::<Vec<u8>>());
        for domain in DOMAIN_SLOTS {
            let total: u16 = domain.iter().map(|&s| super::super::wheel_points::slot_max_points(s)).sum();
            assert_eq!(total, 1000);
        }
    }

    #[test]
    fn a_domain_has_three_vessels() {
        let mut wheel = full(&(1..=36).collect::<Vec<u8>>());
        wheel.recalculate(VOCATION_MONK);
        assert_eq!(wheel.vessel_resonances, [3; 4]);
        assert_eq!(wheel.get_stat(WheelStat::Fist), 4);
        assert!(wheel.instant("Guiding Presence") && wheel.instant("Sanctuary"));
        assert_eq!(wheel.stage_by_name("Avatar of Balance"), 3);
        assert_eq!(wheel.get_spell_bonus("Avatar of Balance", WheelSpellBoostType::Cooldown), 3_600_000);
    }
}
