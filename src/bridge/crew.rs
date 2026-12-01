//! C-13 クルー報告。出来事から報告の種類・役職・本文を決める純粋な関数。Bevy の World を知らない。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.4、4.3。本文は決めた文言と、数値・既知の列挙値の埋め込みだけで組み立てる。
//! 入力の文字列・例外の文言・内部の名前は埋め込まない（RL-02）。

use std::fmt;

use crate::bridge::commands::CommandRejectReason;
#[cfg(any(test, feature = "test-support"))]
use crate::bridge::commands::HudItem;
use crate::sonar::{SonarEvent, TargetKind};
use crate::submarine::OwnShipEvent;
use crate::submarine::control::{
    CrossingDirection, NavigationMode, RangeAdjustment, SpeedOrder, TargetValue,
};
pub use crate::units::ReportText;
use crate::units::{
    Acceptance, Bearing, Depth, Distance, Finite, FixedText, Heading, NumberText, Speed, TargetId,
    WireName,
};
use crate::uqc::{BroadcastRefusal, UqcEvent};
use crate::weapons::{
    DecoyRefusal, HitEntity, TargetDesignationRefusal, TorpedoRefusal, TorpedoSide, WeaponsEvent,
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
    pub fn wire_name(self) -> WireName {
        match self {
            CrewRole::Helm => WireName::new_static("helm"),
            CrewRole::Sonar => WireName::new_static("sonar"),
            CrewRole::Weapons => WireName::new_static("weapons"),
            CrewRole::Xo => WireName::new_static("xo"),
        }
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
    pub fn wire_name(self) -> WireName {
        let raw = match self {
            ReportKind::AckHeading => "ack_heading",
            ReportKind::AckDepthDive => "ack_depth_dive",
            ReportKind::AckDepthRise => "ack_depth_rise",
            ReportKind::AckDepthHold => "ack_depth_hold",
            ReportKind::AckSpeed => "ack_speed",
            ReportKind::ArrivedHeading => "arrived_heading",
            ReportKind::ArrivedDepth => "arrived_depth",
            ReportKind::ArrivedSpeed => "arrived_speed",
            ReportKind::DepthLimited => "depth_limited",
            ReportKind::HeadingAdjusted => "heading_adjusted",
            ReportKind::DepthAdjusted => "depth_adjusted",
            ReportKind::SpeedAdjusted => "speed_adjusted",
            ReportKind::AckSilentOn => "ack_silent_on",
            ReportKind::AckSilentOff => "ack_silent_off",
            ReportKind::SpeedCapped => "speed_capped",
            ReportKind::AckPing => "ack_ping",
            ReportKind::EchoReturned => "echo_returned",
            ReportKind::BacksideIllumination => "backside_illumination",
            ReportKind::ContactNew => "contact_new",
            ReportKind::ContactLost => "contact_lost",
            ReportKind::TorpedoIncoming => "torpedo_incoming",
            ReportKind::TmaUpdated => "tma_updated",
            ReportKind::ThermoclineCrossedDown => "thermocline_crossed_down",
            ReportKind::ThermoclineCrossedUp => "thermocline_crossed_up",
            ReportKind::DetectedByEnemy => "detected_by_enemy",
            ReportKind::BaffleEntered => "baffle_entered",
            ReportKind::AckTargetDesignated => "ack_target_designated",
            ReportKind::AckTorpedoFire => "ack_torpedo_fire",
            ReportKind::TorpedoNoTarget => "torpedo_no_target",
            ReportKind::TorpedoTargetNotDetected => "torpedo_target_not_detected",
            ReportKind::TorpedoTargetRejected => "torpedo_target_rejected",
            ReportKind::TorpedoEmpty => "torpedo_empty",
            ReportKind::TorpedoHit => "torpedo_hit",
            ReportKind::TorpedoMissed => "torpedo_missed",
            ReportKind::TorpedoTargetLost => "torpedo_target_lost",
            ReportKind::AckDecoy => "ack_decoy",
            ReportKind::DecoyEmpty => "decoy_empty",
            ReportKind::AckBroadcast => "ack_broadcast",
            ReportKind::BroadcastUnavailable => "broadcast_unavailable",
            ReportKind::BroadcastNoEnemy => "broadcast_no_enemy",
            ReportKind::RejectedUnknownKind => "rejected_unknown_kind",
            ReportKind::RejectedNotFinite => "rejected_not_finite",
            ReportKind::RejectedInputBlank => "rejected_input_blank",
            ReportKind::RejectedInputNotNumeric => "rejected_input_not_numeric",
            ReportKind::RejectedMissionState => "rejected_mission_state",
        };
        WireName::new_static(raw)
    }

    pub fn from_wire(name: &WireName) -> Option<ReportKind> {
        ReportKind::ALL
            .into_iter()
            .find(|kind| kind.wire_name() == *name)
    }

    /// 役職の割り当て（要件 9.2 の 13、16、17、19、20）は、この表だけで決める。
    pub fn role(self) -> CrewRole {
        match self {
            ReportKind::AckHeading
            | ReportKind::AckDepthDive
            | ReportKind::AckDepthRise
            | ReportKind::AckDepthHold
            | ReportKind::AckSpeed
            | ReportKind::ArrivedHeading
            | ReportKind::ArrivedDepth
            | ReportKind::ArrivedSpeed
            | ReportKind::DepthLimited
            | ReportKind::HeadingAdjusted
            | ReportKind::DepthAdjusted
            | ReportKind::SpeedAdjusted
            | ReportKind::RejectedUnknownKind
            | ReportKind::RejectedNotFinite
            | ReportKind::RejectedInputBlank
            | ReportKind::RejectedInputNotNumeric => CrewRole::Helm,
            ReportKind::AckSilentOn
            | ReportKind::AckSilentOff
            | ReportKind::SpeedCapped
            | ReportKind::AckBroadcast
            | ReportKind::BroadcastUnavailable
            | ReportKind::BroadcastNoEnemy
            | ReportKind::RejectedMissionState => CrewRole::Xo,
            ReportKind::AckPing
            | ReportKind::EchoReturned
            | ReportKind::BacksideIllumination
            | ReportKind::ContactNew
            | ReportKind::ContactLost
            | ReportKind::TorpedoIncoming
            | ReportKind::TmaUpdated
            | ReportKind::ThermoclineCrossedDown
            | ReportKind::ThermoclineCrossedUp
            | ReportKind::DetectedByEnemy
            | ReportKind::BaffleEntered => CrewRole::Sonar,
            ReportKind::AckTargetDesignated
            | ReportKind::AckTorpedoFire
            | ReportKind::TorpedoNoTarget
            | ReportKind::TorpedoTargetNotDetected
            | ReportKind::TorpedoTargetRejected
            | ReportKind::TorpedoEmpty
            | ReportKind::TorpedoHit
            | ReportKind::TorpedoMissed
            | ReportKind::TorpedoTargetLost
            | ReportKind::AckDecoy
            | ReportKind::DecoyEmpty => CrewRole::Weapons,
        }
    }

    /// 「復唱できません」で始まる報告は `Refused`（AC-019）。それ以外の復唱は `Accepted`。
    pub fn acceptance(self) -> Acceptance {
        match self {
            ReportKind::RejectedUnknownKind
            | ReportKind::RejectedNotFinite
            | ReportKind::RejectedInputBlank
            | ReportKind::RejectedInputNotNumeric
            | ReportKind::RejectedMissionState => Acceptance::Refused,
            _ => Acceptance::Accepted,
        }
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

pub fn acknowledge_silent(mode: NavigationMode) -> CrewReport {
    match mode {
        NavigationMode::Silent => fixed(
            ReportKind::AckSilentOn,
            FixedText::new("静粛航行に移行します"),
        ),
        NavigationMode::Normal => fixed(
            ReportKind::AckSilentOff,
            FixedText::new("静粛航行を解除します"),
        ),
    }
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
fn kind_name(kind: TargetKind) -> Option<FixedText> {
    match kind {
        TargetKind::Unidentified => None,
        TargetKind::Submarine => Some(FixedText::new("潜水艦")),
        TargetKind::SurfaceShip => Some(FixedText::new("水上艦")),
        TargetKind::MerchantShip => Some(FixedText::new("商船")),
        TargetKind::Iceberg => Some(FixedText::new("氷山")),
    }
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
pub fn rejected(reason: &CommandRejectReason) -> CrewReport {
    match reason {
        CommandRejectReason::UnknownKind => fixed(
            ReportKind::RejectedUnknownKind,
            FixedText::new("復唱できません。命令の種類が分かりません"),
        ),
        CommandRejectReason::NotFinite => fixed(
            ReportKind::RejectedNotFinite,
            FixedText::new("復唱できません。数値が正しくありません"),
        ),
        CommandRejectReason::InputBlank => fixed(
            ReportKind::RejectedInputBlank,
            FixedText::new("復唱できません。針路・深度・速力が空欄です"),
        ),
        CommandRejectReason::InputNotNumeric { items } => {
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
        CommandRejectReason::MissionStateMismatch => fixed(
            ReportKind::RejectedMissionState,
            FixedText::new("復唱できません。いまは下令を受け付けられません"),
        ),
    }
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

/// C-05 の出来事。報告にしない出来事は `None`。丸めた下令（`RangeAdjustment` が範囲内でない）は `*_adjusted` を出す。
pub fn from_own_ship(event: &OwnShipEvent) -> Option<CrewReport> {
    match event {
        OwnShipEvent::TargetUpdated {
            new_target,
            current,
            adjustment,
            ..
        } => match (new_target, current) {
            (TargetValue::Heading(target), TargetValue::Heading(now)) => Some(match adjustment {
                RangeAdjustment::InRange => acknowledge_heading(*now, *target),
                RangeAdjustment::Wrapped | RangeAdjustment::Clamped => {
                    heading_adjusted(*now, *target)
                }
            }),
            (TargetValue::Depth(target), TargetValue::Depth(now)) => Some(match adjustment {
                RangeAdjustment::InRange => acknowledge_depth(*now, *target),
                RangeAdjustment::Wrapped | RangeAdjustment::Clamped => depth_adjusted(*target),
            }),
            (TargetValue::Speed(target), _) => Some(match adjustment {
                RangeAdjustment::InRange => acknowledge_speed(*target),
                RangeAdjustment::Wrapped | RangeAdjustment::Clamped => speed_adjusted(*target),
            }),
            _ => None,
        },
        OwnShipEvent::SilentSpeedLimited { limit, .. } => Some(speed_capped(*limit)),
        OwnShipEvent::DepthTargetHeld {
            requested, held, ..
        } => order_as_depth(*requested).map(|asked| depth_limited(asked, *held)),
        OwnShipEvent::ModeChanged(mode) => Some(acknowledge_silent(*mode)),
        OwnShipEvent::Arrived { value, .. } => match value {
            TargetValue::Heading(heading) => Some(arrived_heading(*heading)),
            TargetValue::Depth(depth) => Some(arrived_depth(*depth)),
            TargetValue::Speed(order) => order_as_speed(*order).map(arrived_speed),
        },
        OwnShipEvent::ThermoclineCrossed { direction } => Some(match direction {
            CrossingDirection::UpToDown => thermocline_crossed_down(),
            CrossingDirection::DownToUp => thermocline_crossed_up(),
        }),
        OwnShipEvent::Contacted { .. } => None,
    }
}

/// C-05 の出来事を並びのまま報告にする。深度を端に丸めて海底で留めた下令は、`TargetUpdated` の
/// `new_target` が留めた後の値なので、丸めた後の値は直後の `DepthTargetHeld.requested` から取る。
pub fn from_own_ship_batch(events: &[OwnShipEvent]) -> Vec<CrewReport> {
    let mut reports: Vec<CrewReport> = Vec::new();
    for (index, event) in events.iter().enumerate() {
        let report: Option<CrewReport> = match (event, events.get(index + 1)) {
            (
                OwnShipEvent::TargetUpdated {
                    new_target: TargetValue::Depth(_),
                    adjustment: RangeAdjustment::Clamped,
                    ..
                },
                Some(OwnShipEvent::DepthTargetHeld { requested, .. }),
            ) => order_as_depth(*requested).map(depth_adjusted),
            _ => from_own_ship(event),
        };
        reports.extend(report);
    }
    reports
}

/// C-07 の出来事。
pub fn from_sonar(event: &SonarEvent) -> Option<CrewReport> {
    match event {
        SonarEvent::TargetAcquired { bearing, kind, .. } => {
            Some(contact_new(*bearing, Some(*kind)))
        }
        SonarEvent::TargetLost { target, .. } => Some(contact_lost(*target)),
        SonarEvent::TorpedoInbound { bearing } => Some(torpedo_incoming(*bearing)),
        SonarEvent::EstimateUpdated { target } => Some(tma_updated(*target)),
        SonarEvent::PingEmitted => Some(acknowledge_ping()),
        SonarEvent::EchoReturned {
            bearing, distance, ..
        } => Some(echo_returned(*bearing, *distance)),
        SonarEvent::RearIlluminationJudged { .. } => Some(backside_illumination()),
    }
}

/// C-08 の出来事。設計 3.4 に報告の無いもの（装填中、同時の上限、敵艦の発射、デコイへの命中）は `None`。
pub fn from_weapons(event: &WeaponsEvent) -> Option<CrewReport> {
    match event {
        WeaponsEvent::NoEvent => None,
        WeaponsEvent::TargetDesignated { target } => Some(target_designated(*target)),
        WeaponsEvent::TargetDesignationRefused { reason } => match reason {
            TargetDesignationRefusal::TargetNotDetected => Some(target_rejected()),
        },
        WeaponsEvent::TorpedoFired { side, .. } => match side {
            TorpedoSide::OwnShip => Some(torpedo_fired()),
            TorpedoSide::Enemy => None,
        },
        WeaponsEvent::TorpedoRefused { reason, side } => match (side, reason) {
            (TorpedoSide::Enemy, _) => None,
            (TorpedoSide::OwnShip, TorpedoRefusal::NoTargetDesignated) => Some(fixed(
                ReportKind::TorpedoNoTarget,
                FixedText::new("発射できません。目標が指定されていません"),
            )),
            (TorpedoSide::OwnShip, TorpedoRefusal::TargetNotDetected) => Some(fixed(
                ReportKind::TorpedoTargetNotDetected,
                FixedText::new("発射できません。目標を探知していません"),
            )),
            (TorpedoSide::OwnShip, TorpedoRefusal::NoTorpedoRemaining) => Some(fixed(
                ReportKind::TorpedoEmpty,
                FixedText::new("発射できません。魚雷の残りがありません"),
            )),
            (
                TorpedoSide::OwnShip,
                TorpedoRefusal::Reloading | TorpedoRefusal::TorpedoLimitReached,
            ) => None,
        },
        WeaponsEvent::Hit { hit, side, .. } => match (side, hit) {
            (TorpedoSide::OwnShip, HitEntity::Contact(_)) => Some(torpedo_hit()),
            (TorpedoSide::OwnShip, HitEntity::Decoy(_) | HitEntity::OwnShip)
            | (TorpedoSide::Enemy, _) => None,
        },
        WeaponsEvent::TorpedoEndedWithoutHit { side, .. } => match side {
            TorpedoSide::OwnShip => Some(torpedo_missed()),
            TorpedoSide::Enemy => None,
        },
        WeaponsEvent::TargetLostHeadingToLastPosition { .. } => Some(torpedo_target_lost()),
        WeaponsEvent::DecoyDeployed => Some(decoy_deployed()),
        WeaponsEvent::DecoyRefused { reason } => match reason {
            DecoyRefusal::NoDecoyRemaining => Some(decoy_empty()),
        },
    }
}

/// C-09 の出来事。`Sequence` は中身を順に見る。
pub fn from_uqc(event: &UqcEvent) -> Vec<CrewReport> {
    event
        .iter()
        .filter_map(|single| match single {
            UqcEvent::BroadcastStarted => Some(broadcast_started()),
            UqcEvent::BroadcastRefused { reason } => match reason {
                BroadcastRefusal::MusicUnavailable => Some(broadcast_unavailable()),
                BroadcastRefusal::AlreadyBroadcasting => None,
            },
            UqcEvent::NoEnemyInRange => Some(broadcast_no_enemy()),
            UqcEvent::Sequence(_) | UqcEvent::ReachedEnemy { .. } | UqcEvent::BroadcastEnded => {
                None
            }
        })
        .collect()
}

/// 種類ごとの見本の報告。試験が全種類を数えるために使う。
#[cfg(feature = "test-support")]
pub fn sample_report(kind: ReportKind) -> CrewReport {
    let heading: Heading = Heading::wrap(Finite::from_const(130.0));
    let bearing: Bearing = Bearing::wrap(Finite::from_const(45.0));
    let depth: Depth = Depth::new(Finite::from_const(200.0))
        .unwrap_or_else(|_| unreachable!("見本の深度は 0 以上"));
    let distance: Distance = Distance::new(Finite::from_const(1200.0))
        .unwrap_or_else(|_| unreachable!("見本の距離は 0 以上"));
    let speed: Speed = Speed::new(Finite::from_const(15.0));
    let target: TargetId = TargetId::new(3).unwrap_or_else(|| unreachable!("3 は 1 以上"));
    match kind {
        ReportKind::AckHeading => acknowledge_heading(heading, heading),
        ReportKind::AckDepthDive => {
            acknowledge_depth(Depth::new(Finite::from_const(0.0)).unwrap_or(depth), depth)
        }
        ReportKind::AckDepthRise => {
            acknowledge_depth(depth, Depth::new(Finite::from_const(0.0)).unwrap_or(depth))
        }
        ReportKind::AckDepthHold => acknowledge_depth(depth, depth),
        ReportKind::AckSpeed => acknowledge_speed(
            crate::submarine::control::OrderRanges::speed(Finite::from_const(15.0)).0,
        ),
        ReportKind::ArrivedHeading => arrived_heading(heading),
        ReportKind::ArrivedDepth => arrived_depth(depth),
        ReportKind::ArrivedSpeed => arrived_speed(speed),
        ReportKind::DepthLimited => depth_limited(depth, depth),
        ReportKind::HeadingAdjusted => heading_adjusted(heading, heading),
        ReportKind::DepthAdjusted => depth_adjusted(depth),
        ReportKind::SpeedAdjusted => speed_adjusted(
            crate::submarine::control::OrderRanges::speed(Finite::from_const(30.0)).0,
        ),
        ReportKind::AckSilentOn => acknowledge_silent(NavigationMode::Silent),
        ReportKind::AckSilentOff => acknowledge_silent(NavigationMode::Normal),
        ReportKind::SpeedCapped => speed_capped(speed),
        ReportKind::AckPing => acknowledge_ping(),
        ReportKind::EchoReturned => echo_returned(bearing, distance),
        ReportKind::BacksideIllumination => backside_illumination(),
        ReportKind::ContactNew => contact_new(bearing, None),
        ReportKind::ContactLost => contact_lost(target),
        ReportKind::TorpedoIncoming => torpedo_incoming(bearing),
        ReportKind::TmaUpdated => tma_updated(target),
        ReportKind::ThermoclineCrossedDown => thermocline_crossed_down(),
        ReportKind::ThermoclineCrossedUp => thermocline_crossed_up(),
        ReportKind::DetectedByEnemy => detected_by_enemy(),
        ReportKind::BaffleEntered => baffle_entered(),
        ReportKind::AckTargetDesignated => target_designated(target),
        ReportKind::AckTorpedoFire => torpedo_fired(),
        ReportKind::TorpedoNoTarget => fixed(
            ReportKind::TorpedoNoTarget,
            FixedText::new("発射できません。目標が指定されていません"),
        ),
        ReportKind::TorpedoTargetNotDetected => fixed(
            ReportKind::TorpedoTargetNotDetected,
            FixedText::new("発射できません。目標を探知していません"),
        ),
        ReportKind::TorpedoTargetRejected => target_rejected(),
        ReportKind::TorpedoEmpty => fixed(
            ReportKind::TorpedoEmpty,
            FixedText::new("発射できません。魚雷の残りがありません"),
        ),
        ReportKind::TorpedoHit => torpedo_hit(),
        ReportKind::TorpedoMissed => torpedo_missed(),
        ReportKind::TorpedoTargetLost => torpedo_target_lost(),
        ReportKind::AckDecoy => decoy_deployed(),
        ReportKind::DecoyEmpty => decoy_empty(),
        ReportKind::AckBroadcast => broadcast_started(),
        ReportKind::BroadcastUnavailable => broadcast_unavailable(),
        ReportKind::BroadcastNoEnemy => broadcast_no_enemy(),
        ReportKind::RejectedUnknownKind => rejected(&CommandRejectReason::UnknownKind),
        ReportKind::RejectedNotFinite => rejected(&CommandRejectReason::NotFinite),
        ReportKind::RejectedInputBlank => rejected(&CommandRejectReason::InputBlank),
        ReportKind::RejectedInputNotNumeric => rejected(&CommandRejectReason::InputNotNumeric {
            items: vec![HudItem::Heading, HudItem::Depth],
        }),
        ReportKind::RejectedMissionState => rejected(&CommandRejectReason::MissionStateMismatch),
    }
}

/// 種類ごとの見本の本文。
#[cfg(feature = "test-support")]
pub fn report_text_for_test(kind: ReportKind) -> ReportText {
    sample_report(kind).report_text().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_round_trip_and_are_unique() {
        for kind in ReportKind::ALL {
            assert_eq!(ReportKind::from_wire(&kind.wire_name()), Some(kind));
        }
        let nothing: WireName =
            WireName::parse("nothing").unwrap_or_else(|_| unreachable!("名前の形は正しい"));
        assert_eq!(ReportKind::from_wire(&nothing), None);
    }

    #[test]
    fn not_numeric_names_the_items_with_a_separator() {
        let report: CrewReport = rejected(&CommandRejectReason::InputNotNumeric {
            items: vec![HudItem::Heading, HudItem::Speed],
        });
        assert_eq!(
            report.report_text().as_str(),
            "復唱できません。針路、速力の数値が正しくありません"
        );
    }
}
