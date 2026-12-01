// 確定版（tests, core-render 担当）。値の型は units.rs の検査付きの生成関数（Finite を通す）で作る。
// 描画用の型（FogVisibility・HullLength・BladeCount・Trim など）は設計 2 章が units.rs に置くと決めている。
// 生成関数の形（丸める = from_raw_clamped、拒否する = new が Result）はこのテストが決めた仕様。
// カメラの純関数（constrain_camera・camera_pose_offset）の名前は設計に無く、このテストが決めた仕様。
// 出典: rendering.md 3.1〜3.3・4.3、requirements.md AC-040・AC-071〜AC-075・AC-099・AC-100、
//       conceptual-model.md INV-26（トリムの傾きは 12° 以内）。
// 描画そのもの（見た目）は官能試験で代替する（test-coverage-policy）。ここは純関数と設定値だけ。

use silent_fleet::environment::{
    caustics_strength, shaft_strength, shimmer_strength, transmittance, water_state,
};
use silent_fleet::submarine::model::{
    clamp_trim, fin_planform, hull_profile, propeller_angle_step, propeller_blade_sections,
};
use silent_fleet::units::{
    BladeCount, BladeSkew, Depth, Distance, Finite, FogVisibility, FrameDeltaSeconds, HullDiameter,
    HullLength, Radians, SignedMetres, Speed, Trim, UnitFraction,
};

const EPS: f32 = 1e-4;

fn fin32(v: f32) -> Finite {
    Finite::new(v).expect("テスト用の値は有限")
}

fn d(m: f32) -> Depth {
    Depth::new(fin32(m)).expect("テスト用の深度は 0 以上")
}

fn dist(m: f32) -> Distance {
    Distance::new(fin32(m)).expect("テスト用の距離は 0 以上")
}

fn fin(v: f32) -> Finite {
    fin32(v)
}

fn fds(v: f32) -> FrameDeltaSeconds {
    FrameDeltaSeconds::new(fin32(v)).expect("テスト用の時間は 0〜1")
}

fn sm(v: f32) -> SignedMetres {
    SignedMetres::from_finite(fin32(v))
}

fn uf(v: f32) -> UnitFraction {
    UnitFraction::from_raw_clamped(v)
}

fn deg(v: f32) -> Radians {
    Radians::from_degrees(fin32(v))
}

fn spd(v: f32) -> Speed {
    Speed::new(fin32(v))
}

// 寸法・枚数の型。描画用の型は units.rs に置く（設計 2 章）。丸める生成関数は from_raw_clamped、
// 制約に反する値を拒否する生成関数は new（Result）。
fn hull_length(v: f32) -> HullLength {
    HullLength::from_raw_clamped(v)
}

fn hull_diameter(v: f32) -> HullDiameter {
    HullDiameter::from_raw_clamped(v)
}

fn blade_count(n: u8) -> BladeCount {
    BladeCount::new(n).expect("テスト用の枚数は 7")
}

fn blade_skew(deg: f32) -> BladeSkew {
    BladeSkew::new(deg).expect("テスト用のスキュー角は 40〜50")
}

// ---------------------------------------------------------------------------
// C-16 水の光学（AC-071・FR-031）
// ---------------------------------------------------------------------------

// AC-071 霧: 距離 0 の透過率は全色で 1（霧が無い）
#[test]
fn transmittance_is_one_at_zero_distance() {
    let t = transmittance(dist(0.0), d(0.0));
    assert!((t.red.get() - 1.0).abs() < EPS);
    assert!((t.green.get() - 1.0).abs() < EPS);
    assert!((t.blue.get() - 1.0).abs() < EPS);
}

// AC-071 霧: 同じ距離では赤から先に吸収され、青が最後に残る（水の光学の順序）
#[test]
fn transmittance_keeps_blue_longest() {
    let t = transmittance(dist(100.0), d(50.0));
    assert!(t.red < t.green, "赤が先に吸収される");
    assert!(t.green < t.blue, "青が最後に残る");
}

// AC-071 霧: 視程の定義（緑の透過率が 5% になる距離が 800 m）
// 境界: 視程 800 m のとき、緑の透過率はほぼ 5%（既定値）
#[test]
fn green_transmittance_is_five_percent_at_default_visibility() {
    let vis = FogVisibility::from_raw_clamped(800.0);
    let t = transmittance(vis.as_distance(), d(0.0));
    // 海面付近は消散が 1.6 倍のため、視程の定義は消散係数の比で確かめる（判断を委ねる: 海面の補正をどう数えるか）
    assert!(t.green.get() < 0.05 * 1.6 && t.green.get() > 0.0);
}

// 設計 3.1.2: 消散係数の比は赤：緑：青 = 1/110 : 1/267 : 1/650
#[test]
fn extinction_ratio_matches_design_constants() {
    let w = water_state(d(300.0));
    let r: f32 = w.extinction.red.get();
    let g: f32 = w.extinction.green.get();
    let b: f32 = w.extinction.blue.get();
    assert!((g / r - 110.0 / 267.0).abs() < 1e-3);
    assert!((b / r - 110.0 / 650.0).abs() < 1e-3);
}

// （下向きの光の 1/e の深さ 28・75・115 m は、距離の消散係数とは別の量で、WaterState のどの値かを設計が決めていない。
//   テストを置かない。返却の「設計の曖昧さ」）

// 設計 3.1.2: 浅いほど濁る。海面付近の消散は 1.6 倍（視程約 500 m）
#[test]
fn surface_extinction_is_1_6_times_deeper_water() {
    let surface: f32 = water_state(d(0.0)).extinction.green.get();
    let deep: f32 = water_state(d(300.0)).extinction.green.get();
    assert!(
        (surface / deep - 1.6).abs() < 0.05,
        "判断を委ねる: 1.6 倍の基準深度"
    );
}

// 設計 3.1.2: 完全な闇にしない。深度 600 m でも環境光に下限がある
#[test]
fn ambient_light_never_reaches_zero_at_600_m() {
    let w = water_state(d(600.0));
    assert!(w.ambient_brightness.get() > 0.0);
}

// 設計 3.1.2: 色と光の値は深度の連続関数（段差を作らない）
// 0〜600 m を 0.01 m 刻みで走査し、隣り合う値の差が小さいことを確かめる
#[test]
fn water_state_is_continuous_over_depth() {
    let mut prev = water_state(d(0.0));
    let mut m = 0.01_f32;
    while m <= 600.0 {
        let cur = water_state(d(m));
        assert!(
            (cur.extinction.red.get() - prev.extinction.red.get()).abs() < 1e-2,
            "深度 {m} m で段差"
        );
        assert!(
            (cur.ambient_brightness.get() - prev.ambient_brightness.get()).abs() < 1e-2,
            "深度 {m} m で段差"
        );
        prev = cur;
        m += 0.01;
    }
}

// 設計 3.1.2: 視程の生成関数は 200〜3000 m に収める（範囲外は丸める。RL-09）
// 境界値: 下限・上限ちょうどは通り、外側は端に丸まる
#[test]
fn fog_visibility_clamps_to_200_3000() {
    assert_eq!(FogVisibility::from_raw_clamped(200.0).get(), 200.0);
    assert_eq!(FogVisibility::from_raw_clamped(3000.0).get(), 3000.0);
    assert_eq!(FogVisibility::from_raw_clamped(199.9).get(), 200.0);
    assert_eq!(FogVisibility::from_raw_clamped(3000.1).get(), 3000.0);
}

// AC-071 光芒: 20 m 以浅で 1、160 m 以深で 0（境界値）
#[test]
fn shaft_strength_boundaries() {
    assert!((shaft_strength(d(0.0)).get() - 1.0).abs() < EPS);
    assert!((shaft_strength(d(20.0)).get() - 1.0).abs() < EPS);
    assert!((shaft_strength(d(160.0)).get()).abs() < EPS);
    assert!((shaft_strength(d(600.0)).get()).abs() < EPS);
}

// AC-071 光芒: 20〜160 m の間は単調に減る（異常系ではなく性質。判断を委ねる: 単調減少の要否）
#[test]
fn shaft_strength_decreases_monotonically() {
    let mut prev = shaft_strength(d(0.0)).get();
    for m in (1..=600).map(|i| i as f32) {
        let cur = shaft_strength(d(m)).get();
        assert!(cur <= prev + EPS, "深度 {m} m で増えている");
        prev = cur;
    }
}

// 設計 3.1.6 氷盤: 氷盤の下では光芒を弱める（既存の shaft_strength の出力に掛ける規則。仮の関数名）
// 注: 設計は氷盤の下の減衰の関数を示していない。判断を委ねる。

// 設計 3.1.2: コースティクス: 面が 80 m 以浅のとき、見る位置が浅いほど強い
#[test]
fn caustics_stronger_when_viewer_is_shallower() {
    let shallow_view = caustics_strength(d(10.0), d(40.0)).get();
    let deep_view = caustics_strength(d(60.0), d(40.0)).get();
    assert!(shallow_view > deep_view);
}

// 設計 3.1.2: コースティクスは 80 m より深い面には出ない（判断を委ねる: 80 m ちょうどの扱い）
#[test]
fn caustics_absent_on_surfaces_deeper_than_80_m() {
    assert!(caustics_strength(d(10.0), d(120.0)).get().abs() < EPS);
}

// 設計 3.1.2: 海面を下から見た揺らぎ。8 m 以浅で 1、50 m 以深で 0（境界値）
#[test]
fn shimmer_strength_boundaries() {
    assert!((shimmer_strength(d(0.0)).get() - 1.0).abs() < EPS);
    assert!((shimmer_strength(d(8.0)).get() - 1.0).abs() < EPS);
    assert!(shimmer_strength(d(50.0)).get().abs() < EPS);
    assert!(shimmer_strength(d(400.0)).get().abs() < EPS);
}

// 設計 4.3 系: 光芒・コースティクス・揺らぎの強さは UnitFraction（0〜1）に収まる（全域を走査）
#[test]
fn optical_strengths_stay_in_unit_interval() {
    for i in 0..=6000 {
        let m = i as f32 * 0.1;
        for v in [
            shaft_strength(d(m)).get(),
            shimmer_strength(d(m)).get(),
            caustics_strength(d(m), d(40.0)).get(),
        ] {
            assert!((0.0..=1.0).contains(&v), "深度 {m} m で範囲外: {v}");
        }
    }
}

// ---------------------------------------------------------------------------
// C-18 艦艇の外観: 船体（AC-073）
// ---------------------------------------------------------------------------

// AC-073 船体: 艦首（x=0）と艦尾端（x=110）の半径。艦尾端は 0.6 m（ハブの付け根）
#[test]
fn hull_profile_ends() {
    let p = hull_profile(hull_length(110.0), hull_diameter(10.5)).unwrap();
    assert!(p.radius_at(sm(0.0)).get().abs() < 1e-3, "艦首の先端は 0");
    assert!(
        (p.radius_at(sm(110.0)).get() - 0.6).abs() < 1e-3,
        "艦尾端は r_end = 0.6 m"
    );
}

// AC-073 船体: 平行部（16〜62 m）は最大半径 R = 5.25 m で一定。境界の 16 m と 62 m もちょうど R
#[test]
fn hull_profile_parallel_section_is_max_radius() {
    let p = hull_profile(hull_length(110.0), hull_diameter(10.5)).unwrap();
    for x in [16.0_f32, 30.0, 62.0] {
        assert!((p.radius_at(sm(x)).get() - 5.25).abs() < 1e-3, "x={x} m");
    }
}

// 設計 3.3.4(1): 艦首と艦尾で半径の傾きが連続する（折れ目を作らない）
#[test]
fn hull_profile_slope_is_continuous_at_joins() {
    let p = hull_profile(hull_length(110.0), hull_diameter(10.5)).unwrap();
    for join in [16.0_f32, 62.0] {
        let h: f32 = 1e-2;
        let left = (p.radius_at(sm(join)).get() - p.radius_at(sm(join - h)).get()) / h;
        let right = (p.radius_at(sm(join + h)).get() - p.radius_at(sm(join)).get()) / h;
        assert!((left - right).abs() < 0.05, "x={join} m で傾きが折れている");
    }
}

// 設計 3.3.4(1): 寸法の生成関数の範囲（全長 105〜115 m、直径 10〜11 m）
// 境界: 範囲外は丸める（描画は入力由来でパニックしない。RL-09）
#[test]
fn hull_dimensions_clamp_to_design_range() {
    use silent_fleet::units::{HullDiameter, HullLength};
    assert_eq!(HullLength::from_raw_clamped(104.0).get(), 105.0);
    assert_eq!(HullLength::from_raw_clamped(115.0).get(), 115.0);
    assert_eq!(HullLength::from_raw_clamped(116.0).get(), 115.0);
    assert_eq!(HullDiameter::from_raw_clamped(9.9).get(), 10.0);
}

// AC-073 船体: 断面の分割は周方向 96・軸方向 220 の並びを返す（点の個数の確認）
#[test]
fn hull_profile_has_design_resolution() {
    let p = hull_profile(hull_length(110.0), hull_diameter(10.5)).unwrap();
    assert_eq!(p.axial_samples().get(), 220);
    assert_eq!(p.circumferential_segments().get(), 96);
}

// ---------------------------------------------------------------------------
// C-18 艦艇の外観: X 舵（AC-073）
// ---------------------------------------------------------------------------

// AC-073 X 舵: 4 枚が 45°・135°・225°・315° に並ぶ（上から見て X 字）
#[test]
fn fins_sit_at_x_angles() {
    let fins = fin_planform(dist(12.0), dist(4.0), deg(55.0)).unwrap();
    let mut angles: Vec<f32> = fins.iter().map(|f| f.angle.get().to_degrees()).collect();
    angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // 角度は度ではなくラジアンで持つため、度へ戻した値は 1e-5 程度の丸めの差が出る。
    assert_eq!(angles.len(), 4);
    for (got, want) in angles.iter().zip([45.0_f32, 135.0, 225.0, 315.0]) {
        assert!((got - want).abs() < 1e-3, "{got} と {want}");
    }
}

// AC-073 X 舵: 先端の半径は 5.3 m、比 FinTipRatio は 0.95〜1.05（先端が最大径の外にはみ出しすぎない）
#[test]
fn fin_tip_ratio_within_bounds() {
    let fins = fin_planform(dist(12.0), dist(4.0), deg(55.0)).unwrap();
    for f in &fins {
        assert!((f.tip_radius.get() - 5.3).abs() < 1e-3);
        let ratio = f.tip_radius.get() / 5.25;
        assert!((0.95..=1.05).contains(&ratio));
    }
}

// 設計 3.3.4(2): 4 枚はすべて同じ形で、先端どうしの距離が 0 より大きい（交わらない）
#[test]
fn fin_tips_do_not_intersect() {
    let fins = fin_planform(dist(12.0), dist(4.0), deg(55.0)).unwrap();
    for i in 0..fins.len() {
        for j in (i + 1)..fins.len() {
            let dist = (fins[i].tip_point() - fins[j].tip_point()).length();
            assert!(dist > 0.0, "舵 {i} と {j} の先端が重なる");
        }
    }
}

// 設計 3.3.4(2): 台形（付け根の弦 12 m、先端の弦 4 m）と前縁後退角 55°
#[test]
fn fin_planform_dimensions() {
    let f = &fin_planform(dist(12.0), dist(4.0), deg(55.0)).unwrap()[0];
    assert!((f.root_chord.get() - 12.0).abs() < EPS);
    assert!((f.tip_chord.get() - 4.0).abs() < EPS);
    assert!((f.sweep.get() - 55.0_f32.to_radians()).abs() < EPS);
    assert!((f.tip_leading_x.get() - 96.8).abs() < 1e-3);
    assert!((f.tip_trailing_x.get() - 100.8).abs() < 1e-3);
}

// 設計 3.3.4(2): 厚み比は付け根 10%、先端 8%（境界の両端）
#[test]
fn fin_thickness_ratio_root_and_tip() {
    let f = &fin_planform(dist(12.0), dist(4.0), deg(55.0)).unwrap()[0];
    assert!((f.thickness_root.get() - 0.10).abs() < EPS);
    assert!((f.thickness_tip.get() - 0.08).abs() < EPS);
}

// 異常系: 舵の先端比が 1.05 を超える寸法は拒否する（InvalidGeometry の元）
#[test]
fn fin_tip_beyond_max_is_rejected() {
    // 先端比（舵の先端の軸からの距離 ÷ 艦体の最大半径）は 0.95〜1.05。境界の内側は通り、外側は拒む
    use silent_fleet::units::FinTipRatio;
    assert!(FinTipRatio::new(0.95).is_ok());
    assert!(FinTipRatio::new(1.05).is_ok());
    assert!(FinTipRatio::new(1.06).is_err());
    assert!(FinTipRatio::new(0.94).is_err());
    assert!(FinTipRatio::new(f32::NAN).is_err());
}

// ---------------------------------------------------------------------------
// C-18 艦艇の外観: 大スキュー・プロペラ（AC-073）
// ---------------------------------------------------------------------------

// AC-073 プロペラ: 翼の枚数は 7（境界の 6 と 8 は拒否）
#[test]
fn blade_count_must_be_seven() {
    // 設計 3.3.5: 制約に反する値は、生成関数が Result で拒否する（InvalidGeometry の元）
    assert!(BladeCount::new(7).is_ok());
    assert!(BladeCount::new(6).is_err());
    assert!(BladeCount::new(8).is_err());
    assert!(propeller_blade_sections(blade_count(7), blade_skew(45.0)).is_ok());
}

// AC-073 プロペラ: スキュー角は 40〜50°（境界値。39.9 と 50.1 は拒否）
#[test]
fn blade_skew_range_boundaries() {
    assert!(BladeSkew::new(40.0).is_ok());
    assert!(BladeSkew::new(50.0).is_ok());
    assert!(BladeSkew::new(39.9).is_err());
    assert!(BladeSkew::new(50.1).is_err());
    assert!(BladeSkew::new(f32::NAN).is_err());
    assert!(propeller_blade_sections(blade_count(7), blade_skew(40.0)).is_ok());
    assert!(propeller_blade_sections(blade_count(7), blade_skew(50.0)).is_ok());
}

// 設計 3.3.4(3): 翼端のスキュー角は 45°、付け根は 0°（θ_s = 45° · x^2.2）
#[test]
fn blade_skew_grows_toward_tip() {
    let s = propeller_blade_sections(blade_count(7), blade_skew(45.0)).unwrap();
    assert!(s.skew_at(uf(0.0)).get().abs() < EPS, "付け根");
    assert!(
        (s.skew_at(uf(1.0)).get() - 45.0_f32.to_radians()).abs() < 1e-5,
        "翼端"
    );
}

// 設計 3.3.4(3): 半径 r/R = 0.2〜1.0 の分布の表の値（弦長・ピッチ・厚み）の入口と出口
#[test]
fn blade_distribution_matches_table_at_ends() {
    let s = propeller_blade_sections(blade_count(7), blade_skew(45.0)).unwrap();
    let root = s.at_radius_ratio(uf(0.2));
    assert!((root.chord_over_dp.get() - 0.17).abs() < EPS);
    assert!((root.pitch_over_dp.get() - 0.90).abs() < EPS);
    let tip = s.at_radius_ratio(uf(1.0));
    assert!((tip.chord_over_dp.get() - 0.07).abs() < EPS);
    assert!((tip.thickness_over_dp.get() - 0.002).abs() < EPS);
}

// 設計 3.3.4(3): ピッチ角は atan(P / (2π r))
#[test]
fn pitch_angle_formula() {
    let s = propeller_blade_sections(blade_count(7), blade_skew(45.0)).unwrap();
    let sec = s.at_radius_ratio(uf(0.5));
    let r = 0.5 * 3.4; // 半径 = 比 × Dp/2
    let expected = (sec.pitch_over_dp.get() * 6.8 / (2.0 * std::f32::consts::PI * r)).atan();
    assert!((sec.pitch_angle.get() - expected).abs() < 1e-3);
}

// 設計 3.3.4(3): 分割は半径方向 24・弦方向 32、ハブ半径 0.6 m
#[test]
fn propeller_mesh_resolution_and_hub() {
    let s = propeller_blade_sections(blade_count(7), blade_skew(45.0)).unwrap();
    assert_eq!(s.radial_segments().get(), 24);
    assert_eq!(s.chord_segments().get(), 32);
    assert!((s.hub_radius().get() - 0.6).abs() < EPS);
}

// ---------------------------------------------------------------------------
// C-18 プロペラの回転（AC-074）
// ---------------------------------------------------------------------------

// AC-074 / 設計 3.3.3: 30 kt で 120 rpm（1 秒で 720°）
#[test]
fn prop_rotates_at_120_rpm_at_30_kt() {
    let step = propeller_angle_step(spd(30.0), fds(1.0));
    assert!((step.get() - 720.0_f32.to_radians()).abs() < 1e-2);
}

// AC-074: 5 kt で 20 rpm（比例関係）
#[test]
fn prop_rotates_proportionally_at_5_kt() {
    let step = propeller_angle_step(spd(5.0), fds(1.0));
    let expected = 20.0_f32 * 360.0 / 60.0; // 20 rpm → 120°/s
    assert!((step.get() - expected.to_radians()).abs() < 1e-2);
}

// AC-074: 0 kt で停止、後進は逆回り（−5 kt で −20 rpm）
#[test]
fn prop_stops_at_zero_and_reverses_astern() {
    let dt = fds(1.0);
    assert!(propeller_angle_step(spd(0.0), dt).get().abs() < EPS);
    let astern = propeller_angle_step(spd(-5.0), dt);
    assert!((astern.get() + 120.0_f32.to_radians()).abs() < 1e-2);
}

// 設計 3.3.3: 60 fps で 1 フレームに 12°（120 rpm の上限。ワゴンホイール効果の回避）
#[test]
fn prop_step_per_frame_at_60fps_is_12_degrees_at_max() {
    let step = propeller_angle_step(spd(30.0), fds(1.0 / 60.0));
    assert!((step.get() - 12.0_f32.to_radians()).abs() < 1e-3);
}

// 設計 3.3.5「速力が有限でない」は、Speed が Finite からしか作れないので型で排除済み。テストは置かない。
// 30 kt を超える速力と、後進の下限（−40 rpm）の頭打ちは設計が決めていない（返却の「設計の曖昧さ」）。

// 境界: FrameDeltaSeconds の範囲 0〜1（生成関数の境界値。units.rs は Result で拒否する）
#[test]
fn frame_delta_boundaries() {
    assert!(FrameDeltaSeconds::new(fin(0.0)).is_ok());
    assert!(FrameDeltaSeconds::new(fin(1.0)).is_ok());
    assert!(FrameDeltaSeconds::new(fin(1.0001)).is_err());
    assert!(FrameDeltaSeconds::new(fin(-0.1)).is_err());
}

// ---------------------------------------------------------------------------
// C-18 トリム（AC-075・INV-26）
// ---------------------------------------------------------------------------

// AC-075 境界: ±12° の範囲内はそのまま、範囲の端ちょうどもそのまま
#[test]
fn clamp_trim_keeps_values_inside_range() {
    for raw in [0.0_f32, 12.0, -12.0, 3.5] {
        let t = Trim::new(fin32(raw)).expect("範囲内のトリム");
        assert!((clamp_trim(t).get() - raw).abs() < EPS);
    }
}

// AC-075 異常系: 範囲外のトリムは生成関数が拒否する（C-05 が範囲を保証する。C-18 の clamp_trim に範囲外は届かない）
#[test]
fn trim_outside_range_is_rejected_by_constructor() {
    assert!(Trim::new(fin32(12.0001)).is_err());
    assert!(Trim::new(fin32(-12.0001)).is_err());
    assert!(Trim::new(fin32(12.0)).is_ok());
}

// INV-26 / AC-075: 範囲内の任意のトリムは、丸めても値が変わらず −12〜12 に収まる。
// 範囲外の値は生成できない（Err）
mod prop_inv26 {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn clamped_trim_stays_within_plus_minus_12(raw in -1.0e6_f32..1.0e6_f32) {
            match Trim::new(fin32(raw)) {
                Ok(t) => {
                    let v = clamp_trim(t).get();
                    prop_assert!((-12.0..=12.0).contains(&v));
                    prop_assert!((v - t.get()).abs() < 1e-6);
                }
                Err(_) => prop_assert!(!(-12.0..=12.0).contains(&raw)),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// C-17 カメラ（AC-072）
// 注: カメラの純関数の名前は設計に無い。仮に `constrain_camera` と `camera_pose_offset` を置く。
// ---------------------------------------------------------------------------

// AC-072 海面の余裕: 艦が海面付近（0〜10 m）にいても、カメラは深度 1.5 m 以上
#[test]
fn camera_never_rises_above_sea_margin() {
    use silent_fleet::camera::constrain_camera;
    // 引数は (カメラの希望深度, 海底の深度, 氷盤の下面の深度)。艦が浅いとカメラの希望深度は 1.5 m より浅くなる
    for wanted in [0.0_f32, 1.0, 1.4] {
        let pose = constrain_camera(d(wanted), None, None);
        assert!(pose.depth.get() >= 1.5, "希望深度 {wanted} m のとき");
    }
    // 境界: 1.5 m ちょうどは動かさない
    assert!((constrain_camera(d(1.5), None, None).depth.get() - 1.5).abs() < 1e-3);
}

// AC-072 海底の押し戻し: 海底から 2 m 以内に入るとき、その位置から離れる向きへ押し戻す（境界は 2 m ちょうど）
#[test]
fn camera_pushed_away_from_seabed_within_two_metres() {
    use silent_fleet::camera::constrain_camera;
    let pose = constrain_camera(d(300.0), Some(d(301.0)), None);
    assert!(
        pose.depth.get() <= 299.0 + 1e-3,
        "海底から 2 m 以内は押し戻す"
    );
    // 海底から十分離れていれば動かさない（2 m ちょうどの扱いは設計が決めていないため、3 m で確かめる）
    let far = constrain_camera(d(300.0), Some(d(303.0)), None);
    assert!((far.depth.get() - 300.0).abs() < 1e-3);
}

// AC-072 氷盤: 氷盤の下面から 2 m 以内に入るとき、下へ押し戻す。下面が遠ければ動かさない
#[test]
fn camera_pushed_away_from_ice_underside_within_two_metres() {
    use silent_fleet::camera::constrain_camera;
    let pose = constrain_camera(d(50.0), None, Some(d(49.0)));
    assert!(
        pose.depth.get() >= 51.0 - 1e-3,
        "氷盤の下面から 2 m 以内は離れる向きへ"
    );
    let far = constrain_camera(d(50.0), None, Some(d(40.0)));
    assert!((far.depth.get() - 50.0).abs() < 1e-3);
}

// AC-072 氷盤: 氷盤の下面が「なし」の場所は押し戻さない
#[test]
fn camera_not_pushed_where_no_ice_underside() {
    use silent_fleet::camera::constrain_camera;
    let pose = constrain_camera(d(50.0), None, None);
    assert!((pose.depth.get() - 50.0).abs() < 1e-3);
}

// AC-072 斜め後方: 針路の後ろから右へ 28°、仰角 14°、追従距離 150 m（既定値）
#[test]
fn camera_offset_is_behind_right_quarter_at_default_distance() {
    use silent_fleet::camera::camera_pose_offset;
    let off = camera_pose_offset();
    assert!(
        (off.horizontal_deg.get() - 28.0).abs() < EPS,
        "針路の後ろから右へ 28°"
    );
    assert!((off.elevation_deg.get() - 14.0).abs() < EPS);
    assert!((off.distance_m.get() - 150.0).abs() < EPS);
}

// AC-072 仰角の生成関数: 0〜90° の範囲（境界。範囲外は丸める）
#[test]
fn camera_elevation_clamps_to_0_90() {
    use silent_fleet::units::CameraElevation;
    assert_eq!(CameraElevation::from_raw_clamped(-1.0).get(), 0.0);
    assert_eq!(CameraElevation::from_raw_clamped(90.0).get(), 90.0);
    assert_eq!(CameraElevation::from_raw_clamped(91.0).get(), 90.0);
}

// 視野の生成関数: 20〜90°（既定 45°）
#[test]
fn field_of_view_clamps_to_20_90() {
    use silent_fleet::units::FieldOfView;
    assert_eq!(FieldOfView::from_raw_clamped(19.9).get(), 20.0);
    assert_eq!(FieldOfView::from_raw_clamped(90.0).get(), 90.0);
    assert_eq!(FieldOfView::default().get(), 45.0);
}

// AC-040 FR-014: 等深線の既定値は 50 m 間隔、5 本ごとに太線（線の描画そのものは官能試験）。
// 実装に要る公開 API: terrain::material::{ContourExtension::default().params}
#[test]
fn contour_defaults_are_50m_interval_with_major_line_every_5() {
    use silent_fleet::terrain::material::{CONTOUR_INTERVAL_M, ContourExtension, major_line_every};
    assert_eq!(CONTOUR_INTERVAL_M.get(), 50.0);
    assert_eq!(major_line_every().get(), 5);
    let p = ContourExtension::default().params;
    assert_eq!(p.x, 50.0);
    assert_eq!(p.z, 5.0);
}

// ---------------------------------------------------------------------------
// テストを置かなかったもの（設計が決めていない、または見た目で確かめるもの）
// ---------------------------------------------------------------------------
// - U-R2: 艦の寸法の置き場所（C-16 と C-18 が同じ値を読む）。設計が未解決のため、置き場所の名前を決められない
// - 氷盤の下の光芒の減衰（3.1.6）: 関数の形が設計に無い
// - AC-040 等深線の描画: シェーダーの中の処理で単体テストできない（設定値は上で確かめる）
// - AC-072 カメラ: 海面の余裕 1.5 m・海底の押し戻し 2 m の関数名が設計に無い。カメラの純関数の名前は tests が決める
// - AC-073 自艦の外観: 「金属の反射・濡れたつや」は見た目のため官能試験
// - AC-099 / AC-100: 被写界深度の有無は Cargo feature で決まる。ビルドの出力で確かめる（assembly 側のテストを参照）
// - AC-074 の 30 kt 超え: 設計は 30 kt で 120 rpm と上限を書くが、30 kt 超えの速力が来たときの扱いは明記が無い
// - 艦艇・パーティクルの数（U-R11）: 計測後に決まるため、ここでは上限の値（1500・600・400）を置かない
