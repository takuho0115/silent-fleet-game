//! F-01 自艦の放射雑音（0〜1）。Bevy に依存しない純関数。

use crate::units::{Exponent, Finite, NoiseLevel, Speed, UnitFraction};

pub use crate::submarine::control::NavigationMode;

/// 停止中でも機関・補機が出す雑音の下限。
const NOISE_FLOOR: NoiseLevel = NoiseLevel::from_const(0.05);
/// 雑音が 1.0 になる速力（kt）。
const NOISE_REFERENCE_SPEED_KT: Speed = Speed::from_const(30.0);
/// 速力に対する雑音の伸び方。1 より大きいのは、キャビテーションで高速域ほど急に増えるため。
const NOISE_SPEED_EXPONENT: Exponent = Exponent::from_const(1.6);
/// 静粛航行中に雑音へ掛ける係数。
const SILENT_NOISE_FACTOR: UnitFraction = UnitFraction::from_const(0.35);
/// 航行モードごとの雑音の係数。宣言順の添字で引く（`Normal` が 0、`Silent` が 1）。
const MODE_NOISE_FACTORS: [UnitFraction; 2] = [UnitFraction::from_const(1.0), SILENT_NOISE_FACTOR];

/// 速力と航行モードから放射雑音を求める。後進でも前進と同じ雑音とする。範囲外の速力は頭打ちにする。
pub fn own_radiated_noise(speed: Speed, mode: NavigationMode) -> NoiseLevel {
    let ratio = (speed.get().abs() / NOISE_REFERENCE_SPEED_KT.get()).clamp(0.0, 1.0);
    let base =
        NOISE_FLOOR.get() + (1.0 - NOISE_FLOOR.get()) * ratio.powf(NOISE_SPEED_EXPONENT.get());
    let factor = MODE_NOISE_FACTORS[mode as usize].get();
    // 入力は有限の `Speed` なので変換は失敗しない。失敗したときは床の値を返す。
    Finite::new(base * factor).map_or(NOISE_FLOOR, NoiseLevel::saturating)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_factor_table_matches_the_design_rows() {
        let expected = |mode: NavigationMode| match mode {
            NavigationMode::Normal => 1.0,
            NavigationMode::Silent => 0.35,
        };
        for (index, mode) in [NavigationMode::Normal, NavigationMode::Silent]
            .into_iter()
            .enumerate()
        {
            assert_eq!(mode as usize, index);
            assert_eq!(MODE_NOISE_FACTORS[index].get(), expected(mode));
        }
    }
}
