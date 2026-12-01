//! C-11 任務。任務の状態と時計を持ち、達成条件と失敗条件を判定し、R2 の準備と片付けを順に呼ぶ。
//!
//! 出典: `docs/detailed-design/mission.md` 2.1、2.2、3.1、3.4〜3.8。
//! `MissionClock` を書くのは C-11 だけ（`Mission::decide_clock`）。1 フレームの順序（F1〜F7）は C-19 が組み立てる。
//! C-11 が受け持つのは F1（`apply_requests`）、F2（`decide_clock`）、F5（`finish_frame` の後半）。F4 は C-10 を呼ぶ。
//! 任務の状態の型は `phase` にある（CR-016）。

pub(crate) mod judge;
pub mod parts;
pub mod phase;
#[cfg(feature = "test-support")]
pub mod testing;

use std::collections::HashSet;
use std::fmt::Debug;

use bevy::ecs::resource::IsResource;
use bevy::log::warn;
use bevy::prelude::*;

use crate::scenario::{self, AreaDefinition};
use crate::situation::EnemyShip;
use crate::situation::{FrameFacts, Situation, SituationFact, TacticSet};
use crate::submarine::{ContactedOthers, OwnShip, OwnShipState};
use crate::terrain::Seabed;
use crate::units::{
    AreaId, Count, Finite, FrameDeltaSeconds, Gate, HorizontalPosition, MissionClock, Position,
    Seconds, StartFrame,
};
use crate::weapons::{
    DecoyDeployed, DecoyRefused, HitContact, HitDecoy, HitOwnShip, TargetDesignated,
    TargetDesignationRefused, TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit,
    TorpedoFired, TorpedoRefused, WeaponsFact, WeaponsReceiver,
};

pub use crate::units::MissionElapsed;
pub use judge::{Goal, IceQuery};
pub use parts::{CoreParts, MissionParts, PartKind, PrepareOutcome};
pub use phase::{Ended, MissionPhase, Paused, PhaseKind, Refusal, Running, Standby};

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

impl PauseTrigger {
    /// 一時停止の契機から、状態が変わった契機へ（宣言順 `Requested`・`TabHidden`）。
    fn cause(self) -> TransitionCause {
        [
            TransitionCause::PauseRequested,
            TransitionCause::PauseTabHidden,
        ][self as usize]
    }
}

/// 任務の結果。成功と、失敗の 3 原因（敵の魚雷・敵艦との衝突・海底との衝突）を値を持たずに並べる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionOutcome {
    Success,
    EnemyTorpedo,
    EnemyCollision,
    SeabedCollision,
}

impl MissionOutcome {
    /// 失敗（3 原因のどれか）のときだけ `Some`。
    pub fn failure(self) -> Option<()> {
        [None, Some(()), Some(()), Some(())][self as usize]
    }
}

/// 結果が確定したときに状態が変わった契機。結果の宣言順（成功・3 原因）に合わせる。
const CAUSE_BY_OUTCOME: [TransitionCause; 4] = [
    TransitionCause::Achieved,
    TransitionCause::ShipLost,
    TransitionCause::ShipLost,
    TransitionCause::ShipLost,
];

/// 状態が変わった契機。`Paused` の契機は 2 つの値に開いてある（宣言順は `StateTrigger` の並びと同じ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionCause {
    Sortie,
    Retry,
    PauseRequested,
    PauseTabHidden,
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

/// 要求の種類。拒否の出来事に載せる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Sortie,
    Retry,
    ReturnToSelection,
    Pause,
    Resume,
}

/// C-12 が送る要求（CMD-11〜CMD-15）。要求ごとに型を作り、任務の状態の型のメソッドを呼んで受け付けるかを決める（2.1）。
pub trait MissionRequest: Debug + Send + Sync {
    fn kind(&self) -> RequestKind;

    /// 要求を、いまの状態の型に渡して、受け付けたときだけ状態を変える。
    fn apply(
        &self,
        mission: &mut Mission,
        world: &mut World,
        parts: &mut dyn MissionParts,
        out: &mut Emitted,
    );
}

/// 出撃（CMD-11）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortieRequest(pub AreaId);

impl MissionRequest for SortieRequest {
    fn kind(&self) -> RequestKind {
        RequestKind::Sortie
    }

    fn apply(
        &self,
        mission: &mut Mission,
        world: &mut World,
        parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let next: Result<Box<dyn MissionPhase>, Refusal> = mission.phase.sortie(self.0.clone());
        mission.start_with(
            self.kind(),
            next,
            TransitionCause::Sortie,
            world,
            parts,
            out,
        );
    }
}

/// 再挑戦（CMD-12）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryRequest;

impl MissionRequest for RetryRequest {
    fn kind(&self) -> RequestKind {
        RequestKind::Retry
    }

    fn apply(
        &self,
        mission: &mut Mission,
        world: &mut World,
        parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let next: Result<Box<dyn MissionPhase>, Refusal> = mission.phase.retry();
        mission.start_with(self.kind(), next, TransitionCause::Retry, world, parts, out);
    }
}

/// 海域の選択へ戻る（CMD-13）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReturnToSelectionRequest;

impl MissionRequest for ReturnToSelectionRequest {
    fn kind(&self) -> RequestKind {
        RequestKind::ReturnToSelection
    }

    fn apply(
        &self,
        mission: &mut Mission,
        world: &mut World,
        parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let next: Result<Box<dyn MissionPhase>, Refusal> = mission.phase.return_to_selection();
        let accepted: Option<Box<dyn MissionPhase>> = Mission::accept(self.kind(), next, out);
        let () = accepted.map_or((), |next| mission.leave(next, world, parts, out));
    }
}

/// 一時停止（CMD-14）。契機は指示かタブが隠れたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseRequest(pub PauseTrigger);

impl MissionRequest for PauseRequest {
    fn kind(&self) -> RequestKind {
        RequestKind::Pause
    }

    fn apply(
        &self,
        mission: &mut Mission,
        _world: &mut World,
        _parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let next: Result<Box<dyn MissionPhase>, Refusal> = mission.phase.pause(self.0);
        let accepted: Option<Box<dyn MissionPhase>> = Mission::accept(self.kind(), next, out);
        let elapsed: MissionElapsed = mission.elapsed;
        let () = accepted.map_or((), |next| {
            mission.change_state(next, self.0.cause(), elapsed, out)
        });
    }
}

/// 再開（CMD-15）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumeRequest;

impl MissionRequest for ResumeRequest {
    fn kind(&self) -> RequestKind {
        RequestKind::Resume
    }

    fn apply(
        &self,
        mission: &mut Mission,
        _world: &mut World,
        _parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let next: Result<Box<dyn MissionPhase>, Refusal> = mission.phase.resume();
        let accepted: Option<Box<dyn MissionPhase>> = Mission::accept(self.kind(), next, out);
        let elapsed: MissionElapsed = mission.elapsed;
        let () = accepted.map_or((), |next| {
            mission.change_state(next, TransitionCause::Resumed, elapsed, out)
        });
    }
}

/// 「任務の状態が変わった」（NTF-07 の元）。
#[derive(Debug, Clone, PartialEq)]
pub struct MissionStateChanged {
    pub from: PhaseKind,
    pub to: PhaseKind,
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

/// C-11 が出す出来事を読む受け手（2.2）。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
pub trait MissionReceiver {
    fn mission_state_changed(&mut self, event: &MissionStateChanged);
    fn mission_result_fixed(&mut self, event: &MissionResult);
    fn mission_request_rejected(&mut self, event: &MissionRejected);
}

/// C-11 が出す出来事の共通の型。出した順に 1 つの `Vec<Box<dyn MissionFact>>` に溜める。
pub trait MissionFact: std::fmt::Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn MissionReceiver);
}

impl MissionFact for MissionStateChanged {
    fn deliver(&self, receiver: &mut dyn MissionReceiver) {
        receiver.mission_state_changed(self);
    }
}

impl MissionFact for MissionResult {
    fn deliver(&self, receiver: &mut dyn MissionReceiver) {
        receiver.mission_result_fixed(self);
    }
}

impl MissionFact for MissionRejected {
    fn deliver(&self, receiver: &mut dyn MissionReceiver) {
        receiver.mission_request_rejected(self);
    }
}

/// 1 回の呼び出しで出た出来事。C-10 の分と C-11 の分。
#[derive(Debug, Default)]
pub struct Emitted {
    pub mission: Vec<Box<dyn MissionFact>>,
    pub situation: Vec<Box<dyn SituationFact>>,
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
        f.write_str("SE-11")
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
    world
        .get_resource_or_insert_with(DevLog::default)
        .entries
        .push(code);
}

/// 自艦の位置。自艦の実体や状態が無いときは「なし」。
fn own_position(world: &World) -> Option<Position> {
    let entity = world
        .iter_entities()
        .find_map(|e| e.get::<OwnShip>().map(|_| e.id()))?;
    world
        .get::<OwnShipState>(entity)
        .map(OwnShipState::position)
}

/// C-08 の出来事に、自艦への命中があったかどうかを記録する受け手。
#[derive(Debug, Clone, Copy, Default)]
struct OwnShipHitSeen {
    seen: Option<()>,
}

impl WeaponsReceiver for OwnShipHitSeen {
    fn target_designated(&mut self, _event: &TargetDesignated) {}

    fn target_designation_refused(&mut self, _event: &TargetDesignationRefused) {}

    fn torpedo_fired(&mut self, _event: &TorpedoFired) {}

    fn torpedo_refused(&mut self, _event: &TorpedoRefused) {}

    fn hit_decoy(&mut self, _event: &HitDecoy) {}

    fn hit_contact(&mut self, _event: &HitContact) {}

    fn hit_own_ship(&mut self, _event: &HitOwnShip) {
        self.seen = Some(());
    }

    fn torpedo_ended_without_hit(&mut self, _event: &TorpedoEndedWithoutHit) {}

    fn target_lost_heading_to_last_position(&mut self, _event: &TargetLostHeadingToLastPosition) {}

    fn decoy_deployed(&mut self, _event: &DecoyDeployed) {}

    fn decoy_refused(&mut self, _event: &DecoyRefused) {}
}

impl OwnShipHitSeen {
    /// 出来事の並びに、自艦への命中（どちらの側の魚雷でも）が 1 件でもあるか。あれば `Some`。
    fn of(events: &[Box<dyn WeaponsFact>]) -> Option<()> {
        let mut seen: OwnShipHitSeen = OwnShipHitSeen::default();
        events.iter().for_each(|event| event.deliver(&mut seen));
        seen.seen
    }
}

/// 喪失の原因。表の上から（魚雷、海底、敵艦）の優先順位で選ぶ。
fn loss_cause(world: &World, facts: &FrameFacts<'_>) -> Option<MissionOutcome> {
    OwnShipHitSeen::of(facts.weapons)
        .map(|()| MissionOutcome::EnemyTorpedo)
        .or_else(|| {
            let contacts: Vec<Entity> = ContactedOthers::of(facts.own_ship);
            contacts
                .iter()
                .find_map(|other| world.get::<Seabed>(*other).map(|_| ()))
                .map(|()| MissionOutcome::SeabedCollision)
                .or_else(|| {
                    contacts
                        .iter()
                        .find_map(|other| world.get::<EnemyShip>(*other).map(|_| ()))
                        .map(|()| MissionOutcome::EnemyCollision)
                })
        })
}

/// 任務。状態、時計、判定の前提を持つ。
#[derive(Resource, Debug)]
pub struct Mission {
    phase: Box<dyn MissionPhase>,
    elapsed: MissionElapsed,
    situation: Situation,
    goal: Option<Box<dyn Goal>>,
    previous_position: Option<HorizontalPosition>,
    /// 出撃・再挑戦を受けたフレームの F2 は「止まっている」にする（3.5）。
    fresh_start: StartFrame,
}

impl Default for Mission {
    fn default() -> Mission {
        Mission::new()
    }
}

/// 出撃・再挑戦を受けた最初のフレームでないときだけ `Some`（`StartFrame` の宣言順の添字で引く）。
fn continuing(fresh: StartFrame) -> Option<()> {
    fresh.gate()
}

impl Mission {
    pub fn new() -> Mission {
        Mission {
            phase: Box::new(Standby),
            elapsed: MissionElapsed::ZERO,
            situation: Situation::new(),
            goal: None,
            previous_position: None,
            fresh_start: StartFrame::Continuing,
        }
    }

    /// いまの状態の型。
    pub fn phase(&self) -> &dyn MissionPhase {
        self.phase.as_ref()
    }

    /// いまの状態の種類。
    pub fn kind(&self) -> PhaseKind {
        self.phase.kind()
    }

    /// いまの海域。待機のときは「なし」。
    pub fn area(&self) -> Option<&AreaId> {
        self.phase.area()
    }

    /// 終了のときの結果。それ以外は「なし」。
    pub fn outcome(&self) -> Option<MissionOutcome> {
        self.phase.outcome()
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

    /// 進行中のときだけ、その海域を返す。
    fn running_area(&self) -> Option<AreaId> {
        self.phase
            .kind()
            .is_in_progress()
            .and_then(|()| self.phase.area().cloned())
    }

    // ---- F1: 要求の適用 ---------------------------------------------------------------------

    /// 任務の進行に関する要求を、次の下令を見る前に適用する（一時停止を含む）。
    pub fn apply_requests(
        &mut self,
        world: &mut World,
        parts: &mut dyn MissionParts,
        requests: Vec<Box<dyn MissionRequest>>,
    ) -> Emitted {
        let mut out: Emitted = Emitted::default();
        for request in requests {
            request.apply(self, world, parts, &mut out);
        }
        out
    }

    fn reject(request: RequestKind, reason: MissionRejectReason, out: &mut Emitted) {
        out.mission
            .push(Box::new(MissionRejected { request, reason }));
    }

    /// 受け付けられない要求は拒否の出来事にして止める。受け付けるときだけ次の状態を返す。
    fn accept(
        kind: RequestKind,
        next: Result<Box<dyn MissionPhase>, Refusal>,
        out: &mut Emitted,
    ) -> Option<Box<dyn MissionPhase>> {
        next.ok().or_else(|| {
            Mission::reject(kind, MissionRejectReason::InvalidState, out);
            None
        })
    }

    /// 出撃・再挑戦。受け付けた次の状態の海域を C-02 で引き、引けたときだけ準備して始める。
    fn start_with(
        &mut self,
        kind: RequestKind,
        next: Result<Box<dyn MissionPhase>, Refusal>,
        cause: TransitionCause,
        world: &mut World,
        parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let accepted: Option<Box<dyn MissionPhase>> = Mission::accept(kind, next, out);
        let () = accepted.map_or((), |next| {
            let definition: Option<AreaDefinition> = next.area().and_then(scenario::lookup);
            definition
                .map(|definition| self.start(world, parts, definition, next, cause, out))
                .unwrap_or_else(|| Mission::reject(kind, MissionRejectReason::UnknownArea, out))
        });
    }

    /// 任務を終えて海域の選択へ戻る。片付けをしてから、待機の状態に変える。
    fn leave(
        &mut self,
        next: Box<dyn MissionPhase>,
        world: &mut World,
        parts: &mut dyn MissionParts,
        out: &mut Emitted,
    ) {
        let elapsed: MissionElapsed = self.elapsed;
        self.teardown_world(world, parts);
        self.clear_progress();
        self.change_state(next, TransitionCause::ReturnToSelect, elapsed, out);
    }

    /// 状態を変えて、出来事「任務の状態が変わった」を出す。変える前の種類を `from` に載せる。
    fn change_state(
        &mut self,
        to: Box<dyn MissionPhase>,
        cause: TransitionCause,
        elapsed: MissionElapsed,
        out: &mut Emitted,
    ) {
        let from: PhaseKind = self.phase.kind();
        let event: MissionStateChanged = MissionStateChanged {
            from,
            to: to.kind(),
            area: to.area().cloned(),
            cause,
            elapsed,
        };
        self.phase = to;
        out.mission.push(Box::new(event));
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
            .filter_map(|e| e.get::<MissionOwned>().map(|_| e.id()))
            .collect();
        let leftover_count: Count = Count::of_len(leftovers.len());
        leftovers.iter().for_each(|entity| {
            world.despawn(*entity);
        });
        leftover_count
            .occupancy()
            .into_present()
            .into_iter()
            .for_each(|()| log_dev(world, DevLogCode::Se11));
    }

    fn start(
        &mut self,
        world: &mut World,
        parts: &mut dyn MissionParts,
        definition: AreaDefinition,
        to: Box<dyn MissionPhase>,
        cause: TransitionCause,
        out: &mut Emitted,
    ) {
        self.teardown_world(world, parts);
        self.clear_progress();
        let area: AreaId = definition.id().clone();

        // 資源も実体として存在するので、印を付ける対象から外す。
        let existing: HashSet<Entity> = world
            .query_filtered::<Entity, Without<IsResource>>()
            .iter(world)
            .collect();
        for part in parts::PREPARE_ORDER {
            parts
                .prepare_part(world, part, &area)
                .skipped()
                .into_iter()
                .for_each(|()| log_dev(world, DevLogCode::Se11));
        }
        let created: Vec<Entity> = world
            .query_filtered::<Entity, (Without<MissionOwned>, Without<IsResource>)>()
            .iter(world)
            .filter_map(|entity| existing.get(&entity).map_or(Some(entity), |_| None))
            .collect();
        for entity in created {
            world.entity_mut(entity).insert(MissionOwned);
        }
        out.situation.extend(self.situation.prepare());

        let start: HorizontalPosition = definition.own_start().position();
        self.goal = Some(judge::goal_from_figure(
            &*definition.achievement_figure(),
            start,
        ));
        self.previous_position = Some(own_position(world).map_or(start, |p| p.horizontal()));
        self.fresh_start = StartFrame::Fresh;
        self.change_state(to, cause, MissionElapsed::ZERO, out);
    }

    // ---- F2: 任務の時計 ---------------------------------------------------------------------

    /// 進行中のときだけ「進む」にして、進んだ時間を所要時間に足す。出撃・再挑戦を受けたフレームは止める。
    pub fn decide_clock(&mut self, delta: FrameDeltaSeconds) -> MissionClock {
        let fresh: StartFrame = std::mem::replace(&mut self.fresh_start, StartFrame::Continuing);
        self.phase
            .kind()
            .is_in_progress()
            .and_then(|()| continuing(fresh))
            .map_or_else(MissionClock::stopped, |()| {
                self.elapsed = self
                    .elapsed
                    .advance(Seconds::saturating(Finite::or_zero(delta.get())));
                MissionClock::with_delta(delta)
            })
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
        self.running_area().map_or_else(Emitted::default, |area| {
            self.finish_running(world, facts, ice, area)
        })
    }

    /// 進行中の任務の F4・F5。
    fn finish_running(
        &mut self,
        world: &mut World,
        facts: &FrameFacts<'_>,
        ice: Option<&IceQuery<'_>>,
        area: AreaId,
    ) -> Emitted {
        let mut out: Emitted = Emitted {
            mission: Vec::new(),
            situation: self.situation.update(world, facts),
        };

        // 自艦の位置が引けないときは SE-11 を記録して、判定を飛ばす。
        let () = own_position(world)
            .map(|position| self.judge(world, facts, ice, position))
            .unwrap_or_else(|| {
                log_dev(world, DevLogCode::Se11);
                None
            })
            .map_or((), |outcome| self.fix(area, outcome, &mut out));
        out
    }

    /// 喪失と達成を判定し、前のフレームの位置を今の位置にする。結果が出たときだけ `Some`。
    fn judge(
        &mut self,
        world: &World,
        facts: &FrameFacts<'_>,
        ice: Option<&IceQuery<'_>>,
        position: Position,
    ) -> Option<MissionOutcome> {
        let previous: HorizontalPosition = self
            .previous_position
            .unwrap_or_else(|| position.horizontal());
        let outcome: Option<MissionOutcome> = loss_cause(world, facts).or_else(|| {
            self.goal.as_deref().and_then(|goal| {
                [Some(MissionOutcome::Success), None]
                    [goal.achieved(previous, position, ice) as usize]
            })
        });
        self.previous_position = Some(position.horizontal());
        outcome
    }

    /// 結果の確定。所要時間を固定し、使った戦術を載せ、結果を先に、状態の変化を後に出す。
    fn fix(&mut self, area: AreaId, outcome: MissionOutcome, out: &mut Emitted) {
        let result: MissionResult = MissionResult {
            outcome,
            elapsed: self.elapsed,
            tactics: self.situation.tactics(),
        };
        out.mission.push(Box::new(result));
        let cause: TransitionCause = CAUSE_BY_OUTCOME[outcome as usize];
        let elapsed: MissionElapsed = self.elapsed;
        self.change_state(Box::new(Ended::new(area, outcome)), cause, elapsed, out);
    }
}
