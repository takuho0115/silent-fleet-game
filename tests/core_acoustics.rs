// C-04 音響伝搬のテスト。出典: docs/detailed-design/acoustics-sonar.md 2.1（F-01、F-02、S-01、Q-01〜Q-04）、4 章
//
// 型定義（src/units.rs）の外にあり、implement が作るもの（名前は設計書のもの。構築関数の形は設計に無いので、
// 下の「入力を作る関数」に集めた。実装が形を変えたら、その関数と use だけ直す）:
//   silent_fleet::acoustics::{own_radiated_noise(Speed, NavigationMode) -> NoiseLevel,
//       evaluate_detection(&Listener, &SoundSource, &Environment) -> DetectionBreakdown,
//       Listener::new(ListenerPreset, Position, Heading, Option<RearBaffle>),
//       SoundSource::new(SourceKind, Position, NoiseLevel),
//       RearBaffle::new(BaffleHalfAngle, Distance), BaffleHalfAngle::new(Finite) -> Result<_, _>,
//       Environment::new(Option<Thermocline>, Vec<Masker>, DetectionState),
//       Thermocline::new(Depth, LayerStrength), Masker::new(Position, NoiseLevel),
//       DetectionState::{Detected, NotDetected}, DetectionVerdict, NotDetectedReason, LayerRelation, BaffleRelation,
//       ListenerPreset, SourceKind, DetectionBreakdown{verdict, signal, required, layer, baffle, masking},
//       DetectionEvent::{SourceDetected{listener, source, bearing}, SourceLost{..}, SourceEnteredBaffle{..}, SourceLeftBaffle{..},
//                        SourceMasked{..}, SourceUnmasked{..}}, EchoCandidate{source, bearing, distance, kind}}
//   silent_fleet::units::LayerStrength（0〜1。`new(Finite) -> Result<_, _>`、`get()`）
//   SignalLevel・DetectionThreshold は `get() -> f32` を持つ
//   silent_fleet::testing::DetectionHarness（S-01 を 1 フレームずつ進める ECS のハーネス。実装が出す。呼ぶ関数は下の各テストの使用箇所）
// NavigationMode は ownship.md 3.2 の列挙（Normal / Silent）。

use proptest::prelude::*;
use silent_fleet::acoustics::{
    BaffleHalfAngle, BaffleRelation, DetectionBreakdown, DetectionEvent, DetectionState,
    DetectionVerdict, Environment, LayerRelation, Listener, ListenerPreset, Masker,
    NotDetectedReason, RearBaffle, SoundSource, SourceKind, Thermocline, evaluate_detection,
    own_radiated_noise,
};
use silent_fleet::submarine::control::NavigationMode;
use silent_fleet::testing::DetectionHarness;
use silent_fleet::units::{
    Depth, Distance, Finite, FrameDeltaSeconds, Heading, HorizontalPosition, LayerStrength,
    Masking, MissionClock, NoiseLevel, Position, Speed,
};

// ---- 入力を作る関数 ----------------------------------------------------------

fn f(v: f32) -> Finite {
    Finite::new(v).unwrap()
}

fn run(secs: f32) -> MissionClock {
    MissionClock::Running(FrameDeltaSeconds::new(f(secs)).unwrap())
}

fn speed(kt: f32) -> Speed {
    Speed::new(f(kt))
}

fn noise(v: f32) -> NoiseLevel {
    NoiseLevel::new(f(v)).unwrap()
}

/// 海域の中心を原点とした位置（東・北の m）と深度（m）。
fn pos(east: f32, north: f32, depth: f32) -> Position {
    Position::new(
        HorizontalPosition::new(f(east), f(north)),
        Depth::new(f(depth)).unwrap(),
    )
}

fn baffle(half_angle_deg: f32, max_distance_m: f32) -> RearBaffle {
    RearBaffle::new(
        BaffleHalfAngle::new(f(half_angle_deg)).unwrap(),
        Distance::new(f(max_distance_m)).unwrap(),
    )
}

fn listener(
    preset: ListenerPreset,
    at: Position,
    heading_deg: f32,
    rear: Option<RearBaffle>,
) -> Listener {
    Listener::new(preset, at, Heading::wrap(f(heading_deg)), rear)
}

fn source(kind: SourceKind, at: Position, n: f32) -> SoundSource {
    SoundSource::new(kind, at, noise(n))
}

/// `thermo` は (深度, 強さ)、`maskers` は (位置, 雑音)、`prev` は直前の判定の状態。
fn env(
    thermo: Option<(f32, f32)>,
    maskers: Vec<(Position, f32)>,
    prev: DetectionState,
) -> Environment {
    Environment::new(
        thermo.map(|(d, s)| {
            Thermocline::new(Depth::new(f(d)).unwrap(), LayerStrength::new(f(s)).unwrap())
        }),
        maskers
            .into_iter()
            .map(|(p, n)| Masker::new(p, noise(n)))
            .collect(),
        prev,
    )
}

fn default_env() -> Environment {
    env(None, vec![], DetectionState::NotDetected)
}

fn judge(l: &Listener, s: &SoundSource, e: &Environment) -> DetectionBreakdown {
    evaluate_detection(l, s, e)
}

fn sub_listener_at_origin() -> Listener {
    listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 100.0),
        0.0,
        None,
    )
}

// 設計 4.2 の定数
const AMBIENT: f32 = 0.01;
const REFERENCE_DISTANCE: f32 = 1500.0;

fn expected_signal(noise_v: f32, d: f32) -> f32 {
    noise_v / (1.0 + (d / REFERENCE_DISTANCE).powi(2))
}

// ---- F-01 own_radiated_noise（AC-028、AC-029） -----------------------------

// FR-007 AC-028: 床と頭打ちの値
#[test]
fn own_noise_floor_at_zero_knots_is_0_05() {
    assert!((own_radiated_noise(speed(0.0), NavigationMode::Normal).get() - 0.05).abs() < 1e-6);
}

// FR-007 AC-028: 30 kt で 1.0
#[test]
fn own_noise_is_one_at_30_knots() {
    assert!((own_radiated_noise(speed(30.0), NavigationMode::Normal).get() - 1.0).abs() < 1e-6);
}

// FR-007 AC-028: 設計 2.1.3 の例（通常 5 kt ≒ 0.104、通常 15 kt ≒ 0.364）
#[test]
fn own_noise_matches_design_examples() {
    let n5 = own_radiated_noise(speed(5.0), NavigationMode::Normal).get();
    let n15 = own_radiated_noise(speed(15.0), NavigationMode::Normal).get();
    assert!((n5 - 0.104).abs() < 1e-3, "5 kt = {n5}");
    assert!((n15 - 0.364).abs() < 1e-3, "15 kt = {n15}");
}

// FR-007 AC-029: 静粛 5 kt は約 0.036
#[test]
fn own_noise_silent_5kt_matches_design_example() {
    let n = own_radiated_noise(speed(5.0), NavigationMode::Silent).get();
    assert!((n - 0.036).abs() < 1e-3, "{n}");
}

// FR-007 AC-028: 後進は同じ速さの前進と同じ値
#[test]
fn own_noise_backward_equals_forward() {
    let fwd = own_radiated_noise(speed(15.0), NavigationMode::Normal).get();
    let back = own_radiated_noise(speed(-15.0), NavigationMode::Normal).get();
    assert_eq!(fwd, back);
}

// FR-007 AC-028 境界値: 30 kt の外側は頭打ちし、エラーにしない
#[test]
fn own_noise_clamps_above_30_knots_without_error() {
    assert!((own_radiated_noise(speed(40.0), NavigationMode::Normal).get() - 1.0).abs() < 1e-6);
}

// FR-007 AC-029: 静粛航行は同じ速力の通常航行の 0.35 倍
#[test]
fn silent_mode_is_0_35_times_normal() {
    for kt in [0.0, 5.0, 30.0] {
        let normal = own_radiated_noise(speed(kt), NavigationMode::Normal).get();
        let silent = own_radiated_noise(speed(kt), NavigationMode::Silent).get();
        assert!((silent - 0.35 * normal).abs() < 1e-6, "{kt} kt");
    }
}

proptest! {
    // INV-25（概念モデル）FR-007 AC-028: 放射雑音は 0〜1（範囲外の速力でも）
    #[test]
    fn inv25_noise_is_within_0_to_1(kt in -100.0f32..100.0, silent in any::<bool>()) {
        let mode = if silent { NavigationMode::Silent } else { NavigationMode::Normal };
        let v = own_radiated_noise(speed(kt), mode).get();
        prop_assert!((0.0..=1.0).contains(&v));
    }

    // INV-25 FR-006 AC-029: 静粛航行の値は同じ速力の通常航行の 0.35 倍
    #[test]
    fn inv25_silent_is_0_35_times_normal_for_any_speed(kt in -30.0f32..30.0) {
        let normal = own_radiated_noise(speed(kt), NavigationMode::Normal).get();
        let silent = own_radiated_noise(speed(kt), NavigationMode::Silent).get();
        prop_assert!((silent - 0.35 * normal).abs() < 1e-5);
    }

    // FR-007 AC-028: 速力（絶対値）が上がるほど大きく、単調非減少
    #[test]
    fn own_noise_is_monotone_in_speed(a in 0.0f32..30.0, b in 0.0f32..30.0) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let nl = own_radiated_noise(speed(lo), NavigationMode::Normal).get();
        let nh = own_radiated_noise(speed(hi), NavigationMode::Normal).get();
        prop_assert!(nl <= nh + 1e-6);
    }
}

// ---- F-02 evaluate_detection: 全ペア網羅（All-Pairs） ----------------------
//
// 因子: 聞き手の ListenerPreset（4）× 層（同じ側 / 層を挟む）× 死角（なし / 外 / 中）× 陰（なし / あり）
// 行: (preset, layer, baffle, masking)。baffle: 0=なし 1=外 2=中、layer: 0=同じ側 1=挟む、masking: 0=なし 1=あり
// 12 行 + 追加 5 行の 17 行で、因子の全ペア（preset×layer 8、preset×baffle 12、preset×masking 8、layer×baffle 6、
// layer×masking 4、baffle×masking 6）を覆う（被覆は手元の script で全ペアを数えて確認済み）。
const ALL_PAIRS_FACTORS: [(usize, usize, usize, usize); 12] = [
    (0, 0, 0, 0),
    (1, 0, 1, 0),
    (2, 0, 2, 0),
    (3, 0, 0, 1),
    (0, 1, 1, 1),
    (1, 1, 2, 1),
    (2, 1, 0, 0),
    (3, 1, 1, 0),
    (0, 0, 2, 1),
    (1, 0, 0, 1),
    (2, 0, 1, 1),
    (3, 0, 2, 0),
];

// 上の 12 行で欠けるペアを覆う追加行
const EXTRA_ROWS: [(usize, usize, usize, usize); 5] = [
    (0, 1, 2, 0),
    (1, 1, 0, 1),
    (3, 1, 2, 1),
    (2, 1, 1, 0),
    (0, 1, 0, 0),
];

const PRESETS: [ListenerPreset; 4] = [
    ListenerPreset::OwnSonar,
    ListenerPreset::EnemySubmarine,
    ListenerPreset::EnemySurfaceShip,
    ListenerPreset::EnemyHelicopter,
];

// しきい値（設計 4.2）。PRESETS と同じ並び
const THRESHOLDS: [f32; 4] = [0.015, 0.020, 0.025, 0.030];

// 聞き手は原点・深度 100 m・針路 0°（北向き）。層は深度 150 m、強さ 0.5。音源の雑音は 1.0。
// 死角: 中 = 真後ろ（南）1 000 m、外 = 前方（北）1 000 m、なし = 前方で死角の部品を持たない。
// 層: 同じ側 = 音源の深度 120 m、挟む = 200 m。陰: 音源の 100 m 東に雑音 1.0 の雑音源。
fn build_pair_case(
    preset: usize,
    layer: usize,
    baffle_kind: usize,
    masking: usize,
) -> (Listener, SoundSource, Environment) {
    let rear = if baffle_kind == 0 {
        None
    } else {
        Some(baffle(30.0, 1500.0))
    };
    let lis = listener(PRESETS[preset], pos(0.0, 0.0, 100.0), 0.0, rear);
    let north = if baffle_kind == 2 { -1000.0 } else { 1000.0 };
    let depth = if layer == 0 { 120.0 } else { 200.0 };
    let src = source(SourceKind::Submarine, pos(0.0, north, depth), 1.0);
    let maskers = if masking == 1 {
        vec![(pos(100.0, north, depth), 1.0)]
    } else {
        vec![]
    };
    (
        lis,
        src,
        env(Some((150.0, 0.5)), maskers, DetectionState::NotDetected),
    )
}

// FR-011 AC-035・FR-017〜FR-020（AC-046〜AC-049）: 全ペアの各行で内訳と判定が規則と整合する
#[test]
fn all_pairs_rows_report_factors_and_consistent_verdict() {
    for (i, &(p, l, b, m)) in ALL_PAIRS_FACTORS
        .iter()
        .chain(EXTRA_ROWS.iter())
        .enumerate()
    {
        let (lis, src, environment) = build_pair_case(p, l, b, m);
        let bd = judge(&lis, &src, &environment);

        let want_layer = if l == 0 {
            LayerRelation::SameSide
        } else {
            LayerRelation::Separated
        };
        let want_baffle = match b {
            0 => BaffleRelation::NoBaffle,
            1 => BaffleRelation::Outside,
            _ => BaffleRelation::Inside,
        };
        let want_mask = if m == 0 {
            Masking::Clear
        } else {
            Masking::Masked
        };
        assert_eq!(bd.layer, want_layer, "行 {i}: 層");
        assert_eq!(bd.baffle, want_baffle, "行 {i}: 死角");
        assert_eq!(bd.masking, want_mask, "行 {i}: 陰");

        // 規則 6: 死角の中なら探知しない。それ以外は signal ≥ required で探知する
        match bd.verdict {
            DetectionVerdict::NotDetected(NotDetectedReason::InsideBaffle) => {
                assert_eq!(bd.baffle, BaffleRelation::Inside, "行 {i}");
            }
            DetectionVerdict::Detected => {
                assert_ne!(bd.baffle, BaffleRelation::Inside, "行 {i}");
                assert!(bd.signal.get() >= bd.required.get(), "行 {i}");
            }
            DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold) => {
                assert!(bd.signal.get() < bd.required.get(), "行 {i}");
            }
            DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration) => {
                panic!("行 {i}: 組み立てた入力は判定の対象の内にある");
            }
        }
    }
}

// FR-017 AC-046: しきい値は ListenerPreset ごとに 0.015 / 0.020 / 0.025 / 0.030（required = しきい値 + 周囲の雑音）
#[test]
fn required_matches_threshold_of_each_preset() {
    for (i, preset) in PRESETS.iter().enumerate() {
        let lis = listener(*preset, pos(0.0, 0.0, 100.0), 0.0, None);
        let s = source(SourceKind::Submarine, pos(0.0, 800.0, 100.0), 1.0);
        let bd = judge(&lis, &s, &default_env());
        assert!(
            (bd.required.get() - (THRESHOLDS[i] + AMBIENT)).abs() < 1e-6,
            "{preset:?}"
        );
    }
}

// ---- F-02 判定の規則 -------------------------------------------------------

// FR-011 AC-035 規則 3: 減衰の式 noise / (1 + (d / 1500)^2)。層も陰も無い組で signal が式と一致する
#[test]
fn signal_follows_distance_attenuation_formula() {
    let s = source(SourceKind::Submarine, pos(0.0, 3000.0, 100.0), 0.8);
    let bd = judge(&sub_listener_at_origin(), &s, &default_env());
    assert!((bd.signal.get() - expected_signal(0.8, 3000.0)).abs() < 1e-5);
}

// FR-017 AC-046（設計 4.2 の表）: 対戦相手の NPC（潜水艦）が聞き手、雑音 1.0、層なし。探知の境界は約 8 500 m
// 境界値: 8 500 m は探知、8 600 m は探知しない（式の計算値 約 8 529 m を挟む）
#[test]
fn detection_range_boundary_for_full_noise_submarine_listener() {
    let lis = sub_listener_at_origin();
    let inside = source(SourceKind::Submarine, pos(0.0, 8500.0, 100.0), 1.0);
    let outside = source(SourceKind::Submarine, pos(0.0, 8600.0, 100.0), 1.0);
    assert_eq!(
        judge(&lis, &inside, &default_env()).verdict,
        DetectionVerdict::Detected
    );
    assert_eq!(
        judge(&lis, &outside, &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
    );
}

// FR-017 AC-046: 雑音 0.018（静粛 0 kt 相当）は、近くでも探知されない（required 0.03 を下回る）
#[test]
fn quiet_idle_source_is_never_detected() {
    let s = source(SourceKind::Submarine, pos(0.0, 10.0, 100.0), 0.018);
    assert_eq!(
        judge(&sub_listener_at_origin(), &s, &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
    );
}

// FR-011 AC-035 規則 1: 距離の境界。10 000 m は判定の対象（以内）、10 001 m は対象外
#[test]
fn consideration_range_boundary() {
    let lis = listener(ListenerPreset::OwnSonar, pos(0.0, 0.0, 100.0), 0.0, None);
    let at_edge = source(SourceKind::Submarine, pos(0.0, 10_000.0, 100.0), 1.0);
    let beyond = source(SourceKind::Submarine, pos(0.0, 10_001.0, 100.0), 1.0);
    assert_ne!(
        judge(&lis, &at_edge, &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration)
    );
    assert_eq!(
        judge(&lis, &beyond, &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration)
    );
}

// FR-017 AC-048 規則 2: 死角の角度の境界。真後ろ（南）から半角 30° 以内は死角の中、30° を超えると外
#[test]
fn baffle_half_angle_boundary() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 100.0),
        0.0,
        Some(baffle(30.0, 1500.0)),
    );
    let at = |deg: f32| {
        let r = deg.to_radians();
        source(
            SourceKind::Submarine,
            pos(-1000.0 * r.sin(), -1000.0 * r.cos(), 100.0),
            1.0,
        )
    };
    assert_eq!(
        judge(&lis, &at(29.9), &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::InsideBaffle)
    );
    assert_eq!(
        judge(&lis, &at(30.1), &default_env()).baffle,
        BaffleRelation::Outside
    );
    assert_ne!(
        judge(&lis, &at(30.1), &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::InsideBaffle)
    );
}

// FR-017 AC-048: 死角の最大距離の境界。1 500 m 以内は死角の中、超えると外（角度は死角の中）
#[test]
fn baffle_max_distance_boundary() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 100.0),
        0.0,
        Some(baffle(30.0, 1500.0)),
    );
    let near = source(SourceKind::Submarine, pos(0.0, -1499.9, 100.0), 1.0);
    let far = source(SourceKind::Submarine, pos(0.0, -1500.1, 100.0), 1.0);
    assert_eq!(
        judge(&lis, &near, &default_env()).baffle,
        BaffleRelation::Inside
    );
    assert_eq!(
        judge(&lis, &far, &default_env()).baffle,
        BaffleRelation::Outside
    );
}

// FR-017 AC-048: 死角の中は、ほかの条件にかかわらず探知しない（雑音が最大でも）
#[test]
fn inside_baffle_is_never_detected_even_at_full_noise() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 100.0),
        0.0,
        Some(baffle(30.0, 1500.0)),
    );
    let s = source(SourceKind::Submarine, pos(0.0, -300.0, 100.0), 1.0);
    assert_eq!(
        judge(&lis, &s, &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::InsideBaffle)
    );
}

// FR-017 AC-048: 死角を持たない聞き手は、真後ろの音源でも NoBaffle で、探知しうる
#[test]
fn listener_without_baffle_hears_behind() {
    let s = source(SourceKind::Submarine, pos(0.0, -300.0, 100.0), 1.0);
    let bd = judge(&sub_listener_at_origin(), &s, &default_env());
    assert_eq!(bd.baffle, BaffleRelation::NoBaffle);
    assert_eq!(bd.verdict, DetectionVerdict::Detected);
}

// FR-017 AC-048 設計 2.1.3 の d = 0: 死角は方向が定まらないため Outside とし、通常どおり判定する
#[test]
fn zero_distance_is_outside_baffle_and_still_judged() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 100.0),
        0.0,
        Some(baffle(30.0, 1500.0)),
    );
    let s = source(SourceKind::Submarine, pos(0.0, 0.0, 100.0), 1.0);
    let bd = judge(&lis, &s, &default_env());
    assert_eq!(bd.baffle, BaffleRelation::Outside);
    assert!((bd.signal.get() - 1.0).abs() < 1e-6);
}

// FR-018 AC-047 規則 4: 層を挟むと signal に (1 − strength) を掛ける。strength 1 で完全に遮る
// （聞き手と音源の深度差を同じにして、距離の測り方（水平か 3 次元か）に依らず比べる）
#[test]
fn full_thermocline_strength_blocks_separated_pair() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 140.0),
        0.0,
        None,
    );
    let s = source(SourceKind::Submarine, pos(0.0, 500.0, 180.0), 1.0);
    let bd = judge(
        &lis,
        &s,
        &env(Some((150.0, 1.0)), vec![], DetectionState::NotDetected),
    );
    assert_eq!(bd.layer, LayerRelation::Separated);
    assert_eq!(bd.signal.get(), 0.0);
    assert!(matches!(
        bd.verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
    ));
}

// FR-018 AC-047: 強さ 0.5 のとき、層を挟む組の signal は同じ側の組の半分
#[test]
fn separated_layer_halves_signal_at_strength_half() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 140.0),
        0.0,
        None,
    );
    let thermo = env(Some((150.0, 0.5)), vec![], DetectionState::NotDetected);
    let same = judge(
        &lis,
        &source(SourceKind::Submarine, pos(0.0, 800.0, 100.0), 1.0),
        &thermo,
    );
    let sep = judge(
        &lis,
        &source(SourceKind::Submarine, pos(0.0, 800.0, 180.0), 1.0),
        &thermo,
    );
    assert_eq!(same.layer, LayerRelation::SameSide);
    assert_eq!(sep.layer, LayerRelation::Separated);
    assert!((sep.signal.get() - 0.5 * same.signal.get()).abs() < 1e-6);
}

// FR-018 AC-047 規則 4: 層を挟まないとき、強さは signal に効かない（強さ 1.0 でも同じ側なら減衰しない）
#[test]
fn same_side_ignores_strength() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 50.0),
        0.0,
        None,
    );
    let s = source(SourceKind::Submarine, pos(0.0, 800.0, 60.0), 1.0);
    let with_layer = judge(
        &lis,
        &s,
        &env(Some((150.0, 1.0)), vec![], DetectionState::NotDetected),
    );
    let none = judge(&lis, &s, &default_env());
    assert_eq!(with_layer.signal, none.signal);
}

// FR-018 AC-047: 層の情報が無い海域は strength 0 とみなし、同じ側として扱う
#[test]
fn no_layer_information_is_same_side() {
    let lis = listener(
        ListenerPreset::EnemySubmarine,
        pos(0.0, 0.0, 50.0),
        0.0,
        None,
    );
    let s = source(SourceKind::Submarine, pos(0.0, 800.0, 300.0), 1.0);
    assert_eq!(
        judge(&lis, &s, &default_env()).layer,
        LayerRelation::SameSide
    );
}

// FR-019 AC-049 規則 5: 陰。音源から 600 m 以内の雑音源だけが足し分になる
// 境界値: 600.1 m は陰に入らず required は変わらない。599 m は足し分が小さいので Masked にはならないが required は増える
#[test]
fn masking_range_boundary() {
    let lis = sub_listener_at_origin();
    let s = source(SourceKind::Submarine, pos(0.0, 2000.0, 100.0), 0.5);
    let plain = judge(&lis, &s, &default_env());
    let out = judge(
        &lis,
        &s,
        &env(
            None,
            vec![(pos(0.0, 2600.1, 100.0), 1.0)],
            DetectionState::NotDetected,
        ),
    );
    let inn = judge(
        &lis,
        &s,
        &env(
            None,
            vec![(pos(0.0, 2599.0, 100.0), 1.0)],
            DetectionState::NotDetected,
        ),
    );
    assert_eq!(out.required, plain.required);
    assert_eq!(out.masking, Masking::Clear);
    assert!(inn.required.get() > plain.required.get());
    assert_eq!(inn.masking, Masking::Clear); // 足し分 約 0.0008 は MASKED_ENTER 0.02 未満
}

// FR-019 AC-049 規則 5: 足し分が 0.02 以上で Masked。足し分の合計は複数の雑音源で足し合わされる
#[test]
fn masking_sums_over_multiple_maskers() {
    let lis = sub_listener_at_origin();
    let s = source(SourceKind::Submarine, pos(0.0, 2000.0, 100.0), 0.5);
    let two = judge(
        &lis,
        &s,
        &env(
            None,
            vec![
                (pos(100.0, 2000.0, 100.0), 0.2),
                (pos(-100.0, 2000.0, 100.0), 0.2),
            ],
            DetectionState::NotDetected,
        ),
    );
    // 各 0.2 × 0.5 × (1 − 100/600) ≒ 0.0833 なので 2 つで 0.1667（0.02 以上）
    assert_eq!(two.masking, Masking::Masked);
    let sum = 2.0 * 0.2 * 0.5 * (1.0 - 100.0 / 600.0);
    assert!((two.required.get() - (0.020 + AMBIENT + sum)).abs() < 1e-5);
}

proptest! {
    // FR-019 AC-049 規則 5: 足し分 = n_m × 0.5 × (1 − d_m / 600)。0.02 以上なら Masked（境界の近くは浮動小数の誤差で除く）
    #[test]
    fn masked_iff_masker_sum_reaches_masked_enter(d_m in 0.0f32..600.0, n_m in 0.0f32..=1.0) {
        let add = n_m * 0.5 * (1.0 - d_m / 600.0);
        prop_assume!((add - 0.02).abs() > 1e-3);
        let s = source(SourceKind::Submarine, pos(0.0, 2000.0, 100.0), 0.5);
        let e = env(None, vec![(pos(0.0, 2000.0 - d_m, 100.0), n_m)], DetectionState::NotDetected);
        let bd = judge(&sub_listener_at_origin(), &s, &e);
        let expected = if add >= 0.02 { Masking::Masked } else { Masking::Clear };
        prop_assert_eq!(bd.masking, expected);
    }
}

// FR-019 AC-049: 陰が入ると required が増える（required = しきい値 + 周囲の雑音 + 陰の合計）
#[test]
fn masking_raises_required_threshold() {
    let s = source(SourceKind::Submarine, pos(0.0, 2000.0, 100.0), 0.5);
    let plain = judge(&sub_listener_at_origin(), &s, &default_env());
    let masked = judge(
        &sub_listener_at_origin(),
        &s,
        &env(
            None,
            vec![(pos(0.0, 2100.0, 100.0), 1.0)],
            DetectionState::NotDetected,
        ),
    );
    assert!(masked.required.get() > plain.required.get());
    assert!((plain.required.get() - (0.020 + AMBIENT)).abs() < 1e-6);
}

// FR-011 AC-035 規則 6: required の基本値 = しきい値 + 周囲の雑音（陰なし）
#[test]
fn required_is_threshold_plus_ambient_without_masking() {
    let s = source(SourceKind::Submarine, pos(0.0, 800.0, 100.0), 1.0);
    let bd = judge(&sub_listener_at_origin(), &s, &default_env());
    assert!((bd.required.get() - 0.03).abs() < 1e-6);
}

// FR-011 AC-035 規則 7 履歴: 直前に探知中の組は signal ≥ required × 0.8 の間は探知中のまま。
// 前の状態が未探知なら signal ≥ required でだけ探知する
#[test]
fn hysteresis_boundary_examples() {
    let lis = sub_listener_at_origin();
    // 雑音 1.0 で required 0.03: 距離 8 600 m の signal は約 0.0287（< 0.03 かつ ≥ 0.024）
    let s = source(SourceKind::Submarine, pos(0.0, 8600.0, 100.0), 1.0);
    let was = judge(&lis, &s, &env(None, vec![], DetectionState::Detected));
    let was_not = judge(&lis, &s, &default_env());
    assert_eq!(was.verdict, DetectionVerdict::Detected);
    assert_eq!(
        was_not.verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
    );
    // 距離 9 800 m の signal は約 0.0229（< 0.024）。探知中だった組でも失う
    let far = source(SourceKind::Submarine, pos(0.0, 9800.0, 100.0), 1.0);
    assert_eq!(
        judge(&lis, &far, &env(None, vec![], DetectionState::Detected)).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
    );
}

proptest! {
    // FR-011 AC-035 規則 7: 履歴の有無による判定の違い（境界の近くは浮動小数の誤差で除く）
    #[test]
    fn hysteresis_keeps_detection_only_above_loss_ratio(d in 500.0f32..9000.0, n in 0.02f32..1.0) {
        let lis = sub_listener_at_origin();
        let s = source(SourceKind::Submarine, pos(0.0, d, 100.0), n);
        let was = judge(&lis, &s, &env(None, vec![], DetectionState::Detected));
        let was_not = judge(&lis, &s, &env(None, vec![], DetectionState::NotDetected));
        let (sig, req) = (was.signal.get(), was.required.get());
        prop_assume!((sig - req).abs() > 1e-4 && (sig - 0.8 * req).abs() > 1e-4);
        prop_assert_eq!(was_not.verdict == DetectionVerdict::Detected, sig >= req);
        prop_assert_eq!(was.verdict == DetectionVerdict::Detected, sig >= 0.8 * req);
    }

    // FR-011 AC-035 単調性: ほかが同じなら雑音が大きいほど探知されやすい
    #[test]
    fn detection_is_monotone_in_noise(d in 100.0f32..9000.0, a in 0.0f32..=1.0, b in 0.0f32..=1.0) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let lis = sub_listener_at_origin();
        let v_lo = judge(&lis, &source(SourceKind::Submarine, pos(0.0, d, 100.0), lo), &default_env()).verdict;
        let v_hi = judge(&lis, &source(SourceKind::Submarine, pos(0.0, d, 100.0), hi), &default_env()).verdict;
        if v_lo == DetectionVerdict::Detected {
            prop_assert_eq!(v_hi, DetectionVerdict::Detected);
        }
    }

    // FR-011 AC-035 単調性: ほかが同じなら距離が小さいほど探知されやすい
    #[test]
    fn detection_is_monotone_in_distance(n in 0.02f32..=1.0, a in 100.0f32..9000.0, b in 100.0f32..9000.0) {
        let (near, far) = if a <= b { (a, b) } else { (b, a) };
        let lis = sub_listener_at_origin();
        let v_far = judge(&lis, &source(SourceKind::Submarine, pos(0.0, far, 100.0), n), &default_env()).verdict;
        let v_near = judge(&lis, &source(SourceKind::Submarine, pos(0.0, near, 100.0), n), &default_env()).verdict;
        if v_far == DetectionVerdict::Detected {
            prop_assert_eq!(v_near, DetectionVerdict::Detected);
        }
    }

    // FR-018 AC-047 単調性: strength が大きいほど層を挟んだ組の signal は小さい
    #[test]
    fn separated_signal_is_monotone_in_strength(s1 in 0.0f32..=1.0, s2 in 0.0f32..=1.0) {
        let (weak, strong) = if s1 <= s2 { (s1, s2) } else { (s2, s1) };
        let lis = listener(ListenerPreset::EnemySubmarine, pos(0.0, 0.0, 140.0), 0.0, None);
        let s = source(SourceKind::Submarine, pos(0.0, 800.0, 180.0), 1.0);
        let w = judge(&lis, &s, &env(Some((150.0, weak)), vec![], DetectionState::NotDetected));
        let st = judge(&lis, &s, &env(Some((150.0, strong)), vec![], DetectionState::NotDetected));
        prop_assert!(st.signal.get() <= w.signal.get() + 1e-6);
    }

    // FR-011 AC-035: signal は 0 以上 1 以下（SignalLevel の型の制約）、required は 0 より大きい
    #[test]
    fn signal_and_required_stay_in_range(d in 0.0f32..10_000.0, n in 0.0f32..=1.0, strength in 0.0f32..=1.0) {
        let lis = listener(ListenerPreset::OwnSonar, pos(0.0, 0.0, 140.0), 0.0, None);
        let s = source(SourceKind::Submarine, pos(0.0, d, 180.0), n);
        let bd = judge(&lis, &s, &env(Some((150.0, strength)), vec![], DetectionState::NotDetected));
        prop_assert!((0.0..=1.0).contains(&bd.signal.get()));
        prop_assert!(bd.required.get() > 0.0 && bd.required.get() <= 1.0);
    }
}

// 設計 4.2 の目安（通常 5 kt、雑音 0.104 の探知距離は約 2 400 m。式では約 2 356 m）: 式の値の内側は探知、外側は探知しない
// FR-017 AC-046
#[test]
fn normal_5kt_range_follows_formula_not_rounded_table() {
    let lis = sub_listener_at_origin();
    let n = own_radiated_noise(speed(5.0), NavigationMode::Normal).get();
    let inside = SoundSource::new(SourceKind::Submarine, pos(0.0, 2300.0, 100.0), noise(n));
    let outside = SoundSource::new(SourceKind::Submarine, pos(0.0, 2450.0, 100.0), noise(n));
    assert_eq!(
        judge(&lis, &inside, &default_env()).verdict,
        DetectionVerdict::Detected
    );
    assert_eq!(
        judge(&lis, &outside, &default_env()).verdict,
        DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
    );
}

// ---- 照会 Q-03 active_echo_candidates（AC-043、FR-015） ---------------------
// harness: DetectionHarness::active_probe(kind, at, thermo: Option<Thermocline>) -> Self
//   （自艦のソナーの聞き手を原点・深度 100 m に置き、音源 1 つを `at` に置く）
//   echo_candidates() -> Vec<EchoCandidate>

fn candidates(kind: SourceKind, north: f32, depth: f32, thermo: Option<(f32, f32)>) -> usize {
    DetectionHarness::active_probe(
        kind,
        pos(0.0, north, depth),
        thermo.map(|(d, s)| {
            Thermocline::new(Depth::new(f(d)).unwrap(), LayerStrength::new(f(s)).unwrap())
        }),
    )
    .echo_candidates()
    .len()
}

// FR-015 AC-043 境界値: 3 000 m 以内は候補、超えると候補にならない
#[test]
fn echo_candidate_range_boundary_is_3000m() {
    assert_eq!(candidates(SourceKind::Submarine, 2990.0, 100.0, None), 1);
    assert_eq!(candidates(SourceKind::Submarine, 3010.0, 100.0, None), 0);
}

// FR-015 AC-043: 反響を返す種別は 潜水艦・水上艦・民間船・氷山。返さないのは ヘリ・魚雷・デコイ
#[test]
fn echo_candidate_kinds() {
    for k in [
        SourceKind::Submarine,
        SourceKind::SurfaceShip,
        SourceKind::MerchantShip,
        SourceKind::Iceberg,
    ] {
        assert_eq!(candidates(k, 1000.0, 100.0, None), 1, "{k:?}");
    }
    for k in [
        SourceKind::Helicopter,
        SourceKind::Torpedo,
        SourceKind::Decoy,
    ] {
        assert_eq!(candidates(k, 1000.0, 100.0, None), 0, "{k:?}");
    }
}

// FR-015 AC-043 FR-018: 層を挟む場合は ACTIVE_RANGE × (1 − 0.5 × strength) に縮める。強さ 1.0 で 1 500 m、0.5 で 2 250 m
#[test]
fn echo_candidate_range_shrinks_across_layer() {
    // 聞き手 100 m、層 150 m、音源 200 m（層を挟む）
    assert_eq!(
        candidates(SourceKind::Submarine, 1400.0, 200.0, Some((150.0, 1.0))),
        1
    );
    assert_eq!(
        candidates(SourceKind::Submarine, 1600.0, 200.0, Some((150.0, 1.0))),
        0
    );
    assert_eq!(
        candidates(SourceKind::Submarine, 2200.0, 200.0, Some((150.0, 0.5))),
        1
    );
    assert_eq!(
        candidates(SourceKind::Submarine, 2300.0, 200.0, Some((150.0, 0.5))),
        0
    );
    // 同じ側（音源 120 m）では縮まない
    assert_eq!(
        candidates(SourceKind::Submarine, 2900.0, 120.0, Some((150.0, 1.0))),
        1
    );
}

// FR-015 AC-043 規則: 能動の反響には死角を適用しない（聞き手の真後ろでも候補になる）
#[test]
fn echo_candidate_ignores_baffle() {
    assert_eq!(candidates(SourceKind::Submarine, -1000.0, 100.0, None), 1);
}

// SE-11 Q-03: 入力の実体が無いとき空の一覧（パニックしない）
#[test]
fn echo_candidates_for_missing_listener_is_empty() {
    assert!(
        DetectionHarness::empty()
            .echo_candidates_of_missing_listener()
            .is_empty()
    );
}

// ---- S-01 detection_system の出来事（AC-085、AC-087、AC-102） ---------------
// harness API（実装が出す）:
//   DetectionHarness::own_listens(source_at: Position, source_noise: NoiseLevel) -> Self   // 自艦の聞き手が 1 つの音源を聞く
//   DetectionHarness::enemy_listens_to_own(own_at: Position, own_noise: NoiseLevel) -> Self // 敵潜の聞き手（死角つき）が自艦を聞く
//   DetectionHarness::empty() / with_listener_missing_component()
//   step(&mut self, MissionClock) -> Vec<DetectionEvent>
//   listener() -> Entity / source() -> Entity / set_source_position(Position) / add_masker(Position, NoiseLevel) / remove_masker()
//   breakdown() -> Option<DetectionBreakdown>（Q-01）/ active_probe / echo_candidates

fn count(ev: &[DetectionEvent], pred: impl Fn(&DetectionEvent) -> bool) -> usize {
    ev.iter().filter(|e| pred(e)).count()
}

// FR-011 AC-035 設計 2.1.4: 組が探知中になったときだけ SourceDetected を出す（同じ状態が続く間は出さない）
#[test]
fn source_detected_once_on_transition_only() {
    let mut h = DetectionHarness::own_listens(pos(0.0, 1000.0, 100.0), noise(1.0));
    let ev1 = h.step(run(0.1));
    let ev2 = h.step(run(0.1));
    assert_eq!(
        count(&ev1, |e| matches!(e, DetectionEvent::SourceDetected { .. })),
        1
    );
    assert_eq!(
        count(&ev2, |e| matches!(e, DetectionEvent::SourceDetected { .. })),
        0
    );
}

// FR-011 設計 2.1.4: 出来事は聞き手と音源の実体と、聞き手から見た方位を載せる（距離は型に無い。RL-03）
#[test]
fn source_detected_carries_entities_and_bearing() {
    // 音源が真東（方位 90°）
    let mut h = DetectionHarness::own_listens(pos(1000.0, 0.0, 100.0), noise(1.0));
    let ev = h.step(run(0.1));
    let found = ev.iter().any(|e| match e {
        DetectionEvent::SourceDetected {
            listener,
            source,
            bearing,
        } => {
            *listener == h.listener() && *source == h.source() && (bearing.get() - 90.0).abs() < 0.5
        }
        _ => false,
    });
    assert!(found, "{ev:?}");
}

// FR-011: 探知中の組が範囲の外へ出たら SourceLost を 1 件出す
#[test]
fn source_lost_when_leaving_range() {
    let mut h = DetectionHarness::own_listens(pos(0.0, 1000.0, 100.0), noise(1.0));
    let _ = h.step(run(0.1));
    // OwnSonar は required 0.025、履歴の境界 0.02。9 900 m の signal は約 0.0224 で探知が残るため、
    // 判定の対象外（10 000 m 超。規則 1）になる 10 500 m に動かす（acoustics-sonar.md 2.1.3 規則 1・7）
    h.set_source_position(pos(0.0, 10_500.0, 100.0));
    let ev = h.step(run(0.1));
    assert_eq!(
        count(&ev, |e| matches!(e, DetectionEvent::SourceLost { .. })),
        1
    );
    assert_eq!(
        count(&ev, |e| matches!(e, DetectionEvent::SourceDetected { .. })),
        0
    );
}

// FR-015 AC-085 の材料: 聞き手が対戦相手の NPC で音源が自艦の SourceDetected は、聞き手を NPC の実体として出る
#[test]
fn npc_hearing_own_ship_emits_source_detected_for_npc_listener() {
    let mut h = DetectionHarness::enemy_listens_to_own(pos(0.0, 1000.0, 100.0), noise(1.0));
    let ev = h.step(run(0.1));
    assert!(ev.iter().any(|e| matches!(
        e,
        DetectionEvent::SourceDetected { listener, source, .. } if *listener == h.listener() && *source == h.source()
    )));
}

// AC-087 設計 2.1.4: 音源が死角に入る・出るときだけ SourceEnteredBaffle / SourceLeftBaffle を出す。
// 出入りには履歴があり、角度 +3°・距離 +10 % の余裕の内側では出ない。余裕を超えて外れたら出る
#[test]
fn baffle_enter_and_leave_use_hysteresis_margin() {
    // 敵潜の聞き手は原点・北向き・死角 半角 30°、最大距離 1 500 m
    let at = |deg: f32, dist: f32| {
        let r = deg.to_radians();
        pos(-dist * r.sin(), -dist * r.cos(), 100.0)
    };
    let mut h = DetectionHarness::enemy_listens_to_own(at(0.0, 1000.0), noise(1.0));
    let ev = h.step(run(0.1));
    assert_eq!(
        count(&ev, |e| matches!(
            e,
            DetectionEvent::SourceEnteredBaffle { .. }
        )),
        1
    );

    // 余裕の内側（角度 32°、距離 1 550 m）: まだ死角の中のまま
    h.set_source_position(at(32.0, 1550.0));
    assert_eq!(
        count(&h.step(run(0.1)), |e| matches!(
            e,
            DetectionEvent::SourceLeftBaffle { .. }
        )),
        0
    );

    // 余裕を超える（角度 35°、距離 1 700 m）: 出る
    h.set_source_position(at(35.0, 1700.0));
    assert_eq!(
        count(&h.step(run(0.1)), |e| matches!(
            e,
            DetectionEvent::SourceLeftBaffle { .. }
        )),
        1
    );
}

// AC-049 設計 2.1.4: 雑音源の陰に入ったとき SourceMasked、出たとき SourceUnmasked
#[test]
fn masked_and_unmasked_events() {
    let mut h = DetectionHarness::own_listens(pos(0.0, 2000.0, 100.0), noise(0.5));
    let _ = h.step(run(0.1));
    h.add_masker(pos(100.0, 2000.0, 100.0), noise(1.0));
    assert_eq!(
        count(&h.step(run(0.1)), |e| matches!(
            e,
            DetectionEvent::SourceMasked { .. }
        )),
        1
    );
    h.remove_masker();
    assert_eq!(
        count(&h.step(run(0.1)), |e| matches!(
            e,
            DetectionEvent::SourceUnmasked { .. }
        )),
        1
    );
}

// AC-102 設計 1.1 INV-14: 「止まっている」フレームでは判定もタイマーも動かない。出来事も出ない
#[test]
fn paused_frames_do_not_judge_or_emit() {
    let mut h = DetectionHarness::own_listens(pos(0.0, 1000.0, 100.0), noise(1.0));
    let before = h.breakdown();
    for _ in 0..100 {
        assert!(h.step(MissionClock::Stopped).is_empty());
    }
    assert_eq!(h.breakdown(), before);
    // 再開した最初のフレームで判定が進む
    let ev = h.step(run(0.1));
    assert_eq!(
        count(&ev, |e| matches!(e, DetectionEvent::SourceDetected { .. })),
        1
    );
}

// 設計 2.1.4 SE-11: 部品の欠けた実体は、その組を飛ばして続ける（パニックしない）
#[test]
fn entity_missing_component_is_skipped_without_panic() {
    let mut h = DetectionHarness::with_listener_missing_component();
    let ev = h.step(run(0.1));
    assert!(
        !ev.iter()
            .any(|e| matches!(e, DetectionEvent::SourceDetected { .. }))
    );
}

// 設計 2.1.5 Q-01: 組が無いとき breakdown は None（ダミーの内訳を返さない）
#[test]
fn breakdown_for_unknown_pair_is_none() {
    assert!(DetectionHarness::empty().breakdown().is_none());
}

// 設計 2.1.4: 聞き手自身の組は判定しない（自艦の聞き手が自艦の音源を探知しない）
#[test]
fn listener_does_not_detect_itself() {
    let mut h = DetectionHarness::own_listener_with_own_source_only();
    let ev = h.step(run(0.1));
    assert!(ev.is_empty());
}

// 設計 2.1.6 片付け: 片付けのあとに準備しても、前の組の状態を引き継がない（AC-068）
#[test]
fn teardown_clears_pair_state() {
    let mut h = DetectionHarness::own_listens(pos(0.0, 1000.0, 100.0), noise(1.0));
    let _ = h.step(run(0.1));
    h.teardown_and_prepare();
    assert!(h.breakdown().is_none());
}
