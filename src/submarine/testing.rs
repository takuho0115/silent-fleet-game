//! C-05 の試験用ハーネス（feature `test-support`）。ECS の World に自艦を準備し、要求と 1 フレームの進行を呼ぶ。
//! 海は C-03 を使わず、試験が指定する一様な値（`SeaSample`）で置き換える。値は試験が f32 で渡す。

use bevy::prelude::*;

use super::control::{
    ContactSpeed, CrossingDirection, DepthOrder, DescentRate, NavigationMode, OrderRanges, SilentSwitch, SpeedOrder,
    TargetItem, TargetValue, TurnRate, finite_or_zero, speed_as_order,
};
use super::{
    OwnShip, OwnShipEvent, OwnShipOrder, OwnShipState, PendingContacts, SeaSample, prepare, run_advance, run_orders,
    teardown,
};
use crate::scenario::{Current, OwnStart};
use crate::terrain::Seabed;
use crate::units::{Depth, Finite, Heading, HorizontalPosition, MissionClock, Speed};

const DEFAULT_DEPTH_M: f32 = 100.0; // primitive-ok: 試験用の値
const DEFAULT_SEABED_M: f32 = 1000.0; // primitive-ok: 試験用の値
const DEPTH_ORDER_MAX_M: f32 = 600.0; // primitive-ok: 試験用の値
const SETTLE_FRAME_LIMIT: usize = 20_000; // primitive-ok: 試験用の値

fn fin(raw: f32) -> Finite { // primitive-ok: 試験用の値
    finite_or_zero(raw)
}

fn depth_of(metres: f32) -> Depth { // primitive-ok: 試験用の値
    Depth::new(fin(metres.max(0.0))).unwrap_or_else(|_| unreachable!("0 以上にした"))
}

fn number(value: TargetValue) -> f32 { // primitive-ok: 試験用の値
    match value {
        TargetValue::Heading(h) => h.get(),
        TargetValue::Depth(d) => d.get(),
        TargetValue::Speed(s) => s.get(),
    }
}

/// 結合試験用。ECS の自艦の位置・深度・速力を直接置き、Transform も合わせる。
/// 到達の待ち・目標は変えない。自艦が無ければ何もしない。本番のコードからは呼べない（feature `test-support`）。
pub fn place_own_ship(world: &mut World, position: HorizontalPosition, depth: Depth, speed: Speed) {
    let Some(entity) = world.query_filtered::<Entity, With<OwnShip>>().iter(world).next() else {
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
    east: f32, // primitive-ok: 試験用の値
    north: f32, // primitive-ok: 試験用の値
}

impl PositionView {
    pub fn east_m(&self) -> f32 { // primitive-ok: 試験用の値
        self.east
    }

    pub fn north_m(&self) -> f32 { // primitive-ok: 試験用の値
        self.north
    }
}

/// 接触の出来事の見え方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactView {
    other: Entity,
    speed: ContactSpeed,
}

impl ContactView {
    pub fn speed_kt(&self) -> f32 { // primitive-ok: 試験用の値
        self.speed.get()
    }

    pub fn other(&self) -> Entity {
        self.other
    }
}

/// 到達の出来事の見え方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrivedView {
    value: f32, // primitive-ok: 試験用の値
}

impl ArrivedView {
    pub fn value_kt(&self) -> f32 { // primitive-ok: 試験用の値
        self.value
    }
}

/// 位置・速度・トリム・到達の待ち・通過の検出の控え。止まっている間に何も変わらないことの確認に使う。
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    state: OwnShipState,
    pending_contacts: usize, // primitive-ok: 試験用の値
}

pub struct OwnShipHarness {
    world: World,
    ship: Option<Entity>,
    sea: SeaSample,
    log: Vec<OwnShipEvent>,
}

impl OwnShipHarness {
    fn build(heading_deg: f32, depth_m: f32, sea: SeaSample) -> OwnShipHarness { // primitive-ok: 試験用の値
        let start: OwnStart = OwnStart::new(
            HorizontalPosition::new(fin(0.0), fin(0.0)),
            Heading::wrap(fin(heading_deg)),
            depth_of(depth_m),
            Speed::new(fin(0.0)),
        );
        let mut world: World = World::new();
        let ship: Option<Entity> = prepare(&mut world, Some(start)).ok();
        OwnShipHarness { world, ship, sea, log: Vec::new() }
    }

    fn default_sea() -> SeaSample {
        SeaSample { seabed: Some(depth_of(DEFAULT_SEABED_M)), ..SeaSample::default() }
    }

    fn state(&self) -> &OwnShipState {
        let ship: Entity = self.ship.expect("own ship prepared");
        self.world.get::<OwnShipState>(ship).expect("own ship state")
    }

    fn modify(&mut self, change: impl FnOnce(&mut OwnShipState)) {
        let ship: Entity = self.ship.expect("own ship prepared");
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(ship) {
            change(&mut state);
        }
    }

    // ---- 準備 ----

    pub fn with_sea(seabed_m: Option<f32>, ice_underside_m: Option<f32>, heading_deg: f32, depth_m: f32) -> Self { // primitive-ok: 試験用の値
        let sea: SeaSample = SeaSample {
            seabed: seabed_m.map(depth_of),
            ice_underside: ice_underside_m.map(depth_of),
            ..SeaSample::default()
        };
        OwnShipHarness::build(heading_deg, depth_m, sea)
    }

    pub fn at_rest(heading_deg: f32) -> Self { // primitive-ok: 試験用の値
        OwnShipHarness::build(heading_deg, DEFAULT_DEPTH_M, OwnShipHarness::default_sea())
    }

    pub fn at_heading(heading_deg: f32) -> Self { // primitive-ok: 試験用の値
        OwnShipHarness::at_rest(heading_deg)
    }

    pub fn at_depth(depth_m: f32) -> Self { // primitive-ok: 試験用の値
        OwnShipHarness::build(0.0, depth_m, OwnShipHarness::default_sea())
    }

    /// 偏差を作る基準の針路は 180°。北を跨がず、偏差の符号が針路の増減に写る。
    pub fn with_heading_deviation(deviation_deg: f32, turn_rate_deg_s: f32) -> Self { // primitive-ok: 試験用の値
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(180.0);
        h.modify(|s| {
            s.target_heading = Heading::wrap(fin(180.0 + deviation_deg));
            s.heading_rate = TurnRate::saturating(fin(turn_rate_deg_s));
            s.arrivals.arm(TargetItem::Heading);
        });
        h
    }

    /// 水面から目標深度までの偏差を作る。
    pub fn with_depth_deviation(deviation_m: f32) -> Self { // primitive-ok: 試験用の値
        let mut h: OwnShipHarness = OwnShipHarness::at_depth(0.0);
        h.modify(|s| {
            s.target_depth = depth_of(deviation_m.min(DEPTH_ORDER_MAX_M));
            s.arrivals.arm(TargetItem::Depth);
        });
        h
    }

    /// 停止から、命令された速力までの偏差を作る。
    pub fn with_speed_deviation(deviation_kt: f32) -> Self { // primitive-ok: 試験用の値
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(0.0);
        h.modify(|s| {
            s.ordered_speed = OrderRanges::speed(fin(deviation_kt));
            s.arrivals.arm(TargetItem::Speed);
        });
        h
    }

    pub fn add_depth_deviation(&mut self, deviation_m: f32) { // primitive-ok: 試験用の値
        self.modify(|s| {
            let wanted: f32 = (s.depth.get() + deviation_m).clamp(0.0, DEPTH_ORDER_MAX_M); // primitive-ok: 計算の途中値
            s.target_depth = depth_of(wanted);
            s.arrivals.arm(TargetItem::Depth);
        });
    }

    pub fn silent_with_ordered_speed(order: SpeedOrder) -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(0.0);
        let _ = h.send(OwnShipOrder::Silent(SilentSwitch::Start));
        let _ = h.send(OwnShipOrder::Speed(order));
        h
    }

    /// 目標と現在が一致した巡航。
    pub fn cruising(speed: Speed, heading_deg: f32) -> Self { // primitive-ok: 試験用の値
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(heading_deg);
        h.modify(|s| {
            s.speed = speed;
            s.ordered_speed = speed_as_order(speed);
        });
        h
    }

    pub fn under_ice(underside_m: f32, depth_m: f32) -> Self { // primitive-ok: 試験用の値
        let sea: SeaSample = SeaSample { ice_underside: Some(depth_of(underside_m)), ..OwnShipHarness::default_sea() };
        OwnShipHarness::build(0.0, depth_m, sea)
    }

    /// ポリニアの直上。氷盤の下面は「なし」として引ける。
    pub fn under_ice_above_polynya(_underside_m: f32) -> Self { // primitive-ok: 試験用の値
        OwnShipHarness::build(0.0, 80.0, OwnShipHarness::default_sea())
    }

    /// 海底へ向かって進み続ける。目標深度は、下令の留めを通さず最深にしておく。
    pub fn heading_into_seabed(seabed_m: f32) -> Self { // primitive-ok: 試験用の値
        let sea: SeaSample = SeaSample { seabed: Some(depth_of(seabed_m)), ..SeaSample::default() };
        let mut h: OwnShipHarness = OwnShipHarness::build(0.0, DEFAULT_DEPTH_M, sea);
        h.modify(|s| {
            s.target_depth = depth_of(DEPTH_ORDER_MAX_M);
            s.speed = Speed::new(fin(10.0));
            s.ordered_speed = OrderRanges::speed(fin(10.0));
        });
        h
    }

    pub fn drifting_with_current(heading_deg: f32, kt: f32) -> Self { // primitive-ok: 試験用の値
        let current: Option<Current> = Current::new(Heading::wrap(fin(heading_deg)), Speed::new(fin(kt)));
        let sea: SeaSample = SeaSample { current, ..OwnShipHarness::default_sea() };
        OwnShipHarness::build(0.0, DEFAULT_DEPTH_M, sea)
    }

    /// 物理が海底との接触を検出した状態。時計が進むフレームで出来事になる。
    pub fn touching_seabed_pending() -> Self {
        let mut h: OwnShipHarness = OwnShipHarness::at_rest(0.0);
        let seabed: Entity = h.world.spawn(Seabed).id();
        if let Some(mut pending) = h.world.get_resource_mut::<PendingContacts>() {
            pending.push(seabed);
        }
        h
    }

    pub fn at_depth_with_thermocline(layer_m: f32, start_m: f32) -> Self { // primitive-ok: 試験用の値
        let sea: SeaSample = SeaSample { thermocline: Some(depth_of(layer_m)), ..OwnShipHarness::default_sea() };
        let mut h: OwnShipHarness = OwnShipHarness::build(0.0, start_m, sea);
        let layer: Option<Depth> = h.sea.thermocline;
        h.modify(|s| s.settle_layer_side(layer));
        h
    }

    /// 海洋環境が無い状態（引けない値は全部「なし」）。
    pub fn without_ocean_environment(depth_m: f32) -> Self { // primitive-ok: 試験用の値
        OwnShipHarness::build(0.0, depth_m, SeaSample::default())
    }

    pub fn prepared_from_scenario_start(heading_deg: f32, depth_m: f32) -> Self { // primitive-ok: 試験用の値
        OwnShipHarness::build(heading_deg, depth_m, OwnShipHarness::default_sea())
    }

    /// 海域定義に自艦の開始が無い（C-02 の不整合）。
    pub fn prepare_with_missing_start() -> Self {
        let mut world: World = World::new();
        let ship: Option<Entity> = prepare(&mut world, None).ok();
        OwnShipHarness { world, ship, sea: SeaSample::default(), log: Vec::new() }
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
        let _ = self.send(OwnShipOrder::Heading(heading));
    }

    pub fn order_depth(&mut self, depth: DepthOrder) {
        let _ = self.send(OwnShipOrder::Depth(depth));
    }

    pub fn order_speed_only(&mut self, speed: SpeedOrder) {
        let _ = self.send(OwnShipOrder::Speed(speed));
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
        for _ in 0..SETTLE_FRAME_LIMIT {
            self.step(clock);
            let contacts_empty: bool = self // primitive-ok: 試験用の値
                .world
                .get_resource::<PendingContacts>()
                .is_none_or(PendingContacts::is_empty);
            if self.pending_arrival_count() == 0 && contacts_empty {
                break;
            }
        }
    }

    pub fn position_after_stop_frames(&mut self, frames: usize) -> PositionView { // primitive-ok: 試験用の値
        for _ in 0..frames {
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

    pub fn heading_deg(&self) -> f32 { // primitive-ok: 試験用の値
        self.state().heading().get()
    }

    pub fn depth_m(&self) -> f32 { // primitive-ok: 試験用の値
        self.state().depth().get()
    }

    pub fn depth_direction_is_down(&self) -> bool { // primitive-ok: 試験用の値
        self.state().descent_rate > DescentRate::default()
    }

    pub fn speed_kt(&self) -> f32 { // primitive-ok: 試験用の値
        self.state().speed().get()
    }

    pub fn trim_deg(&self) -> f32 { // primitive-ok: 試験用の値
        self.state().trim().get()
    }

    pub fn ordered_speed_kt(&self) -> f32 { // primitive-ok: 試験用の値
        self.ship.map_or(0.0, |_| self.state().ordered_speed().get())
    }

    pub fn position(&self) -> PositionView {
        let horizontal: HorizontalPosition = self.state().position().horizontal();
        PositionView { east: horizontal.east().get(), north: horizontal.north().get() }
    }

    pub fn snapshot(&self) -> Snapshot {
        let pending: usize = self.world.get_resource::<PendingContacts>().map_or(0, PendingContacts::len); // primitive-ok: 試験用の値
        Snapshot { state: self.state().clone(), pending_contacts: pending }
    }

    pub fn pending_arrival_count(&self) -> usize { // primitive-ok: 試験用の値
        self.ship.map_or(0, |_| self.state().pending_arrivals())
    }

    pub fn own_ship_exists(&self) -> bool { // primitive-ok: 試験用の値
        self.world.iter_entities().any(|e| e.contains::<OwnShip>())
    }

    pub fn is_alive(&self) -> bool { // primitive-ok: 試験用の値
        self.own_ship_exists()
    }

    pub fn is_done(&self) -> bool { // primitive-ok: 試験用の値
        !self.own_ship_exists()
    }

    fn arrivals(&self, item: TargetItem) -> impl Iterator<Item = TargetValue> + '_ {
        self.log.iter().filter_map(move |event| match event {
            OwnShipEvent::Arrived { item: arrived, value } if *arrived == item => Some(*value),
            _ => None,
        })
    }

    pub fn arrived_count(&self, item: TargetItem) -> usize { // primitive-ok: 試験用の値
        self.arrivals(item).count()
    }

    pub fn arrived_total(&self) -> usize { // primitive-ok: 試験用の値
        self.log.iter().filter(|e| matches!(e, OwnShipEvent::Arrived { .. })).count()
    }

    pub fn arrived_values(&self, item: TargetItem) -> Vec<f32> { // primitive-ok: 試験用の値
        self.arrivals(item).map(number).collect()
    }

    pub fn last_arrived(&self, item: TargetItem) -> Option<ArrivedView> {
        self.arrivals(item).last().map(|value| ArrivedView { value: number(value) })
    }

    pub fn contacted_events(&self) -> Vec<ContactView> {
        self.log
            .iter()
            .filter_map(|event| match event {
                OwnShipEvent::Contacted { other, speed } => Some(ContactView { other: *other, speed: *speed }),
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
