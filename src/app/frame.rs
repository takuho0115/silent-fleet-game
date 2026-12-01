//! 1 フレームの各段の処理。順序は `Step`（`app/mod.rs`）が決め、ここは各段の中身だけを持つ。
//!
//! 下令の取り出しは時計の決定より先、時計の決定はシミュレーションより先（FR-035、RL-08）。
//! `Dispatched` は同じフレームの `FrameFacts` にだけ使い、通知の元には再度渡さない（`dispatch` が出し済み）。

use bevy::prelude::*;
use bevy_rapier3d::prelude::TimestepMode;

use super::{CurrentClock, Outbox, Step, bodies, physics_step_seconds, physics_timestep_cap};
use crate::acoustics::{self, DetectionFact, SoundSource};
use crate::bridge::{
    Dispatched, Notification, PublishView, Publisher, commands, deliver_all,
    dispatch_with_world_sea, own_ship_state,
};
use crate::mission::{CoreParts, Emitted, Mission};
use crate::ocean::OceanEnvironment;
use crate::situation::FrameFacts;
use crate::sonar::{self, SonarFact};
use crate::submarine::{self, OwnShipFact};
use crate::units::{
    Count, Depth, Finite, FrameDeltaSeconds, HorizontalPosition, MissionClock, NoiseLevel, Seconds,
    TargetId, UnitFraction,
};
use crate::uqc::UqcFact;
use crate::weapons::{self, LaunchPose, WeaponsFact};

/// このフレームの実時間の差（1 秒で丸めたもの）。
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct FrameTiming {
    pub real: FrameDeltaSeconds,
}

impl Default for FrameTiming {
    fn default() -> FrameTiming {
        FrameTiming {
            real: FrameDeltaSeconds::from_engine(0.0),
        }
    }
}

/// F3 と F1 の出来事。F4・F5 の集計に渡し、フレームの終わりに空にする。
#[derive(Resource, Debug, Default)]
pub struct FrameLog {
    detections: Vec<Box<dyn DetectionFact>>,
    own_ship: Vec<Box<dyn OwnShipFact>>,
    weapons: Vec<Box<dyn WeaponsFact>>,
    sonar: Vec<Box<dyn SonarFact>>,
    uqc: Vec<Box<dyn UqcFact>>,
    dispatched_own_ship: Vec<Box<dyn OwnShipFact>>,
    dispatched_weapons: Vec<Box<dyn WeaponsFact>>,
    dispatched_uqc: Vec<Box<dyn UqcFact>>,
}

pub fn add_systems(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            apply_commands.in_set(Step::F1ApplyCommands),
            decide_clock.in_set(Step::F2DecideClock),
            detect.in_set(Step::C04Acoustics),
            move_own_ship.in_set(Step::C05OwnShip),
            run_sonar_step.in_set(Step::C07Sonar),
            advance_weapons.in_set(Step::C08Weapons),
            advance_uqc.in_set(Step::C09Uqc),
            advance_vessels.in_set(Step::C06Vessels),
            notify_simulation.in_set(Step::F4Situation),
            judge.in_set(Step::F5Judge),
            report.in_set(Step::F6Report),
        ),
    );
}

fn seconds_of(delta: FrameDeltaSeconds) -> Option<Seconds> {
    Finite::new(delta.get())
        .ok()
        .and_then(|raw| Seconds::new(raw).ok())
}

fn current_clock(world: &World) -> MissionClock {
    world
        .get_resource::<CurrentClock>()
        .map_or(MissionClock::stopped(), |clock| clock.0)
}

/// 進むフレームの差だけを返す。止まっているフレームは「なし」。
fn running_seconds(world: &World) -> Option<Seconds> {
    current_clock(world).running().and_then(seconds_of)
}

// ---- F1 ------------------------------------------------------------------------------------

/// 積まれた下令を、積まれた順に取り出して渡す。実時間の差は 1 秒で丸めて設定する。
fn apply_commands(world: &mut World) {
    let real: FrameDeltaSeconds = world
        .get_resource::<Time>()
        .map_or(FrameDeltaSeconds::ZERO, |time| {
            FrameDeltaSeconds::from_engine(time.delta_secs())
        });
    world.insert_resource(FrameTiming { real });

    let pending = commands::take_pending();
    let detected: Vec<TargetId> = weapons::tracked_target_ids(world);
    let receivers = world.resource::<CoreParts>().vessels.broadcast_receivers();
    let dispatched: Dispatched =
        world.resource_scope(|world: &mut World, mut mission: Mut<Mission>| {
            world.resource_scope(|world: &mut World, mut parts: Mut<CoreParts>| {
                world.resource_scope(|world: &mut World, mut publisher: Mut<Publisher>| {
                    dispatch_with_world_sea(
                        pending,
                        world,
                        &mut mission,
                        &mut parts,
                        &mut publisher,
                        &detected,
                        &receivers,
                    )
                })
            })
        });
    // 放送が敵艦に届いた出来事は、同じフレームのうちに C-06 の戦意へ反映する。
    let mut parts = world.resource_mut::<CoreParts>();
    for event in &dispatched.uqc {
        let _ = parts.vessels.apply_uqc_event(event.as_ref());
    }
    let mut log = world.resource_mut::<FrameLog>();
    log.dispatched_own_ship = dispatched.own_ship;
    log.dispatched_weapons = dispatched.weapons;
    log.dispatched_uqc = dispatched.uqc;
}

// ---- F2 ------------------------------------------------------------------------------------

/// 時計を決められるのは C-11 だけ。ここは決まった値を保存し、物理の時間の倍率を合わせる。
fn decide_clock(world: &mut World) {
    let real: FrameDeltaSeconds = world.resource::<FrameTiming>().real;
    let clock: MissionClock = world.resource_mut::<Mission>().decide_clock(real);
    world.insert_resource(CurrentClock(clock));
    let scale: UnitFraction = if physics_step_seconds(clock).get() > 0.0 {
        UnitFraction::from_const(1.0)
    } else {
        UnitFraction::from_const(0.0)
    };
    world
        .get_resource_mut::<TimestepMode>()
        .into_iter()
        .for_each(|mut mode| {
            *mode = TimestepMode::Variable {
                max_dt: physics_timestep_cap().get(),
                time_scale: scale.get(),
                substeps: 1,
            };
        });
}

// ---- F3 ------------------------------------------------------------------------------------

fn detect(world: &mut World) {
    let clock: MissionClock = current_clock(world);
    bodies::sync(world);
    let events: Vec<Box<dyn DetectionFact>> = acoustics::run_detection(world, clock);
    clock.running().into_iter().for_each(|_| {
        let own: Option<HorizontalPosition> =
            own_ship_state(world).map(|state| state.position().horizontal());
        bodies::route_detections(world, own);
    });
    world.resource_mut::<FrameLog>().detections = events;
}

fn move_own_ship(world: &mut World) {
    let clock: MissionClock = current_clock(world);
    let events: Vec<Box<dyn OwnShipFact>> = submarine::run_frame(world, clock);
    world.resource_mut::<FrameLog>().own_ship = events;
}

fn run_sonar_step(world: &mut World) {
    let clock: MissionClock = current_clock(world);
    let detections: Vec<Box<dyn DetectionFact>> =
        std::mem::take(&mut world.resource_mut::<FrameLog>().detections);
    let events: Vec<Box<dyn SonarFact>> = sonar::run_sonar(world, clock, &detections);
    let mut log = world.resource_mut::<FrameLog>();
    log.detections = detections;
    log.sonar = events;
}

/// 自艦の発射位置と、探知中の目標の位置・雑音を魚雷の誘導へ渡してから進める。
fn advance_weapons(world: &mut World) {
    let pose: Option<LaunchPose> = own_ship_state(world).map(|state| LaunchPose {
        position: state.position(),
        heading: state.heading(),
    });
    let ids: Vec<TargetId> = weapons::tracked_target_ids(world);
    let contacts: Vec<(TargetId, HorizontalPosition, NoiseLevel)> = sonar::tracked_targets(world)
        .iter()
        .filter_map(|tracked| {
            let source = sonar::source_of(world, tracked.id)?;
            let sound = world.get::<SoundSource>(source)?;
            Some((tracked.id, sound.position.horizontal(), sound.noise))
        })
        .collect();
    let dt: Option<Seconds> = running_seconds(world);
    let mut parts = world.resource_mut::<CoreParts>();
    pose.into_iter()
        .for_each(|pose| parts.weapons.set_own_ship(pose));
    for (id, position, noise) in contacts {
        parts.weapons.set_contact(id, position, noise);
    }
    // 止まっている時計では魚雷を進めない。
    let events: Vec<Box<dyn WeaponsFact>> = dt.map_or_else(Vec::new, |dt| {
        parts.weapons.advance_with_detection(dt, &ids)
    });
    world.resource_mut::<FrameLog>().weapons.extend(events);
}

fn advance_uqc(world: &mut World) {
    running_seconds(world).into_iter().for_each(|dt| {
        let mut parts = world.resource_mut::<CoreParts>();
        let events: Vec<Box<dyn UqcFact>> = parts.uqc.advance(dt);
        for event in &events {
            let _ = parts.vessels.apply_uqc_event(event.as_ref());
        }
        world.resource_mut::<FrameLog>().uqc.extend(events);
    });
}

/// 艦艇を進め、追跡中の敵艦の発射の要求を C-08 へ渡す。発射の出来事は同じフレームの魚雷の出来事に足す。
fn advance_vessels(world: &mut World) {
    let own: Option<HorizontalPosition> =
        own_ship_state(world).map(|state| state.position().horizontal());
    let dt: Option<Seconds> = running_seconds(world);
    // 進めるのは時計が進むフレームだけ。発射の出来事は、借りている資源を離してから足す。
    let fired: Option<Vec<Box<dyn WeaponsFact>>> = {
        let mut parts = world.resource_mut::<CoreParts>();
        let CoreParts {
            weapons, vessels, ..
        } = &mut *parts;
        own.into_iter()
            .for_each(|position| vessels.set_own_ship_position(position));
        dt.map(|dt| {
            let _ = vessels.advance(dt);
            vessels.request_fires(weapons)
        })
    };
    fired
        .into_iter()
        .for_each(|events| world.resource_mut::<FrameLog>().weapons.extend(events));
}

// ---- F4・F5 --------------------------------------------------------------------------------

/// F3 の出来事を通知の元にする。下令から出た分は `dispatch` が出し済みなので、ここには含めない。
fn notify_simulation(world: &mut World) {
    let torpedoes: Count = Count::of_len(
        world
            .resource::<CoreParts>()
            .weapons
            .flying_torpedoes()
            .len(),
    );
    let elapsed = world.resource::<Mission>().elapsed();
    world.resource_scope(|world: &mut World, log: Mut<FrameLog>| {
        world.resource_scope(|world: &mut World, mut publisher: Mut<Publisher>| {
            let facts: FrameFacts<'_> = FrameFacts {
                detections: &log.detections,
                own_ship: &log.own_ship,
                weapons: &log.weapons,
                sonar: &log.sonar,
                uqc: &log.uqc,
                torpedoes_in_flight: torpedoes,
            };
            publisher.on_simulation(world, &facts, elapsed);
        });
    });
}

/// 戦況の集計（F4）に続けて達成条件と失敗条件を判定する（F5）。C-11 の `finish_frame` が両方を行う。
fn judge(world: &mut World) {
    let mut log: FrameLog = std::mem::take(&mut *world.resource_mut::<FrameLog>());
    log.own_ship.append(&mut log.dispatched_own_ship);
    log.weapons.append(&mut log.dispatched_weapons);
    log.uqc.append(&mut log.dispatched_uqc);
    let torpedoes: Count = Count::of_len(
        world
            .resource::<CoreParts>()
            .weapons
            .flying_torpedoes()
            .len(),
    );
    // 海洋環境が無ければ氷盤は無しで判定する。
    let ocean_present: Option<()> = world.get_resource::<OceanEnvironment>().map(|_| ());
    let emitted: Emitted = world.resource_scope(|world: &mut World, mut mission: Mut<Mission>| {
        let facts: FrameFacts<'_> = FrameFacts {
            detections: &log.detections,
            own_ship: &log.own_ship,
            weapons: &log.weapons,
            sonar: &log.sonar,
            uqc: &log.uqc,
            torpedoes_in_flight: torpedoes,
        };
        ocean_present
            .map(|()| {
                world.resource_scope(|world: &mut World, ocean: Mut<OceanEnvironment>| {
                    let ice = |at: HorizontalPosition| -> Option<Depth> { ocean.ice_underside(at) };
                    mission.finish_frame(world, &facts, Some(&ice))
                })
            })
            .unwrap_or_else(|| mission.finish_frame(world, &facts, None))
    });
    world.resource_mut::<Publisher>().on_mission(&emitted);
}

// ---- F6 ------------------------------------------------------------------------------------

/// 溜めた通知を組み立てて、受け口へ渡す。
fn report(world: &mut World) {
    let real: Seconds = seconds_of(world.resource::<FrameTiming>().real).unwrap_or_else(|| {
        Finite::new(0.0)
            .ok()
            .and_then(|raw| Seconds::new(raw).ok())
            .expect("0 は 0 以上の有限値")
    });
    let batch: Vec<Box<dyn Notification>> =
        world.resource_scope(|world: &mut World, mut publisher: Mut<Publisher>| {
            let tracked = sonar::tracked_targets(world);
            let parts = world.resource::<CoreParts>();
            let view: PublishView<'_> = PublishView {
                state: world.resource::<Mission>().kind(),
                own_ship: own_ship_state(world),
                tracked: &tracked,
                designated: parts.weapons.designated_target(),
                torpedo_stock: parts.weapons.torpedo_stock(),
                decoy_stock: parts.weapons.decoy_stock(),
            };
            publisher.flush(&view, real);
            publisher.take()
        });
    // 通知が無ければ受け口を呼ばない。
    Count::of_len(batch.len())
        .occupancy()
        .into_present()
        .into_iter()
        .for_each(|()| {
            let mut outbox = world.resource_mut::<Outbox>();
            let _ = deliver_all(&batch, &mut *outbox.0);
        });
}
