//! C-06 の試験用ハーネス（feature `test-support`）。`tests/core_vessels.rs` が要求する名前。

use super::{ChaseTrack, Vessel, Vessels};
// `Vessel` は snapshot のフィールドの型として使う。
use crate::units::{Acceptance, Count, Depth, HorizontalPosition, MissionElapsed, VesselId};

/// 時間で変わる値の一覧。一時停止中に変わらないことの比較に使う。
#[derive(Debug, Clone, PartialEq)]
pub struct VesselsSnapshot {
    clock: MissionElapsed,
    vessels: Vec<Vessel>,
}

impl Vessels {
    pub fn resume_without_advancing(&mut self) {
        self.resume();
    }

    pub fn count_with_id(&self, id: VesselId) -> Count {
        Count::of_len(self.vessels.iter().filter(|v| v.id == id).count())
    }

    pub fn force_chase_for_test(&mut self, id: VesselId) {
        self.find_mut(id).into_iter().for_each(|v| {
            let position = v.position;
            v.enemy.as_mut().into_iter().for_each(|enemy| {
                enemy.track = Some(ChaseTrack {
                    position,
                    lost_since: None,
                });
            });
        });
    }

    pub fn set_seabed_for_test(&mut self, id: VesselId, seabed: Depth) {
        self.set_seabed(id, seabed);
    }

    pub fn set_depth_for_test(&mut self, id: VesselId, depth: Depth) {
        self.find_mut(id).into_iter().for_each(|v| v.depth = depth);
    }

    /// 任務の時計で測った、前回の発射の時刻。`None` は一度も撃っていない。
    pub fn set_last_fire_for_test(&mut self, id: VesselId, at: Option<MissionElapsed>) {
        self.find_mut(id)
            .and_then(|v| v.enemy.as_mut())
            .into_iter()
            .for_each(|enemy| enemy.last_fire = at);
    }

    pub fn record_fired_for_test(&mut self, id: VesselId) {
        let clock = self.clock;
        self.find_mut(id)
            .and_then(|v| v.enemy.as_mut())
            .into_iter()
            .for_each(|enemy| enemy.last_fire = Some(clock));
    }

    pub fn report_fire_refused_for_test(&mut self, id: VesselId) {
        self.report_fire_refused(id);
    }

    pub fn last_fire_refused_for_test(&self, id: VesselId) -> Acceptance {
        self.find(id)
            .and_then(|v| v.enemy.as_ref())
            .map_or(Acceptance::Accepted, |e| e.refused)
    }

    pub fn set_own_ship_true_position_for_test(&mut self, position: HorizontalPosition) {
        self.set_own_ship_position(position);
    }

    pub fn snapshot_for_test(&self) -> VesselsSnapshot {
        VesselsSnapshot {
            clock: self.clock,
            vessels: self.vessels.clone(),
        }
    }
}
