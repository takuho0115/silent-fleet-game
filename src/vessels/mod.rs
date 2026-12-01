//! C-06 艦艇と雑音源。対戦相手の NPC（敵艦）・民間船・氷山の実体を持ち、経路に沿って動かす。
//!
//! 出典: `docs/detailed-design/vessels-weapons.md` 2.1。敵艦の状態は「行動（経路の航行 / 追跡）」と
//! 「戦意（あり / 喪失）」の 2 軸で持つ。追跡の位置は追跡の中にだけ持たせ、経路の航行では値を持てない形にする。
//! 戦意を 1 つの列挙にまとめない理由は、のちに戦意の扱いを変えたとき「追跡していて戦意を失っている」を表せなくなるため。
//! 自艦の探知（C-04 の出来事）と放送の到達（C-09 の出来事）は引数で受け取り、C-04・C-09 を直接は読まない。

use crate::scenario::{AreaDefinition, EntityKind};
use crate::units::{
    Acceptance, Count, Depth, Distance, Finite, Generation, Heading, HorizontalPosition,
    IntervalDue, ItemIndex, MissionElapsed, NoiseLevel, Position, Presence, Pursuit, Seconds,
    Speed, VesselId,
};
use crate::uqc::UqcEvent;
use crate::weapons::{LaunchPose, Weapons, WeaponsEvent};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VesselMark {
    Enemy(VesselKind),
    MerchantShip,
    Iceberg,
    OwnShip,
}

/// 敵艦の行動。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnemyBehavior {
    Patrol,
    Chase,
}

/// 敵艦の戦意。あり → 喪失だけで、戻らない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fighting {
    Active,
    Lost,
}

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

/// C-06 が出す出来事（2.1.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VesselEvent {
    ChaseStarted { vessel: VesselId, kind: VesselKind },
    ChaseEnded { vessel: VesselId, kind: VesselKind },
    MoraleLost { vessel: VesselId, kind: VesselKind },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PauseState {
    Running,
    Paused,
}

/// 行動。追跡の位置は追跡のときだけ持つ（RL-05）。
/// `lost_since` は「探知を失った」を受け取った任務の時刻。`None` は数えていない（見失っていない）ことを表す。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stance {
    Patrol,
    Chase {
        position: HorizontalPosition,
        lost_since: Option<MissionElapsed>,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct EnemyState {
    kind: VesselKind,
    stance: Stance,
    morale: Fighting,
    last_fire: Option<MissionElapsed>,
    previous_fire: Option<MissionElapsed>,
    last_request: Option<MissionElapsed>,
    refused: Acceptance,
}

#[derive(Debug, Clone, PartialEq)]
struct Vessel {
    id: VesselId,
    mark: VesselMark,
    position: HorizontalPosition,
    depth: Depth,
    heading: Heading,
    route: Vec<HorizontalPosition>,
    next: ItemIndex,
    seabed: Option<Depth>,
    enemy: Option<EnemyState>,
}

/// 艦艇と雑音源の状態。
#[derive(Debug, Clone)]
pub struct Vessels {
    vessels: Vec<Vessel>,
    pause: PauseState,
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
            pause: PauseState::Running,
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

/// 間隔が `span` 以上たったかどうか。`tolerance` だけ早くても数える（f32 の丸めで境界ちょうどが外れないように）。
fn interval_due(
    now: MissionElapsed,
    since: MissionElapsed,
    span: Seconds,
    tolerance: Seconds,
) -> IntervalDue {
    let elapsed = now.as_secs() - since.as_secs();
    if elapsed >= f64::from(span.get()) - f64::from(tolerance.get()) {
        IntervalDue::Due
    } else {
        IntervalDue::NotYet
    }
}

fn kind_of(entity: EntityKind) -> VesselMark {
    match entity {
        EntityKind::EnemySurfaceShip => VesselMark::Enemy(VesselKind::SurfaceShip),
        EntityKind::EnemyHelicopter => VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter),
        EntityKind::EnemySubmarine => VesselMark::Enemy(VesselKind::EnemySubmarine),
        EntityKind::CivilianTanker => VesselMark::MerchantShip,
        EntityKind::Iceberg => VesselMark::Iceberg,
    }
}

impl Vessel {
    fn cruise_speed(&self) -> Speed {
        match self.mark {
            VesselMark::Enemy(VesselKind::SurfaceShip) => SURFACE_CRUISE_KT,
            VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter) => HELICOPTER_CRUISE_KT,
            VesselMark::Enemy(VesselKind::EnemySubmarine) => SUBMARINE_CRUISE_KT,
            VesselMark::MerchantShip => TANKER_KT,
            VesselMark::Iceberg | VesselMark::OwnShip => ICEBERG_KT,
        }
    }

    fn chase_speed(&self) -> Speed {
        match self.mark {
            VesselMark::Enemy(VesselKind::SurfaceShip) => SURFACE_CHASE_KT,
            VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter) => HELICOPTER_CHASE_KT,
            VesselMark::Enemy(VesselKind::EnemySubmarine) => SUBMARINE_CHASE_KT,
            _ => Speed::from_const(0.0),
        }
    }

    fn pursuit(&self) -> Pursuit {
        match self.enemy.as_ref().map(|e| e.stance) {
            Some(Stance::Chase { .. }) => Pursuit::Chasing,
            _ => Pursuit::NotChasing,
        }
    }

    fn noise(&self) -> NoiseLevel {
        let chasing = self.pursuit() == Pursuit::Chasing;
        let pick = |pair: (NoiseLevel, NoiseLevel)| if chasing { pair.1 } else { pair.0 };
        match self.mark {
            VesselMark::Enemy(VesselKind::SurfaceShip) => pick(SURFACE_NOISE),
            VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter) => pick(HELICOPTER_NOISE),
            VesselMark::Enemy(VesselKind::EnemySubmarine) => pick(SUBMARINE_NOISE),
            VesselMark::MerchantShip => TANKER_NOISE,
            VesselMark::Iceberg | VesselMark::OwnShip => ICEBERG_NOISE,
        }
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
            let point = self.route[self.next.get()];
            if separation(origin(), point).get() <= radius.get() {
                return Some(point);
            }
            self.next = ItemIndex::new((self.next.get() + 1) % self.route.len());
        }
        None
    }

    /// 経路を `seconds` の間進む（周回）。
    fn patrol(&mut self, seconds: Seconds, radius: Distance) {
        let mps = self.cruise_speed().to_mps().get();
        if self.route.is_empty() || mps <= 0.0 {
            return;
        }
        let mut left = seconds.get();
        let mut stalled = 0usize;
        while left > 0.0 && stalled <= self.route.len() {
            let Some(target) = self.next_point_in_area(radius) else {
                return;
            };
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
    }

    fn keep_above_seabed(&mut self) {
        if let Some(seabed) = self.seabed {
            let ceiling =
                Depth::saturating(Finite::or_zero(seabed.get() - SEABED_CLEARANCE_M.get()));
            if self.depth.get() > ceiling.get() {
                self.depth = ceiling;
            }
        }
    }
}

impl Vessels {
    // ---- 準備と片付け（2.1.1） -----------------------------------------------------------------

    /// 定義ごとに実体を作る。知らない種別は作らない。同じ ID は 1 つだけ作る（INV-45）。
    pub fn prepare(&mut self, source: &impl VesselSource) {
        self.cleanup();
        for definition in source.vessel_definitions() {
            let Some(entity) = definition.kind else {
                continue;
            };
            if self.vessels.iter().any(|v| v.id == definition.id) {
                continue;
            }
            let mark = kind_of(entity);
            let enemy = match mark {
                VesselMark::Enemy(kind) => Some(EnemyState {
                    kind,
                    stance: Stance::Patrol,
                    morale: Fighting::Active,
                    last_fire: None,
                    previous_fire: None,
                    last_request: None,
                    refused: Acceptance::Accepted,
                }),
                _ => None,
            };
            self.vessels.push(Vessel {
                id: definition.id,
                mark,
                position: definition.start,
                depth: definition.depth.unwrap_or(Depth::from_const(0.0)),
                heading: Heading::wrap(Finite::from_const(0.0)),
                route: definition.route,
                next: ItemIndex::new(0),
                seabed: None,
                enemy,
            });
        }
    }

    /// 消すものが無くても成功する。
    pub fn cleanup(&mut self) {
        self.vessels.clear();
        self.clock = MissionElapsed::ZERO;
        self.pause = PauseState::Running;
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
        self.pause = PauseState::Paused;
    }

    pub fn resume(&mut self) {
        self.pause = PauseState::Running;
    }

    /// 自艦の真の位置。放送の届く範囲の判定にだけ使う（発射の判定には使わない）。
    pub fn set_own_ship_position(&mut self, position: HorizontalPosition) {
        self.own_ship = position;
    }

    /// 艦艇のいる場所の海底の深さ。水中の艦を海底より浅く留めるために使う。
    pub fn set_seabed(&mut self, id: VesselId, seabed: Depth) {
        if let Some(v) = self.find_mut(id) {
            v.seabed = Some(seabed);
        }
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
        self.find(id).map(|v| v.mark)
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
        match self.find(id) {
            Some(v) if !v.route.is_empty() => v.route[v.next.get()],
            Some(v) => v.position,
            None => origin(),
        }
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
        match self.find(id).and_then(|v| v.enemy.as_ref()) {
            Some(_) => Presence::Present,
            None => Presence::Absent,
        }
    }

    pub fn listener_of(&self, id: VesselId) -> Option<VesselListener> {
        let v = self.find(id)?;
        let (kind, depth, rear) = match v.mark {
            VesselMark::Enemy(VesselKind::SurfaceShip) => (
                ListenerKind::HullSonar,
                SURFACE_LISTENER_DEPTH_M,
                Presence::Present,
            ),
            VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter) => (
                ListenerKind::DippingSonar,
                HELICOPTER_LISTENER_DEPTH_M,
                Presence::Absent,
            ),
            VesselMark::Enemy(VesselKind::EnemySubmarine) => {
                (ListenerKind::BowSonar, v.depth, Presence::Present)
            }
            _ => return None,
        };
        Some(VesselListener {
            owner: id,
            kind,
            depth,
            rear_blind_zone: rear,
        })
    }

    /// 敵艦でないときは経路の航行。
    pub fn behavior_of(&self, id: VesselId) -> EnemyBehavior {
        if self
            .find(id)
            .is_some_and(|v| v.pursuit() == Pursuit::Chasing)
        {
            EnemyBehavior::Chase
        } else {
            EnemyBehavior::Patrol
        }
    }

    pub fn chase_position_of(&self, id: VesselId) -> Option<HorizontalPosition> {
        match self.find(id)?.enemy.as_ref()?.stance {
            Stance::Chase { position, .. } => Some(position),
            Stance::Patrol => None,
        }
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
            .filter(|v| v.enemy.is_some())
            .map(|v| (v.id, separation(v.position, self.own_ship)))
            .collect()
    }

    // ---- 進行（2.1.2） --------------------------------------------------------------------------

    /// 任務の時計で進んだ時間の分だけ進める。一時停止中は何も変えない。
    pub fn advance(&mut self, dt: Seconds) -> Vec<VesselEvent> {
        if self.pause == PauseState::Paused {
            return Vec::new();
        }
        self.clock = self.clock.advance(dt);
        let now = self.clock;
        let radius = self.area_radius;
        let mut events = Vec::new();
        for v in &mut self.vessels {
            let stance = v.enemy.as_ref().map(|e| e.stance);
            match stance {
                Some(Stance::Chase {
                    position,
                    lost_since,
                }) => {
                    let reach = Distance::saturating(Finite::or_zero(
                        v.chase_speed().to_mps().get() * dt.get(),
                    ));
                    v.move_toward(position, reach);
                    let id = v.id;
                    if let Some(enemy) = v.enemy.as_mut() {
                        let gave_up = lost_since.is_some_and(|since| {
                            interval_due(now, since, CHASE_GIVE_UP_S, TIME_EPSILON_S)
                                == IntervalDue::Due
                        });
                        if gave_up {
                            enemy.stance = Stance::Patrol;
                            events.push(VesselEvent::ChaseEnded {
                                vessel: id,
                                kind: enemy.kind,
                            });
                        }
                    }
                }
                _ => v.patrol(dt, radius),
            }
            v.keep_above_seabed();
        }
        events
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
        if source != VesselMark::OwnShip {
            return None;
        }
        let v = self.find_mut(listener_owner)?;
        let id = v.id;
        let enemy = v.enemy.as_mut()?;
        if enemy.morale == Fighting::Lost {
            return None;
        }
        let started = matches!(enemy.stance, Stance::Patrol);
        enemy.stance = Stance::Chase {
            position: detected_at,
            lost_since: None,
        };
        started.then_some(VesselEvent::ChaseStarted {
            vessel: id,
            kind: enemy.kind,
        })
    }

    /// 聞き手が音源を見失った（C-04 の「探知を失った」）。追跡中なら、この時刻から 30 秒を数え始める。
    /// 数え中にもう一度見失っても起点は動かさない。音源が自艦でない場合は無視する。
    pub fn on_detection_lost(&mut self, listener_owner: VesselId, source: VesselMark) {
        if source != VesselMark::OwnShip {
            return;
        }
        let now = self.clock;
        let Some(v) = self.find_mut(listener_owner) else {
            return;
        };
        let Some(enemy) = v.enemy.as_mut() else {
            return;
        };
        if let Stance::Chase {
            position,
            lost_since,
        } = enemy.stance
        {
            enemy.stance = Stance::Chase {
                position,
                lost_since: lost_since.or(Some(now)),
            };
        }
    }

    /// 放送が届いた。戦意を失い、追跡中なら経路へ戻る。すでに喪失なら何も出さない。
    pub fn on_broadcast_reached(&mut self, target: VesselId) -> Vec<VesselEvent> {
        let Some(v) = self.find_mut(target) else {
            return Vec::new();
        };
        let id = v.id;
        let Some(enemy) = v.enemy.as_mut() else {
            return Vec::new();
        };
        if enemy.morale == Fighting::Lost {
            return Vec::new();
        }
        enemy.morale = Fighting::Lost;
        enemy.stance = Stance::Patrol;
        vec![VesselEvent::MoraleLost {
            vessel: id,
            kind: enemy.kind,
        }]
    }

    /// C-09 の出来事から「放送が敵艦に届いた」を拾って反映する。
    pub fn apply_uqc_event(&mut self, event: &UqcEvent) -> Vec<VesselEvent> {
        event
            .iter()
            .flat_map(|e| match e {
                UqcEvent::ReachedEnemy { target } => self.on_broadcast_reached(*target),
                _ => Vec::new(),
            })
            .collect()
    }

    // ---- 追跡中の発射（2.1.4） ------------------------------------------------------------------

    /// 発射の要求を作る。要求した時刻を前回の発射として記録する（拒否されたら `report_fire_refused` で戻す）。
    pub fn tick_fire_requests(&mut self) -> Vec<FireRequest> {
        if self.pause == PauseState::Paused {
            return Vec::new();
        }
        let clock = self.clock;
        let mut requests = Vec::new();
        for v in &mut self.vessels {
            let Some(enemy) = v.enemy.as_mut() else {
                continue;
            };
            let Stance::Chase { position, .. } = enemy.stance else {
                continue;
            };
            if enemy.morale == Fighting::Lost {
                continue;
            }
            if separation(v.position, position).get() > FIRE_RANGE_M.get() {
                continue;
            }
            let interval_ok = enemy.last_fire.is_none_or(|t| {
                interval_due(clock, t, FIRE_INTERVAL_S, FIRE_EPSILON_S) == IntervalDue::Due
            });
            let throttle_ok = enemy.last_request.is_none_or(|t| {
                interval_due(clock, t, FIRE_REQUEST_THROTTLE_S, FIRE_EPSILON_S) == IntervalDue::Due
            });
            if !(interval_ok && throttle_ok) {
                continue;
            }
            enemy.previous_fire = enemy.last_fire;
            enemy.last_fire = Some(clock);
            enemy.last_request = Some(clock);
            enemy.refused = Acceptance::Accepted;
            requests.push(FireRequest {
                source: v.id,
                pose: LaunchPose {
                    position: Position::new(v.position, v.depth),
                    heading: v.heading,
                },
            });
        }
        requests
    }

    /// C-08 が拒否した。前回の発射の時刻を要求の前に戻す。
    pub fn report_fire_refused(&mut self, id: VesselId) {
        if let Some(enemy) = self.find_mut(id).and_then(|v| v.enemy.as_mut()) {
            enemy.last_fire = enemy.previous_fire;
            enemy.refused = Acceptance::Refused;
        }
    }

    /// 発射の要求を C-08 へ渡し、拒否は間隔に反映する。C-08 の出来事を返す。
    pub fn request_fires(&mut self, weapons: &mut Weapons) -> Vec<WeaponsEvent> {
        let mut events = Vec::new();
        for request in self.tick_fire_requests() {
            let event = weapons.fire_enemy_torpedo(request.pose());
            if matches!(
                event,
                WeaponsEvent::TorpedoRefused { .. } | WeaponsEvent::NoEvent
            ) {
                self.report_fire_refused(request.source());
            }
            events.push(event);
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
