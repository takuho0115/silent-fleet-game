//! C-12 下令の受付の後半。判定の順 ④状態の確認 ⑤範囲の丸め ⑥要求として渡す、を積まれた順に行う。
//!
//! 出典: `docs/detailed-design/bridge.md` 2.3〜2.5、4.2。C-11 の状態は読むだけで書かない。
//! 同じフレームで先の下令が状態を変えても、後の下令はその新しい状態で判定する（積まれた順に処理するため）。

use bevy::prelude::*;

use crate::bridge::commands::{
    AdjustCommand, BroadcastAssetCommand, DeployDecoyCommand, DepthCommand, DesignateTargetCommand,
    FireTorpedoCommand, HeadingCommand, InputFaultCommand, InstructionReceiver, PauseCommand,
    PingCommand, RawCommand, Reading, RejectKind, Rejection, ResumeCommand, RetryCommand,
    ReturnToSelectionCommand, SilentCommand, SortieCommand, SpeedCommand, StartBroadcastCommand,
    accepts, interpret,
};
use crate::bridge::publisher::Publisher;
use crate::mission::{
    CoreParts, Emitted, Mission, MissionRequest, PauseRequest, ResumeRequest, RetryRequest,
    ReturnToSelectionRequest, SortieRequest,
};
use crate::ocean::OceanEnvironment;
use crate::sonar::request_ping;
use crate::submarine::control::{OrderRanges, StepDirection, TargetItem};
use crate::submarine::{
    OwnShipFact, OwnShipOrder, SeaSample, SetDepth, SetHeading, SetSpeed, StepTarget, SwitchSilent,
    run_orders, sample_ocean,
};
use crate::units::{Acceptance, Count, Distance, Gate, HorizontalPosition, TargetId, VesselId};
use crate::uqc::{MusicAvailability, UqcFact};
use crate::weapons::WeaponsFact;

/// 渡す先ごとに、要求として渡した件数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForwardTally {
    pub own_ship: Count,
    pub silent: Count,
    pub sonar: Count,
    pub weapons: Count,
    pub uqc: Count,
    pub mission: Count,
}

impl Default for ForwardTally {
    fn default() -> ForwardTally {
        let none: Count = Count::of_len(0);
        ForwardTally {
            own_ship: none,
            silent: none,
            sonar: none,
            weapons: none,
            uqc: none,
            mission: none,
        }
    }
}

/// 件数を 1 つ増やす。
fn bump(count: &mut Count) {
    *count = count.increment();
}

/// 呼ぶ側が用意する、下令を渡すときの前提。
pub struct DispatchContext<'a> {
    /// C-07 の探知中の目標の ID。魚雷の目標の指定と発射の判定に使う。
    pub detected: &'a [TargetId],
    /// 放送の受け手（C-06）と自艦からの距離。
    pub receivers: &'a [(VesselId, Distance)],
    /// 位置から C-03 の値を引く関数。
    pub sea: &'a dyn Fn(HorizontalPosition) -> SeaSample,
}

/// 下令を渡した結果。通知の元になる出来事は `Publisher` へ出し済みで、同じフレームの C-10 の集計に使うために返す。
#[derive(Debug, Default)]
pub struct Dispatched {
    pub tally: ForwardTally,
    pub rejections: Vec<Rejection>,
    pub own_ship: Vec<Box<dyn OwnShipFact>>,
    pub weapons: Vec<Box<dyn WeaponsFact>>,
    pub uqc: Vec<Box<dyn UqcFact>>,
    pub mission: Emitted,
}

fn step(item: TargetItem, direction: StepDirection) -> Box<dyn OwnShipOrder> {
    Box::new(StepTarget { item, direction })
}

/// 放送の曲の有無から、UQC へ渡す値へ（宣言順: 使える・使えない）。
const MUSIC_BY_AVAILABILITY: [MusicAvailability; 2] =
    [MusicAvailability::Available, MusicAvailability::Unavailable];

/// 下令を積まれた順にすべて処理する。時間を進める処理より前に呼ぶ（RL-08）。
pub fn dispatch(
    commands: Vec<RawCommand>,
    world: &mut World,
    mission: &mut Mission,
    parts: &mut CoreParts,
    publisher: &mut Publisher,
    context: &DispatchContext<'_>,
) -> Dispatched {
    let mut out: Dispatched = Dispatched::default();
    {
        let mut receiving: Receiving<'_, '_> = Receiving {
            world,
            mission,
            parts,
            publisher,
            context,
            out: &mut out,
        };
        for raw in commands {
            let _ = interpret(raw)
                .map_err(|rejection| receiving.reject(rejection))
                .map(|reading| receiving.admit(reading));
        }
    }
    out
}

/// 受付の結果を Option にする（受け付けたときだけ `Some`）。`Acceptance` の宣言順（受付・拒否）に合わせる。
fn admitted(acceptance: Acceptance) -> Option<()> {
    acceptance.gate()
}

/// 1 回の処理の中で渡し先を持つ受け手。指示の種類ごとに、渡すメソッドを 1 つずつ持つ。
struct Receiving<'a, 'c> {
    world: &'a mut World,
    mission: &'a mut Mission,
    parts: &'a mut CoreParts,
    publisher: &'a mut Publisher,
    context: &'a DispatchContext<'c>,
    out: &'a mut Dispatched,
}

impl Receiving<'_, '_> {
    /// 受け付けない指示は任務の状態が合わない拒否にし、受け付ける指示は種類の型が渡す（2.5）。
    fn admit(&mut self, reading: Reading) {
        let Reading { group, instruction } = reading;
        let verdict: Result<(), Rejection> = admitted(accepts(group, self.mission.kind()))
            .ok_or(Rejection::new(RejectKind::MissionStateMismatch));
        let _ = verdict
            .map(|()| instruction.deliver(self))
            .map_err(|rejection| self.reject(rejection));
    }

    fn reject(&mut self, rejection: Rejection) {
        self.publisher
            .on_command_rejected(&rejection, self.mission.elapsed());
        self.out.rejections.push(rejection);
    }

    /// 任務の要求として渡す。
    fn mission_request(&mut self, request: Box<dyn MissionRequest>) {
        bump(&mut self.out.tally.mission);
        let emitted: Emitted = self
            .mission
            .apply_requests(self.world, self.parts, vec![request]);
        // C-11 の拒否（DE-12、DE-13）は無線ログにも通知にも出さない（2.4）。
        self.publisher.on_mission(&emitted);
        self.out.mission.extend(emitted);
    }

    /// 自艦の操作として渡す。
    fn own_ship_order(&mut self, order: Box<dyn OwnShipOrder>) {
        bump(&mut self.out.tally.own_ship);
        let elapsed = self.mission.elapsed();
        let events: Vec<Box<dyn OwnShipFact>> =
            run_orders(self.world, vec![order], self.context.sea);
        self.publisher.on_own_ship(&events, elapsed);
        self.out.own_ship.extend(events);
    }

    fn publish_weapons(&mut self, events: Vec<Box<dyn WeaponsFact>>) {
        let elapsed = self.mission.elapsed();
        self.publisher.on_weapons(&events, elapsed);
        self.out.weapons.extend(events);
    }
}

impl InstructionReceiver for Receiving<'_, '_> {
    fn heading(&mut self, command: &HeadingCommand) {
        let (value, adjustment) = OrderRanges::heading(command.0);
        self.own_ship_order(Box::new(SetHeading {
            heading: value,
            adjustment,
        }));
    }

    fn depth(&mut self, command: &DepthCommand) {
        let (value, adjustment) = OrderRanges::depth(command.0);
        self.own_ship_order(Box::new(SetDepth {
            requested: value,
            adjustment,
        }));
    }

    fn speed(&mut self, command: &SpeedCommand) {
        let (value, adjustment) = OrderRanges::speed(command.0);
        self.own_ship_order(Box::new(SetSpeed {
            speed: value,
            adjustment,
        }));
    }

    fn adjust(&mut self, command: &AdjustCommand) {
        self.own_ship_order(step(command.item.target_item(), command.direction));
    }

    fn silent(&mut self, command: &SilentCommand) {
        bump(&mut self.out.tally.silent);
        self.own_ship_order(Box::new(SwitchSilent { switch: command.0 }));
    }

    fn ping(&mut self, _: &PingCommand) {
        bump(&mut self.out.tally.sonar);
        request_ping(self.world);
    }

    fn designate_target(&mut self, command: &DesignateTargetCommand) {
        bump(&mut self.out.tally.weapons);
        let events: Vec<Box<dyn WeaponsFact>> = self
            .parts
            .weapons
            .designate_target(command.0, self.context.detected);
        self.publish_weapons(events);
    }

    fn fire_torpedo(&mut self, _: &FireTorpedoCommand) {
        bump(&mut self.out.tally.weapons);
        let events: Vec<Box<dyn WeaponsFact>> =
            self.parts.weapons.fire_torpedo(self.context.detected);
        self.publish_weapons(events);
    }

    fn deploy_decoy(&mut self, _: &DeployDecoyCommand) {
        bump(&mut self.out.tally.weapons);
        let events: Vec<Box<dyn WeaponsFact>> = self.parts.weapons.deploy_decoy();
        self.publish_weapons(events);
    }

    fn start_broadcast(&mut self, _: &StartBroadcastCommand) {
        bump(&mut self.out.tally.uqc);
        let elapsed = self.mission.elapsed();
        let events: Vec<Box<dyn UqcFact>> = self.parts.uqc.start_broadcast(self.context.receivers);
        self.publisher.on_uqc(&events, elapsed);
        self.out.uqc.extend(events);
    }

    fn sortie(&mut self, command: &SortieCommand) {
        self.mission_request(Box::new(SortieRequest(command.0.clone())));
    }

    fn retry(&mut self, _: &RetryCommand) {
        self.mission_request(Box::new(RetryRequest));
    }

    fn return_to_selection(&mut self, _: &ReturnToSelectionCommand) {
        self.mission_request(Box::new(ReturnToSelectionRequest));
    }

    fn pause(&mut self, command: &PauseCommand) {
        self.mission_request(Box::new(PauseRequest(command.0)));
    }

    fn resume(&mut self, _: &ResumeCommand) {
        self.mission_request(Box::new(ResumeRequest));
    }

    fn input_fault(&mut self, command: &InputFaultCommand) {
        // 受け付けた下令欄の不備は、コアが拒否にして報告を出させる（DE-03）。
        self.reject(command.rejection());
    }

    fn broadcast_asset(&mut self, command: &BroadcastAssetCommand) {
        bump(&mut self.out.tally.uqc);
        let _ = self
            .parts
            .uqc
            .set_music_availability(MUSIC_BY_AVAILABILITY[command.0 as usize]);
    }
}

/// 海洋環境があればそこから、無ければ値を引けないものとして、下令を渡す。
pub fn dispatch_with_world_sea(
    commands: Vec<RawCommand>,
    world: &mut World,
    mission: &mut Mission,
    parts: &mut CoreParts,
    publisher: &mut Publisher,
    detected: &[TargetId],
    receivers: &[(VesselId, Distance)],
) -> Dispatched {
    // 下令は一度だけ渡す。海洋環境の資源が取れたときは、その中で渡し、取れなければ下の既定の海で渡す。
    let mut pending: Option<Vec<RawCommand>> = Some(commands);
    let with_ocean: Option<Dispatched> =
        world.try_resource_scope(|world: &mut World, ocean: Mut<OceanEnvironment>| {
            let sea = |at: HorizontalPosition| sample_ocean(&ocean, at);
            let context: DispatchContext<'_> = DispatchContext {
                detected,
                receivers,
                sea: &sea,
            };
            let taken: Vec<RawCommand> = pending.take().unwrap_or_default();
            dispatch(taken, world, mission, parts, publisher, &context)
        });
    with_ocean.unwrap_or_else(|| {
        let sea = |_: HorizontalPosition| SeaSample::default();
        let context: DispatchContext<'_> = DispatchContext {
            detected,
            receivers,
            sea: &sea,
        };
        let taken: Vec<RawCommand> = pending.take().unwrap_or_default();
        dispatch(taken, world, mission, parts, publisher, &context)
    })
}
