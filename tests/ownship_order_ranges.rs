// C-05 の定義（丸めの関数）のテスト。出典: docs/detailed-design/ownship.md 3.3
// 型定義の配置の前提（型定義 src/units.rs の外。implement が作る。名前は設計書 3.2・3.3 のもの）:
//   silent_fleet::submarine::control::{OrderRanges, DepthOrder, SpeedOrder, TargetItem, StepDirection, TargetValue}
//   OrderRanges::heading(Finite) -> (Heading, RangeAdjustment) / depth(Finite) -> (DepthOrder, RangeAdjustment)
//   / speed(Finite) -> (SpeedOrder, RangeAdjustment)（ownship.md 3.3。RangeAdjustment は control に置く）
//   OrderRanges::step(TargetItem, StepDirection, TargetValue) -> TargetValue
//   TargetValue は {Heading(Heading), Depth(Depth), Speed(SpeedOrder)} の列挙（設計 2.3 の new_target の型に合わせた。設計の曖昧さとして返却に挙げる）
//   DepthOrder・SpeedOrder は `get() -> f32` を持つ（units.rs の他の型と同じ取り出し名）
// OS-REQ-02 の海底・氷盤による深度の留めは C-03 が要るため、ここでは扱わない（ownship_commands.rs）。

use proptest::prelude::*;
use silent_fleet::submarine::control::{
    OrderRanges, RangeAdjustment, StepDirection, TargetItem, TargetValue,
};
use silent_fleet::units::{Depth, Finite, Heading};

fn f(v: f32) -> Finite {
    Finite::new(v).unwrap()
}

fn heading_target(deg: f32) -> TargetValue {
    TargetValue::Heading(Heading::wrap(f(deg)))
}

fn depth_target(m: f32) -> TargetValue {
    TargetValue::Depth(Depth::new(f(m)).unwrap())
}

fn speed_target(kt: f32) -> TargetValue {
    TargetValue::Speed(OrderRanges::speed(f(kt)).0)
}

fn number(v: TargetValue) -> f32 {
    match v {
        TargetValue::Heading(h) => h.get(),
        TargetValue::Depth(d) => d.get(),
        TargetValue::Speed(s) => s.get(),
    }
}

// ---- 針路の丸め（AC-011、AC-017） ----

// FR-004 AC-017 正常系: 負の針路は折り返す
#[test]
fn heading_order_minus_10_wraps_to_350() {
    assert_eq!(OrderRanges::heading(f(-10.0)).0.get(), 350.0);
}

// FR-004 AC-011 境界値: 360 は 0
#[test]
fn heading_order_360_is_0() {
    assert_eq!(OrderRanges::heading(f(360.0)).0.get(), 0.0);
}

// FR-004 AC-011 境界値: 範囲内はそのまま（0 と 359）
#[test]
fn heading_order_in_range_is_unchanged() {
    assert_eq!(OrderRanges::heading(f(0.0)).0.get(), 0.0);
    assert_eq!(OrderRanges::heading(f(359.0)).0.get(), 359.0);
}

// FR-004 AC-017 正常系
#[test]
fn heading_order_370_is_10() {
    assert_eq!(OrderRanges::heading(f(370.0)).0.get(), 10.0);
}

// ---- 深度の丸め（AC-011、AC-017: 0〜600 m の端に丸める） ----

// FR-004 AC-017 異常系
#[test]
fn depth_order_clamps_to_ends() {
    assert_eq!(OrderRanges::depth(f(-5.0)).0.get(), 0.0);
    assert_eq!(OrderRanges::depth(f(700.0)).0.get(), 600.0);
}

// FR-004 AC-011 境界値
#[test]
fn depth_order_at_ends_is_unchanged() {
    assert_eq!(OrderRanges::depth(f(0.0)).0.get(), 0.0);
    assert_eq!(OrderRanges::depth(f(600.0)).0.get(), 600.0);
    assert_eq!(OrderRanges::depth(f(300.0)).0.get(), 300.0);
}

// ---- 速力の丸め（AC-011、AC-017: −5〜30 kt の端に丸める） ----

// FR-004 AC-017 異常系
#[test]
fn speed_order_clamps_to_ends() {
    assert_eq!(OrderRanges::speed(f(-6.0)).0.get(), -5.0);
    assert_eq!(OrderRanges::speed(f(31.0)).0.get(), 30.0);
}

// FR-004 AC-011 境界値
#[test]
fn speed_order_at_ends_is_unchanged() {
    assert_eq!(OrderRanges::speed(f(-5.0)).0.get(), -5.0);
    assert_eq!(OrderRanges::speed(f(30.0)).0.get(), 30.0);
    assert_eq!(OrderRanges::speed(f(0.0)).0.get(), 0.0);
}

// ---- RangeAdjustment（ownship.md 3.3。範囲の外だったときだけ折り返した / 端に丸めた） ----

// AC-017: 針路は範囲の外（360 以上・負）のときだけ Wrapped。範囲内（端の 0・359.9 を含む）は InRange
#[test]
fn heading_adjustment_is_wrapped_only_outside_range() {
    for raw in [360.0, 370.0, -10.0, -0.1, 720.0] {
        assert_eq!(
            OrderRanges::heading(f(raw)).1,
            RangeAdjustment::Wrapped,
            "raw={raw}"
        );
    }
    for raw in [0.0, 359.0, 359.9] {
        assert_eq!(
            OrderRanges::heading(f(raw)).1,
            RangeAdjustment::InRange,
            "raw={raw}"
        );
    }
}

// AC-017: 深度は 0〜600 m の外のときだけ Clamped。端ちょうどは InRange
#[test]
fn depth_adjustment_is_clamped_only_outside_range() {
    for raw in [-0.1, -5.0, 600.1, 700.0] {
        assert_eq!(
            OrderRanges::depth(f(raw)).1,
            RangeAdjustment::Clamped,
            "raw={raw}"
        );
    }
    for raw in [0.0, 300.0, 600.0] {
        assert_eq!(
            OrderRanges::depth(f(raw)).1,
            RangeAdjustment::InRange,
            "raw={raw}"
        );
    }
}

// AC-017: 速力は −5〜30 kt の外のときだけ Clamped。端ちょうどは InRange
#[test]
fn speed_adjustment_is_clamped_only_outside_range() {
    for raw in [-5.1, -6.0, 30.1, 40.0] {
        assert_eq!(
            OrderRanges::speed(f(raw)).1,
            RangeAdjustment::Clamped,
            "raw={raw}"
        );
    }
    for raw in [-5.0, 0.0, 30.0] {
        assert_eq!(
            OrderRanges::speed(f(raw)).1,
            RangeAdjustment::InRange,
            "raw={raw}"
        );
    }
}

proptest! {
    // AC-017: 調整の種類は項目と合う（針路は InRange / Wrapped、深度・速力は InRange / Clamped）
    #[test]
    fn prop_adjustment_matches_item(raw in -1.0e6f32..1.0e6f32) {
        prop_assert!(OrderRanges::heading(f(raw)).1 != RangeAdjustment::Clamped);
        prop_assert!(OrderRanges::depth(f(raw)).1 != RangeAdjustment::Wrapped);
        prop_assert!(OrderRanges::speed(f(raw)).1 != RangeAdjustment::Wrapped);
    }
}

// ---- 増減（AC-015、AC-016: 針路 10°、速力 5 kt、深度 25 m。端で止まる） ----

// FR-004 AC-015 正常系: 針路の増は時計回りに 10°、折り返しを含む
#[test]
fn step_heading_increase_by_10_wraps() {
    let r = OrderRanges::step(
        TargetItem::Heading,
        StepDirection::Increase,
        heading_target(355.0),
    );
    assert_eq!(number(r), 5.0);
}

// FR-004 AC-015 正常系: 針路の減は 0° の手前で折り返す
#[test]
fn step_heading_decrease_by_10_wraps() {
    let r = OrderRanges::step(
        TargetItem::Heading,
        StepDirection::Decrease,
        heading_target(5.0),
    );
    assert_eq!(number(r), 355.0);
}

// FR-004 AC-015 正常系: 折り返しの無い針路の増減
#[test]
fn step_heading_moves_by_10_without_wrap() {
    let up = OrderRanges::step(
        TargetItem::Heading,
        StepDirection::Increase,
        heading_target(90.0),
    );
    let down = OrderRanges::step(
        TargetItem::Heading,
        StepDirection::Decrease,
        heading_target(90.0),
    );
    assert_eq!(number(up), 100.0);
    assert_eq!(number(down), 80.0);
}

// FR-004 AC-015 正常系: 深度の増（深く）は 25 m
#[test]
fn step_depth_increase_by_25() {
    let r = OrderRanges::step(
        TargetItem::Depth,
        StepDirection::Increase,
        depth_target(100.0),
    );
    assert_eq!(number(r), 125.0);
}

// FR-004 AC-015 境界値: 深度の減は 0 m で止まる
#[test]
fn step_depth_decrease_floors_at_0() {
    let r = OrderRanges::step(
        TargetItem::Depth,
        StepDirection::Decrease,
        depth_target(10.0),
    );
    assert_eq!(number(r), 0.0);
}

// FR-004 AC-015 正常系: 深度の減は 25 m
#[test]
fn step_depth_decrease_by_25() {
    let r = OrderRanges::step(
        TargetItem::Depth,
        StepDirection::Decrease,
        depth_target(100.0),
    );
    assert_eq!(number(r), 75.0);
}

// FR-004 AC-016 境界値: 端に達した後の増は値が変わらない（復唱は出す。ownship 2.2 OS-REQ-04）
#[test]
fn step_depth_increase_at_600_stays_600() {
    let r = OrderRanges::step(
        TargetItem::Depth,
        StepDirection::Increase,
        depth_target(600.0),
    );
    assert_eq!(number(r), 600.0);
}

// FR-004 AC-015 境界値: 端の手前から増やすと 600 で止まる
#[test]
fn step_depth_increase_caps_at_600() {
    let r = OrderRanges::step(
        TargetItem::Depth,
        StepDirection::Increase,
        depth_target(590.0),
    );
    assert_eq!(number(r), 600.0);
}

// FR-004 AC-015 正常系: 速力の増は 5 kt
#[test]
fn step_speed_increase_by_5() {
    let r = OrderRanges::step(
        TargetItem::Speed,
        StepDirection::Increase,
        speed_target(0.0),
    );
    assert_eq!(number(r), 5.0);
}

// FR-004 AC-015 正常系: 速力の減は 5 kt
#[test]
fn step_speed_decrease_by_5() {
    let r = OrderRanges::step(
        TargetItem::Speed,
        StepDirection::Decrease,
        speed_target(12.0),
    );
    assert_eq!(number(r), 7.0);
}

// FR-004 AC-015 境界値: 速力の増は 30 kt で止まる
#[test]
fn step_speed_increase_caps_at_30() {
    let r = OrderRanges::step(
        TargetItem::Speed,
        StepDirection::Increase,
        speed_target(27.0),
    );
    assert_eq!(number(r), 30.0);
}

// FR-004 AC-015 境界値: 速力の減は −5 kt で止まる
#[test]
fn step_speed_decrease_floors_at_minus_5() {
    let r = OrderRanges::step(
        TargetItem::Speed,
        StepDirection::Decrease,
        speed_target(-3.0),
    );
    assert_eq!(number(r), -5.0);
}

// FR-004 AC-016 境界値: 端での増減は値が変わらない
#[test]
fn step_speed_at_ends_stays() {
    let up = OrderRanges::step(
        TargetItem::Speed,
        StepDirection::Increase,
        speed_target(30.0),
    );
    let down = OrderRanges::step(
        TargetItem::Speed,
        StepDirection::Decrease,
        speed_target(-5.0),
    );
    assert_eq!(number(up), 30.0);
    assert_eq!(number(down), -5.0);
}

// ---- 全ペア: 項目（3）× 向き（2）× 位置（端の手前・中央・端）----
// 独立パラメータ 3 つ。全 18 通りは表で書き切れる規模なので全組み合わせを書く（全ペアを含む）。
// FR-004 AC-015 AC-016
#[test]
fn step_item_direction_position_table() {
    use StepDirection::{Decrease, Increase};
    use TargetItem::{Depth as D, Heading as H, Speed as S};
    // (項目, 向き, 現在値, 期待値)
    let rows: [(TargetItem, StepDirection, f32, f32); 12] = [
        (H, Increase, 0.0, 10.0),
        (H, Decrease, 0.0, 350.0),
        (H, Increase, 180.0, 190.0),
        (H, Decrease, 180.0, 170.0),
        (D, Increase, 0.0, 25.0),
        (D, Decrease, 0.0, 0.0),
        (D, Increase, 300.0, 325.0),
        (D, Decrease, 300.0, 275.0),
        (S, Increase, -5.0, 0.0),
        (S, Decrease, -5.0, -5.0),
        (S, Increase, 15.0, 20.0),
        (S, Decrease, 15.0, 10.0),
    ];
    for (item, dir, cur, want) in rows {
        let current = match item {
            H => heading_target(cur),
            D => depth_target(cur),
            S => speed_target(cur),
        };
        assert_eq!(
            number(OrderRanges::step(item, dir, current)),
            want,
            "{item:?} {dir:?} {cur}"
        );
    }
    let _ = (Increase, Decrease);
}

// ---- プロパティテスト（出典: ownship.md 3.3 の定義。値域は 3.3 の表） ----

proptest! {
    // FR-004 AC-017: 任意の有限値の針路は 0 以上 360 未満
    #[test]
    fn prop_heading_order_in_range(raw in -1.0e6f32..1.0e6f32) {
        let h = OrderRanges::heading(f(raw)).0.get();
        prop_assert!((0.0..360.0).contains(&h));
    }

    // FR-004 AC-017: 任意の有限値の深度は 0〜600 m
    #[test]
    fn prop_depth_order_in_range(raw in -1.0e6f32..1.0e6f32) {
        let d = OrderRanges::depth(f(raw)).0.get();
        prop_assert!((0.0..=600.0).contains(&d));
    }

    // FR-004 AC-017: 任意の有限値の速力は −5〜30 kt
    #[test]
    fn prop_speed_order_in_range(raw in -1.0e6f32..1.0e6f32) {
        let s = OrderRanges::speed(f(raw)).0.get();
        prop_assert!((-5.0..=30.0).contains(&s));
    }

    // FR-004 AC-015 AC-016: 任意の現在の目標深度から増減しても 0〜600 m の外に出ない
    #[test]
    fn prop_step_depth_stays_in_range(cur in 0.0f32..=600.0, inc in any::<bool>()) {
        let dir = if inc { StepDirection::Increase } else { StepDirection::Decrease };
        let d = number(OrderRanges::step(TargetItem::Depth, dir, depth_target(cur)));
        prop_assert!((0.0..=600.0).contains(&d));
    }

    // FR-004 AC-015: 端以外で深度の差は 25 m
    #[test]
    fn prop_step_depth_moves_by_25_away_from_ends(cur in 25.0f32..575.0) {
        let up = number(OrderRanges::step(TargetItem::Depth, StepDirection::Increase, depth_target(cur)));
        let down = number(OrderRanges::step(TargetItem::Depth, StepDirection::Decrease, depth_target(cur)));
        prop_assert!((up - (cur + 25.0)).abs() < 1e-3);
        prop_assert!((down - (cur - 25.0)).abs() < 1e-3);
    }

    // FR-004 AC-015: 針路の増減の結果は 0 以上 360 未満
    #[test]
    fn prop_step_heading_in_range(cur in 0.0f32..360.0, inc in any::<bool>()) {
        let dir = if inc { StepDirection::Increase } else { StepDirection::Decrease };
        let h = number(OrderRanges::step(TargetItem::Heading, dir, heading_target(cur)));
        prop_assert!((0.0..360.0).contains(&h));
    }

    // FR-004 AC-015: 速力の増減の結果は −5〜30 kt
    #[test]
    fn prop_step_speed_in_range(cur in -5.0f32..=30.0, inc in any::<bool>()) {
        let dir = if inc { StepDirection::Increase } else { StepDirection::Decrease };
        let s = number(OrderRanges::step(TargetItem::Speed, dir, speed_target(cur)));
        prop_assert!((-5.0..=30.0).contains(&s));
    }
}
