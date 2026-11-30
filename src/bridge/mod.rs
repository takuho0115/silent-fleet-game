//! Rust ⇔ JS ブリッジ。契約は docs/bridge-protocol.md。

pub mod commands;
pub mod crew;
pub mod events;
#[cfg(target_arch = "wasm32")]
mod wasm;

use bevy::prelude::*;

use crate::acoustics::noise::radiated_noise;
use crate::submarine::{CurrentOrders, SubStatus};
use crate::units::Seconds;
use events::BridgeEvent;

/// テレメトリを送る間隔（約 5Hz）。
pub const TELEMETRY_INTERVAL_S: Seconds = 0.2;

#[derive(Resource)]
struct TelemetryTimer(Timer);

pub struct BridgePlugin;

impl Plugin for BridgePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(TelemetryTimer(Timer::from_seconds(TELEMETRY_INTERVAL_S, TimerMode::Repeating)))
            .add_systems(Update, send_telemetry);
    }
}

/// イベントを JS へ渡す。JS 側が未定義でも止まらない。
pub fn emit(event: &BridgeEvent) {
    let json: String = event.to_json();
    deliver(event, &json);
}

#[cfg(target_arch = "wasm32")]
fn deliver(_event: &BridgeEvent, json: &str) {
    wasm::call_on_event(json);
}

#[cfg(not(target_arch = "wasm32"))]
fn deliver(event: &BridgeEvent, json: &str) {
    match event {
        BridgeEvent::Telemetry { .. } => trace!("bridge event: {json}"),
        _ => info!("bridge event: {json}"),
    }
}

fn send_telemetry(
    time: Res<Time>,
    mut timer: ResMut<TelemetryTimer>,
    status: Res<SubStatus>,
    orders: Res<CurrentOrders>,
) {
    if !timer.0.tick(time.delta()).just_finished() {
        return;
    }
    let orders = &orders.0;
    emit(&BridgeEvent::Telemetry {
        heading: status.heading_deg,
        depth: status.depth_m,
        speed: status.speed_kt,
        pitch: status.pitch_deg,
        target_heading: orders.heading_deg,
        target_depth: orders.depth_m,
        target_speed: orders.effective_speed_kt(),
        noise: radiated_noise(status.speed_kt, orders.silent),
    });
}
