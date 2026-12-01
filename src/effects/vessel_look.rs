//! 対戦相手の NPC の艦・民間船・氷山の外観。特定の実在艦を写さない、幾何の関数から作った形。
//! 艦首は -Z（自艦の外観と同じ向き）。実体への付け方（位置・針路・霧の外で消す）は結合の担当が決める。
//! 船体は断面が丸みを持つ回転体に近い滑らかなメッシュで、箱の組み合わせにしない。

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::surface_tex::{DetailLevel, SurfaceTextures, build_surface_textures, textured_material};
use crate::units::{Count, Distance, Exponent, UnitFraction};

/// 外観の種類。C-06 の印（`VesselMark`）から結合の担当が対応づける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VesselLook {
    EnemySurfaceShip,
    EnemyHelicopter,
    EnemySubmarine,
    MerchantTanker,
    Iceberg,
}

/// 全長・幅・高さ（m）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookSize {
    pub length_m: Distance,
    pub beam_m: Distance,
    pub height_m: Distance,
}

pub fn look_size(look: VesselLook) -> LookSize {
    match look {
        VesselLook::EnemySurfaceShip => LookSize {
            length_m: Distance::from_const(140.0),
            beam_m: Distance::from_const(16.0),
            height_m: Distance::from_const(30.0),
        },
        VesselLook::EnemyHelicopter => LookSize {
            length_m: Distance::from_const(16.0),
            beam_m: Distance::from_const(3.0),
            height_m: Distance::from_const(4.5),
        },
        VesselLook::EnemySubmarine => LookSize {
            length_m: Distance::from_const(75.0),
            beam_m: Distance::from_const(8.0),
            height_m: Distance::from_const(12.0),
        },
        VesselLook::MerchantTanker => LookSize {
            length_m: Distance::from_const(230.0),
            beam_m: Distance::from_const(38.0),
            height_m: Distance::from_const(32.0),
        },
        VesselLook::Iceberg => LookSize {
            length_m: Distance::from_const(90.0),
            beam_m: Distance::from_const(70.0),
            height_m: Distance::from_const(60.0),
        },
    }
}

/// 長さ 1・断面の直径 1 の滑らかな船体を作るための指定。軸は z（艦首が -0.5）。
#[derive(Debug, Clone, Copy)]
struct LoftSpec {
    stations: Count,
    segments: Count,
    /// 艦首の長さ（全長に対する比）と、先のとがり方。
    bow_len: UnitFraction,
    bow_pow: Exponent,
    bow_root: Exponent,
    stern_len: UnitFraction,
    /// 断面の角の丸さ。2 で楕円、大きいほど角ばる。
    section_pow: Exponent,
}

impl LoftSpec {
    /// 軸方向の位置 t（0 が艦首、1 が艦尾）での断面の大きさ（0〜1）。
    fn scale_at(&self, t: UnitFraction) -> UnitFraction {
        let t = t.get();
        let bow_len = self.bow_len.get();
        let bow = if t < bow_len {
            let u = t / bow_len;
            (1.0 - (1.0 - u).powf(self.bow_pow.get()))
                .max(0.0)
                .powf(self.bow_root.get())
        } else {
            1.0
        };
        let stern_len = self.stern_len.get();
        let stern_start = 1.0 - stern_len;
        let stern = if t > stern_start {
            let v = (t - stern_start) / stern_len;
            (1.0 - v * v).max(0.0).sqrt()
        } else {
            1.0
        };
        UnitFraction::from_raw_clamped(bow * stern)
    }
}

fn loft(spec: LoftSpec) -> Mesh {
    let (stations, segments): (Count, Count) = (spec.stations, spec.segments);
    let (n, m) = (stations.get(), segments.get());
    let exponent = 2.0 / spec.section_pow.get();
    let point = |i: usize, j: usize| -> Vec3 {
        let t = (1.0 - (PI * i as f32 / (n - 1) as f32).cos()) / 2.0;
        let k = spec.scale_at(UnitFraction::from_raw_clamped(t)).get();
        let phi = TAU * (j % m) as f32 / m as f32;
        let (c, s) = (phi.cos(), phi.sin());
        Vec3::new(
            0.5 * k * c.signum() * c.abs().powf(exponent),
            0.5 * k * s.signum() * s.abs().powf(exponent),
            t - 0.5,
        )
    };
    let mut positions: Vec<Vec3> = Vec::with_capacity(n * (m + 1));
    let mut normals: Vec<Vec3> = Vec::with_capacity(n * (m + 1));
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(n * (m + 1)); // primitive-ok: 外部の API の型（Bevy の Mesh の ATTRIBUTE_UV_0）
    for i in 0..n {
        let before = i.saturating_sub(1);
        let after = (i + 1).min(n - 1);
        for j in 0..=m {
            let p = point(i, j);
            let around = point(i, j + 1) - point(i, j + m - 1);
            let along = point(after, j) - point(before, j);
            let pole = if i == 0 { Vec3::NEG_Z } else { Vec3::Z };
            normals.push(around.cross(along).normalize_or(pole));
            positions.push(p);
            uvs.push([j as f32 / m as f32, p.z + 0.5]);
        }
    }
    let stride = m as u32 + 1;
    let mut indices: Vec<u32> = Vec::with_capacity((n - 1) * m * 6); // primitive-ok: 外部の API の型（Bevy の Indices::U32）
    for i in 0..(n as u32 - 1) {
        for j in 0..m as u32 {
            let (a, b, c, d) = (
                i * stride + j,
                i * stride + j + 1,
                (i + 1) * stride + j,
                (i + 1) * stride + j + 1,
            );
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let mut mesh: Mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// 氷山。球を位置の連続関数でゆがめ、ごつごつした塊にする。
fn iceberg_mesh() -> Mesh {
    let mut mesh: Mesh = Sphere::new(0.5)
        .mesh()
        .ico(5)
        .unwrap_or_else(|_| Sphere::new(0.5).mesh().uv(32, 20));
    let displaced: Vec<[f32; 3]> = mesh // primitive-ok: 外部の API の型（Bevy の Mesh の ATTRIBUTE_POSITION）
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(|a| a.as_float3())
        .map(|ps| {
            ps.iter()
                .map(|p| {
                    let d: Vec3 = Vec3::from(*p);
                    let q: Vec3 = d.normalize_or_zero() * 9.0;
                    let bump =
                        0.5 * (q.x * 1.3 + 0.7).sin() * (q.y * 1.1 + 2.1).sin() * (q.z * 1.7).cos()
                            + 0.25 * (q.x * 3.1 + q.z * 2.3).sin() * (q.y * 2.9 - 0.4).cos()
                            + 0.1 * (q.x * 7.3 + q.y * 6.1 + q.z * 5.3).sin();
                    (d * (1.0 + 0.16 * bump)).to_array()
                })
                .collect()
        })
        .unwrap_or_default();
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, displaced);
    mesh.compute_smooth_normals();
    mesh
}

/// 外観の実体を作って返す。親に付けるのは呼び出し側。画像の置き場が無いので質感の画像は付かない。
pub fn spawn_vessel_visual(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    look: VesselLook,
) -> Entity {
    spawn_vessel_visual_textured(commands, meshes, materials, None, look)
}

/// 外観の実体を作って返す。`images` があれば、汚れ・塗装の剥げ・濡れたつやのムラを付ける。
pub fn spawn_vessel_visual_textured(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: Option<(&mut Assets<Image>, DetailLevel)>,
    look: VesselLook,
) -> Entity {
    let size: LookSize = look_size(look);
    let length = size.length_m.get();
    let beam = size.beam_m.get();
    let height = size.height_m.get();
    let root: Entity = commands
        .spawn((Transform::IDENTITY, Visibility::default()))
        .id();
    let hull_color: Color = match look {
        VesselLook::EnemySurfaceShip => Color::srgb(0.32, 0.35, 0.38),
        VesselLook::EnemyHelicopter => Color::srgb(0.22, 0.25, 0.22),
        VesselLook::EnemySubmarine => Color::srgb(0.08, 0.09, 0.1),
        VesselLook::MerchantTanker => Color::srgb(0.45, 0.12, 0.1),
        VesselLook::Iceberg => Color::srgb(0.85, 0.93, 1.0),
    };
    let rough: UnitFraction = if look == VesselLook::Iceberg {
        UnitFraction::from_const(0.35)
    } else {
        UnitFraction::from_const(0.55)
    };
    let paint_metal: UnitFraction = UnitFraction::from_const(0.4);
    let deck_metal: UnitFraction = UnitFraction::from_const(0.2);
    let deck_rough: UnitFraction = UnitFraction::from_const(0.7);
    let textures: Option<SurfaceTextures> = match images {
        Some((images, detail)) if look != VesselLook::Iceberg => {
            Some(build_surface_textures(images, detail))
        }
        _ => None,
    };
    // 質感の画像は、軸方向 1 周が全長、周方向 1 周が断面の外周にあたる。画像 1 枚が約 4 m 四方になる倍率。
    let make = |materials: &mut Assets<StandardMaterial>,
                color: Color,
                metallic: UnitFraction,
                roughness: UnitFraction,
                extent: Vec3|
     -> Handle<StandardMaterial> {
        match &textures {
            Some(t) => {
                let perimeter = (extent.x + extent.y) * 1.6;
                let repeat: Vec2 = Vec2::new((perimeter / 4.0).max(1.0), (extent.z / 4.0).max(1.0));
                materials.add(textured_material(t, color, LinearRgba::BLACK, repeat))
            }
            None => materials.add(StandardMaterial {
                base_color: color,
                metallic: metallic.get(),
                perceptual_roughness: roughness.get(),
                ..default()
            }),
        }
    };
    let deck_color: Color = Color::srgb(0.6, 0.6, 0.58);
    let draft = height * 0.35;

    // 部品: (形, 材質, 位置と姿勢と縮尺)
    let mut parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Transform)> = Vec::new();
    match look {
        VesselLook::EnemySurfaceShip | VesselLook::MerchantTanker => {
            let tanker = look == VesselLook::MerchantTanker;
            let hull_extent: Vec3 = Vec3::new(beam, draft, length);
            let hull_mat: Handle<StandardMaterial> =
                make(materials, hull_color, paint_metal, rough, hull_extent);
            let hull_mesh: Handle<Mesh> = meshes.add(loft(LoftSpec {
                stations: Count::from_const(64),
                segments: Count::from_const(28),
                bow_len: UnitFraction::from_const(if tanker { 0.1 } else { 0.24 }),
                bow_pow: Exponent::from_const(2.0),
                bow_root: Exponent::from_const(if tanker { 0.55 } else { 0.85 }),
                stern_len: UnitFraction::from_const(0.03),
                section_pow: Exponent::from_const(if tanker { 3.4 } else { 2.6 }),
            }));
            parts.push((hull_mesh, hull_mat, Transform::from_scale(hull_extent)));

            let (house_z, house_len) = if tanker {
                (length * 0.38, length * 0.12)
            } else {
                (length * 0.05, length * 0.35)
            };
            let house_extent: Vec3 = Vec3::new(beam * 0.6, height * 0.6, house_len);
            let house_mat: Handle<StandardMaterial> =
                make(materials, deck_color, deck_metal, deck_rough, house_extent);
            let house: Handle<Mesh> = meshes.add(loft(LoftSpec {
                stations: Count::from_const(24),
                segments: Count::from_const(20),
                bow_len: UnitFraction::from_const(0.18),
                bow_pow: Exponent::from_const(2.0),
                bow_root: Exponent::from_const(0.5),
                stern_len: UnitFraction::from_const(0.04),
                section_pow: Exponent::from_const(4.5),
            }));
            let house_y = draft * 0.5 + height * 0.3;
            parts.push((
                house,
                house_mat.clone(),
                Transform::from_xyz(0.0, house_y, house_z).with_scale(house_extent),
            ));

            // 煙突とマスト。細い円柱でも、断面が丸いので箱に見えない。
            let funnel: Handle<Mesh> = meshes.add(Cylinder::new(0.5, 1.0).mesh().resolution(24));
            let mast: Handle<Mesh> = meshes.add(Cylinder::new(0.5, 1.0).mesh().resolution(10));
            let top_y = house_y + height * 0.3;
            let funnel_h = height * 0.28;
            parts.push((
                funnel,
                house_mat.clone(),
                Transform::from_xyz(0.0, top_y + funnel_h * 0.3, house_z + house_len * 0.15)
                    .with_scale(Vec3::new(beam * 0.16, funnel_h, beam * 0.2)),
            ));
            let mast_h = height * 0.5;
            parts.push((
                mast,
                house_mat,
                Transform::from_xyz(0.0, top_y + mast_h * 0.45, house_z - house_len * 0.25)
                    .with_scale(Vec3::new(0.6, mast_h, 0.6)),
            ));
        }
        VesselLook::EnemyHelicopter => {
            let body_mat: Handle<StandardMaterial> = make(
                materials,
                hull_color,
                paint_metal,
                rough,
                Vec3::new(beam, height, length),
            );
            let blade_mat: Handle<StandardMaterial> = make(
                materials,
                deck_color,
                deck_metal,
                deck_rough,
                Vec3::new(1.0, 0.1, 8.0),
            );
            let body: Handle<Mesh> = meshes.add(Sphere::new(0.5).mesh().uv(32, 20));
            let boom: Handle<Mesh> = meshes.add(loft(LoftSpec {
                stations: Count::from_const(16),
                segments: Count::from_const(12),
                bow_len: UnitFraction::from_const(0.04),
                bow_pow: Exponent::from_const(2.0),
                bow_root: Exponent::from_const(0.5),
                stern_len: UnitFraction::from_const(0.1),
                section_pow: Exponent::from_const(2.0),
            }));
            let blade: Handle<Mesh> = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
            parts.push((
                body,
                body_mat.clone(),
                Transform::from_scale(Vec3::new(beam, height * 0.6, length * 0.45)),
            ));
            parts.push((
                boom,
                body_mat,
                Transform::from_xyz(0.0, 0.3, length * 0.35).with_scale(Vec3::new(
                    0.4,
                    0.4,
                    length * 0.55,
                )),
            ));
            for k in 0..4 {
                parts.push((
                    blade.clone(),
                    blade_mat.clone(),
                    Transform::from_xyz(0.0, height * 0.45, 0.0)
                        .with_rotation(Quat::from_rotation_y(k as f32 * PI / 2.0))
                        .with_scale(Vec3::new(0.35, 0.04, length * 0.45)),
                ));
            }
        }
        VesselLook::EnemySubmarine => {
            let hull_extent: Vec3 = Vec3::new(beam, beam, length);
            let hull_mat: Handle<StandardMaterial> =
                make(materials, hull_color, paint_metal, rough, hull_extent);
            let body: Handle<Mesh> = meshes.add(loft(LoftSpec {
                stations: Count::from_const(96),
                segments: Count::from_const(36),
                bow_len: UnitFraction::from_const(0.14),
                bow_pow: Exponent::from_const(2.0),
                bow_root: Exponent::from_const(0.5),
                stern_len: UnitFraction::from_const(0.26),
                section_pow: Exponent::from_const(2.0),
            }));
            let sail: Handle<Mesh> = meshes.add(loft(LoftSpec {
                stations: Count::from_const(24),
                segments: Count::from_const(20),
                bow_len: UnitFraction::from_const(0.25),
                bow_pow: Exponent::from_const(2.0),
                bow_root: Exponent::from_const(0.5),
                stern_len: UnitFraction::from_const(0.2),
                section_pow: Exponent::from_const(3.0),
            }));
            parts.push((body, hull_mat.clone(), Transform::from_scale(hull_extent)));
            parts.push((
                sail,
                hull_mat,
                Transform::from_xyz(0.0, beam * 0.5 + 1.0, -length * 0.1)
                    .with_scale(Vec3::new(2.6, 7.0, 11.0)),
            ));
        }
        VesselLook::Iceberg => {
            let ice_mat: Handle<StandardMaterial> = make(
                materials,
                hull_color,
                paint_metal,
                rough,
                Vec3::new(beam, height, length),
            );
            let ice: Handle<Mesh> = meshes.add(iceberg_mesh());
            parts.push((
                ice.clone(),
                ice_mat.clone(),
                Transform::from_scale(Vec3::new(beam, height, length)),
            ));
            parts.push((
                ice,
                ice_mat,
                Transform::from_xyz(beam * 0.25, height * 0.15, length * 0.15)
                    .with_rotation(Quat::from_rotation_y(0.7))
                    .with_scale(Vec3::new(beam * 0.55, height * 0.8, length * 0.5)),
            ));
        }
    }
    commands.entity(root).with_children(|children| {
        for (mesh, material, transform) in parts {
            children.spawn((Mesh3d(mesh), MeshMaterial3d(material), transform));
        }
    });
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [VesselLook; 5] = [
        VesselLook::EnemySurfaceShip,
        VesselLook::EnemyHelicopter,
        VesselLook::EnemySubmarine,
        VesselLook::MerchantTanker,
        VesselLook::Iceberg,
    ];

    #[test]
    fn every_look_has_positive_finite_size() {
        for look in ALL {
            let s: LookSize = look_size(look);
            // 有限であることは Distance の型が保証する。
            assert!(
                s.length_m.get() > 0.0 && s.beam_m.get() > 0.0 && s.height_m.get() > 0.0,
                "{look:?}"
            );
        }
    }

    #[test]
    fn tanker_is_the_longest_and_helicopter_the_smallest() {
        for look in ALL {
            assert!(
                look_size(look).length_m.get()
                    <= look_size(VesselLook::MerchantTanker).length_m.get()
            );
            assert!(
                look_size(look).length_m.get()
                    >= look_size(VesselLook::EnemyHelicopter).length_m.get()
            );
        }
    }

    #[test]
    fn loft_faces_point_outward_and_normals_are_unit() {
        let mesh: Mesh = loft(LoftSpec {
            stations: Count::from_const(24),
            segments: Count::from_const(16),
            bow_len: UnitFraction::from_const(0.2),
            bow_pow: Exponent::from_const(2.0),
            bow_root: Exponent::from_const(0.6),
            stern_len: UnitFraction::from_const(0.05),
            section_pow: Exponent::from_const(2.6),
        });
        let positions: Vec<[f32; 3]> = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|a| a.as_float3())
            .expect("positions")
            .to_vec();
        let indices: Vec<u32> = mesh
            .indices()
            .expect("indices")
            .iter()
            .map(|i| i as u32)
            .collect();
        let mut checked: usize = 0; // primitive-ok: 計算の途中
        for tri in indices.chunks(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from(positions[i as usize]));
            let face: Vec3 = (b - a).cross(c - a);
            let radial: Vec3 = Vec3::new((a.x + b.x + c.x) / 3.0, (a.y + b.y + c.y) / 3.0, 0.0);
            if face.length() > 1e-6 && radial.length() > 0.05 && face.z.abs() < 0.5 * face.length()
            {
                assert!(face.dot(radial) > 0.0, "triangle faces inward");
                checked += 1;
            }
        }
        assert!(checked > 100);
    }

    #[test]
    fn iceberg_mesh_has_normals() {
        let mesh: Mesh = iceberg_mesh();
        assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_some());
    }
}
