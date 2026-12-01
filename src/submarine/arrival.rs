//! 目標への到達判定（OS-EV-05）。Bevy に依存しない。
//!
//! 下令のたびに「待ち」に入れ、到達の範囲に入った最初の判定で 1 回だけ報告する。
//! 静粛航行の切り替えだけでは待ちに入れない（U-OS-03）。出典: `docs/detailed-design/ownship.md` 2.3、3.3。

use crate::submarine::control::{SpeedOrder, TargetItem, TargetValue, TurnRate, speed_as_order};
use crate::units::{Count, Depth, Distance, Finite, Heading, HeadingDelta, Speed};

/// 針路の偏差がこの値未満で、旋回が収まっていれば到達とみなす。
const HEADING_TOLERANCE: HeadingDelta = HeadingDelta::from_const(1.0);
/// 深度の偏差がこの値未満で到達とみなす。
const DEPTH_TOLERANCE: Distance = Distance::from_const(2.0);
/// 速力の偏差がこの値未満で到達とみなす。
const SPEED_TOLERANCE: Speed = Speed::from_const(0.4);

/// 針路の到達に要る旋回率の上限（度/秒）。
fn settled_turn_rate() -> TurnRate {
    TurnRate::saturating(Finite::from_const(0.3))
}

/// 下令に対する到達の待ち。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Wait {
    #[default]
    Idle,
    Pending,
}

/// 項目ごとの到達の待ち。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArrivalTracker {
    heading: Wait,
    depth: Wait,
    speed: Wait,
}

/// 到達判定に使う現在値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observed {
    pub heading: Heading,
    pub heading_rate: TurnRate,
    pub depth: Depth,
    pub speed: Speed,
}

/// 到達判定が比べる目標。速力は静粛航行の抑えを掛けた後の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Goals {
    pub heading: Heading,
    pub depth: Depth,
    pub speed: Speed,
}

impl ArrivalTracker {
    /// 新しい下令の到達を待つ。前の下令の待ちは置き換わる（前の下令への到達は報告しない）。
    pub fn arm(&mut self, item: TargetItem) {
        match item {
            TargetItem::Heading => self.heading = Wait::Pending,
            TargetItem::Depth => self.depth = Wait::Pending,
            TargetItem::Speed => self.speed = Wait::Pending,
        }
    }

    /// 到達を待っている項目の数。
    pub fn pending_count(&self) -> Count {
        Count::of_len(
            [self.heading, self.depth, self.speed]
                .iter()
                .filter(|w| **w == Wait::Pending)
                .count(),
        )
    }

    /// 到達した項目を、待ちから外して 1 回だけ返す。
    pub fn poll(&mut self, observed: &Observed, goals: &Goals) -> Vec<TargetValue> {
        let mut arrived: Vec<TargetValue> = Vec::new();

        let heading_error = observed.heading.delta_to(goals.heading).get().abs();
        if self.heading == Wait::Pending
            && heading_error < HEADING_TOLERANCE.get()
            && observed.heading_rate.get().abs() < settled_turn_rate().get()
        {
            self.heading = Wait::Idle;
            arrived.push(TargetValue::Heading(goals.heading));
        }

        if self.depth == Wait::Pending
            && (goals.depth.get() - observed.depth.get()).abs() < DEPTH_TOLERANCE.get()
        {
            self.depth = Wait::Idle;
            arrived.push(TargetValue::Depth(goals.depth));
        }

        if self.speed == Wait::Pending
            && (goals.speed.get() - observed.speed.get()).abs() < SPEED_TOLERANCE.get()
        {
            self.speed = Wait::Idle;
            let order: SpeedOrder = speed_as_order(goals.speed);
            arrived.push(TargetValue::Speed(order));
        }

        arrived
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::submarine::control::OrderRanges;

    fn heading(deg: f32) -> Heading {
        Heading::wrap(Finite::or_zero(deg))
    }

    fn depth(m: f32) -> Depth {
        Depth::new(Finite::or_zero(m)).unwrap_or_else(|_| unreachable!())
    }

    fn speed(kt: f32) -> Speed {
        Speed::new(Finite::or_zero(kt))
    }

    fn zero_rate() -> TurnRate {
        TurnRate::saturating(Finite::or_zero(0.0))
    }

    fn goals() -> Goals {
        Goals {
            heading: heading(130.0),
            depth: depth(100.0),
            speed: speed(10.0),
        }
    }

    fn observed(h: f32, d: f32, s: f32) -> Observed {
        Observed {
            heading: heading(h),
            heading_rate: zero_rate(),
            depth: depth(d),
            speed: speed(s),
        }
    }

    #[test]
    fn nothing_is_reported_while_far_from_target() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm(TargetItem::Heading);
        tracker.arm(TargetItem::Depth);
        tracker.arm(TargetItem::Speed);
        assert!(tracker.poll(&observed(0.0, 50.0, 0.0), &goals()).is_empty());
    }

    #[test]
    fn arrival_is_reported_exactly_once() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm(TargetItem::Depth);
        assert_eq!(
            tracker.poll(&observed(0.0, 99.0, 0.0), &goals()),
            vec![TargetValue::Depth(depth(100.0))]
        );
        assert!(
            tracker
                .poll(&observed(0.0, 100.0, 0.0), &goals())
                .is_empty()
        );
    }

    #[test]
    fn unarmed_items_stay_silent() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        assert!(
            tracker
                .poll(&observed(130.0, 100.0, 10.0), &goals())
                .is_empty()
        );
    }

    #[test]
    fn heading_waits_for_the_turn_to_settle() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm(TargetItem::Heading);
        let turning: Observed = Observed {
            heading_rate: TurnRate::saturating(Finite::or_zero(2.0)),
            ..observed(130.0, 100.0, 0.0)
        };
        assert!(tracker.poll(&turning, &goals()).is_empty());
        assert_eq!(
            tracker.poll(&observed(130.5, 100.0, 0.0), &goals()).len(),
            1
        );
    }

    #[test]
    fn order_ranges_are_usable_from_tests() {
        assert_eq!(OrderRanges::speed(Finite::or_zero(0.0)).0.get(), 0.0);
    }
}
