//! C-05 の状態と、要求の受付・1 フレームの進め方。ECS の World に依存しない（実体への出し入れは `mod.rs`）。
//!
//! 出典: `docs/detailed-design/ownship.md` 2.2、2.3、2.4、3.4。

use bevy::prelude::{Component, Entity, Vec2};

use crate::acoustics::own_radiated_noise;
use crate::scenario::{Current, OwnStart};
use crate::submarine::arrival::{ArrivalTracker, Goals, Observed};
use crate::submarine::control::{
    ContactSpeed, CrossingDirection, DepthOrder, DescentRate, HoldCause, NavigationMode,
    OrderRanges, RangeAdjustment, SilentSwitch, SpeedOrder, StepDirection, TargetItem, TurnRate,
    mode_change, next_depth, next_heading, next_speed, next_trim, operating_speed, over_speed_cap,
    speed_as_order,
};
use crate::submarine::{
    Contacted, DepthTargetHeld, DepthTargetUpdated, HeadingTargetUpdated, ModeChanged,
    OrderReceiver, OwnShipFact, OwnShipOrder, SeaSample, SetDepth, SetHeading, SetSpeed,
    SilentSpeedLimited, SpeedTargetUpdated, StepTarget, SwitchSilent, ThermoclineCrossed,
};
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

/// サーモクラインの一方の側から、幅の外へ抜けたときの移り先と向き。
#[derive(Debug, Clone, Copy)]
struct LayerExit {
    to: LayerSide,
    direction: CrossingDirection,
}

/// 項目ごとの増減の動き（添字は `TargetItem` の宣言順）。
type StepAction = fn(&mut OwnShipState, StepDirection, &SeaSample) -> Vec<Box<dyn OwnShipFact>>;
const STEP_ACTIONS: [StepAction; 3] = [
    |state, direction, _| state.step_heading(direction),
    |state, direction, sea| state.step_depth(direction, sea),
    |state, direction, _| state.step_speed(direction),
];

/// 要求を 1 件ずつ状態に適用する受け手。出た出来事を出した順に溜める。
struct OrderApplication<'a> {
    state: &'a mut OwnShipState,
    sea: &'a SeaSample,
    facts: Vec<Box<dyn OwnShipFact>>,
}

impl OrderReceiver for OrderApplication<'_> {
    fn set_heading(&mut self, order: &SetHeading) {
        let facts: Vec<Box<dyn OwnShipFact>> =
            self.state.set_heading(order.heading, order.adjustment);
        self.facts.extend(facts);
    }

    fn set_depth(&mut self, order: &SetDepth) {
        let facts: Vec<Box<dyn OwnShipFact>> =
            self.state
                .set_depth(order.requested, order.adjustment, self.sea);
        self.facts.extend(facts);
    }

    fn set_speed(&mut self, order: &SetSpeed) {
        let facts: Vec<Box<dyn OwnShipFact>> = self.state.set_speed(order.speed, order.adjustment);
        self.facts.extend(facts);
    }

    fn step_target(&mut self, order: &StepTarget) {
        let facts: Vec<Box<dyn OwnShipFact>> =
            self.state
                .step_target(order.item, order.direction, self.sea);
        self.facts.extend(facts);
    }

    fn switch_silent(&mut self, order: &SwitchSilent) {
        let facts: Vec<Box<dyn OwnShipFact>> = self.state.switch_silent(order.switch);
        self.facts.extend(facts);
    }
}

impl OwnShipState {
    /// 準備（3.5）。速力 0 kt、目標は開始値、命令された速力は 0 kt、航行モードは通常、トリムは 0°。
    pub fn new(start: OwnStart) -> OwnShipState {
        let zero: Finite = Finite::or_zero(0.0);
        OwnShipState {
            heading: start.heading(),
            depth: start.depth(),
            speed: Speed::new(zero),
            trim: Trim::ZERO,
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

    /// 要求を 1 件受け付ける（OS-REQ-01〜05）。時計が止まっていても処理する。
    pub fn apply_order(
        &mut self,
        order: &dyn OwnShipOrder,
        sea: &SeaSample,
    ) -> Vec<Box<dyn OwnShipFact>> {
        let mut application: OrderApplication<'_> = OrderApplication {
            state: self,
            sea,
            facts: Vec::new(),
        };
        order.deliver(&mut application);
        application.facts
    }

    /// 増減は常に範囲内として扱う（ownship.md 2.2）。
    fn step_target(
        &mut self,
        item: TargetItem,
        direction: StepDirection,
        sea: &SeaSample,
    ) -> Vec<Box<dyn OwnShipFact>> {
        STEP_ACTIONS[item as usize](self, direction, sea)
    }

    fn step_heading(&mut self, direction: StepDirection) -> Vec<Box<dyn OwnShipFact>> {
        let next: Heading = OrderRanges::step_heading(direction, self.target_heading);
        self.set_heading(next, RangeAdjustment::InRange)
    }

    fn step_depth(
        &mut self,
        direction: StepDirection,
        sea: &SeaSample,
    ) -> Vec<Box<dyn OwnShipFact>> {
        let next: Depth = OrderRanges::step_depth(direction, self.target_depth);
        self.set_depth(
            OrderRanges::depth(Finite::or_zero(next.get())).0,
            RangeAdjustment::InRange,
            sea,
        )
    }

    fn step_speed(&mut self, direction: StepDirection) -> Vec<Box<dyn OwnShipFact>> {
        let next: SpeedOrder = OrderRanges::step_speed(direction, self.ordered_speed);
        self.set_speed(next, RangeAdjustment::InRange)
    }

    fn set_heading(
        &mut self,
        heading: Heading,
        adjustment: RangeAdjustment,
    ) -> Vec<Box<dyn OwnShipFact>> {
        self.target_heading = heading;
        self.arrivals.arm(TargetItem::Heading);
        vec![Box::new(HeadingTargetUpdated {
            new_target: heading,
            current: self.heading,
            adjustment,
        })]
    }

    fn set_depth(
        &mut self,
        requested: DepthOrder,
        adjustment: RangeAdjustment,
        sea: &SeaSample,
    ) -> Vec<Box<dyn OwnShipFact>> {
        // 海底の深度が引けないとき（SE-11）は、目標も出来事も変えずに要求を飛ばす。
        held_depth(requested, sea).map_or_else(Vec::new, |held| {
            self.target_depth = held.depth;
            self.arrivals.arm(TargetItem::Depth);
            // 留めたことは調整の種類に含めない（DE-06 は DepthTargetHeld で報告する）。
            let mut events: Vec<Box<dyn OwnShipFact>> = vec![Box::new(DepthTargetUpdated {
                new_target: held.depth,
                current: self.depth,
                adjustment,
            })];
            events.extend(held.cause.map(|cause| -> Box<dyn OwnShipFact> {
                Box::new(DepthTargetHeld {
                    requested,
                    held: held.depth,
                    cause,
                })
            }));
            events
        })
    }

    fn set_speed(
        &mut self,
        ordered: SpeedOrder,
        adjustment: RangeAdjustment,
    ) -> Vec<Box<dyn OwnShipFact>> {
        self.ordered_speed = ordered;
        self.arrivals.arm(TargetItem::Speed);
        let mut events: Vec<Box<dyn OwnShipFact>> = vec![Box::new(SpeedTargetUpdated {
            new_target: ordered,
            current: speed_as_order(self.speed),
            adjustment,
        })];
        events.extend(
            over_speed_cap(ordered, self.mode).map(|limit| -> Box<dyn OwnShipFact> {
                Box::new(SilentSpeedLimited {
                    requested: ordered,
                    limit,
                })
            }),
        );
        events
    }

    fn switch_silent(&mut self, switch: SilentSwitch) -> Vec<Box<dyn OwnShipFact>> {
        let wanted: NavigationMode = switch.target_mode();
        // 切り替えだけでは到達の待ちに入れない（U-OS-03）。同じモードへの切り替えは何もしない。
        mode_change(self.mode, wanted).map_or_else(Vec::new, |entered| self.enter_mode(entered))
    }

    /// 航行モードに入る。静粛航行に入ったときは、命令された速力が上限を超えていれば知らせる。
    fn enter_mode(&mut self, entered: NavigationMode) -> Vec<Box<dyn OwnShipFact>> {
        self.mode = entered;
        let mut events: Vec<Box<dyn OwnShipFact>> = vec![Box::new(ModeChanged { mode: entered })];
        events.extend(over_speed_cap(self.ordered_speed, entered).map(
            |limit| -> Box<dyn OwnShipFact> {
                Box::new(SilentSpeedLimited {
                    requested: self.ordered_speed,
                    limit,
                })
            },
        ));
        events
    }

    /// 1 フレーム進める（F3）。時計が止まっているフレームは何も変えない。
    /// `contacts` は物理エンジンが検出した接触の相手で、進むフレームだけ出来事にする。
    pub fn advance(
        &mut self,
        clock: MissionClock,
        sea: &SeaSample,
        contacts: Vec<Entity>,
    ) -> Vec<Box<dyn OwnShipFact>> {
        clock
            .running()
            .map_or_else(Vec::new, |dt| self.advance_while_running(dt, sea, contacts))
    }

    /// 時計が進んでいるフレームの 1 フレーム分の進み。止まっているときは呼ばれない。
    fn advance_while_running(
        &mut self,
        dt: FrameDeltaSeconds,
        sea: &SeaSample,
        contacts: Vec<Entity>,
    ) -> Vec<Box<dyn OwnShipFact>> {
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
        let mut events: Vec<Box<dyn OwnShipFact>> =
            self.arrivals.poll(&observed, &goals).into_facts();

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

        events.extend(self.detect_crossing(sea.thermocline).map(
            |direction| -> Box<dyn OwnShipFact> { Box::new(ThermoclineCrossed { direction }) },
        ));

        let ground: ContactSpeed = ground_speed(heading, speed, sea.current);
        for other in contacts {
            events.push(Box::new(Contacted {
                other,
                speed: ground,
            }));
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
        sea.seabed
            .filter(|seabed| depth > seabed.get())
            .into_iter()
            .for_each(|seabed| {
                depth = seabed.get().max(floor);
                self.descent_rate = self.descent_rate.not_down();
            });
        self.depth = Depth::new(Finite::or_zero(depth)).unwrap_or(self.depth);
    }

    /// サーモクラインの通過を検出する。最初の検出は、どちら側にいるかを決めるだけで出来事にしない。
    fn detect_crossing(&mut self, layer: Option<Depth>) -> Option<CrossingDirection> {
        let layer = layer?.get();
        let depth = self.depth.get();
        let band = THERMOCLINE_BAND.get();
        // 添字は LayerSide の宣言順（Shallow・Deep）。幅の外へ抜けたときだけ移り先を持つ。
        let exits: [Option<LayerExit>; 2] = [
            if depth > layer + band {
                Some(LayerExit {
                    to: LayerSide::Deep,
                    direction: CrossingDirection::UpToDown,
                })
            } else {
                None
            },
            if depth < layer - band {
                Some(LayerExit {
                    to: LayerSide::Shallow,
                    direction: CrossingDirection::DownToUp,
                })
            } else {
                None
            },
        ];
        // 側が決まっていないのは最初の検出だけで、そのときは出来事にせず今いる側を決める。
        let exit: Option<LayerExit> = self.layer_side.and_then(|side| exits[side as usize]);
        let initial: LayerSide = if depth < layer {
            LayerSide::Shallow
        } else {
            LayerSide::Deep
        };
        let current: LayerSide = self.layer_side.unwrap_or(initial);
        self.layer_side = Some(exit.map_or(current, |exit| exit.to));
        exit.map(|exit| exit.direction)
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
    let own_velocity: Vec2 = Vec2::new(own * heading_rad.sin(), own * heading_rad.cos());
    current.map_or(own_velocity, |current| {
        let drift = current.speed().get() * KNOT_TO_MPS;
        let drift_rad = current.heading().get().to_radians();
        own_velocity + Vec2::new(drift * drift_rad.sin(), drift * drift_rad.cos())
    })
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
