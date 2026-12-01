// 確定版（tests, core-assembly 担当）。build_app・StartupError・Backend は詳細設計 rendering.md 3.4 の名前。
// max_frame_delta・physics_step_seconds・physics_timestep_cap・WASM_OUTPUTS・
// schedule_order_labels・active_backend は設計が名前を決めていない。このテストが決めた仕様として
// implement が lib.rs に置く（schedule_order_labels は feature `test-support`）。
// エンジンの生の差は FrameDeltaSeconds::from_engine（units.rs）が受ける。順序の印は app::Step の列挙。
// 出典: rendering.md 3.4.2〜3.4.5、requirements.md AC-102・AC-104・AC-099・AC-100・FR-035・要件 8.2、
//       conceptual-model.md INV-14（一時停止中は位置と探知が変わらない）。
// 2 つのビルドの違いは Cargo の feature で決まるため、feature ごとに cfg で分けて書く。

#[cfg(any(feature = "webgpu", feature = "webgl2"))]
use silent_fleet::active_backend;
use silent_fleet::app::Step;
use silent_fleet::units::{Finite, FrameDeltaSeconds, MissionClock, RelativePath};
use silent_fleet::{
    Backend, StartupError, WASM_OUTPUTS, build_app, max_frame_delta, physics_step_seconds,
    physics_timestep_cap, schedule_order_labels,
};

fn fds(v: f32) -> FrameDeltaSeconds {
    FrameDeltaSeconds::new(Finite::new(v).expect("有限")).expect("0〜1 秒")
}

// ---------------------------------------------------------------------------
// F1: 実時間の差の上限（要件 8.2。1 フレームで進める時間は最大 1 秒）
// FrameDeltaSeconds::from_engine は、エンジンの生の差（f32。負・非有限もありうる）を FrameDeltaSeconds にする。
// 引数が生の f32 なのは、エンジンの境界で型が決まるため（primitive-ok の対象）。
// ---------------------------------------------------------------------------

// 要件 8.2 境界: 1 秒ちょうどは 1 秒、超えた分は 1 秒に丸まる
#[test]
fn real_delta_is_capped_at_one_second() {
    assert_eq!(FrameDeltaSeconds::from_engine(1.0).get(), 1.0);
    assert_eq!(FrameDeltaSeconds::from_engine(1.0001).get(), 1.0);
    assert_eq!(
        FrameDeltaSeconds::from_engine(30.0).get(),
        1.0,
        "タブが隠れて戻った最初のフレーム"
    );
}

// 要件 8.2 通常: 上限より小さい差はそのまま。境界 0 もそのまま
#[test]
fn real_delta_below_cap_is_kept() {
    assert!((FrameDeltaSeconds::from_engine(0.016).get() - 0.016).abs() < 1e-6);
    assert_eq!(FrameDeltaSeconds::from_engine(0.0).get(), 0.0);
}

// 設計 3.4.5 異常系（SE-11）: 負の差は 0 として扱う
#[test]
fn negative_real_delta_becomes_zero() {
    assert_eq!(FrameDeltaSeconds::from_engine(-0.5).get(), 0.0);
}

// 設計 3.4.5 異常系（SE-11）: 有限でない差は 0 として扱う（上限では丸めない）
#[test]
fn non_finite_real_delta_becomes_zero() {
    assert_eq!(FrameDeltaSeconds::from_engine(f32::NAN).get(), 0.0);
    assert_eq!(FrameDeltaSeconds::from_engine(f32::INFINITY).get(), 0.0);
    assert_eq!(FrameDeltaSeconds::from_engine(f32::NEG_INFINITY).get(), 0.0);
}

// 設計 3.4.2: エンジンの時間の上限と物理の 1 回の上限は、同じ 1 秒にそろえる
#[test]
fn engine_and_physics_caps_are_equal_one_second() {
    assert_eq!(max_frame_delta().get(), 1.0);
    assert_eq!(physics_timestep_cap().get(), 1.0);
    assert_eq!(max_frame_delta(), physics_timestep_cap());
}

// ---------------------------------------------------------------------------
// F2/F3: 物理へ渡す時間（AC-102・AC-104・INV-14）
// ---------------------------------------------------------------------------

// AC-102: 任務の時計が止まっている間、物理へ渡す時間は 0
#[test]
fn physics_gets_zero_while_mission_clock_is_stopped() {
    assert_eq!(physics_step_seconds(MissionClock::stopped()).get(), 0.0);
}

// AC-104: タブが隠れて戻った最初のフレーム（実時間は 30 秒進んだが、一時停止の要求が先に効き、時計は止まる）も物理は 0
#[test]
fn physics_gets_zero_when_tab_was_hidden() {
    let _real = FrameDeltaSeconds::from_engine(30.0); // 実時間の差は上限の 1 秒に丸まるが、時計が止まっていれば使わない
    assert_eq!(physics_step_seconds(MissionClock::stopped()).get(), 0.0);
}

// AC-102 / 要件 8.2: 任務の時計が進むフレームでは、時計の差をそのまま渡す
#[test]
fn physics_gets_clock_delta_while_running() {
    let t = physics_step_seconds(MissionClock::with_delta(fds(0.016)));
    assert!((t.get() - 0.016).abs() < 1e-6);
}

// 設計 3.4.5 境界: 進むフレームの差が上限ちょうど（1 秒）のとき、物理の 1 回は 1 秒
#[test]
fn physics_step_at_one_second_cap_while_running() {
    let t = physics_step_seconds(MissionClock::with_delta(FrameDeltaSeconds::from_engine(
        5.0,
    )));
    assert_eq!(t.get(), 1.0);
}

// 境界: 進むフレームで差が 0 のとき、物理へ渡す時間は 0
#[test]
fn physics_step_zero_delta_while_running_is_zero() {
    assert_eq!(
        physics_step_seconds(MissionClock::with_delta(fds(0.0))).get(),
        0.0
    );
}

// INV-14 / AC-102: 止まっているフレームは何回続けても 0（時計の状態だけで決まる）
#[test]
fn physics_stays_zero_over_many_stopped_frames() {
    for _ in 0..1000 {
        assert_eq!(physics_step_seconds(MissionClock::stopped()).get(), 0.0);
    }
}

// ---------------------------------------------------------------------------
// F1 の順序（FR-035・設計 3.4.5「一時停止と描画の重なり」）
// ---------------------------------------------------------------------------

// FR-035 / 設計 3.4.2: 一時停止の適用（F1）が、時計の決定（F2）より先、F2 が F3 より先、F3 が F7 より先
#[test]
fn pause_is_applied_before_clock_decision_before_simulation() {
    let app = build_app(Backend::WebGl2);
    let order = schedule_order_labels(&app);
    let pos = |step: Step| {
        order
            .iter()
            .position(|s| *s == step)
            .expect("順序に載っている段")
    };
    assert!(pos(Step::F1ApplyCommands) < pos(Step::F2DecideClock));
    assert!(pos(Step::F2DecideClock) < pos(Step::F3Simulation));
    assert!(pos(Step::F3Simulation) < pos(Step::F4Situation));
    assert!(pos(Step::F4Situation) < pos(Step::F5Judge));
    assert!(pos(Step::F5Judge) < pos(Step::F6Report));
    assert!(pos(Step::F6Report) < pos(Step::F7RenderPrep));
}

// 設計 3.4.2 F3: シミュレーションの中の順序は C-03 → C-04 → C-05 → C-07 → C-08 → C-09 → C-06
#[test]
fn simulation_runs_in_design_order() {
    let order = schedule_order_labels(&build_app(Backend::WebGl2));
    let pos = |step: Step| {
        order
            .iter()
            .position(|s| *s == step)
            .expect("順序に載っている段")
    };
    let chain = [
        Step::C03Ocean,
        Step::C04Acoustics,
        Step::C05OwnShip,
        Step::C07Sonar,
        Step::C08Weapons,
        Step::C09Uqc,
        Step::C06Vessels,
    ];
    for pair in chain.windows(2) {
        assert!(
            pos(pair[0]) < pos(pair[1]),
            "{:?} は {:?} より先",
            pair[0],
            pair[1]
        );
    }
}

// 設計 3.4.2 F7: 描画の準備の中の順序は C-18 → C-17 → C-16
#[test]
fn render_prep_runs_ship_then_camera_then_water() {
    let app = build_app(Backend::WebGl2);
    let order = schedule_order_labels(&app);
    let pos = |step: Step| {
        order
            .iter()
            .position(|s| *s == step)
            .expect("順序に載っている段")
    };
    assert!(pos(Step::C18ShipVisuals) < pos(Step::C17Camera));
    assert!(pos(Step::C17Camera) < pos(Step::C16Water));
}

// 設計 3.4.2 F7: 描画の準備は物理を進めない（F7 の中に積分の系が無い）
#[test]
fn render_prep_does_not_integrate_physics() {
    let order = schedule_order_labels(&build_app(Backend::WebGl2));
    // F7 以降に並ぶのは、描画の準備の 3 つだけ（F3 のシミュレーションの段は 1 つも入らない）
    let f7: Vec<Step> = order
        .iter()
        .copied()
        .skip_while(|s| *s != Step::F7RenderPrep)
        .collect();
    assert_eq!(
        f7,
        vec![
            Step::F7RenderPrep,
            Step::C18ShipVisuals,
            Step::C17Camera,
            Step::C16Water
        ]
    );
}

// ---------------------------------------------------------------------------
// 2 つのビルド（AC-099・AC-100・設計 3.4.3）
// ---------------------------------------------------------------------------

// 設計 3.4.3: 出力先は 4 つのファイル（2 つのディレクトリで名前を同じにする）
#[test]
fn wasm_outputs_use_same_names_in_two_dirs() {
    assert!(WASM_OUTPUTS.contains(&RelativePath::new("web/wasm/webgpu/silent_fleet.js")));
    assert!(WASM_OUTPUTS.contains(&RelativePath::new("web/wasm/webgpu/silent_fleet_bg.wasm")));
    assert!(WASM_OUTPUTS.contains(&RelativePath::new("web/wasm/webgl2/silent_fleet.js")));
    assert!(WASM_OUTPUTS.contains(&RelativePath::new("web/wasm/webgl2/silent_fleet_bg.wasm")));
    assert_eq!(WASM_OUTPUTS.len(), 4);
}

// AC-099: WebGPU のビルドでは WebGPU を選ぶ
#[cfg(feature = "webgpu")]
#[test]
fn webgpu_build_selects_webgpu_backend() {
    assert_eq!(active_backend(), Backend::WebGpu);
}

// AC-100: WebGL2 のビルドでは WebGL2 を選ぶ
#[cfg(feature = "webgl2")]
#[test]
fn webgl2_build_selects_webgl2_backend() {
    assert_eq!(active_backend(), Backend::WebGl2);
}

// AC-100 / 設計 3.1.3: WebGL2 のビルドに被写界深度は含まれない（コンパイル時に外す）。feature `dof` は WebGPU だけ
#[cfg(not(feature = "webgpu"))]
#[test]
fn webgl2_build_has_no_depth_of_field_feature() {
    // feature は定数なので、コンパイル時に確かめる
    const _: () = assert!(!cfg!(feature = "dof"), "被写界深度は WebGPU だけ");
}

// AC-099: WebGPU のビルドでは被写界深度（feature `dof`）が有効
#[cfg(feature = "webgpu")]
#[test]
fn webgpu_build_has_depth_of_field_feature() {
    // feature は定数なので、コンパイル時に確かめる
    const _: () = assert!(cfg!(feature = "dof"));
}

// 設計 3.4.3: release は panic = "abort"（RL-09 の前提）
#[test]
fn release_profile_aborts_on_panic() {
    let cargo = include_str!("../Cargo.toml");
    assert!(cargo.contains("panic = \"abort\""));
}

// 設計 3.4.3: 2 つの描画の機能は、どちらか 1 つだけ。Cargo.toml が両方を既定にしていない
#[test]
fn default_features_do_not_enable_both_backends() {
    let cargo = include_str!("../Cargo.toml");
    let default_line = cargo
        .lines()
        .find(|l| l.trim_start().starts_with("default"));
    if let Some(line) = default_line {
        assert!(
            !(line.contains("webgpu") && line.contains("webgl2")),
            "{line}"
        );
    }
}

// ---------------------------------------------------------------------------
// 起動の失敗（設計 3.4.4）
// ---------------------------------------------------------------------------

// 設計 3.4.4: 起動の失敗の種類は 4 つ。match が網羅的で、種類が増減するとコンパイルが通らない
#[test]
fn startup_error_has_exactly_four_kinds() {
    let all = [
        StartupError::NoGraphicsBackend,
        StartupError::DeviceCreationFailed,
        StartupError::PipelineFailed,
        StartupError::InvalidGeometry,
    ];
    for e in all {
        let index = match e {
            StartupError::NoGraphicsBackend => 0,
            StartupError::DeviceCreationFailed => 1,
            StartupError::PipelineFailed => 2,
            StartupError::InvalidGeometry => 3,
        };
        assert!(index < 4);
    }
}

// 設計 3.4.4: メッセージの文字列を持たない。表示（Debug）に利用者の環境の情報を入れない
#[test]
fn startup_error_text_carries_no_environment_details() {
    for e in [
        StartupError::NoGraphicsBackend,
        StartupError::DeviceCreationFailed,
        StartupError::PipelineFailed,
        StartupError::InvalidGeometry,
    ] {
        let text = format!("{e:?}");
        assert!(!text.contains('/'), "パスを含めない");
        assert!(!text.contains("Mozilla"), "ブラウザの識別情報を含めない");
    }
}

// ---------------------------------------------------------------------------
// テストを置かなかったもの
// ---------------------------------------------------------------------------
// - run() が NoGraphicsBackend を返すこと・コンテキストの喪失（U-R7）・物理の世界を 1 フレーム進めて位置と速度が
//   変わらないこと（INV-14 の積分側）: GPU・ブラウザ・物理の世界が要る。統合（ブラウザ）の確認に回す
// - 2 つの feature を同時に有効にした、またはどちらも無効のときのコンパイル失敗: cargo のビルド失敗で、単体テストでは書けない
// - release で `dev` が有効になっていないことの検査: scripts/build-wasm.sh の検査（設計 3.4.3）
