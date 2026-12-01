//! C-07 の値の型・列挙・出来事。出典: `docs/detailed-design/acoustics-sonar.md` 2.2、4.1、4.2。
//! 推定の確からしさ・速力・反響の遅れの型は `crate::units` にある（`mod.rs` から再公開する）。

use bevy::prelude::*;

use crate::units::{
    Bearing, Distance, EstimateConfidence, EstimatedPosition, EstimatedSpeed, Heading, TargetId,
};

/// ブラウザ側へ出す目標の種別（2.2.5.1）。この 5 値だけを使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Unidentified,
    Submarine,
    SurfaceShip,
    MerchantShip,
    Iceberg,
}

/// 探知の由来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionOrigin {
    Passive,
    ActiveEcho,
}

/// 推定。まだ無い項目は `None`（0 や空の値で表さない）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TargetEstimate {
    pub position: Option<EstimatedPosition>,
    pub course: Option<Heading>,
    pub speed: Option<EstimatedSpeed>,
}

/// 探知中の目標の一覧の 1 件の読み取り用の写し。真の値を含まない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedTarget {
    pub id: TargetId,
    pub bearing: Bearing,
    pub kind: TargetKind,
    pub origin: DetectionOrigin,
    pub estimate: TargetEstimate,
    pub confidence: EstimateConfidence,
}

/// C-07 が出す出来事。真の位置・距離（反響の測定値を除く）は載せない。
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum SonarEvent {
    TargetAcquired {
        target: TargetId,
        bearing: Bearing,
        kind: TargetKind,
    },
    TargetLost {
        target: TargetId,
        position: Option<EstimatedPosition>,
    },
    TorpedoInbound {
        bearing: Bearing,
    },
    EstimateUpdated {
        target: TargetId,
    },
    PingEmitted,
    EchoReturned {
        target: TargetId,
        bearing: Bearing,
        distance: Distance,
    },
    RearIlluminationJudged {
        target: TargetId,
    },
}
