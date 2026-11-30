//! C-05 の定義（RL-04 の唯一の正）と、自動操艦の制御則。Bevy にも rapier にも依存しない純関数。
//!
//! 座標の約束: 針路は北 = 0、時計回りが正（度）。深度は下が正（m）。
//! 出典: `docs/detailed-design/ownship.md` 2.4、3.2、3.3。

pub use crate::units::{DepthOrder, SpeedOrder};
use crate::units::{
    Depth, Finite, FrameDeltaSeconds, Heading, KNOT_TO_MPS, OutOfBounds, Speed, Trim,
};

/// 旋回率の上限（度/秒）。
const TURN_RATE_LIMIT: f32 = 3.0; // primitive-ok: 型定義に 旋回率 の型が無い
/// 深度の変化率の上限（m/秒）。
const DESCENT_RATE_LIMIT: f32 = 2.0; // primitive-ok: 型定義に 潜航率 の型が無い
/// 静粛航行の間、操艦に使う目標速力の上限（kt）。
const SILENT_SPEED_LIMIT: f32 = 5.0; // primitive-ok: 型定義に 静粛航行の速力の上限 の型が無い
/// 下令できる深度の上限（m）。
const DEPTH_ORDER_MAX: f32 = 600.0; // primitive-ok: 型定義に 下令の範囲 の型が無い
/// 下令できる速力の範囲（kt）。
const SPEED_ORDER_MIN: f32 = -5.0; // primitive-ok: 型定義に 下令の範囲 の型が無い
const SPEED_ORDER_MAX: f32 = 30.0; // primitive-ok: 型定義に 下令の範囲 の型が無い
/// 増減の幅。針路（度）・深度（m）・速力（kt）。
const HEADING_STEP: f32 = 10.0; // primitive-ok: 型定義に 増減の幅 の型が無い
const DEPTH_STEP: f32 = 25.0; // primitive-ok: 型定義に 増減の幅 の型が無い
const SPEED_STEP: f32 = 5.0; // primitive-ok: 型定義に 増減の幅 の型が無い

/// 針路偏差から目標旋回率を決める比例ゲイン（1/s）。
const HEADING_GAIN_PER_S: f32 = 0.15; // primitive-ok: 型定義に 制御ゲイン の型が無い
/// 深度偏差から目標潜航率を決める比例ゲイン（1/s）。
const DEPTH_GAIN_PER_S: f32 = 0.10; // primitive-ok: 型定義に 制御ゲイン の型が無い
/// 旋回率・潜航率・速力を目標へ寄せる時定数（秒）。大きいほど慣性が目立つ。
const YAW_RATE_TAU_S: f32 = 3.0; // primitive-ok: 型定義に 時定数 の型が無い
const DESCENT_RATE_TAU_S: f32 = 3.0; // primitive-ok: 型定義に 時定数 の型が無い
const SPEED_TAU_S: f32 = 20.0; // primitive-ok: 型定義に 時定数 の型が無い
/// 推進器・舵が出せる加速度の上限。
const MAX_YAW_ACCEL_DEG_S2: f32 = 1.0; // primitive-ok: 型定義に 加速度 の型が無い
const MAX_VERTICAL_ACCEL_M_S2: f32 = 0.7; // primitive-ok: 型定義に 加速度 の型が無い
const MAX_FORWARD_ACCEL_M_S2: f32 = 0.3; // primitive-ok: 型定義に 加速度 の型が無い

/// トリムの上限（度）。`Trim` の範囲と同じ。
const TRIM_LIMIT_DEG: f32 = 12.0; // primitive-ok: 型定義に トリム の上限の型が無い
/// 潜航率 1 m/s あたりのトリム（度）。
const TRIM_PER_DESCENT_MPS_DEG: f32 = 5.0; // primitive-ok: 型定義に 係数 の型が無い
/// 前進速力がこの値（m/s）以上でトリムが全開になる。止まっている艦は傾けない。
const TRIM_FULL_AT_SPEED_MPS: f32 = 3.0; // primitive-ok: 型定義に 係数 の型が無い
/// トリムが目標に追いつく速さ（1/s）。
const TRIM_RESPONSE_PER_S: f32 = 0.8; // primitive-ok: 型定義に 係数 の型が無い

/// 入力から作る値は有限のはずだが、万一の NaN・無限大でもパニックさせない（RL-09）。
pub(crate) fn finite_or_zero(raw: f32) -> Finite { // primitive-ok: 計算の途中値を型に戻す入口
    Finite::new(raw)
        .or_else(|_| Finite::new(0.0))
        .unwrap_or_else(|_| unreachable!("0.0 は有限"))
}

/// 航行モード。放射雑音（C-04）と速力の上限が参照する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationMode {
    Normal,
    Silent,
}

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

/// 項目ごとの目標値。出来事（OS-EV-01、OS-EV-05）と増減の入出力が運ぶ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TargetValue {
    Heading(Heading),
    Depth(Depth),
    Speed(SpeedOrder),
}

impl TargetValue {
    pub fn item(self) -> TargetItem {
        match self {
            TargetValue::Heading(_) => TargetItem::Heading,
            TargetValue::Depth(_) => TargetItem::Depth,
            TargetValue::Speed(_) => TargetItem::Speed,
        }
    }
}

/// 接触したときの速さ（kt。自艦の対地の速さ）。0 以上。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct ContactSpeed(f32); // primitive-ok: 型定義に ContactSpeed の型が無い（設計 3.2 が C-05 の型とする）

impl ContactSpeed {
    pub fn new(raw: Finite) -> Result<ContactSpeed, OutOfBounds> {
        if raw.get() >= 0.0 { Ok(ContactSpeed(raw.get())) } else { Err(OutOfBounds) }
    }

    /// 負は 0 に丸める。
    pub fn saturating(raw: Finite) -> ContactSpeed {
        ContactSpeed(raw.get().max(0.0))
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に ContactSpeed の型が無い
        self.0
    }
}

/// 旋回率（度/秒）。時計回りが正。上限は 3°/秒で、範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct TurnRate(f32); // primitive-ok: 型定義に 旋回率 の型が無い

impl TurnRate {
    pub fn saturating(raw: Finite) -> TurnRate {
        TurnRate(raw.get().clamp(-TURN_RATE_LIMIT, TURN_RATE_LIMIT))
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に 旋回率 の型が無い
        self.0
    }
}

/// 潜航率（m/秒）。下向きが正。上限は 2 m/秒で、範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct DescentRate(f32); // primitive-ok: 型定義に 潜航率 の型が無い

impl DescentRate {
    pub fn saturating(raw: Finite) -> DescentRate {
        DescentRate(raw.get().clamp(-DESCENT_RATE_LIMIT, DESCENT_RATE_LIMIT))
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に 潜航率 の型が無い
        self.0
    }

    /// 向きだけを残し、上向きの分を 0 にする。
    pub(crate) fn not_up(self) -> DescentRate {
        DescentRate(self.0.max(0.0))
    }

    pub(crate) fn not_down(self) -> DescentRate {
        DescentRate(self.0.min(0.0))
    }
}

/// 静粛航行の速力の上限。
pub fn silent_speed_limit() -> Speed {
    Speed::new(finite_or_zero(SILENT_SPEED_LIMIT))
}

/// 下令の丸め（3.3）。純粋な関数。
pub struct OrderRanges;

impl OrderRanges {
    /// 針路は折り返す。
    pub fn heading(raw: Finite) -> Heading {
        Heading::wrap(raw)
    }

    /// 深度は 0〜600 m の端に丸める。
    pub fn depth(raw: Finite) -> DepthOrder {
        let clamped: Finite = finite_or_zero(raw.get().clamp(0.0, DEPTH_ORDER_MAX));
        DepthOrder::new(clamped).unwrap_or_else(|_| unreachable!("丸めた値は範囲内"))
    }

    /// 速力は −5〜30 kt の端に丸める。
    pub fn speed(raw: Finite) -> SpeedOrder {
        let clamped: Finite = finite_or_zero(raw.get().clamp(SPEED_ORDER_MIN, SPEED_ORDER_MAX));
        SpeedOrder::new(clamped).unwrap_or_else(|_| unreachable!("丸めた値は範囲内"))
    }

    /// 現在の目標値に決まった幅を足し引きして丸める。項目と値の種類が合わないときは値を変えない。
    pub fn step(item: TargetItem, direction: StepDirection, current: TargetValue) -> TargetValue {
        let sign = match direction {
            StepDirection::Increase => 1.0,
            StepDirection::Decrease => -1.0,
        };
        match (item, current) {
            (TargetItem::Heading, TargetValue::Heading(heading)) => {
                TargetValue::Heading(Heading::wrap(finite_or_zero(heading.get() + sign * HEADING_STEP)))
            }
            (TargetItem::Depth, TargetValue::Depth(depth)) => {
                let moved: DepthOrder = OrderRanges::depth(finite_or_zero(depth.get() + sign * DEPTH_STEP));
                let stepped: Depth = Depth::new(finite_or_zero(moved.get())).unwrap_or(depth);
                TargetValue::Depth(stepped)
            }
            (TargetItem::Speed, TargetValue::Speed(speed)) => {
                TargetValue::Speed(OrderRanges::speed(finite_or_zero(speed.get() + sign * SPEED_STEP)))
            }
            (_, unchanged) => unchanged,
        }
    }
}

/// 現在の速力を下令の範囲に丸めた値。出来事の「現在値」に使う。
pub fn speed_as_order(speed: Speed) -> SpeedOrder {
    OrderRanges::speed(finite_or_zero(speed.get()))
}

/// 静粛航行の抑えを掛けた後の目標速力。
pub fn operating_speed(ordered: SpeedOrder, mode: NavigationMode) -> Speed {
    let raw = match mode {
        NavigationMode::Normal => ordered.get(),
        NavigationMode::Silent => ordered.get().min(SILENT_SPEED_LIMIT),
    };
    Speed::new(finite_or_zero(raw))
}

/// 静粛航行の上限を超える命令か。
pub fn exceeds_silent_limit(ordered: SpeedOrder) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
    ordered.get() > SILENT_SPEED_LIMIT
}

/// 旋回を 1 フレーム進める。針路偏差から目標旋回率を決め、加速度を上限で頭打ちにして積分する。
pub fn next_heading(
    heading: Heading,
    rate: TurnRate,
    target: Heading,
    dt: FrameDeltaSeconds,
) -> (Heading, TurnRate) {
    let error = heading.delta_to(target).get();
    let desired = (error * HEADING_GAIN_PER_S).clamp(-TURN_RATE_LIMIT, TURN_RATE_LIMIT);
    let accel = ((desired - rate.get()) / YAW_RATE_TAU_S).clamp(-MAX_YAW_ACCEL_DEG_S2, MAX_YAW_ACCEL_DEG_S2);
    let next_rate: TurnRate = TurnRate::saturating(finite_or_zero(rate.get() + accel * dt.get()));
    let next: Heading = Heading::wrap(finite_or_zero(heading.get() + next_rate.get() * dt.get()));
    (next, next_rate)
}

/// 深度の変化を 1 フレーム進める。水面・氷盤・海底の制限は呼び出し側が掛ける。
pub fn next_depth(depth: Depth, rate: DescentRate, target: Depth, dt: FrameDeltaSeconds) -> (Finite, DescentRate) {
    let error = target.get() - depth.get();
    let desired = (error * DEPTH_GAIN_PER_S).clamp(-DESCENT_RATE_LIMIT, DESCENT_RATE_LIMIT);
    let accel =
        ((desired - rate.get()) / DESCENT_RATE_TAU_S).clamp(-MAX_VERTICAL_ACCEL_M_S2, MAX_VERTICAL_ACCEL_M_S2);
    let next_rate: DescentRate = DescentRate::saturating(finite_or_zero(rate.get() + accel * dt.get()));
    (finite_or_zero(depth.get() + next_rate.get() * dt.get()), next_rate)
}

/// 速力を 1 フレーム進める。
pub fn next_speed(speed: Speed, target: Speed, dt: FrameDeltaSeconds) -> Speed {
    let max_accel_kt = MAX_FORWARD_ACCEL_M_S2 / KNOT_TO_MPS;
    let accel = ((target.get() - speed.get()) / SPEED_TAU_S).clamp(-max_accel_kt, max_accel_kt);
    Speed::new(finite_or_zero(speed.get() + accel * dt.get()))
}

/// 潜航率と前進速力からトリム（艦首上げが正）を 1 フレーム進める。潜航中は艦首が下がる。
pub fn next_trim(trim: Trim, descent: DescentRate, speed: Speed, dt: FrameDeltaSeconds) -> Trim {
    let authority = (speed.to_mps().get().abs() / TRIM_FULL_AT_SPEED_MPS).clamp(0.0, 1.0);
    let target = (-descent.get() * TRIM_PER_DESCENT_MPS_DEG * authority).clamp(-TRIM_LIMIT_DEG, TRIM_LIMIT_DEG);
    let blend = (TRIM_RESPONSE_PER_S * dt.get()).clamp(0.0, 1.0);
    let next = (trim.get() + (target - trim.get()) * blend).clamp(-TRIM_LIMIT_DEG, TRIM_LIMIT_DEG);
    Trim::new(finite_or_zero(next)).unwrap_or(trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(secs: f32) -> FrameDeltaSeconds { // primitive-ok: 試験用の値
        FrameDeltaSeconds::new(finite_or_zero(secs)).unwrap_or_else(|_| unreachable!())
    }

    #[test]
    fn heading_turn_is_capped_per_frame() {
        let from: Heading = Heading::wrap(finite_or_zero(180.0));
        let to: Heading = Heading::wrap(finite_or_zero(0.0));
        let (next, rate): (Heading, TurnRate) = next_heading(from, TurnRate::default(), to, dt(1.0));
        assert!((next.get() - from.get()).abs() <= 3.0);
        assert!(rate.get().abs() <= 3.0);
    }

    #[test]
    fn closed_loop_heading_converges() {
        let mut heading: Heading = Heading::wrap(finite_or_zero(0.0));
        let mut rate: TurnRate = TurnRate::default();
        let target: Heading = Heading::wrap(finite_or_zero(130.0));
        for _ in 0..3000 {
            (heading, rate) = next_heading(heading, rate, target, dt(0.1));
        }
        assert!(heading.delta_to(target).get().abs() < 1.0);
    }

    #[test]
    fn closed_loop_depth_converges() {
        let mut depth: Depth = Depth::new(finite_or_zero(100.0)).unwrap_or_else(|_| unreachable!());
        let mut rate: DescentRate = DescentRate::default();
        let target: Depth = Depth::new(finite_or_zero(300.0)).unwrap_or_else(|_| unreachable!());
        for _ in 0..6000 {
            let (next, next_rate): (Finite, DescentRate) = next_depth(depth, rate, target, dt(0.1));
            depth = Depth::new(next).unwrap_or(depth);
            rate = next_rate;
        }
        assert!((depth.get() - 300.0).abs() < 2.0);
    }

    #[test]
    fn silent_caps_operating_speed() {
        let ordered: SpeedOrder = OrderRanges::speed(finite_or_zero(20.0));
        assert_eq!(operating_speed(ordered, NavigationMode::Silent).get(), 5.0);
        assert_eq!(operating_speed(ordered, NavigationMode::Normal).get(), 20.0);
    }
}
