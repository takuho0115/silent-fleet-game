// ブラウザへ出す名前の表と、例のファイルの突き合わせ（M17・CR-017 と M13・CR-013）。AC-branching-09・AC-branching-01。
// 表の値（指示の種類の名前、NTF-07 の契機の名前）は、tests/fixtures/bridge/** の JSON と 1 対 1 に合うことを確かめる。
// 出典: docs/detailed-design/bridge.md 2.5・3 章（NTF-07）、tests/fixtures/bridge/**（変えない）。
//
// 注意: 新しい表（COMMAND_TABLE・StateTrigger::ALL）を使うので、変更の前はコンパイルで止まる（期待どおり）。
// 表の名前は CR-017・CR-013 で確定した後に、tests が突合して直す。

// 無効化中: COMMAND_TABLE・CommandGroup の 3 つの値（CR-017）、StateTrigger::ALL（CR-013）が来たら、次の 1 行を消して有効にする。
// 今のビルドを壊さないための cfg（常に偽）。消すとコンパイルで止まるのが、実装前の正しい状態（FAIL 側）。

use std::fs;
use std::path::PathBuf;

use silent_fleet::bridge::commands::{COMMAND_TABLE, CommandGroup};
use silent_fleet::bridge::events::StateTrigger;

const COMMAND_COUNT: usize = 17;

fn fixtures_dir(sub: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/bridge")
        .join(sub)
}

/// 名前に rejected を含まない正常の例を、名前の順で読む。
fn accepted_command_examples() -> Vec<String> {
    let mut paths: Vec<PathBuf> = fs::read_dir(fixtures_dir("commands"))
        .expect("指示の例を読める")
        .map(|e| e.expect("項目を読める").path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.contains("rejected"))
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| fs::read_to_string(p).expect("例を読める"))
        .collect()
}

// AC-branching-09 S-6: 表には 17 件あり、名前が重ならない
#[test]
fn command_table_has_seventeen_distinct_names() {
    assert_eq!(COMMAND_TABLE.len(), COMMAND_COUNT);
    let mut names: Vec<&str> = COMMAND_TABLE.iter().map(|row| row.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), COMMAND_COUNT, "名前が重なっている");
}

// AC-branching-09 S-6: 例のファイル（rejected を除く）の kind は、すべて表から引ける
#[test]
fn every_accepted_example_kind_is_found_in_the_table() {
    let examples: Vec<String> = accepted_command_examples();
    assert!(!examples.is_empty(), "正常の例が 1 件も無い");
    for raw in &examples {
        let value: serde_json::Value = serde_json::from_str(raw).expect("例は JSON として読める");
        let kind: &str = value["kind"].as_str().expect("例は kind を持つ");
        assert!(
            COMMAND_TABLE.iter().any(|row| row.name.as_str() == kind),
            "表に無い kind: {kind}"
        );
    }
}

// AC-branching-09 S-6: 指示のグループ（bridge.md 2.5）が表と一致する
#[test]
fn command_groups_match_the_bridge_table() {
    let expect = |name: &str| -> CommandGroup {
        match name {
            "heading" | "depth" | "speed" | "adjust" | "silent" | "ping" | "designate_target"
            | "fire_torpedo" | "deploy_decoy" | "start_broadcast" | "input_fault" => {
                CommandGroup::InProgressOnly
            }
            "sortie" | "retry" | "return_to_selection" | "pause" | "resume" => {
                CommandGroup::MissionDecides
            }
            _ => CommandGroup::AnyState,
        }
    };
    for row in COMMAND_TABLE.iter() {
        assert_eq!(
            row.group,
            expect(row.name.as_str()),
            "グループが違う: {}",
            row.name.as_str()
        );
    }
}

/// NTF-07 の契機の名前の一覧。出典は bridge.md 3.2 と tests/bridge_fixtures.rs の `mission_state_trigger_values_match_spec`（8 値）。
/// 並びは StateTrigger の宣言順（添字の取り違えを、名前の並びで止める。W-08）。
const TRIGGER_NAMES: [&str; 8] = [
    "sortie",
    "retry",
    "pause_requested",
    "pause_tab_hidden",
    "resume",
    "achieved",
    "ship_lost",
    "return_to_selection",
];

// AC-branching-01 AC-branching-09 M13: NTF-07 の契機の表（BR-01）。値 → 名前が、仕様の 8 値と宣言順のまま 1 対 1 に合う
#[test]
fn state_trigger_wire_names_match_the_spec_list_in_declaration_order() {
    assert_eq!(StateTrigger::ALL.len(), TRIGGER_NAMES.len());
    for (i, trigger) in StateTrigger::ALL.iter().enumerate() {
        assert_eq!(*trigger as usize, i, "{trigger:?} の添字が宣言順と違う");
        assert_eq!(
            trigger.wire_name().as_str(),
            TRIGGER_NAMES[i],
            "{trigger:?}"
        );
    }
}

// AC-branching-01 AC-branching-09 M13: 例の通知（ntf-07）の契機は、すべて表の名前のどれかである（例のファイルは変えない）
#[test]
fn trigger_in_every_ntf_07_example_is_a_name_in_the_table() {
    let mut seen: usize = 0;
    for entry in fs::read_dir(fixtures_dir("notifications")).expect("通知の例を読める") {
        let path: PathBuf = entry.expect("項目を読める").path();
        let is_ntf_07: bool = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("ntf-07") && !n.contains("rejected"));
        if is_ntf_07 {
            let value: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&path).expect("例を読める"))
                    .expect("例は JSON");
            let trigger: &str = value["trigger"].as_str().expect("例は trigger を持つ");
            assert!(
                StateTrigger::ALL
                    .iter()
                    .any(|t| t.wire_name().as_str() == trigger),
                "表に無い契機の名前: {trigger}"
            );
            seen += 1;
        }
    }
    assert!(seen > 0, "NTF-07 の例が 1 件も無い");
}
