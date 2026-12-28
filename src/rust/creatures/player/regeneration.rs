//! What food gives back: amounts and intervals by vocation. The time left is the
//! one of the regeneration condition. C++ `Player::updateRegeneration`.

use crate::creatures::player::player::Player;
use crate::io::xml::VocationData;

/// Amounts per interval, intervals in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Regeneration {
    pub health_gain: u32,
    pub health_interval: u32,
    pub mana_gain: u32,
    pub mana_interval: u32,
}

fn interval(ticks: u32, rate_key: &str) -> u32 {
    let rate = crate::config::get_float(rate_key);
    if rate > 0.0 {
        ((f64::from(ticks) / rate) as u32).max(1)
    } else {
        ticks
    }
}

fn amount(amount: u32, rate_key: &str) -> u32 {
    (f64::from(amount) * crate::config::get_float(rate_key)) as u32
}

/// The numbers of the XML with the rates of config.lua.
impl VocationData {
    pub fn regeneration(&self) -> Regeneration {
        Regeneration {
            health_gain: amount(self.health_gain_amount, "rateHealthRegen"),
            health_interval: interval(self.health_gain_ticks, "rateHealthRegenSpeed"),
            mana_gain: amount(self.mana_gain_amount, "rateManaRegen"),
            mana_interval: interval(self.mana_gain_ticks, "rateManaRegenSpeed"),
        }
    }

    /// Milliseconds for each soul point.
    pub fn soul_interval(&self) -> u32 {
        interval(self.soul_gain_ticks, "rateSoulRegenSpeed")
    }

    pub fn attack_interval(&self) -> u32 {
        interval(self.attack_speed, "rateAttackSpeed")
    }
}

impl Player {
    /// None for a vocation without data.
    pub fn food_regeneration(&self) -> Option<Regeneration> {
        Some(crate::io::xml::get_vocation(self.vocation as u16)?.regeneration())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::creature::VocationType;

    #[test]
    fn knights_get_health_and_mages_mana() {
        crate::io::xml::load_vocations_for_tests();
        let of = |vocation| {
            let mut player = Player::new(1, 1);
            player.set_vocation(vocation);
            player.food_regeneration().expect("vocation")
        };
        let per_minute = |gain: u32, interval: u32| gain * 60_000 / interval;
        let (knight, druid) = (of(VocationType::Knight), of(VocationType::Druid));
        assert!(
            per_minute(knight.health_gain, knight.health_interval)
                > per_minute(druid.health_gain, druid.health_interval)
        );
        assert!(
            per_minute(druid.mana_gain, druid.mana_interval)
                > per_minute(knight.mana_gain, knight.mana_interval)
        );
    }
}
