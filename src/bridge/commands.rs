//! C-12 下令の受付の前半。JSON を読み、判定の順 ①種類 ②数値 を済ませた `Command` にする。Bevy の World を知らない。
//!
//! 出典: `docs/detailed-design/bridge.md` 2.2〜2.5、4.2。キューは wasm が単一スレッドなので、
//! World を経由せず JS から直接積めるようにスレッドローカルに置く。

use std::cell::RefCell;
use std::collections::VecDeque;

use serde_json::Value;

use crate::mission::{DevLogCode, MissionState, PauseTrigger};
use crate::submarine::control::{SilentSwitch, StepDirection, TargetItem};
use crate::units::{
    Acceptance, AreaId, Count, Enablement, Finite, FixedText, NotFinite, TargetId, UncheckedNumber,
    WireJson, WireName,
};

/// 下令 1 件の大きさの上限（バイト）。設計 2.2。
pub fn max_command_bytes() -> Count {
    Count::of_len(1024)
}

/// 未解釈のキューに積める件数の上限（`PendingLimit`）。設計 2.2。
pub fn pending_limit() -> Count {
    Count::of_len(64)
}

/// 下令欄の項目（CMD-04、CMD-16）。並びは heading、depth、speed の固定順。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HudItem {
    Heading,
    Depth,
    Speed,
}

impl HudItem {
    fn from_wire(name: &WireName) -> Option<HudItem> {
        match name.as_str() {
            "heading" => Some(HudItem::Heading),
            "depth" => Some(HudItem::Depth),
            "speed" => Some(HudItem::Speed),
            _ => None,
        }
    }

    pub fn target_item(self) -> TargetItem {
        match self {
            HudItem::Heading => TargetItem::Heading,
            HudItem::Depth => TargetItem::Depth,
            HudItem::Speed => TargetItem::Speed,
        }
    }

    /// 報告の本文に書く項目の名前。
    pub fn label(self) -> FixedText {
        match self {
            HudItem::Heading => FixedText::new("針路"),
            HudItem::Depth => FixedText::new("深度"),
            HudItem::Speed => FixedText::new("速力"),
        }
    }
}

/// 下令を受け付けない理由（2.4）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandRejectReason {
    UnknownKind,
    NotFinite,
    InputBlank,
    InputNotNumeric { items: Vec<HudItem> },
    MissionStateMismatch,
}

/// 下令欄の不備（CMD-16）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputFault {
    AllBlank,
    NotNumeric { items: Vec<HudItem> },
}

/// JSON の値から、有限とは限らない数値を読む。数値でなければ「なし」。
fn unchecked_from_json(value: Option<&Value>) -> UncheckedNumber {
    match value {
        Some(Value::Number(number)) => UncheckedNumber::new(number.as_f64()),
        _ => UncheckedNumber::new(None),
    }
}

/// 数値でない・「なし」・f32 に収まらない値は作れない。
fn unchecked_finite(value: UncheckedNumber) -> Result<Finite, NotFinite> {
    match value.get() {
        Some(raw) => Finite::new(raw as f32),
        None => Err(NotFinite),
    }
}

/// 解釈前の下令 1 件。読めないものは「種類不明」の印を付けて積む（拒否の報告を出すため）。
#[derive(Debug, Clone, PartialEq)]
pub enum RawCommand {
    Unreadable,
    Object(Value),
}

impl RawCommand {
    pub fn from_json(json: &WireJson) -> RawCommand {
        if json.byte_len() > max_command_bytes() {
            return RawCommand::Unreadable;
        }
        match serde_json::from_str::<Value>(json.as_str()) {
            Ok(value @ Value::Object(_)) => RawCommand::Object(value),
            _ => RawCommand::Unreadable,
        }
    }
}

/// 解釈を済ませた下令。数値は有限だが、範囲の丸めは渡す直前に行う。
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Heading(Finite),
    Depth(Finite),
    Speed(Finite),
    Adjust {
        item: HudItem,
        direction: StepDirection,
    },
    Silent(SilentSwitch),
    Ping,
    DesignateTarget(TargetId),
    FireTorpedo,
    DeployDecoy,
    StartBroadcast,
    Sortie(AreaId),
    Retry,
    ReturnToSelection,
    Pause(PauseTrigger),
    Resume,
    InputFault(InputFault),
    BroadcastAsset(Availability),
}

/// 放送する曲を使えるか（CMD-17）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable,
}

/// 2.5 の表の行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandGroup {
    /// CMD-01〜10、CMD-16。進行中だけ受け付ける。
    Crew,
    /// CMD-11〜15。C-11 が判定する。
    Mission,
    /// CMD-17。どの状態でも受け付ける。
    Session,
}

impl Command {
    pub fn group(&self) -> CommandGroup {
        match self {
            Command::Heading(_)
            | Command::Depth(_)
            | Command::Speed(_)
            | Command::Adjust { .. }
            | Command::Silent(_)
            | Command::Ping
            | Command::DesignateTarget(_)
            | Command::FireTorpedo
            | Command::DeployDecoy
            | Command::StartBroadcast
            | Command::InputFault(_) => CommandGroup::Crew,
            Command::Sortie(_)
            | Command::Retry
            | Command::ReturnToSelection
            | Command::Pause(_)
            | Command::Resume => CommandGroup::Mission,
            Command::BroadcastAsset(_) => CommandGroup::Session,
        }
    }
}

/// 任務の状態ごとの受付の対応表（2.5）。変えるときはこの 1 か所だけ直す。
pub fn accepts(group: CommandGroup, state: Option<&MissionState>) -> Acceptance {
    match group {
        CommandGroup::Crew => {
            if matches!(state, Some(MissionState::Running { .. })) {
                Acceptance::Accepted
            } else {
                Acceptance::Refused
            }
        }
        CommandGroup::Mission | CommandGroup::Session => Acceptance::Accepted,
    }
}

fn number(object: &Value, key: &WireName) -> Result<Finite, CommandRejectReason> {
    unchecked_finite(unchecked_from_json(object.get(key.as_str())))
        .map_err(|_| CommandRejectReason::NotFinite)
}

/// 文字列の項目。JSON の文字列でも名前の形（英数字と `_`、1〜32 文字）に合わないものは「種類不明」にする。
fn text(object: &Value, key: &WireName) -> Result<WireName, CommandRejectReason> {
    object
        .get(key.as_str())
        .and_then(Value::as_str)
        .and_then(|raw| WireName::parse(raw).ok())
        .ok_or(CommandRejectReason::UnknownKind)
}

/// 真偽の項目。ない・真偽でないときは「数値でない」として拒否する。
fn flag(object: &Value, key: &WireName) -> Result<Enablement, CommandRejectReason> {
    match object.get(key.as_str()) {
        Some(Value::Bool(true)) => Ok(Enablement::Enabled),
        Some(Value::Bool(false)) => Ok(Enablement::Disabled),
        _ => Err(CommandRejectReason::NotFinite),
    }
}

fn input_fault(object: &Value) -> Result<InputFault, CommandRejectReason> {
    let fault: WireName = text(object, &WireName::new_static("fault"))?;
    match fault.as_str() {
        "all_blank" => Ok(InputFault::AllBlank),
        "not_numeric" => {
            let listed: &Vec<Value> = object
                .get("items")
                .and_then(Value::as_array)
                .ok_or(CommandRejectReason::UnknownKind)?;
            let mut items: Vec<HudItem> = Vec::new();
            for entry in listed {
                let name: WireName = entry
                    .as_str()
                    .and_then(|raw| WireName::parse(raw).ok())
                    .ok_or(CommandRejectReason::UnknownKind)?;
                items.push(HudItem::from_wire(&name).ok_or(CommandRejectReason::UnknownKind)?);
            }
            // 受け取った順ではなく、固定の順で並べて重ねない（B-04）。
            items.sort();
            items.dedup();
            if items.is_empty() {
                return Err(CommandRejectReason::UnknownKind);
            }
            Ok(InputFault::NotNumeric { items })
        }
        _ => Err(CommandRejectReason::UnknownKind),
    }
}

/// 判定の順 ①種類 ②数値。値を使わない下令は、ほかのフィールドが何であっても受け付ける。
pub fn interpret(raw: &RawCommand) -> Result<Command, CommandRejectReason> {
    let RawCommand::Object(object) = raw else {
        return Err(CommandRejectReason::UnknownKind);
    };
    let kind: WireName = text(object, &WireName::new_static("kind"))?;
    match kind.as_str() {
        "heading" => number(object, &WireName::new_static("value")).map(Command::Heading),
        "depth" => number(object, &WireName::new_static("value")).map(Command::Depth),
        "speed" => number(object, &WireName::new_static("value")).map(Command::Speed),
        "adjust" => {
            let item_name: WireName = text(object, &WireName::new_static("item"))?;
            let item: HudItem =
                HudItem::from_wire(&item_name).ok_or(CommandRejectReason::UnknownKind)?;
            let direction_name: WireName = text(object, &WireName::new_static("direction"))?;
            let direction: StepDirection = match direction_name.as_str() {
                "increase" => StepDirection::Increase,
                "decrease" => StepDirection::Decrease,
                _ => return Err(CommandRejectReason::UnknownKind),
            };
            Ok(Command::Adjust { item, direction })
        }
        "silent" => Ok(Command::Silent(
            match flag(object, &WireName::new_static("enabled"))? {
                Enablement::Enabled => SilentSwitch::Start,
                Enablement::Disabled => SilentSwitch::Release,
            },
        )),
        "ping" => Ok(Command::Ping),
        "designate_target" => object
            .get("targetId")
            .and_then(Value::as_u64)
            .and_then(|raw| u32::try_from(raw).ok())
            .and_then(TargetId::new)
            .map(Command::DesignateTarget)
            .ok_or(CommandRejectReason::NotFinite),
        "fire_torpedo" => Ok(Command::FireTorpedo),
        "deploy_decoy" => Ok(Command::DeployDecoy),
        "start_broadcast" => Ok(Command::StartBroadcast),
        "sortie" => {
            let area = object
                .get("areaId")
                .and_then(Value::as_str)
                .ok_or(CommandRejectReason::UnknownKind)?;
            AreaId::parse(area)
                .map(Command::Sortie)
                .map_err(|_| CommandRejectReason::UnknownKind)
        }
        "retry" => Ok(Command::Retry),
        "return_to_selection" => Ok(Command::ReturnToSelection),
        "pause" => {
            let trigger: WireName = text(object, &WireName::new_static("trigger"))?;
            match trigger.as_str() {
                "requested" => Ok(Command::Pause(PauseTrigger::Requested)),
                "tab_hidden" => Ok(Command::Pause(PauseTrigger::TabHidden)),
                _ => Err(CommandRejectReason::UnknownKind),
            }
        }
        "resume" => Ok(Command::Resume),
        "input_fault" => input_fault(object).map(Command::InputFault),
        "broadcast_asset" => Ok(Command::BroadcastAsset(
            match flag(object, &WireName::new_static("available"))? {
                Enablement::Enabled => Availability::Available,
                Enablement::Disabled => Availability::Unavailable,
            },
        )),
        _ => Err(CommandRejectReason::UnknownKind),
    }
}

/// 未解釈のキュー。
#[derive(Debug)]
pub struct CommandQueue {
    pending: VecDeque<RawCommand>,
    /// 大きすぎて積まなかった下令の数。中身は持たず、取り出すときに「読めない下令」として数える。
    oversized: Count,
    dev_log: Vec<DevLogCode>,
}

impl Default for CommandQueue {
    fn default() -> CommandQueue {
        CommandQueue {
            pending: VecDeque::new(),
            oversized: Count::of_len(0),
            dev_log: Vec::new(),
        }
    }
}

impl CommandQueue {
    /// 上限を超えた分は捨てて記録する（SE-11）。大きすぎる下令は積まず、件数だけ控える。
    pub fn push(&mut self, json: &WireJson) {
        if self.held().get() >= pending_limit().get() {
            self.dev_log.push(DevLogCode::Se11);
            return;
        }
        if json.byte_len() > max_command_bytes() {
            self.oversized = self.oversized.increment();
            return;
        }
        self.pending.push_back(RawCommand::from_json(json));
    }

    /// 積んでいる件数（大きすぎて積まなかった分を含む）。
    fn held(&self) -> Count {
        Count::of_len(self.pending.len() + self.oversized.get())
    }

    pub fn len(&self) -> Count {
        Count::of_len(self.pending.len())
    }

    /// 積まれた順にすべて取り出す。大きすぎて積まなかった分は、末尾に「読めない下令」として付ける。
    pub fn take_all(&mut self) -> Vec<RawCommand> {
        let mut all: Vec<RawCommand> = self.pending.drain(..).collect();
        let oversized: Count = std::mem::replace(&mut self.oversized, Count::of_len(0));
        all.extend(std::iter::repeat_n(RawCommand::Unreadable, oversized.get()));
        all
    }

    pub fn dev_log(&self) -> &[DevLogCode] {
        &self.dev_log
    }
}

thread_local! {
    // wasm は単一スレッドなので、Bevy の World を経由せず JS から直接積めるようにする。
    static INBOX: RefCell<CommandQueue> = RefCell::new(CommandQueue::default());
}

/// C-15 の `send_command` が呼ぶ。パニックしない。
pub fn push_command(json: &WireJson) {
    INBOX.with(|queue| {
        if let Ok(mut queue) = queue.try_borrow_mut() {
            queue.push(json);
        }
    });
}

/// 毎フレーム、時間を進める処理より前に呼び、積まれた順にすべて取り出す。
pub fn take_pending() -> Vec<RawCommand> {
    INBOX.with(|queue| {
        queue
            .try_borrow_mut()
            .map(|mut queue| queue.take_all())
            .unwrap_or_default()
    })
}

pub fn pending_len() -> Count {
    INBOX.with(|queue| {
        queue
            .try_borrow()
            .map(|queue| queue.len())
            .unwrap_or(Count::of_len(0))
    })
}

/// キューの超過など、受け口で起きた開発者向けの記録。
pub fn inbox_dev_log() -> Vec<DevLogCode> {
    INBOX.with(|queue| {
        queue
            .try_borrow()
            .map(|queue| queue.dev_log().to_vec())
            .unwrap_or_default()
    })
}

/// 試験の初期化。同じスレッドで続けて走る試験にキューを持ち越さない。
#[cfg(feature = "test-support")]
pub fn reset_inbox() {
    INBOX.with(|queue| {
        if let Ok(mut queue) = queue.try_borrow_mut() {
            *queue = CommandQueue::default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 試験用の下令。JSON の文字列を積む形に包む。
    macro_rules! read {
        ($json:expr) => {
            interpret(&RawCommand::from_json(&WireJson::new(($json).to_string())))
        };
    }

    #[test]
    fn unreadable_and_unknown_are_unknown_kind() {
        assert_eq!(read!("{ nope"), Err(CommandRejectReason::UnknownKind));
        assert_eq!(
            read!(r#"{"kind": 3}"#),
            Err(CommandRejectReason::UnknownKind)
        );
        assert_eq!(
            read!(r#"{"kind": "Heading", "value": 1}"#),
            Err(CommandRejectReason::UnknownKind)
        );
    }

    #[test]
    fn numbers_must_be_finite_numbers() {
        assert_eq!(
            read!(r#"{"kind": "depth", "value": null}"#),
            Err(CommandRejectReason::NotFinite)
        );
        assert_eq!(
            read!(r#"{"kind": "depth", "value": "5"}"#),
            Err(CommandRejectReason::NotFinite)
        );
        assert!(read!(r#"{"kind": "depth", "value": 5}"#).is_ok());
    }

    #[test]
    fn target_id_needs_a_positive_integer() {
        for raw in ["0", "-1", "1.5", "null"] {
            assert_eq!(
                read!(format!(
                    r#"{{"kind": "designate_target", "targetId": {raw}}}"#
                )),
                Err(CommandRejectReason::NotFinite)
            );
        }
    }

    #[test]
    fn not_numeric_items_are_sorted_and_deduplicated() {
        let command = read!(
            r#"{"kind": "input_fault", "fault": "not_numeric", "items": ["speed", "heading", "speed"]}"#
        );
        assert_eq!(
            command,
            Ok(Command::InputFault(InputFault::NotNumeric {
                items: vec![HudItem::Heading, HudItem::Speed]
            }))
        );
    }

    #[test]
    fn crew_group_is_accepted_only_while_running() {
        assert_eq!(accepts(CommandGroup::Crew, None), Acceptance::Refused);
        assert_eq!(accepts(CommandGroup::Mission, None), Acceptance::Accepted);
        assert_eq!(accepts(CommandGroup::Session, None), Acceptance::Accepted);
    }
}
