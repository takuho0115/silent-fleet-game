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

pub use commands::{HudItem, RejectKind, Rejection, push_command};
pub use crew::{CrewReport, CrewRole, ReportKind, ReportText};
pub use deliver::{NotificationSink, deliver_all};
pub use dispatch::{DispatchContext, Dispatched, ForwardTally, dispatch, dispatch_with_world_sea};
pub use events::Notification;
pub use publisher::{PublishView, Publisher, own_ship_state};
#[cfg(feature = "test-support")]
pub use testing::Harness;

/// 通知の溜め場を登録する。1 フレームの組み立ては C-19 が行う。
pub struct BridgePlugin;

impl Plugin for BridgePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Publisher>();
    }
}
