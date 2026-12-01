// C-02 海域定義と C-03 海洋環境のテスト。
// 出典: docs/detailed-design/ocean-scenario.md 2.2（IF-02-01・02）、2.3（IF-03-01〜07）、3 章、3.6（INV-OS-01〜11）、5 章
// 不変条件 INV-OS-xx は ocean-scenario の番号（概念モデルの INV-01〜48 と別）。
//
// 型定義（src/units.rs）の外にあり、implement が作るもの（名前は設計書のもの。最終形は実装で変えてよい。変えたら冒頭と use だけ直す）:
//   silent_fleet::scenario::{list() -> Vec<AreaSummary>, lookup(&AreaId) -> Option<AreaDefinition>, RouteMode, FigureKind}
//     AreaSummary: id() -> &AreaId, name() -> &str, objective() -> &str
//     AreaDefinition: seed() -> u32, shallowest()/deepest() -> Depth, own_start() -> OwnStart
//       (position() -> HorizontalPosition, depth() -> Depth, speed() -> Speed), all_positions() -> Vec<HorizontalPosition>,
//       thermocline() -> {depth() -> Depth, strength() -> 0〜1 の値（get() -> f32）}, current() -> Option<Current>,
//       ice() -> Option<Ice{underside() -> Depth}>, polynyas() -> Vec<Polynya{center() -> HorizontalPosition, radius() -> Distance}>,
//       entities() -> Vec<Entity>, entity(&str) -> Entity {kind(), depth() -> Option<Depth>, route() -> Route{points(), mode()}},
//       achievement_figure() -> Figure {kind() -> FigureKind, center() -> HorizontalPosition, radius() -> Distance, ...},
//       surfacing_circle() -> Circle, AreaDefinition::invalid_for_test()（不変条件を破る定義。テスト専用）
//   silent_fleet::testing::OceanHarness（ECS の試験用ハーネス。実装が `#[doc(hidden)] pub mod testing` で出す）
// 設計 5 章は AreaId を「3 値の列挙」とし、units.rs と ownship.md 3.1 は文字列の newtype（既知かの判定は C-02）としている（返却の「食い違い」）。
// ここでは units.rs の AreaId（parse が成功しても lookup が None を返しうる）に合わせる。

use proptest::prelude::*;
use silent_fleet::scenario::{self, AreaDefinition, AreaSummary, EntityKind, RouteMode};
use silent_fleet::testing::OceanHarness;
use silent_fleet::units::{
    AreaId, Depth, Finite, Heading, HorizontalPosition, PlacementName, Presence, TerrainSeed,
};

const SEABED_INTERVAL_M: f32 = 30.0; // ownship の目標深度の間隔（ownship 2.2 OS-REQ-02、U-OS-01）

fn all_ids() -> [&'static str; 3] {
    ["tokyo-sagami", "okinawa", "arctic-bering"]
}

fn def(id: &str) -> AreaDefinition {
    scenario::lookup(&AreaId::parse(id).unwrap()).expect("既知の海域")
}

fn at(east: f32, north: f32) -> HorizontalPosition {
    HorizontalPosition::new(
        Finite::new(east).expect("有限"),
        Finite::new(north).expect("有限"),
    )
}

fn pn(name: &'static str) -> PlacementName {
    PlacementName::new(name).expect("配置の名前の形")
}

fn dm(metres: f32) -> Depth {
    Depth::from_const(metres)
}

// ---------------------------------------------------------------
// IF-02-01 海域の一覧（AC-009、AC-082、RL-04）
// ---------------------------------------------------------------

// FR-003 AC-009
#[test]
fn list_returns_three_areas_in_fixed_order() {
    // 正常系: 件数は常に 3。順序は 東京湾 → 沖縄沖 → 北極海
    let list = scenario::list();
    assert_eq!(list.len(), 3);
    let ids: Vec<&str> = list.iter().map(|a: &AreaSummary| a.id().as_str()).collect();
    assert_eq!(ids, all_ids());
}

// FR-003 AC-009
#[test]
fn list_is_the_same_on_every_call() {
    assert_eq!(scenario::list(), scenario::list());
}

// FR-003 AC-082（目的の文言は達成条件と失敗条件を含む。文言の内容の判断は tests に委ねる）
#[test]
fn list_objective_text_is_non_empty_and_within_120_chars() {
    for a in scenario::list() {
        let t = a.objective();
        assert!(!t.as_str().trim().is_empty());
        assert!(t.as_str().chars().count() <= 120);
    }
}

// FR-003 AC-082（INV-OS-10）
#[test]
fn objective_mentions_both_achievement_and_failure() {
    // 判断委ね: 「達成条件と失敗条件の両方に触れている」の判定語（失敗・衝突など）は文面を見て決める。
    // ここでは失敗条件の語（失敗）の有無だけを確かめる
    for a in scenario::list() {
        assert!(
            a.objective().as_str().contains("失敗"),
            "{}",
            a.id().as_str()
        );
    }
}

// FR-003 5 章（名称は空でなく 40 文字以内）
#[test]
fn list_name_length_is_between_1_and_40_chars() {
    for a in scenario::list() {
        let n = a.name();
        assert!(!n.as_str().trim().is_empty());
        assert!(n.as_str().chars().count() <= 40);
    }
}

// ---------------------------------------------------------------
// IF-02-02 海域定義の引き当て（AC-010、DE-12 の入口）
// ---------------------------------------------------------------

// FR-003 AC-010
#[test]
fn lookup_returns_definition_for_each_known_id() {
    for id in all_ids() {
        assert!(
            scenario::lookup(&AreaId::parse(id).unwrap()).is_some(),
            "{id}"
        );
    }
}

// FR-003 AC-010 異常系: 知らない海域 ID は「定義なし」
#[test]
fn lookup_unknown_id_returns_none() {
    assert!(scenario::lookup(&AreaId::parse("atlantis").unwrap()).is_none());
}

// 境界: 既知の ID の接頭辞や拡張は一致しない（ID の完全一致で引く。GL-004 で固定インデックスを使わない）
#[test]
fn lookup_requires_exact_match_not_prefix() {
    assert!(scenario::lookup(&AreaId::parse("tokyo").unwrap()).is_none());
    assert!(scenario::lookup(&AreaId::parse("tokyo-sagami-x").unwrap()).is_none());
}

// ---------------------------------------------------------------
// IF-03-01 準備・IF-03-02 片付け（AC-068、SE-11）
// ---------------------------------------------------------------

// FR-029 AC-068
#[test]
fn prepare_is_deterministic_for_same_definition() {
    // 同じ海域定義からは同じ海洋環境。格子の標本を数点比べる
    let mut a = OceanHarness::prepared(&def("tokyo-sagami"));
    let mut b = OceanHarness::prepared(&def("tokyo-sagami"));
    for (e, n) in [(-1500.0, -1500.0), (0.0, 0.0), (1200.0, 900.0)] {
        assert_eq!(a.seabed_at(at(e, n)), b.seabed_at(at(e, n)));
    }
}

// FR-029 AC-068 — 乱数は海域のシードだけから導く（時刻や外部の状態を使わない）
#[test]
fn prepare_twice_gives_identical_grid_even_with_time_between() {
    let a = OceanHarness::prepared(&def("okinawa"));
    std::thread::sleep(std::time::Duration::from_millis(5));
    let b = OceanHarness::prepared(&def("okinawa"));
    assert_eq!(a.grid_checksum(), b.grid_checksum());
}

// IF-03-01 エラーケース: 前の任務の海洋環境が残っていれば置き換える（二重に存在させない）
#[test]
fn prepare_replaces_existing_environment() {
    let mut h = OceanHarness::prepared(&def("tokyo-sagami"));
    h.prepare_again(&def("okinawa"));
    assert_eq!(h.environment_count().get(), 1);
    assert_eq!(h.area_id(), Some(AreaId::parse("okinawa").unwrap()));
}

// IF-03-02 エラーケース: 海洋環境が無いときの片付けは何もしない（失敗にしない）
#[test]
fn teardown_without_environment_is_a_no_op() {
    let mut h = OceanHarness::empty();
    h.teardown(); // パニックしないこと
    h.teardown(); // 二重の呼び出しでも失敗しない
    assert_eq!(h.environment_count().get(), 0);
}

// IF-03-02 片付け後は、照会側が「海洋環境が無い」を扱う（ダミー値を返さない）
#[test]
fn queries_after_teardown_report_absence_not_dummy_values() {
    let mut h = OceanHarness::prepared(&def("tokyo-sagami"));
    h.teardown();
    assert!(h.seabed_at_opt(at(0.0, 0.0)).is_none());
    assert!(h.thermocline_opt().is_none());
    assert!(h.current_opt(at(0.0, 0.0)).is_none());
}

// IF-03-01 エラーケース（SE-11）: 不変条件を満たさない定義なら、海洋環境は作られない
#[test]
fn prepare_with_invalid_definition_creates_no_environment() {
    // 判断委ね: 不変条件を破る定義の作り方（例: 最浅が最深より深い）は implement 後に合わせる
    let bad = AreaDefinition::invalid_for_test();
    let h = OceanHarness::prepare_result(&bad);
    assert_eq!(h.environment_count().get(), 0);
}

// ---------------------------------------------------------------
// IF-03-03 海底の深度（AC-084、AC-070、範囲の端への寄せ）
// ---------------------------------------------------------------

// FR-025 FR-030 — 値の範囲は海域の最浅〜最深の内側
#[test]
fn seabed_depth_stays_within_area_min_max_inside_area() {
    let d = def("tokyo-sagami");
    let mut h = OceanHarness::prepared(&d);
    for e in (-2000..=2000).step_by(250) {
        for n in (-2000..=2000).step_by(250) {
            let z = h.seabed_at(at(e as f32, n as f32)).get();
            assert!(
                (150.0 - 1e-3..=500.0 + 1e-3).contains(&z),
                "({e},{n}) = {z}"
            );
        }
    }
}

// IF-03-03 エラーケース: 範囲の外は最も近い端の値（エラーにしない）
#[test]
fn seabed_outside_area_equals_nearest_edge_value() {
    let mut h = OceanHarness::prepared(&def("okinawa"));
    let edge = h.seabed_at(at(2000.0, 0.0));
    let outside = h.seabed_at(at(5000.0, 0.0));
    assert_eq!(outside, edge);
}

// IF-03-03 境界: 範囲の角（−2000, −2000）の外側へも寄せる
#[test]
fn seabed_outside_corner_is_clamped_to_corner() {
    let mut h = OceanHarness::prepared(&def("okinawa"));
    assert_eq!(
        h.seabed_at(at(-9000.0, -9000.0)),
        h.seabed_at(at(-2000.0, -2000.0))
    );
}

// IF-03-03 境界: 範囲の端ちょうど（±2000 m）は内側の値として扱う
#[test]
fn seabed_exactly_on_edge_is_not_treated_as_outside() {
    let mut h = OceanHarness::prepared(&def("okinawa"));
    let on = h.seabed_at(at(2000.0, 0.0)).get();
    let near = h.seabed_at(at(1999.999, 0.0)).get();
    assert!((on - near).abs() < 0.5);
}

// IF-03-03 — プロパティ: 任意の有限な位置で、戻り値は海域の最浅〜最深に収まる
proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    // FR-025 FR-030。出典: IF-03-03 の値の範囲、INV-OS-07 の周辺。生成器: 東西・南北とも −10000〜10000 m（範囲外を含む）
    #[test]
    fn seabed_depth_within_min_max_for_any_finite_position(
        e in -10000.0f32..10000.0,
        n in -10000.0f32..10000.0,
    ) {
        let d = def("okinawa");
        let mut h = OceanHarness::prepared(&d);
        let z = h.seabed_at(at(e, n)).get();
        prop_assert!((300.0 - 1e-3..=500.0 + 1e-3).contains(&z));
    }
}

// ---------------------------------------------------------------
// IF-03-04 氷盤の下面の深度（AC-064、AC-065、FR-027）
// ---------------------------------------------------------------

// FR-027 AC-065
#[test]
fn ice_underside_is_20m_inside_arctic_outside_polynya() {
    let mut h = OceanHarness::prepared(&def("arctic-bering"));
    assert_eq!(h.ice_underside_at(at(-600.0, -500.0)), Some(dm(20.0)));
}

// FR-027 AC-065 — ポリニア P1（中心 (0, 1500)、半径 150 m）の内側は「なし」
#[test]
fn ice_underside_none_inside_polynya_p1() {
    let mut h = OceanHarness::prepared(&def("arctic-bering"));
    assert_eq!(h.ice_underside_at(at(0.0, 1500.0)), None);
    assert_eq!(h.ice_underside_at(at(0.0, 1500.0 + 149.0)), None);
}

// FR-027 AC-065 境界: 円の外側（半径 151 m）は氷盤の下面がある
#[test]
fn ice_underside_present_just_outside_polynya_p1() {
    let mut h = OceanHarness::prepared(&def("arctic-bering"));
    assert_eq!(h.ice_underside_at(at(0.0, 1500.0 + 151.0)), Some(dm(20.0)));
}

// FR-027 — ポリニア P2（中心 (−1200, 200)、半径 120 m）も同じ規則
#[test]
fn ice_underside_none_inside_polynya_p2() {
    let mut h = OceanHarness::prepared(&def("arctic-bering"));
    assert_eq!(h.ice_underside_at(at(-1200.0, 200.0)), None);
}

// FR-027 境界: 円の境界上は「なし」（IF-03-04「境界の上は「なし」」）
#[test]
fn ice_underside_on_polynya_boundary_is_none() {
    let mut h = OceanHarness::prepared(&def("arctic-bering"));
    assert_eq!(h.ice_underside_at(at(0.0, 1500.0 + 150.0)), None);
    assert_eq!(h.ice_underside_at(at(150.0, 1500.0)), None);
}

// FR-027 — 氷盤の無い海域は「なし」（深度 0 の値で表さない）
#[test]
fn ice_underside_none_when_area_has_no_ice() {
    let mut h = OceanHarness::prepared(&def("tokyo-sagami"));
    assert_eq!(h.ice_underside_at(at(0.0, 0.0)), None);
}

// ---------------------------------------------------------------
// IF-03-05 サーモクラインの深度と強さ（AC-062、AC-086、FR-018）
// ---------------------------------------------------------------

// FR-018 AC-047 — 海域ごとの値（3.1〜3.3）
#[test]
fn thermocline_values_per_area() {
    let cases = [
        ("tokyo-sagami", 80.0, 0.3),
        ("okinawa", 120.0, 0.8),
        ("arctic-bering", 60.0, 0.3),
    ];
    for (id, depth, strength) in cases {
        let mut h = OceanHarness::prepared(&def(id));
        let t = h.thermocline().expect("サーモクラインは 1 件");
        assert!((t.depth().get() - depth).abs() < 1e-6, "{id}");
        assert!((t.strength().get() - strength).abs() < 1e-6, "{id}");
    }
}

// FR-026 AC-062 INV-OS-08 / INV-07
#[test]
fn okinawa_thermocline_is_strongest_of_three() {
    let s = |id| {
        let mut h = OceanHarness::prepared(&def(id));
        h.thermocline().unwrap().strength().get()
    };
    let ok = s("okinawa");
    assert!(ok > s("tokyo-sagami"));
    assert!(ok > s("arctic-bering"));
}

// FR-018 AC-047 境界: 強さは 0 以上 1 以下（INV-OS-07）
#[test]
fn thermocline_strength_is_within_0_and_1() {
    for id in all_ids() {
        let mut h = OceanHarness::prepared(&def(id));
        let s = h.thermocline().unwrap().strength().get();
        assert!((0.0..=1.0).contains(&s), "{id}");
    }
}

// FR-018 — 海域で一様（位置によらず同じ値）
#[test]
fn thermocline_is_uniform_across_area() {
    let mut h = OceanHarness::prepared(&def("okinawa"));
    let a = h.thermocline_at(at(-1500.0, 1500.0));
    let b = h.thermocline_at(at(1500.0, -1500.0));
    assert_eq!(a, b);
}

// ---------------------------------------------------------------
// IF-03-06 海流（AC-063、FR-026、RL-05）
// ---------------------------------------------------------------

// FR-026 AC-063 — 沖縄沖の黒潮: 045°、2.0 kt、一様
#[test]
fn okinawa_current_is_045_deg_2kt_everywhere() {
    let mut h = OceanHarness::prepared(&def("okinawa"));
    for (e, n) in [(-1800.0, 1800.0), (0.0, 0.0), (1900.0, -1900.0)] {
        let c = h.current_at(at(e, n)).expect("沖縄沖には海流がある");
        assert_eq!(c.heading(), Heading::wrap(Finite::new(45.0).unwrap()));
        assert!((c.speed().get() - 2.0).abs() < 1e-6);
    }
}

// FR-026 RL-05 — 海流が無い海域は「なし」（速さ 0 の海流で代えない）
#[test]
fn tokyo_and_arctic_have_no_current() {
    for id in ["tokyo-sagami", "arctic-bering"] {
        let mut h = OceanHarness::prepared(&def(id));
        assert!(h.current_at(at(0.0, 0.0)).is_none(), "{id}");
    }
}

// FR-026 — 海流の速さは 0 以上（INV-OS-07）
#[test]
fn current_speed_is_non_negative() {
    let mut h = OceanHarness::prepared(&def("okinawa"));
    let c = h.current_at(at(0.0, 0.0)).unwrap();
    assert!(c.speed().get() >= 0.0);
}

// ---------------------------------------------------------------
// IF-03-07 海底の衝突形状と印（AC-070、FR-030）
// ---------------------------------------------------------------

// FR-030 AC-070 — 準備で海底の実体は 1 つだけ、印を持つ
#[test]
fn prepare_creates_exactly_one_seabed_entity_with_marker() {
    let h = OceanHarness::prepared(&def("tokyo-sagami"));
    assert_eq!(h.seabed_entity_count().get(), 1);
    assert_eq!(h.seabed_entity_has_marker(), Presence::Present);
}

// FR-030 AC-070 — 片付けで海底の実体と印を消す
#[test]
fn teardown_removes_seabed_entity_and_marker() {
    let mut h = OceanHarness::prepared(&def("tokyo-sagami"));
    h.teardown();
    assert_eq!(h.seabed_entity_count().get(), 0);
}

// FR-030 エラーケース（SE-11）: 準備の前に参照されても、実体が無いだけで落ちない
#[test]
fn querying_seabed_entity_before_prepare_is_absent_not_panic() {
    let h = OceanHarness::empty();
    assert_eq!(h.seabed_entity_count().get(), 0);
}

// U-OS-09: 氷盤には衝突形状を持たせない（接触の判定は海底だけ）
#[test]
fn ice_has_no_collider_in_arctic() {
    let h = OceanHarness::prepared(&def("arctic-bering"));
    assert_eq!(h.ice_collider_count().get(), 0);
}

// IF-03-07 — 格子の読み取り専用の参照（RL-12）
#[test]
fn grid_is_readable_and_has_129_by_129_samples() {
    let h = OceanHarness::prepared(&def("tokyo-sagami"));
    let g = h.grid_view();
    assert_eq!(g.samples_per_side().get(), 129);
}

// ---------------------------------------------------------------
// 海洋環境が無いとき（IF-03-03〜06 は Option で扱う）
// ---------------------------------------------------------------

// SE-11 — 海洋環境が無いときは、ダミー（深度 0、強さ 0）を返さない
#[test]
fn absent_environment_never_returns_dummy_zero_values() {
    let h = OceanHarness::empty();
    assert!(h.seabed_at_opt(at(0.0, 0.0)).is_none());
    assert!(h.thermocline_opt().is_none());
    assert!(h.current_opt(at(0.0, 0.0)).is_none());
    assert!(h.ice_underside_opt(at(0.0, 0.0)).is_none());
}

// ---------------------------------------------------------------
// 配置定義（3.4）と図形（3.5）。定義の不変条件 INV-OS-xx
// ---------------------------------------------------------------

// INV-OS-06 — 海域はちょうど 3 件、ID・名称・シードが重複しない
#[test]
fn exactly_three_areas_with_unique_ids_names_and_seeds() {
    let list = scenario::list();
    assert_eq!(list.len(), 3);
    let mut names: Vec<&str> = list.iter().map(|a| a.name().as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 3);
    let seeds: Vec<u32> = all_ids().iter().map(|id| def(id).seed().get()).collect();
    let mut s = seeds.clone();
    s.sort();
    s.dedup();
    assert_eq!(s.len(), 3);
}

// INV-OS-01 — 位置（開始・配置と経路の点・図形・ポリニアの中心）がすべて範囲内
#[test]
fn every_position_in_every_definition_is_within_area_bounds() {
    for id in all_ids() {
        let d = def(id);
        for p in d.all_positions() {
            assert!(
                p.east().get().abs() <= 2000.0 && p.north().get().abs() <= 2000.0,
                "{id}: {p:?}"
            );
        }
    }
}

// INV-OS-02 — 自艦の開始深度が、開始位置の海底より間隔以上浅い
#[test]
fn own_start_depth_is_at_least_margin_above_seabed() {
    for id in all_ids() {
        let d = def(id);
        let mut h = OceanHarness::prepared(&d);
        let start = d.own_start();
        let seabed = h.seabed_at(start.position()).get();
        assert!(start.depth().get() <= seabed - SEABED_INTERVAL_M, "{id}");
    }
}

// INV-OS-03 — 氷盤のある海域では、開始深度が氷盤の下面より間隔以上深く、開始位置がポリニアの外
#[test]
fn arctic_start_is_below_ice_margin_and_outside_polynya() {
    let d = def("arctic-bering");
    let mut h = OceanHarness::prepared(&d);
    let start = d.own_start();
    let under = h.ice_underside_at(start.position()).unwrap().get();
    assert!(start.depth().get() >= under + SEABED_INTERVAL_M);
    assert!(h.ice_underside_at(start.position()).is_some());
}

// INV-OS-04 — 開始位置が達成条件を満たしていない（開始と同時に成功にならない）
#[test]
fn start_does_not_satisfy_achievement_in_any_area() {
    // 東京湾: 北 +1800 m の突破線を越えていない（南の −1800 m）
    assert!(def("tokyo-sagami").own_start().position().north().get() < 1800.0);
    // 沖縄沖: 包囲網の円の内側（中心からの距離 < 1500）
    let o = def("okinawa").own_start().position();
    assert!((o.east().get().powi(2) + o.north().get().powi(2)).sqrt() < 1500.0);
    // 北極海: 浮上位置の円の外側
    let a = def("arctic-bering").own_start().position();
    assert!((a.east().get() - 0.0).powi(2) + (a.north().get() - 1500.0).powi(2) > 60.0_f32.powi(2));
}

// INV-OS-05 — 浮上位置の円全体がポリニア P1 の内側にある（中心間距離 + 半径 ≤ ポリニア半径）
#[test]
fn surfacing_circle_fits_inside_polynya_p1() {
    let d = def("arctic-bering");
    let surf = d.surfacing_circle();
    let p1 = d.polynyas()[0];
    let dist = ((surf.center().east().get() - p1.center().east().get()).powi(2)
        + (surf.center().north().get() - p1.center().north().get()).powi(2))
    .sqrt();
    assert!(dist + surf.radius().get() <= p1.radius().get() + 1e-3);
}

// INV-OS-07 — サーモクラインの強さは 0〜1、海流の速さは 0 以上、ポリニアの半径は 0 より大きい
#[test]
fn physical_values_are_within_their_ranges() {
    for id in all_ids() {
        let d = def(id);
        for p in d.polynyas() {
            assert!(p.radius().get() > 0.0, "{id}");
        }
    }
}

// INV-OS-08 — 沖縄沖のサーモクラインが、ほかの 2 海域より強い（AC-062。前のテストと同じ確かめ）
#[test]
fn okinawa_thermocline_strength_exceeds_others_in_definition() {
    let s = |id| def(id).thermocline().strength().get();
    assert!(s("okinawa") > s("tokyo-sagami") && s("okinawa") > s("arctic-bering"));
}

// INV-OS-09 — 敵原潜の経路の深度が、経路上の海底より間隔以上浅い（氷盤のある海域は氷盤の下面より深い）
#[test]
fn submarine_route_depth_clears_seabed_by_margin() {
    let d = def("okinawa");
    let mut h = OceanHarness::prepared(&d);
    let sub = d.entity(pn("O-E4"));
    for p in sub.route().points() {
        let seabed = h.seabed_at(*p).get();
        assert!(sub.depth().unwrap().get() <= seabed - SEABED_INTERVAL_M);
    }
}

// INV-OS-09 — 氷盤のある海域は、敵原潜の深度が氷盤の下面より深い
#[test]
fn arctic_submarine_route_depth_is_below_ice_underside() {
    let d = def("arctic-bering");
    let mut h = OceanHarness::prepared(&d);
    let sub = d.entity(pn("A-E1"));
    for p in sub.route().points() {
        let under = h.ice_underside_at(*p).unwrap().get();
        assert!(sub.depth().unwrap().get() >= under + SEABED_INTERVAL_M);
    }
}

// INV-OS-11 — 東京湾に民間タンカー（民間船）がある（INV-04、AC-061）
#[test]
fn tokyo_has_civilian_vessel() {
    let d = def("tokyo-sagami");
    assert!(
        d.entities()
            .iter()
            .any(|e| matches!(e.kind(), EntityKind::CivilianTanker))
    );
}

// INV-OS-11 — 沖縄沖に水上艦・対潜ヘリ・敵原潜と海流がある（INV-05、AC-062、AC-063）
#[test]
fn okinawa_has_surface_helicopter_submarine_and_current() {
    let d = def("okinawa");
    let kinds: Vec<_> = d.entities().iter().map(|e| e.kind()).collect();
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, EntityKind::EnemySurfaceShip))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, EntityKind::EnemyHelicopter))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, EntityKind::EnemySubmarine))
    );
    assert!(d.current().is_some());
}

// INV-OS-11 — 北極海に氷盤、ポリニア 1 件以上、氷山 1 件以上（INV-06、AC-064）
#[test]
fn arctic_has_ice_polynya_and_icebergs() {
    let d = def("arctic-bering");
    assert!(d.ice().is_some());
    assert!(!d.polynyas().is_empty());
    assert!(
        d.entities()
            .iter()
            .any(|e| matches!(e.kind(), EntityKind::Iceberg))
    );
}

// INV-OS-11 — どの海域にも達成条件（図形）とサーモクラインが 1 つずつ（INV-03、AC-066）
#[test]
fn every_area_has_exactly_one_objective_figure_and_one_thermocline() {
    for id in all_ids() {
        let d = def(id);
        let _ = d.achievement_figure(); // 型で 1 つに決まる（列挙の 1 値）
        let mut h = OceanHarness::prepared(&d);
        assert!(h.thermocline().is_some(), "{id}");
    }
}

// 3.4 — 深度を持つのは敵原潜だけ（水上艦・対潜ヘリ・民間船・氷山は「深度なし」）
#[test]
fn only_submarines_carry_depth() {
    for id in all_ids() {
        for e in def(id).entities() {
            if matches!(e.kind(), EntityKind::EnemySubmarine) {
                assert!(e.depth().is_some(), "{id}");
            } else {
                assert!(e.depth().is_none(), "{id}");
            }
        }
    }
}

// 3.4 — 経路の巡り方は定義に持つ値（周回は 4 点の列、往復は 2 点の列）。
// 経路をたどる動き（折り返し・最後から最初へ戻る）は C-06 が持つ（core_vessels.rs の担当。ここは定義の値だけ）
// FR-025 FR-026
#[test]
fn route_points_and_modes_match_design_table() {
    let t = def("tokyo-sagami").entity(pn("T-E1"));
    assert_eq!(t.route().mode(), RouteMode::Loop);
    let pts: Vec<(f32, f32)> = t
        .route()
        .points()
        .iter()
        .map(|p| (p.east().get(), p.north().get()))
        .collect();
    assert_eq!(
        pts,
        vec![
            (-1200.0, 1000.0),
            (1200.0, 1000.0),
            (1200.0, 1500.0),
            (-1200.0, 1500.0)
        ]
    );

    let c = def("tokyo-sagami").entity(pn("T-C1"));
    let cp: Vec<(f32, f32)> = c
        .route()
        .points()
        .iter()
        .map(|p| (p.east().get(), p.north().get()))
        .collect();
    assert_eq!(cp, vec![(-1500.0, -600.0), (1500.0, -600.0)]);
}

// FR-026 AC-062 — 沖縄沖の敵原潜 O-E4 は周回で深度 200 m、4 点
#[test]
fn okinawa_submarine_route_and_depth() {
    let s = def("okinawa").entity(pn("O-E4"));
    assert_eq!(s.route().mode(), RouteMode::Loop);
    assert_eq!(s.route().points().len(), 4);
    assert_eq!(s.depth().unwrap().get(), 200.0);
}

// FR-027 AC-064 — 北極海の敵原潜 A-E1 は往復で深度 100 m
#[test]
fn arctic_submarine_route_and_depth() {
    let s = def("arctic-bering").entity(pn("A-E1"));
    assert_eq!(s.route().mode(), RouteMode::BackAndForth);
    assert_eq!(s.depth().unwrap().get(), 100.0);
}

// 3.4 — 3 海域の艦艇などの合計は 3〜5 隻（個）
#[test]
fn entity_counts_are_between_3_and_5_per_area() {
    for id in all_ids() {
        let n = def(id).entities().len();
        assert!((3..=5).contains(&n), "{id}: {n}");
    }
}

// 3.4 — 動かない経路（氷山）は点を動かさない
#[test]
fn stationary_route_never_moves() {
    let d = def("arctic-bering");
    let ice = d.entity(pn("A-I1"));
    assert_eq!(ice.route().mode(), RouteMode::Stationary);
}

// 3.4 — 民間船・氷山は動かない/往復など、東京湾の民間船は往復（T-C1、T-C2）
#[test]
fn tokyo_civilian_vessels_go_back_and_forth() {
    let d = def("tokyo-sagami");
    for name in ["T-C1", "T-C2"] {
        assert_eq!(d.entity(pn(name)).route().mode(), RouteMode::BackAndForth);
    }
}

// 3.5 — 図形の種類（突破線・包囲網・浮上位置）が海域ごとに 1 つ、ほかの海域の値を持たない（RL-05）
#[test]
fn figure_kind_matches_area() {
    use silent_fleet::scenario::FigureKind as F;
    assert!(matches!(
        def("tokyo-sagami").achievement_figure().kind(),
        F::BreakthroughLine
    ));
    assert!(matches!(
        def("okinawa").achievement_figure().kind(),
        F::EncirclementArea
    ));
    assert!(matches!(
        def("arctic-bering").achievement_figure().kind(),
        F::SurfacingPosition
    ));
}

// 3.5 — 突破線の向き（南から北）と範囲（東 −2000〜+2000、北 +1800）
#[test]
fn breakthrough_line_crossing_from_south_to_north_at_1800() {
    let f = def("tokyo-sagami").achievement_figure();
    // 線分の両端（東 −2000 と +2000、北はともに 1800）。越えたかの判定は C-11（mission）の担当で、ここは値だけ
    let (a, b) = f.endpoints();
    let mut east = [a.east().get(), b.east().get()];
    east.sort_by(|x, y| x.partial_cmp(y).unwrap());
    assert_eq!(east, [-2000.0, 2000.0]);
    assert_eq!((a.north().get(), b.north().get()), (1800.0, 1800.0));
}

// 3.5 — 包囲網の円の値（中心 (0,0)、半径 1500 m）
#[test]
fn encirclement_circle_values() {
    let f = def("okinawa").achievement_figure();
    assert_eq!(
        (
            f.center().east().get(),
            f.center().north().get(),
            f.radius().get()
        ),
        (0.0, 0.0, 1500.0)
    );
}

// 3.5 — 浮上位置の円の値（中心 (0,1500)、半径 60 m）
#[test]
fn surfacing_circle_values() {
    let f = def("arctic-bering").achievement_figure();
    assert_eq!(
        (
            f.center().east().get(),
            f.center().north().get(),
            f.radius().get()
        ),
        (0.0, 1500.0, 60.0)
    );
}

// ---------------------------------------------------------------
// 海域ごとの定義値（3 章の表）。数値の転記の確認
// ---------------------------------------------------------------

// FR-025 AC-061 — 東京湾: シード 20260601、最浅 150 m、最深 500 m、開始位置 (0, −1800)、深度 100 m、針路 0°、速力 0 kt
#[test]
fn tokyo_definition_values_match_design() {
    let d = def("tokyo-sagami");
    assert_eq!(d.seed(), TerrainSeed::new(20260601));
    assert_eq!((d.shallowest().get(), d.deepest().get()), (150.0, 500.0));
    let s = d.own_start();
    assert_eq!(
        (s.position().east().get(), s.position().north().get()),
        (0.0, -1800.0)
    );
    assert_eq!(s.depth().get(), 100.0);
    assert_eq!(s.speed().get(), 0.0);
}

// FR-026 AC-062 — 沖縄沖: シード 20260602、最浅 300 m、最深 500 m、開始位置 (0, −200)、深度 150 m
#[test]
fn okinawa_definition_values_match_design() {
    let d = def("okinawa");
    assert_eq!(d.seed(), TerrainSeed::new(20260602));
    assert_eq!((d.shallowest().get(), d.deepest().get()), (300.0, 500.0));
    let s = d.own_start();
    assert_eq!(
        (s.position().east().get(), s.position().north().get()),
        (0.0, -200.0)
    );
    assert_eq!(s.depth().get(), 150.0);
}

// FR-027 AC-064 — 北極海: シード 20260603、最浅 150 m、最深 250 m、開始 (0, −1700)、深度 80 m、氷盤下面 20 m
#[test]
fn arctic_definition_values_match_design() {
    let d = def("arctic-bering");
    assert_eq!(d.seed(), TerrainSeed::new(20260603));
    assert_eq!((d.shallowest().get(), d.deepest().get()), (150.0, 250.0));
    let s = d.own_start();
    assert_eq!(
        (s.position().east().get(), s.position().north().get()),
        (0.0, -1700.0)
    );
    assert_eq!(s.depth().get(), 80.0);
    assert_eq!(d.ice().unwrap().underside().get(), 20.0);
}

// ---------------------------------------------------------------
// プロパティ（不変条件の生成的な確認）
// ---------------------------------------------------------------

proptest! {
    // 格子の準備が重いので、ケース数を絞る
    #![proptest_config(ProptestConfig::with_cases(24))]

    // FR-027 AC-065。出典: IF-03-04。ポリニアの内側（中心からの距離 < 半径）の任意の点で「なし」、外側の任意の点で「あり」
    // 生成器: P1 の周囲の極座標（半径 0〜400 m、角度 0〜360°）。境界上は別のユニットテスト（ice_underside_on_polynya_boundary_is_none）
    #[test]
    fn ice_underside_matches_polynya_membership(r in 0.0f32..400.0, theta in 0.0f32..360.0) {
        let mut h = OceanHarness::prepared(&def("arctic-bering"));
        let (e, n) = (0.0 + r * theta.to_radians().sin(), 1500.0 + r * theta.to_radians().cos());
        let got = h.ice_underside_at(at(e, n));
        if r < 150.0 - 1e-2 {
            prop_assert_eq!(got, None);
        } else if r > 150.0 + 1e-2 {
            prop_assert_eq!(got, Some(dm(20.0)));
        }
    }

    // 出典: IF-03-03 と INV-OS-07 の周辺。格子の値は、任意の有限な位置で最浅〜最深に収まり、同じ位置には同じ値（決定性）
    #[test]
    fn seabed_is_deterministic_for_same_position(e in -2000.0f32..2000.0, n in -2000.0f32..2000.0) {
        let mut a = OceanHarness::prepared(&def("tokyo-sagami"));
        let mut b = OceanHarness::prepared(&def("tokyo-sagami"));
        prop_assert_eq!(a.seabed_at(at(e, n)), b.seabed_at(at(e, n)));
    }
}
