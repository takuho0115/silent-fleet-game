//! 海底の高さ場。Bevy にも rapier にも依存しない。
//!
//! 内部の座標は Bevy と同じ（Y が上、海面が 0、X が東、Z が南）。外へ出す深度は北向きを正とする
//! 水平の位置（`HorizontalPosition`）から引き、変換（Z = −北）はこのファイルの 1 か所に置く。

use noise::{Fbm, MultiFractal, NoiseFn, Perlin};

use crate::scenario::{TerrainShape, TerrainSpec, AREA_SIDE_M};
use crate::units::{Depth, Finite, HorizontalPosition};

/// 一辺の標本数。細かくするとメッシュと rapier の衝突形状が重くなる。
pub const TERRAIN_SAMPLES: usize = 129; // primitive-ok: 型定義に 格子の標本数 の型が無い
/// 起伏の最も大きいうねりの波長（m）。
const TERRAIN_WAVELENGTH_M: f64 = 1800.0; // primitive-ok: 型定義に 地形の定数 の型が無い
const TERRAIN_OCTAVES: usize = 5; // primitive-ok: 型定義に 地形の定数 の型が無い
/// Fbm の出力は ±1 に届きにくいので、値域を広げてから範囲に収める。
const NOISE_CONTRAST: f64 = 1.7; // primitive-ok: 型定義に 地形の定数 の型が無い

/// 範囲に対する起伏の振れ幅の割合（形の種類ごと）。
fn relief_ratio(shape: TerrainShape) -> f64 { // primitive-ok: 型定義に 地形の定数 の型が無い
    match shape {
        TerrainShape::Slope => 0.25,
        TerrainShape::Basin => 0.2,
        TerrainShape::Shelf => 0.4,
    }
}

/// 形の種類ごとの基準（0 が最浅、1 が最深）。`north_m` は北向きが正。
fn base_fraction(shape: TerrainShape, east_m: f64, north_m: f64) -> f64 { // primitive-ok: 型定義に 地形の定数 の型が無い
    let half: f64 = f64::from(AREA_SIDE_M) / 2.0; // primitive-ok: 計算の途中値
    match shape {
        TerrainShape::Slope => (north_m + half) / (2.0 * half),
        TerrainShape::Basin => 1.0 - (east_m.hypot(north_m) / half).min(1.0),
        TerrainShape::Shelf => 0.5,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heightfield {
    samples: usize, // primitive-ok: 型定義に 格子の標本数 の型が無い
    size_m: f32,    // primitive-ok: 型定義に 海域の広さ の型が無い
    /// Y 座標（m、負）。添字は `row * samples + col`。col が X、row が Z。
    heights: Vec<f32>, // primitive-ok: 型定義に 格子の高さ の型が無い
    /// 引き当てに失敗したときの安全側の値。
    shallowest: Depth,
}

impl Heightfield {
    /// 同じ地形のもとからは、毎回同じ格子ができる（乱数はシードだけから導く）。
    pub fn generate(spec: &TerrainSpec) -> Heightfield {
        let samples: usize = TERRAIN_SAMPLES; // primitive-ok: 計算の途中値
        let size_m: f32 = AREA_SIDE_M; // primitive-ok: 計算の途中値
        let fbm: Fbm<Perlin> = Fbm::<Perlin>::new(spec.seed.get()).set_octaves(TERRAIN_OCTAVES);
        let step: f64 = f64::from(size_m) / (samples - 1) as f64; // primitive-ok: 計算の途中値
        let half: f64 = f64::from(size_m) / 2.0; // primitive-ok: 計算の途中値
        let min_depth: f64 = f64::from(spec.shallowest.get()); // primitive-ok: 計算の途中値
        let max_depth: f64 = f64::from(spec.deepest.get()); // primitive-ok: 計算の途中値
        let relief: f64 = relief_ratio(spec.shape); // primitive-ok: 計算の途中値

        let mut heights: Vec<f32> = Vec::with_capacity(samples * samples); // primitive-ok: 格子の内部表現
        for row in 0..samples {
            for col in 0..samples {
                let east: f64 = -half + col as f64 * step; // primitive-ok: 計算の途中値
                let south: f64 = -half + row as f64 * step; // primitive-ok: 計算の途中値
                let n: f64 = fbm.get([east / TERRAIN_WAVELENGTH_M, south / TERRAIN_WAVELENGTH_M]); // primitive-ok: 計算の途中値
                let fraction: f64 = (base_fraction(spec.shape, east, -south) // primitive-ok: 計算の途中値
                    + relief * (n * NOISE_CONTRAST).clamp(-1.0, 1.0))
                .clamp(0.0, 1.0); // primitive-ok: 計算の途中値
                let depth: f64 = min_depth + (max_depth - min_depth) * fraction; // primitive-ok: 計算の途中値
                heights.push(-depth as f32);
            }
        }
        Heightfield { samples, size_m, heights, shallowest: spec.shallowest }
    }

    pub fn samples(&self) -> usize { // primitive-ok: 型定義に 格子の標本数 の型が無い
        self.samples
    }

    pub fn size_m(&self) -> f32 { // primitive-ok: 型定義に 海域の広さ の型が無い
        self.size_m
    }

    pub fn cell_size_m(&self) -> f32 { // primitive-ok: 型定義に 海域の広さ の型が無い
        self.size_m / (self.samples - 1) as f32
    }

    pub fn height_at_index(&self, row: usize, col: usize) -> f32 { // primitive-ok: 型定義に 格子の高さ の型が無い
        self.heights[row * self.samples + col]
    }

    /// 頂点座標（エンジンの座標）。
    pub fn position_at_index(&self, row: usize, col: usize) -> [f32; 3] { // primitive-ok: 型定義に 格子の高さ の型が無い
        let half: f32 = self.size_m / 2.0; // primitive-ok: 計算の途中値
        let step: f32 = self.cell_size_m(); // primitive-ok: 計算の途中値
        [-half + col as f32 * step, self.height_at_index(row, col), -half + row as f32 * step]
    }

    /// 中心差分による単位法線。端は片側差分になる。
    pub fn normal_at_index(&self, row: usize, col: usize) -> [f32; 3] { // primitive-ok: 型定義に 格子の高さ の型が無い
        let last: usize = self.samples - 1; // primitive-ok: 計算の途中値
        let (col_lo, col_hi) = (col.saturating_sub(1), (col + 1).min(last));
        let (row_lo, row_hi) = (row.saturating_sub(1), (row + 1).min(last));
        let step: f32 = self.cell_size_m(); // primitive-ok: 計算の途中値
        let dy_dx: f32 = (self.height_at_index(row, col_hi) - self.height_at_index(row, col_lo)) // primitive-ok: 計算の途中値
            / ((col_hi - col_lo) as f32 * step); // primitive-ok: 計算の途中値
        let dy_dz: f32 = (self.height_at_index(row_hi, col) - self.height_at_index(row_lo, col)) // primitive-ok: 計算の途中値
            / ((row_hi - row_lo) as f32 * step); // primitive-ok: 計算の途中値
        let length: f32 = (dy_dx * dy_dx + 1.0 + dy_dz * dy_dz).sqrt(); // primitive-ok: 計算の途中値
        [-dy_dx / length, 1.0 / length, -dy_dz / length]
    }

    /// 任意の (x, z) での海底の Y 座標を、メッシュと同じ三角形分割で求める。範囲外は端の値。
    pub fn height_at(&self, x: f32, z: f32) -> f32 { // primitive-ok: 型定義に 格子の高さ の型が無い
        let half: f32 = self.size_m / 2.0; // primitive-ok: 計算の途中値
        let step: f32 = self.cell_size_m(); // primitive-ok: 計算の途中値
        let last_cell: usize = self.samples - 2; // primitive-ok: 計算の途中値
        let fx: f32 = ((x + half) / step).clamp(0.0, (self.samples - 1) as f32); // primitive-ok: 計算の途中値
        let fz: f32 = ((z + half) / step).clamp(0.0, (self.samples - 1) as f32); // primitive-ok: 計算の途中値
        let col: usize = (fx.floor() as usize).min(last_cell); // primitive-ok: 計算の途中値
        let row: usize = (fz.floor() as usize).min(last_cell); // primitive-ok: 計算の途中値
        let u: f32 = fx - col as f32; // primitive-ok: 計算の途中値
        let v: f32 = fz - row as f32; // primitive-ok: 計算の途中値
        let h00: f32 = self.height_at_index(row, col); // primitive-ok: 計算の途中値
        let h10: f32 = self.height_at_index(row, col + 1); // primitive-ok: 計算の途中値
        let h01: f32 = self.height_at_index(row + 1, col); // primitive-ok: 計算の途中値
        let h11: f32 = self.height_at_index(row + 1, col + 1); // primitive-ok: 計算の途中値
        // 斜辺は (row, col+1) と (row+1, col) を結ぶ。
        if u + v <= 1.0 {
            h00 + (h10 - h00) * u + (h01 - h00) * v
        } else {
            h11 + (h01 - h11) * (1.0 - u) + (h10 - h11) * (1.0 - v)
        }
    }

    /// 位置から海底の深度を引く。範囲の外は最も近い端の値。
    pub fn depth_at(&self, position: HorizontalPosition) -> Depth {
        let raw: f32 = -self.height_at(position.east().get(), -position.north().get()); // primitive-ok: 計算の途中値
        Finite::new(raw)
            .ok()
            .and_then(|f| Depth::new(f).ok())
            .unwrap_or(self.shallowest)
    }

    /// rapier の高さ場に渡す値。rapier は列優先で受け取る。
    pub fn heights_column_major(&self) -> Vec<f32> { // primitive-ok: 型定義に 格子の高さ の型が無い
        let mut out: Vec<f32> = Vec::with_capacity(self.heights.len()); // primitive-ok: 格子の内部表現
        for col in 0..self.samples {
            for row in 0..self.samples {
                out.push(self.height_at_index(row, col));
            }
        }
        out
    }

    /// 格子全体の要約。同じ格子かの比較に使う。
    pub fn checksum(&self) -> u64 { // primitive-ok: 型定義に 格子の要約 の型が無い
        self.heights
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |acc, h| (acc ^ u64::from(h.to_bits())).wrapping_mul(0x0000_0100_0000_01b3))
    }
}

/// メッシュに渡す頂点データ。
#[derive(Debug, Clone)]
pub struct TerrainMeshData {
    pub positions: Vec<[f32; 3]>, // primitive-ok: 型定義に メッシュの頂点 の型が無い
    pub normals: Vec<[f32; 3]>,   // primitive-ok: 型定義に メッシュの頂点 の型が無い
    pub uvs: Vec<[f32; 2]>,       // primitive-ok: 型定義に メッシュの頂点 の型が無い
    pub indices: Vec<u32>,        // primitive-ok: 型定義に メッシュの頂点 の型が無い
}

pub fn build_mesh_data(field: &Heightfield) -> TerrainMeshData {
    let n: usize = field.samples(); // primitive-ok: 計算の途中値
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(n * n); // primitive-ok: メッシュの内部表現
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(n * n); // primitive-ok: メッシュの内部表現
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(n * n); // primitive-ok: メッシュの内部表現
    for row in 0..n {
        for col in 0..n {
            positions.push(field.position_at_index(row, col));
            normals.push(field.normal_at_index(row, col));
            uvs.push([col as f32 / (n - 1) as f32, row as f32 / (n - 1) as f32]);
        }
    }

    let mut indices: Vec<u32> = Vec::with_capacity((n - 1) * (n - 1) * 6); // primitive-ok: メッシュの内部表現
    let n32: u32 = n as u32; // primitive-ok: 計算の途中値
    for row in 0..n32 - 1 {
        for col in 0..n32 - 1 {
            let i: u32 = row * n32 + col; // primitive-ok: 計算の途中値
            // 上から見て反時計回りを表にする。斜辺は height_at と同じ向き。
            indices.extend_from_slice(&[i, i + n32, i + 1, i + 1, i + n32, i + n32 + 1]);
        }
    }
    TerrainMeshData { positions, normals, uvs, indices }
}
