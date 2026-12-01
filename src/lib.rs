//! SILENT FLEET: YAMATO のコア。

#[cfg(all(target_arch = "wasm32", feature = "webgpu", feature = "webgl2"))]
compile_error!("features `webgpu` and `webgl2` are mutually exclusive");
#[cfg(all(
    target_arch = "wasm32",
    not(feature = "webgpu"),
    not(feature = "webgl2")
))]
compile_error!("wasm builds need exactly one of the features `webgpu` or `webgl2`");

pub mod acoustics;
pub mod app;
pub mod bridge;
pub mod camera;
pub mod effects;
pub mod environment;
pub mod mission;
pub mod ocean;
pub mod scenario;
pub mod situation;
pub mod sonar;
pub mod submarine;
pub mod surface_tex;
pub mod terrain;
pub mod units;
pub mod uqc;
pub mod vessels;
pub mod weapons;

pub use app::{
    Backend, StartupError, WASM_OUTPUTS, active_backend, build_app, max_frame_delta,
    physics_step_seconds, physics_timestep_cap, run,
};
#[cfg(feature = "test-support")]
pub use app::{build_headless_app, schedule_order_labels};

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    pub use crate::mission::testing::Harness;
}

// 試験用ハーネスの置き場。他モジュールのハーネスも、ここで `pub use` して束ねる。
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod testing {
    pub use crate::acoustics::testing::*;
    pub use crate::bridge::testing::*;
    pub use crate::ocean::testing::*;
    pub use crate::sonar::testing::*;
    pub use crate::submarine::testing::*;
    pub use crate::vessels::testing::*;
    pub use crate::weapons::testing::*;
}
