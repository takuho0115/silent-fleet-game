//! C-04 の値の型・列挙・部品。出典: `docs/detailed-design/acoustics-sonar.md` 2.1、4.1、4.2。

use bevy::prelude::*;

use crate::units::{
    Bearing, Depth, Distance, EchoReturn, Heading, LayerStrength, MaskerRole, Masking, NoiseLevel,
    Position, Speed,
};

pub use crate::units::{BaffleHalfAngle, DetectionThreshold, SignalLevel};

/// 音の種別（要件 9.2 の 13）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Submarine,
    SurfaceShip,
    Helicopter,
    MerchantShip,
    Iceberg,
    Torpedo,
    Decoy,
}

impl SourceKind {
    /// 宣言順の全部の値（表の添字と長さの確認に使う）。
    pub const ALL: [SourceKind; 7] = [
        SourceKind::Submarine,
        SourceKind::SurfaceShip,
        SourceKind::Helicopter,
        SourceKind::MerchantShip,
        SourceKind::Iceberg,
        SourceKind::Torpedo,
        SourceKind::Decoy,
    ];

    /// 音響カモフラージュの陰になれる音源（AC-049）。宣言順の添字で引く。
    pub fn masker_role(self) -> MaskerRole {
        const ROLES: [MaskerRole; 7] = [
            MaskerRole::NonMasker,
            MaskerRole::NonMasker,
            MaskerRole::NonMasker,
            MaskerRole::Masker,
            MaskerRole::Masker,
            MaskerRole::NonMasker,
            MaskerRole::NonMasker,
        ];
        ROLES[self as usize]
    }

    /// アクティブソナーの反響を返す種別（AC-043）。宣言順の添字で引く。
    pub fn returns_echo(self) -> EchoReturn {
        const ECHOES: [EchoReturn; 7] = [
            EchoReturn::Returns,
            EchoReturn::Returns,
            EchoReturn::Silent,
            EchoReturn::Returns,
            EchoReturn::Returns,
            EchoReturn::Silent,
            EchoReturn::Silent,
        ];
        ECHOES[self as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListenerPreset {
    OwnSonar,
    EnemySubmarine,
    EnemySurfaceShip,
    EnemyHelicopter,
}

impl ListenerPreset {
    /// 宣言順の全部の値（表の添字と長さの確認に使う）。
    pub const ALL: [ListenerPreset; 4] = [
        ListenerPreset::OwnSonar,
        ListenerPreset::EnemySubmarine,
        ListenerPreset::EnemySurfaceShip,
        ListenerPreset::EnemyHelicopter,
    ];
}

/// 直前の判定が探知中だったか。`Detected` を先頭（添字 0）に置く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetectionState {
    Detected,
    #[default]
    NotDetected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDetectedReason {
    BelowThreshold,
    InsideBaffle,
    OutOfConsideration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionVerdict {
    Detected,
    NotDetected(NotDetectedReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerRelation {
    SameSide,
    Separated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaffleRelation {
    NoBaffle,
    Outside,
    Inside,
}

impl BaffleRelation {
    /// 死角の中のときだけ `Some(())`。宣言順の添字で引く。
    pub(crate) fn inside(self) -> Option<()> {
        [None, None, Some(())][self as usize]
    }
}

/// 判定の内訳（F-02 の出力）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectionBreakdown {
    pub verdict: DetectionVerdict,
    pub signal: SignalLevel,
    pub required: DetectionThreshold,
    pub layer: LayerRelation,
    pub baffle: BaffleRelation,
    pub masking: Masking,
}

/// 後方の死角。聞き手の真後ろから左右に半角ずつ、最大距離まで。
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct RearBaffle {
    pub(crate) half_angle: BaffleHalfAngle,
    pub(crate) max_distance: Distance,
}

impl RearBaffle {
    pub fn new(half_angle: BaffleHalfAngle, max_distance: Distance) -> RearBaffle {
        RearBaffle {
            half_angle,
            max_distance,
        }
    }
}

/// 聞き手。位置と向きは実体の `Transform` が正で、ここの値は `Transform` が無い入力（純粋関数、試験）に使う。
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    pub(crate) preset: ListenerPreset,
    pub(crate) position: Position,
    pub(crate) heading: Heading,
    pub(crate) rear: Option<RearBaffle>,
}

impl Listener {
    pub fn new(
        preset: ListenerPreset,
        position: Position,
        heading: Heading,
        rear: Option<RearBaffle>,
    ) -> Listener {
        Listener {
            preset,
            position,
            heading,
            rear,
        }
    }

    pub fn preset(&self) -> ListenerPreset {
        self.preset
    }
}

/// 音源。位置は `Listener` と同じ扱い。
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct SoundSource {
    pub(crate) kind: SourceKind,
    pub(crate) position: Position,
    pub(crate) noise: NoiseLevel,
}

impl SoundSource {
    pub fn new(kind: SourceKind, position: Position, noise: NoiseLevel) -> SoundSource {
        SoundSource {
            kind,
            position,
            noise,
        }
    }

    pub fn kind(&self) -> SourceKind {
        self.kind
    }

    pub fn noise(&self) -> NoiseLevel {
        self.noise
    }

    /// 自艦の雑音は毎フレーム C-05 が更新する。
    pub fn set_noise(&mut self, noise: NoiseLevel) {
        self.noise = noise;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thermocline {
    depth: Depth,
    strength: LayerStrength,
}

impl Thermocline {
    pub fn new(depth: Depth, strength: LayerStrength) -> Thermocline {
        Thermocline { depth, strength }
    }

    pub fn depth(self) -> Depth {
        self.depth
    }

    pub fn strength(self) -> LayerStrength {
        self.strength
    }
}

/// 音響カモフラージュの陰になれる雑音源。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Masker {
    pub(crate) position: Position,
    pub(crate) noise: NoiseLevel,
}

impl Masker {
    pub fn new(position: Position, noise: NoiseLevel) -> Masker {
        Masker { position, noise }
    }
}

/// F-02 の環境の入力。層は C-03 から引いた値で、無ければ `None`（強さ 0 とみなす）。
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub(crate) thermocline: Option<Thermocline>,
    pub(crate) maskers: Vec<Masker>,
    pub(crate) previous: DetectionState,
}

impl Environment {
    pub fn new(
        thermocline: Option<Thermocline>,
        maskers: Vec<Masker>,
        previous: DetectionState,
    ) -> Environment {
        Environment {
            thermocline,
            maskers,
            previous,
        }
    }
}

/// Q-02 の戻り値。真の値を含むので C-07 の外へ出さない（RL-03）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation {
    pub bearing: Bearing,
    pub distance: Distance,
    pub course: Option<Heading>,
    pub speed: Option<Speed>,
    pub kind: SourceKind,
}

/// Q-03 の戻り値の 1 件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoCandidate {
    pub source: Entity,
    pub bearing: Bearing,
    pub distance: Distance,
    pub kind: SourceKind,
}

/// S-01 が出す出来事を読む受け手。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
/// 使わない場合は空の実装を書く（場合を足すと、全部の受け手が実装するまでコンパイルが止まる）。
pub trait DetectionReceiver {
    fn source_detected(&mut self, event: &SourceDetected);
    fn source_lost(&mut self, event: &SourceLost);
    fn source_entered_baffle(&mut self, event: &SourceEnteredBaffle);
    fn source_left_baffle(&mut self, event: &SourceLeftBaffle);
    fn source_masked(&mut self, event: &SourceMasked);
    fn source_unmasked(&mut self, event: &SourceUnmasked);
}

/// S-01 が出す出来事の共通の型。出した順に 1 つの `Vec<Box<dyn DetectionFact>>` に溜める。
/// 距離は載せない（RL-03）。
pub trait DetectionFact: std::fmt::Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver);
}

/// 聞き手が音源を探知した（組が探知中になった）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceDetected {
    pub listener: Entity,
    pub source: Entity,
    pub bearing: Bearing,
}

/// 聞き手が音源を見失った（組が探知中でなくなった）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceLost {
    pub listener: Entity,
    pub source: Entity,
}

/// 音源が聞き手の死角に入った。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceEnteredBaffle {
    pub listener: Entity,
    pub source: Entity,
}

/// 音源が聞き手の死角から出た。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceLeftBaffle {
    pub listener: Entity,
    pub source: Entity,
}

/// 音源が雑音源の陰に入った。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceMasked {
    pub listener: Entity,
    pub source: Entity,
}

/// 音源が雑音源の陰から出た。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceUnmasked {
    pub listener: Entity,
    pub source: Entity,
}

impl DetectionFact for SourceDetected {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver) {
        receiver.source_detected(self);
    }
}

impl DetectionFact for SourceLost {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver) {
        receiver.source_lost(self);
    }
}

impl DetectionFact for SourceEnteredBaffle {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver) {
        receiver.source_entered_baffle(self);
    }
}

impl DetectionFact for SourceLeftBaffle {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver) {
        receiver.source_left_baffle(self);
    }
}

impl DetectionFact for SourceMasked {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver) {
        receiver.source_masked(self);
    }
}

impl DetectionFact for SourceUnmasked {
    fn deliver(&self, receiver: &mut dyn DetectionReceiver) {
        receiver.source_unmasked(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Baffle;

    #[test]
    fn source_kind_tables_match_the_design_rows() {
        for (index, kind) in SourceKind::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, index);
            let expected_masker = match kind {
                SourceKind::MerchantShip | SourceKind::Iceberg => MaskerRole::Masker,
                SourceKind::Submarine
                | SourceKind::SurfaceShip
                | SourceKind::Helicopter
                | SourceKind::Torpedo
                | SourceKind::Decoy => MaskerRole::NonMasker,
            };
            assert_eq!(kind.masker_role(), expected_masker, "{kind:?}");
            let expected_echo = match kind {
                SourceKind::Submarine
                | SourceKind::SurfaceShip
                | SourceKind::MerchantShip
                | SourceKind::Iceberg => EchoReturn::Returns,
                SourceKind::Helicopter | SourceKind::Torpedo | SourceKind::Decoy => {
                    EchoReturn::Silent
                }
            };
            assert_eq!(kind.returns_echo(), expected_echo, "{kind:?}");
        }
    }

    #[test]
    fn listener_preset_all_follows_declaration_order() {
        for (index, preset) in ListenerPreset::ALL.iter().enumerate() {
            assert_eq!(*preset as usize, index);
        }
    }

    #[test]
    fn only_inside_baffle_yields_a_unit_value() {
        assert_eq!(BaffleRelation::NoBaffle.inside(), None);
        assert_eq!(BaffleRelation::Outside.inside(), None);
        assert_eq!(BaffleRelation::Inside.inside(), Some(()));
    }

    #[test]
    fn on_states_come_first_in_declaration_order() {
        assert_eq!(DetectionState::Detected as usize, 0);
        assert_eq!(Baffle::InBaffle as usize, 0);
        assert_eq!(Masking::Masked as usize, 0);
    }
}
