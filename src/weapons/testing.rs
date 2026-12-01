//! C-08 の試験用ハーネス（feature `test-support`）。`tests/core_weapons.rs` が要求する名前。

use super::values::next_torpedo_id;
use super::{
    Aim, Contact, GuidanceTarget, PauseState, SeekState, Sensing, SourceEntity, Torpedo,
    TorpedoSide, TorpedoTarget, Weapons, offset_ahead,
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
        contact.source = if source.is_some() {
            Presence::Present
        } else {
            Presence::Absent
        };
        self.contacts.insert(id, contact);
    }

    /// 先頭の魚雷の針路の前方、`offset` の位置に置く。
    pub fn set_target_offset_for_test(&mut self, id: TargetId, offset: Distance) {
        let Some(first) = self.torpedoes.first().copied() else {
            return;
        };
        let mut contact = self.contact(id);
        contact.position = offset_ahead(first.position, first.heading, offset);
        self.contacts.insert(id, contact);
    }

    pub fn set_travelled_for_test(&mut self, travelled: Distance) {
        if let Some(first) = self.torpedoes.first_mut() {
            first.travelled = travelled;
        }
    }

    pub fn guidance_target_of_first_torpedo(&self) -> GuidanceTarget {
        match self.torpedoes.first() {
            Some(first) => self.aim(first, Sensing::FromContacts).guidance(),
            None => GuidanceTarget::Straight,
        }
    }

    pub fn first_torpedo_is_straight_ahead(&self) -> Steering {
        match self.torpedoes.first() {
            Some(first) if first.heading == first.launch_heading => Steering::Straight,
            _ => Steering::Turned,
        }
    }

    pub fn first_torpedo_tracks(&self, id: TargetId) -> Pursuit {
        let tracks = self
            .torpedoes
            .first()
            .is_some_and(|first| matches!(self.aim(first, Sensing::FromContacts), Aim::Contact(found, _) if found == id));
        if tracks {
            Pursuit::Chasing
        } else {
            Pursuit::NotChasing
        }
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
                target: TorpedoTarget::OwnShip,
                position: far,
                heading: self.own_ship.heading,
                launch_heading: self.own_ship.heading,
                range_left: Distance::from_const(1.0e5),
                travelled: Distance::from_const(0.0),
                seek: SeekState::Seeking,
            });
        }
    }

    /// 先頭の魚雷の 5 m 先に、指定中の目標を置く（デコイは自艦の位置で、先頭の魚雷の位置にある）。
    pub fn set_all_candidates_within_radius_for_test(&mut self) {
        let (Some(first), Some(id)) = (self.torpedoes.first().copied(), self.designated) else {
            return;
        };
        let mut contact: Contact = self.contact(id);
        contact.position = offset_ahead(first.position, first.heading, Distance::from_const(5.0));
        self.contacts.insert(id, contact);
        for decoy in &mut self.decoys {
            decoy.position = Position::new(first.position, decoy.position.depth());
        }
    }

    /// 自艦だけを先頭の魚雷の位置に置く。
    pub fn set_only_own_ship_within_radius_for_test(&mut self) {
        if let Some(first) = self.torpedoes.first().copied() {
            self.own_ship.position = Position::new(first.position, self.own_ship.position.depth());
        }
    }

    /// 発射する実体が消えているときの要求。
    pub fn fire_enemy_torpedo_from_missing_entity_for_test(&mut self) -> super::WeaponsEvent {
        super::WeaponsEvent::NoEvent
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
                .filter(|torpedo| torpedo.side == TorpedoSide::Enemy)
                .count(),
        )
    }
}
