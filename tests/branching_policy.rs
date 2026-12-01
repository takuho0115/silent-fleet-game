// 分岐を型で表す方針（change-brief branching）のうち、このリポジトリの中身だけで確かめられるもの。
// branch_check.py の挙動そのもの（AC-branching-05・06・07・10）はハーネス側のテストで確かめる。

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("ディレクトリを読める").flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

// AC-branching-04 AC-branching-05: 理由付きの除外（branch-ok）は、外部の値を自前の型に変える
// E-1（海底の見た目）・E-2（機能の有無）・E-3（衝突の出来事）の 3 か所だけにある
#[test]
fn branch_ok_exists_only_at_the_three_external_boundaries() {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let mut found: Vec<String> = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("読める");
        for (index, line) in text.lines().enumerate() {
            let reason = line.split("branch-ok:").nth(1).map(str::trim);
            let with_reason = reason.filter(|r| !r.is_empty());
            let relative = file
                .strip_prefix(root())
                .expect("下にある")
                .display()
                .to_string();
            found.extend(with_reason.map(|_| format!("{relative}:{}", index + 1)));
            // 理由の無い除外は数えられず違反のまま残るので、書いてはならない
            assert!(
                !line.contains("branch-ok") || with_reason.is_some(),
                "理由の無い branch-ok: {relative}:{}",
                index + 1
            );
        }
    }
    let mut files_with: Vec<&str> = found
        .iter()
        .map(|place| place.split(':').next().expect("場所"))
        .collect();
    files_with.sort_unstable();
    assert_eq!(
        files_with,
        [
            "src/submarine/mod.rs",
            "src/terrain/material.rs",
            "src/units.rs"
        ],
        "branch-ok の場所: {found:?}"
    );
}

// AC-branching-08: tech-spec に「分岐の検査」の行があり、branch_check.py を src に実行するコマンドが書かれている
#[test]
fn tech_spec_has_the_branch_check_row() {
    let text = fs::read_to_string(root().join("docs/tech-spec.md")).expect("読める");
    let row = text
        .lines()
        .find(|line| line.starts_with("| 分岐の検査 |"))
        .expect("「分岐の検査」の行がある");
    assert!(row.contains("branch_check.py"), "{row}");
    assert!(row.contains("src"), "{row}");
}

// AC-branching-09: Rust 本体を扱う各詳細設計書に「型での表し方」の節がある（enum の場合分けを型で表す方針の出典）
#[test]
fn rust_side_detailed_designs_describe_how_to_express_branching_with_types() {
    for name in [
        "acoustics-sonar",
        "bridge",
        "mission",
        "ocean-scenario",
        "ownship",
        "rendering",
        "vessels-weapons",
    ] {
        let path = root().join(format!("docs/detailed-design/{name}.md"));
        let text = fs::read_to_string(&path).expect("読める");
        assert!(
            text.contains("型での表し方"),
            "{name}.md に「型での表し方」が無い"
        );
    }
}
