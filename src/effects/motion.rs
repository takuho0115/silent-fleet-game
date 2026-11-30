//! 粒子・気泡・光芒の量と動きを決める純関数。Bevy に依存しない。

use crate::submarine::control::NavigationMode;
use crate::units::{Depth, Finite, Speed, UnitFraction};

/// キャビテーションが出始める速力（kt）の、深度 0 m での値と、深度 1 m あたりの増え方。
const CAVITATION_BASE_KT: f32 = 12.0; // primitive-ok: 設計の値
const CAVITATION_PER_M: f32 = 0.04; // primitive-ok: 設計の値
/// しきい値を超えた分がこの値に達すると、量が最大になる（kt）。
const CAVITATION_FULL_EXCESS_KT: f32 = 10.0; // primitive-ok: 初期値
/// 艦尾から出る気泡の筋が出始める速力（kt）と、1 kt あたりの毎秒の発生数。
const BUBBLE_MIN_KT: f32 = 1.0; // primitive-ok: 初期値
const BUBBLES_PER_KT_PER_S: f32 = 6.0; // primitive-ok: 初期値
const BUBBLE_RATE_CAP_PER_S: f32 = 150.0; // primitive-ok: 初期値
/// マリンスノーの量が浅い海で絞られる割合と、全量になる深度（m）。
const SNOW_SHALLOW_RATIO: f32 = 0.25; // primitive-ok: 設計の「浅い海では少ない」の初期値
const SNOW_FULL_DEPTH_M: f32 = 150.0; // primitive-ok: 初期値
/// 光芒を氷盤の厚みで弱める距離（m）と下限。
const ICE_SHAFT_E_FOLD_M: f32 = 5.0; // primitive-ok: 初期値
const ICE_SHAFT_FLOOR: f32 = 0.03; // primitive-ok: 初期値

fn fraction(raw: f32) -> UnitFraction { // primitive-ok: 生成関数の入力
    let clamped: f32 = if raw.is_nan() { 0.0 } else { raw.clamp(0.0, 1.0) }; // primitive-ok: 計算の途中
    let finite: Finite = Finite::new(clamped).expect("丸めた値は有限");
    UnitFraction::new(finite).expect("丸めた値は 0〜1")
}

/// 位置を、中心から ±half の箱の中へ巻き戻す。カメラが進んでも世界に固定されたまま、遠ざかった分は反対側から現れる。
pub fn wrap_around(position: f32, center: f32, half: f32) -> f32 { // primitive-ok: 座標の計算
    center + (position - center + half).rem_euclid(2.0 * half) - half
}

/// キャビテーションが出始める速力（kt）。深いほど水圧が高く、出る速力が上がる。
pub fn cavitation_threshold_kt(depth: Depth) -> f32 { // primitive-ok: 計算の出力
    CAVITATION_BASE_KT + CAVITATION_PER_M * depth.get()
}

/// キャビテーションの量（0〜1）。静粛航行と後進では出さない。しきい値を超えた分に比例して増える。
pub fn cavitation_amount(speed: Speed, depth: Depth, mode: NavigationMode) -> UnitFraction {
    if mode == NavigationMode::Silent || speed.get() <= 0.0 {
        return fraction(0.0);
    }
    let excess: f32 = speed.get() - cavitation_threshold_kt(depth); // primitive-ok: 計算の途中
    fraction(excess / CAVITATION_FULL_EXCESS_KT)
}

/// 艦尾の気泡の筋の、毎秒の発生数。静粛航行と後進・停止では出さない。
pub fn bubble_emission_per_s(speed: Speed, mode: NavigationMode) -> f32 { // primitive-ok: 計算の出力
    if mode == NavigationMode::Silent || speed.get() < BUBBLE_MIN_KT {
        return 0.0;
    }
    (speed.get() * BUBBLES_PER_KT_PER_S).min(BUBBLE_RATE_CAP_PER_S)
}

/// 気泡 1 粒の高さ（m。海面が 0、上が正）を進める。海面に達したら None（消す）。
pub fn rise_bubble(height_m: f32, rise_speed_mps: f32, dt_s: f32) -> Option<f32> { // primitive-ok: 計算の入出力
    let next: f32 = height_m + rise_speed_mps * dt_s; // primitive-ok: 計算の途中
    if next >= 0.0 { None } else { Some(next) }
}

/// 深度に応じて見せるマリンスノーの数。浅い海では少なく、中層から深層で上限になる。
pub fn marine_snow_count(depth: Depth, max: usize) -> usize { // primitive-ok: 個数
    let ratio: f32 = SNOW_SHALLOW_RATIO
        + (1.0 - SNOW_SHALLOW_RATIO) * (depth.get() / SNOW_FULL_DEPTH_M).clamp(0.0, 1.0); // primitive-ok: 計算の途中
    ((max as f32) * ratio).round() as usize
}

/// マリンスノー 1 粒の見かけの大きさ（m）。手前ほど大きくぼけ、奥は小さな点になる。
pub fn marine_snow_size_m(distance_m: f32) -> f32 { // primitive-ok: 計算の入出力
    const NEAR_M: f32 = 4.0; // primitive-ok: 初期値
    const FAR_M: f32 = 90.0; // primitive-ok: 初期値
    const NEAR_SIZE_M: f32 = 0.35; // primitive-ok: 初期値
    const FAR_SIZE_M: f32 = 0.04; // primitive-ok: 初期値
    let t: f32 = ((distance_m - NEAR_M) / (FAR_M - NEAR_M)).clamp(0.0, 1.0); // primitive-ok: 計算の途中
    NEAR_SIZE_M + (FAR_SIZE_M - NEAR_SIZE_M) * t
}

/// 氷盤の下での光芒の減衰（0〜1）。氷盤が無い（なし・ポリニア）なら 1。下面が深い（厚い）ほど弱い。
pub fn ice_shaft_factor(ice_underside: Option<Depth>) -> UnitFraction {
    match ice_underside {
        None => fraction(1.0),
        Some(depth) => fraction((-depth.get() / ICE_SHAFT_E_FOLD_M).exp().max(ICE_SHAFT_FLOOR)),
    }
}

/// 時間に対して 0〜1 を返す安定した擬似乱数。種と塩から決まり、同じ入力なら同じ値。
pub fn hash01(seed: u32, salt: u32) -> f32 { // primitive-ok: 乱数の計算
    let mut x: u32 = seed.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B); // primitive-ok: ハッシュの途中
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: f32) -> Depth { // primitive-ok: 試験の入力
        Depth::new(Finite::new(m).expect("有限")).expect("0 以上")
    }

    fn kt(v: f32) -> Speed { // primitive-ok: 試験の入力
        Speed::new(Finite::new(v).expect("有限"))
    }

    #[test]
    fn wrap_stays_within_half_extent_of_center() {
        for position in [-900.0_f32, -10.0, 0.0, 130.0, 777.0] {
            let wrapped: f32 = wrap_around(position, 50.0, 200.0);
            assert!((wrapped - 50.0).abs() <= 200.0 + 1e-3, "{position} -> {wrapped}");
        }
        assert!((wrap_around(10.0, 0.0, 100.0) - 10.0).abs() < 1e-4);
        assert!((wrap_around(260.0, 0.0, 100.0) - 60.0).abs() < 1e-3);
    }

    #[test]
    fn wrap_keeps_count_constant_by_never_discarding() {
        // 巡回は位置を移すだけで、粒を増減しない。同じ点は箱の幅だけずれても同じ位置になる。
        let a: f32 = wrap_around(30.0, 0.0, 100.0); // primitive-ok: 試験の値
        let b: f32 = wrap_around(30.0 + 200.0, 0.0, 100.0); // primitive-ok: 試験の値
        assert!((a - b).abs() < 1e-3);
    }

    #[test]
    fn cavitation_threshold_rises_with_depth() {
        assert!((cavitation_threshold_kt(d(0.0)) - 12.0).abs() < 1e-4);
        assert!((cavitation_threshold_kt(d(100.0)) - 16.0).abs() < 1e-4);
    }

    #[test]
    fn cavitation_is_absent_below_threshold_and_grows_above() {
        assert_eq!(cavitation_amount(kt(12.0), d(0.0), NavigationMode::Normal).get(), 0.0);
        assert_eq!(cavitation_amount(kt(10.0), d(0.0), NavigationMode::Normal).get(), 0.0);
        let a: f32 = cavitation_amount(kt(15.0), d(0.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        let b: f32 = cavitation_amount(kt(20.0), d(0.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        assert!(0.0 < a && a < b && b <= 1.0);
        assert_eq!(cavitation_amount(kt(30.0), d(0.0), NavigationMode::Normal).get(), 1.0);
    }

    #[test]
    fn deeper_water_needs_more_speed_for_the_same_cavitation() {
        let shallow: f32 = cavitation_amount(kt(18.0), d(0.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        let deep: f32 = cavitation_amount(kt(18.0), d(150.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        assert!(shallow > deep);
    }

    #[test]
    fn silent_running_and_astern_emit_nothing() {
        assert_eq!(cavitation_amount(kt(30.0), d(0.0), NavigationMode::Silent).get(), 0.0);
        assert_eq!(cavitation_amount(kt(-5.0), d(0.0), NavigationMode::Normal).get(), 0.0);
        assert_eq!(bubble_emission_per_s(kt(30.0), NavigationMode::Silent), 0.0);
        assert_eq!(bubble_emission_per_s(kt(-5.0), NavigationMode::Normal), 0.0);
        assert_eq!(bubble_emission_per_s(kt(0.0), NavigationMode::Normal), 0.0);
    }

    #[test]
    fn bubble_emission_grows_with_speed_and_is_capped() {
        let slow: f32 = bubble_emission_per_s(kt(5.0), NavigationMode::Normal); // primitive-ok: 試験の値
        let fast: f32 = bubble_emission_per_s(kt(20.0), NavigationMode::Normal); // primitive-ok: 試験の値
        assert!(0.0 < slow && slow < fast);
        assert!(bubble_emission_per_s(kt(1000.0), NavigationMode::Normal) <= BUBBLE_RATE_CAP_PER_S);
    }

    #[test]
    fn bubbles_vanish_at_the_surface_and_never_rise_above_it() {
        assert_eq!(rise_bubble(-10.0, 1.0, 1.0), Some(-9.0));
        assert_eq!(rise_bubble(-0.5, 1.0, 1.0), None);
        assert_eq!(rise_bubble(-1.0, 1.0, 1.0), None);
        let mut height: f32 = -50.0; // primitive-ok: 試験の値
        while let Some(next) = rise_bubble(height, 2.0, 0.1) {
            assert!(next < 0.0);
            height = next;
        }
    }

    #[test]
    fn a_frozen_clock_does_not_move_bubbles() {
        assert_eq!(rise_bubble(-10.0, 1.0, 0.0), Some(-10.0));
    }

    #[test]
    fn marine_snow_is_sparser_in_shallow_water() {
        assert!(marine_snow_count(d(0.0), 1500) < marine_snow_count(d(150.0), 1500));
        assert_eq!(marine_snow_count(d(150.0), 1500), 1500);
        assert_eq!(marine_snow_count(d(600.0), 1500), 1500);
        assert!(marine_snow_count(d(0.0), 1500) > 0);
    }

    #[test]
    fn marine_snow_is_large_when_near_and_small_when_far() {
        assert!(marine_snow_size_m(2.0) > marine_snow_size_m(30.0));
        assert!(marine_snow_size_m(30.0) > marine_snow_size_m(200.0));
        assert!(marine_snow_size_m(1000.0) > 0.0);
    }

    #[test]
    fn ice_dims_the_shafts_by_thickness() {
        assert_eq!(ice_shaft_factor(None).get(), 1.0);
        let thin: f32 = ice_shaft_factor(Some(d(1.0))).get(); // primitive-ok: 試験の値
        let thick: f32 = ice_shaft_factor(Some(d(8.0))).get(); // primitive-ok: 試験の値
        assert!(1.0 > thin && thin > thick && thick > 0.0);
        assert!(ice_shaft_factor(Some(d(500.0))).get() >= ICE_SHAFT_FLOOR);
    }

    #[test]
    fn hash_is_stable_and_in_unit_range() {
        for seed in 0..500_u32 {
            let v: f32 = hash01(seed, 3); // primitive-ok: 試験の値
            assert!((0.0..1.0).contains(&v));
            assert_eq!(v, hash01(seed, 3));
        }
        assert_ne!(hash01(1, 0), hash01(2, 0));
    }
}
