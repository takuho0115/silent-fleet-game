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
mod values;

use bevy::log::error;
use bevy::prelude::*;
use bevy_rapier3d::prelude::{
    ActiveCollisionTypes, ActiveEvents, Collider, CollisionEvent, RigidBody,
};

use crate::acoustics::{Listener, ListenerPreset, SoundSource, SourceKind};
use crate::ocean::OceanEnvironment;
use crate::scenario::{Current, OwnStart};
use crate::units::{Count, Depth, HorizontalPosition, HullLength, MissionClock, Presence};
pub use state::OwnShipState;
pub use values::{
    Contacted, ContactedOthers, DepthArrived, DepthTargetHeld, DepthTargetUpdated, HeadingArrived,
    HeadingTargetUpdated, ModeChanged, ModesChanged, OrderReceiver, OwnShipFact, OwnShipOrder,
    OwnShipReceiver, SetDepth, SetHeading, SetSpeed, SilentSpeedLimited, SpeedArrived,
    SpeedTargetUpdated, StepTarget, SwitchSilent, ThermoclineCrossed,
};

use crate::units::Distance;

/// 艦体の全長。接触の衝突形状に使う。
const HULL_LENGTH: HullLength = HullLength::from_const(110.0);
/// 艦体の半径。
const HULL_RADIUS: Distance = Distance::from_const(5.0);

/// 「自艦である」印。C-10 や C-14 などが自艦を見分ける。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnShip;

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
        app.init_resource::<PendingContacts>()
            .add_systems(Update, collect_contacts_system);
    }
}

/// 接触が始まった 2 つの実体（物理エンジンの出来事から取り出した、自前の型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContactStart {
    a: Entity,
    b: Entity,
}

impl ContactStart {
    /// 相手の実体。`a` と `b` のどちらかが自艦なら、もう一方を返す。両方とも自艦でなければ `None`。
    fn other_side(self, ships: &Query<(), With<OwnShip>>) -> Option<Entity> {
        ships
            .get(self.a)
            .ok()
            .map(|()| self.b)
            .or_else(|| ships.get(self.b).ok().map(|()| self.a))
    }
}

/// 自艦に関わる接触の開始を、出来事の待ちに積む。自艦が持つのは接触の検出だけで、積分はしない。
pub fn collect_contacts_system(
    mut collisions: MessageReader<CollisionEvent>,
    ships: Query<(), With<OwnShip>>,
    pending: Option<ResMut<PendingContacts>>,
) {
    let _ = push_own_contacts(&mut collisions, &ships, pending);
}

fn push_own_contacts(
    collisions: &mut MessageReader<CollisionEvent>,
    ships: &Query<(), With<OwnShip>>,
    pending: Option<ResMut<PendingContacts>>,
) -> Option<()> {
    let mut pending = pending?;
    for collision in collisions.read() {
        // branch-ok: 外部の列挙 CollisionEvent を、接触の開始だけを表す自前の型に変える（E-3）。Stopped などは捨てる
        let started: Option<ContactStart> = if let CollisionEvent::Started(a, b, _) = *collision {
            Some(ContactStart { a, b })
        } else {
            None
        };
        started
            .and_then(|contact| contact.other_side(ships))
            .into_iter()
            .for_each(|other| pending.push(other));
    }
    Some(())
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
    let start: OwnStart = start.ok_or_else(|| {
        error!("own ship prepare aborted: no start in the area definition");
        PrepareFault::MissingStart
    })?;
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

/// 状態から Transform と放射雑音を実体に反映する。状態が無ければ何もしない。
fn refresh(world: &mut World, entity: Entity) {
    let _ = refresh_parts(world, entity);
}

fn refresh_parts(world: &mut World, entity: Entity) -> Option<()> {
    let state: OwnShipState = world.get::<OwnShipState>(entity).cloned()?;
    let transform: Transform = transform_of(&state);
    world
        .get_mut::<Transform>(entity)
        .into_iter()
        .for_each(|mut target| *target = transform);
    world
        .get_mut::<SoundSource>(entity)
        .into_iter()
        .for_each(|mut source| source.set_noise(state.noise()));
    Some(())
}

/// 要求を処理する。時計が止まっていても処理する。`sea` は位置から C-03 の値を引く関数。
pub fn run_orders(
    world: &mut World,
    orders: Vec<Box<dyn OwnShipOrder>>,
    sea: &dyn Fn(HorizontalPosition) -> SeaSample,
) -> Vec<Box<dyn OwnShipFact>> {
    ship_entity(world)
        .and_then(|entity| run_orders_on(world, entity, orders, sea))
        .unwrap_or_default()
}

fn run_orders_on(
    world: &mut World,
    entity: Entity,
    orders: Vec<Box<dyn OwnShipOrder>>,
    sea: &dyn Fn(HorizontalPosition) -> SeaSample,
) -> Option<Vec<Box<dyn OwnShipFact>>> {
    let at: HorizontalPosition = world.get::<OwnShipState>(entity).map(|s| s.position)?;
    let sample: SeaSample = sea(at);
    let events: Vec<Box<dyn OwnShipFact>> = world
        .get_mut::<OwnShipState>(entity)
        .map(|mut state| {
            orders
                .iter()
                .flat_map(|order| state.apply_order(order.as_ref(), &sample))
                .collect()
        })
        .unwrap_or_default();
    refresh(world, entity);
    Some(events)
}

/// 位置と速度を 1 フレーム進める（F3）。止まっているフレームは何も変えず、接触の待ちも残す。
pub fn run_advance(
    world: &mut World,
    clock: MissionClock,
    sea: &dyn Fn(HorizontalPosition) -> SeaSample,
) -> Vec<Box<dyn OwnShipFact>> {
    ship_entity(world)
        .and_then(|entity| run_advance_on(world, entity, clock, sea))
        .unwrap_or_default()
}

fn run_advance_on(
    world: &mut World,
    entity: Entity,
    clock: MissionClock,
    sea: &dyn Fn(HorizontalPosition) -> SeaSample,
) -> Option<Vec<Box<dyn OwnShipFact>>> {
    let at: HorizontalPosition = world.get::<OwnShipState>(entity).map(|s| s.position)?;
    let sample: SeaSample = sea(at);
    // 止まっているフレームは接触の待ちを残す（取り出さない）。
    let contacts: Vec<Entity> = clock.running().map_or_else(Vec::new, |_| {
        world
            .get_resource_mut::<PendingContacts>()
            .map(|mut p| p.take())
            .unwrap_or_default()
    });
    let events: Vec<Box<dyn OwnShipFact>> = world
        .get_mut::<OwnShipState>(entity)
        .map(|mut state| state.advance(clock, &sample, contacts))
        .unwrap_or_default();
    refresh(world, entity);
    Some(events)
}

/// 1 フレーム分。海洋環境が無いときは、その値に頼る作用を飛ばす（SE-11）。
pub fn run_frame(world: &mut World, clock: MissionClock) -> Vec<Box<dyn OwnShipFact>> {
    world
        .try_resource_scope(|world: &mut World, ocean: Mut<OceanEnvironment>| {
            let sea = |at: HorizontalPosition| sample_ocean(&ocean, at);
            run_advance(world, clock, &sea)
        })
        .unwrap_or_else(|| {
            let sea = |_: HorizontalPosition| SeaSample::default();
            run_advance(world, clock, &sea)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_rapier3d::rapier::geometry::CollisionEventFlags;

    /// 自艦・自艦でない実体 2 つ（他艦 a・b）を置いた App。接触の取り込みの系だけを回す。
    fn contact_app() -> (App, Entity, Entity, Entity) {
        let mut app: App = App::new();
        app.add_message::<CollisionEvent>()
            .init_resource::<PendingContacts>()
            .add_systems(Update, collect_contacts_system);
        let own: Entity = app.world_mut().spawn(OwnShip).id();
        let a: Entity = app.world_mut().spawn_empty().id();
        let b: Entity = app.world_mut().spawn_empty().id();
        (app, own, a, b)
    }

    fn pending_of(app: &App) -> PendingContacts {
        app.world().resource::<PendingContacts>().clone()
    }

    fn pending_with(others: &[Entity]) -> PendingContacts {
        let mut pending: PendingContacts = PendingContacts::default();
        for other in others {
            pending.push(*other);
        }
        pending
    }

    // AC-branching-02 AC-branching-04 E-3 SR-016（CR-007 の引き継ぐ検査。書き換える前に足す）:
    // 接触が始まった出来事（Started）で自艦を含むものだけを拾い、相手の実体を積む。自艦が a・b のどちら側でも同じ
    #[test]
    fn started_contacts_with_the_own_ship_are_kept_whichever_side_it_is() {
        let (mut app, own, a, b) = contact_app();
        app.world_mut().write_message(CollisionEvent::Started(
            own,
            a,
            CollisionEventFlags::empty(),
        ));
        app.world_mut().write_message(CollisionEvent::Started(
            b,
            own,
            CollisionEventFlags::empty(),
        ));
        app.update();
        assert_eq!(pending_of(&app), pending_with(&[a, b]));
    }

    // AC-branching-02 E-3: 接触が終わった出来事（Stopped）は、自艦を含んでいても捨てる
    #[test]
    fn stopped_contacts_are_discarded() {
        let (mut app, own, a, _) = contact_app();
        app.world_mut().write_message(CollisionEvent::Stopped(
            own,
            a,
            CollisionEventFlags::empty(),
        ));
        app.update();
        assert_eq!(pending_of(&app), PendingContacts::default());
    }

    // AC-branching-02 E-3: 自艦を含まない接触の開始（他艦どうし）は捨てる
    #[test]
    fn started_contacts_without_the_own_ship_are_discarded() {
        let (mut app, _, a, b) = contact_app();
        app.world_mut()
            .write_message(CollisionEvent::Started(a, b, CollisionEventFlags::empty()));
        app.update();
        assert_eq!(pending_of(&app), PendingContacts::default());
    }

    // AC-branching-02 E-3: 3 種類が混ざっていても、積まれるのは「開始で自艦を含む」1 件だけ（出来事の順に積む）
    #[test]
    fn only_started_contacts_with_the_own_ship_are_kept_among_mixed_events() {
        let (mut app, own, a, b) = contact_app();
        app.world_mut().write_message(CollisionEvent::Stopped(
            own,
            a,
            CollisionEventFlags::empty(),
        ));
        app.world_mut()
            .write_message(CollisionEvent::Started(a, b, CollisionEventFlags::empty()));
        app.world_mut().write_message(CollisionEvent::Started(
            own,
            b,
            CollisionEventFlags::empty(),
        ));
        app.update();
        assert_eq!(pending_of(&app), pending_with(&[b]));
    }

    // AC-branching-02 E-3 SE-11: 待ちの資源が無いときは、出来事があっても何もせずに抜ける（パニックしない）
    #[test]
    fn contacts_are_ignored_when_the_pending_resource_is_missing() {
        let mut app: App = App::new();
        app.add_message::<CollisionEvent>()
            .add_systems(Update, collect_contacts_system);
        let own: Entity = app.world_mut().spawn(OwnShip).id();
        let a: Entity = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(CollisionEvent::Started(
            own,
            a,
            CollisionEventFlags::empty(),
        ));
        app.update();
        assert!(app.world().get_resource::<PendingContacts>().is_none());
    }
}
