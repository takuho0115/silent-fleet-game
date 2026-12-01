//! C-08 の値の型・列挙・出来事。出典: `docs/detailed-design/vessels-weapons.md` 2.2、3.2。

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

/// 魚雷の目標。敵の魚雷は自艦を狙い、探知した目標の ID を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorpedoTarget {
    Contact(TargetId),
    OwnShip,
}

impl PartialEq<TargetId> for TorpedoTarget {
    // primitive-ok: 外部の API の型（std の PartialEq::eq の戻り値）
    fn eq(&self, other: &TargetId) -> bool {
        matches!(self, TorpedoTarget::Contact(id) if id == other)
    }
}

/// 命中で当たった実体。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitEntity {
    Decoy(DecoyId),
    Contact(TargetId),
    OwnShip,
}

/// 魚雷が追っている先。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GuidanceTarget {
    Decoy(DecoyId),
    Contact(TargetId),
    OwnShip,
    LastPosition(HorizontalPosition),
    /// 探索範囲に何も無く、直前の針路で直進する。
    Straight,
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

/// C-08 が出す出来事。`NoEvent` は「要求を捨てた」（準備の前・発射する実体が無い）ことを表す。
#[derive(Debug, Clone, PartialEq)]
pub enum WeaponsEvent {
    NoEvent,
    TargetDesignated {
        target: TargetId,
    },
    TargetDesignationRefused {
        reason: TargetDesignationRefusal,
    },
    TorpedoFired {
        side: Party,
        target: TorpedoTarget,
        torpedo: TorpedoId,
    },
    TorpedoRefused {
        reason: TorpedoRefusal,
        side: Party,
    },
    Hit {
        hit: HitEntity,
        side: Party,
        torpedo: TorpedoId,
    },
    TorpedoEndedWithoutHit {
        side: Party,
        torpedo: TorpedoId,
    },
    TargetLostHeadingToLastPosition {
        torpedo: TorpedoId,
    },
    DecoyDeployed,
    DecoyRefused {
        reason: DecoyRefusal,
    },
}
