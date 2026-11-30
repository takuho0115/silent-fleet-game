//! 深海の空間: 漆黒の背景、上方からの弱い青白い光、薄い環境光。

use bevy::light::GlobalAmbientLight;
use bevy::prelude::*;

const BACKGROUND_COLOR: Color = Color::srgb(0.004, 0.012, 0.03);
const AMBIENT_COLOR: Color = Color::srgb(0.25, 0.4, 0.7);
/// 環境光の明るさ。標準の 80 では深海に見えないため落とす。
const AMBIENT_BRIGHTNESS: f32 = 70.0;
const SUNLIGHT_COLOR: Color = Color::srgb(0.55, 0.72, 1.0);
const SUNLIGHT_ILLUMINANCE_LUX: f32 = 3500.0;
/// 光の向き。真上からやや傾ける。
const SUNLIGHT_TILT_RAD: f32 = 0.35;

pub struct EnvironmentPlugin;

impl Plugin for EnvironmentPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(BACKGROUND_COLOR))
            .insert_resource(GlobalAmbientLight {
                color: AMBIENT_COLOR,
                brightness: AMBIENT_BRIGHTNESS,
                ..default()
            })
            .add_systems(Startup, spawn_light);
    }
}

fn spawn_light(mut commands: Commands) {
    commands.spawn((
        DirectionalLight {
            color: SUNLIGHT_COLOR,
            illuminance: SUNLIGHT_ILLUMINANCE_LUX,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2 + SUNLIGHT_TILT_RAD)),
    ));
}
