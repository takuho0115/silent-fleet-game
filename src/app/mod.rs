//! C-19 コアの組み立て。1 フレームの順序（F1〜F7）と、2 つの描画方式のビルドの違いをここで決める。
//!
//! 出典: `docs/detailed-design/rendering.md` 3.4、`docs/basic-design.md` 1.7。
//! 任務の時計（`MissionClock`）を書くのは C-11 だけで、ここは決まった時計を読んで各段へ渡す。

pub mod bodies;
#[cfg(all(test, feature = "test-support"))]
mod flow_check;
mod frame;
pub mod visibility;

use std::time::Duration;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::time::Virtual;
use bevy::window::{Window, WindowPlugin};
use bevy_rapier3d::prelude::{NoUserData, RapierPhysicsPlugin, TimestepMode};

use crate::bridge::{BridgePlugin, NotificationSink};
use crate::camera::CameraPlugin;
use crate::environment::EnvironmentPlugin;
use crate::mission::{CoreParts, Mission};
use crate::submarine::OwnShipPlugin;
use crate::submarine::model::ModelPlugin;
use crate::terrain::material::ContourMaterialPlugin;
#[cfg(not(target_arch = "wasm32"))]
use crate::units::WireJson;
use crate::units::{FrameDeltaSeconds, MissionClock, RelativePath};
use std::num::NonZeroU8;

/// 描画の方式。どちらを使うかは Cargo の機能で決まる（2 つを同時には有効にしない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    WebGpu,
    WebGl2,
}

/// 起動の失敗。メッセージの文字列は持たない（利用者の環境の情報を出さないため）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupError {
    NoGraphicsBackend,
    DeviceCreationFailed,
    PipelineFailed,
    InvalidGeometry,
}

/// `scripts/build-wasm.sh` の出力。2 つのディレクトリで同じ名前にし、C-31 はディレクトリ名だけで選ぶ。
pub const WASM_OUTPUTS: [RelativePath; 4] = [
    RelativePath::new("web/wasm/webgpu/silent_fleet.js"),
    RelativePath::new("web/wasm/webgpu/silent_fleet_bg.wasm"),
    RelativePath::new("web/wasm/webgl2/silent_fleet.js"),
    RelativePath::new("web/wasm/webgl2/silent_fleet_bg.wasm"),
];

/// このビルドの描画方式（ビルドの機能で決まるので、関数を 2 つ置いて選ぶ。BR-11）。
#[cfg(feature = "webgpu")]
pub fn active_backend() -> Backend {
    Backend::WebGpu
}

/// このビルドの描画方式（`webgpu` の機能が無いビルドは WebGL2）。
#[cfg(not(feature = "webgpu"))]
pub fn active_backend() -> Backend {
    Backend::WebGl2
}

/// エンジンの 1 フレームの時間の上限（要件 8.2）。物理の上限と同じ値にそろえる。
pub fn max_frame_delta() -> FrameDeltaSeconds {
    FrameDeltaSeconds::MAX
}

/// 物理エンジンが 1 回に進める時間の上限。どちらかだけが大きいと、戻った最初のフレームで物理だけが先へ進む。
pub fn physics_timestep_cap() -> FrameDeltaSeconds {
    FrameDeltaSeconds::MAX
}

/// 物理エンジンへ渡す時間。任務の時計が止まっている間は 0。
pub fn physics_step_seconds(clock: MissionClock) -> FrameDeltaSeconds {
    clock.delta()
}

/// F2 で C-11 が決めた時計の、このフレームの値。C-18 のプロペラの回転は、この値で止まる。
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct CurrentClock(pub MissionClock);

/// 1 フレームの中の段と、F3・F7 の中の順序の印。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    F1ApplyCommands,
    F2DecideClock,
    F3Simulation,
    C03Ocean,
    C04Acoustics,
    C05OwnShip,
    C07Sonar,
    C08Weapons,
    C09Uqc,
    C06Vessels,
    F4Situation,
    F5Judge,
    F6Report,
    F7RenderPrep,
    C18ShipVisuals,
    C17Camera,
    C16Water,
}

/// F3 の中。C-03 は実行時に進める処理を持たない（海洋環境は準備で作った値を引かれるだけ）ので、順序の印だけを置く。
const SIMULATION_STEPS: [Step; 7] = [
    Step::C03Ocean,
    Step::C04Acoustics,
    Step::C05OwnShip,
    Step::C07Sonar,
    Step::C08Weapons,
    Step::C09Uqc,
    Step::C06Vessels,
];
/// F1〜F6（`PreUpdate`）。F7 は `Update` で、`PreUpdate` の後に動く。
/// 段ごとに、その中の順序の印を持つ（F3 だけが中の段を持つ。段の並びの表）。
const SIMULATION_STAGES: [(Step, &[Step]); 6] = [
    (Step::F1ApplyCommands, &[]),
    (Step::F2DecideClock, &[]),
    (Step::F3Simulation, &SIMULATION_STEPS),
    (Step::F4Situation, &[]),
    (Step::F5Judge, &[]),
    (Step::F6Report, &[]),
];
const RENDER_PREP_STEPS: [Step; 3] = [Step::C18ShipVisuals, Step::C17Camera, Step::C16Water];

/// 宣言した順序の記録。順序の試験が読む。順序の宣言と同じ場所で作るので、食い違わない。
#[derive(Resource, Debug, Clone, Default)]
pub struct ScheduleOrder(pub Vec<Step>);

/// 宣言した順序の段を、実行する順に返す。
#[cfg(feature = "test-support")]
pub fn schedule_order_labels(app: &App) -> Vec<Step> {
    app.world()
        .get_resource::<ScheduleOrder>()
        .map_or_else(Vec::new, |order| order.0.clone())
}

fn declare_order(app: &mut App) {
    let mut order: Vec<Step> = Vec::new();
    let mut previous: Option<Step> = None;
    for (stage, _) in SIMULATION_STAGES {
        app.configure_sets(
            PreUpdate,
            previous.map_or(stage.into_configs(), |before| stage.after(before)),
        );
        previous = Some(stage);
    }
    for (stage, inner) in SIMULATION_STAGES {
        order.push(stage);
        let mut before: Option<Step> = None;
        for &step in inner {
            app.configure_sets(
                PreUpdate,
                before.map_or(step.in_set(Step::F3Simulation), |prior| {
                    step.in_set(Step::F3Simulation).after(prior)
                }),
            );
            order.push(step);
            before = Some(step);
        }
    }
    app.configure_sets(Update, Step::F7RenderPrep);
    order.push(Step::F7RenderPrep);
    let mut before: Option<Step> = None;
    for step in RENDER_PREP_STEPS {
        app.configure_sets(
            Update,
            before.map_or(step.in_set(Step::F7RenderPrep), |prior| {
                step.in_set(Step::F7RenderPrep).after(prior)
            }),
        );
        order.push(step);
        before = Some(step);
    }
    app.insert_resource(ScheduleOrder(order));
}

/// 通知の受け口。wasm では JS の `window.__sfBridge.onEvent`、それ以外では捨てる。
#[derive(Resource)]
pub struct Outbox(pub Box<dyn NotificationSink + Send + Sync>);

#[cfg(target_arch = "wasm32")]
fn default_sink() -> Box<dyn NotificationSink + Send + Sync> {
    Box::new(crate::bridge::wasm::JsSink)
}

#[cfg(not(target_arch = "wasm32"))]
struct DiscardSink;

#[cfg(not(target_arch = "wasm32"))]
impl NotificationSink for DiscardSink {
    fn deliver(&mut self, _json: &WireJson) -> Result<(), crate::bridge::deliver::SinkFault> {
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn default_sink() -> Box<dyn NotificationSink + Send + Sync> {
    Box::new(DiscardSink)
}

/// 描画方式の記録。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveBackend(pub Backend);

/// アプリを組み立てる。コンポーネントの登録と段の順序を行う。ウィンドウとエンジンの基本の部品は `run` が足す。
pub fn build_app(backend: Backend) -> App {
    let mut app: App = App::new();
    insert_core_resources(&mut app, backend);
    app.add_plugins((
        BridgePlugin,
        OwnShipPlugin,
        RapierPhysicsPlugin::<NoUserData>::default(),
        EnvironmentPlugin,
        CameraPlugin,
        ModelPlugin,
    ));
    declare_order(&mut app);
    frame::add_systems(&mut app);
    app.add_systems(
        Update,
        visibility::hide_beyond_fog.in_set(Step::C18ShipVisuals),
    );
    app
}

fn insert_core_resources(app: &mut App, backend: Backend) {
    app.insert_resource(ActiveBackend(backend))
        .init_resource::<Mission>()
        .init_resource::<CoreParts>()
        .init_resource::<frame::FrameLog>()
        .insert_resource(frame::FrameTiming::default())
        .insert_resource(CurrentClock(MissionClock::stopped()))
        .insert_resource(Outbox(default_sink()))
        // 物理の積分も任務の時計に従う。止まっている間の時間の倍率は F2 が 0 にする。
        .insert_resource(TimestepMode::Variable {
            max_dt: physics_timestep_cap().get(),
            time_scale: 1.0,
            substeps: 1,
        });
}

/// ウィンドウ・描画・物理エンジンを持たない、1 フレームの F1〜F6 だけのアプリ。結合試験が使う。
/// 出撃から探知・追跡までの流れは、描画なしで確かめられる。
#[cfg(feature = "test-support")]
pub fn build_headless_app(backend: Backend) -> App {
    let mut app: App = App::new();
    app.add_plugins(MinimalPlugins);
    insert_core_resources(&mut app, backend);
    app.add_plugins(BridgePlugin);
    declare_order(&mut app);
    frame::add_systems(&mut app);
    app
}

/// ウィンドウ・描画・時間の基本の部品を足す。エンジンの時間の上限は、物理と同じ値にそろえる。
fn add_engine(app: &mut App) {
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "SILENT FLEET".into(),
            canvas: Some("#bevy-canvas".into()),
            fit_canvas_to_parent: true,
            // Tab などの既定動作を止めると、HTML のボタンと欄に Tab が届かない。ゲームのキーは web 側の keydown で受ける
            prevent_default_event_handling: false,
            ..default()
        }),
        ..default()
    }))
    .add_plugins(ContourMaterialPlugin);
    app.world_mut()
        .resource_mut::<Time<Virtual>>()
        .set_max_delta(Duration::from_secs_f32(max_frame_delta().get()));
}

/// 描画の方式がブラウザで使えるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsAvailability {
    Available,
    Unavailable,
}

/// 終了コード。エンジンは理由を文字列で返さないので、起動の途中で失敗を見つけた系が、この値で種別を伝える。
pub const EXIT_PIPELINE_FAILED: NonZeroU8 = NonZeroU8::new(3).unwrap();
pub const EXIT_INVALID_GEOMETRY: NonZeroU8 = NonZeroU8::new(4).unwrap();

/// 描画の方式の確かめた結果ごとの、起動の結果（宣言順の添字で引く。使えるなら成功）。
const GRAPHICS_RESULTS: [Result<(), StartupError>; 2] =
    [Ok(()), Err(StartupError::NoGraphicsBackend)];

/// 起動の前に、描画の方式が使えるかを確かめた結果を、失敗の種別にする。
pub fn check_graphics(availability: GraphicsAvailability) -> Result<(), StartupError> {
    GRAPHICS_RESULTS[availability as usize]
}

/// 終了の理由と、起動の結果の組（値どうしが等しいかで引く）。種別を区別できない終了コードは、下の既定に落とす。
const STARTUP_RESULTS: [(AppExit, Result<(), StartupError>); 3] = [
    (AppExit::Success, Ok(())),
    (
        AppExit::Error(EXIT_PIPELINE_FAILED),
        Err(StartupError::PipelineFailed),
    ),
    (
        AppExit::Error(EXIT_INVALID_GEOMETRY),
        Err(StartupError::InvalidGeometry),
    ),
];

/// エンジンの終了を失敗の種別にする。種別を区別できない終了コードは、デバイスの作成の失敗にする
/// （利用者へ出す文言はどの種別でも同じ「エンジンの起動に失敗しました」で、区別は開発者向けの記録のため）。
pub fn startup_result(exit: &AppExit) -> Result<(), StartupError> {
    STARTUP_RESULTS
        .iter()
        .find(|(known, _)| known == exit)
        .map_or(Err(StartupError::DeviceCreationFailed), |(_, result)| {
            *result
        })
}

#[cfg(target_arch = "wasm32")]
mod probe {
    use wasm_bindgen::prelude::*;

    use crate::units::Enablement;

    #[wasm_bindgen(
        inline_js = "export function sf_has_webgpu() { return typeof navigator !== 'undefined' && !!navigator.gpu; } export function sf_has_webgl2() { try { return !!document.createElement('canvas').getContext('webgl2'); } catch (e) { return false; } }"
    )]
    extern "C" {
        fn sf_has_webgpu() -> bool; // primitive-ok: 外部の API の型（wasm-bindgen の extern 関数 sf_has_webgpu の戻り値）
        fn sf_has_webgl2() -> bool; // primitive-ok: 外部の API の型（wasm-bindgen の extern 関数 sf_has_webgl2 の戻り値）
    }

    /// 描画の方式ごとの機能の確かめ（宣言順の添字で引く。WebGPU が 0、WebGL2 が 1）。
    // primitive-ok: 外部の API の型（wasm-bindgen の extern 関数の戻り値の型）
    const PROBES: [fn() -> bool; 2] = [sf_has_webgpu, sf_has_webgl2];

    /// 機能の有無の列挙ごとの結果（宣言順の添字で引く。有が 0）。
    const AVAILABILITY: [super::GraphicsAvailability; 2] = [
        super::GraphicsAvailability::Available,
        super::GraphicsAvailability::Unavailable,
    ];

    pub fn availability(backend: super::Backend) -> super::GraphicsAvailability {
        // ブラウザから受け取った真偽値は、受け取った直後の 1 か所（E-2）で列挙に変える。
        Enablement::from_optional(Some((PROBES[backend as usize])()))
            .map_or(super::GraphicsAvailability::Unavailable, |enabled| {
                AVAILABILITY[enabled as usize]
            })
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod probe {
    pub fn availability(_backend: super::Backend) -> super::GraphicsAvailability {
        super::GraphicsAvailability::Available
    }
}

/// アプリを実行する。起動の前に描画の方式を確かめ、使えなければ `NoGraphicsBackend`。種別はコンソールにも出す。
pub fn run() -> Result<(), StartupError> {
    let backend: Backend = active_backend();
    check_graphics(probe::availability(backend))
        .inspect_err(|error| error!("startup failed: {error:?}"))?;
    let mut app: App = build_app(backend);
    add_engine(&mut app);
    startup_result(&app.run()).inspect_err(|error| error!("startup failed: {error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(code: NonZeroU8) -> AppExit {
        AppExit::Error(code)
    }

    #[test]
    fn unavailable_graphics_is_no_graphics_backend() {
        assert_eq!(
            check_graphics(GraphicsAvailability::Unavailable),
            Err(StartupError::NoGraphicsBackend)
        );
        assert_eq!(check_graphics(GraphicsAvailability::Available), Ok(()));
    }

    #[test]
    fn exit_codes_map_to_distinct_kinds() {
        assert_eq!(startup_result(&AppExit::Success), Ok(()));
        assert_eq!(
            startup_result(&exit(EXIT_PIPELINE_FAILED)),
            Err(StartupError::PipelineFailed)
        );
        assert_eq!(
            startup_result(&exit(EXIT_INVALID_GEOMETRY)),
            Err(StartupError::InvalidGeometry)
        );
    }

    // AC-branching-02 S-9 SR-022・SR-024: `start`（bridge/wasm.rs）は失敗を `format!("{error:?}")` の名前だけで JS の例外にする。
    // 値を持たない列挙のまま、名前が 4 つの固定の名前のどれかであることを、4 つの値を並べて確かめる（wasm32 でなくても通る）。
    #[test]
    fn startup_error_exception_names_are_the_four_fixed_names() {
        let pairs: [(StartupError, &str); 4] = [
            (StartupError::NoGraphicsBackend, "NoGraphicsBackend"),
            (StartupError::DeviceCreationFailed, "DeviceCreationFailed"),
            (StartupError::PipelineFailed, "PipelineFailed"),
            (StartupError::InvalidGeometry, "InvalidGeometry"),
        ];
        for (error, name) in pairs {
            assert_eq!(format!("{error:?}"), name);
        }
    }

    // AC-branching-02 S-9: 起動の結果として作れる失敗は、上の 4 つだけ（成功・既知の終了コード・未知の終了コード・描画の方式が使えない場合の全部）
    #[test]
    fn every_reachable_startup_failure_is_one_of_the_four_names() {
        let names: [&str; 4] = [
            "NoGraphicsBackend",
            "DeviceCreationFailed",
            "PipelineFailed",
            "InvalidGeometry",
        ];
        let results: [Result<(), StartupError>; 5] = [
            check_graphics(GraphicsAvailability::Unavailable),
            startup_result(&exit(EXIT_PIPELINE_FAILED)),
            startup_result(&exit(EXIT_INVALID_GEOMETRY)),
            startup_result(&exit(NonZeroU8::new(1).expect("0 以外"))),
            startup_result(&exit(NonZeroU8::new(255).expect("0 以外"))),
        ];
        for result in results {
            let error: StartupError = result.expect_err("失敗の入力");
            assert!(names.contains(&format!("{error:?}").as_str()), "{error:?}");
        }
    }

    #[test]
    fn unknown_exit_codes_fall_back_to_device_creation_failed() {
        assert_eq!(
            startup_result(&exit(NonZeroU8::new(1).expect("0 以外"))),
            Err(StartupError::DeviceCreationFailed)
        );
        assert_eq!(
            startup_result(&exit(NonZeroU8::new(200).expect("0 以外"))),
            Err(StartupError::DeviceCreationFailed)
        );
    }
}
