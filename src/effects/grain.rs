//! フィルムグレイン。カメラの前に置いた乗算の板に、毎フレーム違う位置の雑音を当てる。
//! カスタムのレンダーグラフを使わないので、WebGPU と WebGL2 で同じ実装になる。品質の低では外す。
//! 乗算の板はトーンマップの前（HDR の段）に効く。

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use super::{EffectSettings, backend_of, when_enabled};
use crate::app::ActiveBackend;
use crate::camera::MainCamera;
use crate::units::{
    Count, Distance, Enablement, Finite, ItemIndex, NoiseChannel, NoiseSeed, RatePerSecond,
    Seconds, UnitFraction,
};

/// グレインの強さの初期値（設計 3.1.4）。
pub const GRAIN_STRENGTH: UnitFraction = UnitFraction::from_const(0.03);
/// 雑音の模様を替える毎秒の回数。映画の 24 コマに合わせる。
const GRAIN_RATE_HZ: RatePerSecond = RatePerSecond::from_const(24.0);
const GRAIN_TEXTURE_SIZE: Count = Count::from_const(128);
const GRAIN_PLANE_DISTANCE_M: Distance = Distance::from_const(1.5);

/// 品質ごとの強さ。低は 0（外す）。本番は表示の切り替え（`update_grain`）だけで足りるため、検査用に限る。
#[cfg(test)]
pub fn grain_strength(toggle: Enablement) -> UnitFraction {
    match toggle {
        Enablement::Enabled => GRAIN_STRENGTH,
        Enablement::Disabled => UnitFraction::from_const(0.0),
    }
}

/// 時刻（秒）から、模様を替えるコマの番号。同じコマの間は同じ模様。
pub fn grain_frame(elapsed: Seconds) -> NoiseSeed {
    NoiseSeed::new((elapsed.get().max(0.0) * GRAIN_RATE_HZ.get()).floor() as u32) // primitive-ok: 計算の途中
}

/// コマの番号から決まる模様の位置のずれ（0〜1）。
pub fn grain_offset(frame: NoiseSeed) -> Vec2 {
    Vec2::new(
        frame.hash01(NoiseChannel::new(21)).get(),
        frame.hash01(NoiseChannel::new(22)).get(),
    )
}

/// 乗算の係数（0〜1）の 1 画素。雑音 `n`（0〜1）を強さ分だけ暗くする。強さ 0 なら常に 1。
pub fn grain_multiplier(noise: UnitFraction, strength: UnitFraction) -> UnitFraction {
    UnitFraction::from_raw_clamped(1.0 - 2.0 * strength.get() * noise.get()) // primitive-ok: 計算の途中
}

#[derive(Component)]
pub(super) struct GrainPlane;

#[derive(Resource)]
pub(super) struct GrainMaterial(Handle<StandardMaterial>);

fn grain_image() -> Image {
    let side = GRAIN_TEXTURE_SIZE.get();
    let mut data: Vec<u8> = Vec::with_capacity(side * side * 4); // primitive-ok: 外部の API の型（Bevy の Image の data）
    for i in 0..side * side {
        let noise: UnitFraction = NoiseSeed::from(ItemIndex::new(i)).hash01(NoiseChannel::new(5));
        let m: u8 = grain_multiplier(noise, GRAIN_STRENGTH).to_unorm8(); // primitive-ok: 外部の API の型（Bevy の Image の 1 画素）
        data.extend_from_slice(&[m, m, m, 255]);
    }
    let mut image: Image = Image::new(
        Extent3d {
            width: side as u32,
            height: side as u32,
            depth_or_array_layers: 1,
        }, // primitive-ok: 外部の API の型（wgpu の Extent3d）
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
    meshes.zip(materials).zip(images).into_iter().for_each(
        |((mut meshes, mut materials), mut images)| {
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
                        Transform::from_xyz(0.0, 0.0, -GRAIN_PLANE_DISTANCE_M.get()),
                        Visibility::Inherited,
                    ));
                });
            }
        },
    );
}

/// 表示の切り替え（宣言順の添字で引く。有効なら見せる）。
const SHOWN_BY_ENABLEMENT: [Visibility; 2] = [Visibility::Inherited, Visibility::Hidden];

/// 模様の位置を毎コマ動かす。グレインはフィルムの粒なので、一時停止中も動かす（実時間）。
pub(super) fn update_grain(
    time: Option<Res<Time>>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    material: Option<Res<GrainMaterial>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut planes: Query<&mut Visibility, With<GrainPlane>>,
) {
    let enabled: Enablement = settings.profile(backend_of(backend.as_deref())).film_grain;
    let shown: Visibility = SHOWN_BY_ENABLEMENT[enabled as usize];
    for mut visibility in &mut planes {
        visibility.set_if_neq(shown);
    }
    // 無効な品質では模様を動かさない。
    when_enabled(enabled, ())
        .and_then(|()| time.zip(material).zip(materials.as_deref_mut()))
        .into_iter()
        .for_each(|((time, material), materials)| {
            materials
                .get_mut(&material.0)
                .into_iter()
                .for_each(|mut asset| {
                    let elapsed: Seconds =
                        Seconds::saturating(Finite::or_zero(time.elapsed_secs()));
                    let offset: Vec2 = grain_offset(grain_frame(elapsed));
                    asset.uv_transform = bevy::math::Affine2::from_scale_angle_translation(
                        Vec2::new(8.0, 4.5),
                        0.0,
                        offset,
                    );
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uf(v: f32) -> UnitFraction {
        // primitive-ok: 試験の入力
        UnitFraction::from_const(v)
    }

    fn secs(v: f32) -> Seconds {
        // primitive-ok: 試験の入力
        Seconds::from_const(v)
    }

    #[test]
    fn low_quality_has_no_grain() {
        assert_eq!(grain_strength(Enablement::Disabled).get(), 0.0);
        assert_eq!(grain_strength(Enablement::Enabled).get(), 0.03);
    }

    #[test]
    fn frame_changes_at_24_hz_and_holds_between() {
        assert_eq!(grain_frame(secs(0.0)).get(), 0);
        assert_eq!(grain_frame(secs(0.04)).get(), 0);
        assert_eq!(grain_frame(secs(1.0)).get(), 24);
        assert!(grain_frame(secs(1.1)).get() > grain_frame(secs(1.0)).get());
    }

    #[test]
    fn offset_is_stable_per_frame_and_varies_between_frames() {
        assert_eq!(
            grain_offset(NoiseSeed::new(7)),
            grain_offset(NoiseSeed::new(7))
        );
        assert_ne!(
            grain_offset(NoiseSeed::new(7)),
            grain_offset(NoiseSeed::new(8))
        );
        for f in 0..200_u32 {
            let o: Vec2 = grain_offset(NoiseSeed::new(f));
            assert!((0.0..1.0).contains(&o.x) && (0.0..1.0).contains(&o.y));
        }
    }

    #[test]
    fn multiplier_darkens_by_at_most_twice_the_strength() {
        assert_eq!(grain_multiplier(uf(0.0), uf(0.03)).get(), 1.0);
        assert!((grain_multiplier(uf(1.0), uf(0.03)).get() - 0.94).abs() < 1e-6);
        assert_eq!(grain_multiplier(uf(0.7), uf(0.0)).get(), 1.0);
        // 値の型で 1 を超える雑音は作れないため、上限（雑音 1・強さ 0.5）で 0 に収まることを確かめる。
        assert!((0.0..=1.0).contains(&grain_multiplier(uf(1.0), uf(0.5)).get()));
    }
}
