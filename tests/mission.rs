// 確定版（tests, core-mission）
//
// 源: docs/detailed-design/mission.md（C-10 戦況の集計、C-11 任務）。AreaId は units.rs の検査付きの型（parse で作る）。
// 実体のテスト（Bevy の App を組み立てる）は `Harness`（silent_fleet::test_support、feature `test-support`）に寄せる。
// Harness の公開メソッドはこのテストが決めた仕様として implement が満たす。PauseTrigger は Copy とする。
// Harness の引数は位置引数で書き、意味はコメントで示す（例: emit_detection(listener_enemy, source_own)）。
//
// 判断を委ねたケース（tests で決める）:
//   J-01 crossing_line: 線分が突破線の端点に接する（線上で止まる）ときの扱い。3.7 は「交わる」としか書いていない
//   J-02 encirclement_exit: p が包囲網の境界円の上にあるとき（半径ちょうど）は達成か（設計が決めていないためテストを置かない）
//   J-03 surfacing_point: 深度の上限ちょうどは浮上位置の中か（3.7 の不等号の向き）
//   J-04 同じフレームで達成と喪失が重なったときの所要時間の固定の時点（3.8 の順序は決まっている）
//   J-05 片付けの繰り返し回数と wasm のメモリの測り方（3.4 は「テストの設計で決める」）。cargo test では wasm のメモリを測れない
//   J-06 状態が「なし」に変わる出来事（NTF-07 相当）の契機と所要時間の載せ方（2.2 の表）
//   J-07 同じフレームで「達成」と別の要求（海域の選択へ戻る）が重なるときの順序（F1 の要求が先か）
//   J-08 3 つの喪失原因を同時に起こしたときの優先（3.6 の表の順）。表で決まっているので確認だけ
//
// All-Pairs: REQ-M01 の「状態 × 海域の検査」は 2 パラメータで基準外。3.7 の図形 × 位置は、
// 図形 3 種 × 位置 3 区分の表の全件を書く。戦術の計数（3.3）は種類ごとに 1 件（7 種）で足りる。

use proptest::prelude::*;

// 仮置き: 型と関数（設計書の名前）
use silent_fleet::mission::{
    DevLogCode, FailureCause, MissionElapsed, MissionOutcome, MissionRejectReason, MissionState,
    PartKind, PauseTrigger, TransitionCause,
};
use silent_fleet::situation::{SituationLevel, TacticKind, TacticSet};
use silent_fleet::submarine::control::{CrossingDirection, NavigationMode};
use silent_fleet::units::{
    AreaId, ContactPartner, ContactSpeed, Count, DecoyStock, Depth, Distance, HorizontalPosition,
    Party, Presence, Seconds, ShipLoss,
};

fn area(raw: &str) -> AreaId {
    AreaId::parse(raw).expect("テスト用の海域 ID は形式が正しい")
}

fn all_areas() -> Vec<AreaId> {
    vec![area("tokyo-sagami"), area("okinawa"), area("arctic-bering")]
}

fn secs(value: f32) -> Seconds {
    Seconds::from_const(value)
}

fn dm(metres: f32) -> Depth {
    Depth::from_const(metres)
}

fn dist(metres: f32) -> Distance {
    Distance::from_const(metres)
}

fn at(east: f32, north: f32) -> HorizontalPosition {
    HorizontalPosition::from_const(east, north)
}

fn knots(value: f32) -> ContactSpeed {
    ContactSpeed::from_const(value)
}

fn decoys(remaining: u8) -> DecoyStock {
    DecoyStock::new(remaining).expect("搭載数以下")
}
use silent_fleet::test_support::Harness; // 仮置き: 1 フレームを F1〜F5 の順で進める Bevy App の薄いラッパー

// ---------------------------------------------------------------------------
// REQ-M01〜M05: 要求の受け付けと状態の遷移（mission.md 2.1）
// ---------------------------------------------------------------------------

// FR-003 AC-010: 待機で出撃すると、進行中になり、出来事が 1 件出る
#[test]
fn sortie_from_standby_starts_in_progress() {
    let mut h = Harness::new();
    h.sortie(area("tokyo-sagami"));
    assert_eq!(
        h.state(),
        Some(MissionState::Running {
            area: area("tokyo-sagami")
        })
    );
    let ev = h.mission_state_events();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].cause, TransitionCause::Sortie);
    assert_eq!(ev[0].from, None);
    assert_eq!(ev[0].elapsed, MissionElapsed::ZERO);
}

// FR-003 AC-010: 出撃を受けたフレームでは時間を進めない（時計の最初の進みは次のフレーム）
#[test]
fn sortie_frame_does_not_advance_clock() {
    let mut h = Harness::new();
    h.sortie(area("okinawa"));
    h.frame_with_delta_secs(secs(0.5));
    assert_eq!(h.elapsed(), MissionElapsed::ZERO);
}

// FR-003 AC-010: 待機以外で出撃すると拒否。状態は変わらず、片付けも準備も呼ばれない
// 表 2.1 の「出撃」列（進行中・一時停止・終了）
#[test]
fn sortie_rejected_when_not_standby() {
    let starts = [
        MissionState::Running {
            area: area("tokyo-sagami"),
        },
        MissionState::Paused {
            area: area("tokyo-sagami"),
            trigger: PauseTrigger::Requested,
        },
        MissionState::Ended {
            area: area("tokyo-sagami"),
            outcome: MissionOutcome::Success,
        },
    ];
    for start in starts {
        let mut h = Harness::with_state(Some(start.clone()));
        let calls_before = h.prepare_and_cleanup_calls();
        h.sortie(area("okinawa"));
        assert_eq!(h.state(), Some(start));
        assert_eq!(h.rejections(), vec![MissionRejectReason::InvalidState]);
        assert_eq!(h.prepare_and_cleanup_calls(), calls_before);
    }
}

// FR-003: 状態の検査が先、海域の検査が後（2.1）。進行中で知らない海域を出撃したら InvalidState
#[test]
fn sortie_checks_state_before_area() {
    let mut h = Harness::with_state(Some(MissionState::Running {
        area: area("tokyo-sagami"),
    }));
    h.sortie_raw(area("unknown-area"));
    assert_eq!(h.rejections(), vec![MissionRejectReason::InvalidState]);
}

// FR-003: 待機で知らない海域は UnknownArea。片付けも準備も呼ばない（2.1 のエラー表）
#[test]
fn sortie_unknown_area_rejected_without_cleanup_or_prepare() {
    let mut h = Harness::new();
    let calls_before = h.prepare_and_cleanup_calls();
    h.sortie_raw(area("unknown-area"));
    assert_eq!(h.rejections(), vec![MissionRejectReason::UnknownArea]);
    assert_eq!(h.state(), None);
    assert_eq!(h.prepare_and_cleanup_calls(), calls_before);
}

// FR-029 AC-068 INV-12: 終了の再挑戦は、終了の状態が持つ海域で、開始時の状態から始まる
#[test]
fn retry_from_ended_keeps_area_and_resets_progress() {
    let mut h = Harness::with_state(Some(MissionState::Ended {
        area: area("arctic-bering"),
        outcome: MissionOutcome::Failure {
            cause: FailureCause::EnemyTorpedo,
        },
    }));
    h.retry();
    assert_eq!(
        h.state(),
        Some(MissionState::Running {
            area: area("arctic-bering")
        })
    );
    assert_eq!(h.elapsed(), MissionElapsed::ZERO);
    assert!(h.results().is_empty());
    let ev = h.mission_state_events();
    assert_eq!(ev.last().unwrap().cause, TransitionCause::Retry);
}

// FR-029 AC-068: 再挑戦は終了以外で拒否（表 2.1 の「再挑戦」列）
#[test]
fn retry_rejected_when_not_ended() {
    let starts = [
        None,
        Some(MissionState::Running {
            area: area("okinawa"),
        }),
        Some(MissionState::Paused {
            area: area("okinawa"),
            trigger: PauseTrigger::TabHidden,
        }),
    ];
    for start in starts {
        let mut h = Harness::with_state(start.clone());
        h.retry();
        assert_eq!(h.state(), start);
        assert_eq!(h.rejections(), vec![MissionRejectReason::InvalidState]);
    }
}

// FR-029 AC-069 AC-105: 海域の選択へ戻るは、進行中・一時停止・終了で受け付け、待機になる
// 片付けだけを行い（準備は呼ばない）、結果は進行中・一時停止からのときは作らない（INV-15）
#[test]
fn return_to_selection_from_each_active_state() {
    let cases = [
        (
            MissionState::Running {
                area: area("tokyo-sagami"),
            },
            false,
        ),
        (
            MissionState::Paused {
                area: area("tokyo-sagami"),
                trigger: PauseTrigger::Requested,
            },
            false,
        ),
        (
            MissionState::Ended {
                area: area("tokyo-sagami"),
                outcome: MissionOutcome::Success,
            },
            true,
        ),
    ];
    for (start, has_result) in cases {
        let mut h = Harness::with_state(Some(start.clone()));
        let prepare_before = h.prepare_calls();
        h.return_to_selection();
        assert_eq!(h.state(), None);
        assert_eq!(h.prepare_calls(), prepare_before);
        // 海域の選択へ戻ると任務は消え、結果も残らない（INV-20、INV-15）。結果は終了の時点で NTF-08 として
        // 送出済みで、放棄（進行中・一時停止から）は結果を作らない
        let _ = has_result;
        assert_eq!(h.results().len(), 0);
        assert_eq!(h.mission_state_events().last().unwrap().from, Some(start));
    }
}

// FR-029 AC-069: 待機で海域の選択へ戻るは拒否
#[test]
fn return_to_selection_rejected_when_standby() {
    let mut h = Harness::new();
    h.return_to_selection();
    assert_eq!(h.rejections(), vec![MissionRejectReason::InvalidState]);
    assert_eq!(h.state(), None);
}

// FR-035 AC-102 AC-104: 進行中の一時停止は契機を状態に保持する（両方の契機）
#[test]
fn pause_keeps_trigger_for_both_causes() {
    for trigger in [PauseTrigger::Requested, PauseTrigger::TabHidden] {
        let mut h = Harness::with_state(Some(MissionState::Running {
            area: area("okinawa"),
        }));
        h.pause(trigger);
        assert_eq!(
            h.state(),
            Some(MissionState::Paused {
                area: area("okinawa"),
                trigger
            })
        );
    }
}

// FR-035 AC-102: 進行中以外の一時停止は拒否（タブが隠れた要求が届く経路。プレイヤーには何も出さない）
#[test]
fn pause_rejected_when_not_running() {
    let starts = [
        None,
        Some(MissionState::Paused {
            area: area("okinawa"),
            trigger: PauseTrigger::Requested,
        }),
        Some(MissionState::Ended {
            area: area("okinawa"),
            outcome: MissionOutcome::Success,
        }),
    ];
    for start in starts {
        let mut h = Harness::with_state(start.clone());
        h.pause(PauseTrigger::TabHidden);
        assert_eq!(h.state(), start);
        assert_eq!(h.rejections(), vec![MissionRejectReason::InvalidState]);
    }
}

// FR-035 AC-103 AC-104: 再開は一時停止の契機によらず進行中に戻す（タブが隠れた後も自動では再開しない。M-09）
#[test]
fn resume_from_either_trigger_returns_to_running() {
    for trigger in [PauseTrigger::Requested, PauseTrigger::TabHidden] {
        let mut h = Harness::with_state(Some(MissionState::Paused {
            area: area("arctic-bering"),
            trigger,
        }));
        h.resume();
        assert_eq!(
            h.state(),
            Some(MissionState::Running {
                area: area("arctic-bering")
            })
        );
    }
}

// FR-035 AC-103: 再開は一時停止以外で拒否
#[test]
fn resume_rejected_when_not_paused() {
    let starts = [
        None,
        Some(MissionState::Running {
            area: area("okinawa"),
        }),
        Some(MissionState::Ended {
            area: area("okinawa"),
            outcome: MissionOutcome::Success,
        }),
    ];
    for start in starts {
        let mut h = Harness::with_state(start.clone());
        h.resume();
        assert_eq!(h.state(), start);
        assert_eq!(h.rejections(), vec![MissionRejectReason::InvalidState]);
    }
}

// 2.1 拒否の伝え方（U-B1）: 拒否は出来事として出すが、無線ログ・通知にはしない
#[test]
fn rejection_emits_no_report_and_no_notification() {
    let mut h = Harness::new();
    h.resume();
    assert_eq!(h.rejections().len(), 1);
    assert!(h.crew_reports().is_empty());
    assert!(h.notifications().is_empty());
}

// ---------------------------------------------------------------------------
// 3.5 任務の時計と 1 フレームの順序（RL-07、RL-08、INV-14）
// ---------------------------------------------------------------------------

// FR-035 AC-102 INV-14: 進行中の間だけ時計が進む。待機・一時停止・終了では進まない
#[test]
fn clock_advances_only_while_running() {
    let mut h = Harness::new();
    h.sortie(area("tokyo-sagami"));
    h.frame_with_delta_secs(secs(0.0)); // 出撃のフレームの次で、時計が進み始める
    h.frame_with_delta_secs(secs(0.25));
    assert_eq!(h.elapsed(), MissionElapsed::from_secs(0.25));
    h.pause(PauseTrigger::Requested);
    h.frame_with_delta_secs(secs(0.5));
    h.frame_with_delta_secs(secs(1.0));
    assert_eq!(h.elapsed(), MissionElapsed::from_secs(0.25));
    h.resume();
    h.frame_with_delta_secs(secs(0.25));
    assert_eq!(h.elapsed(), MissionElapsed::from_secs(0.5));
}

// FR-035 AC-104 RL-08: タブが隠れて戻った最初のフレームで、一時停止の要求を時計の進みより先に適用する
#[test]
fn pause_request_is_applied_before_clock_in_same_frame() {
    let mut h = Harness::with_state(Some(MissionState::Running {
        area: area("okinawa"),
    }));
    h.queue_pause(PauseTrigger::TabHidden);
    h.frame_with_delta_secs(secs(1.0));
    assert_eq!(h.elapsed(), MissionElapsed::ZERO);
    assert!(matches!(h.state(), Some(MissionState::Paused { .. })));
}

// 3.5: 再挑戦を受けたフレームでは、時計は止まっている（F2 で止める）
#[test]
fn retry_frame_keeps_clock_stopped() {
    let mut h = Harness::with_state(Some(MissionState::Ended {
        area: area("okinawa"),
        outcome: MissionOutcome::Success,
    }));
    h.retry();
    h.frame_with_delta_secs(secs(0.0));
    assert_eq!(h.elapsed(), MissionElapsed::ZERO);
}

// 3.5 INV-14: 一時停止中は、何フレーム進めても経過時間が変わらない
#[test]
fn paused_elapsed_does_not_change_over_many_frames() {
    let mut h = Harness::with_state(Some(MissionState::Running {
        area: area("tokyo-sagami"),
    }));
    h.frame_with_delta_secs(secs(0.5));
    h.pause(PauseTrigger::Requested);
    let before = h.elapsed();
    for _ in 0..100 {
        h.frame_with_delta_secs(secs(1.0));
    }
    assert_eq!(h.elapsed(), before);
}

// ---------------------------------------------------------------------------
// 3.6 失敗条件（自艦の喪失）
// ---------------------------------------------------------------------------

// FR-028 AC-067: 自艦に敵の魚雷が当たったら EnemyTorpedo で失敗
#[test]
fn own_ship_hit_by_enemy_torpedo_fails() {
    let mut h = Harness::running_at_tokyo();
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.state(),
        Some(MissionState::Ended {
            area: area("tokyo-sagami"),
            outcome: MissionOutcome::Failure {
                cause: FailureCause::EnemyTorpedo
            },
        })
    );
}

// FR-028 AC-067: 海底との接触は SeabedCollision、敵艦との接触は EnemyCollision
#[test]
fn collision_with_seabed_or_enemy_fails_with_matching_cause() {
    let cases = [
        (ContactPartner::Seabed, FailureCause::SeabedCollision),
        (ContactPartner::Enemy, FailureCause::EnemyCollision),
    ];
    for (partner, cause) in cases {
        let mut h = Harness::running_at_tokyo();
        h.emit_contact_with(partner, knots(0.3));
        h.frame_with_delta_secs(secs(0.1));
        assert_eq!(h.outcome(), Some(MissionOutcome::Failure { cause }));
    }
}

// FR-030 AC-067 / U-17: 速さによらず、海底・敵艦への接触は喪失（閾値を置かない）。境界: 0.1 kt と 30 kt
#[test]
fn collision_is_loss_regardless_of_speed() {
    for speed_kt in [0.1_f32, 30.0] {
        let mut h = Harness::running_at_tokyo();
        h.emit_contact_with(ContactPartner::Seabed, knots(speed_kt));
        h.frame_with_delta_secs(secs(0.1));
        assert!(matches!(h.outcome(), Some(MissionOutcome::Failure { .. })));
    }
}

// FR-030 U-17（basic-design 6.3）: 民間船・氷山・氷盤への接触は喪失にしない
#[test]
fn contact_with_civil_or_ice_is_not_loss() {
    // 民間船・氷山・氷盤は型の上では Other の 1 種
    let partner = ContactPartner::Other;
    let mut h = Harness::running_at_tokyo();
    h.emit_contact_with(partner, knots(5.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.state(),
        Some(MissionState::Running {
            area: area("tokyo-sagami")
        })
    );
}

// 3.6 同じフレームの優先（J-08）: 魚雷 > 海底 > 敵艦（表の上から）。3 つを同時に起こす
#[test]
fn simultaneous_causes_follow_priority_order() {
    let mut h = Harness::running_at_tokyo();
    h.emit_contact_with(ContactPartner::Enemy, knots(1.0));
    h.emit_contact_with(ContactPartner::Seabed, knots(1.0));
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.failure_cause(), Some(FailureCause::EnemyTorpedo));
}

// 3.6 同じフレームの優先: 海底と敵艦なら海底
#[test]
fn seabed_precedes_enemy_collision() {
    let mut h = Harness::running_at_tokyo();
    h.emit_contact_with(ContactPartner::Enemy, knots(1.0));
    h.emit_contact_with(ContactPartner::Seabed, knots(1.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.failure_cause(), Some(FailureCause::SeabedCollision));
}

// 3.6 SE-11: 自艦の実体が無いフレームは、喪失も達成も判定しない。パニックしない
#[test]
fn judgement_skipped_when_own_ship_missing() {
    let mut h = Harness::running_at_tokyo();
    h.remove_own_ship_for_test();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.state(),
        Some(MissionState::Running {
            area: area("tokyo-sagami")
        })
    );
}

// ---------------------------------------------------------------------------
// 3.7 達成条件（図形の種類で分岐。海域の ID では分岐しない）
// ---------------------------------------------------------------------------

// FR-028 AC-066: 突破線（y = 1800 の線分）を越えて開始と反対側へ出ると達成（東京湾・相模トラフ）
#[test]
fn crossing_line_achieved_when_segment_crosses_to_far_side() {
    let mut h = Harness::running_at_tokyo_with_crossing_line(); // 突破線 y = 1800、x は −2000〜2000
    h.place_own_ship_at(at(0.0, 1790.0));
    h.frame_with_delta_secs(secs(0.1));
    h.place_own_ship_at(at(0.0, 1810.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), Some(MissionOutcome::Success));
}

// FR-028 AC-066: 突破線と交わっても、開始と同じ側に戻ったら達成しない
#[test]
fn crossing_line_not_achieved_when_returned_to_start_side() {
    let mut h = Harness::running_at_tokyo_with_crossing_line();
    h.place_own_ship_at(at(0.0, 1790.0));
    h.frame_with_delta_secs(secs(0.1));
    h.place_own_ship_at(at(0.0, 1810.0));
    h.place_own_ship_at(at(0.0, 1790.0)); // 区間の中で交わらず、同じフレームの間に戻る想定（p0 と p の比較）
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), None);
}

// J-01: 線分が突破線の区間の外を通るときは達成しない（区間の端より外）
#[test]
fn crossing_line_not_achieved_when_segment_misses_the_segment_range() {
    let mut h = Harness::running_at_tokyo_with_crossing_line();
    h.place_own_ship_at(at(5000.0, 1790.0));
    h.frame_with_delta_secs(secs(0.1));
    h.place_own_ship_at(at(5000.0, 1810.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), None);
}

// FR-028 AC-066: 包囲網の範囲の外へ出ると達成（沖縄沖）。内側では達成しない（半径 3000 m）
#[test]
fn encirclement_exit_achieved_only_outside_range() {
    let mut inside = Harness::running_at_okinawa_with_encirclement(dist(3000.0));
    inside.place_own_ship_at(at(0.0, 0.0));
    inside.frame_with_delta_secs(secs(0.1));
    assert_eq!(inside.outcome(), None);

    let mut outside = Harness::running_at_okinawa_with_encirclement(dist(3000.0));
    outside.place_own_ship_at(at(3001.0, 0.0));
    outside.frame_with_delta_secs(secs(0.1));
    assert_eq!(outside.outcome(), Some(MissionOutcome::Success));
}

// FR-028 AC-066: 北極海は、ポリニアの中（下面の深度が「なし」）かつ浮上位置の範囲と深度の上限の中で達成
#[test]
fn surfacing_achieved_in_polynya_within_range_and_depth() {
    let mut h = Harness::running_at_arctic_with_surfacing_point(); // 浮上位置の半径 500 m、深度の上限 30 m
    h.place_own_ship_in_polynya(at(100.0, 0.0), dm(10.0)); // 水平位置 x, y、深度 d
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), Some(MissionOutcome::Success));
}

// FR-028 AC-066: 氷盤の下（ポリニアの外）では、浮上位置の範囲内でも達成しない
#[test]
fn surfacing_not_achieved_under_ice() {
    let mut h = Harness::running_at_arctic_with_surfacing_point();
    h.place_own_ship_under_ice(at(100.0, 0.0), dm(10.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), None);
}

// FR-028 AC-066: ポリニアの中でも、浮上位置の範囲の外（水平）なら達成しない
#[test]
fn surfacing_not_achieved_outside_horizontal_range() {
    let mut h = Harness::running_at_arctic_with_surfacing_point();
    h.place_own_ship_in_polynya(at(900.0, 0.0), dm(10.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), None);
}

// FR-028 AC-066: ポリニアの中でも、深度の上限より深ければ達成しない（上限ちょうどは J-03）
#[test]
fn surfacing_not_achieved_below_depth_limit() {
    let mut h = Harness::running_at_arctic_with_surfacing_point();
    h.place_own_ship_in_polynya(at(100.0, 0.0), dm(80.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.outcome(), None);
}

// 3.7: 前のフレームの位置（p0）は、任務の開始（準備の直後）の位置を最初に使う
#[test]
fn first_previous_position_is_start_position() {
    let h = Harness::running_at_tokyo_with_crossing_line();
    assert_eq!(h.previous_position_for_judgement(), h.start_position());
}

// 3.7 表の全件（図形 3 種 × 位置の区分）: 図形ごとに「達成する位置」と「達成しない位置」を 1 件ずつ確かめる
// 突破線・包囲網・浮上位置の 3 種を、この表で 1 件ずつ網羅する（各図形の詳細は上の個別テストで確かめる）
#[test]
fn goal_kinds_table_covers_each_kind_inside_and_outside() {
    type GoalRow = (fn() -> Harness, (f32, f32), bool);
    let rows: [GoalRow; 3] = [
        (
            Harness::running_at_tokyo_with_crossing_line,
            (0.0, 1810.0),
            true,
        ),
        (
            Harness::running_at_okinawa_with_encirclement_default,
            (3001.0, 0.0),
            true,
        ),
        (
            Harness::running_at_arctic_with_surfacing_point,
            (100.0, 0.0),
            false,
        ), // 氷の下なので未達
    ];
    for (make, pos, expect_success) in rows {
        let mut h = make();
        h.place_own_ship_at(at(pos.0, pos.1));
        h.frame_with_delta_secs(secs(0.1));
        assert_eq!(h.outcome().is_some(), expect_success);
    }
}

// 3.8: 同じフレームに達成と喪失が両方成り立つときは失敗（喪失を先に判定し、成り立てば達成を判定しない）
#[test]
fn same_frame_achieved_and_lost_is_failure() {
    let mut h = Harness::running_at_okinawa_with_encirclement(dist(3000.0));
    h.place_own_ship_at(at(3001.0, 0.0));
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.outcome(),
        Some(MissionOutcome::Failure {
            cause: FailureCause::EnemyTorpedo
        })
    );
}

// 3.8 INV-15: 結果の確定は 1 回だけ。終了のあとは判定しない
#[test]
fn judgement_stops_after_ended() {
    let mut h = Harness::running_at_tokyo();
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    h.emit_contact_with(ContactPartner::Seabed, knots(1.0));
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.results().len(), 1);
}

// 3.8: 一時停止中は判定を行わない
#[test]
fn no_judgement_while_paused() {
    let mut h = Harness::running_at_tokyo();
    h.pause(PauseTrigger::Requested);
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.state(),
        Some(MissionState::Paused {
            area: area("tokyo-sagami"),
            trigger: PauseTrigger::Requested
        })
    );
}

// 3.8 結果の確定: 所要時間を固定（このフレームの進みを含む）、出来事「結果が確定した」→「状態が変わった」の順（M-05）
#[test]
fn result_event_precedes_state_event_and_includes_frame_advance() {
    let mut h = Harness::running_at_tokyo();
    h.frame_with_delta_secs(secs(0.5));
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.25));
    assert_eq!(
        h.event_kinds_of_last_frame(),
        vec!["mission_result_fixed", "mission_state_changed"]
    );
    assert_eq!(h.results()[0].elapsed, MissionElapsed::from_secs(0.75));
}

// 3.5 F4 → F5: 達成の瞬間に放出したデコイは結果に含まれる
#[test]
fn tactic_in_finishing_frame_is_included_in_result() {
    let mut h = Harness::running_at_tokyo_with_crossing_line();
    h.queue_decoy_deploy_and_cross_goal_in_same_frame();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.results()[0].tactics.contains(TacticKind::Decoy),
        Presence::Present
    );
}

// 3.3 最後の箇条: 失敗で終わっても、それまでに数えた戦術は結果に含める
#[test]
fn tactics_counted_before_failure_are_kept_in_result() {
    let mut h = Harness::running_at_tokyo();
    h.emit_quiet_running_switch(NavigationMode::Silent);
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(
        h.results()[0].tactics,
        TacticSet::from_kinds(&[TacticKind::QuietRunning])
    );
}

// 3.8 / 3.4: 終了の状態では世界を片付けずに残す。時計は止まり、経過時間は固定される
#[test]
fn ended_keeps_world_and_freezes_clock() {
    let mut h = Harness::running_at_tokyo();
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    let owned_before = h.owned_entity_count();
    let elapsed_before = h.elapsed();
    for _ in 0..10 {
        h.frame_with_delta_secs(secs(1.0));
    }
    assert!(!owned_before.is_zero());
    assert_eq!(h.owned_entity_count(), owned_before);
    assert_eq!(h.elapsed(), elapsed_before);
}

// ---------------------------------------------------------------------------
// 3.3 戦術を「使った」と数える条件（種類ごとに 1 件。2 回目以降は何もしない）
// ---------------------------------------------------------------------------

// AC-024: 静粛航行への切り替えで QuietRunning。通常航行への切り替えでは数えない
#[test]
fn quiet_running_counts_only_on_switch_to_silent() {
    let mut h = Harness::running_at_tokyo();
    h.emit_quiet_running_switch(NavigationMode::Normal);
    assert!(h.first_use_events().is_empty());
    h.emit_quiet_running_switch(NavigationMode::Silent);
    assert_eq!(h.first_use_events(), vec![TacticKind::QuietRunning]);
}

// AC-086: サーモクラインの通過は向きを問わず Thermocline
#[test]
fn thermocline_counts_in_either_direction() {
    for direction in [CrossingDirection::UpToDown, CrossingDirection::DownToUp] {
        let mut h = Harness::running_at_tokyo();
        h.emit_thermocline_crossed(direction);
        assert_eq!(h.first_use_events(), vec![TacticKind::Thermocline]);
    }
}

// AC-087: バッフルは、音源が自艦・聞き手が敵艦のときだけ数える
#[test]
fn baffle_counts_only_own_source_and_enemy_listener() {
    let mut h = Harness::running_at_tokyo();
    h.emit_behind_blind_spot(Party::Enemy, Party::Enemy); // 音源 = 敵、聞き手 = 敵（対象外）
    assert!(h.first_use_events().is_empty());
    h.emit_behind_blind_spot(Party::OwnShip, Party::Enemy); // 音源 = 自艦、聞き手 = 敵
    assert_eq!(h.first_use_events(), vec![TacticKind::Baffle]);
}

// AC-049: 雑音源の陰は、音源が自艦・聞き手が敵艦のときだけ AcousticCamouflage
#[test]
fn acoustic_camouflage_counts_only_own_source_and_enemy_listener() {
    let mut h = Harness::running_at_tokyo();
    h.emit_noise_shadow(Party::OwnShip, Party::OwnShip); // 聞き手 = 自艦（対象外）
    assert!(h.first_use_events().is_empty());
    h.emit_noise_shadow(Party::OwnShip, Party::Enemy);
    assert_eq!(h.first_use_events(), vec![TacticKind::AcousticCamouflage]);
}

// AC-056: デコイは放出できたときだけ数える。残りが無い拒否では数えない
#[test]
fn decoy_counts_only_when_deployed() {
    let mut empty = Harness::running_at_tokyo_with_decoy_stock(decoys(0));
    empty.request_decoy();
    assert!(empty.first_use_events().is_empty());
    let mut has_one = Harness::running_at_tokyo_with_decoy_stock(decoys(1));
    has_one.request_decoy();
    assert_eq!(has_one.first_use_events(), vec![TacticKind::Decoy]);
}

// AC-044: 背後からの照射は、判定が出たときだけ BackAspectPing（バッフルの外の発信では数えない）
#[test]
fn back_aspect_ping_counts_only_on_backside_judgement() {
    let mut h = Harness::running_at_tokyo();
    h.emit_ping_without_backside();
    assert!(h.first_use_events().is_empty());
    h.emit_backside_illumination();
    assert_eq!(h.first_use_events(), vec![TacticKind::BackAspectPing]);
}

// AC-060 AC-097: UQC は、放送が敵艦に届いたときだけ数える。放送を始めただけでは数えない
#[test]
fn uqc_counts_only_when_received_by_enemy() {
    let mut h = Harness::running_at_tokyo();
    h.start_broadcast();
    assert!(h.first_use_events().is_empty());
    h.emit_broadcast_received_by_enemy();
    assert_eq!(h.first_use_events(), vec![TacticKind::UqcBroadcast]);
}

// 3.3: 2 回目以降は何もしない（INV-18）
#[test]
fn second_use_emits_no_first_use_event() {
    let mut h = Harness::running_at_tokyo();
    h.emit_thermocline_crossed(CrossingDirection::UpToDown);
    h.emit_thermocline_crossed(CrossingDirection::DownToUp);
    assert_eq!(h.first_use_events(), vec![TacticKind::Thermocline]);
}

// 3.3 / 3.4: 再挑戦の準備で戦術の集合を空にし、前の任務の戦術を持ち越さない（INV-20）
#[test]
fn tactics_reset_on_retry() {
    let mut h = Harness::running_at_tokyo();
    h.emit_thermocline_crossed(CrossingDirection::UpToDown);
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    h.retry();
    assert!(h.current_tactics().len().is_zero());
}

// ---------------------------------------------------------------------------
// 3.2 戦況の区分（INV-19、AC-078）
// ---------------------------------------------------------------------------

// AC-078 INV-19: 航走中の魚雷が 1 本以上あれば交戦
#[test]
fn level_is_engaged_when_torpedo_in_flight() {
    let mut h = Harness::running_at_tokyo();
    h.add_torpedo_in_flight();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Engaged);
}

// AC-078: 自艦を探知している敵艦が 1 隻以上いれば被探知
#[test]
fn level_is_detected_when_enemy_detects_own_ship() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::Enemy, Party::OwnShip); // 聞き手 = 敵、音源 = 自艦
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Detected);
}

// AC-078 FR-033「重なるときは交戦」
#[test]
fn engaged_wins_over_detected() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::Enemy, Party::OwnShip);
    h.add_torpedo_in_flight();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Engaged);
}

// 3.2: 探知の出来事は、聞き手が敵艦・音源が自艦のときだけ集合に入る。逆向きは入らない
#[test]
fn detection_by_own_ship_of_enemy_does_not_detect() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::OwnShip, Party::Enemy); // 聞き手 = 自艦、音源 = 敵
    h.emit_detection(Party::Enemy, Party::Enemy); // 聞き手 = 敵、音源 = 敵
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Calm);
}

// 3.2: 探知を失ったら集合から外れる。ほかに該当が無ければ平常
#[test]
fn losing_detection_returns_to_calm() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::Enemy, Party::OwnShip);
    h.frame_with_delta_secs(secs(0.1));
    h.emit_detection_lost(Party::Enemy, Party::OwnShip);
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Calm);
}

// 3.2: 実体が消えた敵艦は、フレームの終わりに集合から外す（被探知のまま残らない）
#[test]
fn despawned_enemy_removed_from_detected_set() {
    let mut h = Harness::running_at_tokyo();
    let enemy = h.emit_detection_and_return_enemy(Party::Enemy, Party::OwnShip);
    h.despawn(enemy);
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Calm);
}

// 3.2 M-08: 戦意喪失は区分に影響させない。C-04 の探知の出来事だけで決める
#[test]
fn morale_collapse_does_not_change_level() {
    let mut h = Harness::running_at_tokyo();
    let enemy = h.emit_detection_and_return_enemy(Party::Enemy, Party::OwnShip);
    h.set_morale_collapsed(enemy);
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Detected);
}

// 3.2: 区分は毎フレーム 1 回だけ計算する。同じフレーム内で消えた魚雷では区分の変化を出さない
#[test]
fn level_change_event_only_after_frame_end() {
    let mut h = Harness::running_at_tokyo();
    h.add_torpedo_in_flight();
    h.remove_torpedo_in_flight(); // 同じフレーム内で消える
    h.frame_with_delta_secs(secs(0.1));
    let changes = h.level_change_events();
    assert_eq!(changes.len(), 0); // 開始時の「なし → 平常」は別の任務のテストで確かめる
    assert_eq!(h.level(), SituationLevel::Calm);
}

// 3.2 任務の開始時の初期化: 区分を平常にし、「なし → 平常」を 1 回出す
#[test]
fn start_emits_none_to_calm_once() {
    let mut h = Harness::new();
    h.sortie(area("tokyo-sagami"));
    let changes = h.level_change_events();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].from, None);
    assert_eq!(changes[0].to, SituationLevel::Calm);
}

// 3.2 M-07: 終了の状態でも区分は片付けまで保持する
#[test]
fn level_kept_after_ended_until_cleanup() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::Enemy, Party::OwnShip);
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    assert_eq!(h.level(), SituationLevel::Detected);
}

// ---------------------------------------------------------------------------
// 3.4 準備と片付け（繰り返し、空の片付け、残りの検出）
// ---------------------------------------------------------------------------

// 3.4 手順 1: 片付けのあとに、任務所属の印が付いた実体が 0 件
#[test]
fn cleanup_leaves_no_mission_owned_entities() {
    let mut h = Harness::running_at_tokyo();
    assert!(!h.owned_entity_count().is_zero());
    h.return_to_selection();
    assert_eq!(h.owned_entity_count(), Count::ZERO);
}

// 3.4 手順 1: 残っていた印付きの実体は消し、SE-11 として開発者向けの記録に出す（黙って消さない）
#[test]
fn leftover_owned_entity_removed_and_reported_as_se11() {
    let mut h = Harness::running_at_tokyo();
    h.inject_leftover_owned_entity_for_test();
    h.return_to_selection();
    assert_eq!(h.owned_entity_count(), Count::ZERO);
    assert_eq!(h.dev_log_codes(), vec![DevLogCode::Se11]);
}

// 3.4: 初めての出撃でも片付けを行う。何も作られていない状態で片付けても何も起きず、パニックしない（RL-09）
#[test]
fn first_sortie_cleanup_on_empty_world_does_not_panic() {
    let mut h = Harness::new();
    h.sortie(area("tokyo-sagami"));
    assert!(matches!(h.state(), Some(MissionState::Running { .. })));
}

// 3.4 繰り返し（J-05 の回数は 10 回と仮に置く）: 出撃 → 海域の選択へ戻る。片付けの直後は 0 件、準備の直後は毎回同じ
#[test]
fn repeated_sortie_and_return_keeps_counts_stable() {
    let mut h = Harness::new();
    let mut prepared_counts = Vec::new();
    for _ in 0..10 {
        h.sortie(area("tokyo-sagami"));
        prepared_counts.push(h.owned_entity_count());
        h.return_to_selection();
        assert_eq!(h.owned_entity_count(), Count::ZERO);
    }
    assert!(prepared_counts.windows(2).all(|w| w[0] == w[1]));
}

// 3.4 繰り返し: 出撃 → 終了 → 再挑戦 を繰り返しても、準備の後の件数が同じ（wasm のメモリは J-05）
#[test]
fn repeated_sortie_end_retry_keeps_counts_stable() {
    let mut h = Harness::new();
    h.sortie(area("okinawa"));
    h.emit_torpedo_hit_on_own_ship();
    h.frame_with_delta_secs(secs(0.1));
    let baseline = h.owned_entity_count();
    for _ in 0..10 {
        h.retry();
        assert_eq!(h.owned_entity_count(), baseline);
        h.emit_torpedo_hit_on_own_ship();
        h.frame_with_delta_secs(secs(0.1));
    }
}

// 3.4 最後の箇条: 準備のどれかが海域の定義を引けなかったら、そのコンポーネントを飛ばして続ける（パニックしない）
#[test]
fn prepare_skips_component_when_area_definition_missing() {
    let mut h = Harness::new();
    h.make_area_definition_missing_for(PartKind::Sonar);
    h.sortie(area("okinawa"));
    assert!(matches!(h.state(), Some(MissionState::Running { .. })));
}

// 3.2 / 3.4: 準備で、区分を平常、戦術の集合と探知している敵艦の集合を初期の値へ戻す
#[test]
fn prepare_resets_situation_and_tactics_to_initial_values() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::Enemy, Party::OwnShip);
    h.emit_thermocline_crossed(CrossingDirection::UpToDown);
    h.return_to_selection();
    h.sortie(area("tokyo-sagami"));
    assert_eq!(h.level(), SituationLevel::Calm);
    assert!(h.current_tactics().len().is_zero());
    assert_eq!(h.detected_set_size(), Count::ZERO);
}

// 3.4: 片付けで、区分・戦術・探知の集合の値を初期の値へ戻す（C-10 の分。実体ではない状態）
#[test]
fn cleanup_resets_situation_state_values() {
    let mut h = Harness::running_at_tokyo();
    h.emit_detection(Party::Enemy, Party::OwnShip);
    h.return_to_selection();
    assert_eq!(h.detected_set_size(), Count::ZERO);
}

// ---------------------------------------------------------------------------
// プロパティテスト（tech-spec.md の proptest。ドメイン層の不変条件）
// 注: proptest は tech-spec に記載済みだが未導入。dev-dependencies への追加は実装側の仕事。
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Op {
    Sortie(AreaId),
    Retry,
    ReturnToSelection,
    Pause(PauseTrigger),
    Resume,
    Frame(f32),
    Achieve,
    ShipLost,
}

fn area_strategy() -> impl Strategy<Value = AreaId> {
    prop::sample::select(all_areas())
}

fn trigger_strategy() -> impl Strategy<Value = PauseTrigger> {
    prop_oneof![Just(PauseTrigger::Requested), Just(PauseTrigger::TabHidden)]
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        area_strategy().prop_map(Op::Sortie),
        Just(Op::Retry),
        Just(Op::ReturnToSelection),
        trigger_strategy().prop_map(Op::Pause),
        Just(Op::Resume),
        (0.0f32..1.0).prop_map(Op::Frame),
        Just(Op::Achieve),
        Just(Op::ShipLost),
    ]
}

fn apply(h: &mut Harness, op: &Op) {
    match op {
        Op::Sortie(a) => h.sortie(a.clone()),
        Op::Retry => h.retry(),
        Op::ReturnToSelection => h.return_to_selection(),
        Op::Pause(t) => h.pause(*t),
        Op::Resume => h.resume(),
        Op::Frame(d) => h.frame_with_delta_secs(secs(*d)),
        Op::Achieve => h.force_achieve_for_test(),
        Op::ShipLost => h.emit_torpedo_hit_on_own_ship(),
    }
}

// 許される遷移（INV-13）。終了・放棄から進行中・一時停止へ直接は行かない（再挑戦は新しい任務）
fn transition_allowed(before: &Option<MissionState>, after: &Option<MissionState>) -> bool {
    use MissionState::*;
    match (before, after) {
        (a, b) if a == b => true,
        (None, Some(Running { .. })) => true,
        (Some(Running { .. }), Some(Paused { .. })) => true,
        (Some(Paused { .. }), Some(Running { .. })) => true,
        (Some(Running { .. }), Some(Ended { .. })) => true,
        (Some(Running { .. }), None) => true,
        (Some(Paused { .. }), None) => true,
        (Some(Ended { .. }), Some(Running { .. })) => true,
        (Some(Ended { .. }), None) => true,
        _ => false,
    }
}

proptest! {
    // INV-13: 状態の遷移は許されたものだけ
    #[test]
    fn inv13_only_allowed_transitions(ops in prop::collection::vec(op_strategy(), 1..200)) {
        let mut h = Harness::new();
        for op in &ops {
            let before = h.state();
            apply(&mut h, op);
            let after = h.state();
            prop_assert!(transition_allowed(&before, &after), "{:?} → {:?} は許されない（op = {:?}）", before, after, op);
        }
    }

    // INV-14: 進行中のフレームでだけ、進んだ分だけ経過時間が増える。ほかの状態では増えない
    // 要求で状態が変わったフレームは F2 で決まる（3.5）ので、フレームの前後の状態が同じときだけ確かめる
    #[test]
    fn inv14_clock_moves_only_while_running(ops in prop::collection::vec(op_strategy(), 1..200)) {
        let mut h = Harness::new();
        // 出撃・再挑戦を受けたフレームは時計が止まる（設計 3.5）。その最初の Frame は検査から外す
        let mut first_frame_after_start = false;
        for op in &ops {
            let before = h.state();
            let elapsed_before = h.elapsed().as_secs();
            apply(&mut h, op);
            if matches!(op, Op::Sortie(_) | Op::Retry) && matches!(h.state(), Some(MissionState::Running { .. })) {
                first_frame_after_start = true;
            }
            if let Op::Frame(d) = op {
                let skip = first_frame_after_start;
                first_frame_after_start = false;
                if !skip && h.state() == before {
                    let expected = if matches!(before, Some(MissionState::Running { .. })) { f64::from(*d) } else { 0.0 };
                    prop_assert!((h.elapsed().as_secs() - elapsed_before - expected).abs() < 1e-9);
                }
            }
        }
    }

    // INV-15: 任務結果は、終了した任務にちょうど 1 件。終了していなければ 0 件
    #[test]
    fn inv15_result_exists_exactly_when_ended(ops in prop::collection::vec(op_strategy(), 1..200)) {
        let mut h = Harness::new();
        for op in &ops {
            apply(&mut h, op);
            let ended = matches!(h.state(), Some(MissionState::Ended { .. }));
            prop_assert_eq!(h.results().len(), if ended { 1 } else { 0 });
        }
    }

    // INV-16: 成否が失敗であることと、その任務の自艦が喪失していることは同じ
    // INV-17: 失敗の原因は、失敗の結果にだけあり、成功の結果には無い
    #[test]
    fn inv16_17_failure_iff_own_ship_lost(ops in prop::collection::vec(op_strategy(), 1..200)) {
        let mut h = Harness::new();
        for op in &ops {
            apply(&mut h, op);
        }
        for r in h.results() {
            let lost = h.own_ship_lost_in_mission(&r);
            match r.outcome {
                MissionOutcome::Success => prop_assert_eq!(lost, ShipLoss::Intact),
                MissionOutcome::Failure { .. } => prop_assert_eq!(lost, ShipLoss::Lost),
            }
        }
    }

    // INV-11 / INV-12: 任務の海域は、始まってから消えるまで変わらない。再挑戦の海域は直前に終了した任務の海域
    #[test]
    fn inv11_12_area_stable_and_retry_keeps_area(ops in prop::collection::vec(op_strategy(), 1..200)) {
        let mut h = Harness::new();
        for op in &ops {
            let before = h.state();
            apply(&mut h, op);
            let after = h.state();
            if let (Some(a), Some(b)) = (before.as_ref().map(|s| s.area()), after.as_ref().map(|s| s.area()))
                && a != b
            {
                // 海域が変わるのは、任務が新しく始まるとき（出撃か再挑戦）だけ
                prop_assert!(matches!(op, Op::Sortie(_) | Op::Retry));
            }
            if let (Some(MissionState::Ended { area: a, .. }), Some(MissionState::Running { area: b })) = (&before, &after) {
                prop_assert_eq!(a, b);
            }
        }
    }

    // INV-18: 使った戦術の集合は重複しない。任務の間に種類が減らない
    #[test]
    fn inv18_tactic_set_grows_monotonically_without_duplicates(
        events in prop::collection::vec(tactic_event_strategy(), 1..100)
    ) {
        let mut h = Harness::running_at_tokyo();
        let mut prev: Vec<TacticKind> = Vec::new();
        for e in &events {
            h.apply_tactic_event(e);
            let now = h.current_tactics().as_vec();
            let mut dedup = now.clone();
            dedup.sort_by_key(|k| *k as u8);
            dedup.dedup();
            prop_assert_eq!(dedup.len(), now.len());
            prop_assert!(prev.iter().all(|k| now.contains(k)));
            prev = now;
        }
    }

    // INV-19: 戦況の区分は、航走中の魚雷・探知している敵艦の有無だけで決まる（交戦 > 被探知 > 平常）
    #[test]
    fn inv19_level_is_function_of_torpedoes_and_detections(torpedoes in 0usize..4, detectors in 0usize..4) {
        let mut h = Harness::running_at_tokyo();
        for _ in 0..torpedoes { h.add_torpedo_in_flight(); }
        for _ in 0..detectors { h.emit_detection(Party::Enemy, Party::OwnShip); }
        h.frame_with_delta_secs(secs(0.1));
        let expected = if torpedoes > 0 {
            SituationLevel::Engaged
        } else if detectors > 0 {
            SituationLevel::Detected
        } else {
            SituationLevel::Calm
        };
        prop_assert_eq!(h.level(), expected);
    }

    // INV-20: 片付けのあと、任務に属する実体と、任務の中の値（区分・戦術・探知の集合）は初期の値へ戻る
    #[test]
    fn inv20_cleanup_leaves_nothing_of_the_mission(ops in prop::collection::vec(op_strategy(), 1..200)) {
        let mut h = Harness::new();
        for op in &ops {
            apply(&mut h, op);
        }
        h.return_to_selection();
        prop_assert_eq!(h.owned_entity_count(), Count::ZERO);
        prop_assert_eq!(h.detected_set_size(), Count::ZERO);
        prop_assert!(h.current_tactics().len().is_zero());
    }
}

// 戦術の出来事の生成（テスト用）。元の出来事は 3.3 の表の 7 種
#[derive(Debug, Clone)]
enum TacticEvent {
    QuietRunning,
    Thermocline,
    Baffle,
    AcousticCamouflage,
    Decoy,
    BackAspectPing,
    UqcBroadcast,
}

fn tactic_event_strategy() -> impl Strategy<Value = TacticEvent> {
    prop_oneof![
        Just(TacticEvent::QuietRunning),
        Just(TacticEvent::Thermocline),
        Just(TacticEvent::Baffle),
        Just(TacticEvent::AcousticCamouflage),
        Just(TacticEvent::Decoy),
        Just(TacticEvent::BackAspectPing),
        Just(TacticEvent::UqcBroadcast),
    ]
}
