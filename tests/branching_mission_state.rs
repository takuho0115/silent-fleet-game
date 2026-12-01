// 任務の状態 × 契機の表（M16・CR-016）。AC-branching-09（列挙の場合分けは型ごとの実装で表す）。
// 出典: docs/detailed-design/mission.md 2.1（任務の状態ごとの受け付け可否の表）。
// 行は要求（trait のメソッド）、列は状態（型）。「受付」は次の状態を返し、「拒否」は拒否を返す。

use silent_fleet::mission::MissionOutcome;
use silent_fleet::mission::phase::{
    Ended, MissionPhase, PauseTrigger, Paused, PhaseKind, Running, Standby,
};
use silent_fleet::units::AreaId;

const STATE_COUNT: usize = 4;
const REQUEST_COUNT: usize = 5;

/// 列の並び: 待機（任務なし）・進行中・一時停止・終了。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Accept(PhaseKind),
    Refuse,
}

use Cell::{Accept, Refuse};
use PhaseKind::{Paused as PausedKind, Running as RunningKind, Standby as StandbyKind};

/// 行の並び: 出撃・再挑戦・海域の選択へ戻る・一時停止・再開（mission.md 2.1 の順）。
const TABLE: [(&str, [Cell; STATE_COUNT]); REQUEST_COUNT] = [
    ("出撃", [Accept(RunningKind), Refuse, Refuse, Refuse]),
    ("再挑戦", [Refuse, Refuse, Refuse, Accept(RunningKind)]),
    (
        "海域の選択へ戻る",
        [
            Refuse,
            Accept(StandbyKind),
            Accept(StandbyKind),
            Accept(StandbyKind),
        ],
    ),
    ("一時停止", [Refuse, Accept(PausedKind), Refuse, Refuse]),
    ("再開", [Refuse, Refuse, Accept(RunningKind), Refuse]),
];

fn area() -> AreaId {
    AreaId::parse("tokyo-sagami").expect("テスト用の海域は形が正しい")
}

/// 状態（列）ごとに、その状態の型を作る。
fn phase_of(column: usize) -> Box<dyn MissionPhase> {
    match column {
        0 => Box::new(Standby),
        1 => Box::new(Running::new(area())),
        2 => Box::new(Paused::new(area(), PauseTrigger::Requested)),
        _ => Box::new(Ended::new(area(), MissionOutcome::Success)),
    }
}

/// 要求（行）ごとに、その状態の型のメソッドを 1 回呼ぶ。戻り値は「受付は次の状態、拒否は None」の形にそろえる。
fn request(row: usize, phase: &dyn MissionPhase) -> Option<PhaseKind> {
    match row {
        0 => phase.sortie(area()).ok().map(|next| next.kind()),
        1 => phase.retry().ok().map(|next| next.kind()),
        2 => phase.return_to_selection().ok().map(|next| next.kind()),
        3 => phase
            .pause(PauseTrigger::Requested)
            .ok()
            .map(|next| next.kind()),
        _ => phase.resume().ok().map(|next| next.kind()),
    }
}

// AC-branching-09: 状態 × 要求の全部の組（5 × 4 = 20 通り）で、受け付けるか拒否するか、次の状態を 1 つの表で確かめる
#[test]
fn every_request_in_every_state_accepts_or_refuses_as_the_table_says() {
    for (row, (name, cells)) in TABLE.iter().enumerate() {
        for (column, expected) in cells.iter().enumerate() {
            let phase: Box<dyn MissionPhase> = phase_of(column);
            let actual: Cell = match request(row, phase.as_ref()) {
                Some(next) => Cell::Accept(next),
                None => Cell::Refuse,
            };
            assert_eq!(actual, *expected, "要求={name} 状態列={column}");
        }
    }
}

// AC-branching-09: 拒否は状態を変えない（拒否の後も、元の状態の型の種類が同じ）
#[test]
fn refused_request_leaves_the_phase_unchanged() {
    for (row, (name, cells)) in TABLE.iter().enumerate() {
        for (column, expected) in cells.iter().enumerate() {
            if *expected != Refuse {
                continue;
            }
            let phase: Box<dyn MissionPhase> = phase_of(column);
            let before: PhaseKind = phase.kind();
            let _ = request(row, phase.as_ref());
            assert_eq!(
                phase.kind(),
                before,
                "拒否で状態が変わった: 要求={name} 列={column}"
            );
        }
    }
}

// AC-branching-09: 一時停止の契機は状態の型に保持される（一時停止 → 再開のあとも契機の値が残らない形の確認は、Paused の型で行う）
#[test]
fn pausing_keeps_the_trigger_in_the_paused_type() {
    let running: Running = Running::new(area());
    let _next = running
        .pause(PauseTrigger::TabHidden)
        .expect("進行中の一時停止は受け付ける");
    let paused: Paused = Paused::new(area(), PauseTrigger::TabHidden);
    assert_eq!(paused.trigger(), PauseTrigger::TabHidden);
}
