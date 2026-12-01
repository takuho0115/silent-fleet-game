// 確定版（tests, core-bridge）
//
// 源: docs/detailed-design/bridge.md（C-12 下令の受付、C-13 クルー報告、C-14 状況の送出、C-15 wasm 境界）。
// 判定の入口は push_command（C-12、Harness の push_raw が包む）、報告は C-13 の純粋関数（bridge::crew）、
// 通知は NotificationReady（C-14）。C-15 は薄い境界なので、送出の受け口をテスト用の差し替えにする。
// 設計は C-13 の関数の名前と引数を決めていない。下の import が、このテストが決めた仕様（引数は units.rs の型）。
// Harness（silent_fleet::bridge::Harness、feature `test-support`）の公開メソッドも同じ。
// 単語の表記: 針路の復唱の桁数（010 か 10 か）は設計が決めていないため、桁数を確かめない。
//
// 判断を委ねたケース:
//   B-01 CMD-05 の enabled に真偽値でない値（数値 1 など）を入れたときの理由（not_finite か unknown_kind か）。2.2 は書いていない
//   B-02 CMD-07 の targetId が負の整数のときの理由（整数だが 0 以上でない）。2.2 は「整数が要る所で整数でない」だけ
//   B-03 CMD-16 not_numeric で items が空のときの扱い（2.3 は「1 つ以上要る」とだけ書く）
//   B-04 rejected_input_not_numeric の項目の並び（受け取った順か、heading・depth・speed の固定順か）。ここでは固定順にした
//   B-05 NTF-07 で state が null のときの trigger の値（表の値の一覧に null が無い）
//   B-06 classification の値の一覧（U-B2。acoustics-sonar が決める）。ここでは未知の値を unidentified 扱いにする想定だけ書く
//   B-07 NTF-05（ping）の echo と sent の順序は C-07 の出来事の順に従う。順序の確認は統合側に回す
//
// All-Pairs: CMD-04 adjust は 3 パラメータ（item 4 値、direction 3 値、状態 4 値）で基準に当たる。
// 全ペアを覆う 16 件を書き、覆っているかをテスト内で検算する（assert_all_pairs_covered）。

use proptest::prelude::*;

use silent_fleet::bridge::Harness as BridgeHarness; // push_command → 1 フレーム → 出来事の受け取りまでの薄い組み立て
use silent_fleet::bridge::commands::{CommandRejectReason, HudItem};
use silent_fleet::bridge::crew::{
    CrewRole, ReportKind, ReportText, acknowledge_depth, acknowledge_heading, arrived_depth,
    arrived_heading, arrived_speed, baffle_entered, contact_lost, contact_new, depth_limited,
    detected_by_enemy, echo_returned, report_text_for_test, thermocline_crossed_down,
    thermocline_crossed_up, tma_updated,
};
use silent_fleet::mission::{DevLogCode, FailureCause, MissionElapsed, MissionState, PauseTrigger};
use silent_fleet::situation::{SituationLevel, TacticKind};
use silent_fleet::submarine::control::TargetValue;
use silent_fleet::units::{
    Acceptance, AreaId, Bearing, Count, DecoyStock, Depth, Distance, Finite, Heading,
    HorizontalPosition, Presence, ProtocolVersion, Seconds, Speed, TargetId, TorpedoStock,
    WireJson, WireName,
};

fn fin(v: f64) -> Finite {
    Finite::new(v as f32).expect("テスト用の値は有限")
}
fn hd(v: f64) -> Heading {
    Heading::wrap(fin(v))
}
fn brg(v: f64) -> Bearing {
    Bearing::wrap(fin(v))
}
fn dp(v: f64) -> Depth {
    Depth::new(fin(v)).expect("テスト用の深度は 0 以上")
}
fn spd(v: f64) -> Speed {
    Speed::new(fin(v))
}
fn dst(v: u32) -> Distance {
    Distance::new(fin(v as f64)).expect("テスト用の距離は 0 以上")
}
fn tid(n: u32) -> TargetId {
    TargetId::new(n).expect("テスト用の ID は 1 以上")
}
fn wj(raw: &str) -> WireJson {
    WireJson::new(raw.to_owned())
}
fn nm(raw: &str) -> WireName {
    WireName::parse(raw).expect("テスト用の名前は形が正しい")
}
fn area(raw: &str) -> AreaId {
    AreaId::parse(raw).expect("テスト用の海域 ID は形が正しい")
}
fn secs(v: f64) -> Seconds {
    Seconds::new(fin(v)).expect("テスト用の時間は 0 以上")
}
fn pos(east: f32, north: f32) -> HorizontalPosition {
    HorizontalPosition::from_const(east, north)
}
fn count(n: usize) -> Count {
    Count::from_const(n)
}

// 下令の項目の目標値を f64 で読む（針路・深度・速力の目標）
fn target_f64(h: &mut BridgeHarness, item: &str) -> f64 {
    let item = match item {
        "heading" => HudItem::Heading,
        "depth" => HudItem::Depth,
        _ => HudItem::Speed,
    };
    match h.target_of(item).expect("進行中は自艦がいる") {
        TargetValue::Heading(v) => f64::from(v.get()),
        TargetValue::Depth(v) => f64::from(v.get()),
        TargetValue::Speed(v) => f64::from(v.get()),
    }
}

const MAX_COMMAND_BYTES: usize = 1024; // 2.2
const PENDING_LIMIT: usize = 64; // 2.2

// ---------------------------------------------------------------------------
// C-12 下令の受付（2.2 共通の形、2.4 エラーケース）
// ---------------------------------------------------------------------------

// 2.2: JSON として読めない、kind が一覧に無い → unknown_kind（DE-01）。報告は rejected_unknown_kind
#[test]
fn unreadable_json_is_unknown_kind() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj("{ not json"));
    assert_eq!(h.rejections(), vec![CommandRejectReason::UnknownKind]);
}

// 2.2 AC-019: kind が文字列でない、大文字小文字が違う → unknown_kind
#[test]
fn kind_must_be_known_snake_case_string() {
    for raw in [
        r#"{"kind": 1}"#,
        r#"{"kind": "Heading", "value": 1}"#,
        r#"{"kind": "no_such"}"#,
    ] {
        let mut h = BridgeHarness::running();
        h.push_raw(wj(raw));
        assert_eq!(
            h.rejections(),
            vec![CommandRejectReason::UnknownKind],
            "{raw}"
        );
    }
}

// 2.2 境界: 1024 バイトちょうどは通り、1025 バイトは unknown_kind（サイズ超過）
#[test]
fn size_limit_boundary_is_1024_bytes() {
    let pad = |n: usize| format!(r#"{{"kind": "ping", "pad": "{}"}}"#, "a".repeat(n));
    let base = pad(0).len();
    let mut ok = BridgeHarness::running();
    ok.push_raw(wj(&pad(MAX_COMMAND_BYTES - base)));
    assert!(ok.rejections().is_empty());
    let mut ng = BridgeHarness::running();
    ng.push_raw(wj(&pad(MAX_COMMAND_BYTES - base + 1)));
    assert_eq!(ng.rejections(), vec![CommandRejectReason::UnknownKind]);
}

// 2.2 境界: キューは 64 件まで。65 件目は捨てる（SE-11）。パニックしない
#[test]
fn queue_holds_64_and_drops_the_rest() {
    let mut h = BridgeHarness::running();
    for _ in 0..(PENDING_LIMIT + 1) {
        h.push_raw(wj(r#"{"kind": "ping"}"#));
    }
    assert_eq!(h.queued_len(), count(PENDING_LIMIT));
    assert_eq!(h.dev_log_codes().last().cloned(), Some(DevLogCode::Se11));
}

// 2.2 / 4.2 判定の順 ①種類 ②数値: 値が NaN（JSON では null）→ not_finite
#[test]
fn value_null_or_missing_is_not_finite() {
    for raw in [
        r#"{"kind": "heading", "value": null}"#,
        r#"{"kind": "heading"}"#,
        r#"{"kind": "heading", "value": "130"}"#,
    ] {
        let mut h = BridgeHarness::running();
        h.push_raw(wj(raw));
        assert_eq!(
            h.rejections(),
            vec![CommandRejectReason::NotFinite],
            "{raw}"
        );
    }
}

// 2.2: 整数が要る所で整数でない（TargetId 1.5）→ not_finite（DE-02）
#[test]
fn non_integer_where_integer_required_is_not_finite() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "designate_target", "targetId": 1.5}"#));
    assert_eq!(h.rejections(), vec![CommandRejectReason::NotFinite]);
}

// 4.2 判定の順: ②数値 は ④状態 より先（待機で NaN の heading → mission_state_mismatch ではなく not_finite）
#[test]
fn numeric_check_precedes_state_check() {
    let mut h = BridgeHarness::standby();
    h.push_raw(wj(r#"{"kind": "heading", "value": null}"#));
    assert_eq!(h.rejections(), vec![CommandRejectReason::NotFinite]);
}

// 4.2 判定の順: ⑤範囲の丸めは ④状態 より後。待機で範囲外の値は丸めずに mission_state_mismatch
#[test]
fn range_rounding_happens_after_state_check() {
    let mut h = BridgeHarness::standby();
    h.push_raw(wj(r#"{"kind": "heading", "value": -10}"#));
    assert_eq!(
        h.rejections(),
        vec![CommandRejectReason::MissionStateMismatch]
    );
}

// 2.2 値を使わない下令（ping）は、ほかのフィールドが何であっても受け付ける（引き継ぐチェック 5）
#[test]
fn valueless_command_ignores_extra_fields() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "ping", "value": "garbage", "x": [1,2]}"#));
    assert!(h.rejections().is_empty());
    assert_eq!(h.forwarded_to_sonar(), count(1)); // C-07 へ「アクティブソナーの発信」
}

// 1.1 未知のフィールドは受け側が無視する
#[test]
fn unknown_fields_are_ignored() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "heading", "value": 130, "extra": true}"#));
    assert!(h.rejections().is_empty());
}

// AC-011 AC-017 CMD-01〜03: 範囲の丸め（針路は折り返し、深度・速力は端に丸める）。復唱は丸めた後の値
// 境界: 360 → 0、−10 → 350、359.9 はそのまま、600 は 600、601 → 600、−1 → 0、−6 → −5、31 → 30
#[test]
fn range_rounding_boundaries_and_acknowledged_values() {
    let cases: [(&str, f64, f64); 8] = [
        ("heading", 360.0, 0.0),
        ("heading", -10.0, 350.0),
        ("heading", 359.4, 359.4),
        ("depth", 600.0, 600.0),
        ("depth", 601.0, 600.0),
        ("depth", -1.0, 0.0),
        ("speed", -6.0, -5.0),
        ("speed", 31.0, 30.0),
    ];
    for (item, input, expected) in cases {
        let mut h = BridgeHarness::running();
        h.push_raw(wj(&format!(r#"{{"kind": "{item}", "value": {input}}}"#)));
        // 値は f32 で持つので、f64 の期待値との差は f32 の丸め（1e-3 未満）まで許す
        assert!(
            (target_f64(&mut h, item) - expected).abs() < 1e-3,
            "{item} {input}"
        );
        // 範囲外のときは ack_* の代わりに *_adjusted が出る（3.4）。どちらでも本文は丸めた後の値を書く
        let text = h
            .crew_reports()
            .last()
            .expect("復唱があるはず")
            .report_text()
            .as_str()
            .to_owned();
        assert!(
            text.contains(&format_rounded(item, expected)),
            "{item} {input}: {text}"
        );
    }
}

// ---------------------------------------------------------------------------
// 調整報告 5 種（3.4）  AC-017 AC-084 AC-027。判定は C-05 の TargetUpdated の RangeAdjustment だけ（U-B10）
// 実装に要る公開 API: ReportKind::{HeadingAdjusted, DepthAdjusted, SpeedAdjusted}（wire_name は
// heading_adjusted / depth_adjusted / speed_adjusted）、submarine::control::RangeAdjustment、
// OwnShipEvent::TargetUpdated の adjustment フィールド
// ---------------------------------------------------------------------------

fn crew_kinds(h: &mut BridgeHarness) -> Vec<String> {
    h.crew_reports()
        .iter()
        .map(|r| r.kind().wire_name().as_str().to_owned())
        .collect()
}

// AC-017: 範囲外の針路 370 は heading_adjusted（折り返し後の針路 010 を復唱）。ack_heading は出ない
#[test]
fn heading_370_reports_heading_adjusted_instead_of_ack() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "heading", "value": 370}"#));
    assert_eq!(crew_kinds(&mut h), vec!["heading_adjusted"]);
    let text = h.crew_reports()[0].report_text().as_str().to_owned();
    assert!(
        text.contains("10") && text.contains("範囲外のため折り返しました"),
        "{text}"
    );
}

// AC-017: 範囲外の深度 700 は depth_adjusted（丸めた後の 600）。ack_depth_* は出ない
#[test]
fn depth_700_reports_depth_adjusted_instead_of_ack() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "depth", "value": 700}"#));
    assert_eq!(crew_kinds(&mut h), vec!["depth_adjusted"]);
    assert_eq!(
        h.crew_reports()[0].report_text().as_str(),
        "範囲外のため、深度 600 に調整して受け付けました"
    );
}

// AC-017: 範囲外の速力 40 は speed_adjusted（丸めた後の 30）。ack_speed は出ない
#[test]
fn speed_40_reports_speed_adjusted_instead_of_ack() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "speed", "value": 40}"#));
    assert_eq!(crew_kinds(&mut h), vec!["speed_adjusted"]);
    assert_eq!(
        h.crew_reports()[0].report_text().as_str(),
        "範囲外のため、速力 30 ノットに調整して受け付けました"
    );
}

// AC-017 境界: 範囲内（端ちょうどを含む）は *_adjusted を出さず、通常の ack_* だけ
#[test]
fn in_range_orders_report_ack_not_adjusted() {
    for (raw, want_prefix) in [
        (r#"{"kind": "heading", "value": 0}"#, "ack_heading"),
        (r#"{"kind": "heading", "value": 359}"#, "ack_heading"),
        (r#"{"kind": "depth", "value": 0}"#, "ack_depth"),
        (r#"{"kind": "depth", "value": 600}"#, "ack_depth"),
        (r#"{"kind": "speed", "value": -5}"#, "ack_speed"),
        (r#"{"kind": "speed", "value": 30}"#, "ack_speed"),
    ] {
        let mut h = BridgeHarness::running();
        h.push_raw(wj(raw));
        let kinds = crew_kinds(&mut h);
        assert_eq!(kinds.len(), 1, "{raw}: {kinds:?}");
        assert!(kinds[0].starts_with(want_prefix), "{raw}: {kinds:?}");
    }
}

// AC-017 境界: ちょうど外側（針路 360・-0.1 は折り返す。深度 600.1・-0.1、速力 30.1・-5.1 は丸める）は *_adjusted
#[test]
fn just_outside_range_reports_adjusted() {
    for (raw, want) in [
        (r#"{"kind": "heading", "value": 360}"#, "heading_adjusted"),
        (r#"{"kind": "heading", "value": -0.1}"#, "heading_adjusted"),
        (r#"{"kind": "depth", "value": 600.1}"#, "depth_adjusted"),
        (r#"{"kind": "depth", "value": -0.1}"#, "depth_adjusted"),
        (r#"{"kind": "speed", "value": 30.1}"#, "speed_adjusted"),
        (r#"{"kind": "speed", "value": -5.1}"#, "speed_adjusted"),
    ] {
        let mut h = BridgeHarness::running();
        h.push_raw(wj(raw));
        assert_eq!(crew_kinds(&mut h), vec![want], "{raw}");
    }
}

// 3.4 / OS-REQ-04: キー操作の増減（adjust）は常に範囲内なので *_adjusted は出ない。
// 針路 355 から増で 5 へ折り返す・速力 30 から増で頭打ちでも、通常の復唱
#[test]
fn adjust_steps_never_report_adjusted() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "heading", "value": 355}"#));
    h.push_raw(wj(r#"{"kind": "speed", "value": 30}"#));
    h.push_raw(wj(r#"{"kind": "depth", "value": 600}"#));
    h.push_raw(wj(
        r#"{"kind": "adjust", "item": "heading", "direction": "increase"}"#,
    ));
    h.push_raw(wj(
        r#"{"kind": "adjust", "item": "speed", "direction": "increase"}"#,
    ));
    h.push_raw(wj(
        r#"{"kind": "adjust", "item": "depth", "direction": "increase"}"#,
    ));
    let kinds = crew_kinds(&mut h);
    assert_eq!(kinds.len(), 6, "{kinds:?}");
    assert!(kinds.iter().all(|k| !k.ends_with("_adjusted")), "{kinds:?}");
    assert!(
        kinds[3..].iter().all(|k| k.starts_with("ack_")),
        "{kinds:?}"
    );
}

// 3.4 規則: 調整した下令では ack_* を二重に出さない（針路 370 の報告は 1 件）
#[test]
fn adjusted_order_does_not_also_emit_ack() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "heading", "value": 370}"#));
    h.push_raw(wj(r#"{"kind": "depth", "value": 700}"#));
    h.push_raw(wj(r#"{"kind": "speed", "value": 40}"#));
    assert_eq!(
        crew_kinds(&mut h),
        vec!["heading_adjusted", "depth_adjusted", "speed_adjusted"]
    );
}

// 3.4 順序: 速力の丸め（speed_adjusted）と静粛航行の制限（speed_capped）が同じ下令で重なるときは
// speed_adjusted、speed_capped の順（静粛航行中に速力 40）
#[test]
fn speed_adjusted_precedes_speed_capped_in_silent() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "silent", "enabled": true}"#));
    let before = h.crew_reports().len();
    h.push_raw(wj(r#"{"kind": "speed", "value": 40}"#));
    let kinds: Vec<String> = crew_kinds(&mut h).split_off(before);
    assert_eq!(kinds, vec!["speed_adjusted", "speed_capped"]);
}

// 3.4 順序: 深度の丸め（depth_adjusted）と海底・氷盤の留め（depth_limited）は depth_adjusted、depth_limited の順。
// depth_limited の要求値は丸めた後の値（C-05 の DepthTargetHeld.requested）
#[test]
fn depth_adjusted_precedes_depth_limited_with_rounded_request() {
    use silent_fleet::bridge::crew::from_own_ship;
    use silent_fleet::submarine::OwnShipEvent;
    use silent_fleet::submarine::control::{
        HoldCause, OrderRanges, RangeAdjustment, TargetItem, TargetValue,
    };
    // 下令 700 m → 丸めて 600 m（Clamped）→ 海底が 120 m までしか許さない
    let (requested, adjustment) = OrderRanges::depth(fin(700.0));
    assert_eq!(adjustment, RangeAdjustment::Clamped);
    let events = [
        OwnShipEvent::TargetUpdated {
            item: TargetItem::Depth,
            new_target: TargetValue::Depth(dp(120.0)),
            current: TargetValue::Depth(dp(50.0)),
            adjustment,
        },
        OwnShipEvent::DepthTargetHeld {
            requested,
            held: dp(120.0),
            cause: HoldCause::Seabed,
        },
    ];
    let reports: Vec<_> = events.iter().filter_map(from_own_ship).collect();
    let kinds: Vec<String> = reports
        .iter()
        .map(|r| r.kind().wire_name().as_str().to_owned())
        .collect();
    assert_eq!(kinds, vec!["depth_adjusted", "depth_limited"]);
    assert_eq!(
        reports[1].report_text().as_str(),
        "深度 600 には達せません。深度 120 に留めます"
    );
}

// 3.4（UX-V12）: 深度 9999 を丸めて 600、海底が 139 m までしか許さない組み合わせ。
// TargetUpdated.new_target は留めた後の 139 だが、depth_adjusted の本文は丸めた後の 600 を言う
#[test]
fn batch_depth_adjusted_text_uses_rounded_value_not_seabed_held_value() {
    use silent_fleet::bridge::crew::from_own_ship_batch;
    use silent_fleet::submarine::OwnShipEvent;
    use silent_fleet::submarine::control::{
        HoldCause, OrderRanges, RangeAdjustment, TargetItem, TargetValue,
    };
    let (requested, adjustment) = OrderRanges::depth(fin(9999.0));
    assert_eq!(adjustment, RangeAdjustment::Clamped);
    let events = [
        OwnShipEvent::TargetUpdated {
            item: TargetItem::Depth,
            new_target: TargetValue::Depth(dp(139.0)),
            current: TargetValue::Depth(dp(50.0)),
            adjustment,
        },
        OwnShipEvent::DepthTargetHeld {
            requested,
            held: dp(139.0),
            cause: HoldCause::Seabed,
        },
    ];
    let reports = from_own_ship_batch(&events);
    let kinds: Vec<String> = reports
        .iter()
        .map(|r| r.kind().wire_name().as_str().to_owned())
        .collect();
    assert_eq!(kinds, vec!["depth_adjusted", "depth_limited"]);
    assert_eq!(
        reports[0].report_text().as_str(),
        "範囲外のため、深度 600 に調整して受け付けました"
    );
    assert_eq!(
        reports[1].report_text().as_str(),
        "深度 600 には達せません。深度 139 に留めます"
    );
}

// 3.4: C-13 は TargetUpdated 1 つ（項目・値・RangeAdjustment）から報告を選ぶ。from_own_ship の表
#[test]
fn from_own_ship_selects_report_by_item_and_adjustment() {
    use silent_fleet::bridge::crew::from_own_ship;
    use silent_fleet::submarine::OwnShipEvent;
    use silent_fleet::submarine::control::{OrderRanges, RangeAdjustment, TargetItem, TargetValue};
    let upd = |item: TargetItem, new: TargetValue, cur: TargetValue, adj: RangeAdjustment| {
        OwnShipEvent::TargetUpdated {
            item,
            new_target: new,
            current: cur,
            adjustment: adj,
        }
    };
    let hv = |d: f64| TargetValue::Heading(hd(d));
    let dv = |m: f64| TargetValue::Depth(dp(m));
    let sv = |k: f64| TargetValue::Speed(OrderRanges::speed(fin(k)).0);
    let rows = [
        (
            upd(
                TargetItem::Heading,
                hv(10.0),
                hv(0.0),
                RangeAdjustment::Wrapped,
            ),
            "heading_adjusted",
        ),
        (
            upd(
                TargetItem::Depth,
                dv(600.0),
                dv(50.0),
                RangeAdjustment::Clamped,
            ),
            "depth_adjusted",
        ),
        (
            upd(
                TargetItem::Speed,
                sv(30.0),
                sv(0.0),
                RangeAdjustment::Clamped,
            ),
            "speed_adjusted",
        ),
        (
            upd(
                TargetItem::Speed,
                sv(12.0),
                sv(0.0),
                RangeAdjustment::InRange,
            ),
            "ack_speed",
        ),
    ];
    for (event, want) in rows {
        let report = from_own_ship(&event).expect("報告になるはず");
        assert_eq!(report.kind().wire_name(), want, "{event:?}");
        assert_eq!(report.role(), CrewRole::Helm);
    }
    // 範囲内の針路・深度は ack_*（深度は現在値との大小で dive / rise / hold）
    let h = from_own_ship(&upd(
        TargetItem::Heading,
        hv(90.0),
        hv(0.0),
        RangeAdjustment::InRange,
    ))
    .unwrap();
    assert_eq!(h.kind(), ReportKind::AckHeading);
    let d = from_own_ship(&upd(
        TargetItem::Depth,
        dv(100.0),
        dv(50.0),
        RangeAdjustment::InRange,
    ))
    .unwrap();
    assert_eq!(d.kind(), ReportKind::AckDepthDive);
}

// 3.4: 調整報告 3 種の wire_name（ブラウザ側との約束）と役職（操舵）
#[test]
fn adjusted_report_kinds_wire_names_and_roles() {
    for (kind, wire) in [
        (ReportKind::HeadingAdjusted, "heading_adjusted"),
        (ReportKind::DepthAdjusted, "depth_adjusted"),
        (ReportKind::SpeedAdjusted, "speed_adjusted"),
    ] {
        assert_eq!(kind.wire_name(), wire);
        assert_eq!(kind.role(), CrewRole::Helm);
        assert_eq!(kind.acceptance(), Acceptance::Accepted);
        assert_eq!(ReportKind::from_wire(&nm(wire)), Some(kind));
    }
}

// AC-018 CMD-16: 3 項目すべて空欄 → input_blank。items は見ない（受け取った items が何でも同じ）
#[test]
fn input_fault_all_blank_ignores_items() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(
        r#"{"kind": "input_fault", "fault": "all_blank", "items": ["depth"]}"#,
    ));
    assert_eq!(h.rejections(), vec![CommandRejectReason::InputBlank]);
}

// AC-018 CMD-16: 数値でない → input_not_numeric。項目を添える（B-04: 固定順）
#[test]
fn input_fault_not_numeric_carries_items_in_fixed_order() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(
        r#"{"kind": "input_fault", "fault": "not_numeric", "items": ["speed", "heading"]}"#,
    ));
    assert_eq!(
        h.rejections(),
        vec![CommandRejectReason::InputNotNumeric {
            items: vec![HudItem::Heading, HudItem::Speed]
        }]
    );
}

// B-03: not_numeric で items が空 → 判断委ね。ここでは拒否されることだけ確かめる
#[test]
fn input_fault_not_numeric_without_items_is_rejected() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(
        r#"{"kind": "input_fault", "fault": "not_numeric", "items": []}"#,
    ));
    assert!(!h.rejections().is_empty());
}

// 2.4: 範囲外の値は拒否ではなく、調整して受付（DE-04）。拒否の出来事は出ない
#[test]
fn out_of_range_is_adjusted_not_rejected() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "speed", "value": 99}"#));
    assert!(h.rejections().is_empty());
    assert_eq!(target_f64(&mut h, "speed"), 30.0);
}

// 4.2: 下令は積まれた順にすべて取り出し、時間を進める処理より前に効く（RL-08）
#[test]
fn queued_commands_applied_in_order_before_clock_step() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "pause", "trigger": "tab_hidden"}"#));
    h.push_raw(wj(r#"{"kind": "heading", "value": 90}"#));
    h.frame_with_delta_secs(secs(1.0));
    assert!(matches!(
        h.mission_state(),
        Some(MissionState::Paused { .. })
    ));
    assert_eq!(h.elapsed_secs(), MissionElapsed::ZERO);
}

// 4.2: 同じフレームの先の下令が状態を変えても、後の下令は新しい状態で判定する（積まれた順）
#[test]
fn later_command_judged_by_state_changed_by_earlier_one() {
    let mut h = BridgeHarness::standby();
    h.push_raw(wj(r#"{"kind": "sortie", "areaId": "okinawa"}"#));
    h.push_raw(wj(r#"{"kind": "heading", "value": 90}"#));
    h.drain();
    assert!(h.rejections().is_empty());
}

// 2.3 CMD-14: trigger が一覧に無い → unknown_kind（列挙値）
#[test]
fn pause_trigger_must_be_listed_value() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "pause", "trigger": "manual"}"#));
    assert_eq!(h.rejections(), vec![CommandRejectReason::UnknownKind]);
}

// 2.3 CMD-04: item と direction の全ペア（All-Pairs）。item 4 値（3 値 + 不正）、direction 3 値（2 値 + 不正）、状態 4 値
// 状態で受付・拒否が変わるのは 2.5 の表による（CMD-04 は CMD-01〜10 の群）。
// 出力の期待: 列挙の不正は unknown_kind、有効な組は進行中だけ受付、それ以外の状態は mission_state_mismatch
#[test]
fn adjust_all_pairs_item_direction_state() {
    let items = ["heading", "depth", "speed", "roll"];
    let directions = ["increase", "decrease", "sideways"];
    let states = [
        StateKind::Standby,
        StateKind::Running,
        StateKind::Paused,
        StateKind::Ended,
    ];
    // 16 件: k ごとに item = k mod 4、direction = k mod 3、state = (k / 4) mod 4
    let rows: Vec<(usize, usize, usize)> = (0..16).map(|k| (k % 4, k % 3, (k / 4) % 4)).collect();
    assert_all_pairs_covered(&rows, &[items.len(), directions.len(), states.len()]);
    for (i, d, s) in rows {
        let mut h = BridgeHarness::in_state(states[s]);
        h.push_raw(wj(&format!(
            r#"{{"kind": "adjust", "item": "{}", "direction": "{}"}}"#,
            items[i], directions[d]
        )));
        let valid = i < 3 && d < 2;
        match (valid, states[s]) {
            (false, _) => assert_eq!(h.rejections(), vec![CommandRejectReason::UnknownKind]),
            (true, StateKind::Running) => assert!(h.rejections().is_empty()),
            (true, _) => assert_eq!(
                h.rejections(),
                vec![CommandRejectReason::MissionStateMismatch]
            ),
        }
    }
}

// 2.5 表: CMD-01〜10 と CMD-16 は進行中だけ受付。任務なし・一時停止・終了は mission_state_mismatch
#[test]
fn crew_commands_only_accepted_while_running() {
    let crew = [
        r#"{"kind": "heading", "value": 10}"#,
        r#"{"kind": "depth", "value": 10}"#,
        r#"{"kind": "speed", "value": 10}"#,
        r#"{"kind": "adjust", "item": "speed", "direction": "increase"}"#,
        r#"{"kind": "silent", "enabled": true}"#,
        r#"{"kind": "ping"}"#,
        r#"{"kind": "designate_target", "targetId": 3}"#,
        r#"{"kind": "fire_torpedo"}"#,
        r#"{"kind": "deploy_decoy"}"#,
        r#"{"kind": "start_broadcast"}"#,
    ];
    // CMD-16 も進行中だけ受付。ただし受け付けたうえで拒否の報告になる（設計 2.3・4.2）ので、進行中は InputBlank
    let fault = r#"{"kind": "input_fault", "fault": "all_blank"}"#;
    for state in [StateKind::Standby, StateKind::Paused, StateKind::Ended] {
        let mut h = BridgeHarness::in_state(state);
        h.push_raw(wj(fault));
        assert_eq!(
            h.rejections(),
            vec![CommandRejectReason::MissionStateMismatch],
            "{state:?}"
        );
    }
    let mut running = BridgeHarness::running();
    running.push_raw(wj(fault));
    assert_eq!(running.rejections(), vec![CommandRejectReason::InputBlank]);
    for state in [StateKind::Standby, StateKind::Paused, StateKind::Ended] {
        for raw in crew {
            let mut h = BridgeHarness::in_state(state);
            h.push_raw(wj(raw));
            assert_eq!(
                h.rejections(),
                vec![CommandRejectReason::MissionStateMismatch],
                "{state:?} {raw}"
            );
        }
    }
    for raw in crew {
        let mut h = BridgeHarness::running();
        h.push_raw(wj(raw));
        assert!(h.rejections().is_empty(), "{raw}");
    }
}

// 2.5 表: CMD-11〜15 は C-12 では拒否しない（通す）。拒否するかは C-11 が決める
#[test]
fn mission_commands_pass_through_c12_in_every_state() {
    let mission = [
        r#"{"kind": "sortie", "areaId": "okinawa"}"#,
        r#"{"kind": "retry"}"#,
        r#"{"kind": "return_to_selection"}"#,
        r#"{"kind": "pause", "trigger": "requested"}"#,
        r#"{"kind": "resume"}"#,
    ];
    for state in [
        StateKind::Standby,
        StateKind::Running,
        StateKind::Paused,
        StateKind::Ended,
    ] {
        for raw in mission {
            let mut h = BridgeHarness::in_state(state);
            h.push_raw(wj(raw));
            assert!(h.rejections().is_empty(), "{state:?} {raw}");
            assert_eq!(h.forwarded_to_mission(), count(1));
        }
    }
}

// 2.5 表: CMD-17（素材の可否）はどの状態でも受け付ける
#[test]
fn broadcast_asset_accepted_in_every_state() {
    for state in [
        StateKind::Standby,
        StateKind::Running,
        StateKind::Paused,
        StateKind::Ended,
    ] {
        let mut h = BridgeHarness::in_state(state);
        h.push_raw(wj(r#"{"kind": "broadcast_asset", "available": false}"#));
        assert!(h.rejections().is_empty());
    }
}

// AC-015 / 2.3 CMD-05: 静粛航行の切り替えは真偽値。型の違い（B-01）は拒否されることだけ確かめる
#[test]
fn silent_enabled_must_be_boolean() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "silent", "enabled": 1}"#));
    assert!(!h.rejections().is_empty());
    assert_eq!(h.silent_forwarded(), Count::ZERO);
}

// 2.3 CMD-07 B-02: targetId に負の整数。拒否されることだけ確かめる（理由は判断委ね）
#[test]
fn designate_target_negative_is_rejected() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "designate_target", "targetId": -1}"#));
    assert!(!h.rejections().is_empty());
}

// AC-019: 拒否の報告は「復唱できません」で始まる 5 つだけ。CMD-11〜15 の拒否（DE-12、DE-13）は報告にしない（2.4）
#[test]
fn c11_rejections_produce_no_crew_report() {
    let mut h = BridgeHarness::standby();
    h.push_raw(wj(r#"{"kind": "pause", "trigger": "requested"}"#)); // C-11 が DE-13 で拒否する
    assert!(h.crew_reports().is_empty());
}

// ---------------------------------------------------------------------------
// C-13 クルー報告（3.4 の表。純粋関数）
// ---------------------------------------------------------------------------

// AC-012 AC-017: 針路が右寄り（最短の回頭が右回り）なら「面舵」、左寄りなら「取舵」。3 桁で書く
#[test]
fn ack_heading_text_turns_and_bearing_digits() {
    let right = acknowledge_heading(hd(100.0), hd(130.0)); // 引数は (現在の針路, 目標針路)
    assert_eq!(right.report_text().as_str(), "面舵、針路 130 ヨーソロー");
    let left = acknowledge_heading(hd(300.0), hd(250.0));
    assert_eq!(left.report_text().as_str(), "取舵、針路 250 ヨーソロー");
    // 北をまたぐ最短は右回り（350 → 10 は +20°）
    assert!(
        acknowledge_heading(hd(350.0), hd(10.0))
            .report_text()
            .as_str()
            .starts_with("面舵")
    );
    assert!(
        acknowledge_heading(hd(10.0), hd(350.0))
            .report_text()
            .as_str()
            .starts_with("取舵")
    );
}

// AC-017 境界: 359.6° は折り返して 360 と書かない（桁数は設計が決めていない）
#[test]
fn heading_359_6_is_never_written_as_360() {
    let r = acknowledge_heading(hd(0.0), hd(359.6));
    assert!(!r.report_text().as_str().contains("360"));
}

// AC-013 3.4: 深度の契機は現在値との大小で潜航・浮上・維持
#[test]
fn ack_depth_chooses_dive_rise_or_hold() {
    // 引数は (現在の深度, 目標深度)
    assert_eq!(
        acknowledge_depth(dp(50.0), dp(100.0)).kind(),
        ReportKind::AckDepthDive
    );
    assert_eq!(
        acknowledge_depth(dp(100.0), dp(50.0)).kind(),
        ReportKind::AckDepthRise
    );
    assert_eq!(
        acknowledge_depth(dp(80.0), dp(80.0)).kind(),
        ReportKind::AckDepthHold
    );
    assert_eq!(
        acknowledge_depth(dp(100.0), dp(200.0))
            .report_text()
            .as_str(),
        "深度 200 まで潜航します"
    );
}

// AC-022 3.4: 「到達」は C-05 の出来事 1 件につき報告 1 件（役職は操舵）
#[test]
fn arrived_reports_are_helm_and_per_item() {
    let reports = [
        (
            arrived_heading(hd(130.0)),
            ReportKind::ArrivedHeading,
            "針路 130 に達しました",
        ),
        (
            arrived_depth(dp(200.0)),
            ReportKind::ArrivedDepth,
            "深度 200 に達しました",
        ),
        (
            arrived_speed(spd(15.0)),
            ReportKind::ArrivedSpeed,
            "速力 15 ノットに達しました",
        ),
    ];
    for (r, kind, text) in reports {
        assert_eq!(r.kind(), kind);
        assert_eq!(r.role(), CrewRole::Helm);
        assert_eq!(r.report_text().as_str(), text);
    }
}

// 3.4 表の全件: 契機の出来事と報告の種類と役職の対応（取り違えを防ぐ表駆動）
#[test]
fn report_table_maps_each_trigger_to_kind_and_role() {
    let rows: [(ReportKind, CrewRole); 8] = [
        (ReportKind::AckSilentOn, CrewRole::Xo),
        (ReportKind::SpeedCapped, CrewRole::Xo),
        (ReportKind::AckPing, CrewRole::Sonar),
        (ReportKind::EchoReturned, CrewRole::Sonar),
        (ReportKind::AckTargetDesignated, CrewRole::Weapons),
        (ReportKind::AckDecoy, CrewRole::Weapons),
        (ReportKind::AckBroadcast, CrewRole::Xo),
        (ReportKind::DepthLimited, CrewRole::Helm),
    ];
    for (kind, role) in rows {
        assert_eq!(kind.role(), role, "{kind:?}");
    }
}

// AC-085 3.4: 敵に探知された報告は、ソナー役の detected_by_enemy
#[test]
fn detected_by_enemy_report_kind_role_and_text() {
    let r = detected_by_enemy();
    assert_eq!(r.kind(), ReportKind::DetectedByEnemy);
    assert_eq!(r.role(), CrewRole::Sonar);
    assert_eq!(r.report_text().as_str(), "敵に探知されました");
}

// AC-086 3.4: サーモクラインの通過は、向きごとの種類と本文（役職はソナー）
#[test]
fn thermocline_crossing_reports_per_direction() {
    let down = thermocline_crossed_down();
    assert_eq!(down.kind(), ReportKind::ThermoclineCrossedDown);
    assert_eq!(down.role(), CrewRole::Sonar);
    assert_eq!(
        down.report_text().as_str(),
        "サーモクラインを下へ抜けました"
    );
    let up = thermocline_crossed_up();
    assert_eq!(up.kind(), ReportKind::ThermoclineCrossedUp);
    assert_eq!(up.role(), CrewRole::Sonar);
    assert_eq!(up.report_text().as_str(), "サーモクラインを上へ抜けました");
}

// AC-087 3.4: 敵艦の後方の死角に入った報告は、ソナー役の baffle_entered
#[test]
fn baffle_entered_report_kind_role_and_text() {
    let r = baffle_entered();
    assert_eq!(r.kind(), ReportKind::BaffleEntered);
    assert_eq!(r.role(), CrewRole::Sonar);
    assert_eq!(r.report_text().as_str(), "敵艦の後方の死角に入りました");
}

// 3.4 AC-019: 「復唱できません」で始まる報告は、rejected_* の 5 つだけ（プロパティでも確かめる）
#[test]
fn only_five_rejected_kinds_start_with_refusal_phrase() {
    let mut rejection_count = 0;
    for kind in ReportKind::ALL {
        let report = report_text_for_test(kind);
        let starts = report.as_str().starts_with("復唱できません");
        assert_eq!(starts, kind.acceptance() == Acceptance::Refused, "{kind:?}");
        if starts {
            rejection_count += 1;
        }
    }
    assert_eq!(rejection_count, 5);
}

// 3.4 AC-018: 一部の項目だけ空欄のときは、報告を出さない（CMD-16 は全部空欄か数値でないときだけ送られる）
#[test]
fn partial_blank_produces_no_report() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "heading", "value": 90}"#));
    assert!(
        h.crew_reports()
            .iter()
            .all(|r| !r.report_text().as_str().starts_with("復唱できません"))
    );
}

// 3.4 AC-084: 留めた深度は「要求値」と「留めた値」の両方を本文に書く
#[test]
fn depth_limited_text_has_both_values() {
    let r = depth_limited(dp(500.0), dp(120.0)); // 引数は (要求値, 留めた値)
    assert_eq!(
        r.report_text().as_str(),
        "深度 500 には達せません。深度 120 に留めます"
    );
}

// 3.4 FR-011: 種別が特定できない目標は「音源」と書く（方位は 3 桁）。種別の列挙名は設計が決めていない（U-B2）
#[test]
fn contact_text_for_unidentified_class_says_sound_source() {
    let r = contact_new(brg(45.0), None);
    assert_eq!(r.report_text().as_str(), "方位 045、音源を探知しました");
}

// 3.4: 文言に内部の名前（列挙名や例外の文言）を出さない（RL-02）
#[test]
fn report_text_contains_no_internal_names() {
    for kind in ReportKind::ALL {
        let report = report_text_for_test(kind);
        for banned in ["CommandRejectReason", "panic", "Error", "unwrap"] {
            assert!(!report.as_str().contains(banned), "{kind:?} に {banned}");
        }
    }
}

// C-13 の本文の長さ（ReportText は 1〜120 文字）。値の型の生成関数の境界（型の制約チェック）
#[test]
fn report_text_length_boundary_one_to_120() {
    // 生成関数 compose は、範囲の外の長さを「了解」に置き換える（空の報告を出さない）。内側はそのまま通る
    assert_eq!(
        ReportText::compose("あ".repeat(120)).as_str(),
        "あ".repeat(120)
    );
    assert_eq!(ReportText::compose("あ".repeat(121)).as_str(), "了解");
    assert_eq!(ReportText::compose(String::new()).as_str(), "了解");
    assert_eq!(ReportText::compose("あ".to_owned()).as_str(), "あ");
}

// ---------------------------------------------------------------------------
// C-14 状況の送出（3.2・3.3）
// ---------------------------------------------------------------------------

// 3.3 任務の終了の順序（M-05）: 同じフレームで NTF-08 を NTF-07（ended）より先に出す
#[test]
fn mission_result_precedes_mission_state_ended_in_same_frame() {
    let mut h = BridgeHarness::running_with_sink();
    h.end_mission_this_frame();
    let kinds = h.sink_types_last_frame();
    assert_eq!(kinds, vec!["mission_result", "mission_state"]);
}

// 3.3 任務の開始: 契機が出撃・再挑戦の NTF-07 を、新しい任務の最初の NTF-04 より先に出す
#[test]
fn sortie_state_notification_precedes_first_crew_report() {
    let mut h = BridgeHarness::standby_with_sink();
    h.sortie_and_drain(area("okinawa"));
    // 最初の報告を出すため、出撃のあとに針路を下令する（出撃そのものは報告を出さない）
    h.push_raw(wj(r#"{"kind": "heading", "value": 90}"#));
    h.drain();
    let types = h.sink_types_since_sortie();
    let state_idx = types.iter().position(|t| *t == "mission_state").unwrap();
    let crew_idx = types.iter().position(|t| *t == "crew").unwrap();
    assert!(state_idx < crew_idx);
}

// 3.3 任務の開始時: NTF-03（現在のモード）、NTF-09（calm）、NTF-02、NTF-06（contacts が空）を 1 回ずつ
#[test]
fn mission_start_emits_initial_mode_situation_telemetry_tactical_once() {
    let mut h = BridgeHarness::standby_with_sink();
    h.sortie_and_drain(area("tokyo-sagami"));
    let types = h.sink_types_since_sortie();
    for t in ["mode", "situation", "telemetry", "tactical"] {
        assert_eq!(types.iter().filter(|x| **x == t).count(), 1, "{t}");
    }
    assert!(h.last_tactical_contacts().is_empty());
}

// AC-030 3.3 NTF-02: 0.1 秒ごと。境界: 0.0999 秒では出さず、0.1 秒で 1 回出す。遅れた分は 1 回にまとめる
#[test]
fn telemetry_interval_is_0_1_seconds_without_catch_up_burst() {
    let mut h = BridgeHarness::running_with_sink();
    h.advance_real_time(secs(0.0999));
    assert_eq!(h.sink_count(&nm("telemetry")), Count::ZERO);
    h.advance_real_time(secs(0.0001));
    assert_eq!(h.sink_count(&nm("telemetry")), count(1));
    h.advance_real_time(secs(0.45)); // 4 回分遅れても 1 回
    assert_eq!(h.sink_count(&nm("telemetry")), count(2));
}

// 3.3 NTF-02: 一時停止中も出し続ける。任務なし・終了では出さない
#[test]
fn telemetry_continues_while_paused_and_stops_when_ended_or_standby() {
    let mut paused = BridgeHarness::paused_with_sink();
    paused.advance_real_time(secs(0.5));
    assert!(paused.sink_count(&nm("telemetry")) > Count::ZERO);
    let mut ended = BridgeHarness::ended_with_sink();
    ended.advance_real_time(secs(0.5));
    assert_eq!(ended.sink_count(&nm("telemetry")), Count::ZERO);
    let mut standby = BridgeHarness::standby_with_sink();
    standby.advance_real_time(secs(0.5));
    assert_eq!(standby.sink_count(&nm("telemetry")), Count::ZERO);
}

// 3.3 NTF-06: 0.5 秒ごと。一覧・指定・残りが変わったフレームは間隔を待たず出す
#[test]
fn tactical_interval_0_5_seconds_and_immediate_on_change() {
    let mut h = BridgeHarness::running_with_sink();
    h.advance_real_time(secs(0.4999));
    assert_eq!(h.sink_count(&nm("tactical")), Count::ZERO);
    h.advance_real_time(secs(0.0001));
    assert_eq!(h.sink_count(&nm("tactical")), count(1));
    h.designate_contact(tid(12));
    h.advance_real_time(secs(0.0));
    assert_eq!(h.sink_count(&nm("tactical")), count(2));
}

// 3.2 NTF-06 / RL-03: 目標の一覧は C-07 の探知中の一覧からだけ作る（C-06 の艦艇の位置を読まない）
#[test]
fn tactical_contacts_come_only_from_sonar_tracks() {
    let mut h = BridgeHarness::running_with_sink();
    h.add_hidden_enemy_at(pos(100.0, 100.0)); // 探知していない敵艦（引数は eastM, northM）
    h.advance_real_time(secs(0.5));
    assert!(h.last_tactical_contacts().is_empty());
}

// 4.4 推定位置の変換: 自艦からの相対位置（推定 − 自艦）。推定が無いときは null
#[test]
fn estimate_position_converted_relative_to_own_ship() {
    let mut h = BridgeHarness::running_with_sink();
    h.set_own_position(pos(-350.0, 640.0));
    h.set_estimate(pos(800.0, 1200.0));
    h.advance_real_time(secs(0.5));
    let c = h.last_tactical_contacts()[0].clone();
    assert_eq!(
        (
            c.estimate_position.east_m.get(),
            c.estimate_position.north_m.get()
        ),
        (1150.0, 560.0)
    );
    h.clear_estimate();
    h.advance_real_time(secs(0.5));
    assert!(h.last_tactical_contacts()[0].estimate.is_none());
}

// 4.4 NTF-02 の position は自艦の絶対位置（海域の中心を原点）
#[test]
fn telemetry_position_is_absolute_own_ship() {
    let mut h = BridgeHarness::running_with_sink();
    h.set_own_position(pos(-350.0, 640.0));
    h.advance_real_time(secs(0.1));
    assert_eq!(h.last_telemetry_position(), pos(-350.0, 640.0));
}

// 4.4 NTF-06 の torpedoStock / decoyStock は C-08 の残り（0 以上 4 以下）をそのまま載せる
#[test]
fn tactical_stocks_match_weapons_state() {
    let mut h = BridgeHarness::running_with_sink();
    h.set_stocks(TorpedoStock::saturating(4), DecoyStock::saturating(0)); // (魚雷の残り, デコイの残り)
    h.advance_real_time(secs(0.5));
    assert_eq!(
        h.last_tactical_stocks(),
        (TorpedoStock::saturating(4), DecoyStock::saturating(0))
    );
}

// 4.4 NTF-01 の goal: 達成条件の図形の種類ごとに、kind と各フィールドの名前が決まっている（3.2 の表）
#[test]
fn ready_goal_shapes_map_to_documented_kinds() {
    let areas = BridgeHarness::ready_areas();
    let line = areas
        .iter()
        .find(|a| a.id == Some(area("tokyo-sagami")))
        .unwrap();
    assert_eq!(line.goal_kind(), Some(nm("crossing_line")));
    assert_eq!(
        line.goal_has_fields(&[nm("from"), nm("to")]),
        Presence::Present
    );
    let enc = areas
        .iter()
        .find(|a| a.id == Some(area("okinawa")))
        .unwrap();
    assert_eq!(enc.goal_kind(), Some(nm("encirclement_exit")));
    assert_eq!(
        enc.goal_has_fields(&[nm("center"), nm("radiusM")]),
        Presence::Present
    );
    let arc = areas
        .iter()
        .find(|a| a.id == Some(area("arctic-bering")))
        .unwrap();
    assert_eq!(arc.goal_kind(), Some(nm("surfacing_point")));
}

// NTF-01: コアの起動後、最初のフレームで 1 回だけ。protocolVersion は 2
#[test]
fn ready_emitted_once_on_first_frame_with_protocol_version_2() {
    let mut h = BridgeHarness::booted_with_sink();
    h.frame_with_delta_secs(secs(0.0));
    h.frame_with_delta_secs(secs(0.0));
    assert_eq!(h.sink_count(&nm("ready")), count(1));
    assert_eq!(
        h.last_ready().protocol_version,
        ProtocolVersion::new(2).ok()
    );
}

// NTF-01 の limits: 針路 0〜360（max は未満の折り返し）、深度 0〜600、速力 −5〜30
#[test]
fn ready_limits_match_range_rules() {
    let limits = BridgeHarness::ready_limits();
    let bounds =
        |min: Option<Finite>, max: Option<Finite>| (min.map(Finite::get), max.map(Finite::get));
    assert_eq!(
        bounds(limits.heading.min, limits.heading.max),
        (Some(0.0), Some(360.0))
    );
    assert_eq!(
        bounds(limits.depth.min, limits.depth.max),
        (Some(0.0), Some(600.0))
    );
    assert_eq!(
        bounds(limits.speed.min, limits.speed.max),
        (Some(-5.0), Some(30.0))
    );
}

// NTF-03 / 2.2 の契機: 変わったときだけ。同じモードへの切り替え（CMD-05）は出さない（引き継ぐチェック 7）
#[test]
fn mode_notification_only_on_actual_change() {
    let mut h = BridgeHarness::running_with_sink();
    h.push_raw(wj(r#"{"kind": "silent", "enabled": false}"#)); // 既に通常航行
    h.drain();
    assert_eq!(h.sink_count(&nm("mode")), Count::ZERO);
}

// NTF-07: 契機の列挙と表の対応（PauseTrigger の 2 値）
#[test]
fn pause_trigger_maps_to_pause_requested_or_tab_hidden() {
    let mut h = BridgeHarness::running_with_sink();
    h.pause(PauseTrigger::Requested);
    assert_eq!(h.last_state_trigger(), Some(nm("pause_requested")));
    h.resume();
    h.pause(PauseTrigger::TabHidden);
    assert_eq!(h.last_state_trigger(), Some(nm("pause_tab_hidden")));
}

// NTF-07 / B-05: state が null（任務なし）のとき areaId は null。キーは省略せず null を置く（1.1）
#[test]
fn mission_state_null_has_null_area_id_key_present() {
    let mut h = BridgeHarness::running_with_sink();
    h.return_to_selection();
    let json = h.last_state_json();
    assert_eq!(json["state"], serde_json::Value::Null);
    assert!(json.as_object().unwrap().contains_key("areaId"));
    assert_eq!(json["areaId"], serde_json::Value::Null);
}

// AC-098 NTF-08: tacticsUsed は 7 種の名前に写し、重複せず、決めた順に並ぶ（3.2）
#[test]
fn tactics_used_names_and_order_follow_table() {
    let mut h = BridgeHarness::running_with_sink();
    h.use_all_tactics_in_random_order_for_test();
    h.end_mission_this_frame_with_failure_cause(FailureCause::EnemyTorpedo);
    let used = h.last_result_tactics();
    assert_eq!(
        used,
        vec![
            "silent_running",
            "thermocline",
            "baffle",
            "acoustic_camouflage",
            "decoy",
            "backside_illumination",
            "uqc_broadcast",
        ]
    );
}

// 3.2 NTF-08 の名前写し: BackAspectPing は backside_illumination（名前が違うので表で確かめる）
#[test]
fn back_aspect_ping_is_named_backside_illumination() {
    assert_eq!(
        TacticKind::BackAspectPing.wire_name(),
        "backside_illumination"
    );
    assert_eq!(TacticKind::QuietRunning.wire_name(), "silent_running");
    assert_eq!(TacticKind::UqcBroadcast.wire_name(), "uqc_broadcast");
}

// NTF-08: 成功のとき failureCause は null（キーは置く）。失敗のときは 3 値のどれか
#[test]
fn result_failure_cause_null_on_success_and_three_values_on_failure() {
    let mut ok = BridgeHarness::running_with_sink();
    ok.end_mission_this_frame_success();
    let j = ok.last_result_json();
    assert_eq!(j["outcome"], "success");
    assert_eq!(j["failureCause"], serde_json::Value::Null);

    for (cause, wire) in [
        (FailureCause::EnemyTorpedo, "enemy_torpedo"),
        (FailureCause::EnemyCollision, "enemy_collision"),
        (FailureCause::SeabedCollision, "seabed_collision"),
    ] {
        let mut ng = BridgeHarness::running_with_sink();
        ng.end_mission_this_frame_with_failure_cause(cause);
        assert_eq!(ng.last_result_json()["failureCause"], wire);
    }
}

// NTF-09: 平常・被探知・交戦の 3 値。区分が変わったときだけ（同じ値は出さない）
#[test]
fn situation_notification_maps_levels_and_fires_on_change_only() {
    let mut h = BridgeHarness::running_with_sink();
    h.set_level_for_test(SituationLevel::Detected);
    h.set_level_for_test(SituationLevel::Detected);
    // running_with_sink は開始時の一括送出（calm を含む）を捨てた状態から始まる。同じ値の 2 回目は出ない
    assert_eq!(h.sink_count(&nm("situation")), count(1));
    assert_eq!(h.last_situation_level(), Some(nm("detected")));
}

// NTF-10: 自艦の魚雷の命中は torpedo_hit、敵艦の発射は通知にしない、自艦への命中は own_ship_hit
#[test]
fn weapon_events_map_only_documented_cases() {
    let mut h = BridgeHarness::running_with_sink();
    h.enemy_launches_torpedo();
    assert_eq!(h.sink_count(&nm("weapon_event")), Count::ZERO);
    h.own_torpedo_hits_enemy();
    assert_eq!(h.last_weapon_event(), Some(nm("torpedo_hit")));
    h.enemy_torpedo_hits_own_ship();
    assert_eq!(h.last_weapon_event(), Some(nm("own_ship_hit")));
}

// NTF-11: 放送の 3 状態を出す。放送が敵艦に届いたときは morale_collapse_started
#[test]
fn broadcast_states_map_from_c09_events() {
    let mut h = BridgeHarness::running_with_sink();
    h.start_broadcast_and_drain();
    assert_eq!(h.last_broadcast_state(), Some(nm("started")));
    h.broadcast_received_by_enemy();
    assert_eq!(
        h.last_broadcast_state(),
        Some(nm("morale_collapse_started"))
    );
    h.broadcast_ends();
    assert_eq!(h.last_broadcast_state(), Some(nm("ended")));
}

// 3.3: 同じフレームの NTF-04（報告）は、出来事の順にすべて出す（間引かない）
#[test]
fn same_frame_crew_reports_are_all_emitted_in_order() {
    let mut h = BridgeHarness::running_with_sink();
    h.emit_frame_events(&[
        ReportKind::AckHeading,
        ReportKind::AckSilentOn,
        ReportKind::AckPing,
    ]);
    assert_eq!(
        h.sink_crew_kinds_last_frame(),
        vec!["ack_heading", "ack_silent_on", "ack_ping"]
    );
}

// 3.1: 通知の順序は、コアが出した順を保つ（onEvent の呼び出し順）
#[test]
fn notifications_delivered_in_emit_order() {
    let mut h = BridgeHarness::running_with_sink();
    h.emit_frame_events(&[ReportKind::AckHeading, ReportKind::AckPing]);
    let order = h.sink_types_last_frame();
    assert_eq!(order, vec!["crew", "crew"]);
}

// ---------------------------------------------------------------------------
// AC-096 3.4: 放送する曲の素材が使えないとき、放送を始めず、副長が「放送できません」を報告する
// 対象の下令は CMD-10。報告の文言は 3.4 の broadcast_unavailable。C-09 の「放送できない」の出来事を前提にする
#[test]
fn broadcast_unavailable_reports_and_does_not_start() {
    let mut h = BridgeHarness::running_with_sink();
    h.push_raw(wj(r#"{"kind": "broadcast_asset", "available": false}"#));
    h.push_raw(wj(r#"{"kind": "start_broadcast"}"#));
    h.drain();
    assert_eq!(h.last_crew_kind(), Some(ReportKind::BroadcastUnavailable));
    assert_eq!(h.sink_count(&nm("broadcast")), Count::ZERO); // 始めていないので NTF-11 は出ない
}

// ---------------------------------------------------------------------------
// C-15 wasm 境界（4.5）
// ---------------------------------------------------------------------------

// 4.5: send_command は C-12 の push_command に渡すだけ。判定を置かない（生の文字列をそのまま渡す）
#[test]
fn send_command_forwards_raw_string_without_judgement() {
    let mut h = BridgeHarness::running();
    let raw = r#"{"kind": "heading", "value": 1e400}"#; // 無限大の JSON 表記は C-12 が判定する
    h.send_command(wj(raw));
    assert_eq!(h.last_pushed_raw(), wj(raw));
}

// 4.5 SE-10: 受け口が無い・例外を投げたら、その通知を捨てて続ける。後続の通知は送る
#[test]
fn sink_error_drops_notification_and_continues() {
    let mut h = BridgeHarness::running_with_throwing_sink_once();
    h.emit_frame_events(&[ReportKind::AckHeading, ReportKind::AckPing]);
    assert_eq!(h.delivered_count(), count(1));
}

// 4.5 SE-11: シリアライズに失敗した通知は捨て、パニックしない
#[test]
fn serialization_failure_drops_notification() {
    let mut h = BridgeHarness::running_with_unserializable_next();
    h.emit_frame_events(&[ReportKind::AckPing]);
    assert_eq!(h.delivered_count(), Count::ZERO);
}

// 4.5 release: 開発用の下令を足さない。17 種の kind の外（開発用の名前）は unknown_kind
#[test]
fn only_seventeen_documented_kinds_are_accepted() {
    let mut h = BridgeHarness::running();
    h.push_raw(wj(r#"{"kind": "debug_set_state", "state": "ended"}"#));
    assert_eq!(h.rejections(), vec![CommandRejectReason::UnknownKind]);
}

// ---------------------------------------------------------------------------
// プロパティテスト（C-13 の純粋関数。ドメイン相当の規則）
// ---------------------------------------------------------------------------

proptest! {
    // 3.4 / ReportText 1〜120 文字: 任意の数値・方位・番号から作った本文は、空でなく 120 文字以下
    #[test]
    fn report_text_length_within_bounds_for_any_inputs(
        bearing in 0.0f64..360.0,
        distance in 0u32..100_000,
        id in 1u32..1000,
    ) {
        let reports = [
            acknowledge_heading(hd(0.0), hd(bearing)),
            echo_returned(brg(bearing), dst(distance)),
            tma_updated(tid(id)),
            contact_lost(tid(id)),
        ];
        for r in &reports {
            let n = r.report_text().as_str().chars().count();
            prop_assert!((1..=120).contains(&n), "長さ {n}: {}", r.report_text().as_str());
        }
    }

    // 3.4 方位の表記: 反響の方位は 3 桁の数字で書く（360 に丸まるときは 000）
    #[test]
    fn echo_bearing_always_three_digits(bearing in 0.0f64..360.0, distance in 0u32..100_000) {
        let r = echo_returned(brg(bearing), dst(distance));
        let text = r.report_text().as_str();
        let rest = text.strip_prefix("方位 ").expect("本文は「方位 」で始まる");
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        prop_assert_eq!(digits.len(), 3);
    }
}

// ---------------------------------------------------------------------------
// テスト用の補助
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum StateKind {
    Standby,
    Running,
    Paused,
    Ended,
}

// All-Pairs の検算: 2 つのパラメータのすべての組が、rows のどれかに現れることを確かめる
fn assert_all_pairs_covered(rows: &[(usize, usize, usize)], sizes: &[usize]) {
    let pick = |r: &(usize, usize, usize), k: usize| [r.0, r.1, r.2][k];
    for a in 0..3 {
        for b in (a + 1)..3 {
            for va in 0..sizes[a] {
                for vb in 0..sizes[b] {
                    assert!(
                        rows.iter().any(|r| pick(r, a) == va && pick(r, b) == vb),
                        "pair ({a}={va}, {b}={vb}) が未カバー"
                    );
                }
            }
        }
    }
}

// 復唱の本文に埋め込む値（針路は 3 桁にしない。設計が決めていない）
fn format_rounded(_item: &str, v: f64) -> String {
    format!("{}", v.round() as i64)
}
