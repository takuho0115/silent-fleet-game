// 振る舞いの記録（golden）: 書き換えの前後で、ブラウザへ出す通知の列と、ブラウザへ出ない処理の結果が同じことを確かめる。
// 対応: AC-branching-02（振る舞いを変えない）。SR-016・SR-017・SR-018・SR-020 の拒否の理由まで比べる（S-1）。
//
// 記録の作り方: 変更の前のコードで `SF_RECORD_GOLDEN=1 cargo test --test replay_golden` を一度だけ実行し、
// tests/fixtures/replay/ に書き出す。その記録をコミットしてから書き換える。
// 記録が無いときは失敗にする（GL-019）。記録が無いまま「同じ」と判定しない。
//
// 比べる出力: 拒否の理由（rejections）、開発者向けの記録（dev_log）、キューに残る数、任務の状態、クルーの報告。
// 片付けの件数（owned_entities）・tally の 6 つ・DeliveryTally も、各段の出力に含める。
// 「止まらない」だけを見ない。

mod support;

use std::fs;
use std::path::PathBuf;

use silent_fleet::bridge::Harness;
use silent_fleet::mission::MissionOutcome;
use silent_fleet::units::{Finite, Seconds, WireJson};

use support::hostile_inputs::{HOSTILE_TARGET_IDS, HOSTILE_VALUES};

const RECORD_ENV: &str = "SF_RECORD_GOLDEN";
const AREA_COUNT: usize = 3;
const PENDING_LIMIT: usize = 64;

fn wj(raw: &str) -> WireJson {
    WireJson::new(raw.to_owned())
}

fn secs(value: f32) -> Seconds {
    Seconds::new(Finite::new(value).expect("テスト用の値は有限")).expect("テスト用の時間は 0 以上")
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/replay")
        .join(name)
}

/// 記録と比べる。記録モードのときだけ書き出す。記録が無いときは失敗にする。
fn check_or_record(name: &str, actual: &str) {
    let path: PathBuf = fixture_path(name);
    if std::env::var_os(RECORD_ENV).is_some() {
        fs::create_dir_all(path.parent().expect("記録の置き場所がある"))
            .expect("記録の場所を作れる");
        fs::write(&path, actual).expect("記録を書ける");
        return;
    }
    let expected: String = fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "記録が無い: {}（変更の前のコードで SF_RECORD_GOLDEN=1 を付けて記録する）",
            path.display()
        )
    });
    assert_eq!(actual, expected, "記録と違う: {name}");
}

/// これまでの操作で、すでに記録に書いた件数。Harness は拒否・記録・報告を積み上げるので、前回からの増えた分だけを書く
/// （全部を毎回書くと、記録が件数の二乗で膨らむ）。
#[derive(Default)]
struct Seen {
    rejections: usize,
    dev_log: usize,
    crew: usize,
}

/// 1 回の操作のあとの出力。拒否の理由まで含める。増えた分だけを書き、累計の件数を添える。
fn transcript_of(h: &mut Harness, seen: &mut Seen) -> String {
    let mut lines: Vec<String> = Vec::new();
    let rejections = h.rejections();
    lines.push(format!(
        "rejections(+{}/{}): {:?}",
        rejections.len() - seen.rejections,
        rejections.len(),
        &rejections[seen.rejections..]
    ));
    seen.rejections = rejections.len();
    let dev_log = h.dev_log_codes();
    // 任務の開始・片付けで DevLog が空になることがあるので、前回より短いときは先頭から書く
    let from: usize = if dev_log.len() >= seen.dev_log {
        seen.dev_log
    } else {
        0
    };
    lines.push(format!(
        "dev_log(+{}/{}): {:?}",
        dev_log.len() - from,
        dev_log.len(),
        &dev_log[from..]
    ));
    seen.dev_log = dev_log.len();
    lines.push(format!("queued: {:?}", h.queued_len()));
    lines.push(format!("mission: {:?}", h.mission_state()));
    let crew = h.crew_reports();
    for report in &crew[seen.crew..] {
        lines.push(format!("crew: {report:?}"));
    }
    seen.crew = crew.len();
    // 件数の加算（Dispatched の tally のうち、今の Harness が出す 3 つ）
    lines.push(format!(
        "tally: sonar={:?} mission={:?} silent={:?}",
        h.forwarded_to_sonar(),
        h.forwarded_to_mission(),
        h.silent_forwarded()
    ));
    // ブラウザへ出した通知の列（種類と中身）。通知を捨てた数は、下の delivered と、出ていない種類から分かる
    lines.push(format!(
        "tally2: own_ship={:?} weapons={:?} uqc={:?}",
        h.own_ship_forwarded(),
        h.weapons_forwarded(),
        h.uqc_forwarded()
    ));
    lines.push(format!("delivery_tally: {:?}", h.delivery_tally()));
    lines.push(format!("owned_entities: {:?}", h.owned_entity_count()));
    lines.push(format!("delivered: {:?}", h.delivered_count()));
    lines.push(format!(
        "sink_types_last_frame: {:?}",
        h.sink_types_last_frame()
    ));
    lines.push(format!(
        "sink_crew_kinds_last_frame: {:?}",
        h.sink_crew_kinds_last_frame()
    ));
    lines.push(format!("last_state: {:?}", h.last_state_json()));
    lines.push(format!("last_result: {:?}", h.last_result_json()));
    // owned_entities は、各操作が返った時点（そのフレームの片付け・準備が終わった時点）の数。取り残しの検出に使う
    lines.join("\n")
}

fn area_names() -> Vec<String> {
    Harness::ready_areas()
        .into_iter()
        .filter_map(|a| a.id)
        .map(|id| id.as_str().to_owned())
        .collect()
}

/// 例のファイルのうち、拒否の例（名前に rejected を含む）を、名前の順で読む。
fn rejected_examples() -> Vec<String> {
    examples(|n| n.contains("rejected"))
}

/// 例のファイルのうち、正常の例（名前に rejected を含まない）を、名前の順で読む。
fn accepted_examples() -> Vec<String> {
    examples(|n| !n.contains("rejected"))
}

fn examples(keep: impl Fn(&str) -> bool) -> Vec<String> {
    let dir: PathBuf =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bridge/commands");
    let mut names: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("例のディレクトリを読める")
        .map(|e| e.expect("項目を読める").path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(&keep))
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| fs::read_to_string(p).expect("拒否の例を読める"))
        .collect()
}

// AC-branching-02: 正常な流れ。3 海域のそれぞれで、出撃から一時停止・再開・帰投まで
#[test]
fn normal_flow_over_three_areas_matches_golden() {
    let areas: Vec<String> = area_names();
    assert_eq!(areas.len(), AREA_COUNT, "選べる海域の数");
    let mut out: String = String::new();
    for area in &areas {
        let mut h: Harness = Harness::standby();
        let mut seen: Seen = Seen::default();
        let steps: Vec<String> = vec![
            format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#),
            r#"{"kind": "heading", "value": 90}"#.to_owned(),
            r#"{"kind": "depth", "value": 100}"#.to_owned(),
            r#"{"kind": "speed", "value": 5}"#.to_owned(),
            r#"{"kind": "adjust", "item": "heading", "direction": "increase"}"#.to_owned(),
            r#"{"kind": "silent", "enabled": true}"#.to_owned(),
            r#"{"kind": "ping"}"#.to_owned(),
            r#"{"kind": "pause", "trigger": "requested"}"#.to_owned(),
            r#"{"kind": "heading", "value": 10}"#.to_owned(),
            r#"{"kind": "resume"}"#.to_owned(),
            r#"{"kind": "return_to_selection"}"#.to_owned(),
        ];
        out.push_str(&format!("== area {area}\n"));
        for raw in &steps {
            h.send_command(wj(raw));
            h.drain();
            for _ in 0..20 {
                h.frame_with_delta_secs(secs(0.5));
            }
            out.push_str(&transcript_of(&mut h, &mut seen));
            out.push('\n');
        }
        // 任務の終了（成功）→ 再挑戦 → 終了（失敗）→ 海域の選択へ戻る。終了の結果の通知と、終了後の状態の遷移まで含める
        h.send_command(wj(&format!(r#"{{"kind": "sortie", "areaId": "{area}"}}"#)));
        h.drain();
        h.end_mission_this_frame_success();
        out.push_str(&format!(
            "-- ended (success)\n{}\n",
            transcript_of(&mut h, &mut seen)
        ));
        h.send_command(wj(r#"{"kind": "retry"}"#));
        h.drain();
        h.end_mission_this_frame_with_failure_cause(MissionOutcome::EnemyCollision);
        out.push_str(&format!(
            "-- retried then ended (failure)\n{}\n",
            transcript_of(&mut h, &mut seen)
        ));
        h.send_command(wj(r#"{"kind": "return_to_selection"}"#));
        h.drain();
        out.push_str(&format!(
            "-- back to selection\n{}\n",
            transcript_of(&mut h, &mut seen)
        ));
    }
    check_or_record("normal-three-areas.txt", &out);
}

// AC-branching-02 SR-016・SR-017・SR-018・SR-020: 異常な入力。拒否の理由まで比べる
#[test]
fn hostile_inputs_match_golden_with_reasons() {
    let mut out: String = String::new();

    // SR-016: 不正な数値を針路・深度・速力の下令に入れる
    let mut h: Harness = Harness::running();
    let mut seen: Seen = Seen::default();
    for value in HOSTILE_VALUES {
        for item in ["heading", "depth", "speed"] {
            h.send_command(wj(&format!(r#"{{"kind": "{item}", "value": {value}}}"#)));
            h.drain();
            out.push_str(&format!(
                "hostile {item}={value}\n{}\n",
                transcript_of(&mut h, &mut seen)
            ));
        }
    }

    // SR-017: 不正な目標の ID（指定と発射）
    for id in HOSTILE_TARGET_IDS {
        h.send_command(wj(&format!(
            r#"{{"kind": "designate_target", "targetId": {id}}}"#
        )));
        h.send_command(wj(r#"{"kind": "fire_torpedo"}"#));
        h.drain();
        out.push_str(&format!(
            "target {id}\n{}\n",
            transcript_of(&mut h, &mut seen)
        ));
    }

    // 読めない JSON・知らない種類・数値でない値の入力欄・知らない海域・状態に合わない指示
    let others: Vec<String> = vec![
        r#"{"kind": "#.to_owned(),
        r#"{"kind": "teleport"}"#.to_owned(),
        r#"{"kind": "input_fault", "fault": "not_numeric", "items": ["heading"]}"#.to_owned(),
        r#"{"kind": "input_fault", "fault": "all_blank", "items": []}"#.to_owned(),
        r#"{"kind": "sortie", "areaId": "zzz-unknown"}"#.to_owned(),
        r#"{"kind": "retry"}"#.to_owned(),
    ];
    for raw in &others {
        h.send_command(wj(raw));
        h.drain();
        out.push_str(&format!(
            "other {raw}\n{}\n",
            transcript_of(&mut h, &mut seen)
        ));
    }

    // SR-020: 1024 バイトを超える指示（65 件以上）と、件数の上限
    let big: String = format!(r#"{{"kind": "ping", "pad": "{}"}}"#, "a".repeat(1_100));
    for _ in 0..(PENDING_LIMIT + 1) {
        h.send_command(wj(&big));
    }
    h.drain();
    out.push_str(&format!(
        "oversized flood\n{}\n",
        transcript_of(&mut h, &mut seen)
    ));
    for _ in 0..(PENDING_LIMIT + 1) {
        h.send_command(wj(r#"{"kind": "ping"}"#));
    }
    h.drain();
    out.push_str(&format!(
        "count flood\n{}\n",
        transcript_of(&mut h, &mut seen)
    ));

    // 拒否の例（名前に rejected を含む 17 件）を、そのまま送る
    for (i, raw) in rejected_examples().iter().enumerate() {
        h.send_command(wj(raw));
        h.drain();
        out.push_str(&format!(
            "rejected example {i}\n{}\n",
            transcript_of(&mut h, &mut seen)
        ));
    }

    // 任務の状態に合わない指示（待機・一時停止・終了のそれぞれに、正常の例の全部を送る）。MissionStateMismatch を引き出す
    type Start = fn() -> Harness;
    let starts: [(&str, Start); 3] = [
        ("standby", Harness::standby),
        ("paused", Harness::paused_with_sink),
        ("ended", Harness::ended_with_sink),
    ];
    for (label, start) in starts {
        for (i, raw) in accepted_examples().iter().enumerate() {
            let mut hs: Harness = start();
            let mut seen_s: Seen = Seen::default();
            hs.send_command(wj(raw));
            hs.drain();
            out.push_str(&format!(
                "{label} example {i}\n{}\n",
                transcript_of(&mut hs, &mut seen_s)
            ));
        }
    }

    // 記録が「止まらない」だけにならないよう、拒否の理由が実際に記録に入っていることを確かめる（S-1）
    for reason in ["UnknownKind", "NotFinite", "MissionStateMismatch", "Se11"] {
        assert!(
            out.contains(reason),
            "記録に {reason} が無い。入力の一覧が理由を引き出せていない"
        );
    }
    check_or_record("hostile-inputs.txt", &out);
}
