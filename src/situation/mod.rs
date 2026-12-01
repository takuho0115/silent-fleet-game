//! C-10 戦況の集計。戦況の区分（平常・被探知・交戦）と、任務で使った戦術の種類を、
//! ほかのコンポーネントの出来事と状態から集める。C-11 を知らない。
//!
//! 出典: `docs/detailed-design/mission.md` 2.3、3.2、3.3。
//! 「自艦である」印は C-05 の `OwnShip`、「敵艦である」印は `EnemyShip`（下記）で見分け、実体の ID の値では見分けない。

use std::collections::HashSet;

use bevy::prelude::*;

use crate::acoustics::DetectionEvent;
use crate::sonar::SonarEvent;
use crate::submarine::control::NavigationMode;
use crate::submarine::{OwnShip, OwnShipEvent};
use crate::units::{Count, Insertion, ItemIndex, PairRole, Presence, WireName};
use crate::uqc::UqcEvent;
use crate::weapons::WeaponsEvent;

/// 「敵艦である」印（C-06）。C-06 の艦艇は実体を持たない実装のため、この印は C-10 に置く。
/// 敵艦を実体にする側（C-19 の組み立て）が付ける。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnemyShip;

/// 戦況の区分（AC-078）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SituationLevel {
    #[default]
    Calm,
    Detected,
    Engaged,
}

/// 戦術の種類（AC-098）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TacticKind {
    QuietRunning,
    Thermocline,
    Baffle,
    AcousticCamouflage,
    Decoy,
    BackAspectPing,
    UqcBroadcast,
}

impl TacticKind {
    pub const ALL: [TacticKind; 7] = [
        TacticKind::QuietRunning,
        TacticKind::Thermocline,
        TacticKind::Baffle,
        TacticKind::AcousticCamouflage,
        TacticKind::Decoy,
        TacticKind::BackAspectPing,
        TacticKind::UqcBroadcast,
    ];

    /// NTF-08 の戦術の名前。`BackAspectPing` だけ名前が違う。
    pub fn wire_name(self) -> WireName {
        match self {
            TacticKind::QuietRunning => WireName::new_static("silent_running"),
            TacticKind::Thermocline => WireName::new_static("thermocline"),
            TacticKind::Baffle => WireName::new_static("baffle"),
            TacticKind::AcousticCamouflage => WireName::new_static("acoustic_camouflage"),
            TacticKind::Decoy => WireName::new_static("decoy"),
            TacticKind::BackAspectPing => WireName::new_static("backside_illumination"),
            TacticKind::UqcBroadcast => WireName::new_static("uqc_broadcast"),
        }
    }

    /// `ALL` の中の位置。集合の中の置き場所になる。
    fn slot(self) -> ItemIndex {
        ItemIndex::new(match self {
            TacticKind::QuietRunning => 0,
            TacticKind::Thermocline => 1,
            TacticKind::Baffle => 2,
            TacticKind::AcousticCamouflage => 3,
            TacticKind::Decoy => 4,
            TacticKind::BackAspectPing => 5,
            TacticKind::UqcBroadcast => 6,
        })
    }
}

/// 使った戦術の集合。同じ値を 2 つ持たない。要素数は 0〜7。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TacticSet {
    /// `TacticKind::ALL` の順に、その戦術を使ったかどうかを持つ。
    used: [Presence; 7],
}

impl Default for TacticSet {
    fn default() -> TacticSet {
        TacticSet::empty()
    }
}

impl TacticSet {
    pub fn empty() -> TacticSet {
        TacticSet {
            used: [Presence::Absent; 7],
        }
    }

    pub fn from_kinds(kinds: &[TacticKind]) -> TacticSet {
        let mut set: TacticSet = TacticSet::empty();
        for kind in kinds {
            set.insert(*kind);
        }
        set
    }

    /// 初めての種類だったときは `Insertion::Added`。
    pub fn insert(&mut self, kind: TacticKind) -> Insertion {
        let slot = kind.slot().get();
        if self.used[slot] == Presence::Present {
            Insertion::AlreadyPresent
        } else {
            self.used[slot] = Presence::Present;
            Insertion::Added
        }
    }

    pub fn contains(&self, kind: TacticKind) -> Presence {
        self.used[kind.slot().get()]
    }

    pub fn len(&self) -> Count {
        Count::of_len(
            self.used
                .iter()
                .filter(|presence| **presence == Presence::Present)
                .count(),
        )
    }

    pub fn as_vec(&self) -> Vec<TacticKind> {
        TacticKind::ALL
            .iter()
            .copied()
            .filter(|kind| self.contains(*kind) == Presence::Present)
            .collect()
    }
}

/// 「戦況の区分が変わった」。任務の開始時の通知では前の区分が「なし」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelChanged {
    pub from: Option<SituationLevel>,
    pub to: SituationLevel,
}

/// 「ある戦術を初めて使った」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TacticFirstUsed {
    pub kind: TacticKind,
}

/// C-10 が出す出来事（2.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SituationEvent {
    LevelChanged(LevelChanged),
    TacticFirstUsed(TacticFirstUsed),
}

/// 1 フレームで起きた出来事と、フレームの終わりの状態。呼ぶ側（C-19・C-11）が F3 の結果から集める。
#[derive(Debug, Clone, Copy)]
pub struct FrameFacts<'a> {
    pub detections: &'a [DetectionEvent],
    pub own_ship: &'a [OwnShipEvent],
    pub weapons: &'a [WeaponsEvent],
    pub sonar: &'a [SonarEvent],
    pub uqc: &'a [UqcEvent],
    /// C-08 の状態「航走中の魚雷」の本数。自艦のものと敵のものを区別しない。
    pub torpedoes_in_flight: Count,
}

/// 戦況の集計の状態。
#[derive(Resource, Debug, Clone, Default)]
pub struct Situation {
    level: SituationLevel,
    /// 最後に出来事として出した区分。任務が無いときは「なし」。
    announced: Option<SituationLevel>,
    tactics: TacticSet,
    detecting: HashSet<Entity>,
}

/// 聞き手が敵艦で、音源が自艦か。外向きの層（C-14）は敵艦の部品を直接読まず、これで見分ける。
pub fn enemy_hears_own(world: &World, listener: Entity, source: Entity) -> PairRole {
    if has_mark::<EnemyShip>(world, listener) == Presence::Present
        && has_mark::<OwnShip>(world, source) == Presence::Present
    {
        PairRole::EnemyHearsOwn
    } else {
        PairRole::Other
    }
}

fn has_mark<M: Component>(world: &World, entity: Entity) -> Presence {
    if world.get::<M>(entity).is_some() {
        Presence::Present
    } else {
        Presence::Absent
    }
}

impl Situation {
    pub fn new() -> Situation {
        Situation::default()
    }

    /// 準備。区分を平常、戦術と探知の集合を空にして、「なし → 平常」を 1 回出す。
    pub fn prepare(&mut self) -> Vec<SituationEvent> {
        self.reset();
        self.announced = Some(SituationLevel::Calm);
        vec![SituationEvent::LevelChanged(LevelChanged {
            from: None,
            to: SituationLevel::Calm,
        })]
    }

    /// 片付け。保持している値をすべて捨てる。
    pub fn cleanup(&mut self) {
        self.reset();
    }

    fn reset(&mut self) {
        self.level = SituationLevel::Calm;
        self.announced = None;
        self.tactics = TacticSet::empty();
        self.detecting.clear();
    }

    pub fn level(&self) -> SituationLevel {
        self.level
    }

    pub fn tactics(&self) -> TacticSet {
        self.tactics
    }

    pub fn detecting_count(&self) -> Count {
        Count::of_len(self.detecting.len())
    }

    /// F4。戦術の計数、探知している敵艦の集合の更新、区分の計算を順に行う。
    pub fn update(&mut self, world: &World, facts: &FrameFacts<'_>) -> Vec<SituationEvent> {
        let mut out: Vec<SituationEvent> = self.count_tactics(world, facts);
        self.track_detections(world, facts.detections);
        let level: SituationLevel = self.classify(facts.torpedoes_in_flight);
        self.level = level;
        if self.announced.is_some_and(|before| before != level) {
            out.push(SituationEvent::LevelChanged(LevelChanged {
                from: self.announced,
                to: level,
            }));
            self.announced = Some(level);
        }
        out
    }

    fn classify(&self, torpedoes_in_flight: Count) -> SituationLevel {
        if !torpedoes_in_flight.is_zero() {
            SituationLevel::Engaged
        } else if !self.detecting.is_empty() {
            SituationLevel::Detected
        } else {
            SituationLevel::Calm
        }
    }

    fn track_detections(&mut self, world: &World, detections: &[DetectionEvent]) {
        let enemy_to_own = |listener: Entity, source: Entity| {
            enemy_hears_own(world, listener, source) == PairRole::EnemyHearsOwn
        };
        for event in detections {
            match *event {
                DetectionEvent::SourceDetected {
                    listener, source, ..
                } if enemy_to_own(listener, source) => {
                    self.detecting.insert(listener);
                }
                DetectionEvent::SourceLost { listener, source }
                    if enemy_to_own(listener, source) =>
                {
                    self.detecting.remove(&listener);
                }
                _ => {}
            }
        }
        // 敵艦の実体が消えても集合に残り続けて、被探知のままにならないようにする。
        self.detecting
            .retain(|entity| world.get_entity(*entity).is_ok());
    }

    /// 3.3 の表。種類ごとに数える元の出来事は 1 つ。初めて条件を満たしたときだけ出来事にする。
    pub fn count_tactics(&mut self, world: &World, facts: &FrameFacts<'_>) -> Vec<SituationEvent> {
        let mut used: Vec<TacticKind> = Vec::new();
        for event in facts.own_ship {
            match event {
                OwnShipEvent::ModeChanged(NavigationMode::Silent) => {
                    used.push(TacticKind::QuietRunning)
                }
                OwnShipEvent::ThermoclineCrossed { .. } => used.push(TacticKind::Thermocline),
                _ => {}
            }
        }
        for event in facts.detections {
            let (listener, source, kind) = match *event {
                DetectionEvent::SourceEnteredBaffle { listener, source } => {
                    (listener, source, TacticKind::Baffle)
                }
                DetectionEvent::SourceMasked { listener, source } => {
                    (listener, source, TacticKind::AcousticCamouflage)
                }
                _ => continue,
            };
            if has_mark::<OwnShip>(world, source) == Presence::Present
                && has_mark::<EnemyShip>(world, listener) == Presence::Present
            {
                used.push(kind);
            }
        }
        if facts
            .weapons
            .iter()
            .any(|event| matches!(event, WeaponsEvent::DecoyDeployed))
        {
            used.push(TacticKind::Decoy);
        }
        if facts
            .sonar
            .iter()
            .any(|event| matches!(event, SonarEvent::RearIlluminationJudged { .. }))
        {
            used.push(TacticKind::BackAspectPing);
        }
        if facts
            .uqc
            .iter()
            .flat_map(UqcEvent::iter)
            .any(|event| matches!(event, UqcEvent::ReachedEnemy { .. }))
        {
            used.push(TacticKind::UqcBroadcast);
        }
        used.into_iter()
            .filter(|kind| self.tactics.insert(*kind) == Insertion::Added)
            .map(|kind| SituationEvent::TacticFirstUsed(TacticFirstUsed { kind }))
            .collect()
    }
}
