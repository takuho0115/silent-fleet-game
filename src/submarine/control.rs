//! C-05 の定義（RL-04 の唯一の正）と、自動操艦の制御則。Bevy にも rapier にも依存しない純関数。
//!
//! 座標の約束: 針路は北 = 0、時計回りが正（度）。深度は下が正（m）。
//! 出典: `docs/detailed-design/ownship.md` 2.4、3.2、3.3。

use crate::units::{
    AngularAcceleration, Depth, Distance, FULL_TURN_DEG, Finite, FrameDeltaSeconds, Gate, Heading,
    HeadingDelta, InverseSeconds, KNOT_TO_MPS, LinearAcceleration, MetersPerSecond, Seconds, Speed,
    Trim, TrimPerDescent, impl_gate,
};
pub use crate::units::{ContactSpeed, DepthOrder, DescentRate, SpeedOrder, TurnRate};

/// 静粛航行の間、操艦に使う目標速力の上限。
const SILENT_SPEED_LIMIT: Speed = Speed::from_const(5.0);
/// 航行モードごとの速力の上限（添字は `NavigationMode` の宣言順）。上限が無いモードは `None`。
const SPEED_CAPS: [Option<Speed>; 2] = [None, Some(SILENT_SPEED_LIMIT)];
/// 増減の符号（添字は `StepDirection` の宣言順）。
const STEP_SIGNS: [Finite; 2] = [Finite::from_const(1.0), Finite::from_const(-1.0)];
/// 操作の後の航行モード（添字は `SilentSwitch` の宣言順）。
const SWITCH_TARGETS: [NavigationMode; 2] = [NavigationMode::Silent, NavigationMode::Normal];
/// 航行モードの 2 次元の表（行は今のモード、列は次のモード）。変わるときだけ、移った先を返す。
const MODE_CHANGES: [[Option<NavigationMode>; 2]; 2] = [
    [None, Some(NavigationMode::Silent)],
    [Some(NavigationMode::Normal), None],
];
/// 増減の幅。針路（度）・深度（m）・速力（kt）。
const HEADING_STEP: HeadingDelta = HeadingDelta::from_const(10.0);
const DEPTH_STEP: Distance = Distance::from_const(25.0);
const SPEED_STEP: Speed = Speed::from_const(5.0);

/// 針路偏差から目標旋回率を決める比例ゲイン。
const HEADING_GAIN: InverseSeconds = InverseSeconds::from_const(0.15);
/// 深度偏差から目標潜航率を決める比例ゲイン。
const DEPTH_GAIN: InverseSeconds = InverseSeconds::from_const(0.10);
/// 旋回率・潜航率・速力を目標へ寄せる時定数。大きいほど慣性が目立つ。
const YAW_RATE_TAU: Seconds = Seconds::from_const(3.0);
const DESCENT_RATE_TAU: Seconds = Seconds::from_const(3.0);
const SPEED_TAU: Seconds = Seconds::from_const(20.0);
/// 推進器・舵が出せる加速度の上限。
const MAX_YAW_ACCEL: AngularAcceleration = AngularAcceleration::from_const(1.0);
const MAX_VERTICAL_ACCEL: LinearAcceleration = LinearAcceleration::from_const(0.7);
const MAX_FORWARD_ACCEL: LinearAcceleration = LinearAcceleration::from_const(0.3);

/// 潜航率 1 m/s あたりのトリム。
const TRIM_PER_DESCENT: TrimPerDescent = TrimPerDescent::from_const(5.0);
/// 前進速力がこの値以上でトリムが全開になる。止まっている艦は傾けない。
const TRIM_FULL_AT_SPEED: MetersPerSecond = MetersPerSecond::from_const(3.0);
/// トリムが目標に追いつく速さ。
const TRIM_RESPONSE: InverseSeconds = InverseSeconds::from_const(0.8);

/// 航行モード。放射雑音（C-04）と速力の上限が参照する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationMode {
    Normal,
    Silent,
}

impl_gate!(NavigationMode, [Some(()), None]);

/// 静粛航行の操作（CMD-05）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilentSwitch {
    Start,
    Release,
}

/// 目標の項目（CMD-04）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetItem {
    Heading,
    Depth,
    Speed,
}

/// 増減の向き（CMD-04）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepDirection {
    Increase,
    Decrease,
}

/// 深度を留めた原因（DE-06）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldCause {
    Seabed,
    Ice,
}

/// サーモクラインの通過の向き（AC-086）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossingDirection {
    UpToDown,
    DownToUp,
}

/// 下令を範囲に丸めたかどうか（ownship.md 3.3）。項目と合わない組は作られない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeAdjustment {
    /// 範囲の内側で、丸めていない。
    InRange,
    /// 針路を 0 以上 360 未満に折り返した（針路だけ）。
    Wrapped,
    /// 深度・速力を端に丸めた（深度・速力だけ）。
    Clamped,
}

/// 下令の丸め（3.3）。純粋な関数。
pub struct OrderRanges;

impl OrderRanges {
    /// 針路は折り返す。0 以上 360 未満の外だったときだけ `Wrapped`。
    pub fn heading(raw: Finite) -> (Heading, RangeAdjustment) {
        let adjustment = if raw.get() >= 0.0 && raw.get() < FULL_TURN_DEG {
            RangeAdjustment::InRange
        } else {
            RangeAdjustment::Wrapped
        };
        (Heading::wrap(raw), adjustment)
    }

    /// 深度は 0〜600 m の端に丸める。範囲の外だったときだけ `Clamped`。
    pub fn depth(raw: Finite) -> (DepthOrder, RangeAdjustment) {
        let (lo, hi) = (0.0, DepthOrder::MAX.get());
        let adjustment = if raw.get() >= lo && raw.get() <= hi {
            RangeAdjustment::InRange
        } else {
            RangeAdjustment::Clamped
        };
        let clamped: Finite = Finite::or_zero(raw.get().clamp(lo, hi));
        // 丸めた値は範囲内なので届かない枝。念のため上端に落とす
        (
            DepthOrder::new(clamped).unwrap_or(DepthOrder::MAX),
            adjustment,
        )
    }

    /// 速力は −5〜30 kt の端に丸める。範囲の外だったときだけ `Clamped`。
    pub fn speed(raw: Finite) -> (SpeedOrder, RangeAdjustment) {
        let (lo, hi) = (SpeedOrder::MIN.get(), SpeedOrder::MAX.get());
        let adjustment = if raw.get() >= lo && raw.get() <= hi {
            RangeAdjustment::InRange
        } else {
            RangeAdjustment::Clamped
        };
        let clamped: Finite = Finite::or_zero(raw.get().clamp(lo, hi));
        // 丸めた値は範囲内なので届かない枝。念のため上端に落とす
        (
            SpeedOrder::new(clamped).unwrap_or(SpeedOrder::MAX),
            adjustment,
        )
    }

    /// 針路の目標を決まった幅だけ増減して折り返す。増減は常に範囲内として扱う（調整の種類は返さない）。
    pub fn step_heading(direction: StepDirection, current: Heading) -> Heading {
        let sign: Finite = direction.sign();
        Heading::wrap(Finite::or_zero(
            current.get() + sign.get() * HEADING_STEP.get(),
        ))
    }

    /// 深度の目標を決まった幅だけ増減し、0〜600 m の端に丸める。
    pub fn step_depth(direction: StepDirection, current: Depth) -> Depth {
        let sign: Finite = direction.sign();
        let moved: DepthOrder = OrderRanges::depth(Finite::or_zero(
            current.get() + sign.get() * DEPTH_STEP.get(),
        ))
        .0;
        Depth::new(Finite::or_zero(moved.get())).unwrap_or(current)
    }

    /// 速力の目標を決まった幅だけ増減し、−5〜30 kt の端に丸める。
    pub fn step_speed(direction: StepDirection, current: SpeedOrder) -> SpeedOrder {
        let sign: Finite = direction.sign();
        OrderRanges::speed(Finite::or_zero(
            current.get() + sign.get() * SPEED_STEP.get(),
        ))
        .0
    }
}

/// 現在の速力を下令の範囲に丸めた値。出来事の「現在値」に使う。
pub fn speed_as_order(speed: Speed) -> SpeedOrder {
    OrderRanges::speed(Finite::or_zero(speed.get())).0
}

impl StepDirection {
    /// 増減の符号。
    fn sign(self) -> Finite {
        STEP_SIGNS[self as usize]
    }
}

impl SilentSwitch {
    /// 操作の後の航行モード。
    pub fn target_mode(self) -> NavigationMode {
        SWITCH_TARGETS[self as usize]
    }
}

/// 航行モードを `to` に変えたときに、変わった後のモードを返す。変わらないときは `None`。
pub fn mode_change(from: NavigationMode, to: NavigationMode) -> Option<NavigationMode> {
    MODE_CHANGES[from as usize][to as usize]
}

/// そのモードで命令された速力を抑える上限。上限が無いモードは `None`。
pub fn speed_cap(mode: NavigationMode) -> Option<Speed> {
    SPEED_CAPS[mode as usize]
}

/// 命令された速力が、そのモードの上限を超えていれば上限を返す。
pub fn over_speed_cap(ordered: SpeedOrder, mode: NavigationMode) -> Option<Speed> {
    speed_cap(mode).filter(|cap| ordered.get() > cap.get())
}

/// 静粛航行の抑えを掛けた後の目標速力。
pub fn operating_speed(ordered: SpeedOrder, mode: NavigationMode) -> Speed {
    let raw = speed_cap(mode).map_or(ordered.get(), |cap| ordered.get().min(cap.get()));
    Speed::new(Finite::or_zero(raw))
}

/// 旋回を 1 フレーム進める。針路偏差から目標旋回率を決め、加速度を上限で頭打ちにして積分する。
pub fn next_heading(
    heading: Heading,
    rate: TurnRate,
    target: Heading,
    dt: FrameDeltaSeconds,
) -> (Heading, TurnRate) {
    let error = heading.delta_to(target).get();
    let desired = (error * HEADING_GAIN.get()).clamp(-TurnRate::LIMIT.get(), TurnRate::LIMIT.get());
    let accel = ((desired - rate.get()) / YAW_RATE_TAU.get())
        .clamp(-MAX_YAW_ACCEL.get(), MAX_YAW_ACCEL.get());
    let next_rate: TurnRate = TurnRate::saturating(Finite::or_zero(rate.get() + accel * dt.get()));
    let next: Heading = Heading::wrap(Finite::or_zero(heading.get() + next_rate.get() * dt.get()));
    (next, next_rate)
}

/// 深度の変化を 1 フレーム進める。水面・氷盤・海底の制限は呼び出し側が掛ける。
pub fn next_depth(
    depth: Depth,
    rate: DescentRate,
    target: Depth,
    dt: FrameDeltaSeconds,
) -> (Finite, DescentRate) {
    let error = target.get() - depth.get();
    let desired =
        (error * DEPTH_GAIN.get()).clamp(-DescentRate::LIMIT.get(), DescentRate::LIMIT.get());
    let accel = ((desired - rate.get()) / DESCENT_RATE_TAU.get())
        .clamp(-MAX_VERTICAL_ACCEL.get(), MAX_VERTICAL_ACCEL.get());
    let next_rate: DescentRate =
        DescentRate::saturating(Finite::or_zero(rate.get() + accel * dt.get()));
    (
        Finite::or_zero(depth.get() + next_rate.get() * dt.get()),
        next_rate,
    )
}

/// 速力を 1 フレーム進める。
pub fn next_speed(speed: Speed, target: Speed, dt: FrameDeltaSeconds) -> Speed {
    let max_accel_kt = MAX_FORWARD_ACCEL.get() / KNOT_TO_MPS;
    let accel = ((target.get() - speed.get()) / SPEED_TAU.get()).clamp(-max_accel_kt, max_accel_kt);
    Speed::new(Finite::or_zero(speed.get() + accel * dt.get()))
}

/// 潜航率と前進速力からトリム（艦首上げが正）を 1 フレーム進める。潜航中は艦首が下がる。
pub fn next_trim(trim: Trim, descent: DescentRate, speed: Speed, dt: FrameDeltaSeconds) -> Trim {
    let authority = (speed.to_mps().get().abs() / TRIM_FULL_AT_SPEED.get()).clamp(0.0, 1.0);
    let target = (-descent.get() * TRIM_PER_DESCENT.get() * authority)
        .clamp(-Trim::MAX.get(), Trim::MAX.get());
    let blend = (TRIM_RESPONSE.get() * dt.get()).clamp(0.0, 1.0);
    let next =
        (trim.get() + (target - trim.get()) * blend).clamp(-Trim::MAX.get(), Trim::MAX.get());
    Trim::new(Finite::or_zero(next)).unwrap_or(trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(secs: f32) -> FrameDeltaSeconds {
        // primitive-ok: 試験用の値
        FrameDeltaSeconds::new(Finite::or_zero(secs)).unwrap_or_else(|_| unreachable!())
    }

    fn zero_rate() -> TurnRate {
        TurnRate::saturating(Finite::or_zero(0.0))
    }

    #[test]
    fn heading_turn_is_capped_per_frame() {
        let from = Heading::wrap(Finite::or_zero(180.0));
        let to = Heading::wrap(Finite::or_zero(0.0));
        let (next, rate) = next_heading(from, zero_rate(), to, dt(1.0));
        assert!((next.get() - from.get()).abs() <= 3.0);
        assert!(rate.get().abs() <= 3.0);
    }

    #[test]
    fn closed_loop_heading_converges() {
        let mut heading = Heading::wrap(Finite::or_zero(0.0));
        let mut rate = zero_rate();
        let target = Heading::wrap(Finite::or_zero(130.0));
        for _ in 0..3000 {
            (heading, rate) = next_heading(heading, rate, target, dt(0.1));
        }
        assert!(heading.delta_to(target).get().abs() < 1.0);
    }

    #[test]
    fn closed_loop_depth_converges() {
        let mut depth = Depth::new(Finite::or_zero(100.0)).unwrap_or_else(|_| unreachable!());
        let mut rate = DescentRate::saturating(Finite::or_zero(0.0));
        let target = Depth::new(Finite::or_zero(300.0)).unwrap_or_else(|_| unreachable!());
        for _ in 0..6000 {
            let (next, next_rate) = next_depth(depth, rate, target, dt(0.1));
            depth = Depth::new(next).unwrap_or(depth);
            rate = next_rate;
        }
        assert!((depth.get() - 300.0).abs() < 2.0);
    }

    #[test]
    fn silent_caps_operating_speed() {
        let ordered = OrderRanges::speed(Finite::or_zero(20.0)).0;
        assert_eq!(operating_speed(ordered, NavigationMode::Silent).get(), 5.0);
        assert_eq!(operating_speed(ordered, NavigationMode::Normal).get(), 20.0);
    }
}
