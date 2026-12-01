//! C-16 水中映像の光学。深度と距離から、色と明るさを返す純関数（Bevy に依存しない）と、それを映像へ反映する plugin。

use bevy::light::GlobalAmbientLight;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::units::{
    Depth, Distance, ExtinctionPerMetre, Finite, Illuminance, Ratio, Rgb, UnitFraction,
};

/// 消散係数の比の基準（赤：緑：青 = 1/110 : 1/267 : 1/650）。
const RATIO_RED: Ratio = Ratio::from_const(267.0 / 110.0);
const RATIO_BLUE: Ratio = Ratio::from_const(267.0 / 650.0);
/// 海面付近の消散の倍率と、その倍率が 1 に戻る深度。
const SURFACE_TURBIDITY: Ratio = Ratio::from_const(1.6);
const TURBIDITY_FADE_DEPTH_M: Depth = Depth::from_const(100.0);
/// 下向きの光が 1/e に落ちる深さ（赤・緑・青）。
const LIGHT_E_FOLD_M: Rgb<Distance> = Rgb {
    red: Distance::from_const(28.0),
    green: Distance::from_const(75.0),
    blue: Distance::from_const(115.0),
};
/// 環境光の下限。深度 600 m でも自艦のシルエットが読める。
const AMBIENT_FLOOR: UnitFraction = UnitFraction::from_const(0.02);
const AMBIENT_E_FOLD_M: Distance = Distance::from_const(160.0);
const AMBIENT_LUX_SCALE: Illuminance = Illuminance::from_const(70.0);
const SUN_LUX_SCALE: Illuminance = Illuminance::from_const(3500.0);

/// 1 深度ぶんの水の状態。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterState {
    /// 距離の消散係数（1/m）。
    pub extinction: Rgb<ExtinctionPerMetre>,
    pub fog_color: Rgb<UnitFraction>,
    pub sun_color: Rgb<UnitFraction>,
    /// 太陽光の明るさ（lux）。
    pub sun_illuminance: Illuminance,
    /// 環境光の明るさ（0〜1 の比。下限あり）。
    pub ambient_brightness: UnitFraction,
    /// 露出の補正（倍率）。
    pub exposure_gain: Ratio,
}

/// 0 から 1 へなめらかに変わる割合。`edge0` 以下で 0、`edge1` 以上で 1。
fn smoothstep(edge0: Depth, edge1: Depth, x: Depth) -> UnitFraction {
    let t = ((x.get() - edge0.get()) / (edge1.get() - edge0.get())).clamp(0.0, 1.0);
    UnitFraction::from_raw_clamped(t * t * (3.0 - 2.0 * t))
}

/// 深度ごとの消散の倍率。海面付近は 1.6 倍、100 m で 1 に戻る。
fn turbidity(depth: Depth) -> Ratio {
    let fade = smoothstep(Depth::from_const(0.0), TURBIDITY_FADE_DEPTH_M, depth).get();
    Ratio::saturating(Finite::or_zero(
        1.0 + (SURFACE_TURBIDITY.get() - 1.0) * (1.0 - fade),
    ))
}

fn extinction_for(
    visibility: crate::units::FogVisibility,
    depth: Depth,
) -> Rgb<ExtinctionPerMetre> {
    let green = ExtinctionPerMetre::saturating(Finite::or_zero(
        visibility.green_extinction().get() * turbidity(depth).get(),
    ));
    Rgb {
        red: ExtinctionPerMetre::saturating(Finite::or_zero(green.get() * RATIO_RED.get())),
        green,
        blue: ExtinctionPerMetre::saturating(Finite::or_zero(green.get() * RATIO_BLUE.get())),
    }
}

/// 深さ `fold` で光が 1/e に落ちるときの、深度での残りの光の割合。
fn decay(depth: Depth, fold: Distance) -> UnitFraction {
    UnitFraction::from_raw_clamped((-depth.get() / fold.get()).exp())
}

/// 深度から水の状態を返す。値はどれも深度の連続関数。
pub fn water_state(depth: Depth) -> WaterState {
    let visibility = crate::camera::fog_visibility();
    let extinction = extinction_for(visibility, depth);

    let light: Rgb<UnitFraction> = Rgb {
        red: decay(depth, LIGHT_E_FOLD_M.red),
        green: decay(depth, LIGHT_E_FOLD_M.green),
        blue: decay(depth, LIGHT_E_FOLD_M.blue),
    };
    let brightest = light.blue.get().max(1e-6);
    let sun_color: Rgb<UnitFraction> = Rgb {
        red: UnitFraction::from_raw_clamped(light.red.get() / brightest),
        green: UnitFraction::from_raw_clamped(light.green.get() / brightest),
        blue: UnitFraction::from_const(1.0),
    };
    // 霧の色は水の色（青緑から濃紺）。深いほど暗い。
    let fog_level = UnitFraction::from_raw_clamped(
        AMBIENT_FLOOR.get()
            + (1.0 - AMBIENT_FLOOR.get()) * (-depth.get() / AMBIENT_E_FOLD_M.get()).exp(),
    );
    let fog_color: Rgb<UnitFraction> = Rgb {
        red: UnitFraction::from_raw_clamped(0.01 * fog_level.get()),
        green: UnitFraction::from_raw_clamped(0.07 * fog_level.get()),
        blue: UnitFraction::from_raw_clamped(0.14 * fog_level.get()),
    };
    let ambient_brightness = fog_level;
    // 暗い深部では露出を上げ、真っ暗にしない。上げすぎると雑音が目立つので上限を置く。
    let exposure_gain = Ratio::saturating(Finite::or_zero(
        (1.0 / fog_level.get().sqrt()).clamp(1.0, 4.0),
    ));

    WaterState {
        extinction,
        fog_color,
        sun_color,
        sun_illuminance: Illuminance::saturating(Finite::or_zero(
            SUN_LUX_SCALE.get() * light.blue.get(),
        )),
        ambient_brightness,
        exposure_gain,
    }
}

/// 距離を進んだあとに残る光の割合（色ごと）。
pub fn transmittance(distance: Distance, depth: Depth) -> Rgb<UnitFraction> {
    let k = water_state(depth).extinction;
    let m = distance.get();
    Rgb {
        red: UnitFraction::from_raw_clamped((-k.red.get() * m).exp()),
        green: UnitFraction::from_raw_clamped((-k.green.get() * m).exp()),
        blue: UnitFraction::from_raw_clamped((-k.blue.get() * m).exp()),
    }
}

/// 光芒の強さ。20 m 以浅で 1、160 m 以深で 0。
pub fn shaft_strength(depth: Depth) -> UnitFraction {
    let fade = smoothstep(Depth::from_const(20.0), Depth::from_const(160.0), depth).get();
    UnitFraction::from_raw_clamped(1.0 - fade)
}

/// コースティクスの強さ。照らされる面が 80 m 以浅のとき、見る位置が浅いほど強い。
pub fn caustics_strength(viewer: Depth, surface: Depth) -> UnitFraction {
    if surface.get() >= 80.0 {
        return UnitFraction::from_const(0.0);
    }
    let surface_factor = UnitFraction::from_raw_clamped(
        1.0 - smoothstep(Depth::from_const(20.0), Depth::from_const(80.0), surface).get(),
    );
    let viewer_factor = UnitFraction::from_raw_clamped(
        1.0 - smoothstep(Depth::from_const(0.0), Depth::from_const(100.0), viewer).get(),
    );
    UnitFraction::from_raw_clamped(surface_factor.get() * viewer_factor.get())
}

/// 海面を下から見た揺らぎ。8 m 以浅で 1、50 m 以深で 0。
pub fn shimmer_strength(depth: Depth) -> UnitFraction {
    let fade = smoothstep(Depth::from_const(8.0), Depth::from_const(50.0), depth).get();
    UnitFraction::from_raw_clamped(1.0 - fade)
}

fn to_color(c: Rgb<UnitFraction>) -> Color {
    Color::linear_rgb(c.red.get(), c.green.get(), c.blue.get())
}

pub struct EnvironmentPlugin;

impl Plugin for EnvironmentPlugin {
    fn build(&self, app: &mut App) {
        let surface = Depth::from_const(0.0);
        let initial: WaterState = water_state(surface);
        // 写実表現（光芒・粒子・映像処理）は水の光学と同じ段で動くので、ここから足す。
        app.add_plugins(crate::effects::EffectsPlugin)
            .insert_resource(ClearColor(to_color(initial.fog_color)))
            .insert_resource(GlobalAmbientLight {
                color: Color::srgb(0.25, 0.4, 0.7),
                brightness: AMBIENT_LUX_SCALE.get() * initial.ambient_brightness.get(),
                ..default()
            })
            .add_systems(Startup, spawn_light)
            .add_systems(Update, apply_water_state.in_set(crate::app::Step::C16Water));
    }
}

fn spawn_light(mut commands: Commands) {
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: false,
            ..default()
        },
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
    // カメラが無いときと、深度が取れないときは反映しない（SE-11）。
    cameras
        .iter_mut()
        .next()
        .and_then(|(transform, fog)| {
            crate::camera::depth_at(transform.translation).map(|depth| (depth, fog))
        })
        .into_iter()
        .for_each(|(depth, mut fog)| {
            let state: WaterState = water_state(depth);
            clear.0 = to_color(state.fog_color);
            fog.color = to_color(state.fog_color);
            fog.falloff = FogFalloff::Exponential {
                density: state.extinction.green.get(),
            };
            ambient.brightness = AMBIENT_LUX_SCALE.get() * state.ambient_brightness.get();
            for mut light in &mut lights {
                light.color = to_color(state.sun_color);
                light.illuminance = state.sun_illuminance.get();
            }
        });
}
