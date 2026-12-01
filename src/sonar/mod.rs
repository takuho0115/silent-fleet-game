//! C-07 ソナーと目標運動解析。探知中の目標の一覧、推定、アクティブソナーの発信と反響、魚雷の探知を持つ。
//!
//! 出典: `docs/detailed-design/acoustics-sonar.md` 2.2。真の位置・距離はこのモジュールの中だけで使い、
//! 外へ出すのは `TargetId`・方位・推定値（誤差を載せた値）に限る（RL-03）。

#[cfg(feature = "test-support")]
pub mod testing;
mod values;

use std::collections::{BTreeMap, HashMap, HashSet};

use bevy::log::warn;
use bevy::prelude::*;

use crate::acoustics::{
    DetectionFact, DetectionReceiver, Listener, SoundSource, SourceDetected, SourceEnteredBaffle,
    SourceKind, SourceLeftBaffle, SourceLost, SourceMasked, SourceUnmasked, active_echo_candidates,
    listeners_with_baffle_containing, observe,
};
use crate::submarine::OwnShip;
use crate::units::{
    AngleSpan, Bearing, Count, Depth, Detection, Distance, EstimatedPosition, Finite,
    FrameDeltaSeconds, Gate, Heading, HorizontalPosition, KNOT_TO_MPS, MetersPerSecond,
    MissionClock, Seconds, Speed, TargetId, UnitFraction, impl_gate,
};

pub use crate::units::{EchoDelay, EstimateConfidence, EstimatedSpeed};
pub use values::{
    DetectionOrigin, EchoReturned, EstimateUpdated, PingEmitted, RearIlluminationJudged, SonarFact,
    SonarReceiver, TargetAcquired, TargetEstimate, TargetKind, TargetLost, TorpedoInbound,
    TrackedTarget,
};

/// 音速。反響の遅れの計算に使う。
const SPEED_OF_SOUND: MetersPerSecond = MetersPerSecond::from_const(1500.0);
/// 最初の推定が出るまでの観測時間。
const FIRST_ESTIMATE_TIME: Seconds = Seconds::from_const(20.0);
/// 推定の精度が上限になるまでの観測時間。
const FULL_ESTIMATE_TIME: Seconds = Seconds::from_const(90.0);
/// 推定を報告する間隔。
const ESTIMATE_REPORT_INTERVAL: Seconds = Seconds::from_const(30.0);
/// 種別の特定までの観測時間。
const IDENTIFICATION_TIME: Seconds = Seconds::from_const(8.0);
/// 反響した目標を探知中に残す時間。
const ECHO_HOLD: Seconds = Seconds::from_const(10.0);
/// 反響の時点の確からしさ。
const ECHO_CONFIDENCE: EstimateConfidence = EstimateConfidence::from_const(0.8);
/// 再探知のとき観測時間に掛ける割合。
const RESUME_RATIO: UnitFraction = UnitFraction::from_const(0.5);
/// 自艦に向かう魚雷とみなす角度。
const INBOUND_ANGLE: AngleSpan = AngleSpan::from_const(25.0);
/// 探知中の一覧の最大数。
const MAX_TRACKED_TARGETS: Count = Count::from_const(32);
/// 反響の距離の誤差の割合の上限。
const ECHO_DISTANCE_ERROR: UnitFraction = UnitFraction::from_const(0.02);
/// 反響の方位の誤差の上限。
const ECHO_BEARING_ERROR: AngleSpan = AngleSpan::from_const(1.0);
/// 動いたとみなす最小の水平移動。止まっている目標の針路を決めない。
const MIN_MOVE_M: Distance = Distance::from_const(0.01);
/// 時計の丸め誤差の許容。反響の予定の時刻の比較に使う。
const DUE_TOLERANCE_S: Seconds = Seconds::from_const(1e-3);
/// 距離の誤差の割合（信頼度 0 / 1）。
const DISTANCE_ERROR_AT_ZERO: UnitFraction = UnitFraction::from_const(0.50);
const DISTANCE_ERROR_AT_ONE: UnitFraction = UnitFraction::from_const(0.08);
/// 針路の誤差（信頼度 0 / 1）。
const COURSE_ERROR_AT_ZERO: AngleSpan = AngleSpan::from_const(60.0);
const COURSE_ERROR_AT_ONE: AngleSpan = AngleSpan::from_const(8.0);
/// 速力の誤差（kt。信頼度 0 / 1）。
const SPEED_ERROR_AT_ZERO: Speed = Speed::from_const(6.0);
const SPEED_ERROR_AT_ONE: Speed = Speed::from_const(1.0);

/// 信頼度に応じて誤差の大きさを直線で補間する。
macro_rules! error_magnitude {
    ($confidence:expr, $at_zero:expr, $at_one:expr) => {
        $at_zero.get() + ($at_one.get() - $at_zero.get()) * $confidence.get()
    };
}

// ---- 小さな補助 -------------------------------------------------------------------

/// 時間の長さの足し引き。負になる引き算は 0 で止める。
trait SecondsMath: Sized {
    fn advanced(self, by: Seconds) -> Seconds;
    fn reduced(self, by: Seconds) -> Seconds;
    fn resumed(self) -> Seconds;
}

impl SecondsMath for Seconds {
    fn advanced(self, by: Seconds) -> Seconds {
        self + by
    }

    fn reduced(self, by: Seconds) -> Seconds {
        self.saturating_sub(by)
    }

    /// 再探知のとき `RESUME_RATIO` 倍にする。
    fn resumed(self) -> Seconds {
        Seconds::saturating(Finite::or_zero(self.get() * RESUME_RATIO.get()))
    }
}

/// 観測時間が基準に届いたかを `Option` にする。`if` の条件を算術比較だけに保つための変換。
fn reached(observed: Seconds, threshold: Seconds) -> Option<()> {
    if observed.get() >= threshold.get() {
        Some(())
    } else {
        None
    }
}

/// 保持の時間が残っているか（0 より大きい）。
fn positive(hold: Seconds) -> Option<()> {
    if hold.get() > 0.0 { Some(()) } else { None }
}

/// 保持の時間が残っていないか（0 以下）。`positive` と対になる。
fn not_positive(hold: Seconds) -> Option<()> {
    if hold.get() > 0.0 { None } else { Some(()) }
}

/// 保持の時間が切れたか（0 以下）。
fn at_most_zero(hold: Seconds) -> Option<()> {
    if hold.get() <= 0.0 { Some(()) } else { None }
}

/// 距離が前より縮んだか。
fn shrinking(now: Distance, before: Distance) -> Option<()> {
    if now.get() < before.get() {
        Some(())
    } else {
        None
    }
}

/// 針路の差が、自艦に向かうとみなす角度以内か。
fn inbound(course: Heading, to_own: Heading) -> Option<()> {
    if course.delta_to(to_own).magnitude() <= INBOUND_ANGLE {
        Some(())
    } else {
        None
    }
}

/// 誤差の向きを決める種。反響も推定も、一覧に入れた目標の ID から決める（上限で入れなかった目標は反響を返さない）。
#[derive(Debug, Clone, Copy)]
struct Seed(TargetId);

#[derive(Debug, Clone, Copy)]
enum Channel {
    Distance,
    Course,
    Speed,
    EchoDistance,
    EchoBearing,
}

/// −1〜1 の固定の値。同じ種・同じ項目なら毎回同じ。毎フレームの乱数は使わない。
fn error_direction(seed: Seed, channel: Channel) -> Finite {
    let base = u64::from(seed.0.get());
    let mut x = base.wrapping_add((channel as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let unit = (x >> 40) as f32 / 16_777_215.0;
    Finite::or_zero(unit * 2.0 - 1.0)
}

// ---- 状態 -------------------------------------------------------------------------

/// 目標の追跡の状態。探知中か、失探で保持だけしているか。宣言順の添字で引く（`Tracking` が 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackState {
    Tracking,
    Lost,
}

impl_gate!(TrackState, [Some(()), None]);

impl TrackState {
    fn tracking(self) -> Option<()> {
        self.gate()
    }

    fn lost(self) -> Option<()> {
        self.other()
    }
}

/// 位置の確かさ。宣言順の添字で引く（`PassiveOnly` が 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fix {
    PassiveOnly,
    Echoed,
}

impl_gate!(Fix, [None, Some(())]);

impl Fix {
    fn echoed(self) -> Option<()> {
        self.gate()
    }
}

/// 種別の特定の段階。宣言順の添字で引く（`Pending` が 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Identification {
    Pending,
    Done,
}

impl_gate!(Identification, [Some(()), None]);

impl Identification {
    fn pending(self) -> Option<()> {
        self.gate()
    }
}

/// 一覧の 1 件と、失探の間も残す記録（ID と音源の対応、観測時間）。
#[derive(Debug, Clone)]
struct Record {
    source: Entity,
    presence: TrackState,
    bearing: Bearing,
    kind: TargetKind,
    origin: DetectionOrigin,
    estimate: TargetEstimate,
    fix: Fix,
    identification: Identification,
    observed: Seconds,
    hold: Seconds,
    next_report: Seconds,
}

impl Record {
    /// 探知中の記録だけ `Some` にする。
    fn tracked(&self) -> Option<&Record> {
        self.presence.tracking().map(|()| self)
    }

    fn tracked_mut(&mut self) -> Option<&mut Record> {
        self.presence.tracking().map(move |()| self)
    }
}

/// 真の位置の履歴から求めた動き。外へ出さない。
#[derive(Debug, Clone, Copy)]
struct Motion {
    last: HorizontalPosition,
    course: Option<Heading>,
    speed: Speed,
    range: Distance,
    range_before: Distance,
}

#[derive(Debug, Clone, Copy)]
struct EchoPlan {
    source: Entity,
    due: Seconds,
    bearing: Bearing,
    distance: Distance,
    rear: RearMark,
}

/// 背後からの照射の印（AC-044）。宣言順の添字で引く（`Plain` が 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RearMark {
    Plain,
    Illuminating,
}

impl_gate!(RearMark, [None, Some(())]);

impl RearMark {
    fn illuminating(self) -> Option<()> {
        self.gate()
    }
}

/// 発信の要求。値は載せない。
#[derive(Debug, Clone, Copy)]
struct PingRequest;

/// 準備で空に作る入れ物。片付けで消える。
#[derive(Resource, Debug)]
pub struct SonarState {
    elapsed: Seconds,
    last_id: Option<TargetId>,
    records: BTreeMap<TargetId, Record>,
    by_source: HashMap<Entity, TargetId>,
    pings: Vec<PingRequest>,
    plans: Vec<EchoPlan>,
    motions: HashMap<Entity, Motion>,
    torpedoes: HashSet<Entity>,
    notified: HashSet<Entity>,
}

impl Default for SonarState {
    fn default() -> SonarState {
        SonarState {
            elapsed: Seconds::ZERO,
            last_id: None,
            records: BTreeMap::new(),
            by_source: HashMap::new(),
            pings: Vec::new(),
            plans: Vec::new(),
            motions: HashMap::new(),
            torpedoes: HashSet::new(),
            notified: HashSet::new(),
        }
    }
}

/// 真の位置から求めた、ある音源の見え方。このモジュールの外へ出さない。
struct Sighting {
    bearing: Bearing,
    horizontal: Distance,
    own: HorizontalPosition,
    source: HorizontalPosition,
}

fn place_of(transform: &Transform) -> Option<(HorizontalPosition, Depth)> {
    let east = Finite::new(transform.translation.x).ok()?;
    let north = Finite::new(-transform.translation.z).ok()?;
    let depth = Depth::new(Finite::new((-transform.translation.y).max(0.0)).ok()?).ok()?;
    Some((HorizontalPosition::new(east, north), depth))
}

/// 自艦から見た音源の方位・距離。方位と距離は Q-02、水平の距離だけ深度差から求める。
fn sight(world: &World, own: Entity, source: Entity) -> Option<Sighting> {
    let observation = observe(world, own, source, Seconds::ZERO)?;
    let (own_xy, own_depth) = place_of(world.get::<Transform>(own)?)?;
    let (source_xy, source_depth) = place_of(world.get::<Transform>(source)?)?;
    let down = source_depth.get() - own_depth.get();
    let flat = (observation.distance.get().powi(2) - down.powi(2))
        .max(0.0)
        .sqrt();
    let horizontal = Distance::new(Finite::new(flat).ok()?).ok()?;
    Some(Sighting {
        bearing: observation.bearing,
        horizontal,
        own: own_xy,
        source: source_xy,
    })
}

fn kind_of_source(world: &World, source: Entity) -> Option<SourceKind> {
    world.get::<SoundSource>(source).map(SoundSource::kind)
}

/// 音源の種類ごとの目標の種別。宣言順の添字で引く（`SourceKind::ALL` の順）。
const TARGET_KIND_OF: [TargetKind; 7] = [
    TargetKind::Submarine,
    TargetKind::SurfaceShip,
    TargetKind::SurfaceShip,
    TargetKind::MerchantShip,
    TargetKind::Iceberg,
    TargetKind::Unidentified,
    TargetKind::Unidentified,
];

fn target_kind(kind: SourceKind) -> TargetKind {
    TARGET_KIND_OF[kind as usize]
}

/// 探知の扱い。魚雷は判定の対象、ほかは探知中の一覧に入れる。
#[derive(Debug, Clone, Copy)]
enum Handling {
    Target,
    Torpedo,
}

impl_gate!(Handling, [Some(()), None]);

impl Handling {
    fn target(self) -> Option<()> {
        self.gate()
    }

    fn torpedo(self) -> Option<()> {
        self.other()
    }
}

/// 音源の種類ごとの探知の扱い。宣言順の添字で引く（`SourceKind::ALL` の順）。
const HANDLING_OF: [Handling; 7] = [
    Handling::Target,
    Handling::Target,
    Handling::Target,
    Handling::Target,
    Handling::Target,
    Handling::Torpedo,
    Handling::Target,
];

fn handling_of(kind: SourceKind) -> Handling {
    HANDLING_OF[kind as usize]
}

fn own_listener(world: &mut World) -> Option<Entity> {
    world
        .query_filtered::<Entity, (With<OwnShip>, With<Listener>)>()
        .iter(world)
        .next()
}

/// 実体がまだあるか。あれば `Some`。
fn present(world: &World, entity: Entity) -> Option<()> {
    world.get_entity(entity).ok().map(|_| ())
}

/// 実体が消えたか。消えていれば `Some`。
fn gone(world: &World, entity: Entity) -> Option<()> {
    world.get_entity(entity).err().map(|_| ())
}

impl SonarState {
    fn tracking_count(&self) -> Count {
        Count::of_len(self.records.values().filter_map(Record::tracked).count())
    }

    fn next_id(&mut self) -> Option<TargetId> {
        let next = TargetId::new(self.last_id.map_or(1, |id| id.get() + 1))?;
        self.last_id = Some(next);
        Some(next)
    }

    /// 音源を探知中の一覧に入れる。再探知は同じ ID に戻して観測時間を `RESUME_RATIO` 倍にして続ける。
    /// 上限を超えるときは入れない（SE-11）。
    fn admit(
        &mut self,
        source: Entity,
        origin: DetectionOrigin,
        bearing: Bearing,
    ) -> Option<TargetId> {
        let known = self.by_source.get(&source).copied();
        known
            .map(|id| self.readmit(id, origin, bearing))
            .unwrap_or_else(|| self.admit_new(source, origin, bearing))
    }

    /// 対応の付いた音源。失探中なら同じ ID で探知に戻す（上限を超えるときは戻さない）。
    fn readmit(
        &mut self,
        id: TargetId,
        origin: DetectionOrigin,
        bearing: Bearing,
    ) -> Option<TargetId> {
        let tracked = self.tracking_count().get();
        let record = self.records.get_mut(&id)?;
        record.presence.lost().map_or(Some(id), |()| {
            if tracked >= MAX_TRACKED_TARGETS.get() {
                warn!("sonar: tracked target list is full; dropped a re-detected target");
                return None;
            }
            record.presence = TrackState::Tracking;
            record.observed = record.observed.resumed();
            record.origin = origin;
            record.bearing = bearing;
            record.hold = Seconds::ZERO;
            Some(id)
        })
    }

    /// 初めて見る音源。上限を超えるときは入れない（SE-11）。
    fn admit_new(
        &mut self,
        source: Entity,
        origin: DetectionOrigin,
        bearing: Bearing,
    ) -> Option<TargetId> {
        if self.tracking_count().get() >= MAX_TRACKED_TARGETS.get() {
            warn!("sonar: tracked target list is full; dropped a new target");
            return None;
        }
        let id = self.next_id()?;
        self.by_source.insert(source, id);
        self.records.insert(
            id,
            Record {
                source,
                presence: TrackState::Tracking,
                bearing,
                kind: TargetKind::Unidentified,
                origin,
                estimate: TargetEstimate::default(),
                fix: Fix::PassiveOnly,
                identification: Identification::Pending,
                observed: Seconds::ZERO,
                hold: Seconds::ZERO,
                next_report: FIRST_ESTIMATE_TIME,
            },
        );
        Some(id)
    }

    /// 探知を失う。ID・音源の対応・観測時間は残し、推定値は再探知まで公開しない。
    fn lose(&mut self, id: TargetId, out: &mut Vec<Box<dyn SonarFact>>) {
        let source = self
            .records
            .get_mut(&id)
            .and_then(Record::tracked_mut)
            .map(|record| {
                out.push(Box::new(TargetLost {
                    target: id,
                    position: record.estimate.position,
                }));
                record.presence = TrackState::Lost;
                record.estimate = TargetEstimate::default();
                record.fix = Fix::PassiveOnly;
                record.hold = Seconds::ZERO;
                record.source
            });
        source.map(|source| self.motions.remove(&source));
    }

    /// 音源の実体が消えた。対応も含めて捨てる。
    fn vanish(&mut self, id: TargetId, out: &mut Vec<Box<dyn SonarFact>>) {
        self.lose(id, out);
        self.records.remove(&id).into_iter().for_each(|record| {
            self.by_source.remove(&record.source);
            self.motions.remove(&record.source);
        });
    }

    fn confidence(record: &Record) -> EstimateConfidence {
        let ratio = (record.observed.get() / FULL_ESTIMATE_TIME.get()).min(1.0);
        let raw = [ratio, ratio.max(ECHO_CONFIDENCE.get())][record.fix as usize];
        // 0〜1 の外へは出ない（上の計算で保つ）。外れても 0 として扱う。
        EstimateConfidence::new(Finite::or_zero(raw.clamp(0.0, 1.0)))
            .unwrap_or(EstimateConfidence::from_const(0.0))
    }

    /// 真の位置の履歴から動き（針路・速力・距離の変化）を更新する。
    fn track_motion(&mut self, source: Entity, sighting: &Sighting, dt: Seconds) {
        let range = sighting.horizontal;
        let now = sighting.source;
        let before = self
            .motions
            .get(&source)
            .copied()
            .unwrap_or_else(|| Motion {
                last: now,
                course: None,
                speed: Speed::new(Finite::from_const(0.0)),
                range,
                range_before: range,
            });
        let east = now.east().get() - before.last.east().get();
        let north = now.north().get() - before.last.north().get();
        let moved = east.hypot(north);
        let mut motion = Motion {
            last: now,
            range,
            range_before: before.range,
            ..before
        };
        if moved > MIN_MOVE_M.get() {
            motion.course = Finite::new(east.atan2(north).to_degrees())
                .map(Heading::wrap)
                .ok()
                .or(motion.course);
            if dt.get() > 0.0 {
                motion.speed = Finite::new(moved / dt.get() / KNOT_TO_MPS)
                    .ok()
                    .map(Speed::new)
                    .unwrap_or(motion.speed);
            }
        }
        self.motions.insert(source, motion);
    }

    /// 方位・動き・推定を現在の真の位置から作り直す。誤差の向きは ID から決めた固定の値で、フレームごとにぶれない。
    fn refresh(&mut self, world: &World, own: Entity, id: TargetId, dt: Seconds) -> Option<()> {
        let source = self.records.get(&id).map(|r| r.source)?;
        let sighting = sight(world, own, source).or_else(|| {
            warn!("sonar: could not read the position of a tracked source");
            None
        })?;
        self.track_motion(source, &sighting, dt);
        let motion = self.motions.get(&source).copied();
        let record = self.records.get_mut(&id)?;
        record.bearing = sighting.bearing;
        let confidence = SonarState::confidence(record);
        let full = reached(record.observed, FIRST_ESTIMATE_TIME);
        let position = full.or(record.fix.echoed()).and_then(|()| {
            let magnitude =
                error_magnitude!(confidence, DISTANCE_ERROR_AT_ZERO, DISTANCE_ERROR_AT_ONE);
            let scale = 1.0 + error_direction(Seed(id), Channel::Distance).get() * magnitude;
            let range = sighting.horizontal.get() * scale;
            let radians = sighting.bearing.get().to_radians();
            let east = Finite::new(sighting.own.east().get() + radians.sin() * range).ok()?;
            let north = Finite::new(sighting.own.north().get() + radians.cos() * range).ok()?;
            Some(EstimatedPosition::new(HorizontalPosition::new(east, north)))
        });
        let course_and_speed = full.map(|()| {
            let course_magnitude =
                error_magnitude!(confidence, COURSE_ERROR_AT_ZERO, COURSE_ERROR_AT_ONE);
            let speed_magnitude =
                error_magnitude!(confidence, SPEED_ERROR_AT_ZERO, SPEED_ERROR_AT_ONE);
            let base_course = motion.and_then(|m| m.course).map_or(0.0, Heading::get);
            let base_speed = motion.map_or(0.0, |m| m.speed.get());
            let course = Finite::new(
                base_course + error_direction(Seed(id), Channel::Course).get() * course_magnitude,
            )
            .ok()
            .map(Heading::wrap);
            let speed = Finite::new(
                base_speed + error_direction(Seed(id), Channel::Speed).get() * speed_magnitude,
            )
            .ok()
            .map(EstimatedSpeed::saturating);
            (course, speed)
        });
        let (course, speed) = course_and_speed.unwrap_or((None, None));
        record.estimate = TargetEstimate {
            position,
            course,
            speed,
        };
        Some(())
    }

    /// 探知の出来事を受けて、パッシブの探知として一覧に入れる。
    fn admit_detected(
        &mut self,
        world: &World,
        own: Entity,
        source: Entity,
        bearing: Bearing,
    ) -> Option<()> {
        let id = self.admit(source, DetectionOrigin::Passive, bearing)?;
        self.records
            .get_mut(&id)
            .into_iter()
            .for_each(|record| record.origin = DetectionOrigin::Passive);
        self.refresh(world, own, id, Seconds::ZERO)
    }
}

// ---- 準備と片付け -------------------------------------------------------------------

/// 準備。空の一覧と空の予定を作り、`TargetId` の次の番号を 1 に戻す。
pub fn prepare(world: &mut World) {
    teardown(world);
    world.insert_resource(SonarState::default());
}

/// 片付け。一覧、音源と `TargetId` の対応、反響の予定、通知済みの魚雷の記録を消す。
pub fn teardown(world: &mut World) {
    world.remove_resource::<SonarState>();
}

// ---- R-01 発信の要求 -----------------------------------------------------------------

/// R-01 アクティブソナーの発信を 1 回求める。値は載せない。次の「進む」フレームで処理する。
pub fn request_ping(world: &mut World) {
    world.init_resource::<SonarState>();
    world
        .get_resource_mut::<SonarState>()
        .into_iter()
        .for_each(|mut state| state.pings.push(PingRequest));
}

// ---- 毎フレームの処理 ------------------------------------------------------------------

/// C-04 の `run_detection` のあとに呼ぶ。「進む」フレームだけ動き、出来事を返す。
pub fn run_sonar(
    world: &mut World,
    clock: MissionClock,
    detections: &[Box<dyn DetectionFact>],
) -> Vec<Box<dyn SonarFact>> {
    clock.running().map_or_else(Vec::new, |delta| {
        sonar_while_running(world, delta, detections)
    })
}

/// 時計が進んでいるフレームのソナー。止まっているときは呼ばれない。
fn sonar_while_running(
    world: &mut World,
    delta: FrameDeltaSeconds,
    detections: &[Box<dyn DetectionFact>],
) -> Vec<Box<dyn SonarFact>> {
    let dt = Seconds::saturating(Finite::or_zero(delta.get()));
    let mut state = world.remove_resource::<SonarState>().unwrap_or_default();
    let mut out: Vec<Box<dyn SonarFact>> = Vec::new();

    own_listener(world)
        .map_or(Some(()), |own| {
            step(world, &mut state, own, dt, detections, &mut out);
            None
        })
        .into_iter()
        .for_each(|()| {
            warn!("sonar: no own ship; skipped the frame");
            state.pings.clear();
        });

    world.insert_resource(state);
    out
}

fn step(
    world: &mut World,
    state: &mut SonarState,
    own: Entity,
    dt: Seconds,
    detections: &[Box<dyn DetectionFact>],
    out: &mut Vec<Box<dyn SonarFact>>,
) {
    emit_pings(world, state, own, out);
    state.elapsed = state.elapsed.advanced(dt);
    advance_targets(world, state, own, dt, out);
    apply_detections(world, state, own, detections, out);
    deliver_echoes(world, state, own, out);
    judge_torpedoes(world, state, own, dt, out);
}

/// R-01 の処理 1〜3。発信の時刻は時計が進む前の値で数える。
fn emit_pings(
    world: &mut World,
    state: &mut SonarState,
    own: Entity,
    out: &mut Vec<Box<dyn SonarFact>>,
) {
    let requests = std::mem::take(&mut state.pings);
    let elapsed = state.elapsed;
    for _ in requests {
        out.push(Box::new(PingEmitted));
        let candidates = active_echo_candidates(world, own);
        let illuminators = listeners_with_baffle_containing(world, own);
        for candidate in candidates {
            let rear = illuminators
                .iter()
                .copied()
                .find(|s| *s == candidate.source)
                .map_or(RearMark::Plain, |_| RearMark::Illuminating);
            let delay = Finite::new(2.0 * candidate.distance.get() / SPEED_OF_SOUND.get())
                .ok()
                .and_then(|raw| EchoDelay::new(raw).ok());
            delay.into_iter().for_each(|delay| {
                state.plans.push(EchoPlan {
                    source: candidate.source,
                    due: elapsed.advanced(Seconds::saturating(Finite::or_zero(delay.get()))),
                    bearing: candidate.bearing,
                    distance: candidate.distance,
                    rear,
                });
            });
        }
    }
}

/// 探知中の目標の観測時間・保持・方位・推定・種別の特定・報告を進める。
fn advance_targets(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) {
    let ids: Vec<TargetId> = state
        .records
        .iter()
        .filter_map(|(id, record)| record.tracked().map(|_| *id))
        .collect();
    for id in ids {
        advance_target(world, state, own, id, dt, out);
    }
}

/// 1 つの探知中の目標を 1 フレーム進める。音源が消えたら捨て、反響の保持が切れたら失探にする。
fn advance_target(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    id: TargetId,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    let source = state.records.get(&id).map(|r| r.source)?;
    gone(world, source)
        .map(|()| state.vanish(id, out))
        .or_else(|| advance_alive(world, state, own, id, source, dt, out))
}

/// 実体のある目標。反響の保持が切れたものは失探にして、ここで終わる。
fn advance_alive(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    id: TargetId,
    source: Entity,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    let record = state.records.get_mut(&id)?;
    record.observed = record.observed.advanced(dt);
    record.hold = record.hold.reduced(dt);
    let expired = record
        .origin
        .active_echo()
        .and_then(|()| at_most_zero(record.hold));
    expired
        .map(|()| state.lose(id, out))
        .or_else(|| advance_reported(world, state, own, id, source, dt, out))
}

/// 方位と推定を作り直し、種別の特定と推定の報告を出す。
fn advance_reported(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    id: TargetId,
    source: Entity,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    state.refresh(world, own, id, dt);
    let record = state.records.get_mut(&id)?;
    let identify = record
        .identification
        .pending()
        .and_then(|()| reached(record.observed, IDENTIFICATION_TIME));
    identify.into_iter().for_each(|()| {
        record.identification = Identification::Done;
        record.kind = kind_of_source(world, source).map_or(TargetKind::Unidentified, target_kind);
        out.push(Box::new(TargetAcquired {
            target: id,
            bearing: record.bearing,
            kind: record.kind,
        }));
    });
    let report = reached(record.observed, FIRST_ESTIMATE_TIME)
        .and_then(|()| reached(record.observed, record.next_report));
    report.into_iter().for_each(|()| {
        out.push(Box::new(EstimateUpdated { target: id }));
        record.next_report = record.next_report.advanced(ESTIMATE_REPORT_INTERVAL);
    });
    Some(())
}

/// C-04 の出来事のうち、聞き手が自艦のものだけを読む。
fn apply_detections(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    detections: &[Box<dyn DetectionFact>],
    out: &mut Vec<Box<dyn SonarFact>>,
) {
    let mut reader = OwnListenerDetections {
        world,
        state,
        own,
        out,
    };
    detections
        .iter()
        .for_each(|event| event.deliver(&mut reader));
}

/// 聞き手が自艦のものだけを読む受け手。探知と見失いだけを使い、ほかは空の実装。
struct OwnListenerDetections<'a> {
    world: &'a World,
    state: &'a mut SonarState,
    own: Entity,
    out: &'a mut Vec<Box<dyn SonarFact>>,
}

impl DetectionReceiver for OwnListenerDetections<'_> {
    fn source_detected(&mut self, event: &SourceDetected) {
        let own = self.own;
        Some(event.listener)
            .filter(|listener| *listener == own)
            .into_iter()
            .for_each(|_| {
                detected(self.world, self.state, own, event.source, event.bearing);
            });
    }

    fn source_lost(&mut self, event: &SourceLost) {
        let own = self.own;
        Some(event.listener)
            .filter(|listener| *listener == own)
            .into_iter()
            .for_each(|_| {
                lost_source(self.state, event.source, self.out);
            });
    }

    fn source_entered_baffle(&mut self, _event: &SourceEnteredBaffle) {}

    fn source_left_baffle(&mut self, _event: &SourceLeftBaffle) {}

    fn source_masked(&mut self, _event: &SourceMasked) {}

    fn source_unmasked(&mut self, _event: &SourceUnmasked) {}
}

/// 探知の出来事。魚雷は判定の対象に入れ、ほかは一覧に入れる。音源が消えていれば何もしない。
fn detected(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    source: Entity,
    bearing: Bearing,
) -> Option<()> {
    present(world, source)?;
    let kind = kind_of_source(world, source).or_else(|| {
        warn!("sonar: detected source has no sound source component");
        None
    })?;
    let handling = handling_of(kind);
    handling.torpedo().map(|()| state.torpedoes.insert(source));
    handling
        .target()
        .and_then(|()| state.admit_detected(world, own, source, bearing))
}

/// 音源の探知が切れた出来事。魚雷の記録を消すか、一覧の目標を失探にするかを決める。
fn lost_source(
    state: &mut SonarState,
    source: Entity,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    state
        .torpedoes
        .take(&source)
        .map(|_| {
            state.motions.remove(&source);
        })
        .or_else(|| lost_target(state, source, out))
}

/// 一覧の目標の探知が切れた。パッシブの探知は、反響の保持があれば反響に変え、なければ失探にする。
fn lost_target(
    state: &mut SonarState,
    source: Entity,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    let id = state.by_source.get(&source).copied()?;
    let record = state.records.get(&id)?;
    let passive = record.origin.passive();
    let hold = record.hold;
    let echo = passive.and_then(|()| positive(hold));
    let expired = passive.and_then(|()| not_positive(hold));
    echo.into_iter().for_each(|()| {
        state
            .records
            .get_mut(&id)
            .into_iter()
            .for_each(|record| record.origin = DetectionOrigin::ActiveEcho);
    });
    expired.map(|()| state.lose(id, out))
}

/// R-01 の処理 4。時刻になった予定の反響を戻し、印のある予定は続けて照射の判定を出す。
fn deliver_echoes(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    out: &mut Vec<Box<dyn SonarFact>>,
) {
    let now = state.elapsed.get() + DUE_TOLERANCE_S.get();
    let (due, waiting): (Vec<EchoPlan>, Vec<EchoPlan>) = std::mem::take(&mut state.plans)
        .into_iter()
        .partition(|plan| plan.due.get() <= now);
    state.plans = waiting;
    for plan in due {
        deliver_echo(world, state, own, plan, out);
    }
}

/// 1 つの予定の反響を返す。音源が消えていれば何もしない。
fn deliver_echo(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    plan: EchoPlan,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    present(world, plan.source)?;
    let id = state.admit(plan.source, DetectionOrigin::ActiveEcho, plan.bearing)?;
    state.records.get_mut(&id).into_iter().for_each(|record| {
        record.fix = Fix::Echoed;
        record.hold = ECHO_HOLD;
    });
    state.refresh(world, own, id, Seconds::ZERO);
    let distance_error =
        error_direction(Seed(id), Channel::EchoDistance).get() * ECHO_DISTANCE_ERROR.get();
    let bearing_error =
        error_direction(Seed(id), Channel::EchoBearing).get() * ECHO_BEARING_ERROR.get();
    let distance = Distance::saturating(Finite::or_zero(
        plan.distance.get() * (1.0 + distance_error),
    ));
    let bearing = Bearing::wrap(Finite::or_zero(plan.bearing.get() + bearing_error));
    out.push(Box::new(EchoReturned {
        target: id,
        bearing,
        distance,
    }));
    plan.rear
        .illuminating()
        .into_iter()
        .for_each(|()| out.push(Box::new(RearIlluminationJudged { target: id })));
    Some(())
}

/// 探知中の魚雷が自艦に向かっているかを判定する。1 本につき 1 回。針路が決まるまで（最初の判定）は出さない。
fn judge_torpedoes(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) {
    let torpedoes: Vec<Entity> = state.torpedoes.iter().copied().collect();
    for torpedo in torpedoes {
        judge_torpedo(world, state, own, torpedo, dt, out);
    }
}

/// 1 本の魚雷を判定する。実体が消えたら記録を捨てる。
fn judge_torpedo(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    torpedo: Entity,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    gone(world, torpedo)
        .map(|()| {
            state.torpedoes.remove(&torpedo);
            state.motions.remove(&torpedo);
        })
        .or_else(|| judge_flying(world, state, own, torpedo, dt, out))
}

/// 実体のある魚雷の判定。通知済みの魚雷と、針路が決まらない魚雷は出さない。
fn judge_flying(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    torpedo: Entity,
    dt: Seconds,
    out: &mut Vec<Box<dyn SonarFact>>,
) -> Option<()> {
    let sighting = sight(world, own, torpedo)?;
    state.track_motion(torpedo, &sighting, dt);
    state.notified.get(&torpedo).map_or(Some(()), |_| None)?;
    let motion = state.motions.get(&torpedo).copied()?;
    let course = motion.course?;
    let back = Finite::new(sighting.bearing.get() + 180.0).ok()?;
    let to_own = Heading::wrap(back);
    shrinking(motion.range, motion.range_before)
        .and_then(|()| inbound(course, to_own))
        .map(|()| {
            state.notified.insert(torpedo);
            out.push(Box::new(TorpedoInbound {
                bearing: sighting.bearing,
            }));
        })
}

// ---- 照会 Q-05〜Q-07 ---------------------------------------------------------------------

/// Q-05 探知中か（反響の保持中を含む）。一覧に無い ID は `NotDetected`。
pub fn is_tracking(world: &World, id: TargetId) -> Detection {
    let tracked = world
        .get_resource::<SonarState>()
        .and_then(|state| state.records.get(&id))
        .and_then(Record::tracked);
    tracked.map_or(Detection::NotDetected, |_| Detection::Detected)
}

/// Q-06 探知中のときだけ音源の実体。失探中・未知の ID は `None`。
pub fn source_of(world: &World, id: TargetId) -> Option<Entity> {
    let record = world.get_resource::<SonarState>()?.records.get(&id)?;
    record.tracked().map(|record| record.source)
}

/// Q-07 探知中の目標のときだけ `TargetId`。実体の番号から ID を作らず、対応表で引く。
pub fn target_of(world: &World, source: Entity) -> Option<TargetId> {
    let state = world.get_resource::<SonarState>()?;
    let id = *state.by_source.get(&source)?;
    state.records.get(&id)?.tracked().map(|_| id)
}

/// 探知中の目標の一覧。C-08・C-14 が読む。
pub fn tracked_targets(world: &World) -> Vec<TrackedTarget> {
    world
        .get_resource::<SonarState>()
        .map_or_else(Vec::new, |state| {
            state
                .records
                .iter()
                .filter_map(|(id, record)| {
                    record.tracked().map(|record| TrackedTarget {
                        id: *id,
                        bearing: record.bearing,
                        kind: record.kind,
                        origin: record.origin,
                        estimate: record.estimate,
                        confidence: SonarState::confidence(record),
                    })
                })
                .collect()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 値と行の対応を、網羅の `match` で別に書いたもの（表と同じ内容を、表とは別の書き方で確かめる）。
    fn expected_target_kind(kind: SourceKind) -> TargetKind {
        match kind {
            SourceKind::Submarine => TargetKind::Submarine,
            SourceKind::SurfaceShip | SourceKind::Helicopter => TargetKind::SurfaceShip,
            SourceKind::MerchantShip => TargetKind::MerchantShip,
            SourceKind::Iceberg => TargetKind::Iceberg,
            SourceKind::Torpedo | SourceKind::Decoy => TargetKind::Unidentified,
        }
    }

    fn expected_handling(kind: SourceKind) -> Handling {
        match kind {
            SourceKind::Torpedo => Handling::Torpedo,
            _ => Handling::Target,
        }
    }

    #[test]
    fn target_kind_table_matches_each_source_kind() {
        assert_eq!(SourceKind::ALL.len(), TARGET_KIND_OF.len());
        for kind in SourceKind::ALL {
            assert_eq!(target_kind(kind), expected_target_kind(kind));
        }
    }

    #[test]
    fn handling_table_sends_only_torpedoes_to_judgement() {
        assert_eq!(SourceKind::ALL.len(), HANDLING_OF.len());
        for kind in SourceKind::ALL {
            let got = handling_of(kind);
            assert_eq!(
                got.torpedo().is_some(),
                expected_handling(kind).torpedo().is_some()
            );
            assert_eq!(
                got.target().is_some(),
                expected_handling(kind).target().is_some()
            );
        }
    }

    #[test]
    fn two_state_tables_pick_the_declared_side() {
        assert!(TrackState::Tracking.tracking().is_some());
        assert!(TrackState::Lost.tracking().is_none());
        assert!(TrackState::Lost.lost().is_some());
        assert!(Fix::PassiveOnly.echoed().is_none());
        assert!(Fix::Echoed.echoed().is_some());
        assert!(Identification::Pending.pending().is_some());
        assert!(Identification::Done.pending().is_none());
        assert!(RearMark::Plain.illuminating().is_none());
        assert!(RearMark::Illuminating.illuminating().is_some());
    }
}
