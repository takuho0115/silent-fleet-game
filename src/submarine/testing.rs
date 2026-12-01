//! C-05 の試験用ハーネス（feature `test-support`）。ECS の World に自艦を準備し、要求と 1 フレームの進行を呼ぶ。
//! 海は C-03 を使わず、試験が指定する一様な値（`SeaSample`）で置き換える。

use bevy::prelude::*;

use super::control::{
    ContactSpeed, CrossingDirection, DepthOrder, HoldCause, NavigationMode, OrderRanges,
    RangeAdjustment, SilentSwitch, SpeedOrder, TargetItem, TurnRate, speed_as_order,
};
use super::{
    Contacted, DepthArrived, DepthTargetHeld, DepthTargetUpdated, HeadingArrived,
    HeadingTargetUpdated, ModeChanged, OwnShip, OwnShipFact, OwnShipOrder, OwnShipReceiver,
    OwnShipState, PendingContacts, SeaSample, SetDepth, SetHeading, SetSpeed, SilentSpeedLimited,
    SpeedArrived, SpeedTargetUpdated, SwitchSilent, ThermoclineCrossed, prepare, run_advance,
    run_orders, teardown,
};
use crate::scenario::{Current, OwnStart};
use crate::terrain::Seabed;
use crate::units::{
    Count, Depth, Distance, Finite, Heading, HeadingDelta, HorizontalPosition, MissionClock,
    Presence, SignedMetres, Speed, Trim, VerticalDirection,
};

const DEFAULT_DEPTH: Depth = Depth::from_const(100.0);
const DEFAULT_SEABED: Depth = Depth::from_const(1000.0);
const SETTLE_FRAME_LIMIT: Count = Count::from_const(20_000);

/// 航行モードごとの、沈黙の切り替え。宣言順（`Normal`、`Silent`）の添字で引く。
const SILENT_SWITCH: [SilentSwitch; 2] = [SilentSwitch::Start, SilentSwitch::Release];

/// 自艦の有無から、「居ない」（完了）の判定を引く。宣言順（`Present`、`Absent`）の添字で引く。
const DONE_FROM_EXISTS: [Presence; 2] = [Presence::Absent, Presence::Present];

/// 結合試験用。ECS の自艦の位置・深度・速力を直接置き、Transform も合わせる。
/// 到達の待ち・目標は変えない。自艦が無ければ何もしない。本番のコードからは呼べない（feature `test-support`）。
pub fn place_own_ship(world: &mut World, position: HorizontalPosition, depth: Depth, speed: Speed) {
    let found: Option<Entity> = world
        .query_filtered::<Entity, With<OwnShip>>()
        .iter(world)
        .next();
    found.into_iter().for_each(|entity| {
        world
            .get_mut::<OwnShipState>(entity)
            .into_iter()
            .for_each(|mut state| {
                state.position = position;
                state.depth = depth;
                state.speed = speed;
                state.ordered_speed = speed_as_order(speed);
                state.target_depth = depth;
            });
        super::refresh(world, entity);
    });
}

/// 位置の見え方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionView {
    position: HorizontalPosition,
}

impl PositionView {
    pub fn east_m(&self) -> Finite {
        self.position.east()
    }

    pub fn north_m(&self) -> Finite {
        self.position.north()
    }
}

/// 接触の出来事の見え方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactView {
    other: Entity,
    speed: ContactSpeed,
}

impl ContactView {
    pub fn speed_kt(&self) -> ContactSpeed {
        self.speed
    }

    pub fn other(&self) -> Entity {
        self.other
    }
}

/// C-05 が出した出来事の記録（試験が出た順に読む形）。`record_own_ship` で作る。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordedOwnShip {
    HeadingTargetUpdated {
        new_target: crate::units::Heading,
        current: crate::units::Heading,
        adjustment: RangeAdjustment,
    },
    DepthTargetUpdated {
        new_target: crate::units::Depth,
        current: crate::units::Depth,
        adjustment: RangeAdjustment,
    },
    SpeedTargetUpdated {
        new_target: SpeedOrder,
        current: SpeedOrder,
        adjustment: RangeAdjustment,
    },
    SilentSpeedLimited {
        requested: SpeedOrder,
        limit: crate::units::Speed,
    },
    DepthTargetHeld {
        requested: DepthOrder,
        held: crate::units::Depth,
        cause: HoldCause,
    },
    ModeChanged(NavigationMode),
    HeadingArrived(crate::units::Heading),
    DepthArrived(crate::units::Depth),
    SpeedArrived(SpeedOrder),
    ThermoclineCrossed(CrossingDirection),
    Contacted {
        other: Entity,
        speed: ContactSpeed,
    },
}

/// 出来事を出した順に記録する受け手。全部の記録（`out`）と、読み取り用の種類ごとの並びを持つ。
/// 種類を後から記録の値で読み分けると `match` が要るため、受け取るときに種類ごとの並びへも入れる。
#[derive(Debug, Default)]
struct OwnShipRecorder {
    out: Vec<RecordedOwnShip>,
    arrivals: Vec<(TargetItem, RecordedOwnShip)>,
    contacts: Vec<ContactView>,
    thermoclines: Vec<CrossingDirection>,
}

impl OwnShipReceiver for OwnShipRecorder {
    fn heading_target_updated(&mut self, event: &HeadingTargetUpdated) {
        self.out.push(RecordedOwnShip::HeadingTargetUpdated {
            new_target: event.new_target,
            current: event.current,
            adjustment: event.adjustment,
        });
    }

    fn depth_target_updated(&mut self, event: &DepthTargetUpdated) {
        self.out.push(RecordedOwnShip::DepthTargetUpdated {
            new_target: event.new_target,
            current: event.current,
            adjustment: event.adjustment,
        });
    }

    fn speed_target_updated(&mut self, event: &SpeedTargetUpdated) {
        self.out.push(RecordedOwnShip::SpeedTargetUpdated {
            new_target: event.new_target,
            current: event.current,
            adjustment: event.adjustment,
        });
    }

    fn silent_speed_limited(&mut self, event: &SilentSpeedLimited) {
        self.out.push(RecordedOwnShip::SilentSpeedLimited {
            requested: event.requested,
            limit: event.limit,
        });
    }

    fn depth_target_held(&mut self, event: &DepthTargetHeld) {
        self.out.push(RecordedOwnShip::DepthTargetHeld {
            requested: event.requested,
            held: event.held,
            cause: event.cause,
        });
    }

    fn mode_changed(&mut self, event: &ModeChanged) {
        self.out.push(RecordedOwnShip::ModeChanged(event.mode));
    }

    fn heading_arrived(&mut self, event: &HeadingArrived) {
        let arrival = RecordedOwnShip::HeadingArrived(event.heading);
        self.out.push(arrival);
        self.arrivals.push((TargetItem::Heading, arrival));
    }

    fn depth_arrived(&mut self, event: &DepthArrived) {
        let arrival = RecordedOwnShip::DepthArrived(event.depth);
        self.out.push(arrival);
        self.arrivals.push((TargetItem::Depth, arrival));
    }

    fn speed_arrived(&mut self, event: &SpeedArrived) {
        let arrival = RecordedOwnShip::SpeedArrived(event.speed);
        self.out.push(arrival);
        self.arrivals.push((TargetItem::Speed, arrival));
    }

    fn thermocline_crossed(&mut self, event: &ThermoclineCrossed) {
        self.out
            .push(RecordedOwnShip::ThermoclineCrossed(event.direction));
        self.thermoclines.push(event.direction);
    }

    fn contacted(&mut self, event: &Contacted) {
        self.out.push(RecordedOwnShip::Contacted {
            other: event.other,
            speed: event.speed,
        });
        self.contacts.push(ContactView {
            other: event.other,
            speed: event.speed,
        });
    }
}

/// 出来事の並びを、試験が読む記録にする。
pub fn record_own_ship(events: &[Box<dyn OwnShipFact>]) -> Vec<RecordedOwnShip> {
    let mut recorder: OwnShipRecorder = OwnShipRecorder::default();
    events.iter().for_each(|fact| fact.deliver(&mut recorder));
    recorder.out
}

/// 位置・速度・トリム・到達の待ち・通過の検出の控え。止まっている間に何も変わらないことの確認に使う。
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    state: OwnShipState,
    pending_contacts: Count,
}

pub struct OwnShipHarness {
    world: World,
    ship: Option<Entity>,
    sea: SeaSample,
    log: OwnShipRecorder,
}

impl OwnShipHarness {
    fn build(heading: Heading, depth: Depth, sea: SeaSample) -> OwnShipHarness {
        let zero = Finite::or_zero(0.0);
        let start: OwnStart = OwnStart::new(
            HorizontalPosition::new(zero, zero),
            heading,
            depth,
            Speed::new(zero),
        );
        let mut world: World = World::new();
        let ship: Option<Entity> = prepare(&mut world, Some(start)).ok();
        OwnShipHarness {
            world,
            ship,
            sea,
            log: OwnShipRecorder::default(),
        }
    }

    fn default_sea() -> SeaSample {
        SeaSample {
            seabed: Some(DEFAULT_SEABED),
            ..SeaSample::default()
        }
    }

    fn north_heading() -> Heading {
        Heading::wrap(Finite::or_zero(0.0))
    }

    fn state(&self) -> &OwnShipState {
        let ship: Entity = self.ship.expect("own ship prepared");
        self.world
            .get::<OwnShipState>(ship)
            .expect("own ship state")
    }

    fn modify(&mut self, mut change: impl FnMut(&mut OwnShipState)) {
        let ship: Entity = self.ship.expect("own ship prepared");
        self.world
            .get_mut::<OwnShipState>(ship)
            .into_iter()
            .for_each(|mut state| change(&mut state));
    }

    // ---- 準備 ----

    pub fn with_sea(
        seabed: Option<Depth>,
        ice_underside: Option<Depth>,
        heading: Heading,
        depth: Depth,
    ) -> Self {
        let sea: SeaSample = SeaSample {
            seabed,
            ice_underside,
            ..SeaSample::default()
        };
        OwnShipHarness::build(heading, depth, sea)
    }

    pub fn at_rest(heading: Heading) -> Self {
        OwnShipHarness::build(heading, DEFAULT_DEPTH, OwnShipHarness::default_sea())
    }

    pub fn at_heading(heading: Heading) -> Self {
        OwnShipHarness::at_rest(heading)
    }

    pub fn at_depth(depth: Depth) -> Self {
        OwnShipHarness::build(
            OwnShipHarness::north_heading(),
            depth,
            OwnShipHarness::default_sea(),
        )
    }

    /// 偏差を作る基準の針路は 180°。北を跨がず、偏差の符号が針路の増減に写る。
    pub fn with_heading_deviation(deviation: HeadingDelta, turn_rate: TurnRate) -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(Heading::wrap(Finite::or_zero(180.0)));
        h.modify(|s| {
            s.target_heading = Heading::wrap(Finite::or_zero(180.0 + deviation.get()));
            s.heading_rate = turn_rate;
            s.arrivals.arm(TargetItem::Heading);
        });
        h
    }

    /// 水面から目標深度までの偏差を作る。
    pub fn with_depth_deviation(deviation: Distance) -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_depth(Depth::from_const(0.0));
        h.modify(|s| {
            s.target_depth =
                Depth::saturating(Finite::or_zero(deviation.get().min(DepthOrder::MAX.get())));
            s.arrivals.arm(TargetItem::Depth);
        });
        h
    }

    /// 停止から、命令された速力までの偏差を作る。
    pub fn with_speed_deviation(deviation: Speed) -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(OwnShipHarness::north_heading());
        h.modify(|s| {
            s.ordered_speed = OrderRanges::speed(Finite::or_zero(deviation.get())).0;
            s.arrivals.arm(TargetItem::Speed);
        });
        h
    }

    pub fn add_depth_deviation(&mut self, deviation: SignedMetres) {
        self.modify(|s| {
            let wanted = (s.depth.get() + deviation.get()).clamp(0.0, DepthOrder::MAX.get());
            s.target_depth = Depth::saturating(Finite::or_zero(wanted));
            s.arrivals.arm(TargetItem::Depth);
        });
    }

    pub fn silent_with_ordered_speed(order: SpeedOrder) -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(OwnShipHarness::north_heading());
        let _ = h.send(SwitchSilent {
            switch: SilentSwitch::Start,
        });
        let _ = h.send(SetSpeed {
            speed: order,
            adjustment: RangeAdjustment::InRange,
        });
        h
    }

    /// 目標と現在が一致した巡航。
    pub fn cruising(speed: Speed, heading: Heading) -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(heading);
        h.modify(|s| {
            s.speed = speed;
            s.ordered_speed = speed_as_order(speed);
        });
        h
    }

    pub fn under_ice(underside: Depth, depth: Depth) -> Self {
        let sea: SeaSample = SeaSample {
            ice_underside: Some(underside),
            ..OwnShipHarness::default_sea()
        };
        OwnShipHarness::build(OwnShipHarness::north_heading(), depth, sea)
    }

    /// ポリニアの直上。氷盤の下面は「なし」として引ける。
    pub fn under_ice_above_polynya(_underside: Depth) -> Self {
        OwnShipHarness::build(
            OwnShipHarness::north_heading(),
            Depth::from_const(80.0),
            OwnShipHarness::default_sea(),
        )
    }

    /// 海底へ向かって進み続ける。目標深度は、下令の留めを通さず最深にしておく。
    pub fn heading_into_seabed(seabed: Depth) -> Self {
        let sea: SeaSample = SeaSample {
            seabed: Some(seabed),
            ..SeaSample::default()
        };
        let mut h: OwnShipHarness =
            OwnShipHarness::build(OwnShipHarness::north_heading(), DEFAULT_DEPTH, sea);
        h.modify(|s| {
            s.target_depth = Depth::from_const(DepthOrder::MAX.get());
            s.speed = Speed::new(Finite::or_zero(10.0));
            s.ordered_speed = OrderRanges::speed(Finite::or_zero(10.0)).0;
        });
        h
    }

    pub fn drifting_with_current(heading: Heading, speed: Speed) -> Self {
        let current: Option<Current> = Current::new(heading, speed);
        let sea: SeaSample = SeaSample {
            current,
            ..OwnShipHarness::default_sea()
        };
        OwnShipHarness::build(OwnShipHarness::north_heading(), DEFAULT_DEPTH, sea)
    }

    /// 物理が海底との接触を検出した状態。時計が進むフレームで出来事になる。
    pub fn touching_seabed_pending() -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(OwnShipHarness::north_heading());
        let seabed: Entity = h.world.spawn(Seabed).id();
        h.world
            .get_resource_mut::<PendingContacts>()
            .into_iter()
            .for_each(|mut pending| pending.push(seabed));
        h
    }

    pub fn at_depth_with_thermocline(layer: Depth, start: Depth) -> Self {
        let sea: SeaSample = SeaSample {
            thermocline: Some(layer),
            ..OwnShipHarness::default_sea()
        };
        let mut h: OwnShipHarness =
            OwnShipHarness::build(OwnShipHarness::north_heading(), start, sea);
        let layer: Option<Depth> = h.sea.thermocline;
        h.modify(|s| s.settle_layer_side(layer));
        h
    }

    /// 海洋環境が無い状態（引けない値は全部「なし」）。
    pub fn without_ocean_environment(depth: Depth) -> Self {
        OwnShipHarness::build(OwnShipHarness::north_heading(), depth, SeaSample::default())
    }

    pub fn prepared_from_scenario_start(heading: Heading, depth: Depth) -> Self {
        OwnShipHarness::build(heading, depth, OwnShipHarness::default_sea())
    }

    /// 海域定義に自艦の開始が無い（C-02 の不整合）。
    pub fn prepare_with_missing_start() -> Self {
        let mut world: World = World::new();
        let ship: Option<Entity> = prepare(&mut world, None).ok();
        OwnShipHarness {
            world,
            ship,
            sea: SeaSample::default(),
            log: OwnShipRecorder::default(),
        }
    }

    pub fn teardown(&mut self) {
        teardown(&mut self.world);
        self.ship = None;
    }

    // ---- 要求 ----

    /// 1 件送り、そのフレームで出た出来事を返す。
    pub fn send(&mut self, order: impl OwnShipOrder + 'static) -> Vec<RecordedOwnShip> {
        let sea: SeaSample = self.sea;
        let boxed: Box<dyn OwnShipOrder> = Box::new(order);
        let events: Vec<Box<dyn OwnShipFact>> = run_orders(&mut self.world, vec![boxed], &|_| sea);
        let recorded: Vec<RecordedOwnShip> = record_own_ship(&events);
        events.iter().for_each(|fact| fact.deliver(&mut self.log));
        recorded
    }

    pub fn order_heading(&mut self, heading: Heading) {
        let _ = self.send(SetHeading {
            heading,
            adjustment: RangeAdjustment::InRange,
        });
    }

    pub fn order_depth(&mut self, depth: DepthOrder) {
        let _ = self.send(SetDepth {
            requested: depth,
            adjustment: RangeAdjustment::InRange,
        });
    }

    pub fn order_speed_only(&mut self, speed: SpeedOrder) {
        let _ = self.send(SetSpeed {
            speed,
            adjustment: RangeAdjustment::InRange,
        });
    }

    pub fn toggle_silent(&mut self) {
        let switch: SilentSwitch = SILENT_SWITCH[self.mode() as usize];
        let _ = self.send(SwitchSilent { switch });
    }

    // ---- 進行 ----

    pub fn step(&mut self, clock: MissionClock) {
        let sea: SeaSample = self.sea;
        let events: Vec<Box<dyn OwnShipFact>> = run_advance(&mut self.world, clock, &|_| sea);
        events.iter().for_each(|fact| fact.deliver(&mut self.log));
    }

    /// 到達の待ちと接触の待ちが空になるまで進める。少なくとも 1 フレームは進める。
    pub fn run_until_settled(&mut self, clock: MissionClock) {
        for _ in 0..SETTLE_FRAME_LIMIT.get() {
            self.step(clock);
            let contacts: Count = self
                .world
                .get_resource::<PendingContacts>()
                .map_or(Count::ZERO, PendingContacts::len);
            if self.pending_arrival_count() == Count::ZERO && contacts == Count::ZERO {
                break;
            }
        }
    }

    pub fn position_after_stop_frames(&mut self, frames: Count) -> PositionView {
        for _ in 0..frames.get() {
            self.step(MissionClock::stopped());
        }
        self.position()
    }

    // ---- 読み取り ----

    pub fn target_heading(&self) -> Heading {
        self.state().target_heading()
    }

    pub fn target_depth(&self) -> Depth {
        self.state().target_depth()
    }

    pub fn ordered_speed(&self) -> SpeedOrder {
        self.state().ordered_speed()
    }

    pub fn operating_speed(&self) -> Speed {
        self.state().operating_speed()
    }

    pub fn mode(&self) -> NavigationMode {
        self.state().mode()
    }

    pub fn heading(&self) -> Heading {
        self.state().heading()
    }

    pub fn heading_deg(&self) -> Heading {
        self.state().heading()
    }

    pub fn depth_m(&self) -> Depth {
        self.state().depth()
    }

    pub fn depth_direction_is_down(&self) -> VerticalDirection {
        self.state().descent_rate.direction()
    }

    pub fn speed_kt(&self) -> Speed {
        self.state().speed()
    }

    pub fn trim_deg(&self) -> Trim {
        self.state().trim()
    }

    pub fn ordered_speed_kt(&self) -> SpeedOrder {
        self.ship
            .map_or(OrderRanges::speed(Finite::or_zero(0.0)).0, |_| {
                self.state().ordered_speed()
            })
    }

    pub fn position(&self) -> PositionView {
        PositionView {
            position: self.state().position().horizontal(),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let pending: Count = self
            .world
            .get_resource::<PendingContacts>()
            .map_or(Count::ZERO, PendingContacts::len);
        Snapshot {
            state: self.state().clone(),
            pending_contacts: pending,
        }
    }

    pub fn pending_arrival_count(&self) -> Count {
        self.ship
            .map_or(Count::ZERO, |_| self.state().pending_arrivals())
    }

    pub fn own_ship_exists(&self) -> Presence {
        self.world
            .iter_entities()
            .find(|e| e.contains::<OwnShip>())
            .map_or(Presence::Absent, |_| Presence::Present)
    }

    pub fn is_alive(&self) -> Presence {
        self.own_ship_exists()
    }

    pub fn is_done(&self) -> Presence {
        DONE_FROM_EXISTS[self.own_ship_exists() as usize]
    }

    fn arrivals(&self, item: TargetItem) -> impl Iterator<Item = &RecordedOwnShip> + '_ {
        self.log
            .arrivals
            .iter()
            .filter(move |entry| entry.0 == item)
            .map(|entry| &entry.1)
    }

    pub fn arrived_count(&self, item: TargetItem) -> Count {
        Count::of_len(self.arrivals(item).count())
    }

    pub fn arrived_total(&self) -> Count {
        Count::of_len(self.log.arrivals.len())
    }

    /// 項目ごとの到達の記録（出た順）。
    pub fn arrived_values(&self, item: TargetItem) -> Vec<RecordedOwnShip> {
        self.arrivals(item).copied().collect()
    }

    pub fn last_arrived(&self, item: TargetItem) -> Option<RecordedOwnShip> {
        self.arrivals(item).last().copied()
    }

    pub fn contacted_events(&self) -> Vec<ContactView> {
        self.log.contacts.clone()
    }

    pub fn thermocline_events(&self) -> Vec<CrossingDirection> {
        self.log.thermoclines.clone()
    }
}
