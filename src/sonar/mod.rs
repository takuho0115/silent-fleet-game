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
    DetectionEvent, Listener, SoundSource, SourceKind, active_echo_candidates, listeners_with_baffle_containing,
    observe,
};
use crate::submarine::OwnShip;
use crate::units::{
    Bearing, Depth, Distance, EstimatedPosition, Finite, Heading, HorizontalPosition, KNOT_TO_MPS, MissionClock, Seconds,
    Speed, TargetId,
};

pub use values::{
    DetectionOrigin, EchoDelay, EstimateConfidence, EstimatedSpeed, SonarEvent, TargetEstimate, TargetKind,
    TrackedTarget,
};

/// 音速（m/s）。反響の遅れの計算に使う。
const SPEED_OF_SOUND: f32 = 1500.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 最初の推定が出るまでの観測時間（秒）。
const FIRST_ESTIMATE_TIME: f32 = 20.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 推定の精度が上限になるまでの観測時間（秒）。
const FULL_ESTIMATE_TIME: f32 = 90.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 推定を報告する間隔（秒）。
const ESTIMATE_REPORT_INTERVAL: f32 = 30.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 種別の特定までの観測時間（秒）。
const IDENTIFICATION_TIME: f32 = 8.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 反響した目標を探知中に残す時間（秒）。
const ECHO_HOLD: f32 = 10.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 反響の時点の確からしさ。
const ECHO_CONFIDENCE: f32 = 0.8; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 再探知のとき観測時間に掛ける割合。
const RESUME_RATIO: f32 = 0.5; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 自艦に向かう魚雷とみなす角度（度）。
const INBOUND_ANGLE: f32 = 25.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 探知中の一覧の最大数。
const MAX_TRACKED_TARGETS: usize = 32; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 反響の距離の誤差の割合の上限。
const ECHO_DISTANCE_ERROR: f32 = 0.02; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 反響の方位の誤差の上限（度）。
const ECHO_BEARING_ERROR_DEG: f32 = 1.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 動いたとみなす最小の水平移動（m）。止まっている目標の針路を決めない。
const MIN_MOVE_M: f32 = 0.01; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 時計の丸め誤差の許容（秒）。反響の予定の時刻の比較に使う。
const DUE_TOLERANCE_S: f32 = 1e-3; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 距離の誤差の割合（信頼度 0 / 1）。
const DISTANCE_ERROR_AT_ZERO: f32 = 0.50; // primitive-ok: 型定義に ソナーの定数 の型が無い
const DISTANCE_ERROR_AT_ONE: f32 = 0.08; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 針路の誤差（度。信頼度 0 / 1）。
const COURSE_ERROR_AT_ZERO: f32 = 60.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
const COURSE_ERROR_AT_ONE: f32 = 8.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
/// 速力の誤差（kt。信頼度 0 / 1）。
const SPEED_ERROR_AT_ZERO: f32 = 6.0; // primitive-ok: 型定義に ソナーの定数 の型が無い
const SPEED_ERROR_AT_ONE: f32 = 1.0; // primitive-ok: 型定義に ソナーの定数 の型が無い

/// 信頼度に応じて誤差の大きさを直線で補間する。
macro_rules! error_magnitude {
    ($confidence:expr, $at_zero:expr, $at_one:expr) => {
        $at_zero + ($at_one - $at_zero) * $confidence.get()
    };
}

// ---- 小さな補助 -------------------------------------------------------------------

fn zero() -> Finite {
    Finite::new(0.0).unwrap_or_else(|_| unreachable!("0 is finite"))
}

fn zero_seconds() -> Seconds {
    Seconds::new(zero()).unwrap_or_else(|_| unreachable!("0 is not negative"))
}

/// 時間の長さの足し引き。負になる引き算は 0 で止める。
trait SecondsMath: Sized {
    fn advanced(self, by: Seconds) -> Seconds;
    fn reduced(self, by: Seconds) -> Seconds;
    fn resumed(self) -> Seconds;
}

impl SecondsMath for Seconds {
    fn advanced(self, by: Seconds) -> Seconds {
        let sum = Finite::new(self.get() + by.get()).unwrap_or_else(|_| zero());
        Seconds::new(sum).unwrap_or_else(|_| zero_seconds())
    }

    fn reduced(self, by: Seconds) -> Seconds {
        let rest = Finite::new((self.get() - by.get()).max(0.0)).unwrap_or_else(|_| zero());
        Seconds::new(rest).unwrap_or_else(|_| zero_seconds())
    }

    /// 再探知のとき `RESUME_RATIO` 倍にする。
    fn resumed(self) -> Seconds {
        let scaled = Finite::new(self.get() * RESUME_RATIO).unwrap_or_else(|_| zero());
        Seconds::new(scaled).unwrap_or_else(|_| zero_seconds())
    }
}

/// 時間の定数（秒）を `Seconds` にする。
fn seconds_from(constant: Finite) -> Seconds {
    Seconds::new(constant).unwrap_or_else(|_| zero_seconds())
}

/// 誤差の向きを決める種。反響も推定も、一覧に入れた目標の ID から決める（上限で入れなかった目標は反響を返さない）。
#[derive(Debug, Clone, Copy)]
enum Seed {
    Target(TargetId),
}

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
    let base = match seed {
        Seed::Target(id) => u64::from(id.get()),
    };
    let mut x = base.wrapping_add((channel as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let unit = (x >> 40) as f32 / 16_777_215.0;
    Finite::new(unit * 2.0 - 1.0).unwrap_or_else(|_| zero())
}

// ---- 状態 -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Tracking,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fix {
    PassiveOnly,
    Echoed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Identification {
    Pending,
    Done,
}

/// 一覧の 1 件と、失探の間も残す記録（ID と音源の対応、観測時間）。
#[derive(Debug, Clone)]
struct Record {
    source: Entity,
    presence: Presence,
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

/// 背後からの照射の印（AC-044）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RearMark {
    Plain,
    Illuminating,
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
            elapsed: zero_seconds(),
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
    let observation = observe(world, own, source, zero_seconds())?;
    let (own_xy, own_depth) = place_of(world.get::<Transform>(own)?)?;
    let (source_xy, source_depth) = place_of(world.get::<Transform>(source)?)?;
    let down = source_depth.get() - own_depth.get();
    let flat = (observation.distance.get().powi(2) - down.powi(2)).max(0.0).sqrt();
    let horizontal = Distance::new(Finite::new(flat).ok()?).ok()?;
    Some(Sighting { bearing: observation.bearing, horizontal, own: own_xy, source: source_xy })
}

fn kind_of_source(world: &World, source: Entity) -> Option<SourceKind> {
    world.get::<SoundSource>(source).map(SoundSource::kind)
}

fn target_kind(kind: SourceKind) -> TargetKind {
    match kind {
        SourceKind::Submarine => TargetKind::Submarine,
        SourceKind::SurfaceShip | SourceKind::Helicopter => TargetKind::SurfaceShip,
        SourceKind::MerchantShip => TargetKind::MerchantShip,
        SourceKind::Iceberg => TargetKind::Iceberg,
        SourceKind::Torpedo | SourceKind::Decoy => TargetKind::Unidentified,
    }
}

fn own_listener(world: &mut World) -> Option<Entity> {
    world.query_filtered::<Entity, (With<OwnShip>, With<Listener>)>().iter(world).next()
}

impl SonarState {
    fn tracking_count(&self) -> usize { // primitive-ok: 一覧の件数
        self.records.values().filter(|r| r.presence == Presence::Tracking).count()
    }

    fn next_id(&mut self) -> Option<TargetId> {
        let next = TargetId::new(self.last_id.map_or(1, |id| id.get() + 1))?;
        self.last_id = Some(next);
        Some(next)
    }

    /// 音源を探知中の一覧に入れる。再探知は同じ ID に戻して観測時間を `RESUME_RATIO` 倍にして続ける。
    /// 上限を超えるときは入れない（SE-11）。
    fn admit(&mut self, source: Entity, origin: DetectionOrigin, bearing: Bearing) -> Option<TargetId> {
        let full = self.tracking_count() >= MAX_TRACKED_TARGETS;
        if let Some(id) = self.by_source.get(&source).copied() {
            let record = self.records.get_mut(&id)?;
            if record.presence == Presence::Lost {
                if full {
                    warn!("sonar: tracked target list is full; dropped a re-detected target");
                    return None;
                }
                record.presence = Presence::Tracking;
                record.observed = record.observed.resumed();
                record.origin = origin;
                record.bearing = bearing;
                record.hold = zero_seconds();
            }
            return Some(id);
        }
        if full {
            warn!("sonar: tracked target list is full; dropped a new target");
            return None;
        }
        let id = self.next_id()?;
        self.by_source.insert(source, id);
        self.records.insert(
            id,
            Record {
                source,
                presence: Presence::Tracking,
                bearing,
                kind: TargetKind::Unidentified,
                origin,
                estimate: TargetEstimate::default(),
                fix: Fix::PassiveOnly,
                identification: Identification::Pending,
                observed: zero_seconds(),
                hold: zero_seconds(),
                next_report: seconds_from(Finite::new(FIRST_ESTIMATE_TIME).unwrap_or_else(|_| zero())),
            },
        );
        Some(id)
    }

    /// 探知を失う。ID・音源の対応・観測時間は残し、推定値は再探知まで公開しない。
    fn lose(&mut self, id: TargetId, out: &mut Vec<SonarEvent>) {
        let Some(record) = self.records.get_mut(&id) else { return };
        if record.presence == Presence::Lost {
            return;
        }
        out.push(SonarEvent::TargetLost { target: id, position: record.estimate.position });
        record.presence = Presence::Lost;
        record.estimate = TargetEstimate::default();
        record.fix = Fix::PassiveOnly;
        record.hold = zero_seconds();
        self.motions.remove(&record.source);
    }

    /// 音源の実体が消えた。対応も含めて捨てる。
    fn vanish(&mut self, id: TargetId, out: &mut Vec<SonarEvent>) {
        self.lose(id, out);
        if let Some(record) = self.records.remove(&id) {
            self.by_source.remove(&record.source);
            self.motions.remove(&record.source);
        }
    }

    fn confidence(record: &Record) -> EstimateConfidence {
        let ratio = (record.observed.get() / FULL_ESTIMATE_TIME).min(1.0);
        let raw = match record.fix {
            Fix::Echoed => ratio.max(ECHO_CONFIDENCE),
            Fix::PassiveOnly => ratio,
        };
        EstimateConfidence::saturating(Finite::new(raw).unwrap_or_else(|_| zero()))
    }

    /// 真の位置の履歴から動き（針路・速力・距離の変化）を更新する。
    fn track_motion(&mut self, source: Entity, sighting: &Sighting, dt: Seconds) {
        let range = sighting.horizontal;
        let now = sighting.source;
        let Some(before) = self.motions.get(&source).copied() else {
            self.motions.insert(
                source,
                Motion { last: now, course: None, speed: Speed::new(zero()), range, range_before: range },
            );
            return;
        };
        let east = now.east().get() - before.last.east().get();
        let north = now.north().get() - before.last.north().get();
        let moved = east.hypot(north);
        let mut motion = Motion { last: now, range, range_before: before.range, ..before };
        if moved > MIN_MOVE_M {
            if let Ok(degrees) = Finite::new(east.atan2(north).to_degrees()) {
                motion.course = Some(Heading::wrap(degrees));
            }
            if dt.get() > 0.0 {
                let knots = moved / dt.get() / KNOT_TO_MPS;
                if let Ok(raw) = Finite::new(knots) {
                    motion.speed = Speed::new(raw);
                }
            }
        }
        self.motions.insert(source, motion);
    }

    /// 方位・動き・推定を現在の真の位置から作り直す。誤差の向きは ID から決めた固定の値で、フレームごとにぶれない。
    fn refresh(&mut self, world: &World, own: Entity, id: TargetId, dt: Seconds) {
        let Some(source) = self.records.get(&id).map(|r| r.source) else { return };
        let Some(sighting) = sight(world, own, source) else {
            warn!("sonar: could not read the position of a tracked source");
            return;
        };
        self.track_motion(source, &sighting, dt);
        let motion = self.motions.get(&source).copied();
        let Some(record) = self.records.get_mut(&id) else { return };
        record.bearing = sighting.bearing;
        let confidence = SonarState::confidence(record);
        let full = record.observed.get() >= FIRST_ESTIMATE_TIME;
        let position = (full || record.fix == Fix::Echoed)
            .then(|| {
                let magnitude = error_magnitude!(confidence, DISTANCE_ERROR_AT_ZERO, DISTANCE_ERROR_AT_ONE);
                let scale = 1.0 + error_direction(Seed::Target(id), Channel::Distance).get() * magnitude;
                let range = sighting.horizontal.get() * scale;
                let radians = sighting.bearing.get().to_radians();
                let east = Finite::new(sighting.own.east().get() + radians.sin() * range).ok()?;
                let north = Finite::new(sighting.own.north().get() + radians.cos() * range).ok()?;
                Some(EstimatedPosition::new(HorizontalPosition::new(east, north)))
            })
            .flatten();
        let (course, speed) = if full {
            let course_magnitude = error_magnitude!(confidence, COURSE_ERROR_AT_ZERO, COURSE_ERROR_AT_ONE);
            let speed_magnitude = error_magnitude!(confidence, SPEED_ERROR_AT_ZERO, SPEED_ERROR_AT_ONE);
            let base_course = motion.and_then(|m| m.course).map_or(0.0, Heading::get);
            let base_speed = motion.map_or(0.0, |m| m.speed.get());
            let course = Finite::new(
                base_course + error_direction(Seed::Target(id), Channel::Course).get() * course_magnitude,
            )
            .ok()
            .map(Heading::wrap);
            let speed = Finite::new(
                base_speed + error_direction(Seed::Target(id), Channel::Speed).get() * speed_magnitude,
            )
            .ok()
            .map(EstimatedSpeed::saturating);
            (course, speed)
        } else {
            (None, None)
        };
        record.estimate = TargetEstimate { position, course, speed };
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
    if !world.contains_resource::<SonarState>() {
        world.insert_resource(SonarState::default());
    }
    if let Some(mut state) = world.get_resource_mut::<SonarState>() {
        state.pings.push(PingRequest);
    }
}

// ---- 毎フレームの処理 ------------------------------------------------------------------

/// C-04 の `run_detection` のあとに呼ぶ。「進む」フレームだけ動き、出来事を返す。
/// 出来事は `Messages<SonarEvent>` があればそこへも書く。
pub fn run_sonar(world: &mut World, clock: MissionClock, detections: &[DetectionEvent]) -> Vec<SonarEvent> {
    let MissionClock::Running(delta) = clock else {
        return Vec::new();
    };
    let dt = Finite::new(delta.get()).ok().and_then(|raw| Seconds::new(raw).ok()).unwrap_or_else(zero_seconds);
    let mut state = world.remove_resource::<SonarState>().unwrap_or_default();
    let mut out: Vec<SonarEvent> = Vec::new();

    match own_listener(world) {
        Some(own) => step(world, &mut state, own, dt, detections, &mut out),
        None => {
            warn!("sonar: no own ship; skipped the frame");
            state.pings.clear();
        }
    }

    world.insert_resource(state);
    if let Some(mut messages) = world.get_resource_mut::<Messages<SonarEvent>>() {
        messages.write_batch(out.iter().copied());
    }
    out
}

fn step(
    world: &mut World,
    state: &mut SonarState,
    own: Entity,
    dt: Seconds,
    detections: &[DetectionEvent],
    out: &mut Vec<SonarEvent>,
) {
    emit_pings(world, state, own, out);
    state.elapsed = state.elapsed.advanced(dt);
    advance_targets(world, state, own, dt, out);
    apply_detections(world, state, own, detections, out);
    deliver_echoes(world, state, own, out);
    judge_torpedoes(world, state, own, dt, out);
}

/// R-01 の処理 1〜3。発信の時刻は時計が進む前の値で数える。
fn emit_pings(world: &mut World, state: &mut SonarState, own: Entity, out: &mut Vec<SonarEvent>) {
    let requests = std::mem::take(&mut state.pings);
    for _ in requests {
        out.push(SonarEvent::PingEmitted);
        let candidates = active_echo_candidates(world, own);
        let illuminators = listeners_with_baffle_containing(world, own);
        for candidate in candidates {
            let Ok(raw) = Finite::new(2.0 * candidate.distance.get() / SPEED_OF_SOUND) else { continue };
            let Ok(delay) = EchoDelay::new(raw) else { continue };
            let Ok(delay_raw) = Finite::new(delay.get()) else { continue };
            let rear =
                if illuminators.contains(&candidate.source) { RearMark::Illuminating } else { RearMark::Plain };
            state.plans.push(EchoPlan {
                source: candidate.source,
                due: state.elapsed.advanced(seconds_from(delay_raw)),
                bearing: candidate.bearing,
                distance: candidate.distance,
                rear,
            });
        }
    }
}

/// 探知中の目標の観測時間・保持・方位・推定・種別の特定・報告を進める。
fn advance_targets(world: &World, state: &mut SonarState, own: Entity, dt: Seconds, out: &mut Vec<SonarEvent>) {
    let ids: Vec<TargetId> =
        state.records.iter().filter(|(_, r)| r.presence == Presence::Tracking).map(|(id, _)| *id).collect();
    for id in ids {
        let Some(source) = state.records.get(&id).map(|r| r.source) else { continue };
        if world.get_entity(source).is_err() {
            state.vanish(id, out);
            continue;
        }
        let Some(record) = state.records.get_mut(&id) else { continue };
        record.observed = record.observed.advanced(dt);
        record.hold = record.hold.reduced(dt);
        if record.origin == DetectionOrigin::ActiveEcho && record.hold.get() <= 0.0 {
            state.lose(id, out);
            continue;
        }
        state.refresh(world, own, id, dt);
        let Some(record) = state.records.get_mut(&id) else { continue };
        if record.identification == Identification::Pending && record.observed.get() >= IDENTIFICATION_TIME {
            record.identification = Identification::Done;
            record.kind = kind_of_source(world, source).map_or(TargetKind::Unidentified, target_kind);
            out.push(SonarEvent::TargetAcquired { target: id, bearing: record.bearing, kind: record.kind });
        }
        if record.observed.get() >= FIRST_ESTIMATE_TIME && record.observed.get() >= record.next_report.get() {
            out.push(SonarEvent::EstimateUpdated { target: id });
            let interval = seconds_from(Finite::new(ESTIMATE_REPORT_INTERVAL).unwrap_or_else(|_| zero()));
            record.next_report = record.next_report.advanced(interval);
        }
    }
}

/// C-04 の出来事のうち、聞き手が自艦のものだけを読む。
fn apply_detections(
    world: &World,
    state: &mut SonarState,
    own: Entity,
    detections: &[DetectionEvent],
    out: &mut Vec<SonarEvent>,
) {
    for event in detections {
        match *event {
            DetectionEvent::SourceDetected { listener, source, bearing } if listener == own => {
                if world.get_entity(source).is_err() {
                    continue;
                }
                match kind_of_source(world, source) {
                    Some(SourceKind::Torpedo) => {
                        state.torpedoes.insert(source);
                    }
                    Some(_) => {
                        // 反響の保持中に探知されたら、パッシブの探知を優先する。
                        if let Some(id) = state.admit(source, DetectionOrigin::Passive, bearing) {
                            if let Some(record) = state.records.get_mut(&id) {
                                record.origin = DetectionOrigin::Passive;
                            }
                            state.refresh(world, own, id, zero_seconds());
                        }
                    }
                    None => warn!("sonar: detected source has no sound source component"),
                }
            }
            DetectionEvent::SourceLost { listener, source } if listener == own => {
                if state.torpedoes.remove(&source) {
                    state.motions.remove(&source);
                    continue;
                }
                let Some(id) = state.by_source.get(&source).copied() else { continue };
                let Some(record) = state.records.get_mut(&id) else { continue };
                if record.origin == DetectionOrigin::Passive && record.hold.get() > 0.0 {
                    record.origin = DetectionOrigin::ActiveEcho;
                } else if record.origin == DetectionOrigin::Passive {
                    state.lose(id, out);
                }
            }
            _ => {}
        }
    }
}

/// R-01 の処理 4。時刻になった予定の反響を戻し、印のある予定は続けて照射の判定を出す。
fn deliver_echoes(world: &World, state: &mut SonarState, own: Entity, out: &mut Vec<SonarEvent>) {
    let now = state.elapsed.get() + DUE_TOLERANCE_S;
    let (due, waiting): (Vec<EchoPlan>, Vec<EchoPlan>) =
        std::mem::take(&mut state.plans).into_iter().partition(|plan| plan.due.get() <= now);
    state.plans = waiting;
    for plan in due {
        if world.get_entity(plan.source).is_err() {
            continue;
        }
        let Some(id) = state.admit(plan.source, DetectionOrigin::ActiveEcho, plan.bearing) else {
            continue;
        };
        if let Some(record) = state.records.get_mut(&id) {
            record.fix = Fix::Echoed;
            record.hold = seconds_from(Finite::new(ECHO_HOLD).unwrap_or_else(|_| zero()));
        }
        state.refresh(world, own, id, zero_seconds());
        let distance_error = error_direction(Seed::Target(id), Channel::EchoDistance).get() * ECHO_DISTANCE_ERROR;
        let bearing_error = error_direction(Seed::Target(id), Channel::EchoBearing).get() * ECHO_BEARING_ERROR_DEG;
        let distance = Finite::new(plan.distance.get() * (1.0 + distance_error))
            .ok()
            .and_then(|raw| Distance::new(raw).ok())
            .unwrap_or(plan.distance);
        let bearing = Finite::new(plan.bearing.get() + bearing_error).ok().map_or(plan.bearing, Bearing::wrap);
        out.push(SonarEvent::EchoReturned { target: id, bearing, distance });
        if plan.rear == RearMark::Illuminating {
            out.push(SonarEvent::RearIlluminationJudged { target: id });
        }
    }
}

/// 探知中の魚雷が自艦に向かっているかを判定する。1 本につき 1 回。針路が決まるまで（最初の判定）は出さない。
fn judge_torpedoes(world: &World, state: &mut SonarState, own: Entity, dt: Seconds, out: &mut Vec<SonarEvent>) {
    let torpedoes: Vec<Entity> = state.torpedoes.iter().copied().collect();
    for torpedo in torpedoes {
        if world.get_entity(torpedo).is_err() {
            state.torpedoes.remove(&torpedo);
            state.motions.remove(&torpedo);
            continue;
        }
        let Some(sighting) = sight(world, own, torpedo) else { continue };
        state.track_motion(torpedo, &sighting, dt);
        if state.notified.contains(&torpedo) {
            continue;
        }
        let Some(motion) = state.motions.get(&torpedo).copied() else { continue };
        let Some(course) = motion.course else { continue };
        let Ok(back) = Finite::new(sighting.bearing.get() + 180.0) else { continue };
        let to_own = Heading::wrap(back);
        let closing = motion.range.get() < motion.range_before.get();
        if closing && course.delta_to(to_own).get().abs() <= INBOUND_ANGLE {
            state.notified.insert(torpedo);
            out.push(SonarEvent::TorpedoInbound { bearing: sighting.bearing });
        }
    }
}

// ---- 照会 Q-05〜Q-07 ---------------------------------------------------------------------

/// Q-05 探知中か（反響の保持中を含む）。一覧に無い ID は `false`。
pub fn is_tracking(world: &World, id: TargetId) -> bool { // primitive-ok: 真偽の判定結果
    world
        .get_resource::<SonarState>()
        .and_then(|state| state.records.get(&id))
        .is_some_and(|record| record.presence == Presence::Tracking)
}

/// Q-06 探知中のときだけ音源の実体。失探中・未知の ID は `None`。
pub fn source_of(world: &World, id: TargetId) -> Option<Entity> {
    let record = world.get_resource::<SonarState>()?.records.get(&id)?;
    (record.presence == Presence::Tracking).then_some(record.source)
}

/// Q-07 探知中の目標のときだけ `TargetId`。実体の番号から ID を作らず、対応表で引く。
pub fn target_of(world: &World, source: Entity) -> Option<TargetId> {
    let state = world.get_resource::<SonarState>()?;
    let id = *state.by_source.get(&source)?;
    (state.records.get(&id)?.presence == Presence::Tracking).then_some(id)
}

/// 探知中の目標の一覧。C-08・C-14 が読む。
pub fn tracked_targets(world: &World) -> Vec<TrackedTarget> {
    let Some(state) = world.get_resource::<SonarState>() else {
        return Vec::new();
    };
    state
        .records
        .iter()
        .filter(|(_, record)| record.presence == Presence::Tracking)
        .map(|(id, record)| TrackedTarget {
            id: *id,
            bearing: record.bearing,
            kind: record.kind,
            origin: record.origin,
            estimate: record.estimate,
            confidence: SonarState::confidence(record),
        })
        .collect()
}
