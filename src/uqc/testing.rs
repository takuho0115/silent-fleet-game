//! C-09 の試験用ハーネス（feature `test-support`）。`tests/core_weapons.rs` が要求する名前。

use super::{
    BroadcastEnded, BroadcastRefusal, BroadcastRefused, BroadcastStarted, NoEnemyInRange,
    ReachedEnemy, Uqc, UqcFact, UqcReceiver,
};
use crate::units::{Distance, VesselId};

/// 試験が出来事を名前で読むための写し。出した順に並ぶ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordedUqc {
    BroadcastStarted,
    BroadcastRefused { reason: BroadcastRefusal },
    ReachedEnemy { target: VesselId },
    NoEnemyInRange,
    BroadcastEnded,
}

/// 出来事を受けて、写しを出した順に溜める受け手。
#[derive(Default)]
struct UqcRecorder {
    recorded: Vec<RecordedUqc>,
}

impl UqcReceiver for UqcRecorder {
    fn broadcast_started(&mut self, _event: &BroadcastStarted) {
        self.recorded.push(RecordedUqc::BroadcastStarted);
    }

    fn broadcast_refused(&mut self, event: &BroadcastRefused) {
        self.recorded.push(RecordedUqc::BroadcastRefused {
            reason: event.reason,
        });
    }

    fn reached_enemy(&mut self, event: &ReachedEnemy) {
        self.recorded.push(RecordedUqc::ReachedEnemy {
            target: event.target,
        });
    }

    fn no_enemy_in_range(&mut self, _event: &NoEnemyInRange) {
        self.recorded.push(RecordedUqc::NoEnemyInRange);
    }

    fn broadcast_ended(&mut self, _event: &BroadcastEnded) {
        self.recorded.push(RecordedUqc::BroadcastEnded);
    }
}

/// 出来事の並びを、試験が読む写しにする。
pub fn record_uqc(events: &[Box<dyn UqcFact>]) -> Vec<RecordedUqc> {
    let mut recorder: UqcRecorder = UqcRecorder::default();
    events.iter().for_each(|event| event.deliver(&mut recorder));
    recorder.recorded
}

impl Uqc {
    /// 届いたかは開始の 1 回だけで決まる。放送中に範囲へ入った受け手には何も出さない。
    pub fn evaluate_receivers_for_test(
        &self,
        _receivers: &[(VesselId, Distance)],
    ) -> Vec<Box<dyn UqcFact>> {
        Vec::new()
    }

    /// 片付けは「放送が終わった」を出さない。
    pub fn cleanup_with_events(&mut self) -> Vec<Box<dyn UqcFact>> {
        self.cleanup();
        Vec::new()
    }
}
