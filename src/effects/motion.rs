//! 粒子・気泡・光芒の量と動きを決める純関数。Bevy に依存しない。

use crate::submarine::control::NavigationMode;
use crate::units::{
    Depth, Distance, Finite, FrameDeltaSeconds, Gate, MetersPerSecond, ParticleCount,
    RatePerSecond, SignedMetres, Speed, UnitFraction,
};

/// キャビテーションが出始める速力（kt）の、深度 0 m での値と、深度 25 m ごとに増える量（1 kt）。
const CAVITATION_BASE_KT: Speed = Speed::from_const(12.0);
const CAVITATION_DEPTH_PER_KT: Depth = Depth::from_const(25.0);
/// しきい値を超えた分がこの値に達すると、量が最大になる（kt）。
const CAVITATION_FULL_EXCESS_KT: Speed = Speed::from_const(10.0);
/// 艦尾から出る気泡の筋が出始める速力（kt）と、1 kt あたりの毎秒の発生数。
const BUBBLE_MIN_KT: Speed = Speed::from_const(1.0);
const BUBBLES_PER_KT_PER_S: RatePerSecond = RatePerSecond::from_const(6.0);
const BUBBLE_RATE_CAP_PER_S: RatePerSecond = RatePerSecond::from_const(150.0);
/// マリンスノーの量が浅い海で絞られる割合と、全量になる深度（m）。
const SNOW_SHALLOW_RATIO: UnitFraction = UnitFraction::from_const(0.25);
const SNOW_FULL_DEPTH_M: Depth = Depth::from_const(150.0);
/// 光芒を氷盤の厚みで弱める距離（m）と下限。
const ICE_SHAFT_E_FOLD_M: Distance = Distance::from_const(5.0);
const ICE_SHAFT_FLOOR: UnitFraction = UnitFraction::from_const(0.03);

/// 位置を、中心から ±half の箱の中へ巻き戻す。カメラが進んでも世界に固定されたまま、遠ざかった分は反対側から現れる。
pub fn wrap_around(position: SignedMetres, center: SignedMetres, half: Distance) -> SignedMetres {
    let (p, c, h): (f32, f32, f32) = (position.get(), center.get(), half.get()); // primitive-ok: 計算の途中（関数内の変数）
    SignedMetres::from_finite(Finite::or_zero(c + (p - c + h).rem_euclid(2.0 * h) - h))
}

/// キャビテーションが出始める速力（kt）。深いほど水圧が高く、出る速力が上がる。
pub fn cavitation_threshold_kt(depth: Depth) -> Speed {
    Speed::new(Finite::or_zero(
        CAVITATION_BASE_KT.get() + depth.get() / CAVITATION_DEPTH_PER_KT.get(),
    ))
}

/// 航行モードが、泡や気泡を出すモードかどうか（宣言順の添字で引く。通常が 0、静粛が出さない）。
/// 出すモードだけ `Some` にする。
fn emitting_mode(mode: NavigationMode) -> Option<()> {
    mode.gate()
}

/// キャビテーションの量（0〜1）。静粛航行と後進では出さない。しきい値を超えた分に比例して増える。
pub fn cavitation_amount(speed: Speed, depth: Depth, mode: NavigationMode) -> UnitFraction {
    emitting_mode(mode)
        .and_then(|()| Some(speed).filter(|forward| forward.get() > 0.0))
        .map_or(UnitFraction::from_const(0.0), |forward| {
            let excess = forward.get() - cavitation_threshold_kt(depth).get();
            UnitFraction::from_raw_clamped(excess / CAVITATION_FULL_EXCESS_KT.get())
        })
}

/// 艦尾の気泡の筋の、毎秒の発生数。静粛航行と後進・停止では出さない。
pub fn bubble_emission_per_s(speed: Speed, mode: NavigationMode) -> RatePerSecond {
    emitting_mode(mode)
        .and_then(|()| Some(speed).filter(|forward| forward.get() >= BUBBLE_MIN_KT.get()))
        .map_or(RatePerSecond::from_const(0.0), |forward| {
            let raw = (forward.get() * BUBBLES_PER_KT_PER_S.get()).min(BUBBLE_RATE_CAP_PER_S.get());
            RatePerSecond::saturating(Finite::or_zero(raw))
        })
}

/// 気泡 1 粒の海面からの深さ（m）を進める。深さが減るほど海面へ近づく。海面に達したら None（消す）。
pub fn rise_bubble(depth: Depth, rise: MetersPerSecond, dt: FrameDeltaSeconds) -> Option<Depth> {
    let next = depth.get() - rise.get() * dt.get();
    if next <= 0.0 {
        None
    } else {
        Depth::new(Finite::or_zero(next)).ok()
    }
}

/// 深度に応じて見せるマリンスノーの数。浅い海では少なく、中層から深層で上限になる。
pub fn marine_snow_count(depth: Depth, max: ParticleCount) -> ParticleCount {
    let ratio: UnitFraction = UnitFraction::from_raw_clamped(
        SNOW_SHALLOW_RATIO.get()
            + (1.0 - SNOW_SHALLOW_RATIO.get())
                * (depth.get() / SNOW_FULL_DEPTH_M.get()).clamp(0.0, 1.0), // primitive-ok: 計算の途中
    );
    ParticleCount::saturating(((max.get() as f32) * ratio.get()).round() as u32) // primitive-ok: 計算の途中
}

/// マリンスノー 1 粒の見かけの大きさ（m）。手前ほど大きくぼけ、奥は小さな点になる。
pub fn marine_snow_size_m(distance: Distance) -> Distance {
    const NEAR_M: Distance = Distance::from_const(4.0);
    const FAR_M: Distance = Distance::from_const(90.0);
    const NEAR_SIZE_M: Distance = Distance::from_const(0.35);
    const FAR_SIZE_M: Distance = Distance::from_const(0.04);
    let t: UnitFraction = UnitFraction::from_raw_clamped(
        (distance.get() - NEAR_M.get()) / (FAR_M.get() - NEAR_M.get()), // primitive-ok: 計算の途中
    );
    Distance::saturating(Finite::or_zero(
        NEAR_SIZE_M.get() + (FAR_SIZE_M.get() - NEAR_SIZE_M.get()) * t.get(),
    )) // primitive-ok: 計算の途中
}

/// 氷盤の下での光芒の減衰（0〜1）。氷盤が無い（なし・ポリニア）なら 1。下面が深い（厚い）ほど弱い。
pub fn ice_shaft_factor(ice_underside: Option<Depth>) -> UnitFraction {
    ice_underside.map_or(UnitFraction::from_const(1.0), |depth| {
        UnitFraction::from_raw_clamped(
            (-depth.get() / ICE_SHAFT_E_FOLD_M.get())
                .exp()
                .max(ICE_SHAFT_FLOOR.get()), // primitive-ok: 計算の途中
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{NoiseChannel, NoiseSeed};

    fn d(m: f32) -> Depth {
        // primitive-ok: 試験の入力
        Depth::new(Finite::new(m).expect("有限")).expect("0 以上")
    }

    fn kt(v: f32) -> Speed {
        // primitive-ok: 試験の入力
        Speed::new(Finite::new(v).expect("有限"))
    }

    fn sm(v: f32) -> SignedMetres {
        // primitive-ok: 試験の入力
        SignedMetres::from_const(v)
    }

    fn dist(v: f32) -> Distance {
        // primitive-ok: 試験の入力
        Distance::from_const(v)
    }

    fn mps(v: f32) -> MetersPerSecond {
        // primitive-ok: 試験の入力
        MetersPerSecond::from_const(v)
    }

    fn dt(v: f32) -> FrameDeltaSeconds {
        // primitive-ok: 試験の入力
        FrameDeltaSeconds::from_engine(v)
    }

    fn pc(v: u32) -> ParticleCount {
        // primitive-ok: 試験の入力
        ParticleCount::from_const(v)
    }

    #[test]
    fn wrap_stays_within_half_extent_of_center() {
        for position in [-900.0_f32, -10.0, 0.0, 130.0, 777.0] {
            let wrapped: f32 = wrap_around(sm(position), sm(50.0), dist(200.0)).get();
            assert!(
                (wrapped - 50.0).abs() <= 200.0 + 1e-3,
                "{position} -> {wrapped}"
            );
        }
        assert!((wrap_around(sm(10.0), sm(0.0), dist(100.0)).get() - 10.0).abs() < 1e-4);
        assert!((wrap_around(sm(260.0), sm(0.0), dist(100.0)).get() - 60.0).abs() < 1e-3);
    }

    #[test]
    fn wrap_keeps_count_constant_by_never_discarding() {
        // 巡回は位置を移すだけで、粒を増減しない。同じ点は箱の幅だけずれても同じ位置になる。
        let a: f32 = wrap_around(sm(30.0), sm(0.0), dist(100.0)).get(); // primitive-ok: 試験の値
        let b: f32 = wrap_around(sm(30.0 + 200.0), sm(0.0), dist(100.0)).get(); // primitive-ok: 試験の値
        assert!((a - b).abs() < 1e-3);
    }

    #[test]
    fn cavitation_threshold_rises_with_depth() {
        assert!((cavitation_threshold_kt(d(0.0)).get() - 12.0).abs() < 1e-4);
        assert!((cavitation_threshold_kt(d(100.0)).get() - 16.0).abs() < 1e-4);
    }

    #[test]
    fn cavitation_is_absent_below_threshold_and_grows_above() {
        assert_eq!(
            cavitation_amount(kt(12.0), d(0.0), NavigationMode::Normal).get(),
            0.0
        );
        assert_eq!(
            cavitation_amount(kt(10.0), d(0.0), NavigationMode::Normal).get(),
            0.0
        );
        let a: f32 = cavitation_amount(kt(15.0), d(0.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        let b: f32 = cavitation_amount(kt(20.0), d(0.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        assert!(0.0 < a && a < b && b <= 1.0);
        assert_eq!(
            cavitation_amount(kt(30.0), d(0.0), NavigationMode::Normal).get(),
            1.0
        );
    }

    #[test]
    fn deeper_water_needs_more_speed_for_the_same_cavitation() {
        let shallow: f32 = cavitation_amount(kt(18.0), d(0.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        let deep: f32 = cavitation_amount(kt(18.0), d(150.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        assert!(shallow > deep);
    }

    #[test]
    fn silent_running_and_astern_emit_nothing() {
        assert_eq!(
            cavitation_amount(kt(30.0), d(0.0), NavigationMode::Silent).get(),
            0.0
        );
        assert_eq!(
            cavitation_amount(kt(-5.0), d(0.0), NavigationMode::Normal).get(),
            0.0
        );
        assert_eq!(
            bubble_emission_per_s(kt(30.0), NavigationMode::Silent).get(),
            0.0
        );
        assert_eq!(
            bubble_emission_per_s(kt(-5.0), NavigationMode::Normal).get(),
            0.0
        );
        assert_eq!(
            bubble_emission_per_s(kt(0.0), NavigationMode::Normal).get(),
            0.0
        );
    }

    #[test]
    fn bubble_emission_grows_with_speed_and_is_capped() {
        let slow: f32 = bubble_emission_per_s(kt(5.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        let fast: f32 = bubble_emission_per_s(kt(20.0), NavigationMode::Normal).get(); // primitive-ok: 試験の値
        assert!(0.0 < slow && slow < fast);
        assert!(
            bubble_emission_per_s(kt(1000.0), NavigationMode::Normal).get()
                <= BUBBLE_RATE_CAP_PER_S.get()
        );
    }

    #[test]
    fn bubbles_vanish_at_the_surface_and_never_rise_above_it() {
        assert_eq!(rise_bubble(d(10.0), mps(1.0), dt(1.0)), Some(d(9.0)));
        assert_eq!(rise_bubble(d(0.5), mps(1.0), dt(1.0)), None);
        assert_eq!(rise_bubble(d(1.0), mps(1.0), dt(1.0)), None);
        let mut depth: Depth = d(50.0);
        while let Some(next) = rise_bubble(depth, mps(2.0), dt(0.1)) {
            assert!(next.get() > 0.0);
            depth = next;
        }
    }

    #[test]
    fn a_frozen_clock_does_not_move_bubbles() {
        assert_eq!(rise_bubble(d(10.0), mps(1.0), dt(0.0)), Some(d(10.0)));
    }

    #[test]
    fn marine_snow_is_sparser_in_shallow_water() {
        assert!(marine_snow_count(d(0.0), pc(1500)) < marine_snow_count(d(150.0), pc(1500)));
        assert_eq!(marine_snow_count(d(150.0), pc(1500)), pc(1500));
        assert_eq!(marine_snow_count(d(600.0), pc(1500)), pc(1500));
        assert!(marine_snow_count(d(0.0), pc(1500)).get() > 0);
    }

    #[test]
    fn marine_snow_is_large_when_near_and_small_when_far() {
        assert!(marine_snow_size_m(dist(2.0)).get() > marine_snow_size_m(dist(30.0)).get());
        assert!(marine_snow_size_m(dist(30.0)).get() > marine_snow_size_m(dist(200.0)).get());
        assert!(marine_snow_size_m(dist(1000.0)).get() > 0.0);
    }

    #[test]
    fn ice_dims_the_shafts_by_thickness() {
        assert_eq!(ice_shaft_factor(None).get(), 1.0);
        let thin: f32 = ice_shaft_factor(Some(d(1.0))).get(); // primitive-ok: 試験の値
        let thick: f32 = ice_shaft_factor(Some(d(8.0))).get(); // primitive-ok: 試験の値
        assert!(1.0 > thin && thin > thick && thick > 0.0);
        assert!(ice_shaft_factor(Some(d(500.0))).get() >= ICE_SHAFT_FLOOR.get());
    }

    // 航行モードの表（通常は出す、静粛は出さない）を、網羅の match で書いた値と比べる。
    #[test]
    fn emitting_mode_table_matches_the_expected_values() {
        for mode in [NavigationMode::Normal, NavigationMode::Silent] {
            let expected: bool = match mode {
                NavigationMode::Normal => true,
                NavigationMode::Silent => false,
            };
            assert_eq!(emitting_mode(mode).is_some(), expected, "{mode:?}");
        }
    }

    #[test]
    fn hash_is_stable_and_in_unit_range() {
        let h = |seed: u32, ch: u32| NoiseSeed::new(seed).hash01(NoiseChannel::new(ch)).get(); // primitive-ok: 試験の入力
        for seed in 0..500_u32 {
            let v: f32 = h(seed, 3); // primitive-ok: 試験の値
            assert!((0.0..1.0).contains(&v));
            assert_eq!(v, h(seed, 3));
        }
        assert_ne!(h(1, 0), h(2, 0));
    }
}
