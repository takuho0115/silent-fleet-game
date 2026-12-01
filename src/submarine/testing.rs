//! C-05 の試験用ハーネス（feature `test-support`）。ECS の World に自艦を準備し、要求と 1 フレームの進行を呼ぶ。
//! 海は C-03 を使わず、試験が指定する一様な値（`SeaSample`）で置き換える。

use bevy::prelude::*;

use super::control::{
    ContactSpeed, CrossingDirection, DepthOrder, NavigationMode, OrderRanges, SilentSwitch,
    SpeedOrder, TargetItem, TargetValue, TurnRate, speed_as_order,
};
use super::{
    OwnShip, OwnShipEvent, OwnShipOrder, OwnShipState, PendingContacts, SeaSample, prepare,
    run_advance, run_orders, teardown,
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

/// 結合試験用。ECS の自艦の位置・深度・速力を直接置き、Transform も合わせる。
/// 到達の待ち・目標は変えない。自艦が無ければ何もしない。本番のコードからは呼べない（feature `test-support`）。
pub fn place_own_ship(world: &mut World, position: HorizontalPosition, depth: Depth, speed: Speed) {
    let Some(entity) = world
        .query_filtered::<Entity, With<OwnShip>>()
        .iter(world)
        .next()
    else {
        return;
    };
    if let Some(mut state) = world.get_mut::<OwnShipState>(entity) {
        state.position = position;
        state.depth = depth;
        state.speed = speed;
        state.ordered_speed = speed_as_order(speed);
        state.target_depth = depth;
    }
    super::refresh(world, entity);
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

/// 到達の出来事の見え方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrivedView {
    value: TargetValue,
}

impl ArrivedView {
    pub fn value(&self) -> TargetValue {
        self.value
    }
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
    log: Vec<OwnShipEvent>,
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
            log: Vec::new(),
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

    fn modify(&mut self, change: impl FnOnce(&mut OwnShipState)) {
        let ship: Entity = self.ship.expect("own ship prepared");
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(ship) {
            change(&mut state);
        }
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
        let _ = h.send(OwnShipOrder::Silent(SilentSwitch::Start));
        let _ = h.send(OwnShipOrder::Speed(
            order,
            crate::submarine::control::RangeAdjustment::InRange,
        ));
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
        if let Some(mut pending) = h.world.get_resource_mut::<PendingContacts>() {
            pending.push(seabed);
        }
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
            log: Vec::new(),
        }
    }

    pub fn teardown(&mut self) {
        teardown(&mut self.world);
        self.ship = None;
    }

    // ---- 要求 ----

    /// 1 件送り、そのフレームで出た出来事を返す。
    pub fn send(&mut self, order: OwnShipOrder) -> Vec<OwnShipEvent> {
        let sea: SeaSample = self.sea;
        let events: Vec<OwnShipEvent> = run_orders(&mut self.world, vec![order], &|_| sea);
        self.log.extend(events.iter().copied());
        events
    }

    pub fn order_heading(&mut self, heading: Heading) {
        let _ = self.send(OwnShipOrder::Heading(
            heading,
            crate::submarine::control::RangeAdjustment::InRange,
        ));
    }

    pub fn order_depth(&mut self, depth: DepthOrder) {
        let _ = self.send(OwnShipOrder::Depth(
            depth,
            crate::submarine::control::RangeAdjustment::InRange,
        ));
    }

    pub fn order_speed_only(&mut self, speed: SpeedOrder) {
        let _ = self.send(OwnShipOrder::Speed(
            speed,
            crate::submarine::control::RangeAdjustment::InRange,
        ));
    }

    pub fn toggle_silent(&mut self) {
        let switch: SilentSwitch = match self.mode() {
            NavigationMode::Normal => SilentSwitch::Start,
            NavigationMode::Silent => SilentSwitch::Release,
        };
        let _ = self.send(OwnShipOrder::Silent(switch));
    }

    // ---- 進行 ----

    pub fn step(&mut self, clock: MissionClock) {
        let sea: SeaSample = self.sea;
        let events: Vec<OwnShipEvent> = run_advance(&mut self.world, clock, &|_| sea);
        self.log.extend(events);
    }

    /// 到達の待ちと接触の待ちが空になるまで進める。少なくとも 1 フレームは進める。
    pub fn run_until_settled(&mut self, clock: MissionClock) {
        for _ in 0..SETTLE_FRAME_LIMIT.get() {
            self.step(clock);
            let contacts_empty = self
                .world
                .get_resource::<PendingContacts>()
                .is_none_or(|pending| pending.occupancy() == Presence::Absent);
            if self.pending_arrival_count() == Count::ZERO && contacts_empty {
                break;
            }
        }
    }

    pub fn position_after_stop_frames(&mut self, frames: Count) -> PositionView {
        for _ in 0..frames.get() {
            self.step(MissionClock::Stopped);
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
        if self.world.iter_entities().any(|e| e.contains::<OwnShip>()) {
            Presence::Present
        } else {
            Presence::Absent
        }
    }

    pub fn is_alive(&self) -> Presence {
        self.own_ship_exists()
    }

    pub fn is_done(&self) -> Presence {
        match self.own_ship_exists() {
            Presence::Present => Presence::Absent,
            Presence::Absent => Presence::Present,
        }
    }

    fn arrivals(&self, item: TargetItem) -> impl Iterator<Item = TargetValue> + '_ {
        self.log.iter().filter_map(move |event| match event {
            OwnShipEvent::Arrived {
                item: arrived,
                value,
            } if *arrived == item => Some(*value),
            _ => None,
        })
    }

    pub fn arrived_count(&self, item: TargetItem) -> Count {
        Count::of_len(self.arrivals(item).count())
    }

    pub fn arrived_total(&self) -> Count {
        Count::of_len(
            self.log
                .iter()
                .filter(|e| matches!(e, OwnShipEvent::Arrived { .. }))
                .count(),
        )
    }

    pub fn arrived_values(&self, item: TargetItem) -> Vec<TargetValue> {
        self.arrivals(item).collect()
    }

    pub fn last_arrived(&self, item: TargetItem) -> Option<ArrivedView> {
        self.arrivals(item)
            .last()
            .map(|value| ArrivedView { value })
    }

    pub fn contacted_events(&self) -> Vec<ContactView> {
        self.log
            .iter()
            .filter_map(|event| match event {
                OwnShipEvent::Contacted { other, speed } => Some(ContactView {
                    other: *other,
                    speed: *speed,
                }),
                _ => None,
            })
            .collect()
    }

    pub fn thermocline_events(&self) -> Vec<CrossingDirection> {
        self.log
            .iter()
            .filter_map(|event| match event {
                OwnShipEvent::ThermoclineCrossed { direction } => Some(*direction),
                _ => None,
            })
            .collect()
    }
}
