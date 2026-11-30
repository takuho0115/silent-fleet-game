//! C-04 の試験用ハーネス（feature `test-support`）。ECS の World に聞き手と音源を置き、S-01 を 1 フレームずつ進める。

use bevy::prelude::*;

use super::{
    DetectionBreakdown, DetectionEvent, EchoCandidate, HeldThermocline, Listener, ListenerPreset, RearBaffle,
    SoundSource, SourceKind, Thermocline, active_echo_candidates, breakdown, prepare, run_detection, teardown,
};
use crate::ocean::LayerStrength;
use crate::units::{Depth, Distance, Finite, Heading, MissionClock, NoiseLevel, Position};
use super::BaffleHalfAngle;

const LISTENER_DEPTH_M: f32 = 100.0; // primitive-ok: 試験用の値
const ENEMY_BAFFLE_HALF_ANGLE_DEG: f32 = 30.0; // primitive-ok: 試験用の値
const ENEMY_BAFFLE_MAX_DISTANCE_M: f32 = 1500.0; // primitive-ok: 試験用の値

pub struct DetectionHarness {
    world: World,
    listener: Entity,
    source: Entity,
}

fn finite(raw: f32) -> Finite { // primitive-ok: 試験用の値
    Finite::new(raw).unwrap_or_else(|_| unreachable!("test inputs are finite"))
}

fn origin() -> Position {
    Position::new(
        crate::units::HorizontalPosition::new(finite(0.0), finite(0.0)),
        Depth::new(finite(LISTENER_DEPTH_M)).unwrap_or_else(|_| unreachable!()),
    )
}

fn transform_at(at: Position) -> Transform {
    Transform::from_xyz(at.horizontal().east().get(), -at.depth().get(), -at.horizontal().north().get())
}

fn enemy_baffle() -> RearBaffle {
    RearBaffle::new(
        BaffleHalfAngle::new(finite(ENEMY_BAFFLE_HALF_ANGLE_DEG)).unwrap_or_else(|_| unreachable!()),
        Distance::new(finite(ENEMY_BAFFLE_MAX_DISTANCE_M)).unwrap_or_else(|_| unreachable!()),
    )
}

fn listener_component(preset: ListenerPreset, rear: Option<RearBaffle>) -> Listener {
    Listener::new(preset, origin(), Heading::wrap(finite(0.0)), rear)
}

impl DetectionHarness {
    pub fn empty() -> DetectionHarness {
        let mut world: World = World::new();
        prepare(&mut world);
        DetectionHarness { world, listener: Entity::PLACEHOLDER, source: Entity::PLACEHOLDER }
    }

    fn with_pair(listener: (Listener, Option<Transform>), source: (SoundSource, Transform)) -> DetectionHarness {
        let mut h: DetectionHarness = DetectionHarness::empty();
        let mut listener_entity = h.world.spawn(listener.0);
        if let Some(transform) = listener.1 {
            listener_entity.insert(transform);
        }
        h.listener = listener_entity.id();
        h.source = h.world.spawn((source.0, source.1)).id();
        h
    }

    /// 自艦の聞き手が音源 1 つを聞く。
    pub fn own_listens(source_at: Position, source_noise: NoiseLevel) -> DetectionHarness {
        let source: SoundSource = SoundSource::new(SourceKind::Submarine, source_at, source_noise);
        DetectionHarness::with_pair(
            (listener_component(ListenerPreset::OwnSonar, None), Some(transform_at(origin()))),
            (source, transform_at(source_at)),
        )
    }

    /// 敵潜の聞き手（死角つき）が自艦を聞く。
    pub fn enemy_listens_to_own(own_at: Position, own_noise: NoiseLevel) -> DetectionHarness {
        let source: SoundSource = SoundSource::new(SourceKind::Submarine, own_at, own_noise);
        DetectionHarness::with_pair(
            (listener_component(ListenerPreset::EnemySubmarine, Some(enemy_baffle())), Some(transform_at(origin()))),
            (source, transform_at(own_at)),
        )
    }

    /// 自艦のソナーの聞き手を原点・深度 100 m に置き、音源 1 つを `at` に置く。
    pub fn active_probe(kind: SourceKind, at: Position, thermo: Option<(f32, f32)>) -> DetectionHarness { // primitive-ok: 試験用の値
        let noise: NoiseLevel = NoiseLevel::saturating(finite(1.0));
        let mut h: DetectionHarness = DetectionHarness::with_pair(
            (listener_component(ListenerPreset::OwnSonar, None), Some(transform_at(origin()))),
            (SoundSource::new(kind, at, noise), transform_at(at)),
        );
        let layer: Option<Thermocline> = thermo.and_then(|(depth, strength)| {
            Some(Thermocline::new(Depth::new(Finite::new(depth).ok()?).ok()?, LayerStrength::new(Finite::new(strength).ok()?)?))
        });
        h.world.insert_resource(HeldThermocline(layer));
        h
    }

    pub fn with_listener_missing_component() -> DetectionHarness {
        let at: Position = origin();
        let source: SoundSource = SoundSource::new(SourceKind::Submarine, at, NoiseLevel::saturating(finite(1.0)));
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
                SoundSource::new(SourceKind::Submarine, at, NoiseLevel::saturating(finite(1.0))),
                transform_at(at),
            ))
            .id();
        h.listener = entity;
        h.source = entity;
        h
    }

    pub fn step(&mut self, clock: MissionClock) -> Vec<DetectionEvent> {
        run_detection(&mut self.world, clock)
    }

    pub fn listener(&self) -> Entity {
        self.listener
    }

    pub fn source(&self) -> Entity {
        self.source
    }

    pub fn set_source_position(&mut self, at: Position) {
        if let Some(mut transform) = self.world.get_mut::<Transform>(self.source) {
            *transform = transform_at(at);
        }
    }

    /// 音響カモフラージュの陰になる雑音源（民間船）を足す。
    pub fn add_masker(&mut self, at: Position, noise: NoiseLevel) {
        self.world.spawn((SoundSource::new(SourceKind::MerchantShip, at, noise), transform_at(at), TestMasker));
    }

    pub fn remove_masker(&mut self) {
        let maskers: Vec<Entity> = self.world.query_filtered::<Entity, With<TestMasker>>().iter(&self.world).collect();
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
