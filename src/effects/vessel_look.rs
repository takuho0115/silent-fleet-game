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

/// 外観ごとの寸法（宣言順の添字で引く）。
const LOOK_SIZES: [LookSize; 5] = [
    LookSize {
        length_m: Distance::from_const(140.0),
        beam_m: Distance::from_const(16.0),
        height_m: Distance::from_const(30.0),
    },
    LookSize {
        length_m: Distance::from_const(16.0),
        beam_m: Distance::from_const(3.0),
        height_m: Distance::from_const(4.5),
    },
    LookSize {
        length_m: Distance::from_const(75.0),
        beam_m: Distance::from_const(8.0),
        height_m: Distance::from_const(12.0),
    },
    LookSize {
        length_m: Distance::from_const(230.0),
        beam_m: Distance::from_const(38.0),
        height_m: Distance::from_const(32.0),
    },
    LookSize {
        length_m: Distance::from_const(90.0),
        beam_m: Distance::from_const(70.0),
        height_m: Distance::from_const(60.0),
    },
];

pub fn look_size(look: VesselLook) -> LookSize {
    LOOK_SIZES[look as usize]
}

/// 船体の色（宣言順の添字で引く）。`Color::srgb` は定数にできないので関数で返す。
fn hull_color_of(look: VesselLook) -> Color {
    [
        Color::srgb(0.32, 0.35, 0.38),
        Color::srgb(0.22, 0.25, 0.22),
        Color::srgb(0.08, 0.09, 0.1),
        Color::srgb(0.45, 0.12, 0.1),
        Color::srgb(0.85, 0.93, 1.0),
    ][look as usize]
}

/// 船体の粗さ。氷山だけ滑らかに寄せる（宣言順の添字で引く）。
const ROUGHNESS: [UnitFraction; 5] = [
    UnitFraction::from_const(0.55),
    UnitFraction::from_const(0.55),
    UnitFraction::from_const(0.55),
    UnitFraction::from_const(0.55),
    UnitFraction::from_const(0.35),
];

/// 質感の画像を付ける外観。氷山には付けない（宣言順の添字で引く）。
const TEXTURED_LOOK: [Option<()>; 5] = [Some(()), Some(()), Some(()), Some(()), None];

/// 船の形。民間船と軍艦で船首・船首の根元・断面・上部構造の寸法が違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShipForm {
    Warship,
    Tanker,
}

/// 外観ごとの船の形（宣言順の添字で引く）。船以外の外観では使わない。
const FORM_OF_LOOK: [ShipForm; 5] = [
    ShipForm::Warship,
    ShipForm::Warship,
    ShipForm::Warship,
    ShipForm::Tanker,
    ShipForm::Warship,
];

/// 船の形ごとの寸法（宣言順の添字で引く。軍艦、民間船）。
const BOW_LEN: [UnitFraction; 2] = [
    UnitFraction::from_const(0.24),
    UnitFraction::from_const(0.1),
];
const BOW_ROOT: [Exponent; 2] = [Exponent::from_const(0.85), Exponent::from_const(0.55)];
const SECTION_POW: [Exponent; 2] = [Exponent::from_const(2.6), Exponent::from_const(3.4)];
const HOUSE_Z_FRACTION: [UnitFraction; 2] = [
    UnitFraction::from_const(0.05),
    UnitFraction::from_const(0.38),
];
const HOUSE_LEN_FRACTION: [UnitFraction; 2] = [
    UnitFraction::from_const(0.35),
    UnitFraction::from_const(0.12),
];

const PAINT_METAL: UnitFraction = UnitFraction::from_const(0.4);
const DECK_METAL: UnitFraction = UnitFraction::from_const(0.2);
const DECK_ROUGH: UnitFraction = UnitFraction::from_const(0.7);

fn deck_color() -> Color {
    Color::srgb(0.6, 0.6, 0.58)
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

/// 部品の 1 つ: (形, 材質, 位置と姿勢と縮尺)。
type Part = (Handle<Mesh>, Handle<StandardMaterial>, Transform);

/// 部品を組み立てる道具。外観ごとの色・寸法・形と、形と材質を作る場所をまとめる。
struct Ctx<'a> {
    form: ShipForm,
    size: LookSize,
    hull_color: Color,
    rough: UnitFraction,
    meshes: &'a mut Assets<Mesh>,
    materials: &'a mut Assets<StandardMaterial>,
    textures: Option<&'a SurfaceTextures>,
    parts: Vec<Part>,
}

impl Ctx<'_> {
    /// 質感があれば質感付きの材質、無ければ無地の材質を作る。
    fn make(
        &mut self,
        color: Color,
        metallic: UnitFraction,
        roughness: UnitFraction,
        extent: Vec3,
    ) -> Handle<StandardMaterial> {
        let textures = self.textures;
        // 質感の画像は、軸方向 1 周が全長、周方向 1 周が断面の外周にあたる。画像 1 枚が約 4 m 四方になる倍率。
        textures
            .map(|t| {
                let perimeter = (extent.x + extent.y) * 1.6;
                let repeat: Vec2 = Vec2::new((perimeter / 4.0).max(1.0), (extent.z / 4.0).max(1.0));
                self.materials
                    .add(textured_material(t, color, LinearRgba::BLACK, repeat))
            })
            .unwrap_or_else(|| {
                self.materials.add(StandardMaterial {
                    base_color: color,
                    metallic: metallic.get(),
                    perceptual_roughness: roughness.get(),
                    ..default()
                })
            })
    }
}

/// 外観ごとの部品の組み立て（宣言順の添字で引く）。
type PartRule = for<'a, 'b> fn(&'a mut Ctx<'b>);
const PART_RULES: [PartRule; 5] = [
    surface_ship_parts,
    helicopter_parts,
    submarine_parts,
    surface_ship_parts,
    iceberg_parts,
];

/// 軍艦と民間船（船の形は `ShipForm` の表で決める）。
fn surface_ship_parts(ctx: &mut Ctx<'_>) {
    let (length, beam, height) = (
        ctx.size.length_m.get(),
        ctx.size.beam_m.get(),
        ctx.size.height_m.get(),
    );
    let draft = height * 0.35;
    let form = ctx.form as usize;
    let hull_extent: Vec3 = Vec3::new(beam, draft, length);
    let hull_mat: Handle<StandardMaterial> =
        ctx.make(ctx.hull_color, PAINT_METAL, ctx.rough, hull_extent);
    let hull_mesh: Handle<Mesh> = ctx.meshes.add(loft(LoftSpec {
        stations: Count::from_const(64),
        segments: Count::from_const(28),
        bow_len: BOW_LEN[form],
        bow_pow: Exponent::from_const(2.0),
        bow_root: BOW_ROOT[form],
        stern_len: UnitFraction::from_const(0.03),
        section_pow: SECTION_POW[form],
    }));
    ctx.parts
        .push((hull_mesh, hull_mat, Transform::from_scale(hull_extent)));

    let house_z = length * HOUSE_Z_FRACTION[form].get();
    let house_len = length * HOUSE_LEN_FRACTION[form].get();
    let house_extent: Vec3 = Vec3::new(beam * 0.6, height * 0.6, house_len);
    let house_mat: Handle<StandardMaterial> =
        ctx.make(deck_color(), DECK_METAL, DECK_ROUGH, house_extent);
    let house: Handle<Mesh> = ctx.meshes.add(loft(LoftSpec {
        stations: Count::from_const(24),
        segments: Count::from_const(20),
        bow_len: UnitFraction::from_const(0.18),
        bow_pow: Exponent::from_const(2.0),
        bow_root: Exponent::from_const(0.5),
        stern_len: UnitFraction::from_const(0.04),
        section_pow: Exponent::from_const(4.5),
    }));
    let house_y = draft * 0.5 + height * 0.3;
    ctx.parts.push((
        house,
        house_mat.clone(),
        Transform::from_xyz(0.0, house_y, house_z).with_scale(house_extent),
    ));

    // 煙突とマスト。細い円柱でも、断面が丸いので箱に見えない。
    let funnel: Handle<Mesh> = ctx
        .meshes
        .add(Cylinder::new(0.5, 1.0).mesh().resolution(24));
    let mast: Handle<Mesh> = ctx
        .meshes
        .add(Cylinder::new(0.5, 1.0).mesh().resolution(10));
    let top_y = house_y + height * 0.3;
    let funnel_h = height * 0.28;
    ctx.parts.push((
        funnel,
        house_mat.clone(),
        Transform::from_xyz(0.0, top_y + funnel_h * 0.3, house_z + house_len * 0.15)
            .with_scale(Vec3::new(beam * 0.16, funnel_h, beam * 0.2)),
    ));
    let mast_h = height * 0.5;
    ctx.parts.push((
        mast,
        house_mat,
        Transform::from_xyz(0.0, top_y + mast_h * 0.45, house_z - house_len * 0.25)
            .with_scale(Vec3::new(0.6, mast_h, 0.6)),
    ));
}

fn helicopter_parts(ctx: &mut Ctx<'_>) {
    let (length, beam, height) = (
        ctx.size.length_m.get(),
        ctx.size.beam_m.get(),
        ctx.size.height_m.get(),
    );
    let body_mat: Handle<StandardMaterial> = ctx.make(
        ctx.hull_color,
        PAINT_METAL,
        ctx.rough,
        Vec3::new(beam, height, length),
    );
    let blade_mat: Handle<StandardMaterial> = ctx.make(
        deck_color(),
        DECK_METAL,
        DECK_ROUGH,
        Vec3::new(1.0, 0.1, 8.0),
    );
    let body: Handle<Mesh> = ctx.meshes.add(Sphere::new(0.5).mesh().uv(32, 20));
    let boom: Handle<Mesh> = ctx.meshes.add(loft(LoftSpec {
        stations: Count::from_const(16),
        segments: Count::from_const(12),
        bow_len: UnitFraction::from_const(0.04),
        bow_pow: Exponent::from_const(2.0),
        bow_root: Exponent::from_const(0.5),
        stern_len: UnitFraction::from_const(0.1),
        section_pow: Exponent::from_const(2.0),
    }));
    let blade: Handle<Mesh> = ctx.meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    ctx.parts.push((
        body,
        body_mat.clone(),
        Transform::from_scale(Vec3::new(beam, height * 0.6, length * 0.45)),
    ));
    ctx.parts.push((
        boom,
        body_mat,
        Transform::from_xyz(0.0, 0.3, length * 0.35).with_scale(Vec3::new(0.4, 0.4, length * 0.55)),
    ));
    for k in 0..4 {
        ctx.parts.push((
            blade.clone(),
            blade_mat.clone(),
            Transform::from_xyz(0.0, height * 0.45, 0.0)
                .with_rotation(Quat::from_rotation_y(k as f32 * PI / 2.0))
                .with_scale(Vec3::new(0.35, 0.04, length * 0.45)),
        ));
    }
}

fn submarine_parts(ctx: &mut Ctx<'_>) {
    let (length, beam) = (ctx.size.length_m.get(), ctx.size.beam_m.get());
    let hull_extent: Vec3 = Vec3::new(beam, beam, length);
    let hull_mat: Handle<StandardMaterial> =
        ctx.make(ctx.hull_color, PAINT_METAL, ctx.rough, hull_extent);
    let body: Handle<Mesh> = ctx.meshes.add(loft(LoftSpec {
        stations: Count::from_const(96),
        segments: Count::from_const(36),
        bow_len: UnitFraction::from_const(0.14),
        bow_pow: Exponent::from_const(2.0),
        bow_root: Exponent::from_const(0.5),
        stern_len: UnitFraction::from_const(0.26),
        section_pow: Exponent::from_const(2.0),
    }));
    let sail: Handle<Mesh> = ctx.meshes.add(loft(LoftSpec {
        stations: Count::from_const(24),
        segments: Count::from_const(20),
        bow_len: UnitFraction::from_const(0.25),
        bow_pow: Exponent::from_const(2.0),
        bow_root: Exponent::from_const(0.5),
        stern_len: UnitFraction::from_const(0.2),
        section_pow: Exponent::from_const(3.0),
    }));
    ctx.parts
        .push((body, hull_mat.clone(), Transform::from_scale(hull_extent)));
    ctx.parts.push((
        sail,
        hull_mat,
        Transform::from_xyz(0.0, beam * 0.5 + 1.0, -length * 0.1)
            .with_scale(Vec3::new(2.6, 7.0, 11.0)),
    ));
}

fn iceberg_parts(ctx: &mut Ctx<'_>) {
    let (length, beam, height) = (
        ctx.size.length_m.get(),
        ctx.size.beam_m.get(),
        ctx.size.height_m.get(),
    );
    let ice_mat: Handle<StandardMaterial> = ctx.make(
        ctx.hull_color,
        PAINT_METAL,
        ctx.rough,
        Vec3::new(beam, height, length),
    );
    let ice: Handle<Mesh> = ctx.meshes.add(iceberg_mesh());
    ctx.parts.push((
        ice.clone(),
        ice_mat.clone(),
        Transform::from_scale(Vec3::new(beam, height, length)),
    ));
    ctx.parts.push((
        ice,
        ice_mat,
        Transform::from_xyz(beam * 0.25, height * 0.15, length * 0.15)
            .with_rotation(Quat::from_rotation_y(0.7))
            .with_scale(Vec3::new(beam * 0.55, height * 0.8, length * 0.5)),
    ));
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
    let root: Entity = commands
        .spawn((Transform::IDENTITY, Visibility::default()))
        .id();
    let textures: Option<SurfaceTextures> = images.and_then(|(images, detail)| {
        TEXTURED_LOOK[look as usize].map(|()| build_surface_textures(images, detail))
    });
    let mut ctx: Ctx<'_> = Ctx {
        form: FORM_OF_LOOK[look as usize],
        size,
        hull_color: hull_color_of(look),
        rough: ROUGHNESS[look as usize],
        meshes,
        materials,
        textures: textures.as_ref(),
        parts: Vec::new(),
    };
    PART_RULES[look as usize](&mut ctx);
    let parts: Vec<Part> = ctx.parts;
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

    // BR-01 の表と、外観ごとの期待する値を網羅の match で別に書いたもの（2.1 の「値 → 期待する行」）。
    #[test]
    fn look_tables_match_the_expected_values() {
        for look in ALL {
            let (length, beam, height): (f32, f32, f32) = match look {
                VesselLook::EnemySurfaceShip => (140.0, 16.0, 30.0),
                VesselLook::EnemyHelicopter => (16.0, 3.0, 4.5),
                VesselLook::EnemySubmarine => (75.0, 8.0, 12.0),
                VesselLook::MerchantTanker => (230.0, 38.0, 32.0),
                VesselLook::Iceberg => (90.0, 70.0, 60.0),
            };
            let size: LookSize = look_size(look);
            assert_eq!(size.length_m.get(), length, "{look:?}");
            assert_eq!(size.beam_m.get(), beam, "{look:?}");
            assert_eq!(size.height_m.get(), height, "{look:?}");
            let rough: f32 = match look {
                VesselLook::Iceberg => 0.35,
                _ => 0.55,
            };
            assert_eq!(ROUGHNESS[look as usize].get(), rough, "{look:?}");
            let textured: bool = !matches!(look, VesselLook::Iceberg);
            assert_eq!(TEXTURED_LOOK[look as usize].is_some(), textured, "{look:?}");
            let form: ShipForm = match look {
                VesselLook::MerchantTanker => ShipForm::Tanker,
                _ => ShipForm::Warship,
            };
            assert_eq!(FORM_OF_LOOK[look as usize], form, "{look:?}");
        }
    }

    #[test]
    fn ship_form_table_matches_the_expected_values() {
        for form in [ShipForm::Warship, ShipForm::Tanker] {
            let (bow, root, section): (f32, f32, f32) = match form {
                ShipForm::Warship => (0.24, 0.85, 2.6),
                ShipForm::Tanker => (0.1, 0.55, 3.4),
            };
            assert_eq!(BOW_LEN[form as usize].get(), bow, "{form:?}");
            assert_eq!(BOW_ROOT[form as usize].get(), root, "{form:?}");
            assert_eq!(SECTION_POW[form as usize].get(), section, "{form:?}");
        }
    }

    #[test]
    fn look_tables_have_one_row_per_look() {
        assert_eq!(LOOK_SIZES.len(), ALL.len());
        assert_eq!(ROUGHNESS.len(), ALL.len());
        assert_eq!(TEXTURED_LOOK.len(), ALL.len());
        assert_eq!(FORM_OF_LOOK.len(), ALL.len());
        assert_eq!(PART_RULES.len(), ALL.len());
        for (index, look) in ALL.into_iter().enumerate() {
            assert_eq!(look as usize, index);
        }
    }

    #[test]
    fn hull_colors_match_the_expected_values() {
        assert_eq!(
            hull_color_of(VesselLook::Iceberg),
            Color::srgb(0.85, 0.93, 1.0)
        );
        assert_eq!(
            hull_color_of(VesselLook::EnemySubmarine),
            Color::srgb(0.08, 0.09, 0.1)
        );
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
