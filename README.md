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

## 効果音と素材

- 効果音は `assets/audio/` の WAV を使います。出典とライセンスは [assets/CREDITS.md](assets/CREDITS.md) にあります（すべて OpenGameArt.org の CC0）。
- BGM は `assets/audio/orchestra.sf2` と `assets/audio/bgm.mid`（または曲名を並べた `assets/audio/playlist.json`）を置くと、spessasynth_lib で演奏します。置かないときは弦のドローンが代わりに鳴ります。
- 放送の曲と、艦内の報告の音声（`broadcast.wav`、`voice-*.wav`）は、まだ `assets/audio/` に入っていません。素材が無い音は代替の扱いになり、ゲームは止まりません。
- 素材の取得先は `assets/config.json` の `assetOrigin` で決まります。この値は開発用の `http://localhost:5173` です。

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

## デプロイ

1. `npm run build:wasm` で wasm を作る
2. `npm run build` で `dist/` を作る（素材の一覧の作成と Vite のビルドを行う）
3. `dist/` を静的ファイルとして配信する。`/config.json` と `/asset-manifest.json` も配信物に含まれる

`/config.json` の `assetOrigin` は、配信先に合わせて書き換えます。ビルドに埋め込む設定（`VITE_` で始まる環境変数）に、トークンなどの秘密情報を入れないでください。
