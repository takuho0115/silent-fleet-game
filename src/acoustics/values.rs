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
    /// 音響カモフラージュの陰になれる音源（AC-049）。
    pub fn masker_role(self) -> MaskerRole {
        if matches!(self, SourceKind::MerchantShip | SourceKind::Iceberg) {
            MaskerRole::Masker
        } else {
            MaskerRole::NonMasker
        }
    }

    /// アクティブソナーの反響を返す種別（AC-043）。
    pub fn returns_echo(self) -> EchoReturn {
        if matches!(
            self,
            SourceKind::Submarine
                | SourceKind::SurfaceShip
                | SourceKind::MerchantShip
                | SourceKind::Iceberg
        ) {
            EchoReturn::Returns
        } else {
            EchoReturn::Silent
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListenerPreset {
    OwnSonar,
    EnemySubmarine,
    EnemySurfaceShip,
    EnemyHelicopter,
}

/// 直前の判定が探知中だったか。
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

/// S-01 が出す出来事。距離は載せない（RL-03）。
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum DetectionEvent {
    SourceDetected {
        listener: Entity,
        source: Entity,
        bearing: Bearing,
    },
    SourceLost {
        listener: Entity,
        source: Entity,
    },
    SourceEnteredBaffle {
        listener: Entity,
        source: Entity,
    },
    SourceLeftBaffle {
        listener: Entity,
        source: Entity,
    },
    SourceMasked {
        listener: Entity,
        source: Entity,
    },
    SourceUnmasked {
        listener: Entity,
        source: Entity,
    },
}
