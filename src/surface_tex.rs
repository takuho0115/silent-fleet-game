//! 艦体の質感を起動時に計算で作る（外部ファイルなし）。吸音タイルの目地、汚れ、塗装の剥げ、濡れたつやのムラを、
//! 継ぎ目なく並べられる 3 枚（色の係数・法線・粗さと金属度）にする。

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::effects::EffectQuality;
use crate::units::{Count, Finite, LatticeCoord, NoiseSeed, Ratio, UnitFraction};

/// メッシュの分割とテクスチャの大きさの段階。品質の低で落とす。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailLevel {
    Reduced,
    Standard,
}

/// 品質から段階へ（行は品質の宣言順。低だけ落とす）。
const DETAIL_OF_QUALITY: [DetailLevel; 3] = [
    DetailLevel::Reduced,
    DetailLevel::Standard,
    DetailLevel::Standard,
];
/// 段階ごとの質感の一辺の画素数と、雑音の重ね数（宣言順の添字で引く）。
const TEXTURE_SIZES: [Count; 2] = [Count::from_const(64), Count::from_const(256)];
const OCTAVES: [Count; 2] = [Count::from_const(2), Count::from_const(4)];

/// 段階ごとの分割数の増減（宣言順の添字で引く）。
const SCALE_RULES: [fn(Count) -> Count; 2] = [scale_reduced, scale_standard];

fn scale_reduced(base: Count) -> Count {
    Count::of_len((base.get() * 2 / 3).max(4))
}

fn scale_standard(base: Count) -> Count {
    Count::of_len(base.get() * 3 / 2)
}

impl DetailLevel {
    /// 全部の段階（表の長さと添字の確認に使う）。
    pub const ALL: [DetailLevel; 2] = [DetailLevel::Reduced, DetailLevel::Standard];

    pub fn from_quality(quality: EffectQuality) -> DetailLevel {
        DETAIL_OF_QUALITY[quality as usize]
    }

    /// 設計の分割数を、段階に合わせて増減する。標準は 1.5 倍、低は 2/3。
    pub fn scale_count(self, base: Count) -> Count {
        (SCALE_RULES[self as usize])(base)
    }

    /// 質感 1 枚の一辺の画素数。
    pub fn texture_size(self) -> Count {
        TEXTURE_SIZES[self as usize]
    }

    fn octaves(self) -> Count {
        OCTAVES[self as usize]
    }
}

/// 艦体の材質に付ける 3 枚。
pub struct SurfaceTextures {
    pub color: Handle<Image>,
    pub normal: Handle<Image>,
    pub metallic_roughness: Handle<Image>,
}

/// 辺ごとのタイルの数。画像 1 枚にこれだけ並べて、UV の倍率でさらに敷き詰める。
const TILES_PER_SIDE: Ratio = Ratio::from_const(4.0);

/// 周期 `period` で繰り返す値の雑音（0〜1）。
fn value_noise(x: Finite, y: Finite, period: Count, seed: NoiseSeed) -> UnitFraction {
    let (x, y) = (x.get(), y.get());
    let period = period.get() as i32;
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let at = |dx: i32, dy: i32| {
        seed.hash_lattice(
            LatticeCoord::new((xi as i32 + dx).rem_euclid(period)),
            LatticeCoord::new((yi as i32 + dy).rem_euclid(period)),
        )
        .get()
    };
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * sx;
    let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * sx;
    UnitFraction::from_raw_clamped(top + (bottom - top) * sy)
}

/// 周期をそろえて重ねた雑音（0〜1）。u・v は 0〜1 で 1 周する。
fn fbm(u: Finite, v: Finite, base_period: Count, octaves: Count, seed: NoiseSeed) -> UnitFraction {
    let (u, v) = (u.get(), v.get());
    let (mut sum, mut amp, mut norm) = (0.0_f32, 0.5_f32, 0.0_f32);
    let mut period = base_period;
    for o in 0..octaves.get() as u32 {
        let noise = value_noise(
            Finite::or_zero(u * period.get() as f32),
            Finite::or_zero(v * period.get() as f32),
            period,
            NoiseSeed::new(seed.get() + o),
        );
        sum += amp * noise.get();
        norm += amp;
        amp *= 0.5;
        period = Count::of_len(period.get() * 2);
    }
    UnitFraction::from_raw_clamped(sum / norm)
}

fn smoothstep(a: UnitFraction, b: UnitFraction, x: UnitFraction) -> UnitFraction {
    let t = ((x.get() - a.get()) / (b.get() - a.get())).clamp(0.0, 1.0);
    UnitFraction::from_raw_clamped(t * t * (3.0 - 2.0 * t))
}

/// タイルの目地を凹みとした高さ（0〜1）。
fn height(u: Finite, v: Finite, octaves: Count) -> UnitFraction {
    let (gx, gy) = (
        u.get() * TILES_PER_SIDE.get(),
        v.get() * TILES_PER_SIDE.get(),
    );
    let (fx, fy) = (gx - gx.floor(), gy - gy.floor());
    let edge = fx.min(1.0 - fx).min(fy).min(1.0 - fy);
    let groove = smoothstep(
        UnitFraction::from_const(0.0),
        UnitFraction::from_const(0.07),
        UnitFraction::from_raw_clamped(edge),
    );
    let tile = NoiseSeed::new(11).hash_lattice(
        LatticeCoord::new(gx.floor() as i32 % 4),
        LatticeCoord::new(gy.floor() as i32 % 4),
    );
    let micro = fbm(
        Finite::or_zero(u.get()),
        Finite::or_zero(v.get()),
        Count::from_const(16),
        octaves,
        NoiseSeed::new(5),
    );
    UnitFraction::from_raw_clamped(groove.get() * 0.7 + tile.get() * 0.06 + micro.get() * 0.24)
}

// primitive-ok: 外部の API の型（Bevy の Image::new が受ける画素の列）
fn finish(size: Count, data: Vec<u8>) -> Image {
    // primitive-ok: 外部の API の型（Bevy の Image::new の data、wgpu の Rgba8Unorm）
    let side = size.get() as u32;
    let mut image: Image = Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: bevy::image::ImageFilterMode::Linear,
        min_filter: bevy::image::ImageFilterMode::Linear,
        mipmap_filter: bevy::image::ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
}

/// 3 枚の画像の画素。色の係数は 0.55〜1.0 の範囲で、基準の色に掛ける。
// primitive-ok: 外部の API の型（Bevy の Image::new が受ける画素の列）
pub fn generate_pixels(size: Count, octaves: Count) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    // primitive-ok: 外部の API の型（Bevy の Image の data の画素列）
    let side = size.get();
    let mut color: Vec<u8> = Vec::with_capacity(side * side * 4); // primitive-ok: 外部の API の型（Bevy の Image の data）
    let mut normal: Vec<u8> = Vec::with_capacity(side * side * 4); // primitive-ok: 外部の API の型（Bevy の Image の data）
    let mut mr: Vec<u8> = Vec::with_capacity(side * side * 4); // primitive-ok: 外部の API の型（Bevy の Image の data）
    let d = UnitFraction::from_raw_clamped(1.0 / side as f32);
    let strength = 1.8 * side as f32 / 64.0 * 0.5;
    let fin = |raw: f32| Finite::or_zero(raw);
    for py in 0..side {
        for px in 0..side {
            let u = (px as f32 + 0.5) * d.get();
            let v = (py as f32 + 0.5) * d.get();
            let h = height(fin(u), fin(v), octaves);
            let dhx = height(fin(u + d.get()), fin(v), octaves).get()
                - height(fin(u - d.get()), fin(v), octaves).get();
            let dhy = height(fin(u), fin(v + d.get()), octaves).get()
                - height(fin(u), fin(v - d.get()), octaves).get();
            let n = Vec3::new(-dhx * strength, -dhy * strength, 1.0).normalize();
            normal.extend_from_slice(&[
                UnitFraction::from_raw_clamped(n.x * 0.5 + 0.5).to_unorm8(),
                UnitFraction::from_raw_clamped(n.y * 0.5 + 0.5).to_unorm8(),
                UnitFraction::from_raw_clamped(n.z * 0.5 + 0.5).to_unorm8(),
                255,
            ]);

            let dirt = fbm(
                fin(u),
                fin(v),
                Count::from_const(3),
                octaves,
                NoiseSeed::new(21),
            );
            let streak = fbm(
                fin(u * 0.5 + 0.25),
                fin(v * 2.0),
                Count::from_const(2),
                octaves,
                NoiseSeed::new(31),
            );
            let wear = smoothstep(
                UnitFraction::from_const(0.58),
                UnitFraction::from_const(0.72),
                fbm(
                    fin(u),
                    fin(v),
                    Count::from_const(4),
                    octaves,
                    NoiseSeed::new(41),
                ),
            );
            let wet = smoothstep(
                UnitFraction::from_const(0.5),
                UnitFraction::from_const(0.7),
                fbm(
                    fin(u),
                    fin(v),
                    Count::from_const(2),
                    octaves,
                    NoiseSeed::new(51),
                ),
            );
            let crevice = smoothstep(
                UnitFraction::from_const(0.1),
                UnitFraction::from_const(0.5),
                h,
            );
            let shade =
                (0.72 + 0.34 * dirt.get() - 0.12 * streak.get()) * (0.65 + 0.35 * crevice.get());
            // 塗装の剥げは、下地の赤茶へ寄せる。
            let (r, g, b) = (
                shade * (1.0 + 0.14 * wear.get()),
                shade * (1.0 - 0.06 * wear.get()),
                shade * (1.0 - 0.2 * wear.get()),
            );
            color.extend_from_slice(&[
                UnitFraction::from_raw_clamped(r).to_unorm8(),
                UnitFraction::from_raw_clamped(g).to_unorm8(),
                UnitFraction::from_raw_clamped(b).to_unorm8(),
                255,
            ]);

            let rough = UnitFraction::from_raw_clamped(
                (0.58 + 0.3 * (0.5 - dirt.get()) + 0.2 * (1.0 - crevice.get()))
                    * (1.0 - 0.6 * wet.get()),
            );
            let metal = UnitFraction::from_raw_clamped(0.28 + 0.3 * wear.get());
            mr.extend_from_slice(&[255, rough.to_unorm8(), metal.to_unorm8(), 255]);
        }
    }
    (color, normal, mr)
}

/// 起動時に 1 度だけ作る。
pub fn build_surface_textures(images: &mut Assets<Image>, detail: DetailLevel) -> SurfaceTextures {
    let size = detail.texture_size();
    let (color, normal, mr) = generate_pixels(size, detail.octaves());
    SurfaceTextures {
        color: images.add(finish(size, color)),
        normal: images.add(finish(size, normal)),
        metallic_roughness: images.add(finish(size, mr)),
    }
}

/// 艦体用の材質。基準の色・金属度・粗さは画像の値に掛かる（金属度と粗さは 1 にして画像の値をそのまま使う）。
pub fn textured_material(
    textures: &SurfaceTextures,
    base_color: Color,
    emissive: LinearRgba,
    uv_scale: Vec2,
) -> StandardMaterial {
    StandardMaterial {
        base_color,
        base_color_texture: Some(textures.color.clone()),
        normal_map_texture: Some(textures.normal.clone()),
        metallic_roughness_texture: Some(textures.metallic_roughness.clone()),
        metallic: 1.0,
        perceptual_roughness: 1.0,
        emissive,
        uv_transform: bevy::math::Affine2::from_scale(uv_scale),
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_have_expected_length_and_normals_point_outward() {
        let (color, normal, mr) = generate_pixels(Count::from_const(32), Count::from_const(2));
        assert_eq!(color.len(), 32 * 32 * 4);
        assert_eq!(normal.len(), color.len());
        assert_eq!(mr.len(), color.len());
        assert!(normal.chunks(4).all(|p| p[2] >= 128));
    }

    #[test]
    fn reduced_detail_has_fewer_segments_and_smaller_textures() {
        assert!(
            DetailLevel::Reduced.scale_count(Count::from_const(96))
                < DetailLevel::Standard.scale_count(Count::from_const(96))
        );
        assert!(DetailLevel::Reduced.texture_size() < DetailLevel::Standard.texture_size());
    }

    // BR-01 の表と、段階ごとの期待する値を網羅の match で別に書いたもの（2.1 の「値 → 期待する行」）。
    #[test]
    fn detail_tables_match_the_expected_values() {
        for detail in DetailLevel::ALL {
            let (size, octaves): (usize, usize) = match detail {
                DetailLevel::Reduced => (64, 2),
                DetailLevel::Standard => (256, 4),
            };
            assert_eq!(detail.texture_size().get(), size, "{detail:?}");
            assert_eq!(detail.octaves().get(), octaves, "{detail:?}");
        }
        assert_eq!(
            DetailLevel::from_quality(EffectQuality::Low),
            DetailLevel::Reduced
        );
        assert_eq!(
            DetailLevel::from_quality(EffectQuality::Medium),
            DetailLevel::Standard
        );
        assert_eq!(
            DetailLevel::from_quality(EffectQuality::High),
            DetailLevel::Standard
        );
    }

    #[test]
    fn detail_table_length_matches_the_values() {
        assert_eq!(DetailLevel::ALL.len(), TEXTURE_SIZES.len());
        assert_eq!(DetailLevel::ALL.len(), OCTAVES.len());
        assert_eq!(DetailLevel::ALL.len(), SCALE_RULES.len());
        for (index, detail) in DetailLevel::ALL.into_iter().enumerate() {
            assert_eq!(detail as usize, index);
        }
    }
}
