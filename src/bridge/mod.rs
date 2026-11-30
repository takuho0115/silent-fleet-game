//! Rust ⇔ JS ブリッジ（C-12 下令の受付、C-13 クルー報告、C-14 状況の送出、C-15 wasm 境界）。
//!
//! 契約は `docs/detailed-design/bridge.md`。1 フレームの順序は C-19（core-assembly）が組み立てる。ここが受け持つのは
//! 下令を渡す前半（`dispatch`）、出来事から通知を作る `Publisher`、通知を渡す `deliver`、wasm の入口（`wasm`）。

pub mod commands;
pub mod crew;
pub mod deliver;
pub mod dispatch;
pub mod events;
pub mod publisher;
#[cfg(feature = "test-support")]
pub mod testing;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

use bevy::prelude::*;

pub use commands::{push_command, CommandRejectReason, HudItem};
pub use crew::{CrewReport, CrewRole, ReportKind, ReportText};
pub use deliver::{deliver_all, NotificationSink};
pub use dispatch::{dispatch, dispatch_with_world_sea, DispatchContext, Dispatched, ForwardTally};
pub use events::Notification;
pub use publisher::{own_ship_state, PublishView, Publisher};
#[cfg(feature = "test-support")]
pub use testing::Harness;

/// 通知の溜め場を登録する。1 フレームの組み立ては C-19 が行う。
pub struct BridgePlugin;

impl Plugin for BridgePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Publisher>();
    }
}
