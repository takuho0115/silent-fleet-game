//! C-08 の値の型・列挙・出来事。出典: `docs/detailed-design/vessels-weapons.md` 2.2、3.2。

use crate::units::{DecoyId, Distance, Finite, HorizontalPosition, OutOfBounds, Seconds, TargetId, TorpedoId};

/// 搭載数（魚雷・デコイとも）。
pub const LOADOUT: u8 = 4; // primitive-ok: 型定義に TorpedoStock の型が無い

/// 装填の時間（秒）。
pub const RELOAD_SECONDS: f32 = 10.0; // primitive-ok: 型定義に ReloadRemaining の型が無い

/// 時間の比較の許容差（秒）。f32 の足し引きで 10.0 - 9.9 - 0.1 が 0 にならないため、この値以下は 0 と見なす。
pub const TIME_EPSILON: f32 = 1e-4; // primitive-ok: 型定義に時間の許容差の型が無い

/// 魚雷の残り。0 以上 4 以下。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TorpedoStock(u8); // primitive-ok: 型定義に TorpedoStock の型が無い

impl TorpedoStock {
    pub fn new(raw: u8) -> Result<TorpedoStock, OutOfBounds> { // primitive-ok: 生成関数の入力
        if raw <= LOADOUT { Ok(TorpedoStock(raw)) } else { Err(OutOfBounds) }
    }

    /// 搭載数の上限へ丸める。
    pub fn saturating(raw: u8) -> TorpedoStock { // primitive-ok: 生成関数の入力
        TorpedoStock(raw.min(LOADOUT))
    }

    pub fn get(self) -> u8 { // primitive-ok: 型定義に TorpedoStock の型が無い
        self.0
    }
}

/// デコイの残り。0 以上 4 以下。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DecoyStock(u8); // primitive-ok: 型定義に DecoyStock の型が無い

impl DecoyStock {
    pub fn new(raw: u8) -> Result<DecoyStock, OutOfBounds> { // primitive-ok: 生成関数の入力
        if raw <= LOADOUT { Ok(DecoyStock(raw)) } else { Err(OutOfBounds) }
    }

    pub fn get(self) -> u8 { // primitive-ok: 型定義に DecoyStock の型が無い
        self.0
    }
}

/// 装填の残り時間。0 以上 10 秒以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct ReloadRemaining(Seconds);

impl ReloadRemaining {
    pub fn new(raw: Seconds) -> Result<ReloadRemaining, OutOfBounds> {
        if raw.get() <= RELOAD_SECONDS { Ok(ReloadRemaining(raw)) } else { Err(OutOfBounds) }
    }

    pub fn empty() -> ReloadRemaining {
        ReloadRemaining(seconds_of(0.0))
    }

    pub fn full() -> ReloadRemaining {
        ReloadRemaining(seconds_of(RELOAD_SECONDS))
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に ReloadRemaining の型が無い
        self.0.get()
    }

    pub fn is_empty(self) -> bool { // primitive-ok: 真偽の判定結果
        self.0.get() <= TIME_EPSILON
    }

    pub fn after(self, dt: Seconds) -> ReloadRemaining {
        ReloadRemaining(minus(self.0, dt))
    }
}

/// 有限でない値は 0 にする。
pub(crate) fn finite_or_zero(raw: f32) -> Finite { // primitive-ok: 生成関数への橋渡し
    Finite::new(raw).unwrap_or_else(|_| Finite::new(0.0).expect("0 は有限"))
}

/// 負の値は 0 にする。
pub(crate) fn seconds_of(raw: f32) -> Seconds { // primitive-ok: 生成関数への橋渡し
    Seconds::new(finite_or_zero(raw.max(0.0))).expect("0 以上に丸めた")
}

/// 負の値は 0 にする。
pub(crate) fn distance_of(raw: f32) -> Distance { // primitive-ok: 生成関数への橋渡し
    Distance::new(finite_or_zero(raw.max(0.0))).expect("0 以上に丸めた")
}

/// 残り時間から経過を引く。許容差以下は 0 にする。
pub(crate) fn minus(remaining: Seconds, elapsed: Seconds) -> Seconds {
    let left = remaining.get() - elapsed.get();
    seconds_of(if left <= TIME_EPSILON { 0.0 } else { left })
}

/// 魚雷を発射した側。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorpedoSide {
    OwnShip,
    Enemy,
}

/// 魚雷の目標。敵の魚雷は自艦を狙い、探知した目標の ID を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorpedoTarget {
    Contact(TargetId),
    OwnShip,
}

impl PartialEq<TargetId> for TorpedoTarget {
    fn eq(&self, other: &TargetId) -> bool { // primitive-ok: 真偽の判定結果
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

impl HitEntity {
    pub fn is_decoy(&self) -> bool { // primitive-ok: 真偽の判定結果
        matches!(self, HitEntity::Decoy(_))
    }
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

impl GuidanceTarget {
    pub fn is_decoy(&self) -> bool { // primitive-ok: 真偽の判定結果
        matches!(self, GuidanceTarget::Decoy(_))
    }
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
    DecoyLimitReached,
}

/// C-08 が出す出来事。`NoEvent` は「要求を捨てた」（準備の前・発射する実体が無い）ことを表す。
#[derive(Debug, Clone, PartialEq)]
pub enum WeaponsEvent {
    NoEvent,
    TargetDesignated { target: TargetId },
    TargetDesignationRefused { reason: TargetDesignationRefusal },
    TorpedoFired { side: TorpedoSide, target: TorpedoTarget, torpedo: TorpedoId },
    TorpedoRefused { reason: TorpedoRefusal, side: TorpedoSide },
    Hit { hit: HitEntity, side: TorpedoSide, torpedo: TorpedoId },
    TorpedoEndedWithoutHit { side: TorpedoSide, torpedo: TorpedoId },
    TargetLostHeadingToLastPosition { torpedo: TorpedoId },
    DecoyDeployed,
    DecoyRefused { reason: DecoyRefusal },
}

impl WeaponsEvent {
    pub fn is_none(&self) -> bool { // primitive-ok: 真偽の判定結果
        matches!(self, WeaponsEvent::NoEvent)
    }
}
