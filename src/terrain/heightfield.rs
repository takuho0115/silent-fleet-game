//! 海底の高さ場。Bevy にも rapier にも依存しない。
//!
//! 内部の座標は Bevy と同じ（Y が上、海面が 0、X が東、Z が南）。外へ出す深度は北向きを正とする
//! 水平の位置（`HorizontalPosition`）から引き、変換（Z = −北）はこのファイルの 1 か所に置く。
//! 格子の中身は深度（海面から下向きの正の値）で持ち、Y への変換は rapier とメッシュへ渡す 2 か所だけで行う。

use noise::{Fbm, MultiFractal, NoiseFn, Perlin};

use crate::scenario::{AREA_SIDE_M, TerrainShape, TerrainSpec};
use crate::units::{
    Count, Depth, Distance, Finite, GridChecksum, GridIndex, GridSampleCount, HorizontalPosition,
    Position, Ratio, UnitFraction,
};

/// 一辺の標本数。細かくするとメッシュと rapier の衝突形状が重くなる。
pub const TERRAIN_SAMPLES: GridSampleCount = GridSampleCount::from_const(129);
/// 起伏の最も大きいうねりの波長。
const TERRAIN_WAVELENGTH: Distance = Distance::from_const(1800.0);
/// Fbm の出力は ±1 に届きにくいので、値域を広げてから範囲に収める。
const NOISE_CONTRAST: Ratio = Ratio::from_const(1.7);

/// 範囲に対する起伏の振れ幅の割合（形の種類ごと。`TerrainShape::ALL` と同じ宣言順）。
const RELIEF_RATIOS: [UnitFraction; 3] = [
    UnitFraction::from_const(0.25),
    UnitFraction::from_const(0.2),
    UnitFraction::from_const(0.4),
];

/// 範囲に対する起伏の振れ幅の割合（形の種類ごと）。
fn relief_ratio(shape: TerrainShape) -> UnitFraction {
    RELIEF_RATIOS[shape as usize]
}

/// 形の種類ごとの基準（0 が最浅、1 が最深）。`TerrainShape::ALL` と同じ宣言順。
const BASE_FRACTIONS: [fn(HorizontalPosition) -> UnitFraction; 3] =
    [slope_base, basin_base, shelf_base];

/// 形の種類ごとの基準（0 が最浅、1 が最深）。位置の north は北向きが正。
fn base_fraction(shape: TerrainShape, position: HorizontalPosition) -> UnitFraction {
    BASE_FRACTIONS[shape as usize](position)
}

/// 斜面。南が浅く北が深い。
fn slope_base(position: HorizontalPosition) -> UnitFraction {
    let north = f64::from(position.north().get());
    let half = f64::from(AREA_SIDE_M.get()) / 2.0;
    UnitFraction::from_const(((north + half) / (2.0 * half)).clamp(0.0, 1.0) as f32)
}

/// 盆地。中央が深い。
fn basin_base(position: HorizontalPosition) -> UnitFraction {
    let east = f64::from(position.east().get());
    let north = f64::from(position.north().get());
    let half = f64::from(AREA_SIDE_M.get()) / 2.0;
    let raw = 1.0 - (east.hypot(north) / half).min(1.0);
    UnitFraction::from_const(raw.clamp(0.0, 1.0) as f32)
}

/// 大陸棚。全体が中くらい。
fn shelf_base(_position: HorizontalPosition) -> UnitFraction {
    UnitFraction::from_const(0.5)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heightfield {
    samples: GridSampleCount,
    size: Distance,
    /// 深度（海面から下向きの正の値）。添字は `row * samples + col`。col が X、row が Z。
    heights: Vec<Depth>,
    /// 引き当てに失敗したときの安全側の値。
    shallowest: Depth,
}

impl Heightfield {
    /// 同じ地形のもとからは、毎回同じ格子ができる（乱数はシードだけから導く）。
    pub fn generate(spec: &TerrainSpec) -> Heightfield {
        let samples = TERRAIN_SAMPLES.get();
        let fbm = Fbm::<Perlin>::new(spec.seed.get()).set_octaves(Count::of_len(5).get());
        let step = f64::from(AREA_SIDE_M.get()) / (samples - 1) as f64;
        let half = f64::from(AREA_SIDE_M.get()) / 2.0;
        let wavelength = f64::from(TERRAIN_WAVELENGTH.get());
        let contrast = f64::from(NOISE_CONTRAST.get());
        let min_depth = f64::from(spec.shallowest.get());
        let max_depth = f64::from(spec.deepest.get());
        let relief = f64::from(relief_ratio(spec.shape).get());

        let mut heights = Vec::with_capacity(samples * samples);
        for row in 0..samples {
            for col in 0..samples {
                let east = -half + col as f64 * step;
                let south = -half + row as f64 * step;
                let n = fbm.get([east / wavelength, south / wavelength]);
                let position = HorizontalPosition::new(
                    Finite::or_zero(east as f32),
                    Finite::or_zero(-south as f32),
                );
                let base = f64::from(base_fraction(spec.shape, position).get());
                let fraction = (base + relief * (n * contrast).clamp(-1.0, 1.0)).clamp(0.0, 1.0);
                let depth = min_depth + (max_depth - min_depth) * fraction;
                heights.push(Depth::saturating(Finite::or_zero(depth as f32)));
            }
        }
        Heightfield {
            samples: TERRAIN_SAMPLES,
            size: AREA_SIDE_M,
            heights,
            shallowest: spec.shallowest,
        }
    }

    pub fn samples(&self) -> GridSampleCount {
        self.samples
    }

    pub fn size_m(&self) -> Distance {
        self.size
    }

    /// 1 マスの幅。
    pub fn cell_size_m(&self) -> Distance {
        Distance::from_const(self.size.get() / (self.samples.get() - 1) as f32)
    }

    pub fn depth_at_index(&self, row: GridIndex, col: GridIndex) -> Depth {
        self.heights[row.get() * self.samples.get() + col.get()]
    }

    /// 頂点の位置（水平の位置と深度）。メッシュへ渡すときに engine の座標へ直す。
    pub fn position_at_index(&self, row: GridIndex, col: GridIndex) -> Position {
        let half = self.size.get() / 2.0;
        let step = self.cell_size_m().get();
        let east = Finite::or_zero(-half + col.get() as f32 * step);
        let north = Finite::or_zero(half - row.get() as f32 * step);
        Position::new(
            HorizontalPosition::new(east, north),
            self.depth_at_index(row, col),
        )
    }

    /// 中心差分による単位法線。端は片側差分になる。
    // primitive-ok: 外部の API の型（Bevy の Mesh::ATTRIBUTE_NORMAL に積む 1 要素）
    pub fn normal_at_index(&self, row: GridIndex, col: GridIndex) -> [f32; 3] {
        // primitive-ok: 外部の API の型（Bevy の Mesh::ATTRIBUTE_NORMAL の [f32; 3]）
        let last = self.samples.get() - 1;
        let (row, col) = (row.get(), col.get());
        let (col_lo, col_hi) = (col.saturating_sub(1), (col + 1).min(last));
        let (row_lo, row_hi) = (row.saturating_sub(1), (row + 1).min(last));
        let step = self.cell_size_m().get();
        // 高さ（Y、海面が 0 で下が負）として差分を取る。
        let y = |r, c| {
            -self
                .depth_at_index(GridIndex::new(r), GridIndex::new(c))
                .get()
        };
        let dy_dx = (y(row, col_hi) - y(row, col_lo)) / ((col_hi - col_lo) as f32 * step);
        let dy_dz = (y(row_hi, col) - y(row_lo, col)) / ((row_hi - row_lo) as f32 * step);
        let length = (dy_dx * dy_dx + 1.0 + dy_dz * dy_dz).sqrt();
        [-dy_dx / length, 1.0 / length, -dy_dz / length]
    }

    /// 位置から海底の深度を引く。範囲の外は最も近い端の値。
    /// 任意の位置の値は、メッシュと同じ三角形分割で求める（衝突形状の高さと一致させるため）。
    pub fn depth_at(&self, position: HorizontalPosition) -> Depth {
        let last_index = self.samples.get() - 1;
        let last_cell = self.samples.get() - 2;
        let half = self.size.get() / 2.0;
        let step = self.cell_size_m().get();
        // 描画と同じ座標（X = 東、Z = −北）にそろえる。
        let x = position.east().get();
        let z = -position.north().get();
        let fx = ((x + half) / step).clamp(0.0, last_index as f32);
        let fz = ((z + half) / step).clamp(0.0, last_index as f32);
        let col = (fx.floor() as usize).min(last_cell);
        let row = (fz.floor() as usize).min(last_cell);
        let u = fx - col as f32;
        let v = fz - row as f32;
        let at = |r, c| {
            self.depth_at_index(GridIndex::new(r), GridIndex::new(c))
                .get()
        };
        let d00 = at(row, col);
        let d10 = at(row, col + 1);
        let d01 = at(row + 1, col);
        let d11 = at(row + 1, col + 1);
        // 斜辺は (row, col+1) と (row+1, col) を結ぶ。
        let depth = if u + v <= 1.0 {
            d00 + (d10 - d00) * u + (d01 - d00) * v
        } else {
            d11 + (d01 - d11) * (1.0 - u) + (d10 - d11) * (1.0 - v)
        };
        Finite::new(depth)
            .ok()
            .and_then(|f| Depth::new(f).ok())
            .unwrap_or(self.shallowest)
    }

    /// rapier の高さ場に渡す値（Y 座標、負）。rapier は列優先で受け取る。
    // primitive-ok: 外部の API の型（rapier の Collider::heightfield が受ける高さの列）
    pub fn heights_column_major(&self) -> Vec<f32> {
        // primitive-ok: 外部の API の型（rapier の Collider::heightfield の高さ）
        let n = self.samples.get();
        let mut out = Vec::with_capacity(n * n);
        for col in 0..n {
            for row in 0..n {
                out.push(
                    -self
                        .depth_at_index(GridIndex::new(row), GridIndex::new(col))
                        .get(),
                );
            }
        }
        out
    }

    /// 格子全体の要約。同じ格子かの比較に使う。
    pub fn checksum(&self) -> GridChecksum {
        GridChecksum::new(
            self.heights
                .iter()
                .fold(0xcbf2_9ce4_8422_2325_u64, |acc, d| {
                    (acc ^ u64::from(d.get().to_bits())).wrapping_mul(0x0000_0100_0000_01b3)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Finite;

    fn at(east: f32, north: f32) -> HorizontalPosition {
        HorizontalPosition::new(
            Finite::new(east).expect("有限"),
            Finite::new(north).expect("有限"),
        )
    }

    fn expected_relief(shape: TerrainShape) -> f32 {
        match shape {
            TerrainShape::Slope => 0.25,
            TerrainShape::Basin => 0.2,
            TerrainShape::Shelf => 0.4,
        }
    }

    /// 形ごとの基準を、元の `match` の式で書き直したもの（表の行と比べるため）。
    fn expected_base(shape: TerrainShape, position: HorizontalPosition) -> f32 {
        let north = position.north().get();
        match shape {
            TerrainShape::Slope => ((north + 2000.0) / 4000.0).clamp(0.0, 1.0),
            TerrainShape::Basin => {
                (1.0 - (position.east().get().hypot(north) / 2000.0).min(1.0)).clamp(0.0, 1.0)
            }
            TerrainShape::Shelf => 0.5,
        }
    }

    #[test]
    fn relief_ratio_rows_match_each_shape() {
        assert_eq!(RELIEF_RATIOS.len(), TerrainShape::ALL.len());
        for (i, shape) in TerrainShape::ALL.iter().enumerate() {
            assert_eq!(*shape as usize, i);
            assert_eq!(relief_ratio(*shape).get(), expected_relief(*shape));
        }
    }

    #[test]
    fn base_fraction_rows_match_each_shape() {
        assert_eq!(BASE_FRACTIONS.len(), TerrainShape::ALL.len());
        let samples = [
            at(0.0, 0.0),
            at(0.0, 2000.0),
            at(0.0, -2000.0),
            at(2000.0, 0.0),
        ];
        for shape in TerrainShape::ALL {
            for position in samples {
                assert_eq!(
                    base_fraction(shape, position).get(),
                    expected_base(shape, position)
                );
            }
        }
    }
}

/// メッシュに渡す頂点データ。
#[derive(Debug, Clone)]
pub struct TerrainMeshData {
    pub positions: Vec<[f32; 3]>, // primitive-ok: 外部の API の型（Bevy の Mesh::ATTRIBUTE_POSITION）
    pub normals: Vec<[f32; 3]>,   // primitive-ok: 外部の API の型（Bevy の Mesh::ATTRIBUTE_NORMAL）
    pub uvs: Vec<[f32; 2]>,       // primitive-ok: 外部の API の型（Bevy の Mesh::ATTRIBUTE_UV_0）
    pub indices: Vec<u32>,        // primitive-ok: 外部の API の型（Bevy の Indices::U32）
}

/// 格子から描画メッシュの頂点データを作る。エンジンの座標は Y = −深度、Z = −北。
pub fn build_mesh_data(field: &Heightfield) -> TerrainMeshData {
    let n = field.samples().get();
    let mut positions = Vec::with_capacity(n * n);
    let mut normals = Vec::with_capacity(n * n);
    let mut uvs = Vec::with_capacity(n * n);
    for row in 0..n {
        for col in 0..n {
            let (r, c) = (GridIndex::new(row), GridIndex::new(col));
            let p = field.position_at_index(r, c);
            positions.push([
                p.horizontal().east().get(),
                -p.depth().get(),
                -p.horizontal().north().get(),
            ]);
            normals.push(field.normal_at_index(r, c));
            uvs.push([col as f32 / (n - 1) as f32, row as f32 / (n - 1) as f32]);
        }
    }

    let mut indices = Vec::with_capacity((n - 1) * (n - 1) * 6);
    let n32 = n as u32;
    for row in 0..n32 - 1 {
        for col in 0..n32 - 1 {
            let i = row * n32 + col;
            // 上から見て反時計回りを表にする。斜辺は depth_at と同じ向き。
            indices.extend_from_slice(&[i, i + n32, i + 1, i + 1, i + n32, i + n32 + 1]);
        }
    }
    TerrainMeshData {
        positions,
        normals,
        uvs,
        indices,
    }
}
