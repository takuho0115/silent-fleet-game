//! C-10・C-11 の試験用ハーネス（feature `test-support`）。`tests/mission.rs` が要求する名前。
//! Bevy の World に任務を置き、1 フレームを F1〜F5 の順で進める。F3（シミュレーション）は呼ばず、
//! 試験が出来事を直接差し込む。値は試験が型で渡す（海域の ID・時間・位置・深度など）。

use bevy::prelude::*;

use super::judge::{Goal, LeaveCircle, SURFACING_DEPTH_LIMIT, Surface};
use super::parts::{CoreParts, MissionParts, PartKind, PrepareOutcome};
use super::{
    DevLog, DevLogCode, Emitted, Mission, MissionElapsed, MissionOutcome, MissionReceiver,
    MissionRejectReason, MissionRejected, MissionRequest, MissionResult, MissionStateChanged,
    PauseRequest, PauseTrigger, PhaseKind, ResumeRequest, RetryRequest, ReturnToSelectionRequest,
    SortieRequest,
};
use crate::acoustics::{
    DetectionFact, SourceDetected, SourceEnteredBaffle, SourceLost, SourceMasked,
};
use crate::bridge::{CrewReport, Notification};
use crate::scenario::{self, Circle};
use crate::situation::{
    EnemyShip, FrameFacts, LevelChanged, SituationFact, SituationLevel, SituationReceiver,
    TacticFirstUsed, TacticKind, TacticSet,
};
use crate::sonar::{PingEmitted, RearIlluminationJudged, SonarFact};
use crate::submarine::control::{ContactSpeed, CrossingDirection, NavigationMode};
use crate::submarine::{
    Contacted, ContactedOthers, ModeChanged, OwnShip, OwnShipFact, OwnShipState, ThermoclineCrossed,
};
use crate::terrain::Seabed;
use crate::units::{
    AreaId, Bearing, ContactPartner, Count, DecoyStock, Depth, Distance, FrameDeltaSeconds,
    HorizontalPosition, IceCover, LOADOUT, Party, Seconds, ShipLoss, TargetId, TorpedoId, VesselId,
    WireName,
};
use crate::uqc::{MusicAvailability, ReachedEnemy, UqcFact};
use crate::weapons::{DecoyDeployed, HitOwnShip, LaunchPose, TorpedoSide, WeaponsFact};

/// 「area!("tokyo-sagami")」の形で、試験の海域の ID を作る（形式が正しいものだけを書く）。
macro_rules! area {
    ($name:literal) => {
        AreaId::parse($name).unwrap_or_else(|_| unreachable!("試験の海域の ID は形式が正しい"))
    };
}

const ICE_UNDERSIDE: Depth = Depth::from_const(20.0);

/// 状態が変わった契機のうち、結果の記録と戦況の記録を空にする契機（宣言順の添字）。
const CLEARS_BY_CAUSE: [Option<()>; 8] =
    [Some(()), Some(()), None, None, None, None, None, Some(())];

/// 結果の種類ごとの、フレームに失いがあったかどうか（宣言順: 成功・3 原因）。
const LOSS_BY_OUTCOME: [ShipLoss; 4] = [
    ShipLoss::Intact,
    ShipLoss::Lost,
    ShipLoss::Lost,
    ShipLoss::Lost,
];

/// 失いの種類ごとの印（宣言順: `Lost`、`Intact`）。`Lost` のときだけ `Some`。
const LOST_MARK: [Option<()>; 2] = [Some(()), None];

impl ShipLoss {
    /// 失いがあるときだけ `Some` を返す。
    fn lost_mark(self) -> Option<()> {
        LOST_MARK[self as usize]
    }
}

/// 試験の戦術の名前ごとの、その戦術の出来事を出す操作。名前に無いものは何もしない。
type TacticEffect = (WireName, fn(&mut Harness));

const TACTIC_EFFECTS: [TacticEffect; 7] = [
    (WireName::new_static("QuietRunning"), |h| {
        h.emit_quiet_running_switch(NavigationMode::Silent)
    }),
    (WireName::new_static("Thermocline"), |h| {
        h.emit_thermocline_crossed(CrossingDirection::UpToDown)
    }),
    (WireName::new_static("Baffle"), |h| {
        h.emit_behind_blind_spot(Party::OwnShip, Party::Enemy)
    }),
    (WireName::new_static("AcousticCamouflage"), |h| {
        h.emit_noise_shadow(Party::OwnShip, Party::Enemy)
    }),
    (WireName::new_static("Decoy"), |h| h.request_decoy()),
    (WireName::new_static("BackAspectPing"), |h| {
        h.emit_backside_illumination()
    }),
    (WireName::new_static("UqcBroadcast"), |h| {
        h.emit_broadcast_received_by_enemy()
    }),
];

/// 聞き手の実体（宣言順 `OwnShip`、`Enemy` の添字で引く）。敵の側だけ敵艦の実体を作る。
const LISTENER_OF: [fn(&mut Harness, Entity) -> Entity; 2] =
    [|_, own| own, |harness, _| harness.enemy()];

/// 音源の実体（宣言順 `OwnShip`、`Enemy` の添字で引く）。敵の側だけ 2 隻目の敵艦の実体を作る。
const SOURCE_OF: [fn(&mut Harness, Entity) -> Entity; 2] =
    [|_, own| own, |harness, _| harness.enemy2()];

/// 接触の相手の実体（宣言順 `Seabed`、`Enemy`、`Other` の添字で引く）。
const SPAWN_CONTACT: [fn(&mut World) -> Entity; 3] = [
    |world| world.spawn(Seabed).id(),
    |world| world.spawn(EnemyShip).id(),
    |world| world.spawn_empty().id(),
];

/// 氷の被覆ごとの氷の下面（宣言順 `Polynya`、`UnderIce` の添字で引く）。
const ICE_BY_COVER: [Option<Depth>; 2] = [None, Some(ICE_UNDERSIDE)];

/// 準備と片付けの呼び出しを数え、指定した部品の海域定義を引けない状況を作る。
struct CountingParts {
    inner: CoreParts,
    prepare_calls: Count,
    cleanup_calls: Count,
    missing: Option<PartKind>,
}

impl MissionParts for CountingParts {
    fn cleanup_part(&mut self, world: &mut World, part: PartKind) {
        self.cleanup_calls = self.cleanup_calls.increment();
        self.inner.cleanup_part(world, part);
    }

    fn prepare_part(&mut self, world: &mut World, part: PartKind, area: &AreaId) -> PrepareOutcome {
        self.prepare_calls = self.prepare_calls.increment();
        self.missing.filter(|missing| *missing == part).map_or_else(
            || self.inner.prepare_part(world, part, area),
            |_| PrepareOutcome::Skipped,
        )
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

    fn has_loss(&self, world: &World) -> ShipLoss {
        let contact_lost: Option<()> =
            ContactedOthers::of(&self.own_ship)
                .iter()
                .find_map(|other| {
                    world
                        .get::<Seabed>(*other)
                        .map(|_| ())
                        .or_else(|| world.get::<EnemyShip>(*other).map(|_| ()))
                });
        let lost: Option<()> = super::OwnShipHitSeen::of(&self.weapons).or(contact_lost);
        lost.map_or(ShipLoss::Intact, |()| ShipLoss::Lost)
    }
}

/// 任務の出来事を試験の記録に写す受け手。出した順に、種類の名前と状態・結果・拒否を溜める。
struct MissionIngest<'a> {
    state_events: &'a mut Vec<MissionStateChanged>,
    results: &'a mut Vec<MissionResult>,
    lost_results: &'a mut Vec<MissionResult>,
    rejections: &'a mut Vec<MissionRejectReason>,
    facts: &'a mut PendingFacts,
    kinds: &'a mut Vec<WireName>,
    frame_had_loss: ShipLoss,
}

impl MissionReceiver for MissionIngest<'_> {
    fn mission_state_changed(&mut self, change: &MissionStateChanged) {
        self.kinds
            .push(WireName::new_static("mission_state_changed"));
        let () = CLEARS_BY_CAUSE[change.cause as usize].map_or((), |()| {
            self.results.clear();
            self.lost_results.clear();
            *self.facts = PendingFacts::default();
        });
        self.state_events.push(change.clone());
    }

    fn mission_result_fixed(&mut self, result: &MissionResult) {
        self.kinds
            .push(WireName::new_static("mission_result_fixed"));
        self.frame_had_loss
            .lost_mark()
            .into_iter()
            .for_each(|()| self.lost_results.push(result.clone()));
        self.results.push(result.clone());
    }

    fn mission_request_rejected(&mut self, rejected: &MissionRejected) {
        self.kinds.push(WireName::new_static("request_rejected"));
        self.rejections.push(rejected.reason);
    }
}

/// 戦況の出来事を試験の記録に写す受け手。区分の変化と、初めて使った戦術を溜める。
struct SituationIngest<'a> {
    level_changes: &'a mut Vec<LevelChanged>,
    first_uses: &'a mut Vec<TacticKind>,
}

impl SituationReceiver for SituationIngest<'_> {
    fn level_changed(&mut self, change: &LevelChanged) {
        self.level_changes.push(*change);
    }

    fn tactic_first_used(&mut self, used: &TacticFirstUsed) {
        self.first_uses.push(used.kind);
    }
}

/// 戦意喪失の試験用の印。区分には影響しない。
#[derive(Component)]
struct MoraleCollapsed;

pub struct Harness {
    world: World,
    mission: Mission,
    parts: CountingParts,
    queued: Vec<Box<dyn MissionRequest>>,
    facts: PendingFacts,
    state_events: Vec<MissionStateChanged>,
    results: Vec<MissionResult>,
    lost_results: Vec<MissionResult>,
    rejections: Vec<MissionRejectReason>,
    level_changes: Vec<LevelChanged>,
    first_uses: Vec<TacticKind>,
    last_frame_kinds: Vec<WireName>,
    frame_had_loss: ShipLoss,
    ice_cover: IceCover,
    enemy: Option<Entity>,
    enemy2: Option<Entity>,
}

impl Default for Harness {
    fn default() -> Harness {
        Harness::new()
    }
}

impl Mission {
    fn set_goal_for_test(&mut self, goal: Box<dyn Goal>) {
        self.goal = Some(goal);
    }

    fn force_end_for_test(&mut self, outcome: MissionOutcome) -> Emitted {
        let mut out: Emitted = Emitted::default();
        let () = self
            .running_area()
            .map_or((), |area| self.fix(area, outcome, &mut out));
        out
    }

    fn count_tactics_for_test(
        &mut self,
        world: &World,
        facts: &FrameFacts<'_>,
    ) -> Vec<Box<dyn SituationFact>> {
        self.situation.count_tactics(world, facts)
    }
}

impl Harness {
    pub fn new() -> Harness {
        let mut parts: CountingParts = CountingParts {
            inner: CoreParts::default(),
            prepare_calls: Count::from_const(0),
            cleanup_calls: Count::from_const(0),
            missing: None,
        };
        let _ = parts
            .inner
            .uqc
            .set_music_availability(MusicAvailability::Available);
        Harness {
            world: World::new(),
            mission: Mission::new(),
            parts,
            queued: Vec::new(),
            facts: PendingFacts::default(),
            state_events: Vec::new(),
            results: Vec::new(),
            lost_results: Vec::new(),
            rejections: Vec::new(),
            level_changes: Vec::new(),
            first_uses: Vec::new(),
            last_frame_kinds: Vec::new(),
            frame_had_loss: ShipLoss::Intact,
            ice_cover: IceCover::UnderIce,
            enemy: None,
            enemy2: None,
        }
    }

    // ---- 準備 ----------------------------------------------------------------------------

    fn clear_logs(&mut self) {
        self.state_events.clear();
        self.rejections.clear();
        self.level_changes.clear();
        self.first_uses.clear();
        self.last_frame_kinds.clear();
        self.world.insert_resource(DevLog::default());
    }

    fn start_running(&mut self, area: AreaId) {
        self.sortie(area);
        self.frame_with_delta_secs(Seconds::from_const(0.0));
    }

    /// 任務を置かない（待機）。出来事の記録は空にして返す。
    pub fn with_standby() -> Harness {
        let mut h: Harness = Harness::new();
        h.clear_logs();
        h
    }

    /// 進行中の任務を置く。出来事の記録は空にして返す。
    pub fn with_running(area: AreaId) -> Harness {
        let mut h: Harness = Harness::new();
        h.start_running(area);
        h.clear_logs();
        h
    }

    /// 一時停止の任務を置く。出来事の記録は空にして返す。
    pub fn with_paused(area: AreaId, trigger: PauseTrigger) -> Harness {
        let mut h: Harness = Harness::with_running(area);
        h.pause(trigger);
        h.clear_logs();
        h
    }

    /// 終了の任務を置く（結果を直接確定させる）。出来事の記録は空にして返す。
    pub fn with_ended(area: AreaId, outcome: MissionOutcome) -> Harness {
        let mut h: Harness = Harness::with_running(area);
        let out: Emitted = h.mission.force_end_for_test(outcome);
        h.frame_had_loss = LOSS_BY_OUTCOME[outcome as usize];
        h.ingest(out);
        h.clear_logs();
        h
    }

    fn running_at(area: AreaId) -> Harness {
        Harness::with_running(area)
    }

    pub fn running_at_tokyo() -> Harness {
        Harness::running_at(area!("tokyo-sagami"))
    }

    /// 突破線は y = 1800、x は −2000〜2000（東京湾・相模トラフの定義と同じ）。
    pub fn running_at_tokyo_with_crossing_line() -> Harness {
        Harness::running_at(area!("tokyo-sagami"))
    }

    pub fn running_at_tokyo_with_decoy_stock(stock: DecoyStock) -> Harness {
        let mut h: Harness = Harness::running_at_tokyo();
        for _ in 0..(LOADOUT - stock.get()) {
            let _ = h.parts.inner.weapons.deploy_decoy();
        }
        h
    }

    pub fn running_at_okinawa_with_encirclement(radius: Distance) -> Harness {
        let mut h: Harness = Harness::running_at(area!("okinawa"));
        h.mission
            .set_goal_for_test(Box::new(LeaveCircle::new(Circle::new(
                HorizontalPosition::from_const(0.0, 0.0),
                radius,
            ))));
        h
    }

    pub fn running_at_okinawa_with_encirclement_default() -> Harness {
        Harness::running_at(area!("okinawa"))
    }

    /// 浮上位置の半径 500 m、深度の上限 30 m。
    pub fn running_at_arctic_with_surfacing_point() -> Harness {
        let mut h: Harness = Harness::running_at(area!("arctic-bering"));
        h.mission.set_goal_for_test(Box::new(Surface::new(
            Circle::new(
                HorizontalPosition::from_const(0.0, 0.0),
                Distance::from_const(500.0),
            ),
            SURFACING_DEPTH_LIMIT,
        )));
        h
    }

    pub fn make_area_definition_missing_for(&mut self, part: PartKind) {
        self.parts.missing = Some(part);
    }

    // ---- 要求（その場で適用する。出撃・再挑戦のフレームの時計は次の frame で止まる） ---------

    fn request_now(&mut self, request: Box<dyn MissionRequest>) {
        let out: Emitted =
            self.mission
                .apply_requests(&mut self.world, &mut self.parts, vec![request]);
        self.ingest(out);
    }

    pub fn sortie(&mut self, area: AreaId) {
        self.request_now(Box::new(SortieRequest(area)));
    }

    pub fn sortie_raw(&mut self, area: AreaId) {
        self.sortie(area);
    }

    pub fn retry(&mut self) {
        self.request_now(Box::new(RetryRequest));
    }

    pub fn return_to_selection(&mut self) {
        self.request_now(Box::new(ReturnToSelectionRequest));
    }

    pub fn pause(&mut self, trigger: PauseTrigger) {
        self.request_now(Box::new(PauseRequest(trigger)));
    }

    pub fn resume(&mut self) {
        self.request_now(Box::new(ResumeRequest));
    }

    /// 次のフレームの F1 で適用する。
    pub fn queue_pause(&mut self, trigger: PauseTrigger) {
        self.queued.push(Box::new(PauseRequest(trigger)));
    }

    fn ingest(&mut self, emitted: Emitted) {
        let mut missions: MissionIngest<'_> = MissionIngest {
            state_events: &mut self.state_events,
            results: &mut self.results,
            lost_results: &mut self.lost_results,
            rejections: &mut self.rejections,
            facts: &mut self.facts,
            kinds: &mut self.last_frame_kinds,
            frame_had_loss: self.frame_had_loss,
        };
        emitted
            .mission
            .iter()
            .for_each(|event| event.deliver(&mut missions));
        let mut situations: SituationIngest<'_> = SituationIngest {
            level_changes: &mut self.level_changes,
            first_uses: &mut self.first_uses,
        };
        emitted
            .situation
            .iter()
            .for_each(|event| event.deliver(&mut situations));
    }

    // ---- 1 フレーム（F1〜F5） --------------------------------------------------------------

    pub fn frame_with_delta_secs(&mut self, secs: Seconds) {
        self.last_frame_kinds.clear();
        let queued: Vec<Box<dyn MissionRequest>> = std::mem::take(&mut self.queued);
        let out: Emitted = self
            .mission
            .apply_requests(&mut self.world, &mut self.parts, queued);
        self.ingest(out);

        let _clock = self.mission.decide_clock(FrameDeltaSeconds::capped(secs));

        let facts: PendingFacts = std::mem::take(&mut self.facts);
        self.frame_had_loss = facts.has_loss(&self.world);
        let torpedoes: Count = Count::of_len(self.parts.inner.weapons.flying_torpedoes().len());
        let ice = self.ice_query();
        let out: Emitted =
            self.mission
                .finish_frame(&mut self.world, &facts.view(torpedoes), Some(&ice));
        self.ingest(out);
    }

    fn ice_query(&self) -> impl Fn(HorizontalPosition) -> Option<Depth> + use<> {
        let ice_cover: IceCover = self.ice_cover;
        move |_| ICE_BY_COVER[ice_cover as usize]
    }

    /// 達成の条件を成り立たせてフレームを進める（進行中のときだけ）。
    pub fn force_achieve_for_test(&mut self) {
        let radius: Distance = Distance::from_const(1.0);
        let far: HorizontalPosition = HorizontalPosition::from_const(100_000.0, 100_000.0);
        let () = self.mission.kind().is_in_progress().map_or((), |()| {
            self.mission
                .set_goal_for_test(Box::new(LeaveCircle::new(Circle::new(far, radius))));
            self.frame_with_delta_secs(Seconds::from_const(0.0));
        });
    }

    // ---- 自艦の位置 ------------------------------------------------------------------------

    fn own_entity(&mut self) -> Entity {
        self.world
            .query_filtered::<Entity, With<OwnShip>>()
            .iter(&self.world)
            .next()
            .unwrap_or(Entity::PLACEHOLDER)
    }

    pub fn place_own_ship_at(&mut self, position: HorizontalPosition) {
        self.ice_cover = IceCover::UnderIce;
        let own: Entity = self.own_entity();
        self.world
            .get_mut::<OwnShipState>(own)
            .into_iter()
            .for_each(|mut state| state.position = position);
    }

    pub fn place_own_ship_in_polynya(&mut self, position: HorizontalPosition, depth: Depth) {
        self.place_own_ship_at(position);
        self.set_own_depth(depth);
        self.ice_cover = IceCover::Polynya;
    }

    pub fn place_own_ship_under_ice(&mut self, position: HorizontalPosition, depth: Depth) {
        self.place_own_ship_at(position);
        self.set_own_depth(depth);
        self.ice_cover = IceCover::UnderIce;
    }

    fn set_own_depth(&mut self, depth: Depth) {
        let own: Entity = self.own_entity();
        self.world
            .get_mut::<OwnShipState>(own)
            .into_iter()
            .for_each(|mut state| state.depth = depth);
    }

    pub fn remove_own_ship_for_test(&mut self) {
        let own: Entity = self.own_entity();
        self.world
            .get_entity(own)
            .map(|_| own)
            .ok()
            .into_iter()
            .for_each(|entity| {
                self.world.despawn(entity);
            });
    }

    pub fn start_position(&self) -> Option<HorizontalPosition> {
        let area: &AreaId = self.mission.area()?;
        scenario::lookup(area).map(|definition| definition.own_start().position())
    }

    pub fn previous_position_for_judgement(&self) -> Option<HorizontalPosition> {
        self.mission.previous_position()
    }

    // ---- 出来事の差し込み ------------------------------------------------------------------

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

    fn enemy2(&mut self) -> Entity {
        let alive: Option<Entity> = self
            .enemy2
            .and_then(|e| self.world.get_entity(e).map(|_| e).ok());
        alive.unwrap_or_else(|| {
            let entity: Entity = self.world.spawn(EnemyShip).id();
            self.enemy2 = Some(entity);
            entity
        })
    }

    /// 聞き手と音源の実体を、側（自艦か敵か）から選ぶ。敵の側は敵艦の実体になる。
    fn pair(&mut self, listener: Party, source: Party) -> (Entity, Entity) {
        let own: Entity = self.own_entity();
        let listener_entity: Entity = LISTENER_OF[listener as usize](self, own);
        let source_entity: Entity = SOURCE_OF[source as usize](self, own);
        (listener_entity, source_entity)
    }

    /// 待機のときは数えない（任務が無い）。
    fn count_now(&mut self) {
        let () = self.mission.kind().has_mission().map_or((), |()| {
            let torpedoes: Count = Count::of_len(self.parts.inner.weapons.flying_torpedoes().len());
            let events: Vec<Box<dyn SituationFact>> = self
                .mission
                .count_tactics_for_test(&self.world, &self.facts.view(torpedoes));
            self.ingest(Emitted {
                mission: Vec::new(),
                situation: events,
            });
        });
    }

    fn zero_bearing() -> Bearing {
        Bearing::from_const(0.0)
    }

    /// 聞き手と音源の側を指定して、探知の出来事を 1 つ差し込む。
    pub fn emit_detection(&mut self, listener: Party, source: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts.detections.push(Box::new(SourceDetected {
            listener,
            source,
            bearing: Harness::zero_bearing(),
        }));
    }

    pub fn emit_detection_and_return_enemy(&mut self, listener: Party, source: Party) -> Entity {
        self.emit_detection(listener, source);
        self.enemy()
    }

    pub fn emit_detection_lost(&mut self, listener: Party, source: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts
            .detections
            .push(Box::new(SourceLost { listener, source }));
    }

    /// 音源の側と聞き手の側を指定する。
    pub fn emit_behind_blind_spot(&mut self, source: Party, listener: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts
            .detections
            .push(Box::new(SourceEnteredBaffle { listener, source }));
        self.count_now();
    }

    /// 音源の側と聞き手の側を指定する。
    pub fn emit_noise_shadow(&mut self, source: Party, listener: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts
            .detections
            .push(Box::new(SourceMasked { listener, source }));
        self.count_now();
    }

    pub fn emit_quiet_running_switch(&mut self, mode: NavigationMode) {
        self.facts.own_ship.push(Box::new(ModeChanged { mode }));
        self.count_now();
    }

    pub fn emit_thermocline_crossed(&mut self, direction: CrossingDirection) {
        self.facts
            .own_ship
            .push(Box::new(ThermoclineCrossed { direction }));
        self.count_now();
    }

    pub fn emit_ping_without_backside(&mut self) {
        self.facts.sonar.push(Box::new(PingEmitted));
        self.count_now();
    }

    pub fn emit_backside_illumination(&mut self) {
        TargetId::new(1).into_iter().for_each(|target| {
            self.facts
                .sonar
                .push(Box::new(RearIlluminationJudged { target }));
        });
        self.count_now();
    }

    pub fn request_decoy(&mut self) {
        let events: Vec<Box<dyn WeaponsFact>> = self.parts.inner.weapons.deploy_decoy();
        self.facts.weapons.extend(events);
        self.count_now();
    }

    pub fn start_broadcast(&mut self) {
        let events: Vec<Box<dyn UqcFact>> = self.parts.inner.uqc.start_broadcast(&[]);
        self.facts.uqc.extend(events);
        self.count_now();
    }

    pub fn emit_broadcast_received_by_enemy(&mut self) {
        VesselId::new(1).into_iter().for_each(|target| {
            self.facts.uqc.push(Box::new(ReachedEnemy { target }));
        });
        self.count_now();
    }

    pub fn emit_torpedo_hit_on_own_ship(&mut self) {
        TorpedoId::new(1).into_iter().for_each(|torpedo| {
            self.facts.weapons.push(Box::new(HitOwnShip {
                side: TorpedoSide::Enemy,
                torpedo,
            }));
        });
    }

    /// 相手の種類と、相手に当たったときの速さ。
    pub fn emit_contact_with(&mut self, partner: ContactPartner, speed: ContactSpeed) {
        let other: Entity = SPAWN_CONTACT[partner as usize](&mut self.world);
        self.facts
            .own_ship
            .push(Box::new(Contacted { other, speed }));
    }

    /// 達成の瞬間（同じフレーム）にデコイを放出したことにする。次の frame で F4 が数える。
    pub fn queue_decoy_deploy_and_cross_goal_in_same_frame(&mut self) {
        self.facts.weapons.push(Box::new(DecoyDeployed));
        self.place_own_ship_at(HorizontalPosition::from_const(0.0, 1810.0));
    }

    pub fn apply_tactic_event<E: std::fmt::Debug>(&mut self, event: &E) {
        let effect: Option<fn(&mut Harness)> = WireName::parse(&format!("{event:?}"))
            .ok()
            .and_then(|label| {
                TACTIC_EFFECTS
                    .iter()
                    .find(|entry| entry.0 == label)
                    .map(|entry| entry.1)
            });
        effect.into_iter().for_each(|run| run(self));
    }

    pub fn add_torpedo_in_flight(&mut self) {
        let _ = self
            .parts
            .inner
            .weapons
            .fire_enemy_torpedo(LaunchPose::default());
    }

    /// 航走中の魚雷を全部消す。
    pub fn remove_torpedo_in_flight(&mut self) {
        self.parts.inner.weapons.cleanup();
        self.parts.inner.weapons.prepare();
    }

    pub fn despawn(&mut self, entity: Entity) {
        self.world
            .get_entity(entity)
            .map(|_| entity)
            .ok()
            .into_iter()
            .for_each(|alive| {
                self.world.despawn(alive);
            });
    }

    pub fn set_morale_collapsed(&mut self, entity: Entity) {
        self.world
            .get_entity_mut(entity)
            .ok()
            .into_iter()
            .for_each(|mut target| {
                target.insert(MoraleCollapsed);
            });
    }

    pub fn inject_leftover_owned_entity_for_test(&mut self) {
        self.world.spawn(super::MissionOwned);
    }

    // ---- 読み取り --------------------------------------------------------------------------

    /// いまの状態の種類（待機・進行中・一時停止・終了）。
    pub fn state(&self) -> PhaseKind {
        self.mission.kind()
    }

    pub fn elapsed(&self) -> MissionElapsed {
        self.mission.elapsed()
    }

    pub fn outcome(&self) -> Option<MissionOutcome> {
        self.mission.outcome()
    }

    /// 終了の結果のうち、失敗の原因（成功のときは「なし」）。
    pub fn failure_cause(&self) -> Option<MissionOutcome> {
        self.outcome()
            .and_then(|outcome| outcome.failure().map(|()| outcome))
    }

    pub fn mission_state_events(&self) -> Vec<MissionStateChanged> {
        self.state_events.clone()
    }

    pub fn results(&self) -> Vec<MissionResult> {
        self.results.clone()
    }

    pub fn own_ship_lost_in_mission(&self, result: &MissionResult) -> ShipLoss {
        self.lost_results
            .iter()
            .find(|lost| *lost == result)
            .map_or(ShipLoss::Intact, |_| ShipLoss::Lost)
    }

    pub fn rejections(&self) -> Vec<MissionRejectReason> {
        self.rejections.clone()
    }

    pub fn crew_reports(&self) -> Vec<CrewReport> {
        Vec::new()
    }

    pub fn notifications(&self) -> Vec<Box<dyn Notification>> {
        Vec::new()
    }

    pub fn event_kinds_of_last_frame(&self) -> Vec<WireName> {
        self.last_frame_kinds.clone()
    }

    pub fn dev_log_codes(&self) -> Vec<DevLogCode> {
        self.world
            .get_resource::<DevLog>()
            .map(|log| log.entries().to_vec())
            .unwrap_or_default()
    }

    pub fn owned_entity_count(&self) -> Count {
        Count::of_len(
            self.world
                .iter_entities()
                .filter(|e| e.contains::<super::MissionOwned>())
                .count(),
        )
    }

    pub fn prepare_calls(&self) -> Count {
        self.parts.prepare_calls
    }

    pub fn prepare_and_cleanup_calls(&self) -> Count {
        Count::of_len(self.parts.prepare_calls.get() + self.parts.cleanup_calls.get())
    }

    pub fn level(&self) -> SituationLevel {
        self.mission.situation().level()
    }

    pub fn level_change_events(&self) -> Vec<LevelChanged> {
        self.level_changes.clone()
    }

    pub fn first_use_events(&self) -> Vec<TacticKind> {
        self.first_uses.clone()
    }

    pub fn current_tactics(&self) -> TacticSet {
        self.mission.situation().tactics()
    }

    pub fn detected_set_size(&self) -> Count {
        self.mission.situation().detecting_count()
    }
}
