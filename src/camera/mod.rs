//! C-17 カメラ。自艦を斜め後方から追う。プレイヤーは動かせない（入力の経路を持たない）。

use bevy::camera::Projection;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::ocean::OceanEnvironment;
use crate::submarine::{OwnShip, OwnShipState};
use crate::units::{CameraElevation, Depth, Finite, FieldOfView, FogVisibility, HorizontalPosition};

/// 追従の距離（m）。
const FOLLOW_DISTANCE_M: f32 = 150.0; // primitive-ok: 設計の初期値
/// 針路の後ろから右へずらす角度（度）。
const SIDE_ANGLE_DEG: f32 = 28.0; // primitive-ok: 設計の初期値
/// 注視点を艦の中央から前方へずらす距離（m）。
const LOOK_AHEAD_M: f32 = 8.0; // primitive-ok: 設計の初期値
/// 位置の追従の時定数（秒）。
const FOLLOW_TIME_CONSTANT_S: f32 = 0.6; // primitive-ok: 設計の初期値
/// 海面の余裕（m）。
const SURFACE_MARGIN_M: f32 = 1.5; // primitive-ok: 設計の初期値
/// 海底・氷盤から離す距離（m）。
const TERRAIN_MARGIN_M: f32 = 2.0; // primitive-ok: 設計の初期値
/// 手持ちの揺れの位置の振幅（m）と周期（秒）。
const SWAY_POSITION_M: f32 = 0.5; // primitive-ok: 設計の初期値
const SWAY_PERIODS_S: [f32; 3] = [7.3, 4.1, 2.3]; // primitive-ok: 設計の初期値
const CAMERA_NEAR_M: f32 = 1.0; // primitive-ok: 設計の初期値
const CAMERA_FAR_M: f32 = 8000.0; // primitive-ok: 設計の初期値
pub const FOG_VISIBILITY_M: f32 = 800.0; // primitive-ok: 設計の初期値

#[derive(Component)]
pub struct MainCamera;

/// 艦からのカメラの相対位置の定義（水平角・仰角・距離）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraOffset {
    pub horizontal_deg: f32, // primitive-ok: 試験が f32 で読む
    pub elevation_deg: f32,  // primitive-ok: 試験が f32 で読む
    pub distance_m: f32,     // primitive-ok: 試験が f32 で読む
}

/// 制約を適用したあとのカメラの深度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub depth: Depth,
}

/// 斜め後方の相対位置。揺れは位置に足すので、ここは時刻に依らない固定値を返す。
pub fn camera_pose_offset(_elapsed_s: f32) -> CameraOffset { // primitive-ok: 試験の呼び出し形
    CameraOffset {
        horizontal_deg: SIDE_ANGLE_DEG,
        elevation_deg: CameraElevation::default().get(),
        distance_m: FOLLOW_DISTANCE_M,
    }
}

/// エンジン座標の高さ（+Y が上）から深度を返す。有限でなければ None（SE-11）。
pub fn depth_at(world_y: f32) -> Option<Depth> { // primitive-ok: 座標変換の入口
    let finite: Finite = Finite::new((-world_y).max(0.0)).ok()?;
    Depth::new(finite).ok()
}

fn depth_of(raw: f32) -> Depth { // primitive-ok: 生成関数の入力
    let value: f32 = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
    let finite: Finite = Finite::new(value).expect("有限に丸めた");
    Depth::new(finite).expect("0 以上に丸めた")
}

/// カメラの希望深度に、氷盤の下面・海底・海面の制約をこの順に当てる。
/// 海面を最後にするのは、海面の上に出る害が最も大きいため。
pub fn constrain_camera(wanted: Depth, seabed: Option<Depth>, ice_underside: Option<Depth>) -> CameraPose {
    let mut depth: f32 = wanted.get(); // primitive-ok: 計算の途中
    if let Some(ice) = ice_underside {
        depth = depth.max(ice.get() + TERRAIN_MARGIN_M);
    }
    if let Some(floor) = seabed {
        depth = depth.min(floor.get() - TERRAIN_MARGIN_M);
    }
    depth = depth.max(SURFACE_MARGIN_M);
    CameraPose { depth: depth_of(depth) }
}

/// 艦の位置をエンジンの座標へ。+X が東、+Y が上、-Z が北。
fn to_world(east: f32, depth: f32, north: f32) -> Vec3 { // primitive-ok: 座標変換の入口
    Vec3::new(east, -depth, -north)
}

fn heading_direction(deg: f32) -> Vec3 { // primitive-ok: 計算の途中
    let rad: f32 = deg.to_radians();
    Vec3::new(rad.sin(), 0.0, -rad.cos())
}

fn sway(elapsed_s: f32) -> Vec3 { // primitive-ok: 計算の途中
    let phase = |period: f32, offset: f32| (std::f32::consts::TAU * elapsed_s / period + offset).sin();
    Vec3::new(
        phase(SWAY_PERIODS_S[0], 0.0),
        phase(SWAY_PERIODS_S[1], 1.3),
        phase(SWAY_PERIODS_S[2], 2.1),
    ) * (SWAY_POSITION_M / 3.0)
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera).add_systems(Update, follow_own_ship.in_set(crate::app::Step::C17Camera));
    }
}

fn spawn_camera(mut commands: Commands) {
    let fov: FieldOfView = FieldOfView::default();
    let visibility: FogVisibility = FogVisibility::from_raw_clamped(FOG_VISIBILITY_M);
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        // WebGL2 でも使える FXAA。MSAA と重ねない。
        Msaa::Off,
        bevy::anti_alias::fxaa::Fxaa::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: fov.get().to_radians(),
            near: CAMERA_NEAR_M,
            far: CAMERA_FAR_M,
            ..default()
        }),
        bevy::camera::Hdr,
        Tonemapping::BlenderFilmic,
        DistanceFog {
            color: Color::srgb(0.012, 0.045, 0.11),
            falloff: FogFalloff::from_visibility_squared(visibility.get()),
            ..default()
        },
        Transform::from_xyz(0.0, -300.0, FOLLOW_DISTANCE_M).looking_at(Vec3::new(0.0, -300.0, 0.0), Vec3::Y),
    ));
}

/// 自艦が無い・値が有限でないときは動かさない（SE-11）。
fn follow_own_ship(
    time: Res<Time>,
    ocean: Option<Res<OceanEnvironment>>,
    ship: Query<&OwnShipState, With<OwnShip>>,
    mut camera: Query<&mut Transform, With<MainCamera>>,
) {
    let (Ok(state), Ok(mut transform)) = (ship.single(), camera.single_mut()) else {
        return;
    };
    let position: HorizontalPosition = state.position().horizontal();
    let (east, north, ship_depth, heading): (f32, f32, f32, f32) =
        (position.east().get(), position.north().get(), state.depth().get(), state.heading().get());
    let offset: CameraOffset = camera_pose_offset(time.elapsed_secs());
    let elevation: f32 = offset.elevation_deg.to_radians();
    let horizontal: Vec3 = heading_direction(heading + 180.0 - offset.horizontal_deg);

    let ship_world: Vec3 = to_world(east, ship_depth, north);
    let wanted_depth: f32 = ship_depth - offset.distance_m * elevation.sin();
    let (seabed, ice): (Option<Depth>, Option<Depth>) = match ocean {
        Some(ocean) => (Some(ocean.seabed_depth(position)), ocean.ice_underside(position)),
        None => (None, None),
    };
    let pose: CameraPose = constrain_camera(depth_of(wanted_depth), seabed, ice);

    let mut desired: Vec3 = ship_world + horizontal * offset.distance_m * elevation.cos() + sway(time.elapsed_secs());
    desired.y = -pose.depth.get();
    if !desired.is_finite() {
        return;
    }

    let blend: f32 = 1.0 - (-time.delta_secs() / FOLLOW_TIME_CONSTANT_S).exp();
    transform.translation = transform.translation.lerp(desired, blend);
    // 海面などに押し戻されても注視点は変えない。艦を画面の中央から外さないため。
    let focus: Vec3 = ship_world + heading_direction(heading) * LOOK_AHEAD_M;
    transform.look_at(focus, Vec3::Y);
}
