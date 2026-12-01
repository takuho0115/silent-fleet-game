//! C-07 の値の型・列挙・出来事。出典: `docs/detailed-design/acoustics-sonar.md` 2.2、4.1、4.2。
//! 推定の確からしさ・速力・反響の遅れの型は `crate::units` にある（`mod.rs` から再公開する）。

use crate::units::{
    Bearing, Distance, EstimateConfidence, EstimatedPosition, EstimatedSpeed, Gate, Heading,
    TargetId, impl_gate,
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

impl_gate!(DetectionOrigin, [Some(()), None]);

impl DetectionOrigin {
    /// パッシブの側だけ `Some`。
    pub(super) fn passive(self) -> Option<()> {
        self.gate()
    }

    /// 反響の側だけ `Some`。
    pub(super) fn active_echo(self) -> Option<()> {
        self.other()
    }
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

/// C-07 が出す出来事を読む受け手。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
/// 使わない場合は空の実装を書く（場合を足すと、全部の受け手が実装するまでコンパイルが止まる）。
pub trait SonarReceiver {
    fn target_acquired(&mut self, event: &TargetAcquired);
    fn target_lost(&mut self, event: &TargetLost);
    fn torpedo_inbound(&mut self, event: &TorpedoInbound);
    fn estimate_updated(&mut self, event: &EstimateUpdated);
    fn ping_emitted(&mut self, event: &PingEmitted);
    fn echo_returned(&mut self, event: &EchoReturned);
    fn rear_illumination_judged(&mut self, event: &RearIlluminationJudged);
}

/// C-07 が出す出来事の共通の型。出した順に 1 つの `Vec<Box<dyn SonarFact>>` に溜める。
/// 真の位置・距離（反響の測定値を除く）は載せない。
pub trait SonarFact: std::fmt::Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn SonarReceiver);
}

/// 新しい目標の特定が済んだ（`IDENTIFICATION_TIME` を経過した）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetAcquired {
    pub target: TargetId,
    pub bearing: Bearing,
    pub kind: TargetKind,
}

/// 探知中の一覧から外れた。最後に推定した位置を載せる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetLost {
    pub target: TargetId,
    pub position: Option<EstimatedPosition>,
}

/// 自艦に向かう魚雷を探知した。1 本につき 1 回。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TorpedoInbound {
    pub bearing: Bearing,
}

/// 推定を報告する時点になった。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EstimateUpdated {
    pub target: TargetId,
}

/// 発信した瞬間。値は載せない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PingEmitted;

/// 反響が戻った。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoReturned {
    pub target: TargetId,
    pub bearing: Bearing,
    pub distance: Distance,
}

/// 背後からの照射と判定した。反響の戻りと同時に出す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RearIlluminationJudged {
    pub target: TargetId,
}

impl SonarFact for TargetAcquired {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.target_acquired(self);
    }
}

impl SonarFact for TargetLost {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.target_lost(self);
    }
}

impl SonarFact for TorpedoInbound {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.torpedo_inbound(self);
    }
}

impl SonarFact for EstimateUpdated {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.estimate_updated(self);
    }
}

impl SonarFact for PingEmitted {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.ping_emitted(self);
    }
}

impl SonarFact for EchoReturned {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.echo_returned(self);
    }
}

impl SonarFact for RearIlluminationJudged {
    fn deliver(&self, receiver: &mut dyn SonarReceiver) {
        receiver.rear_illumination_judged(self);
    }
}
