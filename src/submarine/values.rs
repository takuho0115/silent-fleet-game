//! C-05 が出す出来事と、受け付ける要求の型（OS-EV-01〜07、OS-REQ-01〜05）。
//! 場合ごとの型と、読む側の受け手の trait で表す（BR-05）。既定の実装は置かない。
//! 出典: `docs/detailed-design/ownship.md` 2.2、2.3、3.2。

use std::fmt::Debug;

use bevy::prelude::Entity;

use super::control::{
    ContactSpeed, CrossingDirection, DepthOrder, HoldCause, NavigationMode, RangeAdjustment,
    SilentSwitch, SpeedOrder, StepDirection, TargetItem,
};
use crate::units::{Depth, Heading, Speed};

/// C-05 の出来事を読む受け手。場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
/// 使わない場合は空の実装を書く（場合を足すと、全部の受け手が実装するまでコンパイルが止まる）。
pub trait OwnShipReceiver {
    fn heading_target_updated(&mut self, event: &HeadingTargetUpdated);
    fn depth_target_updated(&mut self, event: &DepthTargetUpdated);
    fn speed_target_updated(&mut self, event: &SpeedTargetUpdated);
    fn silent_speed_limited(&mut self, event: &SilentSpeedLimited);
    fn depth_target_held(&mut self, event: &DepthTargetHeld);
    fn mode_changed(&mut self, event: &ModeChanged);
    fn heading_arrived(&mut self, event: &HeadingArrived);
    fn depth_arrived(&mut self, event: &DepthArrived);
    fn speed_arrived(&mut self, event: &SpeedArrived);
    fn thermocline_crossed(&mut self, event: &ThermoclineCrossed);
    fn contacted(&mut self, event: &Contacted);
}

/// C-05 の出来事の共通の型。出した順に 1 つの `Vec<Box<dyn OwnShipFact>>` に溜める。
pub trait OwnShipFact: Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver);
}

/// 針路の目標が変わった（OS-EV-01 の針路）。`current` は変える前ではなく、今の針路。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadingTargetUpdated {
    pub new_target: Heading,
    pub current: Heading,
    pub adjustment: RangeAdjustment,
}

/// 深度の目標が変わった（OS-EV-01 の深度）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthTargetUpdated {
    pub new_target: Depth,
    pub current: Depth,
    pub adjustment: RangeAdjustment,
}

/// 速力の目標が変わった（OS-EV-01 の速力）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedTargetUpdated {
    pub new_target: SpeedOrder,
    pub current: SpeedOrder,
    pub adjustment: RangeAdjustment,
}

/// 静粛航行の上限で、命令された速力を抑えた（OS-EV-02）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SilentSpeedLimited {
    pub requested: SpeedOrder,
    pub limit: Speed,
}

/// 海底・氷盤の制限で、命令された深度を留めた（OS-EV-03）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthTargetHeld {
    pub requested: DepthOrder,
    pub held: Depth,
    pub cause: HoldCause,
}

/// 航行モードが変わった（OS-EV-04）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModeChanged {
    pub mode: NavigationMode,
}

/// 針路の到達（OS-EV-05）。1 回の下令につき 1 回。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadingArrived {
    pub heading: Heading,
}

/// 深度の到達（OS-EV-05）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthArrived {
    pub depth: Depth,
}

/// 速力の到達（OS-EV-05）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedArrived {
    pub speed: SpeedOrder,
}

/// サーモクラインを通過した（OS-EV-06）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermoclineCrossed {
    pub direction: CrossingDirection,
}

/// 接触が始まった（OS-EV-07）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contacted {
    pub other: Entity,
    pub speed: ContactSpeed,
}

impl OwnShipFact for HeadingTargetUpdated {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.heading_target_updated(self);
    }
}

impl OwnShipFact for DepthTargetUpdated {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.depth_target_updated(self);
    }
}

impl OwnShipFact for SpeedTargetUpdated {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.speed_target_updated(self);
    }
}

impl OwnShipFact for SilentSpeedLimited {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.silent_speed_limited(self);
    }
}

impl OwnShipFact for DepthTargetHeld {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.depth_target_held(self);
    }
}

impl OwnShipFact for ModeChanged {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.mode_changed(self);
    }
}

impl OwnShipFact for HeadingArrived {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.heading_arrived(self);
    }
}

impl OwnShipFact for DepthArrived {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.depth_arrived(self);
    }
}

impl OwnShipFact for SpeedArrived {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.speed_arrived(self);
    }
}

impl OwnShipFact for ThermoclineCrossed {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.thermocline_crossed(self);
    }
}

impl OwnShipFact for Contacted {
    fn deliver(&self, receiver: &mut dyn OwnShipReceiver) {
        receiver.contacted(self);
    }
}

/// 出来事の並びから、接触の相手だけを出した順に集める受け手。
#[derive(Debug, Default)]
pub struct ContactedOthers {
    others: Vec<Entity>,
}

impl ContactedOthers {
    pub fn of(facts: &[Box<dyn OwnShipFact>]) -> Vec<Entity> {
        let mut collector: ContactedOthers = ContactedOthers::default();
        facts.iter().for_each(|fact| fact.deliver(&mut collector));
        collector.others
    }
}

impl OwnShipReceiver for ContactedOthers {
    fn heading_target_updated(&mut self, _event: &HeadingTargetUpdated) {}
    fn depth_target_updated(&mut self, _event: &DepthTargetUpdated) {}
    fn speed_target_updated(&mut self, _event: &SpeedTargetUpdated) {}
    fn silent_speed_limited(&mut self, _event: &SilentSpeedLimited) {}
    fn depth_target_held(&mut self, _event: &DepthTargetHeld) {}
    fn mode_changed(&mut self, _event: &ModeChanged) {}
    fn heading_arrived(&mut self, _event: &HeadingArrived) {}
    fn depth_arrived(&mut self, _event: &DepthArrived) {}
    fn speed_arrived(&mut self, _event: &SpeedArrived) {}
    fn thermocline_crossed(&mut self, _event: &ThermoclineCrossed) {}
    fn contacted(&mut self, event: &Contacted) {
        self.others.push(event.other);
    }
}

/// 出来事の並びから、航行モードが変わった先を出した順に集める受け手。
#[derive(Debug, Default)]
pub struct ModesChanged {
    modes: Vec<NavigationMode>,
}

impl ModesChanged {
    pub fn of(facts: &[Box<dyn OwnShipFact>]) -> Vec<NavigationMode> {
        let mut collector: ModesChanged = ModesChanged::default();
        facts.iter().for_each(|fact| fact.deliver(&mut collector));
        collector.modes
    }
}

impl OwnShipReceiver for ModesChanged {
    fn heading_target_updated(&mut self, _event: &HeadingTargetUpdated) {}
    fn depth_target_updated(&mut self, _event: &DepthTargetUpdated) {}
    fn speed_target_updated(&mut self, _event: &SpeedTargetUpdated) {}
    fn silent_speed_limited(&mut self, _event: &SilentSpeedLimited) {}
    fn depth_target_held(&mut self, _event: &DepthTargetHeld) {}
    fn mode_changed(&mut self, event: &ModeChanged) {
        self.modes.push(event.mode);
    }
    fn heading_arrived(&mut self, _event: &HeadingArrived) {}
    fn depth_arrived(&mut self, _event: &DepthArrived) {}
    fn speed_arrived(&mut self, _event: &SpeedArrived) {}
    fn thermocline_crossed(&mut self, _event: &ThermoclineCrossed) {}
    fn contacted(&mut self, _event: &Contacted) {}
}

// ---- 要求 ----

/// 要求を読む受け手。受け付ける要求の場合ごとにメソッドを 1 つ持つ。既定の実装は置かない。
pub trait OrderReceiver {
    fn set_heading(&mut self, order: &SetHeading);
    fn set_depth(&mut self, order: &SetDepth);
    fn set_speed(&mut self, order: &SetSpeed);
    fn step_target(&mut self, order: &StepTarget);
    fn switch_silent(&mut self, order: &SwitchSilent);
}

/// 受け付ける要求（OS-REQ-01〜05）の共通の型。送るのは C-12 だけで、値は C-12 が丸めた後のもの。
pub trait OwnShipOrder: Debug + Send + Sync {
    fn deliver(&self, receiver: &mut dyn OrderReceiver);
}

/// 針路の下令（OS-REQ-01）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetHeading {
    pub heading: Heading,
    pub adjustment: RangeAdjustment,
}

/// 深度の下令（OS-REQ-02）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetDepth {
    pub requested: DepthOrder,
    pub adjustment: RangeAdjustment,
}

/// 速力の下令（OS-REQ-03）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetSpeed {
    pub speed: SpeedOrder,
    pub adjustment: RangeAdjustment,
}

/// 目標の増減（OS-REQ-04）。項目ごとの幅は `control` が決める。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepTarget {
    pub item: TargetItem,
    pub direction: StepDirection,
}

/// 静粛航行の開始・解除（OS-REQ-05）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwitchSilent {
    pub switch: SilentSwitch,
}

impl OwnShipOrder for SetHeading {
    fn deliver(&self, receiver: &mut dyn OrderReceiver) {
        receiver.set_heading(self);
    }
}

impl OwnShipOrder for SetDepth {
    fn deliver(&self, receiver: &mut dyn OrderReceiver) {
        receiver.set_depth(self);
    }
}

impl OwnShipOrder for SetSpeed {
    fn deliver(&self, receiver: &mut dyn OrderReceiver) {
        receiver.set_speed(self);
    }
}

impl OwnShipOrder for StepTarget {
    fn deliver(&self, receiver: &mut dyn OrderReceiver) {
        receiver.step_target(self);
    }
}

impl OwnShipOrder for SwitchSilent {
    fn deliver(&self, receiver: &mut dyn OrderReceiver) {
        receiver.switch_silent(self);
    }
}
