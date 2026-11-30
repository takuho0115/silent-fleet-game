//! C-14 状況の送出。各コンポーネントの出来事と状態から通知（NTF-01〜11）を作り、出した順に溜める。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.1、3.3、4.4。C-06 の艦艇の位置は読まない（RL-03）。
//! 溜めた通知を JS へ渡すのは C-15（`deliver`）で、ここは通知の中身と順序と間隔だけを決める。

use bevy::prelude::*;

use crate::bridge::crew::{self, CrewReport};
use crate::bridge::events::{
    BroadcastNotice, ContactNotice, EstimateNotice, Notification, PingPhase, StateTrigger, TacticalFrame,
    TelemetryFrame, WeaponNotice,
};
use crate::bridge::commands::CommandRejectReason;
use crate::mission::{Emitted, MissionElapsed, MissionEvent, MissionState};
use crate::situation::{enemy_hears_own, FrameFacts, SituationEvent, SituationLevel};
use crate::sonar::{SonarEvent, TrackedTarget};
use crate::submarine::{OwnShip, OwnShipEvent, OwnShipState};
use crate::acoustics::DetectionEvent;
use crate::units::{Finite, HorizontalOffset, HorizontalPosition, Seconds, TargetId};
use crate::uqc::UqcEvent;
use crate::weapons::{DecoyStock, HitEntity, TorpedoSide, TorpedoStock, WeaponsEvent};

/// NTF-02 の間隔（実時間、秒）。
pub const TELEMETRY_INTERVAL_SECONDS: f32 = 0.1; // primitive-ok: 設計 3.3 の間隔
/// NTF-06 の間隔（実時間、秒）。
pub const TACTICAL_INTERVAL_SECONDS: f32 = 0.5; // primitive-ok: 設計 3.3 の間隔
/// f32 の足し算の丸め誤差の許容（秒）。0.0999 + 0.0001 が間隔に届くようにする。
const CLOCK_TOLERANCE_SECONDS: f32 = 1e-5; // primitive-ok: 実時間の比較の許容差

/// 実時間で数える間隔。1 回で複数回分遅れても、出すのは 1 回だけ。
#[derive(Debug, Clone, Copy)]
struct IntervalClock {
    interval: f32, // primitive-ok: 設計 3.3 の間隔
    stored: f32,   // primitive-ok: 実時間の合計
}

impl IntervalClock {
    fn new(interval: f32) -> IntervalClock { // primitive-ok: 設計 3.3 の間隔
        IntervalClock { interval, stored: 0.0 }
    }

    fn reset(&mut self) {
        self.stored = 0.0;
    }

    fn tick(&mut self, dt: Seconds) -> bool { // primitive-ok: 真偽の判定結果
        self.stored += dt.get();
        if self.stored + CLOCK_TOLERANCE_SECONDS < self.interval {
            return false;
        }
        let periods: f32 = ((self.stored + CLOCK_TOLERANCE_SECONDS) / self.interval).floor(); // primitive-ok: 計算の途中値
        self.stored = (self.stored - periods * self.interval).max(0.0);
        true
    }
}

/// `flush` が読む、この瞬間の状態。
pub struct PublishView<'a> {
    pub state: Option<&'a MissionState>,
    pub own_ship: Option<&'a OwnShipState>,
    /// C-07 の「探知中の目標の一覧」。ここ以外から目標の情報を作らない。
    pub tracked: &'a [TrackedTarget],
    pub designated: Option<TargetId>,
    pub torpedo_stock: TorpedoStock,
    pub decoy_stock: DecoyStock,
}

/// 自艦の状態を World から読む。自艦の実体が無いときは「なし」。
pub fn own_ship_state(world: &World) -> Option<&OwnShipState> {
    world.iter_entities().find(|entity| entity.contains::<OwnShip>()).and_then(|entity| entity.get::<OwnShipState>())
}

fn relative(estimate: HorizontalPosition, own: HorizontalPosition) -> Option<HorizontalOffset> {
    let east: Finite = Finite::new(estimate.east().get() - own.east().get()).ok()?;
    let north: Finite = Finite::new(estimate.north().get() - own.north().get()).ok()?;
    Some(HorizontalOffset::new(east, north))
}

/// 通知の溜め場と、間隔・変化の記録。
#[derive(Resource, Debug)]
pub struct Publisher {
    outbox: Vec<Notification>,
    ready_sent: bool, // primitive-ok: 真偽の状態
    start_pending: bool, // primitive-ok: 真偽の状態
    broadcast_collapse_announced: bool, // primitive-ok: 真偽の状態
    announced_level: Option<SituationLevel>,
    telemetry_clock: IntervalClock,
    tactical_clock: IntervalClock,
    last_tactical: Option<TacticalFrame>,
}

impl Default for Publisher {
    fn default() -> Publisher {
        Publisher::new()
    }
}

impl Publisher {
    pub fn new() -> Publisher {
        Publisher {
            outbox: Vec::new(),
            ready_sent: false,
            start_pending: false,
            broadcast_collapse_announced: false,
            announced_level: None,
            telemetry_clock: IntervalClock::new(TELEMETRY_INTERVAL_SECONDS),
            tactical_clock: IntervalClock::new(TACTICAL_INTERVAL_SECONDS),
            last_tactical: None,
        }
    }

    /// 溜めた通知を、出した順に取り出す。
    pub fn take(&mut self) -> Vec<Notification> {
        std::mem::take(&mut self.outbox)
    }

    pub fn push(&mut self, notification: Notification) {
        self.outbox.push(notification);
    }

    pub fn push_report(&mut self, report: CrewReport, elapsed: MissionElapsed) {
        self.outbox.push(Notification::Crew { report, elapsed });
    }

    // ---- C-12 ----------------------------------------------------------------------------

    /// 下令の拒否。CMD-11〜15 の拒否（DE-12、DE-13）は C-11 の出来事で、ここへ来ない。
    pub fn on_command_rejected(&mut self, reason: &CommandRejectReason, elapsed: MissionElapsed) {
        self.push_report(crew::rejected(reason), elapsed);
    }

    // ---- F3 の出来事 ----------------------------------------------------------------------

    pub fn on_own_ship(&mut self, events: &[OwnShipEvent], elapsed: MissionElapsed) {
        for event in events {
            if let Some(report) = crew::from_own_ship(event) {
                self.push_report(report, elapsed);
            }
            if let OwnShipEvent::ModeChanged(mode) = event {
                self.outbox.push(Notification::Mode(*mode));
            }
        }
    }

    /// 聞き手が敵艦で音源が自艦のものだけを報告にする。印は C-05 の「自艦である」と C-10 の「敵艦である」。
    pub fn on_detections(&mut self, world: &World, events: &[DetectionEvent], elapsed: MissionElapsed) {
        let enemy_to_own = |listener: Entity, source: Entity| enemy_hears_own(world, listener, source);
        for event in events {
            match *event {
                DetectionEvent::SourceDetected { listener, source, .. } if enemy_to_own(listener, source) => {
                    self.push_report(crew::detected_by_enemy(), elapsed);
                }
                DetectionEvent::SourceEnteredBaffle { listener, source } if enemy_to_own(listener, source) => {
                    self.push_report(crew::baffle_entered(), elapsed);
                }
                _ => {}
            }
        }
    }

    pub fn on_sonar(&mut self, events: &[SonarEvent], elapsed: MissionElapsed) {
        for event in events {
            match event {
                SonarEvent::PingEmitted => self.outbox.push(Notification::Ping(PingPhase::Sent)),
                SonarEvent::EchoReturned { .. } => self.outbox.push(Notification::Ping(PingPhase::Echo)),
                _ => {}
            }
            if let Some(report) = crew::from_sonar(event) {
                self.push_report(report, elapsed);
            }
        }
    }

    pub fn on_weapons(&mut self, events: &[WeaponsEvent], elapsed: MissionElapsed) {
        for event in events {
            if let Some(report) = crew::from_weapons(event) {
                self.push_report(report, elapsed);
            }
            let notice: Option<WeaponNotice> = match event {
                WeaponsEvent::TorpedoFired { side: TorpedoSide::OwnShip, .. } => Some(WeaponNotice::TorpedoLaunched),
                WeaponsEvent::DecoyDeployed => Some(WeaponNotice::DecoyDeployed),
                WeaponsEvent::Hit { hit: HitEntity::Contact(_), side: TorpedoSide::OwnShip, .. } => {
                    Some(WeaponNotice::TorpedoHit)
                }
                WeaponsEvent::Hit { hit: HitEntity::OwnShip, .. } => Some(WeaponNotice::OwnShipHit),
                _ => None,
            };
            if let Some(notice) = notice {
                self.outbox.push(Notification::WeaponEvent(notice));
            }
        }
    }

    pub fn on_uqc(&mut self, events: &[UqcEvent], elapsed: MissionElapsed) {
        for event in events {
            for report in crew::from_uqc(event) {
                self.push_report(report, elapsed);
            }
            for single in event.iter() {
                match single {
                    UqcEvent::BroadcastStarted => {
                        self.broadcast_collapse_announced = false;
                        self.outbox.push(Notification::Broadcast(BroadcastNotice::Started));
                    }
                    UqcEvent::ReachedEnemy { .. } if !self.broadcast_collapse_announced => {
                        self.broadcast_collapse_announced = true;
                        self.outbox.push(Notification::Broadcast(BroadcastNotice::MoraleCollapseStarted));
                    }
                    UqcEvent::BroadcastEnded => self.outbox.push(Notification::Broadcast(BroadcastNotice::Ended)),
                    _ => {}
                }
            }
        }
    }

    /// F3 のあとに、同じフレームの出来事を、下令の拒否・C-05・C-04・C-07・C-08・C-09 の順に出す。
    pub fn on_simulation(&mut self, world: &World, facts: &FrameFacts<'_>, elapsed: MissionElapsed) {
        self.on_own_ship(facts.own_ship, elapsed);
        self.on_detections(world, facts.detections, elapsed);
        self.on_sonar(facts.sonar, elapsed);
        self.on_weapons(facts.weapons, elapsed);
        self.on_uqc(facts.uqc, elapsed);
    }

    // ---- C-10・C-11 の出来事 --------------------------------------------------------------

    /// 結果（NTF-08）を状態（NTF-07）より先に出す。C-11 が積んだ順をそのまま保つ。
    pub fn on_mission(&mut self, emitted: &Emitted) {
        for event in &emitted.mission {
            match event {
                MissionEvent::StateChanged(change) => {
                    let trigger: StateTrigger = StateTrigger::from_cause(change.cause);
                    if matches!(trigger, StateTrigger::Sortie | StateTrigger::Retry) {
                        self.start_pending = true;
                        self.announced_level = None;
                    }
                    if change.to.is_none() {
                        self.start_pending = false;
                        self.announced_level = None;
                    }
                    self.outbox.push(Notification::MissionState {
                        state: change.to.clone(),
                        trigger,
                        elapsed: change.elapsed,
                    });
                }
                MissionEvent::ResultFixed(result) => self.outbox.push(Notification::MissionResult {
                    outcome: result.outcome,
                    elapsed: result.elapsed,
                    tactics: result.tactics,
                }),
                MissionEvent::Rejected(_) => {}
            }
        }
        for event in &emitted.situation {
            if let SituationEvent::LevelChanged(change) = event
                && self.announced_level != Some(change.to)
            {
                self.announced_level = Some(change.to);
                self.outbox.push(Notification::Situation(change.to));
            }
        }
    }

    // ---- 状態から作る通知 ------------------------------------------------------------------

    fn tactical_frame(view: &PublishView<'_>) -> TacticalFrame {
        let own: Option<HorizontalPosition> = view.own_ship.map(|state| state.position().horizontal());
        let contacts: Vec<ContactNotice> = view
            .tracked
            .iter()
            .map(|target| ContactNotice {
                id: target.id,
                bearing: target.bearing,
                kind: target.kind,
                estimate: EstimateNotice {
                    position: own
                        .zip(target.estimate.position)
                        .and_then(|(own, estimate)| relative(estimate.position(), own)),
                    course: target.estimate.course,
                    speed: target.estimate.speed,
                },
                designated: view.designated == Some(target.id),
            })
            .collect();
        TacticalFrame { contacts, torpedo_stock: view.torpedo_stock, decoy_stock: view.decoy_stock }
    }

    fn push_telemetry(&mut self, view: &PublishView<'_>) {
        if let Some(state) = view.own_ship {
            self.outbox.push(Notification::Telemetry(TelemetryFrame::from_state(state)));
        }
    }

    fn push_tactical(&mut self, frame: TacticalFrame) {
        self.last_tactical = Some(frame.clone());
        self.outbox.push(Notification::Tactical(frame));
    }

    /// 任務の開始時の一括（NTF-03、NTF-02、NTF-06）を出したことにして、以後の変化の基準にする。
    pub fn mark_start_published(&mut self, view: &PublishView<'_>) {
        self.start_pending = false;
        self.telemetry_clock.reset();
        self.tactical_clock.reset();
        self.last_tactical = Some(Publisher::tactical_frame(view));
    }

    /// 1 フレームの終わりに呼ぶ。起動後の最初の NTF-01、任務の開始時の一括、実時間の間隔の通知、変化した NTF-06 を出す。
    pub fn flush(&mut self, view: &PublishView<'_>, real_delta: Seconds) {
        if !self.ready_sent {
            self.ready_sent = true;
            self.outbox.push(Notification::ready_from_scenario());
        }
        if !matches!(view.state, Some(MissionState::Running { .. } | MissionState::Paused { .. })) {
            return;
        }
        if self.start_pending {
            self.start_pending = false;
            if let Some(state) = view.own_ship {
                self.outbox.push(Notification::Mode(state.mode()));
            }
            self.push_telemetry(view);
            self.push_tactical(Publisher::tactical_frame(view));
            self.telemetry_clock.reset();
            self.tactical_clock.reset();
            return;
        }
        if self.telemetry_clock.tick(real_delta) {
            self.push_telemetry(view);
        }
        let frame: TacticalFrame = Publisher::tactical_frame(view);
        let due: bool = self.tactical_clock.tick(real_delta); // primitive-ok: 真偽の判定結果
        if due || self.last_tactical.as_ref() != Some(&frame) {
            self.push_tactical(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(raw: f32) -> Seconds { // primitive-ok: 試験用の値
        Seconds::new(Finite::new(raw).unwrap_or_else(|_| unreachable!("有限"))).unwrap_or_else(|_| unreachable!("0 以上"))
    }

    #[test]
    fn interval_fires_once_even_when_many_periods_pass() {
        let mut clock: IntervalClock = IntervalClock::new(0.1);
        assert!(!clock.tick(seconds(0.0999)));
        assert!(clock.tick(seconds(0.0001)));
        assert!(clock.tick(seconds(0.45)));
        assert!(!clock.tick(seconds(0.01)));
    }
}
