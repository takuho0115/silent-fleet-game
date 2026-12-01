// 受け手の trait（M15・M18、BR-05）。AC-branching-09（場合分けは型ごとの実装で表す）と AC-branching-01。
// 受け手ごとに、全部の場合を 1 回ずつ渡し、反応する場合と反応しない場合が元の match の枝と同じことを確かめる。
// 空の実装と中身のある実装の取り違えは、コンパイルでは止まらないため、このテストで止める。
//
// 期待する値の出典:
//   (1) 元の match の枝。下の表は、変更の前のコードの次の箇所から写した（行は 2026-12 時点）。
//       crew.rs 719-733 from_own_ship / 759-773 from_sonar / 776-821 from_weapons / 824-839 from_uqc、
//       publisher.rs 153 on_own_ship / 170-182 on_detections / 188-194 on_sonar / 206-222 on_weapons / 235-253 on_uqc / 277-310 on_mission、
//       situation/mod.rs 297-343 count_tactics。
//   (2) 通知と報告を作る受け手（crew・publisher）は、出してよい事実の一覧（basic-design 1.8）。
//       元の枝が `_ => {}` で捨てていた場合を、書き換えた後に中身を書いても、出してよいかの確認にならない（S-8）。
//       そのため `Out::Nothing` の行は、(1) の枝が捨てている場合と、(2) で出してはいけない事実（探知していない相手の位置など）の両方に当たる。
//
// 使い方:
//   1. `deliver` が、場合ごとの型を作り、本物の受け手（crew・publisher・situation）に渡す。結果は出力の通知・報告・状態から `Out` にそろえる。
//      Sequence が無くなったので、並びの中の 1 件ずつを渡す。空の並びは何も出さない（旧「Sequence 自体」の行）。
//   2. 受け手ごとの表を 1 行ずつ引き、`Out` が一致することを確かめる。
//   3. 受け手の trait に場合を足したら、表に 1 行足さないと `every_case_of_every_receiver_has_a_row` が落ちる。

use bevy::prelude::{Entity, World};
use silent_fleet::acoustics::{
    DetectionFact, SourceDetected, SourceEnteredBaffle, SourceLeftBaffle, SourceLost, SourceMasked,
    SourceUnmasked,
};
use silent_fleet::bridge::crew::{SonarCrew, UqcCrew, WeaponsCrew, from_own_ship_batch};
use silent_fleet::bridge::events::CrewNotice;
use silent_fleet::bridge::{Notification, Publisher};
use silent_fleet::mission::{
    Emitted, MissionElapsed, MissionFact, MissionOutcome, MissionRejectReason, MissionRejected,
    MissionResult, MissionStateChanged, PhaseKind, RequestKind, TransitionCause,
};
use silent_fleet::situation::{
    EnemyShip, FrameFacts, LevelChanged, Situation, SituationReceiver, TacticFirstUsed, TacticKind,
    TacticSet,
};
use silent_fleet::sonar::{
    EchoReturned, EstimateUpdated, PingEmitted, RearIlluminationJudged, SonarFact, TargetAcquired,
    TargetKind, TargetLost, TorpedoInbound,
};
use silent_fleet::submarine::control::{
    CrossingDirection, HoldCause, NavigationMode, RangeAdjustment,
};
use silent_fleet::submarine::{
    Contacted, DepthArrived, DepthTargetHeld, DepthTargetUpdated, HeadingArrived,
    HeadingTargetUpdated, ModeChanged, OwnShip, OwnShipFact, SilentSpeedLimited, SpeedArrived,
    SpeedTargetUpdated, ThermoclineCrossed,
};
use silent_fleet::units::{
    AreaId, Bearing, ContactSpeed, Count, DecoyId, Depth, DepthOrder, Distance, Finite, Heading,
    Party, Speed, SpeedOrder, TargetId, TorpedoId, VesselId,
};
use silent_fleet::uqc::{
    BroadcastEnded, BroadcastRefusal, BroadcastRefused, BroadcastStarted, NoEnemyInRange,
    ReachedEnemy, UqcFact,
};
use silent_fleet::weapons::values::{DecoyRefusal, TargetDesignationRefusal, TorpedoRefusal};
use silent_fleet::weapons::{
    DecoyDeployed, DecoyRefused, HitContact, HitDecoy, HitOwnShip, TargetDesignated,
    TargetDesignationRefused, TargetLostHeadingToLastPosition, TorpedoEndedWithoutHit,
    TorpedoFired, TorpedoRefused, WeaponsFact,
};

/// 受け手が 1 つの場合を受けたときの結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Out {
    /// 何も出さない・何も変えない（元のコードの `_ => {}`・`None`）。
    Nothing,
    /// 報告（クルーの無線ログ）を 1 件以上出す。
    Report,
    /// 通知（NTF）を出す。
    Notice,
    /// 報告と通知の両方を出す。
    ReportAndNotice,
    /// 内部の状態だけを変える（戦術の初使用の記録、探知の集合など）。
    State,
}

use Out::{Nothing, Notice, Report, ReportAndNotice, State};

struct Row {
    /// 場合の名前。出来事の型・場合・（必要なら）条件。
    case: &'static str,
    out: Out,
}

const fn row(case: &'static str, out: Out) -> Row {
    Row { case, out }
}

/// crew::from_own_ship（C-05 の出来事 → 報告）。
const CREW_OWN_SHIP: &[Row] = &[
    row("TargetUpdated 針路", Report),
    row("TargetUpdated 深度", Report),
    row("TargetUpdated 速力", Report),
    row("SilentSpeedLimited", Report),
    row("DepthTargetHeld 要求が深度の下令", Report),
    row("ModeChanged", Report),
    row("Arrived 針路", Report),
    row("Arrived 深度", Report),
    row("Arrived 速力 下令が速力", Report),
    row("ThermoclineCrossed UpToDown", Report),
    row("ThermoclineCrossed DownToUp", Report),
    row("Contacted", Nothing),
];

/// crew::from_sonar（C-07 の出来事 → 報告）。7 場合とも報告を出す。
const CREW_SONAR: &[Row] = &[
    row("TargetAcquired", Report),
    row("TargetLost", Report),
    row("TorpedoInbound", Report),
    row("EstimateUpdated", Report),
    row("PingEmitted", Report),
    row("EchoReturned", Report),
    row("RearIlluminationJudged", Report),
];

/// crew::from_weapons（C-08 の出来事 → 報告）。装填中・同時の上限・敵艦の発射・デコイへの命中は報告が無い（設計 3.4）。
const CREW_WEAPONS: &[Row] = &[
    row("NoEvent", Nothing),
    row("TargetDesignated", Report),
    row("TargetDesignationRefused TargetNotDetected", Report),
    row("TorpedoFired 自艦", Report),
    row("TorpedoFired 敵艦", Nothing),
    row("TorpedoRefused 敵艦 NoTargetDesignated", Nothing),
    row("TorpedoRefused 敵艦 TargetNotDetected", Nothing),
    row("TorpedoRefused 敵艦 NoTorpedoRemaining", Nothing),
    row("TorpedoRefused 敵艦 Reloading", Nothing),
    row("TorpedoRefused 敵艦 TorpedoLimitReached", Nothing),
    row("TorpedoRefused 自艦 NoTargetDesignated", Report),
    row("TorpedoRefused 自艦 TargetNotDetected", Report),
    row("TorpedoRefused 自艦 NoTorpedoRemaining", Report),
    row("TorpedoRefused 自艦 Reloading", Nothing),
    row("TorpedoRefused 自艦 TorpedoLimitReached", Nothing),
    row("Hit 自艦の魚雷 × 探知中の相手", Report),
    row("Hit 自艦の魚雷 × デコイ", Nothing),
    row("Hit 自艦の魚雷 × 自艦", Nothing),
    row("Hit 敵艦の魚雷 × 探知中の相手", Nothing),
    row("Hit 敵艦の魚雷 × デコイ", Nothing),
    row("Hit 敵艦の魚雷 × 自艦", Nothing),
    row("TorpedoEndedWithoutHit 自艦", Report),
    row("TorpedoEndedWithoutHit 敵艦", Nothing),
    row("TargetLostHeadingToLastPosition", Report),
    row("DecoyDeployed", Report),
    row("DecoyRefused NoDecoyRemaining", Report),
];

/// crew::from_uqc（C-09 の出来事 → 報告）。空の並びは報告を出さない。
const CREW_UQC: &[Row] = &[
    row("BroadcastStarted", Report),
    row("BroadcastRefused MusicUnavailable", Report),
    row("BroadcastRefused AlreadyBroadcasting", Nothing),
    row("NoEnemyInRange", Report),
    row("空の並び", Nothing),
    row("ReachedEnemy", Nothing),
    row("BroadcastEnded", Nothing),
];

/// publisher の on_own_ship。報告は crew 側（上の CREW_OWN_SHIP）で、ここは通知だけ。
const PUBLISHER_OWN_SHIP: &[Row] = &[
    row("ModeChanged", Notice),
    row("TargetUpdated", Nothing),
    row("SilentSpeedLimited", Nothing),
    row("DepthTargetHeld", Nothing),
    row("Arrived", Nothing),
    row("ThermoclineCrossed", Nothing),
    row("Contacted", Nothing),
];

/// publisher の on_detections。聞き手が敵艦で音源が自艦の組だけを報告にする。
const PUBLISHER_DETECTIONS: &[Row] = &[
    row("SourceDetected 敵艦が自艦を聞く", Report),
    row("SourceDetected 組が違う", Nothing),
    row("SourceEnteredBaffle 敵艦が自艦を聞く", Report),
    row("SourceEnteredBaffle 組が違う", Nothing),
    row("SourceMasked", Nothing),
    row("SourceLost", Nothing),
];

/// publisher の on_sonar。通知は Ping だけで、報告は CREW_SONAR。
const PUBLISHER_SONAR: &[Row] = &[
    row("PingEmitted", ReportAndNotice),
    row("EchoReturned", ReportAndNotice),
    row("TargetAcquired", Report),
    row("TargetLost", Report),
    row("TorpedoInbound", Report),
    row("EstimateUpdated", Report),
    row("RearIlluminationJudged", Report),
];

/// publisher の on_weapons の通知（WeaponNotice）。報告は CREW_WEAPONS。
/// 注意: `Hit { hit: OwnShip, .. }` は side を問わず OwnShipHit にする（敵艦の魚雷が自艦に当たった場合も通知になる）。
const PUBLISHER_WEAPONS_NOTICE: &[Row] = &[
    row("TorpedoFired 自艦", ReportAndNotice),
    row("TorpedoFired 敵艦", Nothing),
    row("DecoyDeployed", ReportAndNotice),
    row("Hit 自艦の魚雷 × 探知中の相手", ReportAndNotice),
    row("Hit 自艦の魚雷 × デコイ", Nothing),
    row("Hit 自艦の魚雷 × 自艦", Notice),
    row("Hit 敵艦の魚雷 × 探知中の相手", Nothing),
    row("Hit 敵艦の魚雷 × デコイ", Nothing),
    row("Hit 敵艦の魚雷 × 自艦", Notice),
    row("TargetDesignated", Report),
    row("TorpedoEndedWithoutHit 自艦", Report),
    row("NoEvent", Nothing),
];

/// publisher の on_uqc の通知（BroadcastNotice）。`ReachedEnemy` は最初の 1 回だけ通知にする。
const PUBLISHER_UQC_NOTICE: &[Row] = &[
    row("BroadcastStarted", ReportAndNotice),
    row("ReachedEnemy 最初", Notice),
    row("ReachedEnemy 2 回目以降", Nothing),
    row("BroadcastEnded", Notice),
    row("BroadcastRefused", Report),
    row("NoEnemyInRange", Report),
    row("空の並び", Nothing),
];

/// publisher の on_mission。結果（ResultFixed）を状態（StateChanged）より先に出す順序は、別のテスト（tests/mission.rs）が守る。
const PUBLISHER_MISSION: &[Row] = &[
    row("StateChanged 出撃・再挑戦", Notice),
    row("StateChanged 海域の選択へ戻る（遷移先が無い）", Notice),
    row("StateChanged それ以外", Notice),
    row("ResultFixed", Notice),
    row("Rejected", Nothing),
];

/// situation の count_tactics。戦術が初めて使われたときだけ出来事にする。
const SITUATION_TACTICS: &[Row] = &[
    row("OwnShip ModeChanged Silent", State),
    row("OwnShip ModeChanged Silent 以外", Nothing),
    row("OwnShip ThermoclineCrossed", State),
    row("OwnShip その他", Nothing),
    row(
        "Detection SourceEnteredBaffle 自艦が音源・敵艦が聞き手",
        State,
    ),
    row("Detection SourceMasked 自艦が音源・敵艦が聞き手", State),
    row("Detection 上の 2 つで組が違う", Nothing),
    row("Detection その他", Nothing),
    row("Weapons DecoyDeployed", State),
    row("Weapons その他", Nothing),
    row("Sonar RearIlluminationJudged", State),
    row("Sonar その他", Nothing),
    row("Uqc ReachedEnemy（並びの 2 件目も見る）", State),
    row("Uqc その他", Nothing),
];

/// 受け手と、その表。全部の受け手を 1 か所に並べる。
const RECEIVERS: &[(&str, &[Row])] = &[
    ("crew::from_own_ship", CREW_OWN_SHIP),
    ("crew::from_sonar", CREW_SONAR),
    ("crew::from_weapons", CREW_WEAPONS),
    ("crew::from_uqc", CREW_UQC),
    ("publisher::on_own_ship", PUBLISHER_OWN_SHIP),
    ("publisher::on_detections", PUBLISHER_DETECTIONS),
    ("publisher::on_sonar", PUBLISHER_SONAR),
    ("publisher::on_weapons", PUBLISHER_WEAPONS_NOTICE),
    ("publisher::on_uqc", PUBLISHER_UQC_NOTICE),
    ("publisher::on_mission", PUBLISHER_MISSION),
    ("situation::count_tactics", SITUATION_TACTICS),
];

// ---- 場合ごとの型を作る -------------------------------------------------------------------

fn fin(v: f32) -> Finite {
    Finite::new(v).expect("テスト用の値は有限")
}
fn heading(v: f32) -> Heading {
    Heading::wrap(fin(v))
}
fn bearing(v: f32) -> Bearing {
    Bearing::wrap(fin(v))
}
fn depth(v: f32) -> Depth {
    Depth::new(fin(v)).expect("テスト用の深度は 0 以上")
}
fn speed_order(v: f32) -> SpeedOrder {
    SpeedOrder::new(fin(v)).expect("テスト用の速力は範囲内")
}
fn depth_order(v: f32) -> DepthOrder {
    DepthOrder::new(fin(v)).expect("テスト用の深度は範囲内")
}
fn target() -> TargetId {
    TargetId::new(1).expect("1 以上")
}
fn torpedo() -> TorpedoId {
    TorpedoId::new(1).expect("1 以上")
}

/// 試験用の世界。自艦・敵艦・どちらでもない実体を 1 つずつ置く。
struct Stage {
    world: World,
    own: Entity,
    enemy: Entity,
}

impl Stage {
    fn new() -> Stage {
        let mut world: World = World::new();
        let own: Entity = world.spawn(OwnShip).id();
        let enemy: Entity = world.spawn(EnemyShip).id();
        Stage { world, own, enemy }
    }
}

fn own_ship_fact(case: &str) -> Box<dyn OwnShipFact> {
    let target_updated = |adjustment: RangeAdjustment| (heading(10.0), heading(0.0), adjustment);
    match case {
        "TargetUpdated 針路" | "TargetUpdated" => {
            let (new_target, current, adjustment) = target_updated(RangeAdjustment::InRange);
            Box::new(HeadingTargetUpdated {
                new_target,
                current,
                adjustment,
            })
        }
        "TargetUpdated 深度" => Box::new(DepthTargetUpdated {
            new_target: depth(100.0),
            current: depth(50.0),
            adjustment: RangeAdjustment::InRange,
        }),
        "TargetUpdated 速力" => Box::new(SpeedTargetUpdated {
            new_target: speed_order(10.0),
            current: speed_order(0.0),
            adjustment: RangeAdjustment::InRange,
        }),
        "SilentSpeedLimited" => Box::new(SilentSpeedLimited {
            requested: speed_order(20.0),
            limit: Speed::new(fin(5.0)),
        }),
        "DepthTargetHeld" | "DepthTargetHeld 要求が深度の下令" => {
            Box::new(DepthTargetHeld {
                requested: depth_order(500.0),
                held: depth(300.0),
                cause: HoldCause::Seabed,
            })
        }
        "ModeChanged" | "ModeChanged Silent" => Box::new(ModeChanged {
            mode: NavigationMode::Silent,
        }),
        "ModeChanged Silent 以外" => Box::new(ModeChanged {
            mode: NavigationMode::Normal,
        }),
        "Arrived 針路" | "Arrived" => Box::new(HeadingArrived {
            heading: heading(90.0),
        }),
        "Arrived 深度" => Box::new(DepthArrived {
            depth: depth(100.0),
        }),
        "Arrived 速力 下令が速力" => Box::new(SpeedArrived {
            speed: speed_order(10.0),
        }),
        "ThermoclineCrossed UpToDown" | "ThermoclineCrossed" => Box::new(ThermoclineCrossed {
            direction: CrossingDirection::UpToDown,
        }),
        "ThermoclineCrossed DownToUp" => Box::new(ThermoclineCrossed {
            direction: CrossingDirection::DownToUp,
        }),
        "Contacted" => Box::new(Contacted {
            other: Entity::PLACEHOLDER,
            speed: ContactSpeed::from_const(0.0),
        }),
        other => panic!("自艦の出来事の場合が未定義: {other}"),
    }
}

/// 「その他」の行で渡す、自艦の出来事（モードの変更とサーモクラインの通過を除く）。
fn own_ship_others() -> Vec<Box<dyn OwnShipFact>> {
    [
        "TargetUpdated 針路",
        "TargetUpdated 深度",
        "TargetUpdated 速力",
        "SilentSpeedLimited",
        "DepthTargetHeld",
        "Arrived 針路",
        "Arrived 深度",
        "Arrived 速力 下令が速力",
        "Contacted",
    ]
    .into_iter()
    .map(own_ship_fact)
    .collect()
}

fn sonar_fact(case: &str) -> Box<dyn SonarFact> {
    match case {
        "TargetAcquired" => Box::new(TargetAcquired {
            target: target(),
            bearing: bearing(10.0),
            kind: TargetKind::Submarine,
        }),
        "TargetLost" => Box::new(TargetLost {
            target: target(),
            position: None,
        }),
        "TorpedoInbound" => Box::new(TorpedoInbound {
            bearing: bearing(10.0),
        }),
        "EstimateUpdated" => Box::new(EstimateUpdated { target: target() }),
        "PingEmitted" => Box::new(PingEmitted),
        "EchoReturned" => Box::new(EchoReturned {
            target: target(),
            bearing: bearing(10.0),
            distance: Distance::new(fin(1000.0)).expect("0 以上"),
        }),
        "RearIlluminationJudged" => Box::new(RearIlluminationJudged { target: target() }),
        other => panic!("ソナーの出来事の場合が未定義: {other}"),
    }
}

fn sonar_others() -> Vec<Box<dyn SonarFact>> {
    [
        "TargetAcquired",
        "TargetLost",
        "TorpedoInbound",
        "EstimateUpdated",
        "PingEmitted",
        "EchoReturned",
    ]
    .into_iter()
    .map(sonar_fact)
    .collect()
}

/// 探知の出来事。`pair` が `Right` なら聞き手が敵艦で音源が自艦、`Wrong` なら組が違う。
#[derive(Clone, Copy)]
enum Pair {
    Right,
    Wrong,
}

fn detection_fact(name: &str, pair: Pair, stage: &Stage) -> Box<dyn DetectionFact> {
    let (listener, source): (Entity, Entity) = match pair {
        Pair::Right => (stage.enemy, stage.own),
        Pair::Wrong => (stage.own, stage.enemy),
    };
    match name {
        "SourceDetected" => Box::new(SourceDetected {
            listener,
            source,
            bearing: bearing(10.0),
        }),
        "SourceLost" => Box::new(SourceLost { listener, source }),
        "SourceEnteredBaffle" => Box::new(SourceEnteredBaffle { listener, source }),
        "SourceLeftBaffle" => Box::new(SourceLeftBaffle { listener, source }),
        "SourceMasked" => Box::new(SourceMasked { listener, source }),
        "SourceUnmasked" => Box::new(SourceUnmasked { listener, source }),
        other => panic!("探知の出来事の場合が未定義: {other}"),
    }
}

/// 探知の出来事の行（`publisher::on_detections` と `situation::count_tactics` の「Detection …」）。
fn detection_facts(case: &str, stage: &Stage) -> Vec<Box<dyn DetectionFact>> {
    let one = |name: &str, pair: Pair| vec![detection_fact(name, pair, stage)];
    match case {
        "SourceDetected 敵艦が自艦を聞く" => one("SourceDetected", Pair::Right),
        "SourceDetected 組が違う" => one("SourceDetected", Pair::Wrong),
        "SourceEnteredBaffle 敵艦が自艦を聞く"
        | "Detection SourceEnteredBaffle 自艦が音源・敵艦が聞き手" => {
            one("SourceEnteredBaffle", Pair::Right)
        }
        "SourceEnteredBaffle 組が違う" => one("SourceEnteredBaffle", Pair::Wrong),
        "SourceMasked" | "Detection SourceMasked 自艦が音源・敵艦が聞き手" => {
            one("SourceMasked", Pair::Right)
        }
        "SourceLost" => one("SourceLost", Pair::Right),
        "Detection 上の 2 つで組が違う" => vec![
            detection_fact("SourceEnteredBaffle", Pair::Wrong, stage),
            detection_fact("SourceMasked", Pair::Wrong, stage),
        ],
        "Detection その他" => [
            "SourceDetected",
            "SourceLost",
            "SourceLeftBaffle",
            "SourceUnmasked",
        ]
        .into_iter()
        .map(|name| detection_fact(name, Pair::Right, stage))
        .collect(),
        other => panic!("探知の出来事の場合が未定義: {other}"),
    }
}

fn party(word: &str) -> Party {
    match word {
        "自艦" | "自艦の魚雷" => Party::OwnShip,
        "敵艦" | "敵艦の魚雷" => Party::Enemy,
        other => panic!("陣営が未定義: {other}"),
    }
}

fn torpedo_refusal(word: &str) -> TorpedoRefusal {
    match word {
        "NoTargetDesignated" => TorpedoRefusal::NoTargetDesignated,
        "TargetNotDetected" => TorpedoRefusal::TargetNotDetected,
        "NoTorpedoRemaining" => TorpedoRefusal::NoTorpedoRemaining,
        "Reloading" => TorpedoRefusal::Reloading,
        "TorpedoLimitReached" => TorpedoRefusal::TorpedoLimitReached,
        other => panic!("発射の拒否の理由が未定義: {other}"),
    }
}

fn weapons_fact(case: &str) -> Vec<Box<dyn WeaponsFact>> {
    let none: Vec<Box<dyn WeaponsFact>> = Vec::new();
    match case {
        "NoEvent" => none,
        "TargetDesignated" => vec![Box::new(TargetDesignated { target: target() })],
        "TargetDesignationRefused TargetNotDetected" => {
            vec![Box::new(TargetDesignationRefused {
                reason: TargetDesignationRefusal::TargetNotDetected,
            })]
        }
        "TargetLostHeadingToLastPosition" => {
            vec![Box::new(TargetLostHeadingToLastPosition {
                torpedo: torpedo(),
            })]
        }
        "DecoyDeployed" => vec![Box::new(DecoyDeployed)],
        "DecoyRefused NoDecoyRemaining" => vec![Box::new(DecoyRefused {
            reason: DecoyRefusal::NoDecoyRemaining,
        })],
        other => weapons_fact_with_side(other),
    }
}

/// 陣営を持つ場合（発射・拒否・命中・航走の終わり）。「<場合> <陣営> …」の形。
fn weapons_fact_with_side(case: &str) -> Vec<Box<dyn WeaponsFact>> {
    let mut words = case.split_whitespace();
    let name: &str = words.next().expect("場合の名前がある");
    let side_word: &str = words.next().expect("陣営がある");
    let side: Party = party(side_word);
    match name {
        "TorpedoFired" => vec![Box::new(TorpedoFired {
            side,
            target: Some(target()),
            torpedo: torpedo(),
        })],
        "TorpedoEndedWithoutHit" => vec![Box::new(TorpedoEndedWithoutHit {
            side,
            torpedo: torpedo(),
        })],
        "TorpedoRefused" => vec![Box::new(TorpedoRefused {
            reason: torpedo_refusal(words.next().expect("理由がある")),
            side,
        })],
        "Hit" => {
            // 「Hit 自艦の魚雷 × 探知中の相手」の形。× の次が当たった相手。
            let victim: &str = words.nth(1).expect("当たった相手がある");
            match victim {
                "探知中の相手" => vec![Box::new(HitContact {
                    side,
                    torpedo: torpedo(),
                    target: target(),
                })],
                "デコイ" => vec![Box::new(HitDecoy {
                    side,
                    torpedo: torpedo(),
                    decoy: DecoyId::new(1).expect("1 以上"),
                })],
                "自艦" => vec![Box::new(HitOwnShip {
                    side,
                    torpedo: torpedo(),
                })],
                other => panic!("命中の相手が未定義: {other}"),
            }
        }
        other => panic!("武器の出来事の場合が未定義: {other}"),
    }
}

fn weapons_others() -> Vec<Box<dyn WeaponsFact>> {
    [
        "TargetDesignated",
        "TargetDesignationRefused TargetNotDetected",
        "TorpedoFired 自艦",
        "TorpedoFired 敵艦",
        "TorpedoRefused 自艦 Reloading",
        "Hit 自艦の魚雷 × 探知中の相手",
        "Hit 自艦の魚雷 × デコイ",
        "Hit 自艦の魚雷 × 自艦",
        "TorpedoEndedWithoutHit 自艦",
        "TargetLostHeadingToLastPosition",
        "DecoyRefused NoDecoyRemaining",
    ]
    .into_iter()
    .flat_map(weapons_fact)
    .collect()
}

fn uqc_facts(case: &str) -> Vec<Box<dyn UqcFact>> {
    let refused = |reason: BroadcastRefusal| -> Vec<Box<dyn UqcFact>> {
        vec![Box::new(BroadcastRefused { reason })]
    };
    let reached = || -> Box<dyn UqcFact> {
        Box::new(ReachedEnemy {
            target: VesselId::new(1).expect("1 以上"),
        })
    };
    match case {
        "空の並び" => Vec::new(),
        "BroadcastStarted" => vec![Box::new(BroadcastStarted)],
        "BroadcastRefused MusicUnavailable" => refused(BroadcastRefusal::MusicUnavailable),
        "BroadcastRefused AlreadyBroadcasting" => refused(BroadcastRefusal::AlreadyBroadcasting),
        // 理由を問わない行は、理由が報告になる方で渡す。
        "BroadcastRefused" => refused(BroadcastRefusal::MusicUnavailable),
        "NoEnemyInRange" => vec![Box::new(NoEnemyInRange)],
        "ReachedEnemy" | "ReachedEnemy 最初" | "ReachedEnemy 2 回目以降" => vec![reached()],
        "BroadcastEnded" => vec![Box::new(BroadcastEnded)],
        "Uqc ReachedEnemy（並びの 2 件目も見る）" => {
            vec![Box::new(BroadcastStarted), reached()]
        }
        "Uqc その他" => vec![
            Box::new(BroadcastStarted),
            Box::new(BroadcastRefused {
                reason: BroadcastRefusal::MusicUnavailable,
            }),
            Box::new(NoEnemyInRange),
            Box::new(BroadcastEnded),
        ],
        other => panic!("放送の出来事の場合が未定義: {other}"),
    }
}

fn emitted_of(case: &str) -> Emitted {
    let area: AreaId = AreaId::parse("area-1").expect("海域 ID の形が正しい");
    let running: PhaseKind = PhaseKind::Running;
    let changed = |to: PhaseKind, cause: TransitionCause| -> Box<dyn MissionFact> {
        Box::new(MissionStateChanged {
            from: PhaseKind::Standby,
            to,
            area: Some(area.clone()),
            cause,
            elapsed: MissionElapsed::ZERO,
        })
    };
    let mission: Vec<Box<dyn MissionFact>> = match case {
        "StateChanged 出撃・再挑戦" => vec![changed(running, TransitionCause::Sortie)],
        "StateChanged 海域の選択へ戻る（遷移先が無い）" => {
            vec![changed(PhaseKind::Standby, TransitionCause::ReturnToSelect)]
        }
        "StateChanged それ以外" => {
            vec![changed(PhaseKind::Paused, TransitionCause::PauseRequested)]
        }
        "ResultFixed" => vec![Box::new(MissionResult {
            outcome: MissionOutcome::Success,
            elapsed: MissionElapsed::ZERO,
            tactics: TacticSet::default(),
        })],
        "Rejected" => vec![Box::new(MissionRejected {
            request: RequestKind::Sortie,
            reason: MissionRejectReason::UnknownArea,
        })],
        other => panic!("任務の出来事の場合が未定義: {other}"),
    };
    Emitted {
        mission,
        situation: Vec::new(),
    }
}

// ---- 受け手に渡して、結果を `Out` にそろえる ---------------------------------------------------

/// 報告（`Notification::Crew`）と、それ以外の通知の有無から `Out` を決める。
fn out_of_notifications(notifications: &[Box<dyn Notification>]) -> Out {
    let report: bool = notifications
        .iter()
        .any(|n| n.downcast_ref::<CrewNotice>().is_some());
    let notice: bool = notifications
        .iter()
        .any(|n| n.downcast_ref::<CrewNotice>().is_none());
    match (report, notice) {
        (false, false) => Nothing,
        (true, false) => Report,
        (false, true) => Notice,
        (true, true) => ReportAndNotice,
    }
}

/// 通知だけを見る（報告は crew 側の表で確かめる）。
fn notices_only(notifications: Vec<Box<dyn Notification>>) -> Vec<Box<dyn Notification>> {
    notifications
        .into_iter()
        .filter(|n| n.downcast_ref::<CrewNotice>().is_none())
        .collect()
}

fn out_of_reports(count: usize) -> Out {
    [Nothing, Report][usize::from(count > 0)]
}

/// 戦術の初使用の出来事があったかを数える受け手。
#[derive(Default)]
struct TacticCounter {
    first_used: Vec<TacticKind>,
}

impl SituationReceiver for TacticCounter {
    fn level_changed(&mut self, _event: &LevelChanged) {}
    fn tactic_first_used(&mut self, event: &TacticFirstUsed) {
        self.first_used.push(event.kind);
    }
}

fn count_tactics_out(
    stage: &Stage,
    detections: Vec<Box<dyn DetectionFact>>,
    own_ship: Vec<Box<dyn OwnShipFact>>,
    weapons: Vec<Box<dyn WeaponsFact>>,
    sonar: Vec<Box<dyn SonarFact>>,
    uqc: Vec<Box<dyn UqcFact>>,
) -> Out {
    let facts: FrameFacts<'_> = FrameFacts {
        detections: &detections,
        own_ship: &own_ship,
        weapons: &weapons,
        sonar: &sonar,
        uqc: &uqc,
        torpedoes_in_flight: Count::from_const(0),
    };
    let mut situation: Situation = Situation::new();
    let emitted = situation.count_tactics(&stage.world, &facts);
    let mut counter: TacticCounter = TacticCounter::default();
    emitted.iter().for_each(|fact| fact.deliver(&mut counter));
    [Nothing, State][usize::from(!counter.first_used.is_empty())]
}

/// 1 つの場合を、受け手に 1 回だけ渡して、結果を `Out` にそろえる。
fn deliver(receiver: &str, case: &str) -> Out {
    let stage: Stage = Stage::new();
    let elapsed: MissionElapsed = MissionElapsed::ZERO;
    let mut publisher: Publisher = Publisher::new();
    let none_detections = || -> Vec<Box<dyn DetectionFact>> { Vec::new() };
    let none_own = || -> Vec<Box<dyn OwnShipFact>> { Vec::new() };
    let none_weapons = || -> Vec<Box<dyn WeaponsFact>> { Vec::new() };
    let none_sonar = || -> Vec<Box<dyn SonarFact>> { Vec::new() };
    let none_uqc = || -> Vec<Box<dyn UqcFact>> { Vec::new() };
    match receiver {
        "crew::from_own_ship" => out_of_reports(from_own_ship_batch(&[own_ship_fact(case)]).len()),
        "crew::from_sonar" => {
            let mut crew: SonarCrew = SonarCrew::default();
            sonar_fact(case).deliver(&mut crew);
            out_of_reports(crew.into_reports().len())
        }
        "crew::from_weapons" => {
            let mut crew: WeaponsCrew = WeaponsCrew::default();
            weapons_fact(case)
                .iter()
                .for_each(|fact| fact.deliver(&mut crew));
            out_of_reports(crew.into_reports().len())
        }
        "crew::from_uqc" => {
            let mut crew: UqcCrew = UqcCrew::default();
            uqc_facts(case)
                .iter()
                .for_each(|fact| fact.deliver(&mut crew));
            out_of_reports(crew.into_reports().len())
        }
        "publisher::on_own_ship" => {
            publisher.on_own_ship(&[own_ship_fact(case)], elapsed);
            out_of_notifications(&notices_only(publisher.take()))
        }
        "publisher::on_detections" => {
            publisher.on_detections(&stage.world, &detection_facts(case, &stage), elapsed);
            out_of_notifications(&publisher.take())
        }
        "publisher::on_sonar" => {
            publisher.on_sonar(&[sonar_fact(case)], elapsed);
            out_of_notifications(&publisher.take())
        }
        "publisher::on_weapons" => {
            publisher.on_weapons(&weapons_fact(case), elapsed);
            out_of_notifications(&publisher.take())
        }
        "publisher::on_uqc" => {
            // 「2 回目以降」は、最初の 1 回を出し切ったあとの 1 回の出力を見る。
            let second_only: bool = case == "ReachedEnemy 2 回目以降";
            second_only
                .then(|| {
                    publisher.on_uqc(&uqc_facts("ReachedEnemy"), elapsed);
                    publisher.take()
                })
                .into_iter()
                .for_each(drop);
            publisher.on_uqc(&uqc_facts(case), elapsed);
            out_of_notifications(&publisher.take())
        }
        "publisher::on_mission" => {
            publisher.on_mission(&emitted_of(case));
            out_of_notifications(&publisher.take())
        }
        "situation::count_tactics" => {
            let group: &str = case.split_whitespace().next().expect("グループがある");
            match group {
                "OwnShip" => {
                    let own: Vec<Box<dyn OwnShipFact>> = [
                        ("OwnShip ModeChanged Silent", "ModeChanged Silent"),
                        ("OwnShip ModeChanged Silent 以外", "ModeChanged Silent 以外"),
                        ("OwnShip ThermoclineCrossed", "ThermoclineCrossed"),
                    ]
                    .iter()
                    .find(|(row_case, _)| *row_case == case)
                    .map_or_else(own_ship_others, |(_, name)| vec![own_ship_fact(name)]);
                    count_tactics_out(
                        &stage,
                        none_detections(),
                        own,
                        none_weapons(),
                        none_sonar(),
                        none_uqc(),
                    )
                }
                "Detection" => count_tactics_out(
                    &stage,
                    detection_facts(case, &stage),
                    none_own(),
                    none_weapons(),
                    none_sonar(),
                    none_uqc(),
                ),
                "Weapons" => {
                    let weapons: Vec<Box<dyn WeaponsFact>> =
                        [("Weapons DecoyDeployed", "DecoyDeployed")]
                            .iter()
                            .find(|(row_case, _)| *row_case == case)
                            .map_or_else(weapons_others, |(_, name)| weapons_fact(name));
                    count_tactics_out(
                        &stage,
                        none_detections(),
                        none_own(),
                        weapons,
                        none_sonar(),
                        none_uqc(),
                    )
                }
                "Sonar" => {
                    let sonar: Vec<Box<dyn SonarFact>> =
                        [("Sonar RearIlluminationJudged", "RearIlluminationJudged")]
                            .iter()
                            .find(|(row_case, _)| *row_case == case)
                            .map_or_else(sonar_others, |(_, name)| vec![sonar_fact(name)]);
                    count_tactics_out(
                        &stage,
                        none_detections(),
                        none_own(),
                        none_weapons(),
                        sonar,
                        none_uqc(),
                    )
                }
                "Uqc" => count_tactics_out(
                    &stage,
                    none_detections(),
                    none_own(),
                    none_weapons(),
                    none_sonar(),
                    uqc_facts(case),
                ),
                other => panic!("戦況の集計の出来事の種類が未定義: {other}"),
            }
        }
        other => panic!("受け手が未定義: {other}"),
    }
}

// AC-branching-09 AC-branching-01 S-8: 受け手ごとに、全部の場合を 1 回ずつ渡し、反応する場合・しない場合が元の match の枝と同じ
#[test]
fn every_receiver_reacts_to_the_same_cases_as_the_original_match() {
    for (receiver, rows) in RECEIVERS {
        for Row { case, out } in rows.iter() {
            assert_eq!(deliver(receiver, case), *out, "{receiver} / {case}");
        }
    }
}

// AC-branching-09 AC-branching-01: 表の場合は重ならない（同じ場合を 2 回書いて、片方を検査していない状態を防ぐ）
#[test]
fn every_case_of_every_receiver_has_a_row() {
    for (receiver, rows) in RECEIVERS {
        let mut names: Vec<&str> = rows.iter().map(|r| r.case).collect();
        names.sort_unstable();
        let before: usize = names.len();
        names.dedup();
        assert_eq!(names.len(), before, "{receiver} の場合が重なっている");
    }
}
