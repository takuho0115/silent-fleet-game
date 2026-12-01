// 確定版（tests, fixtures）。`cargo test --test bridge_fixtures` で動かす（実装計画の test_scope）。
//
// 源: docs/detailed-design/bridge.md の 2・3 章（CMD-01〜17、NTF-01〜11）と 6 章・7 章 U-B6。
// 対象: tests/fixtures/bridge/commands/ と tests/fixtures/bridge/notifications/ の契約例 JSON。
// 例のファイル自体は fixtures モジュールの実装で作る。このテストはそれを読んで形を確かめる。
// 型定義は読まない。コアの型へは依存しない（serde_json の Value だけで見る）。
// 同じファイルを npm test（ブラウザ側、web/logic/）も読む。ブラウザ側のテストは web-client 側の担当。
//
// 判断を委ねたケース:
//   F-01 拒否例（rejected）のファイル名の付け方。ここでは名前に "rejected" を含むものを拒否例とみなす
//   F-02 unknown_kind の拒否例（kind が一覧に無い JSON）は、CMD-NN の番号が付けられないので、
//        番号のないファイル（reject-unknown-kind.json など）に置く想定。ここでは番号なしの拒否例を別に数える
//   F-03 2・3 章の例（jsonc）と同じ内容かの突合。jsonc はコメント付きで、そのまま読めないため、tests で決める
//   F-04 「1 メッセージ 1 ファイル」の数の上限（1024 バイト）は下令のみ。通知の大きさの上限は無い

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

// 2.3 の下令の一覧（ID, kind）
const COMMANDS: [(&str, &str); 17] = [
    ("01", "heading"),
    ("02", "depth"),
    ("03", "speed"),
    ("04", "adjust"),
    ("05", "silent"),
    ("06", "ping"),
    ("07", "designate_target"),
    ("08", "fire_torpedo"),
    ("09", "deploy_decoy"),
    ("10", "start_broadcast"),
    ("11", "sortie"),
    ("12", "retry"),
    ("13", "return_to_selection"),
    ("14", "pause"),
    ("15", "resume"),
    ("16", "input_fault"),
    ("17", "broadcast_asset"),
];

// 3.2 の通知の一覧（ID, type）
const NOTIFICATIONS: [(&str, &str); 11] = [
    ("01", "ready"),
    ("02", "telemetry"),
    ("03", "mode"),
    ("04", "crew"),
    ("05", "ping"),
    ("06", "tactical"),
    ("07", "mission_state"),
    ("08", "mission_result"),
    ("09", "situation"),
    ("10", "weapon_event"),
    ("11", "broadcast"),
];

const MAX_COMMAND_BYTES: u64 = 1024; // 2.2

fn fixtures_dir(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/bridge")
        .join(sub)
}

// 1 ディレクトリの JSON ファイルを全部読む（ファイル名, 中身の Value, バイト数）
fn load_all(sub: &str) -> Vec<(String, Value, u64)> {
    let dir = fixtures_dir(sub);
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{} が読めない: {e}", dir.display()))
    {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = fs::read(&path).unwrap();
        let len = bytes.len() as u64;
        let value: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|e| panic!("{name} が JSON として読めない: {e}"));
        out.push((name, value, len));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

// 受け付ける下令の名前（ファイル名の接頭辞 cmd-NN-）から ID を取り出す
fn id_of(name: &str, prefix: &str) -> Option<String> {
    let rest = name.strip_prefix(prefix)?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() == 2 {
        Some(digits)
    } else {
        None
    }
}

// 2.3 / 2.5: CMD-01〜17 のそれぞれに、正常例が 1 件以上ある（番号の無い拒否例は別）
#[test]
fn every_command_has_a_normal_example() {
    let files = load_all("commands");
    for (id, kind) in COMMANDS {
        let found = files.iter().any(|(name, _, _)| {
            id_of(name, "cmd-") == Some(id.to_string()) && !name.contains("rejected")
        });
        assert!(found, "CMD-{id}（{kind}）の正常例が無い");
    }
}

// 2.2: 下令の例は、kind が ID に対応する値と一致する（rejected を含むファイルは除く。F-01）
#[test]
fn command_example_kind_matches_its_id() {
    for (name, value, _) in load_all("commands") {
        let Some(id) = id_of(&name, "cmd-") else {
            continue;
        };
        if name.contains("rejected") {
            continue;
        }
        let expected = COMMANDS.iter().find(|(i, _)| *i == id).unwrap().1;
        assert_eq!(value["kind"], Value::String(expected.into()), "{name}");
    }
}

// 2.2: 下令の例は 1024 バイト以下（DE-01 の上限を契約例の時点で守る）
#[test]
fn command_examples_within_size_limit() {
    for (name, _, len) in load_all("commands") {
        assert!(len <= MAX_COMMAND_BYTES, "{name} が {len} バイト");
    }
}

// 2.2: 下令の例の kind は、一覧の 17 種のどれか（拒否例を除く）。番号なしの拒否例（F-02）は例外
#[test]
fn command_example_kinds_are_within_the_documented_set() {
    let known: Vec<&str> = COMMANDS.iter().map(|(_, k)| *k).collect();
    for (name, value, _) in load_all("commands") {
        if name.contains("rejected") {
            continue;
        }
        let kind = value["kind"].as_str().unwrap_or_default();
        assert!(
            known.contains(&kind),
            "{name} の kind {kind:?} は一覧に無い"
        );
    }
}

// 2.3 CMD-04: adjust の item と direction の値は、列挙の 3 値・2 値のどれか（拒否例を除く）
#[test]
fn adjust_enumerations_match_spec() {
    for (name, value, _) in load_all("commands") {
        if name.contains("rejected") || value["kind"] != "adjust" {
            continue;
        }
        assert!(
            matches!(value["item"].as_str(), Some("heading" | "depth" | "speed")),
            "{name}"
        );
        assert!(
            matches!(value["direction"].as_str(), Some("increase" | "decrease")),
            "{name}"
        );
    }
}

// 2.3 CMD-14: pause の trigger は requested / tab_hidden のどちらか
#[test]
fn pause_trigger_values_match_spec() {
    for (name, value, _) in load_all("commands") {
        if name.contains("rejected") || value["kind"] != "pause" {
            continue;
        }
        assert!(
            matches!(value["trigger"].as_str(), Some("requested" | "tab_hidden")),
            "{name}"
        );
    }
}

// 2.3 CMD-16: input_fault の fault は all_blank / not_numeric。items は heading・depth・speed の配列
#[test]
fn input_fault_values_match_spec() {
    for (name, value, _) in load_all("commands") {
        if name.contains("rejected") || value["kind"] != "input_fault" {
            continue;
        }
        let fault = value["fault"].as_str().unwrap_or_default();
        assert!(matches!(fault, "all_blank" | "not_numeric"), "{name}");
        if let Some(items) = value.get("items").and_then(Value::as_array) {
            for item in items {
                assert!(
                    matches!(item.as_str(), Some("heading" | "depth" | "speed")),
                    "{name}"
                );
            }
        }
    }
}

// 2.3 CMD-17: broadcast_asset の available は真偽値
#[test]
fn broadcast_asset_available_is_boolean() {
    for (name, value, _) in load_all("commands") {
        if name.contains("rejected") || value["kind"] != "broadcast_asset" {
            continue;
        }
        assert!(value["available"].is_boolean(), "{name}");
    }
}

// 1.1: 下令・通知のキー名は lowerCamelCase（kind・type・列挙値だけ snake_case の値）
#[test]
fn keys_are_lower_camel_case() {
    fn check(name: &str, v: &Value) {
        match v {
            Value::Object(map) => {
                for (k, child) in map {
                    let ok = k.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                        && k.chars().all(|c| c.is_ascii_alphanumeric());
                    assert!(ok, "{name}: キー {k} が lowerCamelCase でない");
                    check(name, child);
                }
            }
            Value::Array(items) => items.iter().for_each(|c| check(name, c)),
            _ => {}
        }
    }
    for dir in ["commands", "notifications"] {
        for (name, value, _) in load_all(dir) {
            check(&name, &value);
        }
    }
}

// 3.2 NTF-01〜11: 通知の例は、type が ID に対応する値と一致する
#[test]
fn notification_example_type_matches_its_id() {
    for (name, value, _) in load_all("notifications") {
        let Some(id) = id_of(&name, "ntf-") else {
            continue;
        };
        let expected = NOTIFICATIONS.iter().find(|(i, _)| *i == id).unwrap().1;
        assert_eq!(value["type"], Value::String(expected.into()), "{name}");
    }
}

// 3.2: NTF-01〜11 のそれぞれに例が 1 件以上ある
#[test]
fn every_notification_has_an_example() {
    let files = load_all("notifications");
    for (id, ty) in NOTIFICATIONS {
        let found = files
            .iter()
            .any(|(name, _, _)| id_of(name, "ntf-") == Some(id.to_string()));
        assert!(found, "NTF-{id}（{ty}）の例が無い");
    }
}

// 3.2 NTF-01: protocolVersion は 2、limits の 3 項目が min と max を持つ
#[test]
fn ready_example_has_protocol_version_2_and_limits() {
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("01".into()) {
            continue;
        }
        assert_eq!(value["protocolVersion"], 2, "{name}");
        for item in ["heading", "depth", "speed"] {
            assert!(
                value["limits"][item]["min"].is_number(),
                "{name} limits.{item}.min"
            );
            assert!(
                value["limits"][item]["max"].is_number(),
                "{name} limits.{item}.max"
            );
        }
    }
}

// 3.2 NTF-01 goal: kind は 3 種のどれか。形ごとのフィールドが揃う
#[test]
fn ready_goal_shapes_have_documented_fields() {
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("01".into()) {
            continue;
        }
        for area in value["areas"].as_array().cloned().unwrap_or_default() {
            let goal = &area["goal"];
            match goal["kind"].as_str() {
                Some("crossing_line") => {
                    assert!(goal["from"].is_object() && goal["to"].is_object(), "{name}");
                }
                Some("encirclement_exit" | "surfacing_point") => {
                    assert!(
                        goal["center"].is_object() && goal["radiusM"].is_number(),
                        "{name}"
                    );
                }
                other => panic!("{name}: goal.kind {other:?} は 3 種のどれでもない"),
            }
        }
    }
}

// 3.2 NTF-07: state は 3 値か null。state が null のとき areaId は null で、キーは残す（1.1）
#[test]
fn mission_state_null_has_null_area_id() {
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("07".into()) {
            continue;
        }
        let state = &value["state"];
        assert!(
            matches!(state.as_str(), Some("in_progress" | "paused" | "ended")) || state.is_null(),
            "{name}: state {state}"
        );
        assert!(
            value.as_object().unwrap().contains_key("areaId"),
            "{name}: areaId のキーが無い"
        );
        if state.is_null() {
            assert!(value["areaId"].is_null(), "{name}");
        }
    }
}

// 3.2 NTF-07 の契機: 一覧の 8 値のどれか（B-05 の null は、ここでは一覧に無い値として扱う）
#[test]
fn mission_state_trigger_values_match_spec() {
    const TRIGGERS: [&str; 8] = [
        "sortie",
        "retry",
        "pause_requested",
        "pause_tab_hidden",
        "resume",
        "achieved",
        "ship_lost",
        "return_to_selection",
    ];
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("07".into()) {
            continue;
        }
        let trigger = value["trigger"].as_str().unwrap_or_default();
        assert!(TRIGGERS.contains(&trigger), "{name}: trigger {trigger:?}");
    }
}

// 3.2 NTF-07 の補足: 「standby」という状態の値は使わない（任務の有無は state の null で表す）
#[test]
fn standby_is_never_used_as_state() {
    for dir in ["commands", "notifications"] {
        for (name, value, _) in load_all(dir) {
            assert_ne!(value["state"].as_str(), Some("standby"), "{name}");
        }
    }
}

// 3.2 NTF-08: failureCause は成功のとき null、失敗のとき 3 値のどれか。tacticsUsed は重複せず、決めた順
#[test]
fn mission_result_fields_follow_rules() {
    const ORDER: [&str; 7] = [
        "silent_running",
        "thermocline",
        "baffle",
        "acoustic_camouflage",
        "decoy",
        "backside_illumination",
        "uqc_broadcast",
    ];
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("08".into()) {
            continue;
        }
        let tactics: Vec<&str> = value["tacticsUsed"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let positions: Vec<usize> = tactics
            .iter()
            .map(|t| {
                ORDER
                    .iter()
                    .position(|o| o == t)
                    .unwrap_or_else(|| panic!("{name}: {t} は 7 種に無い"))
            })
            .collect();
        assert!(
            positions.windows(2).all(|w| w[0] < w[1]),
            "{name}: 重複または順序違い"
        );
        match value["outcome"].as_str() {
            Some("success") => assert!(value["failureCause"].is_null(), "{name}"),
            Some("failure") => assert!(
                matches!(
                    value["failureCause"].as_str(),
                    Some("enemy_torpedo" | "enemy_collision" | "seabed_collision")
                ),
                "{name}"
            ),
            other => panic!("{name}: outcome {other:?}"),
        }
    }
}

// 3.2 NTF-06: torpedoStock / decoyStock は 0 以上の整数。contacts の各要素は必須キーを持つ
#[test]
fn tactical_example_has_stocks_and_contact_keys() {
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("06".into()) {
            continue;
        }
        for key in ["torpedoStock", "decoyStock"] {
            assert!(value[key].as_u64().is_some(), "{name}: {key}");
        }
        for c in value["contacts"].as_array().cloned().unwrap_or_default() {
            for key in ["id", "bearing", "classification", "estimate", "designated"] {
                assert!(
                    c.as_object().unwrap().contains_key(key),
                    "{name}: contacts に {key} が無い"
                );
            }
        }
    }
}

// 3.2 NTF-10 / NTF-11: 列挙値は決めた 4 値・3 値のどれか
#[test]
fn weapon_and_broadcast_enumerations_match_spec() {
    for (name, value, _) in load_all("notifications") {
        match id_of(&name, "ntf-").as_deref() {
            Some("10") => assert!(
                matches!(
                    value["event"].as_str(),
                    Some("torpedo_launched" | "decoy_deployed" | "torpedo_hit" | "own_ship_hit")
                ),
                "{name}"
            ),
            Some("11") => assert!(
                matches!(
                    value["state"].as_str(),
                    Some("started" | "ended" | "morale_collapse_started")
                ),
                "{name}"
            ),
            _ => {}
        }
    }
}

// 3.2 NTF-04: role は 4 値、kind は 3.4 の一覧のどれか。本文は 120 文字以下（ReportText）
#[test]
fn crew_example_role_and_text_length() {
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("04".into()) {
            continue;
        }
        assert!(
            matches!(
                value["role"].as_str(),
                Some("helm" | "sonar" | "weapons" | "xo")
            ),
            "{name}"
        );
        let text = value["text"].as_str().unwrap_or_default();
        assert!(
            (1..=120).contains(&text.chars().count()),
            "{name}: 本文の長さ"
        );
    }
}

// 3.4 調整報告の 5 種（AC-017 AC-084 AC-027）: それぞれに契約例があり、役職は heading/depth/speed_adjusted と
// depth_limited が操舵（helm）、speed_capped が副長（xo）。本文は 3.4 の文言と一致する
#[test]
fn adjustment_report_kinds_have_examples_with_role_and_text() {
    let table: [(&str, &str, &str); 5] = [
        (
            "heading_adjusted",
            "helm",
            "面舵、針路 010 ヨーソロー。範囲外のため折り返しました",
        ),
        (
            "depth_adjusted",
            "helm",
            "範囲外のため、深度 600 に調整して受け付けました",
        ),
        (
            "speed_adjusted",
            "helm",
            "範囲外のため、速力 30 ノットに調整して受け付けました",
        ),
        (
            "depth_limited",
            "helm",
            "深度 500 には達せません。深度 120 に留めます",
        ),
        (
            "speed_capped",
            "xo",
            "静粛航行中のため、速力は 5 ノットに制限します",
        ),
    ];
    let files = load_all("notifications");
    for (kind, role, text) in table {
        let hit = files
            .iter()
            .find(|(_, v, _)| v["type"] == "crew" && v["kind"] == kind);
        let (name, value, _) = hit.unwrap_or_else(|| panic!("kind {kind} の契約例が無い"));
        assert_eq!(value["role"], role, "{name}");
        assert_eq!(value["text"], text, "{name}");
    }
}

// 3.4: 調整した下令は ack_* を出さない。調整報告の本文は「範囲外のため」を含み、通常の復唱（ack_*）は含まない
#[test]
fn adjusted_examples_say_out_of_range_and_ack_examples_do_not() {
    for (name, value, _) in load_all("notifications") {
        if value["type"] != "crew" {
            continue;
        }
        let kind = value["kind"].as_str().unwrap_or_default();
        let text = value["text"].as_str().unwrap_or_default();
        if matches!(
            kind,
            "heading_adjusted" | "depth_adjusted" | "speed_adjusted"
        ) {
            assert!(text.contains("範囲外のため"), "{name}");
        }
        if kind.starts_with("ack_") {
            assert!(!text.contains("範囲外のため"), "{name}");
        }
    }
}

// 3.2 NTF-02: 位置は eastM・northM の 2 つ（相対位置の NTF-06 と区別する）
#[test]
fn telemetry_position_is_east_north_pair() {
    for (name, value, _) in load_all("notifications") {
        if id_of(&name, "ntf-") != Some("02".into()) {
            continue;
        }
        let pos = &value["position"];
        assert!(
            pos["eastM"].is_number() && pos["northM"].is_number(),
            "{name}"
        );
    }
}

// 6 章 U-B6: 置き場所は tests/fixtures/bridge/ の 2 つの下位ディレクトリだけ。docs/ には置かない
#[test]
fn fixtures_do_not_live_under_docs() {
    // 置き場所が実在することも確かめる（何も作らないままでこのテストが通るのを防ぐ）
    assert!(fixtures_dir("commands").is_dir() && fixtures_dir("notifications").is_dir());
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let stray: Vec<_> = fs::read_dir(&docs)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.to_string_lossy().contains("bridge")
                        && p.extension().is_some_and(|x| x == "json")
                })
                .collect()
        })
        .unwrap_or_default();
    assert!(stray.is_empty(), "docs/ に契約例 JSON がある: {stray:?}");
}
