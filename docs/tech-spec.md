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
- 下令・イベント・探知判定のような分岐の多いドメインは、場合ごとの型と trait、値ごとの `const` の表で表す。データを持つ列挙を `match` で読む形は、場合を足したときの直し忘れを書いた人の注意に任せることになるので採らない。

## バックエンド（シミュレーション本体）

サーバーは無い。ここでは wasm として動くシミュレーションを指す。

### 概念マッピング

| 概念 | Rust での表現 |
|---|---|
| エンティティ・状態 | Bevy の ECS（Component / Resource） |
| ドメインの値（針路・深度・速力・雑音） | newtype（`src/units.rs`） |
| 下令・報告 | 場合ごとの型と受け手の trait（`src/bridge/commands.rs`、`events.rs`）。値を持たない種類は列挙と `const` の表で持つ。JSON にして境界を越え、JSON の読み取りは `serde_json::Value` のメソッド（`as_f64`・`as_str` など）で行う |
| 振る舞い | Bevy の System と Plugin（機能ごとに `mod.rs` で束ねる） |
| エラー | `Result` と、値を持たない列挙（拒否の理由）。復唱できない命令は理由つきの報告イベントにする。`Option`・`Result` は `map`・`and_then`・`ok_or`・`?` などのメソッドで扱い、`match`・`if let`・`let ... else` を書かない |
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
| 分岐の検査 | `python3 ~/.claude/skills/typing-policy/scripts/branch_check.py src` |
| テスト | `cargo test` と `cargo test --features webgpu --test assembly` と `cargo test --features webgl2 --test assembly` と `npm test` |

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
| 検証 | valibot 1.5.0（境界を越えるメッセージの実行時検証。library-selection で確定） |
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
| 型定義ディレクトリ | `src/units.rs` `web/logic/`（TypeScript の値の型は `values.ts`、列挙・構造の型は `types.ts`。元のモジュールは再公開・再エクスポートで名前を保つ） |
| コマンド | `python3 ~/.claude/skills/typing-policy/scripts/primitive_check.py --allow src/units.rs --allow web/logic/ --changed-since HEAD src web deploy` |

ESLint は入っていないため既定の検査スクリプトを使う。TypeScript 側の型定義（ブランド型・valibot のスキーマ）は `web/logic/` に置くため、検査の対象外にする（web-shell.md U-WS-09）。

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

claude（Codex CLI は使わない。既定の `implement` / `test-cycle` を使う）。

## テスト戦略

test-first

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

## アーキテクチャライブラリ

コアライブラリ（Bevy・bevy_rapier3d・noise・serde・wasm-bindgen・Vite・spessasynth_lib・vitest）は変更しない。バージョンは 2026-11-30 に crates.io と npm の API、bevy_hanabi の README で確かめた。基本設計（C-01〜C-31）のうち、追加のライブラリが要るのはブラウザ側の通知の検証（C-20）だけである。

### 通知の実行時検証: valibot 1.5.0（MIT）

- 役割: C-20 が受ける通知（NTF-01〜NTF-11）の形を実行時に検証し、型付きの値にする。形が不正な通知は捨てる（基本設計 2.6）。
- 選定理由: 通知は `JSON.parse` の結果で、型を持たない外部入力である。typing-policy は外部入力の検証を求めている。valibot は `v.variant` で判別共用体を表せ、通知の種類ごとの型と対応する。使う関数だけがバンドルに入る（tree shaking）ので、配信サイズ優先の方針（本番ビルド）に合う。
- 依存の閉じ込め: valibot の import は `web/logic/events.ts` に限る。ほかのコンポーネントは、検証後の型だけを使う。
- 棄却した候補:
  - zod 4.6.7（MIT）: typing-policy が例に挙げ、機能は同等である。ただし通常の構成は valibot より大きい。typing-policy の記述は例示であり、制約ではない。Zod Mini なら差は小さいが、valibot を超える理由が無い。
  - 自前の型ガード: 通知が 11 種あり、書く量と取りこぼしが増える。

### 乱数: 追加しない

- 役割: 海域のシードから地形を再現する。これは `noise` がシードを受け取るため足りる。
- 追加しない理由: 敵艦の行動（C-06）と推定（C-07）で乱数が要ることは、基本設計に書かれていない。必要になったときに追加する。「あると便利」では入れない。
- 追加するときの条件: OS の乱数に頼らず、シードから列が決まる PRNG（`rand_pcg` など、アルゴリズムを固定したもの）だけを使う。`rand` の `StdRng` はバージョン間で列が変わりうるため使わない。`getrandom` は wasm で追加の設定が要るため、依存に入れない。
- 棄却した候補: rand 0.10.4（MIT OR Apache-2.0）、fastrand。いずれも現時点では必要が無いため採らない。

### 水中の粒子（光芒・マリンスノー・気泡）: 追加しない（U-04 の決定）

- 役割: C-16 の粒子表現。
- 決定: Bevy の標準機能（`bevy_pbr`、`bevy_post_process`、自前の System）で作る。
- 棄却した候補: bevy_hanabi 0.20（MIT OR Apache-2.0）。Bevy 0.20 に対応するバージョンはあるが、README は wasm でのコンピュートシェーダーを WebGPU だけとしている。本プロジェクトは WebGL2 を代替として必須にしている（描画と対象ブラウザ）ため、WebGL2 版で粒子が出ない。
- 確認が残ること: WebGPU 版と WebGL2 版で見た目をそろえる確認は U-21 で行う。

### 配信の操作: wrangler 4.169.1（MIT OR Apache-2.0）

- 役割: infra 3 節の 5・7 段階で、Pages への配置と R2 へのハッシュ名での素材の配置を行う。実行は GitHub Actions だけで、アプリの依存には入れない。
- 選定理由: infra が採用した Cloudflare の公式ツールで、Pages と R2 の両方を 1 つで扱える。トークンの権限は infra 5 節のとおり、対象のプロジェクトとバケットだけにする。
- 棄却した候補: rclone。汎用だが、ツールが 2 つになり（Pages には別の手段が要る）、設定が増える。
- 確認が残ること: 配信先が確定していない（未解決事項）。Cloudflare 以外になったら見直す。

### UI フレームワーク: 導入しない（U-03 の決定）

- 理由: 任務の状態はコアが持ち、ブラウザ側は通知に従って表示を切り替えるだけである（基本設計 1.6）。画面が 5 つに増えても、再検討の条件（状態管理が複雑になる）に当たらない。
- 棄却した候補: React ほか。上のフロントエンドの節の理由が、画面数の増加後も変わらない。

### 抽象化の方針

- valibot は `web/logic/events.ts` の内側に閉じ、公開する型はライブラリに依存しない型だけにする。
- wrangler は CI の手順に閉じ、アプリのコードに入れない。

### 件数

- 採用: 2（valibot、wrangler）。追加しないと決めたカテゴリ: 3（乱数、水中の粒子、UI フレームワーク）。
- 棄却した候補: zod、自前の型ガード、rand、fastrand、bevy_hanabi、rclone（6 件）。
