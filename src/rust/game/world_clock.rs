//! Light and time of the world (C++ `Game::checkLight` and `ForcedLight_t`).
//!
//! A day of the game lasts one real hour. Every step of 10 seconds moves the
//! clock 4 minutes and fades the light in or out around sunrise and sunset. A
//! script can hold the world at day or night: the natural time goes on beneath
//! it and comes back on release.

use std::sync::{LazyLock, Mutex};

use crate::game::game::{GameWorld, WorldToPlayerMessage};

const DAY_MINUTES: i32 = 1440;
const STEP_MINUTES: i32 = 4;
const SUNRISE: i32 = 360;
const SUNSET: i32 = 1050;
const LEVEL_DAY: i32 = 250;
const LEVEL_NIGHT: i32 = 40;
const FADE: i32 = (LEVEL_DAY - LEVEL_NIGHT) / 30;
const FORCED_DAY_TIME: i32 = 9 * 60 + 35;
const FORCED_NIGHT_TIME: i32 = 21 * 60 + 35;
pub const LIGHT_COLOR: u8 = 215;

/// `LightState_t`, the period that `onPeriodChange` receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LightState {
    Day = 0,
    Night = 1,
    Sunset = 2,
    Sunrise = 3,
}

/// `ForcedLight_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ForcedLight {
    None = 0,
    Day = 1,
    Night = 2,
}

impl ForcedLight {
    pub fn from_number(mode: i64) -> Option<Self> {
        match mode {
            0 => Some(Self::None),
            1 => Some(Self::Day),
            2 => Some(Self::Night),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldClock {
    natural: i32,
    minutes: i32,
    level: i32,
    state: LightState,
    forced: ForcedLight,
}

/// Between six in the morning and six in the evening.
pub fn is_day() -> bool {
    (6 * 60..=18 * 60).contains(&now().minutes)
}

static CLOCK: LazyLock<Mutex<WorldClock>> =
    LazyLock::new(|| Mutex::new(WorldClock::at(crate::game::death::now_ms() / 60_000)));

impl WorldClock {
    /// A day of the world is a real hour. The server starts in full daylight all the same.
    const fn at(real_minutes: u64) -> Self {
        let minutes = (real_minutes % 60) as i32 * DAY_MINUTES / 60;
        Self {
            natural: minutes,
            minutes,
            level: LEVEL_DAY,
            state: LightState::Day,
            forced: ForcedLight::None,
        }
    }

    pub fn minutes(&self) -> u16 {
        self.minutes as u16
    }

    pub fn level(&self) -> u8 {
        self.level as u8
    }

    pub fn state(&self) -> LightState {
        self.state
    }

    pub fn forced(&self) -> ForcedLight {
        self.forced
    }

    fn step(&mut self) {
        self.natural = (self.natural + STEP_MINUTES) % DAY_MINUTES;
        if self.forced != ForcedLight::None {
            return;
        }
        self.minutes = self.natural;
        if (self.minutes - SUNRISE).abs() < 2 * STEP_MINUTES {
            self.state = LightState::Sunrise;
        } else if (self.minutes - SUNSET).abs() < 2 * STEP_MINUTES {
            self.state = LightState::Sunset;
        }
        let level = match self.state {
            LightState::Sunrise => self.level + FADE,
            LightState::Sunset => self.level - FADE,
            LightState::Day | LightState::Night => self.level,
        };
        self.level = level.clamp(LEVEL_NIGHT, LEVEL_DAY);
        if self.level == LEVEL_NIGHT {
            self.state = LightState::Night;
        } else if self.level == LEVEL_DAY {
            self.state = LightState::Day;
        }
    }

    fn force(&mut self, mode: ForcedLight) {
        self.forced = mode;
        let day = match mode {
            ForcedLight::Day => true,
            ForcedLight::Night => false,
            ForcedLight::None => (SUNRISE..SUNSET).contains(&self.natural),
        };
        self.minutes = match mode {
            ForcedLight::Day => FORCED_DAY_TIME,
            ForcedLight::Night => FORCED_NIGHT_TIME,
            ForcedLight::None => self.natural,
        };
        (self.level, self.state) = if day {
            (LEVEL_DAY, LightState::Day)
        } else {
            (LEVEL_NIGHT, LightState::Night)
        };
    }

    fn set_time(&mut self, minutes: i32) {
        self.natural = minutes.rem_euclid(DAY_MINUTES);
        self.force(ForcedLight::None);
    }
}

pub fn now() -> WorldClock {
    *CLOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Changes the clock and tells every player, the light only when it changed.
fn update(world: &GameWorld, change: impl FnOnce(&mut WorldClock)) {
    let (before, after) = {
        let mut clock = CLOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = *clock;
        change(&mut clock);
        (before, *clock)
    };
    if before.level != after.level {
        world.broadcast_to_all(WorldToPlayerMessage::WorldLight {
            level: after.level(),
            color: LIGHT_COLOR,
        });
    }
    world.broadcast_to_all(WorldToPlayerMessage::TibiaTime {
        hours: (after.minutes / 60) as u8,
        minutes: (after.minutes % 60) as u8,
    });
}

/// Every 10 seconds.
pub fn advance(world: &GameWorld) {
    update(world, WorldClock::step);
}

pub fn set_forced_light(world: &GameWorld, mode: ForcedLight) {
    if now().forced != mode {
        update(world, |clock| clock.force(mode));
    }
}

/// `Game.setWorldTime`: also releases a forced light.
pub fn set_world_time(world: &GameWorld, minutes: i32) {
    update(world, |clock| clock.set_time(minutes));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_day_goes_through_the_four_periods() {
        let mut clock = WorldClock::at(30);
        let mut periods = vec![clock.state()];
        for _ in 0..DAY_MINUTES / STEP_MINUTES {
            clock.step();
            if periods.last() != Some(&clock.state()) {
                periods.push(clock.state());
            }
        }
        use LightState::{Day, Night, Sunrise, Sunset};
        assert_eq!(periods, [Day, Sunset, Night, Sunrise, Day]);
        assert_eq!((clock.minutes, clock.level), (720, LEVEL_DAY));
    }

    #[test]
    fn forced_night_keeps_the_natural_time_running() {
        let mut clock = WorldClock::at(30);
        clock.force(ForcedLight::Night);
        assert_eq!((clock.minutes(), clock.level(), clock.state()), (1295, 40, LightState::Night));
        clock.step();
        assert_eq!((clock.minutes(), clock.natural), (1295, 724));
        clock.force(ForcedLight::None);
        assert_eq!((clock.minutes(), clock.level(), clock.state()), (724, 250, LightState::Day));
    }

    #[test]
    fn setting_the_time_releases_the_light() {
        let mut clock = WorldClock::at(30);
        clock.force(ForcedLight::Day);
        clock.set_time(23 * 60);
        assert_eq!((clock.minutes(), clock.level()), (1380, 40));
        assert_eq!(clock.forced(), ForcedLight::None);
        clock.set_time(-60);
        assert_eq!(clock.minutes(), 1380);
    }
}
