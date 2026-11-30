//! C-07 の値の型・列挙・出来事。出典: `docs/detailed-design/acoustics-sonar.md` 2.2、4.1、4.2。

use bevy::prelude::*;

use crate::units::{
    Bearing, Distance, EstimatedPosition, Finite, Heading, Negative, OutOfUnit, TargetId,
};

/// 推定の確からしさ。0 以上 1 以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct EstimateConfidence(f32); // primitive-ok: 型定義に EstimateConfidence の型が無い

impl EstimateConfidence {
    pub fn new(raw: Finite) -> Result<EstimateConfidence, OutOfUnit> {
        if (0.0..=1.0).contains(&raw.get()) { Ok(EstimateConfidence(raw.get())) } else { Err(OutOfUnit) }
    }

    /// 0〜1 の外は端に丸める。
    pub fn saturating(raw: Finite) -> EstimateConfidence {
        EstimateConfidence(raw.get().clamp(0.0, 1.0))
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に EstimateConfidence の型が無い
        self.0
    }
}

/// 推定した目標の速力（kt）。0 以上。後進を表さない。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct EstimatedSpeed(f32); // primitive-ok: 型定義に EstimatedSpeed の型が無い

impl EstimatedSpeed {
    pub fn new(raw: Finite) -> Result<EstimatedSpeed, Negative> {
        if raw.get() >= 0.0 { Ok(EstimatedSpeed(raw.get())) } else { Err(Negative) }
    }

    /// 負は 0 に丸める（後進を表さない）。
    pub fn saturating(raw: Finite) -> EstimatedSpeed {
        EstimatedSpeed(raw.get().max(0.0))
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に EstimatedSpeed の型が無い
        self.0
    }
}

/// 反響が戻るまでの遅れ（秒）。0 より大きい。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct EchoDelay(f32); // primitive-ok: 型定義に EchoDelay の型が無い

impl EchoDelay {
    pub fn new(raw: Finite) -> Result<EchoDelay, Negative> {
        if raw.get() > 0.0 { Ok(EchoDelay(raw.get())) } else { Err(Negative) }
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に EchoDelay の型が無い
        self.0
    }
}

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
    TargetAcquired { target: TargetId, bearing: Bearing, kind: TargetKind },
    TargetLost { target: TargetId, position: Option<EstimatedPosition> },
    TorpedoInbound { bearing: Bearing },
    EstimateUpdated { target: TargetId },
    PingEmitted,
    EchoReturned { target: TargetId, bearing: Bearing, distance: Distance },
    RearIlluminationJudged { target: TargetId },
}
