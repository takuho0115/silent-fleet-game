//! 自艦の放射雑音（0〜1）。Bevy に依存しない純関数。

use crate::units::Knots;

/// 停止中でも機関・補機が出す雑音の下限。
pub const NOISE_FLOOR: f32 = 0.05;
/// 雑音が 1.0 になる速力。
pub const NOISE_REFERENCE_SPEED_KT: Knots = 30.0;
/// 速力に対する雑音の伸び方。1 より大きいのは、キャビテーションで高速域ほど急に増えるため。
pub const NOISE_SPEED_EXPONENT: f32 = 1.6;
/// 静粛航行中に雑音へ掛ける係数。
pub const SILENT_NOISE_FACTOR: f32 = 0.35;

/// 速力と静粛航行から放射雑音を求める。後進でも前進と同じ雑音とする。
pub fn radiated_noise(speed_kt: Knots, silent: bool) -> f32 {
    let speed_ratio: f32 = (speed_kt.abs() / NOISE_REFERENCE_SPEED_KT).clamp(0.0, 1.0);
    let base: f32 = NOISE_FLOOR + (1.0 - NOISE_FLOOR) * speed_ratio.powf(NOISE_SPEED_EXPONENT);
    let factor: f32 = if silent { SILENT_NOISE_FACTOR } else { 1.0 };
    (base * factor).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_stays_within_unit_range() {
        for speed in [-50.0_f32, -5.0, 0.0, 5.0, 15.0, 30.0, 80.0] {
            for silent in [false, true] {
                let noise: f32 = radiated_noise(speed, silent);
                assert!((0.0..=1.0).contains(&noise), "speed={speed} silent={silent} noise={noise}");
            }
        }
    }

    #[test]
    fn noise_grows_with_speed() {
        assert!(radiated_noise(5.0, false) < radiated_noise(15.0, false));
        assert!(radiated_noise(15.0, false) < radiated_noise(30.0, false));
    }

    #[test]
    fn silent_mode_is_quieter_at_same_speed() {
        assert!(radiated_noise(5.0, true) < radiated_noise(5.0, false));
    }

    #[test]
    fn full_speed_is_maximum_noise() {
        assert!((radiated_noise(30.0, false) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn reverse_is_as_noisy_as_forward() {
        assert!((radiated_noise(-5.0, false) - radiated_noise(5.0, false)).abs() < 1e-6);
    }
}
