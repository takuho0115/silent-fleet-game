//! C-13 クルー報告。出来事から報告の種類・役職・本文を決める純粋な関数。Bevy の World を知らない。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.4、4.3。本文は決めた文言と、数値・既知の列挙値の埋め込みだけで組み立てる。
//! 入力の文字列・例外の文言・内部の名前は埋め込まない（RL-02）。

use std::fmt;

#[cfg(feature = "test-support")]
use crate::bridge::commands::RejectKind;
use crate::bridge::commands::{HudItem, Rejection};
use crate::sonar::{
    EchoReturned, EstimateUpdated, PingEmitted, RearIlluminationJudged, SonarReceiver,
    TargetAcquired, TargetKind, TargetLost, TorpedoInbound,
};
use crate::submarine::control::{DepthOrder, NavigationMode, SpeedOrder};
use crate::submarine::{
    Contacted, DepthArrived, DepthTargetHeld, DepthTargetUpdated, HeadingArrived,
    HeadingTargetUpdated, ModeChanged, OwnShipFact, OwnShipReceiver, SilentSpeedLimited,
    SpeedArrived, SpeedTargetUpdated, ThermoclineCrossed,
};
use crate::units::Gate;
pub use crate::units::ReportText;
use crate::units::{
    Acceptance, Bearing, Depth, Distance, Finite, FixedText, Heading, NumberText, Speed, TargetId,
    WireName,
};
use crate::uqc::{
    BroadcastEnded, BroadcastRefused, BroadcastStarted, NoEnemyInRange, ReachedEnemy, UqcReceiver,
};
use crate::weapons::{
    DecoyDeployed, DecoyRefused, HitContact, HitDecoy, HitOwnShip, TargetDesignated,
    TargetDesignationRefused, TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit,
    TorpedoFired, TorpedoRefused, WeaponsReceiver,
};

/// 文字列の組み立てを `ReportText` に包む。長さが範囲の外なら `ReportText::compose` が「了解」に置き換える。
macro_rules! report_text {
    ($($arg:tt)*) => {
        ReportText::compose(format!($($arg)*))
    };
}

impl fmt::Display for FixedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for NumberText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 報告する役職。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrewRole {
    Helm,
    Sonar,
    Weapons,
    Xo,
}

impl CrewRole {
    /// 役職の名前。添字は宣言順（BR-01）。
    const WIRE_NAMES: [WireName; 4] = [
        WireName::new_static("helm"),
        WireName::new_static("sonar"),
        WireName::new_static("weapons"),
        WireName::new_static("xo"),
    ];

    pub fn wire_name(self) -> WireName {
        Self::WIRE_NAMES[self as usize].clone()
    }
}

/// 報告の種類（3.4 の `kind` の値すべて）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    AckHeading,
    AckDepthDive,
    AckDepthRise,
    AckDepthHold,
    AckSpeed,
    ArrivedHeading,
    ArrivedDepth,
    ArrivedSpeed,
    DepthLimited,
    HeadingAdjusted,
    DepthAdjusted,
    SpeedAdjusted,
    AckSilentOn,
    AckSilentOff,
    SpeedCapped,
    AckPing,
    EchoReturned,
    BacksideIllumination,
    ContactNew,
    ContactLost,
    TorpedoIncoming,
    TmaUpdated,
    ThermoclineCrossedDown,
    ThermoclineCrossedUp,
    DetectedByEnemy,
    BaffleEntered,
    AckTargetDesignated,
    AckTorpedoFire,
    TorpedoNoTarget,
    TorpedoTargetNotDetected,
    TorpedoTargetRejected,
    TorpedoEmpty,
    TorpedoHit,
    TorpedoMissed,
    TorpedoTargetLost,
    AckDecoy,
    DecoyEmpty,
    AckBroadcast,
    BroadcastUnavailable,
    BroadcastNoEnemy,
    RejectedUnknownKind,
    RejectedNotFinite,
    RejectedInputBlank,
    RejectedInputNotNumeric,
    RejectedMissionState,
}

impl ReportKind {
    pub const ALL: [ReportKind; 45] = [
        ReportKind::AckHeading,
        ReportKind::AckDepthDive,
        ReportKind::AckDepthRise,
        ReportKind::AckDepthHold,
        ReportKind::AckSpeed,
        ReportKind::ArrivedHeading,
        ReportKind::ArrivedDepth,
        ReportKind::ArrivedSpeed,
        ReportKind::DepthLimited,
        ReportKind::HeadingAdjusted,
        ReportKind::DepthAdjusted,
        ReportKind::SpeedAdjusted,
        ReportKind::AckSilentOn,
        ReportKind::AckSilentOff,
        ReportKind::SpeedCapped,
        ReportKind::AckPing,
        ReportKind::EchoReturned,
        ReportKind::BacksideIllumination,
        ReportKind::ContactNew,
        ReportKind::ContactLost,
        ReportKind::TorpedoIncoming,
        ReportKind::TmaUpdated,
        ReportKind::ThermoclineCrossedDown,
        ReportKind::ThermoclineCrossedUp,
        ReportKind::DetectedByEnemy,
        ReportKind::BaffleEntered,
        ReportKind::AckTargetDesignated,
        ReportKind::AckTorpedoFire,
        ReportKind::TorpedoNoTarget,
        ReportKind::TorpedoTargetNotDetected,
        ReportKind::TorpedoTargetRejected,
        ReportKind::TorpedoEmpty,
        ReportKind::TorpedoHit,
        ReportKind::TorpedoMissed,
        ReportKind::TorpedoTargetLost,
        ReportKind::AckDecoy,
        ReportKind::DecoyEmpty,
        ReportKind::AckBroadcast,
        ReportKind::BroadcastUnavailable,
        ReportKind::BroadcastNoEnemy,
        ReportKind::RejectedUnknownKind,
        ReportKind::RejectedNotFinite,
        ReportKind::RejectedInputBlank,
        ReportKind::RejectedInputNotNumeric,
        ReportKind::RejectedMissionState,
    ];

    /// JSON の `kind` の値（snake_case）。相互の変換はここと `from_wire` の 1 か所に持つ。
    /// `kind` の名前。添字は `ALL` と同じ宣言順（BR-01）。
    const NAMES: [WireName; 45] = [
        WireName::new_static("ack_heading"),
        WireName::new_static("ack_depth_dive"),
        WireName::new_static("ack_depth_rise"),
        WireName::new_static("ack_depth_hold"),
        WireName::new_static("ack_speed"),
        WireName::new_static("arrived_heading"),
        WireName::new_static("arrived_depth"),
        WireName::new_static("arrived_speed"),
        WireName::new_static("depth_limited"),
        WireName::new_static("heading_adjusted"),
        WireName::new_static("depth_adjusted"),
        WireName::new_static("speed_adjusted"),
        WireName::new_static("ack_silent_on"),
        WireName::new_static("ack_silent_off"),
        WireName::new_static("speed_capped"),
        WireName::new_static("ack_ping"),
        WireName::new_static("echo_returned"),
        WireName::new_static("backside_illumination"),
        WireName::new_static("contact_new"),
        WireName::new_static("contact_lost"),
        WireName::new_static("torpedo_incoming"),
        WireName::new_static("tma_updated"),
        WireName::new_static("thermocline_crossed_down"),
        WireName::new_static("thermocline_crossed_up"),
        WireName::new_static("detected_by_enemy"),
        WireName::new_static("baffle_entered"),
        WireName::new_static("ack_target_designated"),
        WireName::new_static("ack_torpedo_fire"),
        WireName::new_static("torpedo_no_target"),
        WireName::new_static("torpedo_target_not_detected"),
        WireName::new_static("torpedo_target_rejected"),
        WireName::new_static("torpedo_empty"),
        WireName::new_static("torpedo_hit"),
        WireName::new_static("torpedo_missed"),
        WireName::new_static("torpedo_target_lost"),
        WireName::new_static("ack_decoy"),
        WireName::new_static("decoy_empty"),
        WireName::new_static("ack_broadcast"),
        WireName::new_static("broadcast_unavailable"),
        WireName::new_static("broadcast_no_enemy"),
        WireName::new_static("rejected_unknown_kind"),
        WireName::new_static("rejected_not_finite"),
        WireName::new_static("rejected_input_blank"),
        WireName::new_static("rejected_input_not_numeric"),
        WireName::new_static("rejected_mission_state"),
    ];

    /// 役職の割り当て（`ALL` と同じ宣言順。要件 9.2 の 13、16、17、19、20）。
    const ROLES: [CrewRole; 45] = [
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Xo,
        CrewRole::Xo,
        CrewRole::Xo,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Sonar,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Weapons,
        CrewRole::Xo,
        CrewRole::Xo,
        CrewRole::Xo,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Helm,
        CrewRole::Xo,
    ];

    /// 「復唱できません」で始まる報告の表（`ALL` と同じ宣言順。AC-019）。
    const ACCEPTANCES: [Acceptance; 45] = [
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Accepted,
        Acceptance::Refused,
        Acceptance::Refused,
        Acceptance::Refused,
        Acceptance::Refused,
        Acceptance::Refused,
    ];

    /// JSON の `kind` の値（snake_case）。相互の変換はここと `from_wire` の 1 か所に持つ。
    pub fn wire_name(self) -> WireName {
        Self::NAMES[self as usize].clone()
    }

    pub fn from_wire(name: &WireName) -> Option<ReportKind> {
        ReportKind::ALL
            .into_iter()
            .find(|kind| kind.wire_name() == *name)
    }

    /// 役職の割り当て（要件 9.2 の 13、16、17、19、20）は、この表だけで決める。
    pub fn role(self) -> CrewRole {
        Self::ROLES[self as usize]
    }

    /// 「復唱できません」で始まる報告は `Refused`（AC-019）。それ以外の復唱は `Accepted`。
    pub fn acceptance(self) -> Acceptance {
        Self::ACCEPTANCES[self as usize]
    }
}

/// 出来事 1 件から決めた報告。時刻は持たない（C-14 が NTF-04 を作るときに付ける）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewReport {
    kind: ReportKind,
    text: ReportText,
}

impl CrewReport {
    pub fn kind(&self) -> ReportKind {
        self.kind
    }

    pub fn role(&self) -> CrewRole {
        self.kind.role()
    }

    pub fn report_text(&self) -> &ReportText {
        &self.text
    }
}

/// 報告を作る。本文は `ReportText` で受け、長さの検査はその生成関数が行う。
fn report(kind: ReportKind, text: ReportText) -> CrewReport {
    CrewReport { kind, text }
}

fn fixed(kind: ReportKind, body: FixedText) -> CrewReport {
    report(kind, ReportText::compose(body.as_str().to_owned()))
}

/// 値を整数に丸めて書く（表示の型）。
trait WholeText {
    fn whole_text(self) -> NumberText;
}

macro_rules! whole_text_impl {
    ($($ty:ty),*) => {
        $(impl WholeText for $ty {
            fn whole_text(self) -> NumberText {
                NumberText::whole(Finite::or_zero(self.get()))
            }
        })*
    };
}

whole_text_impl!(Depth, Speed, Distance, SpeedOrder);

/// 方位を 3 桁で書く。丸めて 360 になるときは 000。針路は `Bearing::from` で方位にしてから書く。
fn three_digits(bearing: Bearing) -> NumberText {
    NumberText::three_digits(bearing)
}

// ---- C-05 自艦 -----------------------------------------------------------------------

/// 引数は (現在の針路, 目標針路)。現在値からの短い向きが右なら面舵、左なら取舵。
pub fn acknowledge_heading(current: Heading, target: Heading) -> CrewReport {
    let call: FixedText = turn_call(current, target);
    report(
        ReportKind::AckHeading,
        report_text!(
            "{call}、針路 {} ヨーソロー",
            three_digits(Bearing::from(target))
        ),
    )
}

fn turn_call(current: Heading, target: Heading) -> FixedText {
    if current.delta_to(target).get() >= 0.0 {
        FixedText::new("面舵")
    } else {
        FixedText::new("取舵")
    }
}

/// 引数は (現在の深度, 目標深度)。
pub fn acknowledge_depth(current: Depth, target: Depth) -> CrewReport {
    let value: NumberText = target.whole_text();
    let difference = current.delta_to(target);
    if difference.get().abs() < f32::EPSILON {
        report(
            ReportKind::AckDepthHold,
            report_text!("深度 {value} を維持します"),
        )
    } else if difference.get() > 0.0 {
        report(
            ReportKind::AckDepthDive,
            report_text!("深度 {value} まで潜航します"),
        )
    } else {
        report(
            ReportKind::AckDepthRise,
            report_text!("深度 {value} まで浮上します"),
        )
    }
}

pub fn acknowledge_speed(target: SpeedOrder) -> CrewReport {
    report(
        ReportKind::AckSpeed,
        report_text!("速力 {} ノット、ヨーソロー", target.whole_text()),
    )
}

pub fn arrived_heading(value: Heading) -> CrewReport {
    report(
        ReportKind::ArrivedHeading,
        report_text!("針路 {} に達しました", three_digits(Bearing::from(value))),
    )
}

pub fn arrived_depth(value: Depth) -> CrewReport {
    report(
        ReportKind::ArrivedDepth,
        report_text!("深度 {} に達しました", value.whole_text()),
    )
}

pub fn arrived_speed(value: Speed) -> CrewReport {
    report(
        ReportKind::ArrivedSpeed,
        report_text!("速力 {} ノットに達しました", value.whole_text()),
    )
}

/// 引数は (要求値, 留めた値)。
pub fn depth_limited(requested: Depth, held: Depth) -> CrewReport {
    report(
        ReportKind::DepthLimited,
        report_text!(
            "深度 {} には達せません。深度 {} に留めます",
            requested.whole_text(),
            held.whole_text()
        ),
    )
}

/// 針路を 0 以上 360 未満に折り返した下令の復唱（引数は (現在の針路, 折り返した後の目標)）。
pub fn heading_adjusted(current: Heading, target: Heading) -> CrewReport {
    let call: FixedText = turn_call(current, target);
    report(
        ReportKind::HeadingAdjusted,
        report_text!(
            "{call}、針路 {} ヨーソロー。範囲外のため折り返しました",
            three_digits(Bearing::from(target))
        ),
    )
}

/// 深度を端に丸めた下令の復唱（引数は丸めた後の目標）。
pub fn depth_adjusted(clamped: Depth) -> CrewReport {
    report(
        ReportKind::DepthAdjusted,
        report_text!(
            "範囲外のため、深度 {} に調整して受け付けました",
            clamped.whole_text()
        ),
    )
}

/// 速力を端に丸めた下令の復唱（引数は丸めた後の目標）。
pub fn speed_adjusted(clamped: SpeedOrder) -> CrewReport {
    report(
        ReportKind::SpeedAdjusted,
        report_text!(
            "範囲外のため、速力 {} ノットに調整して受け付けました",
            clamped.whole_text()
        ),
    )
}

/// 航行モードごとの報告（`NavigationMode` の宣言順。Normal が先、Silent が後）。
const SILENT_REPORTS: [(ReportKind, FixedText); 2] = [
    (
        ReportKind::AckSilentOff,
        FixedText::new("静粛航行を解除します"),
    ),
    (
        ReportKind::AckSilentOn,
        FixedText::new("静粛航行に移行します"),
    ),
];

pub fn acknowledge_silent(mode: NavigationMode) -> CrewReport {
    let (kind, text): (ReportKind, FixedText) = SILENT_REPORTS[mode as usize];
    fixed(kind, text)
}

pub fn speed_capped(limit: Speed) -> CrewReport {
    report(
        ReportKind::SpeedCapped,
        report_text!(
            "静粛航行中のため、速力は {} ノットに制限します",
            limit.whole_text()
        ),
    )
}

pub fn thermocline_crossed_down() -> CrewReport {
    fixed(
        ReportKind::ThermoclineCrossedDown,
        FixedText::new("サーモクラインを下へ抜けました"),
    )
}

pub fn thermocline_crossed_up() -> CrewReport {
    fixed(
        ReportKind::ThermoclineCrossedUp,
        FixedText::new("サーモクラインを上へ抜けました"),
    )
}

// ---- C-07 ソナー・C-04 探知 --------------------------------------------------------------

pub fn acknowledge_ping() -> CrewReport {
    fixed(ReportKind::AckPing, FixedText::new("ピン打ちます"))
}

pub fn echo_returned(bearing: Bearing, distance: Distance) -> CrewReport {
    report(
        ReportKind::EchoReturned,
        report_text!(
            "方位 {}、距離 {} m に反響があります",
            three_digits(bearing),
            distance.whole_text()
        ),
    )
}

pub fn backside_illumination() -> CrewReport {
    fixed(
        ReportKind::BacksideIllumination,
        FixedText::new("背後からの照射です"),
    )
}

/// 種別名は C-07 の種別の列挙値ごとに引く。`match` はワイルドカードなしの網羅にする。
/// 種別名の表（`TargetKind` の宣言順。`Unidentified` は名前を持たない）。
const KIND_NAMES: [Option<FixedText>; 5] = [
    None,
    Some(FixedText::new("潜水艦")),
    Some(FixedText::new("水上艦")),
    Some(FixedText::new("商船")),
    Some(FixedText::new("氷山")),
];

fn kind_name(kind: TargetKind) -> Option<FixedText> {
    KIND_NAMES[kind as usize]
}

/// 種別が特定できていない（`None` か `Unidentified`）ときは「音源」と書く。
pub fn contact_new(bearing: Bearing, kind: Option<TargetKind>) -> CrewReport {
    let name: FixedText = kind.and_then(kind_name).unwrap_or(FixedText::new("音源"));
    report(
        ReportKind::ContactNew,
        report_text!("方位 {}、{name}を探知しました", three_digits(bearing)),
    )
}

pub fn contact_lost(target: TargetId) -> CrewReport {
    report(
        ReportKind::ContactLost,
        report_text!("目標 {} の探知を失いました", target.get()),
    )
}

pub fn torpedo_incoming(bearing: Bearing) -> CrewReport {
    report(
        ReportKind::TorpedoIncoming,
        report_text!("方位 {}、魚雷が接近中です", three_digits(bearing)),
    )
}

pub fn tma_updated(target: TargetId) -> CrewReport {
    report(
        ReportKind::TmaUpdated,
        report_text!("目標 {}、解析を更新しました", target.get()),
    )
}

pub fn detected_by_enemy() -> CrewReport {
    fixed(
        ReportKind::DetectedByEnemy,
        FixedText::new("敵に探知されました"),
    )
}

pub fn baffle_entered() -> CrewReport {
    fixed(
        ReportKind::BaffleEntered,
        FixedText::new("敵艦の後方の死角に入りました"),
    )
}

// ---- C-08 兵装・C-09 放送 ----------------------------------------------------------------

pub fn target_designated(target: TargetId) -> CrewReport {
    report(
        ReportKind::AckTargetDesignated,
        report_text!("目標 {}、指定しました", target.get()),
    )
}

pub fn target_rejected() -> CrewReport {
    fixed(
        ReportKind::TorpedoTargetRejected,
        FixedText::new("目標を指定できません。探知中の目標ではありません"),
    )
}

pub fn torpedo_fired() -> CrewReport {
    fixed(
        ReportKind::AckTorpedoFire,
        FixedText::new("魚雷、発射します"),
    )
}

pub fn torpedo_hit() -> CrewReport {
    fixed(ReportKind::TorpedoHit, FixedText::new("魚雷、命中しました"))
}

pub fn torpedo_missed() -> CrewReport {
    fixed(
        ReportKind::TorpedoMissed,
        FixedText::new("魚雷は目標に届きませんでした"),
    )
}

pub fn torpedo_target_lost() -> CrewReport {
    fixed(
        ReportKind::TorpedoTargetLost,
        FixedText::new("目標を見失いました。最後の位置へ向かいます"),
    )
}

pub fn decoy_deployed() -> CrewReport {
    fixed(ReportKind::AckDecoy, FixedText::new("デコイ、放出します"))
}

pub fn decoy_empty() -> CrewReport {
    fixed(
        ReportKind::DecoyEmpty,
        FixedText::new("放出できません。デコイの残りがありません"),
    )
}

pub fn broadcast_started() -> CrewReport {
    fixed(
        ReportKind::AckBroadcast,
        FixedText::new("UQC で放送を始めます"),
    )
}

pub fn broadcast_unavailable() -> CrewReport {
    fixed(
        ReportKind::BroadcastUnavailable,
        FixedText::new(
            "放送できません。放送用の曲を読み込めていないため、この任務では放送を使えません",
        ),
    )
}

pub fn broadcast_no_enemy() -> CrewReport {
    fixed(
        ReportKind::BroadcastNoEnemy,
        FixedText::new("放送は敵に届いていません"),
    )
}

// ---- C-12 拒否 ---------------------------------------------------------------------------

/// 下令を受け付けられなかったときの報告。「復唱できません」で始まるのはこの 5 つだけ。
pub fn rejected(rejection: &Rejection) -> CrewReport {
    REJECTION_REPORTS[rejection.kind() as usize](rejection.items())
}

/// 拒否の種類ごとの報告（`RejectKind` の宣言順）。項目を使うのは `InputNotNumeric` だけ。
const REJECTION_REPORTS: [fn(&[HudItem]) -> CrewReport; 5] = [
    reject_unknown_kind,
    reject_not_finite,
    reject_input_blank,
    reject_input_not_numeric,
    reject_mission_state,
];

fn reject_unknown_kind(_: &[HudItem]) -> CrewReport {
    fixed(
        ReportKind::RejectedUnknownKind,
        FixedText::new("復唱できません。命令の種類が分かりません"),
    )
}

fn reject_not_finite(_: &[HudItem]) -> CrewReport {
    fixed(
        ReportKind::RejectedNotFinite,
        FixedText::new("復唱できません。数値が正しくありません"),
    )
}

fn reject_input_blank(_: &[HudItem]) -> CrewReport {
    fixed(
        ReportKind::RejectedInputBlank,
        FixedText::new("復唱できません。針路・深度・速力が空欄です"),
    )
}

fn reject_input_not_numeric(items: &[HudItem]) -> CrewReport {
    let names = items
        .iter()
        .map(|item| item.label().as_str())
        .collect::<Vec<_>>()
        .join("、");
    report(
        ReportKind::RejectedInputNotNumeric,
        report_text!("復唱できません。{}の数値が正しくありません", names),
    )
}

fn reject_mission_state(_: &[HudItem]) -> CrewReport {
    fixed(
        ReportKind::RejectedMissionState,
        FixedText::new("復唱できません。いまは下令を受け付けられません"),
    )
}

// ---- 出来事 → 報告 -----------------------------------------------------------------------

fn order_as_speed(order: SpeedOrder) -> Option<Speed> {
    Finite::new(order.get()).ok().map(Speed::new)
}

fn order_as_depth(order: crate::units::DepthOrder) -> Option<Depth> {
    Finite::new(order.get())
        .ok()
        .and_then(|raw| Depth::new(raw).ok())
}

/// 針路の目標の報告。丸めの種類ごとに 1 件（添字は `RangeAdjustment` の宣言順）。
const HEADING_TARGET_REPORTS: [fn(&HeadingTargetUpdated) -> CrewReport; 3] = [
    |event| acknowledge_heading(event.current, event.new_target),
    |event| heading_adjusted(event.current, event.new_target),
    |event| heading_adjusted(event.current, event.new_target),
];

/// 深度の目標の報告（添字は `RangeAdjustment` の宣言順）。`held` は並びの次が `DepthTargetHeld` のときの要求で、
/// 端に丸めて海底で留めた下令は、丸める前の要求を報告に使う。
type DepthTargetReport = fn(&DepthTargetUpdated, Option<DepthOrder>) -> Option<CrewReport>;
const DEPTH_TARGET_REPORTS: [DepthTargetReport; 3] = [
    |event, _| Some(acknowledge_depth(event.current, event.new_target)),
    |event, _| Some(depth_adjusted(event.new_target)),
    |event, held| {
        held.map_or_else(
            || Some(depth_adjusted(event.new_target)),
            |requested| order_as_depth(requested).map(depth_adjusted),
        )
    },
];

/// 速力の目標の報告（添字は `RangeAdjustment` の宣言順）。
const SPEED_TARGET_REPORTS: [fn(&SpeedTargetUpdated) -> CrewReport; 3] = [
    |event| acknowledge_speed(event.new_target),
    |event| speed_adjusted(event.new_target),
    |event| speed_adjusted(event.new_target),
];

/// サーモクラインの通過の報告（添字は `CrossingDirection` の宣言順）。
const THERMOCLINE_REPORTS: [fn() -> CrewReport; 2] =
    [thermocline_crossed_down, thermocline_crossed_up];

/// 並びの次の出来事が `DepthTargetHeld` のときに、その要求を取る受け手。
#[derive(Debug, Default)]
struct HeldRequest {
    requested: Option<DepthOrder>,
}

impl OwnShipReceiver for HeldRequest {
    fn heading_target_updated(&mut self, _event: &HeadingTargetUpdated) {}
    fn depth_target_updated(&mut self, _event: &DepthTargetUpdated) {}
    fn speed_target_updated(&mut self, _event: &SpeedTargetUpdated) {}
    fn silent_speed_limited(&mut self, _event: &SilentSpeedLimited) {}
    fn depth_target_held(&mut self, event: &DepthTargetHeld) {
        self.requested = Some(event.requested);
    }
    fn mode_changed(&mut self, _event: &ModeChanged) {}
    fn heading_arrived(&mut self, _event: &HeadingArrived) {}
    fn depth_arrived(&mut self, _event: &DepthArrived) {}
    fn speed_arrived(&mut self, _event: &SpeedArrived) {}
    fn thermocline_crossed(&mut self, _event: &ThermoclineCrossed) {}
    fn contacted(&mut self, _event: &Contacted) {}
}

/// C-05 の出来事から報告を決める受け手。出来事 1 件につき報告 0 件か 1 件。報告にしない出来事は 0 件。
struct OwnShipReport {
    held: Option<DepthOrder>,
    report: Option<CrewReport>,
}

impl OwnShipReceiver for OwnShipReport {
    fn heading_target_updated(&mut self, event: &HeadingTargetUpdated) {
        self.report = Some(HEADING_TARGET_REPORTS[event.adjustment as usize](event));
    }

    fn depth_target_updated(&mut self, event: &DepthTargetUpdated) {
        self.report = DEPTH_TARGET_REPORTS[event.adjustment as usize](event, self.held);
    }

    fn speed_target_updated(&mut self, event: &SpeedTargetUpdated) {
        self.report = Some(SPEED_TARGET_REPORTS[event.adjustment as usize](event));
    }

    fn silent_speed_limited(&mut self, event: &SilentSpeedLimited) {
        self.report = Some(speed_capped(event.limit));
    }

    fn depth_target_held(&mut self, event: &DepthTargetHeld) {
        self.report = order_as_depth(event.requested).map(|asked| depth_limited(asked, event.held));
    }

    fn mode_changed(&mut self, event: &ModeChanged) {
        self.report = Some(acknowledge_silent(event.mode));
    }

    fn heading_arrived(&mut self, event: &HeadingArrived) {
        self.report = Some(arrived_heading(event.heading));
    }

    fn depth_arrived(&mut self, event: &DepthArrived) {
        self.report = Some(arrived_depth(event.depth));
    }

    fn speed_arrived(&mut self, event: &SpeedArrived) {
        self.report = order_as_speed(event.speed).map(arrived_speed);
    }

    fn thermocline_crossed(&mut self, event: &ThermoclineCrossed) {
        self.report = Some(THERMOCLINE_REPORTS[event.direction as usize]());
    }

    fn contacted(&mut self, _event: &Contacted) {}
}

/// 1 件の出来事の報告。`held` は並びの次の出来事が `DepthTargetHeld` のときの要求。
fn report_of(event: &dyn OwnShipFact, held: Option<DepthOrder>) -> Option<CrewReport> {
    let mut reporter: OwnShipReport = OwnShipReport { held, report: None };
    event.deliver(&mut reporter);
    reporter.report
}

/// C-05 の出来事を並びのまま報告にする。深度を端に丸めて海底で留めた下令は、`DepthTargetUpdated` の
/// `new_target` が留めた後の値なので、丸めた後の値は直後の `DepthTargetHeld.requested` から取る。
pub fn from_own_ship_batch(events: &[Box<dyn OwnShipFact>]) -> Vec<CrewReport> {
    events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            let next_held: Option<DepthOrder> = events
                .get(index + 1)
                .and_then(|next| held_request_of(next.as_ref()));
            report_of(event.as_ref(), next_held)
        })
        .collect()
}

fn held_request_of(event: &dyn OwnShipFact) -> Option<DepthOrder> {
    let mut probe: HeldRequest = HeldRequest::default();
    event.deliver(&mut probe);
    probe.requested
}

/// C-07 の出来事から報告を決める受け手。出来事 1 件につき報告 0 件か 1 件。
/// 場合ごとに報告を 1 件書く。通知（発信・反響）は publisher が同じ出来事から別に出す。
#[derive(Default)]
pub struct SonarCrew {
    reports: Vec<CrewReport>,
}

impl SonarCrew {
    /// 受けた出来事の報告を、受けた順に返す。
    pub fn into_reports(self) -> Vec<CrewReport> {
        self.reports
    }
}

impl SonarReceiver for SonarCrew {
    fn target_acquired(&mut self, event: &TargetAcquired) {
        self.reports
            .push(contact_new(event.bearing, Some(event.kind)));
    }

    fn target_lost(&mut self, event: &TargetLost) {
        self.reports.push(contact_lost(event.target));
    }

    fn torpedo_inbound(&mut self, event: &TorpedoInbound) {
        self.reports.push(torpedo_incoming(event.bearing));
    }

    fn estimate_updated(&mut self, event: &EstimateUpdated) {
        self.reports.push(tma_updated(event.target));
    }

    fn ping_emitted(&mut self, _event: &PingEmitted) {
        self.reports.push(acknowledge_ping());
    }

    fn echo_returned(&mut self, event: &EchoReturned) {
        self.reports
            .push(echo_returned(event.bearing, event.distance));
    }

    fn rear_illumination_judged(&mut self, _event: &RearIlluminationJudged) {
        self.reports.push(backside_illumination());
    }
}

/// 発射の拒否の理由ごとの報告（自艦の発射だけ）。添字は `TorpedoRefusal` の宣言順。報告の無い理由は `None`。
const TORPEDO_REFUSAL_REPORTS: [Option<fn() -> CrewReport>; 5] = [
    Some(torpedo_no_target_report),
    Some(torpedo_not_detected_report),
    Some(torpedo_empty_report),
    None,
    None,
];

fn torpedo_no_target_report() -> CrewReport {
    fixed(
        ReportKind::TorpedoNoTarget,
        FixedText::new("発射できません。目標が指定されていません"),
    )
}

fn torpedo_not_detected_report() -> CrewReport {
    fixed(
        ReportKind::TorpedoTargetNotDetected,
        FixedText::new("発射できません。目標を探知していません"),
    )
}

fn torpedo_empty_report() -> CrewReport {
    fixed(
        ReportKind::TorpedoEmpty,
        FixedText::new("発射できません。魚雷の残りがありません"),
    )
}

/// C-08 の出来事から報告を決める受け手。出来事 1 件につき報告 0 件か 1 件。
/// 設計 3.4 に報告の無いもの（装填中、同時の上限、敵艦の発射、デコイへの命中、自艦への命中）は報告を出さない。
#[derive(Default)]
pub struct WeaponsCrew {
    reports: Vec<CrewReport>,
}

impl WeaponsCrew {
    /// 受けた出来事の報告を、受けた順に返す。
    pub fn into_reports(self) -> Vec<CrewReport> {
        self.reports
    }
}

impl WeaponsReceiver for WeaponsCrew {
    fn target_designated(&mut self, event: &TargetDesignated) {
        self.reports.push(target_designated(event.target));
    }

    fn target_designation_refused(&mut self, _event: &TargetDesignationRefused) {
        self.reports.push(target_rejected());
    }

    fn torpedo_fired(&mut self, event: &TorpedoFired) {
        event
            .side
            .gate()
            .into_iter()
            .for_each(|()| self.reports.push(torpedo_fired()));
    }

    fn torpedo_refused(&mut self, event: &TorpedoRefused) {
        event
            .side
            .gate()
            .and_then(|()| TORPEDO_REFUSAL_REPORTS[event.reason as usize])
            .into_iter()
            .for_each(|report| self.reports.push(report()));
    }

    fn hit_decoy(&mut self, _event: &HitDecoy) {}

    fn hit_contact(&mut self, event: &HitContact) {
        event
            .side
            .gate()
            .into_iter()
            .for_each(|()| self.reports.push(torpedo_hit()));
    }

    fn hit_own_ship(&mut self, _event: &HitOwnShip) {}

    fn torpedo_ended_without_hit(&mut self, event: &TorpedoEndedWithoutHit) {
        event
            .side
            .gate()
            .into_iter()
            .for_each(|()| self.reports.push(torpedo_missed()));
    }

    fn target_lost_heading_to_last_position(&mut self, _event: &TargetLostHeadingToLastPosition) {
        self.reports.push(torpedo_target_lost());
    }

    fn decoy_deployed(&mut self, _event: &DecoyDeployed) {
        self.reports.push(decoy_deployed());
    }

    fn decoy_refused(&mut self, _event: &DecoyRefused) {
        self.reports.push(decoy_empty());
    }
}

/// C-09 の出来事を報告にする受け手。放送の開始・曲が使えない拒否・届く敵が無い場合を報告にする。
#[derive(Default)]
pub struct UqcCrew {
    reports: Vec<CrewReport>,
}

impl UqcCrew {
    /// 受けた出来事の報告を、受けた順に返す。
    pub fn into_reports(self) -> Vec<CrewReport> {
        self.reports
    }
}

impl UqcReceiver for UqcCrew {
    fn broadcast_started(&mut self, _event: &BroadcastStarted) {
        self.reports.push(broadcast_started());
    }

    fn broadcast_refused(&mut self, event: &BroadcastRefused) {
        event
            .reason
            .gate()
            .into_iter()
            .for_each(|()| self.reports.push(broadcast_unavailable()));
    }

    fn reached_enemy(&mut self, _event: &ReachedEnemy) {}

    fn no_enemy_in_range(&mut self, _event: &NoEnemyInRange) {
        self.reports.push(broadcast_no_enemy());
    }

    fn broadcast_ended(&mut self, _event: &BroadcastEnded) {}
}

/// 見本の報告を作る材料。種類によらず同じ値を渡す。
#[cfg(feature = "test-support")]
struct SampleInputs {
    heading: Heading,
    bearing: Bearing,
    depth: Depth,
    distance: Distance,
    speed: Speed,
    target: TargetId,
}

/// 種類ごとの見本を作る関数の表。添字は `ReportKind` の宣言順（`ReportKind::ALL` と同じ並び）。
#[cfg(feature = "test-support")]
const SAMPLE_BUILDERS: [fn(&SampleInputs) -> CrewReport; 45] = [
    |s| acknowledge_heading(s.heading, s.heading),
    |s| {
        acknowledge_depth(
            Depth::new(Finite::from_const(0.0)).unwrap_or(s.depth),
            s.depth,
        )
    },
    |s| {
        acknowledge_depth(
            s.depth,
            Depth::new(Finite::from_const(0.0)).unwrap_or(s.depth),
        )
    },
    |s| acknowledge_depth(s.depth, s.depth),
    |_| {
        acknowledge_speed(crate::submarine::control::OrderRanges::speed(Finite::from_const(15.0)).0)
    },
    |s| arrived_heading(s.heading),
    |s| arrived_depth(s.depth),
    |s| arrived_speed(s.speed),
    |s| depth_limited(s.depth, s.depth),
    |s| heading_adjusted(s.heading, s.heading),
    |s| depth_adjusted(s.depth),
    |_| speed_adjusted(crate::submarine::control::OrderRanges::speed(Finite::from_const(30.0)).0),
    |_| acknowledge_silent(NavigationMode::Silent),
    |_| acknowledge_silent(NavigationMode::Normal),
    |s| speed_capped(s.speed),
    |_| acknowledge_ping(),
    |s| echo_returned(s.bearing, s.distance),
    |_| backside_illumination(),
    |s| contact_new(s.bearing, None),
    |s| contact_lost(s.target),
    |s| torpedo_incoming(s.bearing),
    |s| tma_updated(s.target),
    |_| thermocline_crossed_down(),
    |_| thermocline_crossed_up(),
    |_| detected_by_enemy(),
    |_| baffle_entered(),
    |s| target_designated(s.target),
    |_| torpedo_fired(),
    |_| {
        fixed(
            ReportKind::TorpedoNoTarget,
            FixedText::new("発射できません。目標が指定されていません"),
        )
    },
    |_| {
        fixed(
            ReportKind::TorpedoTargetNotDetected,
            FixedText::new("発射できません。目標を探知していません"),
        )
    },
    |_| target_rejected(),
    |_| {
        fixed(
            ReportKind::TorpedoEmpty,
            FixedText::new("発射できません。魚雷の残りがありません"),
        )
    },
    |_| torpedo_hit(),
    |_| torpedo_missed(),
    |_| torpedo_target_lost(),
    |_| decoy_deployed(),
    |_| decoy_empty(),
    |_| broadcast_started(),
    |_| broadcast_unavailable(),
    |_| broadcast_no_enemy(),
    |_| rejected(&Rejection::new(RejectKind::UnknownKind)),
    |_| rejected(&Rejection::new(RejectKind::NotFinite)),
    |_| rejected(&Rejection::new(RejectKind::InputBlank)),
    |_| {
        rejected(&Rejection::with_items(
            RejectKind::InputNotNumeric,
            vec![HudItem::Heading, HudItem::Depth],
        ))
    },
    |_| rejected(&Rejection::new(RejectKind::MissionStateMismatch)),
];

/// 種類ごとの見本の報告。試験が全種類を数えるために使う。
#[cfg(feature = "test-support")]
pub fn sample_report(kind: ReportKind) -> CrewReport {
    let inputs: SampleInputs = SampleInputs {
        heading: Heading::wrap(Finite::from_const(130.0)),
        bearing: Bearing::wrap(Finite::from_const(45.0)),
        depth: Depth::from_const(200.0),
        distance: Distance::from_const(1200.0),
        speed: Speed::new(Finite::from_const(15.0)),
        target: TargetId::from_const(3),
    };
    SAMPLE_BUILDERS[kind as usize](&inputs)
}

/// 種類ごとの見本の本文。
#[cfg(feature = "test-support")]
pub fn report_text_for_test(kind: ReportKind) -> ReportText {
    sample_report(kind).report_text().clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::commands::RejectKind;

    #[test]
    fn wire_names_round_trip_and_are_unique() {
        for kind in ReportKind::ALL {
            assert_eq!(ReportKind::from_wire(&kind.wire_name()), Some(kind));
        }
        let nothing: WireName =
            WireName::parse("nothing").unwrap_or_else(|_| unreachable!("名前の形は正しい"));
        assert_eq!(ReportKind::from_wire(&nothing), None);
    }

    /// 役職を宣言順に並べた配列（BR-01）。値を足すと、下の網羅の `match` のコンパイルが止まる。
    const ROLES: [CrewRole; 4] = [
        CrewRole::Helm,
        CrewRole::Sonar,
        CrewRole::Weapons,
        CrewRole::Xo,
    ];

    // AC-branching-01 AC-branching-09 BR-01: 値 → 期待する名前（NTF-04 の role。bridge.md 3 章）。表とは別の書き方で書く
    #[test]
    fn crew_role_wire_name_matches_the_spec_for_each_value() {
        for role in ROLES {
            let expected: &str = match role {
                CrewRole::Helm => "helm",
                CrewRole::Sonar => "sonar",
                CrewRole::Weapons => "weapons",
                CrewRole::Xo => "xo",
            };
            assert_eq!(role.wire_name().as_str(), expected, "{role:?}");
        }
    }

    // AC-branching-01 BR-01 W-08: 宣言順の添字（`as usize`）が並びの位置と一致する
    #[test]
    fn crew_roles_are_listed_in_declaration_order() {
        for (i, role) in ROLES.iter().enumerate() {
            assert_eq!(*role as usize, i, "{role:?} の添字が宣言順と違う");
        }
    }

    /// 報告の表の期待値（bridge.md 3.4 の表の行を宣言順に写したもの。表とは別に書く）。
    /// 並びは `ReportKind::ALL` と同じ。組は（種類、`kind` の名前、`role` の名前、拒否か）。
    const SPEC_REPORTS: [(ReportKind, &str, &str, bool); 45] = [
        (ReportKind::AckHeading, "ack_heading", "helm", false),
        (ReportKind::AckDepthDive, "ack_depth_dive", "helm", false),
        (ReportKind::AckDepthRise, "ack_depth_rise", "helm", false),
        (ReportKind::AckDepthHold, "ack_depth_hold", "helm", false),
        (ReportKind::AckSpeed, "ack_speed", "helm", false),
        (ReportKind::ArrivedHeading, "arrived_heading", "helm", false),
        (ReportKind::ArrivedDepth, "arrived_depth", "helm", false),
        (ReportKind::ArrivedSpeed, "arrived_speed", "helm", false),
        (ReportKind::DepthLimited, "depth_limited", "helm", false),
        (
            ReportKind::HeadingAdjusted,
            "heading_adjusted",
            "helm",
            false,
        ),
        (ReportKind::DepthAdjusted, "depth_adjusted", "helm", false),
        (ReportKind::SpeedAdjusted, "speed_adjusted", "helm", false),
        (ReportKind::AckSilentOn, "ack_silent_on", "xo", false),
        (ReportKind::AckSilentOff, "ack_silent_off", "xo", false),
        (ReportKind::SpeedCapped, "speed_capped", "xo", false),
        (ReportKind::AckPing, "ack_ping", "sonar", false),
        (ReportKind::EchoReturned, "echo_returned", "sonar", false),
        (
            ReportKind::BacksideIllumination,
            "backside_illumination",
            "sonar",
            false,
        ),
        (ReportKind::ContactNew, "contact_new", "sonar", false),
        (ReportKind::ContactLost, "contact_lost", "sonar", false),
        (
            ReportKind::TorpedoIncoming,
            "torpedo_incoming",
            "sonar",
            false,
        ),
        (ReportKind::TmaUpdated, "tma_updated", "sonar", false),
        (
            ReportKind::ThermoclineCrossedDown,
            "thermocline_crossed_down",
            "sonar",
            false,
        ),
        (
            ReportKind::ThermoclineCrossedUp,
            "thermocline_crossed_up",
            "sonar",
            false,
        ),
        (
            ReportKind::DetectedByEnemy,
            "detected_by_enemy",
            "sonar",
            false,
        ),
        (ReportKind::BaffleEntered, "baffle_entered", "sonar", false),
        (
            ReportKind::AckTargetDesignated,
            "ack_target_designated",
            "weapons",
            false,
        ),
        (
            ReportKind::AckTorpedoFire,
            "ack_torpedo_fire",
            "weapons",
            false,
        ),
        (
            ReportKind::TorpedoNoTarget,
            "torpedo_no_target",
            "weapons",
            false,
        ),
        (
            ReportKind::TorpedoTargetNotDetected,
            "torpedo_target_not_detected",
            "weapons",
            false,
        ),
        (
            ReportKind::TorpedoTargetRejected,
            "torpedo_target_rejected",
            "weapons",
            false,
        ),
        (ReportKind::TorpedoEmpty, "torpedo_empty", "weapons", false),
        (ReportKind::TorpedoHit, "torpedo_hit", "weapons", false),
        (
            ReportKind::TorpedoMissed,
            "torpedo_missed",
            "weapons",
            false,
        ),
        (
            ReportKind::TorpedoTargetLost,
            "torpedo_target_lost",
            "weapons",
            false,
        ),
        (ReportKind::AckDecoy, "ack_decoy", "weapons", false),
        (ReportKind::DecoyEmpty, "decoy_empty", "weapons", false),
        (ReportKind::AckBroadcast, "ack_broadcast", "xo", false),
        (
            ReportKind::BroadcastUnavailable,
            "broadcast_unavailable",
            "xo",
            false,
        ),
        (
            ReportKind::BroadcastNoEnemy,
            "broadcast_no_enemy",
            "xo",
            false,
        ),
        (
            ReportKind::RejectedUnknownKind,
            "rejected_unknown_kind",
            "helm",
            true,
        ),
        (
            ReportKind::RejectedNotFinite,
            "rejected_not_finite",
            "helm",
            true,
        ),
        (
            ReportKind::RejectedInputBlank,
            "rejected_input_blank",
            "helm",
            true,
        ),
        (
            ReportKind::RejectedInputNotNumeric,
            "rejected_input_not_numeric",
            "helm",
            true,
        ),
        (
            ReportKind::RejectedMissionState,
            "rejected_mission_state",
            "xo",
            true,
        ),
    ];

    // AC-branching-01 AC-branching-09 BR-01 BR-08: 45 の種類の名前・役職・受理を、仕様の表の行と 1 つずつ比べる
    #[test]
    fn report_table_matches_the_spec_row_for_each_kind() {
        assert_eq!(ReportKind::ALL.len(), SPEC_REPORTS.len());
        for (i, (kind, name, role, refused)) in SPEC_REPORTS.iter().enumerate() {
            assert_eq!(ReportKind::ALL[i], *kind, "{i} 番目の並び");
            assert_eq!(kind.wire_name().as_str(), *name, "kind の名前");
            assert_eq!(kind.role().wire_name().as_str(), *role, "{name} の役職");
            let expected: Acceptance = if *refused {
                Acceptance::Refused
            } else {
                Acceptance::Accepted
            };
            assert_eq!(kind.acceptance(), expected, "{name} の受理");
        }
    }

    // AC-branching-01 BR-01 W-08: 宣言順の添字（`as usize`）が `ALL` の位置と一致し、名前は重ならない
    #[test]
    fn report_kinds_are_listed_in_declaration_order_and_names_are_distinct() {
        for (i, kind) in ReportKind::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, i, "{kind:?} の添字が宣言順と違う");
        }
        let mut names: Vec<String> = ReportKind::ALL
            .iter()
            .map(|kind| kind.wire_name().as_str().to_owned())
            .collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), ReportKind::ALL.len());
    }

    // AC-branching-09: 見本の報告（NTF-04）の kind と role が、表の値と同じ
    #[test]
    fn crew_fixtures_agree_with_the_report_table() {
        let files: [&str; 9] = [
            "ntf-04-crew-ack-heading.json",
            "ntf-04-crew-ack-silent-on.json",
            "ntf-04-crew-contact-new.json",
            "ntf-04-crew-depth-adjusted.json",
            "ntf-04-crew-depth-limited.json",
            "ntf-04-crew-heading-adjusted.json",
            "ntf-04-crew-mission-state-refusal.json",
            "ntf-04-crew-speed-adjusted.json",
            "ntf-04-crew-speed-capped.json",
        ];
        for file in files {
            let path: String = format!(
                "{}/tests/fixtures/bridge/notifications/{file}",
                env!("CARGO_MANIFEST_DIR")
            );
            let text: String = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| unreachable!("{path} を読めない"));
            let body: serde_json::Value =
                serde_json::from_str(&text).unwrap_or_else(|_| unreachable!("{path} は JSON"));
            let kind_name: &str = body["kind"].as_str().unwrap_or_default();
            let role_name: &str = body["role"].as_str().unwrap_or_default();
            let name: WireName = WireName::parse(kind_name)
                .unwrap_or_else(|_| unreachable!("{kind_name} の形は正しい"));
            let kind: ReportKind = ReportKind::from_wire(&name)
                .unwrap_or_else(|| unreachable!("{kind_name} は表に無い"));
            assert_eq!(kind.role().wire_name().as_str(), role_name, "{file}");
        }
    }

    #[test]
    fn not_numeric_names_the_items_with_a_separator() {
        let report: CrewReport = rejected(&Rejection::with_items(
            RejectKind::InputNotNumeric,
            vec![HudItem::Heading, HudItem::Speed],
        ));
        assert_eq!(
            report.report_text().as_str(),
            "復唱できません。針路、速力の数値が正しくありません"
        );
    }
}
