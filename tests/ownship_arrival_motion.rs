// C-05 の到達判定・自動操艦・位置の進め方・放射雑音・サーモクライン通過・準備と片付けのテスト。
// 出典: docs/detailed-design/ownship.md 2.3、2.4、3.5
//
// 型定義（src/units.rs）の外にあり、implement が作るもの（名前は設計書の名前。最終形は実装で変えてよい。変えたら use だけ直す）:
//   silent_fleet::submarine::control::{CrossingDirection::{UpToDown, DownToUp}, NavigationMode, TargetItem, OrderRanges}
//   silent_fleet::acoustics::own_radiated_noise(Speed, NavigationMode) -> NoiseLevel（C-04 F-01。ownship.md 3.6 は `radiated_noise` と書く食い違いがあり、acoustics-sonar.md の名前に従う）
//   silent_fleet::testing::OwnShipHarness（ECS の試験用ハーネス。実装が `#[doc(hidden)] pub mod testing` で出す。
//     下の各テストで呼ぶ関数が、実装が足す必要のある一覧。数値を返す読み取りはテスト専用の取り出し）
//   OrderRanges::speed / depth（下令の丸め。ownship_order_ranges.rs）
//
// 全ペアの組み合わせ網羅は、到達判定（項目 3 × 偏差の境界の内外 × 時計 Running/Stopped）に適用する。

use proptest::prelude::*;
use silent_fleet::acoustics::own_radiated_noise;
use silent_fleet::submarine::control::{
    CrossingDirection, NavigationMode, OrderRanges, TargetItem, TurnRate,
};
use silent_fleet::testing::{OwnShipHarness, RecordedOwnShip};
use silent_fleet::units::{
    Count, Depth, Distance, Finite, FrameDeltaSeconds, Heading, HeadingDelta, MissionClock,
    Presence, SignedMetres, Speed, VerticalDirection,
};

fn f(v: f32) -> Finite {
    Finite::new(v).unwrap()
}

fn run(secs: f32) -> MissionClock {
    MissionClock::with_delta(FrameDeltaSeconds::new(f(secs)).unwrap())
}

fn speed_order(kt: f32) -> silent_fleet::submarine::control::SpeedOrder {
    OrderRanges::speed(f(kt)).0
}

fn depth_order(m: f32) -> silent_fleet::submarine::control::DepthOrder {
    OrderRanges::depth(f(m)).0
}

fn speed(kt: f32) -> Speed {
    Speed::new(f(kt))
}

fn hdg(deg: f32) -> Heading {
    Heading::wrap(f(deg))
}

fn dp(m: f32) -> Depth {
    Depth::new(f(m)).unwrap()
}

fn dist(m: f32) -> Distance {
    Distance::new(f(m)).unwrap()
}

fn hdl(deg: f32) -> HeadingDelta {
    HeadingDelta::wrap(f(deg))
}

fn turn_rate(deg_per_s: f32) -> TurnRate {
    TurnRate::saturating(f(deg_per_s))
}

fn n(count: usize) -> Count {
    Count::from_const(count)
}

// ---------------------------------------------------------------
// 到達判定（2.3 OS-EV-05、AC-022、INV-30、INV-31）
// ---------------------------------------------------------------

// FR-005 AC-022
#[test]
fn heading_arrives_when_deviation_below_1deg_and_turn_rate_below_0_3() {
    // 正常系: 偏差 0.5°、旋回率 0.2°/秒 → Arrived(針路) が 1 件出る
    let mut h = OwnShipHarness::at_rest(/* heading */ hdg(0.0));
    h.order_heading(Heading::wrap(f(0.5)));
    h.run_until_settled(run(0.1));
    assert_eq!(h.arrived_count(TargetItem::Heading).get(), 1);
}

// FR-005 AC-022
#[test]
fn heading_not_arrived_at_exactly_1deg_deviation() {
    // 境界値: 偏差ちょうど 1.0° は「1° 未満」を満たさないので出ない
    let mut h =
        OwnShipHarness::with_heading_deviation(hdl(1.0), /* turn rate */ turn_rate(0.0));
    h.step(run(0.1));
    assert_eq!(h.arrived_count(TargetItem::Heading).get(), 0);
}

// FR-005 AC-022
#[test]
fn heading_not_arrived_at_exactly_0_3_turn_rate() {
    // 境界値: 旋回率ちょうど 0.3°/秒は「未満」を満たさないので出ない
    let mut h =
        OwnShipHarness::with_heading_deviation(hdl(0.5), /* turn rate */ turn_rate(0.3));
    h.step(run(0.1));
    assert_eq!(h.arrived_count(TargetItem::Heading).get(), 0);
}

// FR-005 AC-022
#[test]
fn depth_arrival_boundary_is_2m_exclusive() {
    // 境界値: 偏差 1.9 m は到達、2.0 m は未到達
    let mut inside = OwnShipHarness::with_depth_deviation(dist(1.9));
    inside.step(run(0.1));
    assert_eq!(inside.arrived_count(TargetItem::Depth).get(), 1);

    let mut outside = OwnShipHarness::with_depth_deviation(dist(2.0));
    outside.step(run(0.1));
    assert_eq!(outside.arrived_count(TargetItem::Depth).get(), 0);
}

// FR-005 AC-022
#[test]
fn speed_arrival_boundary_is_0_4kt_exclusive() {
    // 境界値: 偏差 0.39 kt は到達、0.4 kt は未到達
    let mut inside = OwnShipHarness::with_speed_deviation(speed(0.39));
    inside.step(run(0.1));
    assert_eq!(inside.arrived_count(TargetItem::Speed).get(), 1);

    let mut outside = OwnShipHarness::with_speed_deviation(speed(0.4));
    outside.step(run(0.1));
    assert_eq!(outside.arrived_count(TargetItem::Speed).get(), 0);
}

// FR-005 AC-022
#[test]
fn speed_arrival_reports_value_after_silent_cap() {
    // 正常系: 静粛航行中の速力の到達は、抑えを掛けた後の 5 kt で報告する（design 2.3 の規則）
    let mut h = OwnShipHarness::silent_with_ordered_speed(speed_order(12.0));
    h.run_until_settled(run(0.1));
    let ev = h.last_arrived(TargetItem::Speed).expect("到達の報告が出る");
    match ev {
        RecordedOwnShip::SpeedArrived(s) => assert!((s.get() - 5.0).abs() < 1e-6),
        other => panic!("速力の到達のはず: {other:?}"),
    }
}

// FR-005 AC-022
#[test]
fn arrival_reported_once_per_order_while_staying_in_range() {
    // 1 回の下令につき 1 回（到達範囲に 100 フレーム留まっても 1 件）
    // 不変条件 INV-31
    let mut h = OwnShipHarness::at_rest(hdg(0.0));
    h.order_heading(Heading::wrap(f(0.2)));
    for _ in 0..100 {
        h.step(run(0.1));
    }
    assert_eq!(h.arrived_count(TargetItem::Heading).get(), 1);
}

// FR-004 AC-016 INV-31 INV-30
#[test]
fn overridden_order_never_reports_arrival() {
    // 上書きされた下令には到達の報告が無い。新しい目標への到達だけを報告する
    let mut h = OwnShipHarness::at_rest(hdg(0.0));
    h.order_heading(Heading::wrap(f(90.0)));
    h.step(run(0.1));
    h.order_heading(Heading::wrap(f(180.0))); // 到達前に上書き
    h.run_until_settled(run(0.1));
    assert_eq!(
        h.arrived_values(TargetItem::Heading),
        vec![RecordedOwnShip::HeadingArrived(hdg(180.0))]
    );
}

// FR-006 U-OS-03（design 2.3「到達の報告は、静粛航行の切り替えだけでは待ちに入れない」）
#[test]
fn mode_switch_alone_does_not_report_arrival() {
    // 切り替えで操艦に使う目標速力が変わっても、新しい下令が無い限り Arrived を出さない
    let mut h = OwnShipHarness::at_rest(hdg(0.0));
    h.order_speed_only(speed_order(12.0));
    h.run_until_settled(run(0.1));
    let before = h.arrived_count(TargetItem::Speed);
    h.toggle_silent();
    h.run_until_settled(run(0.1));
    assert_eq!(h.arrived_count(TargetItem::Speed), before);
}

// FR-005 AC-022 AC-102 対象: 時計停止中の到達判定
#[test]
fn arrival_is_not_judged_while_clock_stopped() {
    // 偏差が到達範囲に入っていても、Stopped のフレームでは Arrived を出さない。再開後に出す
    let mut h = OwnShipHarness::with_heading_deviation(hdl(0.5), turn_rate(0.0));
    h.step(MissionClock::stopped());
    h.step(MissionClock::stopped());
    assert_eq!(h.arrived_count(TargetItem::Heading).get(), 0);
    h.step(run(0.1));
    assert_eq!(h.arrived_count(TargetItem::Heading).get(), 1);
}

// 全ペア（全組み合わせ 12 行）: 項目（針路・深度・速力）× 偏差（範囲の内側・外側のちょうど境界）× 時計（Running・Stopped）
// FR-005 AC-022
#[test]
fn arrival_item_deviation_clock_table() {
    // (項目, 偏差, 範囲の内側か)。針路は旋回率 0 で、偏差のしきい値 1° を境にする
    let cases: [(TargetItem, f32, bool); 6] = [
        (TargetItem::Heading, 0.9, true),
        (TargetItem::Heading, 1.0, false),
        (TargetItem::Depth, 1.9, true),
        (TargetItem::Depth, 2.0, false),
        (TargetItem::Speed, 0.39, true),
        (TargetItem::Speed, 0.4, false),
    ];
    for (item, dev, inside) in cases {
        for running in [true, false] {
            let mut h = match item {
                TargetItem::Heading => {
                    OwnShipHarness::with_heading_deviation(hdl(dev), turn_rate(0.0))
                }
                TargetItem::Depth => OwnShipHarness::with_depth_deviation(dist(dev)),
                TargetItem::Speed => OwnShipHarness::with_speed_deviation(speed(dev)),
            };
            h.step(if running {
                run(0.1)
            } else {
                MissionClock::stopped()
            });
            let want: usize = usize::from(inside && running);
            assert_eq!(
                h.arrived_count(item).get(),
                want,
                "{item:?} dev={dev} running={running}"
            );
        }
    }
}

// ---------------------------------------------------------------
// 自動操艦（2.4、AC-021、INV-26）
// ---------------------------------------------------------------

// FR-005 AC-021
#[test]
fn turn_rate_never_exceeds_3_deg_per_second_in_one_frame() {
    // 正常系: 偏差 180° の状況で、1 秒のフレームでも旋回は 3° 以内
    let mut h = OwnShipHarness::with_heading_deviation(hdl(180.0), turn_rate(0.0));
    let before = h.heading_deg();
    h.step(run(1.0));
    let turned: f32 = h.heading_deg().get() - before.get();
    assert!(turned.abs() <= 3.0 + 1e-6);
}

// FR-005 AC-021
#[test]
fn depth_rate_never_exceeds_2_m_per_second_in_one_frame() {
    // 正常系: 偏差 100 m の状況で、1 秒のフレームでも深度変化は 2 m 以内
    let mut h = OwnShipHarness::with_depth_deviation(dist(100.0));
    let before = h.depth_m();
    h.step(run(1.0));
    assert!((h.depth_m().get() - before.get()).abs() <= 2.0 + 1e-6);
}

// FR-005 AC-021
#[test]
fn no_motion_when_target_equals_current() {
    // 異常系に近い境界: 偏差 0 のときは動かない
    let mut h = OwnShipHarness::at_rest(hdg(90.0));
    let before = (h.heading_deg(), h.depth_m());
    h.step(run(0.5));
    assert_eq!((h.heading_deg(), h.depth_m()), before);
}

// FR-005 AC-021（右回りが正。design 3.1 HeadingDelta）
#[test]
fn turns_the_short_way_across_north() {
    // 境界: 現在 350°、目標 10° → 最短は右回り（+20°）。左へ 340° 回らない
    let mut h = OwnShipHarness::at_heading(hdg(350.0));
    h.order_heading(Heading::wrap(f(10.0)));
    h.step(run(0.5));
    let turned = h.heading().delta_to(Heading::wrap(f(10.0)));
    assert!(turned.get() > 0.0);
}

// FR-005 AC-021（下が正）
#[test]
fn target_deeper_than_current_increases_depth() {
    let mut h = OwnShipHarness::with_depth_deviation(dist(10.0));
    h.step(run(0.5));
    assert!(
        h.depth_m().get() > 0.0 && h.depth_direction_is_down() == VerticalDirection::Descending
    );
}

// FR-005 AC-021 INV-26 — プロパティ
proptest! {
    // 出典: INV-26（旋回率 3°/秒以下、深度変化率 2 m/秒以下）
    // 生成器: 偏差 −180〜180°、−600〜600 m、dt は (0, 1] 秒の一様分布
    #[test]
    fn inv26_rates_are_bounded_for_any_deviation_and_dt(
        heading_dev in -180.0f32..180.0,
        depth_dev in -600.0f32..600.0,
        dt in 0.0001f32..=1.0,
    ) {
        let mut h = OwnShipHarness::with_heading_deviation(hdl(heading_dev), turn_rate(0.0));
        h.add_depth_deviation(SignedMetres::from_finite(f(depth_dev)));
        let (h0, d0) = (h.heading_deg().get(), h.depth_m().get());
        h.step(run(dt));
        prop_assert!((h.heading_deg().get() - h0).abs() <= 3.0 * dt + 1e-3);
        prop_assert!((h.depth_m().get() - d0).abs() <= 2.0 * dt + 1e-3);
    }
}

// ---------------------------------------------------------------
// 位置と速度の進め方（2.4 の「位置と速度の進め方」、AC-021 AC-063 AC-023 AC-065 AC-070）
// ---------------------------------------------------------------

// FR-005（時計の規則。spec-review Critical 1）
#[test]
fn running_clock_advances_position_by_speed_times_dt() {
    // 正常系: 針路 0°、速力 10 kt（目標と現在が一致）、dt 0.5 s → 北へ 10 × 0.514444 × 0.5 m
    let mut h = OwnShipHarness::cruising(speed(10.0), hdg(0.0));
    let p0 = h.position();
    h.step(run(0.5));
    let expected = 10.0 * 0.514444 * 0.5;
    assert!((h.position().north_m().get() - p0.north_m().get() - expected).abs() < 1e-3);
}

// FR-005（時計停止中は位置・速度・トリム・到達判定・通過の検出を変えない）
#[test]
fn stopped_clock_freezes_position_speed_trim_and_detection() {
    let mut h = OwnShipHarness::cruising(speed(10.0), hdg(0.0));
    let snap = h.snapshot();
    for _ in 0..50 {
        h.step(MissionClock::stopped());
    }
    assert_eq!(h.snapshot(), snap);
}

// FR-005（停止中は慣性で動かない。速度は保たれ、再開で続きから進む）
#[test]
fn stopped_clock_keeps_speed_without_inertia_drift() {
    let mut h = OwnShipHarness::cruising(speed(10.0), hdg(0.0));
    h.step(MissionClock::stopped());
    assert_eq!(h.speed_kt().get(), 10.0);
    assert_eq!(h.position_after_stop_frames(n(10)), h.position());
}

// FR-005（再開した最初のフレームで、停止中の時間を進めない）
#[test]
fn resume_does_not_advance_for_time_spent_stopped() {
    // 停止の間に溜まった実時間は進めない。dt は 1 フレームの実時間の差で、上限 1 秒
    let mut h = OwnShipHarness::cruising(speed(10.0), hdg(0.0));
    for _ in 0..30 {
        h.step(MissionClock::stopped());
    }
    let p0 = h.position();
    h.step(run(0.1));
    let moved = (h.position().north_m().get() - p0.north_m().get()).abs();
    assert!(moved < 10.0 * 0.514444 * 1.0 + 1e-3);
}

// FR-005（接触の出来事は Running のフレームだけ）
#[test]
fn contact_event_not_emitted_while_clock_stopped() {
    // 判断委ね: 一時停止中に接触が起きた状態を作る手段（物理の位置の準備）は implement 後に合わせる
    let mut h = OwnShipHarness::touching_seabed_pending();
    h.step(MissionClock::stopped());
    assert!(h.contacted_events().is_empty());
    h.step(run(0.1));
    assert_eq!(h.contacted_events().len(), 1);
}

// FR-030 AC-070 OS-EV-07
#[test]
fn contact_is_emitted_once_at_start_with_contact_speed() {
    // 正常系: 接触が始まったとき 1 件、相手の実体と接触時の速さ（0 以上）を載せる
    let mut h = OwnShipHarness::touching_seabed_pending();
    h.run_until_settled(run(0.1));
    let ev = h.contacted_events();
    assert_eq!(ev.len(), 1);
    assert!(ev[0].speed_kt().get() >= 0.0);
}

// FR-005 AC-023 INV-24
#[test]
fn surface_limit_keeps_depth_at_or_below_zero_metres() {
    // 境界: 深度 0 m で浮上を命じても 0 m 未満にならない
    let mut h = OwnShipHarness::at_depth(dp(0.0));
    h.order_depth(depth_order(0.0));
    for _ in 0..20 {
        h.step(run(0.5));
        assert!(h.depth_m().get() >= 0.0);
    }
}

// FR-027 AC-065 INV-24
#[test]
fn ice_limit_keeps_submarine_below_ice_underside() {
    // 氷盤（下面 20 m）の下で、浮上を命じても下面より上へ出ない
    let mut h =
        OwnShipHarness::under_ice(/* underside_m */ dp(20.0), /* depth_m */ dp(80.0));
    h.order_depth(depth_order(0.0));
    for _ in 0..200 {
        h.step(run(0.5));
    }
    assert!(h.depth_m().get() >= 20.0);
}

// FR-027 AC-065 — ポリニアの上では制限しない
#[test]
fn ice_limit_is_not_applied_above_polynya() {
    // 判断委ね: ポリニア直上の位置の準備方法は implement 後に合わせる（ocean-scenario 3.3 P1）
    let mut h = OwnShipHarness::under_ice_above_polynya(/* underside_m */ dp(20.0));
    h.order_depth(depth_order(0.0));
    for _ in 0..200 {
        h.step(run(0.5));
    }
    assert!(h.depth_m().get() < 20.0);
}

// FR-030 AC-070 INV-24
#[test]
fn seabed_blocks_passing_through_terrain() {
    // 海底に向かって進み続けても、深度は海底の深度を超えない
    let mut h = OwnShipHarness::heading_into_seabed(/* seabed_m */ dp(150.0));
    for _ in 0..500 {
        h.step(run(0.5));
        assert!(h.depth_m().get() <= 150.0);
    }
}

// FR-026 AC-063 — 海流（沖縄沖の黒潮: 045°、2.0 kt）
#[test]
fn current_drifts_position_in_flow_direction() {
    // 正常系: 速力 0 の自艦が、dt 1 秒で 045° へ 2.0 kt 分流される
    let mut h = OwnShipHarness::drifting_with_current(
        /* heading */ hdg(45.0),
        /* kt */ speed(2.0),
    );
    let p0 = h.position();
    h.step(run(1.0));
    let dn: f32 = h.position().north_m().get() - p0.north_m().get();
    let de: f32 = h.position().east_m().get() - p0.east_m().get();
    let speed = (dn * dn + de * de).sqrt();
    assert!((speed - 2.0 * 0.514444).abs() < 1e-2);
    assert!(de > 0.0 && dn > 0.0); // 045° は北東
}

// FR-026 AC-063 — 海流が無い海域は 0
#[test]
fn no_current_leaves_position_unchanged_at_rest() {
    let mut h = OwnShipHarness::at_rest(hdg(0.0));
    let p0 = h.position();
    h.step(run(1.0));
    assert_eq!(h.position(), p0);
}

// FR-030 AC-070 — SE-11: 海底の深度が引けないフレームは、その作用を飛ばして続ける
#[test]
fn missing_seabed_skips_limit_for_that_frame_without_panic() {
    // 判断委ね: 「あるはずの実体が無い」状態の作り方（C-03 の海洋環境を外す）は implement 後に合わせる
    let mut h = OwnShipHarness::without_ocean_environment(/* depth */ dp(80.0));
    h.step(run(0.5));
    assert!(h.is_alive() == Presence::Present || h.is_done() == Presence::Present); // パニックしないこと
}

// ---------------------------------------------------------------
// 放射雑音の更新（2.4、AC-028、AC-029、INV-25）
// ---------------------------------------------------------------

// FR-007 AC-028
#[test]
fn noise_at_zero_knots_normal_is_0_05() {
    let n = own_radiated_noise(speed(0.0), NavigationMode::Normal);
    assert!((n.get() - 0.05).abs() < 1e-6);
}

// FR-007 AC-028
#[test]
fn noise_at_30_knots_normal_is_1_0() {
    let n = own_radiated_noise(speed(30.0), NavigationMode::Normal);
    assert!((n.get() - 1.0).abs() < 1e-6);
}

// FR-007 AC-028（後進は同じ速さの前進と同じ値）
#[test]
fn reverse_speed_gives_same_noise_as_forward() {
    let fwd = own_radiated_noise(speed(5.0), NavigationMode::Normal);
    let rev = own_radiated_noise(speed(-5.0), NavigationMode::Normal);
    assert_eq!(fwd, rev);
}

// FR-006 AC-029 INV-25
#[test]
fn silent_noise_is_0_35_times_normal_at_same_speed() {
    let normal = own_radiated_noise(speed(12.0), NavigationMode::Normal);
    let silent = own_radiated_noise(speed(12.0), NavigationMode::Silent);
    assert!((silent.get() - 0.35 * normal.get()).abs() < 1e-6);
}

// FR-007 AC-028 INV-25 — プロパティ
proptest! {
    // 出典: INV-25（放射雑音は 0〜1、静粛は同じ速力の通常の 0.35 倍）
    // 生成器: 速力 −5〜30 kt（有限）、航行モード 2 値
    #[test]
    fn inv25_noise_within_unit_and_silent_factor(speed_kt in -5.0f32..=30.0) {
        let s = speed(speed_kt);
        let normal = own_radiated_noise(s, NavigationMode::Normal).get();
        let silent = own_radiated_noise(s, NavigationMode::Silent).get();
        prop_assert!((0.0..=1.0).contains(&normal));
        prop_assert!((0.0..=1.0).contains(&silent));
        prop_assert!((silent - 0.35 * normal).abs() < 1e-5);
    }

    // 単調性: 速力が上がるほど雑音は減らない（AC-028 の「速力が上がるほど大きく」）
    #[test]
    fn noise_is_non_decreasing_in_speed(a in 0.0f32..=30.0, b in 0.0f32..=30.0) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let nl = own_radiated_noise(speed(lo), NavigationMode::Normal).get();
        let nh = own_radiated_noise(speed(hi), NavigationMode::Normal).get();
        prop_assert!(nl <= nh + 1e-6);
    }
}

// ---------------------------------------------------------------
// サーモクラインの通過（OS-EV-06、AC-086、U-OS-04）
// ---------------------------------------------------------------

// FR-018 AC-086
#[test]
fn thermocline_crossed_downward_emits_once() {
    // 正常系: 層（80 m）を上から下へ越えたとき、向き「上から下」を 1 件
    let mut h = OwnShipHarness::at_depth_with_thermocline(
        /* layer_m */ dp(80.0),
        /* start_m */ dp(70.0),
    );
    h.order_depth(depth_order(90.0));
    h.run_until_settled(run(0.5));
    assert_eq!(h.thermocline_events(), vec![CrossingDirection::UpToDown]);
}

// FR-018 AC-086
#[test]
fn thermocline_crossed_upward_emits_down_to_up() {
    let mut h = OwnShipHarness::at_depth_with_thermocline(dp(80.0), dp(90.0));
    h.order_depth(depth_order(70.0));
    h.run_until_settled(run(0.5));
    assert_eq!(h.thermocline_events(), vec![CrossingDirection::DownToUp]);
}

// FR-018 AC-086 U-OS-04 — 揺れで繰り返し出さない（層の上下 2 m の幅）
#[test]
fn thermocline_jitter_around_layer_does_not_repeat_events() {
    // 境界: 層の深度 ±1 m で 100 回揺らしても出来事は 1 件以下
    let mut h = OwnShipHarness::at_depth_with_thermocline(dp(80.0), dp(79.0));
    for i in 0..100 {
        let target = if i % 2 == 0 { 81.0 } else { 79.0 };
        h.order_depth(depth_order(target));
        h.step(run(0.5));
    }
    assert!(h.thermocline_events().len() <= 1);
}

// FR-018 AC-086 — プロパティ（INV-OS 関連ではなく、出来事の重なりの確認）
proptest! {
    // 判断委ね: 幅 2 m の値は U-OS-04 で測って決める。生成器が振る深度の範囲は、層の上下 ±10 m
    #[test]
    fn thermocline_events_alternate_direction(
        steps in prop::collection::vec(70.0f32..=90.0, 1..60),
    ) {
        let mut h = OwnShipHarness::at_depth_with_thermocline(dp(80.0), dp(75.0));
        for t in steps {
            h.order_depth(depth_order(t));
            h.step(run(0.5));
        }
        let evs = h.thermocline_events();
        for w in evs.windows(2) {
            prop_assert_ne!(w[0], w[1]); // 同じ向きが続かない
        }
    }
}

// ---------------------------------------------------------------
// 準備と片付けの呼び出し（3.5、C-11 から）
// ---------------------------------------------------------------

// FR-003 AC-010
#[test]
fn prepare_starts_with_zero_speed_normal_mode_and_no_arrival_wait() {
    let h = OwnShipHarness::prepared_from_scenario_start(
        /* heading */ hdg(0.0),
        /* depth */ dp(100.0),
    );
    assert_eq!(h.speed_kt().get(), 0.0);
    assert_eq!(h.mode(), NavigationMode::Normal);
    assert_eq!(h.trim_deg().get(), 0.0);
    assert_eq!(h.arrived_total().get(), 0);
}

// FR-029 AC-068
#[test]
fn teardown_leaves_nothing_for_the_next_prepare() {
    // 片付けのあとに準備すると、前の任務の到達待ちや保持した速力を引き継がない
    let mut h = OwnShipHarness::prepared_from_scenario_start(hdg(0.0), dp(100.0));
    h.order_heading(Heading::wrap(f(90.0)));
    h.teardown();
    let h2 = OwnShipHarness::prepared_from_scenario_start(hdg(0.0), dp(100.0));
    assert_eq!(h2.pending_arrival_count().get(), 0);
    assert_eq!(h2.ordered_speed_kt().get(), 0.0);
}

// SE-11 — 海域定義に自艦の開始が無いときは準備を中止し、自艦を作らない
#[test]
fn prepare_without_own_start_creates_no_own_ship() {
    let h = OwnShipHarness::prepare_with_missing_start();
    assert_eq!(h.own_ship_exists(), Presence::Absent);
}

// 注: FrameDeltaSeconds の 0〜1 の境界は core-units の担当。ここでは停止・再開の振る舞いだけを確かめる。
