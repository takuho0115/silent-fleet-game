//! C-17 カメラ。自艦を斜め後方から追う。プレイヤーは動かせない（入力の経路を持たない）。

use bevy::camera::Projection;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::effects::finite_point;
use crate::ocean::OceanEnvironment;
use crate::submarine::{OwnShip, OwnShipState};
use crate::units::{
    CameraElevation, Depth, Distance, FieldOfView, Finite, FogVisibility, Heading, HeadingDelta,
    Position, Radians, Seconds, UnitFraction,
};

/// 追従の距離（m）。
const FOLLOW_DISTANCE_M: Distance = Distance::from_const(150.0);
/// 針路の後ろから右へずらす角度（度）。
const SIDE_ANGLE_DEG: HeadingDelta = HeadingDelta::from_const(28.0);
/// 注視点を艦の中央から前方へずらす距離（m）。
const LOOK_AHEAD_M: Distance = Distance::from_const(8.0);
/// 位置の追従の時定数（秒）。
const FOLLOW_TIME_CONSTANT_S: Seconds = Seconds::from_const(0.6);
/// 海面の余裕（m）。
const SURFACE_MARGIN_M: Depth = Depth::from_const(1.5);
/// 海底・氷盤から離す距離（m）。
const TERRAIN_MARGIN_M: Distance = Distance::from_const(2.0);
/// 手持ちの揺れの位置の振幅（m）と周期（秒）。
const SWAY_POSITION_M: Distance = Distance::from_const(0.5);
const SWAY_PERIODS_S: [Seconds; 3] = [
    Seconds::from_const(7.3),
    Seconds::from_const(4.1),
    Seconds::from_const(2.3),
];
const CAMERA_NEAR_M: Distance = Distance::from_const(1.0);
const CAMERA_FAR_M: Distance = Distance::from_const(8000.0);

/// 既定の視程（m）。`FogVisibility` は定数にできないので関数で作る。
pub fn fog_visibility() -> FogVisibility {
    FogVisibility::from_raw_clamped(800.0)
}

#[derive(Component)]
pub struct MainCamera;

/// 艦からのカメラの相対位置の定義（水平角・仰角・距離）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraOffset {
    pub horizontal_deg: HeadingDelta,
    pub elevation_deg: CameraElevation,
    pub distance_m: Distance,
}

/// 制約を適用したあとのカメラの深度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub depth: Depth,
}

/// 斜め後方の相対位置。揺れは位置に足すので、ここは時刻に依らない固定値を返す。
pub fn camera_pose_offset() -> CameraOffset {
    CameraOffset {
        horizontal_deg: SIDE_ANGLE_DEG,
        elevation_deg: CameraElevation::default(),
        distance_m: FOLLOW_DISTANCE_M,
    }
}

/// エンジン座標の高さ（+Y が上）から深度を返す。有限でなければ None（SE-11）。
pub fn depth_at(world: Vec3) -> Option<Depth> {
    let finite: Finite = Finite::new((-world.y).max(0.0)).ok()?;
    Depth::new(finite).ok()
}

/// カメラの希望深度に、氷盤の下面・海底・海面の制約をこの順に当てる。
/// 海面を最後にするのは、海面の上に出る害が最も大きいため。
pub fn constrain_camera(
    wanted: Depth,
    seabed: Option<Depth>,
    ice_underside: Option<Depth>,
) -> CameraPose {
    let raised = ice_underside.map_or(wanted.get(), |ice| {
        wanted.get().max(ice.get() + TERRAIN_MARGIN_M.get())
    });
    let lowered = seabed.map_or(raised, |floor| {
        raised.min(floor.get() - TERRAIN_MARGIN_M.get())
    });
    let depth = lowered.max(SURFACE_MARGIN_M.get());
    CameraPose {
        depth: Depth::from_raw_clamped(depth),
    }
}

/// 艦の位置をエンジンの座標へ。+X が東、+Y が上、-Z が北。
fn to_world(position: Position) -> Vec3 {
    let horizontal = position.horizontal();
    Vec3::new(
        horizontal.east().get(),
        -position.depth().get(),
        -horizontal.north().get(),
    )
}

pub(crate) fn heading_direction(heading: Heading) -> Vec3 {
    let rad = Radians::from_degrees(Finite::or_zero(heading.get()));
    Vec3::new(rad.sin(), 0.0, -rad.cos())
}

fn sway(elapsed: Seconds) -> Vec3 {
    let phase = |period: Seconds, offset: f32| {
        (std::f32::consts::TAU * elapsed.get() / period.get() + offset).sin()
    };
    Vec3::new(
        phase(SWAY_PERIODS_S[0], 0.0),
        phase(SWAY_PERIODS_S[1], 1.3),
        phase(SWAY_PERIODS_S[2], 2.1),
    ) * (SWAY_POSITION_M.get() / 3.0)
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera)
            .add_systems(Update, follow_own_ship.in_set(crate::app::Step::C17Camera));
    }
}

fn spawn_camera(mut commands: Commands) {
    let fov: FieldOfView = FieldOfView::default();
    let visibility: FogVisibility = fog_visibility();
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        // WebGL2 でも使える FXAA。MSAA と重ねない。
        Msaa::Off,
        bevy::anti_alias::fxaa::Fxaa::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: fov.get().to_radians(),
            near: CAMERA_NEAR_M.get(),
            far: CAMERA_FAR_M.get(),
            ..default()
        }),
        bevy::camera::Hdr,
        Tonemapping::BlenderFilmic,
        DistanceFog {
            color: Color::srgb(0.012, 0.045, 0.11),
            falloff: FogFalloff::from_visibility_squared(visibility.get()),
            ..default()
        },
        Transform::from_xyz(0.0, -300.0, FOLLOW_DISTANCE_M.get())
            .looking_at(Vec3::new(0.0, -300.0, 0.0), Vec3::Y),
    ));
}

/// 自艦が無い・値が有限でないときは動かさない（SE-11）。
fn follow_own_ship(
    time: Res<Time>,
    ocean: Option<Res<OceanEnvironment>>,
    ship: Query<&OwnShipState, With<OwnShip>>,
    mut camera: Query<&mut Transform, With<MainCamera>>,
) {
    ship.single()
        .ok()
        .zip(camera.single_mut().ok())
        .into_iter()
        .for_each(|(state, mut transform)| {
            let position: Position = state.position();
            let heading: Heading = state.heading();
            let offset: CameraOffset = camera_pose_offset();
            let elapsed: Seconds = Seconds::saturating(Finite::or_zero(time.elapsed_secs()));
            let elevation: Radians =
                Radians::from_degrees(Finite::or_zero(offset.elevation_deg.get()));
            let back: Heading = Heading::wrap(Finite::or_zero(
                heading.get() + 180.0 - offset.horizontal_deg.get(),
            ));
            let horizontal: Vec3 = heading_direction(back);

            let ship_world: Vec3 = to_world(position);
            let wanted_depth: Depth = Depth::from_raw_clamped(
                state.depth().get() - offset.distance_m.get() * elevation.sin(),
            );
            let (seabed, ice): (Option<Depth>, Option<Depth>) =
                ocean.as_deref().map_or((None, None), |ocean| {
                    (
                        Some(ocean.seabed_depth(position.horizontal())),
                        ocean.ice_underside(position.horizontal()),
                    )
                });
            let pose: CameraPose = constrain_camera(wanted_depth, seabed, ice);

            let mut desired: Vec3 =
                ship_world + horizontal * offset.distance_m.get() * elevation.cos() + sway(elapsed);
            desired.y = -pose.depth.get();
            // 有限な位置にだけ動かす。
            finite_point(desired).into_iter().for_each(|desired| {
                let blend: UnitFraction = UnitFraction::from_raw_clamped(
                    1.0 - (-time.delta_secs() / FOLLOW_TIME_CONSTANT_S.get()).exp(),
                );
                transform.translation = transform.translation.lerp(desired, blend.get());
                // 海面などに押し戻されても注視点は変えない。艦を画面の中央から外さないため。
                let focus: Vec3 = ship_world + heading_direction(heading) * LOOK_AHEAD_M.get();
                transform.look_at(focus, Vec3::Y);
            });
        });
}
