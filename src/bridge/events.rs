//! C-14 状況の送出が作る通知（NTF-01〜11）と、その JSON。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.2。JSON の形は契約例（`tests/fixtures/bridge/notifications/`）と同じ。
//! 通知はドメインの型で持ち、JSON にするのは送る直前の `to_json` だけにする。値の型にプリミティブを書かないため。

use serde_json::{Map, Value, json};

use crate::bridge::crew::CrewReport;
use crate::mission::{FailureCause, MissionElapsed, MissionOutcome, MissionState, TransitionCause};
use crate::scenario::{AreaSummary, Figure};
use crate::situation::{SituationLevel, TacticSet};
use crate::sonar::TargetKind;
use crate::submarine::OwnShipState;
use crate::submarine::control::{NavigationMode, OrderRanges};
use crate::units::{
    AreaId, Bearing, Depth, Designation, EstimatedSpeed, FULL_TURN_DEG, Finite, Heading,
    HorizontalOffset, HorizontalPosition, NoiseLevel, ProtocolVersion, Speed, TargetId, Trim,
    WireJson, WireName,
};
use crate::weapons::{DecoyStock, TorpedoStock};

/// プロトコルのバージョン。プロトタイプを 1 とする。
/// 通知を JSON にできなかったことを表す失敗（SE-11）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeFault;

/// 数値を、f32 の最短の十進表記を保った JSON の数値にする（123.4 を 123.4000015… にしない）。
fn number(raw: Finite) -> Value {
    raw.get()
        .to_string()
        .parse::<f64>()
        .ok()
        .and_then(serde_json::Number::from_f64)
        .map_or(Value::Null, Value::Number)
}

fn position_json(east: Finite, north: Finite) -> Value {
    json!({ "eastM": number(east), "northM": number(north) })
}

fn absolute(position: HorizontalPosition) -> Value {
    position_json(position.east(), position.north())
}

fn offset(position: HorizontalOffset) -> Value {
    position_json(position.east(), position.north())
}

/// NTF-02。自艦の位置は絶対の位置で載せる（U-10）。
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryFrame {
    pub heading: Heading,
    pub depth: Depth,
    pub speed: Speed,
    pub pitch: Trim,
    pub target_heading: Heading,
    pub target_depth: Depth,
    /// 操艦に使う目標速力（静粛航行の上限で丸めた後の値）。命令された速力ではない。
    pub target_speed: Speed,
    pub noise: NoiseLevel,
    pub position: HorizontalPosition,
}

impl TelemetryFrame {
    pub fn from_state(state: &OwnShipState) -> TelemetryFrame {
        TelemetryFrame {
            heading: state.heading(),
            depth: state.depth(),
            speed: state.speed(),
            pitch: state.trim(),
            target_heading: state.target_heading(),
            target_depth: state.target_depth(),
            target_speed: state.operating_speed(),
            noise: state.noise(),
            position: state.position().horizontal(),
        }
    }
}

/// 推定の見え方。位置は自艦からの相対位置（RL-03）。まだ無い項目は「なし」。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EstimateNotice {
    pub position: Option<HorizontalOffset>,
    pub course: Option<Heading>,
    pub speed: Option<EstimatedSpeed>,
}

/// NTF-06 の探知中の目標 1 件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactNotice {
    pub id: TargetId,
    pub bearing: Bearing,
    pub kind: TargetKind,
    pub estimate: EstimateNotice,
    pub designated: Designation,
}

/// NTF-06。
#[derive(Debug, Clone, PartialEq)]
pub struct TacticalFrame {
    pub contacts: Vec<ContactNotice>,
    pub torpedo_stock: TorpedoStock,
    pub decoy_stock: DecoyStock,
}

/// NTF-05 の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PingPhase {
    Sent,
    Echo,
}

/// NTF-10。敵艦の発射は載せない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponNotice {
    TorpedoLaunched,
    DecoyDeployed,
    TorpedoHit,
    OwnShipHit,
}

/// NTF-11。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastNotice {
    Started,
    Ended,
    MoraleCollapseStarted,
}

/// NTF-07 の契機。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateTrigger {
    Sortie,
    Retry,
    PauseRequested,
    PauseTabHidden,
    Resume,
    Achieved,
    ShipLost,
    ReturnToSelection,
}

impl StateTrigger {
    pub fn from_cause(cause: TransitionCause) -> StateTrigger {
        match cause {
            TransitionCause::Sortie => StateTrigger::Sortie,
            TransitionCause::Retry => StateTrigger::Retry,
            TransitionCause::Paused(crate::mission::PauseTrigger::Requested) => {
                StateTrigger::PauseRequested
            }
            TransitionCause::Paused(crate::mission::PauseTrigger::TabHidden) => {
                StateTrigger::PauseTabHidden
            }
            TransitionCause::Resumed => StateTrigger::Resume,
            TransitionCause::Achieved => StateTrigger::Achieved,
            TransitionCause::ShipLost => StateTrigger::ShipLost,
            TransitionCause::ReturnToSelect => StateTrigger::ReturnToSelection,
        }
    }

    fn wire_name(self) -> WireName {
        let raw = match self {
            StateTrigger::Sortie => "sortie",
            StateTrigger::Retry => "retry",
            StateTrigger::PauseRequested => "pause_requested",
            StateTrigger::PauseTabHidden => "pause_tab_hidden",
            StateTrigger::Resume => "resume",
            StateTrigger::Achieved => "achieved",
            StateTrigger::ShipLost => "ship_lost",
            StateTrigger::ReturnToSelection => "return_to_selection",
        };
        WireName::new_static(raw)
    }
}

/// NTF-01 の海域 1 件。達成条件の場所は C-02 の図形から作る。
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyArea {
    pub summary: AreaSummary,
    pub figure: Figure,
}

/// 通知 NTF-01〜11 に 1 対 1 に対応する列挙。
#[derive(Debug, Clone, PartialEq)]
pub enum Notification {
    Ready {
        areas: Vec<ReadyArea>,
    },
    Telemetry(TelemetryFrame),
    Mode(NavigationMode),
    Crew {
        report: CrewReport,
        elapsed: MissionElapsed,
    },
    Ping(PingPhase),
    Tactical(TacticalFrame),
    /// `state` が「なし」のときは任務が無い。`area` も「なし」になる。
    MissionState {
        state: Option<MissionState>,
        trigger: StateTrigger,
        elapsed: MissionElapsed,
    },
    MissionResult {
        outcome: MissionOutcome,
        elapsed: MissionElapsed,
        tactics: TacticSet,
    },
    Situation(SituationLevel),
    WeaponEvent(WeaponNotice),
    Broadcast(BroadcastNotice),
}

fn goal_json(figure: Figure) -> Value {
    match figure {
        Figure::BreakthroughLine { from, to } => {
            json!({ "kind": "crossing_line", "from": absolute(from), "to": absolute(to) })
        }
        Figure::EncirclementArea(circle) => json!({
            "kind": "encirclement_exit",
            "center": absolute(circle.center()),
            "radiusM": number(Finite::or_zero(circle.radius().get())),
        }),
        Figure::SurfacingPosition(circle) => json!({
            "kind": "surfacing_point",
            "center": absolute(circle.center()),
            "radiusM": number(Finite::or_zero(circle.radius().get())),
        }),
    }
}

fn limits_json() -> Value {
    let wide: Finite = Finite::new(1.0e9).unwrap_or_else(|_| unreachable!("定数は有限"));
    let narrow: Finite = Finite::new(-1.0e9).unwrap_or_else(|_| unreachable!("定数は有限"));
    json!({
        "heading": { "min": 0, "max": number(Finite::from_const(FULL_TURN_DEG)) },
        "depth": {
            "min": number(Finite::or_zero(OrderRanges::depth(narrow).0.get())),
            "max": number(Finite::or_zero(OrderRanges::depth(wide).0.get())),
        },
        "speed": {
            "min": number(Finite::or_zero(OrderRanges::speed(narrow).0.get())),
            "max": number(Finite::or_zero(OrderRanges::speed(wide).0.get())),
        },
    })
}

fn classification(kind: TargetKind) -> WireName {
    let raw = match kind {
        TargetKind::Unidentified => "unidentified",
        TargetKind::Submarine => "submarine",
        TargetKind::SurfaceShip => "surface_ship",
        TargetKind::MerchantShip => "merchant_ship",
        TargetKind::Iceberg => "iceberg",
    };
    WireName::new_static(raw)
}

fn contact_json(contact: &ContactNotice) -> Value {
    let estimate: &EstimateNotice = &contact.estimate;
    json!({
        "id": contact.id.get(),
        "bearing": number(Finite::or_zero(contact.bearing.get())),
        "classification": classification(contact.kind).as_str(),
        "estimate": {
            "position": estimate.position.map_or(Value::Null, offset),
            "course": estimate.course.map_or(Value::Null, |course| number(Finite::or_zero(course.get()))),
            "speed": estimate.speed.map_or(Value::Null, |speed| number(Finite::or_zero(speed.get()))),
        },
        "designated": contact.designated == Designation::Designated,
    })
}

fn state_wire(state: &Option<MissionState>) -> Value {
    match state {
        None => Value::Null,
        Some(MissionState::Running { .. }) => json!("in_progress"),
        Some(MissionState::Paused { .. }) => json!("paused"),
        Some(MissionState::Ended { .. }) => json!("ended"),
    }
}

fn area_wire(state: &Option<MissionState>) -> Value {
    state.as_ref().map_or(Value::Null, |state| {
        let area: &AreaId = state.area();
        json!(area.as_str())
    })
}

fn result_wire(outcome: MissionOutcome) -> (Value, Value) {
    match outcome {
        MissionOutcome::Success => (json!("success"), Value::Null),
        MissionOutcome::Failure { cause } => {
            let name: WireName = WireName::new_static(match cause {
                FailureCause::EnemyTorpedo => "enemy_torpedo",
                FailureCause::EnemyCollision => "enemy_collision",
                FailureCause::SeabedCollision => "seabed_collision",
            });
            (json!("failure"), json!(name.as_str()))
        }
    }
}

impl Notification {
    /// NTF-01 を C-02 の海域の一覧から作る。定義を引けない海域は載せない（SE-11）。
    pub fn ready_from_scenario() -> Notification {
        let areas: Vec<ReadyArea> = crate::scenario::list()
            .into_iter()
            .filter_map(|summary| {
                let figure: Figure = crate::scenario::lookup(summary.id())?.achievement_figure();
                Some(ReadyArea { summary, figure })
            })
            .collect();
        Notification::Ready { areas }
    }

    /// 通知の `type` の値。
    pub fn type_name(&self) -> WireName {
        let raw = match self {
            Notification::Ready { .. } => "ready",
            Notification::Telemetry(_) => "telemetry",
            Notification::Mode(_) => "mode",
            Notification::Crew { .. } => "crew",
            Notification::Ping(_) => "ping",
            Notification::Tactical(_) => "tactical",
            Notification::MissionState { .. } => "mission_state",
            Notification::MissionResult { .. } => "mission_result",
            Notification::Situation(_) => "situation",
            Notification::WeaponEvent(_) => "weapon_event",
            Notification::Broadcast(_) => "broadcast",
        };
        WireName::new_static(raw)
    }

    pub fn to_value(&self) -> Value {
        let mut body: Value = match self {
            Notification::Ready { areas } => json!({
                "protocolVersion": ProtocolVersion::CURRENT.get(),
                "limits": limits_json(),
                "areas": areas.iter().map(|area| json!({
                    "id": area.summary.id().as_str(),
                    "name": area.summary.name().as_str(),
                    "objective": area.summary.objective().as_str(),
                    "goal": goal_json(area.figure),
                })).collect::<Vec<Value>>(),
            }),
            Notification::Telemetry(frame) => json!({
                "heading": number(Finite::or_zero(frame.heading.get())),
                "depth": number(Finite::or_zero(frame.depth.get())),
                "speed": number(Finite::or_zero(frame.speed.get())),
                "pitch": number(Finite::or_zero(frame.pitch.get())),
                "targetHeading": number(Finite::or_zero(frame.target_heading.get())),
                "targetDepth": number(Finite::or_zero(frame.target_depth.get())),
                "targetSpeed": number(Finite::or_zero(frame.target_speed.get())),
                "noise": number(Finite::or_zero(frame.noise.get())),
                "position": absolute(frame.position),
            }),
            Notification::Mode(mode) => json!({
                "mode": match mode { NavigationMode::Normal => "normal", NavigationMode::Silent => "silent" },
            }),
            Notification::Crew { report, elapsed } => json!({
                "role": report.role().wire_name().as_str(),
                "kind": report.kind().wire_name().as_str(),
                "text": report.report_text().as_str(),
                "elapsedSeconds": elapsed.as_secs(),
            }),
            Notification::Ping(phase) => json!({
                "phase": match phase { PingPhase::Sent => "sent", PingPhase::Echo => "echo" },
            }),
            Notification::Tactical(frame) => json!({
                "contacts": frame.contacts.iter().map(contact_json).collect::<Vec<Value>>(),
                "torpedoStock": frame.torpedo_stock.get(),
                "decoyStock": frame.decoy_stock.get(),
            }),
            Notification::MissionState {
                state,
                trigger,
                elapsed,
            } => json!({
                "state": state_wire(state),
                "areaId": area_wire(state),
                "trigger": trigger.wire_name().as_str(),
                "elapsedSeconds": elapsed.as_secs(),
            }),
            Notification::MissionResult {
                outcome,
                elapsed,
                tactics,
            } => {
                let (name, cause): (Value, Value) = result_wire(*outcome);
                json!({
                    "outcome": name,
                    "elapsedSeconds": elapsed.as_secs(),
                    "tacticsUsed": tactics.as_vec().into_iter().map(|kind| kind.wire_name()).collect::<Vec<_>>(),
                    "failureCause": cause,
                })
            }
            Notification::Situation(level) => json!({
                "level": match level {
                    SituationLevel::Calm => "calm",
                    SituationLevel::Detected => "detected",
                    SituationLevel::Engaged => "engaged",
                },
            }),
            Notification::WeaponEvent(event) => json!({
                "event": match event {
                    WeaponNotice::TorpedoLaunched => "torpedo_launched",
                    WeaponNotice::DecoyDeployed => "decoy_deployed",
                    WeaponNotice::TorpedoHit => "torpedo_hit",
                    WeaponNotice::OwnShipHit => "own_ship_hit",
                },
            }),
            Notification::Broadcast(state) => json!({
                "state": match state {
                    BroadcastNotice::Started => "started",
                    BroadcastNotice::Ended => "ended",
                    BroadcastNotice::MoraleCollapseStarted => "morale_collapse_started",
                },
            }),
        };
        if let Value::Object(fields) = &mut body {
            let mut tagged = Map::new();
            tagged.insert(String::from("type"), json!(self.type_name().as_str()));
            tagged.append(fields);
            return Value::Object(tagged);
        }
        body
    }

    pub fn to_json(&self) -> Result<WireJson, EncodeFault> {
        serde_json::to_string(&self.to_value())
            .map(WireJson::new)
            .map_err(|_| EncodeFault)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::crew;
    use serde_json::json;

    #[test]
    fn crew_notification_matches_the_contract_example() {
        let notification: Notification = Notification::Crew {
            report: crew::acknowledge_silent(NavigationMode::Silent),
            elapsed: MissionElapsed::from_secs(95.4),
        };
        assert_eq!(
            notification.to_value(),
            json!({ "type": "crew", "role": "xo", "kind": "ack_silent_on", "text": "静粛航行に移行します", "elapsedSeconds": 95.4 })
        );
    }

    #[test]
    fn mission_state_without_a_mission_keeps_null_keys() {
        let notification: Notification = Notification::MissionState {
            state: None,
            trigger: StateTrigger::ReturnToSelection,
            elapsed: MissionElapsed::ZERO,
        };
        let value: Value = notification.to_value();
        assert_eq!(value["state"], Value::Null);
        assert_eq!(value["areaId"], Value::Null);
        assert_eq!(value["trigger"], "return_to_selection");
    }

    #[test]
    fn ready_lists_three_areas_with_their_goal_shapes() {
        let value: Value = Notification::ready_from_scenario().to_value();
        let kinds = value["areas"]
            .as_array()
            .map(|areas| {
                areas
                    .iter()
                    .filter_map(|area| area["goal"]["kind"].as_str())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        assert_eq!(
            kinds,
            vec!["crossing_line", "encirclement_exit", "surfacing_point"]
        );
        assert_eq!(value["limits"]["depth"]["max"], 600.0);
    }
}
