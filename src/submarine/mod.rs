//! C-05 自艦。下令の受付、自動操艦、到達判定、静粛航行、位置と速度の進め方、接触の出来事を持つ。
//!
//! 位置・速度を積分するのは C-05 で、物理エンジンは接触の検出だけに使う。時間は `MissionClock` から受け取り、
//! 止まっている間は何も進めない（C-05 は C-11 を知らない）。出典: `docs/detailed-design/ownship.md`。
//! 見た目の艦体（`model.rs`）は描画側の担当で、ここでは宣言しない。

pub mod arrival;
pub mod control;
pub mod model;
mod state;
#[cfg(feature = "test-support")]
pub mod testing;

use bevy::log::error;
use bevy::prelude::*;
use bevy_rapier3d::prelude::{
    ActiveCollisionTypes, ActiveEvents, Collider, CollisionEvent, RigidBody,
};

use crate::acoustics::{Listener, ListenerPreset, SoundSource, SourceKind};
use crate::ocean::OceanEnvironment;
use crate::scenario::{Current, OwnStart};
use crate::units::{Count, Depth, HorizontalPosition, HullLength, MissionClock, Presence, Speed};
use control::{
    ContactSpeed, CrossingDirection, DepthOrder, HoldCause, NavigationMode, RangeAdjustment,
    SilentSwitch, SpeedOrder, StepDirection, TargetItem, TargetValue,
};
pub use state::OwnShipState;

use crate::units::Distance;

/// 艦体の全長。接触の衝突形状に使う。
const HULL_LENGTH: HullLength = HullLength::from_const(110.0);
/// 艦体の半径。
const HULL_RADIUS: Distance = Distance::from_const(5.0);

/// 「自艦である」印。C-10 や C-14 などが自艦を見分ける。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnShip;

/// 受け付ける要求（OS-REQ-01〜05）。送るのは C-12 だけで、値は C-12 が丸めた後のもの。
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum OwnShipOrder {
    Heading(crate::units::Heading, RangeAdjustment),
    Depth(DepthOrder, RangeAdjustment),
    Speed(SpeedOrder, RangeAdjustment),
    Step {
        item: TargetItem,
        direction: StepDirection,
    },
    Silent(SilentSwitch),
}

/// 出す出来事（OS-EV-01〜07）。文言は C-13 が作る。
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum OwnShipEvent {
    TargetUpdated {
        item: TargetItem,
        new_target: TargetValue,
        current: TargetValue,
        adjustment: RangeAdjustment,
    },
    SilentSpeedLimited {
        requested: SpeedOrder,
        limit: Speed,
    },
    DepthTargetHeld {
        requested: DepthOrder,
        held: Depth,
        cause: HoldCause,
    },
    ModeChanged(NavigationMode),
    Arrived {
        item: TargetItem,
        value: TargetValue,
    },
    ThermoclineCrossed {
        direction: CrossingDirection,
    },
    Contacted {
        other: Entity,
        speed: ContactSpeed,
    },
}

/// C-03 から位置で引いた値。引けない値は `None`（SE-11: その作用を飛ばして続ける）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SeaSample {
    pub seabed: Option<Depth>,
    pub ice_underside: Option<Depth>,
    pub current: Option<Current>,
    pub thermocline: Option<Depth>,
}

/// 海洋環境から位置の値を引く。
pub fn sample_ocean(ocean: &OceanEnvironment, at: HorizontalPosition) -> SeaSample {
    SeaSample {
        seabed: Some(ocean.seabed_depth(at)),
        ice_underside: ocean.ice_underside(at),
        current: ocean.current(at),
        thermocline: Some(ocean.thermocline().depth()),
    }
}

/// 物理エンジンが検出した、まだ出来事にしていない接触の相手。時計が `Running` のフレームだけ出来事にする。
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingContacts(Vec<Entity>);

impl PendingContacts {
    pub fn push(&mut self, other: Entity) {
        self.0.push(other);
    }

    pub fn len(&self) -> Count {
        Count::of_len(self.0.len())
    }

    /// 待ちが空かどうか。
    pub fn occupancy(&self) -> Presence {
        self.len().occupancy()
    }

    fn take(&mut self) -> Vec<Entity> {
        std::mem::take(&mut self.0)
    }
}

/// 準備が中止された理由（SE-11）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareFault {
    MissingStart,
}

/// メッセージの登録と、物理の接触の取り込み。F3 の進行は `run_frame` を呼ぶ側（C-11・C-19）が決める。
pub struct OwnShipPlugin;

impl Plugin for OwnShipPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OwnShipOrder>()
            .add_message::<OwnShipEvent>()
            .init_resource::<PendingContacts>()
            .add_systems(Update, collect_contacts_system);
    }
}

/// 自艦に関わる接触の開始を、出来事の待ちに積む。自艦が持つのは接触の検出だけで、積分はしない。
pub fn collect_contacts_system(
    mut collisions: MessageReader<CollisionEvent>,
    ships: Query<(), With<OwnShip>>,
    pending: Option<ResMut<PendingContacts>>,
) {
    let Some(mut pending) = pending else {
        return;
    };
    for collision in collisions.read() {
        if let CollisionEvent::Started(a, b, _) = *collision {
            if ships.contains(a) {
                pending.push(b);
            } else if ships.contains(b) {
                pending.push(a);
            }
        }
    }
}

/// エンジンの座標（x = 東、y = −深度、z = −北）に置いた艦の姿勢。トリムは見た目の側が読む。
fn transform_of(state: &OwnShipState) -> Transform {
    let position: crate::units::Position = state.position();
    Transform::from_xyz(
        position.horizontal().east().get(),
        -position.depth().get(),
        -position.horizontal().north().get(),
    )
    .with_rotation(Quat::from_rotation_y(-state.heading().get().to_radians()))
}

/// 準備（3.5）。開始が無ければ自艦を作らずに中止する。前の自艦が残っていれば先に片付ける。
pub fn prepare(world: &mut World, start: Option<OwnStart>) -> Result<Entity, PrepareFault> {
    teardown(world);
    let Some(start) = start else {
        error!("own ship prepare aborted: no start in the area definition");
        return Err(PrepareFault::MissingStart);
    };
    let state: OwnShipState = OwnShipState::new(start);
    let transform: Transform = transform_of(&state);
    let source: SoundSource =
        SoundSource::new(SourceKind::Submarine, state.position(), state.noise());
    let listener: Listener = Listener::new(
        ListenerPreset::OwnSonar,
        state.position(),
        state.heading(),
        None,
    );
    let half_segment = (HULL_LENGTH.get() - 2.0 * HULL_RADIUS.get()) / 2.0;
    world.insert_resource(PendingContacts::default());
    let entity: Entity = world
        .spawn((
            OwnShip,
            state,
            transform,
            source,
            listener,
            // 剛体は接触の検出だけに使う。位置は C-05 が進める。
            RigidBody::KinematicPositionBased,
            Collider::capsule_z(half_segment, HULL_RADIUS.get()),
            ActiveEvents::COLLISION_EVENTS,
            ActiveCollisionTypes::default() | ActiveCollisionTypes::KINEMATIC_STATIC,
        ))
        .id();
    Ok(entity)
}

/// 片付け（3.5）。自艦の実体と、到達の待ち・保持した速力・通過の検出・接触の待ちをすべて消す。
pub fn teardown(world: &mut World) {
    let ships: Vec<Entity> = world
        .query_filtered::<Entity, With<OwnShip>>()
        .iter(world)
        .collect();
    for ship in ships {
        world.despawn(ship);
    }
    world.remove_resource::<PendingContacts>();
}

fn ship_entity(world: &mut World) -> Option<Entity> {
    world
        .query_filtered::<Entity, With<OwnShip>>()
        .iter(world)
        .next()
}

/// 状態から Transform と放射雑音を実体に反映する。
fn refresh(world: &mut World, entity: Entity) {
    let Some(state) = world.get::<OwnShipState>(entity).cloned() else {
        return;
    };
    let transform: Transform = transform_of(&state);
    if let Some(mut target) = world.get_mut::<Transform>(entity) {
        *target = transform;
    }
    if let Some(mut source) = world.get_mut::<SoundSource>(entity) {
        source.set_noise(state.noise());
    }
}

fn publish(world: &mut World, events: &[OwnShipEvent]) {
    if let Some(mut messages) = world.get_resource_mut::<Messages<OwnShipEvent>>() {
        messages.write_batch(events.iter().copied());
    }
}

/// 要求を処理する。時計が止まっていても処理する。`sea` は位置から C-03 の値を引く関数。
pub fn run_orders(
    world: &mut World,
    orders: Vec<OwnShipOrder>,
    sea: &dyn Fn(HorizontalPosition) -> SeaSample,
) -> Vec<OwnShipEvent> {
    let Some(entity) = ship_entity(world) else {
        return Vec::new();
    };
    let Some(at) = world.get::<OwnShipState>(entity).map(|s| s.position) else {
        return Vec::new();
    };
    let sample: SeaSample = sea(at);
    let mut events: Vec<OwnShipEvent> = Vec::new();
    if let Some(mut state) = world.get_mut::<OwnShipState>(entity) {
        for order in orders {
            events.extend(state.apply_order(order, &sample));
        }
    }
    refresh(world, entity);
    publish(world, &events);
    events
}

/// 位置と速度を 1 フレーム進める（F3）。止まっているフレームは何も変えず、接触の待ちも残す。
pub fn run_advance(
    world: &mut World,
    clock: MissionClock,
    sea: &dyn Fn(HorizontalPosition) -> SeaSample,
) -> Vec<OwnShipEvent> {
    let Some(entity) = ship_entity(world) else {
        return Vec::new();
    };
    let Some(at) = world.get::<OwnShipState>(entity).map(|s| s.position) else {
        return Vec::new();
    };
    let sample: SeaSample = sea(at);
    let contacts: Vec<Entity> = match clock {
        MissionClock::Running(_) => world
            .get_resource_mut::<PendingContacts>()
            .map(|mut p| p.take())
            .unwrap_or_default(),
        MissionClock::Stopped => Vec::new(),
    };
    let events: Vec<OwnShipEvent> = match world.get_mut::<OwnShipState>(entity) {
        Some(mut state) => state.advance(clock, &sample, contacts),
        None => Vec::new(),
    };
    refresh(world, entity);
    publish(world, &events);
    events
}

/// 1 フレーム分。届いた要求を処理してから進める。海洋環境が無いときは、その値に頼る作用を飛ばす（SE-11）。
pub fn run_frame(world: &mut World, clock: MissionClock) -> Vec<OwnShipEvent> {
    let orders: Vec<OwnShipOrder> = world
        .get_resource_mut::<Messages<OwnShipOrder>>()
        .map(|mut messages| messages.drain().collect())
        .unwrap_or_default();
    if world.contains_resource::<OceanEnvironment>() {
        world.resource_scope(|world: &mut World, ocean: Mut<OceanEnvironment>| {
            let sea = |at: HorizontalPosition| sample_ocean(&ocean, at);
            let mut events: Vec<OwnShipEvent> = run_orders(world, orders, &sea);
            events.extend(run_advance(world, clock, &sea));
            events
        })
    } else {
        let sea = |_: HorizontalPosition| SeaSample::default();
        let mut events: Vec<OwnShipEvent> = run_orders(world, orders, &sea);
        events.extend(run_advance(world, clock, &sea));
        events
    }
}
