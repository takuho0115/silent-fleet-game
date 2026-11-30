//! C-07 の試験用ハーネス（feature `test-support`）。ECS の World に自艦と音源を置き、C-04 の判定と C-07 を 1 フレームずつ進める。

use bevy::prelude::*;

use super::{
    SonarEvent, TargetEstimate, EstimateConfidence, prepare, request_ping, run_sonar, source_of, target_of,
    tracked_targets,
};
use crate::acoustics::{
    self, BaffleHalfAngle, Listener, ListenerPreset, RearBaffle, SoundSource, SourceKind, Thermocline,
    active_echo_candidates, run_detection,
};
use crate::ocean::LayerStrength;
use crate::submarine::OwnShip;
use crate::units::{
    Depth, Distance, Finite, FrameDeltaSeconds, Heading, HorizontalPosition, MissionClock, NoiseLevel, Position,
    TargetId,
};

const OWN_DEPTH_M: f32 = 100.0; // primitive-ok: 試験用の値
const LAYER_DEPTH_M: f32 = 60.0; // primitive-ok: 試験用の値
const OPPOSITE_DEPTH_M: f32 = 40.0; // primitive-ok: 試験用の値
const NEAR_DISTANCE_M: f32 = 500.0; // primitive-ok: 試験用の値
const NPC_BAFFLE_HALF_ANGLE_DEG: f32 = 30.0; // primitive-ok: 試験用の値
const NPC_BAFFLE_MAX_DISTANCE_M: f32 = 1500.0; // primitive-ok: 試験用の値
const TORPEDO_START_EAST_M: f32 = 1500.0; // primitive-ok: 試験用の値
const TORPEDO_SPEED_MPS: f32 = 20.0; // primitive-ok: 試験用の値
const LOUD: f32 = 1.0; // primitive-ok: 試験用の値
const SILENT: f32 = 0.0; // primitive-ok: 試験用の値
const ECHO_WAIT_FRAMES: usize = 100; // primitive-ok: 試験用の値
const FRAME_SECONDS: f32 = 0.1; // primitive-ok: 試験用の値

/// 層の同じ側 / 反対側。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerSide {
    Same,
    Opposite,
}

/// 音源の目印。実体の番号ではない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceHandle(usize); // primitive-ok: 試験用の値

struct Placed {
    entity: Entity,
    noise: NoiseLevel,
}

struct Torpedo {
    entity: Entity,
    east_per_second: f32,  // primitive-ok: 試験用の値
    north_per_second: f32, // primitive-ok: 試験用の値
}

pub struct SonarHarness {
    world: World,
    own: Entity,
    placed: Vec<Placed>,
    torpedo: Option<Torpedo>,
}

fn finite(raw: f32) -> Finite { // primitive-ok: 試験用の値
    Finite::new(raw).unwrap_or_else(|_| unreachable!("test inputs are finite"))
}

fn noise(raw: f32) -> NoiseLevel { // primitive-ok: 試験用の値
    NoiseLevel::saturating(finite(raw))
}

fn position(east: f32, north: f32, depth: f32) -> Position { // primitive-ok: 試験用の値
    Position::new(
        HorizontalPosition::new(finite(east), finite(north)),
        Depth::new(finite(depth)).unwrap_or_else(|_| unreachable!("test depth is not negative")),
    )
}

fn transform(east: f32, north: f32, depth: f32, heading_deg: f32) -> Transform { // primitive-ok: 試験用の値
    Transform::from_xyz(east, -depth, -north).with_rotation(Quat::from_rotation_y(-heading_deg.to_radians()))
}

fn running(seconds: f32) -> MissionClock { // primitive-ok: 試験用の値
    MissionClock::Running(
        FrameDeltaSeconds::new(finite(seconds)).unwrap_or_else(|_| unreachable!("test frame length is in range")),
    )
}

impl SonarHarness {
    /// 自艦は原点・深度 100 m、自艦の聞き手（OwnSonar）を持つ。層は無い。
    pub fn new() -> SonarHarness {
        let mut world: World = World::new();
        acoustics::prepare(&mut world);
        prepare(&mut world);
        let at: Position = position(0.0, 0.0, OWN_DEPTH_M);
        let own: Entity = world
            .spawn((
                OwnShip,
                Listener::new(ListenerPreset::OwnSonar, at, Heading::wrap(finite(0.0)), None),
                SoundSource::new(SourceKind::Submarine, at, noise(SILENT)),
                transform(0.0, 0.0, OWN_DEPTH_M, 0.0),
            ))
            .id();
        SonarHarness { world, own, placed: Vec::new(), torpedo: None }
    }

    /// 深度 60 m に、強さ `strength` の層を置く。自艦（深度 100 m）は層の下にいる。
    pub fn new_with_thermocline(strength: f32) -> SonarHarness { // primitive-ok: 試験用の値
        let mut h: SonarHarness = SonarHarness::new();
        let layer: Option<Thermocline> = LayerStrength::new(finite(strength))
            .and_then(|s| Depth::new(finite(LAYER_DEPTH_M)).ok().map(|d| Thermocline::new(d, s)));
        h.world.insert_resource(acoustics::HeldThermocline(layer));
        h
    }

    fn place(&mut self, kind: SourceKind, level: f32, east: f32, north: f32, depth: f32) -> SourceHandle { // primitive-ok: 試験用の値
        let level: NoiseLevel = noise(level);
        let entity: Entity = self
            .world
            .spawn((SoundSource::new(kind, position(east, north, depth), level), transform(east, north, depth, 0.0)))
            .id();
        self.placed.push(Placed { entity, noise: level });
        SourceHandle(self.placed.len() - 1)
    }

    fn handle_of(&self, entity: Entity) -> Option<SourceHandle> {
        self.placed.iter().position(|p| p.entity == entity).map(SourceHandle)
    }

    fn entity_of(&self, handle: SourceHandle) -> Option<Entity> {
        self.placed.get(handle.0).map(|p| p.entity)
    }

    fn frame(&mut self, clock: MissionClock) -> Vec<SonarEvent> {
        if let (Some(torpedo), MissionClock::Running(delta)) = (&self.torpedo, clock)
            && let Some(mut at) = self.world.get_mut::<Transform>(torpedo.entity)
        {
            at.translation.x += torpedo.east_per_second * delta.get();
            at.translation.z -= torpedo.north_per_second * delta.get();
        }
        let detections = run_detection(&mut self.world, clock);
        run_sonar(&mut self.world, clock, &detections)
    }

    pub fn step(&mut self, clock: MissionClock) -> Vec<SonarEvent> {
        self.frame(clock)
    }

    pub fn request_ping(&mut self) {
        request_ping(&mut self.world);
    }

    /// 自艦の近く（500 m）に十分大きい雑音の音源を置き、時間 0 の 1 フレームで探知させる。
    pub fn detect_new_source(&mut self, kind: SourceKind) -> SourceHandle {
        self.detect_new_source_at(kind, NEAR_DISTANCE_M)
    }

    pub fn detect_new_source_at(&mut self, kind: SourceKind, distance_m: f32) -> SourceHandle { // primitive-ok: 試験用の値
        let handle: SourceHandle = self.place(kind, LOUD, 0.0, distance_m, OWN_DEPTH_M);
        let _ = self.frame(running(0.0));
        handle
    }

    /// 北へ `distance_m`（3 次元の距離）。層の反対側は層の上（深度 40 m）に置く。探知はさせない。
    pub fn place_source_at(&mut self, kind: SourceKind, distance_m: f32, side: LayerSide) -> SourceHandle { // primitive-ok: 試験用の値
        match side {
            LayerSide::Same => self.place(kind, SILENT, 0.0, distance_m, OWN_DEPTH_M),
            LayerSide::Opposite => {
                let rise: f32 = OWN_DEPTH_M - OPPOSITE_DEPTH_M; // primitive-ok: 試験用の値
                let flat: f32 = (distance_m.powi(2) - rise.powi(2)).max(0.0).sqrt(); // primitive-ok: 試験用の値
                self.place(kind, SILENT, 0.0, flat, OPPOSITE_DEPTH_M)
            }
        }
    }

    pub fn active_echo_candidates(&mut self) -> Vec<SourceHandle> {
        active_echo_candidates(&mut self.world, self.own)
            .into_iter()
            .filter_map(|candidate| self.handle_of(candidate.source))
            .collect()
    }

    /// 雑音 0（パッシブで探知されない）。反響の候補になる位置に置く。
    pub fn place_candidate_at(&mut self, kind: SourceKind, distance_m: f32, bearing_deg: f32) -> SourceHandle { // primitive-ok: 試験用の値
        let radians: f32 = bearing_deg.to_radians(); // primitive-ok: 試験用の値
        self.place(kind, SILENT, distance_m * radians.sin(), distance_m * radians.cos(), OWN_DEPTH_M)
    }

    /// 対戦相手の NPC（敵潜、半角 30°・最大 1 500 m の死角）を、自艦が死角の中に入る位置に置く。
    pub fn place_own_ship_inside_npc_baffle(&mut self, distance_m: f32) { // primitive-ok: 試験用の値
        let at: Position = position(0.0, -distance_m, OWN_DEPTH_M);
        let baffle: RearBaffle = RearBaffle::new(
            BaffleHalfAngle::new(finite(NPC_BAFFLE_HALF_ANGLE_DEG)).unwrap_or_else(|_| unreachable!("test angle")),
            Distance::new(finite(NPC_BAFFLE_MAX_DISTANCE_M)).unwrap_or_else(|_| unreachable!("test distance")),
        );
        let level: NoiseLevel = noise(SILENT);
        // 南を向いた NPC から見て、自艦（北）は真後ろにいる。
        let entity: Entity = self
            .world
            .spawn((
                Listener::new(ListenerPreset::EnemySubmarine, at, Heading::wrap(finite(180.0)), Some(baffle)),
                baffle,
                SoundSource::new(SourceKind::Submarine, at, level),
                transform(0.0, -distance_m, OWN_DEPTH_M, 180.0),
            ))
            .id();
        self.placed.push(Placed { entity, noise: level });
        let _ = self.frame(running(0.0));
    }

    pub fn target_of(&self, handle: SourceHandle) -> Option<TargetId> {
        target_of(&self.world, self.entity_of(handle)?)
    }

    pub fn source_of(&self, id: TargetId) -> Option<SourceHandle> {
        self.handle_of(source_of(&self.world, id)?)
    }

    pub fn is_tracking(&self, id: TargetId) -> bool { // primitive-ok: 真偽の判定結果
        super::is_tracking(&self.world, id)
    }

    pub fn tracked_count(&self) -> usize { // primitive-ok: 試験用の値
        tracked_targets(&self.world).len()
    }

    pub fn estimate_of(&self, id: TargetId) -> Option<TargetEstimate> {
        tracked_targets(&self.world).into_iter().find(|t| t.id == id).map(|t| t.estimate)
    }

    pub fn confidence_of(&self, id: TargetId) -> Option<EstimateConfidence> {
        tracked_targets(&self.world).into_iter().find(|t| t.id == id).map(|t| t.confidence)
    }

    fn set_noise(&mut self, handle: SourceHandle, level: NoiseLevel) {
        let Some(entity) = self.entity_of(handle) else { return };
        if let Some(mut source) = self.world.get_mut::<SoundSource>(entity) {
            source.set_noise(level);
        }
    }

    pub fn lose_detection(&mut self, handle: SourceHandle) {
        let _ = self.lose_detection_with_events(handle);
    }

    pub fn lose_detection_with_events(&mut self, handle: SourceHandle) -> Vec<SonarEvent> {
        self.set_noise(handle, noise(SILENT));
        self.frame(running(0.0))
    }

    pub fn redetect(&mut self, handle: SourceHandle) {
        if let Some(level) = self.placed.get(handle.0).map(|p| p.noise) {
            self.set_noise(handle, level);
        }
        let _ = self.frame(running(0.0));
    }

    pub fn remove_source(&mut self, handle: SourceHandle) {
        if let Some(entity) = self.entity_of(handle) {
            let _ = self.world.despawn(entity);
        }
    }

    pub fn remove_own_ship(&mut self) {
        let _ = self.world.despawn(self.own);
    }

    /// 片付けの後に準備する。音源は片付けで消える（自艦は残る）。
    pub fn teardown_and_prepare(&mut self) {
        for placed in std::mem::take(&mut self.placed) {
            let _ = self.world.despawn(placed.entity);
        }
        self.torpedo = None;
        acoustics::teardown(&mut self.world);
        super::teardown(&mut self.world);
        acoustics::prepare(&mut self.world);
        prepare(&mut self.world);
    }

    fn run_until_echo(&mut self) {
        for _ in 0..ECHO_WAIT_FRAMES {
            let events: Vec<SonarEvent> = self.frame(running(FRAME_SECONDS));
            if events.iter().any(|e| matches!(e, SonarEvent::EchoReturned { .. })) {
                break;
            }
        }
    }

    /// 雑音 0 の音源に発信し、反響が戻るまで進める。
    pub fn echo_and_target(&mut self, kind: SourceKind, distance_m: f32) -> SourceHandle { // primitive-ok: 試験用の値
        let handle: SourceHandle = self.place(kind, SILENT, 0.0, distance_m, OWN_DEPTH_M);
        self.request_ping();
        self.run_until_echo();
        handle
    }

    /// 同上。パッシブでも探知される雑音。
    pub fn echo_and_target_with_passive(&mut self, kind: SourceKind, distance_m: f32) -> SourceHandle { // primitive-ok: 試験用の値
        let handle: SourceHandle = self.place(kind, LOUD, 0.0, distance_m, OWN_DEPTH_M);
        let _ = self.frame(running(0.0));
        self.request_ping();
        self.run_until_echo();
        handle
    }

    /// 自艦の東 1 500 m。針路 = 自艦への方位 + `heading_error_deg`。
    pub fn spawn_torpedo(&mut self, heading_error_deg: f32) { // primitive-ok: 試験用の値
        let handle: SourceHandle = self.place(SourceKind::Torpedo, LOUD, TORPEDO_START_EAST_M, 0.0, OWN_DEPTH_M);
        let course: f32 = (270.0 + heading_error_deg).to_radians(); // primitive-ok: 試験用の値
        if let Some(entity) = self.entity_of(handle) {
            self.torpedo = Some(Torpedo {
                entity,
                east_per_second: TORPEDO_SPEED_MPS * course.sin(),
                north_per_second: TORPEDO_SPEED_MPS * course.cos(),
            });
        }
    }
}

impl Default for SonarHarness {
    fn default() -> SonarHarness {
        SonarHarness::new()
    }
}
