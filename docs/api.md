# API 仕様（ブラウザ側とコアの境界）

このゲームに HTTP の API は無い。ブラウザ側（`web/`）と Rust のコア（`src/`、wasm）の間の境界だけがある。この文書がメッセージの形の正典であり、ブラウザ側とコアのテストは `tests/fixtures/bridge/` の JSON を読む。設計の理由と判定の規則は `docs/detailed-design/bridge.md` に残す。

## 0. 共通

| 項目 | 内容 |
| --- | --- |
| 認証 | なし。同じブラウザのページ内で動くため、認証の対象になる境界が無い |
| 符号化 | JSON（UTF-8）。1 メッセージが 1 つのオブジェクト |
| 下令の判別子 | `kind`（ブラウザ → コア） |
| 通知の判別子 | `type`（コア → ブラウザ） |
| 名前 | フィールドは lowerCamelCase。`kind`・`type`・列挙値は snake_case |
| 単位 | 角度は度（北 = 0、時計回り）、深度・距離は m、速力は kt、時間は秒。単位はフィールド名に入れない |
| 無い値 | 省略せず `null` を置く。0 や空文字で「なし」を表さない |
| 戻り値 | 下令に戻り値は無い。結果は通知（主に NTF-04）で伝える |
| 未知のフィールド | 受け側は無視する |
| 下令のサイズ上限 | 1 件 1024 バイトまで。超えたものは `unknown_kind` で拒否する |
| 下令のキュー | 64 件まで。超えた分は捨てる（ブラウザ側が暴走しても、コアが止まらないようにするため） |

### 0.1 wasm の入口

| 関数 | 引数 | 戻り値 | 意味 |
| --- | --- | --- | --- |
| `start()` | なし | なし | コアを起動する。`window.__sfBridge.onEvent` を定義してから 1 回だけ呼ぶ |
| `send_command(json)` | 下令の JSON 文字列 1 つ | なし | 下令をキューに積む |

`send_command` の 2 引数版（`send_command(kind, value)`）は廃止した（フェーズ 1 の仕様。`docs/bridge-protocol.md` を参照）。

### 0.2 通知の受け口

コアは `window.__sfBridge.onEvent(json: string)` を、通知 1 つにつき 1 回呼ぶ。未定義、または例外を投げたときは、その通知を捨てて続ける。通知は出た順に届く。

### 0.3 送り方の例（ブラウザ側）

```js
window.__sfBridge = { onEvent: (json) => handle(JSON.parse(json)) };
await start();
send_command(JSON.stringify({ kind: "heading", value: 130 }));
```

## 1. 下令（ブラウザ側 → コア）

判定の順は、種類 → 数値 → CMD-16 の拒否 → 任務の状態 → 範囲の丸め → 要求として渡す、である。途中で拒否したら、以後は見ない。

### 1.1 エラー（下令の拒否）

| 条件 | 理由（`reason`） | 報告の `kind`（NTF-04） | 報告の本文 |
| --- | --- | --- | --- |
| `kind` が分からない、JSON が読めない、サイズ超過、列挙値が一覧に無い（DE-01） | `unknown_kind` | `rejected_unknown_kind` | 復唱できません。命令の種類が分かりません |
| 値が無い・数値でない・`null`・有限でない・整数が要る所で整数でない（DE-02） | `not_finite` | `rejected_not_finite` | 復唱できません。数値が正しくありません |
| CMD-16 で `fault: "all_blank"`（DE-03） | `input_blank` | `rejected_input_blank` | 復唱できません。針路・深度・速力が空欄です |
| CMD-16 で `fault: "not_numeric"`（DE-03） | `input_not_numeric` | `rejected_input_not_numeric` | 復唱できません。（項目）の数値が正しくありません |
| 任務の状態で受け付けない（DE-14、2.5 の表） | `mission_state_mismatch` | `rejected_mission_state` | 復唱できません。いまは下令を受け付けられません |

範囲外の値（CMD-01〜03）は拒否せず、範囲に合わせて受け付ける（DE-04）。報告は調整の種類ごとに 3 つあり、どれも NTF-04 で出る。

| 下令 | 範囲外のときの処理 | 報告の `kind`（NTF-04） |
| --- | --- | --- |
| CMD-01 `heading` | 0 以上 360 未満に折り返す | `heading_adjusted`（「範囲外のため折り返しました」） |
| CMD-02 `depth` | 0〜600 m の端に丸める | `depth_adjusted`（「範囲外のため、深度 {値} に調整して受け付けました」） |
| CMD-03 `speed` | −5〜30 kt の端に丸める | `speed_adjusted`（「範囲外のため、速力 {値} ノットに調整して受け付けました」） |

報告の値は丸めた後の値になる。範囲内の下令は、従来どおり `ack_heading`・`ack_depth_*`・`ack_speed` を出す。

下令は拒否せず、受け付けたうえで艦の制御が制限する場合がある（判定したコンポーネントが出来事にし、報告にする。ブラウザ側の画面は、受け付けられる状態のボタンしか出さないので、普通の操作では出ない）。

| 条件 | 判定 | 結果 | 報告 |
| --- | --- | --- | --- |
| 静粛航行の間の 5 kt を超える速力（DE-05） | 艦の制御 | 速力は 5 kt に制限される。下令は受け付けたまま | `speed_capped`（「静粛航行中のため、速力は {上限} ノットに制限します」） |
| 海底より深い・氷盤より浅い目標深度（DE-06） | 艦の制御 | 深度は手前で留まる。下令は受け付けたまま | `depth_limited`（「深度 {要求値} には達せません。深度 {留めた値} に留めます」） |
| 魚雷の目標が無い・探知中でない（DE-07） | 武器 | `torpedo_no_target` / `torpedo_target_not_detected` |
| 魚雷・デコイの残りが無い（DE-08、DE-09） | 武器 | `torpedo_empty` / `decoy_empty` |
| 放送できない、届く範囲に敵艦がいない（DE-10、DE-11） | 放送 | `broadcast_unavailable` / `broadcast_no_enemy` |
| 知らない海域の ID、任務の状態に合わない操作（DE-12、DE-13） | 任務 | 報告は出さない。状態は変えない |

### 1.2 任務の状態ごとの受付

| 下令 | 任務なし | 進行中 | 一時停止 | 終了 |
| --- | --- | --- | --- | --- |
| CMD-01〜10、CMD-16 | 拒否 | 受付 | 拒否 | 拒否 |
| CMD-11〜15 | 判定へ通す | 判定へ通す | 判定へ通す | 判定へ通す |
| CMD-17 | 受付 | 受付 | 受付 | 受付 |

### 1.3 下令の一覧

| ID | `kind` | フィールド | 制約 |
| --- | --- | --- | --- |
| CMD-01 | `heading` | `value`: 数値（目標針路） | 0 以上 360 未満に折り返す（−10 は 350、360 は 0） |
| CMD-02 | `depth` | `value`: 数値（目標深度） | 0〜600 m に丸める |
| CMD-03 | `speed` | `value`: 数値（目標速力） | −5〜30 kt に丸める |
| CMD-04 | `adjust` | `item`: `heading` / `depth` / `speed`、`direction`: `increase` / `decrease` | 増減の幅は針路 10°、深度 25 m、速力 5 kt。コアが持つ目標値から増減する |
| CMD-05 | `silent` | `enabled`: 真偽値 | 静粛航行の開始・解除。すでにその状態なら何もしない |
| CMD-06 | `ping` | なし | アクティブソナーを 1 回発信する。ほかのフィールドは無視する |
| CMD-07 | `designate_target` | `targetId`: 1 以上の整数 | 0・`null`・整数でない値は `not_finite`。探知中かは武器が判定する |
| CMD-08 | `fire_torpedo` | なし | 自艦の魚雷を発射する |
| CMD-09 | `deploy_decoy` | なし | デコイを展開する |
| CMD-10 | `start_broadcast` | なし | UQC で放送を始める |
| CMD-11 | `sortie` | `areaId`: 文字列（`tokyo-sagami` / `okinawa` / `arctic-bering`） | 知らない ID は拒否（DE-12）。報告は出さない |
| CMD-12 | `retry` | なし | 再挑戦する |
| CMD-13 | `return_to_selection` | なし | 海域の選択へ戻る |
| CMD-14 | `pause` | `trigger`: `requested` / `tab_hidden` | 一時停止する |
| CMD-15 | `resume` | なし | 再開する |
| CMD-16 | `input_fault` | `fault`: `all_blank` / `not_numeric`、`items`: `heading` / `depth` / `speed` の配列 | コアが拒否して報告を出す。`not_numeric` は `items` が 1 つ以上要る |
| CMD-17 | `broadcast_asset` | `available`: 真偽値 | 放送に使う曲が使えるかを設定する。どの状態でも受け付ける |

### 1.4 下令ごとのリクエストとレスポンス

受付時の報告は NTF-04（`crew`）、状態の変化は NTF-07 などで伝える。報告の本文は任務の状態や値で変わるので、例は代表的なものを示す。

| ID | リクエスト例 | 受付時に続けて出る通知（例） |
| --- | --- | --- |
| CMD-01 | `{ "kind": "heading", "value": 130 }` | `{ "type": "crew", "role": "helm", "kind": "ack_heading", "text": "面舵、針路 130 ヨーソロー", "elapsedSeconds": 95.4 }` |
| CMD-02 | `{ "kind": "depth", "value": 100 }` | `{ "type": "crew", "role": "helm", "kind": "ack_depth_dive", "text": "深度 100 まで潜航します", "elapsedSeconds": 96.0 }` |
| CMD-03 | `{ "kind": "speed", "value": 15 }` | `{ "type": "crew", "role": "helm", "kind": "ack_speed", "text": "速力 15 ノット、ヨーソロー", "elapsedSeconds": 97.2 }` |
| CMD-04 | `{ "kind": "adjust", "item": "depth", "direction": "increase" }` | 深度を増すとき `ack_depth_dive`、減らすとき `ack_depth_rise`（例: `{ "type": "crew", "role": "helm", "kind": "ack_depth_rise", "text": "深度 75 まで浮上します", "elapsedSeconds": 98.1 }`） |
| CMD-05 | `{ "kind": "silent", "enabled": true }` | `{ "type": "mode", "mode": "silent" }` と `{ "type": "crew", "role": "xo", "kind": "ack_silent_on", "text": "静粛航行に移行します", "elapsedSeconds": 99.0 }`。すでに静粛航行なら何も出ない |
| CMD-06 | `{ "kind": "ping" }` | `{ "type": "ping", "phase": "sent" }` と `{ "type": "crew", "role": "sonar", "kind": "ack_ping", "text": "ピン打ちます", "elapsedSeconds": 101.3 }` |
| CMD-07 | `{ "kind": "designate_target", "targetId": 12 }` | `{ "type": "crew", "role": "weapons", "kind": "ack_target_designated", "text": "目標 12、指定しました", "elapsedSeconds": 103.0 }`。以後の NTF-06 の `designated` が `true` になる |
| CMD-08 | `{ "kind": "fire_torpedo" }` | `{ "type": "weapon_event", "event": "torpedo_launched" }` と `{ "type": "crew", "role": "weapons", "kind": "ack_torpedo_fire", "text": "魚雷、発射します", "elapsedSeconds": 110.5 }` |
| CMD-09 | `{ "kind": "deploy_decoy" }` | `{ "type": "weapon_event", "event": "decoy_deployed" }` と `{ "type": "crew", "role": "weapons", "kind": "ack_decoy", "text": "デコイ、放出します", "elapsedSeconds": 120.0 }` |
| CMD-10 | `{ "kind": "start_broadcast" }` | `{ "type": "broadcast", "state": "started" }` と `{ "type": "crew", "role": "xo", "kind": "ack_broadcast", "text": "UQC で放送を始めます", "elapsedSeconds": 130.2 }` |
| CMD-11 | `{ "kind": "sortie", "areaId": "okinawa" }` | `{ "type": "mission_state", "state": "in_progress", "areaId": "okinawa", "trigger": "sortie", "elapsedSeconds": 0.0 }` |
| CMD-12 | `{ "kind": "retry" }` | `{ "type": "mission_state", "state": "in_progress", "areaId": "okinawa", "trigger": "retry", "elapsedSeconds": 0.0 }` |
| CMD-13 | `{ "kind": "return_to_selection" }` | `{ "type": "mission_state", "state": null, "areaId": null, "trigger": "return_to_selection", "elapsedSeconds": 0.0 }` |
| CMD-14 | `{ "kind": "pause", "trigger": "requested" }` | `{ "type": "mission_state", "state": "paused", "areaId": "okinawa", "trigger": "pause_requested", "elapsedSeconds": 215.6 }`。`tab_hidden` のときは `trigger` が `pause_tab_hidden` になる |
| CMD-15 | `{ "kind": "resume" }` | `{ "type": "mission_state", "state": "in_progress", "areaId": "okinawa", "trigger": "resume", "elapsedSeconds": 215.6 }` |
| CMD-16 | `{ "kind": "input_fault", "fault": "not_numeric", "items": ["depth"] }` | `{ "type": "crew", "role": "helm", "kind": "rejected_input_not_numeric", "text": "復唱できません。深度の数値が正しくありません", "elapsedSeconds": 140.0 }` |
| CMD-17 | `{ "kind": "broadcast_asset", "available": false }` | 直接の通知は定めていない。放送できないときは、次の CMD-10 の結果（`broadcast_unavailable`）で確かめる |

### 1.5 下令の例（拒否）

```jsonc
{ "kind": "heading", "value": null }                       // → rejected_not_finite
{ "kind": "depth", "value": "5" }                          // → rejected_not_finite
{ "kind": "teleport" }                                     // → rejected_unknown_kind
{ "kind": "input_fault", "fault": "all_blank" }            // → rejected_input_blank
{ "kind": "fire_torpedo" }                                 // 目標が無いとき → torpedo_no_target
```

## 2. 通知（コア → ブラウザ側）

通知の順序は、コアが出した順を保つ。同じフレームで複数出るときは、出来事の順に並べる。

| ID | `type` | フィールド | 出るタイミング |
| --- | --- | --- | --- |
| NTF-01 | `ready` | `protocolVersion`（整数。現在 2）、`limits`、`areas` | 起動後の最初のフレームで 1 回 |
| NTF-02 | `telemetry` | `heading`、`depth`、`speed`、`pitch`、`targetHeading`、`targetDepth`、`targetSpeed`、`noise`（0〜1）、`position` | 任務の進行中・一時停止の間、0.1 秒ごと |
| NTF-03 | `mode` | `mode`: `normal` / `silent` | 航行モードが変わったとき、任務が進行中になったとき |
| NTF-04 | `crew` | `role`、`kind`、`text`、`elapsedSeconds` | 報告のたび |
| NTF-05 | `ping` | `phase`: `sent` / `echo` | 発信の瞬間、反響が戻ったとき |
| NTF-06 | `tactical` | `contacts`、`torpedoStock`、`decoyStock` | 0.5 秒ごと、および一覧・指定・残りが変わったとき |
| NTF-07 | `mission_state` | `state`、`areaId`、`trigger`、`elapsedSeconds` | 任務の状態が変わったとき |
| NTF-08 | `mission_result` | `outcome`、`elapsedSeconds`、`tacticsUsed`、`failureCause` | 任務が終わったとき（同じフレームの NTF-07 より先） |
| NTF-09 | `situation` | `level`: `calm` / `detected` / `engaged` | 変わったとき |
| NTF-10 | `weapon_event` | `event`: `torpedo_launched` / `decoy_deployed` / `torpedo_hit` / `own_ship_hit` | 起きたとき |
| NTF-11 | `broadcast` | `state`: `started` / `ended` / `morale_collapse_started` | 変わったとき |

フィールドの型と制約:

- `limits`: `{ "heading": { "min": 0, "max": 360 }, "depth": { "min": 0, "max": 600 }, "speed": { "min": -5, "max": 30 } }`
- `areas[]`: `{ id, name, objective, goal }`。`goal` は `crossing_line`（`from`、`to`）、`encirclement_exit` または `surfacing_point`（`center`、`radiusM`）のどれか
- `position`（NTF-02）: 海域の中心を原点にした東・北の m。`{ "eastM": -350, "northM": 640 }`
- `contacts[]`（NTF-06）: `id`（整数）、`bearing`（度）、`classification`（`unidentified` / `submarine` / `surface_ship` / `merchant_ship` / `iceberg`）、`estimate`（`{ position, course, speed }`。推定が無い項目は `null`）、`designated`（真偽値）。`estimate.position` は自艦からの相対位置
- `state`（NTF-07）: `in_progress` / `paused` / `ended` / `null`（任務が無いとき）
- `trigger`（NTF-07）: `sortie` / `retry` / `pause_requested` / `pause_tab_hidden` / `resume` / `achieved` / `ship_lost` / `return_to_selection`
- `failureCause`（NTF-08）: `enemy_torpedo` / `enemy_collision` / `seabed_collision` / `null`（成功のとき）
- `tacticsUsed`（NTF-08）: `silent_running`、`thermocline`、`baffle`、`acoustic_camouflage`、`decoy`、`backside_illumination`、`uqc_broadcast` の重複しない配列

### 2.1 通知の例

```jsonc
{ "type": "ready", "protocolVersion": 2,
  "limits": { "heading": { "min": 0, "max": 360 }, "depth": { "min": 0, "max": 600 }, "speed": { "min": -5, "max": 30 } },
  "areas": [ { "id": "tokyo-sagami", "name": "…", "objective": "…", "goal": { "kind": "crossing_line", "from": { "eastM": -2000, "northM": 1800 }, "to": { "eastM": 2000, "northM": 1800 } } } ] }

{ "type": "telemetry", "heading": 123.4, "depth": 87.0, "speed": 12.3, "pitch": -3.2,
  "targetHeading": 130, "targetDepth": 100, "targetSpeed": 15, "noise": 0.42,
  "position": { "eastM": -350, "northM": 640 } }

{ "type": "tactical", "contacts": [
    { "id": 12, "bearing": 45.0, "classification": "merchant_ship",
      "estimate": { "position": { "eastM": 800, "northM": 1200 }, "course": null, "speed": null },
      "designated": false } ],
  "torpedoStock": 4, "decoyStock": 3 }

{ "type": "mission_result", "outcome": "failure", "elapsedSeconds": 412.5, "tacticsUsed": ["silent_running", "decoy"], "failureCause": "enemy_torpedo" }
{ "type": "mission_result", "outcome": "success", "elapsedSeconds": 380.0, "tacticsUsed": ["silent_running"], "failureCause": null }
```

## 3. 静的に配るファイル

HTTP の API ではないが、ブラウザが起動時に取りに行く。

| パス | 内容 | 例 |
| --- | --- | --- |
| `/config.json` | 素材の取得先。キーは `assetOrigin` だけ（トークンを入れない） | `{ "assetOrigin": "http://localhost:5173" }` |
| `/asset-manifest.json` | 素材の一覧（名前・SHA-256・バイト数）。`npm run build:manifest` で作る | `{ "sfx-ping.wav": { "hash": "b4ad…", "bytes": 479276 } }` |

`/config.json` が読めないときは、素材を使えないものとして扱い、代替の BGM にする。

### 3.1 素材の上限

ブラウザが取得した素材は、種類ごとの上限を超えると使わない（代替の扱い）。上限の値は `web/audio/assets.ts` に置く。測るまでの仮の値。

| 種類 | バイト数の上限 | 構造の上限 |
| --- | --- | --- |
| 音源（`orchestra.sf2`） | 256 MiB | サンプルの数 4096 以下 |
| BGM の MIDI（`bgm.mid`） | 4 MiB | トラック数 64 以下、イベント数 500000 以下 |
| 曲名の一覧（`playlist.json`） | 64 KiB | 曲名は 32 件以下 |
| 効果音（`sfx-*.wav`） | 4 MiB | 長さ 30 秒以下 |
| 報告の音声（`voice-*.wav`） | 4 MiB | 長さ 30 秒以下 |
| 放送の曲（`broadcast.wav`） | 64 MiB | 長さ 300 秒（5 分）以下 |

WAV は 44100 Hz か 48000 Hz のときだけ使う。チャンクは 16 個まで。MIDI はイベント数を、MThd から MTrk を 1 回だけ走査して数える。

## 4. ブラウザ側の表示と音

### 4.1 下令欄（HUD）

| 項目 | 振る舞い |
| --- | --- |
| 範囲の表示 | 針路・深度・速力の欄の横に、NTF-01 の範囲を書く。針路は上限を含まないので「以上・未満」で書く。範囲の判定はコアが行い、ブラウザ側は範囲を持たない |
| 調整の知らせ | 範囲外で丸めた・折り返した下令の報告（`heading_adjusted`・`depth_adjusted`・`speed_adjusted`）を、その欄の近くの「調整の欄」に写す。欄を編集したとき、または任務が終了したとき、または任務が無くなったときに消す。一時停止と再開では消さない |
| 形式の不備 | 数値でない欄は、範囲の表示と並べて示す。範囲外の欄は、値が受け付けられているため不備にしない |
| 操作説明の表 | 画面に、下令の種類ごとに、日本語の名前・キー・対応するボタンを表で出す（例: 「針路を減らす」「A」、「アクティブソナーの発信」「Space」「ピン」）。キーは入力欄にフォーカスがあるあいだは反応しない |
| フォーカスの戻り先 | 確認のダイアログを閉じたとき、任務が進行中なら HUD の根（`hud-root`）へ、一時停止中などは押した元のボタンへ戻す |

### 4.2 一時停止中の音

| 部品 | 一時停止（NTF-07 の `paused`）のとき |
| --- | --- |
| スクリュー音・クルーの声・放送の曲 | 音の源を止め、止めた位置を覚える。再開（`in_progress`）で続きから鳴らす |
| 効果音（単発） | 一時停止中に届いたものは捨てる。再開後に古い音を流さないため |
| 報告の声（待ち行列） | 一時停止中に届いた報告は捨てる。任務の終了では、取得中の報告も一時停止にかかわらず捨てる |

`AudioContext` は止めない（止めると、再開のときに音の準備が要るため）。

## 5. 既知の制約

- 下令のキュー（64 件・1 件 1024 バイト）の強制はコア側だけで、ブラウザ側の定数は表示用です。連打が重なったとき、どの下令が捨てられるかは確かめていません。
- 通知を読めないとき、ブラウザ側は捨てて件数だけ数えます。利用者には知らせないため、形がずれると表示が止まって見えます。
- 制約の全体と残りの指摘は README.md の「既知の制約」を参照します。

## 6. 設計との対応

- 2 章・3 章の正典は `tests/fixtures/bridge/commands/`（CMD）と `tests/fixtures/bridge/notifications/`（NTF）の JSON
- 設計の番号（CMD-01 など）と詳細は `docs/detailed-design/bridge.md` を参照する
