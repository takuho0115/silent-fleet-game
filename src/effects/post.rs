//! カメラに付ける映像処理。HDR・ブルーム・フィルム調トーンマップ・周辺減光・色収差、WebGPU のビルドでは被写界深度。
//! 値は設計 3.1.4 の初期値（ブルーム 0.15・周辺減光 0.25・色収差 0.004）。品質が変わったときだけ付け替える。
//! フィルムグレインは Bevy 0.20 に部品が無く、WebGL2 でも使える自前のパスは未実装（返却の残課題）。

use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::post_process::effect_stack::{ChromaticAberration, Vignette};
use bevy::prelude::*;

use super::{EffectQuality, EffectSettings, backend_of};
use crate::app::ActiveBackend;
use crate::camera::MainCamera;
use crate::units::{Enablement, UnitFraction};

const BLOOM_INTENSITY: UnitFraction = UnitFraction::from_const(0.15);
const VIGNETTE_INTENSITY: UnitFraction = UnitFraction::from_const(0.25);
const CHROMATIC_ABERRATION: UnitFraction = UnitFraction::from_const(0.004);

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
    if profile.bloom == Enablement::Enabled {
        entity.insert(Bloom {
            intensity: BLOOM_INTENSITY.get(),
            ..Bloom::NATURAL
        });
    } else {
        entity.remove::<Bloom>();
    }
    if profile.lens_effects == Enablement::Enabled {
        entity.insert((
            Vignette {
                intensity: VIGNETTE_INTENSITY.get(),
                ..default()
            },
            ChromaticAberration {
                intensity: CHROMATIC_ABERRATION.get(),
                ..default()
            },
        ));
    } else {
        entity.remove::<(Vignette, ChromaticAberration)>();
    }
    #[cfg(feature = "dof")]
    {
        use bevy::post_process::dof::DepthOfField;
        if profile.depth_of_field == Enablement::Enabled {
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
    use crate::units::{Distance, Finite};
    let (Ok(ship), Ok((eye, mut dof))) = (ship.single(), camera.single_mut()) else {
        return;
    };
    let distance = eye.translation.distance(ship.translation);
    if distance.is_finite() {
        let focal: Distance = Distance::saturating(Finite::or_zero(distance.max(1.0)));
        dof.focal_distance = focal.get();
    }
}
