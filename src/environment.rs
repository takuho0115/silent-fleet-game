//! C-16 水中映像の光学。深度と距離から、色と明るさを返す純関数（Bevy に依存しない）と、それを映像へ反映する plugin。

use bevy::light::GlobalAmbientLight;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::units::{Depth, Distance, Finite, FogVisibility, UnitFraction};

/// 視程の既定（m）。緑の透過率が 5% になる距離。
const DEFAULT_VISIBILITY_M: f32 = 800.0; // primitive-ok: 型定義に 既定値の定数 の型が無い
/// 緑の透過率が 5% になる消散係数の分子: ln(20)。
const LN_20: f32 = 2.995_732_3; // primitive-ok: 数学定数
/// 消散係数の比の基準（赤：緑：青 = 1/110 : 1/267 : 1/650）。
const RATIO_RED: f32 = 267.0 / 110.0; // primitive-ok: 設計の比
const RATIO_BLUE: f32 = 267.0 / 650.0; // primitive-ok: 設計の比
/// 海面付近の消散の倍率と、その倍率が 1 に戻る深度。
const SURFACE_TURBIDITY: f32 = 1.6; // primitive-ok: 設計の値
const TURBIDITY_FADE_DEPTH_M: f32 = 100.0; // primitive-ok: 設計の値
/// 下向きの光が 1/e に落ちる深さ（赤・緑・青）。
const LIGHT_E_FOLD_M: [f32; 3] = [28.0, 75.0, 115.0]; // primitive-ok: 設計の値
/// 環境光の下限。深度 600 m でも自艦のシルエットが読める。
const AMBIENT_FLOOR: f32 = 0.02; // primitive-ok: 設計の値
const AMBIENT_E_FOLD_M: f32 = 160.0; // primitive-ok: 設計の値
const AMBIENT_LUX_SCALE: f32 = 70.0; // primitive-ok: 設計の値
const SUN_LUX_SCALE: f32 = 3500.0; // primitive-ok: 設計の値

/// 色ごとの値。赤・緑・青。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb {
    pub red: f32,   // primitive-ok: 色ごとの係数。型定義に 色成分 の型が無い
    pub green: f32, // primitive-ok: 同上
    pub blue: f32,  // primitive-ok: 同上
}

/// 1 深度ぶんの水の状態。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterState {
    /// 距離の消散係数（1/m）。
    pub extinction: Rgb,
    pub fog_color: Rgb,
    pub sun_color: Rgb,
    /// 太陽光の明るさ（lux）。
    pub sun_illuminance: f32, // primitive-ok: 型定義に 照度 の型が無い
    /// 環境光の明るさ（0〜1 の比。下限あり）。
    pub ambient_brightness: f32, // primitive-ok: 型定義に 明るさ の型が無い
    /// 露出の補正（倍率）。
    pub exposure_gain: f32, // primitive-ok: 型定義に 露出 の型が無い
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t: f32 = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0〜1 に収めた割合。丸めた値は必ず範囲内なので生成は失敗しない。
fn fraction(raw: f32) -> UnitFraction { // primitive-ok: 生成関数の入力
    let clamped: f32 = if raw.is_nan() { 0.0 } else { raw.clamp(0.0, 1.0 ) };
    let finite: Finite = Finite::new(clamped).expect("丸めた値は有限");
    UnitFraction::new(finite).expect("丸めた値は 0〜1")
}

/// 深度ごとの消散の倍率。海面付近は 1.6 倍、100 m で 1 に戻る。
fn turbidity(depth: Depth) -> f32 {
    1.0 + (SURFACE_TURBIDITY - 1.0) * (1.0 - smoothstep(0.0, TURBIDITY_FADE_DEPTH_M, depth.get()))
}

fn extinction_for(visibility: FogVisibility, depth: Depth) -> Rgb {
    let green: f32 = LN_20 / visibility.get() * turbidity(depth);
    Rgb { red: green * RATIO_RED, green, blue: green * RATIO_BLUE }
}

/// 深度から水の状態を返す。値はどれも深度の連続関数。
pub fn water_state(depth: Depth) -> WaterState {
    let d: f32 = depth.get();
    let visibility: FogVisibility = FogVisibility::from_raw_clamped(DEFAULT_VISIBILITY_M);
    let extinction: Rgb = extinction_for(visibility, depth);

    let light: Rgb = Rgb {
        red: (-d / LIGHT_E_FOLD_M[0]).exp(),
        green: (-d / LIGHT_E_FOLD_M[1]).exp(),
        blue: (-d / LIGHT_E_FOLD_M[2]).exp(),
    };
    let brightest: f32 = light.blue.max(1e-6);
    let sun_color: Rgb = Rgb {
        red: light.red / brightest,
        green: light.green / brightest,
        blue: 1.0,
    };
    // 霧の色は水の色（青緑から濃紺）。深いほど暗い。
    let fog_level: f32 = AMBIENT_FLOOR + (1.0 - AMBIENT_FLOOR) * (-d / AMBIENT_E_FOLD_M).exp();
    let fog_color: Rgb = Rgb {
        red: 0.01 * fog_level,
        green: 0.07 * fog_level,
        blue: 0.14 * fog_level,
    };
    let ambient_brightness: f32 = fog_level;
    // 暗い深部では露出を上げ、真っ暗にしない。上げすぎると雑音が目立つので上限を置く。
    let exposure_gain: f32 = (1.0 / fog_level.sqrt()).clamp(1.0, 4.0);

    WaterState {
        extinction,
        fog_color,
        sun_color,
        sun_illuminance: SUN_LUX_SCALE * light.blue,
        ambient_brightness,
        exposure_gain,
    }
}

/// 距離を進んだあとに残る光の割合（色ごと）。
pub fn transmittance(distance: Distance, depth: Depth) -> Rgb {
    let k: Rgb = water_state(depth).extinction;
    let m: f32 = distance.get();
    Rgb { red: (-k.red * m).exp(), green: (-k.green * m).exp(), blue: (-k.blue * m).exp() }
}

/// 光芒の強さ。20 m 以浅で 1、160 m 以深で 0。
pub fn shaft_strength(depth: Depth) -> UnitFraction {
    fraction(1.0 - smoothstep(20.0, 160.0, depth.get()))
}

/// コースティクスの強さ。照らされる面が 80 m 以浅のとき、見る位置が浅いほど強い。
pub fn caustics_strength(viewer: Depth, surface: Depth) -> UnitFraction {
    if surface.get() >= 80.0 {
        return fraction(0.0);
    }
    let surface_factor: f32 = 1.0 - smoothstep(20.0, 80.0, surface.get());
    let viewer_factor: f32 = 1.0 - smoothstep(0.0, 100.0, viewer.get());
    fraction(surface_factor * viewer_factor)
}

/// 海面を下から見た揺らぎ。8 m 以浅で 1、50 m 以深で 0。
pub fn shimmer_strength(depth: Depth) -> UnitFraction {
    fraction(1.0 - smoothstep(8.0, 50.0, depth.get()))
}

fn to_color(c: Rgb) -> Color {
    Color::linear_rgb(c.red, c.green, c.blue)
}

pub struct EnvironmentPlugin;

impl Plugin for EnvironmentPlugin {
    fn build(&self, app: &mut App) {
        let surface: Depth = Depth::new(Finite::new(0.0).expect("0 は有限")).expect("0 は海面");
        let initial: WaterState = water_state(surface);
        // 写実表現（光芒・粒子・映像処理）は水の光学と同じ段で動くので、ここから足す。
        app.add_plugins(crate::effects::EffectsPlugin)
            .insert_resource(ClearColor(to_color(initial.fog_color)))
            .insert_resource(GlobalAmbientLight {
                color: Color::srgb(0.25, 0.4, 0.7),
                brightness: AMBIENT_LUX_SCALE * initial.ambient_brightness,
                ..default()
            })
            .add_systems(Startup, spawn_light)
            .add_systems(Update, apply_water_state.in_set(crate::app::Step::C16Water));
    }
}

fn spawn_light(mut commands: Commands) {
    commands.spawn((
        DirectionalLight { shadow_maps_enabled: false, ..default() },
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2 + 0.35)),
    ));
}

/// カメラの深度から水の状態を引いて、霧・背景・光に反映する。カメラの種類（C-17）は知らない。
fn apply_water_state(
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut cameras: Query<(&Transform, &mut DistanceFog), With<Camera3d>>,
    mut lights: Query<&mut DirectionalLight>,
) {
    let Some((transform, mut fog)) = cameras.iter_mut().next() else {
        return;
    };
    let Ok(finite) = Finite::new((-transform.translation.y).max(0.0)) else {
        return;
    };
    let Ok(depth) = Depth::new(finite) else {
        return;
    };
    let state: WaterState = water_state(depth);
    clear.0 = to_color(state.fog_color);
    fog.color = to_color(state.fog_color);
    fog.falloff = FogFalloff::Exponential { density: state.extinction.green };
    ambient.brightness = AMBIENT_LUX_SCALE * state.ambient_brightness;
    for mut light in &mut lights {
        light.color = to_color(state.sun_color);
        light.illuminance = state.sun_illuminance;
    }
}
