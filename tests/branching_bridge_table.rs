// 指示の種類 17 個 × 任務の状態 4 つの全部の組（S-6・CR-016 の完了条件）。AC-branching-09・AC-branching-02。
// SR-018: 進行中だけの下令は、任務なし・一時停止・終了で拒否される（MissionStateMismatch）。
// 出典: docs/detailed-design/bridge.md 2.5（CMD-01〜10・16 は進行中だけ、CMD-11〜15 は C-11 が判定、CMD-17 はどの状態でも）と
//       mission.md 2.1（出撃・再挑戦・海域の選択へ戻る・一時停止・再開の表）。
//
// 既存の Harness の口だけを使う。振る舞いの表なので、変更の前のコードでも通るはず（通らなければ、表か記録のどちらかが間違っている）。

use silent_fleet::bridge::Harness;
use silent_fleet::bridge::commands::{RejectKind, Rejection};
use silent_fleet::mission::PhaseKind;
use silent_fleet::units::WireJson;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Standby,
    Running,
    Paused,
    Ended,
}

const START_ORDER: [Start; 4] = [Start::Standby, Start::Running, Start::Paused, Start::Ended];

/// 列の並び（START_ORDER と同じ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    /// 任務の状態の確認より前に、ブリッジが拒否する（DE-14 の MissionStateMismatch）。
    BridgeRefuses,
    /// ブリッジは通す。受け付けるかどうかは任務（C-11）が決める。
    /// 次の状態は mission.md 2.1 の表で決まる（decide_mission_next）。
    LeaveToMission,
    /// 受け付ける（MissionStateMismatch が出ない）。
    Accept,
}

use Cell::{Accept, BridgeRefuses, LeaveToMission};

struct Row {
    name: &'static str,
    raw: &'static str,
    cells: [Cell; 4],
}

const ROWS: [Row; 17] = [
    Row {
        name: "CMD-01 heading",
        raw: r#"{"kind": "heading", "value": 90}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-02 depth",
        raw: r#"{"kind": "depth", "value": 100}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-03 speed",
        raw: r#"{"kind": "speed", "value": 5}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-04 adjust",
        raw: r#"{"kind": "adjust", "item": "heading", "direction": "increase"}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-05 silent",
        raw: r#"{"kind": "silent", "enabled": true}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-06 ping",
        raw: r#"{"kind": "ping"}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-07 designate_target",
        raw: r#"{"kind": "designate_target", "targetId": 1}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-08 fire_torpedo",
        raw: r#"{"kind": "fire_torpedo"}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-09 deploy_decoy",
        raw: r#"{"kind": "deploy_decoy"}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-10 start_broadcast",
        raw: r#"{"kind": "start_broadcast"}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-11 sortie",
        raw: r#"{"kind": "sortie", "areaId": "tokyo-sagami"}"#,
        cells: [
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
        ],
    },
    Row {
        name: "CMD-12 retry",
        raw: r#"{"kind": "retry"}"#,
        cells: [
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
        ],
    },
    Row {
        name: "CMD-13 return_to_selection",
        raw: r#"{"kind": "return_to_selection"}"#,
        cells: [
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
        ],
    },
    Row {
        name: "CMD-14 pause",
        raw: r#"{"kind": "pause", "trigger": "requested"}"#,
        cells: [
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
        ],
    },
    Row {
        name: "CMD-15 resume",
        raw: r#"{"kind": "resume"}"#,
        cells: [
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
            LeaveToMission,
        ],
    },
    Row {
        name: "CMD-16 input_fault",
        raw: r#"{"kind": "input_fault", "fault": "all_blank", "items": []}"#,
        cells: [BridgeRefuses, Accept, BridgeRefuses, BridgeRefuses],
    },
    Row {
        name: "CMD-17 broadcast_asset",
        raw: r#"{"kind": "broadcast_asset", "available": true}"#,
        cells: [Accept, Accept, Accept, Accept],
    },
];

fn harness_in(start: Start) -> Harness {
    match start {
        Start::Standby => Harness::standby(),
        Start::Running => Harness::running(),
        Start::Paused => Harness::paused_with_sink(),
        Start::Ended => Harness::ended_with_sink(),
    }
}

/// C-11 の表（mission.md 2.1）から、任務の状態が次にどうなるかを読む。None は変わらない（拒否）。
fn expected_mission_after(raw: &str, before: PhaseKind) -> Option<&'static str> {
    let is_running = before == PhaseKind::Running;
    let is_paused = before == PhaseKind::Paused;
    let is_ended = before == PhaseKind::Ended;
    let is_standby = before == PhaseKind::Standby;
    if raw.contains(r#""sortie""#) && is_standby {
        return Some("running");
    }
    if raw.contains(r#""retry""#) && is_ended {
        return Some("running");
    }
    if raw.contains(r#""return_to_selection""#) && (is_running || is_paused || is_ended) {
        return Some("standby");
    }
    if raw.contains(r#""pause""#) && is_running {
        return Some("paused");
    }
    if raw.contains(r#""resume""#) && is_paused {
        return Some("running");
    }
    None
}

fn state_name(state: PhaseKind) -> &'static str {
    match state {
        PhaseKind::Standby => "standby",
        PhaseKind::Running => "running",
        PhaseKind::Paused => "paused",
        PhaseKind::Ended => "ended",
    }
}

/// 任務の状態の種類（待機は「任務なし」）。
fn kind_of(h: &Harness) -> PhaseKind {
    h.mission_state()
        .map_or(PhaseKind::Standby, |phase| phase.kind())
}

// AC-branching-09 SR-018: 指示の種類 17 個 × 状態 4 つの全部の組で、ブリッジの拒否と任務の受付を確かめる（S-6）
#[test]
fn every_command_in_every_mission_state_is_accepted_or_refused_as_the_table_says() {
    for row in ROWS.iter() {
        for (column, start) in START_ORDER.iter().enumerate() {
            let mut h: Harness = harness_in(*start);
            let before: PhaseKind = kind_of(&h);
            h.send_command(WireJson::new(row.raw.to_owned()));
            h.drain();
            let rejections = h.rejections();
            let mismatch: bool =
                rejections.contains(&Rejection::new(RejectKind::MissionStateMismatch));
            match row.cells[column] {
                BridgeRefuses => {
                    assert!(mismatch, "{} が {:?} で拒否されていない", row.name, start)
                }
                Accept => assert!(!mismatch, "{} が {:?} で拒否された", row.name, start),
                LeaveToMission => {
                    // 任務の拒否は、どの理由で返しても、状態は変えないことだけを見る
                    let expected: Option<&'static str> = expected_mission_after(row.raw, before);
                    let after: PhaseKind = kind_of(&h);
                    match expected {
                        Some(to) => assert_eq!(state_name(after), to, "{} {:?}", row.name, start),
                        None => assert_eq!(
                            state_name(after),
                            state_name(before),
                            "{} {:?}",
                            row.name,
                            start
                        ),
                    }
                }
            }
        }
    }
}
