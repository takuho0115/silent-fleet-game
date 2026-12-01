//! C-05 の状態と、要求の受付・1 フレームの進め方。ECS の World に依存しない（実体への出し入れは `mod.rs`）。
//!
//! 出典: `docs/detailed-design/ownship.md` 2.2、2.3、2.4、3.4。

use bevy::prelude::{Component, Entity, Vec2};

use crate::acoustics::own_radiated_noise;
use crate::scenario::{Current, OwnStart};
use crate::submarine::arrival::{ArrivalTracker, Goals, Observed};
use crate::submarine::control::{
    ContactSpeed, CrossingDirection, DepthOrder, DescentRate, HoldCause, NavigationMode,
    OrderRanges, RangeAdjustment, SilentSpeedCheck, SilentSwitch, SpeedOrder, StepDirection,
    TargetItem, TargetValue, TurnRate, exceeds_silent_limit, next_depth, next_heading, next_speed,
    next_trim, operating_speed, silent_speed_limit, speed_as_order,
};
use crate::submarine::{OwnShipEvent, OwnShipOrder, SeaSample};
use crate::units::{
    Depth, Distance, Finite, FrameDeltaSeconds, Heading, HorizontalPosition, KNOT_TO_MPS,
    MissionClock, NoiseLevel, Position, Speed, Trim,
};

/// 目標深度を海底・氷盤から空ける間隔。初期値 30 m（U-OS-01）。
const DEPTH_MARGIN: Distance = Distance::from_const(30.0);
/// サーモクラインの通過の検出の幅。層の深度の上下この値を越えたときに通過とみなす（U-OS-04）。
const THERMOCLINE_BAND: Distance = Distance::from_const(2.0);

/// サーモクラインのどちら側にいるか。幅の内側にいる間は前の側を保つ（揺れで繰り返し出さない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerSide {
    Shallow,
    Deep,
}

/// 自艦の状態（3.4）。位置・速度を積分するのは物理エンジンではなくここである。
#[derive(Component, Debug, Clone, PartialEq)]
pub struct OwnShipState {
    pub(crate) heading: Heading,
    pub(crate) depth: Depth,
    pub(crate) speed: Speed,
    pub(crate) trim: Trim,
    pub(crate) position: HorizontalPosition,
    pub(crate) target_heading: Heading,
    pub(crate) target_depth: Depth,
    pub(crate) ordered_speed: SpeedOrder,
    pub(crate) mode: NavigationMode,
    pub(crate) heading_rate: TurnRate,
    pub(crate) descent_rate: DescentRate,
    pub(crate) arrivals: ArrivalTracker,
    layer_side: Option<LayerSide>,
}

/// 深度の許される範囲を決めた結果。
struct HeldDepth {
    depth: Depth,
    cause: Option<HoldCause>,
}

impl OwnShipState {
    /// 準備（3.5）。速力 0 kt、目標は開始値、命令された速力は 0 kt、航行モードは通常、トリムは 0°。
    pub fn new(start: OwnStart) -> OwnShipState {
        let zero: Finite = Finite::or_zero(0.0);
        OwnShipState {
            heading: start.heading(),
            depth: start.depth(),
            speed: Speed::new(zero),
            trim: Trim::new(zero).unwrap_or_else(|_| unreachable!("0 は範囲内")),
            position: start.position(),
            target_heading: start.heading(),
            target_depth: start.depth(),
            ordered_speed: OrderRanges::speed(zero).0,
            mode: NavigationMode::Normal,
            heading_rate: TurnRate::saturating(zero),
            descent_rate: DescentRate::saturating(zero),
            arrivals: ArrivalTracker::default(),
            layer_side: None,
        }
    }

    pub fn heading(&self) -> Heading {
        self.heading
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn speed(&self) -> Speed {
        self.speed
    }

    pub fn trim(&self) -> Trim {
        self.trim
    }

    pub fn target_heading(&self) -> Heading {
        self.target_heading
    }

    pub fn target_depth(&self) -> Depth {
        self.target_depth
    }

    /// 命令された速力。静粛航行の抑えを掛ける前。
    pub fn ordered_speed(&self) -> SpeedOrder {
        self.ordered_speed
    }

    /// 操艦に使う目標速力。静粛航行の間は 5 kt 以下。
    pub fn operating_speed(&self) -> Speed {
        operating_speed(self.ordered_speed, self.mode)
    }

    pub fn mode(&self) -> NavigationMode {
        self.mode
    }

    pub fn position(&self) -> Position {
        Position::new(self.position, self.depth)
    }

    /// 放射雑音。速力とモードから C-04 の関数で求める。
    pub fn noise(&self) -> NoiseLevel {
        own_radiated_noise(self.speed, self.mode)
    }

    /// 到達の待ちの件数。
    pub fn pending_arrivals(&self) -> crate::units::Count {
        self.arrivals.pending_count()
    }

    /// サーモクラインのどちら側にいるかを、出来事を出さずに決める。
    pub fn settle_layer_side(&mut self, layer: Option<Depth>) {
        let _ = self.detect_crossing(layer);
    }

    fn target_value(&self, item: TargetItem) -> TargetValue {
        match item {
            TargetItem::Heading => TargetValue::Heading(self.target_heading),
            TargetItem::Depth => TargetValue::Depth(self.target_depth),
            TargetItem::Speed => TargetValue::Speed(self.ordered_speed),
        }
    }

    fn current_value(&self, item: TargetItem) -> TargetValue {
        match item {
            TargetItem::Heading => TargetValue::Heading(self.heading),
            TargetItem::Depth => TargetValue::Depth(self.depth),
            TargetItem::Speed => TargetValue::Speed(speed_as_order(self.speed)),
        }
    }

    /// 要求を 1 件受け付ける（OS-REQ-01〜05）。時計が止まっていても処理する。
    pub fn apply_order(&mut self, order: OwnShipOrder, sea: &SeaSample) -> Vec<OwnShipEvent> {
        match order {
            OwnShipOrder::Heading(heading, adjustment) => self.set_heading(heading, adjustment),
            OwnShipOrder::Depth(depth, adjustment) => self.set_depth(depth, adjustment, sea),
            OwnShipOrder::Speed(speed, adjustment) => self.set_speed(speed, adjustment),
            OwnShipOrder::Step { item, direction } => self.step_target(item, direction, sea),
            OwnShipOrder::Silent(switch) => self.switch_silent(switch),
        }
    }

    /// 増減は常に範囲内として扱う（ownship.md 2.2）。
    fn step_target(
        &mut self,
        item: TargetItem,
        direction: StepDirection,
        sea: &SeaSample,
    ) -> Vec<OwnShipEvent> {
        let in_range = RangeAdjustment::InRange;
        match OrderRanges::step(item, direction, self.target_value(item)) {
            TargetValue::Heading(heading) => self.set_heading(heading, in_range),
            TargetValue::Depth(depth) => self.set_depth(
                OrderRanges::depth(Finite::or_zero(depth.get())).0,
                in_range,
                sea,
            ),
            TargetValue::Speed(speed) => self.set_speed(speed, in_range),
        }
    }

    fn set_heading(&mut self, heading: Heading, adjustment: RangeAdjustment) -> Vec<OwnShipEvent> {
        self.target_heading = heading;
        self.arrivals.arm(TargetItem::Heading);
        vec![self.target_updated(TargetValue::Heading(heading), adjustment)]
    }

    fn set_depth(
        &mut self,
        requested: DepthOrder,
        adjustment: RangeAdjustment,
        sea: &SeaSample,
    ) -> Vec<OwnShipEvent> {
        // 海底の深度が引けないとき（SE-11）は、目標も出来事も変えずに要求を飛ばす。
        let Some(held) = held_depth(requested, sea) else {
            return Vec::new();
        };
        self.target_depth = held.depth;
        self.arrivals.arm(TargetItem::Depth);
        // 留めたことは調整の種類に含めない（DE-06 は DepthTargetHeld で報告する）。
        let mut events: Vec<OwnShipEvent> =
            vec![self.target_updated(TargetValue::Depth(held.depth), adjustment)];
        if let Some(cause) = held.cause {
            events.push(OwnShipEvent::DepthTargetHeld {
                requested,
                held: held.depth,
                cause,
            });
        }
        events
    }

    fn set_speed(&mut self, ordered: SpeedOrder, adjustment: RangeAdjustment) -> Vec<OwnShipEvent> {
        self.ordered_speed = ordered;
        self.arrivals.arm(TargetItem::Speed);
        let mut events: Vec<OwnShipEvent> =
            vec![self.target_updated(TargetValue::Speed(ordered), adjustment)];
        if self.mode == NavigationMode::Silent
            && exceeds_silent_limit(ordered) == SilentSpeedCheck::OverLimit
        {
            events.push(OwnShipEvent::SilentSpeedLimited {
                requested: ordered,
                limit: silent_speed_limit(),
            });
        }
        events
    }

    fn switch_silent(&mut self, switch: SilentSwitch) -> Vec<OwnShipEvent> {
        let next: NavigationMode = match switch {
            SilentSwitch::Start => NavigationMode::Silent,
            SilentSwitch::Release => NavigationMode::Normal,
        };
        if next == self.mode {
            return Vec::new();
        }
        // 切り替えだけでは到達の待ちに入れない（U-OS-03）。
        self.mode = next;
        let mut events: Vec<OwnShipEvent> = vec![OwnShipEvent::ModeChanged(next)];
        if next == NavigationMode::Silent
            && exceeds_silent_limit(self.ordered_speed) == SilentSpeedCheck::OverLimit
        {
            events.push(OwnShipEvent::SilentSpeedLimited {
                requested: self.ordered_speed,
                limit: silent_speed_limit(),
            });
        }
        events
    }

    fn target_updated(&self, new_target: TargetValue, adjustment: RangeAdjustment) -> OwnShipEvent {
        OwnShipEvent::TargetUpdated {
            item: new_target.item(),
            new_target,
            current: self.current_value(new_target.item()),
            adjustment,
        }
    }

    /// 1 フレーム進める（F3）。時計が止まっているフレームは何も変えない。
    /// `contacts` は物理エンジンが検出した接触の相手で、進むフレームだけ出来事にする。
    pub fn advance(
        &mut self,
        clock: MissionClock,
        sea: &SeaSample,
        contacts: Vec<Entity>,
    ) -> Vec<OwnShipEvent> {
        let MissionClock::Running(dt) = clock else {
            return Vec::new();
        };
        let mut events: Vec<OwnShipEvent> = Vec::new();

        // 到達は、そのフレームの動きを加える前の状態で判定する。
        let observed: Observed = Observed {
            heading: self.heading,
            heading_rate: self.heading_rate,
            depth: self.depth,
            speed: self.speed,
        };
        let goals: Goals = Goals {
            heading: self.target_heading,
            depth: self.target_depth,
            speed: self.operating_speed(),
        };
        for value in self.arrivals.poll(&observed, &goals) {
            events.push(OwnShipEvent::Arrived {
                item: value.item(),
                value,
            });
        }

        let (heading, heading_rate): (Heading, TurnRate) =
            next_heading(self.heading, self.heading_rate, self.target_heading, dt);
        let (raw_depth, descent_rate): (Finite, DescentRate) =
            next_depth(self.depth, self.descent_rate, self.target_depth, dt);
        let speed: Speed = next_speed(self.speed, self.operating_speed(), dt);

        self.heading = heading;
        self.heading_rate = heading_rate;
        self.speed = speed;
        self.descent_rate = descent_rate;
        self.apply_depth_limits(raw_depth, sea);
        self.position = advanced_position(self.position, heading, speed, sea.current, dt);
        self.trim = next_trim(self.trim, self.descent_rate, speed, dt);

        if let Some(direction) = self.detect_crossing(sea.thermocline) {
            events.push(OwnShipEvent::ThermoclineCrossed { direction });
        }

        let ground: ContactSpeed = ground_speed(heading, speed, sea.current);
        for other in contacts {
            events.push(OwnShipEvent::Contacted {
                other,
                speed: ground,
            });
        }
        events
    }

    /// 水面・氷盤の下面より上へ出ず、海底より下へ抜けない。引けない値の制限は飛ばす（SE-11）。
    fn apply_depth_limits(&mut self, raw: Finite, sea: &SeaSample) {
        let floor = sea.ice_underside.map_or(0.0, Depth::get).max(0.0);
        let mut depth = raw.get();
        if depth < floor {
            depth = floor;
            self.descent_rate = self.descent_rate.not_up();
        }
        if let Some(seabed) = sea.seabed
            && depth > seabed.get()
        {
            depth = seabed.get().max(floor);
            self.descent_rate = self.descent_rate.not_down();
        }
        self.depth = Depth::new(Finite::or_zero(depth)).unwrap_or(self.depth);
    }

    /// サーモクラインの通過を検出する。最初の検出は、どちら側にいるかを決めるだけで出来事にしない。
    fn detect_crossing(&mut self, layer: Option<Depth>) -> Option<CrossingDirection> {
        let layer = layer?.get();
        let depth = self.depth.get();
        let band = THERMOCLINE_BAND.get();
        match self.layer_side {
            None => {
                self.layer_side = Some(if depth < layer {
                    LayerSide::Shallow
                } else {
                    LayerSide::Deep
                });
                None
            }
            Some(LayerSide::Shallow) if depth > layer + band => {
                self.layer_side = Some(LayerSide::Deep);
                Some(CrossingDirection::UpToDown)
            }
            Some(LayerSide::Deep) if depth < layer - band => {
                self.layer_side = Some(LayerSide::Shallow);
                Some(CrossingDirection::DownToUp)
            }
            Some(_) => None,
        }
    }
}

/// 下令された深度を、海底・氷盤から間隔を空けた範囲に留める（OS-REQ-02）。海底が引けなければ `None`。
fn held_depth(requested: DepthOrder, sea: &SeaSample) -> Option<HeldDepth> {
    let seabed = sea.seabed?.get();
    let margin = DEPTH_MARGIN.get();
    let lower = sea.ice_underside.map_or(0.0, |ice| ice.get() + margin);
    let upper = seabed - margin;
    let wanted = requested.get();
    let (value, cause) = if lower > upper {
        // 範囲が空のときは中間に留め、原因は海底とする（U-OS-02）。
        (((lower + upper) / 2.0).max(0.0), Some(HoldCause::Seabed))
    } else if wanted > upper {
        (upper, Some(HoldCause::Seabed))
    } else if wanted < lower {
        (lower, Some(HoldCause::Ice))
    } else {
        (wanted, None)
    };
    let depth: Depth = Depth::new(Finite::or_zero(value)).ok()?;
    Some(HeldDepth { depth, cause })
}

/// 艦の針路・速力と海流から、水平の対地速度（m/s。x = 東、y = 北）を求める。
fn ground_velocity(heading: Heading, speed: Speed, current: Option<Current>) -> Vec2 {
    let own = speed.to_mps().get();
    let heading_rad = heading.get().to_radians();
    let mut velocity: Vec2 = Vec2::new(own * heading_rad.sin(), own * heading_rad.cos());
    if let Some(current) = current {
        let drift = current.speed().get() * KNOT_TO_MPS;
        let drift_rad = current.heading().get().to_radians();
        velocity += Vec2::new(drift * drift_rad.sin(), drift * drift_rad.cos());
    }
    velocity
}

fn ground_speed(heading: Heading, speed: Speed, current: Option<Current>) -> ContactSpeed {
    let metres_per_second = ground_velocity(heading, speed, current).length();
    ContactSpeed::saturating(Finite::or_zero(metres_per_second / KNOT_TO_MPS))
}

fn advanced_position(
    from: HorizontalPosition,
    heading: Heading,
    speed: Speed,
    current: Option<Current>,
    dt: FrameDeltaSeconds,
) -> HorizontalPosition {
    let velocity: Vec2 = ground_velocity(heading, speed, current);
    HorizontalPosition::new(
        Finite::or_zero(from.east().get() + velocity.x * dt.get()),
        Finite::or_zero(from.north().get() + velocity.y * dt.get()),
    )
}
