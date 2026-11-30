//! 目標への到達判定。Bevy に依存しない。

use crate::submarine::control::{heading_error_deg, Orders};
use crate::units::{Degrees, Knots, Meters};

/// 針路偏差がこの値未満で、旋回が収まっていれば到達とみなす。
pub const HEADING_ARRIVAL_TOLERANCE_DEG: Degrees = 1.0;
pub const HEADING_ARRIVAL_MAX_RATE_DEG_S: f32 = 0.3;
pub const DEPTH_ARRIVAL_TOLERANCE_M: Meters = 2.0;
pub const SPEED_ARRIVAL_TOLERANCE_KT: Knots = 0.4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arrival {
    Heading(Degrees),
    Depth(Meters),
    Speed(Knots),
}

/// 新しい命令を受けてから、まだ到達を報告していない軸。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArrivalTracker {
    heading_pending: bool,
    depth_pending: bool,
    speed_pending: bool,
}

/// 到達判定に使う現在値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observed {
    pub heading_deg: Degrees,
    pub heading_rate_deg_s: f32,
    pub depth_m: Meters,
    pub speed_kt: Knots,
}

impl ArrivalTracker {
    pub fn arm_heading(&mut self) {
        self.heading_pending = true;
    }

    pub fn arm_depth(&mut self) {
        self.depth_pending = true;
    }

    pub fn arm_speed(&mut self) {
        self.speed_pending = true;
    }

    /// 到達した軸を一度だけ返す。
    pub fn poll(&mut self, orders: &Orders, observed: &Observed) -> Vec<Arrival> {
        let mut arrivals: Vec<Arrival> = Vec::new();

        let heading_error: Degrees = heading_error_deg(orders.heading_deg, observed.heading_deg);
        if self.heading_pending
            && heading_error.abs() < HEADING_ARRIVAL_TOLERANCE_DEG
            && observed.heading_rate_deg_s.abs() < HEADING_ARRIVAL_MAX_RATE_DEG_S
        {
            self.heading_pending = false;
            arrivals.push(Arrival::Heading(orders.heading_deg));
        }

        if self.depth_pending && (orders.depth_m - observed.depth_m).abs() < DEPTH_ARRIVAL_TOLERANCE_M {
            self.depth_pending = false;
            arrivals.push(Arrival::Depth(orders.depth_m));
        }

        let target_speed: Knots = orders.effective_speed_kt();
        if self.speed_pending && (target_speed - observed.speed_kt).abs() < SPEED_ARRIVAL_TOLERANCE_KT {
            self.speed_pending = false;
            arrivals.push(Arrival::Speed(target_speed));
        }

        arrivals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orders() -> Orders {
        Orders { heading_deg: 130.0, depth_m: 100.0, speed_kt: 10.0, silent: false }
    }

    fn observed(heading_deg: Degrees, depth_m: Meters, speed_kt: Knots) -> Observed {
        Observed { heading_deg, heading_rate_deg_s: 0.0, depth_m, speed_kt }
    }

    #[test]
    fn nothing_is_reported_while_far_from_target() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm_heading();
        tracker.arm_depth();
        tracker.arm_speed();
        assert!(tracker.poll(&orders(), &observed(0.0, 50.0, 0.0)).is_empty());
    }

    #[test]
    fn arrival_is_reported_exactly_once() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm_depth();
        let first: Vec<Arrival> = tracker.poll(&orders(), &observed(0.0, 99.0, 0.0));
        let second: Vec<Arrival> = tracker.poll(&orders(), &observed(0.0, 100.0, 0.0));
        assert_eq!(first, vec![Arrival::Depth(100.0)]);
        assert!(second.is_empty());
    }

    #[test]
    fn unarmed_axes_stay_silent() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        assert!(tracker.poll(&orders(), &observed(130.0, 100.0, 10.0)).is_empty());
    }

    #[test]
    fn heading_waits_for_the_turn_to_settle() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm_heading();
        let turning: Observed = Observed { heading_rate_deg_s: 2.0, ..observed(130.0, 100.0, 0.0) };
        assert!(tracker.poll(&orders(), &turning).is_empty());
        assert_eq!(
            tracker.poll(&orders(), &observed(130.5, 100.0, 0.0)),
            vec![Arrival::Heading(130.0)]
        );
    }

    #[test]
    fn silent_cap_is_the_speed_that_counts_as_arrival() {
        let mut tracker: ArrivalTracker = ArrivalTracker::default();
        tracker.arm_speed();
        let silent: Orders = Orders { silent: true, speed_kt: 20.0, ..orders() };
        assert_eq!(tracker.poll(&silent, &observed(0.0, 0.0, 5.0)), vec![Arrival::Speed(5.0)]);
    }
}
