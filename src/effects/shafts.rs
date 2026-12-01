//! 海面から差す光芒。板ポリゴン（カード）を海面から斜めに重ねる。WebGPU と WebGL2 で同じ実装（設計 3.1.3）。
//! 強さはカメラの深度で弱まり（20 m 以浅で最大、160 m 以深で 0）、氷盤の下ではさらに弱まる。

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use super::motion::{ice_shaft_factor, wrap_around};
use super::{EffectSettings, backend_of, finite_point, when_inside};
use crate::app::ActiveBackend;
use crate::camera::{MainCamera, depth_at};
use crate::environment::{shaft_strength, water_state};
use crate::ocean::OceanEnvironment;
use crate::units::{
    Count, Depth, Distance, Finite, HorizontalPosition, ItemIndex, NoiseChannel, NoiseSeed,
    SignedMetres, UnitFraction,
};

const SHAFT_POOL: Count = Count::from_const(24);
const SHAFT_HALF_M: Distance = Distance::from_const(220.0);
const SHAFT_HEIGHT_M: Distance = Distance::from_const(200.0);
/// 光の傾き。真上から少しだけ斜めにする。
const SHAFT_TILT: Vec3 = Vec3::new(0.18, 1.0, 0.1);
const SHAFT_TEXTURE_W: Count = Count::from_const(32);
const SHAFT_TEXTURE_H: Count = Count::from_const(128);
const SHAFT_ALPHA: UnitFraction = UnitFraction::from_const(0.22);
/// 色の係数。氷盤の下では青白くする（0.7）。氷盤が無いときは 1。
const TINT_UNDER_ICE: UnitFraction = UnitFraction::from_const(0.7);
const TINT_OPEN_WATER: UnitFraction = UnitFraction::from_const(1.0);

#[derive(Component)]
pub(super) struct ShaftCard {
    slot: ItemIndex,
}

#[derive(Resource)]
pub(super) struct ShaftMaterial(Handle<StandardMaterial>);

/// 光芒 1 本の断面。`u` は幅方向、`v` は海面（0）から下端（1）への長さ方向。
pub fn shaft_profile(u: UnitFraction, v: UnitFraction) -> UnitFraction {
    let edge = 1.0 - (2.0 * u.get() - 1.0).abs();
    let across = edge * edge * (3.0 - 2.0 * edge);
    let top_fade = (v.get() / 0.04).clamp(0.0, 1.0);
    let along = (1.0 - v.get()).clamp(0.0, 1.0).powf(1.6);
    UnitFraction::from_raw_clamped(across * top_fade * along)
}

/// 光の軸まわりにだけ回す板の基底（x, y, z）。y は光の軸（海面の側）、z はカメラの方を向く。
pub fn shaft_basis(axis_up: Vec3, to_camera: Vec3) -> (Vec3, Vec3, Vec3) {
    let y: Vec3 = axis_up.normalize_or(Vec3::Y);
    let flat: Vec3 = to_camera - y * to_camera.dot(y);
    let z: Vec3 = if flat.length_squared() < 1e-6 {
        y.any_orthonormal_vector()
    } else {
        flat.normalize()
    };
    let x: Vec3 = y.cross(z);
    (x, y, z)
}

fn shaft_image() -> Image {
    let mut data: Vec<u8> = Vec::with_capacity(SHAFT_TEXTURE_W.get() * SHAFT_TEXTURE_H.get() * 4); // primitive-ok: 外部の API の型（Bevy の Image の data）
    for row in 0..SHAFT_TEXTURE_H.get() {
        for column in 0..SHAFT_TEXTURE_W.get() {
            let u: UnitFraction = UnitFraction::from_raw_clamped(
                (column as f32 + 0.5) / SHAFT_TEXTURE_W.get() as f32,
            ); // primitive-ok: 計算の途中
            let v: UnitFraction =
                UnitFraction::from_raw_clamped((row as f32 + 0.5) / SHAFT_TEXTURE_H.get() as f32); // primitive-ok: 計算の途中
            let alpha: u8 = (shaft_profile(u, v).get() * 255.0) as u8; // primitive-ok: 外部の API の型（Bevy の Image の 1 画素）
            data.extend_from_slice(&[255, 255, 255, alpha]);
        }
    }
    Image::new(
        Extent3d {
            width: SHAFT_TEXTURE_W.get() as u32,
            height: SHAFT_TEXTURE_H.get() as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub(super) fn spawn_shafts(
    mut commands: Commands,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
    images: Option<ResMut<Assets<Image>>>,
) {
    meshes.zip(materials).zip(images).into_iter().for_each(
        |((mut meshes, mut materials), mut images)| {
            let texture: Handle<Image> = images.add(shaft_image());
            let material: Handle<StandardMaterial> = materials.add(StandardMaterial {
                base_color: Color::linear_rgba(0.6, 0.85, 1.0, 0.0),
                base_color_texture: Some(texture),
                unlit: true,
                alpha_mode: AlphaMode::Add,
                double_sided: true,
                cull_mode: None,
                ..default()
            });
            let card: Handle<Mesh> = meshes.add(Rectangle::new(1.0, 1.0));
            for slot in 0..SHAFT_POOL.get() {
                commands.spawn((
                    ShaftCard {
                        slot: ItemIndex::new(slot),
                    },
                    Mesh3d(card.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::default(),
                    Visibility::Hidden,
                ));
            }
            commands.insert_resource(ShaftMaterial(material));
        },
    );
}

pub(super) fn update_shafts(
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    ocean: Option<Res<OceanEnvironment>>,
    material: Option<Res<ShaftMaterial>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    camera: Query<&Transform, (With<MainCamera>, Without<ShaftCard>)>,
    mut cards: Query<(&ShaftCard, &mut Transform, &mut Visibility)>,
) {
    // カメラが無いときと、位置・深度が有限でないときは動かさない（SE-11）。
    let frame: Option<(Vec3, Depth)> =
        camera
            .single()
            .ok()
            .map(|eye| eye.translation)
            .and_then(|center| {
                finite_point(center)
                    .and_then(depth_at)
                    .map(|depth| (center, depth))
            });
    let profile = settings.profile(backend_of(backend.as_deref()));
    frame.into_iter().for_each(|(center, depth)| {
        let ice: Option<Depth> = ocean.as_deref().and_then(|ocean| {
            let east: Finite = Finite::new(center.x).ok()?;
            let north: Finite = Finite::new(-center.z).ok()?;
            ocean.ice_underside(HorizontalPosition::new(east, north))
        });
        let strength: UnitFraction = UnitFraction::from_raw_clamped(
            shaft_strength(depth).get() * ice_shaft_factor(ice).get(),
        );
        let active: Count = if strength.get() > 0.01 {
            Count::of_len(profile.shaft_cards.get().min(SHAFT_POOL.get()))
        } else {
            Count::ZERO
        };

        material
            .as_deref()
            .zip(materials.as_deref_mut())
            .and_then(|(handle, materials)| materials.get_mut(&handle.0))
            .into_iter()
            .for_each(|mut asset| {
                let sun = water_state(depth).sun_color;
                // 氷盤の下では青白くする。
                let tint: UnitFraction = ice.map_or(TINT_OPEN_WATER, |_| TINT_UNDER_ICE);
                asset.base_color = Color::linear_rgba(
                    sun.red.get() * tint.get(),
                    sun.green.get(),
                    sun.blue.get(),
                    strength.get() * SHAFT_ALPHA.get(),
                );
            });

        let axis: Vec3 = SHAFT_TILT.normalize();
        for (card, mut transform, mut visibility) in &mut cards {
            // 数の外の板は隠す。
            when_inside(card.slot.containment_in(active), ())
                .map(|()| {
                    let seed: NoiseSeed = NoiseSeed::from(card.slot);
                    let half = SHAFT_HALF_M.get();
                    let metres = |raw| SignedMetres::from_finite(Finite::or_zero(raw));
                    let base: Vec3 = Vec3::new(
                        (seed.hash01(NoiseChannel::new(11)).get() * 2.0 - 1.0) * half,
                        0.0,
                        (seed.hash01(NoiseChannel::new(12)).get() * 2.0 - 1.0) * half,
                    );
                    let top: Vec3 = Vec3::new(
                        wrap_around(metres(base.x), metres(center.x), SHAFT_HALF_M).get(),
                        0.0,
                        wrap_around(metres(base.z), metres(center.z), SHAFT_HALF_M).get(),
                    );
                    let width: Distance = Distance::saturating(Finite::or_zero(
                        25.0 + seed.hash01(NoiseChannel::new(13)).get() * 45.0, // primitive-ok: 計算の途中
                    ));
                    let (x, y, z) = shaft_basis(axis, center - top);
                    transform.translation = top - y * (SHAFT_HEIGHT_M.get() / 2.0);
                    transform.rotation = Quat::from_mat3(&Mat3::from_cols(x, y, z));
                    transform.scale = Vec3::new(width.get(), SHAFT_HEIGHT_M.get(), 1.0);
                    visibility.set_if_neq(Visibility::Inherited);
                })
                .unwrap_or_else(|| {
                    visibility.set_if_neq(Visibility::Hidden);
                });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_is_soft_at_edges_and_fades_toward_the_bottom() {
        let p = |u: f32, v: f32| {
            shaft_profile(UnitFraction::from_const(u), UnitFraction::from_const(v)).get()
        }; // primitive-ok: 試験の入力
        assert_eq!(p(0.0, 0.5), 0.0);
        assert_eq!(p(1.0, 0.5), 0.0);
        assert!(p(0.5, 0.2) > p(0.5, 0.8));
        assert_eq!(p(0.5, 1.0), 0.0);
        assert_eq!(p(0.5, 0.0), 0.0);
    }

    #[test]
    fn basis_is_orthonormal_and_faces_the_camera() {
        let to_camera: Vec3 = Vec3::new(40.0, -20.0, 90.0);
        let (x, y, z) = shaft_basis(Vec3::new(0.1, 1.0, 0.3), to_camera);
        assert!(x.dot(y).abs() < 1e-4 && y.dot(z).abs() < 1e-4 && x.dot(z).abs() < 1e-4);
        assert!(
            (x.length() - 1.0).abs() < 1e-4
                && (y.length() - 1.0).abs() < 1e-4
                && (z.length() - 1.0).abs() < 1e-4
        );
        assert!(z.dot(to_camera) > 0.0);
    }

    #[test]
    fn basis_survives_a_camera_directly_along_the_axis() {
        let (x, _, z) = shaft_basis(Vec3::Y, Vec3::new(0.0, 5.0, 0.0));
        assert!(x.length() > 0.99 && z.length() > 0.99);
    }

    #[test]
    fn shafts_fade_with_depth_and_vanish_below_160_m() {
        use crate::units::Depth;
        let d = |m: f32| Depth::new(Finite::new(m).expect("有限")).expect("0 以上"); // primitive-ok: 試験の入力
        assert!(shaft_strength(d(20.0)).get() > shaft_strength(d(90.0)).get());
        assert_eq!(shaft_strength(d(170.0)).get(), 0.0);
    }

    // 氷盤の有無ごとの期待する値を、網羅の match で別に書いたもの。
    #[test]
    fn tint_matches_the_expected_values_for_each_case() {
        for under_ice in [false, true] {
            let expected: f32 = match under_ice {
                true => 0.7,
                false => 1.0,
            };
            let tint: UnitFraction = if under_ice {
                TINT_UNDER_ICE
            } else {
                TINT_OPEN_WATER
            };
            assert_eq!(tint.get(), expected, "{under_ice}");
        }
    }
}
