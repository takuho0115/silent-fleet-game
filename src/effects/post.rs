//! カメラに付ける映像処理。HDR・ブルーム・フィルム調トーンマップ・周辺減光・色収差、WebGPU のビルドでは被写界深度。
//! 値は設計 3.1.4 の初期値（ブルーム 0.15・周辺減光 0.25・色収差 0.004）。品質が変わったときだけ付け替える。
//! フィルムグレインは Bevy 0.20 に部品が無く、WebGL2 でも使える自前のパスは未実装（返却の残課題）。

use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::post_process::effect_stack::{ChromaticAberration, Vignette};
use bevy::prelude::*;

use super::{backend_of, EffectQuality, EffectSettings};
use crate::app::ActiveBackend;
use crate::camera::MainCamera;

const BLOOM_INTENSITY: f32 = 0.15; // primitive-ok: 設計の値
const VIGNETTE_INTENSITY: f32 = 0.25; // primitive-ok: 設計の値
const CHROMATIC_ABERRATION: f32 = 0.004; // primitive-ok: 設計の値

pub(super) fn apply_post(
    mut commands: Commands,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    cameras: Query<Entity, With<MainCamera>>,
    mut applied: Local<Option<(Entity, EffectQuality)>>,
) {
    let Ok(camera) = cameras.single() else {
        return;
    };
    if *applied == Some((camera, settings.quality)) {
        return;
    }
    *applied = Some((camera, settings.quality));
    let profile = settings.profile(backend_of(backend.as_deref()));
    let mut entity = commands.entity(camera);
    entity.insert((Hdr, Tonemapping::BlenderFilmic));
    if profile.bloom {
        entity.insert(Bloom { intensity: BLOOM_INTENSITY, ..Bloom::NATURAL });
    } else {
        entity.remove::<Bloom>();
    }
    if profile.lens_effects {
        entity.insert((
            Vignette { intensity: VIGNETTE_INTENSITY, ..default() },
            ChromaticAberration { intensity: CHROMATIC_ABERRATION, ..default() },
        ));
    } else {
        entity.remove::<(Vignette, ChromaticAberration)>();
    }
    #[cfg(feature = "dof")]
    {
        use bevy::post_process::dof::DepthOfField;
        if profile.depth_of_field {
            entity.insert(DepthOfField::default());
        } else {
            entity.remove::<DepthOfField>();
        }
    }
}

/// ピントを自艦までの距離に追従させる。
#[cfg(feature = "dof")]
pub(super) fn update_focus(
    ship: Query<&Transform, (With<crate::submarine::OwnShip>, Without<MainCamera>)>,
    mut camera: Query<(&Transform, &mut bevy::post_process::dof::DepthOfField), With<MainCamera>>,
) {
    let (Ok(ship), Ok((eye, mut dof))) = (ship.single(), camera.single_mut()) else {
        return;
    };
    let distance: f32 = eye.translation.distance(ship.translation); // primitive-ok: 計算の途中
    if distance.is_finite() {
        dof.focal_distance = distance.max(1.0);
    }
}
