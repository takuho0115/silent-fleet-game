//! C-08 兵装。魚雷（自艦・敵艦）とデコイの残り・発射と放出・航走・命中を扱う。
//!
//! 出典: `docs/detailed-design/vessels-weapons.md` 2.2。目標の探知中の照会は C-07 が持つ。
//! この型は目標の ID の一覧（`&[TargetId]`）を引数で受け取り、C-07 の世界を直接読まない
//! （`tracked_target_ids` が一覧を作る）。誘導の入力になる目標の位置・雑音は `set_contact` で渡される。
//! 命中の判定は、フレームの終わりの位置だけで見る。1 フレームは 1 秒以下（`FRAME_DELTA_MAX_SECONDS`）で、
//! 魚雷は 1 フレームに約 21 m しか進まず、命中の直径 30 m より短いので、正面から来る魚雷が通り抜けない。

use std::collections::HashMap;

use bevy::prelude::{Entity, World};

use crate::units::{
    DecoyId, Depth, Distance, Heading, HorizontalPosition, NoiseLevel, Position, Seconds, Speed, TargetId, TorpedoId,
};

pub mod values;

#[cfg(feature = "test-support")]
pub mod testing;

pub use values::{
    DecoyRefusal, DecoyStock, GuidanceTarget, HitEntity, ReloadRemaining, TargetDesignationRefusal, TorpedoRefusal,
    TorpedoSide, TorpedoStock, TorpedoTarget, WeaponsEvent,
};
use values::{LOADOUT, distance_of, finite_or_zero, minus, seconds_of};

// ---- 設計値（1.1）。テストプレイでの調整はここだけを変える -------------------------------------
const OWN_TORPEDO_SPEED_KT: f32 = 40.0; // primitive-ok: 設計値の定数
const OWN_TORPEDO_RANGE_M: f32 = 3000.0; // primitive-ok: 設計値の定数
const ENEMY_TORPEDO_SPEED_KT: f32 = 35.0; // primitive-ok: 設計値の定数
const ENEMY_TORPEDO_RANGE_M: f32 = 2500.0; // primitive-ok: 設計値の定数
const HIT_RADIUS_M: f32 = 15.0; // primitive-ok: 設計値の定数
const SAFE_TRAVEL_M: f32 = 200.0; // primitive-ok: 設計値の定数
const SEEKER_RANGE_M: f32 = 800.0; // primitive-ok: 設計値の定数
const SEEKER_HALF_ANGLE_DEG: f32 = 60.0; // primitive-ok: 設計値の定数
const MAX_FLYING_TORPEDOES: usize = 8; // primitive-ok: 設計値の定数
const MAX_ACTIVE_DECOYS: usize = 4; // primitive-ok: 設計値の定数
const DECOY_LIFETIME_S: f32 = 60.0; // primitive-ok: 設計値の定数
const TORPEDO_NOISE: f32 = 0.7; // primitive-ok: 設計値の定数
const DECOY_NOISE: f32 = 0.8; // primitive-ok: 設計値の定数
/// 目標・自艦の雑音が未設定のときの値。
const DEFAULT_NOISE: f32 = 0.5; // primitive-ok: 設計値の定数
/// 目標の位置が未設定のとき、自艦の前方に置く距離。
const DEFAULT_CONTACT_AHEAD_M: f32 = 500.0; // primitive-ok: 設計値の定数
/// 角度・距離の境界の比較に使う許容差。f32 の三角関数の丸めで境界ちょうどが外れないようにする。
const GEOMETRY_EPSILON: f32 = 1e-3; // primitive-ok: 設計値の定数

/// 発射する実体（自艦・敵艦）の位置と針路。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchPose {
    pub position: Position,
    pub heading: Heading,
}

impl Default for LaunchPose {
    fn default() -> LaunchPose {
        LaunchPose {
            position: Position::new(origin(), Depth::new(finite_or_zero(0.0)).expect("0 は水面")),
            heading: Heading::wrap(finite_or_zero(0.0)),
        }
    }
}

fn origin() -> HorizontalPosition {
    HorizontalPosition::new(finite_or_zero(0.0), finite_or_zero(0.0))
}

/// 目標の音源の実体の有無（C-07 の照会「目標の ID から音源の実体を引く」の結果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceLink {
    Present,
    Missing,
}

/// 誘導の入力になる目標の状態。位置と雑音は C-04・C-07 から渡される。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Contact {
    position: HorizontalPosition,
    noise: NoiseLevel,
    source: SourceLink,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SeekState {
    Seeking,
    /// 探知を失った。最後に探知した位置へ向かう。
    Lost(HorizontalPosition),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PauseState {
    Running,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Detection<'a> {
    /// 目標の探知は、渡された接触の音源の有無だけで決める。
    FromContacts,
    Listed(&'a [TargetId]),
}

/// 航走中の魚雷。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Torpedo {
    id: TorpedoId,
    side: TorpedoSide,
    target: TorpedoTarget,
    position: HorizontalPosition,
    heading: Heading,
    launch_heading: Heading,
    range_left: Distance,
    travelled: Distance,
    seek: SeekState,
}

impl Torpedo {
    pub fn id(&self) -> TorpedoId {
        self.id
    }

    pub fn side(&self) -> TorpedoSide {
        self.side
    }

    pub fn target(&self) -> TorpedoTarget {
        self.target
    }

    pub fn position(&self) -> HorizontalPosition {
        self.position
    }

    pub fn heading(&self) -> Heading {
        self.heading
    }

    pub fn range_left(&self) -> Distance {
        self.range_left
    }

    pub fn travelled(&self) -> Distance {
        self.travelled
    }

    pub fn noise(&self) -> NoiseLevel {
        NoiseLevel::saturating(finite_or_zero(TORPEDO_NOISE))
    }
}

/// 働いているデコイ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decoy {
    id: DecoyId,
    position: Position,
    remaining: Seconds,
}

impl Decoy {
    pub fn id(&self) -> DecoyId {
        self.id
    }

    pub fn position(&self) -> Position {
        self.position
    }

    pub fn noise(&self) -> NoiseLevel {
        NoiseLevel::saturating(finite_or_zero(DECOY_NOISE))
    }

    pub fn remaining(&self) -> Seconds {
        self.remaining
    }
}

/// 兵装の状態。
#[derive(Debug, Clone)]
pub struct Weapons {
    prepared: Preparation,
    pause: PauseState,
    own_ship: LaunchPose,
    own_noise: NoiseLevel,
    torpedo_remaining: u8, // primitive-ok: 型定義に TorpedoStock の型が無い（試験用に搭載数を超えて持てる）
    decoy_remaining: u8,   // primitive-ok: 型定義に DecoyStock の型が無い
    fired_own: u8,         // primitive-ok: 発射の回数
    deployed_decoys: u8,   // primitive-ok: 放出の回数
    reload: ReloadRemaining,
    designated: Option<TargetId>,
    torpedoes: Vec<Torpedo>,
    decoys: Vec<Decoy>,
    contacts: HashMap<TargetId, Contact>,
    next_torpedo: u32, // primitive-ok: ID の採番
    next_decoy: u32,   // primitive-ok: ID の採番
    #[cfg(feature = "test-support")]
    ended_log: Vec<TorpedoId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Preparation {
    NotPrepared,
    Prepared,
}

impl Default for Weapons {
    fn default() -> Weapons {
        Weapons {
            prepared: Preparation::NotPrepared,
            pause: PauseState::Running,
            own_ship: LaunchPose::default(),
            own_noise: NoiseLevel::saturating(finite_or_zero(DEFAULT_NOISE)),
            torpedo_remaining: LOADOUT,
            decoy_remaining: LOADOUT,
            fired_own: 0,
            deployed_decoys: 0,
            reload: ReloadRemaining::empty(),
            designated: None,
            torpedoes: Vec::new(),
            decoys: Vec::new(),
            contacts: HashMap::new(),
            next_torpedo: 1,
            next_decoy: 1,
            #[cfg(feature = "test-support")]
            ended_log: Vec::new(),
        }
    }
}

impl Weapons {
    // ---- 準備と片付け（2.2.6） -----------------------------------------------------------------

    pub fn prepare(&mut self) {
        self.clear_objects();
        self.torpedo_remaining = LOADOUT;
        self.decoy_remaining = LOADOUT;
        self.fired_own = 0;
        self.deployed_decoys = 0;
        self.reload = ReloadRemaining::empty();
        self.pause = PauseState::Running;
        self.prepared = Preparation::Prepared;
    }

    /// 消すものが無くても成功する。残りは準備で戻す。
    pub fn cleanup(&mut self) {
        self.clear_objects();
        self.prepared = Preparation::NotPrepared;
    }

    fn clear_objects(&mut self) {
        self.torpedoes.clear();
        self.decoys.clear();
        self.contacts.clear();
        self.designated = None;
    }

    pub fn pause(&mut self) {
        self.pause = PauseState::Paused;
    }

    pub fn resume(&mut self) {
        self.pause = PauseState::Running;
    }

    /// 自艦の位置・針路（C-05 から読んだ値）を渡す。
    pub fn set_own_ship(&mut self, pose: LaunchPose) {
        self.own_ship = pose;
    }

    /// 誘導の入力になる目標の位置と雑音を渡す（C-04・C-07 から）。
    pub fn set_contact(&mut self, target: TargetId, position: HorizontalPosition, noise: NoiseLevel) {
        let source = self.contact(target).source;
        self.contacts.insert(target, Contact { position, noise, source });
    }

    // ---- 状態の照会（2.2.8） -------------------------------------------------------------------

    pub fn torpedo_stock(&self) -> TorpedoStock {
        TorpedoStock::saturating(self.torpedo_remaining)
    }

    pub fn decoy_stock(&self) -> DecoyStock {
        DecoyStock::new(self.decoy_remaining.min(LOADOUT)).expect("搭載数以下に丸めた")
    }

    pub fn reload_remaining(&self) -> ReloadRemaining {
        self.reload
    }

    pub fn designated_target(&self) -> Option<TargetId> {
        self.designated
    }

    pub fn flying_torpedoes(&self) -> &[Torpedo] {
        &self.torpedoes
    }

    pub fn active_decoys(&self) -> &[Decoy] {
        &self.decoys
    }

    // ---- 要求（2.2.1〜2.2.4） ------------------------------------------------------------------

    /// CMD-07。探知中の一覧に無い ID は拒否し、指定中の目標を変えない。
    pub fn designate_target(&mut self, target: TargetId, detected: &[TargetId]) -> WeaponsEvent {
        if self.prepared == Preparation::NotPrepared {
            return WeaponsEvent::NoEvent;
        }
        if !detected.contains(&target) {
            return WeaponsEvent::TargetDesignationRefused { reason: TargetDesignationRefusal::TargetNotDetected };
        }
        self.designated = Some(target);
        WeaponsEvent::TargetDesignated { target }
    }

    /// CMD-08。判定の順は設計 2.2.2 の表のとおりで、最初に当てはまった理由だけを返す。
    pub fn fire_torpedo(&mut self, detected: &[TargetId]) -> WeaponsEvent {
        if self.prepared == Preparation::NotPrepared {
            return WeaponsEvent::NoEvent;
        }
        let refuse = |reason: TorpedoRefusal| WeaponsEvent::TorpedoRefused { reason, side: TorpedoSide::OwnShip };
        let Some(target) = self.designated else {
            return refuse(TorpedoRefusal::NoTargetDesignated);
        };
        if !detected.contains(&target) {
            return refuse(TorpedoRefusal::TargetNotDetected);
        }
        if self.torpedo_remaining == 0 {
            return refuse(TorpedoRefusal::NoTorpedoRemaining);
        }
        if !self.reload.is_empty() {
            return refuse(TorpedoRefusal::Reloading);
        }
        if self.torpedoes.len() >= MAX_FLYING_TORPEDOES {
            return refuse(TorpedoRefusal::TorpedoLimitReached);
        }
        self.torpedo_remaining -= 1;
        self.fired_own = self.fired_own.saturating_add(1);
        self.reload = ReloadRemaining::full();
        let torpedo = self.launch(TorpedoSide::OwnShip, TorpedoTarget::Contact(target), self.own_ship);
        WeaponsEvent::TorpedoFired { side: TorpedoSide::OwnShip, target: TorpedoTarget::Contact(target), torpedo }
    }

    /// 敵艦からの発射（C-06 → C-08）。残りと装填は数えない。準備の前は要求を捨てる。
    pub fn fire_enemy_torpedo(&mut self, source: LaunchPose) -> WeaponsEvent {
        if self.prepared == Preparation::NotPrepared {
            return WeaponsEvent::NoEvent;
        }
        if self.torpedoes.len() >= MAX_FLYING_TORPEDOES {
            return WeaponsEvent::TorpedoRefused {
                reason: TorpedoRefusal::TorpedoLimitReached,
                side: TorpedoSide::Enemy,
            };
        }
        let torpedo = self.launch(TorpedoSide::Enemy, TorpedoTarget::OwnShip, source);
        WeaponsEvent::TorpedoFired { side: TorpedoSide::Enemy, target: TorpedoTarget::OwnShip, torpedo }
    }

    fn launch(&mut self, side: TorpedoSide, target: TorpedoTarget, pose: LaunchPose) -> TorpedoId {
        let id = TorpedoId::new(self.next_torpedo).expect("採番は 1 から");
        self.next_torpedo = self.next_torpedo.saturating_add(1);
        let range = match side {
            TorpedoSide::OwnShip => OWN_TORPEDO_RANGE_M,
            TorpedoSide::Enemy => ENEMY_TORPEDO_RANGE_M,
        };
        self.torpedoes.push(Torpedo {
            id,
            side,
            target,
            position: pose.position.horizontal(),
            heading: pose.heading,
            launch_heading: pose.heading,
            range_left: distance_of(range),
            travelled: distance_of(0.0),
            seek: SeekState::Seeking,
        });
        id
    }

    /// CMD-09。
    pub fn deploy_decoy(&mut self) -> WeaponsEvent {
        if self.prepared == Preparation::NotPrepared {
            return WeaponsEvent::NoEvent;
        }
        if self.decoy_remaining == 0 {
            return WeaponsEvent::DecoyRefused { reason: DecoyRefusal::NoDecoyRemaining };
        }
        if self.decoys.len() >= MAX_ACTIVE_DECOYS {
            return WeaponsEvent::DecoyRefused { reason: DecoyRefusal::DecoyLimitReached };
        }
        let id = DecoyId::new(self.next_decoy).expect("採番は 1 から");
        self.next_decoy = self.next_decoy.saturating_add(1);
        self.decoy_remaining -= 1;
        self.deployed_decoys = self.deployed_decoys.saturating_add(1);
        self.decoys.push(Decoy { id, position: self.own_ship.position, remaining: seconds_of(DECOY_LIFETIME_S) });
        WeaponsEvent::DecoyDeployed
    }

    // ---- 航走・誘導・命中（2.2.5） -------------------------------------------------------------

    /// 目標の探知は、接触の音源の有無で決める。
    pub fn advance(&mut self, dt: Seconds) -> Vec<WeaponsEvent> {
        self.step(dt, Detection::FromContacts)
    }

    /// 目標の探知を、C-07 の探知中の一覧で決める。
    pub fn advance_with_detection(&mut self, dt: Seconds, detected: &[TargetId]) -> Vec<WeaponsEvent> {
        self.step(dt, Detection::Listed(detected))
    }

    fn step(&mut self, dt: Seconds, detection: Detection<'_>) -> Vec<WeaponsEvent> {
        let mut events = Vec::new();
        if self.pause == PauseState::Paused {
            return events;
        }
        let flying = std::mem::take(&mut self.torpedoes);
        for mut torpedo in flying {
            if let Some(event) = self.update_seek_state(&mut torpedo, detection) {
                events.push(event);
            }
            let aim = self.aim(&torpedo, detection);
            self.advance_torpedo(&mut torpedo, aim, dt);
            match self.resolve(&torpedo, detection) {
                Resolution::Hit(hit) => {
                    if let HitEntity::Decoy(id) = hit {
                        self.decoys.retain(|decoy| decoy.id != id);
                    }
                    self.record_end(torpedo.id);
                    events.push(WeaponsEvent::Hit { hit, side: torpedo.side, torpedo: torpedo.id });
                }
                Resolution::OutOfRange => {
                    self.record_end(torpedo.id);
                    events.push(WeaponsEvent::TorpedoEndedWithoutHit { side: torpedo.side, torpedo: torpedo.id });
                }
                Resolution::Flying => self.torpedoes.push(torpedo),
            }
        }
        self.reload = self.reload.after(dt);
        for decoy in &mut self.decoys {
            decoy.remaining = minus(decoy.remaining, dt);
        }
        self.decoys.retain(|decoy| decoy.remaining.get() > 0.0);
        events
    }

    /// 自艦の魚雷の目標の探知が変わったときの状態の切り替え。出来事は失ったときの 1 回だけ。
    fn update_seek_state(&self, torpedo: &mut Torpedo, detection: Detection<'_>) -> Option<WeaponsEvent> {
        let TorpedoTarget::Contact(id) = torpedo.target else {
            return None;
        };
        let detected = self.is_detected(id, detection);
        match (torpedo.seek, detected) {
            (SeekState::Seeking, false) => {
                torpedo.seek = SeekState::Lost(self.contact(id).position);
                Some(WeaponsEvent::TargetLostHeadingToLastPosition { torpedo: torpedo.id })
            }
            // 再探知したら誘導をやり直す（U-CM-10 未確定のため仮）。
            (SeekState::Lost(_), true) => {
                torpedo.seek = SeekState::Seeking;
                None
            }
            _ => None,
        }
    }

    fn is_detected(&self, id: TargetId, detection: Detection<'_>) -> bool { // primitive-ok: 真偽の判定結果
        let listed = match detection {
            Detection::FromContacts => true,
            Detection::Listed(ids) => ids.contains(&id),
        };
        listed && self.contact(id).source == SourceLink::Present
    }

    fn contact(&self, id: TargetId) -> Contact {
        self.contacts.get(&id).copied().unwrap_or_else(|| self.default_contact())
    }

    fn default_contact(&self) -> Contact {
        Contact {
            position: offset_ahead(
                self.own_ship.position.horizontal(),
                self.own_ship.heading,
                distance_of(DEFAULT_CONTACT_AHEAD_M),
            ),
            noise: NoiseLevel::saturating(finite_or_zero(DEFAULT_NOISE)),
            source: SourceLink::Present,
        }
    }

    /// 追う先を決める。(1) 探索範囲で雑音が最大かつ目標より大きいデコイ (2) 目標 (3) 直進。
    fn aim(&self, torpedo: &Torpedo, detection: Detection<'_>) -> Aim {
        let (target_noise, target_point, detected) = match torpedo.target {
            TorpedoTarget::Contact(id) => {
                let contact = self.contact(id);
                (contact.noise, contact.position, self.is_detected(id, detection))
            }
            TorpedoTarget::OwnShip => (self.own_noise, self.own_ship.position.horizontal(), true),
        };
        let louder_decoy = self
            .decoys
            .iter()
            .filter(|decoy| decoy.noise() > target_noise)
            .filter(|decoy| in_seeker(torpedo, decoy.position.horizontal()))
            .max_by(|a, b| {
                a.noise().partial_cmp(&b.noise()).unwrap_or(std::cmp::Ordering::Equal).then_with(|| {
                    let da = range_to(torpedo.position, a.position.horizontal());
                    let db = range_to(torpedo.position, b.position.horizontal());
                    db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                })
            });
        if let Some(decoy) = louder_decoy {
            return Aim::Decoy(decoy.id, decoy.position.horizontal());
        }
        if !detected {
            return match torpedo.seek {
                SeekState::Lost(position) => Aim::Last(position),
                SeekState::Seeking => Aim::Straight,
            };
        }
        if in_seeker(torpedo, target_point) {
            return match torpedo.target {
                TorpedoTarget::Contact(id) => Aim::Contact(id, target_point),
                TorpedoTarget::OwnShip => Aim::OwnShip(target_point),
            };
        }
        Aim::Straight
    }

    fn advance_torpedo(&self, torpedo: &mut Torpedo, aim: Aim, dt: Seconds) {
        let steer_to = aim.point().filter(|point| range_to(torpedo.position, *point).get() > GEOMETRY_EPSILON);
        if let Some(point) = steer_to {
            torpedo.heading = bearing_to(torpedo.position, point);
        }
        let speed = match torpedo.side {
            TorpedoSide::OwnShip => OWN_TORPEDO_SPEED_KT,
            TorpedoSide::Enemy => ENEMY_TORPEDO_SPEED_KT,
        };
        let mps = Speed::new(finite_or_zero(speed)).to_mps().get();
        let step = (mps * dt.get()).min(torpedo.range_left.get());
        torpedo.position = offset_ahead(torpedo.position, torpedo.heading, distance_of(step));
        torpedo.travelled = distance_of(torpedo.travelled.get() + step);
        torpedo.range_left = distance_of(torpedo.range_left.get() - step);
    }

    /// 命中は、デコイを先にし、同じ種類は近い方を当たりにする。1 発は 1 回しか当たらない。
    fn resolve(&self, torpedo: &Torpedo, detection: Detection<'_>) -> Resolution {
        if torpedo.travelled.get() > SAFE_TRAVEL_M {
            let decoy_hit = self
                .decoys
                .iter()
                .map(|decoy| (decoy.id, range_to(torpedo.position, decoy.position.horizontal())))
                .filter(|(_, distance)| distance.get() <= HIT_RADIUS_M)
                .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((id, _)) = decoy_hit {
                return Resolution::Hit(HitEntity::Decoy(id));
            }
            let target_hit = match torpedo.target {
                TorpedoTarget::Contact(id) => (self.is_detected(id, detection)
                    && range_to(torpedo.position, self.contact(id).position).get() <= HIT_RADIUS_M)
                    .then_some(HitEntity::Contact(id)),
                TorpedoTarget::OwnShip => (range_to(torpedo.position, self.own_ship.position.horizontal()).get()
                    <= HIT_RADIUS_M)
                    .then_some(HitEntity::OwnShip),
            };
            if let Some(hit) = target_hit {
                return Resolution::Hit(hit);
            }
        }
        if torpedo.range_left.get() <= GEOMETRY_EPSILON {
            return Resolution::OutOfRange;
        }
        Resolution::Flying
    }

    #[cfg(feature = "test-support")]
    fn record_end(&mut self, id: TorpedoId) {
        self.ended_log.push(id);
    }

    #[cfg(not(feature = "test-support"))]
    fn record_end(&mut self, _id: TorpedoId) {}
}

enum Resolution {
    Hit(HitEntity),
    OutOfRange,
    Flying,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Aim {
    Decoy(DecoyId, HorizontalPosition),
    Contact(TargetId, HorizontalPosition),
    OwnShip(HorizontalPosition),
    Last(HorizontalPosition),
    Straight,
}

impl Aim {
    fn point(self) -> Option<HorizontalPosition> {
        match self {
            Aim::Decoy(_, p) | Aim::Contact(_, p) | Aim::OwnShip(p) | Aim::Last(p) => Some(p),
            Aim::Straight => None,
        }
    }

    fn guidance(self) -> GuidanceTarget {
        match self {
            Aim::Decoy(id, _) => GuidanceTarget::Decoy(id),
            Aim::Contact(id, _) => GuidanceTarget::Contact(id),
            Aim::OwnShip(_) => GuidanceTarget::OwnShip,
            Aim::Last(p) => GuidanceTarget::LastPosition(p),
            Aim::Straight => GuidanceTarget::Straight,
        }
    }
}

// ---- 幾何 ------------------------------------------------------------------------------------

fn range_to(from: HorizontalPosition, to: HorizontalPosition) -> Distance {
    let east = to.east().get() - from.east().get();
    let north = to.north().get() - from.north().get();
    distance_of(east.hypot(north))
}

fn bearing_to(from: HorizontalPosition, to: HorizontalPosition) -> Heading {
    let east = to.east().get() - from.east().get();
    let north = to.north().get() - from.north().get();
    Heading::wrap(finite_or_zero(east.atan2(north).to_degrees()))
}

fn offset_ahead(from: HorizontalPosition, heading: Heading, distance: Distance) -> HorizontalPosition {
    let radians = heading.get().to_radians();
    HorizontalPosition::new(
        finite_or_zero(from.east().get() + radians.sin() * distance.get()),
        finite_or_zero(from.north().get() + radians.cos() * distance.get()),
    )
}

/// 点が魚雷のシーカーの探索範囲（前方 ±60°、800 m 以内）にあるか。境界は含む。
fn in_seeker(torpedo: &Torpedo, point: HorizontalPosition) -> bool { // primitive-ok: 真偽の判定結果
    let distance = range_to(torpedo.position, point).get();
    if distance > SEEKER_RANGE_M + GEOMETRY_EPSILON {
        return false;
    }
    if distance <= GEOMETRY_EPSILON {
        return true;
    }
    let off_axis = torpedo.heading.delta_to(bearing_to(torpedo.position, point)).get().abs();
    off_axis <= SEEKER_HALF_ANGLE_DEG + GEOMETRY_EPSILON
}

/// C-07 の探知中の一覧から、目標の ID の一覧を作る（照会は C-07 の `tracked_targets`）。
pub fn tracked_target_ids(world: &World) -> Vec<TargetId> {
    crate::sonar::tracked_targets(world).iter().map(|tracked| tracked.id).collect()
}

/// 試験用の音源の実体の型。`Entity` を直接露出させないための別名。
pub type SourceEntity = Entity;
