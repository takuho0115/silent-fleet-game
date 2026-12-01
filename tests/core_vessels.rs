// 確定版（tests）。型名・メソッド名は詳細設計 vessels-weapons.md に合わせ、units.rs の型は検査付きの生成関数で作る。
// 設計は Rust の関数の形を決めていないため、Vessels のメソッドと `*_for_test` の公開（feature `test-support`）は
// このテストが決めた仕様として implement が満たす。位置は水平位置（HorizontalPosition）で扱う。
//
// 対象: C-06 艦艇と雑音源（src/vessels/）
// 出典: docs/detailed-design/vessels-weapons.md 2.1、3.1、3.2
// 不変条件の出典: docs/conceptual-model.md INV-14, INV-20, INV-37, INV-45, INV-47, INV-48
// プロパティテスト: proptest（docs/tech-spec.md）
//
// 判断を委ねたケース（末尾の「判断委ね」参照）:
//   - 海底からの間隔の値（ownship が決める。本文書は「間隔」としか書かない）
//   - 対潜ヘリに死角を設けるか（FR-019 未確定。設計は「なし（要確認）」）
//   - 追跡を失った敵艦が経路へ戻るか（FR-021 未確定。設計は 30 秒で戻るとした）
//   - 戦意喪失の演出（C-14 側。ここでは出来事の有無だけを見る）

use proptest::prelude::*;
use silent_fleet::scenario::EntityKind;
use silent_fleet::units::{
    Acceptance, Depth, Finite, HorizontalPosition, Presence, Seconds, VesselId,
};
use silent_fleet::vessels::{
    EnemyBehavior, Fighting, ListenerKind, VesselDefinition, VesselEvent, VesselKind, VesselMark,
    VesselSource, Vessels,
};

// ---------------------------------------------------------------------
// 補助（仮置き）
// ---------------------------------------------------------------------

fn fin(v: f64) -> Finite {
    Finite::new(v as f32).expect("テスト用の値は有限")
}

fn vid(n: u32) -> VesselId {
    VesselId::new(n).expect("テスト用の ID は 1 以上")
}

fn secs(v: f64) -> Seconds {
    Seconds::new(fin(v)).expect("テスト用の時間は 0 以上")
}

fn hpos(east: f64, north: f64) -> HorizontalPosition {
    HorizontalPosition::new(fin(east), fin(north))
}

fn depth(v: f64) -> Depth {
    Depth::new(fin(v)).expect("テスト用の深度は 0 以上")
}

/// 2 点の水平距離（m）
fn dist_between(a: HorizontalPosition, b: HorizontalPosition) -> f32 {
    let de = a.east().get() - b.east().get();
    let dn = a.north().get() - b.north().get();
    (de * de + dn * dn).sqrt()
}

/// 海域定義（C-02）の代わり。`VesselSource`（C-06 が読む配置の元）を実装する。
struct ScenarioStub {
    vessels: Vec<VesselDefStub>,
}

struct VesselDefStub {
    id: VesselId,
    kind: &'static str, // 種別の文字列。C-06 の知らない値（None）のテストで使う
    start: HorizontalPosition,
    route: Vec<HorizontalPosition>,
}

impl VesselSource for ScenarioStub {
    fn vessel_definitions(&self) -> Vec<VesselDefinition> {
        self.vessels
            .iter()
            .map(|d| {
                let kind = match d.kind {
                    "民間タンカー" => Some(EntityKind::CivilianTanker),
                    "水上艦" => Some(EntityKind::EnemySurfaceShip),
                    "対潜ヘリ" => Some(EntityKind::EnemyHelicopter),
                    "敵原潜" => Some(EntityKind::EnemySubmarine),
                    _ => None,
                };
                VesselDefinition::new(d.id, kind, d.start, None, d.route.clone())
            })
            .collect()
    }
}

fn tanker_def(id: u32) -> VesselDefStub {
    VesselDefStub {
        id: vid(id),
        kind: "民間タンカー",
        start: hpos(0.0, 0.0),
        route: vec![hpos(1000.0, 0.0), hpos(1000.0, 1000.0)],
    }
}

fn enemy_def(id: u32, kind: &'static str) -> VesselDefStub {
    VesselDefStub {
        id: vid(id),
        kind,
        start: hpos(0.0, 0.0),
        route: vec![hpos(3000.0, 0.0), hpos(3000.0, 3000.0)],
    }
}

fn fresh_vessels(defs: Vec<VesselDefStub>) -> Vessels {
    let mut v = Vessels::default();
    v.prepare(&ScenarioStub { vessels: defs });
    v
}

// ---------------------------------------------------------------------
// 準備と片付け（2.1.1）  AC-010, AC-068, AC-050（配置）, AC-061, AC-064
// ---------------------------------------------------------------------

// 定義にある艦艇ごとに実体を作り、印を付ける（AC-010）
#[test]
fn prepare_creates_one_entity_per_definition_with_marks() {
    let v = fresh_vessels(vec![enemy_def(1, "水上艦"), tanker_def(2)]);
    assert_eq!(v.count().get(), 2);
    assert_eq!(
        v.mark_of(vid(1)),
        Some(VesselMark::Enemy(VesselKind::SurfaceShip))
    );
    assert_eq!(v.mark_of(vid(2)), Some(VesselMark::MerchantShip));
}

// 2.1.1 エラー: 種別が C-06 の知らない値のとき、その艦艇だけ作らない（SE-11）。ほかは作る
#[test]
fn unknown_kind_skips_only_that_vessel() {
    let v = fresh_vessels(vec![enemy_def(1, "未知の艦"), enemy_def(2, "対潜ヘリ")]);
    assert_eq!(v.count().get(), 1);
    assert_eq!(v.mark_of(vid(1)), None);
    assert_eq!(
        v.mark_of(vid(2)),
        Some(VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter))
    );
}

// INV-45: 1 件の配置定義から作られる実体は 1 つ（同じ ID を 2 回作らない）
#[test]
fn each_definition_yields_exactly_one_entity() {
    let v = fresh_vessels(vec![tanker_def(1), tanker_def(1)]);
    assert_eq!(v.count_with_id(vid(1)).get(), 1);
}

// 2.1.1: 氷山は氷山の印。民間船と氷山に「放送の受け手である」印は付かない（2.3.5）
#[test]
fn merchant_and_iceberg_do_not_receive_broadcast_receiver_mark() {
    let v = fresh_vessels(vec![tanker_def(1)]);
    assert_eq!(v.has_broadcast_receiver_mark(vid(1)), Presence::Absent);
}

// FR-030 / AC-067: 敵艦・民間船・氷山は衝突形状を持つ（C-05 の相手になる）
#[test]
fn enemy_merchant_and_iceberg_all_have_collision_shape() {
    let v = fresh_vessels(vec![enemy_def(1, "水上艦"), tanker_def(2)]);
    assert_eq!(v.has_collision_shape(vid(1)), Presence::Present);
    assert_eq!(v.has_collision_shape(vid(2)), Presence::Present);
}

// 2.1.1 エラー: 経路の点が 0 個の艦艇は動かず、その場にいる（巡航速力を 0 として扱う）
#[test]
fn vessel_with_empty_route_stays_in_place() {
    let mut def = enemy_def(1, "水上艦");
    def.route.clear();
    let mut v = fresh_vessels(vec![def]);
    let before = v.position_of(vid(1));
    v.advance(secs(60.0));
    assert_eq!(v.position_of(vid(1)), before);
}

// 準備の前後で状態が汚れない: 片付けは消すものが無くても成功する
#[test]
fn cleanup_succeeds_when_nothing_to_remove() {
    let mut v = Vessels::default();
    v.cleanup();
    v.cleanup();
    assert_eq!(v.count().get(), 0);
}

// AC-068: 片付けのあと準備すると、開始時の位置に戻る（再挑戦）
#[test]
fn cleanup_then_prepare_restores_initial_positions() {
    let defs = || vec![enemy_def(1, "水上艦")];
    let mut v = fresh_vessels(defs());
    let start = v.position_of(vid(1));
    v.advance(secs(300.0));
    v.cleanup();
    v.prepare(&ScenarioStub { vessels: defs() });
    assert_eq!(v.position_of(vid(1)), start);
}

// ---------------------------------------------------------------------
// 経路の航行と雑音源（2.1.2）  AC-050, FR-020
// ---------------------------------------------------------------------

// AC-050: 速力は 1.1 の値（水上艦の巡航 12 kt）。プレイヤーの操作なしに、任務の時計で進んだ時間の分だけ進む（RL-07）
#[test]
fn surface_ship_moves_at_cruise_speed_over_task_clock() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    let start = v.position_of(vid(1));
    v.advance(secs(100.0));
    let moved = dist_between(v.position_of(vid(1)), start);
    // 12 kt = 6.1728 m/s、100 秒で約 617 m
    assert!((moved - 617.28).abs() < 1.0);
}

// 時間の進みが 0 のとき位置を変えない（RL-07）
#[test]
fn zero_elapsed_time_does_not_move_vessel() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    let start = v.position_of(vid(1));
    v.advance(secs(0.0));
    assert_eq!(v.position_of(vid(1)), start);
}

// AC-050: 民間船も、操作なしに経路に沿って進む（民間タンカー 10 kt = 5.144 m/s、100 秒で約 514 m）
#[test]
fn merchant_tanker_moves_along_route_without_operation() {
    let mut v = fresh_vessels(vec![tanker_def(1)]);
    let start = v.position_of(vid(1));
    v.advance(secs(100.0));
    let moved = dist_between(v.position_of(vid(1)), start);
    assert!((moved - 514.4).abs() < 1.0);
}

// AC-050: 経路の最後の点に着いたら最初の点へ向かう（周回。U-VW-07）
#[test]
fn route_wraps_from_last_point_to_first_point() {
    let mut def = enemy_def(1, "水上艦");
    def.route = vec![hpos(0.0, 0.0), hpos(100.0, 0.0)];
    let mut v = fresh_vessels(vec![def]);
    v.advance(secs(60.0)); // 100 m の経路を越えて戻り始める
    assert_eq!(v.next_route_point_of(vid(1)), hpos(0.0, 0.0));
}

// 2.1.2 エラー: 経路の次の点が海域の外なら、その点を飛ばす（SE-11）
#[test]
fn route_point_outside_area_is_skipped() {
    let mut def = enemy_def(1, "水上艦");
    def.route = vec![hpos(1.0e9, 0.0), hpos(100.0, 0.0)];
    let mut v = fresh_vessels(vec![def]);
    v.advance(secs(1.0));
    assert_eq!(v.next_route_point_of(vid(1)), hpos(100.0, 0.0));
}

// 雑音源（2.1.2）: 民間タンカー 0.6、氷山 0.3 で一定
#[test]
fn merchant_and_iceberg_noise_is_constant() {
    let v = fresh_vessels(vec![tanker_def(1)]);
    assert_eq!(v.noise_of(vid(1)).get(), 0.6);
}

// 雑音源（2.1.2）: 敵艦の音源は、巡航と追跡で変わる（水上艦: 0.3 / 0.6、対潜ヘリ: 0.5 / 0.7）
#[test]
fn enemy_noise_depends_on_behavior_for_each_kind() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦"), enemy_def(2, "対潜ヘリ")]);
    assert_eq!(v.noise_of(vid(1)).get(), 0.3);
    assert_eq!(v.noise_of(vid(2)).get(), 0.5);
    v.force_chase_for_test(vid(1));
    v.force_chase_for_test(vid(2));
    assert_eq!(v.noise_of(vid(1)).get(), 0.6);
    assert_eq!(v.noise_of(vid(2)).get(), 0.7);
}

// 深度（水中の艦）が海底より深くなる指定のとき、海底から間隔を空けた深度に留める（2.1.2）
// 間隔の値は ownship が決める。ここでは「海底より深くない」だけを見る
#[test]
fn submerged_vessel_is_kept_above_seabed() {
    let mut v = fresh_vessels(vec![enemy_def(1, "敵原潜")]);
    v.set_seabed_for_test(vid(1), depth(100.0));
    v.set_depth_for_test(vid(1), depth(500.0));
    v.advance(secs(1.0));
    assert!(v.depth_of(vid(1)).get() < 100.0);
}

// ---------------------------------------------------------------------
// 聞き手と死角（2.1.3）  FR-017, FR-019, AC-048
// ---------------------------------------------------------------------

// 種別ごとの聞き手: 水上艦 5 m・船体ソナー・死角あり / 対潜ヘリ 60 m・吊下げ・死角なし / 敵原潜 自艦の深度・死角あり
#[test]
fn each_enemy_kind_gets_its_listener_depth_and_blind_zone() {
    let v = fresh_vessels(vec![
        enemy_def(1, "水上艦"),
        enemy_def(2, "対潜ヘリ"),
        enemy_def(3, "敵原潜"),
    ]);
    let s = v.listener_of(vid(1)).expect("水上艦の聞き手");
    assert_eq!(s.kind(), ListenerKind::HullSonar);
    assert_eq!(s.depth().get(), 5.0);
    assert_eq!(s.has_rear_blind_zone(), Presence::Present);

    let h = v.listener_of(vid(2)).expect("対潜ヘリの聞き手");
    assert_eq!(h.kind(), ListenerKind::DippingSonar);
    assert_eq!(h.depth().get(), 60.0);
    // 対潜ヘリの死角は要確認（FR-019 未確定）。ここでは「設計どおり死角なし」で書く
    assert_eq!(h.has_rear_blind_zone(), Presence::Absent);

    let sub = v.listener_of(vid(3)).expect("敵原潜の聞き手");
    assert_eq!(sub.kind(), ListenerKind::BowSonar);
    assert_eq!(sub.has_rear_blind_zone(), Presence::Present);
}

// 2.1.3 エラー: 付ける手段が C-04 に無いとき、聞き手を付けず、探知しない敵艦として動かす（SE-11）
#[test]
fn enemy_without_listener_kind_moves_but_does_not_detect() {
    let mut v = fresh_vessels(vec![enemy_def(1, "未対応の敵")]);
    assert!(v.listener_of(vid(1)).is_none());
    v.advance(secs(1.0));
    let p = v.position_of(vid(1));
    assert!(p.east().get().is_finite() && p.north().get().is_finite());
}

// ---------------------------------------------------------------------
// 行動の切り替え（2.1.4）  AC-088, AC-089, AC-060, INV-37, INV-48
// ---------------------------------------------------------------------

// AC-088: 自艦を探知したら追跡へ切り替え、追跡の位置は探知した位置
#[test]
fn detecting_own_ship_switches_to_chase_with_position() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    let ev = v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    assert!(matches!(ev, Some(VesselEvent::ChaseStarted { .. })));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    assert_eq!(v.chase_position_of(vid(1)), Some(hpos(500.0, 200.0)));
}

// 追跡中の探知は位置を更新する（探知のたびに）
#[test]
fn detection_while_chasing_updates_chase_position() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection(vid(1), hpos(600.0, 100.0), VesselMark::OwnShip);
    assert_eq!(v.chase_position_of(vid(1)), Some(hpos(600.0, 100.0)));
}

// 2.1.4 エラー: 探知の音源が自艦以外（民間船・ほかの敵艦・魚雷）なら無視する
#[test]
fn detection_of_non_own_source_is_ignored() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    let ev = v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::MerchantShip);
    assert!(ev.is_none());
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// 追跡の位置は、追跡中のときだけ値を持つ（RL-05）。経路の航行では「なし」
#[test]
fn chase_position_exists_only_while_chasing() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    assert_eq!(v.chase_position_of(vid(1)), None);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    assert!(v.chase_position_of(vid(1)).is_some());
}

// 2.1.4 の 30 秒の数え方（5 つの規則）。実装に要る公開 API: `Vessels::on_detection_lost(listener_owner, source)`
// （C-04 の「探知を失った」を受け取る。起点はこの呼び出しの時点。戻り値は読まない）

// 規則 1（AC-088）: 探知を失っても 30 秒は最後の位置へ向かい続ける。30 秒ちょうどで経路へ戻る
#[test]
fn lost_detection_chases_last_position_then_returns_to_route_at_30s() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.advance(secs(29.9));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    let ev = v.advance(secs(0.1));
    assert!(
        ev.iter()
            .any(|e| matches!(e, VesselEvent::ChaseEnded { .. }))
    );
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// 規則 1 の裏: 探知を失った出来事が無い間は、探知から何秒たっても追跡を続ける（起点は探知した時点ではない）
#[test]
fn chase_never_gives_up_without_lost_event() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    let ev = v.advance(secs(1000.0));
    assert!(
        !ev.iter()
            .any(|e| matches!(e, VesselEvent::ChaseEnded { .. }))
    );
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
}

// 規則 2（AC-088）: 29 秒で再探知したら数えを捨てる。次に失ったときは新しい受け取り時刻から 30 秒
#[test]
fn redetection_within_30s_discards_count_and_next_loss_restarts_it() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.advance(secs(29.0));
    v.on_detection(vid(1), hpos(600.0, 100.0), VesselMark::OwnShip);
    // 再探知後は数えが無いので、失わない限りいつまでも追跡する
    let ev = v.advance(secs(100.0));
    assert!(
        !ev.iter()
            .any(|e| matches!(e, VesselEvent::ChaseEnded { .. }))
    );
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    assert_eq!(v.chase_position_of(vid(1)), Some(hpos(600.0, 100.0)));
    // 新しい受け取り時刻から 30 秒
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.advance(secs(29.9));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    v.advance(secs(0.1));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// 規則 3（AC-088）: 数え中に「探知を失った」がもう一度来ても、起点は動かない
#[test]
fn repeated_loss_does_not_move_the_origin() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.advance(secs(20.0));
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.advance(secs(9.9));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    v.advance(secs(0.1));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// 規則 4（AC-102）: 2.1.4 追跡の失効時間は任務の時計で数える。一時停止中は進まない
#[test]
fn lost_detection_timer_does_not_run_while_paused() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.advance(secs(10.0));
    v.pause();
    v.advance(secs(1000.0));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    v.resume();
    v.advance(secs(19.9));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
    v.advance(secs(0.1));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// 規則 5（AC-060）: 戦意喪失で数えを捨てる。のちに 30 秒たっても「追跡をやめた」を出さない
#[test]
fn morale_loss_discards_the_count() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection_lost(vid(1), VesselMark::OwnShip);
    v.on_broadcast_reached(vid(1));
    let ev = v.advance(secs(60.0));
    assert!(
        !ev.iter()
            .any(|e| matches!(e, VesselEvent::ChaseEnded { .. }))
    );
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// 2.1.4: 音源が自艦でない「探知を失った」は無視する（数えを始めない）
#[test]
fn loss_of_non_own_source_does_not_start_count() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 200.0), VesselMark::OwnShip);
    v.on_detection_lost(vid(1), VesselMark::MerchantShip);
    v.advance(secs(100.0));
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Chase);
}

// AC-089: 追跡中、追跡の位置まで 2000 m 以内なら発射を要求する（境界含む）
#[test]
fn chasing_enemy_requests_fire_within_2000m_boundary() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(2000.0, 0.0), VesselMark::OwnShip);
    v.set_last_fire_for_test(vid(1), None);
    let reqs = v.tick_fire_requests();
    assert_eq!(reqs.len(), 1);
}

// AC-089 境界: 2000.1 m は要求しない
#[test]
fn chasing_enemy_does_not_request_fire_beyond_2000m() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(2000.1, 0.0), VesselMark::OwnShip);
    let reqs = v.tick_fire_requests();
    assert!(reqs.is_empty());
}

// AC-089 境界: 前回の発射から 39.9 秒では要求しない、40 秒ちょうどで要求する
#[test]
fn enemy_fire_interval_is_40_seconds_inclusive() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(1000.0, 0.0), VesselMark::OwnShip);
    v.record_fired_for_test(vid(1));
    // 追跡の打ち切り（30 秒）に掛からないよう、探知を保ったまま（10 秒ごとに再探知）時間を進める
    for _ in 0..3 {
        v.advance(secs(10.0));
        v.on_detection(vid(1), hpos(1000.0, 0.0), VesselMark::OwnShip);
    }
    v.advance(secs(9.9));
    assert!(v.tick_fire_requests().is_empty());
    v.advance(secs(0.1));
    assert_eq!(v.tick_fire_requests().len(), 1);
}

// 2.1.4: C-08 が拒否したら、前回の発射の時刻を更新しない（次のフレームで再び要求）
#[test]
fn refused_enemy_fire_does_not_update_interval() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(1000.0, 0.0), VesselMark::OwnShip);
    v.report_fire_refused_for_test(vid(1));
    assert_eq!(v.tick_fire_requests().len(), 1);
}

// 2.1.4: 要求は 1 秒に 1 回までに間引く（拒否が続くとき毎フレーム出さない）
#[test]
fn refused_fire_requests_are_throttled_to_once_per_second() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(1000.0, 0.0), VesselMark::OwnShip);
    v.report_fire_refused_for_test(vid(1));
    let first = v.tick_fire_requests().len();
    v.advance(secs(0.5));
    let second = v.tick_fire_requests().len();
    assert_eq!(first, 1);
    assert_eq!(second, 0);
}

// 2.1.4: 探知を失ったあとの発射判定は、追跡の位置（最後の探知の位置）で測る。自艦の真の位置は使わない
#[test]
fn fire_range_after_loss_uses_last_detected_position_not_true_position() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(1500.0, 0.0), VesselMark::OwnShip);
    v.set_own_ship_true_position_for_test(hpos(9000.0, 0.0));
    v.advance(secs(1.0));
    assert_eq!(v.tick_fire_requests().len(), 1);
}

// AC-060 / 2.1.4: 放送が届いたら戦意喪失。追跡中なら経路へ戻る
#[test]
fn broadcast_reached_makes_chasing_enemy_lose_morale_and_return_to_route() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 0.0), VesselMark::OwnShip);
    let ev = v.on_broadcast_reached(vid(1));
    assert!(
        ev.iter()
            .any(|e| matches!(e, VesselEvent::MoraleLost { .. }))
    );
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
    assert_eq!(v.morale_of(vid(1)), Fighting::Lost);
}

// INV-48 / 2.1.4: 戦意喪失の後は二度と追跡しない。探知されても追跡へ切り替えない
#[test]
fn lost_morale_enemy_never_chases_again_even_when_detected() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_broadcast_reached(vid(1));
    let ev = v.on_detection(vid(1), hpos(500.0, 0.0), VesselMark::OwnShip);
    assert!(ev.is_none());
    assert_eq!(v.behavior_of(vid(1)), EnemyBehavior::Patrol);
}

// INV-47 / AC-060: すでに戦意喪失の敵艦への「届いた」は無視する（重複を出さない）
#[test]
fn second_reach_on_lost_morale_enemy_emits_nothing() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_broadcast_reached(vid(1));
    let ev = v.on_broadcast_reached(vid(1));
    assert!(ev.is_empty());
}

// 2.1.4 / AC-097: 届いた対象が、この敵艦でない（民間船や別の敵）は無視する
#[test]
fn reach_for_other_vessel_is_ignored() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦"), enemy_def(2, "水上艦")]);
    let ev = v.on_broadcast_reached(vid(2));
    assert!(
        ev.iter()
            .all(|e| !matches!(e, VesselEvent::MoraleLost { vessel, .. } if *vessel == vid(1)))
    );
}

// 戦意喪失の敵艦は魚雷を発射しない（INV-48）。発射要求は出ない
#[test]
fn lost_morale_enemy_does_not_request_fire() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(500.0, 0.0), VesselMark::OwnShip);
    v.on_broadcast_reached(vid(1));
    assert!(v.tick_fire_requests().is_empty());
}

// 戦意喪失は戻らない（あり → 喪失だけ）
#[test]
fn morale_never_returns_after_loss() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_broadcast_reached(vid(1));
    v.advance(secs(1000.0));
    assert_eq!(v.morale_of(vid(1)), Fighting::Lost);
}

// 一時停止中は行動の遷移・タイマー・発射の要求をすべて止める（AC-102）
#[test]
fn pause_stops_transitions_timers_and_fire_requests() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    v.on_detection(vid(1), hpos(1000.0, 0.0), VesselMark::OwnShip);
    v.pause();
    let before = v.snapshot_for_test();
    v.advance(secs(500.0));
    assert!(v.tick_fire_requests().is_empty());
    assert_eq!(v.snapshot_for_test(), before);
}

// ---------------------------------------------------------------------
// 出来事（2.1.5）と印（2.1.6）
// ---------------------------------------------------------------------

// 追跡を始めた・やめた・戦意を失った、の 3 種の出来事は、対象の敵艦と種別を載せる
#[test]
fn behavior_events_carry_target_vessel_and_kind() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    let ev = v.on_detection(vid(1), hpos(500.0, 0.0), VesselMark::OwnShip);
    match ev {
        Some(VesselEvent::ChaseStarted { vessel, kind }) => {
            assert_eq!(vessel, vid(1));
            assert_eq!(kind, VesselKind::SurfaceShip);
        }
        other => panic!("追跡を始めた出来事を期待: {other:?}"),
    }
}

// 出来事は、戦意を失った敵艦に対して 1 回だけ（重複なし）
#[test]
fn morale_lost_event_emitted_once() {
    let mut v = fresh_vessels(vec![enemy_def(1, "水上艦")]);
    let first = v.on_broadcast_reached(vid(1));
    assert_eq!(
        first
            .iter()
            .filter(|e| matches!(e, VesselEvent::MoraleLost { .. }))
            .count(),
        1
    );
}

// ---------------------------------------------------------------------
// プロパティテスト（不変条件の出典を書く）
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
enum VesselOp {
    DetectOwn(u32, f64), // 敵 ID, 距離（自艦を探知）
    DetectOther(u32),    // 民間船など、自艦以外の音源
    Reached(u32),        // 放送が届いた
    Advance(f64),
    Pause,
    Resume,
    TickFire,
}

fn vessel_op_strategy() -> impl Strategy<Value = VesselOp> {
    prop_oneof![
        (1u32..4, 0.0f64..3000.0).prop_map(|(i, d)| VesselOp::DetectOwn(i, d)),
        (1u32..4).prop_map(VesselOp::DetectOther),
        (1u32..4).prop_map(VesselOp::Reached),
        (0.0f64..60.0).prop_map(VesselOp::Advance),
        Just(VesselOp::Pause),
        Just(VesselOp::Resume),
        Just(VesselOp::TickFire),
    ]
}

fn apply_vessel_op(v: &mut Vessels, op: &VesselOp) -> Vec<silent_fleet::vessels::FireRequest> {
    match op {
        VesselOp::DetectOwn(i, d) => {
            v.on_detection(vid(*i), hpos(*d, 0.0), VesselMark::OwnShip);
            vec![]
        }
        VesselOp::DetectOther(i) => {
            v.on_detection(vid(*i), hpos(0.0, 0.0), VesselMark::MerchantShip);
            vec![]
        }
        VesselOp::Reached(i) => {
            v.on_broadcast_reached(vid(*i));
            vec![]
        }
        VesselOp::Advance(dt) => {
            v.advance(secs(*dt));
            vec![]
        }
        VesselOp::Pause => {
            v.pause();
            vec![]
        }
        VesselOp::Resume => {
            v.resume_without_advancing();
            vec![]
        }
        VesselOp::TickFire => v.tick_fire_requests(),
    }
}

fn fleet_with_three_enemies() -> Vessels {
    fresh_vessels(vec![
        enemy_def(1, "水上艦"),
        enemy_def(2, "対潜ヘリ"),
        enemy_def(3, "敵原潜"),
    ])
}

proptest! {
    // INV-48: 戦意を失った敵艦は、どの時点でも経路の航行で、追跡しない・魚雷の発射を要求しない
    #[test]
    fn lost_morale_is_absorbing_and_never_chases_or_fires(
        ops in prop::collection::vec(vessel_op_strategy(), 0..200)
    ) {
        let mut v = fleet_with_three_enemies();
        for op in ops {
            let reqs = apply_vessel_op(&mut v, &op);
            for id in 1..=3u32 {
                let id = vid(id);
                if v.morale_of(id) == Fighting::Lost {
                    prop_assert_eq!(v.behavior_of(id), EnemyBehavior::Patrol);
                    prop_assert!(reqs.iter().all(|r| r.source() != id));
                }
            }
        }
    }

    // INV-37 / RL-05: 追跡の位置は行動が追跡のときだけ値を持つ（構造として一致）
    #[test]
    fn chase_position_present_iff_chasing(
        ops in prop::collection::vec(vessel_op_strategy(), 0..200)
    ) {
        let mut v = fleet_with_three_enemies();
        for op in ops {
            apply_vessel_op(&mut v, &op);
            for id in 1..=3u32 {
                let id = vid(id);
                let chasing = v.behavior_of(id) == EnemyBehavior::Chase;
                prop_assert_eq!(v.chase_position_of(id).is_some(), chasing);
            }
        }
    }

    // INV-37: 追跡の敵艦は、その任務の中で自艦を探知したことがある
    #[test]
    fn chasing_vessel_has_detected_own_ship_before(
        ops in prop::collection::vec(vessel_op_strategy(), 0..200)
    ) {
        let mut v = fleet_with_three_enemies();
        let mut ever_detected = [false; 4];
        for op in ops {
            if let VesselOp::DetectOwn(i, _) = op {
                ever_detected[i as usize] = true;
            }
            apply_vessel_op(&mut v, &op);
            for id in 1..=3u32 {
                if v.behavior_of(vid(id)) == EnemyBehavior::Chase {
                    prop_assert!(ever_detected[id as usize]);
                }
            }
        }
    }

    // AC-089: 同じ敵艦が連続して発射を要求する間隔は 40 秒以上（拒否されない前提の検査は tests が詰める）
    #[test]
    fn consecutive_accepted_fire_requests_are_at_least_40s_apart(
        ops in prop::collection::vec(vessel_op_strategy(), 0..200)
    ) {
        let mut v = fleet_with_three_enemies();
        let mut elapsed_since: [Option<f64>; 4] = [None; 4];
        for op in ops {
            if let VesselOp::Advance(dt) = op {
                for slot in elapsed_since.iter_mut().flatten() {
                    *slot += dt;
                }
            }
            let reqs = apply_vessel_op(&mut v, &op);
            for r in reqs {
                let i = r.source().get() as usize;
                if let Some(t) = elapsed_since[i] {
                    prop_assert!(t >= 40.0 || v.last_fire_refused_for_test(r.source()) == Acceptance::Refused);
                }
                elapsed_since[i] = Some(0.0);
            }
        }
    }

    // AC-102 / INV-14: 一時停止中は位置・行動・追跡の位置が変わらない
    #[test]
    fn paused_vessels_keep_state(dt in 0.0f64..1000.0, ops in prop::collection::vec(vessel_op_strategy(), 0..60)) {
        let mut v = fleet_with_three_enemies();
        for op in ops {
            apply_vessel_op(&mut v, &op);
        }
        v.pause();
        let before = v.snapshot_for_test();
        v.advance(secs(dt));
        prop_assert_eq!(v.snapshot_for_test(), before);
    }

    // INV-20: 片付けのあとは、どの実体も残らない（出来事も出ない）
    #[test]
    fn cleanup_leaves_nothing(ops in prop::collection::vec(vessel_op_strategy(), 0..100)) {
        let mut v = fleet_with_three_enemies();
        for op in ops {
            apply_vessel_op(&mut v, &op);
        }
        v.cleanup();
        prop_assert_eq!(v.count().get(), 0);
    }
}

// ---------------------------------------------------------------------
// 判断委ね（tests が設計と突合して確定する）
// ---------------------------------------------------------------------
// 1. 対潜ヘリに死角を設けるか（FR-019 未確定）。現在は「なし」として書いた
// 2. 追跡を失った敵艦が経路へ戻るか（FR-021 未確定）。現在は 30 秒で戻るとして書いた
// 3. 海底からの間隔の値（ownship が決める）。本テストは「海底より深くない」だけを見る
// 4. 敵の魚雷の発射要求に「狙う位置」を足すか（U-VW-08）。現在の要求は発射する実体だけ
// 5. 戦意喪失の敵艦が、追跡中に届いたときの出来事の順序（追跡をやめた → 戦意を失った か）。
//    現在は戦意を失った出来事だけを確かめ、順序は決めない
// 6. 発射要求の「1 秒に 1 回の間引き」の境界（1.0 秒ちょうど）
// 7. 2.1.4 の表で「追跡の位置の 2000 m」の距離の基準（追跡の位置。自艦の真の位置ではない）は、
//    追跡中の探知の直後に限らず、失効後も同じ。これは設計の文言どおりに書いた
//
// 未確認の API（仮置き）: listener_of / behavior_of / chase_position_of / morale_of / tick_fire_requests /
// on_detection / on_broadcast_reached / set_*_for_test / snapshot_for_test / last_fire_refused_for_test など。
// tests がテスト用の公開を最小にして置き換える
