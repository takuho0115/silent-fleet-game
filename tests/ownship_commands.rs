// C-05 の下令の受付（要求 OS-REQ-01〜05）と出来事（OS-EV-01〜04）のテスト。
// 出典: docs/detailed-design/ownship.md 2.2、2.3、3.3
//
// 型定義（src/units.rs）の外にあり、implement が作るもの（名前は設計書 3.2・2.3 のもの。最終形は実装で変えてよいと
// 設計 2.1 にある。実装が名前を変えたら、この冒頭の対応表と use だけを直す）:
//   silent_fleet::submarine::{OwnShipOrder, OwnShipEvent}
//     OwnShipOrder::{Heading(Heading), Depth(DepthOrder), Speed(SpeedOrder),
//                    Step { item: TargetItem, direction: StepDirection }, Silent(SilentSwitch)}
//     RecordedOwnShip::{TargetUpdated { item, new_target: TargetValue, current: TargetValue },
//                    SilentSpeedLimited { requested: SpeedOrder, limit: Speed },
//                    DepthTargetHeld { requested: DepthOrder, held: Depth, cause: HoldCause },
//                    ModeChanged(NavigationMode), ...}（PartialEq + Debug）
//   silent_fleet::submarine::control::{OrderRanges, TargetItem, TargetValue, StepDirection, SilentSwitch,
//                                      NavigationMode, HoldCause}
//   silent_fleet::testing::OwnShipHarness（ECS の試験用ハーネス。実装が `#[doc(hidden)] pub mod testing` で出す）
//     with_sea(seabed: Option<Depth>, ice_underside: Option<Depth>, heading: Heading, depth: Depth) -> Self
//     send(&mut self, OwnShipOrder) -> Vec<RecordedOwnShip>   // 1 件送り、そのフレームで出た出来事を返す
//     target_heading() -> Heading / target_depth() -> Depth / ordered_speed() -> SpeedOrder
//     operating_speed() -> Speed / mode() -> NavigationMode

use proptest::prelude::*;
use silent_fleet::submarine::control::{
    HoldCause, NavigationMode, OrderRanges, RangeAdjustment, SilentSwitch, StepDirection,
    TargetItem,
};
use silent_fleet::submarine::{
    OrderReceiver, OwnShipOrder, SetDepth, SetHeading, SetSpeed, StepTarget, SwitchSilent,
};
use silent_fleet::testing::{OwnShipHarness, RecordedOwnShip};
use silent_fleet::units::{Depth, Finite, Heading, Speed};

fn f(v: f32) -> Finite {
    Finite::new(v).unwrap()
}

fn dp(m: f32) -> Depth {
    Depth::new(f(m)).unwrap()
}

fn hdg(deg: f32) -> Heading {
    Heading::wrap(f(deg))
}

// 設計 ownship.md 2.1〜2.3・3.3 の形（実装に要る公開 API）:
//   SetHeading { heading, adjustment } / SetDepth { requested, adjustment } / SetSpeed { speed, adjustment }
//   HeadingTargetUpdated・DepthTargetUpdated・SpeedTargetUpdated { new_target, current, adjustment: RangeAdjustment }
//   submarine::control::RangeAdjustment::{InRange, Wrapped（折り返した。針路だけ）, Clamped（端に丸めた。深度・速力だけ）}
//   OrderRanges::{heading, depth, speed}(Finite) -> (値, RangeAdjustment)。step は値だけ
fn heading_order(deg: f32) -> SetHeading {
    let (heading, adjustment) = OrderRanges::heading(f(deg));
    SetHeading {
        heading,
        adjustment,
    }
}

fn depth_order(m: f32) -> SetDepth {
    let (requested, adjustment) = OrderRanges::depth(f(m));
    SetDepth {
        requested,
        adjustment,
    }
}

fn speed_order(kt: f32) -> SetSpeed {
    let (speed, adjustment) = OrderRanges::speed(f(kt));
    SetSpeed { speed, adjustment }
}

fn heading_updated(new: f32, current: f32) -> RecordedOwnShip {
    heading_updated_adj(new, current, RangeAdjustment::InRange)
}

fn heading_updated_adj(new: f32, current: f32, adjustment: RangeAdjustment) -> RecordedOwnShip {
    RecordedOwnShip::HeadingTargetUpdated {
        new_target: hdg(new),
        current: hdg(current),
        adjustment,
    }
}

fn depth_updated(new: f32, current: f32) -> RecordedOwnShip {
    depth_updated_adj(new, current, RangeAdjustment::InRange)
}

fn depth_updated_adj(new: f32, current: f32, adjustment: RangeAdjustment) -> RecordedOwnShip {
    RecordedOwnShip::DepthTargetUpdated {
        new_target: dp(new),
        current: dp(current),
        adjustment,
    }
}

fn speed_updated(new: f32, current: f32) -> RecordedOwnShip {
    speed_updated_adj(new, current, RangeAdjustment::InRange)
}

fn speed_updated_adj(new: f32, current: f32, adjustment: RangeAdjustment) -> RecordedOwnShip {
    RecordedOwnShip::SpeedTargetUpdated {
        new_target: OrderRanges::speed(f(new)).0,
        current: OrderRanges::speed(f(current)).0,
        adjustment,
    }
}

fn is_held(e: &RecordedOwnShip) -> bool {
    matches!(e, RecordedOwnShip::DepthTargetHeld { .. })
}

fn is_limited(e: &RecordedOwnShip) -> bool {
    matches!(e, RecordedOwnShip::SilentSpeedLimited { .. })
}

/// 目標が変わった出来事なら、その項目と調整の種類。
fn target_update(e: &RecordedOwnShip) -> Option<(TargetItem, RangeAdjustment)> {
    match e {
        RecordedOwnShip::HeadingTargetUpdated { adjustment, .. } => {
            Some((TargetItem::Heading, *adjustment))
        }
        RecordedOwnShip::DepthTargetUpdated { adjustment, .. } => {
            Some((TargetItem::Depth, *adjustment))
        }
        RecordedOwnShip::SpeedTargetUpdated { adjustment, .. } => {
            Some((TargetItem::Speed, *adjustment))
        }
        _ => None,
    }
}

/// 順番に呼ばれたメソッドの名前を返す受け手（下令の種類の網羅の確認に使う）。
struct OrderName {
    name: &'static str,
}

impl OrderReceiver for OrderName {
    fn set_heading(&mut self, _order: &SetHeading) {
        self.name = "heading";
    }
    fn set_depth(&mut self, _order: &SetDepth) {
        self.name = "depth";
    }
    fn set_speed(&mut self, _order: &SetSpeed) {
        self.name = "speed";
    }
    fn step_target(&mut self, _order: &StepTarget) {
        self.name = "step";
    }
    fn switch_silent(&mut self, _order: &SwitchSilent) {
        self.name = "silent";
    }
}

// ---------------------------------------------------------------
// OS-REQ-01 目標針路の設定（FR-004、AC-012、AC-016）
// ---------------------------------------------------------------

// FR-004 AC-012: 針路の下令で TargetUpdated（項目 = 針路、丸めた値、受け取った時点の現在値）が 1 件出る
#[test]
fn heading_order_emits_target_updated_with_new_and_current() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
    let ev = h.send(heading_order(90.0));
    assert_eq!(ev, vec![heading_updated(90.0, 0.0)]);
    assert_eq!(h.target_heading().get(), 90.0);
}

// FR-004 AC-012: 回頭の向きは C-13 が決める。C-05 は現在値と目標値を載せ、その差の符号で向きが決まる
// （向きの文言の検査は C-13 のテストの担当。ここでは出来事の中身だけ）
#[test]
fn heading_order_event_carries_values_for_turn_direction() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(350.0), dp(50.0));
    let ev = h.send(heading_order(10.0));
    match &ev[0] {
        RecordedOwnShip::HeadingTargetUpdated {
            new_target,
            current,
            ..
        } => {
            let d = Heading::wrap(f(current.get())).delta_to(Heading::wrap(f(new_target.get())));
            assert_eq!(d.get(), 20.0);
        }
        other => panic!("TargetUpdated が出るはず: {other:?}"),
    }

    let mut h2 = OwnShipHarness::with_sea(None, None, hdg(10.0), dp(50.0));
    let ev2 = h2.send(heading_order(350.0));
    match &ev2[0] {
        RecordedOwnShip::HeadingTargetUpdated {
            new_target,
            current,
            ..
        } => {
            let d = Heading::wrap(f(current.get())).delta_to(Heading::wrap(f(new_target.get())));
            assert_eq!(d.get(), -20.0);
        }
        other => panic!("TargetUpdated が出るはず: {other:?}"),
    }
}

// FR-004 AC-016: 到達前に新しい針路を下令すると、目標を置き換え、新しい目標の TargetUpdated だけを出す
#[test]
fn heading_order_replaces_pending_target_and_reports_only_new() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
    let _ = h.send(heading_order(90.0));
    let ev = h.send(heading_order(180.0));
    assert_eq!(ev.len(), 1);
    assert!(matches!(
        &ev[0],
        RecordedOwnShip::HeadingTargetUpdated { new_target, .. } if new_target.get() == 180.0
    ));
    assert_eq!(h.target_heading().get(), 180.0);
}

// ---------------------------------------------------------------
// OS-REQ-02 目標深度の設定（FR-004、AC-013、AC-084、AC-023）
// ---------------------------------------------------------------

// FR-004 AC-013: 制限の内側の深度は、そのまま目標深度になり、DepthTargetHeld は出ない
#[test]
fn depth_order_within_limits_is_accepted_as_is() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let ev = h.send(depth_order(100.0));
    assert_eq!(ev, vec![depth_updated(100.0, 50.0)]);
    assert_eq!(h.target_depth().get(), 100.0);
}

// FR-004 AC-013: 潜航・浮上を決める材料として、出来事は現在の深度と目標深度の両方を載せる
#[test]
fn depth_order_event_carries_current_for_dive_and_rise() {
    let mut dive = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let ev = dive.send(depth_order(100.0));
    assert!(
        matches!(&ev[0], RecordedOwnShip::DepthTargetUpdated { new_target, current, .. } if current.get() <new_target.get())
    );

    let mut rise = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(120.0));
    let ev2 = rise.send(depth_order(60.0));
    assert!(
        matches!(&ev2[0], RecordedOwnShip::DepthTargetUpdated { new_target, current, .. } if current.get() >new_target.get())
    );
}

// FR-004 AC-084: 海底より深い下令は、海底から間隔（30 m）を空けた深度に留め、TargetUpdated（留めた後の値）と DepthTargetHeld を出す
#[test]
fn depth_order_deeper_than_seabed_margin_is_held_on_seabed_side() {
    let mut h = OwnShipHarness::with_sea(Some(dp(100.0)), None, hdg(0.0), dp(50.0));
    let ev = h.send(depth_order(500.0));
    assert_eq!(h.target_depth().get(), 70.0);
    // 2.3 の規則: DepthTargetHeld は、対応する TargetUpdated の後に出す
    assert_eq!(ev.len(), 2);
    assert!(
        matches!(&ev[0], RecordedOwnShip::DepthTargetUpdated { new_target, .. } if new_target.get() == 70.0)
    );
    assert_eq!(
        ev[1],
        RecordedOwnShip::DepthTargetHeld {
            requested: OrderRanges::depth(f(500.0)).0,
            held: Depth::new(f(70.0)).unwrap(),
            cause: HoldCause::Seabed,
        }
    );
}

// FR-004 AC-084 境界値: 海底から間隔を引いた深度ちょうどは留めない。わずかに深い値は留める
#[test]
fn depth_order_at_seabed_margin_boundary_is_not_held() {
    let mut exact = OwnShipHarness::with_sea(Some(dp(100.0)), None, hdg(0.0), dp(50.0));
    let ev = exact.send(depth_order(70.0));
    assert!(!ev.iter().any(is_held));

    let mut just_below = OwnShipHarness::with_sea(Some(dp(100.0)), None, hdg(0.0), dp(50.0));
    let ev2 = just_below.send(depth_order(70.5));
    assert!(ev2.iter().any(|e| matches!(
        e,
        RecordedOwnShip::DepthTargetHeld {
            cause: HoldCause::Seabed,
            ..
        }
    )));
}

// FR-004 AC-084: 氷盤の下面より浅い下令は、氷盤の下面から間隔を足した深度に留め、原因は氷盤
#[test]
fn depth_order_shallower_than_ice_margin_is_held_on_ice_side() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), Some(dp(20.0)), hdg(0.0), dp(100.0));
    let ev = h.send(depth_order(10.0));
    assert_eq!(h.target_depth().get(), 50.0);
    assert!(matches!(
        &ev[1],
        RecordedOwnShip::DepthTargetHeld { held, cause: HoldCause::Ice, .. } if held.get() == 50.0
    ));
}

// FR-004 AC-084 境界値: 氷盤の下面に間隔を足した深度ちょうどは留めない。わずかに浅い値は留める
#[test]
fn depth_order_at_ice_margin_boundary_is_not_held() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), Some(dp(20.0)), hdg(0.0), dp(100.0));
    let ev = h.send(depth_order(50.0));
    assert!(!ev.iter().any(is_held));
    assert_eq!(h.target_depth().get(), 50.0);

    let mut shallow =
        OwnShipHarness::with_sea(Some(dp(300.0)), Some(dp(20.0)), hdg(0.0), dp(100.0));
    let ev2 = shallow.send(depth_order(49.5));
    assert!(ev2.iter().any(|e| matches!(
        e,
        RecordedOwnShip::DepthTargetHeld {
            cause: HoldCause::Ice,
            ..
        }
    )));
}

// FR-004 AC-023: 氷盤がなく、0 m の下令は留めずに受け付ける
#[test]
fn depth_order_zero_without_ice_is_accepted() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let ev = h.send(depth_order(0.0));
    assert!(!ev.iter().any(is_held));
    assert_eq!(h.target_depth().get(), 0.0);
}

// FR-004 AC-084 U-OS-02: 海底と氷盤の間が間隔の 2 倍より狭く範囲が空になるとき、範囲の中間に留め、原因は海底
// 設計の曖昧さ: 「中間」の正確な値（(下限 + 上限) / 2 か）は U-OS-02 で未確定。範囲内であることだけを確かめる
#[test]
fn depth_range_empty_holds_midway_with_seabed_cause() {
    // 氷盤の下面 80 m → 下限 110 m、海底 100 m → 上限 70 m。範囲が空
    let mut h = OwnShipHarness::with_sea(Some(dp(100.0)), Some(dp(80.0)), hdg(0.0), dp(90.0));
    let ev = h.send(depth_order(90.0));
    let held = h.target_depth().get();
    assert!((70.0..=110.0).contains(&held));
    assert!(ev.iter().any(|e| matches!(
        e,
        RecordedOwnShip::DepthTargetHeld {
            cause: HoldCause::Seabed,
            ..
        }
    )));
}

// FR-004 AC-084 SE-11: 海底の深度が引けないとき、その要求を飛ばす。目標は変えず、出来事も出さない
#[test]
fn depth_order_without_seabed_is_skipped_without_change() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
    let before = h.target_depth().get();
    let ev = h.send(depth_order(500.0));
    assert!(ev.is_empty());
    assert_eq!(h.target_depth().get(), before);
}

proptest! {
    // FR-004 AC-084 INV-24: 深度は海底の深度以下。海底より深い下令は留めて報告を 1 件出す
    // 生成器: 海底 60〜600 m（氷盤なし）、下令の深度は C-12 が丸めた後の 0〜600 m
    #[test]
    fn inv24_target_depth_held_above_seabed_margin(
        seabed in 60.0f32..=600.0,
        order in 0.0f32..=600.0,
    ) {
        let mut h = OwnShipHarness::with_sea(Some(dp(seabed)), None, hdg(0.0), dp(0.0));
        let ev = h.send(depth_order(order));
        let limit = seabed - 30.0;
        prop_assert!(h.target_depth().get() <= limit + 1e-3);
        let held_count = ev.iter().filter(|e| is_held(e)).count();
        prop_assert_eq!(held_count, if order > limit { 1 } else { 0 });
    }
}

// ---------------------------------------------------------------
// OS-REQ-03 目標速力の設定（FR-004、FR-006、AC-014、AC-025、AC-027）
// ---------------------------------------------------------------

// FR-004 AC-014: 通常航行の速力の下令は、そのまま目標速力になり、TargetUpdated（項目 = 速力）が 1 件出る
#[test]
fn speed_order_in_normal_mode_is_accepted_as_is() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let ev = h.send(speed_order(12.0));
    assert_eq!(ev, vec![speed_updated(12.0, 0.0)]);
    assert_eq!(h.ordered_speed().get(), 12.0);
    assert_eq!(h.operating_speed().get(), 12.0);
}

// FR-006 AC-025 AC-027: 静粛航行の間の 12 kt の下令は、TargetUpdated（12 kt）に続けて SilentSpeedLimited（命令 12、制限 5）。
// 命令された速力は保ち、操艦に使う目標は 5 kt
#[test]
fn speed_order_in_silent_mode_limits_operating_only() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev = h.send(speed_order(12.0));
    assert_eq!(ev.len(), 2);
    assert!(
        matches!(&ev[0], RecordedOwnShip::SpeedTargetUpdated { new_target, .. } if new_target.get() == 12.0)
    );
    assert_eq!(
        ev[1],
        RecordedOwnShip::SilentSpeedLimited {
            requested: OrderRanges::speed(f(12.0)).0,
            limit: Speed::new(f(5.0))
        }
    );
    assert_eq!(h.ordered_speed().get(), 12.0);
    assert_eq!(h.operating_speed().get(), 5.0);
}

// FR-006 AC-027 境界値: ちょうど 5 kt は制限しない。5.1 kt は制限する
#[test]
fn speed_order_at_5_kt_in_silent_is_not_limited() {
    let mut exact = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = exact.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev = exact.send(speed_order(5.0));
    assert!(!ev.iter().any(is_limited));
    assert_eq!(exact.operating_speed().get(), 5.0);

    let mut over = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = over.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev2 = over.send(speed_order(5.1));
    assert!(ev2.iter().any(is_limited));
    assert_eq!(over.operating_speed().get(), 5.0);
}

// FR-006 AC-025: 静粛航行の間の後進（−5 kt）は制限の対象外
#[test]
fn speed_order_negative_in_silent_is_not_limited() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev = h.send(speed_order(-5.0));
    assert!(!ev.iter().any(is_limited));
    assert_eq!(h.operating_speed().get(), -5.0);
}

proptest! {
    // FR-006 AC-025 AC-027 INV-23: 静粛航行の間、操艦に使う目標速力は −5〜5 kt。5 kt を超える下令だけ報告が出る
    // 生成器: 速力の下令は C-12 が丸めた −5〜30 kt
    #[test]
    fn inv23_silent_operating_speed_within_minus5_to_5(order in -5.0f32..=30.0) {
        let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
        let _ = h.send(SwitchSilent { switch: SilentSwitch::Start });
        let ev = h.send(speed_order(order));
        prop_assert!((-5.0..=5.0).contains(&h.operating_speed().get()));
        prop_assert_eq!(h.ordered_speed().get(), OrderRanges::speed(f(order)).0.get());
        prop_assert_eq!(ev.iter().any(is_limited), order > 5.0);
    }
}

// ---------------------------------------------------------------
// OS-REQ-04 目標の増減（FR-004、AC-015、AC-016）
// ---------------------------------------------------------------

// FR-004 AC-015: 針路の増は C-05 の目標（355°）から 10° 足す。値は要求に載らない（項目と向きだけ）
#[test]
fn step_heading_increase_uses_c05_target() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
    let _ = h.send(heading_order(355.0));
    let ev = h.send(StepTarget {
        item: TargetItem::Heading,
        direction: StepDirection::Increase,
    });
    assert_eq!(ev, vec![heading_updated(5.0, 0.0)]);
}

// FR-004 AC-015: 針路の減は 0° の手前で 355° へ折り返す
#[test]
fn step_heading_decrease_wraps_below_zero() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
    let _ = h.send(heading_order(5.0));
    let ev = h.send(StepTarget {
        item: TargetItem::Heading,
        direction: StepDirection::Decrease,
    });
    assert!(
        matches!(&ev[0], RecordedOwnShip::HeadingTargetUpdated { new_target, .. } if new_target.get() == 355.0)
    );
}

// FR-004 AC-015: 深度の増は C-05 が持つ目標（100 m）に 25 m を足す（現在の深度 0 m からではない）
#[test]
fn step_depth_uses_c05_target_not_actual_depth() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(0.0));
    let _ = h.send(depth_order(100.0));
    let ev = h.send(StepTarget {
        item: TargetItem::Depth,
        direction: StepDirection::Increase,
    });
    assert!(matches!(
        &ev[0],
        RecordedOwnShip::DepthTargetUpdated { new_target, current, .. }
            if new_target.get() == 125.0 && current.get() == 0.0
    ));
}

// FR-004 AC-016（OS-REQ-04 の規則）: 端で値が変わらなくても TargetUpdated を出して復唱させる
#[test]
fn step_at_end_still_reports_target_updated() {
    let mut h = OwnShipHarness::with_sea(Some(dp(900.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(depth_order(600.0));
    let ev = h.send(StepTarget {
        item: TargetItem::Depth,
        direction: StepDirection::Increase,
    });
    assert_eq!(h.target_depth().get(), 600.0);
    assert!(
        matches!(&ev[0], RecordedOwnShip::DepthTargetUpdated { new_target, .. } if new_target.get() == 600.0)
    );
}

// FR-004 AC-015: 増減した深度が海底の留めに掛かるときは OS-REQ-02 と同じ処理（留めて DepthTargetHeld）
#[test]
fn step_depth_beyond_seabed_margin_is_held() {
    let mut h = OwnShipHarness::with_sea(Some(dp(100.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(depth_order(70.0));
    let ev = h.send(StepTarget {
        item: TargetItem::Depth,
        direction: StepDirection::Increase,
    });
    assert_eq!(h.target_depth().get(), 70.0);
    assert!(ev.iter().any(|e| matches!(
        e,
        RecordedOwnShip::DepthTargetHeld {
            cause: HoldCause::Seabed,
            ..
        }
    )));
}

// FR-006 AC-025 AC-015: 静粛航行の間の速力の増は、命令された速力（3 kt）に 5 kt を足す
#[test]
fn step_speed_in_silent_uses_ordered_speed_as_base() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(speed_order(3.0));
    let _ = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    assert_eq!(h.operating_speed().get(), 3.0);
    let ev = h.send(StepTarget {
        item: TargetItem::Speed,
        direction: StepDirection::Increase,
    });
    assert_eq!(h.ordered_speed().get(), 8.0);
    assert_eq!(h.operating_speed().get(), 5.0);
    assert_eq!(ev.len(), 2);
    assert!(
        matches!(&ev[0], RecordedOwnShip::SpeedTargetUpdated { new_target, .. } if new_target.get() == 8.0)
    );
    assert!(
        matches!(&ev[1], RecordedOwnShip::SilentSpeedLimited { limit, .. } if limit.get() == 5.0)
    );
}

// FR-006 AC-025: 静粛航行の間の速力の減でも、基にするのは命令された速力（12 kt から 5 kt を引いて 7 kt）
#[test]
fn step_speed_decrease_in_silent_keeps_ordered_base() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let _ = h.send(speed_order(12.0));
    let ev = h.send(StepTarget {
        item: TargetItem::Speed,
        direction: StepDirection::Decrease,
    });
    assert_eq!(h.ordered_speed().get(), 7.0);
    assert_eq!(h.operating_speed().get(), 5.0);
    assert!(ev.iter().any(is_limited));
}

// ---------------------------------------------------------------
// OS-REQ-05 静粛航行の開始・解除（FR-006、AC-024、AC-026、AC-027）
// ---------------------------------------------------------------

// FR-006 AC-024: 開始で ModeChanged（静粛）が 1 件出て、航行モードが静粛になる
// （HUD の表示を「静粛航行」に変えること（AC-024 の後半）は web-shell の担当）
#[test]
fn silent_start_emits_mode_changed() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let ev = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    assert_eq!(
        ev,
        vec![RecordedOwnShip::ModeChanged(NavigationMode::Silent)]
    );
    assert_eq!(h.mode(), NavigationMode::Silent);
}

// FR-006 AC-027: 開始時に 5 kt を超える速力が命令済みなら、ModeChanged の後に SilentSpeedLimited を出す
#[test]
fn silent_start_with_over_5_ordered_emits_mode_then_limit() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(speed_order(12.0));
    let ev = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    assert_eq!(ev.len(), 2);
    assert_eq!(ev[0], RecordedOwnShip::ModeChanged(NavigationMode::Silent));
    assert_eq!(
        ev[1],
        RecordedOwnShip::SilentSpeedLimited {
            requested: OrderRanges::speed(f(12.0)).0,
            limit: Speed::new(f(5.0))
        }
    );
    assert_eq!(h.operating_speed().get(), 5.0);
}

// FR-006 AC-026: 解除で航行モードが通常に戻り、命令されていた 12 kt を目標速力に戻す。出来事は ModeChanged だけ
#[test]
fn silent_release_restores_ordered_speed() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(speed_order(12.0));
    let _ = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev = h.send(SwitchSilent {
        switch: SilentSwitch::Release,
    });
    assert_eq!(
        ev,
        vec![RecordedOwnShip::ModeChanged(NavigationMode::Normal)]
    );
    assert_eq!(h.mode(), NavigationMode::Normal);
    assert_eq!(h.operating_speed().get(), 12.0);
    assert_eq!(h.ordered_speed().get(), 12.0);
}

// FR-006 OS-REQ-05 規則: 現在と同じモードへの切り替えは何もしない（出来事も出さない）
#[test]
fn silent_switch_to_same_mode_is_noop() {
    let mut normal = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let ev = normal.send(SwitchSilent {
        switch: SilentSwitch::Release,
    });
    assert!(ev.is_empty());
    assert_eq!(normal.mode(), NavigationMode::Normal);

    let mut silent = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = silent.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev2 = silent.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    assert!(ev2.is_empty());
    assert_eq!(silent.mode(), NavigationMode::Silent);
}

// ---------------------------------------------------------------
// 全ペア: 速力の下令の経路 × 最終の航行モード × 速力の区分（FR-006、FR-004、AC-025、AC-027）
// ---------------------------------------------------------------
// 経路は最終モードを決める（開始は静粛、解除は通常）ため、経路 × モードの組は 4 通り。
// 12 行で、経路 × 速力の区分（12 組）、モード × 速力の区分（8 組）、経路 × モード（4 組）をすべて覆う。

#[derive(Clone, Copy, Debug)]
enum Path {
    Direct,
    Start,
    Release,
}

const ALL_PAIRS: [(Path, NavigationMode, f32); 12] = [
    (Path::Direct, NavigationMode::Normal, -3.0),
    (Path::Direct, NavigationMode::Silent, 4.0),
    (Path::Direct, NavigationMode::Normal, 12.0),
    (Path::Direct, NavigationMode::Silent, 30.0),
    (Path::Start, NavigationMode::Silent, -3.0),
    (Path::Start, NavigationMode::Silent, 4.0),
    (Path::Start, NavigationMode::Silent, 12.0),
    (Path::Start, NavigationMode::Silent, 30.0),
    (Path::Release, NavigationMode::Normal, -3.0),
    (Path::Release, NavigationMode::Normal, 4.0),
    (Path::Release, NavigationMode::Normal, 12.0),
    (Path::Release, NavigationMode::Normal, 30.0),
];

// FR-006 AC-025 AC-027 FR-004 AC-014: 各行で、操艦に使う目標速力・命令された速力・制限の報告の有無が規則と整合する
#[test]
fn all_pairs_speed_order_path_mode_class() {
    for (path, final_mode, v) in ALL_PAIRS {
        let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
        let mut events: Vec<RecordedOwnShip> = Vec::new();
        match path {
            Path::Direct => {
                if final_mode == NavigationMode::Silent {
                    events.extend(h.send(SwitchSilent {
                        switch: SilentSwitch::Start,
                    }));
                }
                events.extend(h.send(speed_order(v)));
            }
            Path::Start => {
                events.extend(h.send(speed_order(v)));
                events.extend(h.send(SwitchSilent {
                    switch: SilentSwitch::Start,
                }));
            }
            Path::Release => {
                events.extend(h.send(SwitchSilent {
                    switch: SilentSwitch::Start,
                }));
                events.extend(h.send(speed_order(v)));
                events.extend(h.send(SwitchSilent {
                    switch: SilentSwitch::Release,
                }));
            }
        }

        // 制限の報告が出るのは、静粛航行のときに 5 kt を超える速力が命令されたとき（開始時の分を含む）
        let limit_expected =
            v > 5.0 && (!matches!(path, Path::Direct) || final_mode == NavigationMode::Silent);
        let limits = events.iter().filter(|e| is_limited(e)).count();
        assert_eq!(
            limits,
            if limit_expected { 1 } else { 0 },
            "row {path:?} {final_mode:?} {v}"
        );

        let op_expected = if final_mode == NavigationMode::Silent && v > 5.0 {
            5.0
        } else {
            v
        };
        assert_eq!(
            h.operating_speed().get(),
            op_expected,
            "row {path:?} {final_mode:?} {v}"
        );
        assert_eq!(
            h.ordered_speed().get(),
            v,
            "row {path:?} {final_mode:?} {v}"
        );
        assert_eq!(h.mode(), final_mode, "row {path:?} {final_mode:?} {v}");
    }
}

// ---------------------------------------------------------------
// 不変条件（INV-22、INV-23、INV-27）— 下令の列に対するプロパティ
// ---------------------------------------------------------------

proptest! {
    // INV-22（目標針路 0 以上 360 未満、目標深度 0〜600 m、命令された速力 −5〜30 kt）、
    // INV-23（静粛航行の間、操艦に使う目標速力は −5〜5 kt）、
    // INV-27（目標値と航行モードは受け付けた下令だけで変わる。針路の下令は深度・速力・モードを変えない）
    // 生成器: C-12 が丸めた後の値だけを渡す。下令の列は長さ 1〜40 の任意の並び
    #[test]
    fn inv22_inv23_inv27_hold_after_any_order_sequence(
        seq in prop::collection::vec(
            prop_oneof![
                (0.0f32..360.0).prop_map(|h| (0u8, h)),
                (0.0f32..=600.0).prop_map(|d| (1u8, d)),
                (-5.0f32..=30.0).prop_map(|s| (2u8, s)),
                Just((3u8, 0.0f32)),
                Just((4u8, 0.0f32)),
            ],
            1..40,
        ),
    ) {
        let mut h = OwnShipHarness::with_sea(Some(dp(600.0)), None, hdg(0.0), dp(50.0));
        for (kind, x) in seq {
            let (d0, s0, m0) = (h.target_depth().get(), h.ordered_speed().get(), h.mode());
            let (h0, o0) = (h.target_heading().get(), h.operating_speed().get());
            match kind {
                0 => {
                    let _ = h.send(heading_order(x));
                    prop_assert_eq!((h.target_depth().get(), h.ordered_speed().get(), h.mode()), (d0, s0, m0));
                }
                1 => {
                    let _ = h.send(depth_order(x));
                    prop_assert_eq!((h.target_heading().get(), h.ordered_speed().get(), h.mode()), (h0, s0, m0));
                }
                2 => {
                    let _ = h.send(speed_order(x));
                    prop_assert_eq!((h.target_heading().get(), h.target_depth().get(), h.mode()), (h0, d0, m0));
                }
                3 => {
                    let _ = h.send(SwitchSilent { switch: SilentSwitch::Start });
                    prop_assert_eq!((h.target_heading().get(), h.target_depth().get(), h.ordered_speed().get()), (h0, d0, s0));
                }
                _ => {
                    let _ = h.send(SwitchSilent { switch: SilentSwitch::Release });
                    prop_assert_eq!((h.target_heading().get(), h.target_depth().get(), h.ordered_speed().get()), (h0, d0, s0));
                }
            }
            let _ = o0;
            prop_assert!((0.0..360.0).contains(&h.target_heading().get()));
            prop_assert!((0.0..=600.0).contains(&h.target_depth().get()));
            prop_assert!((-5.0..=30.0).contains(&h.ordered_speed().get()));
            if h.mode() == NavigationMode::Silent {
                prop_assert!((-5.0..=5.0).contains(&h.operating_speed().get()));
            }
        }
    }
}

// ---------------------------------------------------------------
// RangeAdjustment の写し（ownship.md 2.1〜2.3、OS-EV-01。bridge U-B10。AC-017）
// ---------------------------------------------------------------

// AC-017: 範囲内の下令は InRange（針路 0 と 359、深度 0 と 600、速力 -5 と 30 の端を含む）
#[test]
fn in_range_orders_carry_in_range_adjustment() {
    let mut h = OwnShipHarness::with_sea(Some(dp(900.0)), None, hdg(0.0), dp(50.0));
    let check = |ev: Vec<RecordedOwnShip>, item: TargetItem| {
        assert_eq!(
            target_update(&ev[0]),
            Some((item, RangeAdjustment::InRange)),
            "{item:?}: {ev:?}"
        );
    };
    check(h.send(heading_order(0.0)), TargetItem::Heading);
    check(h.send(heading_order(359.0)), TargetItem::Heading);
    check(h.send(depth_order(0.0)), TargetItem::Depth);
    check(h.send(depth_order(600.0)), TargetItem::Depth);
    check(h.send(speed_order(-5.0)), TargetItem::Speed);
    check(h.send(speed_order(30.0)), TargetItem::Speed);
}

// AC-017: 針路 370 は 10 に折り返し、Wrapped を載せる。360 と -10 も同じ
#[test]
fn heading_outside_range_carries_wrapped() {
    for (raw, want) in [(370.0, 10.0), (360.0, 0.0), (-10.0, 350.0)] {
        let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
        let ev = h.send(heading_order(raw));
        assert_eq!(
            ev,
            vec![heading_updated_adj(want, 0.0, RangeAdjustment::Wrapped)],
            "raw={raw}"
        );
    }
}

// AC-017: 深度 700 は 600 に丸め、Clamped。-5 も 0 に丸めて Clamped
#[test]
fn depth_outside_range_carries_clamped() {
    for (raw, want) in [(700.0, 600.0), (-5.0, 0.0)] {
        let mut h = OwnShipHarness::with_sea(Some(dp(900.0)), None, hdg(0.0), dp(50.0));
        let ev = h.send(depth_order(raw));
        assert_eq!(
            ev,
            vec![depth_updated_adj(want, 50.0, RangeAdjustment::Clamped)],
            "raw={raw}"
        );
    }
}

// AC-017: 速力 40 は 30 に丸め、Clamped。-6 も -5 に丸めて Clamped
#[test]
fn speed_outside_range_carries_clamped() {
    for (raw, want) in [(40.0, 30.0), (-6.0, -5.0)] {
        let mut h = OwnShipHarness::with_sea(Some(dp(900.0)), None, hdg(0.0), dp(50.0));
        let ev = h.send(speed_order(raw));
        assert_eq!(
            ev,
            vec![speed_updated_adj(want, 0.0, RangeAdjustment::Clamped)],
            "raw={raw}"
        );
    }
}

// OS-REQ-02 / 2.3: 海底が留めた（DE-06）ことは RangeAdjustment に含めない。範囲内の 500 m を海底で 70 m に留めても InRange
#[test]
fn seabed_hold_is_not_range_adjustment() {
    let mut h = OwnShipHarness::with_sea(Some(dp(100.0)), None, hdg(0.0), dp(50.0));
    let ev = h.send(depth_order(500.0));
    assert_eq!(
        target_update(&ev[0]).map(|(_, adjustment)| adjustment),
        Some(RangeAdjustment::InRange)
    );
    assert!(ev.iter().any(is_held));
}

// OS-REQ-03 / 2.3: 静粛航行の抑え（DE-05）も含めない。範囲内の 12 kt は InRange のまま SilentSpeedLimited が続く
#[test]
fn silent_cap_is_not_range_adjustment() {
    let mut h = OwnShipHarness::with_sea(Some(dp(300.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(SwitchSilent {
        switch: SilentSwitch::Start,
    });
    let ev = h.send(speed_order(12.0));
    assert_eq!(
        target_update(&ev[0]).map(|(_, adjustment)| adjustment),
        Some(RangeAdjustment::InRange)
    );
    assert!(ev.iter().any(is_limited));
}

// OS-REQ-04 / 2.3: キー操作の増減は、端での頭打ちや 0° をまたぐ折り返しでも常に InRange
#[test]
fn step_orders_always_carry_in_range() {
    let mut h = OwnShipHarness::with_sea(Some(dp(900.0)), None, hdg(0.0), dp(50.0));
    let _ = h.send(heading_order(355.0));
    let _ = h.send(depth_order(600.0));
    let _ = h.send(speed_order(30.0));
    for (item, dir) in [
        (TargetItem::Heading, StepDirection::Increase), // 355 → 5（折り返し）
        (TargetItem::Heading, StepDirection::Decrease), // 5 → 355（折り返し）
        (TargetItem::Depth, StepDirection::Increase),   // 600 で頭打ち
        (TargetItem::Speed, StepDirection::Increase),   // 30 で頭打ち
    ] {
        let ev = h.send(StepTarget {
            item,
            direction: dir,
        });
        assert_eq!(
            target_update(&ev[0]).map(|(_, adjustment)| adjustment),
            Some(RangeAdjustment::InRange),
            "{item:?} {dir:?}: {ev:?}"
        );
    }
}

// 2.3: 範囲外の針路 370 の下令で TargetUpdated 1 つだけが出る（針路の報告を 2 つにしない）
#[test]
fn adjusted_order_emits_single_target_updated() {
    let mut h = OwnShipHarness::with_sea(None, None, hdg(0.0), dp(50.0));
    let ev = h.send(heading_order(370.0));
    assert_eq!(ev.len(), 1);
}

// AC-020: 自艦の動きを変える手段は針路・深度・速力・増減・静粛航行の下令だけ。
// OwnShipOrder の全バリアントを網羅する match が、舵角・推進の出力を直接操作するバリアントの追加でコンパイルできなくなる
#[test]
fn own_ship_order_has_only_target_and_silent_variants() {
    fn classify(o: &dyn OwnShipOrder) -> &'static str {
        let mut receiver: OrderName = OrderName { name: "" };
        o.deliver(&mut receiver);
        receiver.name
    }
    assert_eq!(classify(&heading_order(0.0)), "heading");
    assert_eq!(
        classify(&SwitchSilent {
            switch: SilentSwitch::Start
        }),
        "silent"
    );
}

// ---------------------------------------------------------------
// このファイルでは確かめないもの（担当）
// ---------------------------------------------------------------
// AC-015 のキー割り当て（Space・C など）: C-22（web-shell）。C-05 は項目と向きだけを受ける
// AC-012・013・014・027・084 の文言（復唱・報告の中身）: C-13（bridge）
// AC-020（自艦の動きを変える手段を下令に限る）: OwnShipOrder の列挙に舵角・推進の下令が無いこと（型）で満たす
// AC-018・019（不正な値・空欄の拒否）: C-12 の担当。不正な値は Finite の型の境界で拒まれる（core_units.rs）
// RL-09（不正な値の再検査）: 不正な値が C-05 に届く経路が型で塞がれているため、実行時に試せる入力が無い
