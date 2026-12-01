//! C-18 自艦の外観。形はすべて幾何の関数から作る（実在の艦の図面を使わない）。艦首は -Z 方向。
//!
//! 座標は、艦首を x = 0、艦尾を x = L とする軸方向の位置を「軸位置」と呼び、メッシュにするときに z = 軸位置 − L/2 へ移す。

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::surface_tex::{DetailLevel, SurfaceTextures, build_surface_textures, textured_material};
use crate::units::{
    BladeCount, BladeSkew, BladeTableRow, Count, Distance, Exponent, FinTipRatio, Finite,
    FrameDeltaSeconds, HullDiameter, HullLength, ProfilePoint, PropellerRpm, Radians, Ratio,
    Seconds, SignedMetres, Speed, Trim, UnitFraction,
};

/// 艦の幾何が制約に反することを表す（起動時の `StartupError::InvalidGeometry` の元）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidGeometry;

// --- 船体の定数（設計 3.3.4(1)） ---
const HULL_AXIAL_SAMPLES: Count = Count::from_const(220);
const HULL_CIRCUMFERENTIAL_SEGMENTS: Count = Count::from_const(96);
const REFERENCE_LENGTH: SignedMetres = SignedMetres::from_const(110.0);
const BOW_LENGTH: Distance = Distance::from_const(16.0);
const PARALLEL_END: SignedMetres = SignedMetres::from_const(62.0);
const STERN_END_RADIUS: Distance = Distance::from_const(0.6);
const STERN_EXPONENT: Exponent = Exponent::from_const(2.2);

// --- X 舵（3.3.4(2)） ---
const FIN_COUNT: Count = Count::from_const(4);
const FIN_FIRST_ANGLE: Radians = Radians::from_degrees_const(45.0);
const FIN_ROOT_LEADING_X: SignedMetres = SignedMetres::from_const(94.0);
const FIN_TIP_LEADING_SHIFT: SignedMetres = SignedMetres::from_const(2.8);
const FIN_TIP_RADIUS: Distance = Distance::from_const(5.3);
const FIN_MAX_HULL_RADIUS: Distance = Distance::from_const(5.25);
const FIN_THICKNESS_ROOT: UnitFraction = UnitFraction::from_const(0.10);
const FIN_THICKNESS_TIP: UnitFraction = UnitFraction::from_const(0.08);
const FIN_CHORD_SEGMENTS: Count = Count::from_const(24);
const FIN_SPAN_SEGMENTS: Count = Count::from_const(12);

// --- プロペラ（3.3.4(3)） ---
const PROPELLER_DIAMETER: Distance = Distance::from_const(6.8);
const PROPELLER_OFFSET: SignedMetres = SignedMetres::from_const(3.0);
const HUB_RADIUS: Distance = Distance::from_const(0.6);
const ROOT_RADIUS_RATIO: UnitFraction = UnitFraction::from_const(0.2);
const SKEW_EXPONENT: Exponent = Exponent::from_const(2.2);
const PROPELLER_RADIAL_SEGMENTS: Count = Count::from_const(24);
const PROPELLER_CHORD_SEGMENTS: Count = Count::from_const(32);
const TRIM_TIME_CONSTANT: Seconds = Seconds::from_const(0.4);

/// 半径比ごとの分布（r/R, c/Dp, P/Dp, t/Dp, rake/Dp, f/c）。
const BLADE_TABLE: [BladeTableRow; 10] = [
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.2),
        chord_over_dp: Ratio::from_const(0.17),
        pitch_over_dp: Ratio::from_const(0.90),
        thickness_over_dp: Ratio::from_const(0.040),
        rake_over_dp: Ratio::from_const(0.000),
        camber_over_chord: UnitFraction::from_const(0.030),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.3),
        chord_over_dp: Ratio::from_const(0.22),
        pitch_over_dp: Ratio::from_const(0.98),
        thickness_over_dp: Ratio::from_const(0.034),
        rake_over_dp: Ratio::from_const(0.004),
        camber_over_chord: UnitFraction::from_const(0.028),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.4),
        chord_over_dp: Ratio::from_const(0.27),
        pitch_over_dp: Ratio::from_const(1.04),
        thickness_over_dp: Ratio::from_const(0.029),
        rake_over_dp: Ratio::from_const(0.008),
        camber_over_chord: UnitFraction::from_const(0.026),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.5),
        chord_over_dp: Ratio::from_const(0.31),
        pitch_over_dp: Ratio::from_const(1.08),
        thickness_over_dp: Ratio::from_const(0.024),
        rake_over_dp: Ratio::from_const(0.013),
        camber_over_chord: UnitFraction::from_const(0.024),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.6),
        chord_over_dp: Ratio::from_const(0.33),
        pitch_over_dp: Ratio::from_const(1.11),
        thickness_over_dp: Ratio::from_const(0.020),
        rake_over_dp: Ratio::from_const(0.019),
        camber_over_chord: UnitFraction::from_const(0.022),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.7),
        chord_over_dp: Ratio::from_const(0.34),
        pitch_over_dp: Ratio::from_const(1.12),
        thickness_over_dp: Ratio::from_const(0.016),
        rake_over_dp: Ratio::from_const(0.025),
        camber_over_chord: UnitFraction::from_const(0.020),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.8),
        chord_over_dp: Ratio::from_const(0.32),
        pitch_over_dp: Ratio::from_const(1.11),
        thickness_over_dp: Ratio::from_const(0.012),
        rake_over_dp: Ratio::from_const(0.030),
        camber_over_chord: UnitFraction::from_const(0.017),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.9),
        chord_over_dp: Ratio::from_const(0.26),
        pitch_over_dp: Ratio::from_const(1.08),
        thickness_over_dp: Ratio::from_const(0.008),
        rake_over_dp: Ratio::from_const(0.034),
        camber_over_chord: UnitFraction::from_const(0.014),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(0.95),
        chord_over_dp: Ratio::from_const(0.19),
        pitch_over_dp: Ratio::from_const(1.05),
        thickness_over_dp: Ratio::from_const(0.005),
        rake_over_dp: Ratio::from_const(0.036),
        camber_over_chord: UnitFraction::from_const(0.012),
    },
    BladeTableRow {
        radius_ratio: UnitFraction::from_const(1.0),
        chord_over_dp: Ratio::from_const(0.07),
        pitch_over_dp: Ratio::from_const(1.00),
        thickness_over_dp: Ratio::from_const(0.002),
        rake_over_dp: Ratio::from_const(0.038),
        camber_over_chord: UnitFraction::from_const(0.010),
    },
];

// --- 材質 ---
const HULL_COLOR: Color = Color::srgb(0.46, 0.51, 0.58);
/// 環境マップが無いので、金属度を上げるほど黒く沈む。吸音タイルのゴム質を混ぜて中程度にする。
const HULL_METALLIC: UnitFraction = UnitFraction::from_const(0.3);
/// 上方の散乱光を受けた面の弱い明るさ。暗い深海でも輪郭と面の向きが読める程度。
const HULL_EMISSIVE: LinearRgba = LinearRgba::rgb(0.02, 0.032, 0.046);
/// 質感の画像（辺に 4 タイル）を艦体の全周（約 33 m）と全長（110 m）に並べる倍率。タイル 1 枚が約 1 m × 1.4 m。
const HULL_TILE_REPEAT_U: Ratio = Ratio::from_const(4.0);
const HULL_TILE_REPEAT_V: Ratio = Ratio::from_const(10.0);
const BRONZE_COLOR: Color = Color::srgb(0.55, 0.38, 0.20);
const PROPELLER_ROUGHNESS: UnitFraction = UnitFraction::from_const(0.35);

// ---------------------------------------------------------------------------
// 純関数
// ---------------------------------------------------------------------------

/// 船体の断面輪郭。基準の全長 110 m の位置に換算して半径を返す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullProfile {
    length: HullLength,
    max_radius: Distance,
}

impl HullProfile {
    /// 軸位置 x（艦首が 0）での半径。範囲外は端の値。
    pub fn radius_at(&self, x: SignedMetres) -> Distance {
        let reference_x = (x.get() * REFERENCE_LENGTH.get() / self.length.get())
            .clamp(0.0, REFERENCE_LENGTH.get());
        let r = self.max_radius.get();
        let bow = BOW_LENGTH.get();
        let value = if reference_x <= bow {
            let u = (bow - reference_x) / bow;
            r * (1.0 - u * u).max(0.0).sqrt()
        } else if reference_x <= PARALLEL_END.get() {
            r
        } else {
            let s =
                (reference_x - PARALLEL_END.get()) / (REFERENCE_LENGTH.get() - PARALLEL_END.get());
            STERN_END_RADIUS.get()
                + (r - STERN_END_RADIUS.get()) * (1.0 - s.powf(STERN_EXPONENT.get()))
        };
        Distance::saturating(Finite::or_zero(value))
    }

    pub fn axial_samples(&self) -> Count {
        HULL_AXIAL_SAMPLES
    }

    pub fn circumferential_segments(&self) -> Count {
        HULL_CIRCUMFERENTIAL_SEGMENTS
    }

    pub fn length_m(&self) -> HullLength {
        self.length
    }
}

pub fn hull_profile(
    length: HullLength,
    diameter: HullDiameter,
) -> Result<HullProfile, InvalidGeometry> {
    let max_radius = Distance::saturating(Finite::or_zero(diameter.get() / 2.0));
    if max_radius.get() <= STERN_END_RADIUS.get() {
        return Err(InvalidGeometry);
    }
    Ok(HullProfile { length, max_radius })
}

/// 舵 1 枚の平面形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FinPlanform {
    pub angle: Radians,
    pub tip_radius: Distance,
    pub root_chord: Distance,
    pub tip_chord: Distance,
    pub sweep: Radians,
    pub root_leading_x: SignedMetres,
    pub tip_leading_x: SignedMetres,
    pub tip_trailing_x: SignedMetres,
    pub thickness_root: UnitFraction,
    pub thickness_tip: UnitFraction,
}

impl FinPlanform {
    /// 先端の弦の中点（軸位置・y・z。軸位置は艦首が 0）。舵どうしが交わらないことの確認に使う。
    pub fn tip_point(&self) -> Vec3 {
        Vec3::new(
            (self.tip_leading_x.get() + self.tip_trailing_x.get()) / 2.0,
            self.tip_radius.get() * self.angle.cos(),
            self.tip_radius.get() * self.angle.sin(),
        )
    }
}

/// X 舵 4 枚の平面形。先端の比が 0.95〜1.05 に入らない寸法は拒否する。
pub fn fin_planform(
    root_chord: Distance,
    tip_chord: Distance,
    sweep: Radians,
) -> Result<Vec<FinPlanform>, InvalidGeometry> {
    FinTipRatio::new(FIN_TIP_RADIUS.get() / FIN_MAX_HULL_RADIUS.get())
        .map_err(|_| InvalidGeometry)?;
    if !(root_chord.get() > 0.0 && tip_chord.get() > 0.0) {
        return Err(InvalidGeometry);
    }
    let tip_leading_x = SignedMetres::from_finite(Finite::or_zero(
        FIN_ROOT_LEADING_X.get() + FIN_TIP_LEADING_SHIFT.get(),
    ));
    let tip_trailing_x =
        SignedMetres::from_finite(Finite::or_zero(tip_leading_x.get() + tip_chord.get()));
    Ok((0..FIN_COUNT.get())
        .map(|i| FinPlanform {
            angle: Radians::from_radians(Finite::or_zero(
                FIN_FIRST_ANGLE.get() + i as f32 * TAU / 4.0,
            )),
            tip_radius: FIN_TIP_RADIUS,
            root_chord,
            tip_chord,
            sweep,
            root_leading_x: FIN_ROOT_LEADING_X,
            tip_leading_x,
            tip_trailing_x,
            thickness_root: FIN_THICKNESS_ROOT,
            thickness_tip: FIN_THICKNESS_TIP,
        })
        .collect())
}

/// 半径比 1 つぶんの断面の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BladeSection {
    pub radius_ratio: UnitFraction,
    pub chord_over_dp: Ratio,
    pub pitch_over_dp: Ratio,
    pub thickness_over_dp: Ratio,
    pub rake_over_dp: Ratio,
    pub camber_over_chord: UnitFraction,
    pub pitch_angle: Radians,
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

    /// 付け根から翼端までの正規化した半径 x（0〜1）でのスキュー角。θ_s = 翼端のスキュー · x^2.2。
    pub fn skew_at(&self, x: UnitFraction) -> Radians {
        Radians::from_degrees(Finite::or_zero(
            self.skew.get() * x.get().powf(SKEW_EXPONENT.get()),
        ))
    }

    /// 半径比 r/R（0.2〜1.0）での断面。途中は滑らかな補間（smoothstep）で結ぶ。
    pub fn at_radius_ratio(&self, ratio: UnitFraction) -> BladeSection {
        let q = ratio.get().clamp(ROOT_RADIUS_RATIO.get(), 1.0);
        let upper = BLADE_TABLE
            .iter()
            .position(|row| row.radius_ratio.get() >= q)
            .unwrap_or(BLADE_TABLE.len() - 1);
        let lower = upper.saturating_sub(1);
        let (a, b) = (&BLADE_TABLE[lower], &BLADE_TABLE[upper]);
        let span = b.radius_ratio.get() - a.radius_ratio.get();
        let t = if span > 0.0 {
            ((q - a.radius_ratio.get()) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let w = t * t * (3.0 - 2.0 * t);
        let chord_over_dp =
            a.chord_over_dp.get() + (b.chord_over_dp.get() - a.chord_over_dp.get()) * w;
        let pitch_over_dp =
            a.pitch_over_dp.get() + (b.pitch_over_dp.get() - a.pitch_over_dp.get()) * w;
        let thickness_over_dp =
            a.thickness_over_dp.get() + (b.thickness_over_dp.get() - a.thickness_over_dp.get()) * w;
        let rake_over_dp = a.rake_over_dp.get() + (b.rake_over_dp.get() - a.rake_over_dp.get()) * w;
        let camber_over_chord =
            a.camber_over_chord.get() + (b.camber_over_chord.get() - a.camber_over_chord.get()) * w;
        let radius_m = q * PROPELLER_DIAMETER.get() / 2.0;
        BladeSection {
            radius_ratio: UnitFraction::from_raw_clamped(q),
            chord_over_dp: Ratio::saturating(Finite::or_zero(chord_over_dp)),
            pitch_over_dp: Ratio::saturating(Finite::or_zero(pitch_over_dp)),
            thickness_over_dp: Ratio::saturating(Finite::or_zero(thickness_over_dp)),
            rake_over_dp: Ratio::saturating(Finite::or_zero(rake_over_dp)),
            camber_over_chord: UnitFraction::from_raw_clamped(camber_over_chord),
            pitch_angle: Radians::from_radians(Finite::or_zero(
                (pitch_over_dp * PROPELLER_DIAMETER.get() / (TAU * radius_m)).atan(),
            )),
        }
    }

    pub fn radial_segments(&self) -> Count {
        PROPELLER_RADIAL_SEGMENTS
    }

    pub fn chord_segments(&self) -> Count {
        PROPELLER_CHORD_SEGMENTS
    }

    pub fn hub_radius(&self) -> Distance {
        HUB_RADIUS
    }
}

pub fn propeller_blade_sections(
    count: BladeCount,
    skew: BladeSkew,
) -> Result<BladeSections, InvalidGeometry> {
    Ok(BladeSections { count, skew })
}

/// 1 フレームの回転角の増分。30 kt で 120 rpm、後進は逆回り。回転数は −40〜120 rpm に収める。
pub fn propeller_angle_step(speed: Speed, dt: FrameDeltaSeconds) -> Radians {
    let rpm = PropellerRpm::from_speed(speed).get();
    Radians::from_radians(Finite::or_zero(rpm / 60.0 * TAU * dt.get()))
}

/// トリムを ±12° に丸める。範囲内の値はそのまま。
pub fn clamp_trim(trim: Trim) -> Trim {
    Trim::new(Finite::or_zero(
        trim.get().clamp(-Trim::MAX.get(), Trim::MAX.get()),
    ))
    .unwrap_or(trim)
}

// ---------------------------------------------------------------------------
// メッシュの生成
// ---------------------------------------------------------------------------

fn new_mesh(
    positions: Vec<Vec3>,
    normals: Option<Vec<Vec3>>,
    uvs: Vec<[f32; 2]>, // primitive-ok: 外部の API の型（Bevy の Mesh::ATTRIBUTE_UV_0）
    indices: Vec<u32>,
) -> Mesh {
    // primitive-ok: 外部の API の型（Bevy の Mesh 属性と Indices::U32）
    let mut mesh: Mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    normals
        .map(|n| {
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n);
        })
        .unwrap_or_else(|| mesh.compute_smooth_normals());
    mesh
}

/// 軸まわりの回転体。`profile` は (軸位置, 半径) の並び。法線は輪郭の傾きから求める。
fn revolve(profile: &[ProfilePoint], segments: Count, z_origin: SignedMetres) -> Mesh {
    let segments = segments.get();
    let rows = profile.len();
    let mut positions = Vec::with_capacity(rows * (segments + 1));
    let mut normals = Vec::with_capacity(rows * (segments + 1));
    let mut uvs = Vec::with_capacity(rows * (segments + 1));
    let (first, last) = (profile[0].axial.get(), profile[rows - 1].axial.get());
    for (i, point) in profile.iter().enumerate() {
        let (x, r) = (point.axial.get(), point.radius.get());
        let before = profile[i.saturating_sub(1)];
        let after = profile[(i + 1).min(rows - 1)];
        let (dx, dr) = (
            after.axial.get() - before.axial.get(),
            after.radius.get() - before.radius.get(),
        );
        for j in 0..=segments {
            let phi = TAU * j as f32 / segments as f32;
            let radial = Vec3::new(phi.cos(), phi.sin(), 0.0);
            positions.push(radial * r + Vec3::Z * (x - z_origin.get()));
            // 法線の軸成分は -dr/dx。艦首の先端では dx が小さいので長さで割って安定させる。
            normals.push((radial * dx + Vec3::Z * -dr).normalize_or(radial));
            // 縦の座標は軸方向の距離に比例させ、密に置いた艦首・艦尾でも質感が伸びないようにする。
            let v = if last > first {
                (x - first) / (last - first)
            } else {
                0.0
            };
            uvs.push([j as f32 / segments as f32, v]);
        }
    }
    let stride = segments as u32 + 1;
    let mut indices = Vec::with_capacity((rows - 1) * segments * 6);
    for i in 0..(rows as u32 - 1) {
        for j in 0..segments as u32 {
            let (a, b, c, d) = (
                i * stride + j,
                i * stride + j + 1,
                (i + 1) * stride + j,
                (i + 1) * stride + j + 1,
            );
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    new_mesh(positions, Some(normals), uvs, indices)
}

/// 船体のメッシュ。艦首と艦尾に密に点を置く。
pub fn hull_mesh(profile: &HullProfile) -> Mesh {
    hull_mesh_with(profile, DetailLevel::Standard)
}

/// 帆。断面が角の丸い楕円で、前後とも先をすぼめた形（軸方向の長さ 2、断面の半径 1。倍率で寸法にする）。
fn sail_mesh(detail: DetailLevel) -> Mesh {
    let n = detail.scale_count(Count::from_const(40)).get();
    let points: Vec<ProfilePoint> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            let x = 1.0 - (PI * t).cos(); // 0〜2。両端に密
            let s = (x - 1.0).abs();
            let radius = (1.0 - s.powf(2.6)).max(0.0).powf(1.0 / 2.6);
            ProfilePoint {
                axial: SignedMetres::from_finite(Finite::or_zero(x)),
                radius: Distance::saturating(Finite::or_zero(radius)),
            }
        })
        .collect();
    revolve(
        &points,
        Count::of_len(detail.scale_count(Count::from_const(32)).get()),
        SignedMetres::from_finite(Finite::or_zero(1.0)),
    )
}

pub fn hull_mesh_with(profile: &HullProfile, detail: DetailLevel) -> Mesh {
    let n = detail
        .scale_count(Count::of_len(profile.axial_samples().get()))
        .get();
    let length = profile.length_m().get();
    let points: Vec<ProfilePoint> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            let x = length * (1.0 - (PI * t).cos()) / 2.0;
            let axial = SignedMetres::from_finite(Finite::or_zero(x));
            ProfilePoint {
                axial,
                radius: profile.radius_at(axial),
            }
        })
        .collect();
    let segments = Count::of_len(
        detail
            .scale_count(Count::of_len(profile.circumferential_segments().get()))
            .get(),
    );
    revolve(
        &points,
        segments,
        SignedMetres::from_finite(Finite::or_zero(length / 2.0)),
    )
}

/// ハブ。艦尾端の半径 0.6 m の円から、プロペラを過ぎて後ろの先を丸めた円錐（長さ 3.5 m）で閉じる。
fn hub_mesh(hull_length: HullLength) -> Mesh {
    let end = hull_length.get();
    let offsets = [0.0, 1.5, 3.0, 4.5, 5.8, 6.4, 6.5];
    let radii = [HUB_RADIUS.get(), 0.85, 0.9, 0.7, 0.4, 0.15, 0.0];
    let points: Vec<ProfilePoint> = offsets
        .iter()
        .zip(radii.iter())
        .map(|(dx, r)| ProfilePoint {
            axial: SignedMetres::from_finite(Finite::or_zero(end + dx)),
            radius: Distance::saturating(Finite::or_zero(*r)),
        })
        .collect();
    revolve(
        &points,
        Count::from_const(32),
        SignedMetres::from_finite(Finite::or_zero(hull_length.get() / 2.0)),
    )
}

/// NACA 4 桁系の半厚み（弦に対する比 t、弦方向 0〜1）。後縁を閉じる係数を使う。
fn naca_half_thickness(x: UnitFraction, t: UnitFraction) -> UnitFraction {
    let (x, t) = (x.get(), t.get());
    UnitFraction::from_raw_clamped(
        5.0 * t
            * (0.2969 * x.max(0.0).sqrt() - 0.1260 * x - 0.3516 * x * x + 0.2843 * x.powi(3)
                - 0.1036 * x.powi(4)),
    )
}

fn fin_mesh(fin: &FinPlanform, profile: &HullProfile, detail: DetailLevel) -> Mesh {
    let chord_n = detail.scale_count(FIN_CHORD_SEGMENTS).get();
    let span_n = detail.scale_count(FIN_SPAN_SEGMENTS).get();
    let z_origin = profile.length_m().get() / 2.0;
    let phi = fin.angle.get();
    let radial = Vec3::new(phi.cos(), phi.sin(), 0.0);
    let tangent = Vec3::new(-phi.sin(), phi.cos(), 0.0);
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    // 上面と下面は同じ形（対称）。弦方向に前縁から後縁へ、続けて後縁から前縁へ戻る輪にする。
    let loop_len = chord_n * 2 + 1;
    for k in 0..=span_n {
        let u = k as f32 / span_n as f32;
        let leading =
            fin.root_leading_x.get() + (fin.tip_leading_x.get() - fin.root_leading_x.get()) * u;
        let chord = fin.root_chord.get() + (fin.tip_chord.get() - fin.root_chord.get()) * u;
        let thickness =
            fin.thickness_root.get() + (fin.thickness_tip.get() - fin.thickness_root.get()) * u;
        for m in 0..loop_len {
            let (side, step) = if m <= chord_n {
                (1.0, m)
            } else {
                (-1.0, loop_len - 1 - m)
            };
            // 前縁を丸くするため、弦方向の分割は前縁側を密にする。
            let s = (1.0 - (PI * step as f32 / chord_n as f32).cos()) / 2.0;
            let x_axial = leading + s * chord;
            let hull_r = profile
                .radius_at(SignedMetres::from_finite(Finite::or_zero(
                    x_axial.min(profile.length_m().get()),
                )))
                .get();
            // 付け根は艦体の曲面に沿わせる（艦体の中へ少し埋める）。
            let root_r = (hull_r - 0.1).max(0.0);
            let rho = root_r + (fin.tip_radius.get() - root_r) * u;
            let half = naca_half_thickness(
                UnitFraction::from_raw_clamped(s),
                UnitFraction::from_raw_clamped(thickness),
            );
            let offset = side * half.get() * chord;
            positions.push(radial * rho + tangent * offset + Vec3::Z * (x_axial - z_origin));
            uvs.push([s, u]);
        }
    }
    let stride = loop_len as u32;
    let mut indices = Vec::new();
    for k in 0..span_n as u32 {
        for m in 0..(loop_len as u32 - 1) {
            let (a, b, c, d) = (
                k * stride + m,
                k * stride + m + 1,
                (k + 1) * stride + m,
                (k + 1) * stride + m + 1,
            );
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    new_mesh(positions, None, uvs, indices)
}

/// 翼 1 枚。各半径の断面を、スキュー（周方向）とレーキ（軸方向）で動かしてから半径方向に結ぶ。
/// 原点はハブの中心。+Z が艦尾側。
fn blade_mesh(sections: &BladeSections, detail: DetailLevel) -> Mesh {
    let radial_n = detail
        .scale_count(Count::of_len(sections.radial_segments().get()))
        .get();
    let chord_n = detail
        .scale_count(Count::of_len(sections.chord_segments().get()))
        .get();
    let radius_tip = PROPELLER_DIAMETER.get() / 2.0;
    let hub_r = sections.hub_radius().get();
    let loop_len = chord_n * 2 + 1;
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    for i in 0..=radial_n {
        let ratio =
            ROOT_RADIUS_RATIO.get() + (1.0 - ROOT_RADIUS_RATIO.get()) * i as f32 / radial_n as f32;
        let sec = sections.at_radius_ratio(UnitFraction::from_raw_clamped(ratio));
        let r = ratio * radius_tip;
        let x_norm = ((r - hub_r) / (radius_tip - hub_r)).clamp(0.0, 1.0);
        // 翼が回転の後ろ側へ反る。回転は +φ 向きなので、スキューは -φ 側へ。
        let skew_rad = sections
            .skew_at(UnitFraction::from_raw_clamped(x_norm))
            .get();
        let chord_m = sec.chord_over_dp.get() * PROPELLER_DIAMETER.get();
        let half_t = sec.thickness_over_dp.get() * PROPELLER_DIAMETER.get() / chord_m;
        let rake_m = sec.rake_over_dp.get() * PROPELLER_DIAMETER.get();
        let along = Vec2::new(sec.pitch_angle.cos(), sec.pitch_angle.sin()); // (周方向, 軸方向)
        let normal = Vec2::new(-along.y, along.x);
        let phi = -skew_rad;
        let radial = Vec3::new(phi.cos(), phi.sin(), 0.0);
        let tangent = Vec3::new(-phi.sin(), phi.cos(), 0.0);
        for m in 0..loop_len {
            let (side, step) = if m <= chord_n {
                (1.0, m)
            } else {
                (-1.0, loop_len - 1 - m)
            };
            let s = (1.0 - (PI * step as f32 / chord_n as f32).cos()) / 2.0;
            let camber = sec.camber_over_chord.get() * 4.0 * s * (1.0 - s);
            let thickness = naca_half_thickness(
                UnitFraction::from_raw_clamped(s),
                UnitFraction::from_raw_clamped(half_t * 2.0),
            )
            .get();
            let local =
                along * ((s - 0.5) * chord_m) + normal * ((camber + side * thickness) * chord_m);
            positions.push(radial * r + tangent * local.x + Vec3::Z * (local.y + rake_m));
            uvs.push([s, i as f32 / radial_n as f32]);
        }
    }
    let stride = loop_len as u32;
    let mut indices = Vec::new();
    for i in 0..radial_n as u32 {
        for m in 0..(loop_len as u32 - 1) {
            let (a, b, c, d) = (
                i * stride + m,
                i * stride + m + 1,
                (i + 1) * stride + m,
                (i + 1) * stride + m + 1,
            );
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
    images: &mut Assets<Image>,
    detail: DetailLevel,
) -> Result<(), InvalidGeometry> {
    let length = HullLength::from_raw_clamped(REFERENCE_LENGTH.get());
    let diameter = HullDiameter::from_raw_clamped(10.5);
    let profile = hull_profile(length, diameter)?;
    let fins = fin_planform(
        Distance::from_const(12.0),
        Distance::from_const(4.0),
        Radians::from_degrees_const(55.0),
    )?;
    let count = BladeCount::new(7).map_err(|_| InvalidGeometry)?;
    let skew = BladeSkew::new(45.0).map_err(|_| InvalidGeometry)?;
    let sections = propeller_blade_sections(count, skew)?;

    // 環境マップが無く、反射する相手が無いと金属は黒く沈むので、金属度は 0.85 に留めて光源のハイライトで見せる。
    // 吸音タイルの目地・汚れ・塗装の剥げ・濡れたつやは、起動時に計算した画像で付ける。UV 1 周が艦体の全周・全長にあたる。
    let textures: SurfaceTextures = build_surface_textures(images, detail);
    let hull_material: Handle<StandardMaterial> = materials.add(textured_material(
        &textures,
        HULL_COLOR,
        HULL_EMISSIVE,
        Vec2::new(HULL_TILE_REPEAT_U.get(), HULL_TILE_REPEAT_V.get()),
    ));
    let sail_material: Handle<StandardMaterial> = materials.add(textured_material(
        &textures,
        HULL_COLOR,
        HULL_EMISSIVE,
        Vec2::new(4.0, 2.0),
    ));
    let bronze: Handle<StandardMaterial> = materials.add(StandardMaterial {
        base_color: BRONZE_COLOR,
        metallic: HULL_METALLIC.get(),
        perceptual_roughness: PROPELLER_ROUGHNESS.get(),
        ..default()
    });

    let hull: Handle<Mesh> = meshes.add(hull_mesh_with(&profile, detail));
    let hub: Handle<Mesh> = meshes.add(hub_mesh(profile.length_m()));
    let blade: Handle<Mesh> = meshes.add(blade_mesh(&sections, detail));
    let sail: Handle<Mesh> = meshes.add(sail_mesh(detail));
    let fin_meshes: Vec<Handle<Mesh>> = fins
        .iter()
        .map(|f| meshes.add(fin_mesh(f, &profile, detail)))
        .collect();

    let stern_z = profile.length_m().get() / 2.0;
    let visual: Entity = commands
        .spawn((SubVisual, Transform::IDENTITY, Visibility::default()))
        .id();
    commands.entity(parent).add_child(visual);
    commands.entity(visual).with_children(|parts| {
        parts.spawn((
            Mesh3d(hull),
            MeshMaterial3d(hull_material.clone()),
            Transform::IDENTITY,
        ));
        // 帆（暫定。全長 9 m・幅 3.2 m・高さ 6 m を x = 30〜39 m の背に置く）。
        parts.spawn((
            Mesh3d(sail),
            MeshMaterial3d(sail_material),
            Transform::from_xyz(0.0, 5.25 + 1.0, 34.5 - stern_z)
                .with_scale(Vec3::new(1.6, 3.0, 4.5)),
        ));
        for handle in fin_meshes {
            parts.spawn((
                Mesh3d(handle),
                MeshMaterial3d(bronze.clone()),
                Transform::IDENTITY,
            ));
        }
        parts.spawn((
            Mesh3d(hub),
            MeshMaterial3d(bronze.clone()),
            Transform::IDENTITY,
        ));
        parts
            .spawn((
                Propeller,
                Transform::from_xyz(0.0, 0.0, stern_z + PROPELLER_OFFSET.get()),
                Visibility::default(),
            ))
            .with_children(|prop| {
                let step = TAU / count.get() as f32;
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
        app.add_systems(
            Update,
            (attach_model, animate_model)
                .chain()
                .in_set(crate::app::Step::C18ShipVisuals),
        );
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
    images: Option<ResMut<Assets<Image>>>,
    settings: Option<Res<crate::effects::EffectSettings>>,
) {
    let detail: DetailLevel = settings.map_or(DetailLevel::Standard, |s| {
        DetailLevel::from_quality(s.quality)
    });
    meshes.zip(materials).zip(images).into_iter().for_each(
        |((mut meshes, mut materials), mut images)| {
            for ship in &ships {
                spawn_model(
                    &mut commands,
                    ship,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                    detail,
                )
                .err()
                .into_iter()
                .for_each(|_| bevy::log::error!("own ship model has invalid geometry"));
                commands
                    .entity(ship)
                    .insert((ModelAttached, Visibility::default()));
            }
        },
    );
}

/// プロペラの回転とトリムの傾き。速力が有限でないときは前のフレームの値を保つ（SE-11）。
fn animate_model(
    time: Res<Time>,
    clock: Option<Res<crate::app::CurrentClock>>,
    ship: Query<&crate::submarine::OwnShipState, With<crate::submarine::OwnShip>>,
    mut visual: Query<&mut Transform, (With<SubVisual>, Without<Propeller>)>,
    mut propeller: Query<&mut Transform, (With<Propeller>, Without<SubVisual>)>,
) {
    // 自艦が無ければ動かさない（SE-11）。
    ship.single().ok().into_iter().for_each(|state| {
        // プロペラは任務の時計に従い、一時停止で止まる。時計が無い（組み立ての外）ときだけエンジンの差で進める。
        let delta: Option<FrameDeltaSeconds> = clock.as_ref().map(|c| c.0.delta()).or_else(|| {
            Finite::new(time.delta_secs().clamp(0.0, 1.0))
                .ok()
                .and_then(|f| FrameDeltaSeconds::new(f).ok())
        });
        delta.into_iter().for_each(|dt| {
            let step = propeller_angle_step(state.speed(), dt).get();
            for mut t in &mut propeller {
                t.rotation *= Quat::from_rotation_z(-step);
            }
        });
        let target = Radians::from_degrees(Finite::or_zero(clamp_trim(state.trim()).get())).get();
        let blend = 1.0 - (-time.delta_secs() / TRIM_TIME_CONSTANT.get()).exp();
        for mut t in &mut visual {
            // 艦首上げが正。艦首は -Z なので、X 軸まわりの正の回転で艦首が上がる。
            let (current, _, _) = t.rotation.to_euler(EulerRot::XYZ);
            t.rotation = Quat::from_rotation_x(current + (target - current) * blend);
        }
    });
}
