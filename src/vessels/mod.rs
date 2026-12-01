//! C-06 艦艇と雑音源。対戦相手の NPC（敵艦）・民間船・氷山の実体を持ち、経路に沿って動かす。
//!
//! 出典: `docs/detailed-design/vessels-weapons.md` 2.1。敵艦の状態は「行動（経路の航行 / 追跡）」と
//! 「戦意（あり / 喪失）」の 2 軸で持つ。追跡の位置は追跡の中にだけ持たせ、経路の航行では値を持てない形にする。
//! 戦意を 1 つの列挙にまとめない理由は、のちに戦意の扱いを変えたとき「追跡していて戦意を失っている」を表せなくなるため。
//! 自艦の探知（C-04 の出来事）と放送の到達（C-09 の出来事）は引数で受け取り、C-04・C-09 を直接は読まない。
//!
//! 分岐は型の表で引く（`typing-policy` 原則 2.6）。種別ごとの値は `ENTITY_ROWS`、
//! 行動と戦意の組の反応は `STANCE_FIGHTING_TABLE` に置く。どちらも宣言順の添字で引く。

use crate::scenario::{AreaDefinition, EntityKind};
use crate::units::{
    Acceptance, Count, Depth, Distance, Finite, Gate, Generation, Heading, HorizontalPosition,
    ItemIndex, MissionElapsed, NoiseLevel, Position, Presence, Seconds, Speed, VesselId, impl_gate,
};
use crate::uqc::{
    BroadcastEnded, BroadcastRefused, BroadcastStarted, NoEnemyInRange, ReachedEnemy, UqcFact,
    UqcReceiver,
};
use crate::weapons::{
    DecoyDeployed, DecoyRefused, HitContact, HitDecoy, HitOwnShip, LaunchPose, TargetDesignated,
    TargetDesignationRefused, TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit,
    TorpedoFired, TorpedoRefused, Weapons, WeaponsFact, WeaponsReceiver,
};

#[cfg(feature = "test-support")]
pub mod testing;

// ---- 設計値（1.1）。テストプレイでの調整はここだけを変える -------------------------------------
const SURFACE_CRUISE_KT: Speed = Speed::from_const(12.0);
const SURFACE_CHASE_KT: Speed = Speed::from_const(25.0);
const HELICOPTER_CRUISE_KT: Speed = Speed::from_const(60.0);
const HELICOPTER_CHASE_KT: Speed = Speed::from_const(100.0);
const SUBMARINE_CRUISE_KT: Speed = Speed::from_const(8.0);
const SUBMARINE_CHASE_KT: Speed = Speed::from_const(15.0);
const TANKER_KT: Speed = Speed::from_const(10.0);
const ICEBERG_KT: Speed = Speed::from_const(0.5);
const STOPPED_KT: Speed = Speed::from_const(0.0);
const TANKER_NOISE: NoiseLevel = NoiseLevel::from_const(0.6);
const ICEBERG_NOISE: NoiseLevel = NoiseLevel::from_const(0.3);
const SURFACE_NOISE: (NoiseLevel, NoiseLevel) =
    (NoiseLevel::from_const(0.3), NoiseLevel::from_const(0.6)); // （巡航, 追跡）
const HELICOPTER_NOISE: (NoiseLevel, NoiseLevel) =
    (NoiseLevel::from_const(0.5), NoiseLevel::from_const(0.7)); // （巡航, 追跡）
const SUBMARINE_NOISE: (NoiseLevel, NoiseLevel) =
    (NoiseLevel::from_const(0.3), NoiseLevel::from_const(0.6)); // （巡航, 追跡）
const SURFACE_LISTENER_DEPTH_M: Depth = Depth::from_const(5.0);
const HELICOPTER_LISTENER_DEPTH_M: Depth = Depth::from_const(60.0);
/// 探知を失ってから経路へ戻るまで（FR-021 未確定の仮の値）。
const CHASE_GIVE_UP_S: Seconds = Seconds::from_const(30.0);
/// 魚雷を撃つ、追跡の位置までの距離。
const FIRE_RANGE_M: Distance = Distance::from_const(2000.0);
/// 同じ敵艦の発射の間隔。
const FIRE_INTERVAL_S: Seconds = Seconds::from_const(40.0);
/// 拒否が続くときの要求の間隔。
const FIRE_REQUEST_THROTTLE_S: Seconds = Seconds::from_const(1.0);
/// 海底から空ける間隔。値は ownship が決めるため、決まるまでの仮の値。
const SEABED_CLEARANCE_M: Distance = Distance::from_const(10.0);
/// 海域の外とみなす、原点からの距離。海域の広さを受け取るまでの既定。
const DEFAULT_AREA_RADIUS_M: Distance = Distance::from_const(50_000.0);
/// 時間の比較の許容差（f32 の丸めで境界ちょうどが外れないようにする）。
const TIME_EPSILON_S: Seconds = Seconds::from_const(1e-3);
/// 発射間隔の比較の許容差。試験が別の足し方で数えた経過時間と食い違わないよう小さくする。
const FIRE_EPSILON_S: Seconds = Seconds::from_const(1e-6);
/// 到着とみなす距離。
const ARRIVAL_EPSILON_M: Distance = Distance::from_const(1e-3);

/// 敵艦の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VesselKind {
    SurfaceShip,
    AntiSubmarineHelicopter,
    EnemySubmarine,
}

/// 実体に付ける印（2.1.6）。`OwnShip` は探知の音源の側の印（C-05）で、C-06 の実体には付かない。
/// 値を持たない。宣言順が、下の表の添字になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VesselMark {
    EnemySurfaceShip,
    EnemyHelicopter,
    EnemySubmarine,
    MerchantShip,
    Iceberg,
    OwnShip,
}

/// 音源が自艦であることを表す値。自艦の印からだけ作れる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OwnSource;

/// 印の宣言順の添字で引く、敵艦の種別。敵艦でない印は `None`。
const ENEMY_KIND_TABLE: [Option<VesselKind>; 6] = [
    Some(VesselKind::SurfaceShip),
    Some(VesselKind::AntiSubmarineHelicopter),
    Some(VesselKind::EnemySubmarine),
    None,
    None,
    None,
];

/// 印の宣言順の添字で引く、音源が自艦かどうか。自艦の印だけ `Some`。
const OWN_SOURCE_TABLE: [Option<OwnSource>; 6] = [None, None, None, None, None, Some(OwnSource)];

impl VesselMark {
    /// 全部の印を宣言順に並べる。表の長さと添字の決まりを、テストが確かめるために置く。
    pub const ALL: [VesselMark; 6] = [
        VesselMark::EnemySurfaceShip,
        VesselMark::EnemyHelicopter,
        VesselMark::EnemySubmarine,
        VesselMark::MerchantShip,
        VesselMark::Iceberg,
        VesselMark::OwnShip,
    ];

    /// 敵艦の種別。敵艦でない印は `None`。
    pub fn enemy_kind(self) -> Option<VesselKind> {
        ENEMY_KIND_TABLE[self as usize]
    }

    fn own_source(self) -> Option<OwnSource> {
        OWN_SOURCE_TABLE[self as usize]
    }
}

/// 敵艦の行動（経路の航行 / 追跡）。外へ出す値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnemyBehavior {
    Patrol,
    Chase,
}

/// 行動の種類。値を持たない。宣言順が `STANCE_FIGHTING_TABLE` の行と、速さ・雑音の列の添字になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stance {
    Cruising,
    Pursuing,
}

#[cfg(test)]
impl Stance {
    const ALL: [Stance; 2] = [Stance::Cruising, Stance::Pursuing];
}

/// 敵艦の戦意。あり → 喪失だけで、戻らない。宣言順が `STANCE_FIGHTING_TABLE` の列の添字になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fighting {
    Active,
    Lost,
}

#[cfg(test)]
impl Fighting {
    const ALL: [Fighting; 2] = [Fighting::Active, Fighting::Lost];
}

// 戦意があるときだけ `Some`。
impl_gate!(Fighting, [Some(()), None]);

/// 行動と戦意の組の反応。放送が届いたときに使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reaction {
    Nothing,
    LoseMorale,
}

/// 放送が届いたときの反応。行の添字は `Stance`、列の添字は `Fighting`。
/// 戦意が喪失のあとは何もしない（喪失は戻らない）。あり → 喪失の反応では、追跡中なら経路へ戻る。
const STANCE_FIGHTING_TABLE: [[Reaction; 2]; 2] = [
    [Reaction::LoseMorale, Reaction::Nothing], // 経路の航行
    [Reaction::LoseMorale, Reaction::Nothing], // 追跡
];

// 反応が「戦意を失う」かどうか。`Nothing` は `None`。
impl_gate!(Reaction, [None, Some(())]);

/// 敵艦の探知の手段（C-04 の聞き手の型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenerKind {
    HullSonar,
    DippingSonar,
    BowSonar,
}

/// 敵艦に付ける聞き手。感度と死角の角度・距離は C-04 が決める。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VesselListener {
    owner: VesselId,
    kind: ListenerKind,
    depth: Depth,
    rear_blind_zone: Presence,
}

impl VesselListener {
    pub fn owner(&self) -> VesselId {
        self.owner
    }

    pub fn kind(&self) -> ListenerKind {
        self.kind
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn has_rear_blind_zone(&self) -> Presence {
        self.rear_blind_zone
    }
}

/// C-06 が出す出来事（2.1.5）。3 つとも、対象の敵艦と敵艦の種別を持つので、項目の構造体にして
/// 何が起きたかだけを `VesselChange` の種類で分ける（BR-05）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VesselEvent {
    pub vessel: VesselId,
    pub kind: VesselKind,
    pub change: VesselChange,
}

/// 敵艦に起きた変化の種類。値を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VesselChange {
    ChaseStarted,
    ChaseEnded,
    MoraleLost,
}

/// C-08 への発射の要求。発射する実体の位置と針路を載せる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FireRequest {
    source: VesselId,
    pose: LaunchPose,
}

impl FireRequest {
    pub fn source(&self) -> VesselId {
        self.source
    }

    pub fn pose(&self) -> LaunchPose {
        self.pose
    }
}

/// 準備に渡す、1 隻分の配置の定義。`kind` が `None` のものは C-06 の知らない種別。
#[derive(Debug, Clone, PartialEq)]
pub struct VesselDefinition {
    id: VesselId,
    kind: Option<EntityKind>,
    start: HorizontalPosition,
    depth: Option<Depth>,
    route: Vec<HorizontalPosition>,
}

impl VesselDefinition {
    pub fn new(
        id: VesselId,
        kind: Option<EntityKind>,
        start: HorizontalPosition,
        depth: Option<Depth>,
        route: Vec<HorizontalPosition>,
    ) -> VesselDefinition {
        VesselDefinition {
            id,
            kind,
            start,
            depth,
            route,
        }
    }
}

/// 艦艇の配置の元（C-02 の海域定義）。
pub trait VesselSource {
    fn vessel_definitions(&self) -> Vec<VesselDefinition>;
}

impl VesselSource for AreaDefinition {
    /// ID は配置の並び順に 1 から振る。
    fn vessel_definitions(&self) -> Vec<VesselDefinition> {
        self.entities()
            .iter()
            .enumerate()
            .filter_map(|(index, entity)| {
                let raw_id = u32::try_from(index + 1).ok()?;
                let id = VesselId::new(raw_id)?;
                Some(VesselDefinition::new(
                    id,
                    Some(entity.kind()),
                    entity.start(),
                    entity.depth(),
                    entity.route().points().to_vec(),
                ))
            })
            .collect()
    }
}

/// 聞き手の定め。種別ごとに、固定の深さ（無いときは実体の深さ）と死角を持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
struct ListenerSpec {
    kind: ListenerKind,
    fixed_depth: Option<Depth>,
    rear_blind_zone: Presence,
}

/// 配置の種別ごとの定め。`EntityKind::ALL` の宣言順に並べる（添字は `entity as usize`）。
/// 速さと雑音の添字は `Stance`（[巡航, 追跡]）。
#[derive(Debug, Clone, Copy, PartialEq)]
struct EntityRow {
    mark: VesselMark,
    /// 敵艦でないものは `None`（敵艦の状態を持たない）。
    enemy: Option<VesselKind>,
    speed: [Speed; 2],
    noise: [NoiseLevel; 2],
    listener: Option<ListenerSpec>,
}

const ENTITY_ROWS: [EntityRow; 5] = [
    // CivilianTanker
    EntityRow {
        mark: VesselMark::MerchantShip,
        enemy: None,
        speed: [TANKER_KT, STOPPED_KT],
        noise: [TANKER_NOISE, TANKER_NOISE],
        listener: None,
    },
    // EnemySurfaceShip
    EntityRow {
        mark: VesselMark::EnemySurfaceShip,
        enemy: Some(VesselKind::SurfaceShip),
        speed: [SURFACE_CRUISE_KT, SURFACE_CHASE_KT],
        noise: [SURFACE_NOISE.0, SURFACE_NOISE.1],
        listener: Some(ListenerSpec {
            kind: ListenerKind::HullSonar,
            fixed_depth: Some(SURFACE_LISTENER_DEPTH_M),
            rear_blind_zone: Presence::Present,
        }),
    },
    // EnemyHelicopter
    EntityRow {
        mark: VesselMark::EnemyHelicopter,
        enemy: Some(VesselKind::AntiSubmarineHelicopter),
        speed: [HELICOPTER_CRUISE_KT, HELICOPTER_CHASE_KT],
        noise: [HELICOPTER_NOISE.0, HELICOPTER_NOISE.1],
        listener: Some(ListenerSpec {
            kind: ListenerKind::DippingSonar,
            fixed_depth: Some(HELICOPTER_LISTENER_DEPTH_M),
            rear_blind_zone: Presence::Absent,
        }),
    },
    // EnemySubmarine
    EntityRow {
        mark: VesselMark::EnemySubmarine,
        enemy: Some(VesselKind::EnemySubmarine),
        speed: [SUBMARINE_CRUISE_KT, SUBMARINE_CHASE_KT],
        noise: [SUBMARINE_NOISE.0, SUBMARINE_NOISE.1],
        listener: Some(ListenerSpec {
            kind: ListenerKind::BowSonar,
            fixed_depth: None,
            rear_blind_zone: Presence::Present,
        }),
    },
    // Iceberg
    EntityRow {
        mark: VesselMark::Iceberg,
        enemy: None,
        speed: [ICEBERG_KT, STOPPED_KT],
        noise: [ICEBERG_NOISE, ICEBERG_NOISE],
        listener: None,
    },
];

/// 行動の種類ごとの、敵艦の行動。宣言順は `Stance`。
const BEHAVIOR_BY_STANCE: [EnemyBehavior; 2] = [EnemyBehavior::Patrol, EnemyBehavior::Chase];

/// 追跡の位置。追跡中のときだけ持つ（RL-05）。
/// `lost_since` は「探知を失った」を受け取った任務の時刻。`None` は数えていない（見失っていない）ことを表す。
#[derive(Debug, Clone, Copy, PartialEq)]
struct ChaseTrack {
    position: HorizontalPosition,
    lost_since: Option<MissionElapsed>,
}

#[derive(Debug, Clone, PartialEq)]
struct EnemyState {
    kind: VesselKind,
    /// 追跡の位置があるときだけ追跡中。行動の種類は `stance()` で読む。
    track: Option<ChaseTrack>,
    morale: Fighting,
    last_fire: Option<MissionElapsed>,
    previous_fire: Option<MissionElapsed>,
    last_request: Option<MissionElapsed>,
    refused: Acceptance,
}

impl EnemyState {
    fn fresh(kind: VesselKind) -> EnemyState {
        EnemyState {
            kind,
            track: None,
            morale: Fighting::Active,
            last_fire: None,
            previous_fire: None,
            last_request: None,
            refused: Acceptance::Accepted,
        }
    }

    fn stance(&self) -> Stance {
        self.track.map_or(Stance::Cruising, |_| Stance::Pursuing)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Vessel {
    id: VesselId,
    entity: EntityKind,
    position: HorizontalPosition,
    depth: Depth,
    heading: Heading,
    route: Vec<HorizontalPosition>,
    next: ItemIndex,
    seabed: Option<Depth>,
    enemy: Option<EnemyState>,
}

/// 一時停止の印。`Vessels::pause` が付け、`resume` が外す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Paused;

/// 艦艇と雑音源の状態。
#[derive(Debug, Clone)]
pub struct Vessels {
    vessels: Vec<Vessel>,
    pause: Option<Paused>,
    clock: MissionElapsed,
    own_ship: HorizontalPosition,
    area_radius: Distance,
    /// 準備か片付けのたびに増える。実体を作る側（C-19）が、作り直す時機を知るために読む。
    generation: Generation,
}

impl Default for Vessels {
    fn default() -> Vessels {
        Vessels {
            vessels: Vec::new(),
            pause: None,
            clock: MissionElapsed::ZERO,
            own_ship: origin(),
            area_radius: DEFAULT_AREA_RADIUS_M,
            generation: Generation::new(0),
        }
    }
}

fn origin() -> HorizontalPosition {
    HorizontalPosition::from_const(0.0, 0.0)
}

/// 2 点の水平距離。
fn separation(from: HorizontalPosition, to: HorizontalPosition) -> Distance {
    let east = to.east().get() - from.east().get();
    let north = to.north().get() - from.north().get();
    Distance::saturating(Finite::or_zero((east * east + north * north).sqrt()))
}

/// 間隔が `span` 以上たったら `Some`。`tolerance` だけ早くても数える（f32 の丸めで境界ちょうどが外れないように）。
fn interval_due(
    now: MissionElapsed,
    since: MissionElapsed,
    span: Seconds,
    tolerance: Seconds,
) -> Option<()> {
    let elapsed = now.as_secs() - since.as_secs();
    if elapsed >= f64::from(span.get()) - f64::from(tolerance.get()) {
        Some(())
    } else {
        None
    }
}

impl Vessel {
    fn row(&self) -> EntityRow {
        ENTITY_ROWS[self.entity as usize]
    }

    fn mark(&self) -> VesselMark {
        self.row().mark
    }

    /// 敵艦でないときは経路の航行。
    fn stance(&self) -> Stance {
        self.enemy
            .as_ref()
            .map_or(Stance::Cruising, EnemyState::stance)
    }

    /// 今の行動での速さ。
    fn speed(&self) -> Speed {
        self.row().speed[self.stance() as usize]
    }

    fn noise(&self) -> NoiseLevel {
        self.row().noise[self.stance() as usize]
    }

    /// 向かう先へ `distance` だけ進む。着いたら止まる。進んだ距離を返す。
    fn move_toward(&mut self, target: HorizontalPosition, distance: Distance) -> Distance {
        let gap = separation(self.position, target);
        if gap.get() <= ARRIVAL_EPSILON_M.get() {
            self.position = target;
            return Distance::from_const(0.0);
        }
        let east = target.east().get() - self.position.east().get();
        let north = target.north().get() - self.position.north().get();
        self.heading = Heading::wrap(Finite::or_zero(east.atan2(north).to_degrees()));
        if gap.get() <= distance.get() {
            self.position = target;
            return gap;
        }
        let ratio = distance.get() / gap.get();
        self.position = HorizontalPosition::new(
            Finite::or_zero(self.position.east().get() + east * ratio),
            Finite::or_zero(self.position.north().get() + north * ratio),
        );
        distance
    }

    /// 海域の内の次の点を返し、海域の外の点は飛ばす。使える点が 1 つも無ければ `None`。
    fn next_point_in_area(&mut self, radius: Distance) -> Option<HorizontalPosition> {
        for _ in 0..self.route.len() {
            let point = *self.route.get(self.next.get())?;
            if separation(origin(), point).get() <= radius.get() {
                return Some(point);
            }
            self.next = ItemIndex::new((self.next.get() + 1) % self.route.len());
        }
        None
    }

    /// 経路を `seconds` の間進む（周回）。経路が無い・止まる速さのときは何もしない。
    fn patrol(&mut self, seconds: Seconds, radius: Distance) -> Option<()> {
        let mps = self.speed().to_mps().get();
        if mps <= 0.0 {
            return None;
        }
        self.route.first()?;
        let mut left = seconds.get();
        let mut stalled = 0usize;
        while left > 0.0 && stalled <= self.route.len() {
            let target = self.next_point_in_area(radius)?;
            let gap = separation(self.position, target);
            if gap.get() <= mps * left {
                self.move_toward(target, gap);
                left -= gap.get() / mps;
                self.next = ItemIndex::new((self.next.get() + 1) % self.route.len());
                stalled = if gap.get() <= ARRIVAL_EPSILON_M.get() {
                    stalled + 1
                } else {
                    0
                };
            } else {
                let travel = Distance::saturating(Finite::or_zero(mps * left));
                self.move_toward(target, travel);
                left = 0.0;
            }
        }
        Some(())
    }

    fn keep_above_seabed(&mut self) {
        let clearance = SEABED_CLEARANCE_M.get();
        self.seabed.into_iter().for_each(|seabed| {
            let ceiling = Depth::saturating(Finite::or_zero(seabed.get() - clearance));
            if self.depth.get() > ceiling.get() {
                self.depth = ceiling;
            }
        });
    }

    /// 追跡中の 1 フレーム。追跡の位置へ進み、探知を失ってから 30 秒たっていれば経路へ戻す。
    fn chase_step(
        &mut self,
        track: ChaseTrack,
        dt: Seconds,
        now: MissionElapsed,
    ) -> Option<VesselEvent> {
        let reach = Distance::saturating(Finite::or_zero(self.speed().to_mps().get() * dt.get()));
        self.move_toward(track.position, reach);
        let id = self.id;
        let enemy = self.enemy.as_mut()?;
        let gave_up = track
            .lost_since
            .and_then(|since| interval_due(now, since, CHASE_GIVE_UP_S, TIME_EPSILON_S));
        gave_up.map(|_| {
            enemy.track = None;
            VesselEvent {
                vessel: id,
                kind: enemy.kind,
                change: VesselChange::ChaseEnded,
            }
        })
    }

    /// 1 フレーム進める。追跡中なら追跡の処理、それ以外は経路の航行。出た出来事を返す。
    fn advance_one(
        &mut self,
        dt: Seconds,
        now: MissionElapsed,
        radius: Distance,
    ) -> Option<VesselEvent> {
        let track = self.enemy.as_ref().and_then(|e| e.track);
        let ended = track
            .map(|track| self.chase_step(track, dt, now))
            .unwrap_or_else(|| {
                let _ = self.patrol(dt, radius);
                None
            });
        self.keep_above_seabed();
        ended
    }

    /// 放送が届いた。反応の表で引き、戦意を失うときだけ追跡を止めて出来事を返す。
    fn receive_broadcast(&mut self) -> Option<VesselEvent> {
        let id = self.id;
        let enemy = self.enemy.as_mut()?;
        let reaction = STANCE_FIGHTING_TABLE[enemy.stance() as usize][enemy.morale as usize];
        reaction.gate().map(|_| {
            enemy.morale = Fighting::Lost;
            enemy.track = None;
            VesselEvent {
                vessel: id,
                kind: enemy.kind,
                change: VesselChange::MoraleLost,
            }
        })
    }

    /// 追跡中の 1 隻について、発射の要求を作る。作るときは発射の時刻を記録する（拒否は `report_fire_refused` で戻す）。
    fn try_fire(&mut self, clock: MissionElapsed) -> Option<FireRequest> {
        let id = self.id;
        let position = self.position;
        let depth = self.depth;
        let heading = self.heading;
        let enemy = self.enemy.as_mut()?;
        let track = enemy.track?;
        enemy.morale.gate()?;
        if separation(position, track.position).get() > FIRE_RANGE_M.get() {
            return None;
        }
        let interval_ok = enemy.last_fire.map_or(Some(()), |t| {
            interval_due(clock, t, FIRE_INTERVAL_S, FIRE_EPSILON_S)
        });
        let throttle_ok = enemy.last_request.map_or(Some(()), |t| {
            interval_due(clock, t, FIRE_REQUEST_THROTTLE_S, FIRE_EPSILON_S)
        });
        interval_ok.and(throttle_ok)?;
        enemy.previous_fire = enemy.last_fire;
        enemy.last_fire = Some(clock);
        enemy.last_request = Some(clock);
        enemy.refused = Acceptance::Accepted;
        Some(FireRequest {
            source: id,
            pose: LaunchPose {
                position: Position::new(position, depth),
                heading,
            },
        })
    }
}

impl Vessels {
    // ---- 準備と片付け（2.1.1） -----------------------------------------------------------------

    /// 定義ごとに実体を作る。知らない種別は作らない。同じ ID は 1 つだけ作る（INV-45）。
    pub fn prepare(&mut self, source: &impl VesselSource) {
        self.cleanup();
        source
            .vessel_definitions()
            .into_iter()
            .filter_map(|definition| {
                let entity = definition.kind?;
                Some((definition, entity))
            })
            .for_each(|(definition, entity)| self.insert_vessel(definition, entity));
    }

    /// 同じ ID の実体が無いときだけ作る。
    fn insert_vessel(&mut self, definition: VesselDefinition, entity: EntityKind) {
        let known: Option<()> = self.find(definition.id).map(|_| ());
        known.map_or_else(
            || {
                let enemy = ENTITY_ROWS[entity as usize].enemy.map(EnemyState::fresh);
                self.vessels.push(Vessel {
                    id: definition.id,
                    entity,
                    position: definition.start,
                    depth: definition.depth.unwrap_or(Depth::from_const(0.0)),
                    heading: Heading::wrap(Finite::from_const(0.0)),
                    route: definition.route,
                    next: ItemIndex::new(0),
                    seabed: None,
                    enemy,
                });
            },
            |_| (),
        );
    }

    /// 消すものが無くても成功する。
    pub fn cleanup(&mut self) {
        self.vessels.clear();
        self.clock = MissionElapsed::ZERO;
        self.pause = None;
        self.generation = self.generation.next();
    }

    /// 準備か片付けのたびに変わる値。
    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// 配置順の ID の一覧。
    pub fn vessel_ids(&self) -> Vec<VesselId> {
        self.vessels.iter().map(|v| v.id).collect()
    }

    /// 実体が無いときは北。
    pub fn heading_of(&self, id: VesselId) -> Heading {
        self.find(id)
            .map_or_else(|| Heading::wrap(Finite::from_const(0.0)), |v| v.heading)
    }

    pub fn pause(&mut self) {
        self.pause = Some(Paused);
    }

    pub fn resume(&mut self) {
        self.pause = None;
    }

    /// 自艦の真の位置。放送の届く範囲の判定にだけ使う（発射の判定には使わない）。
    pub fn set_own_ship_position(&mut self, position: HorizontalPosition) {
        self.own_ship = position;
    }

    /// 艦艇のいる場所の海底の深さ。水中の艦を海底より浅く留めるために使う。
    pub fn set_seabed(&mut self, id: VesselId, seabed: Depth) {
        self.find_mut(id)
            .into_iter()
            .for_each(|v| v.seabed = Some(seabed));
    }

    /// 経路の点が海域の外かどうかを決める、原点からの距離。
    pub fn set_area_radius(&mut self, radius: Distance) {
        self.area_radius = radius;
    }

    // ---- 照会 -----------------------------------------------------------------------------------

    pub fn count(&self) -> Count {
        Count::of_len(self.vessels.len())
    }

    pub fn mark_of(&self, id: VesselId) -> Option<VesselMark> {
        self.find(id).map(Vessel::mark)
    }

    /// 実体が無いときは原点。
    pub fn position_of(&self, id: VesselId) -> HorizontalPosition {
        self.find(id).map_or_else(origin, |v| v.position)
    }

    pub fn depth_of(&self, id: VesselId) -> Depth {
        self.find(id).map_or(Depth::from_const(0.0), |v| v.depth)
    }

    /// 経路の次の点。経路が無い・実体が無いときは今いる位置（無ければ原点）。
    pub fn next_route_point_of(&self, id: VesselId) -> HorizontalPosition {
        self.find(id).map_or_else(origin, |v| {
            v.route.get(v.next.get()).copied().unwrap_or(v.position)
        })
    }

    pub fn noise_of(&self, id: VesselId) -> NoiseLevel {
        self.find(id)
            .map_or(NoiseLevel::from_const(0.0), Vessel::noise)
    }

    pub fn has_collision_shape(&self, id: VesselId) -> Presence {
        self.find(id)
            .map_or(Presence::Absent, |_| Presence::Present)
    }

    /// 放送の受け手の印は敵艦だけに付く（2.3.5）。
    pub fn has_broadcast_receiver_mark(&self, id: VesselId) -> Presence {
        self.find(id)
            .and_then(|v| v.enemy.as_ref())
            .map_or(Presence::Absent, |_| Presence::Present)
    }

    pub fn listener_of(&self, id: VesselId) -> Option<VesselListener> {
        let v = self.find(id)?;
        let spec = v.row().listener?;
        Some(VesselListener {
            owner: id,
            kind: spec.kind,
            depth: spec.fixed_depth.unwrap_or(v.depth),
            rear_blind_zone: spec.rear_blind_zone,
        })
    }

    /// 敵艦でないときは経路の航行。
    pub fn behavior_of(&self, id: VesselId) -> EnemyBehavior {
        BEHAVIOR_BY_STANCE[self.find(id).map_or(Stance::Cruising, Vessel::stance) as usize]
    }

    pub fn chase_position_of(&self, id: VesselId) -> Option<HorizontalPosition> {
        self.find(id)?
            .enemy
            .as_ref()?
            .track
            .map(|track| track.position)
    }

    /// 敵艦でないときは戦意あり。
    pub fn morale_of(&self, id: VesselId) -> Fighting {
        self.find(id)
            .and_then(|v| v.enemy.as_ref())
            .map_or(Fighting::Active, |e| e.morale)
    }

    /// 放送の届く範囲の判定に渡す、敵艦と自艦との距離の組（C-09 の `start_broadcast` の引数）。
    pub fn broadcast_receivers(&self) -> Vec<(VesselId, Distance)> {
        self.vessels
            .iter()
            .filter_map(|v| {
                v.enemy
                    .as_ref()
                    .map(|_| (v.id, separation(v.position, self.own_ship)))
            })
            .collect()
    }

    // ---- 進行（2.1.2） --------------------------------------------------------------------------

    /// 任務の時計で進んだ時間の分だけ進める。一時停止中は何も変えない。
    pub fn advance(&mut self, dt: Seconds) -> Vec<VesselEvent> {
        let paused = self.pause;
        paused.map_or_else(|| self.step(dt), |_| Vec::new())
    }

    fn step(&mut self, dt: Seconds) -> Vec<VesselEvent> {
        self.clock = self.clock.advance(dt);
        let now = self.clock;
        let radius = self.area_radius;
        self.vessels
            .iter_mut()
            .filter_map(|v| v.advance_one(dt, now, radius))
            .collect()
    }

    // ---- 行動の切り替え（2.1.4） ----------------------------------------------------------------

    /// 聞き手が音源を探知した。音源が自艦でない・戦意喪失・敵艦でないときは無視する。
    /// 探知のたびに追跡の位置を更新し、見失う（`on_detection_lost`）まで追跡をやめない。
    pub fn on_detection(
        &mut self,
        listener_owner: VesselId,
        detected_at: HorizontalPosition,
        source: VesselMark,
    ) -> Option<VesselEvent> {
        let _own: OwnSource = source.own_source()?;
        let v = self.find_mut(listener_owner)?;
        let id = v.id;
        let enemy = v.enemy.as_mut()?;
        enemy.morale.gate()?;
        // 経路の航行からの探知だけ「追跡を始めた」になる。追跡中は位置の更新だけ。
        let started: Option<()> = enemy.track.map_or(Some(()), |_| None);
        let event = started.map(|_| VesselEvent {
            vessel: id,
            kind: enemy.kind,
            change: VesselChange::ChaseStarted,
        });
        enemy.track = Some(ChaseTrack {
            position: detected_at,
            lost_since: None,
        });
        event
    }

    /// 聞き手が音源を見失った（C-04 の「探知を失った」）。追跡中なら、この時刻から 30 秒を数え始める。
    /// 数え中にもう一度見失っても起点は動かさない。音源が自艦でない場合は無視する。
    pub fn on_detection_lost(&mut self, listener_owner: VesselId, source: VesselMark) {
        let now = self.clock;
        source.own_source().into_iter().for_each(|_| {
            let track = self
                .find_mut(listener_owner)
                .and_then(|v| v.enemy.as_mut())
                .and_then(|enemy| enemy.track.as_mut());
            track.into_iter().for_each(|t| {
                t.lost_since = t.lost_since.or(Some(now));
            });
        });
    }

    /// 放送が届いた。戦意を失い、追跡中なら経路へ戻る。すでに喪失なら何も出さない。
    pub fn on_broadcast_reached(&mut self, target: VesselId) -> Vec<VesselEvent> {
        self.find_mut(target)
            .and_then(Vessel::receive_broadcast)
            .into_iter()
            .collect()
    }

    /// C-09 の出来事から「放送が敵艦に届いた」を拾って反映する。ほかの場合は何もしない。
    pub fn apply_uqc_event(&mut self, event: &dyn UqcFact) -> Vec<VesselEvent> {
        let mut applier: BroadcastReachApplier<'_> = BroadcastReachApplier {
            vessels: self,
            events: Vec::new(),
        };
        event.deliver(&mut applier);
        applier.events
    }

    // ---- 追跡中の発射（2.1.4） ------------------------------------------------------------------

    /// 発射の要求を作る。要求した時刻を前回の発射として記録する（拒否されたら `report_fire_refused` で戻す）。
    pub fn tick_fire_requests(&mut self) -> Vec<FireRequest> {
        let paused = self.pause;
        paused.map_or_else(|| self.collect_fire_requests(), |_| Vec::new())
    }

    fn collect_fire_requests(&mut self) -> Vec<FireRequest> {
        let clock = self.clock;
        self.vessels
            .iter_mut()
            .filter_map(|v| v.try_fire(clock))
            .collect()
    }

    /// C-08 が拒否した。前回の発射の時刻を要求の前に戻す。
    pub fn report_fire_refused(&mut self, id: VesselId) {
        self.find_mut(id)
            .and_then(|v| v.enemy.as_mut())
            .into_iter()
            .for_each(|enemy| {
                enemy.last_fire = enemy.previous_fire;
                enemy.refused = Acceptance::Refused;
            });
    }

    /// 発射の要求を C-08 へ渡し、拒否は間隔に反映する。C-08 の出来事を返す。
    /// 出来事が無い（準備の前に捨てられた）ときと、拒否の出来事があるときが、拒否として扱われる。
    pub fn request_fires(&mut self, weapons: &mut Weapons) -> Vec<Box<dyn WeaponsFact>> {
        let mut events: Vec<Box<dyn WeaponsFact>> = Vec::new();
        for request in self.tick_fire_requests() {
            let fired: Vec<Box<dyn WeaponsFact>> = weapons.fire_enemy_torpedo(request.pose());
            let refused: Option<()> = fired
                .first()
                .map_or(Some(()), |_| FireRefusalSeen::of(&fired));
            refused
                .into_iter()
                .for_each(|()| self.report_fire_refused(request.source()));
            events.extend(fired);
        }
        events
    }

    fn find(&self, id: VesselId) -> Option<&Vessel> {
        self.vessels.iter().find(|v| v.id == id)
    }

    fn find_mut(&mut self, id: VesselId) -> Option<&mut Vessel> {
        self.vessels.iter_mut().find(|v| v.id == id)
    }
}

/// C-09 の出来事を受けて、放送が届いた敵艦の戦意へ反映する受け手。届いた場合だけ何かを変える。
struct BroadcastReachApplier<'a> {
    vessels: &'a mut Vessels,
    events: Vec<VesselEvent>,
}

impl UqcReceiver for BroadcastReachApplier<'_> {
    fn broadcast_started(&mut self, _event: &BroadcastStarted) {}

    fn broadcast_refused(&mut self, _event: &BroadcastRefused) {}

    fn reached_enemy(&mut self, event: &ReachedEnemy) {
        let reached: Vec<VesselEvent> = self.vessels.on_broadcast_reached(event.target);
        self.events.extend(reached);
    }

    fn no_enemy_in_range(&mut self, _event: &NoEnemyInRange) {}

    fn broadcast_ended(&mut self, _event: &BroadcastEnded) {}
}

/// C-08 の出来事に、発射の拒否があったかどうかを記録する受け手（敵艦の発射の間隔に反映する）。
#[derive(Debug, Clone, Copy, Default)]
struct FireRefusalSeen {
    seen: Option<()>,
}

impl FireRefusalSeen {
    /// 出来事の並びに、発射の拒否が 1 件でもあれば `Some`。
    fn of(events: &[Box<dyn WeaponsFact>]) -> Option<()> {
        let mut seen: FireRefusalSeen = FireRefusalSeen::default();
        events.iter().for_each(|event| event.deliver(&mut seen));
        seen.seen
    }
}

impl WeaponsReceiver for FireRefusalSeen {
    fn target_designated(&mut self, _event: &TargetDesignated) {}

    fn target_designation_refused(&mut self, _event: &TargetDesignationRefused) {}

    fn torpedo_fired(&mut self, _event: &TorpedoFired) {}

    fn torpedo_refused(&mut self, _event: &TorpedoRefused) {
        self.seen = Some(());
    }

    fn hit_decoy(&mut self, _event: &HitDecoy) {}

    fn hit_contact(&mut self, _event: &HitContact) {}

    fn hit_own_ship(&mut self, _event: &HitOwnShip) {}

    fn torpedo_ended_without_hit(&mut self, _event: &TorpedoEndedWithoutHit) {}

    fn target_lost_heading_to_last_position(&mut self, _event: &TargetLostHeadingToLastPosition) {}

    fn decoy_deployed(&mut self, _event: &DecoyDeployed) {}

    fn decoy_refused(&mut self, _event: &DecoyRefused) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    // AC-branching-01 BR-01: 種別の表は EntityKind::ALL の宣言順と同じ長さ・同じ添字。値ごとの期待する印は網羅の match で書く
    #[test]
    fn entity_rows_match_entity_kinds_in_declaration_order() {
        assert_eq!(EntityKind::ALL.len(), ENTITY_ROWS.len());
        for (index, kind) in EntityKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, index);
            let expected_mark: VesselMark = match kind {
                EntityKind::CivilianTanker => VesselMark::MerchantShip,
                EntityKind::EnemySurfaceShip => VesselMark::EnemySurfaceShip,
                EntityKind::EnemyHelicopter => VesselMark::EnemyHelicopter,
                EntityKind::EnemySubmarine => VesselMark::EnemySubmarine,
                EntityKind::Iceberg => VesselMark::Iceberg,
            };
            assert_eq!(ENTITY_ROWS[index].mark, expected_mark, "{kind:?}");
        }
    }

    // AC-branching-01 BR-01: 反応の表の「戦意を失う」の列は、Reaction の全部の値を 1 回ずつ引く
    #[test]
    fn loses_morale_is_checked_for_every_reaction() {
        for reaction in [Reaction::Nothing, Reaction::LoseMorale] {
            let expected: Option<()> = match reaction {
                Reaction::Nothing => None,
                Reaction::LoseMorale => Some(()),
            };
            assert_eq!(reaction.gate(), expected, "{reaction:?}");
        }
    }

    // AC-branching-01 AC-branching-09 BR-03 S-7: 2 次元の表（Stance と Fighting の組）は、全部の組（N × M）を 1 回ずつ引く
    // 期待する値は、書き換える前の match の枝（放送が届いたときの反応）を組ごとに写したもの。
    #[test]
    fn stance_by_fighting_table_is_checked_for_every_pair() {
        for stance in Stance::ALL {
            for fighting in Fighting::ALL {
                let expected: Reaction = match (stance, fighting) {
                    (Stance::Cruising, Fighting::Active) => Reaction::LoseMorale,
                    (Stance::Cruising, Fighting::Lost) => Reaction::Nothing,
                    (Stance::Pursuing, Fighting::Active) => Reaction::LoseMorale,
                    (Stance::Pursuing, Fighting::Lost) => Reaction::Nothing,
                };
                assert_eq!(
                    STANCE_FIGHTING_TABLE[stance as usize][fighting as usize], expected,
                    "{stance:?} × {fighting:?}"
                );
            }
        }
    }

    // AC-branching-01 BR-01・BR-02: 印の表は、印の宣言順の添字と同じ長さ。値ごとの期待する行は網羅の match で書く
    #[test]
    fn vessel_mark_tables_have_one_row_per_mark_in_declaration_order() {
        assert_eq!(VesselMark::ALL.len(), ENEMY_KIND_TABLE.len());
        assert_eq!(VesselMark::ALL.len(), OWN_SOURCE_TABLE.len());
        for (index, mark) in VesselMark::ALL.into_iter().enumerate() {
            assert_eq!(mark as usize, index);
        }
    }

    #[test]
    fn vessel_mark_enemy_kind_row_matches_each_mark() {
        for mark in VesselMark::ALL {
            let expected: Option<VesselKind> = match mark {
                VesselMark::EnemySurfaceShip => Some(VesselKind::SurfaceShip),
                VesselMark::EnemyHelicopter => Some(VesselKind::AntiSubmarineHelicopter),
                VesselMark::EnemySubmarine => Some(VesselKind::EnemySubmarine),
                VesselMark::MerchantShip | VesselMark::Iceberg | VesselMark::OwnShip => None,
            };
            assert_eq!(mark.enemy_kind(), expected, "{mark:?}");
        }
    }

    #[test]
    fn vessel_mark_own_source_row_matches_each_mark() {
        for mark in VesselMark::ALL {
            let expected: Option<OwnSource> = match mark {
                VesselMark::OwnShip => Some(OwnSource),
                VesselMark::EnemySurfaceShip
                | VesselMark::EnemyHelicopter
                | VesselMark::EnemySubmarine
                | VesselMark::MerchantShip
                | VesselMark::Iceberg => None,
            };
            assert_eq!(mark.own_source(), expected, "{mark:?}");
        }
    }
}
