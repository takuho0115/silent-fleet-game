//! Rust → JS のイベント。JSON の形は docs/bridge-protocol.md に合わせる。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NavMode {
    Normal,
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CrewRole {
    Helm,
    Sonar,
    Weapons,
    Xo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum BridgeEvent {
    Mode { mode: NavMode },
    Ping,
    Telemetry {
        heading: f32,
        depth: f32,
        speed: f32,
        pitch: f32,
        target_heading: f32,
        target_depth: f32,
        target_speed: f32,
        noise: f32,
    },
    Crew { role: CrewRole, text: String },
}

impl BridgeEvent {
    pub fn crew(role: CrewRole, text: impl Into<String>) -> Self {
        Self::Crew { role, text: text.into() }
    }

    pub fn to_json(&self) -> String {
        // 数値と文字列だけの構造体なので、直列化は失敗しない。
        serde_json::to_string(self).unwrap_or_else(|_| String::from("{}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn parse(event: &BridgeEvent) -> Value {
        serde_json::from_str(&event.to_json()).expect("valid json")
    }

    #[test]
    fn mode_event_shape() {
        assert_eq!(parse(&BridgeEvent::Mode { mode: NavMode::Silent }), json!({"type": "mode", "mode": "silent"}));
        assert_eq!(parse(&BridgeEvent::Mode { mode: NavMode::Normal }), json!({"type": "mode", "mode": "normal"}));
    }

    #[test]
    fn ping_event_shape() {
        assert_eq!(parse(&BridgeEvent::Ping), json!({"type": "ping"}));
    }

    #[test]
    fn telemetry_uses_camel_case_keys() {
        let event: BridgeEvent = BridgeEvent::Telemetry {
            heading: 123.5,
            depth: 87.0,
            speed: 12.5,
            pitch: -3.25,
            target_heading: 130.0,
            target_depth: 100.0,
            target_speed: 15.0,
            noise: 0.5,
        };
        assert_eq!(
            parse(&event),
            json!({
                "type": "telemetry", "heading": 123.5, "depth": 87.0, "speed": 12.5, "pitch": -3.25,
                "targetHeading": 130.0, "targetDepth": 100.0, "targetSpeed": 15.0, "noise": 0.5
            })
        );
    }

    #[test]
    fn crew_event_shape() {
        assert_eq!(
            parse(&BridgeEvent::crew(CrewRole::Helm, "面舵、針路 130 ヨーソロー")),
            json!({"type": "crew", "role": "helm", "text": "面舵、針路 130 ヨーソロー"})
        );
    }
}
