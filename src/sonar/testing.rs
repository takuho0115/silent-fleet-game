//! C-07 の試験用ハーネス（feature `test-support`）。ECS の World に自艦と音源を置き、C-04 の判定と C-07 を 1 フレームずつ進める。

use bevy::prelude::*;

use super::{
    EchoReturned, EstimateConfidence, EstimateUpdated, PingEmitted, RearIlluminationJudged,
    SonarFact, SonarReceiver, TargetAcquired, TargetEstimate, TargetKind, TargetLost,
    TorpedoInbound, prepare, request_ping, run_sonar, source_of, target_of, tracked_targets,
};
use crate::acoustics::{
    self, Listener, ListenerPreset, RearBaffle, SoundSource, SourceKind, Thermocline,
    active_echo_candidates, run_detection,
};
use crate::submarine::OwnShip;
use crate::units::{
    BaffleHalfAngle, Bearing, Count, Depth, Detection, Distance, EstimatedPosition, Finite,
    FrameDeltaSeconds, Heading, HeadingDelta, HorizontalPosition, ItemIndex, LayerStrength,
    MetersPerSecond, MissionClock, NoiseLevel, Position, TargetId,
};

const OWN_DEPTH: Depth = Depth::from_const(100.0);
const LAYER_DEPTH: Depth = Depth::from_const(60.0);
const OPPOSITE_DEPTH: Depth = Depth::from_const(40.0);

/// 層の側ごとの、音源の水平距離と深度。宣言順（`Same`、`Opposite`）の添字で引く。
const LAYER_PLACEMENT: [fn(Distance) -> (Distance, Depth); 2] = [
    |distance| (distance, OWN_DEPTH),
    |distance| {
        let rise = OWN_DEPTH.get() - OPPOSITE_DEPTH.get();
        let flat = Distance::saturating(Finite::or_zero(
            (distance.get().powi(2) - rise.powi(2)).max(0.0).sqrt(),
        ));
        (flat, OPPOSITE_DEPTH)
    },
];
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

/// 試験用に、出来事を場合ごとの値として取り出した記録。`step` などが返す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordedSonar {
    TargetAcquired {
        target: TargetId,
        bearing: Bearing,
        kind: TargetKind,
    },
    TargetLost {
        target: TargetId,
        position: Option<EstimatedPosition>,
    },
    TorpedoInbound {
        bearing: Bearing,
    },
    EstimateUpdated {
        target: TargetId,
    },
    PingEmitted,
    EchoReturned {
        target: TargetId,
        bearing: Bearing,
        distance: Distance,
    },
    RearIlluminationJudged {
        target: TargetId,
    },
}

/// 場合ごとのメソッドが、取り出した値を 1 件ずつ足す。
#[derive(Default)]
struct SonarRecorder {
    out: Vec<RecordedSonar>,
}

impl SonarReceiver for SonarRecorder {
    fn target_acquired(&mut self, event: &TargetAcquired) {
        self.out.push(RecordedSonar::TargetAcquired {
            target: event.target,
            bearing: event.bearing,
            kind: event.kind,
        });
    }

    fn target_lost(&mut self, event: &TargetLost) {
        self.out.push(RecordedSonar::TargetLost {
            target: event.target,
            position: event.position,
        });
    }

    fn torpedo_inbound(&mut self, event: &TorpedoInbound) {
        self.out.push(RecordedSonar::TorpedoInbound {
            bearing: event.bearing,
        });
    }

    fn estimate_updated(&mut self, event: &EstimateUpdated) {
        self.out.push(RecordedSonar::EstimateUpdated {
            target: event.target,
        });
    }

    fn ping_emitted(&mut self, _event: &PingEmitted) {
        self.out.push(RecordedSonar::PingEmitted);
    }

    fn echo_returned(&mut self, event: &EchoReturned) {
        self.out.push(RecordedSonar::EchoReturned {
            target: event.target,
            bearing: event.bearing,
            distance: event.distance,
        });
    }

    fn rear_illumination_judged(&mut self, event: &RearIlluminationJudged) {
        self.out.push(RecordedSonar::RearIlluminationJudged {
            target: event.target,
        });
    }
}

/// 反響が戻ったかを見る受け手。戻っていれば `Some` にする。
#[derive(Default)]
struct EchoSeen {
    seen: Option<()>,
}

impl SonarReceiver for EchoSeen {
    fn target_acquired(&mut self, _event: &TargetAcquired) {}

    fn target_lost(&mut self, _event: &TargetLost) {}

    fn torpedo_inbound(&mut self, _event: &TorpedoInbound) {}

    fn estimate_updated(&mut self, _event: &EstimateUpdated) {}

    fn ping_emitted(&mut self, _event: &PingEmitted) {}

    fn echo_returned(&mut self, _event: &EchoReturned) {
        self.seen = Some(());
    }

    fn rear_illumination_judged(&mut self, _event: &RearIlluminationJudged) {}
}

/// 出した順のまま、出来事を場合ごとの記録にする。
pub fn record_sonar(events: &[Box<dyn SonarFact>]) -> Vec<RecordedSonar> {
    let mut recorder = SonarRecorder::default();
    events.iter().for_each(|event| event.deliver(&mut recorder));
    recorder.out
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
    MissionClock::with_delta(delta)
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

    fn frame(&mut self, clock: MissionClock) -> Vec<RecordedSonar> {
        record_sonar(&self.frame_facts(clock))
    }

    fn frame_facts(&mut self, clock: MissionClock) -> Vec<Box<dyn SonarFact>> {
        let moved = self
            .torpedo
            .as_ref()
            .zip(clock.running())
            .and_then(|(torpedo, delta)| {
                self.world
                    .get_mut::<Transform>(torpedo.entity)
                    .map(|at| (at, torpedo, delta))
            });
        moved.into_iter().for_each(|(mut at, torpedo, delta)| {
            let radians = torpedo.course.get().to_radians();
            at.translation.x += torpedo.speed.get() * radians.sin() * delta.get();
            at.translation.z -= torpedo.speed.get() * radians.cos() * delta.get();
        });
        let detections = run_detection(&mut self.world, clock);
        run_sonar(&mut self.world, clock, &detections)
    }

    pub fn step(&mut self, clock: MissionClock) -> Vec<RecordedSonar> {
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
        let (flat, depth): (Distance, Depth) = LAYER_PLACEMENT[side as usize](distance);
        self.place(kind, SILENT, due_north(flat, depth))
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
        self.entity_of(handle).into_iter().for_each(|entity| {
            self.world
                .get_mut::<SoundSource>(entity)
                .into_iter()
                .for_each(|mut source| source.set_noise(level));
        });
    }

    pub fn lose_detection(&mut self, handle: ItemIndex) {
        let _ = self.lose_detection_with_events(handle);
    }

    pub fn lose_detection_with_events(&mut self, handle: ItemIndex) -> Vec<RecordedSonar> {
        self.set_noise(handle, SILENT);
        self.frame(running(FrameDeltaSeconds::ZERO))
    }

    pub fn redetect(&mut self, handle: ItemIndex) {
        self.placed
            .get(handle.get())
            .map(|p| p.noise)
            .into_iter()
            .for_each(|level| self.set_noise(handle, level));
        let _ = self.frame(running(FrameDeltaSeconds::ZERO));
    }

    pub fn remove_source(&mut self, handle: ItemIndex) {
        self.entity_of(handle).into_iter().for_each(|entity| {
            let _ = self.world.despawn(entity);
        });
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
        let _ = (0..ECHO_WAIT_FRAMES.get()).find(|_| {
            let facts = self.frame_facts(running(FRAME_SECONDS));
            let mut echo = EchoSeen::default();
            facts.iter().for_each(|fact| fact.deliver(&mut echo));
            echo.seen.is_some()
        });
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
        self.entity_of(handle).into_iter().for_each(|entity| {
            self.torpedo = Some(Torpedo {
                entity,
                speed: TORPEDO_SPEED,
                course,
            });
        });
    }
}

impl Default for SonarHarness {
    fn default() -> SonarHarness {
        SonarHarness::new()
    }
}
