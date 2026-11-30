//! 海底の高さ場。Bevy にも rapier にも依存しない。
//!
//! 座標は Bevy と同じ（Y が上、海面が 0）。X は東、Z は南。高さ場は原点を中心に置く。

use noise::{Fbm, MultiFractal, NoiseFn, Perlin};

use crate::units::Meters;

/// 一辺の長さ（約 4km 四方）。
pub const TERRAIN_SIZE_M: Meters = 4000.0;
/// 一辺の頂点数。細かくするとメッシュと rapier の衝突形状が重くなる。
pub const TERRAIN_SAMPLES: usize = 129;
/// 海底のいちばん浅い深度と深い深度。
pub const MIN_FLOOR_DEPTH_M: Meters = 150.0;
pub const MAX_FLOOR_DEPTH_M: Meters = 500.0;
pub const TERRAIN_SEED: u32 = 20_260_601;
/// 起伏の最も大きいうねりの波長（m）。
const TERRAIN_WAVELENGTH_M: f64 = 1800.0;
const TERRAIN_OCTAVES: usize = 5;
/// Fbm の出力は ±1 に届きにくいので、値域を広げてから範囲に収める。
const NOISE_CONTRAST: f64 = 1.7;

#[derive(Debug, Clone)]
pub struct Heightfield {
    samples: usize,
    size_m: Meters,
    /// Y 座標（m、負）。添字は `row * samples + col`。col が X、row が Z。
    heights: Vec<f32>,
}

impl Heightfield {
    pub fn generate(seed: u32) -> Self {
        let samples: usize = TERRAIN_SAMPLES;
        let size_m: Meters = TERRAIN_SIZE_M;
        let fbm: Fbm<Perlin> = Fbm::<Perlin>::new(seed).set_octaves(TERRAIN_OCTAVES);
        let step: f64 = f64::from(size_m) / (samples - 1) as f64;
        let half: f64 = f64::from(size_m) / 2.0;
        let mid_depth: f64 = f64::from(MIN_FLOOR_DEPTH_M + MAX_FLOOR_DEPTH_M) / 2.0;
        let half_range: f64 = f64::from(MAX_FLOOR_DEPTH_M - MIN_FLOOR_DEPTH_M) / 2.0;

        let mut heights: Vec<f32> = Vec::with_capacity(samples * samples);
        for row in 0..samples {
            for col in 0..samples {
                let x: f64 = -half + col as f64 * step;
                let z: f64 = -half + row as f64 * step;
                let n: f64 = fbm.get([x / TERRAIN_WAVELENGTH_M, z / TERRAIN_WAVELENGTH_M]);
                let depth: f64 = mid_depth + half_range * (n * NOISE_CONTRAST).clamp(-1.0, 1.0);
                heights.push(-depth as f32);
            }
        }
        Self { samples, size_m, heights }
    }

    pub fn samples(&self) -> usize {
        self.samples
    }

    pub fn size_m(&self) -> Meters {
        self.size_m
    }

    pub fn cell_size_m(&self) -> Meters {
        self.size_m / (self.samples - 1) as f32
    }

    pub fn height_at_index(&self, row: usize, col: usize) -> f32 {
        self.heights[row * self.samples + col]
    }

    /// 頂点座標。
    pub fn position_at_index(&self, row: usize, col: usize) -> [f32; 3] {
        let half: f32 = self.size_m / 2.0;
        let step: f32 = self.cell_size_m();
        [-half + col as f32 * step, self.height_at_index(row, col), -half + row as f32 * step]
    }

    /// 中心差分による単位法線。端は片側差分になる。
    pub fn normal_at_index(&self, row: usize, col: usize) -> [f32; 3] {
        let last: usize = self.samples - 1;
        let (col_lo, col_hi) = (col.saturating_sub(1), (col + 1).min(last));
        let (row_lo, row_hi) = (row.saturating_sub(1), (row + 1).min(last));
        let step: f32 = self.cell_size_m();
        let dy_dx: f32 = (self.height_at_index(row, col_hi) - self.height_at_index(row, col_lo))
            / ((col_hi - col_lo) as f32 * step);
        let dy_dz: f32 = (self.height_at_index(row_hi, col) - self.height_at_index(row_lo, col))
            / ((row_hi - row_lo) as f32 * step);
        let length: f32 = (dy_dx * dy_dx + 1.0 + dy_dz * dy_dz).sqrt();
        [-dy_dx / length, 1.0 / length, -dy_dz / length]
    }

    /// 任意の (x, z) での海底の Y 座標を、メッシュと同じ三角形分割で求める。範囲外は端の値。
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let half: f32 = self.size_m / 2.0;
        let step: f32 = self.cell_size_m();
        let last_cell: usize = self.samples - 2;
        let fx: f32 = ((x + half) / step).clamp(0.0, (self.samples - 1) as f32);
        let fz: f32 = ((z + half) / step).clamp(0.0, (self.samples - 1) as f32);
        let col: usize = (fx.floor() as usize).min(last_cell);
        let row: usize = (fz.floor() as usize).min(last_cell);
        let u: f32 = fx - col as f32;
        let v: f32 = fz - row as f32;
        let h00: f32 = self.height_at_index(row, col);
        let h10: f32 = self.height_at_index(row, col + 1);
        let h01: f32 = self.height_at_index(row + 1, col);
        let h11: f32 = self.height_at_index(row + 1, col + 1);
        // 斜辺は (row, col+1) と (row+1, col) を結ぶ。
        if u + v <= 1.0 {
            h00 + (h10 - h00) * u + (h01 - h00) * v
        } else {
            h11 + (h01 - h11) * (1.0 - u) + (h10 - h11) * (1.0 - v)
        }
    }

    pub fn depth_at(&self, x: f32, z: f32) -> Meters {
        -self.height_at(x, z)
    }

    /// rapier の高さ場に渡す値。rapier は列優先で受け取る。
    pub fn heights_column_major(&self) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::with_capacity(self.heights.len());
        for col in 0..self.samples {
            for row in 0..self.samples {
                out.push(self.height_at_index(row, col));
            }
        }
        out
    }
}

/// メッシュに渡す頂点データ。
#[derive(Debug, Clone)]
pub struct TerrainMeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

pub fn build_mesh_data(field: &Heightfield) -> TerrainMeshData {
    let n: usize = field.samples();
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(n * n);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(n * n);
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(n * n);
    for row in 0..n {
        for col in 0..n {
            positions.push(field.position_at_index(row, col));
            normals.push(field.normal_at_index(row, col));
            uvs.push([col as f32 / (n - 1) as f32, row as f32 / (n - 1) as f32]);
        }
    }

    let mut indices: Vec<u32> = Vec::with_capacity((n - 1) * (n - 1) * 6);
    let n32: u32 = n as u32;
    for row in 0..n32 - 1 {
        for col in 0..n32 - 1 {
            let i: u32 = row * n32 + col;
            // 上から見て反時計回りを表にする。斜辺は height_at と同じ向き。
            indices.extend_from_slice(&[i, i + n32, i + 1, i + 1, i + n32, i + n32 + 1]);
        }
    }
    TerrainMeshData { positions, normals, uvs, indices }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field() -> Heightfield {
        Heightfield::generate(TERRAIN_SEED)
    }

    #[test]
    fn depths_stay_within_configured_band() {
        let field: Heightfield = field();
        for row in 0..field.samples() {
            for col in 0..field.samples() {
                let depth: f32 = -field.height_at_index(row, col);
                assert!(
                    (MIN_FLOOR_DEPTH_M - 0.01..=MAX_FLOOR_DEPTH_M + 0.01).contains(&depth),
                    "depth {depth} at ({row},{col})"
                );
            }
        }
    }

    #[test]
    fn terrain_has_real_relief() {
        let field: Heightfield = field();
        let depths: Vec<f32> = (0..field.samples())
            .flat_map(|row| (0..field.samples()).map(move |col| (row, col)))
            .map(|(row, col)| -field.height_at_index(row, col))
            .collect();
        let min: f32 = depths.iter().copied().fold(f32::MAX, f32::min);
        let max: f32 = depths.iter().copied().fold(f32::MIN, f32::max);
        assert!(max - min > 150.0, "relief {} m is too flat", max - min);
    }

    #[test]
    fn generation_is_deterministic() {
        assert_eq!(field().heights, field().heights);
    }

    #[test]
    fn start_position_has_room_for_the_submarine() {
        // 開始深度 100m の艦が、船体の長さ分の周囲で海底に触れないこと。
        let field: Heightfield = field();
        for (x, z) in [(0.0, 0.0), (55.0, 0.0), (-55.0, 0.0), (0.0, 55.0), (0.0, -55.0)] {
            assert!(field.depth_at(x, z) > 120.0);
        }
    }

    #[test]
    fn height_at_matches_grid_points() {
        let field: Heightfield = field();
        let [x, y, z] = field.position_at_index(10, 20);
        assert!((field.height_at(x, z) - y).abs() < 1e-3);
    }

    #[test]
    fn normals_are_unit_and_point_up() {
        let field: Heightfield = field();
        for (row, col) in [(0, 0), (5, 9), (64, 64), (128, 128)] {
            let [nx, ny, nz] = field.normal_at_index(row, col);
            assert!((nx * nx + ny * ny + nz * nz - 1.0).abs() < 1e-4);
            assert!(ny > 0.0);
        }
    }

    #[test]
    fn mesh_data_counts_are_consistent() {
        let field: Heightfield = field();
        let mesh: TerrainMeshData = build_mesh_data(&field);
        let n: usize = field.samples();
        assert_eq!(mesh.positions.len(), n * n);
        assert_eq!(mesh.normals.len(), n * n);
        assert_eq!(mesh.uvs.len(), n * n);
        assert_eq!(mesh.indices.len(), (n - 1) * (n - 1) * 6);
        assert!(mesh.indices.iter().all(|&i| (i as usize) < n * n));
    }

    #[test]
    fn mesh_triangles_face_upward() {
        let field: Heightfield = field();
        let mesh: TerrainMeshData = build_mesh_data(&field);
        for tri in mesh.indices.chunks(3).step_by(97) {
            let a: [f32; 3] = mesh.positions[tri[0] as usize];
            let b: [f32; 3] = mesh.positions[tri[1] as usize];
            let c: [f32; 3] = mesh.positions[tri[2] as usize];
            let u: [f32; 3] = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v: [f32; 3] = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let normal_y: f32 = u[2] * v[0] - u[0] * v[2];
            assert!(normal_y > 0.0);
        }
    }
}
