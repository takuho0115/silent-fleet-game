//! C-09 UQC 放送。放送の状態を持ち、放送が届く範囲に敵艦がいるかを判定する。
//!
//! 出典: `docs/detailed-design/vessels-weapons.md` 2.3。C-09 は C-06 を知らない。
//! 受け手は「放送の受け手である」印の付いた実体の ID と、自艦からの距離の組で渡される。

use crate::units::{BroadcastStatus, Distance, Seconds, VesselId};

#[cfg(feature = "test-support")]
pub mod testing;

/// 放送が届く範囲。含む。サーモクラインの影響は受けない。
const BROADCAST_RANGE: Distance = Distance::from_const(1500.0);
/// 放送の長さ。
const BROADCAST_DURATION: Seconds = Seconds::from_const(30.0);
/// 時間の比較の許容差。f32 の引き算で 30 - 29.9 - 0.1 が 0 にならないため。
const TIME_EPSILON: Seconds = Seconds::from_const(1e-4);

/// 放送する曲を使えるか。未取得の間は「使えない」として扱う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicAvailability {
    Unknown,
    Available,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastRefusal {
    MusicUnavailable,
    AlreadyBroadcasting,
}

/// C-09 が出す出来事。放送の開始は複数の出来事を `Sequence` にまとめて返す。
#[derive(Debug, Clone, PartialEq)]
pub enum UqcEvent {
    Sequence(Vec<UqcEvent>),
    BroadcastStarted,
    BroadcastRefused { reason: BroadcastRefusal },
    ReachedEnemy { target: VesselId },
    NoEnemyInRange,
    BroadcastEnded,
}

impl UqcEvent {
    /// `Sequence` は中身を、それ以外は自分 1 つを順に返す。
    pub fn iter(&self) -> std::slice::Iter<'_, UqcEvent> {
        match self {
            UqcEvent::Sequence(events) => events.iter(),
            single => std::slice::from_ref(single).iter(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BroadcastState {
    Idle,
    Broadcasting { remaining: Seconds },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PauseState {
    Running,
    Paused,
}

#[derive(Debug, Clone)]
pub struct Uqc {
    music: MusicAvailability,
    state: BroadcastState,
    pause: PauseState,
}

impl Default for Uqc {
    fn default() -> Uqc {
        Uqc {
            music: MusicAvailability::Unknown,
            state: BroadcastState::Idle,
            pause: PauseState::Running,
        }
    }
}

impl Uqc {
    /// 放送の状態だけを戻す。曲の可否は変えない。
    pub fn prepare(&mut self) {
        self.state = BroadcastState::Idle;
        self.pause = PauseState::Running;
    }

    /// 放送の状態を消す。「放送が終わった」は出さない（任務が終わっているため）。曲の可否は変えない。
    pub fn cleanup(&mut self) {
        self.prepare();
    }

    /// CMD-17。同じ値の再設定は何もしない（`None`）。変えたときは新しい値を返す。
    pub fn set_music_availability(
        &mut self,
        music: MusicAvailability,
    ) -> Option<MusicAvailability> {
        if self.music == music {
            return None;
        }
        self.music = music;
        Some(music)
    }

    pub fn music_availability(&self) -> MusicAvailability {
        self.music
    }

    pub fn is_broadcasting(&self) -> BroadcastStatus {
        match self.state {
            BroadcastState::Broadcasting { .. } => BroadcastStatus::OnAir,
            BroadcastState::Idle => BroadcastStatus::Idle,
        }
    }

    /// 放送の残り時間。放送していないときは 0。
    pub fn remaining(&self) -> Seconds {
        match self.state {
            BroadcastState::Broadcasting { remaining } => remaining,
            BroadcastState::Idle => Seconds::from_const(0.0),
        }
    }

    /// CMD-10。受け手ごとの距離は、放送を始めた瞬間に 1 回だけ判定する。
    pub fn start_broadcast(&mut self, receivers: &[(VesselId, Distance)]) -> UqcEvent {
        if self.music != MusicAvailability::Available {
            return UqcEvent::BroadcastRefused {
                reason: BroadcastRefusal::MusicUnavailable,
            };
        }
        if self.is_broadcasting() == BroadcastStatus::OnAir {
            return UqcEvent::BroadcastRefused {
                reason: BroadcastRefusal::AlreadyBroadcasting,
            };
        }
        self.state = BroadcastState::Broadcasting {
            remaining: BROADCAST_DURATION,
        };
        let mut events = vec![UqcEvent::BroadcastStarted];
        let reached = receivers
            .iter()
            .filter(|(_, distance)| distance.get() <= BROADCAST_RANGE.get())
            .map(|(target, _)| UqcEvent::ReachedEnemy { target: *target });
        events.extend(reached);
        if events.len() == 1 {
            events.push(UqcEvent::NoEnemyInRange);
        }
        UqcEvent::Sequence(events)
    }

    pub fn pause(&mut self) {
        self.pause = PauseState::Paused;
    }

    pub fn resume(&mut self) {
        self.pause = PauseState::Running;
    }

    /// 任務の時計で進んだ時間の分だけ残りを減らす。一時停止中は進めない。
    pub fn advance(&mut self, dt: Seconds) -> Vec<UqcEvent> {
        if self.pause == PauseState::Paused {
            return Vec::new();
        }
        let BroadcastState::Broadcasting { remaining } = self.state else {
            return Vec::new();
        };
        let left = remaining.saturating_sub(dt);
        if left.get() <= TIME_EPSILON.get() {
            self.state = BroadcastState::Idle;
            return vec![UqcEvent::BroadcastEnded];
        }
        self.state = BroadcastState::Broadcasting { remaining: left };
        Vec::new()
    }
}
