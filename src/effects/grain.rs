//! フィルムグレイン。カメラの前に置いた乗算の板に、毎フレーム違う位置の雑音を当てる。
//! カスタムのレンダーグラフを使わないので、WebGPU と WebGL2 で同じ実装になる。品質の低では外す。
//! 乗算の板はトーンマップの前（HDR の段）に効く。

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use super::motion::hash01;
use super::{backend_of, EffectSettings};
use crate::app::ActiveBackend;
use crate::camera::MainCamera;

/// グレインの強さの初期値（設計 3.1.4）。
pub const GRAIN_STRENGTH: f32 = 0.03; // primitive-ok: 設計の値
/// 雑音の模様を替える毎秒の回数。映画の 24 コマに合わせる。
const GRAIN_RATE_HZ: f32 = 24.0; // primitive-ok: 初期値
const GRAIN_TEXTURE_SIZE: usize = 128; // primitive-ok: 画素数
const GRAIN_PLANE_DISTANCE_M: f32 = 1.5; // primitive-ok: 初期値

/// 品質ごとの強さ。低は 0（外す）。
pub fn grain_strength(enabled: bool) -> f32 { // primitive-ok: 効果の有無と強さ
    if enabled { GRAIN_STRENGTH } else { 0.0 }
}

/// 時刻（秒）から、模様を替えるコマの番号。同じコマの間は同じ模様。
pub fn grain_frame(seconds: f32) -> u32 { // primitive-ok: 計算の入出力
    (seconds.max(0.0) * GRAIN_RATE_HZ).floor() as u32
}

/// コマの番号から決まる模様の位置のずれ（0〜1）。
pub fn grain_offset(frame: u32) -> Vec2 { // primitive-ok: 乱数の種
    Vec2::new(hash01(frame, 21), hash01(frame, 22))
}

/// 乗算の係数（0〜1）の 1 画素。雑音 `n`（0〜1）を強さ分だけ暗くする。強さ 0 なら常に 1。
pub fn grain_multiplier(noise: f32, strength: f32) -> f32 { // primitive-ok: 計算の入出力
    (1.0 - 2.0 * strength * noise.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

#[derive(Component)]
pub(super) struct GrainPlane;

#[derive(Resource)]
pub(super) struct GrainMaterial(Handle<StandardMaterial>);

fn grain_image() -> Image {
    let mut data: Vec<u8> = Vec::with_capacity(GRAIN_TEXTURE_SIZE * GRAIN_TEXTURE_SIZE * 4);
    for i in 0..GRAIN_TEXTURE_SIZE * GRAIN_TEXTURE_SIZE {
        let m: u8 = (grain_multiplier(hash01(i as u32, 5), GRAIN_STRENGTH) * 255.0).round() as u8; // primitive-ok: 画素の値
        data.extend_from_slice(&[m, m, m, 255]);
    }
    let mut image: Image = Image::new(
        Extent3d { width: GRAIN_TEXTURE_SIZE as u32, height: GRAIN_TEXTURE_SIZE as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..default()
    });
    image
}

/// カメラができたら、その子として板を 1 枚付ける。
pub(super) fn spawn_grain(
    mut commands: Commands,
    cameras: Query<Entity, Added<MainCamera>>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
    images: Option<ResMut<Assets<Image>>>,
) {
    let (Some(mut meshes), Some(mut materials), Some(mut images)) = (meshes, materials, images) else {
        return;
    };
    for camera in &cameras {
        let material: Handle<StandardMaterial> = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(images.add(grain_image())),
            unlit: true,
            fog_enabled: false,
            alpha_mode: AlphaMode::Multiply,
            cull_mode: None,
            uv_transform: bevy::math::Affine2::from_scale(Vec2::new(8.0, 4.5)),
            ..default()
        });
        commands.insert_resource(GrainMaterial(material.clone()));
        commands.entity(camera).with_children(|children| {
            children.spawn((
                GrainPlane,
                Mesh3d(meshes.add(Rectangle::new(8.0, 4.5))),
                MeshMaterial3d(material),
                Transform::from_xyz(0.0, 0.0, -GRAIN_PLANE_DISTANCE_M),
                Visibility::Inherited,
            ));
        });
    }
}

/// 模様の位置を毎コマ動かす。グレインはフィルムの粒なので、一時停止中も動かす（実時間）。
pub(super) fn update_grain(
    time: Option<Res<Time>>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    material: Option<Res<GrainMaterial>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut planes: Query<&mut Visibility, With<GrainPlane>>,
) {
    let enabled: bool = settings.profile(backend_of(backend.as_deref())).film_grain; // primitive-ok: 効果の有無
    for mut visibility in &mut planes {
        visibility.set_if_neq(if enabled { Visibility::Inherited } else { Visibility::Hidden });
    }
    if !enabled {
        return;
    }
    let (Some(time), Some(material), Some(materials)) = (time, material, materials.as_deref_mut()) else {
        return;
    };
    if let Some(mut asset) = materials.get_mut(&material.0) {
        let offset: Vec2 = grain_offset(grain_frame(time.elapsed_secs()));
        asset.uv_transform = bevy::math::Affine2::from_scale_angle_translation(Vec2::new(8.0, 4.5), 0.0, offset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_quality_has_no_grain() {
        assert_eq!(grain_strength(false), 0.0);
        assert_eq!(grain_strength(true), 0.03);
    }

    #[test]
    fn frame_changes_at_24_hz_and_holds_between() {
        assert_eq!(grain_frame(0.0), 0);
        assert_eq!(grain_frame(0.04), 0);
        assert_eq!(grain_frame(1.0), 24);
        assert!(grain_frame(1.1) > grain_frame(1.0));
        assert_eq!(grain_frame(-3.0), 0);
    }

    #[test]
    fn offset_is_stable_per_frame_and_varies_between_frames() {
        assert_eq!(grain_offset(7), grain_offset(7));
        assert_ne!(grain_offset(7), grain_offset(8));
        for f in 0..200 {
            let o: Vec2 = grain_offset(f);
            assert!((0.0..1.0).contains(&o.x) && (0.0..1.0).contains(&o.y));
        }
    }

    #[test]
    fn multiplier_darkens_by_at_most_twice_the_strength() {
        assert_eq!(grain_multiplier(0.0, 0.03), 1.0);
        assert!((grain_multiplier(1.0, 0.03) - 0.94).abs() < 1e-6);
        assert_eq!(grain_multiplier(0.7, 0.0), 1.0);
        assert!((0.0..=1.0).contains(&grain_multiplier(5.0, 0.5)));
    }
}
