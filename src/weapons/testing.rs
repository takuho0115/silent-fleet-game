//! C-08 の試験用ハーネス（feature `test-support`）。`tests/core_weapons.rs` が要求する名前。

use super::values::{GuidanceReceiver, GuidanceTarget, next_torpedo_id};
use super::{
    Contact, DecoyDeployed, DecoyRefusal, DecoyRefused, HitContact, HitDecoy, HitOwnShip,
    PauseState, SourceEntity, TargetDesignated, TargetDesignationRefusal, TargetDesignationRefused,
    TargetLostHeadingToLastPosition, Torpedo, TorpedoEndedWithoutHit, TorpedoFired, TorpedoRefusal,
    TorpedoRefused, TorpedoSide, TorpedoTarget, Weapons, WeaponsFact, WeaponsReceiver,
    offset_ahead,
};
use crate::units::{
    Bearing, Count, Distance, Finite, Heading, HorizontalPosition, NoiseLevel, Position, Presence,
    Pursuit, ReloadRemaining, Seconds, Steering, TargetId, TorpedoId,
};

/// 時間で変わる値の一覧。一時停止中に変わらないことの比較に使う。
#[derive(Debug, Clone, PartialEq)]
pub struct TimersSnapshot {
    reload: ReloadRemaining,
    torpedoes: Vec<(HorizontalPosition, Distance)>,
    decoys: Vec<Seconds>,
}

/// 試験で見る魚雷の追う先の種類と、その点・ID。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordedGuidance {
    Decoy(crate::units::DecoyId),
    Contact(TargetId),
    OwnShip,
    LastPosition(HorizontalPosition),
    Straight,
}

/// 追う先の trait を読んで、試験で見る種類に写す受け手。
struct GuidanceRecorder {
    out: RecordedGuidance,
}

impl GuidanceReceiver for GuidanceRecorder {
    fn decoy(&mut self, id: crate::units::DecoyId) {
        self.out = RecordedGuidance::Decoy(id);
    }

    fn contact(&mut self, id: TargetId) {
        self.out = RecordedGuidance::Contact(id);
    }

    fn own_ship(&mut self) {
        self.out = RecordedGuidance::OwnShip;
    }

    fn last_position(&mut self, position: HorizontalPosition) {
        self.out = RecordedGuidance::LastPosition(position);
    }

    fn straight(&mut self) {
        self.out = RecordedGuidance::Straight;
    }
}

/// 追う先を試験で見る種類に写す。
pub fn record_guidance(target: &dyn GuidanceTarget) -> RecordedGuidance {
    let mut recorder = GuidanceRecorder {
        out: RecordedGuidance::Straight,
    };
    target.deliver(&mut recorder);
    recorder.out
}

/// 試験で見る C-08 の出来事。出した順に並べる（`record_weapons`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordedWeapons {
    TargetDesignated {
        target: TargetId,
    },
    TargetDesignationRefused {
        reason: TargetDesignationRefusal,
    },
    TorpedoFired {
        side: TorpedoSide,
        target: TorpedoTarget,
        torpedo: TorpedoId,
    },
    TorpedoRefused {
        reason: TorpedoRefusal,
        side: TorpedoSide,
    },
    HitDecoy {
        side: TorpedoSide,
        torpedo: TorpedoId,
        decoy: crate::units::DecoyId,
    },
    HitContact {
        side: TorpedoSide,
        torpedo: TorpedoId,
        target: TargetId,
    },
    HitOwnShip {
        side: TorpedoSide,
        torpedo: TorpedoId,
    },
    TorpedoEndedWithoutHit {
        side: TorpedoSide,
        torpedo: TorpedoId,
    },
    TargetLostHeadingToLastPosition {
        torpedo: TorpedoId,
    },
    DecoyDeployed,
    DecoyRefused {
        reason: DecoyRefusal,
    },
}

/// 出来事を試験で見る種類に写す受け手。
struct WeaponsRecorder {
    out: Vec<RecordedWeapons>,
}

impl WeaponsReceiver for WeaponsRecorder {
    fn target_designated(&mut self, event: &TargetDesignated) {
        self.out.push(RecordedWeapons::TargetDesignated {
            target: event.target,
        });
    }

    fn target_designation_refused(&mut self, event: &TargetDesignationRefused) {
        self.out.push(RecordedWeapons::TargetDesignationRefused {
            reason: event.reason,
        });
    }

    fn torpedo_fired(&mut self, event: &TorpedoFired) {
        self.out.push(RecordedWeapons::TorpedoFired {
            side: event.side,
            target: event.target,
            torpedo: event.torpedo,
        });
    }

    fn torpedo_refused(&mut self, event: &TorpedoRefused) {
        self.out.push(RecordedWeapons::TorpedoRefused {
            reason: event.reason,
            side: event.side,
        });
    }

    fn hit_decoy(&mut self, event: &HitDecoy) {
        self.out.push(RecordedWeapons::HitDecoy {
            side: event.side,
            torpedo: event.torpedo,
            decoy: event.decoy,
        });
    }

    fn hit_contact(&mut self, event: &HitContact) {
        self.out.push(RecordedWeapons::HitContact {
            side: event.side,
            torpedo: event.torpedo,
            target: event.target,
        });
    }

    fn hit_own_ship(&mut self, event: &HitOwnShip) {
        self.out.push(RecordedWeapons::HitOwnShip {
            side: event.side,
            torpedo: event.torpedo,
        });
    }

    fn torpedo_ended_without_hit(&mut self, event: &TorpedoEndedWithoutHit) {
        self.out.push(RecordedWeapons::TorpedoEndedWithoutHit {
            side: event.side,
            torpedo: event.torpedo,
        });
    }

    fn target_lost_heading_to_last_position(&mut self, event: &TargetLostHeadingToLastPosition) {
        self.out
            .push(RecordedWeapons::TargetLostHeadingToLastPosition {
                torpedo: event.torpedo,
            });
    }

    fn decoy_deployed(&mut self, _event: &DecoyDeployed) {
        self.out.push(RecordedWeapons::DecoyDeployed);
    }

    fn decoy_refused(&mut self, event: &DecoyRefused) {
        self.out.push(RecordedWeapons::DecoyRefused {
            reason: event.reason,
        });
    }
}

/// 出来事の並びを試験で見る種類に写す（出した順を保つ）。
pub fn record_weapons(events: &[Box<dyn WeaponsFact>]) -> Vec<RecordedWeapons> {
    let mut recorder = WeaponsRecorder { out: Vec::new() };
    events.iter().for_each(|event| event.deliver(&mut recorder));
    recorder.out
}

/// 追う先が指定の目標かどうかだけを返す受け手。
struct TracksContact {
    id: TargetId,
    tracks: Option<()>,
}

impl GuidanceReceiver for TracksContact {
    fn decoy(&mut self, _id: crate::units::DecoyId) {
        self.tracks = None;
    }

    fn contact(&mut self, id: TargetId) {
        self.tracks = Some(id).filter(|&listed| listed == self.id).map(|_| ());
    }

    fn own_ship(&mut self) {
        self.tracks = None;
    }

    fn last_position(&mut self, _position: HorizontalPosition) {
        self.tracks = None;
    }

    fn straight(&mut self) {
        self.tracks = None;
    }
}

impl Weapons {
    pub fn resume_without_advancing(&mut self) {
        self.pause = PauseState::Running;
    }

    /// 同時航走の上限を試すため、`count` 本を撃ってもまだ 1 本残る数にする。
    pub fn set_test_stock_for_limit(&mut self, count: Count) {
        self.torpedo_remaining = Count::of_len(count.get().saturating_add(1));
    }

    pub fn set_target_noise_for_test(&mut self, id: TargetId, noise: NoiseLevel) {
        let mut contact = self.contact(id);
        contact.noise = noise;
        self.contacts.insert(id, contact);
    }

    /// 自艦から見た距離と、真北から時計回りの角度で置く。
    pub fn set_target_position_for_test(
        &mut self,
        id: TargetId,
        distance: Distance,
        bearing: Bearing,
    ) {
        let heading = Heading::wrap(Finite::or_zero(bearing.get()));
        let mut contact = self.contact(id);
        contact.position = offset_ahead(self.own_ship.position.horizontal(), heading, distance);
        self.contacts.insert(id, contact);
    }

    pub fn set_source_lookup_for_test(&mut self, id: TargetId, source: Option<SourceEntity>) {
        let mut contact = self.contact(id);
        contact.source = source.map_or(Presence::Absent, |_| Presence::Present);
        self.contacts.insert(id, contact);
    }

    /// 先頭の魚雷の針路の前方、`offset` の位置に置く。
    pub fn set_target_offset_for_test(&mut self, id: TargetId, offset: Distance) {
        self.torpedoes
            .first()
            .copied()
            .into_iter()
            .for_each(|first| {
                let mut contact = self.contact(id);
                contact.position = offset_ahead(first.position, first.heading, offset);
                self.contacts.insert(id, contact);
            });
    }

    pub fn set_travelled_for_test(&mut self, travelled: Distance) {
        self.torpedoes
            .first_mut()
            .into_iter()
            .for_each(|first| first.travelled = travelled);
    }

    pub fn guidance_target_of_first_torpedo(&self) -> RecordedGuidance {
        self.torpedoes
            .first()
            .map_or(RecordedGuidance::Straight, |first| {
                record_guidance(self.aim(first, None).as_ref())
            })
    }

    pub fn first_torpedo_is_straight_ahead(&self) -> Steering {
        self.torpedoes
            .first()
            .filter(|first| first.heading == first.launch_heading)
            .map_or(Steering::Turned, |_| Steering::Straight)
    }

    pub fn first_torpedo_tracks(&self, id: TargetId) -> Pursuit {
        let tracks: Option<()> = self.torpedoes.first().and_then(|first| {
            let mut check = TracksContact { id, tracks: None };
            self.aim(first, None).deliver(&mut check);
            check.tracks
        });
        tracks.map_or(Pursuit::NotChasing, |()| Pursuit::Chasing)
    }

    /// 自艦の魚雷を、残りを数えずに遠くへ `count` 本置く。
    pub fn fill_flying_torpedoes_for_test(&mut self, count: Count) {
        for _ in 0..count.get() {
            let id = self.next_torpedo;
            self.next_torpedo = next_torpedo_id(id);
            let far = HorizontalPosition::from_const(100_000.0, 100_000.0);
            self.torpedoes.push(Torpedo {
                id,
                side: TorpedoSide::OwnShip,
                target: None,
                position: far,
                heading: self.own_ship.heading,
                launch_heading: self.own_ship.heading,
                range_left: Distance::from_const(1.0e5),
                travelled: Distance::from_const(0.0),
                seek: None,
            });
        }
    }

    /// 先頭の魚雷の 5 m 先に、指定中の目標を置く（デコイは自艦の位置で、先頭の魚雷の位置にある）。
    pub fn set_all_candidates_within_radius_for_test(&mut self) {
        self.torpedoes
            .first()
            .copied()
            .zip(self.designated)
            .into_iter()
            .for_each(|(first, id)| {
                let mut contact: Contact = self.contact(id);
                contact.position =
                    offset_ahead(first.position, first.heading, Distance::from_const(5.0));
                self.contacts.insert(id, contact);
                for decoy in &mut self.decoys {
                    decoy.position = Position::new(first.position, decoy.position.depth());
                }
            });
    }

    /// 自艦だけを先頭の魚雷の位置に置く。
    pub fn set_only_own_ship_within_radius_for_test(&mut self) {
        self.torpedoes
            .first()
            .copied()
            .into_iter()
            .for_each(|first| {
                self.own_ship.position =
                    Position::new(first.position, self.own_ship.position.depth());
            });
    }

    /// 発射する実体が消えているときの要求。出来事は 0 件。
    pub fn fire_enemy_torpedo_from_missing_entity_for_test(&mut self) -> Vec<Box<dyn WeaponsFact>> {
        Vec::new()
    }

    pub fn flying_torpedo_ids(&self) -> Vec<TorpedoId> {
        self.torpedoes.iter().map(|torpedo| torpedo.id).collect()
    }

    pub fn drain_ended_torpedo_ids_for_test(&mut self) -> Vec<TorpedoId> {
        std::mem::take(&mut self.ended_log)
    }

    pub fn snapshot_timers(&self) -> TimersSnapshot {
        TimersSnapshot {
            reload: self.reload,
            torpedoes: self
                .torpedoes
                .iter()
                .map(|torpedo| (torpedo.position, torpedo.range_left))
                .collect(),
            decoys: self.decoys.iter().map(|decoy| decoy.remaining).collect(),
        }
    }

    pub fn fired_own_count(&self) -> Count {
        self.fired_own
    }

    pub fn deployed_decoy_count(&self) -> Count {
        self.deployed_decoys
    }

    pub fn enemy_flying_count(&self) -> Count {
        Count::of_len(
            self.torpedoes
                .iter()
                .filter_map(|torpedo| torpedo.side.enemy_mark().map(|()| torpedo))
                .count(),
        )
    }
}

/// 敵の側の魚雷の印。宣言順（`OwnShip`、`Enemy`）の添字で引く。
const ENEMY_MARK: [Option<()>; 2] = [None, Some(())];

impl TorpedoSide {
    /// 敵の側の魚雷だけ `Some` を返す。
    fn enemy_mark(self) -> Option<()> {
        ENEMY_MARK[self as usize]
    }
}
