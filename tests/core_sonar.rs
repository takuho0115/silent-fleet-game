// C-07 ソナーと目標運動解析のテスト。出典: docs/detailed-design/acoustics-sonar.md 2.2（R-01、TrackedTargets、推定、出来事、Q-05〜Q-07）、4.2
//
// 型定義（src/units.rs）の外にあり、implement が作るもの（名前は設計書のもの。最終形は実装で変えてよい。変えたら冒頭と use だけ直す）:
//   silent_fleet::sonar::{RecordedSonar, TargetKind, DetectionOrigin, TargetEstimate{position: Option<EstimatedPosition>,
//       course: Option<Heading>, speed: Option<EstimatedSpeed>}, EstimateConfidence（get() -> f32）, EstimatedSpeed}
//     RecordedSonar::{TargetAcquired{target: TargetId, bearing: Bearing, kind: TargetKind}, TargetLost{target, position: Option<EstimatedPosition>},
//       TorpedoInbound{bearing}, EstimateUpdated{target}, PingEmitted, EchoReturned{target, bearing, distance: Distance},
//       RearIlluminationJudged{target}}（Debug + PartialEq。TargetKind は Copy + PartialEq）
//   silent_fleet::acoustics::SourceKind
//   silent_fleet::testing::SonarHarness（ECS のハーネス。実装が `#[doc(hidden)] pub mod testing` で出す。自艦は原点・深度 100 m、
//     自艦の聞き手（OwnSonar）を持つ。呼ぶ関数の一覧は下の各テストの使用箇所。数値の引数は試験用）
//     new() / new_with_thermocline(strength: LayerStrength) / SourceHandle = ItemIndex（Copy + PartialEq の音源の目印。実体の番号ではない）
//     step(&mut self, MissionClock) -> Vec<RecordedSonar>
//     request_ping(&mut self)
//     detect_new_source(kind) -> SourceHandle   // 自艦の近く（500 m）に十分大きい雑音の音源を置き、時間 0 の 1 フレームで探知させる
//     detect_new_source_at(kind, distance: Distance) -> SourceHandle  // detect_new_source と同じで、北へ distance の位置
//     place_source_at(kind, distance: Distance, side: LayerSide) -> SourceHandle  // 北へ distance。side は層の同じ側 / 反対側。探知はさせない
//     active_echo_candidates(&self) -> Vec<SourceHandle>
//     place_candidate_at(kind, distance: Distance, bearing: Bearing) -> SourceHandle  // 雑音 0（パッシブで探知されない）。反響の候補になる位置
//     place_own_ship_inside_npc_baffle(distance: Distance)   // 対戦相手の NPC（敵潜、半角 30°・最大 1 500 m の死角）を自艦の真後ろ distance に置く
//     target_of(SourceHandle) -> Option<TargetId> / source_of(TargetId) -> Option<SourceHandle> / is_tracking(TargetId) -> Detection
//     tracked_count() -> Count / estimate_of(TargetId) -> Option<TargetEstimate> / confidence_of(TargetId) -> Option<EstimateConfidence>
//     lose_detection(SourceHandle) / lose_detection_with_events(SourceHandle) -> Vec<RecordedSonar> / redetect(SourceHandle)
//     remove_source(SourceHandle) / remove_own_ship() / teardown_and_prepare()
//     echo_and_target(kind, distance: Distance) -> SourceHandle  // 雑音 0 の音源に発信し、反響が戻るまで進める
//     echo_and_target_with_passive(kind, distance: Distance) -> SourceHandle  // 同上。パッシブでも探知される雑音
//     spawn_torpedo(hd(heading_error: HeadingDelta))  // 自艦の東 1 500 m。針路 = 自艦への方位 + heading_error、距離が縮まる向きに進む
//     observed_seconds(SourceHandle) -> Seconds は使わない（推定の経過は estimate_of で見る）

use proptest::prelude::*;
use silent_fleet::acoustics::SourceKind;
use silent_fleet::sonar::TargetKind;
use silent_fleet::testing::{LayerSide, RecordedSonar, SonarHarness};
use silent_fleet::units::{
    Bearing, Detection, Distance, Finite, FrameDeltaSeconds, HeadingDelta, LayerStrength,
    MissionClock, TargetId,
};

// 設計 4.2 の定数
const ACTIVE_RANGE: f32 = 3000.0;
const ECHO_HOLD: f32 = 10.0;
const FIRST_ESTIMATE_TIME: f32 = 20.0;
const FULL_ESTIMATE_TIME: f32 = 90.0;
const ESTIMATE_REPORT_INTERVAL: f32 = 30.0;
const IDENTIFICATION_TIME: f32 = 8.0;
const INBOUND_ANGLE: f32 = 25.0;
const MAX_TRACKED_TARGETS: usize = 32;

fn dm(meters: f32) -> Distance {
    Distance::new(Finite::new(meters).unwrap()).unwrap()
}

fn brg(deg: f32) -> Bearing {
    Bearing::wrap(Finite::new(deg).unwrap())
}

fn hd(deg: f32) -> HeadingDelta {
    HeadingDelta::wrap(Finite::new(deg).unwrap())
}

fn run(secs: f32) -> MissionClock {
    MissionClock::with_delta(FrameDeltaSeconds::new(Finite::new(secs).unwrap()).unwrap())
}

fn run_for(h: &mut SonarHarness, seconds: f32) -> Vec<RecordedSonar> {
    let mut all = vec![];
    let frames = (seconds / 0.1).round() as usize;
    for _ in 0..frames {
        all.extend(h.step(run(0.1)));
    }
    all
}

fn count_ping(ev: &[RecordedSonar]) -> usize {
    ev.iter()
        .filter(|e| matches!(e, RecordedSonar::PingEmitted))
        .count()
}

fn has_echo(ev: &[RecordedSonar]) -> bool {
    ev.iter()
        .any(|e| matches!(e, RecordedSonar::EchoReturned { .. }))
}

fn has_rear(ev: &[RecordedSonar]) -> bool {
    ev.iter()
        .any(|e| matches!(e, RecordedSonar::RearIlluminationJudged { .. }))
}

fn run_until_echo(h: &mut SonarHarness) -> Vec<RecordedSonar> {
    let mut all = vec![];
    for _ in 0..80 {
        let ev = h.step(run(0.1));
        let done = has_echo(&ev);
        all.extend(ev);
        if done {
            break;
        }
    }
    all
}

// ---- R-01 アクティブソナーの発信（AC-042、AC-043、AC-044、AC-045） -------------

// FR-015 AC-042: 発信は 1 回だけ。PingEmitted が 1 件出る（発信の要求に値は無い）
#[test]
fn one_ping_emits_one_ping_event() {
    let mut h = SonarHarness::new();
    h.request_ping();
    assert_eq!(count_ping(&h.step(run(0.0))), 1);
}

// FR-015 AC-043: 反響の遅れ = 2 × 距離 / 1500 m/s。1500 m の目標は 2 秒後に EchoReturned
#[test]
fn echo_returns_after_round_trip_delay() {
    let mut h = SonarHarness::new();
    h.place_candidate_at(SourceKind::Submarine, dm(1500.0), brg(0.0));
    h.request_ping();
    let mut seen = 0.0f32;
    let mut returned_at = None;
    for _ in 0..40 {
        let ev = h.step(run(0.1));
        seen += 0.1;
        if has_echo(&ev) {
            returned_at = Some(seen);
            break;
        }
    }
    let t = returned_at.expect("反響が戻る");
    assert!((t - 2.0).abs() < 0.11, "戻った時刻 {t}");
}

// FR-015 AC-043: 反響の戻りの時刻は距離に比例する（300 m は 0.4 秒、2 700 m は 3.6 秒）
#[test]
fn echo_delay_scales_with_distance() {
    for (d, want) in [(300.0f32, 0.4f32), (2700.0, 3.6)] {
        let mut h = SonarHarness::new();
        h.place_candidate_at(SourceKind::Submarine, dm(d), brg(0.0));
        h.request_ping();
        let mut seen = 0.0f32;
        let mut at = None;
        for _ in 0..60 {
            let ev = h.step(run(0.1));
            seen += 0.1;
            if has_echo(&ev) {
                at = Some(seen);
                break;
            }
        }
        assert!((at.expect("反響が戻る") - want).abs() < 0.11, "{d} m");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    // FR-015 AC-043: 反響の距離は真の距離に ±2 %、方位は ±1°。同じ目標の誤差は固定（毎回同じ偏り）
    #[test]
    fn echo_error_is_bounded_and_fixed_per_target(d in 300.0f32..2900.0, bearing in 0.0f32..360.0) {
        let mut h = SonarHarness::new();
        h.place_candidate_at(SourceKind::Submarine, dm(d), brg(bearing));
        let mut measured = vec![];
        for _ in 0..2 {
            h.request_ping();
            let ev = run_until_echo(&mut h);
            let echo = ev.iter().find_map(|e| match e {
                RecordedSonar::EchoReturned { bearing, distance, .. } => Some((bearing.get(), distance.get())),
                _ => None,
            });
            measured.push(echo.expect("反響が戻る"));
        }
        let (b0, d0) = measured[0];
        prop_assert!((d0 - d).abs() <= 0.02 * d + 0.01);
        let diff = (b0 - bearing).abs() % 360.0;
        prop_assert!(diff.min(360.0 - diff) <= 1.0 + 1e-3);
        prop_assert_eq!(measured[0].1, measured[1].1);
    }
}

// FR-015 AC-043 候補条件（All-Pairs）
// 因子: SourceKind（7 値）× 層（同じ側 / 層を挟む。強さ 1.0）× 距離（近い 1000 m / 遠い 3500 m）
// 14 行。i 行目は kind = i%7、layer = (i/7)%2、near = i%2 == 0。kind×layer の 14 組、kind×距離の 14 組、
// layer×距離の 4 組をすべて覆う（kind の周期 7 は奇数なので、各 kind が近い・遠いの両方に現れる）。
// 反響を返すのは Submarine / SurfaceShip / MerchantShip / Iceberg。Helicopter / Torpedo / Decoy は返さない。
const KIND_ORDER: [SourceKind; 7] = [
    SourceKind::Submarine,
    SourceKind::SurfaceShip,
    SourceKind::Helicopter,
    SourceKind::MerchantShip,
    SourceKind::Iceberg,
    SourceKind::Torpedo,
    SourceKind::Decoy,
];

fn returns_echo(kind: SourceKind) -> bool {
    matches!(
        kind,
        SourceKind::Submarine
            | SourceKind::SurfaceShip
            | SourceKind::MerchantShip
            | SourceKind::Iceberg
    )
}

// FR-015 AC-043（All-Pairs）
#[test]
fn echo_candidates_all_pairs() {
    for i in 0..14usize {
        let kind = KIND_ORDER[i % 7];
        let separated = (i / 7) % 2 == 1;
        let near = i % 2 == 0;
        let d = if near { 1000.0 } else { 3500.0 };
        let mut h = SonarHarness::new_with_thermocline(LayerStrength::from_const(1.0));
        h.place_source_at(
            kind,
            dm(d),
            if separated {
                LayerSide::Opposite
            } else {
                LayerSide::Same
            },
        );
        let expected = returns_echo(kind) && near;
        assert_eq!(
            !h.active_echo_candidates().is_empty(),
            expected,
            "行 {i}: kind={kind:?} separated={separated} near={near}"
        );
    }
}

// FR-015 AC-043 境界値: ACTIVE_RANGE 以内は候補、超えると対象外（同じ側の組）
#[test]
fn echo_range_boundary_same_side() {
    let mut inside = SonarHarness::new();
    inside.place_source_at(
        SourceKind::Submarine,
        dm(ACTIVE_RANGE - 0.5),
        LayerSide::Same,
    );
    assert_eq!(inside.active_echo_candidates().len(), 1);

    let mut outside = SonarHarness::new();
    outside.place_source_at(
        SourceKind::Submarine,
        dm(ACTIVE_RANGE + 0.5),
        LayerSide::Same,
    );
    assert!(outside.active_echo_candidates().is_empty());
}

// FR-015 AC-043: 層を挟む組は ACTIVE_RANGE × (1 − 0.5 × strength) に縮める（strength 1 で 1 500 m）
#[test]
fn echo_range_shrinks_across_thermocline() {
    let mut inside = SonarHarness::new_with_thermocline(LayerStrength::from_const(1.0));
    inside.place_source_at(SourceKind::Submarine, dm(1499.5), LayerSide::Opposite);
    assert_eq!(inside.active_echo_candidates().len(), 1);

    let mut outside = SonarHarness::new_with_thermocline(LayerStrength::from_const(1.0));
    outside.place_source_at(SourceKind::Submarine, dm(1500.5), LayerSide::Opposite);
    assert!(
        outside.active_echo_candidates().is_empty(),
        "境界の外側の音源は候補に入らない"
    );
}

// FR-015 AC-044: 死角は反響に適用しない。自艦が敵の死角の中にいても、反響の候補に入る
#[test]
fn baffle_does_not_block_active_echo() {
    let mut h = SonarHarness::new();
    h.place_own_ship_inside_npc_baffle(dm(1000.0));
    assert_eq!(h.active_echo_candidates().len(), 1);
}

// FR-015 AC-044 AC-045（背後からの照射の判定）: 自艦が死角の中にいる対戦相手の NPC があれば、反響の戻りと同時に
// RearIlluminationJudged を出す
#[test]
fn rear_illumination_judged_with_echo_return() {
    let mut h = SonarHarness::new();
    h.place_own_ship_inside_npc_baffle(dm(1000.0));
    h.request_ping();
    let ev = run_until_echo(&mut h);
    assert!(has_echo(&ev));
    assert!(has_rear(&ev), "反響の戻りと同時に照射の判定が出る");
}

// FR-015 AC-045: 死角の中に自艦がいなければ、照射と判定せず通常の発信として扱う
#[test]
fn no_rear_illumination_outside_any_baffle() {
    let mut h = SonarHarness::new();
    h.place_candidate_at(SourceKind::Submarine, dm(1000.0), brg(0.0));
    h.request_ping();
    let ev = run_until_echo(&mut h);
    assert!(has_echo(&ev));
    assert!(!has_rear(&ev));
}

// 設計 2.2.4: 自艦を死角に置く NPC が反響を返さない（ACTIVE_RANGE の外）場合は照射の判定を出さない
#[test]
fn rear_illumination_not_judged_when_npc_out_of_echo_range() {
    let mut h = SonarHarness::new();
    h.place_own_ship_inside_npc_baffle(dm(3500.0));
    h.request_ping();
    let ev = run_for(&mut h, 8.0);
    assert!(!has_rear(&ev));
}

// 設計 2.2.1: 発信の候補が 0 件なら反響の出来事は出ない（エラーにしない）
#[test]
fn ping_with_no_candidates_emits_no_echo_and_no_error() {
    let mut h = SonarHarness::new();
    h.request_ping();
    let ev = run_for(&mut h, 6.0);
    assert_eq!(count_ping(&ev), 1);
    assert!(!has_echo(&ev));
}

// 設計 2.2.1: 予定の途中で音源が消えたら、その予定を捨てる（EchoReturned を出さない）
#[test]
fn echo_schedule_dropped_when_source_disappears() {
    let mut h = SonarHarness::new();
    let s = h.place_candidate_at(SourceKind::Submarine, dm(2000.0), brg(0.0));
    h.request_ping();
    h.remove_source(s);
    let ev = run_for(&mut h, 6.0);
    assert!(!has_echo(&ev));
}

// 設計 2.2.1: 発信の連続は全て受け付ける（間隔の制限は設けない。U-A10）
#[test]
fn consecutive_pings_are_all_accepted() {
    let mut h = SonarHarness::new();
    h.request_ping();
    h.request_ping();
    assert_eq!(count_ping(&h.step(run(0.0))), 2);
}

// 設計 2.2.1 SE-11: 自艦の実体が無ければ何もしない（パニックしない）
#[test]
fn ping_without_own_ship_does_nothing() {
    let mut h = SonarHarness::new();
    h.remove_own_ship();
    h.request_ping();
    assert!(h.step(run(0.0)).is_empty());
}

// AC-102 設計 1.1: 任務の時計が止まっているフレームでは、反響の予定の時刻も進まない
#[test]
fn echo_schedule_does_not_advance_while_clock_stopped() {
    let mut h = SonarHarness::new();
    h.place_candidate_at(SourceKind::Submarine, dm(1500.0), brg(0.0));
    h.request_ping();
    for _ in 0..100 {
        assert!(!has_echo(&h.step(MissionClock::stopped())));
    }
    let ev = run_until_echo(&mut h);
    assert!(has_echo(&ev), "再開すると予定どおりに戻る");
}

// ---- 目標の一覧 TrackedTargets（INV-34、AC-036、AC-037、AC-093） ----------------

// 設計 2.2.2: 目標の ID は 1 から順に割り当てる
#[test]
fn target_ids_start_at_one_and_are_sequential() {
    let mut h = SonarHarness::new();
    let a = h.detect_new_source(SourceKind::Submarine);
    let b = h.detect_new_source(SourceKind::SurfaceShip);
    assert_eq!(h.target_of(a).map(|t| t.get()), Some(1));
    assert_eq!(h.target_of(b).map(|t| t.get()), Some(2));
}

// 設計 2.2.6 準備: 次の番号を 1 に戻す（片付けの後の新しい任務で 1 から）。一覧も空になる
#[test]
fn target_ids_reset_after_teardown() {
    let mut h = SonarHarness::new();
    let _ = h.detect_new_source(SourceKind::Submarine);
    h.teardown_and_prepare();
    assert_eq!(h.tracked_count().get(), 0);
    let c = h.detect_new_source(SourceKind::Submarine);
    assert_eq!(h.target_of(c).map(|t| t.get()), Some(1));
}

// INV-34 設計 2.2.2: 失探したあと再び探知したら、同じ TargetId に戻す
#[test]
fn redetection_restores_same_target_id() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let before = h.target_of(src).expect("探知中");
    h.lose_detection(src);
    assert_eq!(h.target_of(src), None);
    h.redetect(src);
    assert_eq!(h.target_of(src), Some(before));
}

// 設計 2.2.2 上限: 33 件目の目標は一覧に入れず、SE-11 として記録する（パニックしない）
#[test]
fn thirty_third_target_is_not_tracked() {
    let mut h = SonarHarness::new();
    for _ in 0..MAX_TRACKED_TARGETS {
        let _ = h.detect_new_source(SourceKind::Submarine);
    }
    assert_eq!(h.tracked_count().get(), MAX_TRACKED_TARGETS);
    let extra = h.detect_new_source(SourceKind::Submarine);
    assert_eq!(h.target_of(extra), None);
    assert_eq!(h.tracked_count().get(), MAX_TRACKED_TARGETS);
}

// 設計 2.2.2: 魚雷は一覧に入れない
#[test]
fn torpedo_never_enters_tracked_targets() {
    let mut h = SonarHarness::new();
    let t = h.detect_new_source(SourceKind::Torpedo);
    assert_eq!(h.target_of(t), None);
    assert_eq!(h.tracked_count().get(), 0);
}

// ---- 照会 Q-05〜Q-07（設計 2.2.5） ----------------------------------------------

// 設計 2.2.5: 一覧に無い ID は false / None。ブラウザ側の値を信用しない
#[test]
fn unknown_target_id_queries_return_false_and_none() {
    let h = SonarHarness::new();
    let unknown = TargetId::new(999).expect("1 以上");
    assert_eq!(h.is_tracking(unknown), Detection::NotDetected);
    assert!(h.source_of(unknown).is_none());
}

// 設計 2.2.5 Q-05〜Q-07: 探知中のときだけ ID と音源が対応して返る。失探中は None / false
#[test]
fn queries_follow_tracking_state() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let id = h.target_of(src).expect("探知中");
    assert_eq!(h.is_tracking(id), Detection::Detected);
    assert_eq!(h.source_of(id), Some(src));
    h.lose_detection(src);
    assert_eq!(h.target_of(src), None);
    assert_eq!(h.is_tracking(id), Detection::NotDetected);
    assert!(h.source_of(id).is_none());
}

// 設計 2.2.5・AC-093: 反響した目標は ECHO_HOLD の 10 秒の間だけ探知中として扱う
#[test]
fn echo_hold_keeps_target_tracked_for_ten_seconds() {
    let mut h = SonarHarness::new();
    let src = h.echo_and_target(SourceKind::Submarine, dm(1000.0));
    let id = h.target_of(src).expect("反響で探知中");
    let _ = run_for(&mut h, ECHO_HOLD - 0.5);
    assert_eq!(h.is_tracking(id), Detection::Detected);
    let _ = run_for(&mut h, 1.0);
    assert_eq!(h.is_tracking(id), Detection::NotDetected);
}

// 設計 2.2.2: パッシブで探知している間は、その探知を優先する（反響の保持を終わらせない）
#[test]
fn passive_detection_takes_priority_over_echo_hold() {
    let mut h = SonarHarness::new();
    let src = h.echo_and_target_with_passive(SourceKind::Submarine, dm(1000.0));
    let id = h.target_of(src).expect("探知中");
    let _ = run_for(&mut h, ECHO_HOLD + 5.0);
    assert_eq!(
        h.is_tracking(id),
        Detection::Detected,
        "パッシブの探知が続く間は探知中のまま"
    );
}

// ---- 推定（FR-012、AC-037、設計 2.2.3） -----------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    // FR-012 AC-037 設計 2.2.3: 信頼度 = min(t / 90, 1)。t が任意の値でも 0〜1 に収まり、上限で 1
    #[test]
    fn confidence_is_min_of_time_ratio(t in 0.0f32..300.0) {
        let mut h = SonarHarness::new();
        let src = h.detect_new_source(SourceKind::Submarine);
        let id = h.target_of(src).expect("探知中");
        let _ = run_for(&mut h, (t * 10.0).round() / 10.0);
        let c = h.confidence_of(id).expect("探知中").get();
        let want = ((t * 10.0).round() / 10.0 / FULL_ESTIMATE_TIME).min(1.0);
        prop_assert!((c - want).abs() < 0.01, "t={t} c={c} want={want}");
        prop_assert!((0.0..=1.0).contains(&c));
    }

    // FR-012 AC-037 設計 2.2.3 誤差: 距離の誤差は q = 0 で ±50 %、q = 1 で ±8 %（直線）。q は信頼度
    #[test]
    fn distance_error_bound_shrinks_with_confidence(t in 20.0f32..120.0, true_d in 200.0f32..2800.0) {
        let mut h = SonarHarness::new();
        let src = h.detect_new_source_at(SourceKind::Submarine, dm(true_d));
        let id = h.target_of(src).expect("探知中");
        let _ = run_for(&mut h, (t * 10.0).round() / 10.0);
        let q = h.confidence_of(id).expect("探知中").get();
        let est = h.estimate_of(id).expect("目標あり").position.expect("20 秒以降は推定がある").position();
        let est_d = (est.east().get().powi(2) + est.north().get().powi(2)).sqrt();
        let bound = 0.50 + (0.08 - 0.50) * q;
        prop_assert!((est_d - true_d).abs() <= bound * true_d + 0.05, "est={est_d} true={true_d} bound={bound}");
    }
}

// 設計 2.2.3: 最初の推定は t が 20 秒に達した時点で位置・針路・速力が同時に入る（パッシブの目標）
#[test]
fn first_estimate_appears_at_twenty_seconds_all_at_once() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let id = h.target_of(src).expect("探知中");
    let _ = run_for(&mut h, FIRST_ESTIMATE_TIME - 0.5);
    let before = h.estimate_of(id).expect("目標あり");
    assert!(before.position.is_none() && before.course.is_none() && before.speed.is_none());
    let _ = run_for(&mut h, 1.0);
    let after = h.estimate_of(id).expect("目標あり");
    assert!(after.position.is_some() && after.course.is_some() && after.speed.is_some());
}

// 設計 2.2.3: 反響の目標は位置だけ反響の時点から入り、針路と速力は t が 20 秒に達してから入る。
// 反響の時点の信頼度は 0.8 以上（ECHO_CONFIDENCE）
#[test]
fn echo_target_gets_position_first_and_course_speed_after_twenty_seconds() {
    let mut h = SonarHarness::new();
    let src = h.echo_and_target(SourceKind::Submarine, dm(1000.0));
    let id = h.target_of(src).expect("探知中");
    let e = h.estimate_of(id).expect("目標あり");
    assert!(e.position.is_some());
    assert!(e.course.is_none() && e.speed.is_none());
    assert!(h.confidence_of(id).expect("探知中").get() >= 0.8 - 1e-6);
    // 反響の保持（10 秒）の間に 20 秒には届かないので、パッシブでも探知される音源で確かめる
    let src2 = h.echo_and_target_with_passive(SourceKind::Submarine, dm(1000.0));
    let id2 = h.target_of(src2).expect("探知中");
    let _ = run_for(&mut h, FIRST_ESTIMATE_TIME + 1.0);
    let e2 = h.estimate_of(id2).expect("目標あり");
    assert!(e2.course.is_some() && e2.speed.is_some());
}

// 設計 2.2.3: 誤差の向きは TargetId から決めた固定の値。同じ状態ならハーネスを作り直しても推定は同じ（決定的）
#[test]
fn estimate_is_deterministic_for_same_state() {
    let mut a = SonarHarness::new();
    let mut b = SonarHarness::new();
    let sa = a.detect_new_source(SourceKind::Submarine);
    let sb = b.detect_new_source(SourceKind::Submarine);
    let _ = run_for(&mut a, 30.0);
    let _ = run_for(&mut b, 30.0);
    let ia = a.target_of(sa).unwrap();
    let ib = b.target_of(sb).unwrap();
    assert_eq!(ia, ib);
    assert_eq!(a.estimate_of(ia), b.estimate_of(ib));
}

// 設計 2.2.3: 推定はフレームごとにぶれない（誤差の大きさが変わる以外に乱数を使わない）。同じ信頼度なら同じ推定
#[test]
fn estimate_does_not_jitter_between_frames_at_full_confidence() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let id = h.target_of(src).unwrap();
    let _ = run_for(&mut h, FULL_ESTIMATE_TIME + 5.0);
    let first = h.estimate_of(id);
    let _ = run_for(&mut h, 1.0);
    assert_eq!(h.estimate_of(id), first);
}

// 設計 2.2.3: 最初の推定の時点で EstimateUpdated を 1 回、その後は 30 秒ごとに 1 回（20・50・80・110 秒）
#[test]
fn estimate_updated_at_first_then_every_thirty_seconds() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let id = h.target_of(src).unwrap();
    let ev = run_for(
        &mut h,
        FIRST_ESTIMATE_TIME + 3.0 * ESTIMATE_REPORT_INTERVAL + 0.5,
    );
    let n = ev
        .iter()
        .filter(|e| matches!(e, RecordedSonar::EstimateUpdated { target } if *target == id))
        .count();
    assert_eq!(n, 4, "20 秒の時点と 30 秒ごとに 3 回（合計 4）");
}

// ---- 種別の特定（AC-036、設計 2.2.3・2.2.5.1） ----------------------------------

// FR-011 AC-036 設計 2.2.3: 連続して IDENTIFICATION_TIME（8 秒）探知したら TargetAcquired を出し、種別を音源に対応させる
#[test]
fn acquired_after_eight_seconds_with_mapped_kind() {
    let cases = [
        (SourceKind::Submarine, TargetKind::Submarine),
        (SourceKind::SurfaceShip, TargetKind::SurfaceShip),
        (SourceKind::Helicopter, TargetKind::SurfaceShip),
        (SourceKind::MerchantShip, TargetKind::MerchantShip),
        (SourceKind::Iceberg, TargetKind::Iceberg),
    ];
    for (src_kind, want) in cases {
        let mut h = SonarHarness::new();
        let _ = h.detect_new_source(src_kind);
        let ev = run_for(&mut h, IDENTIFICATION_TIME + 0.5);
        let got = ev.iter().find_map(|e| match e {
            RecordedSonar::TargetAcquired { kind, .. } => Some(*kind),
            _ => None,
        });
        assert_eq!(got, Some(want), "{src_kind:?}");
    }
}

// FR-011 AC-036 境界値: 8 秒に達する前は TargetAcquired を出さない
#[test]
fn no_acquisition_before_identification_time() {
    let mut h = SonarHarness::new();
    let _ = h.detect_new_source(SourceKind::Submarine);
    let ev = run_for(&mut h, IDENTIFICATION_TIME - 0.5);
    assert!(
        !ev.iter()
            .any(|e| matches!(e, RecordedSonar::TargetAcquired { .. }))
    );
}

// 設計 2.2.3: 8 秒に達する前に探知を失った目標には TargetAcquired を出さない
#[test]
fn no_acquisition_when_lost_before_identification_time() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let ev1 = run_for(&mut h, IDENTIFICATION_TIME - 1.0);
    h.lose_detection(src);
    let ev2 = run_for(&mut h, 5.0);
    assert!(
        !ev1.iter()
            .chain(ev2.iter())
            .any(|e| matches!(e, RecordedSonar::TargetAcquired { .. }))
    );
}

// 設計 2.2.3・U-A6: Decoy は特定せず Unidentified のまま。TargetAcquired は Unidentified で 1 回出る
#[test]
fn decoy_stays_unidentified() {
    let mut h = SonarHarness::new();
    let _ = h.detect_new_source(SourceKind::Decoy);
    let ev = run_for(&mut h, IDENTIFICATION_TIME + 1.0);
    let kinds: Vec<TargetKind> = ev
        .iter()
        .filter_map(|e| match e {
            RecordedSonar::TargetAcquired { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, vec![TargetKind::Unidentified]);
}

// ---- 失探と魚雷（AC-090、AC-093、設計 2.2.4） -----------------------------------

// AC-093 設計 2.2.4: 失探で TargetLost を出し、最後に推定した位置を載せる
#[test]
fn target_lost_carries_last_estimated_position() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let _ = run_for(&mut h, FIRST_ESTIMATE_TIME + 1.0);
    let ev = h.lose_detection_with_events(src);
    let lost = ev.iter().find_map(|e| match e {
        RecordedSonar::TargetLost { position, .. } => Some(position.is_some()),
        _ => None,
    });
    assert_eq!(lost, Some(true));
}

// AC-093 設計 2.2.4: 推定が無いうちに失探したときは位置が None（0 や空の値で表さない）
#[test]
fn target_lost_before_first_estimate_has_no_position() {
    let mut h = SonarHarness::new();
    let src = h.detect_new_source(SourceKind::Submarine);
    let _ = run_for(&mut h, 3.0);
    let ev = h.lose_detection_with_events(src);
    let lost = ev.iter().find_map(|e| match e {
        RecordedSonar::TargetLost { position, .. } => Some(position.is_some()),
        _ => None,
    });
    assert_eq!(lost, Some(false));
}

// AC-090 設計 2.2.4: 自艦に向かう魚雷は 1 本につき TorpedoInbound を 1 回。針路が「なし」の最初の判定では出さない
#[test]
fn torpedo_inbound_once_and_not_on_first_judgment() {
    let mut h = SonarHarness::new();
    h.spawn_torpedo(hd(0.0));
    let first = h.step(run(0.1));
    assert!(
        !first
            .iter()
            .any(|e| matches!(e, RecordedSonar::TorpedoInbound { .. }))
    );
    let rest = run_for(&mut h, 3.0);
    let n = rest
        .iter()
        .filter(|e| matches!(e, RecordedSonar::TorpedoInbound { .. }))
        .count();
    assert_eq!(n, 1);
}

// AC-090 設計 2.2.4: 方位の差が INBOUND_ANGLE（25°）以内で距離が縮まっているとき。20° は出る、30° は出ない
#[test]
fn torpedo_inbound_angle_examples() {
    for (err, want) in [(20.0f32, 1usize), (30.0, 0), (-20.0, 1), (-30.0, 0)] {
        let mut h = SonarHarness::new();
        h.spawn_torpedo(hd(err));
        let _ = h.step(run(0.1));
        let ev = run_for(&mut h, 2.0);
        let n = ev
            .iter()
            .filter(|e| matches!(e, RecordedSonar::TorpedoInbound { .. }))
            .count();
        assert_eq!(n, want, "角度 {err}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    // AC-090 設計 2.2.4: 25° 以内で出し、超えると出さない（境界のごく近くは除く）
    #[test]
    fn torpedo_inbound_angle_boundary(angle in 15.0f32..35.0) {
        prop_assume!((angle - INBOUND_ANGLE).abs() > 0.3);
        let mut h = SonarHarness::new();
        h.spawn_torpedo(hd(angle));
        let _ = h.step(run(0.1));
        let ev = run_for(&mut h, 2.0);
        let n = ev.iter().filter(|e| matches!(e, RecordedSonar::TorpedoInbound { .. })).count();
        prop_assert_eq!(n, usize::from(angle < INBOUND_ANGLE));
    }
}

// 設計 2.2.4: 探知中の魚雷が自艦に向かっていなければ（反対向き）何も出さない
#[test]
fn torpedo_moving_away_emits_nothing() {
    let mut h = SonarHarness::new();
    h.spawn_torpedo(hd(180.0));
    let ev = run_for(&mut h, 3.0);
    assert!(
        !ev.iter()
            .any(|e| matches!(e, RecordedSonar::TorpedoInbound { .. }))
    );
}

// AC-102: 任務の時計が止まっている間は、目標の観測時間が進まず、種別の特定も推定も進まない
#[test]
fn clock_stopped_freezes_identification_and_estimate() {
    let mut h = SonarHarness::new();
    let _ = h.detect_new_source(SourceKind::Submarine);
    for _ in 0..200 {
        let ev = h.step(MissionClock::stopped());
        assert!(ev.is_empty());
    }
    let ev = run_for(&mut h, IDENTIFICATION_TIME - 1.0);
    assert!(
        !ev.iter()
            .any(|e| matches!(e, RecordedSonar::TargetAcquired { .. }))
    );
}
