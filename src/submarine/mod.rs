//! 潜水艦の物理・制御・コマンド処理。

pub mod arrival;
pub mod control;
mod model;

use bevy::prelude::*;
use bevy_rapier3d::prelude::*;

use crate::bridge::commands::{drain_commands, parse_command, push_command, Command, RawCommand};
use crate::bridge::events::{BridgeEvent, NavMode};
use crate::bridge::{crew, emit};
use crate::units::{Degrees, Knots, Meters, KNOT_TO_MPS};
use arrival::{ArrivalTracker, Observed};
use control::{
    compute_control, limit_speed, pitch_for_descent_deg, wrap_heading_deg, ControlOutput,
    MotionState, Orders, SILENT_SPEED_LIMIT_KT,
};
use model::{Propeller, SubVisual, HULL_LENGTH_M, HULL_RADIUS_M};

pub const START_DEPTH_M: Meters = 100.0;
/// 排水量 7,000t 級。
const SUBMARINE_MASS_KG: f32 = 7.0e6;
/// 一様な円柱とみなしたときの鉛直軸まわりの慣性モーメント。
const YAW_INERTIA_KG_M2: f32 = SUBMARINE_MASS_KG * (HULL_LENGTH_M * HULL_LENGTH_M / 12.0 + HULL_RADIUS_M * HULL_RADIUS_M / 4.0);
/// 見た目のピッチが目標に追いつく速さ（1/s）。
const PITCH_RESPONSE_PER_S: f32 = 0.8;
/// スクリューの回転速度（rad/s）を艦の前進速度（m/s）に換算する係数。
const PROPELLER_RAD_PER_MPS: f32 = 1.6;

const HEADING_STEP_DEG: Degrees = 10.0;
const SPEED_STEP_KT: Knots = 5.0;
const DEPTH_STEP_M: Meters = 25.0;

#[derive(Component)]
pub struct Submarine;

/// 艦の現在の状態。毎フレーム、物理の結果から更新する。
#[derive(Resource, Debug, Clone, Copy)]
pub struct SubStatus {
    pub heading_deg: Degrees,
    pub depth_m: Meters,
    pub speed_kt: Knots,
    /// 艦首上げが正。
    pub pitch_deg: Degrees,
    pub motion: MotionState,
}

impl Default for SubStatus {
    fn default() -> Self {
        Self {
            heading_deg: 0.0,
            depth_m: START_DEPTH_M,
            speed_kt: 0.0,
            pitch_deg: 0.0,
            motion: MotionState {
                heading_deg: 0.0,
                forward_speed_mps: 0.0,
                lateral_speed_mps: 0.0,
                descent_rate_mps: 0.0,
                heading_rate_deg_s: 0.0,
            },
        }
    }
}

#[derive(Resource, Debug, Clone, Copy)]
pub struct CurrentOrders(pub Orders);

impl Default for CurrentOrders {
    fn default() -> Self {
        Self(Orders { heading_deg: 0.0, depth_m: START_DEPTH_M, speed_kt: 0.0, silent: false })
    }
}

#[derive(Resource, Default)]
struct PendingArrivals(ArrivalTracker);

pub struct SubmarinePlugin;

impl Plugin for SubmarinePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CurrentOrders>()
            .init_resource::<SubStatus>()
            .init_resource::<PendingArrivals>()
            .add_systems(Startup, spawn_submarine)
            .add_systems(
                Update,
                (
                    debug_keyboard,
                    intake_commands,
                    measure_status,
                    apply_control,
                    keep_below_surface,
                    animate_model,
                    report_arrivals,
                )
                    .chain(),
            );
    }
}

fn spawn_submarine(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let half_segment: f32 = (HULL_LENGTH_M - 2.0 * HULL_RADIUS_M) / 2.0;
    let root: Entity = commands
        .spawn((
            Submarine,
            Transform::from_xyz(0.0, -START_DEPTH_M, 0.0),
            Visibility::default(),
            RigidBody::Dynamic,
            Collider::capsule_z(half_segment, HULL_RADIUS_M),
            ColliderMassProperties::MassProperties(MassProperties {
                local_center_of_mass: Vec3::ZERO,
                mass: SUBMARINE_MASS_KG,
                principal_inertia_local_frame: Quat::IDENTITY,
                principal_inertia: Vec3::new(YAW_INERTIA_KG_M2, YAW_INERTIA_KG_M2, YAW_INERTIA_KG_M2 * 0.1),
            }),
            // 浮力と重力は釣り合っているものとして、鉛直方向の動きは制御だけで表す。
            GravityScale(0.0),
            // 艦が転がったり縦に回ったりしないよう、ヨーだけ物理に任せる。
            LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Z,
            Velocity::zero(),
            ExternalForce::default(),
            Sleeping::disabled(),
        ))
        .id();
    model::spawn_model(&mut commands, root, &mut meshes, &mut materials);
}

fn debug_keyboard(keys: Res<ButtonInput<KeyCode>>, orders: Res<CurrentOrders>) {
    let orders: &Orders = &orders.0;
    if keys.just_pressed(KeyCode::KeyA) {
        push_command("heading", f64::from(orders.heading_deg - HEADING_STEP_DEG));
    }
    if keys.just_pressed(KeyCode::KeyD) {
        push_command("heading", f64::from(orders.heading_deg + HEADING_STEP_DEG));
    }
    if keys.just_pressed(KeyCode::KeyW) {
        push_command("speed", f64::from(orders.speed_kt + SPEED_STEP_KT));
    }
    if keys.just_pressed(KeyCode::KeyS) {
        push_command("speed", f64::from(orders.speed_kt - SPEED_STEP_KT));
    }
    if keys.just_pressed(KeyCode::KeyQ) {
        push_command("depth", f64::from(orders.depth_m - DEPTH_STEP_M));
    }
    if keys.just_pressed(KeyCode::KeyE) {
        push_command("depth", f64::from(orders.depth_m + DEPTH_STEP_M));
    }
    if keys.just_pressed(KeyCode::Space) {
        push_command("ping", 0.0);
    }
    if keys.just_pressed(KeyCode::KeyC) {
        push_command("silent", if orders.silent { 0.0 } else { 1.0 });
    }
}

fn intake_commands(
    mut orders: ResMut<CurrentOrders>,
    mut pending: ResMut<PendingArrivals>,
    status: Res<SubStatus>,
) {
    for RawCommand { kind, value } in drain_commands() {
        match parse_command(&kind, value) {
            Err(error) => emit(&crew::reject(error)),
            Ok(command) => {
                emit(&crew::acknowledge(command, status.heading_deg, status.depth_m));
                apply_command(command, &mut orders.0, &mut pending.0);
            }
        }
    }
}

fn apply_command(command: Command, orders: &mut Orders, pending: &mut ArrivalTracker) {
    match command {
        Command::Heading(heading) => {
            orders.heading_deg = heading;
            pending.arm_heading();
        }
        Command::Depth(depth) => {
            orders.depth_m = depth;
            pending.arm_depth();
        }
        Command::Speed(speed) => {
            orders.speed_kt = speed;
            pending.arm_speed();
            if orders.silent && speed > SILENT_SPEED_LIMIT_KT {
                emit(&crew::speed_capped());
            }
        }
        Command::Silent(silent) => {
            if orders.silent == silent {
                return;
            }
            orders.silent = silent;
            emit(&BridgeEvent::Mode { mode: if silent { NavMode::Silent } else { NavMode::Normal } });
            pending.arm_speed();
            if silent && limit_speed(orders.speed_kt, true) < orders.speed_kt {
                emit(&crew::speed_capped());
            }
        }
        Command::Ping => emit(&BridgeEvent::Ping),
    }
}

fn measure_status(
    submarine: Single<(&Transform, &Velocity), With<Submarine>>,
    mut status: ResMut<SubStatus>,
) {
    let (transform, velocity): (&Transform, &Velocity) = *submarine;
    let forward: Vec3 = transform.forward().as_vec3();
    let right: Vec3 = transform.right().as_vec3();
    let heading_deg: Degrees = wrap_heading_deg(forward.x.atan2(-forward.z).to_degrees());

    status.heading_deg = heading_deg;
    status.depth_m = -transform.translation.y;
    status.motion = MotionState {
        heading_deg,
        forward_speed_mps: velocity.linear.dot(forward),
        lateral_speed_mps: velocity.linear.dot(right),
        descent_rate_mps: -velocity.linear.y,
        // rapier の Y 軸まわりは反時計回りが正。針路は時計回りが正。
        heading_rate_deg_s: -velocity.angular.y.to_degrees(),
    };
    status.speed_kt = status.motion.forward_speed_mps / KNOT_TO_MPS;
}

fn apply_control(
    orders: Res<CurrentOrders>,
    status: Res<SubStatus>,
    mut submarine: Single<(&Transform, &mut ExternalForce), With<Submarine>>,
) {
    let output: ControlOutput = compute_control(&orders.0, status.depth_m, &status.motion);
    let (transform, force): &mut (&Transform, Mut<ExternalForce>) = &mut submarine;
    let forward: Vec3 = transform.forward().as_vec3();
    let right: Vec3 = transform.right().as_vec3();
    force.force = (forward * output.forward_accel_mps2
        + right * output.lateral_accel_mps2
        + Vec3::NEG_Y * output.descent_accel_mps2)
        * SUBMARINE_MASS_KG;
    force.torque = Vec3::NEG_Y * output.heading_accel_deg_s2.to_radians() * YAW_INERTIA_KG_M2;
}

/// 深度 0 より上には出さない。
fn keep_below_surface(mut submarine: Single<(&mut Transform, &mut Velocity), With<Submarine>>) {
    let (transform, velocity): &mut (Mut<Transform>, Mut<Velocity>) = &mut submarine;
    if transform.translation.y > 0.0 {
        transform.translation.y = 0.0;
        velocity.linear.y = velocity.linear.y.min(0.0);
    }
}

fn animate_model(
    time: Res<Time>,
    mut status: ResMut<SubStatus>,
    mut visual: Single<&mut Transform, (With<SubVisual>, Without<Propeller>)>,
    mut propellers: Query<&mut Transform, (With<Propeller>, Without<SubVisual>)>,
) {
    let dt: f32 = time.delta_secs();
    let target_pitch: Degrees =
        pitch_for_descent_deg(status.motion.descent_rate_mps, status.motion.forward_speed_mps);
    let blend: f32 = (PITCH_RESPONSE_PER_S * dt).clamp(0.0, 1.0);
    status.pitch_deg += (target_pitch - status.pitch_deg) * blend;
    visual.rotation = Quat::from_rotation_x(status.pitch_deg.to_radians());

    for mut transform in &mut propellers {
        transform.rotate_local_z(status.motion.forward_speed_mps * PROPELLER_RAD_PER_MPS * dt);
    }
}

fn report_arrivals(
    orders: Res<CurrentOrders>,
    status: Res<SubStatus>,
    mut pending: ResMut<PendingArrivals>,
) {
    let observed: Observed = Observed {
        heading_deg: status.heading_deg,
        heading_rate_deg_s: status.motion.heading_rate_deg_s,
        depth_m: status.depth_m,
        speed_kt: status.speed_kt,
    };
    for arrival in pending.0.poll(&orders.0, &observed) {
        emit(&crew::arrived(arrival));
    }
}
