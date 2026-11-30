//! 等深線を描く StandardMaterial の拡張（C-16）。50 m 間隔で線を引き、5 本ごと（250 m ごと）を太くする。

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

/// 等深線の間隔（m）。
pub const CONTOUR_INTERVAL_M: f32 = 50.0; // primitive-ok: 設計の値
/// 何本おきに太線にするか（5 本ごと = 250 m ごと）。
pub const MAJOR_LINE_EVERY: f32 = 5.0; // primitive-ok: 設計の値
const LINE_WIDTH_PX: f32 = 1.2; // primitive-ok: 設計の値
/// 海底の地肌の自己発光の強さ（params.w）。
const SEABED_GLOW: f32 = 0.09; // primitive-ok: 初期値
const CONTOUR_SHADER_PATH: &str = "embedded://silent_fleet/terrain/contour.wesl";

pub type ContourMaterial = ExtendedMaterial<StandardMaterial, ContourExtension>;

/// 等深線の材質とシェーダーを登録する。
pub struct ContourMaterialPlugin;

impl Plugin for ContourMaterialPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "contour.wesl");
        app.add_plugins(MaterialPlugin::<ContourMaterial>::default())
            .add_systems(Update, (spawn_seabed_visual, update_caustics).chain().in_set(crate::app::Step::C16Water));
    }
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct ContourExtension {
    // 0〜99 は StandardMaterial が使う。WebGL2 は uniform を 16 バイト単位で揃える必要があるので Vec4 にする。
    #[uniform(100)]
    pub params: Vec4,
    #[uniform(101)]
    pub line_color: Vec4,
    /// x: コースティクスの強さ（見る位置の深度で決まる 0〜1）  y: 時刻（秒）  z・w: 未使用
    #[uniform(102)]
    pub caustic_params: Vec4,
}

/// 海底の描画メッシュの印。
#[derive(Component)]
pub struct SeabedVisual;

/// 高さ場からエンジンの座標（東 = x、高さ = y（海面が 0 で下が負）、南 = z）のメッシュを作る。原点に置く。
pub fn seabed_mesh(field: &crate::terrain::heightfield::Heightfield) -> Mesh {
    let data = crate::terrain::heightfield::build_mesh_data(field);
    let mut mesh: Mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs);
    mesh.insert_indices(bevy::mesh::Indices::U32(data.indices));
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::heightfield::Heightfield;
    use crate::units::AreaId;

    #[test]
    fn seabed_mesh_vertices_sit_at_negative_depth_faces_up() {
        let def = AreaId::parse("tokyo-sagami").ok().and_then(|id| crate::scenario::lookup(&id)).expect("known area");
        let terrain = def.terrain();
        let field: Heightfield = Heightfield::generate(&terrain);
        let mesh: Mesh = seabed_mesh(&field);
        let positions: Vec<[f32; 3]> = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|a| a.as_float3())
            .expect("positions")
            .to_vec();
        let (lo, hi) = positions.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
        assert!(hi <= -terrain.shallowest.get() + 0.01, "highest vertex y = {hi}");
        assert!(lo >= -terrain.deepest.get() - 0.01, "lowest vertex y = {lo}");
        assert!(hi < -100.0 && lo < -150.0, "y is below the surface: {lo}..{hi}");
        // 面の向き: 三角形の外積が上（+y）を向く。
        let indices: Vec<u32> = mesh.indices().expect("indices").iter().map(|i| i as u32).collect();
        for tri in indices.chunks(3).step_by(997) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from(positions[i as usize]));
            assert!((b - a).cross(c - a).y > 0.0, "triangle faces down");
        }
        // 原点に置くので、中心の頂点は海域の中心にある。
        let mid: [f32; 3] = field.position_at_index(64, 64);
        assert!(mid[0].abs() < 1.0 && mid[2].abs() < 1.0);
    }
}

/// 海洋環境の高さ場から海底メッシュを作り、等深線の材質を付ける。海洋環境が変わったら作り直す。
/// 衝突形状を持つ `Seabed` の実体とは別に置く（見た目と物理を混ぜない）。
fn spawn_seabed_visual(
    mut commands: Commands,
    ocean: Option<Res<crate::ocean::OceanEnvironment>>,
    existing: Query<Entity, With<SeabedVisual>>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<ContourMaterial>>>,
) {
    let Some(ocean) = ocean else {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        return;
    };
    if !ocean.is_changed() && !existing.is_empty() {
        return;
    }
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else {
        return;
    };
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let mesh: Mesh = seabed_mesh(ocean.grid());
    let material: Handle<ContourMaterial> = materials.add(ContourMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(0.32, 0.3, 0.26),
            perceptual_roughness: 0.95,
            ..default()
        },
        extension: ContourExtension::default(),
    });
    commands.spawn((SeabedVisual, Mesh3d(meshes.add(mesh)), MeshMaterial3d(material), Transform::IDENTITY, Visibility::default()));
}

/// カメラの深度と時刻から、海底の材質のコースティクスの値を更新する。面の深度による減衰はシェーダーが行う。
fn update_caustics(
    time: Option<Res<Time>>,
    settings: Option<Res<crate::effects::EffectSettings>>,
    backend: Option<Res<crate::app::ActiveBackend>>,
    camera: Query<&Transform, With<crate::camera::MainCamera>>,
    mut materials: Option<ResMut<Assets<ContourMaterial>>>,
) {
    let (Some(materials), Ok(eye)) = (materials.as_deref_mut(), camera.single()) else {
        return;
    };
    let Some(depth) = crate::camera::depth_at(eye.translation.y) else {
        return;
    };
    let enabled: bool = settings // primitive-ok: 効果の有無
        .map(|s| s.profile(crate::effects::backend_of(backend.as_deref())).caustics)
        .unwrap_or(true);
    let surface: crate::units::Depth = crate::camera::depth_at(0.0).unwrap_or(depth);
    let strength: f32 = if enabled { crate::environment::caustics_strength(depth, surface).get() } else { 0.0 }; // primitive-ok: 計算の途中
    let seconds: f32 = time.map_or(0.0, |t| t.elapsed_secs()); // primitive-ok: 計算の途中
    for (_, material) in materials.iter_mut() {
        material.extension.caustic_params = Vec4::new(strength, seconds, 0.0, 0.0);
    }
}

impl Default for ContourExtension {
    fn default() -> Self {
        Self {
            params: Vec4::new(CONTOUR_INTERVAL_M, LINE_WIDTH_PX, MAJOR_LINE_EVERY, SEABED_GLOW),
            line_color: Vec4::new(0.2, 1.3, 1.7, 1.0),
            caustic_params: Vec4::ZERO,
        }
    }
}

impl MaterialExtension for ContourExtension {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(CONTOUR_SHADER_PATH.into())
    }
}
