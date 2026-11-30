//! C-12〜C-15 の試験用ハーネス（feature `test-support`）。`tests/bridge.rs` が要求する名前。
//!
//! Bevy の World に任務を置き、下令の取り出し（F1）、時計（F2）、集計と判定（F4・F5）、通知の送出を 1 フレームずつ進める。
//! F3（シミュレーション）は呼ばず、試験が出来事を直接差し込む。C-07 の探知中の一覧は、試験が値を直接置く（`tracked`）。
//! 通知の受け口は記録用の差し替えで、JSON を溜める。

use bevy::prelude::*;
use serde_json::Value;

use super::commands::{CommandQueue, CommandRejectReason};
use super::crew::{self, CrewReport, ReportKind};
use super::deliver::{deliver_with, NotificationSink, SinkFault};
use super::dispatch::{dispatch, DispatchContext, ForwardTally};
use super::events::{EncodeFault, Notification};
use super::publisher::{own_ship_state, PublishView, Publisher};
use crate::acoustics::DetectionEvent;
use crate::mission::{
    CoreParts, DevLog, Mission, MissionState, PauseTrigger,
};
use crate::scenario::{self, Figure};
use crate::situation::{EnemyShip, FrameFacts};
use crate::sonar::{
    DetectionOrigin, EstimateConfidence, SonarEvent, TargetEstimate, TargetKind, TrackedTarget,
};
use crate::submarine::control::{ContactSpeed, NavigationMode};
use crate::submarine::{OwnShip, OwnShipEvent, OwnShipState, SeaSample};
use crate::terrain::Seabed;
use crate::units::{
    Bearing, Depth, EstimatedPosition, Finite, FrameDeltaSeconds, HorizontalPosition, Seconds, TargetId,
    TorpedoId, VesselId,
};
use crate::uqc::{MusicAvailability, UqcEvent};
use crate::weapons::{HitEntity, LaunchPose, TorpedoSide, WeaponsEvent};

/// 魚雷・デコイの搭載数（C-08 の `LOADOUT` は外へ出ていない）。
const FULL_STOCK: u8 = 4; // primitive-ok: 試験用の値
const FAR_SEABED_M: f32 = 10_000.0; // primitive-ok: 試験用の値
const ICE_UNDERSIDE_M: f32 = 20.0; // primitive-ok: 試験用の値

fn fin(raw: f64) -> Finite { // primitive-ok: 試験用の値
    Finite::new(raw as f32).unwrap_or_else(|_| unreachable!("試験の値は有限"))
}

fn at(east: f64, north: f64) -> HorizontalPosition { // primitive-ok: 試験用の値
    HorizontalPosition::new(fin(east), fin(north))
}

fn depth_of(metres: f64) -> Depth { // primitive-ok: 試験用の値
    Depth::new(fin(metres.max(0.0))).unwrap_or_else(|_| unreachable!("0 以上に丸めた"))
}

fn seconds_of(secs: f64) -> Seconds { // primitive-ok: 試験用の値
    Seconds::new(fin(secs.max(0.0))).unwrap_or_else(|_| unreachable!("0 以上に丸めた"))
}

fn delta_of(secs: f64) -> FrameDeltaSeconds { // primitive-ok: 試験用の値
    FrameDeltaSeconds::new(fin(secs.clamp(0.0, 1.0))).unwrap_or_else(|_| unreachable!("0〜1 に丸めた"))
}

/// f32 を最短の十進表記のまま f64 にする（359.4 を 359.3999939… にしない）。
fn exact(value: f32) -> f64 { // primitive-ok: 試験用の値
    value.to_string().parse::<f64>().unwrap_or(f64::from(value))
}

fn target(raw: u32) -> TargetId { // primitive-ok: 試験用の値
    TargetId::new(raw).unwrap_or_else(|| unreachable!("試験の ID は 1 以上"))
}

fn pause_name(trigger: PauseTrigger) -> &'static str { // primitive-ok: 試験用の値
    match trigger {
        PauseTrigger::Requested => "requested",
        PauseTrigger::TabHidden => "tab_hidden",
    }
}

/// 記録用の受け口。
struct RecordingSink {
    entries: Vec<(usize, Value)>, // primitive-ok: 試験用の値
    frame: usize,                 // primitive-ok: 試験用の値
    throw_once: bool,             // primitive-ok: 試験用の値
}

impl NotificationSink for RecordingSink {
    fn deliver(&mut self, json: &str) -> Result<(), SinkFault> { // primitive-ok: 試験用の値
        if std::mem::take(&mut self.throw_once) {
            return Err(SinkFault);
        }
        let value: Value = serde_json::from_str(json).map_err(|_| SinkFault)?;
        self.entries.push((self.frame, value));
        Ok(())
    }
}

/// フレームの間に差し込まれた出来事。
#[derive(Default)]
struct PendingFacts {
    detections: Vec<DetectionEvent>,
    own_ship: Vec<OwnShipEvent>,
    weapons: Vec<WeaponsEvent>,
    sonar: Vec<SonarEvent>,
    uqc: Vec<UqcEvent>,
}

impl PendingFacts {
    fn view(&self, torpedoes_in_flight: usize) -> FrameFacts<'_> { // primitive-ok: 試験用の値
        FrameFacts {
            detections: &self.detections,
            own_ship: &self.own_ship,
            weapons: &self.weapons,
            sonar: &self.sonar,
            uqc: &self.uqc,
            torpedoes_in_flight,
        }
    }
}

/// 試験が読む位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SinkPosition {
    pub east_m: f64,  // primitive-ok: 試験用の値
    pub north_m: f64, // primitive-ok: 試験用の値
}

/// NTF-06 の目標 1 件。推定が 3 項目ともなければ `estimate` は「なし」。
#[derive(Debug, Clone, PartialEq)]
pub struct SinkContact {
    pub id: u32,                    // primitive-ok: 試験用の値
    pub bearing: f64,               // primitive-ok: 試験用の値
    pub classification: String,     // primitive-ok: 試験用の値
    pub estimate: Option<Value>,
    pub estimate_position: SinkPosition,
    pub designated: bool,           // primitive-ok: 試験用の値
}

/// NTF-01 の海域 1 件。
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyAreaView {
    pub id: String, // primitive-ok: 試験用の値
    goal: Value,
}

impl ReadyAreaView {
    pub fn goal_kind(&self) -> String { // primitive-ok: 試験用の値
        self.goal["kind"].as_str().unwrap_or_default().to_owned()
    }

    pub fn goal_has_fields(&self, names: &[&str]) -> bool { // primitive-ok: 試験用の値
        names.iter().all(|name| !self.goal[*name].is_null())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeView {
    pub min: f64, // primitive-ok: 試験用の値
    pub max: f64, // primitive-ok: 試験用の値
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimitsView {
    pub heading: RangeView,
    pub depth: RangeView,
    pub speed: RangeView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyView {
    pub protocol_version: u64, // primitive-ok: 試験用の値
}

fn range_of(value: &Value) -> RangeView {
    RangeView { min: value["min"].as_f64().unwrap_or(f64::NAN), max: value["max"].as_f64().unwrap_or(f64::NAN) }
}

fn position_of(value: &Value) -> SinkPosition {
    SinkPosition {
        east_m: value["eastM"].as_f64().unwrap_or(f64::NAN),
        north_m: value["northM"].as_f64().unwrap_or(f64::NAN),
    }
}

pub struct Harness {
    world: World,
    mission: Mission,
    parts: CoreParts,
    publisher: Publisher,
    tracked: Vec<TrackedTarget>,
    facts: PendingFacts,
    command_facts: PendingFacts,
    sink: RecordingSink,
    failing_encode: bool, // primitive-ok: 試験用の値
    frame_count: usize,   // primitive-ok: 試験用の値
    sortie_mark: usize,   // primitive-ok: 試験用の値
    rejections: Vec<CommandRejectReason>,
    reports: Vec<CrewReport>,
    tally: ForwardTally,
    last_raw: String, // primitive-ok: 試験用の値
    enemy: Option<Entity>,
    /// 試験体ごとの受け口。スレッドローカルのキューを共有すると、同じスレッドの試験体どうしで下令を奪い合う。
    inbox: CommandQueue,
}

impl Default for Harness {
    fn default() -> Harness {
        Harness::new()
    }
}

impl Harness {
    fn new() -> Harness {
        let mut parts: CoreParts = CoreParts::default();
        let _ = parts.uqc.set_music_availability(MusicAvailability::Available);
        Harness {
            world: World::new(),
            mission: Mission::new(),
            parts,
            publisher: Publisher::new(),
            tracked: Vec::new(),
            facts: PendingFacts::default(),
            command_facts: PendingFacts::default(),
            sink: RecordingSink { entries: Vec::new(), frame: 0, throw_once: false },
            failing_encode: false,
            frame_count: 0,
            sortie_mark: 0,
            rejections: Vec::new(),
            reports: Vec::new(),
            tally: ForwardTally::default(),
            last_raw: String::new(),
            enemy: None,
            inbox: CommandQueue::default(),
        }
    }

    // ---- 準備 ----------------------------------------------------------------------------

    /// 任務の開始時の一括（NTF-03、NTF-02、NTF-06）は出さずに、出撃した状態にする。
    fn start_quietly(&mut self, area: &str) { // primitive-ok: 試験用の値
        self.push_raw(&format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#));
        self.process_commands();
        let view: PublishView<'_> = PublishView {
            state: self.mission.state(),
            own_ship: own_ship_state(&self.world),
            tracked: &self.tracked,
            designated: self.parts.weapons.designated_target(),
            torpedo_stock: self.parts.weapons.torpedo_stock(),
            decoy_stock: self.parts.weapons.decoy_stock(),
        };
        self.publisher.mark_start_published(&view);
        let _clock = self.mission.decide_clock(delta_of(0.0));
        self.publish(0.0);
    }

    fn clear_logs(&mut self) {
        self.rejections.clear();
        self.reports.clear();
        self.tally = ForwardTally::default();
    }

    pub fn standby() -> Harness {
        Harness::new()
    }

    pub fn standby_with_sink() -> Harness {
        Harness::new()
    }

    pub fn booted_with_sink() -> Harness {
        Harness::new()
    }

    pub fn running() -> Harness {
        let mut h: Harness = Harness::new();
        h.start_quietly("tokyo-sagami");
        h.sink.entries.clear();
        h.clear_logs();
        h
    }

    pub fn running_with_sink() -> Harness {
        Harness::running()
    }

    pub fn paused_with_sink() -> Harness {
        let mut h: Harness = Harness::running();
        h.pause(PauseTrigger::Requested);
        h.clear_logs();
        h
    }

    pub fn ended_with_sink() -> Harness {
        let mut h: Harness = Harness::running();
        h.end_mission_this_frame_success();
        h.clear_logs();
        h
    }

    /// 試験が持つ状態の列挙（`Standby`・`Running`・`Paused`・`Ended`）を、名前で受ける。
    pub fn in_state<S: std::fmt::Debug>(state: S) -> Harness {
        match format!("{state:?}").as_str() {
            "Running" => Harness::running(),
            "Paused" => Harness::paused_with_sink(),
            "Ended" => Harness::ended_with_sink(),
            _ => Harness::standby(),
        }
    }

    /// 最初の受け口の呼び出しを 1 回だけ失敗させる。
    pub fn running_with_throwing_sink_once() -> Harness {
        let mut h: Harness = Harness::running();
        h.sink.entries.clear();
        h.sink.throw_once = true;
        h
    }

    /// 次の通知の JSON 化を 1 回だけ失敗させる。
    pub fn running_with_unserializable_next() -> Harness {
        let mut h: Harness = Harness::running();
        h.sink.entries.clear();
        h.failing_encode = true;
        h
    }

    // ---- NTF-01 の静的な読み出し ---------------------------------------------------------------

    fn ready_value() -> Value {
        Notification::ready_from_scenario().to_value()
    }

    pub fn ready_areas() -> Vec<ReadyAreaView> {
        Harness::ready_value()["areas"]
            .as_array()
            .map(|areas| {
                areas
                    .iter()
                    .map(|area| ReadyAreaView {
                        id: area["id"].as_str().unwrap_or_default().to_owned(),
                        goal: area["goal"].clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn ready_limits() -> LimitsView {
        let limits: Value = Harness::ready_value()["limits"].clone();
        LimitsView {
            heading: range_of(&limits["heading"]),
            depth: range_of(&limits["depth"]),
            speed: range_of(&limits["speed"]),
        }
    }

    // ---- 下令 ----------------------------------------------------------------------------

    /// 受け口（C-15 の `send_command`）と同じ経路で積む。
    pub fn send_command(&mut self, raw: &str) { // primitive-ok: 試験用の値
        self.last_raw = raw.to_owned();
        self.inbox.push(raw);
    }

    pub fn push_raw(&mut self, raw: &str) { // primitive-ok: 試験用の値
        self.send_command(raw);
    }

    pub fn last_pushed_raw(&self) -> String { // primitive-ok: 試験用の値
        self.last_raw.clone()
    }

    pub fn queued_len(&self) -> usize { // primitive-ok: 試験用の値
        self.inbox.len()
    }

    /// 積まれた下令を順に処理して、通知を送る。時間は進めない。
    pub fn drain(&mut self) {
        self.process_commands();
        self.publish(0.0);
    }

    pub fn pause(&mut self, trigger: PauseTrigger) {
        self.push_raw(&format!(r#"{{"kind": "pause", "trigger": "{}"}}"#, pause_name(trigger)));
        self.drain();
    }

    pub fn resume(&mut self) {
        self.push_raw(r#"{"kind": "resume"}"#);
        self.drain();
    }

    pub fn return_to_selection(&mut self) {
        self.push_raw(r#"{"kind": "return_to_selection"}"#);
        self.drain();
    }

    pub fn sortie_and_drain(&mut self, area: &str) { // primitive-ok: 試験用の値
        self.sortie_mark = self.sink.entries.len();
        self.push_raw(&format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#));
        self.drain();
    }

    pub fn start_broadcast_and_drain(&mut self) {
        self.push_raw(r#"{"kind": "start_broadcast"}"#);
        self.drain();
    }

    fn process_commands(&mut self) {
        let pending = self.inbox.take_all();
        let detected: Vec<TargetId> = self.tracked.iter().map(|tracked| tracked.id).collect();
        let sea = |_: HorizontalPosition| SeaSample {
            seabed: Some(depth_of(f64::from(FAR_SEABED_M))),
            ice_underside: None,
            current: None,
            thermocline: None,
        };
        let context: DispatchContext<'_> = DispatchContext { detected: &detected, receivers: &[], sea: &sea };
        let out = dispatch(pending, &mut self.world, &mut self.mission, &mut self.parts, &mut self.publisher, &context);
        self.tally.own_ship += out.tally.own_ship;
        self.tally.silent += out.tally.silent;
        self.tally.sonar += out.tally.sonar;
        self.tally.weapons += out.tally.weapons;
        self.tally.uqc += out.tally.uqc;
        self.tally.mission += out.tally.mission;
        self.rejections.extend(out.rejections);
        self.command_facts.own_ship.extend(out.own_ship);
        self.command_facts.weapons.extend(out.weapons);
        self.command_facts.uqc.extend(out.uqc);
    }

    // ---- 1 フレーム ----------------------------------------------------------------------

    /// 溜めた通知を受け口へ渡す。
    fn deliver_pending(&mut self) {
        let batch: Vec<Notification> = self.publisher.take();
        if batch.is_empty() {
            return;
        }
        for notification in &batch {
            if let Notification::Crew { report, .. } = notification {
                self.reports.push(report.clone());
            }
        }
        self.frame_count += 1;
        self.sink.frame = self.frame_count;
        let failing: &mut bool = &mut self.failing_encode; // primitive-ok: 試験用の値
        let mut encode = |notification: &Notification| -> Result<String, EncodeFault> { // primitive-ok: 試験用の値
            if std::mem::take(failing) { Err(EncodeFault) } else { notification.to_json() }
        };
        let _ = deliver_with(&batch, &mut encode, &mut self.sink);
    }

    /// 起動後の最初の NTF-01、実時間の間隔の通知を出して、受け口へ渡す。
    fn publish(&mut self, real_secs: f64) { // primitive-ok: 試験用の値
        let view: PublishView<'_> = PublishView {
            state: self.mission.state(),
            own_ship: own_ship_state(&self.world),
            tracked: &self.tracked,
            designated: self.parts.weapons.designated_target(),
            torpedo_stock: self.parts.weapons.torpedo_stock(),
            decoy_stock: self.parts.weapons.decoy_stock(),
        };
        self.publisher.flush(&view, seconds_of(real_secs));
        self.deliver_pending();
    }

    /// F1 下令、F2 時計、F4・F5 集計と判定、通知の送出（F3 は呼ばない）。
    pub fn frame_with_delta_secs(&mut self, secs: f64) { // primitive-ok: 試験用の値
        self.process_commands();
        let _clock = self.mission.decide_clock(delta_of(secs));
        let elapsed = self.mission.elapsed();

        let mut facts: PendingFacts = std::mem::take(&mut self.facts);
        self.publisher.on_simulation(&self.world, &facts.view(0), elapsed);
        let command_facts: PendingFacts = std::mem::take(&mut self.command_facts);
        facts.own_ship.extend(command_facts.own_ship);
        facts.weapons.extend(command_facts.weapons);
        facts.uqc.extend(command_facts.uqc);

        let torpedoes: usize = self.parts.weapons.flying_torpedoes().len(); // primitive-ok: 試験用の値
        let ice = |_: HorizontalPosition| Some(depth_of(f64::from(ICE_UNDERSIDE_M)));
        let out = self.mission.finish_frame(&mut self.world, &facts.view(torpedoes), Some(&ice));
        self.publisher.on_mission(&out);
        self.publish(secs);
    }

    pub fn advance_real_time(&mut self, secs: f64) { // primitive-ok: 試験用の値
        self.frame_with_delta_secs(secs);
    }

    /// 報告の種類の名前で、同じフレームの報告をそのまま出す。
    pub fn emit_frame_events(&mut self, kinds: &[&str]) { // primitive-ok: 試験用の値
        let elapsed = self.mission.elapsed();
        for name in kinds {
            if let Some(kind) = ReportKind::from_wire(name) {
                self.publisher.push_report(crew::sample_report(kind), elapsed);
            }
        }
        self.publish(0.0);
    }

    // ---- 状態の置き方 ----------------------------------------------------------------------

    fn own_entity(&mut self) -> Option<Entity> {
        self.world.query_filtered::<Entity, With<OwnShip>>().iter(&self.world).next()
    }

    fn enemy(&mut self) -> Entity {
        if let Some(entity) = self.enemy.filter(|entity| self.world.get_entity(*entity).is_ok()) {
            return entity;
        }
        let entity: Entity = self.world.spawn(EnemyShip).id();
        self.enemy = Some(entity);
        entity
    }

    pub fn set_own_position(&mut self, east: f64, north: f64) { // primitive-ok: 試験用の値
        let Some(own) = self.own_entity() else { return };
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(own) {
            state.position = at(east, north);
        }
    }

    /// 探知していない敵艦を置く。C-14 はこの位置を読まない。
    pub fn add_hidden_enemy_at(&mut self, east: f64, north: f64) { // primitive-ok: 試験用の値
        self.world.spawn((EnemyShip, Transform::from_xyz(east as f32, -100.0, -(north as f32))));
    }

    fn ensure_contact(&mut self, id: u32) -> usize { // primitive-ok: 試験用の値
        if let Some(index) = self.tracked.iter().position(|tracked| tracked.id.get() == id) {
            return index;
        }
        self.tracked.push(TrackedTarget {
            id: target(id),
            bearing: Bearing::wrap(fin(0.0)),
            kind: TargetKind::Unidentified,
            origin: DetectionOrigin::Passive,
            estimate: TargetEstimate::default(),
            confidence: EstimateConfidence::saturating(fin(0.0)),
        });
        self.tracked.len() - 1
    }

    /// 探知中の目標を 1 件置き、指定の下令を積む（次のフレームで効く）。
    pub fn designate_contact(&mut self, id: u32) { // primitive-ok: 試験用の値
        self.ensure_contact(id);
        self.push_raw(&format!(r#"{{"kind": "designate_target", "targetId": {id}}}"#));
    }

    pub fn set_estimate(&mut self, east: f64, north: f64) { // primitive-ok: 試験用の値
        let index: usize = self.ensure_contact(1); // primitive-ok: 試験用の値
        self.tracked[index].estimate.position = Some(EstimatedPosition::new(at(east, north)));
    }

    pub fn clear_estimate(&mut self) {
        for tracked in &mut self.tracked {
            tracked.estimate = TargetEstimate::default();
        }
    }

    /// 引数は (魚雷の残り, デコイの残り)。
    pub fn set_stocks(&mut self, torpedoes: u8, decoys: u8) { // primitive-ok: 試験用の値
        for _ in 0..FULL_STOCK {
            if self.parts.weapons.decoy_stock().get() <= decoys {
                break;
            }
            let _ = self.parts.weapons.deploy_decoy();
        }
        if self.parts.weapons.torpedo_stock().get() > torpedoes {
            let id: TargetId = target(1);
            self.ensure_contact(1);
            let _ = self.parts.weapons.designate_target(id, &[id]);
            for _ in 0..FULL_STOCK {
                if self.parts.weapons.torpedo_stock().get() <= torpedoes {
                    break;
                }
                let _ = self.parts.weapons.fire_torpedo(&[id]);
                let _ = self.parts.weapons.advance_with_detection(seconds_of(10.0), &[id]);
            }
        }
    }

    // ---- 出来事の差し込み ------------------------------------------------------------------

    fn finish_with(&mut self, build: impl FnOnce(&mut Harness)) {
        build(self);
        self.frame_with_delta_secs(0.0);
    }

    /// 突破線の北・包囲網の外へ自艦を置いて、達成させる。
    fn cross_goal(&mut self) {
        let Some(area) = self.mission.state().map(|state| state.area().clone()) else { return };
        let Some(definition) = scenario::lookup(&area) else { return };
        let start: HorizontalPosition = definition.own_start().position();
        let (east, north): (f64, f64) = match definition.achievement_figure() { // primitive-ok: 試験用の値
            Figure::BreakthroughLine { from, to } => (
                f64::from(start.east().get()),
                f64::from(from.north().get().max(to.north().get())) + 100.0,
            ),
            Figure::EncirclementArea(circle) | Figure::SurfacingPosition(circle) => (
                f64::from(circle.center().east().get() + circle.radius().get()) + 100.0,
                f64::from(circle.center().north().get()),
            ),
        };
        self.set_own_position(east, north);
    }

    pub fn end_mission_this_frame_success(&mut self) {
        self.finish_with(|h| h.cross_goal());
    }

    pub fn end_mission_this_frame(&mut self) {
        self.end_mission_this_frame_success();
    }

    pub fn end_mission_this_frame_with_failure_cause(&mut self, cause: &str) { // primitive-ok: 試験用の値
        self.finish_with(|h| match cause {
            "enemy_collision" => {
                let other: Entity = h.world.spawn(EnemyShip).id();
                h.facts.own_ship.push(OwnShipEvent::Contacted { other, speed: ContactSpeed::saturating(fin(1.0)) });
            }
            "seabed_collision" => {
                let other: Entity = h.world.spawn(Seabed).id();
                h.facts.own_ship.push(OwnShipEvent::Contacted { other, speed: ContactSpeed::saturating(fin(1.0)) });
            }
            _ => h.facts.weapons.push(WeaponsEvent::Hit {
                hit: HitEntity::OwnShip,
                side: TorpedoSide::Enemy,
                torpedo: TorpedoId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上")),
            }),
        });
    }

    /// 7 種の戦術を、並びを崩して 1 フレームに差し込む。
    pub fn use_all_tactics_in_random_order_for_test(&mut self) {
        let Some(own) = self.own_entity() else { return };
        let enemy: Entity = self.enemy();
        self.finish_with(|h| {
            h.facts.uqc.push(UqcEvent::ReachedEnemy {
                target: VesselId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上")),
            });
            h.facts.detections.push(DetectionEvent::SourceMasked { listener: enemy, source: own });
            h.facts.weapons.push(WeaponsEvent::DecoyDeployed);
            h.facts.own_ship.push(OwnShipEvent::ThermoclineCrossed {
                direction: crate::submarine::control::CrossingDirection::UpToDown,
            });
            h.facts.sonar.push(SonarEvent::RearIlluminationJudged { target: target(1) });
            h.facts.detections.push(DetectionEvent::SourceEnteredBaffle { listener: enemy, source: own });
            h.facts.own_ship.push(OwnShipEvent::ModeChanged(NavigationMode::Silent));
        });
    }

    /// 戦況の区分を "calm"・"detected"・"engaged" のどれかにする。
    pub fn set_level_for_test(&mut self, level: &str) { // primitive-ok: 試験用の値
        let Some(own) = self.own_entity() else { return };
        let enemy: Entity = self.enemy();
        self.finish_with(|h| match level {
            "detected" => h.facts.detections.push(DetectionEvent::SourceDetected {
                listener: enemy,
                source: own,
                bearing: Bearing::wrap(fin(0.0)),
            }),
            "engaged" => {
                let event: WeaponsEvent = h.parts.weapons.fire_enemy_torpedo(LaunchPose::default());
                h.facts.weapons.push(event);
            }
            _ => {
                h.facts.detections.push(DetectionEvent::SourceLost { listener: enemy, source: own });
                h.parts.weapons.cleanup();
                h.parts.weapons.prepare();
            }
        });
    }

    pub fn enemy_launches_torpedo(&mut self) {
        self.finish_with(|h| {
            let event: WeaponsEvent = h.parts.weapons.fire_enemy_torpedo(LaunchPose::default());
            h.facts.weapons.push(event);
        });
    }

    pub fn own_torpedo_hits_enemy(&mut self) {
        self.finish_with(|h| {
            h.facts.weapons.push(WeaponsEvent::Hit {
                hit: HitEntity::Contact(target(1)),
                side: TorpedoSide::OwnShip,
                torpedo: TorpedoId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上")),
            });
        });
    }

    pub fn enemy_torpedo_hits_own_ship(&mut self) {
        self.end_mission_this_frame_with_failure_cause("enemy_torpedo");
    }

    pub fn broadcast_received_by_enemy(&mut self) {
        self.finish_with(|h| {
            h.facts.uqc.push(UqcEvent::ReachedEnemy {
                target: VesselId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上")),
            });
        });
    }

    pub fn broadcast_ends(&mut self) {
        self.finish_with(|h| h.facts.uqc.push(UqcEvent::BroadcastEnded));
    }

    // ---- 読み取り --------------------------------------------------------------------------

    pub fn mission_state(&self) -> Option<MissionState> {
        self.mission.state().cloned()
    }

    pub fn elapsed_secs(&self) -> f64 { // primitive-ok: 試験用の値
        self.mission.elapsed().as_secs()
    }

    /// 下令の項目の目標値。命令された速力は静粛航行の上限で丸める前の値。
    pub fn target_of(&mut self, item: &str) -> f64 { // primitive-ok: 試験用の値
        self.drain();
        let Some(state) = own_ship_state(&self.world) else { return f64::NAN };
        match item {
            "heading" => exact(state.target_heading().get()),
            "depth" => exact(state.target_depth().get()),
            _ => exact(state.ordered_speed().get()),
        }
    }

    /// 受け付けられなかった下令の理由。読む前に、積まれた下令を処理する。
    pub fn rejections(&mut self) -> Vec<CommandRejectReason> {
        self.drain();
        self.rejections.clone()
    }

    pub fn crew_reports(&mut self) -> Vec<CrewReport> {
        self.drain();
        self.reports.clone()
    }

    pub fn last_ack_text(&mut self) -> String { // primitive-ok: 試験用の値
        self.drain();
        self.reports
            .iter()
            .rev()
            .find(|report| report.kind().wire_name().starts_with("ack_"))
            .map(|report| report.text().to_owned())
            .unwrap_or_default()
    }

    pub fn last_crew_kind(&mut self) -> String { // primitive-ok: 試験用の値
        self.drain();
        self.reports.last().map(|report| report.kind().wire_name().to_owned()).unwrap_or_default()
    }

    pub fn dev_log_codes(&self) -> Vec<String> { // primitive-ok: 試験用の値
        let mut codes: Vec<String> = // primitive-ok: 試験用の値
            self.inbox.dev_log().iter().map(|code| code.code().to_owned()).collect();
        if let Some(log) = self.world.get_resource::<DevLog>() {
            codes.extend(log.entries().iter().map(|code| code.code().to_owned()));
        }
        codes
    }

    pub fn forwarded_to_sonar(&mut self) -> usize { // primitive-ok: 試験用の値
        self.drain();
        self.tally.sonar
    }

    pub fn forwarded_to_mission(&mut self) -> usize { // primitive-ok: 試験用の値
        self.drain();
        self.tally.mission
    }

    pub fn silent_forwarded(&mut self) -> usize { // primitive-ok: 試験用の値
        self.drain();
        self.tally.silent
    }

    // ---- 受け口の記録 ----------------------------------------------------------------------

    fn type_of(entry: &(usize, Value)) -> String { // primitive-ok: 試験用の値
        entry.1["type"].as_str().unwrap_or_default().to_owned()
    }

    fn last_of(&self, type_name: &str) -> Value { // primitive-ok: 試験用の値
        self.sink
            .entries
            .iter()
            .rev()
            .find(|entry| entry.1["type"] == type_name)
            .map(|entry| entry.1.clone())
            .unwrap_or(Value::Null)
    }

    pub fn delivered_count(&self) -> usize { // primitive-ok: 試験用の値
        self.sink.entries.len()
    }

    pub fn sink_count(&self, type_name: &str) -> usize { // primitive-ok: 試験用の値
        self.sink.entries.iter().filter(|entry| entry.1["type"] == type_name).count()
    }

    fn last_frame_entries(&self) -> Vec<&(usize, Value)> { // primitive-ok: 試験用の値
        let Some(last) = self.sink.entries.last().map(|entry| entry.0) else { return Vec::new() };
        self.sink.entries.iter().filter(|entry| entry.0 == last).collect()
    }

    pub fn sink_types_last_frame(&self) -> Vec<String> { // primitive-ok: 試験用の値
        self.last_frame_entries().into_iter().map(Harness::type_of).collect()
    }

    pub fn sink_crew_kinds_last_frame(&self) -> Vec<String> { // primitive-ok: 試験用の値
        self.last_frame_entries()
            .into_iter()
            .filter(|entry| entry.1["type"] == "crew")
            .map(|entry| entry.1["kind"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    pub fn sink_types_since_sortie(&self) -> Vec<String> { // primitive-ok: 試験用の値
        self.sink.entries.iter().skip(self.sortie_mark).map(Harness::type_of).collect()
    }

    pub fn last_tactical_contacts(&self) -> Vec<SinkContact> {
        let tactical: Value = self.last_of("tactical");
        tactical["contacts"]
            .as_array()
            .map(|contacts| {
                contacts
                    .iter()
                    .map(|contact| {
                        let estimate: &Value = &contact["estimate"];
                        let none: bool = estimate["position"].is_null() // primitive-ok: 試験用の値
                            && estimate["course"].is_null()
                            && estimate["speed"].is_null();
                        SinkContact {
                            id: contact["id"].as_u64().and_then(|raw| u32::try_from(raw).ok()).unwrap_or(0),
                            bearing: contact["bearing"].as_f64().unwrap_or(f64::NAN),
                            classification: contact["classification"].as_str().unwrap_or_default().to_owned(),
                            estimate: if none { None } else { Some(estimate.clone()) },
                            estimate_position: position_of(&estimate["position"]),
                            designated: contact["designated"].as_bool().unwrap_or(false),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn last_tactical_stocks(&self) -> (u8, u8) { // primitive-ok: 試験用の値
        let tactical: Value = self.last_of("tactical");
        let stock = |key: &str| tactical[key].as_u64().and_then(|raw| u8::try_from(raw).ok()).unwrap_or(u8::MAX); // primitive-ok: 試験用の値
        (stock("torpedoStock"), stock("decoyStock"))
    }

    pub fn last_telemetry_position(&self) -> (f64, f64) { // primitive-ok: 試験用の値
        let position: SinkPosition = position_of(&self.last_of("telemetry")["position"]);
        (position.east_m, position.north_m)
    }

    pub fn last_ready(&self) -> ReadyView {
        ReadyView { protocol_version: self.last_of("ready")["protocolVersion"].as_u64().unwrap_or(0) }
    }

    pub fn last_state_json(&self) -> Value {
        self.last_of("mission_state")
    }

    pub fn last_state_trigger(&self) -> String { // primitive-ok: 試験用の値
        self.last_state_json()["trigger"].as_str().unwrap_or_default().to_owned()
    }

    pub fn last_result_json(&self) -> Value {
        self.last_of("mission_result")
    }

    pub fn last_result_tactics(&self) -> Vec<String> { // primitive-ok: 試験用の値
        self.last_result_json()["tacticsUsed"]
            .as_array()
            .map(|names| names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    }

    pub fn last_situation_level(&self) -> String { // primitive-ok: 試験用の値
        self.last_of("situation")["level"].as_str().unwrap_or_default().to_owned()
    }

    pub fn last_weapon_event(&self) -> String { // primitive-ok: 試験用の値
        self.last_of("weapon_event")["event"].as_str().unwrap_or_default().to_owned()
    }

    pub fn last_broadcast_state(&self) -> String { // primitive-ok: 試験用の値
        self.last_of("broadcast")["state"].as_str().unwrap_or_default().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_harness_starts_with_an_empty_sink() {
        let h: Harness = Harness::running();
        assert_eq!(h.sink_count("telemetry"), 0);
        assert_eq!(h.sink_count("situation"), 0);
    }
}
