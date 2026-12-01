//! C-08 の値の型・列挙・出来事。出典: `docs/detailed-design/vessels-weapons.md` 2.2、3.2。
//!
//! 出来事は場合ごとの型と、読む側の受け手の trait で表す（BR-05）。受け手の trait に既定の実装は置かない。
//! 値を持つ分岐（目標の有無・探知の有無・追う先の点の有無）は、Option と値の表で表す。

use std::fmt::Debug;

use crate::units::{
    Count, DecoyId, Finite, HorizontalPosition, Party, ReloadRemaining, ReloadState, Seconds,
    TargetId, TorpedoId,
};

/// 装填の時間。
pub const RELOAD_TIME: Seconds = Seconds::from_const(10.0);

/// 時間の比較の許容差。f32 の足し引きで 10.0 - 9.9 - 0.1 が 0 にならないため、この値以下は 0 と見なす。
pub const TIME_EPSILON: Seconds = Seconds::from_const(1e-4);

/// 残り時間から経過を引く。許容差以下は 0 にする。
pub(crate) fn minus(remaining: Seconds, elapsed: Seconds) -> Seconds {
    let left = remaining.saturating_sub(elapsed);
    if left.get() <= TIME_EPSILON.get() {
        Seconds::from_const(0.0)
    } else {
        left
    }
}

/// 装填の残りを空にする（装填していない）。
pub(crate) fn reload_empty() -> ReloadRemaining {
    ReloadRemaining::saturating(Seconds::from_const(0.0))
}

/// 装填の残りを満たす（発射直後）。
pub(crate) fn reload_full() -> ReloadRemaining {
    ReloadRemaining::saturating(RELOAD_TIME)
}

/// 装填の残りから経過を引く。
pub(crate) fn reload_after(reload: ReloadRemaining, elapsed: Seconds) -> ReloadRemaining {
    let remaining = Seconds::saturating(Finite::or_zero(reload.get()));
    ReloadRemaining::saturating(minus(remaining, elapsed))
}

/// 装填の状態。許容差以下の残りは装填済みとする。
pub(crate) fn reload_state(reload: ReloadRemaining) -> ReloadState {
    if reload.get() <= TIME_EPSILON.get() {
        ReloadState::Ready
    } else {
        ReloadState::Reloading
    }
}

/// 搭載数（魚雷とデコイ）の満載の件数。
pub(crate) fn full_loadout() -> Count {
    Count::of_len(usize::from(crate::units::LOADOUT))
}

/// 次に振る魚雷の ID。上限では同じ ID を返す。
pub(crate) fn next_torpedo_id(id: TorpedoId) -> TorpedoId {
    TorpedoId::new(id.get().saturating_add(1)).unwrap_or(id)
}

/// 次に振るデコイの ID。上限では同じ ID を返す。
pub(crate) fn next_decoy_id(id: DecoyId) -> DecoyId {
    DecoyId::new(id.get().saturating_add(1)).unwrap_or(id)
}

/// 魚雷の目標の ID。`None` は敵の魚雷が自艦を狙うこと（探知した目標の ID を持たない）。
pub type TorpedoTarget = Option<TargetId>;

/// 魚雷が追う先の受け手。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
pub trait GuidanceReceiver {
    fn decoy(&mut self, id: DecoyId);
    fn contact(&mut self, id: TargetId);
    fn own_ship(&mut self);
    fn last_position(&mut self, position: HorizontalPosition);
    fn straight(&mut self);
}

/// 魚雷が追っている先。追う先の点（直進のときは無い）を持つ。
pub trait GuidanceTarget: Debug + Send + Sync {
    /// 追う先の点。直進のときは `None`。
    fn point(&self) -> Option<HorizontalPosition>;
    fn deliver(&self, receiver: &mut dyn GuidanceReceiver);
}

/// 探索範囲で雑音が最大かつ目標より大きいデコイを追う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecoyGuidance {
    pub id: DecoyId,
    pub position: HorizontalPosition,
}

/// 探索範囲の内の目標を追う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactGuidance {
    pub id: TargetId,
    pub position: HorizontalPosition,
}

/// 敵の魚雷が自艦を追う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnShipGuidance {
    pub position: HorizontalPosition,
}

/// 探知を失い、最後に探知した位置へ向かう。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LastPositionGuidance {
    pub position: HorizontalPosition,
}

/// 探索範囲に何も無く、直前の針路で直進する。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StraightGuidance;

impl GuidanceTarget for DecoyGuidance {
    fn point(&self) -> Option<HorizontalPosition> {
        Some(self.position)
    }

    fn deliver(&self, receiver: &mut dyn GuidanceReceiver) {
        receiver.decoy(self.id);
    }
}

impl GuidanceTarget for ContactGuidance {
    fn point(&self) -> Option<HorizontalPosition> {
        Some(self.position)
    }

    fn deliver(&self, receiver: &mut dyn GuidanceReceiver) {
        receiver.contact(self.id);
    }
}

impl GuidanceTarget for OwnShipGuidance {
    fn point(&self) -> Option<HorizontalPosition> {
        Some(self.position)
    }

    fn deliver(&self, receiver: &mut dyn GuidanceReceiver) {
        receiver.own_ship();
    }
}

impl GuidanceTarget for LastPositionGuidance {
    fn point(&self) -> Option<HorizontalPosition> {
        Some(self.position)
    }

    fn deliver(&self, receiver: &mut dyn GuidanceReceiver) {
        receiver.last_position(self.position);
    }
}

impl GuidanceTarget for StraightGuidance {
    fn point(&self) -> Option<HorizontalPosition> {
        None
    }

    fn deliver(&self, receiver: &mut dyn GuidanceReceiver) {
        receiver.straight();
    }
}

/// 追う先を箱に入れる（`Box<dyn GuidanceTarget>` の作り方を 1 か所にする）。
pub(crate) fn guide<G: GuidanceTarget + 'static>(target: G) -> Box<dyn GuidanceTarget> {
    Box::new(target)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetDesignationRefusal {
    TargetNotDetected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorpedoRefusal {
    NoTargetDesignated,
    TargetNotDetected,
    NoTorpedoRemaining,
    Reloading,
    TorpedoLimitReached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecoyRefusal {
    NoDecoyRemaining,
}

/// C-08 の出来事を読む受け手。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
/// 使わない場合は空の実装を書く（場合を足すと、全部の受け手が実装するまでコンパイルが止まる）。
pub trait WeaponsReceiver {
    fn target_designated(&mut self, event: &TargetDesignated);
    fn target_designation_refused(&mut self, event: &TargetDesignationRefused);
    fn torpedo_fired(&mut self, event: &TorpedoFired);
    fn torpedo_refused(&mut self, event: &TorpedoRefused);
    fn hit_decoy(&mut self, event: &HitDecoy);
    fn hit_contact(&mut self, event: &HitContact);
    fn hit_own_ship(&mut self, event: &HitOwnShip);
    fn torpedo_ended_without_hit(&mut self, event: &TorpedoEndedWithoutHit);
    fn target_lost_heading_to_last_position(&mut self, event: &TargetLostHeadingToLastPosition);
    fn decoy_deployed(&mut self, event: &DecoyDeployed);
    fn decoy_refused(&mut self, event: &DecoyRefused);
}

/// C-08 の出来事の共通の型。出した順に 1 つの `Vec<Box<dyn WeaponsFact>>` に溜める。
/// 「何も起きなかった」は出来事を出さない（空の並び）。
pub trait WeaponsFact: Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver);
}

/// 目標を指定した（CMD-07）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetDesignated {
    pub target: TargetId,
}

/// 目標を指定できない（CMD-07）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetDesignationRefused {
    pub reason: TargetDesignationRefusal,
}

/// 魚雷を発射した（自艦・敵艦）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TorpedoFired {
    pub side: Party,
    pub target: TorpedoTarget,
    pub torpedo: TorpedoId,
}

/// 発射できない（CMD-08・敵艦の発射）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TorpedoRefused {
    pub reason: TorpedoRefusal,
    pub side: Party,
}

/// 魚雷がデコイに命中した。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitDecoy {
    pub side: Party,
    pub torpedo: TorpedoId,
    pub decoy: DecoyId,
}

/// 魚雷が探知中の目標に命中した。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitContact {
    pub side: Party,
    pub torpedo: TorpedoId,
    pub target: TargetId,
}

/// 魚雷が自艦に命中した。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitOwnShip {
    pub side: Party,
    pub torpedo: TorpedoId,
}

/// 目標に届かずに航走を終えた。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TorpedoEndedWithoutHit {
    pub side: Party,
    pub torpedo: TorpedoId,
}

/// 目標の探知を失い、最後に探知した位置へ向かう（自艦の魚雷のみ）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetLostHeadingToLastPosition {
    pub torpedo: TorpedoId,
}

/// デコイを放出した。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecoyDeployed;

/// 放出できない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecoyRefused {
    pub reason: DecoyRefusal,
}

impl WeaponsFact for TargetDesignated {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.target_designated(self);
    }
}

impl WeaponsFact for TargetDesignationRefused {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.target_designation_refused(self);
    }
}

impl WeaponsFact for TorpedoFired {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.torpedo_fired(self);
    }
}

impl WeaponsFact for TorpedoRefused {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.torpedo_refused(self);
    }
}

impl WeaponsFact for HitDecoy {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.hit_decoy(self);
    }
}

impl WeaponsFact for HitContact {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.hit_contact(self);
    }
}

impl WeaponsFact for HitOwnShip {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.hit_own_ship(self);
    }
}

impl WeaponsFact for TorpedoEndedWithoutHit {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.torpedo_ended_without_hit(self);
    }
}

impl WeaponsFact for TargetLostHeadingToLastPosition {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.target_lost_heading_to_last_position(self);
    }
}

impl WeaponsFact for DecoyDeployed {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.decoy_deployed(self);
    }
}

impl WeaponsFact for DecoyRefused {
    fn deliver(&self, receiver: &mut dyn WeaponsReceiver) {
        receiver.decoy_refused(self);
    }
}

/// 出来事を箱に入れる（`Box<dyn WeaponsFact>` の作り方を 1 か所にする）。
pub(crate) fn boxed<F: WeaponsFact + 'static>(fact: F) -> Box<dyn WeaponsFact> {
    Box::new(fact)
}
