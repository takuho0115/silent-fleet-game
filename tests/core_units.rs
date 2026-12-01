// C-01 値と単位のテスト。出典: docs/detailed-design/ownship.md 3.1、型定義 src/units.rs
// proptest は tech-spec「プロパティベーステスト」による。

use proptest::prelude::*;
use silent_fleet::units::{
    AreaId, Bearing, DecoyId, Depth, Distance, EstimatedPosition, Finite, FrameDeltaSeconds,
    Heading, HorizontalOffset, HorizontalPosition, KNOT_TO_MPS, MissionClock, NoiseLevel, Position,
    Seconds, Speed, TargetId, TorpedoId, VesselId,
};

fn f(v: f32) -> Finite {
    Finite::new(v).unwrap()
}

// ---- Finite（AC-019: 有限でない数値は受け付けない） ----

// FR-004 AC-019 正常系
#[test]
fn finite_accepts_ordinary_number() {
    assert_eq!(Finite::new(1.5).unwrap().get(), 1.5);
}

// FR-004 AC-019 境界値: f32 の端は有限
#[test]
fn finite_accepts_f32_extremes() {
    assert!(Finite::new(f32::MAX).is_ok());
    assert!(Finite::new(f32::MIN).is_ok());
}

// FR-004 AC-019 異常系
#[test]
fn finite_rejects_nan() {
    assert!(Finite::new(f32::NAN).is_err());
}

// FR-004 AC-019 異常系
#[test]
fn finite_rejects_positive_infinity() {
    assert!(Finite::new(f32::INFINITY).is_err());
}

// FR-004 AC-019 異常系
#[test]
fn finite_rejects_negative_infinity() {
    assert!(Finite::new(f32::NEG_INFINITY).is_err());
}

// ---- Heading（AC-011、AC-017: 0 以上 360 未満に折り返す） ----

// FR-004 AC-017 正常系
#[test]
fn heading_wrap_negative_10_becomes_350() {
    assert_eq!(Heading::wrap(f(-10.0)).get(), 350.0);
}

// FR-004 AC-011 境界値: 360 は 0
#[test]
fn heading_wrap_360_becomes_0() {
    assert_eq!(Heading::wrap(f(360.0)).get(), 0.0);
}

// FR-004 AC-011 境界値
#[test]
fn heading_wrap_0_stays_0() {
    assert_eq!(Heading::wrap(f(0.0)).get(), 0.0);
}

// FR-004 AC-011 境界値: 360 未満のまま
#[test]
fn heading_wrap_just_below_360_stays() {
    let h = Heading::wrap(f(359.999)).get();
    assert!(h < 360.0 && h > 359.9);
}

// FR-004 AC-017 境界値: 複数回り
#[test]
fn heading_wrap_720_becomes_0() {
    assert_eq!(Heading::wrap(f(720.0)).get(), 0.0);
}

// FR-004 AC-017 境界値: 負の極小値の丸めで 360 にならない（wrap_degrees の「丸めの結果が 360」の分岐）
#[test]
fn heading_wrap_tiny_negative_never_reaches_360() {
    let h = Heading::wrap(f(-1.0e-9)).get();
    assert!((0.0..360.0).contains(&h));
}

// FR-004 AC-012 正常系: 右回りが正
#[test]
fn heading_delta_350_to_10_is_plus_20() {
    assert_eq!(
        Heading::wrap(f(350.0))
            .delta_to(Heading::wrap(f(10.0)))
            .get(),
        20.0
    );
}

// FR-004 AC-012 正常系: 左回りは負
#[test]
fn heading_delta_10_to_350_is_minus_20() {
    assert_eq!(
        Heading::wrap(f(10.0))
            .delta_to(Heading::wrap(f(350.0)))
            .get(),
        -20.0
    );
}

// FR-004 AC-012 境界値: 180 ちょうどは +180（−180 超 180 以下の上端）
#[test]
fn heading_delta_0_to_180_is_plus_180() {
    assert_eq!(
        Heading::wrap(f(0.0))
            .delta_to(Heading::wrap(f(180.0)))
            .get(),
        180.0
    );
}

// FR-004 AC-012 境界値: 180 を少し超えたら反対回り（−179）
#[test]
fn heading_delta_181_is_minus_179() {
    assert_eq!(
        Heading::wrap(f(0.0))
            .delta_to(Heading::wrap(f(181.0)))
            .get(),
        -179.0
    );
}

// FR-004 AC-012 境界値: 同じ針路の差は 0
#[test]
fn heading_delta_to_self_is_zero() {
    assert_eq!(
        Heading::wrap(f(123.0))
            .delta_to(Heading::wrap(f(123.0)))
            .get(),
        0.0
    );
}

// ---- Bearing ----

// FR-007 正常系・境界値: 360 は 0、負は折り返す
#[test]
fn bearing_wrap_folds_into_range() {
    assert_eq!(Bearing::wrap(f(360.0)).get(), 0.0);
    assert_eq!(Bearing::wrap(f(-90.0)).get(), 270.0);
    assert_eq!(Bearing::wrap(f(45.0)).get(), 45.0);
}

// ---- Depth（AC-023: 0 m 以上） ----

// FR-005 AC-023 境界値
#[test]
fn depth_accepts_zero() {
    assert_eq!(Depth::new(f(0.0)).unwrap().get(), 0.0);
}

// FR-005 AC-023 異常系
#[test]
fn depth_rejects_negative() {
    assert!(Depth::new(f(-0.1)).is_err());
}

// FR-005 AC-023 境界値: 上限は無い
#[test]
fn depth_accepts_very_deep_value() {
    assert!(Depth::new(f(10_000.0)).is_ok());
}

// ---- Distance / Seconds ----

// FR-011 境界値・異常系
#[test]
fn distance_accepts_zero_and_rejects_negative() {
    assert!(Distance::new(f(0.0)).is_ok());
    assert!(Distance::new(f(-1.0)).is_err());
}

// FR-004 境界値・異常系
#[test]
fn seconds_accepts_zero_and_rejects_negative() {
    assert_eq!(Seconds::new(f(0.0)).unwrap().get(), 0.0);
    assert!(Seconds::new(f(-0.5)).is_err());
}

// ---- Speed（AC-011: 制限は持たない。換算は 1 か所） ----

// FR-004 AC-011 正常系
#[test]
fn speed_accepts_negative_and_large_values() {
    assert_eq!(Speed::new(f(-5.0)).get(), -5.0);
    assert_eq!(Speed::new(f(45.0)).get(), 45.0);
}

// FR-007 AC-028 正常系: 1 kt = 0.514444 m/s
#[test]
fn speed_to_mps_converts_one_knot() {
    let v = Speed::new(f(1.0)).to_mps().get();
    assert!((v - 0.514444).abs() < 1e-5);
    assert_eq!(KNOT_TO_MPS, 0.514_444);
}

// FR-007 境界値: 0 kt は 0 m/s、後進は負
#[test]
fn speed_to_mps_zero_and_negative() {
    assert_eq!(Speed::new(f(0.0)).to_mps().get(), 0.0);
    assert!(Speed::new(f(-5.0)).to_mps().get() < 0.0);
}

// ---- NoiseLevel（AC-028: 0 以上 1 以下） ----

// FR-007 AC-028 境界値
#[test]
fn noise_level_accepts_both_ends() {
    assert!(NoiseLevel::new(f(0.0)).is_ok());
    assert!(NoiseLevel::new(f(1.0)).is_ok());
}

// FR-007 AC-028 異常系
#[test]
fn noise_level_rejects_just_outside_range() {
    assert!(NoiseLevel::new(f(1.0001)).is_err());
    assert!(NoiseLevel::new(f(-0.0001)).is_err());
}

// FR-007 AC-028 正常系
#[test]
fn noise_level_saturating_clamps_both_sides() {
    assert_eq!(NoiseLevel::saturating(f(2.0)).get(), 1.0);
    assert_eq!(NoiseLevel::saturating(f(-1.0)).get(), 0.0);
    assert_eq!(NoiseLevel::saturating(f(0.5)).get(), 0.5);
}

// ---- FrameDeltaSeconds（要件 8.2: 0 以上 1 以下） ----

// FR-035 境界値・異常系
#[test]
fn frame_delta_accepts_0_and_1_and_rejects_outside() {
    assert!(FrameDeltaSeconds::new(f(0.0)).is_ok());
    assert!(FrameDeltaSeconds::new(f(1.0)).is_ok());
    assert!(FrameDeltaSeconds::new(f(1.01)).is_err());
    assert!(FrameDeltaSeconds::new(f(-0.01)).is_err());
}

// ---- MissionClock（0 で止まりを表さない） ----

// FR-035 正常系: 進む時計は 1 フレームの時間を持ち、止まっている時計と区別できる
#[test]
fn mission_clock_distinguishes_running_and_stopped() {
    let dt = FrameDeltaSeconds::new(f(0.0)).unwrap();
    assert_ne!(MissionClock::with_delta(dt), MissionClock::stopped());
    assert_eq!(MissionClock::with_delta(dt), MissionClock::with_delta(dt));
}

// ---- ID（値は 1 以上。0 は「なし」を表さない） ----

// FR-011 AC-036 境界値
#[test]
fn target_id_zero_is_none_one_is_some() {
    assert!(TargetId::new(0).is_none());
    assert_eq!(TargetId::new(1).unwrap().get(), 1);
}

// FR-012 境界値（RL-03）
#[test]
fn vessel_id_zero_is_none_one_is_some() {
    assert!(VesselId::new(0).is_none());
    assert_eq!(VesselId::new(1).unwrap().get(), 1);
}

// FR-012 境界値: 魚雷・デコイの ID も 0 は作れない
#[test]
fn torpedo_and_decoy_id_zero_is_none() {
    assert!(TorpedoId::new(0).is_none());
    assert!(DecoyId::new(0).is_none());
    assert_eq!(TorpedoId::new(u32::MAX).unwrap().get(), u32::MAX);
    assert_eq!(DecoyId::new(7).unwrap().get(), 7);
}

// FR-012 正常系: ID は順序と等しさを持つ
#[test]
fn ids_are_ordered() {
    assert!(VesselId::new(1).unwrap() < VesselId::new(2).unwrap());
}

// ---- AreaId（DE-12: 英小文字・数字・ハイフン 1〜32 文字） ----

// FR-003 AC-009 正常系
#[test]
fn area_id_accepts_design_ids() {
    assert_eq!(
        AreaId::parse("tokyo-sagami").unwrap().as_str(),
        "tokyo-sagami"
    );
    assert!(AreaId::parse("okinawa").is_ok());
    assert!(AreaId::parse("arctic-bering").is_ok());
    assert!(AreaId::parse("a1-9").is_ok());
}

// FR-003 境界値
#[test]
fn area_id_length_boundaries() {
    assert!(AreaId::parse("a").is_ok());
    assert!(AreaId::parse(&"a".repeat(32)).is_ok());
    assert!(AreaId::parse(&"a".repeat(33)).is_err());
}

// FR-003 異常系
#[test]
fn area_id_rejects_bad_forms() {
    assert!(AreaId::parse("").is_err());
    assert!(AreaId::parse("Tokyo").is_err());
    assert!(AreaId::parse("tokyo_sagami").is_err());
    assert!(AreaId::parse("tokyo sagami").is_err());
    assert!(AreaId::parse("東京").is_err());
}

// ---- 位置 ----

// ---------------------------------------------------------------------------
// branching S-2（AC-branching-02・SR-016・SR-017）: 生成関数の端の値。書き換える前に足し、変更の前のコードで通す
// ---------------------------------------------------------------------------

// AC-branching-02 S-2: 浮動小数をそのまま受ける生成関数は、NaN と正・負の無限大を拒否する。
// 範囲の型（Distance・Seconds・NoiseLevel など）は Finite を受けるので、有限でない値は Finite::new で止まる（上の finite_rejects_*）。
// ここでは、生の f32・f64 を受ける生成関数（Finite・BladeSkew・FinTipRatio・SignedArea・MissionElapsed）を確かめる。
#[test]
fn branching_float_generators_reject_nan_and_infinities() {
    use silent_fleet::units::{BladeSkew, FinTipRatio, MissionElapsed, SignedArea};
    for raw in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(Finite::new(raw).is_err(), "Finite raw={raw}");
        assert!(BladeSkew::new(raw).is_err(), "BladeSkew raw={raw}");
        assert!(FinTipRatio::new(raw).is_err(), "FinTipRatio raw={raw}");
    }
    for raw in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(SignedArea::new(raw).is_err(), "SignedArea raw={raw}");
        assert!(
            MissionElapsed::new(raw).is_err(),
            "MissionElapsed raw={raw}"
        );
    }
}

// AC-branching-02 S-2: 生の f32 を受ける範囲の型は、両端が通り、端のすぐ外（隣の f32）が拒否される
#[test]
fn branching_raw_f32_range_generators_accept_ends_and_reject_just_outside() {
    use silent_fleet::units::{BladeSkew, FinTipRatio};
    assert!(BladeSkew::new(40.0).is_ok());
    assert!(BladeSkew::new(50.0).is_ok());
    assert!(BladeSkew::new(40.0_f32.next_down()).is_err());
    assert!(BladeSkew::new(50.0_f32.next_up()).is_err());
    assert!(FinTipRatio::new(0.95).is_ok());
    assert!(FinTipRatio::new(1.05).is_ok());
    assert!(FinTipRatio::new(0.95_f32.next_down()).is_err());
    assert!(FinTipRatio::new(1.05_f32.next_up()).is_err());
}

// AC-branching-02 S-2: 経過時間は 0 が通り、負の 0 に近い値は拒否される。f64 の無限大は上の test で拒否される
#[test]
fn branching_mission_elapsed_accepts_zero_and_rejects_just_below() {
    use silent_fleet::units::MissionElapsed;
    assert!(MissionElapsed::new(0.0).is_ok());
    assert!(MissionElapsed::new(f64::MAX).is_ok());
    assert!(MissionElapsed::new(-f64::MIN_POSITIVE).is_err());
}

// AC-branching-02 S-2: 範囲の両端は通り、端のすぐ外は拒否される（NoiseLevel・FrameDeltaSeconds は [0, 1]）
#[test]
fn branching_unit_interval_generators_accept_ends_and_reject_just_outside() {
    assert!(NoiseLevel::new(f(0.0)).is_ok());
    assert!(NoiseLevel::new(f(1.0)).is_ok());
    assert!(NoiseLevel::new(f(-f32::MIN_POSITIVE)).is_err());
    assert!(NoiseLevel::new(f(1.0 + f32::EPSILON)).is_err());
    assert!(FrameDeltaSeconds::new(f(0.0)).is_ok());
    assert!(FrameDeltaSeconds::new(f(1.0)).is_ok());
    assert!(FrameDeltaSeconds::new(f(-f32::MIN_POSITIVE)).is_err());
    assert!(FrameDeltaSeconds::new(f(1.0 + f32::EPSILON)).is_err());
}

// AC-branching-02 S-2: 0 以上の型は、0 が通り、0 のすぐ外（負の最小の数）が拒否される
#[test]
fn branching_nonnegative_generators_accept_zero_and_reject_just_below() {
    assert!(Depth::new(f(0.0)).is_ok());
    assert!(Depth::new(f(-f32::MIN_POSITIVE)).is_err());
    assert!(Distance::new(f(0.0)).is_ok());
    assert!(Distance::new(f(-f32::MIN_POSITIVE)).is_err());
    assert!(Seconds::new(f(0.0)).is_ok());
    assert!(Seconds::new(f(-f32::MIN_POSITIVE)).is_err());
}

// AC-branching-02 S-2: 下限を含まない型（0 より大きい）は、下限の 0 そのものが作れない。DetectionThreshold は (0, 1]
#[test]
fn branching_detection_threshold_excludes_zero_and_includes_one() {
    use silent_fleet::units::DetectionThreshold;
    assert!(DetectionThreshold::new(f(0.0)).is_err());
    assert!(DetectionThreshold::new(f(-f32::MIN_POSITIVE)).is_err());
    assert!(DetectionThreshold::new(f(f32::MIN_POSITIVE)).is_ok());
    assert!(DetectionThreshold::new(f(1.0)).is_ok());
    assert!(DetectionThreshold::new(f(1.0 + f32::EPSILON)).is_err());
}

// AC-branching-02 S-2: BaffleHalfAngle は (0°, 90°]、EchoDelay は 0 より大きい秒
#[test]
fn branching_baffle_and_echo_delay_exclude_their_lower_bound() {
    use silent_fleet::units::{BaffleHalfAngle, EchoDelay};
    assert!(BaffleHalfAngle::new(f(0.0)).is_err());
    assert!(BaffleHalfAngle::new(f(90.0)).is_ok());
    assert!(BaffleHalfAngle::new(f(90.0 + f32::EPSILON * 90.0)).is_err());
    assert!(EchoDelay::new(f(0.0)).is_err());
    assert!(EchoDelay::new(f(f32::MIN_POSITIVE)).is_ok());
    assert!(EchoDelay::new(f(-f32::MIN_POSITIVE)).is_err());
}

// AC-branching-02 S-2: AreaId は、許す文字（小文字・数字・-）のすぐ隣の文字が拒否される（'a' の前の '`'、'z' の後の '{'、'0' の前の '/'、'9' の後の ':'）
#[test]
fn branching_area_id_rejects_characters_next_to_the_allowed_ranges() {
    for bad in ["`", "{", "/", ":", "a_", "a`", "a{", "a/", "a:", "A"] {
        assert!(
            AreaId::parse(bad).is_err(),
            "許すはずのない文字で通った: {bad}"
        );
    }
    assert!(AreaId::parse("a0").is_ok());
    assert!(AreaId::parse("a9").is_ok());
    assert!(AreaId::parse("a-z").is_ok());
}

// AC-branching-02 S-2: AreaId の長さの端（1〜32 文字）。0 文字と 33 文字は拒否される
#[test]
fn branching_area_id_length_bounds() {
    assert!(AreaId::parse(&"a".repeat(32)).is_ok());
    assert!(AreaId::parse(&"a".repeat(33)).is_err());
    assert!(AreaId::parse("a").is_ok());
    assert!(AreaId::parse("").is_err());
}

// AC-branching-02 S-2: WireName は、許す文字（英数字と _）のすぐ隣の文字が拒否される。'-' と '_' を取り違えない
// 隣の文字: '0' の前の '/'、'9' の後の ':'、'A' の前の '@'、'Z' の後の '['、'a' の前の '`'、'z' の後の '{'、'_' の隣の '^'・'`'
#[test]
fn branching_wire_name_rejects_characters_next_to_the_allowed_ranges() {
    use silent_fleet::units::WireName;
    for bad in [
        "/", ":", "@", "[", "`", "{", "^", "-", "a-", "a/", "a:", "a@", "a[", "a`", "a{",
    ] {
        assert!(
            WireName::parse(bad).is_err(),
            "許すはずのない文字で通った: {bad}"
        );
    }
    for good in ["0", "9", "A", "Z", "a", "z", "_", "a_0", "Z_9"] {
        assert!(
            WireName::parse(good).is_ok(),
            "許す文字で拒否された: {good}"
        );
    }
}

// AC-branching-02 S-2: WireName の長さの端（1〜32 バイト）。0 文字と 33 文字は拒否される
#[test]
fn branching_wire_name_length_bounds() {
    use silent_fleet::units::WireName;
    assert!(WireName::parse(&"a".repeat(32)).is_ok());
    assert!(WireName::parse(&"a".repeat(33)).is_err());
    assert!(WireName::parse("a").is_ok());
    assert!(WireName::parse("").is_err());
}

// AC-branching-02 S-2: Exponent は 0 より大きい。0 は作れず、0 に最も近い正の値は作れる
#[test]
fn branching_exponent_excludes_zero() {
    use silent_fleet::units::Exponent;
    assert!(Exponent::new(f(0.0)).is_err());
    assert!(Exponent::new(f(-f32::MIN_POSITIVE)).is_err());
    assert!(Exponent::new(f(f32::MIN_POSITIVE)).is_ok());
    assert!(Exponent::new(f(f32::MAX)).is_ok());
}

// FR-010 AC-010 正常系
#[test]
fn horizontal_position_keeps_components() {
    let p = HorizontalPosition::new(f(0.0), f(-12_000.0));
    assert_eq!(p.east().get(), 0.0);
    assert_eq!(p.north().get(), -12_000.0);
}

// FR-010 正常系
#[test]
fn horizontal_offset_keeps_components() {
    let o = HorizontalOffset::new(f(3.0), f(-4.0));
    assert_eq!(o.east().get(), 3.0);
    assert_eq!(o.north().get(), -4.0);
}

// FR-010 AC-023 正常系: 位置は水平と深度を保つ
#[test]
fn position_keeps_horizontal_and_depth() {
    let h = HorizontalPosition::new(f(1.0), f(2.0));
    let p = Position::new(h, Depth::new(f(30.0)).unwrap());
    assert_eq!(p.horizontal(), h);
    assert_eq!(p.depth().get(), 30.0);
}

// FR-011 正常系: 推定位置は水平位置を包む
#[test]
fn estimated_position_wraps_horizontal() {
    let h = HorizontalPosition::new(f(5.0), f(6.0));
    assert_eq!(EstimatedPosition::new(h).position(), h);
}

// ---- プロパティテスト（出典: ownship.md 3.1 の制約） ----

proptest! {
    // FR-004 AC-017: Heading「0 以上 360 未満」
    #[test]
    fn prop_heading_wrap_always_in_0_to_360(raw in -1.0e6f32..1.0e6f32) {
        let h = Heading::wrap(f(raw)).get();
        prop_assert!((0.0..360.0).contains(&h));
    }

    // FR-007: Bearing「0 以上 360 未満」
    #[test]
    fn prop_bearing_wrap_always_in_0_to_360(raw in -1.0e6f32..1.0e6f32) {
        let b = Bearing::wrap(f(raw)).get();
        prop_assert!((0.0..360.0).contains(&b));
    }

    // FR-004 AC-012: 針路の差は −180 超 180 以下
    #[test]
    fn prop_heading_delta_in_half_open_range(a in 0.0f32..360.0, b in 0.0f32..360.0) {
        let d = Heading::wrap(f(a)).delta_to(Heading::wrap(f(b))).get();
        prop_assert!(d > -180.0 && d <= 180.0);
    }

    // FR-007 AC-028: NoiseLevel「0 以上 1 以下」
    #[test]
    fn prop_noise_saturating_always_in_unit_range(raw in -1.0e6f32..1.0e6f32) {
        let n = NoiseLevel::saturating(f(raw)).get();
        prop_assert!((0.0..=1.0).contains(&n));
    }

    // FR-007 AC-028: new は範囲内だけ通る
    #[test]
    fn prop_noise_new_matches_range(raw in -3.0f32..3.0) {
        prop_assert_eq!(NoiseLevel::new(f(raw)).is_ok(), (0.0..=1.0).contains(&raw));
    }

    // FR-005 AC-023: Depth「0 以上」
    #[test]
    fn prop_depth_new_matches_sign(raw in -1.0e6f32..1.0e6f32) {
        prop_assert_eq!(Depth::new(f(raw)).is_ok(), raw >= 0.0);
    }

    // FR-011: Distance・Seconds「0 以上」
    #[test]
    fn prop_distance_and_seconds_match_sign(raw in -1.0e6f32..1.0e6f32) {
        prop_assert_eq!(Distance::new(f(raw)).is_ok(), raw >= 0.0);
        prop_assert_eq!(Seconds::new(f(raw)).is_ok(), raw >= 0.0);
    }

    // FR-035: FrameDeltaSeconds「0 以上 1 以下」
    #[test]
    fn prop_frame_delta_matches_range(raw in -2.0f32..3.0) {
        prop_assert_eq!(FrameDeltaSeconds::new(f(raw)).is_ok(), (0.0..=1.0).contains(&raw));
    }

    // FR-003: AreaId は文字種と長さの条件と一致
    #[test]
    fn prop_area_id_matches_form(s in "[a-zA-Z0-9_ -]{0,40}") {
        let expected = (1..=32).contains(&s.chars().count())
            && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        prop_assert_eq!(AreaId::parse(&s).is_ok(), expected);
    }

    // FR-012: ID は 0 だけが None、それ以外は値を保つ
    #[test]
    fn prop_ids_nonzero(raw in any::<u32>()) {
        prop_assert_eq!(TargetId::new(raw).map(|i| i.get()), if raw == 0 { None } else { Some(raw) });
    }
}
