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

/// このビルドの描画方式。
pub fn active_backend() -> Backend {
    if cfg!(feature = "webgpu") {
        Backend::WebGpu
    } else {
        Backend::WebGl2
    }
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
    match clock {
        MissionClock::Running(delta) => delta,
        MissionClock::Stopped => FrameDeltaSeconds::ZERO,
    }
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

/// F1〜F6（`PreUpdate`）。F7 は `Update` で、`PreUpdate` の後に動く。
const SIMULATION_STAGES: [Step; 6] = [
    Step::F1ApplyCommands,
    Step::F2DecideClock,
    Step::F3Simulation,
    Step::F4Situation,
    Step::F5Judge,
    Step::F6Report,
];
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
    for stage in SIMULATION_STAGES {
        match previous {
            Some(before) => app.configure_sets(PreUpdate, stage.after(before)),
            None => app.configure_sets(PreUpdate, stage),
        };
        previous = Some(stage);
    }
    for stage in SIMULATION_STAGES {
        order.push(stage);
        if stage == Step::F3Simulation {
            let mut before: Option<Step> = None;
            for step in SIMULATION_STEPS {
                match before {
                    Some(prior) => {
                        app.configure_sets(PreUpdate, step.in_set(Step::F3Simulation).after(prior))
                    }
                    None => app.configure_sets(PreUpdate, step.in_set(Step::F3Simulation)),
                };
                order.push(step);
                before = Some(step);
            }
        }
    }
    app.configure_sets(Update, Step::F7RenderPrep);
    order.push(Step::F7RenderPrep);
    let mut before: Option<Step> = None;
    for step in RENDER_PREP_STEPS {
        match before {
            Some(prior) => app.configure_sets(Update, step.in_set(Step::F7RenderPrep).after(prior)),
            None => app.configure_sets(Update, step.in_set(Step::F7RenderPrep)),
        };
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
        .insert_resource(CurrentClock(MissionClock::Stopped))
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
pub const EXIT_PIPELINE_FAILED: NonZeroU8 = match NonZeroU8::new(3) {
    Some(code) => code,
    None => panic!("終了コードは 0 以外"),
};
pub const EXIT_INVALID_GEOMETRY: NonZeroU8 = match NonZeroU8::new(4) {
    Some(code) => code,
    None => panic!("終了コードは 0 以外"),
};

/// 起動の前に、描画の方式が使えるかを確かめた結果を、失敗の種別にする。
pub fn check_graphics(availability: GraphicsAvailability) -> Result<(), StartupError> {
    match availability {
        GraphicsAvailability::Available => Ok(()),
        GraphicsAvailability::Unavailable => Err(StartupError::NoGraphicsBackend),
    }
}

/// エンジンの終了を失敗の種別にする。種別を区別できない終了コードは、デバイスの作成の失敗にする
/// （利用者へ出す文言はどの種別でも同じ「エンジンの起動に失敗しました」で、区別は開発者向けの記録のため）。
pub fn startup_result(exit: &AppExit) -> Result<(), StartupError> {
    match exit {
        AppExit::Success => Ok(()),
        AppExit::Error(code) if *code == EXIT_PIPELINE_FAILED => Err(StartupError::PipelineFailed),
        AppExit::Error(code) if *code == EXIT_INVALID_GEOMETRY => {
            Err(StartupError::InvalidGeometry)
        }
        AppExit::Error(_) => Err(StartupError::DeviceCreationFailed),
    }
}

#[cfg(target_arch = "wasm32")]
mod probe {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(
        inline_js = "export function sf_has_webgpu() { return typeof navigator !== 'undefined' && !!navigator.gpu; } export function sf_has_webgl2() { try { return !!document.createElement('canvas').getContext('webgl2'); } catch (e) { return false; } }"
    )]
    extern "C" {
        fn sf_has_webgpu() -> bool; // primitive-ok: 外部の API の型（wasm-bindgen の extern 関数 sf_has_webgpu の戻り値）
        fn sf_has_webgl2() -> bool; // primitive-ok: 外部の API の型（wasm-bindgen の extern 関数 sf_has_webgl2 の戻り値）
    }

    pub fn availability(backend: super::Backend) -> super::GraphicsAvailability {
        match backend {
            super::Backend::WebGpu if sf_has_webgpu() => super::GraphicsAvailability::Available,
            super::Backend::WebGl2 if sf_has_webgl2() => super::GraphicsAvailability::Available,
            _ => super::GraphicsAvailability::Unavailable,
        }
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
    if let Err(error) = check_graphics(probe::availability(backend)) {
        error!("startup failed: {error:?}");
        return Err(error);
    }
    let mut app: App = build_app(backend);
    add_engine(&mut app);
    let result: Result<(), StartupError> = startup_result(&app.run());
    if let Err(error) = result {
        error!("startup failed: {error:?}");
    }
    result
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
