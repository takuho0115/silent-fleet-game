//! branching（if・match を型の分岐へ置き換える変更）の機械的な検査。実装の中身は読まず、ソースの文字列・生成物・Cargo.toml だけを見る。
//! 出典: change-design 2.11 の S-8・S-10、threat-model 6.4 の条件 8・10。
//!
//! 分類（書き換えの途中で通るか）:
//! - いま通る: `s10_*`（Rust 側・生成物）、`feature_*`、`sr023_scan_*`
//! - 書き換え後に効く（いまは名前の一覧が空振りしうる）: `sr023_*_after_cr015`

use std::path::{Path, PathBuf};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// `dir` の下の `.rs` を階層ごと全部集める。
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).expect("ディレクトリを読める") {
            let path: PathBuf = entry.expect("エントリ").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn is_testing_file(path: &Path) -> bool {
    // `testing.rs` と、`testing/` の下に分けた場合の中身
    path.file_name().and_then(|n| n.to_str()) == Some("testing.rs")
        || path
            .components()
            .any(|c| c.as_os_str().to_str() == Some("testing"))
}

/// コメント行と `#[cfg(test)]` 以降を除いた本体。
fn production_body(text: &str) -> String {
    let head: &str = text.split("#[cfg(test)]").next().unwrap_or(text);
    head.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<&str>>()
        .join("\n")
}

// ---------------------------------------------------------------- S-10

/// `#[wasm_bindgen]` の付いた公開の項目の名前（`extern` ブロック＝ JS からの輸入は除く）。
fn wasm_bindgen_exports(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut names: Vec<String> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let t: &str = line.trim_start();
        if !(t.starts_with("#[wasm_bindgen]") || t.starts_with("#[wasm_bindgen(")) {
            continue;
        }
        // 属性が複数行にまたがるときは、閉じる行まで進める
        let mut start: usize = i;
        if !t.trim_end().ends_with(']') {
            while start < lines.len() && !lines[start].trim_end().ends_with(")]") {
                start += 1;
            }
        }
        // 次のコード行（属性・コメントは飛ばす）
        let next: &str = lines[(start + 1).min(lines.len())..]
            .iter()
            .map(|l| l.trim_start())
            .find(|l| !l.is_empty() && !l.starts_with("//") && !l.starts_with("#["))
            .unwrap_or("");
        // `extern` ブロック（JS からの輸入）と、その中の `fn`（`pub` が付かない）は輸出ではない
        if next.starts_with("extern") || !next.starts_with("pub") {
            continue;
        }
        // fn 以外（struct・impl・enum・const）も輸出になるので、行ごと名前として残して失敗させる
        let name: String = next
            .split_whitespace()
            .skip_while(|w| matches!(*w, "pub" | "async" | "unsafe"))
            .collect::<Vec<&str>>()
            .join(" ");
        let shown: String = match name.strip_prefix("fn ") {
            Some(rest) => rest.split('(').next().unwrap_or(rest).trim().to_owned(),
            None => format!("<fn 以外> {name}"),
        };
        names.push(shown);
    }
    names
}

// S-10 / 条件 10: Rust 側で JS へ出している関数は start・send_command の 2 つだけ
#[test]
fn s10_rust_wasm_bindgen_exports_are_exactly_start_and_send_command() {
    let mut all: Vec<String> = Vec::new();
    for path in rust_files(&manifest_dir().join("src")) {
        let text: String = std::fs::read_to_string(&path).expect("読める");
        for n in wasm_bindgen_exports(&text) {
            all.push(n);
        }
    }
    all.sort();
    assert_eq!(
        all,
        vec!["send_command".to_owned(), "start".to_owned()],
        "wasm の出入り口が 2 つから変わった"
    );
}

// S-10: `wasm_bindgen` を使う箇所は bridge/wasm.rs と app の probe（輸入だけ）に限る
#[test]
fn s10_wasm_bindgen_is_only_used_in_known_files() {
    let src: PathBuf = manifest_dir().join("src");
    for path in rust_files(&src) {
        let text: String = std::fs::read_to_string(&path).expect("読める");
        if !text.contains("wasm_bindgen") {
            continue;
        }
        let rel: String = path
            .strip_prefix(&src)
            .expect("src の下")
            .to_string_lossy()
            .replace('\\', "/");
        // 階層が変わっても、bridge の wasm 境界と app の probe 以外が増えたら気付く
        assert!(
            rel.starts_with("bridge/") && rel.contains("wasm") || rel.starts_with("app/"),
            "{rel} が wasm_bindgen を使っている"
        );
    }
}

/// 生成物（wasm-bindgen の JS・d.ts）の `export` 行から、外へ出している名前を取る。
fn generated_exports(text: &str, is_dts: bool) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in text.lines() {
        if !line.starts_with("export ") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export function ") {
            names.push(
                rest.split(['(', '<'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
            );
        } else if let Some(rest) = line.strip_prefix("export default function ") {
            names.push(format!(
                "default:{}",
                rest.split(['(', ' ']).next().unwrap_or("")
            ));
        } else if line.starts_with("export {") {
            // `export { initSync, __wbg_init as default };`
            let inner: &str = line
                .trim_start_matches("export {")
                .split('}')
                .next()
                .unwrap_or("");
            for part in inner.split(',') {
                let p: &str = part.trim();
                if !p.is_empty() {
                    names.push(p.split(" as ").next().unwrap_or(p).trim().to_owned());
                }
            }
        } else if is_dts
            && (line.starts_with("export type ") || line.starts_with("export interface "))
        {
            // 型だけ。実行時の出入り口ではない
        } else {
            names.push(format!("<その他> {line}"));
        }
    }
    names.sort();
    names.dedup();
    names
}

// S-10 / 条件 10: 生成物の JS・d.ts が外へ出している関数（WebGPU・WebGL2 の 2 つの成果物）
#[test]
fn s10_generated_js_exports_only_start_send_command_and_loader() {
    let mut checked: usize = 0;
    for backend in ["webgpu", "webgl2"] {
        for (file, is_dts) in [("silent_fleet.js", false), ("silent_fleet.d.ts", true)] {
            let path: PathBuf = manifest_dir()
                .join("web")
                .join("wasm")
                .join(backend)
                .join(file);
            let Ok(text) = std::fs::read_to_string(&path) else {
                // 成果物が無い環境（wasm をまだ作っていない）では確かめられない。両方無いときは下で落とす
                eprintln!("skip: {} が無い", path.display());
                continue;
            };
            checked += 1;
            let exports: Vec<String> = generated_exports(&text, is_dts);
            let mut allowed: Vec<String> = vec![
                "send_command".to_owned(),
                "start".to_owned(),
                "initSync".to_owned(),
            ];
            if is_dts {
                allowed.push("default:__wbg_init".to_owned());
            } else {
                allowed.push("__wbg_init".to_owned());
            }
            allowed.sort();
            assert_eq!(exports, allowed, "{} の出入り口", path.display());
        }
    }
    if checked == 0 {
        eprintln!(
            "skip: 生成物が無いので S-10 の生成物の確認は未実行（npm の wasm ビルド後に有効）"
        );
    }
}

// S-10: テスト用の公開口（Harness など）が、生成物の d.ts と JS に名前で現れない
#[test]
fn s10_generated_files_do_not_mention_test_support_items() {
    for backend in ["webgpu", "webgl2"] {
        for file in ["silent_fleet.js", "silent_fleet.d.ts"] {
            let path: PathBuf = manifest_dir()
                .join("web")
                .join("wasm")
                .join(backend)
                .join(file);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for word in [
                "Harness",
                "build_headless_app",
                "schedule_order_labels",
                "test_support",
            ] {
                assert!(!text.contains(word), "{} に {word}", path.display());
            }
        }
    }
}

// ------------------------------------------------- test-support の持ち込み（S-10）

fn cargo_toml() -> String {
    std::fs::read_to_string(manifest_dir().join("Cargo.toml")).expect("Cargo.toml を読める")
}

/// `[section]` の行から次の `[` で始まる行までの中身。
fn section(text: &str, header: &str) -> String {
    let mut inside: bool = false;
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        let t: &str = line.trim();
        if t.starts_with('[') {
            inside = t == header;
            continue;
        }
        if inside {
            out.push(line);
        }
    }
    out.join("\n")
}

// 条件 10: default の feature に test-support を入れない
#[test]
fn feature_test_support_is_not_in_default() {
    let toml: String = cargo_toml();
    let features: String = section(&toml, "[features]");
    let default_line: &str = features
        .lines()
        .find(|l| l.trim_start().starts_with("default"))
        .expect("default の行がある");
    assert!(!default_line.contains("test-support"), "{default_line}");
}

// 条件 10: ほかの feature が test-support を引き込まない
#[test]
fn feature_no_other_feature_enables_test_support() {
    let toml: String = cargo_toml();
    let features: String = section(&toml, "[features]");
    for line in features.lines() {
        let t: &str = line.trim();
        if t.starts_with("test-support") || t.is_empty() {
            continue;
        }
        assert!(!t.contains("test-support"), "{t}");
    }
}

// 条件 10: 製品の依存（[dependencies] とその target 版）に test-support を指定しない。dev-dependencies だけに置く
#[test]
fn feature_test_support_only_in_dev_dependencies() {
    let toml: String = cargo_toml();
    for header in [
        "[dependencies]",
        "[build-dependencies]",
        "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]",
        "[target.'cfg(target_arch = \"wasm32\")'.dependencies]",
    ] {
        assert!(
            !section(&toml, header).contains("test-support"),
            "{header} が test-support を使っている"
        );
    }
    assert!(section(&toml, "[dev-dependencies]").contains("test-support"));
}

// 条件 10: 本体の `testing` モジュールは、どれも feature で囲まれている
#[test]
fn feature_every_testing_module_is_gated() {
    for path in rust_files(&manifest_dir().join("src")) {
        let text: String = std::fs::read_to_string(&path).expect("読める");
        let lines: Vec<&str> = text.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let t: &str = l.trim();
            if t == "pub mod testing;" || t.starts_with("pub mod testing {") || t == "mod testing;"
            {
                let gated: bool =
                    lines[..i].iter().rev().take(3).any(|p| {
                        p.contains("feature = \"test-support\"") || p.contains("cfg(test)")
                    });
                assert!(
                    gated,
                    "{}:{} の testing が feature で囲まれていない",
                    path.display(),
                    i + 1
                );
            }
        }
    }
}

// ------------------------------------------------------------ SR-023 の検査

/// 検査の対象になる本体のファイル（`testing` は名前で外す。外し方は下のテストで確かめる）。
fn bridge_production_files() -> Vec<PathBuf> {
    rust_files(&manifest_dir().join("src").join("bridge"))
        .into_iter()
        .filter(|p| !is_testing_file(p))
        .collect()
}

/// 真の位置を持つ部品を指す名前（現在）。
const FORBIDDEN_NOW: &[&str] = &["EnemyShip", "GlobalTransform", "Transform"];

// SR-023 / S-8: 検査が階層（src/bridge/ の下の下）まで届き、空振りしない
#[test]
fn sr023_scan_reaches_known_bridge_sources() {
    let names: Vec<String> = bridge_production_files()
        .iter()
        .map(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    // 今ある受け手。階層・ファイル名を変えるなら、ここも同じ CR で直す（0 件で通る空振りを防ぐ）
    for must in [
        "wasm.rs",
        "commands.rs",
        "publisher.rs",
        "crew.rs",
        "dispatch.rs",
    ] {
        assert!(
            names.iter().any(|n| n == must),
            "{must} が検査の対象に入っていない: {names:?}"
        );
    }
}

// SR-023 / S-8: 階層を足しても読む（一時のディレクトリで走査関数を確かめる）
#[test]
fn sr023_scan_descends_into_subdirectories() {
    let dir: PathBuf = std::env::temp_dir().join(format!("sf_sr023_scan_{}", std::process::id()));
    let nested: PathBuf = dir.join("a").join("b");
    std::fs::create_dir_all(&nested).expect("作れる");
    std::fs::write(nested.join("deep.rs"), "fn x() {}").expect("書ける");
    std::fs::write(dir.join("a").join("testing.rs"), "").expect("書ける");
    let found: Vec<PathBuf> = rust_files(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.iter().any(|p| p.ends_with("deep.rs")));
    assert!(found.iter().any(|p| is_testing_file(p)));
}

// SR-023: 本体のファイルが、真の位置を持つ部品の名前を含まない（階層・コメントに強い版。今の名前）
#[test]
fn sr023_bridge_sources_do_not_name_npc_position_parts_recursive() {
    for path in bridge_production_files() {
        let text: String = std::fs::read_to_string(&path).expect("読める");
        let body: String = production_body(&text);
        for word in FORBIDDEN_NOW {
            assert!(
                !body.contains(word),
                "{} が {word} を参照している",
                path.display()
            );
        }
    }
}

// SR-023 / S-8（CR-015 の後で効く）: 出来事を読む型を経由して位置の部品に届く書き方を禁じる。
// 禁止語は型の名前の変更で増える。
const FORBIDDEN_AFTER_CR015: &[&str] = &[
    "Query<&Transform",
    "Query<(&Transform",
    "&GlobalTransform",
    "With<EnemyShip>",
    "Single<&Transform",
    // 対戦相手の NPC の位置を持つ型・関数（src/vessels の公開のもの。通知の約束は読まない）
    "crate::vessels",
    "Vessels",
    ".position_of(",
    "chase_position_of",
    "next_route_point_of",
];

#[test]
fn sr023_bridge_sources_do_not_query_positions_after_cr015() {
    for path in bridge_production_files() {
        let text: String = std::fs::read_to_string(&path).expect("読める");
        let body: String = production_body(&text);
        for word in FORBIDDEN_AFTER_CR015 {
            assert!(
                !body.contains(word),
                "{} が {word} を使っている",
                path.display()
            );
        }
    }
}

// SR-023 / S-8: `testing.rs` を検査から外す代わりに、本体の型・関数を置かせない。
// `pub struct`・`pub enum`・`pub trait` は外向きの層の本体に属するので、testing の中には Harness 系以外を置かない。
#[test]
fn sr023_bridge_testing_module_holds_no_production_types() {
    let root: PathBuf = manifest_dir().join("src").join("bridge");
    for path in rust_files(&root).into_iter().filter(|p| is_testing_file(p)) {
        let text: String = std::fs::read_to_string(&path).expect("読める");
        let body: String = production_body(&text);
        for line in body.lines() {
            let t: &str = line.trim_start();
            for kw in ["pub trait ", "pub enum "] {
                assert!(
                    !t.starts_with(kw),
                    "{}: {t} は本体に置く（testing に置かない）",
                    path.display()
                );
            }
        }
    }
}
