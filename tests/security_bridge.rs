// セキュリティテスト（攻撃者の視点）: ブリッジの下令の受け口 `send_command`（AF-06）と通知の出口（AF-07）。
//
// 前提: 攻撃者はプレイヤー本人、またはページ内のスクリプトで、開発者ツールから任意の JSON を送れる。
// 実装の中身は見ない。入口は Harness（feature `test-support`）の公開メソッドだけで、
// 「不正な入力を送っても、ゲームが落ちず、状態が規則の範囲に収まり、拒否の理由から情報が漏れない」ことを確かめる。
//
// 軍事用語を避け、「ゲーム内オブジェクト」「対戦相手の NPC」と書く。
//
// 対応する SR（docs/threat-model.md）: SR-016、SR-017、SR-018、SR-019、SR-020、SR-021、SR-023。

use proptest::prelude::*;

use silent_fleet::bridge::Harness;
use silent_fleet::bridge::commands::{HudItem, RejectKind, Rejection};
use silent_fleet::bridge::crew::ReportKind;
use silent_fleet::mission::PhaseKind;
use silent_fleet::units::{
    Count, DecoyStock, Finite, HorizontalPosition, Seconds, TargetId, TorpedoStock, WireJson,
};

const PENDING_LIMIT: usize = 64;

// 不正な入力の一覧（HOSTILE_VALUES・HOSTILE_TARGET_IDS）は tests/support/hostile_inputs.rs に置く（branching の S-1）。
mod support;
use support::hostile_inputs::{HOSTILE_TARGET_IDS, HOSTILE_VALUES};

const NUMERIC_KINDS: &[&str] = &["heading", "depth", "speed"];

fn within(value: f64, min: f64, max: f64) -> bool {
    value.is_finite() && value >= min && value <= max
}

fn wj(raw: &str) -> WireJson {
    WireJson::new(raw.to_owned())
}

fn secs(value: f32) -> Seconds {
    Seconds::new(Finite::new(value).expect("テスト用の値は有限")).expect("テスト用の時間は 0 以上")
}

fn pos(east: f32, north: f32) -> HorizontalPosition {
    HorizontalPosition::from_const(east, north)
}

fn tid(n: u32) -> TargetId {
    TargetId::new(n).expect("テスト用の ID は 1 以上")
}

fn count(n: usize) -> Count {
    Count::from_const(n)
}

/// 範囲の端を f64 で読む（ready の limits は端を必ず持つ）。
fn bound(value: Option<Finite>) -> f64 {
    f64::from(value.expect("範囲の端がある").get())
}

/// 下令の項目（"heading"・"depth"・"speed"）の目標値を f64 で読む。
fn target_f64(h: &mut Harness, item: &str) -> f64 {
    let item: HudItem = match item {
        "heading" => HudItem::Heading,
        "depth" => HudItem::Depth,
        _ => HudItem::Speed,
    };
    match item {
        HudItem::Heading => f64::from(h.target_heading().expect("進行中は自艦がいる").get()),
        HudItem::Depth => f64::from(h.target_depth().expect("進行中は自艦がいる").get()),
        _ => f64::from(h.target_speed().expect("進行中は自艦がいる").get()),
    }
}

/// 選べる海域の ID の一覧。
fn area_names() -> Vec<String> {
    Harness::ready_areas()
        .into_iter()
        .filter_map(|a| a.id)
        .map(|id| id.as_str().to_owned())
        .collect()
}

fn assert_targets_valid(h: &mut Harness, context: &str) {
    let limits = Harness::ready_limits();
    let heading: f64 = target_f64(h, "heading");
    let depth: f64 = target_f64(h, "depth");
    let speed: f64 = target_f64(h, "speed");
    assert!(
        within(
            heading,
            bound(limits.heading.min),
            bound(limits.heading.max)
        ),
        "{context}: heading={heading}"
    );
    assert!(
        within(depth, bound(limits.depth.min), bound(limits.depth.max)),
        "{context}: depth={depth}"
    );
    assert!(
        within(speed, bound(limits.speed.min), bound(limits.speed.max)),
        "{context}: speed={speed}"
    );
}

// ---------------------------------------------------------------------------
// SR-016
// ---------------------------------------------------------------------------

// SR-016: 不正・極端な数値を針路・深度・速力の下令に入れても、目標値は有限で、範囲の中に収まる
#[test]
fn sr016_hostile_numbers_never_leave_valid_target_range() {
    for kind in NUMERIC_KINDS {
        for literal in HOSTILE_VALUES {
            let mut h: Harness = Harness::running();
            h.send_command(wj(&format!(r#"{{"kind": "{kind}", "value": {literal}}}"#)));
            assert_targets_valid(&mut h, &format!("{kind}={literal}"));
        }
    }
}

// SR-016: 任意の f64 を送っても、目標値は有限で範囲の中（値の丸めを任意の値で確かめる）
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn sr016_any_f64_is_rounded_into_range(raw in any::<f64>(), pick in 0usize..3) {
        let Some(number) = serde_json::Number::from_f64(raw) else { return Ok(()); };
        let kind: &str = NUMERIC_KINDS[pick];
        let mut h: Harness = Harness::running();
        h.send_command(wj(&format!(r#"{{"kind": "{kind}", "value": {number}}}"#)));
        let limits = Harness::ready_limits();
        let after: f64 = target_f64(&mut h, kind);
        let range = match kind {
            "heading" => limits.heading,
            "depth" => limits.depth,
            _ => limits.speed,
        };
        prop_assert!(within(after, bound(range.min), bound(range.max)), "{kind}={raw} -> {after}");
    }
}

// SR-016: 数値でない型（文字列・配列・欠落・null）は NotFinite で拒否され、目標値を変えない
#[test]
fn sr016_non_numeric_values_are_rejected_without_changing_targets() {
    for kind in NUMERIC_KINDS {
        for literal in ["\"90\"", "[90]", "{}", "true", "null"] {
            let mut h: Harness = Harness::running();
            let before: f64 = target_f64(&mut h, kind);
            h.send_command(wj(&format!(r#"{{"kind": "{kind}", "value": {literal}}}"#)));
            assert_eq!(
                h.rejections(),
                vec![Rejection::new(RejectKind::NotFinite)],
                "{kind}={literal}"
            );
            assert_eq!(target_f64(&mut h, kind), before, "{kind}={literal}");
        }
        let mut h: Harness = Harness::running();
        let before: f64 = target_f64(&mut h, kind);
        h.send_command(wj(&format!(r#"{{"kind": "{kind}"}}"#)));
        assert_eq!(
            h.rejections(),
            vec![Rejection::new(RejectKind::NotFinite)],
            "{kind} 欠落"
        );
        assert_eq!(target_f64(&mut h, kind), before);
    }
}

// SR-016: 増減の下令を繰り返しても、目標値は範囲を超えて積み上がらない
#[test]
fn sr016_repeated_adjust_does_not_accumulate_past_limits() {
    for item in NUMERIC_KINDS {
        for direction in ["increase", "decrease"] {
            let mut h: Harness = Harness::running();
            for _ in 0..40 {
                for _ in 0..(PENDING_LIMIT / 2) {
                    h.send_command(wj(&format!(
                        r#"{{"kind": "adjust", "item": "{item}", "direction": "{direction}"}}"#
                    )));
                }
                h.drain();
            }
            assert_targets_valid(&mut h, &format!("adjust {item} {direction}"));
        }
    }
}

// ---------------------------------------------------------------------------
// SR-017
// ---------------------------------------------------------------------------

/// 探知中の目標が 1 件も無い状態で、指定の下令に入れる不正な ID の候補。
// SR-017: 存在しない・探知していない目標の ID で指定・発射の下令を送っても、指定も発射も成立しない
#[test]
fn sr017_unknown_target_ids_never_designate_or_fire() {
    for id in HOSTILE_TARGET_IDS {
        let mut h: Harness = Harness::running();
        h.add_hidden_enemy_at(pos(300.0, 300.0));
        h.send_command(wj(&format!(
            r#"{{"kind": "designate_target", "targetId": {id}}}"#
        )));
        let designated: Option<ReportKind> = h.last_crew_kind();
        assert_ne!(
            designated,
            Some(ReportKind::AckTargetDesignated),
            "ID={id} が指定された"
        );
        h.send_command(wj(r#"{"kind": "fire_torpedo"}"#));
        let fired: Option<ReportKind> = h.last_crew_kind();
        assert_ne!(
            fired,
            Some(ReportKind::AckTorpedoFire),
            "ID={id} の後に発射が成立した"
        );
    }
}

// SR-017・SR-023: 小さい整数の ID（対戦相手の NPC の通し番号の推測）でも、探知していなければ指定できない
#[test]
fn sr017_guessing_small_ids_does_not_designate_undetected_npcs() {
    for guess in 1u32..=16 {
        let mut h: Harness = Harness::running();
        h.add_hidden_enemy_at(pos(500.0, 0.0));
        h.send_command(wj(&format!(
            r#"{{"kind": "designate_target", "targetId": {guess}}}"#
        )));
        assert_ne!(
            h.last_crew_kind(),
            Some(ReportKind::AckTargetDesignated),
            "推測した ID={guess} が通った"
        );
    }
}

// SR-017: 未知の海域の ID（形の不正を含む）では任務が始まらず、状態を変えない
#[test]
fn sr017_unknown_area_ids_do_not_start_a_mission() {
    let long: String = "a".repeat(10_000);
    let candidates: Vec<String> = vec![
        "zzz-unknown".to_owned(),
        "../etc/passwd".to_owned(),
        "".to_owned(),
        "TOKYO-SAGAMI".to_owned(),
        "tokyo-sagami ".to_owned(),
        "tokyo-sagami\\u0000".to_owned(),
        "<script>alert(1)</script>".to_owned(),
        "日本".to_owned(),
        long,
    ];
    for area in candidates {
        let mut h: Harness = Harness::standby();
        h.send_command(wj(&format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#)));
        let _ = h.rejections();
        assert!(
            h.mission_state().is_none(),
            "areaId={area:.40} で任務が始まった"
        );
    }
    for literal in ["null", "1", "[]", "{}", "true"] {
        let mut h: Harness = Harness::standby();
        h.send_command(wj(&format!(r#"{{"kind": "sortie", "areaId": {literal}}}"#)));
        let _ = h.rejections();
        assert!(
            h.mission_state().is_none(),
            "areaId={literal} で任務が始まった"
        );
    }
}

// ---------------------------------------------------------------------------
// SR-018
// ---------------------------------------------------------------------------

/// 進行中でなければ受け付けない、ゲーム内アクションの下令（U-08: クルーへの下令は進行中だけ）。
const IN_PROGRESS_ONLY: &[&str] = &[
    r#"{"kind": "heading", "value": 90}"#,
    r#"{"kind": "depth", "value": 100}"#,
    r#"{"kind": "speed", "value": 5}"#,
    r#"{"kind": "adjust", "item": "heading", "direction": "increase"}"#,
    r#"{"kind": "silent", "enabled": true}"#,
    r#"{"kind": "ping"}"#,
    r#"{"kind": "fire_torpedo"}"#,
    r#"{"kind": "deploy_decoy"}"#,
    r#"{"kind": "start_broadcast"}"#,
    // branching S-6: 2 種類を足す（今ある 9 種類は変えない）。CMD-07 と CMD-16 は進行中だけ受け付ける（bridge.md 2.5）
    r#"{"kind": "designate_target", "targetId": 1}"#,
    r#"{"kind": "input_fault", "fault": "all_blank", "items": []}"#,
];

// SR-018: 任務の終了後・一時停止中に、進行中だけの下令を送っても、拒否される（MissionStateMismatch）
#[test]
fn sr018_commands_after_end_or_while_paused_are_rejected() {
    for raw in IN_PROGRESS_ONLY {
        let mut ended: Harness = Harness::ended_with_sink();
        ended.send_command(wj(raw));
        assert!(
            ended
                .rejections()
                .contains(&Rejection::new(RejectKind::MissionStateMismatch)),
            "終了後に通った: {raw}"
        );

        let mut paused: Harness = Harness::paused_with_sink();
        paused.send_command(wj(raw));
        assert!(
            paused
                .rejections()
                .contains(&Rejection::new(RejectKind::MissionStateMismatch)),
            "一時停止中に通った: {raw}"
        );
    }
}

// SR-018: 任務が無い状態では、どの下令を送っても任務が生まれない（出撃を除く）
#[test]
fn sr018_no_command_except_sortie_creates_a_mission_from_standby() {
    let others: &[&str] = &[
        r#"{"kind": "retry"}"#,
        r#"{"kind": "resume"}"#,
        r#"{"kind": "pause", "trigger": "requested"}"#,
        r#"{"kind": "pause", "trigger": "tab_hidden"}"#,
        r#"{"kind": "return_to_selection"}"#,
        r#"{"kind": "start_broadcast"}"#,
        r#"{"kind": "input_fault", "fault": "all_blank", "items": []}"#,
        r#"{"kind": "broadcast_asset", "available": true}"#,
    ];
    let mut h: Harness = Harness::standby();
    for raw in others.iter().chain(IN_PROGRESS_ONLY) {
        h.send_command(wj(raw));
        h.drain();
    }
    assert!(h.mission_state().is_none());
}

// SR-018: 出撃を重ねて送っても、任務は 1 つだけで、進行中の状態が矛盾しない
#[test]
fn sr018_duplicate_sorties_leave_one_consistent_mission() {
    let areas: Vec<String> = area_names();
    assert!(!areas.is_empty());
    let mut h: Harness = Harness::running();
    for area in areas.iter().cycle().take(PENDING_LIMIT) {
        h.send_command(wj(&format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#)));
    }
    h.drain();
    assert!(
        matches!(
            h.mission_state().map(|phase| phase.kind()),
            Some(PhaseKind::Running) | None
        ),
        "{:?}",
        h.mission_state()
    );
    assert_targets_valid(&mut h, "出撃の重複");
}

// SR-018: 素材の可否（CMD-17）は、どの状態でも受け付けて、落ちず、任務の状態を変えない
#[test]
fn sr018_broadcast_asset_flag_is_state_independent() {
    for available in ["true", "false", "null", "\"yes\"", "1"] {
        for mut h in [
            Harness::standby(),
            Harness::running(),
            Harness::paused_with_sink(),
            Harness::ended_with_sink(),
        ] {
            let before: String = format!("{:?}", h.mission_state());
            h.send_command(wj(&format!(
                r#"{{"kind": "broadcast_asset", "available": {available}}}"#
            )));
            let _ = h.rejections();
            assert_eq!(
                format!("{:?}", h.mission_state()),
                before,
                "available={available}"
            );
        }
    }
}

// SR-018: 事実と違う素材の可否（使えない）を申告すると、放送は始まらず、使えない旨の報告になる
#[test]
fn sr018_false_asset_flag_blocks_broadcast() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(r#"{"kind": "broadcast_asset", "available": false}"#));
    h.send_command(wj(r#"{"kind": "start_broadcast"}"#));
    let kind: Option<ReportKind> = h.last_crew_kind();
    assert_ne!(
        kind,
        Some(ReportKind::AckBroadcast),
        "使えないと申告した後に放送が始まった"
    );
}

// ---------------------------------------------------------------------------
// SR-019
// ---------------------------------------------------------------------------

fn nested(open: &str, close: &str, depth: usize) -> String {
    format!("{}1{}", open.repeat(depth), close.repeat(depth))
}

// SR-019: 壊れた JSON・深い入れ子・巨大な入力・奇妙な文字を送っても、パニックせず、拒否にとどまる
#[test]
fn sr019_malformed_payloads_never_panic() {
    let mut payloads: Vec<String> = vec![
        String::new(),
        "{".to_owned(),
        "null".to_owned(),
        "[]".to_owned(),
        "\"kind\"".to_owned(),
        "1".to_owned(),
        r#"{"kind": null}"#.to_owned(),
        r#"{"kind": "heading", "kind": "ping", "value": 1}"#.to_owned(),
        r#"{"kind": "heading", "value": 1}"#.to_owned(),
        r#"{"kind": "\ud800"}"#.to_owned(),
        r#"{"kind": "heading", "value": 1, "__proto__": {"kind": "ping"}}"#.to_owned(),
        format!(r#"{{"kind": "ping", "pad": {}}}"#, nested("[", "]", 5000)),
        format!(r#"{{"kind": "ping", "pad": "{}"}}"#, "a".repeat(2_000_000)),
        "\u{0000}\u{feff}\u{202e}{\"kind\":\"ping\"}".to_owned(),
        "{".repeat(100_000),
    ];
    payloads.extend(HOSTILE_VALUES.iter().map(|v| (*v).to_owned()));
    let mut h: Harness = Harness::running();
    for raw in &payloads {
        h.send_command(wj(raw));
        h.drain();
    }
    assert_targets_valid(&mut h, "壊れた入力の後");
    for raw in &payloads {
        let mut fresh: Harness = Harness::standby();
        fresh.send_command(wj(raw));
        let _ = fresh.rejections();
    }
}

// SR-019: 受け付ける形の下令でも、値や状態を取り合わせて任意の順序で送ってもパニックしない（状態は常に有効）
proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn sr019_random_command_sequences_never_panic(picks in proptest::collection::vec(0usize..40, 1..60)) {
        let areas: Vec<String> = area_names();
        let area: &str = areas.first().map(String::as_str).unwrap_or("tokyo-sagami");
        let pool: Vec<String> = {
            let mut pool: Vec<String> = IN_PROGRESS_ONLY.iter().map(|s| (*s).to_owned()).collect();
            pool.extend([
                format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#),
                r#"{"kind": "sortie", "areaId": "zzz"}"#.to_owned(),
                r#"{"kind": "retry"}"#.to_owned(),
                r#"{"kind": "return_to_selection"}"#.to_owned(),
                r#"{"kind": "pause", "trigger": "requested"}"#.to_owned(),
                r#"{"kind": "pause", "trigger": "tab_hidden"}"#.to_owned(),
                r#"{"kind": "resume"}"#.to_owned(),
                r#"{"kind": "designate_target", "targetId": 1}"#.to_owned(),
                r#"{"kind": "designate_target", "targetId": 0}"#.to_owned(),
                r#"{"kind": "input_fault", "fault": "not_numeric", "items": ["heading", "depth"]}"#.to_owned(),
                r#"{"kind": "input_fault", "fault": "not_numeric", "items": []}"#.to_owned(),
                r#"{"kind": "broadcast_asset", "available": false}"#.to_owned(),
                r#"{"kind": "broadcast_asset", "available": true}"#.to_owned(),
            ]);
            for literal in ["1e308", "-1e308", "null", "\"x\"", "1e400"] {
                pool.push(format!(r#"{{"kind": "heading", "value": {literal}}}"#));
                pool.push(format!(r#"{{"kind": "speed", "value": {literal}}}"#));
                pool.push(format!(r#"{{"kind": "depth", "value": {literal}}}"#));
            }
            pool
        };
        let mut h: Harness = Harness::running();
        for (i, pick) in picks.iter().enumerate() {
            h.send_command(wj(&pool[pick % pool.len()]));
            if i % 7 == 6 {
                h.frame_with_delta_secs(secs(0.5));
            }
        }
        h.drain();
        if h.mission_state().is_some() {
            assert_targets_valid(&mut h, "ランダムな下令の列の後");
        }
    }
}

// ---------------------------------------------------------------------------
// SR-020
// ---------------------------------------------------------------------------

// SR-020: 大量の下令を送っても、キューは 64 件で打ち切られ、1 回の処理で空になる
#[test]
fn sr020_flood_is_capped_at_pending_limit() {
    let mut h: Harness = Harness::running();
    for _ in 0..10_000 {
        h.send_command(wj(r#"{"kind": "ping"}"#));
    }
    assert_eq!(h.queued_len(), count(PENDING_LIMIT));
    h.drain();
    assert_eq!(h.queued_len(), Count::ZERO);
}

// SR-020: 出撃を限度まで繰り返し送っても、1 フレームの処理が終わり、状態が有効なまま
#[test]
fn sr020_repeated_sorties_in_one_frame_complete() {
    let areas: Vec<String> = area_names();
    let mut h: Harness = Harness::running();
    for area in areas.iter().cycle().take(PENDING_LIMIT * 4) {
        h.send_command(wj(&format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#)));
        h.send_command(wj(r#"{"kind": "retry"}"#));
    }
    h.frame_with_delta_secs(secs(0.1));
    assert!(h.queued_len() <= count(PENDING_LIMIT));
}

// SR-020: 1 件が 1024 バイトを超える下令は積まれず、巨大な文字列でもメモリを積み上げない
#[test]
fn sr020_oversized_command_is_refused_before_queueing() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(&format!(
        r#"{{"kind": "ping", "pad": "{}"}}"#,
        "a".repeat(5_000_000)
    )));
    assert_eq!(h.queued_len(), Count::ZERO);
    assert_eq!(
        h.rejections(),
        vec![Rejection::new(RejectKind::UnknownKind)]
    );
}

// SR-020: 報告（無線ログの元）は、下令を大量に送った後も、1 回の処理で有限の件数にとどまる
#[test]
fn sr020_report_count_is_bounded_after_flood() {
    let mut h: Harness = Harness::running();
    for _ in 0..10_000 {
        h.send_command(wj(r#"{"kind": "speed", "value": 5}"#));
    }
    let reports: usize = h.crew_reports().len();
    assert!(
        reports <= PENDING_LIMIT * 4,
        "報告が {reports} 件に膨らんだ"
    );
}

// ---------------------------------------------------------------------------
// branching: 書き換えの前に足すテスト（S-3・S-4・S-5）。変更の前のコードで通ることを確かめてから書き換える
// ---------------------------------------------------------------------------

// AC-branching-03 AC-branching-04 SR-016・SR-018（S-3）: 真偽の項目（CMD-05 の enabled）が無い指示は、今と同じ理由で拒否される
#[test]
fn branching_silent_without_enabled_field_is_refused_as_not_finite() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(r#"{"kind": "silent"}"#));
    assert!(
        h.rejections()
            .contains(&Rejection::new(RejectKind::NotFinite)),
        "enabled が無いのに拒否されていない: {:?}",
        h.rejections()
    );
}

// AC-branching-03 AC-branching-04 SR-016・SR-018（S-3）: 真偽でない enabled（文字列の "true"）は、偽に倒さず拒否される
#[test]
fn branching_silent_with_non_boolean_enabled_is_refused_not_turned_off() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(r#"{"kind": "silent", "enabled": "true"}"#));
    assert!(
        h.rejections()
            .contains(&Rejection::new(RejectKind::NotFinite)),
        "型が違うのに拒否されていない: {:?}",
        h.rejections()
    );
}

// AC-branching-03 AC-branching-04 SR-016・SR-018（S-3）: CMD-17 の available が無い指示も、今と同じ理由で拒否される
#[test]
fn branching_broadcast_asset_without_available_field_is_refused() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(r#"{"kind": "broadcast_asset"}"#));
    assert!(
        h.rejections()
            .contains(&Rejection::new(RejectKind::NotFinite)),
        "available が無いのに拒否されていない: {:?}",
        h.rejections()
    );
}

// AC-branching-02 SR-017（S-4）: u32 を超えて折り返すと 1 になる ID（4294967297）は指定にならない
// 探知済みの ID 1 の相手は、Harness の set_estimate（探知中の ID 1 を置く既存の口）で置く。指定の下令は積まない。
#[test]
fn branching_wrapping_target_id_does_not_designate_id_one() {
    let mut h: Harness = Harness::running();
    h.set_estimate(pos(300.0, 300.0));
    h.send_command(wj(
        r#"{"kind": "designate_target", "targetId": 4294967297}"#,
    ));
    assert_ne!(
        h.last_crew_kind(),
        Some(ReportKind::AckTargetDesignated),
        "折り返した ID で指定が成立した"
    );
    assert!(
        h.rejections()
            .contains(&Rejection::new(RejectKind::NotFinite)),
        "範囲外の ID が拒否されていない: {:?}",
        h.rejections()
    );
    // 指定が成立していなければ、続けて発射しても目標が無いという理由で拒否される
    h.send_command(wj(r#"{"kind": "fire_torpedo"}"#));
    assert_eq!(
        h.last_crew_kind(),
        Some(ReportKind::TorpedoNoTarget),
        "折り返した ID が ID 1 の指定として成立している"
    );
}

// AC-branching-02 SR-017（S-4 の対照）: 同じ状況で、ID 1 をそのまま送れば指定が成立する（上のテストが「探知済みの相手がいる」ことの証拠）
#[test]
fn branching_plain_target_id_one_is_designated_when_detected() {
    let mut h: Harness = Harness::running();
    h.set_estimate(pos(300.0, 300.0));
    h.send_command(wj(r#"{"kind": "designate_target", "targetId": 1}"#));
    assert_eq!(h.last_crew_kind(), Some(ReportKind::AckTargetDesignated));
}

// AC-branching-02 SR-020（S-5）: 1024 バイトを超える指示を 65 件以上続けても、1 回の処理の拒否は 64 件以下
#[test]
fn branching_oversized_flood_yields_at_most_pending_limit_rejections() {
    let mut h: Harness = Harness::running();
    let big: String = format!(r#"{{"kind": "ping", "pad": "{}"}}"#, "a".repeat(1_100));
    for _ in 0..200 {
        h.send_command(wj(&big));
    }
    h.drain();
    assert!(
        h.rejections().len() <= PENDING_LIMIT,
        "拒否が {} 件出た",
        h.rejections().len()
    );
    assert_eq!(h.queued_len(), Count::ZERO);
}

// AC-branching-02 SR-020（S-5）: 件数の上限を大きさの上限より先に検査する。64 件溜まったあとの大きすぎる指示は、キューを増やさない
#[test]
fn branching_count_limit_is_checked_before_size_limit() {
    let mut h: Harness = Harness::running();
    for _ in 0..PENDING_LIMIT {
        h.send_command(wj(r#"{"kind": "ping"}"#));
    }
    h.send_command(wj(&format!(
        r#"{{"kind": "ping", "pad": "{}"}}"#,
        "a".repeat(1_100)
    )));
    assert_eq!(h.queued_len(), count(PENDING_LIMIT));
}

// ---------------------------------------------------------------------------
// SR-021
// ---------------------------------------------------------------------------

// SR-021: ブラウザ側を通さずに、静粛航行中に上限を超える速力を直接送っても、コアが上限を適用して報告する
#[test]
fn sr021_silent_running_speed_cap_is_enforced_by_core() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(r#"{"kind": "silent", "enabled": true}"#));
    h.send_command(wj(r#"{"kind": "speed", "value": 30}"#));
    assert_eq!(h.last_crew_kind(), Some(ReportKind::SpeedCapped));
}

// SR-021: 魚雷・デコイの残りが 0 のとき、直接送っても発射・投下は成立しない
#[test]
fn sr021_empty_stock_cannot_be_used() {
    let mut h: Harness = Harness::running();
    h.set_stocks(TorpedoStock::saturating(0), DecoyStock::saturating(0));
    h.designate_contact(tid(1));
    h.send_command(wj(r#"{"kind": "fire_torpedo"}"#));
    assert_ne!(h.last_crew_kind(), Some(ReportKind::AckTorpedoFire));
    h.send_command(wj(r#"{"kind": "deploy_decoy"}"#));
    assert_eq!(h.last_crew_kind(), Some(ReportKind::DecoyEmpty));
}

// SR-021: 魚雷を 100 回送っても、成立するのは初期の残りの数（4）まで
#[test]
fn sr021_torpedo_launches_never_exceed_initial_stock() {
    let mut h: Harness = Harness::running();
    h.designate_contact(tid(1));
    h.drain();
    let mut launched: usize = 0;
    for _ in 0..100 {
        h.send_command(wj(r#"{"kind": "fire_torpedo"}"#));
        h.drain();
    }
    for report in h.crew_reports() {
        if report.kind().wire_name() == "ack_torpedo_fire" {
            launched += 1;
        }
    }
    assert!(launched <= 4, "魚雷が {launched} 発成立した");
}

// SR-021: 探知中の目標を 1 つも指定していないとき、発射は成立しない
#[test]
fn sr021_fire_without_designated_target_is_refused() {
    let mut h: Harness = Harness::running();
    h.send_command(wj(r#"{"kind": "fire_torpedo"}"#));
    assert_ne!(h.last_crew_kind(), Some(ReportKind::AckTorpedoFire));
}

// ---------------------------------------------------------------------------
// SR-023
// ---------------------------------------------------------------------------

// SR-023: 探知していない対戦相手の NPC がいても、戦術表示の通知には 1 件も載らない
#[test]
fn sr023_undetected_npcs_are_absent_from_tactical_notifications() {
    let mut h: Harness = Harness::running_with_sink();
    for (east, north) in [(100.0, 100.0), (-2000.0, 50.0), (9000.0, -9000.0)] {
        h.add_hidden_enemy_at(pos(east, north));
    }
    h.frame_with_delta_secs(secs(1.0));
    h.frame_with_delta_secs(secs(1.0));
    assert!(h.last_tactical_contacts().is_empty());
}

// SR-023: 自艦の位置の通知が、探知していない NPC の位置の影響を受けない
#[test]
fn sr023_telemetry_position_is_independent_of_hidden_npcs() {
    let mut a: Harness = Harness::running_with_sink();
    a.frame_with_delta_secs(secs(1.0));
    let before: HorizontalPosition = a.last_telemetry_position();
    let mut b: Harness = Harness::running_with_sink();
    b.add_hidden_enemy_at(pos(1234.0, -4321.0));
    b.frame_with_delta_secs(secs(1.0));
    assert_eq!(b.last_telemetry_position(), before);
}

// SR-023: 拒否の理由が「存在しない ID」と「存在するが探知していない ID」で変わらない（ID の総当たりの手掛かりにならない）
#[test]
fn sr023_rejection_reason_does_not_reveal_whether_an_npc_exists() {
    let mut with_npc: Harness = Harness::running();
    with_npc.add_hidden_enemy_at(pos(300.0, 300.0));
    let mut without_npc: Harness = Harness::running();
    for id in 1u32..=8 {
        let raw: String = format!(r#"{{"kind": "designate_target", "targetId": {id}}}"#);
        with_npc.send_command(wj(&raw));
        without_npc.send_command(wj(&raw));
        assert_eq!(
            with_npc.last_crew_kind(),
            without_npc.last_crew_kind(),
            "ID={id}"
        );
        assert_eq!(with_npc.rejections(), without_npc.rejections(), "ID={id}");
    }
}

// SR-023: 外向きの層（src/bridge/）の実装が、対戦相手の NPC の位置の部品を直接参照しない（機械的な検査）
#[test]
fn sr023_bridge_sources_do_not_read_npc_positions() {
    let root: std::path::PathBuf = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("bridge");
    let forbidden: &[&str] = &["EnemyShip", "GlobalTransform", "Transform"];
    for entry in std::fs::read_dir(&root).expect("src/bridge を読める") {
        let path = entry.expect("エントリ").path();
        let name: String = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") || name == "testing.rs" {
            continue;
        }
        let text: String = std::fs::read_to_string(&path).expect("読める");
        // 試験用モジュール（#[cfg(test)] 以降）は対象外
        let body: &str = text.split("#[cfg(test)]").next().unwrap_or(&text);
        for word in forbidden {
            assert!(!body.contains(word), "{name} が {word} を参照している");
        }
    }
}
