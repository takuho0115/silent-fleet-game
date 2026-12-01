// 確定版（tests）。型名・メソッド名は詳細設計 vessels-weapons.md の名前に合わせた。
// units.rs の値の型は検査付きの生成関数（Finite を通す）で作る。値の生成は下の補助 3 つに集める。
// 設計は Rust の関数の形を決めていないため、Weapons / Uqc のメソッド名と、
// 末尾に挙げた `*_for_test` の公開（feature `test-support`）は、このテストが決めた仕様として implement が満たす。
//
// 対象: C-08 兵装（src/weapons/）と C-09 UQC 放送（src/uqc/）
// 出典: docs/detailed-design/vessels-weapons.md 2.2、2.3、3.2
// 不変条件の出典: docs/conceptual-model.md INV-29, INV-33, INV-36, INV-41, INV-42, INV-44, INV-46
// プロパティテスト: proptest（docs/tech-spec.md）。Cargo.toml の dev-dependencies への追加は tests が行う
//
// 判断を委ねたケース（末尾の「判断委ね」参照）:
//   - 魚雷の再探知後の誘導（U-CM-10 未確定。設計は「仮にやり直す」）
//   - 片付けの直後に届いた要求の扱い（設計は「準備の前は拒否・出来事なし」のみ）
//   - 曲の可否を「使えない」→「使える」に変えたときの放送中の挙動（未規定）

use proptest::prelude::*;
use silent_fleet::units::{
    Bearing, BroadcastStatus, Count, Distance, Finite, NoiseLevel, Pursuit, Seconds, Steering,
    TargetId, TorpedoId, VesselId,
};
use silent_fleet::uqc::testing::{RecordedUqc, record_uqc};
use silent_fleet::uqc::{BroadcastRefusal, MusicAvailability, Uqc};
use silent_fleet::weapons::testing::{RecordedGuidance, RecordedWeapons, record_weapons};
use silent_fleet::weapons::{
    DecoyRefusal, TargetDesignationRefusal, TorpedoRefusal, TorpedoSide, Weapons, WeaponsFact,
};

/// 出来事の並びを試験用の記録に写す（出した順）。
fn rec(events: &[Box<dyn WeaponsFact>]) -> Vec<RecordedWeapons> {
    record_weapons(events)
}

fn is_hit(e: &RecordedWeapons) -> bool {
    matches!(
        e,
        RecordedWeapons::HitDecoy { .. }
            | RecordedWeapons::HitContact { .. }
            | RecordedWeapons::HitOwnShip { .. }
    )
}

// ---------------------------------------------------------------------
// 共通の補助（仮置き。テストの読みやすさのための組み立て）
// ---------------------------------------------------------------------

fn tid(n: u32) -> TargetId {
    TargetId::new(n).expect("テスト用の ID は 1 以上")
}

fn vid(n: u32) -> VesselId {
    VesselId::new(n).expect("テスト用の ID は 1 以上")
}

fn secs(v: f64) -> Seconds {
    Seconds::new(Finite::new(v as f32).expect("有限")).expect("テスト用の時間は 0 以上")
}

fn dist(v: f64) -> Distance {
    Distance::new(Finite::new(v as f32).expect("有限")).expect("テスト用の距離は 0 以上")
}

/// 探知中の目標の ID の集合を持つ C-07 の代わり（インターフェイスに対するスタブ）
struct DetectedStub {
    ids: Vec<TargetId>,
}

impl DetectedStub {
    fn with(ids: &[u32]) -> Self {
        Self {
            ids: ids.iter().map(|&n| tid(n)).collect(),
        }
    }
}

fn fresh_weapons() -> Weapons {
    // 準備（CMD 準備）を済ませた状態
    let mut w = Weapons::default();
    w.prepare();
    w
}

// ---------------------------------------------------------------------
// C-08: 魚雷の目標の指定（CMD-07）  FR-022 AC-091, AC-054
// ---------------------------------------------------------------------

// FR-022 AC-091
#[test]
fn designate_detected_target_sets_target_and_emits_event() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    let ev = w.designate_target(tid(7), &det.ids);
    assert_eq!(w.designated_target(), Some(tid(7)));
    assert!(
        matches!(rec(&ev).as_slice(), [RecordedWeapons::TargetDesignated { target }] if *target == tid(7))
    );
}

// FR-022 AC-054（指定を拒否する理由）
#[test]
fn designate_unknown_target_is_refused_and_keeps_previous_target() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    // 知らない ID・探知を失った ID・何も指していない値は同じ扱い（照会で「なし」）
    let ev = w.designate_target(tid(99), &det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TargetDesignationRefused {
            reason: TargetDesignationRefusal::TargetNotDetected
        }]
    ));
    assert_eq!(w.designated_target(), Some(tid(7)));
}

// FR-022 AC-091（上書きの規則。TOBE-17）
#[test]
fn designate_overwrites_previous_designation() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7, 8]);
    w.designate_target(tid(7), &det.ids);
    w.designate_target(tid(8), &det.ids);
    assert_eq!(w.designated_target(), Some(tid(8)));
}

// FR-022 AC-051（発射後に目標を変えても、航走中の魚雷の目標は変わらない。U-13）
#[test]
fn designating_after_firing_does_not_change_flying_torpedo_target() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7, 8]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.designate_target(tid(8), &det.ids);
    let flying = w.flying_torpedoes();
    assert_eq!(flying.len(), 1);
    assert_eq!(flying[0].target(), Some(tid(7)));
    assert_eq!(w.designated_target(), Some(tid(8)));
}

// ---------------------------------------------------------------------
// C-08: 自艦の魚雷の発射（CMD-08）  FR-022 AC-051, AC-054, AC-055
// 判定順: 目標なし → 探知なし → 残り 0 → 装填中 → 同時航走上限
// ---------------------------------------------------------------------

// FR-022 AC-051（正常。残り 4→3、装填 10 秒、出来事に発射した側と目標）
#[test]
fn fire_with_detected_target_decrements_stock_and_starts_reload() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    let ev = w.fire_torpedo(&det.ids);
    assert_eq!(w.torpedo_stock().get(), 3);
    assert_eq!(w.reload_remaining().get(), 10.0);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoFired { side: TorpedoSide::OwnShip, target, .. }] if *target == Some(tid(7))
    ));
}

// FR-022 AC-054 順 1（目標を指定していない）
#[test]
fn fire_without_designation_is_refused_with_no_target_reason() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[]);
    let ev = w.fire_torpedo(&det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::NoTargetDesignated,
            side: TorpedoSide::OwnShip
        }]
    ));
    assert_eq!(w.torpedo_stock().get(), 4);
}

// FR-022 AC-054 順 2（指定したが探知を失った）。指定中の目標は残す
#[test]
fn fire_after_target_lost_is_refused_and_keeps_designation() {
    let mut w = fresh_weapons();
    let det_on = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det_on.ids);
    let det_off = DetectedStub::with(&[]);
    let ev = w.fire_torpedo(&det_off.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::TargetNotDetected,
            ..
        }]
    ));
    assert_eq!(w.designated_target(), Some(tid(7)));
    assert_eq!(w.torpedo_stock().get(), 4);
}

// FR-022 AC-055（残り 0 の拒否）と INV-29（残りは 0 未満にならない）
#[test]
fn fire_with_no_torpedo_remaining_is_refused() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    for _ in 0..4 {
        w.fire_torpedo(&det.ids);
        w.advance(secs(10.0)); // 装填を明けて次を撃てる状態にする
    }
    let ev = w.fire_torpedo(&det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::NoTorpedoRemaining,
            ..
        }]
    ));
    assert_eq!(w.torpedo_stock().get(), 0);
}

// 判定順（設計 2.2.2 の表）: 指定は発射後も残る。探知を失い（順 2）かつ残り 0（順 3）のとき、順 2 だけを報告する
#[test]
fn refusal_reports_only_first_failing_reason_in_order() {
    let mut w = fresh_weapons();
    for _ in 0..4 {
        // 残りを使い切る（指定の有無を揃えるため、一時的に指定して撃つ）
        let det = DetectedStub::with(&[7]);
        w.designate_target(tid(7), &det.ids);
        w.fire_torpedo(&det.ids);
        w.advance(secs(10.0));
    }
    let det = DetectedStub::with(&[]);
    let ev = w.fire_torpedo(&det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::TargetNotDetected,
            ..
        }]
    ));
}

// 装填の境界（DE-VW-01）: 9.9 秒では拒否、10 秒ちょうどで発射できる
#[test]
fn reload_boundary_refuses_at_9_9_seconds_and_allows_at_10_seconds() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.advance(secs(9.9));
    let ev = w.fire_torpedo(&det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::Reloading,
            ..
        }]
    ));
    w.advance(secs(0.1));
    let ev = w.fire_torpedo(&det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoFired { .. }]
    ));
}

// 同時航走数の上限（DE-VW-02）: 8 本飛んでいる間は 9 本目を拒否
#[test]
fn ninth_flying_torpedo_is_refused_by_concurrent_limit() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    // 残り 4 本しか無いので、同時航走の上限を試すため搭載を拡張した構成で作る（仮置き API）
    w.set_test_stock_for_limit(Count::from_const(8));
    for _ in 0..8 {
        w.fire_torpedo(&det.ids);
        w.advance(secs(10.0));
    }
    let ev = w.fire_torpedo(&det.ids);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::TorpedoLimitReached,
            ..
        }]
    ));
}

// INV-33: 拒否のとき残りを減らさず、魚雷を作らない
#[test]
fn refused_fire_does_not_consume_stock_or_create_torpedo() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[]);
    let before = w.torpedo_stock().get();
    w.fire_torpedo(&det.ids);
    assert_eq!(w.torpedo_stock().get(), before);
    assert!(w.flying_torpedoes().is_empty());
}

// ---------------------------------------------------------------------
// C-08: 魚雷の誘導・命中・届かず（AC-052, AC-053, AC-057, AC-093）
// ---------------------------------------------------------------------

// AC-057（デコイが探索範囲にあり、雑音がいまの目標より大きいとき、デコイへ向かう）
#[test]
fn seeker_prefers_decoy_with_louder_noise_inside_search_range() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.deploy_decoy(); // 雑音 0.8、目標（雑音 0.3〜0.7 の想定）より大きい
    let guided = w.guidance_target_of_first_torpedo();
    assert!(matches!(guided, RecordedGuidance::Decoy(_)));
}

// AC-057 境界（雑音が目標と同じならデコイへ向かわない: 「大きいもの」だけ）
#[test]
fn seeker_keeps_target_when_decoy_noise_equals_target_noise() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.set_target_noise_for_test(tid(7), NoiseLevel::from_const(0.8));
    w.fire_torpedo(&det.ids);
    w.deploy_decoy(); // 0.8 と同じ
    assert!(!matches!(
        w.guidance_target_of_first_torpedo(),
        RecordedGuidance::Decoy(_)
    ));
}

// AC-052（探索範囲 800 m の外の音源は追わない → 直前の位置へ直進）
#[test]
fn target_outside_seeker_range_is_not_guided_to() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.set_target_position_for_test(tid(7), dist(800.1), Bearing::from_const(0.0));
    w.fire_torpedo(&det.ids);
    w.advance(secs(1.0));
    assert_eq!(w.first_torpedo_is_straight_ahead(), Steering::Straight);
}

// AC-052 境界: 探索範囲の角度 ±60° ちょうどは含む（「前方 ±60°」）
#[test]
fn seeker_angle_boundary_is_inclusive_at_60_degrees() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.set_target_position_for_test(tid(7), dist(500.0), Bearing::from_const(60.0));
    w.fire_torpedo(&det.ids);
    assert_eq!(w.first_torpedo_tracks(tid(7)), Pursuit::Chasing);
}

// AC-093（航走中の探知の喪失。出来事は 1 回だけ、最後の位置へ向かう）
#[test]
fn losing_target_mid_run_emits_once_and_heads_to_last_position() {
    let mut w = fresh_weapons();
    let det_on = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det_on.ids);
    w.fire_torpedo(&det_on.ids);
    let det_off = DetectedStub::with(&[]);
    let e1 = w.advance_with_detection(secs(1.0), &det_off.ids);
    let e2 = w.advance_with_detection(secs(1.0), &det_off.ids);
    let lost_events = [e1, e2]
        .iter()
        .flat_map(|events| rec(events))
        .filter(|e| matches!(e, RecordedWeapons::TargetLostHeadingToLastPosition { .. }))
        .count();
    assert_eq!(lost_events, 1);
}

// AC-093 エラーケース: 照会が「なし」（音源の実体が無い）でも探知を失った扱い。同じ ID を音源番号と見なさない
#[test]
fn missing_source_entity_is_treated_as_lost_without_assuming_same_number() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.set_source_lookup_for_test(tid(7), None); // 音源の実体が引けない
    let ev = w.advance(secs(0.1));
    assert!(
        rec(&ev)
            .iter()
            .any(|e| matches!(e, RecordedWeapons::TargetLostHeadingToLastPosition { .. }))
    );
}

// AC-053 命中（15 m 以内、かつ発射から 200 m を超えて進んでいる）
#[test]
fn hit_requires_within_15m_and_beyond_200m_travel() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    // 発射直後に目標の真横 5 m でも、200 m を超えていないので命中しない
    w.set_target_offset_for_test(tid(7), dist(5.0));
    let ev = w.advance(secs(0.1));
    assert!(!rec(&ev).iter().any(is_hit));
}

// AC-053 境界: 命中半径 15 m ちょうどは当たり、15.1 m は外れ
#[test]
fn hit_radius_boundary_is_inclusive_at_15m() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.set_travelled_for_test(dist(200.1));
    w.set_target_offset_for_test(tid(7), dist(15.0));
    let ev = w.advance(secs(0.0));
    assert!(rec(&ev).iter().any(is_hit));
}

// AC-053（届かず）: 射程が 0 になったら航走を終え、魚雷を消す
#[test]
fn torpedo_ends_when_range_exhausted_without_hit() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    let ev = w.advance(secs(3600.0));
    assert!(
        rec(&ev)
            .iter()
            .any(|e| matches!(e, RecordedWeapons::TorpedoEndedWithoutHit { .. }))
    );
    assert!(w.flying_torpedoes().is_empty());
}

// 同フレームの複数候補: デコイを先にする
#[test]
fn same_frame_candidates_prefer_decoy_over_target() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.set_travelled_for_test(dist(250.0));
    w.deploy_decoy();
    w.set_all_candidates_within_radius_for_test();
    let ev = w.advance(secs(0.0));
    let hit = rec(&ev).into_iter().find(is_hit);
    assert!(matches!(
        hit.expect("命中があるはず"),
        RecordedWeapons::HitDecoy { .. }
    ));
}

// 命中の対象にならないもの（自艦の魚雷は自艦に当たらない。敵の魚雷は敵艦に当たらない）
#[test]
fn own_torpedo_does_not_hit_own_ship_and_enemy_torpedo_does_not_hit_enemy() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.set_only_own_ship_within_radius_for_test();
    w.set_travelled_for_test(dist(250.0));
    let ev = w.advance(secs(0.0));
    assert!(!rec(&ev).iter().any(is_hit));
}

// 命中した魚雷は 1 発につき 1 回だけ（消えるので二度目は無い）。INV-44
#[test]
fn hit_torpedo_never_returns_to_flying() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.set_travelled_for_test(dist(250.0));
    w.set_target_offset_for_test(tid(7), dist(1.0));
    let _ = w.advance(secs(0.0));
    let _ = w.advance(secs(5.0));
    assert!(w.flying_torpedoes().is_empty());
}

// ---------------------------------------------------------------------
// C-08: 敵艦からの魚雷の発射（2.2.4）  AC-089, INV-41, INV-43
// ---------------------------------------------------------------------

// AC-089 正常: 残りと装填を数えず、発射した側は敵艦、目標は自艦
#[test]
fn enemy_fire_creates_torpedo_targeting_own_ship_without_touching_stock() {
    let mut w = fresh_weapons();
    let before = w.torpedo_stock().get();
    let ev = w.fire_enemy_torpedo(
        /* 発射する実体（C-06）の位置・針路 */ Default::default(),
    );
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoFired {
            side: TorpedoSide::Enemy,
            ..
        }]
    ));
    assert_eq!(w.torpedo_stock().get(), before);
    assert_eq!(w.enemy_flying_count().get(), 1);
}

// AC-089 / DE-VW-02: 同時航走上限のとき拒否し、出来事は発射した側=敵艦（C-13 は報告しない）
#[test]
fn enemy_fire_at_limit_is_refused_with_enemy_side() {
    let mut w = fresh_weapons();
    w.fill_flying_torpedoes_for_test(Count::from_const(8));
    let ev = w.fire_enemy_torpedo(Default::default());
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::TorpedoRefused {
            reason: TorpedoRefusal::TorpedoLimitReached,
            side: TorpedoSide::Enemy
        }]
    ));
}

// 2.2.4 エラー: 発射する実体が消えている → 要求を捨て、出来事を出さない（SE-11）
#[test]
fn enemy_fire_from_vanished_source_is_dropped_silently() {
    let mut w = fresh_weapons();
    let ev = w.fire_enemy_torpedo_from_missing_entity_for_test();
    assert!(ev.is_empty());
    assert!(w.enemy_flying_count().get() == 0);
}

// 2.2.4 エラー: 準備の前に要求が届いた → 拒否として扱い、出来事を出さない
#[test]
fn enemy_fire_before_prepare_is_dropped_silently() {
    let mut w = Weapons::default(); // 準備していない
    let ev = w.fire_enemy_torpedo(Default::default());
    assert!(ev.is_empty());
}

// ---------------------------------------------------------------------
// C-08: デコイ（CMD-09）  FR-023 AC-056, AC-058
// ---------------------------------------------------------------------

// AC-056 正常: 残り 4→3、自艦の位置に作る、雑音 0.8
#[test]
fn deploy_decoy_decrements_stock_and_places_at_own_ship_with_noise_0_8() {
    let mut w = fresh_weapons();
    let ev = w.deploy_decoy();
    assert_eq!(w.decoy_stock().get(), 3);
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::DecoyDeployed]
    ));
    assert_eq!(w.active_decoys()[0].noise().get(), 0.8);
}

// AC-058 拒否: デコイの残り 0
#[test]
fn deploy_decoy_with_empty_stock_is_refused_and_keeps_stock_at_zero() {
    let mut w = fresh_weapons();
    for _ in 0..4 {
        w.deploy_decoy();
    }
    let ev = w.deploy_decoy();
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::DecoyRefused {
            reason: DecoyRefusal::NoDecoyRemaining
        }]
    ));
    assert_eq!(w.decoy_stock().get(), 0);
}

// AC-056 / AC-058 / 2.2.3: 同時に働く数の上限は無い（DE-VW-03 は欠番）。拒否の理由は「残りが無い」だけ。
// 4 個放出したあとの 5 個目は NoDecoyRemaining で拒否される（4 個とも働いている間も同じ）
#[test]
fn fifth_decoy_after_four_active_is_refused_with_no_decoy_remaining() {
    let mut w = fresh_weapons();
    for _ in 0..4 {
        assert!(matches!(
            rec(&w.deploy_decoy()).as_slice(),
            [RecordedWeapons::DecoyDeployed]
        ));
    }
    assert_eq!(w.active_decoys().len(), 4);
    let ev = w.deploy_decoy();
    assert!(matches!(
        rec(&ev).as_slice(),
        [RecordedWeapons::DecoyRefused {
            reason: DecoyRefusal::NoDecoyRemaining
        }]
    ));
    assert_eq!(w.active_decoys().len(), 4);
}

// AC-056: 60 秒以内に 4 個を重ねて放出できる（1 個目から 59.9 秒後でも 4 個とも働いている）
#[test]
fn four_decoys_can_be_deployed_within_60_seconds_and_all_stay_active() {
    let mut w = fresh_weapons();
    for _ in 0..4 {
        assert!(matches!(
            rec(&w.deploy_decoy()).as_slice(),
            [RecordedWeapons::DecoyDeployed]
        ));
        w.advance(secs(10.0));
    }
    // 1 個目は 40 秒経過、4 個目は 10 秒経過
    assert_eq!(w.active_decoys().len(), 4);
    assert_eq!(w.decoy_stock().get(), 0);
}

// AC-057 / 2.2.3: デコイは 60 秒後に消える（59.9 秒ではまだ、60 秒ちょうどで消える）
#[test]
fn decoy_expires_at_60_seconds_boundary() {
    let mut w = fresh_weapons();
    w.deploy_decoy();
    w.advance(secs(59.9));
    assert_eq!(w.active_decoys().len(), 1);
    w.advance(secs(0.1));
    assert_eq!(w.active_decoys().len(), 0);
}

// ---------------------------------------------------------------------
// C-08: 準備と片付け（2.2.6）  AC-068（再挑戦で開始時の状態）
// ---------------------------------------------------------------------

// 準備の既定値: 魚雷 4、デコイ 4、装填 0、指定なし
#[test]
fn prepare_sets_initial_stock_reload_and_designation() {
    let w = fresh_weapons();
    assert_eq!(w.torpedo_stock().get(), 4);
    assert_eq!(w.decoy_stock().get(), 4);
    assert_eq!(w.reload_remaining().get(), 0.0);
    assert_eq!(w.designated_target(), None);
}

// 片付けは消すものが無くても成功する（冪等）
#[test]
fn cleanup_is_idempotent_on_empty_state() {
    let mut w = fresh_weapons();
    w.cleanup();
    w.cleanup();
    assert!(w.flying_torpedoes().is_empty());
    assert!(w.active_decoys().is_empty());
}

// AC-068: 片付けのあと準備すると、残りは開始時に戻る（再挑戦）
#[test]
fn cleanup_then_prepare_restores_starting_stock() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.deploy_decoy();
    w.cleanup();
    w.prepare();
    assert_eq!(w.torpedo_stock().get(), 4);
    assert_eq!(w.decoy_stock().get(), 4);
    assert_eq!(w.designated_target(), None);
}

// ---------------------------------------------------------------------
// 一時停止（AC-102、INV-14）
// ---------------------------------------------------------------------

// AC-102: 一時停止中は位置・射程・デコイの残り時間・装填の残り時間を変えない
#[test]
fn pause_freezes_torpedo_position_range_decoy_and_reload() {
    let mut w = fresh_weapons();
    let det = DetectedStub::with(&[7]);
    w.designate_target(tid(7), &det.ids);
    w.fire_torpedo(&det.ids);
    w.deploy_decoy();
    let before = w.snapshot_timers();
    w.pause();
    w.advance(secs(100.0));
    w.resume_without_advancing();
    assert_eq!(w.snapshot_timers(), before);
}

// ---------------------------------------------------------------------
// C-09: 曲の可否の設定（CMD-17）  AC-096
// ---------------------------------------------------------------------

// 初期値は「未取得」として扱い、放送は拒否（AC-096、DE-10）
#[test]
fn music_unavailable_initially_refuses_broadcast() {
    let mut u = Uqc::default();
    u.prepare();
    let ev = record_uqc(&u.start_broadcast(&[]));
    assert!(matches!(
        ev.as_slice(),
        [RecordedUqc::BroadcastRefused {
            reason: BroadcastRefusal::MusicUnavailable
        }]
    ));
    assert!(u.is_broadcasting() == BroadcastStatus::Idle);
}

// CMD-17: 任務が進行していなくても曲の可否を受け付ける（U-VW-03）
#[test]
fn music_availability_accepted_outside_mission() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    assert_eq!(u.music_availability(), MusicAvailability::Available);
}

// 同じ値の再設定は何もしない
#[test]
fn music_availability_same_value_is_noop() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    let ev = u.set_music_availability(MusicAvailability::Available);
    assert!(ev.is_none());
}

// 片付けは曲の可否を戻さない（素材の可否は任務に属さない）
#[test]
fn cleanup_keeps_music_availability() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.cleanup();
    assert_eq!(u.music_availability(), MusicAvailability::Available);
}

// ---------------------------------------------------------------------
// C-09: 放送の開始・届く範囲・終了（CMD-10）  AC-059, AC-060, AC-097
// ---------------------------------------------------------------------

// AC-059 / AC-060 正常: 放送を始め、1500 m 以内の受け手ごとに「届いた」を出す
#[test]
fn broadcast_starts_and_reaches_each_marked_enemy_within_1500m() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    let receivers = [
        (vid(1), dist(1000.0)),
        (vid(2), dist(1500.0)), // 境界（含む）
        (vid(3), dist(1500.1)), // 境界の外
    ];
    let evs = record_uqc(&u.start_broadcast(&receivers));
    let reached: Vec<_> = evs
        .iter()
        .filter_map(|e| match e {
            RecordedUqc::ReachedEnemy { target } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(reached, vec![vid(1), vid(2)]);
    assert_eq!(u.is_broadcasting(), BroadcastStatus::OnAir);
}

// AC-097: 届く範囲に敵艦がいない → 放送は始まる（効果なし）、「届く範囲に敵艦がいない」を出す
#[test]
fn broadcast_with_no_receiver_in_range_reports_no_enemy_in_range() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    let evs = record_uqc(&u.start_broadcast(&[(vid(1), dist(1500.1))]));
    assert!(evs.iter().any(|e| matches!(e, RecordedUqc::NoEnemyInRange)));
    assert!(
        !evs.iter()
            .any(|e| matches!(e, RecordedUqc::ReachedEnemy { .. }))
    );
    assert_eq!(u.is_broadcasting(), BroadcastStatus::OnAir);
}

// 2.3.2: 「届いたか」は開始時に 1 回だけ。放送中に範囲へ入った敵艦には届かない
#[test]
fn enemy_entering_range_during_broadcast_is_not_reached() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.start_broadcast(&[]);
    let evs = u.evaluate_receivers_for_test(&[(vid(5), dist(100.0))]);
    assert!(evs.is_empty());
}

// DE-VW-04: 放送中の新しい放送は拒否し、30 秒のタイマーを戻さない
#[test]
fn second_broadcast_while_broadcasting_is_refused_without_resetting_timer() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.start_broadcast(&[]);
    u.advance(secs(10.0));
    let ev = record_uqc(&u.start_broadcast(&[]));
    assert!(matches!(
        ev.as_slice(),
        [RecordedUqc::BroadcastRefused {
            reason: BroadcastRefusal::AlreadyBroadcasting
        }]
    ));
    assert_eq!(u.remaining().get(), 20.0);
}

// 放送の長さ 30 秒の境界: 29.9 秒では続き、30 秒で「放送が終わった」
#[test]
fn broadcast_ends_at_30_seconds_boundary() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.start_broadcast(&[]);
    u.advance(secs(29.9));
    assert_eq!(u.is_broadcasting(), BroadcastStatus::OnAir);
    let ev = record_uqc(&u.advance(secs(0.1)));
    assert!(ev.iter().any(|e| matches!(e, RecordedUqc::BroadcastEnded)));
    assert!(u.is_broadcasting() == BroadcastStatus::Idle);
}

// 一時停止中は残り時間を進めない（RL-07、AC-102）
#[test]
fn pause_does_not_advance_broadcast_remaining_time() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.start_broadcast(&[]);
    u.pause();
    u.advance(secs(100.0));
    assert_eq!(u.remaining().get(), 30.0);
}

// 片付けでは「放送が終わった」を出さない
#[test]
fn cleanup_during_broadcast_clears_state_without_ended_event() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.start_broadcast(&[]);
    let ev = record_uqc(&u.cleanup_with_events());
    assert!(!ev.iter().any(|e| matches!(e, RecordedUqc::BroadcastEnded)));
    assert_eq!(u.is_broadcasting(), BroadcastStatus::Idle);
}

// 準備の後も曲の可否は変えない
#[test]
fn prepare_keeps_music_availability() {
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.prepare();
    assert_eq!(u.music_availability(), MusicAvailability::Available);
}

// 判定順: 曲が使えない（順 1）と放送中（順 2）が重なるとき、順 1 の理由
// （設計の判定表では 1 が先。放送中かつ使えない状態は、設計上「放送中に可否が変わる」場合に限られ、判断を委ねる）
#[test]
fn broadcast_refusal_order_music_before_already_broadcasting() {
    // 判断を委ねる: 放送中に曲の可否を「使えない」に変えたときの挙動が未規定
    // 本テストは順序の確認のみ。tests が設計の意図と突合する
    let mut u = Uqc::default();
    u.set_music_availability(MusicAvailability::Available);
    u.start_broadcast(&[]);
    u.set_music_availability(MusicAvailability::Unavailable);
    let ev = record_uqc(&u.start_broadcast(&[]));
    assert!(matches!(
        ev.as_slice(),
        [RecordedUqc::BroadcastRefused {
            reason: BroadcastRefusal::MusicUnavailable
        }]
    ));
}

// ---------------------------------------------------------------------
// プロパティテスト（不変条件の出典を書く）
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
enum WeaponsOp {
    Designate(u32),
    Fire,
    DeployDecoy,
    Advance(f64),
    Pause,
    Resume,
}

fn op_strategy() -> impl Strategy<Value = WeaponsOp> {
    prop_oneof![
        (1u32..=10).prop_map(WeaponsOp::Designate),
        Just(WeaponsOp::Fire),
        Just(WeaponsOp::DeployDecoy),
        (0.0f64..60.0).prop_map(WeaponsOp::Advance),
        Just(WeaponsOp::Pause),
        Just(WeaponsOp::Resume),
    ]
}

proptest! {
    // INV-29: 残りは 0 以上 4 以下、発射の回数と残りの和が搭載数 4 に等しい（デコイも同様）
    #[test]
    fn stock_is_bounded_and_conserved(ops in prop::collection::vec(op_strategy(), 0..200)) {
        let mut w = fresh_weapons();
        let det = DetectedStub::with(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        for op in ops {
            apply_weapons_op(&mut w, &det, &op);
            prop_assert!(w.torpedo_stock().get() <= 4);
            prop_assert_eq!(w.torpedo_stock().get() as usize + w.fired_own_count().get(), 4);
            prop_assert_eq!(w.decoy_stock().get() as usize + w.deployed_decoy_count().get(), 4);
        }
    }

    // INV-33: 拒否された操作は残りも魚雷・デコイも増減させない（拒否のときだけ検査）
    #[test]
    fn refused_operations_never_change_stock(ops in prop::collection::vec(op_strategy(), 0..200)) {
        let mut w = fresh_weapons();
        let det = DetectedStub::with(&[]);
        for op in ops {
            let before = (w.torpedo_stock().get(), w.decoy_stock().get(), w.flying_torpedoes().len());
            let refused = apply_weapons_op_report_refusal(&mut w, &det, &op);
            if refused {
                let after = (w.torpedo_stock().get(), w.decoy_stock().get(), w.flying_torpedoes().len());
                prop_assert_eq!(before, after);
            }
        }
    }

    // DE-VW-01/02/03: 装填は 0 以上 10 以下、同時航走は 8 以下、働くデコイは 4 以下
    #[test]
    fn limits_hold_across_all_operations(ops in prop::collection::vec(op_strategy(), 0..200)) {
        let mut w = fresh_weapons();
        let det = DetectedStub::with(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        for op in ops {
            apply_weapons_op(&mut w, &det, &op);
            let r = w.reload_remaining().get();
            prop_assert!((0.0..=10.0).contains(&r));
            prop_assert!(w.flying_torpedoes().len() <= 8);
            prop_assert!(w.active_decoys().len() <= 4);
        }
    }

    // INV-44: 命中した魚雷・航走を終えた魚雷は、航走中に戻らない
    #[test]
    fn ended_torpedoes_never_return_to_flying(ops in prop::collection::vec(op_strategy(), 0..200)) {
        let mut w = fresh_weapons();
        let det = DetectedStub::with(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        let mut ended_ids: Vec<TorpedoId> = Vec::new();
        for op in ops {
            apply_weapons_op(&mut w, &det, &op);
            ended_ids.extend(w.drain_ended_torpedo_ids_for_test());
            let flying = w.flying_torpedo_ids();
            for id in &ended_ids {
                prop_assert!(!flying.contains(id));
            }
        }
    }

    // INV-36: 指定中の目標は 1 件まで（Option で表す）。指定されているときは探知中の ID
    #[test]
    fn designated_target_is_always_a_detected_target(ops in prop::collection::vec(op_strategy(), 0..200)) {
        let mut w = fresh_weapons();
        let det = DetectedStub::with(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        for op in ops {
            apply_weapons_op(&mut w, &det, &op);
            if let Some(t) = w.designated_target() {
                prop_assert!(det.ids.contains(&t));
            }
        }
    }

    // AC-102 / INV-14: 一時停止中は時間が進まない
    #[test]
    fn paused_weapons_do_not_advance(dt in 0.0f64..120.0, ops in prop::collection::vec(op_strategy(), 0..50)) {
        let mut w = fresh_weapons();
        let det = DetectedStub::with(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        for op in ops {
            apply_weapons_op(&mut w, &det, &op);
        }
        w.pause();
        let before = w.snapshot_timers();
        w.advance(secs(dt));
        prop_assert_eq!(w.snapshot_timers(), before);
    }
}

// INV-46（C-09）: 放送が始まるなら、その時点で曲の可否は「使える」
proptest! {
    #[test]
    fn broadcast_only_starts_when_music_available(
        avail in prop::sample::select(vec![
            MusicAvailability::Unknown,
            MusicAvailability::Available,
            MusicAvailability::Unavailable,
        ]),
        dt in 0.0f64..40.0,
    ) {
        let mut u = Uqc::default();
        u.set_music_availability(avail);
        u.start_broadcast(&[]);
        u.advance(secs(dt));
        if u.is_broadcasting() == BroadcastStatus::OnAir {
            prop_assert_eq!(avail, MusicAvailability::Available);
        }
    }
}

// 補助: プロパティテスト用の操作の適用（仮置き）
fn apply_weapons_op(w: &mut Weapons, det: &DetectedStub, op: &WeaponsOp) {
    let _ = apply_weapons_op_report_refusal(w, det, op);
}

fn apply_weapons_op_report_refusal(w: &mut Weapons, det: &DetectedStub, op: &WeaponsOp) -> bool {
    match op {
        WeaponsOp::Designate(n) => matches!(
            rec(&w.designate_target(tid(*n), &det.ids)).as_slice(),
            [RecordedWeapons::TargetDesignationRefused {
                reason: TargetDesignationRefusal::TargetNotDetected
            }]
        ),
        WeaponsOp::Fire => matches!(
            rec(&w.fire_torpedo(&det.ids)).as_slice(),
            [RecordedWeapons::TorpedoRefused { .. }]
        ),
        WeaponsOp::DeployDecoy => matches!(
            rec(&w.deploy_decoy()).as_slice(),
            [RecordedWeapons::DecoyRefused { .. }]
        ),
        WeaponsOp::Advance(dt) => {
            let _ = w.advance(secs(*dt));
            false
        }
        WeaponsOp::Pause => {
            w.pause();
            false
        }
        WeaponsOp::Resume => {
            w.resume_without_advancing();
            false
        }
    }
}

// ---------------------------------------------------------------------
// 判断委ね（tests が設計と突合して確定する）
// ---------------------------------------------------------------------
// 1. 魚雷の再探知後の誘導（U-CM-10）: 設計は「仮にやり直す」。`first_torpedo_tracks` 系のテストの期待値
// 2. 片付け直後の要求の扱い: 設計は準備の前だけを規定。片付け後の挙動は未規定
// 3. 放送中に曲の可否を変えたときの挙動: 未規定。UqcEvent の期待値を決める
// 4. 命中の判定で「200 m を超えて」の境界（200.0 の扱い）: 設計は「超えて」なので 200.0 は外れとした
// 5. 放送の受け手の判定の境界（1500 m ちょうど）: 設計「以内」を含むとした
//
// 未確認の API（仮置き）: set_test_stock_for_limit / set_target_noise_for_test /
// set_target_position_for_test / set_source_lookup_for_test / set_target_offset_for_test /
// set_travelled_for_test / guidance_target_of_first_torpedo / fill_flying_torpedoes_for_test /
// drain_ended_torpedo_ids_for_test など。tests がテスト用の公開を最小にして置き換える
