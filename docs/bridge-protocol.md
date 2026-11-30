# Rust ⇔ JS ブリッジ仕様（フェーズ1）

Rust（Bevy, wasm32）と Web 側（TypeScript）の間の契約。両者はこの文書だけを共有の前提にする。

## 1. ビルド成果物

- `scripts/build-wasm.sh` が `cargo build --release --target wasm32-unknown-unknown` と
  `wasm-bindgen --target web --out-dir web/pkg --out-name silent_fleet` を行う。
- Web 側は `import init, * as core from "../pkg/silent_fleet.js"`（`web/pkg/` からの相対）で読み込む。
- Bevy は `<canvas id="bevy-canvas">` に描画する（`Window.canvas = Some("#bevy-canvas")`、`fit_canvas_to_parent = true`）。

## 2. JS → Rust（wasm-bindgen の export）

| 関数 | 引数 | 意味 |
|---|---|---|
| `start()` | なし | Bevy App を起動する。`init()` の後に 1 回だけ呼ぶ。戻らない（Bevy のイベントループに入る）可能性があるので、呼び出しは最後に置く |
| `send_command(kind: string, value: number)` | 下表 | 発令所コマンドをキューに積む。Bevy のシステムが毎フレーム取り出す |

`kind` の値:

| kind | value | 意味 |
|---|---|---|
| `"heading"` | 0〜360（度、北=0、時計回り） | 目標針路 |
| `"depth"` | 0〜600（m、正が下） | 目標深度 |
| `"speed"` | -5〜30（ノット） | 目標速力 |
| `"silent"` | 1 = 開始 / 0 = 解除 | 静粛航行。解除するまで速力上限 5 ノット |
| `"ping"` | 無視 | アクティブソナー 1 回発信 |

不正な kind や範囲外の値は、Rust 側で範囲に丸めるか無視し、`crew` イベントで「復唱できません」と返す。

## 3. Rust → JS（イベント）

Rust は `window.__sfBridge.onEvent(json: string)` を呼ぶ（`#[wasm_bindgen(js_namespace = ["window", "__sfBridge"], js_name = onEvent)]`）。
Web 側は `start()` より前に `window.__sfBridge = { onEvent }` を定義する。未定義なら Rust 側は呼ばない（例外で止めない）。

JSON の形（`type` で判別）:

```jsonc
// 航行モードが変わったとき
{ "type": "mode", "mode": "normal" | "silent" }

// アクティブソナーを発信した瞬間
{ "type": "ping" }

// 約 5Hz で送る自艦の状態
{ "type": "telemetry",
  "heading": 123.4, "depth": 87.0, "speed": 12.3, "pitch": -3.2,
  "targetHeading": 130, "targetDepth": 100, "targetSpeed": 15,
  "noise": 0.42 }   // 0〜1 の自艦放射雑音。速力と静粛航行から算出

// クルーの無線ログ
{ "type": "crew", "role": "helm" | "sonar" | "weapons" | "xo", "text": "面舵、針路 130 ヨーソロー" }
```

## 4. Web 側の音の振る舞い（参考）

- `mode` が `silent` のとき BGM にローパス（約 600Hz）と減衰をかける。`normal` で戻す。
- `ping` でプロシージャルなソナーのピン音を鳴らす。
- `telemetry.noise` をスクリュー音の音量に使う。
