//! 潜水艦を斜め後方から追うカメラ。

use bevy::camera::Projection;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::submarine::Submarine;
use crate::units::{Meters, Seconds};

/// 艦の座標系での追従位置。+Z が艦尾側。
const CHASE_OFFSET_M: Vec3 = Vec3::new(0.0, 42.0, 170.0);
/// 艦首の少し先を見る。
const LOOK_AHEAD_M: Meters = 30.0;
/// 追従の速さ（1/s）。大きいほどカメラの遅れが小さい。
const FOLLOW_RESPONSE_PER_S: f32 = 2.5;
const CAMERA_NEAR_M: Meters = 1.0;
const CAMERA_FAR_M: Meters = 8000.0;
/// カメラが海面から出ないための余裕。
const SURFACE_CLEARANCE_M: Meters = 2.0;
/// 霧で見通しが 5% まで落ちる距離。近距離から急に霞む二乗減衰にする。
const FOG_VISIBILITY_M: Meters = 800.0;
const FOG_COLOR: Color = Color::srgb(0.012, 0.045, 0.11);

#[derive(Component)]
pub struct MainCamera;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera).add_systems(Update, follow_submarine);
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            near: CAMERA_NEAR_M,
            far: CAMERA_FAR_M,
            ..default()
        }),
        Tonemapping::TonyMcMapface,
        DistanceFog {
            color: FOG_COLOR,
            falloff: FogFalloff::from_visibility_squared(FOG_VISIBILITY_M),
            ..default()
        },
        Transform::from_translation(Vec3::new(0.0, -super::submarine::START_DEPTH_M, 0.0) + CHASE_OFFSET_M)
            .looking_at(Vec3::new(0.0, -super::submarine::START_DEPTH_M, 0.0), Vec3::Y),
    ));
}

fn follow_submarine(
    time: Res<Time>,
    submarine: Single<&Transform, (With<Submarine>, Without<MainCamera>)>,
    mut camera: Single<&mut Transform, With<MainCamera>>,
) {
    let dt: Seconds = time.delta_secs();
    let mut desired: Vec3 = submarine.translation + submarine.rotation * CHASE_OFFSET_M;
    desired.y = desired.y.min(-SURFACE_CLEARANCE_M);

    let blend: f32 = 1.0 - (-FOLLOW_RESPONSE_PER_S * dt).exp();
    camera.translation = camera.translation.lerp(desired, blend);

    let focus: Vec3 = submarine.translation + submarine.forward().as_vec3() * LOOK_AHEAD_M;
    camera.look_at(focus, Vec3::Y);
}
