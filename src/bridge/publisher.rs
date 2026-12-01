//! C-14 状況の送出。各コンポーネントの出来事と状態から通知（NTF-01〜11）を作り、出した順に溜める。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.1、3.3、4.4。C-06 の艦艇の位置は読まない（RL-03）。
//! 溜めた通知を JS へ渡すのは C-15（`deliver`）で、ここは通知の中身と順序と間隔だけを決める。

use bevy::prelude::*;

use crate::acoustics::{
    DetectionFact, DetectionReceiver, SourceDetected, SourceEnteredBaffle, SourceLeftBaffle,
    SourceLost, SourceMasked, SourceUnmasked,
};
use crate::bridge::commands::Rejection;
use crate::bridge::crew::{self, CrewReport};
use crate::bridge::events::{
    BroadcastNotice, BroadcastStateNotice, ContactNotice, CrewNotice, EstimateNotice,
    MissionResultNotice, MissionStateNotice, ModeNotice, Notification, PingNotice, PingPhase,
    ReadyNotice, SituationNotice, StateTrigger, TacticalFrame, TelemetryFrame, WeaponEventNotice,
    WeaponNotice,
};
use crate::mission::{
    Emitted, MissionElapsed, MissionReceiver, MissionRejected, MissionResult, MissionStateChanged,
    PhaseKind,
};
use crate::situation::{
    FrameFacts, LevelChanged, SituationLevel, SituationReceiver, TacticFirstUsed, enemy_hears_own,
};
use crate::sonar::{
    EchoReturned, EstimateUpdated, PingEmitted, RearIlluminationJudged, SonarFact, SonarReceiver,
    TargetAcquired, TargetLost, TorpedoInbound, TrackedTarget,
};
use crate::submarine::{ModesChanged, OwnShip, OwnShipFact, OwnShipState};
use crate::units::Gate;
use crate::units::{
    Announcement, Designation, Finite, HorizontalOffset, HorizontalPosition, IntervalDue, Seconds,
    StartNotice, TargetId,
};
use crate::uqc::{
    BroadcastEnded, BroadcastRefused, BroadcastStarted, NoEnemyInRange, ReachedEnemy, UqcFact,
    UqcReceiver,
};
use crate::weapons::{
    DecoyDeployed, DecoyRefused, DecoyStock, HitContact, HitDecoy, HitOwnShip, TargetDesignated,
    TargetDesignationRefused, TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit,
    TorpedoFired, TorpedoRefused, TorpedoStock, WeaponsFact, WeaponsReceiver,
};

/// 聞き手が敵艦で音源が自艦の出来事だけを報告にする。ほかの場合は報告に出さない（空の実装）。
struct OwnDetectionReports<'a> {
    publisher: &'a mut Publisher,
    world: &'a World,
    elapsed: MissionElapsed,
}

impl OwnDetectionReports<'_> {
    fn report_if_enemy_hears_own(&mut self, listener: Entity, source: Entity, report: CrewReport) {
        let elapsed = self.elapsed;
        enemy_hears_own(self.world, listener, source)
            .gate()
            .map(|()| report)
            .into_iter()
            .for_each(|report| self.publisher.push_report(report, elapsed));
    }
}

impl DetectionReceiver for OwnDetectionReports<'_> {
    fn source_detected(&mut self, event: &SourceDetected) {
        self.report_if_enemy_hears_own(event.listener, event.source, crew::detected_by_enemy());
    }

    fn source_lost(&mut self, _event: &SourceLost) {}

    fn source_entered_baffle(&mut self, event: &SourceEnteredBaffle) {
        self.report_if_enemy_hears_own(event.listener, event.source, crew::baffle_entered());
    }

    fn source_left_baffle(&mut self, _event: &SourceLeftBaffle) {}

    fn source_masked(&mut self, _event: &SourceMasked) {}

    fn source_unmasked(&mut self, _event: &SourceUnmasked) {}
}

/// C-07 の出来事から通知を決める受け手。発信と反響だけを通知にし、ほかの場合は出さない。
struct SonarNotices<'a> {
    outbox: &'a mut Vec<Box<dyn Notification>>,
}

impl SonarReceiver for SonarNotices<'_> {
    fn target_acquired(&mut self, _event: &TargetAcquired) {}

    fn target_lost(&mut self, _event: &TargetLost) {}

    fn torpedo_inbound(&mut self, _event: &TorpedoInbound) {}

    fn estimate_updated(&mut self, _event: &EstimateUpdated) {}

    fn ping_emitted(&mut self, _event: &PingEmitted) {
        self.outbox.push(Box::new(PingNotice(PingPhase::Sent)));
    }

    fn echo_returned(&mut self, _event: &EchoReturned) {
        self.outbox.push(Box::new(PingNotice(PingPhase::Echo)));
    }

    fn rear_illumination_judged(&mut self, _event: &RearIlluminationJudged) {}
}

/// C-08 の出来事から通知を決める受け手。自艦の発射・デコイの放出・自艦の魚雷の命中・自艦への命中だけを通知にする。
#[derive(Default)]
struct WeaponNotices {
    notices: Vec<WeaponNotice>,
}

impl WeaponsReceiver for WeaponNotices {
    fn target_designated(&mut self, _event: &TargetDesignated) {}

    fn target_designation_refused(&mut self, _event: &TargetDesignationRefused) {}

    fn torpedo_fired(&mut self, event: &TorpedoFired) {
        event
            .side
            .gate()
            .into_iter()
            .for_each(|()| self.notices.push(WeaponNotice::TorpedoLaunched));
    }

    fn torpedo_refused(&mut self, _event: &TorpedoRefused) {}

    fn hit_decoy(&mut self, _event: &HitDecoy) {}

    fn hit_contact(&mut self, event: &HitContact) {
        event
            .side
            .gate()
            .into_iter()
            .for_each(|()| self.notices.push(WeaponNotice::TorpedoHit));
    }

    fn hit_own_ship(&mut self, _event: &HitOwnShip) {
        self.notices.push(WeaponNotice::OwnShipHit);
    }

    fn torpedo_ended_without_hit(&mut self, _event: &TorpedoEndedWithoutHit) {}

    fn target_lost_heading_to_last_position(&mut self, _event: &TargetLostHeadingToLastPosition) {}

    fn decoy_deployed(&mut self, _event: &DecoyDeployed) {
        self.notices.push(WeaponNotice::DecoyDeployed);
    }

    fn decoy_refused(&mut self, _event: &DecoyRefused) {}
}

/// C-09 の出来事から通知を決める受け手。放送の開始と終わり、敵艦に届いた最初の 1 回だけを通知にする。
/// 届いた 2 回目以降と、拒否と、届く範囲に敵艦がいない場合は通知にしない（空の実装）。
struct BroadcastNotices<'a> {
    publisher: &'a mut Publisher,
}

impl UqcReceiver for BroadcastNotices<'_> {
    fn broadcast_started(&mut self, _event: &BroadcastStarted) {
        self.publisher.broadcast_collapse_announced = Announcement::NotYet;
        self.publisher
            .outbox
            .push(Box::new(BroadcastStateNotice(BroadcastNotice::Started)));
    }

    fn broadcast_refused(&mut self, _event: &BroadcastRefused) {}

    fn reached_enemy(&mut self, _event: &ReachedEnemy) {
        self.publisher.announce_collapse_once();
    }

    fn no_enemy_in_range(&mut self, _event: &NoEnemyInRange) {}

    fn broadcast_ended(&mut self, _event: &BroadcastEnded) {
        self.publisher
            .outbox
            .push(Box::new(BroadcastStateNotice(BroadcastNotice::Ended)));
    }
}

/// C-11 の任務の出来事から通知（NTF-07・NTF-08）を決める受け手。要求の拒否は通知にしない（空の実装）。
struct MissionNotices<'a> {
    publisher: &'a mut Publisher,
}

impl MissionReceiver for MissionNotices<'_> {
    fn mission_state_changed(&mut self, change: &MissionStateChanged) {
        let trigger: StateTrigger = StateTrigger::from_cause(change.cause);
        trigger.if_starts_run().into_iter().for_each(|()| {
            self.publisher.start_pending = StartNotice::Pending;
            self.publisher.announced_level = None;
        });
        change.to.is_standby().into_iter().for_each(|()| {
            self.publisher.start_pending = StartNotice::Clear;
            self.publisher.announced_level = None;
        });
        self.publisher.outbox.push(Box::new(MissionStateNotice {
            state: change.to,
            area: change.area.clone(),
            trigger,
            elapsed: change.elapsed,
        }));
    }

    fn mission_result_fixed(&mut self, result: &MissionResult) {
        self.publisher.outbox.push(Box::new(MissionResultNotice {
            outcome: result.outcome,
            elapsed: result.elapsed,
            tactics: result.tactics,
        }));
    }

    fn mission_request_rejected(&mut self, _event: &MissionRejected) {}
}

/// C-10 の戦況の出来事から通知（NTF-09）を決める受け手。戦術の初使用は通知にしない（空の実装）。
struct SituationNotices<'a> {
    publisher: &'a mut Publisher,
}

impl SituationReceiver for SituationNotices<'_> {
    fn level_changed(&mut self, change: &LevelChanged) {
        self.publisher.announce_level(change.to);
    }

    fn tactic_first_used(&mut self, _event: &TacticFirstUsed) {}
}

// 2 値の列挙と状態の契機を Option に変える補助。どちらも宣言順の表で引く。
// units.rs は型定義なので変更せず、ここに置く。

impl StateTrigger {
    /// 任務を始める契機（出撃・再挑戦）だけ `Some` にする（宣言順の先頭 2 つ）。
    fn if_starts_run(self) -> Option<()> {
        [Some(()), Some(()), None, None, None, None, None, None][self as usize]
    }
}

/// 直前に出した状態と違うときだけ `Some` にする（無ければ違う扱い）。
fn if_changed_from(shown: Option<SituationLevel>, level: SituationLevel) -> Option<()> {
    shown.map_or(Some(()), |shown| {
        if (shown as usize) != (level as usize) {
            Some(())
        } else {
            None
        }
    })
}

/// NTF-02 の間隔（実時間）。
pub const TELEMETRY_INTERVAL: Seconds = Seconds::from_const(0.1);
/// NTF-06 の間隔（実時間）。
pub const TACTICAL_INTERVAL: Seconds = Seconds::from_const(0.5);
/// 足し算の丸め誤差の許容。0.0999 + 0.0001 が間隔に届くようにする。
const CLOCK_TOLERANCE: Seconds = Seconds::from_const(1e-5);

/// 実時間で数える間隔。1 回で複数回分遅れても、出すのは 1 回だけ。
#[derive(Debug, Clone, Copy)]
struct IntervalClock {
    interval: Seconds,
    stored: Seconds,
}

impl IntervalClock {
    fn new(interval: Seconds) -> IntervalClock {
        IntervalClock {
            interval,
            stored: Seconds::ZERO,
        }
    }

    fn reset(&mut self) {
        self.stored = Seconds::ZERO;
    }

    fn tick(&mut self, dt: Seconds) -> IntervalDue {
        self.stored = self.stored + dt;
        let reached: Seconds = self.stored + CLOCK_TOLERANCE;
        let periods = reached.count_intervals(self.interval).get();
        if periods > 0 {
            // 過ぎた回数の分だけ間隔を引く（1 回で複数回分遅れても、出すのは 1 回）。
            for _ in 0..periods {
                self.stored = self.stored.saturating_sub(self.interval);
            }
            IntervalDue::Due
        } else {
            IntervalDue::NotYet
        }
    }
}

/// `flush` が読む、この瞬間の状態。
pub struct PublishView<'a> {
    /// 任務の状態の種類。
    pub state: PhaseKind,
    pub own_ship: Option<&'a OwnShipState>,
    /// C-07 の「探知中の目標の一覧」。ここ以外から目標の情報を作らない。
    pub tracked: &'a [TrackedTarget],
    pub designated: Option<TargetId>,
    pub torpedo_stock: TorpedoStock,
    pub decoy_stock: DecoyStock,
}

/// 自艦の状態を World から読む。自艦の実体が無いときは「なし」。
pub fn own_ship_state(world: &World) -> Option<&OwnShipState> {
    let entity = world
        .iter_entities()
        .find_map(|entity| entity.get::<OwnShip>().map(|_| entity.id()))?;
    world.get::<OwnShipState>(entity)
}

fn relative(estimate: HorizontalPosition, own: HorizontalPosition) -> Option<HorizontalOffset> {
    let east: Finite = Finite::new(estimate.east().get() - own.east().get()).ok()?;
    let north: Finite = Finite::new(estimate.north().get() - own.north().get()).ok()?;
    Some(HorizontalOffset::new(east, north))
}

/// 通知の溜め場と、間隔・変化の記録。
#[derive(Resource, Debug)]
pub struct Publisher {
    outbox: Vec<Box<dyn Notification>>,
    ready_sent: Announcement,
    start_pending: StartNotice,
    broadcast_collapse_announced: Announcement,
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
            ready_sent: Announcement::NotYet,
            start_pending: StartNotice::Clear,
            broadcast_collapse_announced: Announcement::NotYet,
            announced_level: None,
            telemetry_clock: IntervalClock::new(TELEMETRY_INTERVAL),
            tactical_clock: IntervalClock::new(TACTICAL_INTERVAL),
            last_tactical: None,
        }
    }

    /// 溜めた通知を、出した順に取り出す。
    pub fn take(&mut self) -> Vec<Box<dyn Notification>> {
        std::mem::take(&mut self.outbox)
    }

    pub fn push(&mut self, notification: Box<dyn Notification>) {
        self.outbox.push(notification);
    }

    pub fn push_report(&mut self, report: CrewReport, elapsed: MissionElapsed) {
        self.outbox.push(Box::new(CrewNotice { report, elapsed }));
    }

    // ---- C-12 ----------------------------------------------------------------------------

    /// 下令の拒否。CMD-11〜15 の拒否（DE-12、DE-13）は C-11 の出来事で、ここへ来ない。
    pub fn on_command_rejected(&mut self, rejection: &Rejection, elapsed: MissionElapsed) {
        self.push_report(crew::rejected(rejection), elapsed);
    }

    // ---- F3 の出来事 ----------------------------------------------------------------------

    pub fn on_own_ship(&mut self, events: &[Box<dyn OwnShipFact>], elapsed: MissionElapsed) {
        for report in crew::from_own_ship_batch(events) {
            self.push_report(report, elapsed);
        }
        for mode in ModesChanged::of(events) {
            self.outbox.push(Box::new(ModeNotice(mode)));
        }
    }

    /// 聞き手が敵艦で音源が自艦のものだけを報告にする。印は C-05 の「自艦である」と C-10 の「敵艦である」。
    pub fn on_detections(
        &mut self,
        world: &World,
        events: &[Box<dyn DetectionFact>],
        elapsed: MissionElapsed,
    ) {
        let mut reports = OwnDetectionReports {
            publisher: self,
            world,
            elapsed,
        };
        events.iter().for_each(|event| event.deliver(&mut reports));
    }

    /// 出来事を 1 件ずつ、通知を先に、報告を後に出す（同じ出来事の中の順を保つ）。
    pub fn on_sonar(&mut self, events: &[Box<dyn SonarFact>], elapsed: MissionElapsed) {
        for event in events {
            let mut notices = SonarNotices {
                outbox: &mut self.outbox,
            };
            event.deliver(&mut notices);
            let mut crew_reports = crew::SonarCrew::default();
            event.deliver(&mut crew_reports);
            crew_reports
                .into_reports()
                .into_iter()
                .for_each(|report| self.push_report(report, elapsed));
        }
    }

    pub fn on_weapons(&mut self, events: &[Box<dyn WeaponsFact>], elapsed: MissionElapsed) {
        for event in events {
            let mut crew_reports = crew::WeaponsCrew::default();
            event.deliver(&mut crew_reports);
            crew_reports
                .into_reports()
                .into_iter()
                .for_each(|report| self.push_report(report, elapsed));
            let mut notices = WeaponNotices::default();
            event.deliver(&mut notices);
            notices
                .notices
                .into_iter()
                .for_each(|notice| self.outbox.push(Box::new(WeaponEventNotice(notice))));
        }
    }

    /// C-09 の出来事を 1 件ずつ、報告を先に、通知を後に出す（出来事の順を保つ）。
    pub fn on_uqc(&mut self, events: &[Box<dyn UqcFact>], elapsed: MissionElapsed) {
        events.iter().for_each(|event| {
            let mut crew_reports: crew::UqcCrew = crew::UqcCrew::default();
            event.deliver(&mut crew_reports);
            crew_reports
                .into_reports()
                .into_iter()
                .for_each(|report| self.push_report(report, elapsed));
            let mut notices: BroadcastNotices<'_> = BroadcastNotices { publisher: self };
            event.deliver(&mut notices);
        });
    }

    /// 集団の崩壊の通知は、放送ごとに 1 回だけ出す。
    fn announce_collapse_once(&mut self) {
        self.broadcast_collapse_announced
            .gate()
            .into_iter()
            .for_each(|()| {
                self.broadcast_collapse_announced = Announcement::Announced;
                self.outbox.push(Box::new(BroadcastStateNotice(
                    BroadcastNotice::MoraleCollapseStarted,
                )));
            });
    }

    /// F3 のあとに、同じフレームの出来事を、下令の拒否・C-05・C-04・C-07・C-08・C-09 の順に出す。
    pub fn on_simulation(
        &mut self,
        world: &World,
        facts: &FrameFacts<'_>,
        elapsed: MissionElapsed,
    ) {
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
            let mut notices: MissionNotices<'_> = MissionNotices {
                publisher: &mut *self,
            };
            event.deliver(&mut notices);
        }
        for event in &emitted.situation {
            let mut notices: SituationNotices<'_> = SituationNotices {
                publisher: &mut *self,
            };
            event.deliver(&mut notices);
        }
    }

    /// 直前に出したものと違う戦況の段階だけを出す。
    fn announce_level(&mut self, level: SituationLevel) {
        if_changed_from(self.announced_level, level)
            .into_iter()
            .for_each(|()| {
                self.announced_level = Some(level);
                self.outbox.push(Box::new(SituationNotice(level)));
            });
    }

    // ---- 状態から作る通知 ------------------------------------------------------------------

    fn tactical_frame(view: &PublishView<'_>) -> TacticalFrame {
        let own: Option<HorizontalPosition> =
            view.own_ship.map(|state| state.position().horizontal());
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
                designated: view
                    .designated
                    .filter(|id| *id == target.id)
                    .map_or(Designation::NotDesignated, |_| Designation::Designated),
            })
            .collect();
        TacticalFrame {
            contacts,
            torpedo_stock: view.torpedo_stock,
            decoy_stock: view.decoy_stock,
        }
    }

    fn push_telemetry(&mut self, view: &PublishView<'_>) {
        view.own_ship.into_iter().for_each(|state| {
            self.outbox
                .push(Box::new(TelemetryFrame::from_state(state)));
        });
    }

    fn push_tactical(&mut self, frame: TacticalFrame) {
        self.last_tactical = Some(frame.clone());
        self.outbox.push(Box::new(frame));
    }

    /// 任務の開始時の一括（NTF-03、NTF-02、NTF-06）を出したことにして、以後の変化の基準にする。
    pub fn mark_start_published(&mut self, view: &PublishView<'_>) {
        self.start_pending = StartNotice::Clear;
        self.telemetry_clock.reset();
        self.tactical_clock.reset();
        self.last_tactical = Some(Publisher::tactical_frame(view));
    }

    /// 1 フレームの終わりに呼ぶ。起動後の最初の NTF-01、任務の開始時の一括、実時間の間隔の通知、変化した NTF-06 を出す。
    pub fn flush(&mut self, view: &PublishView<'_>, real_delta: Seconds) {
        self.ready_sent.gate().into_iter().for_each(|()| {
            self.ready_sent = Announcement::Announced;
            self.outbox.push(Box::new(ReadyNotice::from_scenario()));
        });
        let () = view.state.is_active().map_or((), |()| {
            self.publish_start(view)
                .unwrap_or_else(|| self.publish_intervals(view, real_delta));
        });
    }

    /// 任務の開始時の一括を出す。出し残しが無ければ `None` を返す。
    fn publish_start(&mut self, view: &PublishView<'_>) -> Option<()> {
        self.start_pending.gate().map(|()| {
            self.start_pending = StartNotice::Clear;
            view.own_ship.into_iter().for_each(|state| {
                self.outbox.push(Box::new(ModeNotice(state.mode())));
            });
            self.push_telemetry(view);
            self.push_tactical(Publisher::tactical_frame(view));
            self.telemetry_clock.reset();
            self.tactical_clock.reset();
        })
    }

    /// 実時間の間隔の通知と、変化した NTF-06 を出す。
    fn publish_intervals(&mut self, view: &PublishView<'_>, real_delta: Seconds) {
        self.telemetry_clock
            .tick(real_delta)
            .gate()
            .into_iter()
            .for_each(|()| self.push_telemetry(view));
        let frame: TacticalFrame = Publisher::tactical_frame(view);
        let due: IntervalDue = self.tactical_clock.tick(real_delta);
        let changed: Option<()> = self
            .last_tactical
            .as_ref()
            .filter(|last| **last == frame)
            .map_or(Some(()), |_| None);
        due.gate()
            .or(changed)
            .map(|()| frame)
            .into_iter()
            .for_each(|frame| self.push_tactical(frame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(raw: Finite) -> Seconds {
        Seconds::new(raw).unwrap_or_else(|_| unreachable!("0 以上"))
    }

    // 同じ処理の中で「放送開始 → 曲を使えなくする → 放送開始」が届いたとき、出来事 1 件ごとに報告と通知を出す。
    // 全部の出来事の報告を先に出すと、1 件ずつ出した並びと違う（QR-B01）。
    #[test]
    fn on_uqc_keeps_each_events_report_before_its_notice() {
        use crate::uqc::{BroadcastRefusal, BroadcastRefused};
        fn kinds_of(events: &[Box<dyn UqcFact>]) -> Vec<&'static str> {
            let mut publisher: Publisher = Publisher::new();
            publisher.on_uqc(events, MissionElapsed::ZERO);
            publisher
                .take()
                .iter()
                .map(|notice| {
                    notice
                        .downcast_ref::<CrewNotice>()
                        .map_or("broadcast", |_| "crew")
                })
                .collect()
        }
        let make = || -> Vec<Box<dyn UqcFact>> {
            vec![
                Box::new(BroadcastStarted),
                Box::new(BroadcastRefused {
                    reason: BroadcastRefusal::MusicUnavailable,
                }),
                Box::new(BroadcastStarted),
            ]
        };
        // 1 件ずつ出した並びを連ねたものが、まとめて渡したときの並びと同じ。
        let one_by_one: Vec<&'static str> = make()
            .into_iter()
            .flat_map(|event| kinds_of(&[event]))
            .collect();
        let together: Vec<&'static str> = kinds_of(&make());
        assert_eq!(
            together, one_by_one,
            "出来事の順（報告 → 通知）が崩れている"
        );
        assert_eq!(together[..2], ["crew", "broadcast"]);
    }

    #[test]
    fn interval_fires_once_even_when_many_periods_pass() {
        let mut clock: IntervalClock = IntervalClock::new(TELEMETRY_INTERVAL);
        assert_eq!(
            clock.tick(seconds(Finite::from_const(0.0999))),
            IntervalDue::NotYet
        );
        assert_eq!(
            clock.tick(seconds(Finite::from_const(0.0001))),
            IntervalDue::Due
        );
        assert_eq!(
            clock.tick(seconds(Finite::from_const(0.45))),
            IntervalDue::Due
        );
        assert_eq!(
            clock.tick(seconds(Finite::from_const(0.01))),
            IntervalDue::NotYet
        );
    }
}
