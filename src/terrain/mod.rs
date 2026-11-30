//! 海底地形。同じ高さ場から描画メッシュと rapier の衝突形状を作る。

pub mod heightfield;
mod material;

use bevy::asset::{embedded_asset, RenderAssetUsages};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy_rapier3d::prelude::*;

use heightfield::{build_mesh_data, Heightfield, TerrainMeshData, TERRAIN_SEED};
use material::{ContourExtension, ContourMaterial};

#[derive(Component)]
pub struct Seabed;

/// 生成した高さ場。海底との距離を調べる側が読む。
#[derive(Resource)]
pub struct SeabedHeightfield(pub Heightfield);

pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        // WebAssembly では assets/ を別途配信しなくてよいよう、シェーダーをバイナリに埋め込む。
        embedded_asset!(app, "contour.wesl");
        app.add_plugins(MaterialPlugin::<ContourMaterial>::default())
            .add_systems(Startup, spawn_seabed);
    }
}

fn spawn_seabed(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ContourMaterial>>,
) {
    let field: Heightfield = Heightfield::generate(TERRAIN_SEED);
    let mesh: Mesh = to_bevy_mesh(&build_mesh_data(&field));
    let collider: Collider = seabed_collider(&field);

    commands.spawn((
        Seabed,
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(materials.add(ContourMaterial {
            base: StandardMaterial {
                base_color: Color::srgb(0.06, 0.08, 0.1),
                perceptual_roughness: 0.95,
                metallic: 0.0,
                ..default()
            },
            extension: ContourExtension::default(),
        })),
        Transform::IDENTITY,
        RigidBody::Fixed,
        collider,
    ));
    commands.insert_resource(SeabedHeightfield(field));
}

fn to_bevy_mesh(data: &TerrainMeshData) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs.clone())
    .with_inserted_indices(Indices::U32(data.indices.clone()))
}

/// 高さ場の衝突形状。メッシュと同じ高さ・同じ範囲になる。
pub fn seabed_collider(field: &Heightfield) -> Collider {
    Collider::heightfield(
        field.heights_column_major(),
        field.samples(),
        field.samples(),
        Vec3::new(field.size_m(), 1.0, field.size_m()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAY_START_HEIGHT_M: f32 = 100.0;

    /// rapier の高さ場と Heightfield が、非対称な点でも同じ高さを返すこと。
    #[test]
    fn collider_matches_heightfield_at_sample_points() {
        let field: Heightfield = Heightfield::generate(TERRAIN_SEED);
        let collider: Collider = seabed_collider(&field);
        let probes: [(usize, usize); 5] = [(10, 100), (100, 10), (30, 31), (64, 64), (120, 5)];
        for (row, col) in probes {
            let [x, y, z] = field.position_at_index(row, col);
            let origin: Vec3 = Vec3::new(x, RAY_START_HEIGHT_M, z);
            let toi: f32 = collider
                .cast_ray(Vec3::ZERO, Quat::IDENTITY, origin, Vec3::NEG_Y, 10_000.0, true)
                .expect("ray hits the seabed");
            let hit_y: f32 = RAY_START_HEIGHT_M - toi;
            assert!((hit_y - y).abs() < 0.05, "row={row} col={col}: collider y={hit_y}, field y={y}");
        }
    }

    /// セルの内部でも、メッシュ側の三角形分割と食い違わないこと。
    #[test]
    fn collider_matches_heightfield_inside_cells() {
        let field: Heightfield = Heightfield::generate(TERRAIN_SEED);
        let collider: Collider = seabed_collider(&field);
        let mut worst: f32 = 0.0;
        for (row, col) in [(10_usize, 100_usize), (100, 10), (30, 31), (64, 64)] {
            let [x, _, z] = field.position_at_index(row, col);
            for (du, dv) in [(0.25_f32, 0.25_f32), (0.75, 0.75), (0.25, 0.75), (0.75, 0.25)] {
                let (px, pz) = (x + du * field.cell_size_m(), z + dv * field.cell_size_m());
                let origin: Vec3 = Vec3::new(px, RAY_START_HEIGHT_M, pz);
                let toi: f32 = collider
                    .cast_ray(Vec3::ZERO, Quat::IDENTITY, origin, Vec3::NEG_Y, 10_000.0, true)
                    .expect("ray hits the seabed");
                worst = worst.max(((RAY_START_HEIGHT_M - toi) - field.height_at(px, pz)).abs());
            }
        }
        assert!(worst < 0.05, "mesh and collider disagree by {worst} m");
    }
}
