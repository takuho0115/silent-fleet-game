//! SILENT FLEET: YAMATO のコア。Bevy アプリの組み立てと、JS ブリッジの入口。

pub mod acoustics;
pub mod bridge;
pub mod camera;
mod environment;
pub mod submarine;
pub mod terrain;
pub mod units;

use bevy::asset::AssetMetaCheck;
use bevy::prelude::*;
use bevy::window::WindowPlugin;
use bevy_rapier3d::prelude::{NoUserData, RapierPhysicsPlugin, TimestepMode};
use std::time::Duration;

/// bridge-protocol.md が定める canvas の CSS セレクタ。
const CANVAS_SELECTOR: &str = "#bevy-canvas";

/// 1 フレームで進める物理時間の上限。rapier 既定の 1/60 秒だと、
/// フレームレートが 60fps を下回るたびに物理が実時間より遅れ、ソフトウェア描画では艦がほとんど動かない。
pub const PHYSICS_MAX_STEP_S: f32 = 1.0;
/// 1 フレームの物理を刻む数。長いフレームでも接触と制御が荒れないようにする。
pub const PHYSICS_SUBSTEPS: usize = 8;

/// 実時間 `real_dt_s` のフレームで進む物理時間。
pub fn simulated_step_s(real_dt_s: f32) -> f32 {
    real_dt_s.min(PHYSICS_MAX_STEP_S)
}

pub fn physics_timestep_mode() -> TimestepMode {
    TimestepMode::Variable { max_dt: PHYSICS_MAX_STEP_S, time_scale: 1.0, substeps: PHYSICS_SUBSTEPS }
}

pub fn build_app() -> App {
    let mut app: App = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "SILENT FLEET: YAMATO".to_owned(),
                    canvas: Some(CANVAS_SELECTOR.to_owned()),
                    fit_canvas_to_parent: true,
                    // ブラウザのショートカット（リロードなど）を奪わない。
                    prevent_default_event_handling: false,
                    ..default()
                }),
                ..default()
            })
            // 埋め込みアセットしか使わないので、.meta の取得で 404 を出さない。
            .set(AssetPlugin { meta_check: AssetMetaCheck::Never, ..default() }),
    )
    .insert_resource(physics_timestep_mode())
    // Bevy の時間も既定では 1 フレーム 0.25 秒で頭打ちになり、遅いフレームで時間が遅れる。
    .insert_resource(Time::<Virtual>::from_max_delta(Duration::from_secs_f32(PHYSICS_MAX_STEP_S)))
    .add_plugins(RapierPhysicsPlugin::<NoUserData>::default())
    .add_plugins((
        environment::EnvironmentPlugin,
        terrain::TerrainPlugin,
        submarine::SubmarinePlugin,
        camera::CameraPlugin,
        bridge::BridgePlugin,
    ));
    app
}

pub fn run() {
    build_app().run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use bevy_rapier3d::prelude::{GravityScale, RigidBody, Velocity};

    const COAST_SPEED_MPS: f32 = 10.0;
    const SIMULATED_SECONDS: f32 = 40.0;

    /// 一定の速度で進む物体を、指定したフレーム間隔で `SIMULATED_SECONDS` 分の実時間だけ回し、進んだ距離を返す。
    fn distance_after(frame_dt_s: f32) -> f32 {
        let mut app: App = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin))
            .insert_resource(physics_timestep_mode())
            .insert_resource(Time::<Virtual>::from_max_delta(Duration::from_secs_f32(PHYSICS_MAX_STEP_S)))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(frame_dt_s)))
            .add_plugins(RapierPhysicsPlugin::<NoUserData>::default());
        let body: Entity = app
            .world_mut()
            .spawn((
                Transform::IDENTITY,
                RigidBody::Dynamic,
                GravityScale(0.0),
                Velocity { linear: Vec3::X * COAST_SPEED_MPS, angular: Vec3::ZERO },
                bevy_rapier3d::prelude::Collider::ball(1.0),
            ))
            .id();
        app.finish();
        app.cleanup();
        let frames: usize = (SIMULATED_SECONDS / frame_dt_s).round() as usize + 1;
        for _ in 0..frames {
            app.update();
        }
        app.world().get::<Transform>(body).expect("transform").translation.x
    }

    #[test]
    fn simulated_step_follows_real_time_down_to_one_fps() {
        assert!((simulated_step_s(1.0 / 60.0) - 1.0 / 60.0).abs() < 1e-6);
        assert!((simulated_step_s(0.5) - 0.5).abs() < 1e-6);
        assert!((simulated_step_s(5.0) - PHYSICS_MAX_STEP_S).abs() < 1e-6);
    }

    #[test]
    fn physics_keeps_up_with_real_time_at_low_frame_rates() {
        let expected: f32 = COAST_SPEED_MPS * SIMULATED_SECONDS;
        for frame_dt_s in [1.0 / 60.0, 0.1, 0.5, 0.8] {
            let distance: f32 = distance_after(frame_dt_s);
            assert!(
                (distance - expected).abs() < expected * 0.05,
                "frame_dt={frame_dt_s}: moved {distance} m, expected about {expected} m"
            );
        }
    }
}
