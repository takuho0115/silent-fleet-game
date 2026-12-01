//! C-12 下令の受付の後半。判定の順 ④状態の確認 ⑤範囲の丸め ⑥要求として渡す、を積まれた順に行う。
//!
//! 出典: `docs/detailed-design/bridge.md` 2.3〜2.5、4.2。C-11 の状態は読むだけで書かない。
//! 同じフレームで先の下令が状態を変えても、後の下令はその新しい状態で判定する（積まれた順に処理するため）。

use bevy::prelude::*;

use crate::bridge::commands::{
    Availability, Command, CommandRejectReason, InputFault, RawCommand, accepts, interpret,
};
use crate::bridge::publisher::Publisher;
use crate::mission::{CoreParts, Emitted, Mission, MissionRequest};
use crate::ocean::OceanEnvironment;
use crate::sonar::request_ping;
use crate::submarine::control::{OrderRanges, StepDirection, TargetItem};
use crate::submarine::{OwnShipEvent, OwnShipOrder, SeaSample, run_orders, sample_ocean};
use crate::units::{Acceptance, Count, Distance, HorizontalPosition, TargetId, VesselId};
use crate::uqc::{MusicAvailability, UqcEvent};
use crate::weapons::WeaponsEvent;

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
    pub rejections: Vec<CommandRejectReason>,
    pub own_ship: Vec<OwnShipEvent>,
    pub weapons: Vec<WeaponsEvent>,
    pub uqc: Vec<UqcEvent>,
    pub mission: Emitted,
}

fn mission_request(command: &Command) -> Option<MissionRequest> {
    match command {
        Command::Sortie(area) => Some(MissionRequest::Sortie(area.clone())),
        Command::Retry => Some(MissionRequest::Retry),
        Command::ReturnToSelection => Some(MissionRequest::ReturnToSelection),
        Command::Pause(trigger) => Some(MissionRequest::Pause(*trigger)),
        Command::Resume => Some(MissionRequest::Resume),
        _ => None,
    }
}

fn step(item: TargetItem, direction: StepDirection) -> OwnShipOrder {
    OwnShipOrder::Step { item, direction }
}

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
    for raw in commands {
        let command: Command = match interpret(&raw) {
            Ok(command) => command,
            Err(reason) => {
                reject(reason, mission, publisher, &mut out);
                continue;
            }
        };
        if accepts(command.group(), mission.state()) == Acceptance::Refused {
            reject(
                CommandRejectReason::MissionStateMismatch,
                mission,
                publisher,
                &mut out,
            );
            continue;
        }
        forward(command, world, mission, parts, publisher, context, &mut out);
    }
    out
}

fn reject(
    reason: CommandRejectReason,
    mission: &Mission,
    publisher: &mut Publisher,
    out: &mut Dispatched,
) {
    publisher.on_command_rejected(&reason, mission.elapsed());
    out.rejections.push(reason);
}

fn forward(
    command: Command,
    world: &mut World,
    mission: &mut Mission,
    parts: &mut CoreParts,
    publisher: &mut Publisher,
    context: &DispatchContext<'_>,
    out: &mut Dispatched,
) {
    if let Some(request) = mission_request(&command) {
        bump(&mut out.tally.mission);
        let emitted: Emitted = mission.apply_requests(world, parts, vec![request]);
        // C-11 の拒否（DE-12、DE-13）は無線ログにも通知にも出さない（2.4）。
        publisher.on_mission(&emitted);
        out.mission.extend(emitted);
        return;
    }
    let elapsed = mission.elapsed();
    let order: Option<OwnShipOrder> = match command {
        Command::Heading(raw) => {
            let (value, adjustment) = OrderRanges::heading(raw);
            Some(OwnShipOrder::Heading(value, adjustment))
        }
        Command::Depth(raw) => {
            let (value, adjustment) = OrderRanges::depth(raw);
            Some(OwnShipOrder::Depth(value, adjustment))
        }
        Command::Speed(raw) => {
            let (value, adjustment) = OrderRanges::speed(raw);
            Some(OwnShipOrder::Speed(value, adjustment))
        }
        Command::Adjust { item, direction } => Some(step(item.target_item(), direction)),
        Command::Silent(switch) => {
            bump(&mut out.tally.silent);
            Some(OwnShipOrder::Silent(switch))
        }
        _ => None,
    };
    if let Some(order) = order {
        bump(&mut out.tally.own_ship);
        let events: Vec<OwnShipEvent> = run_orders(world, vec![order], context.sea);
        publisher.on_own_ship(&events, elapsed);
        out.own_ship.extend(events);
        return;
    }
    match command {
        Command::Ping => {
            bump(&mut out.tally.sonar);
            request_ping(world);
        }
        Command::DesignateTarget(target) => {
            bump(&mut out.tally.weapons);
            let event: WeaponsEvent = parts.weapons.designate_target(target, context.detected);
            publish_weapons(event, elapsed, publisher, out);
        }
        Command::FireTorpedo => {
            bump(&mut out.tally.weapons);
            let event: WeaponsEvent = parts.weapons.fire_torpedo(context.detected);
            publish_weapons(event, elapsed, publisher, out);
        }
        Command::DeployDecoy => {
            bump(&mut out.tally.weapons);
            let event: WeaponsEvent = parts.weapons.deploy_decoy();
            publish_weapons(event, elapsed, publisher, out);
        }
        Command::StartBroadcast => {
            bump(&mut out.tally.uqc);
            let event: UqcEvent = parts.uqc.start_broadcast(context.receivers);
            publisher.on_uqc(std::slice::from_ref(&event), elapsed);
            out.uqc.push(event);
        }
        Command::BroadcastAsset(availability) => {
            bump(&mut out.tally.uqc);
            let music: MusicAvailability = match availability {
                Availability::Available => MusicAvailability::Available,
                Availability::Unavailable => MusicAvailability::Unavailable,
            };
            let _ = parts.uqc.set_music_availability(music);
        }
        Command::InputFault(fault) => {
            // 受け付けた下令欄の不備は、コアが拒否にして報告を出させる（DE-03）。
            let reason: CommandRejectReason = match fault {
                InputFault::AllBlank => CommandRejectReason::InputBlank,
                InputFault::NotNumeric { items } => CommandRejectReason::InputNotNumeric { items },
            };
            reject(reason, mission, publisher, out);
        }
        Command::Heading(_)
        | Command::Depth(_)
        | Command::Speed(_)
        | Command::Adjust { .. }
        | Command::Silent(_)
        | Command::Sortie(_)
        | Command::Retry
        | Command::ReturnToSelection
        | Command::Pause(_)
        | Command::Resume => {}
    }
}

fn publish_weapons(
    event: WeaponsEvent,
    elapsed: crate::mission::MissionElapsed,
    publisher: &mut Publisher,
    out: &mut Dispatched,
) {
    publisher.on_weapons(std::slice::from_ref(&event), elapsed);
    out.weapons.push(event);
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
    if world.contains_resource::<OceanEnvironment>() {
        world.resource_scope(|world: &mut World, ocean: Mut<OceanEnvironment>| {
            let sea = |at: HorizontalPosition| sample_ocean(&ocean, at);
            let context: DispatchContext<'_> = DispatchContext {
                detected,
                receivers,
                sea: &sea,
            };
            dispatch(commands, world, mission, parts, publisher, &context)
        })
    } else {
        let sea = |_: HorizontalPosition| SeaSample::default();
        let context: DispatchContext<'_> = DispatchContext {
            detected,
            receivers,
            sea: &sea,
        };
        dispatch(commands, world, mission, parts, publisher, &context)
    }
}
