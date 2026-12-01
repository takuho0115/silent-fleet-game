//! C-04 の試験用ハーネス（feature `test-support`）。ECS の World に聞き手と音源を置き、S-01 を 1 フレームずつ進める。

use bevy::prelude::*;

use super::{
    BaffleHalfAngle, DetectionBreakdown, DetectionFact, DetectionReceiver, EchoCandidate,
    HeldThermocline, Listener, ListenerPreset, RearBaffle, SoundSource, SourceDetected,
    SourceEnteredBaffle, SourceKind, SourceLeftBaffle, SourceLost, SourceMasked, SourceUnmasked,
    Thermocline, active_echo_candidates, breakdown, prepare, run_detection, teardown,
};
use crate::units::{
    Bearing, Depth, Distance, Finite, Heading, HorizontalPosition, MissionClock, NoiseLevel,
    Position,
};

/// 試験用に、出来事を場合ごとの値として取り出した記録。`step` が返す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordedDetection {
    Detected {
        listener: Entity,
        source: Entity,
        bearing: Bearing,
    },
    Lost {
        listener: Entity,
        source: Entity,
    },
    EnteredBaffle {
        listener: Entity,
        source: Entity,
    },
    LeftBaffle {
        listener: Entity,
        source: Entity,
    },
    Masked {
        listener: Entity,
        source: Entity,
    },
    Unmasked {
        listener: Entity,
        source: Entity,
    },
}

/// 場合ごとのメソッドが、取り出した値を 1 件ずつ足す。
#[derive(Default)]
struct Recorder {
    out: Vec<RecordedDetection>,
}

impl DetectionReceiver for Recorder {
    fn source_detected(&mut self, event: &SourceDetected) {
        self.out.push(RecordedDetection::Detected {
            listener: event.listener,
            source: event.source,
            bearing: event.bearing,
        });
    }

    fn source_lost(&mut self, event: &SourceLost) {
        self.out.push(RecordedDetection::Lost {
            listener: event.listener,
            source: event.source,
        });
    }

    fn source_entered_baffle(&mut self, event: &SourceEnteredBaffle) {
        self.out.push(RecordedDetection::EnteredBaffle {
            listener: event.listener,
            source: event.source,
        });
    }

    fn source_left_baffle(&mut self, event: &SourceLeftBaffle) {
        self.out.push(RecordedDetection::LeftBaffle {
            listener: event.listener,
            source: event.source,
        });
    }

    fn source_masked(&mut self, event: &SourceMasked) {
        self.out.push(RecordedDetection::Masked {
            listener: event.listener,
            source: event.source,
        });
    }

    fn source_unmasked(&mut self, event: &SourceUnmasked) {
        self.out.push(RecordedDetection::Unmasked {
            listener: event.listener,
            source: event.source,
        });
    }
}

/// 出した順のまま、出来事を場合ごとの記録にする。
pub fn record(events: &[Box<dyn DetectionFact>]) -> Vec<RecordedDetection> {
    let mut recorder = Recorder::default();
    events.iter().for_each(|event| event.deliver(&mut recorder));
    recorder.out
}

const LISTENER_DEPTH: Depth = Depth::from_const(100.0);
const ENEMY_BAFFLE_HALF_ANGLE: BaffleHalfAngle = BaffleHalfAngle::from_const(30.0);
const ENEMY_BAFFLE_MAX_DISTANCE: Distance = Distance::from_const(1500.0);

pub struct DetectionHarness {
    world: World,
    listener: Entity,
    source: Entity,
}

fn origin() -> Position {
    Position::new(HorizontalPosition::from_const(0.0, 0.0), LISTENER_DEPTH)
}

fn transform_at(at: Position) -> Transform {
    Transform::from_xyz(
        at.horizontal().east().get(),
        -at.depth().get(),
        -at.horizontal().north().get(),
    )
}

fn enemy_baffle() -> RearBaffle {
    RearBaffle::new(ENEMY_BAFFLE_HALF_ANGLE, ENEMY_BAFFLE_MAX_DISTANCE)
}

fn listener_component(preset: ListenerPreset, rear: Option<RearBaffle>) -> Listener {
    Listener::new(
        preset,
        origin(),
        Heading::wrap(Finite::from_const(0.0)),
        rear,
    )
}

impl DetectionHarness {
    pub fn empty() -> DetectionHarness {
        let mut world: World = World::new();
        prepare(&mut world);
        DetectionHarness {
            world,
            listener: Entity::PLACEHOLDER,
            source: Entity::PLACEHOLDER,
        }
    }

    fn with_pair(
        listener: (Listener, Option<Transform>),
        source: (SoundSource, Transform),
    ) -> DetectionHarness {
        let mut h: DetectionHarness = DetectionHarness::empty();
        let mut listener_entity = h.world.spawn(listener.0);
        listener.1.into_iter().for_each(|transform| {
            listener_entity.insert(transform);
        });
        h.listener = listener_entity.id();
        h.source = h.world.spawn((source.0, source.1)).id();
        h
    }

    /// 自艦の聞き手が音源 1 つを聞く。
    pub fn own_listens(source_at: Position, source_noise: NoiseLevel) -> DetectionHarness {
        let source: SoundSource = SoundSource::new(SourceKind::Submarine, source_at, source_noise);
        DetectionHarness::with_pair(
            (
                listener_component(ListenerPreset::OwnSonar, None),
                Some(transform_at(origin())),
            ),
            (source, transform_at(source_at)),
        )
    }

    /// 敵潜の聞き手（死角つき）が自艦を聞く。
    pub fn enemy_listens_to_own(own_at: Position, own_noise: NoiseLevel) -> DetectionHarness {
        let source: SoundSource = SoundSource::new(SourceKind::Submarine, own_at, own_noise);
        DetectionHarness::with_pair(
            (
                listener_component(ListenerPreset::EnemySubmarine, Some(enemy_baffle())),
                Some(transform_at(origin())),
            ),
            (source, transform_at(own_at)),
        )
    }

    /// 自艦のソナーの聞き手を原点・深度 100 m に置き、音源 1 つを `at` に置く。層は `thermo`（無ければ `None`）。
    pub fn active_probe(
        kind: SourceKind,
        at: Position,
        thermo: Option<Thermocline>,
    ) -> DetectionHarness {
        let noise: NoiseLevel = NoiseLevel::from_const(1.0);
        let mut h: DetectionHarness = DetectionHarness::with_pair(
            (
                listener_component(ListenerPreset::OwnSonar, None),
                Some(transform_at(origin())),
            ),
            (SoundSource::new(kind, at, noise), transform_at(at)),
        );
        h.world.insert_resource(HeldThermocline(thermo));
        h
    }

    pub fn with_listener_missing_component() -> DetectionHarness {
        let at: Position = origin();
        let source: SoundSource =
            SoundSource::new(SourceKind::Submarine, at, NoiseLevel::from_const(1.0));
        DetectionHarness::with_pair(
            (listener_component(ListenerPreset::OwnSonar, None), None),
            (source, transform_at(at)),
        )
    }

    /// 聞き手と音源が同じ実体の 1 つだけ。
    pub fn own_listener_with_own_source_only() -> DetectionHarness {
        let mut h: DetectionHarness = DetectionHarness::empty();
        let at: Position = origin();
        let entity: Entity = h
            .world
            .spawn((
                listener_component(ListenerPreset::OwnSonar, None),
                SoundSource::new(SourceKind::Submarine, at, NoiseLevel::from_const(1.0)),
                transform_at(at),
            ))
            .id();
        h.listener = entity;
        h.source = entity;
        h
    }

    pub fn step(&mut self, clock: MissionClock) -> Vec<RecordedDetection> {
        record(&run_detection(&mut self.world, clock))
    }

    pub fn listener(&self) -> Entity {
        self.listener
    }

    pub fn source(&self) -> Entity {
        self.source
    }

    pub fn set_source_position(&mut self, at: Position) {
        self.world
            .get_mut::<Transform>(self.source)
            .into_iter()
            .for_each(|mut transform| *transform = transform_at(at));
    }

    /// 音響カモフラージュの陰になる雑音源（民間船）を足す。
    pub fn add_masker(&mut self, at: Position, noise: NoiseLevel) {
        self.world.spawn((
            SoundSource::new(SourceKind::MerchantShip, at, noise),
            transform_at(at),
            TestMasker,
        ));
    }

    pub fn remove_masker(&mut self) {
        let maskers: Vec<Entity> = self
            .world
            .query_filtered::<Entity, With<TestMasker>>()
            .iter(&self.world)
            .collect();
        for entity in maskers {
            self.world.despawn(entity);
        }
    }

    pub fn breakdown(&self) -> Option<DetectionBreakdown> {
        breakdown(&self.world, self.listener, self.source)
    }

    pub fn echo_candidates(&mut self) -> Vec<EchoCandidate> {
        active_echo_candidates(&mut self.world, self.listener)
    }

    pub fn echo_candidates_of_missing_listener(&mut self) -> Vec<EchoCandidate> {
        active_echo_candidates(&mut self.world, Entity::PLACEHOLDER)
    }

    pub fn teardown_and_prepare(&mut self) {
        teardown(&mut self.world);
        prepare(&mut self.world);
    }
}

#[derive(Component)]
struct TestMasker;
