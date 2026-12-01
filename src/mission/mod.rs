//! C-11 任務。任務の状態と時計を持ち、達成条件と失敗条件を判定し、R2 の準備と片付けを順に呼ぶ。
//!
//! 出典: `docs/detailed-design/mission.md` 2.1、2.2、3.1、3.4〜3.8。
//! `MissionClock` を書くのは C-11 だけ（`Mission::decide_clock`）。1 フレームの順序（F1〜F7）は C-19 が組み立てる。
//! C-11 が受け持つのは F1（`apply_requests`）、F2（`decide_clock`）、F5（`finish_frame` の後半）。F4 は C-10 を呼ぶ。

mod judge;
pub mod parts;
#[cfg(feature = "test-support")]
pub mod testing;

use std::collections::HashSet;

use bevy::ecs::resource::IsResource;
use bevy::log::warn;
use bevy::prelude::*;

use crate::scenario::{self, AreaDefinition};
use crate::situation::EnemyShip;
use crate::situation::{FrameFacts, Situation, SituationEvent, TacticSet};
use crate::submarine::{OwnShip, OwnShipEvent, OwnShipState};
use crate::terrain::Seabed;
use crate::units::{
    Acceptance, Achievement, AreaId, Finite, FrameDeltaSeconds, HorizontalPosition, MissionClock,
    Position, Presence, Seconds, StartFrame, WireName,
};
use crate::weapons::{HitEntity, WeaponsEvent};

pub use crate::units::MissionElapsed;
pub use judge::{Goal, IceQuery};
pub use parts::{CoreParts, MissionParts, PartKind, PrepareOutcome};

/// 任務の「任務に属する」印（C-01 の印）。準備で作った実体に付き、片付けの消し漏れの確認に使う。
/// C-01 の型定義に無いため、C-11 に置く。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissionOwned;

/// 一時停止の契機。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseTrigger {
    Requested,
    TabHidden,
}

/// 失敗の原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCause {
    EnemyTorpedo,
    EnemyCollision,
    SeabedCollision,
}

/// 任務の結果。成功に失敗の原因は付かない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionOutcome {
    Success,
    Failure { cause: FailureCause },
}

/// 任務の状態。「任務が無い」は `Option<MissionState>` の「なし」で表す。
#[derive(Debug, Clone, PartialEq)]
pub enum MissionState {
    Running {
        area: AreaId,
    },
    Paused {
        area: AreaId,
        trigger: PauseTrigger,
    },
    Ended {
        area: AreaId,
        outcome: MissionOutcome,
    },
}

impl MissionState {
    pub fn area(&self) -> &AreaId {
        match self {
            MissionState::Running { area }
            | MissionState::Paused { area, .. }
            | MissionState::Ended { area, .. } => area,
        }
    }
}

/// 状態が変わった契機。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionCause {
    Sortie,
    Retry,
    Paused(PauseTrigger),
    Resumed,
    Achieved,
    ShipLost,
    ReturnToSelect,
}

/// 要求を拒否した理由。文字列で運ばない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionRejectReason {
    UnknownArea,
    InvalidState,
}

/// C-12 が送る要求（CMD-11〜CMD-15）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissionRequest {
    Sortie(AreaId),
    Retry,
    ReturnToSelection,
    Pause(PauseTrigger),
    Resume,
}

/// 要求の種類。拒否の出来事に載せる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Sortie,
    Retry,
    ReturnToSelection,
    Pause,
    Resume,
}

impl MissionRequest {
    pub fn kind(&self) -> RequestKind {
        match self {
            MissionRequest::Sortie(_) => RequestKind::Sortie,
            MissionRequest::Retry => RequestKind::Retry,
            MissionRequest::ReturnToSelection => RequestKind::ReturnToSelection,
            MissionRequest::Pause(_) => RequestKind::Pause,
            MissionRequest::Resume => RequestKind::Resume,
        }
    }
}

/// 状態ごとの受け付け可否の表（2.1）。対応表はここ 1 か所に持つ。
fn accepts(kind: RequestKind, state: Option<&MissionState>) -> Acceptance {
    let accepted = matches!(
        (kind, state),
        (RequestKind::Sortie, None)
            | (RequestKind::Retry, Some(MissionState::Ended { .. }))
            | (RequestKind::ReturnToSelection, Some(_))
            | (RequestKind::Pause, Some(MissionState::Running { .. }))
            | (RequestKind::Resume, Some(MissionState::Paused { .. }))
    );
    if accepted {
        Acceptance::Accepted
    } else {
        Acceptance::Refused
    }
}

/// 「任務の状態が変わった」（NTF-07 の元）。
#[derive(Debug, Clone, PartialEq)]
pub struct MissionStateChanged {
    pub from: Option<MissionState>,
    pub to: Option<MissionState>,
    /// 新しい状態の海域。待機では「なし」。
    pub area: Option<AreaId>,
    pub cause: TransitionCause,
    pub elapsed: MissionElapsed,
}

/// 「任務の結果が確定した」（NTF-08 の元）。
#[derive(Debug, Clone, PartialEq)]
pub struct MissionResult {
    pub outcome: MissionOutcome,
    pub elapsed: MissionElapsed,
    pub tactics: TacticSet,
}

/// 「要求を受け付けられない」。通知にも無線ログにもしない（2.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissionRejected {
    pub request: RequestKind,
    pub reason: MissionRejectReason,
}

/// C-11 が出す出来事（2.2）。
#[derive(Debug, Clone, PartialEq)]
pub enum MissionEvent {
    StateChanged(MissionStateChanged),
    ResultFixed(MissionResult),
    Rejected(MissionRejected),
}

impl MissionEvent {
    pub fn kind_name(&self) -> WireName {
        match self {
            MissionEvent::StateChanged(_) => WireName::new_static("mission_state_changed"),
            MissionEvent::ResultFixed(_) => WireName::new_static("mission_result_fixed"),
            MissionEvent::Rejected(_) => WireName::new_static("request_rejected"),
        }
    }
}

/// 1 回の呼び出しで出た出来事。C-10 の分と C-11 の分。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Emitted {
    pub mission: Vec<MissionEvent>,
    pub situation: Vec<SituationEvent>,
}

impl Emitted {
    pub fn extend(&mut self, other: Emitted) {
        self.mission.extend(other.mission);
        self.situation.extend(other.situation);
    }
}

/// 開発者向けの記録の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevLogCode {
    /// コアの内部の不整合（SE-11）。
    Se11,
}

impl std::fmt::Display for DevLogCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DevLogCode::Se11 => write!(f, "SE-11"),
        }
    }
}

/// 開発者向けの記録。ブラウザへは出さない。
#[derive(Resource, Debug, Clone, Default)]
pub struct DevLog {
    entries: Vec<DevLogCode>,
}

impl DevLog {
    pub fn entries(&self) -> &[DevLogCode] {
        &self.entries
    }
}

fn log_dev(world: &mut World, code: DevLogCode) {
    warn!("mission: {code}");
    if !world.contains_resource::<DevLog>() {
        world.insert_resource(DevLog::default());
    }
    if let Some(mut log) = world.get_resource_mut::<DevLog>() {
        log.entries.push(code);
    }
}

/// 自艦の位置。自艦の実体や状態が無いときは「なし」。
fn own_position(world: &World) -> Option<Position> {
    let entity = world.iter_entities().find(|e| e.contains::<OwnShip>())?;
    entity.get::<OwnShipState>().map(OwnShipState::position)
}

/// 喪失の原因。表の上から（魚雷、海底、敵艦）の優先順位で選ぶ。
fn loss_cause(world: &World, facts: &FrameFacts<'_>) -> Option<FailureCause> {
    let torpedo: Presence = if facts.weapons.iter().any(|event| {
        matches!(
            event,
            WeaponsEvent::Hit {
                hit: HitEntity::OwnShip,
                ..
            }
        )
    }) {
        Presence::Present
    } else {
        Presence::Absent
    };
    if torpedo == Presence::Present {
        return Some(FailureCause::EnemyTorpedo);
    }
    let contacts = || {
        facts.own_ship.iter().filter_map(|event| match event {
            OwnShipEvent::Contacted { other, .. } => Some(*other),
            _ => None,
        })
    };
    if contacts().any(|other| world.get::<Seabed>(other).is_some()) {
        return Some(FailureCause::SeabedCollision);
    }
    if contacts().any(|other| world.get::<EnemyShip>(other).is_some()) {
        return Some(FailureCause::EnemyCollision);
    }
    None
}

/// 任務。状態、時計、判定の前提を持つ。
#[derive(Resource, Debug)]
pub struct Mission {
    state: Option<MissionState>,
    elapsed: MissionElapsed,
    situation: Situation,
    goal: Option<Goal>,
    previous_position: Option<HorizontalPosition>,
    /// 出撃・再挑戦を受けたフレームの F2 は「止まっている」にする（3.5）。
    fresh_start: StartFrame,
}

impl Default for Mission {
    fn default() -> Mission {
        Mission::new()
    }
}

impl Mission {
    pub fn new() -> Mission {
        Mission {
            state: None,
            elapsed: MissionElapsed::ZERO,
            situation: Situation::new(),
            goal: None,
            previous_position: None,
            fresh_start: StartFrame::Continuing,
        }
    }

    pub fn state(&self) -> Option<&MissionState> {
        self.state.as_ref()
    }

    pub fn elapsed(&self) -> MissionElapsed {
        self.elapsed
    }

    pub fn situation(&self) -> &Situation {
        &self.situation
    }

    /// 判定に使う前のフレームの位置。
    pub fn previous_position(&self) -> Option<HorizontalPosition> {
        self.previous_position
    }

    // ---- F1: 要求の適用 ---------------------------------------------------------------------

    /// 任務の進行に関する要求を、次の下令を見る前に適用する（一時停止を含む）。
    pub fn apply_requests(
        &mut self,
        world: &mut World,
        parts: &mut dyn MissionParts,
        requests: Vec<MissionRequest>,
    ) -> Emitted {
        let mut out: Emitted = Emitted::default();
        for request in requests {
            self.apply(world, parts, request, &mut out);
        }
        out
    }

    fn reject(request: RequestKind, reason: MissionRejectReason, out: &mut Emitted) {
        out.mission
            .push(MissionEvent::Rejected(MissionRejected { request, reason }));
    }

    fn apply(
        &mut self,
        world: &mut World,
        parts: &mut dyn MissionParts,
        request: MissionRequest,
        out: &mut Emitted,
    ) {
        let kind: RequestKind = request.kind();
        if accepts(kind, self.state.as_ref()) == Acceptance::Refused {
            Mission::reject(kind, MissionRejectReason::InvalidState, out);
            return;
        }
        match request {
            MissionRequest::Sortie(area) => match scenario::lookup(&area) {
                Some(definition) => {
                    self.start(world, parts, definition, TransitionCause::Sortie, out)
                }
                None => Mission::reject(kind, MissionRejectReason::UnknownArea, out),
            },
            MissionRequest::Retry => {
                let Some(MissionState::Ended { area, .. }) = self.state.clone() else {
                    return;
                };
                match scenario::lookup(&area) {
                    Some(definition) => {
                        self.start(world, parts, definition, TransitionCause::Retry, out)
                    }
                    None => Mission::reject(kind, MissionRejectReason::UnknownArea, out),
                }
            }
            MissionRequest::ReturnToSelection => {
                let before: Option<MissionState> = self.state.take();
                let elapsed: MissionElapsed = self.elapsed;
                self.teardown_world(world, parts);
                self.clear_progress();
                out.mission
                    .push(MissionEvent::StateChanged(MissionStateChanged {
                        from: before,
                        to: None,
                        area: None,
                        cause: TransitionCause::ReturnToSelect,
                        elapsed,
                    }));
            }
            MissionRequest::Pause(trigger) => {
                if let Some(MissionState::Running { area }) = self.state.clone() {
                    let to: MissionState = MissionState::Paused { area, trigger };
                    self.change_state(to, TransitionCause::Paused(trigger), out);
                }
            }
            MissionRequest::Resume => {
                if let Some(MissionState::Paused { area, .. }) = self.state.clone() {
                    self.change_state(
                        MissionState::Running { area },
                        TransitionCause::Resumed,
                        out,
                    );
                }
            }
        }
    }

    fn change_state(&mut self, to: MissionState, cause: TransitionCause, out: &mut Emitted) {
        let from: Option<MissionState> = self.state.replace(to.clone());
        out.mission
            .push(MissionEvent::StateChanged(MissionStateChanged {
                from,
                area: Some(to.area().clone()),
                to: Some(to),
                cause,
                elapsed: self.elapsed,
            }));
    }

    fn clear_progress(&mut self) {
        self.elapsed = MissionElapsed::ZERO;
        self.goal = None;
        self.previous_position = None;
        self.fresh_start = StartFrame::Continuing;
    }

    // ---- 準備と片付け（3.4） ----------------------------------------------------------------

    /// 片付け（外側から内側）。そのあと、任務に属する印の付いた実体が残っていれば消して SE-11 を記録する。
    fn teardown_world(&mut self, world: &mut World, parts: &mut dyn MissionParts) {
        self.situation.cleanup();
        for part in parts::CLEANUP_ORDER {
            parts.cleanup_part(world, part);
        }
        let leftovers: Vec<Entity> = world
            .iter_entities()
            .filter(|e| e.contains::<MissionOwned>())
            .map(|e| e.id())
            .collect();
        if !leftovers.is_empty() {
            for entity in leftovers {
                world.despawn(entity);
            }
            log_dev(world, DevLogCode::Se11);
        }
    }

    fn start(
        &mut self,
        world: &mut World,
        parts: &mut dyn MissionParts,
        definition: AreaDefinition,
        cause: TransitionCause,
        out: &mut Emitted,
    ) {
        let from: Option<MissionState> = self.state.take();
        self.teardown_world(world, parts);
        self.clear_progress();
        let area: AreaId = definition.id().clone();

        // 資源も実体として存在するので、印を付ける対象から外す。
        let existing: HashSet<Entity> = world
            .query_filtered::<Entity, Without<IsResource>>()
            .iter(world)
            .collect();
        for part in parts::PREPARE_ORDER {
            if parts.prepare_part(world, part, &area) == PrepareOutcome::Skipped {
                log_dev(world, DevLogCode::Se11);
            }
        }
        let created: Vec<Entity> = world
            .query_filtered::<Entity, (Without<MissionOwned>, Without<IsResource>)>()
            .iter(world)
            .filter(|entity| !existing.contains(entity))
            .collect();
        for entity in created {
            world.entity_mut(entity).insert(MissionOwned);
        }
        out.situation.extend(self.situation.prepare());

        let start: HorizontalPosition = definition.own_start().position();
        self.goal = Some(Goal::from_figure(definition.achievement_figure(), start));
        self.previous_position = Some(own_position(world).map_or(start, |p| p.horizontal()));
        self.fresh_start = StartFrame::Fresh;
        let to: MissionState = MissionState::Running { area: area.clone() };
        self.state = Some(to.clone());
        out.mission
            .push(MissionEvent::StateChanged(MissionStateChanged {
                from,
                to: Some(to),
                area: Some(area),
                cause,
                elapsed: MissionElapsed::ZERO,
            }));
    }

    // ---- F2: 任務の時計 ---------------------------------------------------------------------

    /// 進行中のときだけ「進む」にして、進んだ時間を所要時間に足す。出撃・再挑戦を受けたフレームは止める。
    pub fn decide_clock(&mut self, delta: FrameDeltaSeconds) -> MissionClock {
        let fresh: StartFrame = std::mem::replace(&mut self.fresh_start, StartFrame::Continuing);
        match self.state {
            Some(MissionState::Running { .. }) if fresh == StartFrame::Continuing => {
                self.elapsed = self
                    .elapsed
                    .advance(Seconds::saturating(Finite::or_zero(delta.get())));
                MissionClock::Running(delta)
            }
            _ => MissionClock::Stopped,
        }
    }

    // ---- F4・F5: 戦況の集計と達成・失敗の判定 -------------------------------------------------

    /// F3 のあとに呼ぶ。C-10 の集計（F4）を先に行い、喪失、達成の順に判定する（F5）。
    /// `ice` は C-03 の氷盤の下面の深度の照会。海洋環境が無いときは「なし」を渡し、浮上位置の判定を飛ばす。
    pub fn finish_frame(
        &mut self,
        world: &mut World,
        facts: &FrameFacts<'_>,
        ice: Option<&IceQuery<'_>>,
    ) -> Emitted {
        let mut out: Emitted = Emitted::default();
        let Some(MissionState::Running { area }) = self.state.clone() else {
            return out;
        };
        out.situation = self.situation.update(world, facts);

        let Some(position) = own_position(world) else {
            log_dev(world, DevLogCode::Se11);
            return out;
        };
        let outcome: Option<MissionOutcome> = match loss_cause(world, facts) {
            Some(cause) => Some(MissionOutcome::Failure { cause }),
            None => {
                let previous: HorizontalPosition = self
                    .previous_position
                    .unwrap_or_else(|| position.horizontal());
                let achieved: Achievement = self.goal.map_or(Achievement::NotYet, |goal| {
                    goal.achieved(previous, position, ice)
                });
                match achieved {
                    Achievement::Achieved => Some(MissionOutcome::Success),
                    Achievement::NotYet => None,
                }
            }
        };
        self.previous_position = Some(position.horizontal());
        if let Some(outcome) = outcome {
            self.fix(area, outcome, &mut out);
        }
        out
    }

    /// 結果の確定。所要時間を固定し、使った戦術を載せ、結果を先に、状態の変化を後に出す。
    fn fix(&mut self, area: AreaId, outcome: MissionOutcome, out: &mut Emitted) {
        let result: MissionResult = MissionResult {
            outcome,
            elapsed: self.elapsed,
            tactics: self.situation.tactics(),
        };
        out.mission.push(MissionEvent::ResultFixed(result));
        let cause: TransitionCause = match outcome {
            MissionOutcome::Success => TransitionCause::Achieved,
            MissionOutcome::Failure { .. } => TransitionCause::ShipLost,
        };
        self.change_state(MissionState::Ended { area, outcome }, cause, out);
    }
}
