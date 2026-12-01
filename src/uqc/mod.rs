//! C-09 UQC 放送。放送の状態を持ち、放送が届く範囲に敵艦がいるかを判定する。
//!
//! 出典: `docs/detailed-design/vessels-weapons.md` 2.3。C-09 は C-06 を知らない。
//! 受け手は「放送の受け手である」印の付いた実体の ID と、自艦からの距離の組で渡される。
//! 放送の状態は「放送していない（`None`）/ 放送中（残り時間の `Some`）」で持つ。

use crate::units::{BroadcastStatus, Distance, Gate, Seconds, VesselId, impl_gate};

#[cfg(feature = "test-support")]
pub mod testing;

/// 放送が届く範囲。含む。サーモクラインの影響は受けない。
const BROADCAST_RANGE: Distance = Distance::from_const(1500.0);
/// 放送の長さ。
const BROADCAST_DURATION: Seconds = Seconds::from_const(30.0);
/// 時間の比較の許容差。f32 の引き算で 30 - 29.9 - 0.1 が 0 にならないため。
const TIME_EPSILON: Seconds = Seconds::from_const(1e-4);

/// 放送する曲を使えるか。未取得の間は「使えない」として扱う。宣言順が下の表の添字になる。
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

// 報告を出すのは「曲が使えない」だけ（放送中の拒否は報告にしない）。
impl_gate!(BroadcastRefusal, [Some(()), None]);

/// 曲の可否ごとの拒否の理由（`None` は拒否しない）。添字は `MusicAvailability`。
const MUSIC_REFUSAL: [Option<BroadcastRefusal>; 3] = [
    Some(BroadcastRefusal::MusicUnavailable),
    None,
    Some(BroadcastRefusal::MusicUnavailable),
];

/// 曲の可否が変わるかどうか（2 次元の表。行は今の値、列は新しい値）。`Some` は変わる。
const MUSIC_CHANGED: [[Option<()>; 3]; 3] = [
    [None, Some(()), Some(())],
    [Some(()), None, Some(())],
    [Some(()), Some(()), None],
];

/// C-09 が出す出来事を読む受け手。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
/// 使わない場合は空の実装を書く（場合を足すと、全部の受け手が実装するまでコンパイルが止まる）。
pub trait UqcReceiver {
    fn broadcast_started(&mut self, event: &BroadcastStarted);
    fn broadcast_refused(&mut self, event: &BroadcastRefused);
    fn reached_enemy(&mut self, event: &ReachedEnemy);
    fn no_enemy_in_range(&mut self, event: &NoEnemyInRange);
    fn broadcast_ended(&mut self, event: &BroadcastEnded);
}

/// C-09 が出す出来事の共通の型。放送の開始は、出した順に 1 つの `Vec<Box<dyn UqcFact>>` に溜める。
pub trait UqcFact: std::fmt::Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn UqcReceiver);
}

/// 放送を始めた。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastStarted;

/// 放送できない（拒否の理由を載せる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastRefused {
    pub reason: BroadcastRefusal,
}

/// 放送が敵艦に届いた。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReachedEnemy {
    pub target: VesselId,
}

/// 届く範囲に敵艦がいない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoEnemyInRange;

/// 放送が終わった。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastEnded;

impl UqcFact for BroadcastStarted {
    fn deliver(&self, receiver: &mut dyn UqcReceiver) {
        receiver.broadcast_started(self);
    }
}

impl UqcFact for BroadcastRefused {
    fn deliver(&self, receiver: &mut dyn UqcReceiver) {
        receiver.broadcast_refused(self);
    }
}

impl UqcFact for ReachedEnemy {
    fn deliver(&self, receiver: &mut dyn UqcReceiver) {
        receiver.reached_enemy(self);
    }
}

impl UqcFact for NoEnemyInRange {
    fn deliver(&self, receiver: &mut dyn UqcReceiver) {
        receiver.no_enemy_in_range(self);
    }
}

impl UqcFact for BroadcastEnded {
    fn deliver(&self, receiver: &mut dyn UqcReceiver) {
        receiver.broadcast_ended(self);
    }
}

/// 一時停止の印。`pause` が付け、`resume` が外す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Paused;

#[derive(Debug, Clone)]
pub struct Uqc {
    music: MusicAvailability,
    /// 放送中のとき残り時間を持つ。`None` は放送していない。
    remaining: Option<Seconds>,
    pause: Option<Paused>,
}

impl Default for Uqc {
    fn default() -> Uqc {
        Uqc {
            music: MusicAvailability::Unknown,
            remaining: None,
            pause: None,
        }
    }
}

impl Uqc {
    /// 放送の状態だけを戻す。曲の可否は変えない。
    pub fn prepare(&mut self) {
        self.remaining = None;
        self.pause = None;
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
        MUSIC_CHANGED[self.music as usize][music as usize].map(|_| {
            self.music = music;
            music
        })
    }

    pub fn music_availability(&self) -> MusicAvailability {
        self.music
    }

    pub fn is_broadcasting(&self) -> BroadcastStatus {
        self.remaining
            .map_or(BroadcastStatus::Idle, |_| BroadcastStatus::OnAir)
    }

    /// 放送の残り時間。放送していないときは 0。
    pub fn remaining(&self) -> Seconds {
        self.remaining.unwrap_or(Seconds::from_const(0.0))
    }

    /// CMD-10。受け手ごとの距離は、放送を始めた瞬間に 1 回だけ判定する。
    pub fn start_broadcast(&mut self, receivers: &[(VesselId, Distance)]) -> Vec<Box<dyn UqcFact>> {
        let refusal = MUSIC_REFUSAL[self.music as usize].or(self
            .remaining
            .map(|_| BroadcastRefusal::AlreadyBroadcasting));
        refusal.map_or_else(
            || self.begin(receivers),
            |reason| vec![boxed(BroadcastRefused { reason })],
        )
    }

    /// 拒否のない放送の開始。放送を始めた出来事、届く範囲の受け手、届く範囲に敵艦がいない場合の出来事を、この順に返す。
    fn begin(&mut self, receivers: &[(VesselId, Distance)]) -> Vec<Box<dyn UqcFact>> {
        self.remaining = Some(BROADCAST_DURATION);
        let reached: Vec<Box<dyn UqcFact>> = receivers
            .iter()
            .filter(|(_, distance)| distance.get() <= BROADCAST_RANGE.get())
            .map(|(target, _)| boxed(ReachedEnemy { target: *target }))
            .collect();
        let none_in_range: Option<()> = reached.first().map_or(Some(()), |_| None);
        let mut events: Vec<Box<dyn UqcFact>> = vec![boxed(BroadcastStarted)];
        events.extend(reached);
        none_in_range
            .into_iter()
            .for_each(|()| events.push(boxed(NoEnemyInRange)));
        events
    }

    pub fn pause(&mut self) {
        self.pause = Some(Paused);
    }

    pub fn resume(&mut self) {
        self.pause = None;
    }

    /// 任務の時計で進んだ時間の分だけ残りを減らす。一時停止中は進めない。
    pub fn advance(&mut self, dt: Seconds) -> Vec<Box<dyn UqcFact>> {
        let paused = self.pause;
        paused.map_or_else(|| self.run(dt), |_| Vec::new())
    }

    /// 放送中なら残りを減らす。放送していなければ何もしない。
    fn run(&mut self, dt: Seconds) -> Vec<Box<dyn UqcFact>> {
        let remaining = self.remaining;
        remaining.map_or_else(Vec::new, |remaining| self.tick(remaining, dt))
    }

    fn tick(&mut self, remaining: Seconds, dt: Seconds) -> Vec<Box<dyn UqcFact>> {
        let left = remaining.saturating_sub(dt);
        if left.get() <= TIME_EPSILON.get() {
            self.remaining = None;
            vec![boxed(BroadcastEnded)]
        } else {
            self.remaining = Some(left);
            Vec::new()
        }
    }
}

/// 出来事を 1 つの共通の型の箱に入れる。
fn boxed<F: UqcFact + 'static>(fact: F) -> Box<dyn UqcFact> {
    Box::new(fact)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_MUSIC: [MusicAvailability; 3] = [
        MusicAvailability::Unknown,
        MusicAvailability::Available,
        MusicAvailability::Unavailable,
    ];

    // AC-branching-01 BR-03: 曲の可否の 2 次元の表は、全部の組（3 × 3）を 1 回ずつ引く。変わるのは値が違うときだけ
    #[test]
    fn music_changed_is_checked_for_every_pair() {
        for (row, current) in ALL_MUSIC.into_iter().enumerate() {
            for (column, next) in ALL_MUSIC.into_iter().enumerate() {
                let expected: Option<()> = if current == next { None } else { Some(()) };
                assert_eq!(
                    MUSIC_CHANGED[row][column], expected,
                    "{current:?} -> {next:?}"
                );
            }
        }
    }

    // AC-branching-01 BR-01: 拒否の理由の表は、曲の可否の全部の値を 1 回ずつ引く（使えるときだけ拒否しない）
    #[test]
    fn music_refusal_is_checked_for_every_availability() {
        assert_eq!(MUSIC_REFUSAL.len(), ALL_MUSIC.len());
        for (index, music) in ALL_MUSIC.into_iter().enumerate() {
            assert_eq!(music as usize, index);
            let expected: Option<BroadcastRefusal> = match music {
                MusicAvailability::Unknown => Some(BroadcastRefusal::MusicUnavailable),
                MusicAvailability::Available => None,
                MusicAvailability::Unavailable => Some(BroadcastRefusal::MusicUnavailable),
            };
            assert_eq!(MUSIC_REFUSAL[index], expected, "{music:?}");
        }
    }
}
