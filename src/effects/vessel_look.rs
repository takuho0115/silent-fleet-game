//! 対戦相手の NPC の艦・民間船・氷山の外観。特定の実在艦を写さない、単純な形の組み合わせ。
//! 艦首は -Z（自艦の外観と同じ向き）。実体への付け方（位置・針路・霧の外で消す）は結合の担当が決める。

use bevy::prelude::*;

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
    pub length_m: f32, // primitive-ok: 寸法
    pub beam_m: f32,   // primitive-ok: 寸法
    pub height_m: f32, // primitive-ok: 寸法
}

pub fn look_size(look: VesselLook) -> LookSize {
    match look {
        VesselLook::EnemySurfaceShip => LookSize { length_m: 140.0, beam_m: 16.0, height_m: 30.0 },
        VesselLook::EnemyHelicopter => LookSize { length_m: 16.0, beam_m: 3.0, height_m: 4.5 },
        VesselLook::EnemySubmarine => LookSize { length_m: 75.0, beam_m: 8.0, height_m: 12.0 },
        VesselLook::MerchantTanker => LookSize { length_m: 230.0, beam_m: 38.0, height_m: 32.0 },
        VesselLook::Iceberg => LookSize { length_m: 90.0, beam_m: 70.0, height_m: 60.0 },
    }
}

fn painted(materials: &mut Assets<StandardMaterial>, color: Color, metallic: f32, roughness: f32) -> Handle<StandardMaterial> { // primitive-ok: 材質の値
    materials.add(StandardMaterial { base_color: color, metallic, perceptual_roughness: roughness, ..default() })
}

/// 外観の実体を作って返す。親に付けるのは呼び出し側。
pub fn spawn_vessel_visual(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    look: VesselLook,
) -> Entity {
    let size: LookSize = look_size(look);
    let root: Entity = commands.spawn((Transform::IDENTITY, Visibility::default())).id();
    let hull_color: Color = match look {
        VesselLook::EnemySurfaceShip => Color::srgb(0.32, 0.35, 0.38),
        VesselLook::EnemyHelicopter => Color::srgb(0.22, 0.25, 0.22),
        VesselLook::EnemySubmarine => Color::srgb(0.08, 0.09, 0.1),
        VesselLook::MerchantTanker => Color::srgb(0.45, 0.12, 0.1),
        VesselLook::Iceberg => Color::srgb(0.85, 0.93, 1.0),
    };
    let rough: f32 = if look == VesselLook::Iceberg { 0.35 } else { 0.55 }; // primitive-ok: 材質の値
    let hull: Handle<StandardMaterial> = painted(materials, hull_color, 0.4, rough);
    let deck: Handle<StandardMaterial> = painted(materials, Color::srgb(0.6, 0.6, 0.58), 0.2, 0.7);

    // 部品: (形, 材質, 位置, 縮尺)
    let mut parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Transform)> = Vec::new();
    match look {
        VesselLook::EnemySurfaceShip | VesselLook::MerchantTanker => {
            let hull_mesh: Handle<Mesh> = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
            let draft: f32 = size.height_m * 0.35; // primitive-ok: 計算の途中
            parts.push((
                hull_mesh.clone(),
                hull.clone(),
                Transform::from_xyz(0.0, 0.0, 0.0).with_scale(Vec3::new(size.beam_m, draft, size.length_m)),
            ));
            // 艦首をくさび形に見せる。
            parts.push((
                hull_mesh.clone(),
                hull.clone(),
                Transform::from_xyz(0.0, 0.0, -size.length_m * 0.5)
                    .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4))
                    .with_scale(Vec3::new(size.beam_m * 0.7, draft, size.beam_m * 0.7)),
            ));
            let (house_z, house_len): (f32, f32) = if look == VesselLook::MerchantTanker { // primitive-ok: 計算の途中
                (size.length_m * 0.38, size.length_m * 0.12)
            } else {
                (size.length_m * 0.05, size.length_m * 0.35)
            };
            parts.push((
                hull_mesh.clone(),
                deck.clone(),
                Transform::from_xyz(0.0, draft * 0.5 + size.height_m * 0.3, house_z)
                    .with_scale(Vec3::new(size.beam_m * 0.6, size.height_m * 0.6, house_len)),
            ));
        }
        VesselLook::EnemyHelicopter => {
            let body: Handle<Mesh> = meshes.add(Sphere::new(0.5).mesh().uv(12, 8));
            let tail: Handle<Mesh> = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
            let rotor: Handle<Mesh> = meshes.add(Cylinder::new(0.5, 0.05));
            parts.push((body, hull.clone(), Transform::from_scale(Vec3::new(size.beam_m, size.height_m * 0.6, size.length_m * 0.45))));
            parts.push((
                tail,
                hull.clone(),
                Transform::from_xyz(0.0, 0.3, size.length_m * 0.35).with_scale(Vec3::new(0.35, 0.35, size.length_m * 0.5)),
            ));
            parts.push((rotor, deck.clone(), Transform::from_xyz(0.0, size.height_m * 0.45, 0.0).with_scale(Vec3::new(size.length_m * 0.9, 1.0, size.length_m * 0.9))));
        }
        VesselLook::EnemySubmarine => {
            let body: Handle<Mesh> = meshes.add(Sphere::new(0.5).mesh().uv(24, 12));
            let sail: Handle<Mesh> = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
            parts.push((body, hull.clone(), Transform::from_scale(Vec3::new(size.beam_m, size.beam_m, size.length_m))));
            parts.push((
                sail,
                hull.clone(),
                Transform::from_xyz(0.0, size.beam_m * 0.5 + 1.5, -size.length_m * 0.1).with_scale(Vec3::new(2.2, 5.0, 10.0)),
            ));
        }
        VesselLook::Iceberg => {
            let ice: Handle<Mesh> = meshes.add(Sphere::new(0.5).mesh().uv(14, 10));
            parts.push((ice.clone(), hull.clone(), Transform::from_scale(Vec3::new(size.beam_m, size.height_m, size.length_m))));
            parts.push((
                ice,
                hull.clone(),
                Transform::from_xyz(size.beam_m * 0.25, size.height_m * 0.15, size.length_m * 0.15)
                    .with_rotation(Quat::from_rotation_y(0.7))
                    .with_scale(Vec3::new(size.beam_m * 0.55, size.height_m * 0.8, size.length_m * 0.5)),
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
            assert!(s.length_m > 0.0 && s.beam_m > 0.0 && s.height_m > 0.0, "{look:?}");
            assert!(s.length_m.is_finite() && s.beam_m.is_finite() && s.height_m.is_finite());
        }
    }

    #[test]
    fn tanker_is_the_longest_and_helicopter_the_smallest() {
        for look in ALL {
            assert!(look_size(look).length_m <= look_size(VesselLook::MerchantTanker).length_m);
            assert!(look_size(look).length_m >= look_size(VesselLook::EnemyHelicopter).length_m);
        }
    }
}
