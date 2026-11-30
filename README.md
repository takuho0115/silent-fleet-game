# SILENT FLEET: YAMATO

ブラウザで動く 3D リアルタイム潜水艦タクティカル・シミュレーターです。プレイヤーは艦長として、針路・深度・速力・静粛航行・ソナー発信を下令します。

現在はフェーズ1（最小プロトタイプ）です。

## 必要なもの

- Rust（stable 1.97.1 以上）と `wasm32-unknown-unknown` ターゲット
- `wasm-bindgen-cli`（`Cargo.lock` の wasm-bindgen と同じバージョン）
- Node.js 22 以上

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm install
```

## 動かす

```sh
npm run build:wasm   # Rust を wasm にビルドして web/pkg/ に出力する
npm run dev          # 開発サーバーを起動する
```

ブラウザで開いて「発令所に入る」を押します。wasm が無いときは HUD とオーディオだけが動きます。

## 操作

- HUD の「下令」欄で、針路（0〜360°）・深度（0〜600m）・速力（-5〜30kt）を指定する
- 「静粛航行」で速力が 5 ノットまでに制限され、BGM がこもった音になる
- 「ピン」でアクティブソナーを 1 回発信する
- キーボード: A/D で針路 ±10°、W/S で速力 ±5kt、Q/E で深度 ∓/±25m、Space でピン、C で静粛航行の切り替え

## BGM

`assets/audio/orchestra.sf2` と `assets/audio/bgm.mid`（または曲名を並べた `assets/audio/playlist.json`）を置くと、spessasynth_lib で演奏します。置かなければ、弦のドローンが代わりに鳴ります。

## テストと型チェック

```sh
cargo test
cargo clippy --all-targets
npm run typecheck
npm test
```

## 構成

- `src/`: Bevy（ECS）本体。`submarine/`（艦の制御則とモデル）、`terrain/`（海底の高さ場と等深線のシェーダー）、`acoustics/`、`camera/`、`bridge/`（JS との連携）
- `web/`: HUD（`hud/`）、オーディオ（`audio/`）、エントリー（`main.ts`）
- `docs/bridge-protocol.md`: Rust と JS の間の契約
