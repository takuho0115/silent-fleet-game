//! 制御則。目標との偏差から加速度を求める純関数。Bevy にも rapier にも依存しない。
//!
//! 座標の約束: 針路は北 = 0、時計回りが正（度）。深度は下が正（m）。

use crate::units::{Degrees, Knots, KNOT_TO_MPS, Meters, MetersPerSecond, Seconds};

pub const MAX_TURN_RATE_DEG_S: Degrees = 3.0;
pub const MAX_DESCENT_RATE_M_S: MetersPerSecond = 2.0;
pub const SILENT_SPEED_LIMIT_KT: Knots = 5.0;
pub const MIN_SPEED_KT: Knots = -5.0;
pub const MAX_SPEED_KT: Knots = 30.0;
pub const MIN_DEPTH_M: Meters = 0.0;
pub const MAX_DEPTH_M: Meters = 600.0;

/// 針路偏差から目標旋回率を決める比例ゲイン（1/s）。
const HEADING_GAIN_PER_S: f32 = 0.15;
/// 深度偏差から目標潜航率を決める比例ゲイン（1/s）。
const DEPTH_GAIN_PER_S: f32 = 0.10;

/// 旋回率・潜航率・速力・横滑りを目標へ寄せる時定数。大きいほど慣性が目立つ。
const YAW_RATE_TAU_S: Seconds = 3.0;
const DESCENT_RATE_TAU_S: Seconds = 3.0;
const SPEED_TAU_S: Seconds = 20.0;
const LATERAL_TAU_S: Seconds = 3.0;

/// 推進器・舵が出せる加速度の上限。これを超える要求は頭打ちにする。
const MAX_YAW_ACCEL_DEG_S2: f32 = 1.0;
const MAX_VERTICAL_ACCEL_M_S2: f32 = 0.7;
const MAX_FORWARD_ACCEL_M_S2: f32 = 0.3;
const MAX_LATERAL_ACCEL_M_S2: f32 = 1.0;

/// 発令所から受けた目標。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orders {
    pub heading_deg: Degrees,
    pub depth_m: Meters,
    /// 命令された速力。静粛航行の上限は `effective_speed_kt` で掛ける。
    pub speed_kt: Knots,
    pub silent: bool,
}

impl Orders {
    /// 静粛航行の上限を掛けた後の目標速力。
    pub fn effective_speed_kt(&self) -> Knots {
        limit_speed(self.speed_kt, self.silent)
    }
}

/// 艦の現在の運動。針路・速度は艦首基準。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionState {
    pub heading_deg: Degrees,
    pub forward_speed_mps: MetersPerSecond,
    /// 右舷向きが正。
    pub lateral_speed_mps: MetersPerSecond,
    /// 下向きが正。
    pub descent_rate_mps: MetersPerSecond,
    /// 時計回りが正。
    pub heading_rate_deg_s: f32,
}

/// 推進器・舵が出す加速度。符号の向きは `MotionState` と同じ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlOutput {
    pub forward_accel_mps2: f32,
    pub lateral_accel_mps2: f32,
    pub descent_accel_mps2: f32,
    pub heading_accel_deg_s2: f32,
}

/// 角度を (-180, 180] に畳む。
pub fn normalize_angle_deg(angle: Degrees) -> Degrees {
    let wrapped: f32 = angle.rem_euclid(360.0);
    if wrapped > 180.0 { wrapped - 360.0 } else { wrapped }
}

/// 針路を [0, 360) に畳む。
pub fn wrap_heading_deg(heading: Degrees) -> Degrees {
    heading.rem_euclid(360.0)
}

/// 現在針路から目標針路までの最短の差。右回りが正。
pub fn heading_error_deg(target: Degrees, current: Degrees) -> Degrees {
    normalize_angle_deg(target - current)
}

/// 静粛航行中は速力を ±5 ノットに抑える。
pub fn limit_speed(speed_kt: Knots, silent: bool) -> Knots {
    let upper: Knots = if silent { SILENT_SPEED_LIMIT_KT } else { MAX_SPEED_KT };
    speed_kt.clamp(MIN_SPEED_KT, upper)
}

pub fn clamp_depth(depth_m: Meters) -> Meters {
    depth_m.clamp(MIN_DEPTH_M, MAX_DEPTH_M)
}

/// 針路偏差に対する目標旋回率（度/秒）。
pub fn desired_turn_rate_deg_s(heading_error_deg: Degrees) -> f32 {
    (heading_error_deg * HEADING_GAIN_PER_S).clamp(-MAX_TURN_RATE_DEG_S, MAX_TURN_RATE_DEG_S)
}

/// 深度偏差（目標 - 現在、下が正）に対する目標潜航率（m/s）。
pub fn desired_descent_rate_mps(depth_error_m: Meters) -> MetersPerSecond {
    (depth_error_m * DEPTH_GAIN_PER_S).clamp(-MAX_DESCENT_RATE_M_S, MAX_DESCENT_RATE_M_S)
}

/// 見た目のピッチの上限。
pub const MAX_VISUAL_PITCH_DEG: Degrees = 12.0;
/// 潜航率 1 m/s あたりのピッチ（度）。
const PITCH_PER_DESCENT_MPS_DEG: f32 = 5.0;
/// 前進速力がこの値（m/s）以上でピッチが全開になる。止まっている艦は傾けない。
const PITCH_FULL_AT_SPEED_MPS: MetersPerSecond = 3.0;

/// 潜航率と前進速力から見た目のピッチ（度、艦首上げが正）を求める。潜航中は艦首が下がる。
pub fn pitch_for_descent_deg(descent_rate_mps: MetersPerSecond, forward_speed_mps: MetersPerSecond) -> Degrees {
    let authority: f32 = (forward_speed_mps.abs() / PITCH_FULL_AT_SPEED_MPS).clamp(0.0, 1.0);
    (-descent_rate_mps * PITCH_PER_DESCENT_MPS_DEG * authority).clamp(-MAX_VISUAL_PITCH_DEG, MAX_VISUAL_PITCH_DEG)
}

fn rate_toward(desired: f32, current: f32, tau_s: Seconds, max_accel: f32) -> f32 {
    ((desired - current) / tau_s).clamp(-max_accel, max_accel)
}

/// 目標と現在の運動から、各軸の加速度を求める。
pub fn compute_control(orders: &Orders, depth_m: Meters, motion: &MotionState) -> ControlOutput {
    let heading_error: Degrees = heading_error_deg(orders.heading_deg, motion.heading_deg);
    let depth_error: Meters = clamp_depth(orders.depth_m) - depth_m;
    let desired_speed_mps: MetersPerSecond = orders.effective_speed_kt() * KNOT_TO_MPS;

    ControlOutput {
        forward_accel_mps2: rate_toward(
            desired_speed_mps,
            motion.forward_speed_mps,
            SPEED_TAU_S,
            MAX_FORWARD_ACCEL_M_S2,
        ),
        lateral_accel_mps2: rate_toward(
            0.0,
            motion.lateral_speed_mps,
            LATERAL_TAU_S,
            MAX_LATERAL_ACCEL_M_S2,
        ),
        descent_accel_mps2: rate_toward(
            desired_descent_rate_mps(depth_error),
            motion.descent_rate_mps,
            DESCENT_RATE_TAU_S,
            MAX_VERTICAL_ACCEL_M_S2,
        ),
        heading_accel_deg_s2: rate_toward(
            desired_turn_rate_deg_s(heading_error),
            motion.heading_rate_deg_s,
            YAW_RATE_TAU_S,
            MAX_YAW_ACCEL_DEG_S2,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 1e-4;

    fn still_motion(heading_deg: Degrees) -> MotionState {
        MotionState {
            heading_deg,
            forward_speed_mps: 0.0,
            lateral_speed_mps: 0.0,
            descent_rate_mps: 0.0,
            heading_rate_deg_s: 0.0,
        }
    }

    fn orders(heading_deg: Degrees, depth_m: Meters, speed_kt: Knots, silent: bool) -> Orders {
        Orders { heading_deg, depth_m, speed_kt, silent }
    }

    #[test]
    fn normalize_angle_folds_into_half_open_range() {
        assert!((normalize_angle_deg(190.0) - -170.0).abs() < TOLERANCE);
        assert!((normalize_angle_deg(-190.0) - 170.0).abs() < TOLERANCE);
        assert!((normalize_angle_deg(180.0) - 180.0).abs() < TOLERANCE);
        assert!((normalize_angle_deg(-180.0) - 180.0).abs() < TOLERANCE);
        assert!((normalize_angle_deg(720.0)).abs() < TOLERANCE);
    }

    #[test]
    fn wrap_heading_stays_in_zero_to_360() {
        assert!((wrap_heading_deg(-10.0) - 350.0).abs() < TOLERANCE);
        assert!((wrap_heading_deg(370.0) - 10.0).abs() < TOLERANCE);
        assert!(wrap_heading_deg(360.0).abs() < TOLERANCE);
    }

    #[test]
    fn heading_error_takes_the_short_way_round() {
        assert!((heading_error_deg(10.0, 350.0) - 20.0).abs() < TOLERANCE);
        assert!((heading_error_deg(350.0, 10.0) - -20.0).abs() < TOLERANCE);
        assert!((heading_error_deg(130.0, 0.0) - 130.0).abs() < TOLERANCE);
        assert!((heading_error_deg(200.0, 0.0) - -160.0).abs() < TOLERANCE);
    }

    #[test]
    fn silent_mode_caps_speed_at_five_knots() {
        assert!((limit_speed(20.0, true) - 5.0).abs() < TOLERANCE);
        assert!((limit_speed(20.0, false) - 20.0).abs() < TOLERANCE);
        assert!((limit_speed(-20.0, true) - -5.0).abs() < TOLERANCE);
        assert!((limit_speed(99.0, false) - 30.0).abs() < TOLERANCE);
    }

    #[test]
    fn turn_rate_and_descent_rate_are_capped() {
        assert!((desired_turn_rate_deg_s(170.0) - 3.0).abs() < TOLERANCE);
        assert!((desired_turn_rate_deg_s(-170.0) - -3.0).abs() < TOLERANCE);
        assert!(desired_turn_rate_deg_s(2.0).abs() < 3.0);
        assert!((desired_descent_rate_mps(400.0) - 2.0).abs() < TOLERANCE);
        assert!((desired_descent_rate_mps(-400.0) - -2.0).abs() < TOLERANCE);
    }

    #[test]
    fn heading_error_drives_yaw_accel_in_that_direction() {
        let right: ControlOutput = compute_control(&orders(90.0, 100.0, 0.0, false), 100.0, &still_motion(0.0));
        let left: ControlOutput = compute_control(&orders(270.0, 100.0, 0.0, false), 100.0, &still_motion(0.0));
        assert!(right.heading_accel_deg_s2 > 0.0);
        assert!(left.heading_accel_deg_s2 < 0.0);
    }

    #[test]
    fn depth_error_drives_vertical_accel_toward_target() {
        let dive: ControlOutput = compute_control(&orders(0.0, 200.0, 0.0, false), 100.0, &still_motion(0.0));
        let rise: ControlOutput = compute_control(&orders(0.0, 50.0, 0.0, false), 100.0, &still_motion(0.0));
        assert!(dive.descent_accel_mps2 > 0.0);
        assert!(rise.descent_accel_mps2 < 0.0);
    }

    #[test]
    fn target_above_surface_is_clamped_to_surface() {
        let output: ControlOutput = compute_control(&orders(0.0, -50.0, 0.0, false), 0.0, &still_motion(0.0));
        assert!(output.descent_accel_mps2.abs() < TOLERANCE);
    }

    #[test]
    fn silent_orders_limit_forward_thrust_target() {
        let silent: ControlOutput = compute_control(&orders(0.0, 100.0, 30.0, true), 100.0, &still_motion(0.0));
        let normal: ControlOutput = compute_control(&orders(0.0, 100.0, 30.0, false), 100.0, &still_motion(0.0));
        assert!(silent.forward_accel_mps2 < normal.forward_accel_mps2);
        let at_limit: MotionState = MotionState {
            forward_speed_mps: 5.0 * KNOT_TO_MPS,
            ..still_motion(0.0)
        };
        let held: ControlOutput = compute_control(&orders(0.0, 100.0, 30.0, true), 100.0, &at_limit);
        assert!(held.forward_accel_mps2.abs() < TOLERANCE);
    }

    #[test]
    fn sideslip_is_pushed_back_toward_zero() {
        let motion: MotionState = MotionState { lateral_speed_mps: 2.0, ..still_motion(0.0) };
        let output: ControlOutput = compute_control(&orders(0.0, 100.0, 0.0, false), 100.0, &motion);
        assert!(output.lateral_accel_mps2 < 0.0);
    }

    #[test]
    fn diving_pitches_the_bow_down_and_rising_pitches_it_up() {
        assert!(pitch_for_descent_deg(1.5, 6.0) < 0.0);
        assert!(pitch_for_descent_deg(-1.5, 6.0) > 0.0);
        assert!(pitch_for_descent_deg(2.0, 0.0).abs() < TOLERANCE);
        assert!(pitch_for_descent_deg(50.0, 10.0) >= -MAX_VISUAL_PITCH_DEG);
    }

    #[test]
    fn closed_loop_turn_respects_rate_limit_and_converges() {
        let orders: Orders = orders(130.0, 100.0, 0.0, false);
        let dt: Seconds = 0.1;
        let mut heading: Degrees = 0.0;
        let mut rate: f32 = 0.0;
        let mut peak_rate: f32 = 0.0;
        for _ in 0..(300.0 / dt) as usize {
            let motion: MotionState = MotionState { heading_rate_deg_s: rate, ..still_motion(wrap_heading_deg(heading)) };
            let output: ControlOutput = compute_control(&orders, 100.0, &motion);
            rate += output.heading_accel_deg_s2 * dt;
            heading += rate * dt;
            peak_rate = peak_rate.max(rate.abs());
        }
        assert!(peak_rate <= MAX_TURN_RATE_DEG_S + 0.05, "peak_rate={peak_rate}");
        assert!(heading_error_deg(130.0, wrap_heading_deg(heading)).abs() < 1.0, "heading={heading}");
    }

    #[test]
    fn closed_loop_dive_respects_rate_limit_and_converges() {
        let orders: Orders = orders(0.0, 300.0, 0.0, false);
        let dt: Seconds = 0.1;
        let mut depth: Meters = 100.0;
        let mut rate: MetersPerSecond = 0.0;
        let mut peak_rate: MetersPerSecond = 0.0;
        for _ in 0..(600.0 / dt) as usize {
            let motion: MotionState = MotionState { descent_rate_mps: rate, ..still_motion(0.0) };
            let output: ControlOutput = compute_control(&orders, depth, &motion);
            rate += output.descent_accel_mps2 * dt;
            depth += rate * dt;
            peak_rate = peak_rate.max(rate.abs());
        }
        assert!(peak_rate <= MAX_DESCENT_RATE_M_S + 0.05, "peak_rate={peak_rate}");
        assert!((depth - 300.0).abs() < 2.0, "depth={depth}");
    }

    #[test]
    fn closed_loop_speed_converges_to_silent_limit() {
        let orders: Orders = orders(0.0, 100.0, 20.0, true);
        let dt: Seconds = 0.1;
        let mut speed: MetersPerSecond = 0.0;
        for _ in 0..(600.0 / dt) as usize {
            let motion: MotionState = MotionState { forward_speed_mps: speed, ..still_motion(0.0) };
            speed += compute_control(&orders, 100.0, &motion).forward_accel_mps2 * dt;
        }
        assert!((speed / KNOT_TO_MPS - SILENT_SPEED_LIMIT_KT).abs() < 0.1, "speed_kt={}", speed / KNOT_TO_MPS);
    }
}
