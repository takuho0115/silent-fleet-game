# 技術仕様書: SILENT FLEET: YAMATO

バージョンは `Cargo.toml` と `package.json` に書かれた値（2026-11 時点）。ロックファイルは `Cargo.lock` / `package-lock.json`。

## プロジェクト種別

ブラウザで動く一人用の 3D リアルタイム・シミュレーションゲーム。サーバー側の処理・アカウント・DB は無く、配信するのは静的ファイル（wasm・JS・音声素材）だけである。承認済みプロトタイプの技術はユーザーが確定済みで、本書はそれを前提に書く。

## 言語・ランタイム

| 項目 | 内容 |
|---|---|
| シミュレーション本体 | Rust（edition 2024）。`wasm32-unknown-unknown` へビルドし、ブラウザの WebAssembly で動かす。デスクトップ用 bin（`src/main.rs`、x11）は開発確認用 |
| ブラウザ側 | TypeScript 7.x（`typescript ^7.0.2`）、ES modules |
| 型付け | 両言語とも静的型付け。動的型付け言語は使わない |

選定根拠:
- 決定的な軸は「ブラウザ上で 3D 描画・剛体物理・ECS をリアルタイムに動かす」ことと、ユーザーが確定済みのスタックであること。
- 棄却: TypeScript だけで書く案（物理と ECS を自前で持つ負担が大きく、数値計算の型安全性は Rust の方が高い）、Go（wasm の実行サイズと GC の停止がリアルタイム描画に不利）、PHP（ブラウザで動かない。サーバーが無いため用途も無い）。
- Rust の代数的データ型で、下令・イベント・探知判定のような分岐の多いドメインを表す。

## バックエンド（シミュレーション本体）

サーバーは無い。ここでは wasm として動くシミュレーションを指す。

### 概念マッピング

| 概念 | Rust での表現 |
|---|---|
| エンティティ・状態 | Bevy の ECS（Component / Resource） |
| ドメインの値（針路・深度・速力・雑音） | newtype（`src/units.rs`） |
| 下令・報告 | enum（`src/bridge/commands.rs`、`events.rs`）。serde で JSON 化して境界を越える |
| 振る舞い | Bevy の System と Plugin（機能ごとに `mod.rs` で束ねる） |
| エラー | `Result` と enum。復唱できない命令は理由つきの報告イベントにする |
| 物理 | bevy_rapier3d |
| JS との境界 | wasm-bindgen（`src/bridge/wasm.rs`）。仕様は `docs/bridge-protocol.md` |

### ディレクトリ構造

```
src/
  lib.rs, main.rs
  units.rs          値型（newtype）
  environment.rs    海洋環境
  acoustics/        放射雑音・探知
  bridge/           下令・報告・クルー・wasm 境界
  camera/
  submarine/        艦のモデル・操艦・到達判定
  terrain/          地形・等深線（contour.wesl）
web/                ブラウザ側（Vite のルート）
  main.ts
  hud/              HUD・ソナー表示
  audio/            Web Audio・オーケストラ・ソナー音
  logic/            下令・イベント・ミキサ等の純粋な処理（テスト対象）
  wasm/             wasm のスタブ
  pkg/              wasm-bindgen の出力（生成物、コミットしない）
scripts/build-wasm.sh
docs/
```

### コマンド

| 目的 | コマンド |
|---|---|
| wasm ビルド | `npm run build:wasm`（`scripts/build-wasm.sh`。wasm-bindgen-cli は `Cargo.lock` と同じバージョンが要る。wasm-opt は任意） |
| 開発サーバー | `npm run dev` |
| 本番ビルド | `npm run build` |
| 型検査（TS） | `npm run typecheck` |
| 型検査・静的解析（Rust） | `cargo check --all-targets`、`cargo clippy --all-targets -- -D warnings` |
| 整形（Rust） | `cargo fmt --check` |
| テスト | `cargo test` と `npm test` |

### アーキテクチャ制約

- 自艦の動きを変える入力は、針路・深度・速力の目標値と静粛航行だけにする（AC-020）。舵角・推進を直接操作する経路を作らない。
- ブラウザと wasm の境界は `bridge/` に集約し、メッセージの型は Rust 側と `web/logic/` で同じ形にする。
- ブラウザ側の音（Web Audio）は wasm の外に置き、wasm はイベントを出すだけにする。
- 描画が遅くても艦の時間は実時間で進める（1 フレームで進める上限 1 秒。要件 8.2）。
- 外部への通信はゲーム本体と音声素材の取得だけにする。
- release ビルドは `opt-level = "z"`・`lto = "fat"`・`panic = "abort"`（配信サイズ優先）。

### 採用ライブラリ

| 用途 | ライブラリ | バージョン |
|---|---|---|
| ゲームエンジン | bevy（default-features 無効、必要な feature だけ。web 用に `webgl2`・`web`） | 0.20 |
| 物理 | bevy_rapier3d（`dim3`） | 0.37 |
| ノイズ（地形生成） | noise | 0.9 |
| シリアライズ | serde / serde_json | 1 |
| JS 連携 | wasm-bindgen | 0.2（`Cargo.lock` のバージョンに wasm-bindgen-cli を合わせる） |

## フロントエンド

React・TailwindCSS・Next.js・React Router は採らない（ユーザー確定のスタックを優先する）。理由は次のとおり。
- 画面は 3D の描画面と HUD（計器・ソナー表示・下令欄・無線ログ）だけで、画面遷移やフォームの状態管理が少ない。
- SEO・OGP の要件が無い。
- HUD は 0.2 秒ごとの更新が中心で、素の DOM と Canvas で足りる。

| 項目 | 内容 |
|---|---|
| ビルド | Vite 8（`vite ^8.4.0`） |
| 言語 | TypeScript 7（`strict` を前提とする） |
| HUD | 素の DOM と Canvas 2D（`web/hud/`） |
| 音 | Web Audio と spessasynth_lib（`^4.4.11`。SoundFont と MIDI からオーケストラを合成） |
| wasm 最適化 | binaryen（`^132.0.0`、wasm-opt） |
| テスト | vitest（`^5.1.2`） |

再検討の条件: 海域選択・結果表示・設定などの画面が増えて状態管理が複雑になったら、UI フレームワークの導入を検討する。

## データベース

使わない。サーバーが無く、保存するデータも無い（要件 9.1）。進行は保存しない（確定）。

選ばなかった PostgreSQL / DynamoDB を選ぶべきケース: 多人数のランキングやアカウントを導入するとき。その場合は配信先（クラウド / オンプレミス）を先に決める。

## プロパティベーステスト

| 項目 | 内容 |
|---|---|
| ライブラリ（Rust） | proptest |
| ライブラリ（TS） | fast-check |
| 実行コマンド | `cargo test`、`npm test` |

未導入。最初にそれを使うテストを書く章で依存に追加する。対象の候補は、値の丸め（針路の折り返し・深度と速力のクランプ）と探知判定の単調性（雑音が大きいほど・近いほど探知しやすい）。

## スモークテスト

| 項目 | 内容 |
|---|---|
| コマンド | `npm run typecheck && npm test` |

wasm ビルドを待たずに確かめられる範囲に絞る。

## 型の制約チェック

| 項目 | 内容 |
|---|---|
| 型定義ディレクトリ | `src/units.rs` |
| コマンド | `python3 ~/.claude/skills/typing-policy/scripts/primitive_check.py --allow src/units.rs --changed-since HEAD src web` |

ESLint は入っていないため既定の検査スクリプトを使う。TypeScript 側の型定義の置き場所を決めたら、型定義ディレクトリに追加する。

## 変異テストツール

Rust: cargo-mutants（`cargo mutants`）。TypeScript: Stryker Mutator（`npx stryker run`）。どちらも未導入で、CI の事情が決まるまで未定とする。対象を決めるときはドメインロジック（`src/acoustics/`、`src/submarine/`、`web/logic/`）に限る。

## プレビュー環境

未定。静的ファイルの配信なので、Vite のプレビュー（`npm run preview`）で代用できる。配信先が決まったら追記する。

## カバレッジ

未定。ツールは Rust が `cargo llvm-cov`、TypeScript が vitest の coverage。レイヤー分け（ドメイン / UI）とコマンドは、最初の実装章で決めて追記する。

## セキュリティ検査

| 検査 | コマンド |
|---|---|
| 依存の脆弱性（npm） | `npm audit --json > sec/npm-audit.json` |
| 依存の脆弱性（Rust） | `cargo audit --json > sec/cargo-audit.json` |
| 秘密情報の混入 | `gitleaks git --report-format json --report-path sec/gitleaks.json .` |

DAST は書かない（サーバーが無く、静的ファイルだけのため）。

## 性能試験

| 項目 | 内容 |
|---|---|
| 閾値 | 任務中のフレームレート 30fps 以上（下限。ユーザー承認済み） |
| 計測方法 | 未定。Design 章で決める（ブラウザでのフレーム時間の記録を想定） |
| 実行コマンド | 未定（計測方法と一緒に決める） |

読み込み時間と配信サイズの閾値は、Design 章で測ってから決める。応答時間（p95）は未確定。

## 形式手法ツール

導入しない。

## 実装エンジン

未設定（既定の `implement` / `test-cycle` を使う）。

## テスト戦略

未定（既定の `test-first`）。

## 未解決事項（技術面）

- 配信先（静的ホスティングの種類）が未確定。
- 読み込み時間と配信サイズの目標は、Design 章で測ってから決める（SoundFont は大きくなりやすい）。

## 描画と対象ブラウザ

| 項目 | 内容 |
|---|---|
| 対象 | PC のデスクトップブラウザのみ。スマートフォン・タブレットは対象外 |
| 描画 | WebGPU を主、WebGL2 を代替にする |
| ビルド構成 | Bevy の `webgpu` と `webgl2` の feature は同じビルドに共存できないため、2 つの wasm（WebGPU 版・WebGL2 版）を出力し、ブラウザ側が `navigator.gpu` の有無で読み込む方を選ぶ |

採らなかった案: WebGL2 のみ。ビルドは 1 つで済み単純だが、WebGPU に対応した環境の性能と将来の描画機能を捨てることになるため採らない。
その代わり、wasm が 2 つになるので、ビルドスクリプト（`scripts/build-wasm.sh`）・配信物・読み込みの分岐・テストの手間が増える。2 つの出力で見た目が揃うことを、Design 章で確かめる。
実装メモ: `Cargo.toml` の現在の feature は `webgl2` のみ。`webgpu` 用の feature 切り替えは Design 章で設計する。
- カバレッジ・性能試験・プレビュー環境は、上の各節のとおり未定。
