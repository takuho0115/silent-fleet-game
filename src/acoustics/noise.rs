//! F-01 自艦の放射雑音（0〜1）。Bevy に依存しない純関数。

use crate::units::{Finite, NoiseLevel, Speed};

pub use crate::submarine::control::NavigationMode;

/// 停止中でも機関・補機が出す雑音の下限。
const NOISE_FLOOR: f32 = 0.05; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 雑音が 1.0 になる速力（kt）。
const NOISE_REFERENCE_SPEED_KT: f32 = 30.0; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 速力に対する雑音の伸び方。1 より大きいのは、キャビテーションで高速域ほど急に増えるため。
const NOISE_SPEED_EXPONENT: f32 = 1.6; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 静粛航行中に雑音へ掛ける係数。
const SILENT_NOISE_FACTOR: f32 = 0.35; // primitive-ok: 型定義に 音響の定数 の型が無い

/// 速力と航行モードから放射雑音を求める。後進でも前進と同じ雑音とする。範囲外の速力は頭打ちにする。
pub fn own_radiated_noise(speed: Speed, mode: NavigationMode) -> NoiseLevel {
    let ratio = (speed.get().abs() / NOISE_REFERENCE_SPEED_KT).clamp(0.0, 1.0);
    let base = NOISE_FLOOR + (1.0 - NOISE_FLOOR) * ratio.powf(NOISE_SPEED_EXPONENT);
    let factor = match mode {
        NavigationMode::Normal => 1.0,
        NavigationMode::Silent => SILENT_NOISE_FACTOR,
    };
    // 入力は有限の `Speed` なので変換は失敗しない。失敗したときは床の値を返す。
    match Finite::new(base * factor) {
        Ok(value) => NoiseLevel::saturating(value),
        Err(_) => NoiseLevel::saturating(Finite::new(NOISE_FLOOR).unwrap_or_else(|_| unreachable!())),
    }
}
