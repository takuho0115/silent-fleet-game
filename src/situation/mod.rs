//! C-10 戦況の集計。戦況の区分（平常・被探知・交戦）と、任務で使った戦術の種類を、
//! ほかのコンポーネントの出来事と状態から集める。C-11 を知らない。
//!
//! 出典: `docs/detailed-design/mission.md` 2.3、3.2、3.3。
//! 「自艦である」印は C-05 の `OwnShip`、「敵艦である」印は `EnemyShip`（下記）で見分け、実体の ID の値では見分けない。

use std::collections::HashSet;

use bevy::prelude::*;

use crate::acoustics::{
    DetectionFact, DetectionReceiver, SourceDetected, SourceEnteredBaffle, SourceLeftBaffle,
    SourceLost, SourceMasked, SourceUnmasked,
};
use crate::sonar::{
    EchoReturned, EstimateUpdated, PingEmitted, RearIlluminationJudged, SonarFact, SonarReceiver,
    TargetAcquired, TargetLost, TorpedoInbound,
};
use crate::submarine::{
    Contacted, DepthArrived, DepthTargetHeld, DepthTargetUpdated, HeadingArrived,
    HeadingTargetUpdated, ModeChanged, OwnShip, OwnShipFact, OwnShipReceiver, SilentSpeedLimited,
    SpeedArrived, SpeedTargetUpdated, ThermoclineCrossed,
};
use crate::units::{Count, Gate, Insertion, ItemIndex, PairRole, Presence, WireName};
use crate::uqc::{
    BroadcastEnded, BroadcastRefused, BroadcastStarted, NoEnemyInRange, ReachedEnemy, UqcFact,
    UqcReceiver,
};
use crate::weapons::{
    DecoyDeployed, DecoyRefused, HitContact, HitDecoy, HitOwnShip, TargetDesignated,
    TargetDesignationRefused, TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit,
    TorpedoFired, TorpedoRefused, WeaponsFact, WeaponsReceiver,
};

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

    /// NTF-08 の戦術の名前の表。宣言順（`self as usize`）で引く。`BackAspectPing` だけ名前が違う。
    const WIRE_NAMES: [WireName; 7] = [
        WireName::new_static("silent_running"),
        WireName::new_static("thermocline"),
        WireName::new_static("baffle"),
        WireName::new_static("acoustic_camouflage"),
        WireName::new_static("decoy"),
        WireName::new_static("backside_illumination"),
        WireName::new_static("uqc_broadcast"),
    ];

    pub fn wire_name(self) -> WireName {
        TacticKind::WIRE_NAMES[self as usize].clone()
    }

    /// `ALL` の中の位置。集合の中の置き場所になる（宣言順と `ALL` の順は同じ）。
    fn slot(self) -> ItemIndex {
        ItemIndex::new(self as usize)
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
        let before: Presence = std::mem::replace(&mut self.used[slot], Presence::Present);
        [Insertion::AlreadyPresent, Insertion::Added][before as usize]
    }

    pub fn contains(&self, kind: TacticKind) -> Presence {
        self.used[kind.slot().get()]
    }

    pub fn len(&self) -> Count {
        Count::of_len(
            self.used
                .iter()
                .filter_map(|presence| presence.into_present())
                .count(),
        )
    }

    pub fn as_vec(&self) -> Vec<TacticKind> {
        TacticKind::ALL
            .iter()
            .copied()
            .filter_map(|kind| self.contains(kind).into_present().map(|()| kind))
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

/// C-10 が出す出来事を読む受け手（2.3）。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
pub trait SituationReceiver {
    fn level_changed(&mut self, event: &LevelChanged);
    fn tactic_first_used(&mut self, event: &TacticFirstUsed);
}

/// C-10 が出す出来事の共通の型。出した順に 1 つの `Vec<Box<dyn SituationFact>>` に溜める。
pub trait SituationFact: std::fmt::Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn SituationReceiver);
}

impl SituationFact for LevelChanged {
    fn deliver(&self, receiver: &mut dyn SituationReceiver) {
        receiver.level_changed(self);
    }
}

impl SituationFact for TacticFirstUsed {
    fn deliver(&self, receiver: &mut dyn SituationReceiver) {
        receiver.tactic_first_used(self);
    }
}

/// 出来事を 1 つの共通の型の箱に入れる。
fn situation_box<F: SituationFact + 'static>(fact: F) -> Box<dyn SituationFact> {
    Box::new(fact)
}

/// 1 フレームで起きた出来事と、フレームの終わりの状態。呼ぶ側（C-19・C-11）が F3 の結果から集める。
#[derive(Debug, Clone, Copy)]
pub struct FrameFacts<'a> {
    pub detections: &'a [Box<dyn DetectionFact>],
    pub own_ship: &'a [Box<dyn OwnShipFact>],
    pub weapons: &'a [Box<dyn WeaponsFact>],
    pub sonar: &'a [Box<dyn SonarFact>],
    pub uqc: &'a [Box<dyn UqcFact>],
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
/// 敵艦が自艦を探知している組の、探知中の集合を出来事で更新する（探知と見失い）。
struct DetectingTracker<'a> {
    detecting: &'a mut HashSet<Entity>,
    world: &'a World,
}

impl DetectionReceiver for DetectingTracker<'_> {
    fn source_detected(&mut self, event: &SourceDetected) {
        let (listener, source) = (event.listener, event.source);
        enemy_to_own_pair(self.world, listener, source)
            .into_iter()
            .for_each(|()| {
                self.detecting.insert(listener);
            });
    }

    fn source_lost(&mut self, event: &SourceLost) {
        let (listener, source) = (event.listener, event.source);
        enemy_to_own_pair(self.world, listener, source)
            .into_iter()
            .for_each(|()| {
                self.detecting.remove(&listener);
            });
    }

    fn source_entered_baffle(&mut self, _event: &SourceEnteredBaffle) {}

    fn source_left_baffle(&mut self, _event: &SourceLeftBaffle) {}

    fn source_masked(&mut self, _event: &SourceMasked) {}

    fn source_unmasked(&mut self, _event: &SourceUnmasked) {}
}

/// 背後からの照射の判定が 1 件でもあったかを見る受け手。あれば `Some` にする。
#[derive(Debug, Clone, Copy, Default)]
struct BackAspectSeen {
    seen: Option<()>,
}

impl SonarReceiver for BackAspectSeen {
    fn target_acquired(&mut self, _event: &TargetAcquired) {}

    fn target_lost(&mut self, _event: &TargetLost) {}

    fn torpedo_inbound(&mut self, _event: &TorpedoInbound) {}

    fn estimate_updated(&mut self, _event: &EstimateUpdated) {}

    fn ping_emitted(&mut self, _event: &PingEmitted) {}

    fn echo_returned(&mut self, _event: &EchoReturned) {}

    fn rear_illumination_judged(&mut self, _event: &RearIlluminationJudged) {
        self.seen = Some(());
    }
}

/// 出来事のうち、敵艦が自艦を探知した組の出入りだけを、3.3 の戦術の種類として数える。
/// C-08 の出来事に、デコイの放出があったかどうかを記録する受け手。
#[derive(Debug, Clone, Copy, Default)]
struct DecoyDeploySeen {
    seen: Option<()>,
}

impl WeaponsReceiver for DecoyDeploySeen {
    fn target_designated(&mut self, _event: &TargetDesignated) {}

    fn target_designation_refused(&mut self, _event: &TargetDesignationRefused) {}

    fn torpedo_fired(&mut self, _event: &TorpedoFired) {}

    fn torpedo_refused(&mut self, _event: &TorpedoRefused) {}

    fn hit_decoy(&mut self, _event: &HitDecoy) {}

    fn hit_contact(&mut self, _event: &HitContact) {}

    fn hit_own_ship(&mut self, _event: &HitOwnShip) {}

    fn torpedo_ended_without_hit(&mut self, _event: &TorpedoEndedWithoutHit) {}

    fn target_lost_heading_to_last_position(&mut self, _event: &TargetLostHeadingToLastPosition) {}

    fn decoy_deployed(&mut self, _event: &DecoyDeployed) {
        self.seen = Some(());
    }

    fn decoy_refused(&mut self, _event: &DecoyRefused) {}
}

/// C-09 の出来事に、放送が敵艦に届いたものがあったかどうかを記録する受け手（3.3 の「放送」）。
#[derive(Debug, Clone, Copy, Default)]
struct BroadcastReachSeen {
    seen: Option<()>,
}

impl UqcReceiver for BroadcastReachSeen {
    fn broadcast_started(&mut self, _event: &BroadcastStarted) {}

    fn broadcast_refused(&mut self, _event: &BroadcastRefused) {}

    fn reached_enemy(&mut self, _event: &ReachedEnemy) {
        self.seen = Some(());
    }

    fn no_enemy_in_range(&mut self, _event: &NoEnemyInRange) {}

    fn broadcast_ended(&mut self, _event: &BroadcastEnded) {}
}

struct TacticsFromDetections<'a> {
    world: &'a World,
    used: &'a mut Vec<TacticKind>,
}

/// 航行モードごとの戦術（添字は `NavigationMode` の宣言順）。静粛航行に入ったときだけ数える。
const QUIET_TACTIC_BY_MODE: [Option<TacticKind>; 2] = [None, Some(TacticKind::QuietRunning)];

/// 自艦の出来事から、戦術を数える受け手（3.3 の表）。
struct OwnShipTactics<'a> {
    used: &'a mut Vec<TacticKind>,
}

impl OwnShipReceiver for OwnShipTactics<'_> {
    fn heading_target_updated(&mut self, _event: &HeadingTargetUpdated) {}
    fn depth_target_updated(&mut self, _event: &DepthTargetUpdated) {}
    fn speed_target_updated(&mut self, _event: &SpeedTargetUpdated) {}
    fn silent_speed_limited(&mut self, _event: &SilentSpeedLimited) {}
    fn depth_target_held(&mut self, _event: &DepthTargetHeld) {}
    fn mode_changed(&mut self, event: &ModeChanged) {
        QUIET_TACTIC_BY_MODE[event.mode as usize]
            .into_iter()
            .for_each(|kind| self.used.push(kind));
    }
    fn heading_arrived(&mut self, _event: &HeadingArrived) {}
    fn depth_arrived(&mut self, _event: &DepthArrived) {}
    fn speed_arrived(&mut self, _event: &SpeedArrived) {}
    fn thermocline_crossed(&mut self, _event: &ThermoclineCrossed) {
        self.used.push(TacticKind::Thermocline);
    }
    fn contacted(&mut self, _event: &Contacted) {}
}

impl DetectionReceiver for TacticsFromDetections<'_> {
    fn source_detected(&mut self, _event: &SourceDetected) {}

    fn source_lost(&mut self, _event: &SourceLost) {}

    fn source_entered_baffle(&mut self, event: &SourceEnteredBaffle) {
        let used = &mut *self.used;
        enemy_to_own_pair(self.world, event.listener, event.source)
            .into_iter()
            .for_each(|()| used.push(TacticKind::Baffle));
    }

    fn source_left_baffle(&mut self, _event: &SourceLeftBaffle) {}

    fn source_masked(&mut self, event: &SourceMasked) {
        let used = &mut *self.used;
        enemy_to_own_pair(self.world, event.listener, event.source)
            .into_iter()
            .for_each(|()| used.push(TacticKind::AcousticCamouflage));
    }

    fn source_unmasked(&mut self, _event: &SourceUnmasked) {}
}

pub fn enemy_hears_own(world: &World, listener: Entity, source: Entity) -> PairRole {
    enemy_to_own_pair(world, listener, source).map_or(PairRole::Other, |()| PairRole::EnemyHearsOwn)
}

/// 聞き手が敵艦で音源が自艦のとき `Some`。
fn enemy_to_own_pair(world: &World, listener: Entity, source: Entity) -> Option<()> {
    has_mark::<EnemyShip>(world, listener)
        .into_present()
        .and_then(|()| has_mark::<OwnShip>(world, source).into_present())
}

fn has_mark<M: Component>(world: &World, entity: Entity) -> Presence {
    world
        .get::<M>(entity)
        .map_or(Presence::Absent, |_| Presence::Present)
}

/// 初めて入ったときだけ `Some`（`Insertion::Added` の宣言順の添字で引く）。
fn first_time(insertion: Insertion) -> Option<()> {
    insertion.gate()
}

impl Situation {
    pub fn new() -> Situation {
        Situation::default()
    }

    /// 準備。区分を平常、戦術と探知の集合を空にして、「なし → 平常」を 1 回出す。
    pub fn prepare(&mut self) -> Vec<Box<dyn SituationFact>> {
        self.reset();
        self.announced = Some(SituationLevel::Calm);
        vec![situation_box(LevelChanged {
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
    pub fn update(&mut self, world: &World, facts: &FrameFacts<'_>) -> Vec<Box<dyn SituationFact>> {
        let mut out: Vec<Box<dyn SituationFact>> = self.count_tactics(world, facts);
        self.track_detections(world, facts.detections);
        let level: SituationLevel = self.classify(facts.torpedoes_in_flight);
        self.level = level;
        // 出したことのある区分と違うときだけ出す。「なし」のときは何も出さず、「なし」のまま。
        let changed: Option<LevelChanged> =
            self.announced
                .filter(|before| *before != level)
                .map(|from| LevelChanged {
                    from: Some(from),
                    to: level,
                });
        out.extend(changed.map(situation_box));
        self.announced = self.announced.map(|_| level);
        out
    }

    fn classify(&self, torpedoes_in_flight: Count) -> SituationLevel {
        torpedoes_in_flight
            .occupancy()
            .into_present()
            .map_or_else(|| self.detected_or_calm(), |()| SituationLevel::Engaged)
    }

    fn detected_or_calm(&self) -> SituationLevel {
        self.detecting_count()
            .occupancy()
            .into_present()
            .map_or(SituationLevel::Calm, |()| SituationLevel::Detected)
    }

    fn track_detections(&mut self, world: &World, detections: &[Box<dyn DetectionFact>]) {
        let mut tracker = DetectingTracker {
            detecting: &mut self.detecting,
            world,
        };
        detections
            .iter()
            .for_each(|event| event.deliver(&mut tracker));
        // 敵艦の実体が消えても集合に残り続けて、被探知のままにならないようにする。
        self.detecting = std::mem::take(&mut self.detecting)
            .into_iter()
            .filter_map(|entity| world.get_entity(entity).ok().map(|_| entity))
            .collect();
    }

    /// 3.3 の表。種類ごとに数える元の出来事は 1 つ。初めて条件を満たしたときだけ出来事にする。
    pub fn count_tactics(
        &mut self,
        world: &World,
        facts: &FrameFacts<'_>,
    ) -> Vec<Box<dyn SituationFact>> {
        let mut used: Vec<TacticKind> = Vec::new();
        facts.own_ship.iter().for_each(|event| {
            event.deliver(&mut OwnShipTactics { used: &mut used });
        });
        let mut tactics = TacticsFromDetections {
            world,
            used: &mut used,
        };
        facts
            .detections
            .iter()
            .for_each(|event| event.deliver(&mut tactics));
        let mut deploy = DecoyDeploySeen::default();
        facts
            .weapons
            .iter()
            .for_each(|event| event.deliver(&mut deploy));
        deploy
            .seen
            .into_iter()
            .for_each(|()| used.push(TacticKind::Decoy));
        let mut back_aspect = BackAspectSeen::default();
        facts
            .sonar
            .iter()
            .for_each(|event| event.deliver(&mut back_aspect));
        back_aspect
            .seen
            .into_iter()
            .for_each(|()| used.push(TacticKind::BackAspectPing));
        let mut reached = BroadcastReachSeen::default();
        facts
            .uqc
            .iter()
            .for_each(|event| event.deliver(&mut reached));
        reached
            .seen
            .into_iter()
            .for_each(|()| used.push(TacticKind::UqcBroadcast));
        used.into_iter()
            .filter_map(|kind| {
                first_time(self.tactics.insert(kind))
                    .map(|()| situation_box(TacticFirstUsed { kind }))
            })
            .collect()
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn tactic_slot_and_all_index_follow_declaration_order() {
        for (i, kind) in TacticKind::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, i);
            assert_eq!(kind.slot().get(), i);
        }
        assert_eq!(TacticKind::ALL.len(), TacticSet::empty().used.len());
    }

    #[test]
    fn wire_name_table_matches_the_design_names() {
        // NTF-08 の名前を、表とは別に書いた期待値（宣言順）。
        let expected: [&str; 7] = [
            "silent_running",
            "thermocline",
            "baffle",
            "acoustic_camouflage",
            "decoy",
            "backside_illumination",
            "uqc_broadcast",
        ];
        for (kind, name) in TacticKind::ALL.iter().zip(expected) {
            assert_eq!(kind.wire_name().as_str(), name);
        }
    }
}
