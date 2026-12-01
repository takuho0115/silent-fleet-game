//! C-10・C-11 の試験用ハーネス（feature `test-support`）。`tests/mission.rs` が要求する名前。
//! Bevy の World に任務を置き、1 フレームを F1〜F5 の順で進める。F3（シミュレーション）は呼ばず、
//! 試験が出来事を直接差し込む。値は試験が型で渡す（海域の ID・時間・位置・深度など）。

use bevy::prelude::*;

use super::judge::{Goal, SURFACING_DEPTH_LIMIT};
use super::parts::{CoreParts, MissionParts, PartKind, PrepareOutcome};
use super::{
    DevLog, DevLogCode, Emitted, Mission, MissionElapsed, MissionEvent, MissionOutcome,
    MissionRejectReason, MissionRequest, MissionResult, MissionState, MissionStateChanged,
    PauseTrigger, TransitionCause,
};
use crate::acoustics::DetectionEvent;
use crate::bridge::{CrewReport, Notification};
use crate::scenario::{self, Circle};
use crate::situation::{
    EnemyShip, FrameFacts, LevelChanged, SituationEvent, SituationLevel, TacticKind, TacticSet,
};
use crate::sonar::SonarEvent;
use crate::submarine::control::{ContactSpeed, CrossingDirection, NavigationMode};
use crate::submarine::{OwnShip, OwnShipEvent, OwnShipState};
use crate::terrain::Seabed;
use crate::units::{
    AreaId, Bearing, ContactPartner, Count, DecoyStock, Depth, Distance, FrameDeltaSeconds,
    HorizontalPosition, IceCover, LOADOUT, Party, Seconds, ShipLoss, TargetId, TorpedoId, VesselId,
    WireName,
};
use crate::uqc::{MusicAvailability, UqcEvent};
use crate::weapons::{HitEntity, LaunchPose, TorpedoSide, WeaponsEvent};

/// 「area!("tokyo-sagami")」の形で、試験の海域の ID を作る（形式が正しいものだけを書く）。
macro_rules! area {
    ($name:literal) => {
        AreaId::parse($name).unwrap_or_else(|_| unreachable!("試験の海域の ID は形式が正しい"))
    };
}

const ICE_UNDERSIDE: Depth = Depth::from_const(20.0);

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
        if self.missing == Some(part) {
            return PrepareOutcome::Skipped;
        }
        self.inner.prepare_part(world, part, area)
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
        let lost = self.weapons.iter().any(|e| {
            matches!(
                e,
                WeaponsEvent::Hit {
                    hit: HitEntity::OwnShip,
                    ..
                }
            )
        }) || self.own_ship.iter().any(|e| match e {
            OwnShipEvent::Contacted { other, .. } => {
                world.get::<Seabed>(*other).is_some() || world.get::<EnemyShip>(*other).is_some()
            }
            _ => false,
        });
        if lost {
            ShipLoss::Lost
        } else {
            ShipLoss::Intact
        }
    }
}

/// 戦意喪失の試験用の印。区分には影響しない。
#[derive(Component)]
struct MoraleCollapsed;

pub struct Harness {
    world: World,
    mission: Mission,
    parts: CountingParts,
    queued: Vec<MissionRequest>,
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
    fn set_goal_for_test(&mut self, goal: Goal) {
        self.goal = Some(goal);
    }

    fn force_end_for_test(&mut self, outcome: MissionOutcome) -> Emitted {
        let mut out: Emitted = Emitted::default();
        if let Some(MissionState::Running { area }) = self.state.clone() {
            self.fix(area, outcome, &mut out);
        }
        out
    }

    fn count_tactics_for_test(
        &mut self,
        world: &World,
        facts: &FrameFacts<'_>,
    ) -> Vec<SituationEvent> {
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

    /// 任務の状態を直接置く。出来事の記録は空にして返す。
    pub fn with_state(state: Option<MissionState>) -> Harness {
        let mut h: Harness = Harness::new();
        match state {
            None => {}
            Some(MissionState::Running { area }) => h.start_running(area),
            Some(MissionState::Paused { area, trigger }) => {
                h.start_running(area);
                h.pause(trigger);
            }
            Some(MissionState::Ended { area, outcome }) => {
                h.start_running(area);
                let out: Emitted = h.mission.force_end_for_test(outcome);
                h.frame_had_loss = match outcome {
                    MissionOutcome::Failure { .. } => ShipLoss::Lost,
                    MissionOutcome::Success => ShipLoss::Intact,
                };
                h.ingest(out);
            }
        }
        h.clear_logs();
        h
    }

    fn running_at(area: AreaId) -> Harness {
        Harness::with_state(Some(MissionState::Running { area }))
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
        h.mission.set_goal_for_test(Goal::LeaveCircle(Circle::new(
            HorizontalPosition::from_const(0.0, 0.0),
            radius,
        )));
        h
    }

    pub fn running_at_okinawa_with_encirclement_default() -> Harness {
        Harness::running_at(area!("okinawa"))
    }

    /// 浮上位置の半径 500 m、深度の上限 30 m。
    pub fn running_at_arctic_with_surfacing_point() -> Harness {
        let mut h: Harness = Harness::running_at(area!("arctic-bering"));
        h.mission.set_goal_for_test(Goal::Surface {
            area: Circle::new(
                HorizontalPosition::from_const(0.0, 0.0),
                Distance::from_const(500.0),
            ),
            depth_limit: SURFACING_DEPTH_LIMIT,
        });
        h
    }

    pub fn make_area_definition_missing_for(&mut self, part: PartKind) {
        self.parts.missing = Some(part);
    }

    // ---- 要求（その場で適用する。出撃・再挑戦のフレームの時計は次の frame で止まる） ---------

    fn request_now(&mut self, request: MissionRequest) {
        let out: Emitted =
            self.mission
                .apply_requests(&mut self.world, &mut self.parts, vec![request]);
        self.ingest(out);
    }

    pub fn sortie(&mut self, area: AreaId) {
        self.request_now(MissionRequest::Sortie(area));
    }

    pub fn sortie_raw(&mut self, area: AreaId) {
        self.sortie(area);
    }

    pub fn retry(&mut self) {
        self.request_now(MissionRequest::Retry);
    }

    pub fn return_to_selection(&mut self) {
        self.request_now(MissionRequest::ReturnToSelection);
    }

    pub fn pause(&mut self, trigger: PauseTrigger) {
        self.request_now(MissionRequest::Pause(trigger));
    }

    pub fn resume(&mut self) {
        self.request_now(MissionRequest::Resume);
    }

    /// 次のフレームの F1 で適用する。
    pub fn queue_pause(&mut self, trigger: PauseTrigger) {
        self.queued.push(MissionRequest::Pause(trigger));
    }

    fn ingest(&mut self, emitted: Emitted) {
        for event in emitted.mission {
            self.last_frame_kinds.push(event.kind_name());
            match event {
                MissionEvent::StateChanged(change) => {
                    match change.cause {
                        TransitionCause::Sortie | TransitionCause::Retry => {
                            self.results.clear();
                            self.lost_results.clear();
                            self.facts = PendingFacts::default();
                        }
                        TransitionCause::ReturnToSelect => {
                            self.results.clear();
                            self.lost_results.clear();
                            self.facts = PendingFacts::default();
                        }
                        _ => {}
                    }
                    self.state_events.push(change);
                }
                MissionEvent::ResultFixed(result) => {
                    if self.frame_had_loss == ShipLoss::Lost {
                        self.lost_results.push(result.clone());
                    }
                    self.results.push(result);
                }
                MissionEvent::Rejected(rejected) => self.rejections.push(rejected.reason),
            }
        }
        for event in emitted.situation {
            match event {
                SituationEvent::LevelChanged(change) => self.level_changes.push(change),
                SituationEvent::TacticFirstUsed(used) => self.first_uses.push(used.kind),
            }
        }
    }

    // ---- 1 フレーム（F1〜F5） --------------------------------------------------------------

    pub fn frame_with_delta_secs(&mut self, secs: Seconds) {
        self.last_frame_kinds.clear();
        let queued: Vec<MissionRequest> = std::mem::take(&mut self.queued);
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
        move |_| match ice_cover {
            IceCover::Polynya => None,
            IceCover::UnderIce => Some(ICE_UNDERSIDE),
        }
    }

    /// 達成の条件を成り立たせてフレームを進める（進行中のときだけ）。
    pub fn force_achieve_for_test(&mut self) {
        if !matches!(self.mission.state(), Some(MissionState::Running { .. })) {
            return;
        }
        let radius: Distance = Distance::from_const(1.0);
        let far: HorizontalPosition = HorizontalPosition::from_const(100_000.0, 100_000.0);
        self.mission
            .set_goal_for_test(Goal::LeaveCircle(Circle::new(far, radius)));
        self.frame_with_delta_secs(Seconds::from_const(0.0));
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
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(own) {
            state.position = position;
        }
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
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(own) {
            state.depth = depth;
        }
    }

    pub fn remove_own_ship_for_test(&mut self) {
        let own: Entity = self.own_entity();
        if self.world.get_entity(own).is_ok() {
            self.world.despawn(own);
        }
    }

    pub fn start_position(&self) -> Option<HorizontalPosition> {
        let area: &AreaId = self.mission.state()?.area();
        scenario::lookup(area).map(|definition| definition.own_start().position())
    }

    pub fn previous_position_for_judgement(&self) -> Option<HorizontalPosition> {
        self.mission.previous_position()
    }

    // ---- 出来事の差し込み ------------------------------------------------------------------

    fn enemy(&mut self) -> Entity {
        if let Some(entity) = self.enemy.filter(|e| self.world.get_entity(*e).is_ok()) {
            return entity;
        }
        let entity: Entity = self.world.spawn(EnemyShip).id();
        self.enemy = Some(entity);
        entity
    }

    fn enemy2(&mut self) -> Entity {
        if let Some(entity) = self.enemy2.filter(|e| self.world.get_entity(*e).is_ok()) {
            return entity;
        }
        let entity: Entity = self.world.spawn(EnemyShip).id();
        self.enemy2 = Some(entity);
        entity
    }

    /// 聞き手と音源の実体を、側（自艦か敵か）から選ぶ。敵の側は敵艦の実体になる。
    fn pair(&mut self, listener: Party, source: Party) -> (Entity, Entity) {
        let own: Entity = self.own_entity();
        let listener_entity: Entity = match listener {
            Party::Enemy => self.enemy(),
            Party::OwnShip => own,
        };
        let source_entity: Entity = match source {
            Party::OwnShip => own,
            Party::Enemy => self.enemy2(),
        };
        (listener_entity, source_entity)
    }

    fn count_now(&mut self) {
        if self.mission.state().is_none() {
            return;
        }
        let torpedoes: Count = Count::of_len(self.parts.inner.weapons.flying_torpedoes().len());
        let events: Vec<SituationEvent> = self
            .mission
            .count_tactics_for_test(&self.world, &self.facts.view(torpedoes));
        self.ingest(Emitted {
            mission: Vec::new(),
            situation: events,
        });
    }

    fn zero_bearing() -> Bearing {
        Bearing::from_const(0.0)
    }

    /// 聞き手と音源の側を指定して、探知の出来事を 1 つ差し込む。
    pub fn emit_detection(&mut self, listener: Party, source: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts.detections.push(DetectionEvent::SourceDetected {
            listener,
            source,
            bearing: Harness::zero_bearing(),
        });
    }

    pub fn emit_detection_and_return_enemy(&mut self, listener: Party, source: Party) -> Entity {
        self.emit_detection(listener, source);
        self.enemy()
    }

    pub fn emit_detection_lost(&mut self, listener: Party, source: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts
            .detections
            .push(DetectionEvent::SourceLost { listener, source });
    }

    /// 音源の側と聞き手の側を指定する。
    pub fn emit_behind_blind_spot(&mut self, source: Party, listener: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts
            .detections
            .push(DetectionEvent::SourceEnteredBaffle { listener, source });
        self.count_now();
    }

    /// 音源の側と聞き手の側を指定する。
    pub fn emit_noise_shadow(&mut self, source: Party, listener: Party) {
        let (listener, source): (Entity, Entity) = self.pair(listener, source);
        self.facts
            .detections
            .push(DetectionEvent::SourceMasked { listener, source });
        self.count_now();
    }

    pub fn emit_quiet_running_switch(&mut self, mode: NavigationMode) {
        self.facts.own_ship.push(OwnShipEvent::ModeChanged(mode));
        self.count_now();
    }

    pub fn emit_thermocline_crossed(&mut self, direction: CrossingDirection) {
        self.facts
            .own_ship
            .push(OwnShipEvent::ThermoclineCrossed { direction });
        self.count_now();
    }

    pub fn emit_ping_without_backside(&mut self) {
        self.facts.sonar.push(SonarEvent::PingEmitted);
        self.count_now();
    }

    pub fn emit_backside_illumination(&mut self) {
        if let Some(target) = TargetId::new(1) {
            self.facts
                .sonar
                .push(SonarEvent::RearIlluminationJudged { target });
        }
        self.count_now();
    }

    pub fn request_decoy(&mut self) {
        let event: WeaponsEvent = self.parts.inner.weapons.deploy_decoy();
        self.facts.weapons.push(event);
        self.count_now();
    }

    pub fn start_broadcast(&mut self) {
        let event: UqcEvent = self.parts.inner.uqc.start_broadcast(&[]);
        self.facts.uqc.push(event);
        self.count_now();
    }

    pub fn emit_broadcast_received_by_enemy(&mut self) {
        if let Some(target) = VesselId::new(1) {
            self.facts.uqc.push(UqcEvent::ReachedEnemy { target });
        }
        self.count_now();
    }

    pub fn emit_torpedo_hit_on_own_ship(&mut self) {
        if let Some(torpedo) = TorpedoId::new(1) {
            self.facts.weapons.push(WeaponsEvent::Hit {
                hit: HitEntity::OwnShip,
                side: TorpedoSide::Enemy,
                torpedo,
            });
        }
    }

    /// 相手の種類と、相手に当たったときの速さ。
    pub fn emit_contact_with(&mut self, partner: ContactPartner, speed: ContactSpeed) {
        let other: Entity = match partner {
            ContactPartner::Seabed => self.world.spawn(Seabed).id(),
            ContactPartner::Enemy => self.world.spawn(EnemyShip).id(),
            ContactPartner::Other => self.world.spawn_empty().id(),
        };
        self.facts
            .own_ship
            .push(OwnShipEvent::Contacted { other, speed });
    }

    /// 達成の瞬間（同じフレーム）にデコイを放出したことにする。次の frame で F4 が数える。
    pub fn queue_decoy_deploy_and_cross_goal_in_same_frame(&mut self) {
        self.facts.weapons.push(WeaponsEvent::DecoyDeployed);
        self.place_own_ship_at(HorizontalPosition::from_const(0.0, 1810.0));
    }

    pub fn apply_tactic_event<E: std::fmt::Debug>(&mut self, event: &E) {
        match format!("{event:?}").as_str() {
            "QuietRunning" => self.emit_quiet_running_switch(NavigationMode::Silent),
            "Thermocline" => self.emit_thermocline_crossed(CrossingDirection::UpToDown),
            "Baffle" => self.emit_behind_blind_spot(Party::OwnShip, Party::Enemy),
            "AcousticCamouflage" => self.emit_noise_shadow(Party::OwnShip, Party::Enemy),
            "Decoy" => self.request_decoy(),
            "BackAspectPing" => self.emit_backside_illumination(),
            "UqcBroadcast" => self.emit_broadcast_received_by_enemy(),
            _ => {}
        }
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
        if self.world.get_entity(entity).is_ok() {
            self.world.despawn(entity);
        }
    }

    pub fn set_morale_collapsed(&mut self, entity: Entity) {
        if let Ok(mut target) = self.world.get_entity_mut(entity) {
            target.insert(MoraleCollapsed);
        }
    }

    pub fn inject_leftover_owned_entity_for_test(&mut self) {
        self.world.spawn(super::MissionOwned);
    }

    // ---- 読み取り --------------------------------------------------------------------------

    pub fn state(&self) -> Option<MissionState> {
        self.mission.state().cloned()
    }

    pub fn elapsed(&self) -> MissionElapsed {
        self.mission.elapsed()
    }

    pub fn outcome(&self) -> Option<MissionOutcome> {
        match self.mission.state() {
            Some(MissionState::Ended { outcome, .. }) => Some(*outcome),
            _ => None,
        }
    }

    pub fn failure_cause(&self) -> Option<super::FailureCause> {
        match self.outcome()? {
            MissionOutcome::Failure { cause } => Some(cause),
            MissionOutcome::Success => None,
        }
    }

    pub fn mission_state_events(&self) -> Vec<MissionStateChanged> {
        self.state_events.clone()
    }

    pub fn results(&self) -> Vec<MissionResult> {
        self.results.clone()
    }

    pub fn own_ship_lost_in_mission(&self, result: &MissionResult) -> ShipLoss {
        if self.lost_results.iter().any(|lost| lost == result) {
            ShipLoss::Lost
        } else {
            ShipLoss::Intact
        }
    }

    pub fn rejections(&self) -> Vec<MissionRejectReason> {
        self.rejections.clone()
    }

    pub fn crew_reports(&self) -> Vec<CrewReport> {
        Vec::new()
    }

    pub fn notifications(&self) -> Vec<Notification> {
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
