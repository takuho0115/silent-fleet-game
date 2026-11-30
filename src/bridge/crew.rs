//! C-13 クルー報告。出来事から報告の種類・役職・本文を決める純粋な関数。Bevy の World を知らない。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.4、4.3。本文は決めた文言と、数値・既知の列挙値の埋め込みだけで組み立てる。
//! 入力の文字列・例外の文言・内部の名前は埋め込まない（RL-02）。

use crate::bridge::commands::{CommandRejectReason, HudItem};
use crate::sonar::{SonarEvent, TargetKind};
use crate::submarine::control::{CrossingDirection, NavigationMode, SpeedOrder, TargetValue};
use crate::submarine::OwnShipEvent;
use crate::uqc::{BroadcastRefusal, UqcEvent};
use crate::units::{Bearing, Depth, Distance, Finite, Heading, Speed, TargetId};
use crate::weapons::{DecoyRefusal, HitEntity, TargetDesignationRefusal, TorpedoRefusal, TorpedoSide, WeaponsEvent};

/// 報告する役職。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrewRole {
    Helm,
    Sonar,
    Weapons,
    Xo,
}

impl CrewRole {
    pub fn wire_name(self) -> &'static str { // primitive-ok: ブラウザ側との約束の名前
        match self {
            CrewRole::Helm => "helm",
            CrewRole::Sonar => "sonar",
            CrewRole::Weapons => "weapons",
            CrewRole::Xo => "xo",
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
    pub const ALL: [ReportKind; 42] = [
        ReportKind::AckHeading,
        ReportKind::AckDepthDive,
        ReportKind::AckDepthRise,
        ReportKind::AckDepthHold,
        ReportKind::AckSpeed,
        ReportKind::ArrivedHeading,
        ReportKind::ArrivedDepth,
        ReportKind::ArrivedSpeed,
        ReportKind::DepthLimited,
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
    pub fn wire_name(self) -> &'static str { // primitive-ok: ブラウザ側との約束の名前
        match self {
            ReportKind::AckHeading => "ack_heading",
            ReportKind::AckDepthDive => "ack_depth_dive",
            ReportKind::AckDepthRise => "ack_depth_rise",
            ReportKind::AckDepthHold => "ack_depth_hold",
            ReportKind::AckSpeed => "ack_speed",
            ReportKind::ArrivedHeading => "arrived_heading",
            ReportKind::ArrivedDepth => "arrived_depth",
            ReportKind::ArrivedSpeed => "arrived_speed",
            ReportKind::DepthLimited => "depth_limited",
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
        }
    }

    pub fn from_wire(name: &str) -> Option<ReportKind> { // primitive-ok: ブラウザ側との約束の名前
        ReportKind::ALL.into_iter().find(|kind| kind.wire_name() == name)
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

    /// 「復唱できません」で始まる報告か（AC-019）。
    pub fn is_rejection(self) -> bool { // primitive-ok: 真偽の判定結果
        matches!(
            self,
            ReportKind::RejectedUnknownKind
                | ReportKind::RejectedNotFinite
                | ReportKind::RejectedInputBlank
                | ReportKind::RejectedInputNotNumeric
                | ReportKind::RejectedMissionState
        )
    }
}

/// 本文の文字数の上限。
const REPORT_TEXT_MAX_CHARS: usize = 120; // primitive-ok: 設計 4.1 の制約

/// 本文が 1〜120 文字でないことを表す失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadReportText;

/// 報告の本文。1〜120 文字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportText(String); // primitive-ok: 型の中身

impl ReportText {
    pub fn new(raw: &str) -> Result<ReportText, BadReportText> { // primitive-ok: 生成関数の入力
        let length: usize = raw.chars().count(); // primitive-ok: 文字数の検査
        if (1..=REPORT_TEXT_MAX_CHARS).contains(&length) {
            Ok(ReportText(raw.to_owned()))
        } else {
            Err(BadReportText)
        }
    }

    pub fn as_str(&self) -> &str { // primitive-ok: 型の中身
        &self.0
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

    pub fn text(&self) -> &str { // primitive-ok: 本文
        self.text.as_str()
    }

    pub fn report_text(&self) -> &ReportText {
        &self.text
    }
}

/// 固定の文言か、埋め込み済みの本文から報告を作る。長さが外れたときは本文を「了解」に置き換える。
fn report(kind: ReportKind, body: String) -> CrewReport { // primitive-ok: 本文の組み立て
    let text: ReportText = ReportText::new(&body).unwrap_or_else(|_| ReportText(String::from("了解")));
    CrewReport { kind, text }
}

fn fixed(kind: ReportKind, body: &str) -> CrewReport { // primitive-ok: 本文の組み立て
    report(kind, body.to_owned())
}

/// 整数に丸めて書く。
fn whole(raw: f32) -> String { // primitive-ok: 本文の組み立て
    format!("{}", raw.round() as i64)
}

/// 3 桁で書く。丸めて 360 になるときは 000。
fn three_digits(raw: f32) -> String { // primitive-ok: 本文の組み立て
    format!("{:03}", (raw.round() as i64).rem_euclid(360))
}

// ---- C-05 自艦 -----------------------------------------------------------------------

/// 引数は (現在の針路, 目標針路)。現在値からの短い向きが右なら面舵、左なら取舵。
pub fn acknowledge_heading(current: Heading, target: Heading) -> CrewReport {
    let call: &str = if current.delta_to(target).get() >= 0.0 { "面舵" } else { "取舵" }; // primitive-ok: 本文の固定の文言
    report(ReportKind::AckHeading, format!("{call}、針路 {} ヨーソロー", three_digits(target.get())))
}

/// 引数は (現在の深度, 目標深度)。
pub fn acknowledge_depth(current: Depth, target: Depth) -> CrewReport {
    let value: String = whole(target.get()); // primitive-ok: 本文の組み立て
    let difference: f32 = target.get() - current.get(); // primitive-ok: 計算の途中値
    if difference.abs() < f32::EPSILON {
        report(ReportKind::AckDepthHold, format!("深度 {value} を維持します"))
    } else if difference > 0.0 {
        report(ReportKind::AckDepthDive, format!("深度 {value} まで潜航します"))
    } else {
        report(ReportKind::AckDepthRise, format!("深度 {value} まで浮上します"))
    }
}

pub fn acknowledge_speed(target: SpeedOrder) -> CrewReport {
    report(ReportKind::AckSpeed, format!("速力 {} ノット、ヨーソロー", whole(target.get())))
}

pub fn arrived_heading(value: Heading) -> CrewReport {
    report(ReportKind::ArrivedHeading, format!("針路 {} に達しました", three_digits(value.get())))
}

pub fn arrived_depth(value: Depth) -> CrewReport {
    report(ReportKind::ArrivedDepth, format!("深度 {} に達しました", whole(value.get())))
}

pub fn arrived_speed(value: Speed) -> CrewReport {
    report(ReportKind::ArrivedSpeed, format!("速力 {} ノットに達しました", whole(value.get())))
}

/// 引数は (要求値, 留めた値)。
pub fn depth_limited(requested: Depth, held: Depth) -> CrewReport {
    report(
        ReportKind::DepthLimited,
        format!("深度 {} には達せません。深度 {} に留めます", whole(requested.get()), whole(held.get())),
    )
}

pub fn acknowledge_silent(mode: NavigationMode) -> CrewReport {
    match mode {
        NavigationMode::Silent => fixed(ReportKind::AckSilentOn, "静粛航行に移行します"),
        NavigationMode::Normal => fixed(ReportKind::AckSilentOff, "静粛航行を解除します"),
    }
}

pub fn speed_capped(limit: Speed) -> CrewReport {
    report(ReportKind::SpeedCapped, format!("静粛航行中のため、速力は {} ノットに制限します", whole(limit.get())))
}

pub fn thermocline_crossed_down() -> CrewReport {
    fixed(ReportKind::ThermoclineCrossedDown, "サーモクラインを下へ抜けました")
}

pub fn thermocline_crossed_up() -> CrewReport {
    fixed(ReportKind::ThermoclineCrossedUp, "サーモクラインを上へ抜けました")
}

// ---- C-07 ソナー・C-04 探知 --------------------------------------------------------------

pub fn acknowledge_ping() -> CrewReport {
    fixed(ReportKind::AckPing, "ピン打ちます")
}

pub fn echo_returned(bearing: Bearing, distance: Distance) -> CrewReport {
    report(
        ReportKind::EchoReturned,
        format!("方位 {}、距離 {} m に反響があります", three_digits(bearing.get()), whole(distance.get())),
    )
}

pub fn backside_illumination() -> CrewReport {
    fixed(ReportKind::BacksideIllumination, "背後からの照射です")
}

/// 種別名は C-07 の種別の列挙値ごとに引く。`match` はワイルドカードなしの網羅にする。
fn kind_name(kind: TargetKind) -> Option<&'static str> { // primitive-ok: 本文の固定の文言
    match kind {
        TargetKind::Unidentified => None,
        TargetKind::Submarine => Some("潜水艦"),
        TargetKind::SurfaceShip => Some("水上艦"),
        TargetKind::MerchantShip => Some("商船"),
        TargetKind::Iceberg => Some("氷山"),
    }
}

/// 種別が特定できていない（`None` か `Unidentified`）ときは「音源」と書く。
pub fn contact_new(bearing: Bearing, kind: Option<TargetKind>) -> CrewReport {
    let name: &str = kind.and_then(kind_name).unwrap_or("音源"); // primitive-ok: 本文の固定の文言
    report(ReportKind::ContactNew, format!("方位 {}、{name}を探知しました", three_digits(bearing.get())))
}

pub fn contact_lost(target: TargetId) -> CrewReport {
    report(ReportKind::ContactLost, format!("目標 {} の探知を失いました", target.get()))
}

pub fn torpedo_incoming(bearing: Bearing) -> CrewReport {
    report(ReportKind::TorpedoIncoming, format!("方位 {}、魚雷が接近中です", three_digits(bearing.get())))
}

pub fn tma_updated(target: TargetId) -> CrewReport {
    report(ReportKind::TmaUpdated, format!("目標 {}、解析を更新しました", target.get()))
}

pub fn detected_by_enemy() -> CrewReport {
    fixed(ReportKind::DetectedByEnemy, "敵に探知されました")
}

pub fn baffle_entered() -> CrewReport {
    fixed(ReportKind::BaffleEntered, "敵艦の後方の死角に入りました")
}

// ---- C-08 兵装・C-09 放送 ----------------------------------------------------------------

pub fn target_designated(target: TargetId) -> CrewReport {
    report(ReportKind::AckTargetDesignated, format!("目標 {}、指定しました", target.get()))
}

pub fn target_rejected() -> CrewReport {
    fixed(ReportKind::TorpedoTargetRejected, "目標を指定できません。探知中の目標ではありません")
}

pub fn torpedo_fired() -> CrewReport {
    fixed(ReportKind::AckTorpedoFire, "魚雷、発射します")
}

pub fn torpedo_hit() -> CrewReport {
    fixed(ReportKind::TorpedoHit, "魚雷、命中しました")
}

pub fn torpedo_missed() -> CrewReport {
    fixed(ReportKind::TorpedoMissed, "魚雷は目標に届きませんでした")
}

pub fn torpedo_target_lost() -> CrewReport {
    fixed(ReportKind::TorpedoTargetLost, "目標を見失いました。最後の位置へ向かいます")
}

pub fn decoy_deployed() -> CrewReport {
    fixed(ReportKind::AckDecoy, "デコイ、放出します")
}

pub fn decoy_empty() -> CrewReport {
    fixed(ReportKind::DecoyEmpty, "放出できません。デコイの残りがありません")
}

pub fn broadcast_started() -> CrewReport {
    fixed(ReportKind::AckBroadcast, "UQC で放送を始めます")
}

pub fn broadcast_unavailable() -> CrewReport {
    fixed(ReportKind::BroadcastUnavailable, "放送できません。曲を再生できません")
}

pub fn broadcast_no_enemy() -> CrewReport {
    fixed(ReportKind::BroadcastNoEnemy, "放送は敵に届いていません")
}

// ---- C-12 拒否 ---------------------------------------------------------------------------

/// 下令を受け付けられなかったときの報告。「復唱できません」で始まるのはこの 5 つだけ。
pub fn rejected(reason: &CommandRejectReason) -> CrewReport {
    match reason {
        CommandRejectReason::UnknownKind => {
            fixed(ReportKind::RejectedUnknownKind, "復唱できません。命令の種類が分かりません")
        }
        CommandRejectReason::NotFinite => fixed(ReportKind::RejectedNotFinite, "復唱できません。数値が正しくありません"),
        CommandRejectReason::InputBlank => {
            fixed(ReportKind::RejectedInputBlank, "復唱できません。針路・深度・速力が空欄です")
        }
        CommandRejectReason::InputNotNumeric { items } => {
            let names: Vec<&str> = items.iter().map(|item| item.label()).collect(); // primitive-ok: 本文の組み立て
            report(
                ReportKind::RejectedInputNotNumeric,
                format!("復唱できません。{}の数値が正しくありません", names.join("、")),
            )
        }
        CommandRejectReason::MissionStateMismatch => {
            fixed(ReportKind::RejectedMissionState, "復唱できません。いまは下令を受け付けられません")
        }
    }
}

// ---- 出来事 → 報告 -----------------------------------------------------------------------

fn order_as_speed(order: SpeedOrder) -> Option<Speed> {
    Finite::new(order.get()).ok().map(Speed::new)
}

fn order_as_depth(order: crate::units::DepthOrder) -> Option<Depth> {
    Finite::new(order.get()).ok().and_then(|raw| Depth::new(raw).ok())
}

/// C-05 の出来事。報告にしない出来事は `None`。
pub fn from_own_ship(event: &OwnShipEvent) -> Option<CrewReport> {
    match event {
        OwnShipEvent::TargetUpdated { new_target, current, .. } => match (new_target, current) {
            (TargetValue::Heading(target), TargetValue::Heading(now)) => Some(acknowledge_heading(*now, *target)),
            (TargetValue::Depth(target), TargetValue::Depth(now)) => Some(acknowledge_depth(*now, *target)),
            (TargetValue::Speed(target), _) => Some(acknowledge_speed(*target)),
            _ => None,
        },
        OwnShipEvent::SilentSpeedLimited { limit, .. } => Some(speed_capped(*limit)),
        OwnShipEvent::DepthTargetHeld { requested, held, .. } => {
            order_as_depth(*requested).map(|asked| depth_limited(asked, *held))
        }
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

/// C-07 の出来事。
pub fn from_sonar(event: &SonarEvent) -> Option<CrewReport> {
    match event {
        SonarEvent::TargetAcquired { bearing, kind, .. } => Some(contact_new(*bearing, Some(*kind))),
        SonarEvent::TargetLost { target, .. } => Some(contact_lost(*target)),
        SonarEvent::TorpedoInbound { bearing } => Some(torpedo_incoming(*bearing)),
        SonarEvent::EstimateUpdated { target } => Some(tma_updated(*target)),
        SonarEvent::PingEmitted => Some(acknowledge_ping()),
        SonarEvent::EchoReturned { bearing, distance, .. } => Some(echo_returned(*bearing, *distance)),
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
            (TorpedoSide::OwnShip, TorpedoRefusal::NoTargetDesignated) => {
                Some(fixed(ReportKind::TorpedoNoTarget, "発射できません。目標が指定されていません"))
            }
            (TorpedoSide::OwnShip, TorpedoRefusal::TargetNotDetected) => {
                Some(fixed(ReportKind::TorpedoTargetNotDetected, "発射できません。目標を探知していません"))
            }
            (TorpedoSide::OwnShip, TorpedoRefusal::NoTorpedoRemaining) => {
                Some(fixed(ReportKind::TorpedoEmpty, "発射できません。魚雷の残りがありません"))
            }
            (TorpedoSide::OwnShip, TorpedoRefusal::Reloading | TorpedoRefusal::TorpedoLimitReached) => None,
        },
        WeaponsEvent::Hit { hit, side, .. } => match (side, hit) {
            (TorpedoSide::OwnShip, HitEntity::Contact(_)) => Some(torpedo_hit()),
            (TorpedoSide::OwnShip, HitEntity::Decoy(_) | HitEntity::OwnShip) | (TorpedoSide::Enemy, _) => None,
        },
        WeaponsEvent::TorpedoEndedWithoutHit { side, .. } => match side {
            TorpedoSide::OwnShip => Some(torpedo_missed()),
            TorpedoSide::Enemy => None,
        },
        WeaponsEvent::TargetLostHeadingToLastPosition { .. } => Some(torpedo_target_lost()),
        WeaponsEvent::DecoyDeployed => Some(decoy_deployed()),
        WeaponsEvent::DecoyRefused { reason } => match reason {
            DecoyRefusal::NoDecoyRemaining => Some(decoy_empty()),
            DecoyRefusal::DecoyLimitReached => None,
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
            UqcEvent::Sequence(_) | UqcEvent::ReachedEnemy { .. } | UqcEvent::BroadcastEnded => None,
        })
        .collect()
}

/// 種類ごとの見本の報告。試験が全種類を数えるために使う。
#[cfg(feature = "test-support")]
pub fn sample_report(kind: ReportKind) -> CrewReport {
    let raw = |value: f32| Finite::new(value).unwrap_or_else(|_| unreachable!("見本の値は有限")); // primitive-ok: 試験用の値
    let heading: Heading = Heading::wrap(raw(130.0));
    let bearing: Bearing = Bearing::wrap(raw(45.0));
    let depth: Depth = Depth::new(raw(200.0)).unwrap_or_else(|_| unreachable!("見本の深度は 0 以上"));
    let distance: Distance = Distance::new(raw(1200.0)).unwrap_or_else(|_| unreachable!("見本の距離は 0 以上"));
    let speed: Speed = Speed::new(raw(15.0));
    let target: TargetId = TargetId::new(3).unwrap_or_else(|| unreachable!("3 は 1 以上"));
    match kind {
        ReportKind::AckHeading => acknowledge_heading(heading, heading),
        ReportKind::AckDepthDive => acknowledge_depth(Depth::new(raw(0.0)).unwrap_or(depth), depth),
        ReportKind::AckDepthRise => acknowledge_depth(depth, Depth::new(raw(0.0)).unwrap_or(depth)),
        ReportKind::AckDepthHold => acknowledge_depth(depth, depth),
        ReportKind::AckSpeed => acknowledge_speed(crate::submarine::control::OrderRanges::speed(raw(15.0))),
        ReportKind::ArrivedHeading => arrived_heading(heading),
        ReportKind::ArrivedDepth => arrived_depth(depth),
        ReportKind::ArrivedSpeed => arrived_speed(speed),
        ReportKind::DepthLimited => depth_limited(depth, depth),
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
        ReportKind::TorpedoNoTarget => fixed(ReportKind::TorpedoNoTarget, "発射できません。目標が指定されていません"),
        ReportKind::TorpedoTargetNotDetected => {
            fixed(ReportKind::TorpedoTargetNotDetected, "発射できません。目標を探知していません")
        }
        ReportKind::TorpedoTargetRejected => target_rejected(),
        ReportKind::TorpedoEmpty => fixed(ReportKind::TorpedoEmpty, "発射できません。魚雷の残りがありません"),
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
        ReportKind::RejectedInputNotNumeric => {
            rejected(&CommandRejectReason::InputNotNumeric { items: vec![HudItem::Heading, HudItem::Depth] })
        }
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
            assert_eq!(ReportKind::from_wire(kind.wire_name()), Some(kind));
        }
        assert_eq!(ReportKind::from_wire("nothing"), None);
    }

    #[test]
    fn not_numeric_names_the_items_with_a_separator() {
        let report: CrewReport = rejected(&CommandRejectReason::InputNotNumeric {
            items: vec![HudItem::Heading, HudItem::Speed],
        });
        assert_eq!(report.text(), "復唱できません。針路、速力の数値が正しくありません");
    }
}
