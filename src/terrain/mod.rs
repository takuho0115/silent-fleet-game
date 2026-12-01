//! 海底地形。同じ高さ場から rapier の衝突形状を作る。描画メッシュと等深線の材質は C-16 が持つ。

pub mod heightfield;
pub mod material;

use bevy::prelude::*;
use bevy_rapier3d::prelude::*;

use heightfield::Heightfield;

/// 「海底である」印。接触の相手がこの印を持つかを C-05 が出来事に載せる（IF-03-07）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seabed;

/// 高さ場の衝突形状。高さ場の読み取り（`height_at`）と同じ高さ・同じ範囲になる。
pub fn seabed_collider(field: &Heightfield) -> Collider {
    Collider::heightfield(
        field.heights_column_major(),
        field.samples().get(),
        field.samples().get(),
        Vec3::new(field.size_m().get(), 1.0, field.size_m().get()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario;
    use crate::units::{AreaId, Finite, GridIndex, HorizontalPosition};

    const RAY_START_HEIGHT_M: f32 = 100.0; // primitive-ok: 試験の定数

    fn field() -> Heightfield {
        let def = AreaId::parse("tokyo-sagami")
            .ok()
            .and_then(|id| scenario::lookup(&id));
        Heightfield::generate(&def.expect("known area").terrain())
    }

    /// rapier の高さ場と Heightfield が、非対称な点でも同じ高さを返すこと。
    #[test]
    fn collider_matches_heightfield_at_sample_points() {
        let field: Heightfield = field();
        let collider: Collider = seabed_collider(&field);
        for (row, col) in [
            (10_usize, 100_usize),
            (100, 10),
            (30, 31),
            (64, 64),
            (120, 5),
        ] {
            let at = field.position_at_index(GridIndex::new(row), GridIndex::new(col));
            // 描画と同じ座標（X = 東、Y = −深度、Z = −北）に直す。
            let (x, y, z) = (
                at.horizontal().east().get(),
                -at.depth().get(),
                -at.horizontal().north().get(),
            );
            let origin: Vec3 = Vec3::new(x, RAY_START_HEIGHT_M, z);
            let toi: f32 = collider
                .cast_ray(
                    Vec3::ZERO,
                    Quat::IDENTITY,
                    origin,
                    Vec3::NEG_Y,
                    10_000.0,
                    true,
                )
                .expect("ray hits the seabed");
            assert!(
                ((RAY_START_HEIGHT_M - toi) - y).abs() < 0.05,
                "row={row} col={col}"
            );
        }
    }

    /// セルの内部でも、メッシュ側の三角形分割と食い違わないこと。
    #[test]
    fn collider_matches_heightfield_inside_cells() {
        let field: Heightfield = field();
        let collider: Collider = seabed_collider(&field);
        let mut worst: f32 = 0.0;
        for (row, col) in [(10_usize, 100_usize), (100, 10), (30, 31), (64, 64)] {
            let at = field.position_at_index(GridIndex::new(row), GridIndex::new(col));
            let (x, z) = (at.horizontal().east().get(), -at.horizontal().north().get());
            for (du, dv) in [
                (0.25_f32, 0.25_f32),
                (0.75, 0.75),
                (0.25, 0.75),
                (0.75, 0.25),
            ] {
                let (px, pz) = (
                    x + du * field.cell_size_m().get(),
                    z + dv * field.cell_size_m().get(),
                );
                let height: f32 = -field
                    .depth_at(HorizontalPosition::new(
                        Finite::or_zero(px),
                        Finite::or_zero(-pz),
                    ))
                    .get();
                let toi: f32 = collider
                    .cast_ray(
                        Vec3::ZERO,
                        Quat::IDENTITY,
                        Vec3::new(px, RAY_START_HEIGHT_M, pz),
                        Vec3::NEG_Y,
                        10_000.0,
                        true,
                    )
                    .expect("ray hits the seabed");
                worst = worst.max(((RAY_START_HEIGHT_M - toi) - height).abs());
            }
        }
        assert!(worst < 0.05, "mesh and collider disagree by {worst} m");
    }
}
