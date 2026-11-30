//! 潜水艦のプロシージャルな外観。艦首は -Z 方向。

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::prelude::*;

use crate::units::Meters;

pub const HULL_RADIUS_M: Meters = 5.0;
/// 全長（円筒部 + 前後の半球）。
pub const HULL_LENGTH_M: Meters = 110.0;
const HULL_CYLINDER_LENGTH_M: Meters = HULL_LENGTH_M - 2.0 * HULL_RADIUS_M;

const SAIL_SIZE_M: Vec3 = Vec3::new(3.2, 8.0, 14.0);
const SAIL_OFFSET_FROM_CENTER_M: Meters = -18.0;

const STERN_Z_M: Meters = HULL_LENGTH_M / 2.0;
const RUDDER_SPAN_M: Meters = 15.0;
const RUDDER_THICKNESS_M: Meters = 0.7;
const RUDDER_CHORD_M: Meters = 6.0;
const RUDDER_SETBACK_M: Meters = 4.0;
const BOW_PLANE_SPAN_M: Meters = 9.0;
const BOW_PLANE_Z_M: Meters = -(HULL_LENGTH_M / 2.0) + 12.0;

const PROPELLER_HUB_RADIUS_M: Meters = 0.9;
const PROPELLER_HUB_LENGTH_M: Meters = 3.0;
const PROPELLER_BLADE_COUNT: usize = 7;
const PROPELLER_BLADE_SIZE_M: Vec3 = Vec3::new(0.35, 3.6, 1.1);
const PROPELLER_BLADE_RADIAL_OFFSET_M: Meters = 2.4;
const PROPELLER_BLADE_PITCH_RAD: f32 = 0.45;

const STEEL_COLOR: Color = Color::srgb(0.22, 0.25, 0.30);
// 環境マップが無く、金属度を上げすぎると反射する相手がなくて真っ黒になる。
const STEEL_METALLIC: f32 = 0.6;
const STEEL_ROUGHNESS: f32 = 0.3;

/// ピッチをかける子エンティティ。物理ボディはヨーだけ回すので、見た目のピッチはこちらで表す。
#[derive(Component)]
pub struct SubVisual;

#[derive(Component)]
pub struct Propeller;

pub fn spawn_model(
    commands: &mut Commands,
    parent: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let steel: Handle<StandardMaterial> = materials.add(StandardMaterial {
        base_color: STEEL_COLOR,
        metallic: STEEL_METALLIC,
        perceptual_roughness: STEEL_ROUGHNESS,
        ..default()
    });

    let hull: Handle<Mesh> = meshes.add(Capsule3d::new(HULL_RADIUS_M, HULL_CYLINDER_LENGTH_M));
    let sail: Handle<Mesh> = meshes.add(Cuboid::new(SAIL_SIZE_M.x, SAIL_SIZE_M.y, SAIL_SIZE_M.z));
    let rudder_vertical: Handle<Mesh> =
        meshes.add(Cuboid::new(RUDDER_THICKNESS_M, RUDDER_SPAN_M, RUDDER_CHORD_M));
    let rudder_horizontal: Handle<Mesh> =
        meshes.add(Cuboid::new(RUDDER_SPAN_M, RUDDER_THICKNESS_M, RUDDER_CHORD_M));
    let bow_plane: Handle<Mesh> = meshes.add(Cuboid::new(BOW_PLANE_SPAN_M, RUDDER_THICKNESS_M, 3.0));
    let hub: Handle<Mesh> = meshes.add(Cylinder::new(PROPELLER_HUB_RADIUS_M, PROPELLER_HUB_LENGTH_M));
    let blade: Handle<Mesh> = meshes.add(Cuboid::new(
        PROPELLER_BLADE_SIZE_M.x,
        PROPELLER_BLADE_SIZE_M.y,
        PROPELLER_BLADE_SIZE_M.z,
    ));

    let visual: Entity = commands
        .spawn((SubVisual, Transform::IDENTITY, Visibility::default()))
        .id();
    commands.entity(parent).add_child(visual);

    let stern_fin_z: f32 = STERN_Z_M - RUDDER_SETBACK_M;
    commands.entity(visual).with_children(|parts| {
        // カプセルは Y 軸方向なので Z 軸に倒す。
        parts.spawn((
            Mesh3d(hull),
            MeshMaterial3d(steel.clone()),
            Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2)),
        ));
        parts.spawn((
            Mesh3d(sail),
            MeshMaterial3d(steel.clone()),
            Transform::from_xyz(0.0, HULL_RADIUS_M + SAIL_SIZE_M.y / 2.0 - 1.0, SAIL_OFFSET_FROM_CENTER_M),
        ));
        parts.spawn((
            Mesh3d(rudder_vertical),
            MeshMaterial3d(steel.clone()),
            Transform::from_xyz(0.0, 0.0, stern_fin_z),
        ));
        parts.spawn((
            Mesh3d(rudder_horizontal),
            MeshMaterial3d(steel.clone()),
            Transform::from_xyz(0.0, 0.0, stern_fin_z),
        ));
        parts.spawn((
            Mesh3d(bow_plane),
            MeshMaterial3d(steel.clone()),
            Transform::from_xyz(0.0, 0.0, BOW_PLANE_Z_M),
        ));

        parts
            .spawn((
                Propeller,
                Transform::from_xyz(0.0, 0.0, STERN_Z_M + PROPELLER_HUB_LENGTH_M / 2.0),
                Visibility::default(),
            ))
            .with_children(|prop| {
                prop.spawn((
                    Mesh3d(hub),
                    MeshMaterial3d(steel.clone()),
                    Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2)),
                ));
                for index in 0..PROPELLER_BLADE_COUNT {
                    let angle: f32 = TAU * index as f32 / PROPELLER_BLADE_COUNT as f32;
                    let rotation: Quat = Quat::from_rotation_z(angle);
                    let offset: Vec3 = rotation * Vec3::new(0.0, PROPELLER_BLADE_RADIAL_OFFSET_M, 0.0);
                    prop.spawn((
                        Mesh3d(blade.clone()),
                        MeshMaterial3d(steel.clone()),
                        Transform::from_translation(offset)
                            .with_rotation(rotation * Quat::from_rotation_y(PROPELLER_BLADE_PITCH_RAD)),
                    ));
                }
            });
    });
}
