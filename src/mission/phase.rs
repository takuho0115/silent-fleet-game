//! C-11 任務の状態の型（BR-04、CR-016）。
//!
//! 状態ごとに型を 1 つ作り、要求（出撃・再挑戦・海域の選択へ戻る・一時停止・再開）を trait のメソッド 1 つずつで表す。
//! 受け付けるときは次の状態の型を返し、拒否するときは `Refusal` を返す。表（mission.md 2.1、状態 × 要求の 20 組）は
//! 各型のメソッドの中に書く。trait に既定の実装は置かない（要求か状態を足したときに、実装し忘れをコンパイルで止めるため）。

use std::fmt::Debug;

use crate::units::AreaId;

pub use super::{MissionOutcome, PauseTrigger};

/// 要求を拒否した（状態に合わない）ことを表す。拒否の理由（DE-13）への対応は呼び出し側で 1 か所に書く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal;

/// 状態の種類。宣言順は表の列の順（待機・進行中・一時停止・終了）。外側の層が名前を引くときの添字に使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseKind {
    Standby,
    Running,
    Paused,
    Ended,
}

impl PhaseKind {
    /// 待機のときだけ `Some`。
    pub fn is_standby(self) -> Option<()> {
        [Some(()), None, None, None][self as usize]
    }

    /// 進行中のときだけ `Some`。
    pub fn is_in_progress(self) -> Option<()> {
        [None, Some(()), None, None][self as usize]
    }

    /// 任務がある（進行中・一時停止・終了）のとき `Some`。待機だけが `None`。
    pub fn has_mission(self) -> Option<()> {
        [None, Some(()), Some(()), Some(())][self as usize]
    }

    /// 進行中と一時停止のとき `Some`（海域の中で任務が続いている状態）。
    pub fn is_active(self) -> Option<()> {
        [None, Some(()), Some(()), None][self as usize]
    }
}

/// 任務の状態の trait。持ち主（`Mission`）は `Box<dyn MissionPhase>` で持つ。
///
/// 要求のメソッドは、受け付けるときは次の状態の型を `Ok` で返し、拒否するときは `refuse()` を返す。
pub trait MissionPhase: Debug + Send + Sync {
    fn kind(&self) -> PhaseKind;

    /// 海域。待機のときは「なし」。
    fn area(&self) -> Option<&AreaId>;

    /// 終了のときの結果。それ以外は「なし」。
    fn outcome(&self) -> Option<MissionOutcome>;

    fn sortie(&self, area: AreaId) -> Result<Box<dyn MissionPhase>, Refusal>;

    fn retry(&self) -> Result<Box<dyn MissionPhase>, Refusal>;

    fn return_to_selection(&self) -> Result<Box<dyn MissionPhase>, Refusal>;

    fn pause(&self, trigger: PauseTrigger) -> Result<Box<dyn MissionPhase>, Refusal>;

    fn resume(&self) -> Result<Box<dyn MissionPhase>, Refusal>;
}

/// 拒否の中身。各状態の型はこれを呼ぶ 1 行だけを書く。
fn refuse() -> Result<Box<dyn MissionPhase>, Refusal> {
    Err(Refusal)
}

/// 任務が無い状態（待機）。値を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Standby;

impl MissionPhase for Standby {
    fn kind(&self) -> PhaseKind {
        PhaseKind::Standby
    }

    fn area(&self) -> Option<&AreaId> {
        None
    }

    fn outcome(&self) -> Option<MissionOutcome> {
        None
    }

    fn sortie(&self, area: AreaId) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Running::new(area)))
    }

    fn retry(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn return_to_selection(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn pause(&self, _trigger: PauseTrigger) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn resume(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }
}

/// 進行中。海域を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    area: AreaId,
}

impl Running {
    pub fn new(area: AreaId) -> Running {
        Running { area }
    }
}

impl MissionPhase for Running {
    fn kind(&self) -> PhaseKind {
        PhaseKind::Running
    }

    fn area(&self) -> Option<&AreaId> {
        Some(&self.area)
    }

    fn outcome(&self) -> Option<MissionOutcome> {
        None
    }

    fn sortie(&self, _area: AreaId) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn retry(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn return_to_selection(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Standby))
    }

    fn pause(&self, trigger: PauseTrigger) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Paused::new(self.area.clone(), trigger)))
    }

    fn resume(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }
}

/// 一時停止。海域と、止めた契機を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paused {
    area: AreaId,
    trigger: PauseTrigger,
}

impl Paused {
    pub fn new(area: AreaId, trigger: PauseTrigger) -> Paused {
        Paused { area, trigger }
    }

    pub fn trigger(&self) -> PauseTrigger {
        self.trigger
    }
}

impl MissionPhase for Paused {
    fn kind(&self) -> PhaseKind {
        PhaseKind::Paused
    }

    fn area(&self) -> Option<&AreaId> {
        Some(&self.area)
    }

    fn outcome(&self) -> Option<MissionOutcome> {
        None
    }

    fn sortie(&self, _area: AreaId) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn retry(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn return_to_selection(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Standby))
    }

    fn pause(&self, _trigger: PauseTrigger) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn resume(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Running::new(self.area.clone())))
    }
}

/// 終了。海域と結果を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    area: AreaId,
    outcome: MissionOutcome,
}

impl Ended {
    pub fn new(area: AreaId, outcome: MissionOutcome) -> Ended {
        Ended { area, outcome }
    }
}

impl MissionPhase for Ended {
    fn kind(&self) -> PhaseKind {
        PhaseKind::Ended
    }

    fn area(&self) -> Option<&AreaId> {
        Some(&self.area)
    }

    fn outcome(&self) -> Option<MissionOutcome> {
        Some(self.outcome)
    }

    fn sortie(&self, _area: AreaId) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn retry(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Running::new(self.area.clone())))
    }

    fn return_to_selection(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        Ok(Box::new(Standby))
    }

    fn pause(&self, _trigger: PauseTrigger) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }

    fn resume(&self) -> Result<Box<dyn MissionPhase>, Refusal> {
        refuse()
    }
}
