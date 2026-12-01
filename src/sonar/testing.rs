//! C-07 の試験用ハーネス（feature `test-support`）。ECS の World に自艦と音源を置き、C-04 の判定と C-07 を 1 フレームずつ進める。

use bevy::prelude::*;

use super::{
    EstimateConfidence, SonarEvent, TargetEstimate, prepare, request_ping, run_sonar, source_of,
    target_of, tracked_targets,
};
use crate::acoustics::{
    self, Listener, ListenerPreset, RearBaffle, SoundSource, SourceKind, Thermocline,
    active_echo_candidates, run_detection,
};
use crate::submarine::OwnShip;
use crate::units::{
    BaffleHalfAngle, Bearing, Count, Depth, Detection, Distance, Finite, FrameDeltaSeconds,
    Heading, HeadingDelta, HorizontalPosition, ItemIndex, LayerStrength, MetersPerSecond,
    MissionClock, NoiseLevel, Position, TargetId,
};

const OWN_DEPTH: Depth = Depth::from_const(100.0);
const LAYER_DEPTH: Depth = Depth::from_const(60.0);
const OPPOSITE_DEPTH: Depth = Depth::from_const(40.0);
const NEAR_DISTANCE: Distance = Distance::from_const(500.0);
const NPC_BAFFLE_HALF_ANGLE: BaffleHalfAngle = BaffleHalfAngle::from_const(30.0);
const NPC_BAFFLE_MAX_DISTANCE: Distance = Distance::from_const(1500.0);
const TORPEDO_START: HorizontalPosition = HorizontalPosition::from_const(1500.0, 0.0);
const TORPEDO_SPEED: MetersPerSecond = MetersPerSecond::from_const(20.0);
const LOUD: NoiseLevel = NoiseLevel::from_const(1.0);
const SILENT: NoiseLevel = NoiseLevel::from_const(0.0);
const ECHO_WAIT_FRAMES: Count = Count::from_const(100);
const FRAME_SECONDS: FrameDeltaSeconds = FrameDeltaSeconds::from_const(0.1);

/// 層の同じ側 / 反対側。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerSide {
    Same,
    Opposite,
}

struct Placed {
    entity: Entity,
    noise: NoiseLevel,
}

struct Torpedo {
    entity: Entity,
    speed: MetersPerSecond,
    course: Heading,
}

pub struct SonarHarness {
    world: World,
    own: Entity,
    placed: Vec<Placed>,
    torpedo: Option<Torpedo>,
}

/// 北へ `north` の位置（東は 0）。深度は `depth`。
fn due_north(north: Distance, depth: Depth) -> Position {
    Position::new(
        HorizontalPosition::new(Finite::from_const(0.0), Finite::or_zero(north.get())),
        depth,
    )
}

fn transform(at: Position, heading: Heading) -> Transform {
    let horizontal = at.horizontal();
    Transform::from_xyz(
        horizontal.east().get(),
        -at.depth().get(),
        -horizontal.north().get(),
    )
    .with_rotation(Quat::from_rotation_y(-heading.get().to_radians()))
}

fn running(delta: FrameDeltaSeconds) -> MissionClock {
    MissionClock::Running(delta)
}

impl SonarHarness {
    /// 自艦は原点・深度 100 m、自艦の聞き手（OwnSonar）を持つ。層は無い。
    pub fn new() -> SonarHarness {
        let mut world: World = World::new();
        acoustics::prepare(&mut world);
        prepare(&mut world);
        let at: Position = Position::new(HorizontalPosition::from_const(0.0, 0.0), OWN_DEPTH);
        let own: Entity = world
            .spawn((
                OwnShip,
                Listener::new(ListenerPreset::OwnSonar, at, Heading::from_const(0.0), None),
                SoundSource::new(SourceKind::Submarine, at, SILENT),
                transform(at, Heading::from_const(0.0)),
            ))
            .id();
        SonarHarness {
            world,
            own,
            placed: Vec::new(),
            torpedo: None,
        }
    }

    /// 深度 60 m に、強さ `strength` の層を置く。自艦（深度 100 m）は層の下にいる。
    pub fn new_with_thermocline(strength: LayerStrength) -> SonarHarness {
        let mut h: SonarHarness = SonarHarness::new();
        let layer: Thermocline = Thermocline::new(LAYER_DEPTH, strength);
        h.world
            .insert_resource(acoustics::HeldThermocline(Some(layer)));
        h
    }

    fn place(&mut self, kind: SourceKind, level: NoiseLevel, at: Position) -> ItemIndex {
        let entity: Entity = self
            .world
            .spawn((
                SoundSource::new(kind, at, level),
                transform(at, Heading::from_const(0.0)),
            ))
            .id();
        self.placed.push(Placed {
            entity,
            noise: level,
        });
        ItemIndex::new(self.placed.len() - 1)
    }

    fn handle_of(&self, entity: Entity) -> Option<ItemIndex> {
        self.placed
            .iter()
            .position(|p| p.entity == entity)
            .map(ItemIndex::new)
    }

    fn entity_of(&self, handle: ItemIndex) -> Option<Entity> {
        self.placed.get(handle.get()).map(|p| p.entity)
    }

    fn frame(&mut self, clock: MissionClock) -> Vec<SonarEvent> {
        if let (Some(torpedo), MissionClock::Running(delta)) = (&self.torpedo, clock)
            && let Some(mut at) = self.world.get_mut::<Transform>(torpedo.entity)
        {
            let radians = torpedo.course.get().to_radians();
            at.translation.x += torpedo.speed.get() * radians.sin() * delta.get();
            at.translation.z -= torpedo.speed.get() * radians.cos() * delta.get();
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
    pub fn detect_new_source(&mut self, kind: SourceKind) -> ItemIndex {
        self.detect_new_source_at(kind, NEAR_DISTANCE)
    }

    pub fn detect_new_source_at(&mut self, kind: SourceKind, distance: Distance) -> ItemIndex {
        let handle: ItemIndex = self.place(kind, LOUD, due_north(distance, OWN_DEPTH));
        let _ = self.frame(running(FrameDeltaSeconds::ZERO));
        handle
    }

    /// 北へ `distance`（3 次元の距離）。層の反対側は層の上（深度 40 m）に置く。探知はさせない。
    pub fn place_source_at(
        &mut self,
        kind: SourceKind,
        distance: Distance,
        side: LayerSide,
    ) -> ItemIndex {
        match side {
            LayerSide::Same => self.place(kind, SILENT, due_north(distance, OWN_DEPTH)),
            LayerSide::Opposite => {
                let rise = OWN_DEPTH.get() - OPPOSITE_DEPTH.get();
                let flat = Distance::saturating(Finite::or_zero(
                    (distance.get().powi(2) - rise.powi(2)).max(0.0).sqrt(),
                ));
                self.place(kind, SILENT, due_north(flat, OPPOSITE_DEPTH))
            }
        }
    }

    pub fn active_echo_candidates(&mut self) -> Vec<ItemIndex> {
        active_echo_candidates(&mut self.world, self.own)
            .into_iter()
            .filter_map(|candidate| self.handle_of(candidate.source))
            .collect()
    }

    /// 雑音 0（パッシブで探知されない）。反響の候補になる位置に置く。
    pub fn place_candidate_at(
        &mut self,
        kind: SourceKind,
        distance: Distance,
        bearing: Bearing,
    ) -> ItemIndex {
        let radians = bearing.get().to_radians();
        let at = Position::new(
            HorizontalPosition::new(
                Finite::or_zero(distance.get() * radians.sin()),
                Finite::or_zero(distance.get() * radians.cos()),
            ),
            OWN_DEPTH,
        );
        self.place(kind, SILENT, at)
    }

    /// 対戦相手の NPC（敵潜、半角 30°・最大 1 500 m の死角）を、自艦が死角の中に入る位置に置く。
    pub fn place_own_ship_inside_npc_baffle(&mut self, distance: Distance) {
        let at: Position = Position::new(
            HorizontalPosition::new(Finite::from_const(0.0), Finite::or_zero(-distance.get())),
            OWN_DEPTH,
        );
        let baffle: RearBaffle = RearBaffle::new(NPC_BAFFLE_HALF_ANGLE, NPC_BAFFLE_MAX_DISTANCE);
        // 南を向いた NPC から見て、自艦（北）は真後ろにいる。
        let entity: Entity = self
            .world
            .spawn((
                Listener::new(
                    ListenerPreset::EnemySubmarine,
                    at,
                    Heading::from_const(180.0),
                    Some(baffle),
                ),
                baffle,
                SoundSource::new(SourceKind::Submarine, at, SILENT),
                transform(at, Heading::from_const(180.0)),
            ))
            .id();
        self.placed.push(Placed {
            entity,
            noise: SILENT,
        });
        let _ = self.frame(running(FrameDeltaSeconds::ZERO));
    }

    pub fn target_of(&self, handle: ItemIndex) -> Option<TargetId> {
        target_of(&self.world, self.entity_of(handle)?)
    }

    pub fn source_of(&self, id: TargetId) -> Option<ItemIndex> {
        self.handle_of(source_of(&self.world, id)?)
    }

    pub fn is_tracking(&self, id: TargetId) -> Detection {
        super::is_tracking(&self.world, id)
    }

    pub fn tracked_count(&self) -> Count {
        Count::of_len(tracked_targets(&self.world).len())
    }

    pub fn estimate_of(&self, id: TargetId) -> Option<TargetEstimate> {
        tracked_targets(&self.world)
            .into_iter()
            .find(|t| t.id == id)
            .map(|t| t.estimate)
    }

    pub fn confidence_of(&self, id: TargetId) -> Option<EstimateConfidence> {
        tracked_targets(&self.world)
            .into_iter()
            .find(|t| t.id == id)
            .map(|t| t.confidence)
    }

    fn set_noise(&mut self, handle: ItemIndex, level: NoiseLevel) {
        let Some(entity) = self.entity_of(handle) else {
            return;
        };
        if let Some(mut source) = self.world.get_mut::<SoundSource>(entity) {
            source.set_noise(level);
        }
    }

    pub fn lose_detection(&mut self, handle: ItemIndex) {
        let _ = self.lose_detection_with_events(handle);
    }

    pub fn lose_detection_with_events(&mut self, handle: ItemIndex) -> Vec<SonarEvent> {
        self.set_noise(handle, SILENT);
        self.frame(running(FrameDeltaSeconds::ZERO))
    }

    pub fn redetect(&mut self, handle: ItemIndex) {
        if let Some(level) = self.placed.get(handle.get()).map(|p| p.noise) {
            self.set_noise(handle, level);
        }
        let _ = self.frame(running(FrameDeltaSeconds::ZERO));
    }

    pub fn remove_source(&mut self, handle: ItemIndex) {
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
        for _ in 0..ECHO_WAIT_FRAMES.get() {
            let events: Vec<SonarEvent> = self.frame(running(FRAME_SECONDS));
            if events
                .iter()
                .any(|e| matches!(e, SonarEvent::EchoReturned { .. }))
            {
                break;
            }
        }
    }

    /// 雑音 0 の音源に発信し、反響が戻るまで進める。
    pub fn echo_and_target(&mut self, kind: SourceKind, distance: Distance) -> ItemIndex {
        let handle: ItemIndex = self.place(kind, SILENT, due_north(distance, OWN_DEPTH));
        self.request_ping();
        self.run_until_echo();
        handle
    }

    /// 同上。パッシブでも探知される雑音。
    pub fn echo_and_target_with_passive(
        &mut self,
        kind: SourceKind,
        distance: Distance,
    ) -> ItemIndex {
        let handle: ItemIndex = self.place(kind, LOUD, due_north(distance, OWN_DEPTH));
        let _ = self.frame(running(FrameDeltaSeconds::ZERO));
        self.request_ping();
        self.run_until_echo();
        handle
    }

    /// 自艦の東 1 500 m。針路 = 自艦への方位 + `heading_error`。
    pub fn spawn_torpedo(&mut self, heading_error: HeadingDelta) {
        let handle: ItemIndex = self.place(
            SourceKind::Torpedo,
            LOUD,
            Position::new(TORPEDO_START, OWN_DEPTH),
        );
        let course: Heading = Heading::wrap(Finite::or_zero(270.0 + heading_error.get()));
        if let Some(entity) = self.entity_of(handle) {
            self.torpedo = Some(Torpedo {
                entity,
                speed: TORPEDO_SPEED,
                course,
            });
        }
    }
}

impl Default for SonarHarness {
    fn default() -> SonarHarness {
        SonarHarness::new()
    }
}
