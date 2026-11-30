//! C-12 下令の受付の前半。JSON を読み、判定の順 ①種類 ②数値 を済ませた `Command` にする。Bevy の World を知らない。
//!
//! 出典: `docs/detailed-design/bridge.md` 2.2〜2.5、4.2。キューは wasm が単一スレッドなので、
//! World を経由せず JS から直接積めるようにスレッドローカルに置く。

use std::cell::RefCell;
use std::collections::VecDeque;

use serde_json::Value;

use crate::mission::{DevLogCode, MissionState, PauseTrigger};
use crate::submarine::control::{SilentSwitch, StepDirection, TargetItem};
use crate::units::{AreaId, Finite, NotFinite, TargetId};

/// 下令 1 件の大きさの上限（バイト）。
pub const MAX_COMMAND_BYTES: usize = 1024; // primitive-ok: 設計 2.2 の上限
/// 未解釈のキューに積める件数の上限（`PendingLimit`）。
pub const PENDING_LIMIT: usize = 64; // primitive-ok: 設計 2.2 の上限

/// 下令欄の項目（CMD-04、CMD-16）。並びは heading、depth、speed の固定順。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HudItem {
    Heading,
    Depth,
    Speed,
}

impl HudItem {
    fn from_wire(name: &str) -> Option<HudItem> { // primitive-ok: ブラウザ側との約束の名前
        match name {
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
    pub fn label(self) -> &'static str { // primitive-ok: 本文の固定の文言
        match self {
            HudItem::Heading => "針路",
            HudItem::Depth => "深度",
            HudItem::Speed => "速力",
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

/// 有限とは限らない数値、または「なし」。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UncheckedNumber(Option<f64>); // primitive-ok: 外から来る有限とは限らない値

impl UncheckedNumber {
    pub fn from_json(value: Option<&Value>) -> UncheckedNumber {
        match value {
            Some(Value::Number(number)) => UncheckedNumber(number.as_f64()),
            _ => UncheckedNumber(None),
        }
    }

    /// 数値でない・「なし」・f32 に収まらない値は作れない。
    pub fn finite(self) -> Result<Finite, NotFinite> {
        match self.0 {
            Some(raw) => Finite::new(raw as f32),
            None => Err(NotFinite),
        }
    }
}

/// 解釈前の下令 1 件。読めないものは「種類不明」の印を付けて積む（拒否の報告を出すため）。
#[derive(Debug, Clone, PartialEq)]
pub enum RawCommand {
    Unreadable,
    Object(Value),
}

impl RawCommand {
    pub fn from_json(json: &str) -> RawCommand { // primitive-ok: ブラウザ側から届く生の文字列
        if json.len() > MAX_COMMAND_BYTES {
            return RawCommand::Unreadable;
        }
        match serde_json::from_str::<Value>(json) {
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
    Adjust { item: HudItem, direction: StepDirection },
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
pub fn accepts(group: CommandGroup, state: Option<&MissionState>) -> bool { // primitive-ok: 真偽の判定結果
    match group {
        CommandGroup::Crew => matches!(state, Some(MissionState::Running { .. })),
        CommandGroup::Mission | CommandGroup::Session => true,
    }
}

fn number(object: &Value, key: &str) -> Result<Finite, CommandRejectReason> { // primitive-ok: JSON のキー名
    UncheckedNumber::from_json(object.get(key)).finite().map_err(|_| CommandRejectReason::NotFinite)
}

fn text<'a>(object: &'a Value, key: &str) -> Result<&'a str, CommandRejectReason> { // primitive-ok: JSON の文字列
    object.get(key).and_then(Value::as_str).ok_or(CommandRejectReason::UnknownKind)
}

fn flag(object: &Value, key: &str) -> Result<bool, CommandRejectReason> { // primitive-ok: JSON の真偽値
    match object.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(CommandRejectReason::NotFinite),
    }
}

fn input_fault(object: &Value) -> Result<InputFault, CommandRejectReason> {
    match text(object, "fault")? {
        "all_blank" => Ok(InputFault::AllBlank),
        "not_numeric" => {
            let listed: &Vec<Value> = object
                .get("items")
                .and_then(Value::as_array)
                .ok_or(CommandRejectReason::UnknownKind)?;
            let mut items: Vec<HudItem> = Vec::new();
            for entry in listed {
                let name: &str = entry.as_str().ok_or(CommandRejectReason::UnknownKind)?; // primitive-ok: JSON の文字列
                items.push(HudItem::from_wire(name).ok_or(CommandRejectReason::UnknownKind)?);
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
    match text(object, "kind")? {
        "heading" => number(object, "value").map(Command::Heading),
        "depth" => number(object, "value").map(Command::Depth),
        "speed" => number(object, "value").map(Command::Speed),
        "adjust" => {
            let item: HudItem = HudItem::from_wire(text(object, "item")?).ok_or(CommandRejectReason::UnknownKind)?;
            let direction: StepDirection = match text(object, "direction")? {
                "increase" => StepDirection::Increase,
                "decrease" => StepDirection::Decrease,
                _ => return Err(CommandRejectReason::UnknownKind),
            };
            Ok(Command::Adjust { item, direction })
        }
        "silent" => Ok(Command::Silent(if flag(object, "enabled")? { SilentSwitch::Start } else { SilentSwitch::Release })),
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
        "sortie" => AreaId::parse(text(object, "areaId")?)
            .map(Command::Sortie)
            .map_err(|_| CommandRejectReason::UnknownKind),
        "retry" => Ok(Command::Retry),
        "return_to_selection" => Ok(Command::ReturnToSelection),
        "pause" => match text(object, "trigger")? {
            "requested" => Ok(Command::Pause(PauseTrigger::Requested)),
            "tab_hidden" => Ok(Command::Pause(PauseTrigger::TabHidden)),
            _ => Err(CommandRejectReason::UnknownKind),
        },
        "resume" => Ok(Command::Resume),
        "input_fault" => input_fault(object).map(Command::InputFault),
        "broadcast_asset" => Ok(Command::BroadcastAsset(if flag(object, "available")? {
            Availability::Available
        } else {
            Availability::Unavailable
        })),
        _ => Err(CommandRejectReason::UnknownKind),
    }
}

/// 未解釈のキュー。
#[derive(Debug, Default)]
pub struct CommandQueue {
    pending: VecDeque<RawCommand>,
    /// 大きすぎて積まなかった下令の数。中身は持たず、取り出すときに「読めない下令」として数える。
    oversized: usize, // primitive-ok: 件数
    dev_log: Vec<DevLogCode>,
}

impl CommandQueue {
    /// 上限を超えた分は捨てて記録する（SE-11）。大きすぎる下令は積まず、件数だけ控える。
    pub fn push(&mut self, json: &str) { // primitive-ok: ブラウザ側から届く生の文字列
        if self.pending.len() + self.oversized >= PENDING_LIMIT {
            self.dev_log.push(DevLogCode::Se11);
            return;
        }
        if json.len() > MAX_COMMAND_BYTES {
            self.oversized += 1;
            return;
        }
        self.pending.push_back(RawCommand::from_json(json));
    }

    pub fn len(&self) -> usize { // primitive-ok: 件数
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool { // primitive-ok: 真偽の判定結果
        self.pending.is_empty()
    }

    /// 積まれた順にすべて取り出す。大きすぎて積まなかった分は、末尾に「読めない下令」として付ける。
    pub fn take_all(&mut self) -> Vec<RawCommand> {
        let mut all: Vec<RawCommand> = self.pending.drain(..).collect();
        all.extend(std::iter::repeat_n(RawCommand::Unreadable, std::mem::take(&mut self.oversized)));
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
pub fn push_command(json: &str) { // primitive-ok: ブラウザ側から届く生の文字列
    INBOX.with(|queue| {
        if let Ok(mut queue) = queue.try_borrow_mut() {
            queue.push(json);
        }
    });
}

/// 毎フレーム、時間を進める処理より前に呼び、積まれた順にすべて取り出す。
pub fn take_pending() -> Vec<RawCommand> {
    INBOX.with(|queue| queue.try_borrow_mut().map(|mut queue| queue.take_all()).unwrap_or_default())
}

pub fn pending_len() -> usize { // primitive-ok: 件数
    INBOX.with(|queue| queue.try_borrow().map(|queue| queue.len()).unwrap_or(0))
}

/// キューの超過など、受け口で起きた開発者向けの記録。
pub fn inbox_dev_log() -> Vec<DevLogCode> {
    INBOX.with(|queue| queue.try_borrow().map(|queue| queue.dev_log().to_vec()).unwrap_or_default())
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

    fn read(json: &str) -> Result<Command, CommandRejectReason> { // primitive-ok: 試験用の値
        interpret(&RawCommand::from_json(json))
    }

    #[test]
    fn unreadable_and_unknown_are_unknown_kind() {
        assert_eq!(read("{ nope"), Err(CommandRejectReason::UnknownKind));
        assert_eq!(read(r#"{"kind": 3}"#), Err(CommandRejectReason::UnknownKind));
        assert_eq!(read(r#"{"kind": "Heading", "value": 1}"#), Err(CommandRejectReason::UnknownKind));
    }

    #[test]
    fn numbers_must_be_finite_numbers() {
        assert_eq!(read(r#"{"kind": "depth", "value": null}"#), Err(CommandRejectReason::NotFinite));
        assert_eq!(read(r#"{"kind": "depth", "value": "5"}"#), Err(CommandRejectReason::NotFinite));
        assert!(read(r#"{"kind": "depth", "value": 5}"#).is_ok());
    }

    #[test]
    fn target_id_needs_a_positive_integer() {
        for raw in ["0", "-1", "1.5", "null"] {
            assert_eq!(
                read(&format!(r#"{{"kind": "designate_target", "targetId": {raw}}}"#)),
                Err(CommandRejectReason::NotFinite)
            );
        }
    }

    #[test]
    fn not_numeric_items_are_sorted_and_deduplicated() {
        let command = read(r#"{"kind": "input_fault", "fault": "not_numeric", "items": ["speed", "heading", "speed"]}"#);
        assert_eq!(
            command,
            Ok(Command::InputFault(InputFault::NotNumeric { items: vec![HudItem::Heading, HudItem::Speed] }))
        );
    }

    #[test]
    fn crew_group_is_accepted_only_while_running() {
        assert!(!accepts(CommandGroup::Crew, None));
        assert!(accepts(CommandGroup::Mission, None));
        assert!(accepts(CommandGroup::Session, None));
    }
}
