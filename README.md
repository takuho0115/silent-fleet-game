# SILENT FLEET: YAMATO

ブラウザで動く 3D リアルタイムの潜水艦タクティカル・シミュレーターです。プレイヤーは艦長として、針路・深度・速力・静粛航行・ソナー発信などを下令し、海域ごとの任務を達成します。

現在はフェーズ 1（最小プロトタイプ）です。

## 必要なもの

- Rust（stable）と `wasm32-unknown-unknown` ターゲット
- `wasm-bindgen-cli`（`Cargo.lock` に書かれた wasm-bindgen と同じバージョン、0.2.130）
- Node.js 22 以上

## セットアップ

リポジトリのルートで次を順に実行します。

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm install
npm run build:manifest
npm run build:wasm
```

- `npm run build:manifest` は `assets/audio/` にある素材の一覧（名前・SHA-256・バイト数）を `assets/asset-manifest.json` に書きます。素材を追加・差し替えたら、この手順をやり直します。
- `npm run build:wasm` は Rust のコアを 2 つの描画方式（`webgpu` と `webgl2`）で wasm にビルドし、`web/wasm/webgpu/` と `web/wasm/webgl2/` に出力します。`wasm-opt` があればサイズを詰めます（任意）。

## 開発サーバーを起動する

```sh
npm run dev
```

表示された URL（既定では `http://localhost:5173`）をブラウザで開き、海域を選んで「出撃」を押します。wasm が無い状態でも HUD とオーディオだけは動きます。

本番用の配信物は次で作ります（`dist/` に出力）。

```sh
npm run build
npm run preview
```

## 操作

HUD の下令欄のボタンと、キーボードの両方で操作できます。

| キー | 操作 |
| --- | --- |
| A / D | 針路を 10° 減らす / 増やす |
| W / S | 速力を 5 kt 増やす / 減らす |
| Q / E | 深度を 25 m 減らす（浅くする） / 増やす（深くする） |
| C | 静粛航行の切り替え（速力は 5 kt までに制限される） |
| Space | アクティブソナーの発信（ピン） |
| T | 魚雷の発射（先に目標を指定する必要がある） |
| V | デコイの展開 |
| U | UQC による放送の開始 |

キーは入力欄（テキストボックスなど）にフォーカスがあるあいだは反応しません。

針路・深度・速力の欄の横には範囲を表示します。範囲外の値は範囲に合わせて受け付け、その旨を欄の近くに知らせます（詳細は `docs/api.md` の 4.1）。

## 効果音と素材

- 効果音は `assets/audio/` の WAV を使います。出典とライセンスは [assets/CREDITS.md](assets/CREDITS.md) にあります（すべて OpenGameArt.org の CC0）。
- BGM は `assets/audio/orchestra.sf2` と `assets/audio/bgm.mid`（または曲名を並べた `assets/audio/playlist.json`）を置くと、spessasynth_lib で演奏します。置かないときは弦のドローンが代わりに鳴ります。
- 放送の曲と、艦内の報告の音声（`broadcast.wav`、`voice-*.wav`）は、まだ `assets/audio/` に入っていません。素材が無い音は代替の扱いになり、ゲームは止まりません。
- 素材の取得先は `assets/config.json` の `assetOrigin` で決まります。この値は開発用の `http://localhost:5173` です。
- 素材には種類ごとの大きさと長さの上限があります（放送の曲は 5 分、64 MiB まで。WAV は 44100 Hz か 48000 Hz）。詳しくは `docs/api.md` の 3.1 を参照してください。
- 一時停止中は、スクリュー音・声・放送の曲を止めて、再開で続きから鳴らします。単発の効果音は、一時停止中に届いたものを捨てます。

## テストと型チェック

```sh
cargo test
cargo clippy --all-targets
npm run typecheck
npm test
```

## 構成

- `src/`: Bevy（ECS）によるコア。`submarine/`（艦の制御則とモデル）、`terrain/`（海底の高さ場と等深線のシェーダー）、`acoustics/`（音響）、`sonar/`、`mission/`（任務の判定）、`bridge/`（JS との連携）
- `web/`: ブラウザ側。HUD（`hud/`）、オーディオ（`audio/`）、画面（`screens/`）、エントリー（`main.ts`）
- `tests/`: Rust の結合テスト。`tests/fixtures/bridge/` は JS と Rust が共有する JSON
- `docs/api.md`: ブラウザ側とコアの境界（下令・通知の形）の仕様
- `docs/detailed-design/`: 詳細設計

## 既知の制約

フェーズ 1 の時点で分かっている制約と、残っている指摘です。

### 素材と代替の動作

- BGM（`orchestra.sf2`、`bgm.mid`）は `assets/audio/` に未配置です。弦のドローンが代わりに鳴ります。
- 艦内の報告の音声（`voice-*.wav`）は未配置です。該当する報告は音声なしで続きます。
- 放送の曲（`broadcast.wav`）は未配置です。放送の曲が使えないときは、放送の下令を「放送できません」と報告します（`broadcast_unavailable`）。

### 検証の範囲

- 初回レビューは、Codex によるレビューを省いて行いました。コードレビューはセルフレビュー（Rust・Web それぞれ）と品質レビュー（`docs/review/initial/`）で確かめています。
- 本番に向ける前に直す 16 件は、Cloudflare の構築のあとに回しました（先送り）。
- 型の制約チェックの違反が 142 件、理由付きの除外が 918 件あります。プリミティブ型が境界でない値にも残るため、単位の取り違えを型で防げていない箇所があります。
- Rust の依存の既知の脆弱性は、`cargo audit` が未導入のため確かめていません。npm の依存は `npm audit` で検出なしでした。
- 変異テストとカバレッジ、性能の計測は未導入です。フレームレートの下限（30 fps）を基準の PC で確かめていません。
- 音響の評価は、聞き手と音源の組の数だけ毎フレームの計算が増えます。海域の艦艇が増えたときの負荷は測っていません。

### 設計との差

- 対戦相手の NPC が経路へ戻るまでの 30 秒は、実装では「最後の探知から」数えます。設計の文言を合わせる予定です。
- 等深線の間隔は 50 m（5 本ごと）が正です。古いテストのコメントは後で直します。
- 未使用のコード（`grain_strength`、`SonarAudio`）は、残りの指摘として扱います。

## デプロイ

1. `npm run build:wasm` で wasm を作る
2. 環境を選んでビルドする。環境は `--mode` で選び、`stg` か `prod` のどちらかを指定する（環境変数は読まない）

   ```sh
   npm run build -- --mode stg    # dist/ と build/deploy/stg/ を作る
   npm run build -- --mode prod   # dist/ と build/deploy/prod/ を作る
   ```

3. `build/deploy/<環境>/` に、応答ヘッダーの `_headers`、`transform-rules`、`config.json`、`404.html` が出る。値は `deploy/env/<環境>.json`（`pageOrigin`、`assetOrigin`）から作る。応答ヘッダーの一式の元は `deploy/response-headers.json` にある
4. `dist/` は環境に依らず 1 つで、その中の `config.json` は空の設定（`{}`）。配置の工程で `build/deploy/<環境>/config.json` を置く
5. `dist/` と配置の物を、静的ファイルとして配信する

`--mode` を付けない `npm run build` は `dist/` だけを作り、配置の物は作りません。開発サーバー（`npm run dev`）と `npm run preview` も、同じ応答ヘッダーを付けます。

ビルドに埋め込む設定（`VITE_` で始まる環境変数）に、トークンなどの秘密情報を入れないでください。
