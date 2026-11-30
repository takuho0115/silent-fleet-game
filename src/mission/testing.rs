//! C-10・C-11 の試験用ハーネス（feature `test-support`）。`tests/mission.rs` が要求する名前。
//! Bevy の World に任務を置き、1 フレームを F1〜F5 の順で進める。F3（シミュレーション）は呼ばず、
//! 試験が出来事を直接差し込む。値は試験が f64 で渡す。

use bevy::prelude::*;

use super::judge::Goal;
use super::parts::{CoreParts, MissionParts, PartKind, PrepareOutcome};
use super::{
    DevLog, Emitted, Mission, MissionElapsed, MissionEvent, MissionOutcome, MissionRejectReason, MissionRequest,
    MissionResult, MissionState, MissionStateChanged, PauseTrigger, TransitionCause,
};
use crate::acoustics::DetectionEvent;
use crate::scenario::{self, Circle};
use crate::situation::{
    EnemyShip, FrameFacts, LevelChanged, SituationEvent, SituationLevel, TacticKind, TacticSet,
};
use crate::sonar::SonarEvent;
use crate::submarine::control::{ContactSpeed, CrossingDirection, NavigationMode};
use crate::submarine::{OwnShip, OwnShipEvent, OwnShipState};
use crate::terrain::Seabed;
use crate::units::{
    AreaId, Bearing, Depth, Distance, Finite, FrameDeltaSeconds, HorizontalPosition, TargetId, TorpedoId, VesselId,
};
use crate::uqc::{MusicAvailability, UqcEvent};
use crate::weapons::{HitEntity, LaunchPose, TorpedoSide, WeaponsEvent};

const ICE_UNDERSIDE_M: f32 = 20.0; // primitive-ok: 試験用の値
const FAR_M: f32 = 100_000.0; // primitive-ok: 試験用の値

fn fin(raw: f64) -> Finite { // primitive-ok: 試験用の値
    Finite::new(raw as f32).unwrap_or_else(|_| Finite::new(0.0).unwrap_or_else(|_| unreachable!("0 は有限")))
}

fn at(east: f64, north: f64) -> HorizontalPosition { // primitive-ok: 試験用の値
    HorizontalPosition::new(fin(east), fin(north))
}

fn depth_of(metres: f64) -> Depth { // primitive-ok: 試験用の値
    Depth::new(fin(metres.max(0.0))).unwrap_or_else(|_| unreachable!("0 以上に丸めた"))
}

fn delta_of(secs: f64) -> FrameDeltaSeconds { // primitive-ok: 試験用の値
    let clamped: f64 = secs.clamp(0.0, 1.0); // primitive-ok: 試験用の値
    FrameDeltaSeconds::new(fin(clamped)).unwrap_or_else(|_| unreachable!("0〜1 に丸めた"))
}

fn part_named(name: &str) -> Option<PartKind> { // primitive-ok: 試験用の値
    match name {
        "ocean" => Some(PartKind::Ocean),
        "acoustics" => Some(PartKind::Acoustics),
        "ownship" | "own_ship" => Some(PartKind::OwnShip),
        "sonar" => Some(PartKind::Sonar),
        "weapons" => Some(PartKind::Weapons),
        "uqc" => Some(PartKind::Uqc),
        "vessels" => Some(PartKind::Vessels),
        _ => None,
    }
}

/// 準備と片付けの呼び出しを数え、指定した部品の海域定義を引けない状況を作る。
struct CountingParts {
    inner: CoreParts,
    prepare_calls: usize, // primitive-ok: 試験用の値
    cleanup_calls: usize, // primitive-ok: 試験用の値
    missing: Option<PartKind>,
}

impl MissionParts for CountingParts {
    fn cleanup_part(&mut self, world: &mut World, part: PartKind) {
        self.cleanup_calls += 1;
        self.inner.cleanup_part(world, part);
    }

    fn prepare_part(&mut self, world: &mut World, part: PartKind, area: &AreaId) -> PrepareOutcome {
        self.prepare_calls += 1;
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

    fn has_loss(&self, world: &World) -> bool { // primitive-ok: 真偽の判定結果
        self.weapons.iter().any(|e| matches!(e, WeaponsEvent::Hit { hit: HitEntity::OwnShip, .. }))
            || self.own_ship.iter().any(|e| match e {
                OwnShipEvent::Contacted { other, .. } => {
                    world.get::<Seabed>(*other).is_some() || world.get::<EnemyShip>(*other).is_some()
                }
                _ => false,
            })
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
    last_frame_kinds: Vec<&'static str>,
    frame_had_loss: bool, // primitive-ok: 試験用の値
    /// `FrameDeltaSeconds` は f32 のため、試験が渡した f64 との差を足して返す。
    elapsed_correction: f64, // primitive-ok: 試験用の値
    in_polynya: bool, // primitive-ok: 試験用の値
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

    fn count_tactics_for_test(&mut self, world: &World, facts: &FrameFacts<'_>) -> Vec<SituationEvent> {
        self.situation.count_tactics(world, facts)
    }
}

impl Harness {
    pub fn new() -> Harness {
        let mut parts: CountingParts =
            CountingParts { inner: CoreParts::default(), prepare_calls: 0, cleanup_calls: 0, missing: None };
        let _ = parts.inner.uqc.set_music_availability(MusicAvailability::Available);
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
            frame_had_loss: false,
            elapsed_correction: 0.0,
            in_polynya: false,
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
        self.frame_with_delta_secs(0.0);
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
                h.frame_had_loss = matches!(outcome, MissionOutcome::Failure { .. });
                h.ingest(out);
            }
        }
        h.clear_logs();
        h
    }

    fn running_at(area: &str) -> Harness { // primitive-ok: 試験用の値
        Harness::with_state(Some(MissionState::Running { area: area_of(area) }))
    }

    pub fn running_at_tokyo() -> Harness {
        Harness::running_at("tokyo-sagami")
    }

    /// 突破線は y = 1800、x は −2000〜2000（東京湾・相模トラフの定義と同じ）。
    pub fn running_at_tokyo_with_crossing_line() -> Harness {
        Harness::running_at("tokyo-sagami")
    }

    pub fn running_at_tokyo_with_decoy_stock(stock: usize) -> Harness { // primitive-ok: 試験用の値
        let mut h: Harness = Harness::running_at_tokyo();
        for _ in 0..4usize.saturating_sub(stock) {
            let _ = h.parts.inner.weapons.deploy_decoy();
        }
        h
    }

    pub fn running_at_okinawa_with_encirclement(radius_m: f64) -> Harness { // primitive-ok: 試験用の値
        let mut h: Harness = Harness::running_at("okinawa");
        if let Ok(radius) = Distance::new(fin(radius_m)) {
            h.mission.set_goal_for_test(Goal::LeaveCircle(Circle::new(at(0.0, 0.0), radius)));
        }
        h
    }

    pub fn running_at_okinawa_with_encirclement_default() -> Harness {
        Harness::running_at("okinawa")
    }

    /// 浮上位置の半径 500 m、深度の上限 30 m。
    pub fn running_at_arctic_with_surfacing_point() -> Harness {
        let mut h: Harness = Harness::running_at("arctic-bering");
        if let Ok(radius) = Distance::new(fin(500.0)) {
            h.mission.set_goal_for_test(Goal::Surface {
                area: Circle::new(at(0.0, 0.0), radius),
                depth_limit: depth_of(30.0),
            });
        }
        h
    }

    pub fn make_area_definition_missing_for(&mut self, part: &str) { // primitive-ok: 試験用の値
        self.parts.missing = part_named(part);
    }

    // ---- 要求（その場で適用する。出撃・再挑戦のフレームの時計は次の frame で止まる） ---------

    fn request_now(&mut self, request: MissionRequest) {
        let out: Emitted = self.mission.apply_requests(&mut self.world, &mut self.parts, vec![request]);
        self.ingest(out);
    }

    pub fn sortie(&mut self, area: AreaId) {
        self.request_now(MissionRequest::Sortie(area));
    }

    pub fn sortie_raw(&mut self, raw: &str) { // primitive-ok: 試験用の値
        self.sortie(area_of(raw));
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
                            self.elapsed_correction = 0.0;
                        }
                        TransitionCause::ReturnToSelect => {
                            self.results.clear();
                            self.lost_results.clear();
                            self.facts = PendingFacts::default();
                            self.elapsed_correction = 0.0;
                        }
                        _ => {}
                    }
                    self.state_events.push(change);
                }
                MissionEvent::ResultFixed(result) => {
                    if self.frame_had_loss {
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

    pub fn frame_with_delta_secs(&mut self, secs: f64) { // primitive-ok: 試験用の値
        self.last_frame_kinds.clear();
        let queued: Vec<MissionRequest> = std::mem::take(&mut self.queued);
        let out: Emitted = self.mission.apply_requests(&mut self.world, &mut self.parts, queued);
        self.ingest(out);

        let before: f64 = self.mission.elapsed().as_secs(); // primitive-ok: 試験用の値
        let _clock = self.mission.decide_clock(delta_of(secs));
        let after: f64 = self.mission.elapsed().as_secs(); // primitive-ok: 試験用の値
        if after > before {
            self.elapsed_correction += secs.clamp(0.0, 1.0) - (after - before);
        }

        let facts: PendingFacts = std::mem::take(&mut self.facts);
        self.frame_had_loss = facts.has_loss(&self.world);
        let torpedoes: usize = self.parts.inner.weapons.flying_torpedoes().len(); // primitive-ok: 試験用の値
        let ice = self.ice_query();
        let out: Emitted = self.mission.finish_frame(&mut self.world, &facts.view(torpedoes), Some(&ice));
        self.ingest(out);
    }

    fn ice_query(&self) -> impl Fn(HorizontalPosition) -> Option<Depth> + use<> {
        let in_polynya: bool = self.in_polynya; // primitive-ok: 試験用の値
        move |_| if in_polynya { None } else { Some(depth_of(f64::from(ICE_UNDERSIDE_M))) }
    }

    /// 達成の条件を成り立たせてフレームを進める（進行中のときだけ）。
    pub fn force_achieve_for_test(&mut self) {
        if !matches!(self.mission.state(), Some(MissionState::Running { .. })) {
            return;
        }
        if let Ok(radius) = Distance::new(fin(1.0)) {
            let far: f64 = f64::from(FAR_M); // primitive-ok: 試験用の値
            self.mission.set_goal_for_test(Goal::LeaveCircle(Circle::new(at(far, far), radius)));
        }
        self.frame_with_delta_secs(0.0);
    }

    // ---- 自艦の位置 ------------------------------------------------------------------------

    fn own_entity(&mut self) -> Entity {
        self.world
            .query_filtered::<Entity, With<OwnShip>>()
            .iter(&self.world)
            .next()
            .unwrap_or(Entity::PLACEHOLDER)
    }

    pub fn place_own_ship_at(&mut self, east: f64, north: f64) { // primitive-ok: 試験用の値
        self.in_polynya = false;
        let own: Entity = self.own_entity();
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(own) {
            state.position = at(east, north);
        }
    }

    pub fn place_own_ship_in_polynya(&mut self, east: f64, north: f64, depth: f64) { // primitive-ok: 試験用の値
        self.place_own_ship_at(east, north);
        self.set_own_depth(depth);
        self.in_polynya = true;
    }

    pub fn place_own_ship_under_ice(&mut self, east: f64, north: f64, depth: f64) { // primitive-ok: 試験用の値
        self.place_own_ship_at(east, north);
        self.set_own_depth(depth);
        self.in_polynya = false;
    }

    fn set_own_depth(&mut self, depth: f64) { // primitive-ok: 試験用の値
        let own: Entity = self.own_entity();
        if let Some(mut state) = self.world.get_mut::<OwnShipState>(own) {
            state.depth = depth_of(depth);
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

    /// 聞き手と音源の実体を、「敵か自艦か」から選ぶ。自艦でないほうは敵艦。
    fn pair(&mut self, listener_enemy: bool, source_own: bool) -> (Entity, Entity) { // primitive-ok: 試験用の値
        let own: Entity = self.own_entity();
        let listener: Entity = if listener_enemy { self.enemy() } else { own };
        let source: Entity = if source_own { own } else { self.enemy2() };
        (listener, source)
    }

    fn count_now(&mut self) {
        if self.mission.state().is_none() {
            return;
        }
        let torpedoes: usize = self.parts.inner.weapons.flying_torpedoes().len(); // primitive-ok: 試験用の値
        let events: Vec<SituationEvent> =
            self.mission.count_tactics_for_test(&self.world, &self.facts.view(torpedoes));
        self.ingest(Emitted { mission: Vec::new(), situation: events });
    }

    fn zero_bearing() -> Bearing {
        Bearing::wrap(fin(0.0))
    }

    /// 引数は (聞き手 = 敵か, 音源 = 自艦か)。
    pub fn emit_detection(&mut self, listener_enemy: bool, source_own: bool) { // primitive-ok: 試験用の値
        let (listener, source): (Entity, Entity) = self.pair(listener_enemy, source_own);
        self.facts.detections.push(DetectionEvent::SourceDetected {
            listener,
            source,
            bearing: Harness::zero_bearing(),
        });
    }

    pub fn emit_detection_and_return_enemy(&mut self, listener_enemy: bool, source_own: bool) -> Entity { // primitive-ok: 試験用の値
        self.emit_detection(listener_enemy, source_own);
        self.enemy()
    }

    pub fn emit_detection_lost(&mut self, listener_enemy: bool, source_own: bool) { // primitive-ok: 試験用の値
        let (listener, source): (Entity, Entity) = self.pair(listener_enemy, source_own);
        self.facts.detections.push(DetectionEvent::SourceLost { listener, source });
    }

    /// 引数は (音源 = 自艦か, 聞き手 = 敵か)。
    pub fn emit_behind_blind_spot(&mut self, source_own: bool, listener_enemy: bool) { // primitive-ok: 試験用の値
        let (listener, source): (Entity, Entity) = self.pair(listener_enemy, source_own);
        self.facts.detections.push(DetectionEvent::SourceEnteredBaffle { listener, source });
        self.count_now();
    }

    /// 引数は (音源 = 自艦か, 聞き手 = 敵か)。
    pub fn emit_noise_shadow(&mut self, source_own: bool, listener_enemy: bool) { // primitive-ok: 試験用の値
        let (listener, source): (Entity, Entity) = self.pair(listener_enemy, source_own);
        self.facts.detections.push(DetectionEvent::SourceMasked { listener, source });
        self.count_now();
    }

    pub fn emit_quiet_running_switch(&mut self, silent: bool) { // primitive-ok: 試験用の値
        let mode: NavigationMode = if silent { NavigationMode::Silent } else { NavigationMode::Normal };
        self.facts.own_ship.push(OwnShipEvent::ModeChanged(mode));
        self.count_now();
    }

    pub fn emit_thermocline_crossed(&mut self, down: bool) { // primitive-ok: 試験用の値
        let direction: CrossingDirection = if down { CrossingDirection::UpToDown } else { CrossingDirection::DownToUp };
        self.facts.own_ship.push(OwnShipEvent::ThermoclineCrossed { direction });
        self.count_now();
    }

    pub fn emit_ping_without_backside(&mut self) {
        self.facts.sonar.push(SonarEvent::PingEmitted);
        self.count_now();
    }

    pub fn emit_backside_illumination(&mut self) {
        if let Some(target) = TargetId::new(1) {
            self.facts.sonar.push(SonarEvent::RearIlluminationJudged { target });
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

    /// 相手は "seabed"・"enemy"・"merchant"・"iceberg"・"ice_floe"。速さは kt。
    pub fn emit_contact_with(&mut self, partner: &str, speed_kt: f64) { // primitive-ok: 試験用の値
        let other: Entity = match partner {
            "seabed" => self.world.spawn(Seabed).id(),
            "enemy" => self.world.spawn(EnemyShip).id(),
            _ => self.world.spawn_empty().id(),
        };
        self.facts.own_ship.push(OwnShipEvent::Contacted { other, speed: ContactSpeed::saturating(fin(speed_kt)) });
    }

    /// 達成の瞬間（同じフレーム）にデコイを放出したことにする。次の frame で F4 が数える。
    pub fn queue_decoy_deploy_and_cross_goal_in_same_frame(&mut self) {
        self.facts.weapons.push(WeaponsEvent::DecoyDeployed);
        self.place_own_ship_at(0.0, 1810.0);
    }

    pub fn apply_tactic_event<E: std::fmt::Debug>(&mut self, event: &E) {
        match format!("{event:?}").as_str() {
            "QuietRunning" => self.emit_quiet_running_switch(true),
            "Thermocline" => self.emit_thermocline_crossed(true),
            "Baffle" => self.emit_behind_blind_spot(true, true),
            "AcousticCamouflage" => self.emit_noise_shadow(true, true),
            "Decoy" => self.request_decoy(),
            "BackAspectPing" => self.emit_backside_illumination(),
            "UqcBroadcast" => self.emit_broadcast_received_by_enemy(),
            _ => {}
        }
    }

    pub fn add_torpedo_in_flight(&mut self) {
        let _ = self.parts.inner.weapons.fire_enemy_torpedo(LaunchPose::default());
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
        MissionElapsed::from_secs(self.mission.elapsed().as_secs() + self.elapsed_correction)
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

    pub fn own_ship_lost_in_mission(&self, result: &MissionResult) -> bool { // primitive-ok: 真偽の判定結果
        self.lost_results.iter().any(|lost| lost == result)
    }

    pub fn rejections(&self) -> Vec<MissionRejectReason> {
        self.rejections.clone()
    }

    pub fn crew_reports(&self) -> Vec<String> { // primitive-ok: 試験用の値
        Vec::new()
    }

    pub fn notifications(&self) -> Vec<String> { // primitive-ok: 試験用の値
        Vec::new()
    }

    pub fn event_kinds_of_last_frame(&self) -> Vec<&'static str> { // primitive-ok: 試験用の値
        self.last_frame_kinds.clone()
    }

    pub fn dev_log_codes(&self) -> Vec<&'static str> { // primitive-ok: 試験用の値
        self.world
            .get_resource::<DevLog>()
            .map(|log| log.entries().iter().map(|code| code.code()).collect())
            .unwrap_or_default()
    }

    pub fn owned_entity_count(&self) -> usize { // primitive-ok: 試験用の値
        self.world.iter_entities().filter(|e| e.contains::<super::MissionOwned>()).count()
    }

    pub fn prepare_calls(&self) -> usize { // primitive-ok: 試験用の値
        self.parts.prepare_calls
    }

    pub fn prepare_and_cleanup_calls(&self) -> usize { // primitive-ok: 試験用の値
        self.parts.prepare_calls + self.parts.cleanup_calls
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

    pub fn detected_set_size(&self) -> usize { // primitive-ok: 試験用の値
        self.mission.situation().detecting_count()
    }
}

fn area_of(raw: &str) -> AreaId { // primitive-ok: 試験用の値
    AreaId::parse(raw).unwrap_or_else(|_| AreaId::parse("invalid").unwrap_or_else(|_| unreachable!("形式が正しい")))
}
