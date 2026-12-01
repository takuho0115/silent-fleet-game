//! C-14 状況の送出が作る通知（NTF-01〜11）と、その JSON。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.2。JSON の形は契約例（`tests/fixtures/bridge/notifications/`）と同じ。
//! 通知は通知ごとの型で持ち、JSON にするのは送る直前の `to_json` だけにする。値の型にプリミティブを書かないため。

use std::any::Any;
use std::fmt::Debug;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::bridge::crew::CrewReport;
use crate::mission::{MissionElapsed, MissionOutcome, PhaseKind, TransitionCause};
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
pub(crate) fn number(raw: Finite) -> Value {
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

pub(crate) fn absolute(position: HorizontalPosition) -> Value {
    position_json(position.east(), position.north())
}

fn offset(position: HorizontalOffset) -> Value {
    position_json(position.east(), position.north())
}

/// 通知 NTF-01〜11 の共通の trait。通知ごとの型が、`type` の名前と項目を持つ。
pub trait Notification: Debug + Any + Send + Sync {
    /// 通知の `type` の名前（通知ごとに 1 つ）。
    fn type_name(&self) -> WireName;
    /// `type` を除いた項目の JSON（オブジェクト）。
    fn fields(&self) -> Value;
}

impl dyn Notification {
    /// 通知の型を取り出す（送出の確認と試験に使う）。別の型なら `None`。
    pub fn downcast_ref<T: Notification>(&self) -> Option<&T> {
        (self as &dyn Any).downcast_ref::<T>()
    }

    /// 通知の JSON。`type` を先頭に置く。
    pub fn to_value(&self) -> Value {
        let mut tagged = Map::new();
        tagged.insert(String::from("type"), json!(self.type_name().as_str()));
        tagged.extend(self.fields().as_object().cloned().unwrap_or_default());
        Value::Object(tagged)
    }

    pub fn to_json(&self) -> Result<WireJson, EncodeFault> {
        serde_json::to_string(&self.to_value())
            .map(WireJson::new)
            .map_err(|_| EncodeFault)
    }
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

impl Notification for TelemetryFrame {
    fn type_name(&self) -> WireName {
        WireName::new_static("telemetry")
    }

    fn fields(&self) -> Value {
        json!({
            "heading": number(Finite::or_zero(self.heading.get())),
            "depth": number(Finite::or_zero(self.depth.get())),
            "speed": number(Finite::or_zero(self.speed.get())),
            "pitch": number(Finite::or_zero(self.pitch.get())),
            "targetHeading": number(Finite::or_zero(self.target_heading.get())),
            "targetDepth": number(Finite::or_zero(self.target_depth.get())),
            "targetSpeed": number(Finite::or_zero(self.target_speed.get())),
            "noise": number(Finite::or_zero(self.noise.get())),
            "position": absolute(self.position),
        })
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

impl Notification for TacticalFrame {
    fn type_name(&self) -> WireName {
        WireName::new_static("tactical")
    }

    fn fields(&self) -> Value {
        json!({
            "contacts": self.contacts.iter().map(contact_json).collect::<Vec<Value>>(),
            "torpedoStock": self.torpedo_stock.get(),
            "decoyStock": self.decoy_stock.get(),
        })
    }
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

impl BroadcastNotice {
    /// NTF-11 の `state` の名前。添字は宣言順（BR-01）。
    const NAMES: [WireName; 3] = [
        WireName::new_static("started"),
        WireName::new_static("ended"),
        WireName::new_static("morale_collapse_started"),
    ];

    fn wire_name(self) -> WireName {
        Self::NAMES[self as usize].clone()
    }
}

impl WeaponNotice {
    /// NTF-10 の `event` の名前。添字は宣言順（BR-01）。
    const NAMES: [WireName; 4] = [
        WireName::new_static("torpedo_launched"),
        WireName::new_static("decoy_deployed"),
        WireName::new_static("torpedo_hit"),
        WireName::new_static("own_ship_hit"),
    ];

    fn wire_name(self) -> WireName {
        Self::NAMES[self as usize].clone()
    }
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
    /// 全部の契機を宣言順に並べた表。添字は `self as usize` と一致する（BR-01）。
    pub const ALL: [StateTrigger; 8] = [
        StateTrigger::Sortie,
        StateTrigger::Retry,
        StateTrigger::PauseRequested,
        StateTrigger::PauseTabHidden,
        StateTrigger::Resume,
        StateTrigger::Achieved,
        StateTrigger::ShipLost,
        StateTrigger::ReturnToSelection,
    ];

    /// 状態が変わった契機から、NTF-07 の契機へ。添字は `TransitionCause` の宣言順。
    const BY_CAUSE: [StateTrigger; 8] = [
        StateTrigger::Sortie,
        StateTrigger::Retry,
        StateTrigger::PauseRequested,
        StateTrigger::PauseTabHidden,
        StateTrigger::Resume,
        StateTrigger::Achieved,
        StateTrigger::ShipLost,
        StateTrigger::ReturnToSelection,
    ];

    pub fn from_cause(cause: TransitionCause) -> StateTrigger {
        Self::BY_CAUSE[cause as usize]
    }

    /// NTF-07 の `trigger` の名前。添字は宣言順（`self as usize`、BR-01）。
    const WIRE_NAMES: [WireName; 8] = [
        WireName::new_static("sortie"),
        WireName::new_static("retry"),
        WireName::new_static("pause_requested"),
        WireName::new_static("pause_tab_hidden"),
        WireName::new_static("resume"),
        WireName::new_static("achieved"),
        WireName::new_static("ship_lost"),
        WireName::new_static("return_to_selection"),
    ];

    pub fn wire_name(self) -> WireName {
        Self::WIRE_NAMES[self as usize].clone()
    }
}

/// NTF-05 の段階の名前。添字は宣言順（BR-01）。
const PING_NAMES: [WireName; 2] = [WireName::new_static("sent"), WireName::new_static("echo")];

/// NTF-03 の航行モードの名前。添字は宣言順（BR-01）。
const MODE_NAMES: [WireName; 2] = [
    WireName::new_static("normal"),
    WireName::new_static("silent"),
];

/// NTF-09 の状況の段階の名前。添字は宣言順（BR-01）。
const SITUATION_NAMES: [WireName; 3] = [
    WireName::new_static("calm"),
    WireName::new_static("detected"),
    WireName::new_static("engaged"),
];

/// NTF-01 の `goal.kind` の名前。添字は `FigureKind` の宣言順（BR-01）。
const FIGURE_NAMES: [WireName; 3] = [
    WireName::new_static("crossing_line"),
    WireName::new_static("encirclement_exit"),
    WireName::new_static("surfacing_point"),
];

/// NTF-07 の `state` の名前。待機は「なし」（null）。添字は `PhaseKind` の宣言順（BR-01）。
const STATE_NAMES: [Option<WireName>; 4] = [
    None,
    Some(WireName::new_static("in_progress")),
    Some(WireName::new_static("paused")),
    Some(WireName::new_static("ended")),
];

/// NTF-08 の結果の名前。添字は `MissionOutcome` の宣言順（BR-01）。
const RESULT_NAMES: [WireName; 4] = [
    WireName::new_static("success"),
    WireName::new_static("failure"),
    WireName::new_static("failure"),
    WireName::new_static("failure"),
];

/// NTF-08 の失敗の原因の名前。添字は `MissionOutcome` の宣言順。成功は「なし」（BR-01）。
const CAUSE_NAMES: [Option<WireName>; 4] = [
    None,
    Some(WireName::new_static("enemy_torpedo")),
    Some(WireName::new_static("enemy_collision")),
    Some(WireName::new_static("seabed_collision")),
];

/// NTF-06 の目標の区分の名前。添字は宣言順（BR-01）。
const CLASSIFICATION_NAMES: [WireName; 5] = [
    WireName::new_static("unidentified"),
    WireName::new_static("submarine"),
    WireName::new_static("surface_ship"),
    WireName::new_static("merchant_ship"),
    WireName::new_static("iceberg"),
];

/// NTF-06 の `designated` の値。添字は `Designation` の宣言順（BR-01、BR-08）。
const DESIGNATED_JSON: [Value; 2] = [Value::Bool(true), Value::Bool(false)];

/// NTF-01 の海域 1 件。達成条件の場所は C-02 の図形から作る。
#[derive(Debug)]
pub struct ReadyArea {
    pub summary: AreaSummary,
    pub figure: Arc<dyn Figure>,
}

/// NTF-01。
#[derive(Debug)]
pub struct ReadyNotice {
    pub areas: Vec<ReadyArea>,
}

impl ReadyNotice {
    /// NTF-01 を C-02 の海域の一覧から作る。定義を引けない海域は載せない（SE-11）。
    pub fn from_scenario() -> ReadyNotice {
        let areas: Vec<ReadyArea> = crate::scenario::list()
            .into_iter()
            .filter_map(|summary| {
                let figure: Arc<dyn Figure> =
                    crate::scenario::lookup(summary.id())?.achievement_figure();
                Some(ReadyArea { summary, figure })
            })
            .collect();
        ReadyNotice { areas }
    }
}

impl Notification for ReadyNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("ready")
    }

    fn fields(&self) -> Value {
        json!({
            "protocolVersion": ProtocolVersion::CURRENT.get(),
            "limits": limits_json(),
            "areas": self.areas.iter().map(|area| json!({
                "id": area.summary.id().as_str(),
                "name": area.summary.name().as_str(),
                "objective": area.summary.objective().as_str(),
                "goal": goal_json(&*area.figure),
            })).collect::<Vec<Value>>(),
        })
    }
}

/// NTF-01 の `goal`。図形が自分の JSON を作り、種類の名前だけ呼ぶ側が渡す。
fn goal_json(figure: &dyn Figure) -> Value {
    figure.goal_json(&FIGURE_NAMES[figure.kind() as usize])
}

fn limits_json() -> Value {
    let wide: Finite = Finite::from_const(1.0e9);
    let narrow: Finite = Finite::from_const(-1.0e9);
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
    CLASSIFICATION_NAMES[kind as usize].clone()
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
        "designated": DESIGNATED_JSON[contact.designated as usize].clone(),
    })
}

fn state_wire(state: PhaseKind) -> Value {
    STATE_NAMES[state as usize]
        .as_ref()
        .map_or(Value::Null, |name| json!(name.as_str()))
}

fn area_wire(area: Option<&AreaId>) -> Value {
    area.map_or(Value::Null, |area| json!(area.as_str()))
}

fn result_wire(outcome: MissionOutcome) -> (Value, Value) {
    let name: WireName = RESULT_NAMES[outcome as usize].clone();
    let cause: Value = CAUSE_NAMES[outcome as usize]
        .as_ref()
        .map_or(Value::Null, |cause| json!(cause.as_str()));
    (json!(name.as_str()), cause)
}

/// NTF-03。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeNotice(pub NavigationMode);

impl Notification for ModeNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("mode")
    }

    fn fields(&self) -> Value {
        json!({
            "mode": MODE_NAMES[self.0 as usize].as_str(),
        })
    }
}

/// NTF-04。
#[derive(Debug, Clone, PartialEq)]
pub struct CrewNotice {
    pub report: CrewReport,
    pub elapsed: MissionElapsed,
}

impl Notification for CrewNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("crew")
    }

    fn fields(&self) -> Value {
        json!({
            "role": self.report.role().wire_name().as_str(),
            "kind": self.report.kind().wire_name().as_str(),
            "text": self.report.report_text().as_str(),
            "elapsedSeconds": self.elapsed.as_secs(),
        })
    }
}

/// NTF-05。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PingNotice(pub PingPhase);

impl Notification for PingNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("ping")
    }

    fn fields(&self) -> Value {
        json!({
            "phase": PING_NAMES[self.0 as usize].as_str(),
        })
    }
}

/// NTF-07。`state` が待機のときは任務が無い。`area` も「なし」になる。
#[derive(Debug, Clone, PartialEq)]
pub struct MissionStateNotice {
    pub state: PhaseKind,
    pub area: Option<AreaId>,
    pub trigger: StateTrigger,
    pub elapsed: MissionElapsed,
}

impl Notification for MissionStateNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("mission_state")
    }

    fn fields(&self) -> Value {
        json!({
            "state": state_wire(self.state),
            "areaId": area_wire(self.area.as_ref()),
            "trigger": self.trigger.wire_name().as_str(),
            "elapsedSeconds": self.elapsed.as_secs(),
        })
    }
}

/// NTF-08。
#[derive(Debug, Clone, PartialEq)]
pub struct MissionResultNotice {
    pub outcome: MissionOutcome,
    pub elapsed: MissionElapsed,
    pub tactics: TacticSet,
}

impl Notification for MissionResultNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("mission_result")
    }

    fn fields(&self) -> Value {
        let (name, cause): (Value, Value) = result_wire(self.outcome);
        json!({
            "outcome": name,
            "elapsedSeconds": self.elapsed.as_secs(),
            "tacticsUsed": self.tactics.as_vec().into_iter().map(|kind| kind.wire_name()).collect::<Vec<_>>(),
            "failureCause": cause,
        })
    }
}

/// NTF-09。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SituationNotice(pub SituationLevel);

impl Notification for SituationNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("situation")
    }

    fn fields(&self) -> Value {
        json!({
            "level": SITUATION_NAMES[self.0 as usize].as_str(),
        })
    }
}

/// NTF-10。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponEventNotice(pub WeaponNotice);

impl Notification for WeaponEventNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("weapon_event")
    }

    fn fields(&self) -> Value {
        json!({
            "event": self.0.wire_name().as_str(),
        })
    }
}

/// NTF-11。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastStateNotice(pub BroadcastNotice);

impl Notification for BroadcastStateNotice {
    fn type_name(&self) -> WireName {
        WireName::new_static("broadcast")
    }

    fn fields(&self) -> Value {
        json!({
            "state": self.0.wire_name().as_str(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::crew;
    use serde_json::json;

    /// NTF-07 の契機を宣言順に並べた配列（BR-01）。値を足すと、下の網羅の `match` のコンパイルが止まる。
    const TRIGGERS: [StateTrigger; 8] = [
        StateTrigger::Sortie,
        StateTrigger::Retry,
        StateTrigger::PauseRequested,
        StateTrigger::PauseTabHidden,
        StateTrigger::Resume,
        StateTrigger::Achieved,
        StateTrigger::ShipLost,
        StateTrigger::ReturnToSelection,
    ];

    /// 通知の型を箱に入れる（送出の受け口と同じ `Box<dyn Notification>` の形にする）。
    fn boxed<N: Notification>(notice: N) -> Box<dyn Notification> {
        Box::new(notice)
    }

    // AC-branching-01 AC-branching-09 BR-01: 値 → 期待する名前。表とは別の書き方（網羅の match）で、仕様の 8 値（bridge.md 3.2）を書く
    #[test]
    fn state_trigger_wire_name_matches_the_spec_for_each_value() {
        for trigger in TRIGGERS {
            let expected: &str = match trigger {
                StateTrigger::Sortie => "sortie",
                StateTrigger::Retry => "retry",
                StateTrigger::PauseRequested => "pause_requested",
                StateTrigger::PauseTabHidden => "pause_tab_hidden",
                StateTrigger::Resume => "resume",
                StateTrigger::Achieved => "achieved",
                StateTrigger::ShipLost => "ship_lost",
                StateTrigger::ReturnToSelection => "return_to_selection",
            };
            assert_eq!(trigger.wire_name().as_str(), expected, "{trigger:?}");
        }
    }

    // AC-branching-01 BR-01 W-08: 宣言順の添字（`as usize`）が並びの位置と一致する
    #[test]
    fn state_triggers_are_listed_in_declaration_order() {
        for (i, trigger) in TRIGGERS.iter().enumerate() {
            assert_eq!(*trigger as usize, i, "{trigger:?} の添字が宣言順と違う");
        }
    }

    // AC-branching-01 AC-branching-09 BR-01: 契機の名前は、8 つとも重ならない
    #[test]
    fn state_trigger_wire_names_are_distinct() {
        let mut names: Vec<String> = TRIGGERS
            .iter()
            .map(|t| t.wire_name().as_str().to_owned())
            .collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), TRIGGERS.len());
    }

    /// 見本の通知（NTF-03 〜 NTF-11）の 1 項目を読む。見本は読むだけ。
    fn fixture_field(file: &str, key: &str) -> Value {
        let path: String = format!(
            "{}/tests/fixtures/bridge/notifications/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let text: String =
            std::fs::read_to_string(&path).unwrap_or_else(|_| unreachable!("{path} を読めない"));
        let body: Value =
            serde_json::from_str(&text).unwrap_or_else(|_| unreachable!("{path} は JSON"));
        body.pointer(&format!("/{key}"))
            .cloned()
            .unwrap_or(Value::Null)
    }

    // AC-branching-09 BR-01 BR-08: ブラウザへ出す名前の表（通知の mode・phase・level・event・state・failureCause・classification・designated・trigger）は、見本の値と同じ
    #[test]
    fn browser_names_match_the_fixture_examples() {
        use crate::mission::MissionOutcome;
        use crate::situation::SituationLevel;
        use crate::sonar::TargetKind;
        use crate::submarine::control::NavigationMode;
        use crate::units::Designation;

        let mode: Value = boxed(ModeNotice(NavigationMode::Silent)).to_value()["mode"].clone();
        assert_eq!(mode, fixture_field("ntf-03-mode.json", "mode"));
        let sent: Value = boxed(PingNotice(PingPhase::Sent)).to_value()["phase"].clone();
        assert_eq!(sent, fixture_field("ntf-05-ping-sent.json", "phase"));
        let echo: Value = boxed(PingNotice(PingPhase::Echo)).to_value()["phase"].clone();
        assert_eq!(echo, fixture_field("ntf-05-ping-echo.json", "phase"));
        let level: Value =
            boxed(SituationNotice(SituationLevel::Detected)).to_value()["level"].clone();
        assert_eq!(level, fixture_field("ntf-09-situation.json", "level"));
        let launched: Value =
            boxed(WeaponEventNotice(WeaponNotice::TorpedoLaunched)).to_value()["event"].clone();
        assert_eq!(launched, fixture_field("ntf-10-weapon-event.json", "event"));
        let hit: Value =
            boxed(WeaponEventNotice(WeaponNotice::OwnShipHit)).to_value()["event"].clone();
        assert_eq!(
            hit,
            fixture_field("ntf-10-weapon-event-own-ship-hit.json", "event")
        );
        let started: Value =
            boxed(BroadcastStateNotice(BroadcastNotice::Started)).to_value()["state"].clone();
        assert_eq!(started, fixture_field("ntf-11-broadcast.json", "state"));
        let collapsed: Value = boxed(BroadcastStateNotice(BroadcastNotice::MoraleCollapseStarted))
            .to_value()["state"]
            .clone();
        assert_eq!(
            collapsed,
            fixture_field("ntf-11-broadcast-morale.json", "state")
        );

        let (_, cause): (Value, Value) = result_wire(MissionOutcome::EnemyTorpedo);
        assert_eq!(
            cause,
            fixture_field("ntf-08-mission-result-failure.json", "failureCause")
        );

        assert_eq!(
            Value::String(classification(TargetKind::MerchantShip).as_str().to_owned()),
            fixture_field("ntf-06-tactical.json", "contacts/0/classification")
        );
        assert_eq!(
            DESIGNATED_JSON[Designation::NotDesignated as usize],
            fixture_field("ntf-06-tactical.json", "contacts/0/designated")
        );

        let trigger: Value = StateTrigger::Sortie.wire_name().as_str().into();
        assert_eq!(
            trigger,
            fixture_field("ntf-07-mission-state.json", "trigger")
        );
        let pause: Value = StateTrigger::PauseRequested.wire_name().as_str().into();
        assert_eq!(
            pause,
            fixture_field("ntf-07-mission-state-rejected-time.json", "trigger")
        );
        let back: Value = StateTrigger::ReturnToSelection.wire_name().as_str().into();
        assert_eq!(
            back,
            fixture_field("ntf-07-mission-state-none.json", "trigger")
        );
    }

    // AC-branching-01 AC-branching-09 BR-01: 遷移の理由 → 契機。全部の理由（8 通り）で、期待する契機になる
    #[test]
    fn state_trigger_from_cause_matches_the_expected_row_for_each_cause() {
        let rows: [(TransitionCause, StateTrigger); 8] = [
            (TransitionCause::Sortie, StateTrigger::Sortie),
            (TransitionCause::Retry, StateTrigger::Retry),
            (
                TransitionCause::PauseRequested,
                StateTrigger::PauseRequested,
            ),
            (
                TransitionCause::PauseTabHidden,
                StateTrigger::PauseTabHidden,
            ),
            (TransitionCause::Resumed, StateTrigger::Resume),
            (TransitionCause::Achieved, StateTrigger::Achieved),
            (TransitionCause::ShipLost, StateTrigger::ShipLost),
            (
                TransitionCause::ReturnToSelect,
                StateTrigger::ReturnToSelection,
            ),
        ];
        for (cause, expected) in rows {
            assert_eq!(StateTrigger::from_cause(cause), expected, "{cause:?}");
        }
    }

    #[test]
    fn crew_notification_matches_the_contract_example() {
        let notification: Box<dyn Notification> = boxed(CrewNotice {
            report: crew::acknowledge_silent(NavigationMode::Silent),
            elapsed: MissionElapsed::from_secs(95.4),
        });
        assert_eq!(
            notification.to_value(),
            json!({ "type": "crew", "role": "xo", "kind": "ack_silent_on", "text": "静粛航行に移行します", "elapsedSeconds": 95.4 })
        );
    }

    #[test]
    fn mission_state_without_a_mission_keeps_null_keys() {
        let notification: Box<dyn Notification> = boxed(MissionStateNotice {
            state: PhaseKind::Standby,
            area: None,
            trigger: StateTrigger::ReturnToSelection,
            elapsed: MissionElapsed::ZERO,
        });
        let value: Value = notification.to_value();
        assert_eq!(value["state"], Value::Null);
        assert_eq!(value["areaId"], Value::Null);
        assert_eq!(value["trigger"], "return_to_selection");
    }

    #[test]
    fn ready_lists_three_areas_with_their_goal_shapes() {
        let value: Value = boxed(ReadyNotice::from_scenario()).to_value();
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
