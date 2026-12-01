//! C-12〜C-15 の試験用ハーネス（feature `test-support`）。`tests/bridge.rs` が要求する名前。
//!
//! Bevy の World に任務を置き、下令の取り出し（F1）、時計（F2）、集計と判定（F4・F5）、通知の送出を 1 フレームずつ進める。
//! F3（シミュレーション）は呼ばず、試験が出来事を直接差し込む。C-07 の探知中の一覧は、試験が値を直接置く（`tracked`）。
//! 通知の受け口は記録用の差し替えで、JSON を溜める。

use bevy::prelude::*;
use serde_json::Value;

use super::commands::{CommandQueue, Rejection};
use super::crew::{self, CrewReport, ReportKind};
use super::deliver::{DeliveryTally, NotificationSink, SinkFault, deliver_with};
use super::dispatch::{DispatchContext, ForwardTally, dispatch};
use super::events::{CrewNotice, EncodeFault, Notification, ReadyNotice};
use super::publisher::{PublishView, Publisher, own_ship_state};
use crate::acoustics::{
    DetectionFact, SourceDetected, SourceEnteredBaffle, SourceLost, SourceMasked,
};
use crate::mission::{
    CoreParts, DevLog, DevLogCode, Mission, MissionElapsed, MissionOutcome, MissionOwned,
    MissionPhase, PauseTrigger,
};
use crate::scenario::{self};
use crate::situation::{EnemyShip, FrameFacts, SituationLevel};
use crate::sonar::{
    DetectionOrigin, RearIlluminationJudged, SonarFact, TargetEstimate, TargetKind, TrackedTarget,
};
use crate::submarine::control::{ContactSpeed, NavigationMode};
use crate::submarine::{
    Contacted, ModeChanged, OwnShip, OwnShipFact, OwnShipState, SeaSample, ThermoclineCrossed,
};
use crate::terrain::Seabed;
use crate::units::{
    AreaId, Bearing, Count, DecoyStock, Depth, Designation, EstimateConfidence, EstimatedPosition,
    Finite, FrameDeltaSeconds, HorizontalPosition, InjectedFault, LOADOUT, Presence,
    ProtocolVersion, ReportText, Seconds, TargetId, TorpedoId, TorpedoStock, VesselId, WireJson,
    WireName,
};
use crate::uqc::{BroadcastEnded, MusicAvailability, ReachedEnemy, UqcFact};
use crate::weapons::{DecoyDeployed, HitContact, HitOwnShip, LaunchPose, TorpedoSide, WeaponsFact};

/// 水深が十分に深い（海底に当たらない）値。
fn far_seabed() -> Depth {
    Depth::from_const(10_000.0)
}

/// 氷盤の下面の深さ（氷盤の上を通る試験の値）。
fn ice_underside() -> Depth {
    Depth::from_const(20.0)
}

fn first_target() -> TargetId {
    TargetId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上"))
}

fn first_vessel() -> VesselId {
    VesselId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上"))
}

fn first_torpedo() -> TorpedoId {
    TorpedoId::new(1).unwrap_or_else(|| unreachable!("1 は 1 以上"))
}

/// 結果ごとに、そのフレームに差し込む出来事。添字は `MissionOutcome` の宣言順（成功は何もしない）。
const FACTS_BY_OUTCOME: [fn(&mut Harness); 4] = [
    push_no_fact,
    push_enemy_torpedo_hit,
    push_enemy_collision,
    push_seabed_collision,
];

fn push_no_fact(_: &mut Harness) {}

fn push_enemy_torpedo_hit(h: &mut Harness) {
    h.facts.weapons.push(Box::new(HitOwnShip {
        side: TorpedoSide::Enemy,
        torpedo: first_torpedo(),
    }));
}

fn push_enemy_collision(h: &mut Harness) {
    let other: Entity = h.world.spawn(EnemyShip).id();
    h.facts.own_ship.push(Box::new(Contacted {
        other,
        speed: ContactSpeed::saturating(Finite::from_const(1.0)),
    }));
}

fn push_seabed_collision(h: &mut Harness) {
    let other: Entity = h.world.spawn(Seabed).id();
    h.facts.own_ship.push(Box::new(Contacted {
        other,
        speed: ContactSpeed::saturating(Finite::from_const(1.0)),
    }));
}

/// 一時停止の契機の名前（宣言順: `Requested`、`TabHidden` の添字で引く）。
const PAUSE_NAMES: [WireName; 2] = [
    WireName::new_static("requested"),
    WireName::new_static("tab_hidden"),
];

fn pause_name(trigger: PauseTrigger) -> WireName {
    PAUSE_NAMES[trigger as usize].clone()
}

/// 注入する失敗の印（宣言順: `Armed`、`Off`）。`Armed` のときだけ `Some`。
const ARMED_MARK: [Option<()>; 2] = [Some(()), None];

/// 試験で、次の 1 回だけ失敗させる形の印を引く。
impl InjectedFault {
    fn armed_mark(&self) -> Option<()> {
        ARMED_MARK[*self as usize]
    }
}

/// 試験の状態の名前ごとの、その状態の試験を作る関数。名前に無いものは待機にする。
const STATE_HARNESS: [(WireName, fn() -> Harness); 3] = [
    (WireName::new_static("Running"), Harness::running),
    (WireName::new_static("Paused"), Harness::paused_with_sink),
    (WireName::new_static("Ended"), Harness::ended_with_sink),
];

/// 戦況の区分ごとに、その区分にするための出来事（宣言順: `Calm`、`Detected`、`Engaged` の添字で引く）。
const LEVEL_EFFECTS: [fn(&mut Harness, Entity, Entity); 3] = [
    |h, enemy, own| {
        h.facts.detections.push(Box::new(SourceLost {
            listener: enemy,
            source: own,
        }));
        h.parts.weapons.cleanup();
        h.parts.weapons.prepare();
    },
    |h, enemy, own| {
        h.facts.detections.push(Box::new(SourceDetected {
            listener: enemy,
            source: own,
            bearing: Bearing::wrap(Finite::from_const(0.0)),
        }));
    },
    |h, _, _| {
        let events: Vec<Box<dyn WeaponsFact>> =
            h.parts.weapons.fire_enemy_torpedo(LaunchPose::default());
        h.facts.weapons.extend(events);
    },
];

/// JSON の値が null のときだけ `Some` を返す判定の表。`find_map` で引く値と結果の組の対応。
const DESIGNATION_BY_JSON: [(Value, Designation); 2] = [
    (Value::Bool(true), Designation::Designated),
    (Value::Bool(false), Designation::NotDesignated),
];

/// 件数の和。
fn sum(left: Count, right: Count) -> Count {
    Count::of_len(left.get() + right.get())
}

/// 通知を 1 件も渡していない集計。
fn no_delivery() -> DeliveryTally {
    DeliveryTally {
        delivered: Count::of_len(0),
        dropped: Count::of_len(0),
    }
}

/// 試験で時間を進めない間隔（0 秒）。
fn zero_seconds() -> Seconds {
    Seconds::ZERO
}

/// JSON の数値を値の型にする（欠けた値は 0 として読む。試験の読み取りに限る）。
fn finite_at(value: &Value) -> Finite {
    Finite::or_zero(value.as_f64().unwrap_or(f64::NAN) as f32)
}

/// 記録用の受け口。
struct RecordingSink {
    entries: Vec<(Count, Value)>,
    frame: Count,
    throw_once: InjectedFault,
}

impl NotificationSink for RecordingSink {
    fn deliver(&mut self, json: &WireJson) -> Result<(), SinkFault> {
        self.throw_once.armed_mark().map_or(Ok(()), |()| {
            self.throw_once = InjectedFault::Off;
            Err(SinkFault)
        })?;
        let value: Value = serde_json::from_str(json.as_str()).map_err(|_| SinkFault)?;
        self.entries.push((self.frame, value));
        Ok(())
    }
}

/// フレームの間に差し込まれた出来事。
#[derive(Default)]
struct PendingFacts {
    detections: Vec<Box<dyn DetectionFact>>,
    own_ship: Vec<Box<dyn OwnShipFact>>,
    weapons: Vec<Box<dyn WeaponsFact>>,
    sonar: Vec<Box<dyn SonarFact>>,
    uqc: Vec<Box<dyn UqcFact>>,
}

impl PendingFacts {
    fn view(&self, torpedoes_in_flight: Count) -> FrameFacts<'_> {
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
    pub east_m: Finite,
    pub north_m: Finite,
}

/// NTF-06 の目標 1 件。推定が 3 項目ともなければ `estimate` は「なし」。
#[derive(Debug, Clone, PartialEq)]
pub struct SinkContact {
    pub id: Option<TargetId>,
    pub bearing: Bearing,
    pub classification: Option<WireName>,
    pub estimate: Option<Value>,
    pub estimate_position: SinkPosition,
    pub designated: Designation,
}

/// NTF-01 の海域 1 件。
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyAreaView {
    pub id: Option<AreaId>,
    goal: Value,
}

impl ReadyAreaView {
    pub fn goal_kind(&self) -> Option<WireName> {
        self.goal["kind"]
            .as_str()
            .and_then(|raw| WireName::parse(raw).ok())
    }

    pub fn goal_has_fields(&self, names: &[WireName]) -> Presence {
        names
            .iter()
            .find_map(|name| self.goal[name.as_str()].as_null())
            .map_or(Presence::Present, |()| Presence::Absent)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeView {
    pub min: Option<Finite>,
    pub max: Option<Finite>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimitsView {
    pub heading: RangeView,
    pub depth: RangeView,
    pub speed: RangeView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyView {
    pub protocol_version: Option<ProtocolVersion>,
}

fn range_of(value: &Value) -> RangeView {
    RangeView {
        min: value["min"].as_f64().map(|raw| Finite::or_zero(raw as f32)),
        max: value["max"].as_f64().map(|raw| Finite::or_zero(raw as f32)),
    }
}

fn position_of(value: &Value) -> SinkPosition {
    SinkPosition {
        east_m: finite_at(&value["eastM"]),
        north_m: finite_at(&value["northM"]),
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
    failing_encode: InjectedFault,
    frame_count: Count,
    sortie_mark: Count,
    rejections: Vec<Rejection>,
    reports: Vec<CrewReport>,
    tally: ForwardTally,
    delivery: DeliveryTally,
    last_raw: WireJson,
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
        let _ = parts
            .uqc
            .set_music_availability(MusicAvailability::Available);
        Harness {
            world: World::new(),
            mission: Mission::new(),
            parts,
            publisher: Publisher::new(),
            tracked: Vec::new(),
            facts: PendingFacts::default(),
            command_facts: PendingFacts::default(),
            sink: RecordingSink {
                entries: Vec::new(),
                frame: Count::of_len(0),
                throw_once: InjectedFault::Off,
            },
            failing_encode: InjectedFault::Off,
            frame_count: Count::of_len(0),
            sortie_mark: Count::of_len(0),
            rejections: Vec::new(),
            reports: Vec::new(),
            tally: ForwardTally::default(),
            delivery: no_delivery(),
            last_raw: WireJson::new(String::new()),
            enemy: None,
            inbox: CommandQueue::default(),
        }
    }

    // ---- 準備 ----------------------------------------------------------------------------

    /// 任務の開始時の一括（NTF-03、NTF-02、NTF-06）は出さずに、出撃した状態にする。
    fn start_quietly(&mut self, area: AreaId) {
        self.push_raw(WireJson::new(format!(
            r#"{{"kind": "sortie", "areaId": "{}"}}"#,
            area.as_str()
        )));
        self.process_commands();
        let view: PublishView<'_> = PublishView {
            state: self.mission.kind(),
            own_ship: own_ship_state(&self.world),
            tracked: &self.tracked,
            designated: self.parts.weapons.designated_target(),
            torpedo_stock: self.parts.weapons.torpedo_stock(),
            decoy_stock: self.parts.weapons.decoy_stock(),
        };
        self.publisher.mark_start_published(&view);
        let _clock = self.mission.decide_clock(FrameDeltaSeconds::ZERO);
        self.publish(zero_seconds());
    }

    fn clear_logs(&mut self) {
        self.rejections.clear();
        self.reports.clear();
        self.tally = ForwardTally::default();
        self.delivery = no_delivery();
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
        h.start_quietly(
            AreaId::parse("tokyo-sagami").unwrap_or_else(|_| unreachable!("試験の海域は有効")),
        );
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
        let build: Option<fn() -> Harness> =
            WireName::parse(&format!("{state:?}"))
                .ok()
                .and_then(|label| {
                    STATE_HARNESS
                        .iter()
                        .find(|entry| entry.0 == label)
                        .map(|entry| entry.1)
                });
        build.map_or_else(Harness::standby, |make| make())
    }

    /// 最初の受け口の呼び出しを 1 回だけ失敗させる。
    pub fn running_with_throwing_sink_once() -> Harness {
        let mut h: Harness = Harness::running();
        h.sink.entries.clear();
        h.sink.throw_once = InjectedFault::Armed;
        h
    }

    /// 次の通知の JSON 化を 1 回だけ失敗させる。
    pub fn running_with_unserializable_next() -> Harness {
        let mut h: Harness = Harness::running();
        h.sink.entries.clear();
        h.failing_encode = InjectedFault::Armed;
        h
    }

    // ---- NTF-01 の静的な読み出し ---------------------------------------------------------------

    fn ready_value() -> Value {
        let notice: Box<dyn Notification> = Box::new(ReadyNotice::from_scenario());
        notice.to_value()
    }

    pub fn ready_areas() -> Vec<ReadyAreaView> {
        Harness::ready_value()["areas"]
            .as_array()
            .map(|areas| {
                areas
                    .iter()
                    .map(|area| ReadyAreaView {
                        id: area["id"].as_str().and_then(|raw| AreaId::parse(raw).ok()),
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
    pub fn send_command(&mut self, raw: WireJson) {
        self.last_raw = raw.clone();
        self.inbox.push(&raw);
    }

    pub fn push_raw(&mut self, raw: WireJson) {
        self.send_command(raw);
    }

    pub fn last_pushed_raw(&self) -> WireJson {
        self.last_raw.clone()
    }

    pub fn queued_len(&self) -> Count {
        self.inbox.len()
    }

    /// 積まれた下令を順に処理して、通知を送る。時間は進めない。
    pub fn drain(&mut self) {
        self.process_commands();
        self.publish(zero_seconds());
    }

    pub fn pause(&mut self, trigger: PauseTrigger) {
        self.push_raw(WireJson::new(format!(
            r#"{{"kind": "pause", "trigger": "{}"}}"#,
            pause_name(trigger).as_str()
        )));
        self.drain();
    }

    pub fn resume(&mut self) {
        self.push_raw(WireJson::new(r#"{"kind": "resume"}"#.to_owned()));
        self.drain();
    }

    pub fn return_to_selection(&mut self) {
        self.push_raw(WireJson::new(
            r#"{"kind": "return_to_selection"}"#.to_owned(),
        ));
        self.drain();
    }

    pub fn sortie_and_drain(&mut self, area: AreaId) {
        self.sortie_mark = Count::of_len(self.sink.entries.len());
        self.push_raw(WireJson::new(format!(
            r#"{{"kind": "sortie", "areaId": "{}"}}"#,
            area.as_str()
        )));
        self.drain();
    }

    pub fn start_broadcast_and_drain(&mut self) {
        self.push_raw(WireJson::new(r#"{"kind": "start_broadcast"}"#.to_owned()));
        self.drain();
    }

    fn process_commands(&mut self) {
        let pending = self.inbox.take_all();
        let detected: Vec<TargetId> = self.tracked.iter().map(|tracked| tracked.id).collect();
        let sea = |_: HorizontalPosition| SeaSample {
            seabed: Some(far_seabed()),
            ice_underside: None,
            current: None,
            thermocline: None,
        };
        let context: DispatchContext<'_> = DispatchContext {
            detected: &detected,
            receivers: &[],
            sea: &sea,
        };
        let out = dispatch(
            pending,
            &mut self.world,
            &mut self.mission,
            &mut self.parts,
            &mut self.publisher,
            &context,
        );
        self.tally = ForwardTally {
            own_ship: sum(self.tally.own_ship, out.tally.own_ship),
            silent: sum(self.tally.silent, out.tally.silent),
            sonar: sum(self.tally.sonar, out.tally.sonar),
            weapons: sum(self.tally.weapons, out.tally.weapons),
            uqc: sum(self.tally.uqc, out.tally.uqc),
            mission: sum(self.tally.mission, out.tally.mission),
        };
        self.rejections.extend(out.rejections);
        self.command_facts.own_ship.extend(out.own_ship);
        self.command_facts.weapons.extend(out.weapons);
        self.command_facts.uqc.extend(out.uqc);
    }

    // ---- 1 フレーム ----------------------------------------------------------------------

    /// 溜めた通知を受け口へ渡す。
    fn deliver_pending(&mut self) {
        let batch: Vec<Box<dyn Notification>> = self.publisher.take();
        if Count::of_len(batch.len()) == Count::ZERO {
            return;
        }
        self.reports.extend(
            batch
                .iter()
                .filter_map(|notification| notification.downcast_ref::<CrewNotice>())
                .map(|crew| crew.report.clone()),
        );
        self.frame_count = self.frame_count.increment();
        self.sink.frame = self.frame_count;
        let failing: &mut InjectedFault = &mut self.failing_encode;
        let mut encode = |notification: &dyn Notification| -> Result<WireJson, EncodeFault> {
            failing.armed_mark().map_or_else(
                || notification.to_json(),
                |()| {
                    *failing = InjectedFault::Off;
                    Err(EncodeFault)
                },
            )
        };
        let outcome: DeliveryTally = deliver_with(&batch, &mut encode, &mut self.sink);
        self.delivery = DeliveryTally {
            delivered: sum(self.delivery.delivered, outcome.delivered),
            dropped: sum(self.delivery.dropped, outcome.dropped),
        };
    }

    /// 起動後の最初の NTF-01、実時間の間隔の通知を出して、受け口へ渡す。
    fn publish(&mut self, real: Seconds) {
        let view: PublishView<'_> = PublishView {
            state: self.mission.kind(),
            own_ship: own_ship_state(&self.world),
            tracked: &self.tracked,
            designated: self.parts.weapons.designated_target(),
            torpedo_stock: self.parts.weapons.torpedo_stock(),
            decoy_stock: self.parts.weapons.decoy_stock(),
        };
        self.publisher.flush(&view, real);
        self.deliver_pending();
    }

    /// F1 下令、F2 時計、F4・F5 集計と判定、通知の送出（F3 は呼ばない）。
    pub fn frame_with_delta_secs(&mut self, secs: Seconds) {
        self.process_commands();
        let _clock = self.mission.decide_clock(FrameDeltaSeconds::capped(secs));
        let elapsed = self.mission.elapsed();

        let mut facts: PendingFacts = std::mem::take(&mut self.facts);
        self.publisher
            .on_simulation(&self.world, &facts.view(Count::of_len(0)), elapsed);
        let command_facts: PendingFacts = std::mem::take(&mut self.command_facts);
        facts.own_ship.extend(command_facts.own_ship);
        facts.weapons.extend(command_facts.weapons);
        facts.uqc.extend(command_facts.uqc);

        let torpedoes = Count::of_len(self.parts.weapons.flying_torpedoes().len());
        let ice = |_: HorizontalPosition| Some(ice_underside());
        let out = self
            .mission
            .finish_frame(&mut self.world, &facts.view(torpedoes), Some(&ice));
        self.publisher.on_mission(&out);
        self.publish(secs);
    }

    pub fn advance_real_time(&mut self, secs: Seconds) {
        self.frame_with_delta_secs(secs);
    }

    /// 報告の種類の名前で、同じフレームの報告をそのまま出す。
    pub fn emit_frame_events(&mut self, kinds: &[ReportKind]) {
        let elapsed = self.mission.elapsed();
        for kind in kinds {
            self.publisher
                .push_report(crew::sample_report(*kind), elapsed);
        }
        self.publish(zero_seconds());
    }

    // ---- 状態の置き方 ----------------------------------------------------------------------

    fn own_entity(&mut self) -> Option<Entity> {
        self.world
            .query_filtered::<Entity, With<OwnShip>>()
            .iter(&self.world)
            .next()
    }

    fn enemy(&mut self) -> Entity {
        let alive: Option<Entity> = self
            .enemy
            .and_then(|e| self.world.get_entity(e).map(|_| e).ok());
        alive.unwrap_or_else(|| {
            let entity: Entity = self.world.spawn(EnemyShip).id();
            self.enemy = Some(entity);
            entity
        })
    }

    pub fn set_own_position(&mut self, position: HorizontalPosition) {
        self.own_entity().into_iter().for_each(|own| {
            self.world
                .get_mut::<OwnShipState>(own)
                .into_iter()
                .for_each(|mut state| state.position = position);
        });
    }

    /// 探知していない敵艦を置く。C-14 はこの位置を読まない。
    pub fn add_hidden_enemy_at(&mut self, position: HorizontalPosition) {
        self.world.spawn((
            EnemyShip,
            Transform::from_xyz(position.east().get(), -100.0, -position.north().get()),
        ));
    }

    /// 探知中の目標を、無ければ置いてから返す。
    fn tracked_mut(&mut self, id: TargetId) -> &mut TrackedTarget {
        let found = self.tracked.iter().position(|tracked| tracked.id == id);
        let index = found.unwrap_or_else(|| {
            self.tracked.push(TrackedTarget {
                id,
                bearing: Bearing::wrap(Finite::from_const(0.0)),
                kind: TargetKind::Unidentified,
                origin: DetectionOrigin::Passive,
                estimate: TargetEstimate::default(),
                confidence: EstimateConfidence::from_const(0.0),
            });
            self.tracked.len() - 1
        });
        &mut self.tracked[index]
    }

    /// 探知中の目標を 1 件置き、指定の下令を積む（次のフレームで効く）。
    pub fn designate_contact(&mut self, id: TargetId) {
        self.tracked_mut(id);
        self.push_raw(WireJson::new(format!(
            r#"{{"kind": "designate_target", "targetId": {}}}"#,
            id.get()
        )));
    }

    pub fn set_estimate(&mut self, position: HorizontalPosition) {
        self.tracked_mut(first_target()).estimate.position = Some(EstimatedPosition::new(position));
    }

    pub fn clear_estimate(&mut self) {
        for tracked in &mut self.tracked {
            tracked.estimate = TargetEstimate::default();
        }
    }

    /// 引数は (魚雷の残り, デコイの残り)。
    pub fn set_stocks(&mut self, torpedoes: TorpedoStock, decoys: DecoyStock) {
        for _ in 0..LOADOUT {
            if self.parts.weapons.decoy_stock().get() <= decoys.get() {
                break;
            }
            let _ = self.parts.weapons.deploy_decoy();
        }
        if self.parts.weapons.torpedo_stock().get() > torpedoes.get() {
            let id: TargetId = first_target();
            self.tracked_mut(id);
            let _ = self.parts.weapons.designate_target(id, &[id]);
            for _ in 0..LOADOUT {
                if self.parts.weapons.torpedo_stock().get() <= torpedoes.get() {
                    break;
                }
                let _ = self.parts.weapons.fire_torpedo(&[id]);
                let _ = self
                    .parts
                    .weapons
                    .advance_with_detection(Seconds::from_const(10.0), &[id]);
            }
        }
    }

    // ---- 出来事の差し込み ------------------------------------------------------------------

    fn finish_with(&mut self, build: impl FnOnce(&mut Harness)) {
        build(self);
        self.frame_with_delta_secs(zero_seconds());
    }

    /// 突破線の北・包囲網の外へ自艦を置いて、達成させる。
    fn cross_goal(&mut self) {
        let definition = self
            .mission
            .area()
            .cloned()
            .and_then(|area| scenario::lookup(&area));
        definition.into_iter().for_each(|definition| {
            let start: HorizontalPosition = definition.own_start().position();
            let position: HorizontalPosition = definition.achievement_figure().chase_point(start);
            self.set_own_position(position);
        });
    }

    pub fn end_mission_this_frame_success(&mut self) {
        self.finish_with(|h| h.cross_goal());
    }

    pub fn end_mission_this_frame(&mut self) {
        self.end_mission_this_frame_success();
    }

    /// 結果の原因ごとに、そのフレームに起こす出来事（宣言順: 成功（何もしない）・3 原因）。
    pub fn end_mission_this_frame_with_failure_cause(&mut self, cause: MissionOutcome) {
        self.finish_with(|h| FACTS_BY_OUTCOME[cause as usize](h));
    }

    /// 7 種の戦術を、並びを崩して 1 フレームに差し込む。
    pub fn use_all_tactics_in_random_order_for_test(&mut self) {
        self.own_entity().into_iter().for_each(|own| {
            let enemy: Entity = self.enemy();
            self.finish_with(|h| {
                h.facts.uqc.push(Box::new(ReachedEnemy {
                    target: first_vessel(),
                }));
                h.facts.detections.push(Box::new(SourceMasked {
                    listener: enemy,
                    source: own,
                }));
                h.facts.weapons.push(Box::new(DecoyDeployed));
                h.facts.own_ship.push(Box::new(ThermoclineCrossed {
                    direction: crate::submarine::control::CrossingDirection::UpToDown,
                }));
                h.facts.sonar.push(Box::new(RearIlluminationJudged {
                    target: first_target(),
                }));
                h.facts.detections.push(Box::new(SourceEnteredBaffle {
                    listener: enemy,
                    source: own,
                }));
                h.facts.own_ship.push(Box::new(ModeChanged {
                    mode: NavigationMode::Silent,
                }));
            });
        });
    }

    /// 戦況の区分（calm・detected・engaged）を、その区分にする。
    pub fn set_level_for_test(&mut self, level: SituationLevel) {
        self.own_entity().into_iter().for_each(|own| {
            let enemy: Entity = self.enemy();
            self.finish_with(|h| LEVEL_EFFECTS[level as usize](h, enemy, own));
        });
    }

    pub fn enemy_launches_torpedo(&mut self) {
        self.finish_with(|h| {
            let events: Vec<Box<dyn WeaponsFact>> =
                h.parts.weapons.fire_enemy_torpedo(LaunchPose::default());
            h.facts.weapons.extend(events);
        });
    }

    pub fn own_torpedo_hits_enemy(&mut self) {
        self.finish_with(|h| {
            h.facts.weapons.push(Box::new(HitContact {
                side: TorpedoSide::OwnShip,
                torpedo: first_torpedo(),
                target: first_target(),
            }));
        });
    }

    pub fn enemy_torpedo_hits_own_ship(&mut self) {
        self.end_mission_this_frame_with_failure_cause(MissionOutcome::EnemyTorpedo);
    }

    pub fn broadcast_received_by_enemy(&mut self) {
        self.finish_with(|h| {
            h.facts.uqc.push(Box::new(ReachedEnemy {
                target: first_vessel(),
            }));
        });
    }

    pub fn broadcast_ends(&mut self) {
        self.finish_with(|h| h.facts.uqc.push(Box::new(BroadcastEnded)));
    }

    // ---- 読み取り --------------------------------------------------------------------------

    /// 任務の状態。待機のときは「なし」。
    pub fn mission_state(&self) -> Option<&dyn MissionPhase> {
        self.mission
            .kind()
            .is_standby()
            .map_or(Some(self.mission.phase()), |()| None)
    }

    pub fn elapsed_secs(&self) -> MissionElapsed {
        self.mission.elapsed()
    }

    /// 針路の目標値。
    pub fn target_heading(&mut self) -> Option<crate::units::Heading> {
        self.drain();
        own_ship_state(&self.world).map(|state| state.target_heading())
    }

    /// 深度の目標値。
    pub fn target_depth(&mut self) -> Option<crate::units::Depth> {
        self.drain();
        own_ship_state(&self.world).map(|state| state.target_depth())
    }

    /// 速力の目標値。命令された速力は静粛航行の上限で丸める前の値。
    pub fn target_speed(&mut self) -> Option<crate::submarine::control::SpeedOrder> {
        self.drain();
        own_ship_state(&self.world).map(|state| state.ordered_speed())
    }

    /// 受け付けられなかった下令の理由。読む前に、積まれた下令を処理する。
    pub fn rejections(&mut self) -> Vec<Rejection> {
        self.drain();
        self.rejections.clone()
    }

    pub fn crew_reports(&mut self) -> Vec<CrewReport> {
        self.drain();
        self.reports.clone()
    }

    pub fn last_ack_text(&mut self) -> Option<ReportText> {
        self.drain();
        self.reports
            .iter()
            .rev()
            .find(|report| report.kind().wire_name().as_str().starts_with("ack_"))
            .map(|report| report.report_text().clone())
    }

    pub fn last_crew_kind(&mut self) -> Option<ReportKind> {
        self.drain();
        self.reports.last().map(|report| report.kind())
    }

    pub fn dev_log_codes(&self) -> Vec<DevLogCode> {
        let mut codes: Vec<DevLogCode> = self.inbox.dev_log().to_vec();
        self.world
            .get_resource::<DevLog>()
            .into_iter()
            .for_each(|log| codes.extend(log.entries().iter().cloned()));
        codes
    }

    pub fn forwarded_to_sonar(&mut self) -> Count {
        self.drain();
        self.tally.sonar
    }

    pub fn forwarded_to_mission(&mut self) -> Count {
        self.drain();
        self.tally.mission
    }

    pub fn silent_forwarded(&mut self) -> Count {
        self.drain();
        self.tally.silent
    }

    pub fn own_ship_forwarded(&mut self) -> Count {
        self.drain();
        self.tally.own_ship
    }

    pub fn weapons_forwarded(&mut self) -> Count {
        self.drain();
        self.tally.weapons
    }

    pub fn uqc_forwarded(&mut self) -> Count {
        self.drain();
        self.tally.uqc
    }

    /// 通知を渡せた件数と、捨てた件数（`deliver_with` の結果を積み上げたもの）。
    pub fn delivery_tally(&mut self) -> DeliveryTally {
        self.drain();
        self.delivery
    }

    // ---- 受け口の記録 ----------------------------------------------------------------------

    fn type_of(entry: &(Count, Value)) -> Option<WireName> {
        entry.1["type"]
            .as_str()
            .and_then(|raw| WireName::parse(raw).ok())
    }

    fn last_of(&self, type_name: &WireName) -> Value {
        self.sink
            .entries
            .iter()
            .rev()
            .find(|entry| entry.1["type"] == type_name.as_str())
            .map(|entry| entry.1.clone())
            .unwrap_or(Value::Null)
    }

    pub fn delivered_count(&self) -> Count {
        Count::of_len(self.sink.entries.len())
    }

    /// 任務に属する印（`MissionOwned`）の付いた実体の数。読むのは呼び出し時点の World。
    pub fn owned_entity_count(&self) -> Count {
        Count::of_len(
            self.world
                .iter_entities()
                .filter(|e| e.contains::<MissionOwned>())
                .count(),
        )
    }

    pub fn sink_count(&self, type_name: &WireName) -> Count {
        Count::of_len(
            self.sink
                .entries
                .iter()
                .filter(|entry| entry.1["type"] == type_name.as_str())
                .count(),
        )
    }

    fn last_frame_entries(&self) -> Vec<&(Count, Value)> {
        self.sink
            .entries
            .last()
            .map(|entry| entry.0)
            .map_or_else(Vec::new, |last| {
                self.sink
                    .entries
                    .iter()
                    .filter(|entry| entry.0 == last)
                    .collect()
            })
    }

    pub fn sink_types_last_frame(&self) -> Vec<WireName> {
        self.last_frame_entries()
            .into_iter()
            .filter_map(Harness::type_of)
            .collect()
    }

    pub fn sink_crew_kinds_last_frame(&self) -> Vec<WireName> {
        let crew: WireName = WireName::new_static("crew");
        self.last_frame_entries()
            .into_iter()
            .filter_map(|entry| {
                Harness::type_of(entry)
                    .filter(|name| *name == crew)
                    .map(|_| entry)
            })
            .filter_map(|entry| {
                entry.1["kind"]
                    .as_str()
                    .and_then(|raw| WireName::parse(raw).ok())
            })
            .collect()
    }

    pub fn sink_types_since_sortie(&self) -> Vec<WireName> {
        self.sink
            .entries
            .iter()
            .skip(self.sortie_mark.get())
            .filter_map(Harness::type_of)
            .collect()
    }

    pub fn last_tactical_contacts(&self) -> Vec<SinkContact> {
        let tactical: Value = self.last_of(&WireName::new_static("tactical"));
        tactical["contacts"]
            .as_array()
            .map(|contacts| {
                contacts
                    .iter()
                    .map(|contact| {
                        let estimate: &Value = &contact["estimate"];
                        let estimate_present: Option<&Value> = [
                            &estimate["position"],
                            &estimate["course"],
                            &estimate["speed"],
                        ]
                        .into_iter()
                        .find_map(|field| field.as_null().map_or(Some(field), |()| None));
                        SinkContact {
                            id: contact["id"]
                                .as_u64()
                                .and_then(|raw| u32::try_from(raw).ok())
                                .and_then(TargetId::new),
                            bearing: Bearing::wrap(finite_at(&contact["bearing"])),
                            classification: contact["classification"]
                                .as_str()
                                .and_then(|raw| WireName::parse(raw).ok()),
                            estimate: estimate_present.map(|_| estimate.clone()),
                            estimate_position: position_of(&estimate["position"]),
                            designated: DESIGNATION_BY_JSON
                                .iter()
                                .find(|entry| entry.0 == contact["designated"])
                                .map_or(Designation::NotDesignated, |entry| entry.1),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn last_tactical_stocks(&self) -> (TorpedoStock, DecoyStock) {
        let tactical: Value = self.last_of(&WireName::new_static("tactical"));
        let torpedo = tactical["torpedoStock"]
            .as_u64()
            .and_then(|raw| u8::try_from(raw).ok())
            .unwrap_or(u8::MAX);
        let decoy = tactical["decoyStock"]
            .as_u64()
            .and_then(|raw| u8::try_from(raw).ok())
            .unwrap_or(u8::MAX);
        (
            TorpedoStock::saturating(torpedo),
            DecoyStock::saturating(decoy),
        )
    }

    pub fn last_telemetry_position(&self) -> HorizontalPosition {
        let position: SinkPosition =
            position_of(&self.last_of(&WireName::new_static("telemetry"))["position"]);
        HorizontalPosition::new(position.east_m, position.north_m)
    }

    pub fn last_ready(&self) -> ReadyView {
        let protocol: Option<ProtocolVersion> =
            self.last_of(&WireName::new_static("ready"))["protocolVersion"]
                .as_u64()
                .and_then(|raw| u8::try_from(raw).ok())
                .and_then(|raw| ProtocolVersion::new(raw).ok());
        ReadyView {
            protocol_version: protocol,
        }
    }

    pub fn last_state_json(&self) -> Value {
        self.last_of(&WireName::new_static("mission_state"))
    }

    pub fn last_state_trigger(&self) -> Option<WireName> {
        self.last_state_json()["trigger"]
            .as_str()
            .and_then(|raw| WireName::parse(raw).ok())
    }

    pub fn last_result_json(&self) -> Value {
        self.last_of(&WireName::new_static("mission_result"))
    }

    pub fn last_result_tactics(&self) -> Vec<WireName> {
        self.last_result_json()["tacticsUsed"]
            .as_array()
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str().and_then(|raw| WireName::parse(raw).ok()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    }

    pub fn last_situation_level(&self) -> Option<WireName> {
        self.last_of(&WireName::new_static("situation"))["level"]
            .as_str()
            .and_then(|raw| WireName::parse(raw).ok())
    }

    pub fn last_weapon_event(&self) -> Option<WireName> {
        self.last_of(&WireName::new_static("weapon_event"))["event"]
            .as_str()
            .and_then(|raw| WireName::parse(raw).ok())
    }

    pub fn last_broadcast_state(&self) -> Option<WireName> {
        self.last_of(&WireName::new_static("broadcast"))["state"]
            .as_str()
            .and_then(|raw| WireName::parse(raw).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_harness_starts_with_an_empty_sink() {
        let h: Harness = Harness::running();
        assert_eq!(
            h.sink_count(&WireName::new_static("telemetry")),
            Count::of_len(0)
        );
        assert_eq!(
            h.sink_count(&WireName::new_static("situation")),
            Count::of_len(0)
        );
    }
}
