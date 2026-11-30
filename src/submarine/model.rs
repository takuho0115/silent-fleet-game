//! C-18 自艦の外観。形はすべて幾何の関数から作る（実在の艦の図面を使わない）。艦首は -Z 方向。
//!
//! 座標は、艦首を x = 0、艦尾を x = L とする軸方向の位置を「軸位置」と呼び、メッシュにするときに z = 軸位置 − L/2 へ移す。

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::units::{
    BladeCount, BladeSkew, FinTipRatio, Finite, FrameDeltaSeconds, HullDiameter, HullLength, PropellerRpm, Speed, Trim,
};

/// 艦の幾何が制約に反することを表す（起動時の `StartupError::InvalidGeometry` の元）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidGeometry;

// --- 船体の定数（設計 3.3.4(1)） ---
const HULL_AXIAL_SAMPLES: usize = 220; // primitive-ok: 設計の分割数
const HULL_CIRCUMFERENTIAL_SEGMENTS: usize = 96; // primitive-ok: 設計の分割数
const REFERENCE_LENGTH_M: f32 = 110.0; // primitive-ok: 設計の基準寸法
const BOW_LENGTH_M: f32 = 16.0; // primitive-ok: 設計の寸法
const PARALLEL_END_M: f32 = 62.0; // primitive-ok: 設計の寸法
const STERN_END_RADIUS_M: f32 = 0.6; // primitive-ok: 設計の寸法
const STERN_EXPONENT: f32 = 2.2; // primitive-ok: 設計の値

// --- X 舵（3.3.4(2)） ---
const FIN_COUNT: usize = 4; // primitive-ok: 設計の枚数
const FIN_FIRST_ANGLE_DEG: f32 = 45.0; // primitive-ok: 設計の値
const FIN_ROOT_LEADING_X_M: f32 = 94.0; // primitive-ok: 設計の寸法
const FIN_TIP_LEADING_SHIFT_M: f32 = 2.8; // primitive-ok: 設計の寸法（前縁後退角 55° で付け根から先端まで）
const FIN_TIP_RADIUS_M: f32 = 5.3; // primitive-ok: 設計の寸法
const FIN_MAX_HULL_RADIUS_M: f32 = 5.25; // primitive-ok: 設計の寸法
const FIN_THICKNESS_ROOT: f32 = 0.10; // primitive-ok: 設計の値
const FIN_THICKNESS_TIP: f32 = 0.08; // primitive-ok: 設計の値
const FIN_CHORD_SEGMENTS: usize = 24; // primitive-ok: 設計の分割数
const FIN_SPAN_SEGMENTS: usize = 12; // primitive-ok: 設計の分割数

// --- プロペラ（3.3.4(3)） ---
const PROPELLER_DIAMETER_M: f32 = 6.8; // primitive-ok: 設計の寸法
const PROPELLER_OFFSET_M: f32 = 3.0; // primitive-ok: 設計の寸法
const HUB_RADIUS_M: f32 = 0.6; // primitive-ok: 設計の寸法
const ROOT_RADIUS_RATIO: f32 = 0.2; // primitive-ok: 設計の値
const SKEW_EXPONENT: f32 = 2.2; // primitive-ok: 設計の値
const PROPELLER_RADIAL_SEGMENTS: usize = 24; // primitive-ok: 設計の分割数
const PROPELLER_CHORD_SEGMENTS: usize = 32; // primitive-ok: 設計の分割数
const RPM_PER_KNOT: f32 = 4.0; // primitive-ok: 30 kt で 120 rpm
const TRIM_LIMIT_DEG: f32 = 12.0; // primitive-ok: 設計の値
const TRIM_TIME_CONSTANT_S: f32 = 0.4; // primitive-ok: 設計の値

/// 半径比ごとの分布: (r/R, c/Dp, P/Dp, t/Dp, rake/Dp, f/c)。
const BLADE_TABLE: [[f32; 6]; 10] = [ // primitive-ok: 設計の分布表
    [0.2, 0.17, 0.90, 0.040, 0.000, 0.030],
    [0.3, 0.22, 0.98, 0.034, 0.004, 0.028],
    [0.4, 0.27, 1.04, 0.029, 0.008, 0.026],
    [0.5, 0.31, 1.08, 0.024, 0.013, 0.024],
    [0.6, 0.33, 1.11, 0.020, 0.019, 0.022],
    [0.7, 0.34, 1.12, 0.016, 0.025, 0.020],
    [0.8, 0.32, 1.11, 0.012, 0.030, 0.017],
    [0.9, 0.26, 1.08, 0.008, 0.034, 0.014],
    [0.95, 0.19, 1.05, 0.005, 0.036, 0.012],
    [1.0, 0.07, 1.00, 0.002, 0.038, 0.010],
];

// --- 材質 ---
const HULL_COLOR: Color = Color::srgb(0.34, 0.38, 0.44);
/// 環境マップが無いので、金属度を上げるほど黒く沈む。吸音タイルのゴム質を混ぜて中程度にする。
const HULL_METALLIC: f32 = 0.3; // primitive-ok: 設計の値
const HULL_ROUGHNESS: f32 = 0.42; // primitive-ok: 設計の値
/// 上方の散乱光を受けた面の弱い明るさ。暗い深海でも輪郭と面の向きが読める程度。
const HULL_EMISSIVE: LinearRgba = LinearRgba::rgb(0.012, 0.02, 0.03);
const BRONZE_COLOR: Color = Color::srgb(0.55, 0.38, 0.20);
const PROPELLER_ROUGHNESS: f32 = 0.35; // primitive-ok: 設計の値

// ---------------------------------------------------------------------------
// 純関数
// ---------------------------------------------------------------------------

/// 船体の断面輪郭。基準の全長 110 m の位置に換算して半径を返す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullProfile {
    length_m: f32,       // primitive-ok: 型の中身
    max_radius_m: f32,   // primitive-ok: 型の中身
}

impl HullProfile {
    /// 軸位置 x（艦首が 0）での半径。範囲外は端の値。
    pub fn radius_at(&self, x: f32) -> f32 { // primitive-ok: 計算の入出力
        let reference_x: f32 = (x * REFERENCE_LENGTH_M / self.length_m).clamp(0.0, REFERENCE_LENGTH_M);
        let r: f32 = self.max_radius_m;
        if reference_x <= BOW_LENGTH_M {
            let u: f32 = (BOW_LENGTH_M - reference_x) / BOW_LENGTH_M;
            r * (1.0 - u * u).max(0.0).sqrt()
        } else if reference_x <= PARALLEL_END_M {
            r
        } else {
            let s: f32 = (reference_x - PARALLEL_END_M) / (REFERENCE_LENGTH_M - PARALLEL_END_M);
            STERN_END_RADIUS_M + (r - STERN_END_RADIUS_M) * (1.0 - s.powf(STERN_EXPONENT))
        }
    }

    pub fn axial_samples(&self) -> usize { // primitive-ok: 個数
        HULL_AXIAL_SAMPLES
    }

    pub fn circumferential_segments(&self) -> usize { // primitive-ok: 個数
        HULL_CIRCUMFERENTIAL_SEGMENTS
    }

    pub fn length_m(&self) -> f32 { // primitive-ok: 計算の出力
        self.length_m
    }
}

pub fn hull_profile(length: HullLength, diameter: HullDiameter) -> Result<HullProfile, InvalidGeometry> {
    let max_radius_m: f32 = diameter.get() / 2.0;
    if max_radius_m <= STERN_END_RADIUS_M {
        return Err(InvalidGeometry);
    }
    Ok(HullProfile { length_m: length.get(), max_radius_m })
}

/// 舵 1 枚の平面形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FinPlanform {
    pub angle_deg: f32,        // primitive-ok: 試験が f32 で読む
    pub tip_radius: f32,       // primitive-ok: 試験が f32 で読む
    pub root_chord: f32,       // primitive-ok: 試験が f32 で読む
    pub tip_chord: f32,        // primitive-ok: 試験が f32 で読む
    pub sweep_deg: f32,        // primitive-ok: 試験が f32 で読む
    pub root_leading_x: f32,   // primitive-ok: 試験が f32 で読む
    pub tip_leading_x: f32,    // primitive-ok: 試験が f32 で読む
    pub tip_trailing_x: f32,   // primitive-ok: 試験が f32 で読む
    pub thickness_root: f32,   // primitive-ok: 試験が f32 で読む
    pub thickness_tip: f32,    // primitive-ok: 試験が f32 で読む
}

impl FinPlanform {
    /// 先端の弦の中点（軸位置・y・z。軸位置は艦首が 0）。舵どうしが交わらないことの確認に使う。
    pub fn tip_point(&self) -> Vec3 {
        let angle: f32 = self.angle_deg.to_radians();
        Vec3::new(
            (self.tip_leading_x + self.tip_trailing_x) / 2.0,
            self.tip_radius * angle.cos(),
            self.tip_radius * angle.sin(),
        )
    }
}

/// X 舵 4 枚の平面形。先端の比が 0.95〜1.05 に入らない寸法は拒否する。
pub fn fin_planform(root_chord: f32, tip_chord: f32, sweep_deg: f32) -> Result<Vec<FinPlanform>, InvalidGeometry> { // primitive-ok: 試験の呼び出し形
    FinTipRatio::new(FIN_TIP_RADIUS_M / FIN_MAX_HULL_RADIUS_M).map_err(|_| InvalidGeometry)?;
    if !(root_chord > 0.0 && tip_chord > 0.0 && sweep_deg.is_finite() && root_chord.is_finite() && tip_chord.is_finite()) {
        return Err(InvalidGeometry);
    }
    let tip_leading_x: f32 = FIN_ROOT_LEADING_X_M + FIN_TIP_LEADING_SHIFT_M;
    Ok((0..FIN_COUNT)
        .map(|i| FinPlanform {
            angle_deg: FIN_FIRST_ANGLE_DEG + 90.0 * i as f32,
            tip_radius: FIN_TIP_RADIUS_M,
            root_chord,
            tip_chord,
            sweep_deg,
            root_leading_x: FIN_ROOT_LEADING_X_M,
            tip_leading_x,
            tip_trailing_x: tip_leading_x + tip_chord,
            thickness_root: FIN_THICKNESS_ROOT,
            thickness_tip: FIN_THICKNESS_TIP,
        })
        .collect())
}

/// 半径比 1 つぶんの断面の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BladeSection {
    pub radius_ratio: f32,     // primitive-ok: 試験が f32 で読む
    pub chord_over_dp: f32,    // primitive-ok: 試験が f32 で読む
    pub pitch_over_dp: f32,    // primitive-ok: 試験が f32 で読む
    pub thickness_over_dp: f32, // primitive-ok: 試験が f32 で読む
    pub rake_over_dp: f32,     // primitive-ok: 試験が f32 で読む
    pub camber_over_chord: f32, // primitive-ok: 試験が f32 で読む
    pub pitch_angle_rad: f32,  // primitive-ok: 試験が f32 で読む
}

/// プロペラ 1 枚の断面の分布とスキュー。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BladeSections {
    count: BladeCount,
    skew: BladeSkew,
}

impl BladeSections {
    pub fn count(&self) -> BladeCount {
        self.count
    }

    /// 付け根から翼端までの正規化した半径 x（0〜1）でのスキュー角（度）。θ_s = 翼端のスキュー · x^2.2。
    pub fn skew_deg_at(&self, x: f32) -> f32 { // primitive-ok: 計算の入出力
        self.skew.get() * x.clamp(0.0, 1.0).powf(SKEW_EXPONENT)
    }

    /// 半径比 r/R（0.2〜1.0）での断面。途中は滑らかな補間（smoothstep）で結ぶ。
    pub fn at_radius_ratio(&self, ratio: f32) -> BladeSection { // primitive-ok: 計算の入出力
        let q: f32 = ratio.clamp(ROOT_RADIUS_RATIO, 1.0);
        let upper: usize = BLADE_TABLE.iter().position(|row| row[0] >= q).unwrap_or(BLADE_TABLE.len() - 1);
        let lower: usize = upper.saturating_sub(1);
        let (a, b): (&[f32; 6], &[f32; 6]) = (&BLADE_TABLE[lower], &BLADE_TABLE[upper]);
        let span: f32 = b[0] - a[0];
        let t: f32 = if span > 0.0 { ((q - a[0]) / span).clamp(0.0, 1.0) } else { 0.0 };
        let w: f32 = t * t * (3.0 - 2.0 * t);
        let mix = |i: usize| a[i] + (b[i] - a[i]) * w;
        let pitch_over_dp: f32 = mix(2);
        let radius_m: f32 = q * PROPELLER_DIAMETER_M / 2.0;
        BladeSection {
            radius_ratio: q,
            chord_over_dp: mix(1),
            pitch_over_dp,
            thickness_over_dp: mix(3),
            rake_over_dp: mix(4),
            camber_over_chord: mix(5),
            pitch_angle_rad: (pitch_over_dp * PROPELLER_DIAMETER_M / (TAU * radius_m)).atan(),
        }
    }

    pub fn radial_segments(&self) -> usize { // primitive-ok: 個数
        PROPELLER_RADIAL_SEGMENTS
    }

    pub fn chord_segments(&self) -> usize { // primitive-ok: 個数
        PROPELLER_CHORD_SEGMENTS
    }

    pub fn hub_radius(&self) -> f32 { // primitive-ok: 計算の出力
        HUB_RADIUS_M
    }
}

pub fn propeller_blade_sections(count: BladeCount, skew: BladeSkew) -> Result<BladeSections, InvalidGeometry> {
    Ok(BladeSections { count, skew })
}

/// 1 フレームの回転角の増分（rad）。30 kt で 120 rpm、後進は逆回り。回転数は −40〜120 rpm に収める。
pub fn propeller_angle_step(speed: Speed, dt: FrameDeltaSeconds) -> f32 { // primitive-ok: 角度（rad）の計算の出力
    let rpm: f32 = (speed.get() * RPM_PER_KNOT).clamp(-40.0, 120.0); // primitive-ok: PropellerRpm の範囲
    debug_assert!(Finite::new(rpm).ok().and_then(|f| PropellerRpm::new(f).ok()).is_some());
    rpm / 60.0 * TAU * dt.get()
}

/// トリムを ±12° に丸める。範囲内の値はそのまま。
pub fn clamp_trim(trim: Trim) -> Trim {
    Finite::new(trim.get().clamp(-TRIM_LIMIT_DEG, TRIM_LIMIT_DEG))
        .ok()
        .and_then(|f| Trim::new(f).ok())
        .unwrap_or(trim)
}

// ---------------------------------------------------------------------------
// メッシュの生成
// ---------------------------------------------------------------------------

fn new_mesh(positions: Vec<Vec3>, normals: Option<Vec<Vec3>>, uvs: Vec<[f32; 2]>, indices: Vec<u32>) -> Mesh { // primitive-ok: メッシュの入力
    let mut mesh: Mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    match normals {
        Some(n) => mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n),
        None => mesh.compute_smooth_normals(),
    }
    mesh
}

/// 軸まわりの回転体。`profile` は (軸位置, 半径) の並び。法線は輪郭の傾きから求める。
fn revolve(profile: &[(f32, f32)], segments: usize, z_origin: f32) -> Mesh { // primitive-ok: メッシュの入力
    let rows: usize = profile.len();
    let mut positions: Vec<Vec3> = Vec::with_capacity(rows * (segments + 1));
    let mut normals: Vec<Vec3> = Vec::with_capacity(rows * (segments + 1));
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(rows * (segments + 1));
    for (i, &(x, r)) in profile.iter().enumerate() {
        let before: (f32, f32) = profile[i.saturating_sub(1)];
        let after: (f32, f32) = profile[(i + 1).min(rows - 1)];
        let (dx, dr): (f32, f32) = (after.0 - before.0, after.1 - before.1);
        for j in 0..=segments {
            let phi: f32 = TAU * j as f32 / segments as f32;
            let radial: Vec3 = Vec3::new(phi.cos(), phi.sin(), 0.0);
            positions.push(radial * r + Vec3::Z * (x - z_origin));
            // 法線の軸成分は -dr/dx。艦首の先端では dx が小さいので長さで割って安定させる。
            normals.push((radial * dx + Vec3::Z * -dr).normalize_or(radial));
            uvs.push([j as f32 / segments as f32, i as f32 / (rows - 1) as f32]);
        }
    }
    let stride: u32 = segments as u32 + 1;
    let mut indices: Vec<u32> = Vec::with_capacity((rows - 1) * segments * 6);
    for i in 0..(rows as u32 - 1) {
        for j in 0..segments as u32 {
            let (a, b, c, d): (u32, u32, u32, u32) = (i * stride + j, i * stride + j + 1, (i + 1) * stride + j, (i + 1) * stride + j + 1);
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    new_mesh(positions, Some(normals), uvs, indices)
}

/// 船体のメッシュ。艦首と艦尾に密に点を置く。
pub fn hull_mesh(profile: &HullProfile) -> Mesh {
    let n: usize = profile.axial_samples();
    let length: f32 = profile.length_m();
    let points: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let t: f32 = i as f32 / (n - 1) as f32;
            let x: f32 = length * (1.0 - (PI * t).cos()) / 2.0;
            (x, profile.radius_at(x))
        })
        .collect();
    revolve(&points, profile.circumferential_segments(), length / 2.0)
}

/// ハブ。艦尾端の半径 0.6 m の円から、プロペラを過ぎて後ろの先を丸めた円錐（長さ 3.5 m）で閉じる。
fn hub_mesh(hull_length_m: f32) -> Mesh { // primitive-ok: メッシュの入力
    let end: f32 = hull_length_m;
    let points: [(f32, f32); 7] = [
        (end, HUB_RADIUS_M),
        (end + 1.5, 0.85),
        (end + 3.0, 0.9),
        (end + 4.5, 0.7),
        (end + 5.8, 0.4),
        (end + 6.4, 0.15),
        (end + 6.5, 0.0),
    ];
    revolve(&points, 32, hull_length_m / 2.0)
}

/// NACA 4 桁系の半厚み（弦に対する比 t、弦方向 0〜1）。後縁を閉じる係数を使う。
fn naca_half_thickness(x: f32, t: f32) -> f32 { // primitive-ok: 数式
    5.0 * t * (0.2969 * x.max(0.0).sqrt() - 0.1260 * x - 0.3516 * x * x + 0.2843 * x.powi(3) - 0.1036 * x.powi(4))
}

fn fin_mesh(fin: &FinPlanform, profile: &HullProfile) -> Mesh {
    let chord_n: usize = FIN_CHORD_SEGMENTS;
    let span_n: usize = FIN_SPAN_SEGMENTS;
    let z_origin: f32 = profile.length_m() / 2.0;
    let phi: f32 = fin.angle_deg.to_radians();
    let radial: Vec3 = Vec3::new(phi.cos(), phi.sin(), 0.0);
    let tangent: Vec3 = Vec3::new(-phi.sin(), phi.cos(), 0.0);
    let mut positions: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    // 上面と下面は同じ形（対称）。弦方向に前縁から後縁へ、続けて後縁から前縁へ戻る輪にする。
    let loop_len: usize = chord_n * 2 + 1;
    for k in 0..=span_n {
        let u: f32 = k as f32 / span_n as f32;
        let leading: f32 = fin.root_leading_x + (fin.tip_leading_x - fin.root_leading_x) * u;
        let chord: f32 = fin.root_chord + (fin.tip_chord - fin.root_chord) * u;
        let thickness: f32 = fin.thickness_root + (fin.thickness_tip - fin.thickness_root) * u;
        for m in 0..loop_len {
            let (side, step): (f32, usize) = if m <= chord_n { (1.0, m) } else { (-1.0, loop_len - 1 - m) };
            // 前縁を丸くするため、弦方向の分割は前縁側を密にする。
            let s: f32 = (1.0 - (PI * step as f32 / chord_n as f32).cos()) / 2.0;
            let x_axial: f32 = leading + s * chord;
            let hull_r: f32 = profile.radius_at(x_axial.min(profile.length_m()));
            // 付け根は艦体の曲面に沿わせる（艦体の中へ少し埋める）。
            let root_r: f32 = (hull_r - 0.1).max(0.0);
            let rho: f32 = root_r + (fin.tip_radius - root_r) * u;
            let offset: f32 = side * naca_half_thickness(s, thickness) * chord;
            positions.push(radial * rho + tangent * offset + Vec3::Z * (x_axial - z_origin));
            uvs.push([s, u]);
        }
    }
    let stride: u32 = loop_len as u32;
    let mut indices: Vec<u32> = Vec::new();
    for k in 0..span_n as u32 {
        for m in 0..(loop_len as u32 - 1) {
            let (a, b, c, d): (u32, u32, u32, u32) = (k * stride + m, k * stride + m + 1, (k + 1) * stride + m, (k + 1) * stride + m + 1);
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    new_mesh(positions, None, uvs, indices)
}

/// 翼 1 枚。各半径の断面を、スキュー（周方向）とレーキ（軸方向）で動かしてから半径方向に結ぶ。
/// 原点はハブの中心。+Z が艦尾側。
fn blade_mesh(sections: &BladeSections) -> Mesh {
    let radial_n: usize = sections.radial_segments();
    let chord_n: usize = sections.chord_segments();
    let radius_tip: f32 = PROPELLER_DIAMETER_M / 2.0;
    let hub_r: f32 = sections.hub_radius();
    let loop_len: usize = chord_n * 2 + 1;
    let mut positions: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    for i in 0..=radial_n {
        let ratio: f32 = ROOT_RADIUS_RATIO + (1.0 - ROOT_RADIUS_RATIO) * i as f32 / radial_n as f32;
        let sec: BladeSection = sections.at_radius_ratio(ratio);
        let r: f32 = ratio * radius_tip;
        let x_norm: f32 = ((r - hub_r) / (radius_tip - hub_r)).clamp(0.0, 1.0);
        // 翼が回転の後ろ側へ反る。回転は +φ 向きなので、スキューは -φ 側へ。
        let skew_rad: f32 = sections.skew_deg_at(x_norm).to_radians();
        let chord_m: f32 = sec.chord_over_dp * PROPELLER_DIAMETER_M;
        let half_t: f32 = sec.thickness_over_dp * PROPELLER_DIAMETER_M / chord_m;
        let rake_m: f32 = sec.rake_over_dp * PROPELLER_DIAMETER_M;
        let along: Vec2 = Vec2::new(sec.pitch_angle_rad.cos(), sec.pitch_angle_rad.sin()); // (周方向, 軸方向)
        let normal: Vec2 = Vec2::new(-along.y, along.x);
        let phi: f32 = -skew_rad;
        let radial: Vec3 = Vec3::new(phi.cos(), phi.sin(), 0.0);
        let tangent: Vec3 = Vec3::new(-phi.sin(), phi.cos(), 0.0);
        for m in 0..loop_len {
            let (side, step): (f32, usize) = if m <= chord_n { (1.0, m) } else { (-1.0, loop_len - 1 - m) };
            let s: f32 = (1.0 - (PI * step as f32 / chord_n as f32).cos()) / 2.0;
            let camber: f32 = sec.camber_over_chord * 4.0 * s * (1.0 - s);
            let thickness: f32 = naca_half_thickness(s, half_t * 2.0);
            let local: Vec2 = along * ((s - 0.5) * chord_m) + normal * ((camber + side * thickness) * chord_m);
            positions.push(radial * r + tangent * local.x + Vec3::Z * (local.y + rake_m));
            uvs.push([s, i as f32 / radial_n as f32]);
        }
    }
    let stride: u32 = loop_len as u32;
    let mut indices: Vec<u32> = Vec::new();
    for i in 0..radial_n as u32 {
        for m in 0..(loop_len as u32 - 1) {
            let (a, b, c, d): (u32, u32, u32, u32) = (i * stride + m, i * stride + m + 1, (i + 1) * stride + m, (i + 1) * stride + m + 1);
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    new_mesh(positions, None, uvs, indices)
}

// ---------------------------------------------------------------------------
// 実体の組み立てと動き
// ---------------------------------------------------------------------------

/// ピッチをかける子エンティティ。物理ボディはヨーだけ回すので、見た目のトリムはこちらで表す。
#[derive(Component)]
pub struct SubVisual;

#[derive(Component)]
pub struct Propeller;

/// 自艦の外観を作る。寸法は設計の値（全長 110 m・直径 10.5 m・7 翼・スキュー 45°）で、
/// 制約に反すると `InvalidGeometry`。
pub fn spawn_model(
    commands: &mut Commands,
    parent: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> Result<(), InvalidGeometry> {
    let length: HullLength = HullLength::from_raw_clamped(REFERENCE_LENGTH_M);
    let diameter: HullDiameter = HullDiameter::from_raw_clamped(10.5);
    let profile: HullProfile = hull_profile(length, diameter)?;
    let fins: Vec<FinPlanform> = fin_planform(12.0, 4.0, 55.0)?;
    let count: BladeCount = BladeCount::new(7).map_err(|_| InvalidGeometry)?;
    let skew: BladeSkew = BladeSkew::new(45.0).map_err(|_| InvalidGeometry)?;
    let sections: BladeSections = propeller_blade_sections(count, skew)?;

    // 環境マップが無く、反射する相手が無いと金属は黒く沈むので、金属度は 0.85 に留めて光源のハイライトで見せる。
    let hull_material: Handle<StandardMaterial> = materials.add(StandardMaterial {
        base_color: HULL_COLOR,
        metallic: HULL_METALLIC,
        perceptual_roughness: HULL_ROUGHNESS,
        emissive: HULL_EMISSIVE,
        ..default()
    });
    let bronze: Handle<StandardMaterial> = materials.add(StandardMaterial {
        base_color: BRONZE_COLOR,
        metallic: HULL_METALLIC,
        perceptual_roughness: PROPELLER_ROUGHNESS,
        ..default()
    });

    let hull: Handle<Mesh> = meshes.add(hull_mesh(&profile));
    let hub: Handle<Mesh> = meshes.add(hub_mesh(profile.length_m()));
    let blade: Handle<Mesh> = meshes.add(blade_mesh(&sections));
    let sail: Handle<Mesh> = meshes.add(Sphere::new(1.0));
    let fin_meshes: Vec<Handle<Mesh>> = fins.iter().map(|f| meshes.add(fin_mesh(f, &profile))).collect();

    let stern_z: f32 = profile.length_m() / 2.0;
    let visual: Entity = commands.spawn((SubVisual, Transform::IDENTITY, Visibility::default())).id();
    commands.entity(parent).add_child(visual);
    commands.entity(visual).with_children(|parts| {
        parts.spawn((Mesh3d(hull), MeshMaterial3d(hull_material.clone()), Transform::IDENTITY));
        // 帆（暫定。全長 9 m・幅 3.2 m・高さ 6 m を x = 30〜39 m の背に置く）。
        parts.spawn((
            Mesh3d(sail),
            MeshMaterial3d(hull_material.clone()),
            Transform::from_xyz(0.0, 5.25 + 1.0, 34.5 - stern_z).with_scale(Vec3::new(1.6, 3.0, 4.5)),
        ));
        for handle in fin_meshes {
            parts.spawn((Mesh3d(handle), MeshMaterial3d(bronze.clone()), Transform::IDENTITY));
        }
        parts.spawn((Mesh3d(hub), MeshMaterial3d(bronze.clone()), Transform::IDENTITY));
        parts
            .spawn((
                Propeller,
                Transform::from_xyz(0.0, 0.0, stern_z + PROPELLER_OFFSET_M),
                Visibility::default(),
            ))
            .with_children(|prop| {
                let step: f32 = TAU / count.get() as f32;
                for index in 0..count.get() {
                    prop.spawn((
                        Mesh3d(blade.clone()),
                        MeshMaterial3d(bronze.clone()),
                        Transform::from_rotation(Quat::from_rotation_z(step * index as f32)),
                    ));
                }
            });
    });
    Ok(())
}

pub struct ModelPlugin;

impl Plugin for ModelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (attach_model, animate_model).chain().in_set(crate::app::Step::C18ShipVisuals));
    }
}

/// 自艦の実体ができたら、外観を子として 1 度だけ付ける。
#[derive(Component)]
struct ModelAttached;

fn attach_model(
    mut commands: Commands,
    ships: Query<Entity, (With<crate::submarine::OwnShip>, Without<ModelAttached>)>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else {
        return;
    };
    for ship in &ships {
        if spawn_model(&mut commands, ship, &mut meshes, &mut materials).is_err() {
            bevy::log::error!("own ship model has invalid geometry");
        }
        commands.entity(ship).insert((ModelAttached, Visibility::default()));
    }
}

/// プロペラの回転とトリムの傾き。速力が有限でないときは前のフレームの値を保つ（SE-11）。
fn animate_model(
    time: Res<Time>,
    clock: Option<Res<crate::app::CurrentClock>>,
    ship: Query<&crate::submarine::OwnShipState, With<crate::submarine::OwnShip>>,
    mut visual: Query<&mut Transform, (With<SubVisual>, Without<Propeller>)>,
    mut propeller: Query<&mut Transform, (With<Propeller>, Without<SubVisual>)>,
) {
    let Ok(state) = ship.single() else {
        return;
    };
    // プロペラは任務の時計に従い、一時停止で止まる。時計が無い（組み立ての外）ときだけエンジンの差で進める。
    let delta: Option<FrameDeltaSeconds> = match clock.map(|c| c.0) {
        Some(crate::units::MissionClock::Running(dt)) => Some(dt),
        Some(crate::units::MissionClock::Stopped) => Finite::new(0.0).ok().and_then(|f| FrameDeltaSeconds::new(f).ok()),
        None => Finite::new(time.delta_secs().clamp(0.0, 1.0)).ok().and_then(|f| FrameDeltaSeconds::new(f).ok()),
    };
    if let Some(dt) = delta {
        let step: f32 = propeller_angle_step(state.speed(), dt);
        for mut t in &mut propeller {
            t.rotation *= Quat::from_rotation_z(-step);
        }
    }
    let target: f32 = clamp_trim(state.trim()).get().to_radians();
    let blend: f32 = 1.0 - (-time.delta_secs() / TRIM_TIME_CONSTANT_S).exp();
    for mut t in &mut visual {
        // 艦首上げが正。艦首は -Z なので、X 軸まわりの正の回転で艦首が上がる。
        let (current, _, _) = t.rotation.to_euler(EulerRot::XYZ);
        t.rotation = Quat::from_rotation_x(current + (target - current) * blend);
    }
}
