//! C-12 下令の受付の前半。JSON を読み、判定の順 ①種類 ②数値 を済ませた指示（`Instruction`）にする。Bevy の World を知らない。
//!
//! 出典: `docs/detailed-design/bridge.md` 2.2〜2.5、4.2。キューは wasm が単一スレッドなので、
//! World を経由せず JS から直接積めるようにスレッドローカルに置く。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::{self, Debug};

use serde_json::Value;

use crate::mission::{DevLogCode, PauseTrigger, PhaseKind};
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

/// 報告の本文に書く項目の名前（宣言順。`HudItem::ALL` と同じ並び）。
const HUD_ITEM_LABELS: [FixedText; 3] = [
    FixedText::new("針路"),
    FixedText::new("深度"),
    FixedText::new("速力"),
];

/// 指示の名前（宣言順。`HudItem::ALL` と同じ並び）。
const HUD_ITEM_WIRE_NAMES: [WireName; 3] = [
    WireName::new_static("heading"),
    WireName::new_static("depth"),
    WireName::new_static("speed"),
];

/// 目標の項目（宣言順。`HudItem::ALL` と同じ並び）。
const HUD_ITEM_TARGETS: [TargetItem; 3] =
    [TargetItem::Heading, TargetItem::Depth, TargetItem::Speed];

impl HudItem {
    /// 全部の値を宣言順に並べた配列（BR-01）。値を足すと、下の表の長さの検査が止まる。
    pub const ALL: [HudItem; 3] = [HudItem::Heading, HudItem::Depth, HudItem::Speed];

    fn from_wire(name: &WireName) -> Option<HudItem> {
        HUD_ITEM_WIRE_NAMES
            .iter()
            .position(|wire| wire.as_str() == name.as_str())
            .and_then(|index| HudItem::ALL.get(index).copied())
    }

    pub fn target_item(self) -> TargetItem {
        HUD_ITEM_TARGETS[self as usize]
    }

    /// 報告の本文に書く項目の名前。
    pub fn label(self) -> FixedText {
        HUD_ITEM_LABELS[self as usize]
    }
}

/// 下令を受け付けない理由の種類（2.4 の 5 値）。値を持たない列挙で、宣言順の添字で報告を引く（BR-02）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectKind {
    UnknownKind,
    NotFinite,
    InputBlank,
    InputNotNumeric,
    MissionStateMismatch,
}

/// 拒否 1 件。項目を持つのは `InputNotNumeric` だけで、その項目は `HudItem` の一覧に限る（S-9）。
#[derive(Clone, PartialEq, Eq)]
pub struct Rejection {
    kind: RejectKind,
    items: Vec<HudItem>,
}

/// 出力の形は、列挙だったころと同じにする（`NotFinite`、項目があるときは `InputNotNumeric { items: [...] }`）。
/// 試験の記録（`tests/fixtures/replay/`）が、この形を比べるため。
impl Debug for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.items
            .first()
            .map(|_| {
                f.debug_struct("InputNotNumeric")
                    .field("items", &self.items)
                    .finish()
            })
            .unwrap_or_else(|| Debug::fmt(&self.kind, f))
    }
}

impl Rejection {
    pub fn new(kind: RejectKind) -> Rejection {
        Rejection {
            kind,
            items: Vec::new(),
        }
    }

    pub fn with_items(kind: RejectKind, items: Vec<HudItem>) -> Rejection {
        Rejection { kind, items }
    }

    pub fn kind(&self) -> RejectKind {
        self.kind
    }

    pub fn items(&self) -> &[HudItem] {
        &self.items
    }
}

/// 下令欄の不備の種類（CMD-16 の `fault`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    AllBlank,
    NotNumeric,
}

/// 不備の種類から拒否の種類へ（宣言順）。
const FAULT_REJECT_KINDS: [RejectKind; 2] = [RejectKind::InputBlank, RejectKind::InputNotNumeric];

/// JSON の値から、有限とは限らない数値を読む。数値でなければ「なし」。
fn unchecked_from_json(value: Option<&Value>) -> UncheckedNumber {
    UncheckedNumber::new(value.and_then(Value::as_f64))
}

/// 数値でない・「なし」・f32 に収まらない値は作れない。
fn unchecked_finite(value: UncheckedNumber) -> Result<Finite, NotFinite> {
    value
        .get()
        .ok_or(NotFinite)
        .and_then(|raw| Finite::new(raw as f32))
}

/// 解釈前の下令 1 件。読めないもの（大きさの超過・JSON の誤り・オブジェクトでないもの）は、種類不明の拒否として積む。
pub type RawCommand = Result<Value, Rejection>;

pub fn raw_command(json: &WireJson) -> RawCommand {
    if json.byte_len() > max_command_bytes() {
        return Err(Rejection::new(RejectKind::UnknownKind));
    }
    serde_json::from_str::<Value>(json.as_str())
        .ok()
        .filter(Value::is_object)
        .ok_or(Rejection::new(RejectKind::UnknownKind))
}

/// 指示を受け取る受け手（C-12 の後ろ）。種類ごとに 1 つのメソッドを持つ。既定の実装は置かない（BR-05）。
pub trait InstructionReceiver {
    fn heading(&mut self, command: &HeadingCommand);
    fn depth(&mut self, command: &DepthCommand);
    fn speed(&mut self, command: &SpeedCommand);
    fn adjust(&mut self, command: &AdjustCommand);
    fn silent(&mut self, command: &SilentCommand);
    fn ping(&mut self, command: &PingCommand);
    fn designate_target(&mut self, command: &DesignateTargetCommand);
    fn fire_torpedo(&mut self, command: &FireTorpedoCommand);
    fn deploy_decoy(&mut self, command: &DeployDecoyCommand);
    fn start_broadcast(&mut self, command: &StartBroadcastCommand);
    fn sortie(&mut self, command: &SortieCommand);
    fn retry(&mut self, command: &RetryCommand);
    fn return_to_selection(&mut self, command: &ReturnToSelectionCommand);
    fn pause(&mut self, command: &PauseCommand);
    fn resume(&mut self, command: &ResumeCommand);
    fn input_fault(&mut self, command: &InputFaultCommand);
    fn broadcast_asset(&mut self, command: &BroadcastAssetCommand);
}

/// 解釈を済ませた指示。種類ごとの型が、受け手の対応するメソッドを呼ぶ。
pub trait Instruction: Debug {
    fn deliver(&self, receiver: &mut dyn InstructionReceiver);
}

/// CMD-01 `heading`。数値は有限だが、範囲の丸めは渡す直前に行う。
#[derive(Debug, Clone, PartialEq)]
pub struct HeadingCommand(pub Finite);

/// CMD-02 `depth`。
#[derive(Debug, Clone, PartialEq)]
pub struct DepthCommand(pub Finite);

/// CMD-03 `speed`。
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedCommand(pub Finite);

/// CMD-04 `adjust`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdjustCommand {
    pub item: HudItem,
    pub direction: StepDirection,
}

/// CMD-05 `silent`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SilentCommand(pub SilentSwitch);

/// CMD-06 `ping`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PingCommand;

/// CMD-07 `designate_target`。
#[derive(Debug, Clone, PartialEq)]
pub struct DesignateTargetCommand(pub TargetId);

/// CMD-08 `fire_torpedo`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FireTorpedoCommand;

/// CMD-09 `deploy_decoy`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeployDecoyCommand;

/// CMD-10 `start_broadcast`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StartBroadcastCommand;

/// CMD-11 `sortie`。
#[derive(Debug, Clone, PartialEq)]
pub struct SortieCommand(pub AreaId);

/// CMD-12 `retry`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryCommand;

/// CMD-13 `return_to_selection`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReturnToSelectionCommand;

/// CMD-14 `pause`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PauseCommand(pub PauseTrigger);

/// CMD-15 `resume`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResumeCommand;

/// CMD-16 `input_fault`。項目を持つのは `NotNumeric` だけで、`AllBlank` の項目は空。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFaultCommand {
    pub kind: FaultKind,
    pub items: Vec<HudItem>,
}

impl InputFaultCommand {
    /// C-12 自身が拒否にする（DE-03）ための拒否。
    pub fn rejection(&self) -> Rejection {
        Rejection::with_items(FAULT_REJECT_KINDS[self.kind as usize], self.items.clone())
    }
}

/// CMD-17 `broadcast_asset`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BroadcastAssetCommand(pub Availability);

/// 放送する曲を使えるか（CMD-17）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable,
}

macro_rules! deliver_to {
    ($($kind:ty => $method:ident),* $(,)?) => {
        $(
            impl Instruction for $kind {
                fn deliver(&self, receiver: &mut dyn InstructionReceiver) {
                    receiver.$method(self);
                }
            }
        )*
    };
}

deliver_to! {
    HeadingCommand => heading,
    DepthCommand => depth,
    SpeedCommand => speed,
    AdjustCommand => adjust,
    SilentCommand => silent,
    PingCommand => ping,
    DesignateTargetCommand => designate_target,
    FireTorpedoCommand => fire_torpedo,
    DeployDecoyCommand => deploy_decoy,
    StartBroadcastCommand => start_broadcast,
    SortieCommand => sortie,
    RetryCommand => retry,
    ReturnToSelectionCommand => return_to_selection,
    PauseCommand => pause,
    ResumeCommand => resume,
    InputFaultCommand => input_fault,
    BroadcastAssetCommand => broadcast_asset,
}

/// 2.5 の表の行（指示のグループ）。値を持たない列挙で、宣言順の添字で受付の関数を引く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandGroup {
    /// CMD-01〜10、CMD-16。進行中だけ受け付ける。
    InProgressOnly,
    /// CMD-11〜15。C-11 が判定する。
    MissionDecides,
    /// CMD-17。どの状態でも受け付ける。
    AnyState,
}

/// 読み取りの関数。JSON のオブジェクトから、種類ごとの指示を作る（数値の範囲は確かめる）。
type ReadFn = fn(&Value) -> ReadResult;

/// 読み取りの結果（指示か、拒否）。
type ReadResult = Result<Box<dyn Instruction>, Rejection>;

/// 種類の名前・グループ・読み取りの関数の組。17 行あり、名前は重ならない（2.5、S-6）。
pub struct CommandRow {
    pub name: WireName,
    pub group: CommandGroup,
    read: ReadFn,
}

/// CMD-01〜17 の表。`interpret` は、`kind` の文字列をこの表から `find` で引く。
pub static COMMAND_TABLE: [CommandRow; 17] = [
    CommandRow {
        name: WireName::new_static("heading"),
        group: CommandGroup::InProgressOnly,
        read: read_heading,
    },
    CommandRow {
        name: WireName::new_static("depth"),
        group: CommandGroup::InProgressOnly,
        read: read_depth,
    },
    CommandRow {
        name: WireName::new_static("speed"),
        group: CommandGroup::InProgressOnly,
        read: read_speed,
    },
    CommandRow {
        name: WireName::new_static("adjust"),
        group: CommandGroup::InProgressOnly,
        read: read_adjust,
    },
    CommandRow {
        name: WireName::new_static("silent"),
        group: CommandGroup::InProgressOnly,
        read: read_silent,
    },
    CommandRow {
        name: WireName::new_static("ping"),
        group: CommandGroup::InProgressOnly,
        read: read_ping,
    },
    CommandRow {
        name: WireName::new_static("designate_target"),
        group: CommandGroup::InProgressOnly,
        read: read_designate_target,
    },
    CommandRow {
        name: WireName::new_static("fire_torpedo"),
        group: CommandGroup::InProgressOnly,
        read: read_fire_torpedo,
    },
    CommandRow {
        name: WireName::new_static("deploy_decoy"),
        group: CommandGroup::InProgressOnly,
        read: read_deploy_decoy,
    },
    CommandRow {
        name: WireName::new_static("start_broadcast"),
        group: CommandGroup::InProgressOnly,
        read: read_start_broadcast,
    },
    CommandRow {
        name: WireName::new_static("sortie"),
        group: CommandGroup::MissionDecides,
        read: read_sortie,
    },
    CommandRow {
        name: WireName::new_static("retry"),
        group: CommandGroup::MissionDecides,
        read: read_retry,
    },
    CommandRow {
        name: WireName::new_static("return_to_selection"),
        group: CommandGroup::MissionDecides,
        read: read_return_to_selection,
    },
    CommandRow {
        name: WireName::new_static("pause"),
        group: CommandGroup::MissionDecides,
        read: read_pause,
    },
    CommandRow {
        name: WireName::new_static("resume"),
        group: CommandGroup::MissionDecides,
        read: read_resume,
    },
    CommandRow {
        name: WireName::new_static("input_fault"),
        group: CommandGroup::InProgressOnly,
        read: read_input_fault,
    },
    CommandRow {
        name: WireName::new_static("broadcast_asset"),
        group: CommandGroup::AnyState,
        read: read_broadcast_asset,
    },
];

/// 任務の状態ごとの受付の対応表（2.5）。変えるときはこの 1 か所だけ直す。
pub fn accepts(group: CommandGroup, state: PhaseKind) -> Acceptance {
    ACCEPTANCE_BY_GROUP[group as usize](state)
}

/// 受付の関数の表。並びは `CommandGroup` の宣言順（InProgressOnly・MissionDecides・AnyState）。
const ACCEPTANCE_BY_GROUP: [fn(PhaseKind) -> Acceptance; 3] =
    [crew_acceptance, open_acceptance, open_acceptance];

/// 進行中だけ受け付ける（CMD-01〜10、CMD-16）。進行中かどうかは状態の種類の表で引く。
fn crew_acceptance(state: PhaseKind) -> Acceptance {
    state
        .is_in_progress()
        .map_or(Acceptance::Refused, |()| Acceptance::Accepted)
}

/// 状態によらず受け付ける（CMD-11〜15、CMD-17）。
fn open_acceptance(_: PhaseKind) -> Acceptance {
    Acceptance::Accepted
}

fn boxed<T: Instruction + 'static>(instruction: T) -> Box<dyn Instruction> {
    Box::new(instruction)
}

fn number(object: &Value, key: &WireName) -> Result<Finite, Rejection> {
    unchecked_finite(unchecked_from_json(object.get(key.as_str())))
        .map_err(|_| Rejection::new(RejectKind::NotFinite))
}

/// 文字列の項目。JSON の文字列でも名前の形（英数字と `_`、1〜32 文字）に合わないものは「種類不明」にする。
fn text(object: &Value, key: &WireName) -> Result<WireName, Rejection> {
    object
        .get(key.as_str())
        .and_then(Value::as_str)
        .and_then(|raw| WireName::parse(raw).ok())
        .ok_or(Rejection::new(RejectKind::UnknownKind))
}

/// 真偽の項目。ない・真偽でないときは「数値でない」として拒否する。
fn flag(object: &Value, key: &WireName) -> Result<Enablement, Rejection> {
    // 真偽の値が実際にあったときだけ列挙に変える（E-2）。無いときは偽に倒さず拒否する（S-3）。
    Enablement::from_optional(object.get(key.as_str()).and_then(Value::as_bool))
        .ok_or(Rejection::new(RejectKind::NotFinite))
}

/// 名前の表と値の表を、宣言順の添字で対応させて引く。
fn pick<T: Copy>(names: &[WireName], values: &[T], name: &WireName) -> Option<T> {
    names
        .iter()
        .position(|wire| wire.as_str() == name.as_str())
        .and_then(|index| values.get(index).copied())
}

/// 真偽の項目（Enablement）から静粛航行の操作へ（宣言順: 有効・無効）。
const SILENT_SWITCH_BY_ENABLEMENT: [SilentSwitch; 2] = [SilentSwitch::Start, SilentSwitch::Release];

/// 真偽の項目（Enablement）から放送の曲の有無へ（宣言順: 有効・無効）。
const AVAILABILITY_BY_ENABLEMENT: [Availability; 2] =
    [Availability::Available, Availability::Unavailable];

/// 向きの名前と値（宣言順）。
const DIRECTION_WIRE_NAMES: [WireName; 2] = [
    WireName::new_static("increase"),
    WireName::new_static("decrease"),
];
const DIRECTION_VALUES: [StepDirection; 2] = [StepDirection::Increase, StepDirection::Decrease];

/// 一時停止の契機の名前と値（宣言順）。
const PAUSE_WIRE_NAMES: [WireName; 2] = [
    WireName::new_static("requested"),
    WireName::new_static("tab_hidden"),
];
const PAUSE_TRIGGERS: [PauseTrigger; 2] = [PauseTrigger::Requested, PauseTrigger::TabHidden];

/// 下令欄の不備の名前と種類（宣言順）。
const FAULT_WIRE_NAMES: [WireName; 2] = [
    WireName::new_static("all_blank"),
    WireName::new_static("not_numeric"),
];
const FAULT_KINDS: [FaultKind; 2] = [FaultKind::AllBlank, FaultKind::NotNumeric];

/// 不備の種類ごとの項目の読み取り（宣言順）。`AllBlank` は項目を見ない。
const FAULT_ITEM_READERS: [ItemsReader; 2] = [no_items, listed_items];

/// 項目の読み取りの関数（JSON のオブジェクトから、項目の一覧か拒否を返す）。
type ItemsReader = fn(&Value) -> Result<Vec<HudItem>, Rejection>;

fn no_items(_: &Value) -> Result<Vec<HudItem>, Rejection> {
    Ok(Vec::new())
}

fn listed_items(object: &Value) -> Result<Vec<HudItem>, Rejection> {
    let listed: &Vec<Value> = object
        .get("items")
        .and_then(Value::as_array)
        .ok_or(Rejection::new(RejectKind::UnknownKind))?;
    let mut items: Vec<HudItem> = listed
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .and_then(|raw| WireName::parse(raw).ok())
                .and_then(|name| HudItem::from_wire(&name))
                .ok_or(Rejection::new(RejectKind::UnknownKind))
        })
        .collect::<Result<Vec<HudItem>, Rejection>>()?;
    // 受け取った順ではなく、固定の順で並べて重ねない（B-04）。
    items.sort();
    items.dedup();
    Count::of_len(items.len())
        .occupancy()
        .into_present()
        .map(|()| items)
        .ok_or(Rejection::new(RejectKind::UnknownKind))
}

fn read_finite(object: &Value, make: fn(Finite) -> Box<dyn Instruction>) -> ReadResult {
    number(object, &WireName::new_static("value")).map(make)
}

fn read_heading(object: &Value) -> ReadResult {
    read_finite(object, |value| boxed(HeadingCommand(value)))
}

fn read_depth(object: &Value) -> ReadResult {
    read_finite(object, |value| boxed(DepthCommand(value)))
}

fn read_speed(object: &Value) -> ReadResult {
    read_finite(object, |value| boxed(SpeedCommand(value)))
}

fn read_adjust(object: &Value) -> ReadResult {
    let item_name: WireName = text(object, &WireName::new_static("item"))?;
    let item: HudItem =
        HudItem::from_wire(&item_name).ok_or(Rejection::new(RejectKind::UnknownKind))?;
    let direction_name: WireName = text(object, &WireName::new_static("direction"))?;
    let direction: StepDirection = pick(&DIRECTION_WIRE_NAMES, &DIRECTION_VALUES, &direction_name)
        .ok_or(Rejection::new(RejectKind::UnknownKind))?;
    Ok(boxed(AdjustCommand { item, direction }))
}

fn read_silent(object: &Value) -> ReadResult {
    flag(object, &WireName::new_static("enabled")).map(|enablement| {
        boxed(SilentCommand(
            SILENT_SWITCH_BY_ENABLEMENT[enablement as usize],
        ))
    })
}

fn read_ping(_: &Value) -> ReadResult {
    Ok(boxed(PingCommand))
}

fn read_designate_target(object: &Value) -> ReadResult {
    object
        .get("targetId")
        .and_then(Value::as_u64)
        .and_then(|raw| u32::try_from(raw).ok())
        .and_then(TargetId::new)
        .map(|target| boxed(DesignateTargetCommand(target)))
        .ok_or(Rejection::new(RejectKind::NotFinite))
}

fn read_fire_torpedo(_: &Value) -> ReadResult {
    Ok(boxed(FireTorpedoCommand))
}

fn read_deploy_decoy(_: &Value) -> ReadResult {
    Ok(boxed(DeployDecoyCommand))
}

fn read_start_broadcast(_: &Value) -> ReadResult {
    Ok(boxed(StartBroadcastCommand))
}

fn read_sortie(object: &Value) -> ReadResult {
    let area = object
        .get("areaId")
        .and_then(Value::as_str)
        .ok_or(Rejection::new(RejectKind::UnknownKind))?;
    AreaId::parse(area)
        .map(|area| boxed(SortieCommand(area)))
        .map_err(|_| Rejection::new(RejectKind::UnknownKind))
}

fn read_retry(_: &Value) -> ReadResult {
    Ok(boxed(RetryCommand))
}

fn read_return_to_selection(_: &Value) -> ReadResult {
    Ok(boxed(ReturnToSelectionCommand))
}

fn read_pause(object: &Value) -> ReadResult {
    let trigger: WireName = text(object, &WireName::new_static("trigger"))?;
    pick(&PAUSE_WIRE_NAMES, &PAUSE_TRIGGERS, &trigger)
        .map(|trigger| boxed(PauseCommand(trigger)))
        .ok_or(Rejection::new(RejectKind::UnknownKind))
}

fn read_resume(_: &Value) -> ReadResult {
    Ok(boxed(ResumeCommand))
}

fn read_input_fault(object: &Value) -> ReadResult {
    let fault: WireName = text(object, &WireName::new_static("fault"))?;
    let kind: FaultKind = pick(&FAULT_WIRE_NAMES, &FAULT_KINDS, &fault)
        .ok_or(Rejection::new(RejectKind::UnknownKind))?;
    let items: Vec<HudItem> = FAULT_ITEM_READERS[kind as usize](object)?;
    Ok(boxed(InputFaultCommand { kind, items }))
}

fn read_broadcast_asset(object: &Value) -> ReadResult {
    flag(object, &WireName::new_static("available")).map(|enablement| {
        boxed(BroadcastAssetCommand(
            AVAILABILITY_BY_ENABLEMENT[enablement as usize],
        ))
    })
}

/// 読み取った指示と、その指示のグループ。受付の判定は、このグループで表を引いて行う。
#[derive(Debug)]
pub struct Reading {
    pub group: CommandGroup,
    pub instruction: Box<dyn Instruction>,
}

/// 判定の順 ①種類 ②数値 を済ませる。種類は表から `find` で引き、読み取りの関数で数値を確かめる。
pub fn interpret(raw: RawCommand) -> Result<Reading, Rejection> {
    let object: Value = raw?;
    let kind: WireName = text(&object, &WireName::new_static("kind"))?;
    let row: &CommandRow = COMMAND_TABLE
        .iter()
        .find(|row| row.name.as_str() == kind.as_str())
        .ok_or(Rejection::new(RejectKind::UnknownKind))?;
    (row.read)(&object).map(|instruction| Reading {
        group: row.group,
        instruction,
    })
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
        self.pending.push_back(raw_command(json));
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
        all.extend(std::iter::repeat_n(
            Err(Rejection::new(RejectKind::UnknownKind)),
            oversized.get(),
        ));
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
        let _ = queue.try_borrow_mut().map(|mut queue| queue.push(json));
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
        let _ = queue
            .try_borrow_mut()
            .map(|mut queue| *queue = CommandQueue::default());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 試験用の下令。JSON の文字列を読み、指示の中身（Debug の形）か拒否を返す。
    macro_rules! read {
        ($json:expr) => {
            interpret(raw_command(&WireJson::new(($json).to_string())))
                .map(|reading| format!("{:?}", reading.instruction))
        };
    }

    /// 全部の値を宣言順に並べた配列（BR-01）。値を足すと、下の網羅の `match` のコンパイルが止まる。
    const HUD_ITEMS: [HudItem; 3] = [HudItem::Heading, HudItem::Depth, HudItem::Speed];

    // AC-branching-01 AC-branching-09 BR-01: 値 → 期待する行の中身。表とは別の書き方（網羅の match）で、値ごとの文言を書く
    #[test]
    fn hud_item_label_matches_the_expected_row_for_each_value() {
        for item in HUD_ITEMS {
            let expected: &str = match item {
                HudItem::Heading => "針路",
                HudItem::Depth => "深度",
                HudItem::Speed => "速力",
            };
            assert_eq!(item.label().as_str(), expected, "{item:?}");
        }
    }

    // AC-branching-01 BR-01: 宣言順の添字（`as usize`）が並びの位置と一致する。宣言順の入れ替えを止める（W-08）
    #[test]
    fn hud_items_are_listed_in_declaration_order() {
        for (i, item) in HUD_ITEMS.iter().enumerate() {
            assert_eq!(*item as usize, i, "{item:?} の添字が宣言順と違う");
        }
    }

    // AC-branching-01 BR-01: 値 → 目標の項目。値ごとに同じ名前の項目になる
    #[test]
    fn hud_item_maps_to_the_target_item_of_the_same_name() {
        for item in HUD_ITEMS {
            let expected: TargetItem = match item {
                HudItem::Heading => TargetItem::Heading,
                HudItem::Depth => TargetItem::Depth,
                HudItem::Speed => TargetItem::Speed,
            };
            assert_eq!(item.target_item(), expected, "{item:?}");
        }
    }

    // AC-branching-01 BR-01: 指示の名前 → 値。仕様の名前（heading・depth・speed）だけが引け、それ以外は引けない
    #[test]
    fn hud_item_is_found_only_by_its_wire_name() {
        for (name, expected) in [
            ("heading", Some(HudItem::Heading)),
            ("depth", Some(HudItem::Depth)),
            ("speed", Some(HudItem::Speed)),
            ("Heading", None),
            ("", None),
            ("heading ", None),
            ("pitch", None),
        ] {
            let parsed: Option<HudItem> = WireName::parse(name)
                .ok()
                .and_then(|wire| HudItem::from_wire(&wire));
            assert_eq!(parsed, expected, "{name:?}");
        }
    }

    #[test]
    fn unreadable_and_unknown_are_unknown_kind() {
        let unknown: Rejection = Rejection::new(RejectKind::UnknownKind);
        assert_eq!(read!("{ nope"), Err(unknown.clone()));
        assert_eq!(read!(r#"{"kind": 3}"#), Err(unknown.clone()));
        assert_eq!(read!(r#"{"kind": "Heading", "value": 1}"#), Err(unknown));
    }

    #[test]
    fn numbers_must_be_finite_numbers() {
        let not_finite: Rejection = Rejection::new(RejectKind::NotFinite);
        assert_eq!(
            read!(r#"{"kind": "depth", "value": null}"#),
            Err(not_finite.clone())
        );
        assert_eq!(read!(r#"{"kind": "depth", "value": "5"}"#), Err(not_finite));
        assert!(read!(r#"{"kind": "depth", "value": 5}"#).is_ok());
    }

    #[test]
    fn target_id_needs_a_positive_integer() {
        for raw in ["0", "-1", "1.5", "null"] {
            assert_eq!(
                read!(format!(
                    r#"{{"kind": "designate_target", "targetId": {raw}}}"#
                )),
                Err(Rejection::new(RejectKind::NotFinite))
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
            Ok("InputFaultCommand { kind: NotNumeric, items: [Heading, Speed] }".to_string())
        );
    }

    // AC-branching-01 BR-01: ALL の長さと表の長さ（2.1 の 2 つ目）
    #[test]
    fn hud_item_all_and_label_table_have_the_same_length() {
        assert_eq!(HudItem::ALL.len(), HUD_ITEM_LABELS.len());
        assert_eq!(HudItem::ALL.len(), HUD_ITEM_WIRE_NAMES.len());
    }

    // AC-branching-04 S-3: 真偽の項目が無い・真偽でないときは、今と同じ拒否のまま（偽に倒さない）
    #[test]
    fn missing_or_non_boolean_flags_stay_rejected() {
        let not_finite: Rejection = Rejection::new(RejectKind::NotFinite);
        assert_eq!(read!(r#"{"kind": "silent"}"#), Err(not_finite.clone()));
        assert_eq!(
            read!(r#"{"kind": "silent", "enabled": "true"}"#),
            Err(not_finite.clone())
        );
        assert_eq!(read!(r#"{"kind": "broadcast_asset"}"#), Err(not_finite));
        assert_eq!(
            read!(r#"{"kind": "silent", "enabled": true}"#),
            Ok("SilentCommand(Start)".to_string())
        );
        assert_eq!(
            read!(r#"{"kind": "silent", "enabled": false}"#),
            Ok("SilentCommand(Release)".to_string())
        );
        assert_eq!(
            read!(r#"{"kind": "broadcast_asset", "available": false}"#),
            Ok("BroadcastAssetCommand(Unavailable)".to_string())
        );
    }

    #[test]
    fn crew_group_is_accepted_only_while_running() {
        assert_eq!(
            accepts(CommandGroup::InProgressOnly, PhaseKind::Standby),
            Acceptance::Refused
        );
        assert_eq!(
            accepts(CommandGroup::InProgressOnly, PhaseKind::Running),
            Acceptance::Accepted
        );
        assert_eq!(
            accepts(CommandGroup::MissionDecides, PhaseKind::Standby),
            Acceptance::Accepted
        );
        assert_eq!(
            accepts(CommandGroup::AnyState, PhaseKind::Standby),
            Acceptance::Accepted
        );
    }
}
