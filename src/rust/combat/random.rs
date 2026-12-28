//! Random numbers of the combat formulas (C++ `utils/tools.cpp`).

use rand::Rng;

/// Any value of the range with the same chance, both ends included.
pub fn uniform_random(a: i32, b: i32) -> i32 {
    rand::thread_rng().gen_range(a.min(b)..=a.max(b))
}

/// Bell curve centred in the range: the ends are rare, never exceeded.
pub fn normal_random(a: i32, b: i32) -> i32 {
    const MEAN: f64 = 0.5;
    const DEVIATION: f64 = 0.25;
    let (min, max) = (a.min(b), a.max(b));
    let mut rng = rand::thread_rng();
    let share = loop {
        // Box-Muller.
        let radius = (-2.0 * (1.0 - rng.gen::<f64>()).ln()).sqrt();
        let angle = std::f64::consts::TAU * rng.gen::<f64>();
        let value = MEAN + DEVIATION * radius * angle.cos();
        if (0.0..=1.0).contains(&value) {
            break value;
        }
    };
    min + (share * (f64::from(max) - f64::from(min))).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_range_in_any_order() {
        for _ in 0..2_000 {
            assert!((-5..=9).contains(&uniform_random(9, -5)));
            assert!((-5..=9).contains(&normal_random(9, -5)));
        }
        assert_eq!(uniform_random(3, 3), 3);
        assert_eq!(normal_random(3, 3), 3);
    }

    #[test]
    fn normal_random_prefers_the_middle() {
        let middle = (0..4_000).filter(|_| (25..=75).contains(&normal_random(0, 100))).count();
        assert!(middle > 2_600, "{middle}");
    }
}
