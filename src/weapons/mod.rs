//! C-08 兵装。魚雷（自艦・敵艦）とデコイの残り・発射と放出・航走・命中を扱う。
//!
//! 出典: `docs/detailed-design/vessels-weapons.md` 2.2。目標の探知中の照会は C-07 が持つ。
//! この型は目標の ID の一覧（`&[TargetId]`）を引数で受け取り、C-07 の世界を直接読まない
//! （`tracked_target_ids` が一覧を作る）。誘導の入力になる目標の位置・雑音は `set_contact` で渡される。
//! 命中の判定は、フレームの終わりの位置だけで見る。1 フレームは 1 秒以下（`FRAME_DELTA_MAX_SECONDS`）で、
//! 魚雷は 1 フレームに約 21 m しか進まず、命中の直径 30 m より短いので、正面から来る魚雷が通り抜けない。

use std::cmp::Ordering;
use std::collections::HashMap;

use bevy::prelude::{Entity, World};

use crate::units::{
    AngleSpan, Containment, Count, DecoyId, Depth, Detection, Distance, Finite, Heading,
    HorizontalPosition, NoiseLevel, Party, Position, Presence, Seconds, Speed, TargetId, TorpedoId,
};

pub mod values;

#[cfg(feature = "test-support")]
pub mod testing;

// 残量と装填の型は型定義（units.rs）のものを再公開する。公開の名前は今までどおり。
/// 魚雷を発射した側（`Party` と同じ。公開の名前を保つ）。
pub use crate::units::Party as TorpedoSide;
pub use crate::units::{DecoyStock, ReloadRemaining, TorpedoStock};
use crate::units::{Gate, impl_gate};
use values::{
    ContactGuidance, DecoyGuidance, LastPositionGuidance, OwnShipGuidance, StraightGuidance, boxed,
    full_loadout, guide, minus, next_decoy_id, next_torpedo_id, reload_after, reload_empty,
    reload_full, reload_state,
};
pub use values::{
    DecoyDeployed, DecoyRefusal, DecoyRefused, GuidanceReceiver, GuidanceTarget, HitContact,
    HitDecoy, HitOwnShip, TargetDesignated, TargetDesignationRefusal, TargetDesignationRefused,
    TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit, TorpedoFired, TorpedoRefusal,
    TorpedoRefused, TorpedoTarget, WeaponsFact, WeaponsReceiver,
};

/// 発射する実体の射程。添字は `Party` の宣言順。
const RANGES: [Distance; 2] = [OWN_TORPEDO_RANGE, ENEMY_TORPEDO_RANGE];
/// 魚雷の速さ。添字は `Party` の宣言順。
const SPEEDS: [Speed; 2] = [OWN_TORPEDO_SPEED, ENEMY_TORPEDO_SPEED];

// ---- 設計値（1.1）。テストプレイでの調整はここだけを変える -------------------------------------
const OWN_TORPEDO_SPEED: Speed = Speed::from_const(40.0);
const OWN_TORPEDO_RANGE: Distance = Distance::from_const(3000.0);
const ENEMY_TORPEDO_SPEED: Speed = Speed::from_const(35.0);
const ENEMY_TORPEDO_RANGE: Distance = Distance::from_const(2500.0);
const HIT_RADIUS: Distance = Distance::from_const(15.0);
const SAFE_TRAVEL: Distance = Distance::from_const(200.0);
const SEEKER_RANGE: Distance = Distance::from_const(800.0);
const SEEKER_HALF_ANGLE: AngleSpan = AngleSpan::from_const(60.0);
const MAX_FLYING_TORPEDOES: Count = Count::from_const(8);
const DECOY_LIFETIME: Seconds = Seconds::from_const(60.0);
const TORPEDO_NOISE: NoiseLevel = NoiseLevel::from_const(0.7);
const DECOY_NOISE: NoiseLevel = NoiseLevel::from_const(0.8);
/// 目標・自艦の雑音が未設定のときの値。
const DEFAULT_NOISE: NoiseLevel = NoiseLevel::from_const(0.5);
/// 目標の位置が未設定のとき、自艦の前方に置く距離。
const DEFAULT_CONTACT_AHEAD: Distance = Distance::from_const(500.0);
/// 距離の境界の比較に使う許容差。f32 の三角関数の丸めで境界ちょうどが外れないようにする。
const DISTANCE_EPSILON: Distance = Distance::from_const(1e-3);
/// 角度の境界の比較に使う許容差。
const ANGLE_EPSILON: AngleSpan = AngleSpan::from_const(1e-3);

/// 探知の決め方。`None` は接触の音源の有無だけで決める。`Some` は渡された探知中の一覧で決める。
type Sensing<'a> = Option<&'a [TargetId]>;

/// 発射する実体（自艦・敵艦）の位置と針路。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchPose {
    pub position: Position,
    pub heading: Heading,
}

impl Default for LaunchPose {
    fn default() -> LaunchPose {
        LaunchPose {
            position: Position::new(origin(), Depth::from_const(0.0)),
            heading: Heading::from_const(0.0),
        }
    }
}

fn origin() -> HorizontalPosition {
    HorizontalPosition::from_const(0.0, 0.0)
}

/// 誘導の入力になる目標の状態。位置と雑音は C-04・C-07 から渡される。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Contact {
    position: HorizontalPosition,
    noise: NoiseLevel,
    source: Presence,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PauseState {
    Running,
    Paused,
}

impl_gate!(PauseState, [Some(()), None]);

/// 航走中の魚雷。
///
/// `target` は探知した目標の ID（`None` は敵の魚雷が自艦を狙う）。`seek` は探知を失ったときの
/// 最後に探知した位置（`None` は探知中）。出典: 2.2.5。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Torpedo {
    id: TorpedoId,
    side: Party,
    target: TorpedoTarget,
    position: HorizontalPosition,
    heading: Heading,
    launch_heading: Heading,
    range_left: Distance,
    travelled: Distance,
    seek: Option<HorizontalPosition>,
}

impl Torpedo {
    pub fn id(&self) -> TorpedoId {
        self.id
    }

    pub fn side(&self) -> Party {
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
        TORPEDO_NOISE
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
        DECOY_NOISE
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
    /// 試験では搭載数を超えて持てるため、`TorpedoStock` ではなく件数で持つ。公開は `TorpedoStock` に丸める。
    torpedo_remaining: Count,
    decoy_remaining: DecoyStock,
    fired_own: Count,
    deployed_decoys: Count,
    reload: ReloadRemaining,
    designated: Option<TargetId>,
    torpedoes: Vec<Torpedo>,
    decoys: Vec<Decoy>,
    contacts: HashMap<TargetId, Contact>,
    next_torpedo: TorpedoId,
    next_decoy: DecoyId,
    #[cfg(feature = "test-support")]
    ended_log: Vec<TorpedoId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Preparation {
    NotPrepared,
    Prepared,
}

impl_gate!(Preparation, [None, Some(())]);

impl Default for Weapons {
    fn default() -> Weapons {
        Weapons {
            prepared: Preparation::NotPrepared,
            pause: PauseState::Running,
            own_ship: LaunchPose::default(),
            own_noise: DEFAULT_NOISE,
            torpedo_remaining: full_loadout(),
            decoy_remaining: DecoyStock::full(),
            fired_own: Count::from_const(0),
            deployed_decoys: Count::from_const(0),
            reload: reload_empty(),
            designated: None,
            torpedoes: Vec::new(),
            decoys: Vec::new(),
            contacts: HashMap::new(),
            next_torpedo: TorpedoId::new(1).expect("採番は 1 から"),
            next_decoy: DecoyId::new(1).expect("採番は 1 から"),
            #[cfg(feature = "test-support")]
            ended_log: Vec::new(),
        }
    }
}

impl Weapons {
    // ---- 準備と片付け（2.2.6） -----------------------------------------------------------------

    pub fn prepare(&mut self) {
        self.clear_objects();
        self.torpedo_remaining = full_loadout();
        self.decoy_remaining = DecoyStock::full();
        self.fired_own = Count::from_const(0);
        self.deployed_decoys = Count::from_const(0);
        self.reload = reload_empty();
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
    pub fn set_contact(
        &mut self,
        target: TargetId,
        position: HorizontalPosition,
        noise: NoiseLevel,
    ) {
        let source = self.contact(target).source;
        self.contacts.insert(
            target,
            Contact {
                position,
                noise,
                source,
            },
        );
    }

    /// 準備しているときだけ `Some`。
    fn prepared_gate(&self) -> Option<()> {
        self.prepared.gate()
    }

    /// 一時停止していないときだけ `Some`。
    fn running_gate(&self) -> Option<()> {
        self.pause.gate()
    }

    // ---- 状態の照会（2.2.8） -------------------------------------------------------------------

    pub fn torpedo_stock(&self) -> TorpedoStock {
        TorpedoStock::from_count(self.torpedo_remaining)
    }

    pub fn decoy_stock(&self) -> DecoyStock {
        self.decoy_remaining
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

    /// CMD-07。探知中の一覧に無い ID は拒否し、指定中の目標を変えない。出来事は 0 件か 1 件。
    pub fn designate_target(
        &mut self,
        target: TargetId,
        detected: &[TargetId],
    ) -> Vec<Box<dyn WeaponsFact>> {
        self.prepared_gate().map_or_else(Vec::new, |()| {
            detected
                .iter()
                .copied()
                .find(|&listed| listed == target)
                .map_or_else(
                    || {
                        vec![boxed(TargetDesignationRefused {
                            reason: TargetDesignationRefusal::TargetNotDetected,
                        })]
                    },
                    |target| {
                        self.designated = Some(target);
                        vec![boxed(TargetDesignated { target })]
                    },
                )
        })
    }

    /// CMD-08。判定の順は設計 2.2.2 の表のとおりで、最初に当てはまった理由だけを返す。
    pub fn fire_torpedo(&mut self, detected: &[TargetId]) -> Vec<Box<dyn WeaponsFact>> {
        self.prepared_gate().map_or_else(Vec::new, |()| {
            self.check_fire(detected).map_or_else(
                |reason| {
                    vec![boxed(TorpedoRefused {
                        reason,
                        side: Party::OwnShip,
                    })]
                },
                |target| self.fire_own(target),
            )
        })
    }

    /// CMD-08 の拒否の判定。判定の順は設計 2.2.2 の表のとおりで、最初に当てはまった理由を返す。
    fn check_fire(&self, detected: &[TargetId]) -> Result<TargetId, TorpedoRefusal> {
        let target = self.designated.ok_or(TorpedoRefusal::NoTargetDesignated)?;
        let target = detected
            .iter()
            .copied()
            .find(|&listed| listed == target)
            .ok_or(TorpedoRefusal::TargetNotDetected)?;
        self.torpedo_remaining
            .occupancy()
            .into_present()
            .ok_or(TorpedoRefusal::NoTorpedoRemaining)?;
        reload_state(self.reload)
            .gate()
            .ok_or(TorpedoRefusal::Reloading)?;
        if self.torpedoes.len() < MAX_FLYING_TORPEDOES.get() {
            Ok(target)
        } else {
            Err(TorpedoRefusal::TorpedoLimitReached)
        }
    }

    /// 判定を通った自艦の発射。残りと装填を減らす。
    fn fire_own(&mut self, target: TargetId) -> Vec<Box<dyn WeaponsFact>> {
        self.torpedo_remaining = Count::of_len(self.torpedo_remaining.get() - 1);
        self.fired_own = self.fired_own.increment();
        self.reload = reload_full();
        let torpedo = self.launch(Party::OwnShip, Some(target), self.own_ship);
        vec![boxed(TorpedoFired {
            side: Party::OwnShip,
            target: Some(target),
            torpedo,
        })]
    }

    /// 敵艦からの発射（C-06 → C-08）。残りと装填は数えない。準備の前は要求を捨てる。
    pub fn fire_enemy_torpedo(&mut self, source: LaunchPose) -> Vec<Box<dyn WeaponsFact>> {
        self.prepared_gate().map_or_else(Vec::new, |()| {
            if self.torpedoes.len() < MAX_FLYING_TORPEDOES.get() {
                let torpedo = self.launch(Party::Enemy, None, source);
                vec![boxed(TorpedoFired {
                    side: Party::Enemy,
                    target: None,
                    torpedo,
                })]
            } else {
                vec![boxed(TorpedoRefused {
                    reason: TorpedoRefusal::TorpedoLimitReached,
                    side: Party::Enemy,
                })]
            }
        })
    }

    fn launch(&mut self, side: Party, target: TorpedoTarget, pose: LaunchPose) -> TorpedoId {
        let id = self.next_torpedo;
        self.next_torpedo = next_torpedo_id(id);
        let range = RANGES[side as usize];
        self.torpedoes.push(Torpedo {
            id,
            side,
            target,
            position: pose.position.horizontal(),
            heading: pose.heading,
            launch_heading: pose.heading,
            range_left: range,
            travelled: Distance::from_const(0.0),
            seek: None,
        });
        id
    }

    /// CMD-09。同時に働く数の上限は無い（DE-VW-03 は欠番）。拒否の理由は「残りが無い」だけ。
    pub fn deploy_decoy(&mut self) -> Vec<Box<dyn WeaponsFact>> {
        self.prepared_gate().map_or_else(Vec::new, |()| {
            if self.decoy_remaining.get() != 0 {
                self.deploy_one()
            } else {
                vec![boxed(DecoyRefused {
                    reason: DecoyRefusal::NoDecoyRemaining,
                })]
            }
        })
    }

    /// 残りがある放出。残りを 1 つ減らし、デコイを置く。
    fn deploy_one(&mut self) -> Vec<Box<dyn WeaponsFact>> {
        let id = self.next_decoy;
        self.next_decoy = next_decoy_id(id);
        self.decoy_remaining = DecoyStock::saturating(self.decoy_remaining.get() - 1);
        self.deployed_decoys = self.deployed_decoys.increment();
        self.decoys.push(Decoy {
            id,
            position: self.own_ship.position,
            remaining: DECOY_LIFETIME,
        });
        vec![boxed(DecoyDeployed)]
    }

    // ---- 航走・誘導・命中（2.2.5） -------------------------------------------------------------

    /// 目標の探知は、接触の音源の有無で決める。
    pub fn advance(&mut self, dt: Seconds) -> Vec<Box<dyn WeaponsFact>> {
        self.step(dt, None)
    }

    /// 目標の探知を、C-07 の探知中の一覧で決める。
    pub fn advance_with_detection(
        &mut self,
        dt: Seconds,
        detected: &[TargetId],
    ) -> Vec<Box<dyn WeaponsFact>> {
        self.step(dt, Some(detected))
    }

    fn step(&mut self, dt: Seconds, sensing: Sensing<'_>) -> Vec<Box<dyn WeaponsFact>> {
        self.running_gate()
            .map_or_else(Vec::new, |()| self.run_frame(dt, sensing))
    }

    /// 一時停止していない 1 フレーム。
    fn run_frame(&mut self, dt: Seconds, sensing: Sensing<'_>) -> Vec<Box<dyn WeaponsFact>> {
        let mut events: Vec<Box<dyn WeaponsFact>> = Vec::new();
        let flying = std::mem::take(&mut self.torpedoes);
        for mut torpedo in flying {
            events.extend(self.update_seek_state(&mut torpedo, sensing));
            let aim: Box<dyn GuidanceTarget> = self.aim(&torpedo, sensing);
            self.advance_torpedo(&mut torpedo, aim.as_ref(), dt);
            let (event, still_flying) = self.settle(torpedo, sensing);
            events.extend(event);
            self.torpedoes.extend(still_flying);
        }
        self.reload = reload_after(self.reload, dt);
        for decoy in &mut self.decoys {
            decoy.remaining = minus(decoy.remaining, dt);
        }
        self.decoys.retain(|decoy| decoy.remaining.get() > 0.0);
        events
    }

    /// 自艦の魚雷の目標の探知が変わったときの状態の切り替え。出来事は失ったときの 1 回だけ。
    fn update_seek_state(
        &self,
        torpedo: &mut Torpedo,
        sensing: Sensing<'_>,
    ) -> Option<Box<dyn WeaponsFact>> {
        let id = torpedo.target?;
        let detection: Detection = self.is_detected(id, sensing);
        let newly_lost: Option<()> = detection
            .gate()
            .map_or(Some(()), |()| None)
            .and_then(|()| torpedo.seek.map_or(Some(()), |_| None));
        // 再探知したら誘導をやり直す（U-CM-10 未確定のため仮）。
        let regained: Option<()> = detection.gate().and_then(|()| torpedo.seek.map(|_| ()));
        let last_position: HorizontalPosition = self.contact(id).position;
        newly_lost
            .into_iter()
            .for_each(|()| torpedo.seek = Some(last_position));
        regained.into_iter().for_each(|()| torpedo.seek = None);
        newly_lost.map(|()| {
            boxed(TargetLostHeadingToLastPosition {
                torpedo: torpedo.id,
            })
        })
    }

    fn is_detected(&self, id: TargetId, sensing: Sensing<'_>) -> Detection {
        let listed: Option<()> = sensing.map_or(Some(()), |ids| {
            ids.iter().copied().find(|&listed| listed == id).map(|_| ())
        });
        let present = self.contact(id).source.into_present();
        listed
            .and(present)
            .map_or(Detection::NotDetected, |()| Detection::Detected)
    }

    fn contact(&self, id: TargetId) -> Contact {
        self.contacts
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.default_contact())
    }

    fn default_contact(&self) -> Contact {
        Contact {
            position: offset_ahead(
                self.own_ship.position.horizontal(),
                self.own_ship.heading,
                DEFAULT_CONTACT_AHEAD,
            ),
            noise: DEFAULT_NOISE,
            source: Presence::Present,
        }
    }

    /// 追う先を決める。(1) 探索範囲で雑音が最大かつ目標より大きいデコイ (2) 目標 (3) 直進。
    fn aim(&self, torpedo: &Torpedo, sensing: Sensing<'_>) -> Box<dyn GuidanceTarget> {
        let (target_noise, target_point, detected): (NoiseLevel, HorizontalPosition, Detection) =
            torpedo.target.map_or_else(
                || {
                    (
                        self.own_noise,
                        self.own_ship.position.horizontal(),
                        Detection::Detected,
                    )
                },
                |id| {
                    let contact = self.contact(id);
                    (
                        contact.noise,
                        contact.position,
                        self.is_detected(id, sensing),
                    )
                },
            );
        let louder_decoy = self
            .decoys
            .iter()
            .filter(|decoy| decoy.noise() > target_noise)
            .filter_map(|decoy| inside_gate(torpedo, decoy.position.horizontal()).map(|()| decoy))
            .max_by(|a, b| {
                a.noise()
                    .partial_cmp(&b.noise())
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| {
                        let da = range_to(torpedo.position, a.position.horizontal());
                        let db = range_to(torpedo.position, b.position.horizontal());
                        db.partial_cmp(&da).unwrap_or(Ordering::Equal)
                    })
            });
        louder_decoy.map_or_else(
            || self.aim_at(torpedo, target_point, detected),
            |decoy| {
                guide(DecoyGuidance {
                    id: decoy.id,
                    position: decoy.position.horizontal(),
                })
            },
        )
    }

    /// 探知の結果で追う先を決める。探知を失っていれば最後の位置（または直進）、探知中なら探索範囲の内の目標。
    fn aim_at(
        &self,
        torpedo: &Torpedo,
        target_point: HorizontalPosition,
        detected: Detection,
    ) -> Box<dyn GuidanceTarget> {
        detected.gate().map_or_else(
            || {
                torpedo.seek.map_or_else(
                    || guide(StraightGuidance),
                    |position| guide(LastPositionGuidance { position }),
                )
            },
            |()| {
                inside_gate(torpedo, target_point).map_or_else(
                    || guide(StraightGuidance),
                    |()| self.target_aim(torpedo, target_point),
                )
            },
        )
    }

    /// 目標の種類ごとの追う先（探索範囲の内にあるとき）。
    fn target_aim(&self, torpedo: &Torpedo, point: HorizontalPosition) -> Box<dyn GuidanceTarget> {
        torpedo.target.map_or_else(
            || guide(OwnShipGuidance { position: point }),
            |id| {
                guide(ContactGuidance {
                    id,
                    position: point,
                })
            },
        )
    }

    fn advance_torpedo(&self, torpedo: &mut Torpedo, aim: &dyn GuidanceTarget, dt: Seconds) {
        let steer_to = aim
            .point()
            .filter(|point| range_to(torpedo.position, *point).get() > DISTANCE_EPSILON.get());
        steer_to.into_iter().for_each(|point| {
            torpedo.heading = bearing_to(torpedo.position, point);
        });
        let speed = SPEEDS[torpedo.side as usize];
        let step = (speed.to_mps().get() * dt.get()).min(torpedo.range_left.get());
        let step_m = Distance::saturating(Finite::or_zero(step));
        torpedo.position = offset_ahead(torpedo.position, torpedo.heading, step_m);
        torpedo.travelled =
            Distance::saturating(Finite::or_zero(torpedo.travelled.get() + step_m.get()));
        torpedo.range_left =
            Distance::saturating(Finite::or_zero(torpedo.range_left.get() - step_m.get()));
    }

    /// 1 フレームの終わりに、命中か航走の終了かを決める。残るときは魚雷を返す。
    /// 命中は、フレームの終わりで、航走が安全距離を超えたあとだけ見る。デコイを先にし、
    /// 同じ種類は近い方を当たりにする。命中のとき、当たったデコイは消す。1 発は 1 回しか当たらない。
    /// 命中と航走の終了は、どちらも出来事を 1 つ返す。
    fn settle(
        &mut self,
        torpedo: Torpedo,
        sensing: Sensing<'_>,
    ) -> (Option<Box<dyn WeaponsFact>>, Option<Torpedo>) {
        let safe: Option<()> = if torpedo.travelled.get() > SAFE_TRAVEL.get() {
            Some(())
        } else {
            None
        };
        let decoy: Option<DecoyId> = safe.and_then(|()| self.decoy_hit(&torpedo));
        let hit: Option<Box<dyn WeaponsFact>> = decoy
            .map(|id| {
                self.decoys.retain(|decoy| decoy.id != id);
                self.record_end(torpedo.id);
                boxed(HitDecoy {
                    side: torpedo.side,
                    torpedo: torpedo.id,
                    decoy: id,
                })
            })
            .or_else(|| {
                safe.and_then(|()| self.target_hit(&torpedo, sensing))
                    .inspect(|_| self.record_end(torpedo.id))
            });
        let ended: Option<()> = if torpedo.range_left.get() <= DISTANCE_EPSILON.get() {
            Some(())
        } else {
            None
        };
        let event: Option<Box<dyn WeaponsFact>> = hit.or_else(|| {
            ended.map(|()| {
                self.record_end(torpedo.id);
                boxed(TorpedoEndedWithoutHit {
                    side: torpedo.side,
                    torpedo: torpedo.id,
                })
            })
        });
        let still_flying: Option<Torpedo> = event.as_ref().map_or(Some(torpedo), |_| None);
        (event, still_flying)
    }

    /// 命中したデコイの ID。魚雷の位置から命中の半径の内にある一番近いデコイ。
    fn decoy_hit(&self, torpedo: &Torpedo) -> Option<DecoyId> {
        self.decoys
            .iter()
            .map(|decoy| {
                (
                    decoy.id,
                    range_to(torpedo.position, decoy.position.horizontal()),
                )
            })
            .filter(|(_, distance)| distance.get() <= HIT_RADIUS.get())
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
            .map(|(id, _)| id)
    }

    /// 目標に当たったか。探知中の目標に限る（自艦の魚雷は、自艦に届いたときだけ）。
    fn target_hit(&self, torpedo: &Torpedo, sensing: Sensing<'_>) -> Option<Box<dyn WeaponsFact>> {
        torpedo.target.map_or_else(
            || {
                if range_to(torpedo.position, self.own_ship.position.horizontal()).get()
                    <= HIT_RADIUS.get()
                {
                    Some(boxed(HitOwnShip {
                        side: torpedo.side,
                        torpedo: torpedo.id,
                    }))
                } else {
                    None
                }
            },
            |id| {
                self.is_detected(id, sensing).gate().and_then(|()| {
                    if range_to(torpedo.position, self.contact(id).position).get()
                        <= HIT_RADIUS.get()
                    {
                        Some(boxed(HitContact {
                            side: torpedo.side,
                            torpedo: torpedo.id,
                            target: id,
                        }))
                    } else {
                        None
                    }
                })
            },
        )
    }

    #[cfg(feature = "test-support")]
    fn record_end(&mut self, id: TorpedoId) {
        self.ended_log.push(id);
    }

    #[cfg(not(feature = "test-support"))]
    fn record_end(&mut self, _id: TorpedoId) {}
}

// ---- 幾何 ------------------------------------------------------------------------------------

fn range_to(from: HorizontalPosition, to: HorizontalPosition) -> Distance {
    let east = to.east().get() - from.east().get();
    let north = to.north().get() - from.north().get();
    Distance::saturating(Finite::or_zero(east.hypot(north)))
}

fn bearing_to(from: HorizontalPosition, to: HorizontalPosition) -> Heading {
    let east = to.east().get() - from.east().get();
    let north = to.north().get() - from.north().get();
    Heading::wrap(Finite::or_zero(east.atan2(north).to_degrees()))
}

fn offset_ahead(
    from: HorizontalPosition,
    heading: Heading,
    distance: Distance,
) -> HorizontalPosition {
    let radians = heading.get().to_radians();
    HorizontalPosition::new(
        Finite::or_zero(from.east().get() + radians.sin() * distance.get()),
        Finite::or_zero(from.north().get() + radians.cos() * distance.get()),
    )
}

/// 点が魚雷のシーカーの探索範囲（前方 ±60°、800 m 以内）にあるか。境界は含む。
/// 点が探索範囲の内にあるときだけ `Some`。
fn inside_gate(torpedo: &Torpedo, point: HorizontalPosition) -> Option<()> {
    in_seeker(torpedo, point).gate()
}

fn in_seeker(torpedo: &Torpedo, point: HorizontalPosition) -> Containment {
    let distance = range_to(torpedo.position, point).get();
    if distance > SEEKER_RANGE.get() + DISTANCE_EPSILON.get() {
        return Containment::Outside;
    }
    if distance <= DISTANCE_EPSILON.get() {
        return Containment::Inside;
    }
    let off_axis = torpedo
        .heading
        .delta_to(bearing_to(torpedo.position, point))
        .magnitude();
    if off_axis.get() <= SEEKER_HALF_ANGLE.get() + ANGLE_EPSILON.get() {
        Containment::Inside
    } else {
        Containment::Outside
    }
}

/// C-07 の探知中の一覧から、目標の ID の一覧を作る（照会は C-07 の `tracked_targets`）。
pub fn tracked_target_ids(world: &World) -> Vec<TargetId> {
    crate::sonar::tracked_targets(world)
        .iter()
        .map(|tracked| tracked.id)
        .collect()
}

/// 試験用の音源の実体の型。`Entity` を直接露出させないための別名。
pub type SourceEntity = Entity;
