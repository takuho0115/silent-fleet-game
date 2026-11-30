# 詳細設計: web-audio-music（C-26 音の基盤、C-27 BGM）

基本設計（`docs/basic-design.md` 2.6、2.7、3 章、4 章）の境界の内側だけを詳細化する。
ブリッジのフィールド名と JSON の形は `bridge` が決める。ここでは通知を 2.7 の ID と項目の名前（航行モード、戦況の区分、任務の状態）で参照する。

## 1. 担当グループの概要

| コンポーネント | 責務 | 置き場所 |
|---|---|---|
| C-26 音の基盤 | プレイヤーの操作を契機に音の出力を開始し、素材を配信元から取得して中身を確かめ、出力をまとめる | `web/audio/engine.ts`、`web/audio/assets.ts` |
| C-27 BGM | SoundFont と MIDI から BGM を合成して鳴らし、航行モードと戦況の区分で変える。素材が無いときは代替の音にする | `web/audio/orchestra.ts`、`web/logic/mixer.ts` |

| FR / AC | 内容 | 担当 |
|---|---|---|
| FR-002 AC-004 | 「発令所に入る」までは音を鳴らさず待つ | C-26（開始の前は `AudioContext` を作らない） |
| FR-002 AC-005 | 押したとき BGM とスクリュー音の再生を始める | C-26（開始）、C-27（BGM） |
| FR-002 AC-006 | SoundFont を取得できない・中身が違う場合は弦の持続音 | C-26（取得と検証）、C-27（代替） |
| FR-002 AC-007 | MIDI が 1 曲も無い場合は SoundFont の弦の持続和音 | C-27 |
| FR-002 AC-008 | 再生を開始できない場合は状況欄に出し音なしで続ける | C-26（障害の通知） |
| FR-002 AC-081 | 読み込みが時間内に終わらない・メモリ不足は弦の持続音 | C-27（時間の管理）、C-26（取得） |
| FR-033 AC-076 | BGM は MIDI と SoundFont からプレイ中に合成する | C-27 |
| FR-033 AC-077 | 静粛航行で約 600 Hz の低域通過と音量低下 | C-27（`mixer.ts`） |
| FR-033 AC-078 | 戦況の区分ごとに編成と音量を切り替える | C-27（`mixer.ts`） |
| FR-010、FR-034（取得の窓口のみ） | 素材の取得と出力先の提供 | C-26（利用は C-28〜C-30 の詳細設計） |

## 2. API 設計

このシステムに HTTP の API は無い。ここでは、担当コンポーネントが受ける通知と送る下令を書く。

### 2.1 ブリッジとの入出力

| 方向 | メッセージ | C-27 / C-26 での使い方 |
|---|---|---|
| 受ける | NTF-03 航行モードの変化（通常航行 / 静粛航行） | C-27 が AC-077 の目標値を適用する |
| 受ける | NTF-09 戦況の区分の変化（平常 / 被探知 / 交戦） | C-27 が AC-078 の目標値を適用する |
| 受ける | NTF-07 任務の状態の変化（進行中・一時停止・終了の 3 状態、海域の ID、契機、その時点の所要時間）。「任務が無い」は状態ではなく任務の有無（0 件か 1 件）で表す（概念モデル E-06）。通知上の綴り（`standby` を残すか）は `bridge` が決め、C-27 はそれに合わせる | C-27 が受けるが、BGM は変えない。一時停止中も BGM は変えない（basic-design U-14、確定。タブが隠れて一時停止になった間も同じ）。任務の終了後と任務なしも、現行どおり変えない（U-WM-03） |
| 送る | なし（CMD は送らない） | C-26・C-27 は下令を持たない |

購読は C-31 が配線する（C-20 の種類ごとの購読を使う）。購読の解除は無い（ページの寿命と同じ）。

各通知の処理の規則:

| 通知 | 内容が不正・未知の場合 | 理由 |
|---|---|---|
| NTF-03、NTF-09、NTF-07 | C-20 が形を検証して捨てる（SE-09）。C-27 に届くのは型付きの値だけ。未知の列挙値が来た場合、C-27 は直前の設定を保つ | W2 のコンポーネントは例外を外へ投げない（3.3） |
| 音の開始前に届いた通知 | 最新の値だけを保持し、開始後に適用する（プロトタイプの `pendingMode` と同じ） | 通知はコアの起動後、プレイヤーが入室する前に届きうる |

C-27 が受け持つドメインエラーは無い。BGM に関する失敗はすべてシステムエラー（3.3）である。

## 3. 内部インターフェイス詳細

### 3.1 値の型と制約

tech-spec「型の制約チェック」に従い、引数・戻り値・フィールドは次の名前の型で書く。型定義の置き場所は `web/logic/` 配下の型定義ディレクトリで、tech-spec の検査対象に追加する（U-WM-05）。

| 型 | 制約 | 出典 |
|---|---|---|
| `NavMode` | 列挙: `normal` / `silent`（NTF-03 の値） | basic-design 2.7、プロトタイプ `web/logic/events.ts` |
| `SituationClass` | 列挙: `calm`（平常）/ `detected`（被探知）/ `combat`（交戦）。NTF-09 の値を C-20 が型付けしたもの。名前は `web-shell` の型名に合わせて直す | requirements FR-033 |
| `LinearGain` | 有限の実数、0 以上 1.5 以下 | 本書 3.3 の表。上限は出力の飽和を避ける |
| `CutoffHz` | 有限の実数、20 以上 20000 以下 | AC-077（600 Hz）、プロトタイプ（18000 Hz） |
| `TimeConstantSec` | 有限の実数、0 より大きく 5 以下 | プロトタイプ（0.6、0.8） |
| `LoadTimeoutMs` | 正の整数 | 本書 3.4。値は U-WM-01 |
| `AssetName` | 成果物に含まれる素材の名前の一覧にある、決めた形の名前だけ（`/`・`..`・`:` を含まない）。素材の中身から読んだ文字列（曲名の一覧）は、この型の検査を通ったものだけ使う | basic-design 2.6 C-26、threat-model SR-025 |
| `AssetOrigin` | `/config.json` が指す取得先。HTTPS のオリジン 1 つ（パス・クエリ・認証情報を含まない）。ローカルでは、ページと同じオリジンに限り `http` でもよい（3.2）。C-26 の内部だけで持ち、外へ出さない | basic-design 2.6 C-26、RL-10、threat-model SR-027 |
| `MagicBytes` | 1 文字以上の ASCII 文字列 | プロトタイプ `startsWithAscii` |
| `AssetKind` | 列挙: `soundfont` / `midi` / `playlist` / `sfx` / `voice` / `broadcast`（概念モデル E-21 音声素材の種別: SoundFont・MIDI・曲名の一覧・効果音・クルーの音声・放送する曲に対応）。取得できたか否かは E-21 の状態で、`AssetResult.usable` が表す。素材はプレイセッションに属する（REL-05） | 概念モデル E-21 |
| `AudioFailure` | 列挙: `start_failed`（SE-03）/ `soundfont_unavailable`（SE-04）/ `midi_unavailable`（SE-05）/ `config_unavailable`（SE-13）。C-28 以降の障害の種別は `web-audio-cues` が足す | basic-design 3.3、EV-11 |
| `BgmKind` | 列挙: `orchestra`（SoundFont と MIDI）/ `strings_chord`（SoundFont の弦の和音）/ `fallback_drone`（代替の持続音） | AC-006、AC-007 |
| `AudioOutcome` | 列挙: `orchestra` / `fallback` / `silent`。EV-01 の属性「音の開始の結果（オーケストラ / 代替 / 音なし）」に対応。`orchestra` は `BgmKind` が `orchestra`、`fallback` は `strings_chord` と `fallback_drone` | basic-design 5.2 |

生成関数は、範囲外の入力に対して例外を投げず、値を範囲の端に丸めるか、失敗を表す戻り値（`null`）を返す（`LinearGain`、`CutoffHz` は丸める。`AssetUrl` は `null`）。

### 3.2 C-26 音の基盤

| 呼び出し | 引数 | 戻り値 | 契約 |
|---|---|---|---|
| `start()` | なし | `Promise<AudioOutcome>` | プレイヤーの操作（「発令所に入る」）の呼び出しの中で 1 回だけ呼ぶ。2 回目以降は最初の結果を返す。`AudioContext` の生成と再開、マスターのゲイン、C-27 の生成と開始を行う。呼ぶまで何も鳴らさない（AC-004） |
| `output` | なし（読み取り） | `AudioNode` または `null` | 出力先。`start()` の前は `null`。C-27〜C-30 は出力先にだけ接続する |
| `context` | なし（読み取り） | `AudioContext` または `null` | C-27〜C-30 が時刻を読むために使う。`start()` の前は `null` |
| `fetchAsset(kind, name, magic)` | `AssetKind`、`AssetName`、`MagicBytes` | `Promise<AssetResult>` | 「取得先 + 素材の名前」で URL を組み立てて取得し、先頭バイトで中身を確かめる。呼ぶ側は URL を渡さない。`AssetResult` は `{ usable: true, kind, bytes }` または `{ usable: false, kind }`。例外を投げない |
| `onFailure(listener)` | `(failure: AudioFailure) => void` | 購読の解除関数 | C-31 が C-23 の障害の表示へつなぐ（3.3）。種別だけを渡し、例外の文言・URL・パスを渡さない |
| `started` | なし（読み取り） | 真偽 | 開始済みか |

`start()` の失敗と結果:

| 状況 | 結果 | 対応する SE |
|---|---|---|
| `AudioContext` を作れない、再開できない | `silent`。`onFailure(start_failed)` を 1 回呼ぶ。以後の音の呼び出しは何もしない | SE-03（状況欄「オーディオを開始できません」。AC-008） |
| C-27 が `orchestra` で始まった | `orchestra` | なし |
| C-27 が代替で始まった | `fallback`。`onFailure` に該当の種別（`soundfont_unavailable` か `midi_unavailable`）を渡す | SE-04、SE-05 |

`fetchAsset` の失敗:

| 状況 | 結果 |
|---|---|
| ステータスが成功以外、ネットワーク失敗、取得先が配信元でない | `usable: false` |
| 先頭バイトが `magic` と合わない（開発サーバーが無いパスに index.html を返す場合を含む） | `usable: false` |
| 読み込みの途中で中断された | `usable: false` |

SoundFont は先頭 `RIFF`、MIDI は先頭 `MThd` で確かめる（プロトタイプと同じ）。`RIFF` は WAV など別の形式とも一致するため、それ以上の検証（SoundFont の登録に失敗した場合）は C-27 が受け、SE-04 として扱う。
取得先の決め方（`/config.json`。SE-13）:

- `/config.json` を読むのは C-26 だけである。C-27〜C-31 は読まず、素材の名前だけを渡す
- 最初の素材を取得する前に 1 回だけ読み、値はセッションの間だけ持つ（保存しない）
- 取得先が `AssetOrigin` の形（HTTPS のオリジン 1 つ。ポート・パス・クエリ・認証情報なし）かを確かめる。ほかの項目があっても使わない
- ローカルでの開発・確認（Design 章の章末ゲートで確定）: 当面はローカルで開発・確認する。音声素材もページと同じオリジン（開発サーバー）から読み、`/config.json` の取得先は同じオリジンにする。取得先が「ページと同じオリジン」のときは、下の照合を通さずに使ってよい（同一オリジンは CSP の `'self'` が既に許す範囲で、新しい通信先を増やさないため）。このときだけ、取得先のスキームが `http` でもよい（ローカルの開発サーバー）。release の配信物に開発用の分岐は入れない（RL-11）。同じオリジンかは、取得先のオリジンとページのオリジンの完全一致で見る。Cloudflare を使う stg・prod の構成は、設計として下に残し、構築は後回しにする（`docs/infra.md`）
- 許可する取得先との照合（basic-design U-24、`docs/infra.md` 1 節の案。取得先が同じオリジンでないときだけ通す）: ページのホスト `h` から許可する取得先を計算し、`/config.json` の取得先のホストと完全一致するときだけ使う。`h` が `stg.` で始まるなら、`stg.` を除いた残りを `base` として許可先は `assets-stg.<base>`。そうでなければ `base = h` として `assets.<base>`。ドメイン名はコードに埋め込まない。一致しないときは SE-13 と同じに扱う。この照合と CSP の許可先の 2 層で止める
- 取得の資格情報: stg の素材取得は `credentials: 'include'`（Access の背後の別オリジンのため）。prod は既定のままにする（`include` を使わない）。どちらにするかは、照合で選んだ許可先が `assets-stg.` で始まるかで決める
- `/config.json` を取得できない、JSON として読めない、取得先が形に合わない（SE-13）: 素材を 1 つも取得しに行かず、すべての `fetchAsset` が `usable: false` を返す。結果として C-27 は SE-04（`fallback_drone`）になる。開発者向けの記録には種別だけを出し、`/config.json` の中身を出さない
- `AssetName` の検査に通らない名前が渡された場合は、通信せず `usable: false` を返す
- SE-13 の障害の種別 `config_unavailable` を `AudioFailure` に足す

`onFailure` は、同じ種別を 2 回通知しない（状況欄の文言が重ならないようにする）。

EV-11（`audio_fallback_used`）は、C-26 が `AudioFailure` を通知するのと同じ瞬間の定義である（属性は障害の種別だけ）。計測イベントは定義だけでコードに置かない（basic-design U-15、確定）ので、記録する関数は作らない。

代替の BGM になったことの通知（basic-design U-12、確定）: `AudioFailure` のうち `soundfont_unavailable`、`midi_unavailable`、`config_unavailable` は、C-31 が C-23 の状況欄へ小さな 1 行として知らせる（`FaultKind` の `bgm_fallback`。文言は C-23 が決める。`web-hud` 2.3）。3 つのうち複数が起きても 1 行にまとめる。`start_failed` は従来どおり「オーディオを開始できません」を出す。C-26 は種別を通知するだけで、画面の文言を持たない。

### 3.3 C-27 BGM

| 呼び出し | 引数 | 戻り値 | 契約 |
|---|---|---|---|
| `start(output, context)` | C-26 の出力先と `AudioContext` | `Promise<BgmKind>` | C-26 の `start()` から 1 回だけ呼ぶ。取得は C-26 の `fetchAsset` を使う。例外を投げない |
| `setNavMode(mode)` | `NavMode` | なし | NTF-03 を受けて呼ぶ。同じモードへの設定は何もしない（3 章の引き継ぎチェック 7） |
| `setSituation(situation)` | `SituationClass` | なし | NTF-09 を受けて呼ぶ。同じ区分への設定は何もしない |
| `kind` | なし（読み取り） | `BgmKind` | いまの BGM の種類 |

`start` より前に `setNavMode`・`setSituation` が呼ばれたら、最新の値を保持し、`start` の完了時に適用する。

一時停止中は、BGM を変えない（止めず、音量も低域通過も編成も変えない。basic-design U-14、確定）。NTF-07 を受けても、C-27 は何も切り替えない。一時停止中に NTF-03・NTF-09 が届く場合は、通常どおり保持して適用する（コアは一時停止中に戦況の区分を変えないので、実際には起きない）。

信号の経路は、プロトタイプと同じにする。

```
合成器（または代替の持続音）→ 低域通過 → [原音 + 残響] → BGM のゲイン → 出力先
```

#### 3.3.1 BGM の開始の手順と失敗

| 手順 | 失敗したとき | 結果 | SE |
|---|---|---|---|
| 1. SoundFont を `fetchAsset(soundfont, …, "RIFF")` で取得する。待つ時間は `LoadTimeoutMs`（3.4） | `usable: false`、または時間切れ | `fallback_drone` | SE-04（AC-006、AC-081） |
| 2. 合成器の処理モジュールを登録し、SoundFont を登録して準備完了を待つ（待つ時間は手順 1 と同じ期限に含める） | 登録に失敗（中身が SoundFont でない）、メモリ不足、時間切れ | `fallback_drone` | SE-04（AC-006、AC-081） |
| 3. 曲名の一覧（`playlist`）を取得する。無い・壊れている・文字列の配列でない場合は、既定の曲名 1 つを探す | 一覧の失敗は致命にしない | 既定の曲名で続ける | なし |
| 4. 曲名ごとに MIDI を `fetchAsset(midi, …, "MThd")` で取得する。曲名の個数には上限を置く（`PlaylistLength`、1 以上 32 以下） | 取得できた曲が 0 | `strings_chord` | SE-05（AC-007） |
| 5. 取得できた曲を順番に、無限に繰り返して再生する（AC-076） | 再生の開始で例外 | `fallback_drone` | SE-04 |

- 手順 1・2 のどこで失敗しても、途中まで作った合成器は破棄してから代替を始める（二重に鳴らさない）
- 曲名の一覧は素材に由来する文字列である。画面には出さない。出す場合はテキストとして挿入する（security-policy 4.3）
- 曲名は素材の中身から読んだ文字列なので、URL の組み立てにそのまま使わない。`AssetName` の検査に通った名前だけを `fetchAsset` に渡し、通らない曲名（`/`・`..` を含むなど）は取得せず飛ばす（SR-025）。URL の組み立ては C-26 だけが行う
- 手順 5 の途中で 1 曲が壊れていても、ほかの曲は続ける（合成器が拒否した曲は一覧から外す）
- 代替の持続音（`fallback_drone`）は、のこぎり波の和音を低域通過に通し、約 12 秒ごとに次の和音へゆっくり移る（プロトタイプと同じ。AC-006）
- 弦の持続和音（`strings_chord`）は、SoundFont の弦の音色を選んで和音を鳴らし続ける（AC-007）

#### 3.3.2 目標値の決め方（`mixer.ts`）

`mixer.ts` は DOM と Web Audio に触れない純粋な関数だけを持つ。BGM に適用する目標値は、航行モードと戦況の区分の 2 つから 1 か所で決める。

```
mixerTargets(mode: NavMode, situation: SituationClass) -> MixerTargets
MixerTargets = { cutoffHz: CutoffHz, gain: LinearGain, ensemble: EnsembleProfile }
```

- 音量: `gain = baseGain(mode) × situationGainFactor(situation)`（0〜1.5 に丸める）
- 低域通過: `cutoffHz = min(modeCutoff(mode), situationCutoff(situation))`
- 編成: `ensemble` は区分で決める。静粛航行でも編成は区分に従う（こもらせるのは低域通過と音量だけ）

| 航行モード | `baseGain` | `modeCutoff` | 出典 |
|---|---|---|---|
| 通常航行 | 0.8 | 18000 Hz | プロトタイプ、AC-077 |
| 静粛航行 | 0.35 | 600 Hz | AC-077 |

区分ごとの設定（要件 9.2 の 25。初期値の案。聞いて調整する。U-WM-02）:

| 区分 | `situationGainFactor` | `situationCutoff` | 編成（`EnsembleProfile`） |
|---|---|---|---|
| 平常 | 1.0 | 18000 Hz | 弦とホルンと木管を中心とした、静かな編成 |
| 被探知 | 1.0 | 18000 Hz | 平常に低弦と金管を足す |
| 交戦 | 1.15 | 18000 Hz | 打楽器と金管を含む全編成 |

- `EnsembleProfile` は、有効にする MIDI チャンネルの集合（0〜15 の整数の重複しない集合）で表す。チャンネルと楽器の対応は、MIDI の素材が決まってから確定する（U-WM-04）。素材の側の都合で対応が取れないときは、編成を変えず音量と低域通過だけを切り替える
- 区分が「交戦」と「被探知」の両方に当たるときは、コア（C-10）が交戦として通知する（requirements FR-033）。C-27 は重なりを判定しない
- 通常航行へ戻したとき、音量と低域通過を元の目標値に戻す（AC-077）
- 値は不連続に切り替えず、時定数でなめらかに動かす（`TimeConstantSec`。低域通過 0.6 秒、音量 0.8 秒、編成の切り替え 1.5 秒の初期値。プロトタイプに合わせる）。編成の切り替えは、チャンネルの音量を時定数で動かして行い、鳴っている音を途中で切らない

`mixerTargets` の約束（テストの観点）:

- 同じ入力には常に同じ出力を返す
- 通常航行・平常の出力は、プロトタイプの通常の値（音量 0.8、低域通過 18000 Hz）に等しい
- 静粛航行・平常の出力は、音量 0.35、低域通過 600 Hz に等しい（AC-077）
- 静粛航行の低域通過は、どの区分でも 600 Hz 以下である
- 出力の値は常に型の制約の範囲内にある

スクリュー音の目標値（`propellerTargets`）は C-28 の責務であり、`mixer.ts` に置かれているのはプロトタイプの都合である。置き場所の移動は `web-audio-cues` の判断とし、この文書では扱わない（U-WM-06）。

### 3.4 時間と資源

| 項目 | 規則 |
|---|---|
| 読み込みを待つ時間 | 「発令所に入る」を押してから `LoadTimeoutMs` の間（AC-081）。SoundFont の取得・登録・準備完了の全体にかかる 1 つの期限である。値は U-WM-01 |
| 待っている間 | ゲームは止めない。導入画面は閉じ、その間は BGM が鳴らない（スクリュー音は C-28 が鳴らす）。期限内に終わらなければ代替の持続音を鳴らす |
| 時間切れのあとに SoundFont が届いた場合 | 使わない（二重に鳴らさない）。取得を中断できるなら中断する |
| メモリ不足 | 登録の失敗として扱う（手順 2）。例外は C-27 の中で受け、外へ投げない |
| ブラウザが一時停止する | `AudioContext` が中断されたときは、再開できるならプレイヤーの次の操作で再開する。再開できないときは音なしで続ける |

## 4. 受け入れの観点（このグループの失敗の経路）

| ID | 状況 | 期待 |
|---|---|---|
| T-WM-01 | 「発令所に入る」の前 | `AudioContext` が作られていない。何も鳴らない（AC-004） |
| T-WM-02 | SoundFont が 404 | `fallback_drone`。`onFailure(soundfont_unavailable)` が 1 回。ゲームは続く（AC-006） |
| T-WM-03 | SoundFont のパスに HTML が返る | 先頭バイトの不一致で `usable: false`（AC-006） |
| T-WM-04 | 先頭が `RIFF` だが SoundFont でない | 登録の失敗で `fallback_drone`（AC-006） |
| T-WM-05 | SoundFont あり、MIDI が 0 曲 | `strings_chord`。`onFailure(midi_unavailable)`（AC-007） |
| T-WM-06 | 期限内に SoundFont の読み込みが終わらない | `fallback_drone`（AC-081） |
| T-WM-07 | `AudioContext` を作れない | `silent`。`onFailure(start_failed)`。以後の呼び出しは何もしない（AC-008） |
| T-WM-08 | 静粛航行へ変わる／戻る | 低域通過 600 Hz・音量 0.35／18000 Hz・0.8（AC-077） |
| T-WM-09 | 区分が変わる | 区分ごとの設定に切り替わる（AC-078） |
| T-WM-10 | 開始前に NTF-03・NTF-09 が届く | 最新の値が開始後に適用される |
| T-WM-11 | 曲名に `../x` を含む一覧 | その曲を取得しない |
| T-WM-12 | `start()` を 2 回呼ぶ | 2 回目は最初の結果を返し、合成器を二重に作らない |

## 5. 未解決事項

| # | 事項 | 区分 | 影響する箇所 |
|---|---|---|---|
| U-WM-01 | SoundFont の読み込みを待つ時間（`LoadTimeoutMs`）。配信するファイルの大きさと読み込み時間を測ってから決める（要件 9.2 の 31、8.2） | 測ってから決める | C-27、AC-081 |
| U-WM-02 | 区分ごとの音量・低域通過・編成の値（3.3.2 の表は初期値の案）。実際の素材で聞いて決める（要件 9.2 の 25） | 測ってから決める | `mixer.ts`、AC-078 |
| U-WM-03 | （解決）一時停止中の BGM は変えない（basic-design U-14、確定）。NTF-07 は受けるだけ。任務の終了後と任務なしの扱いは、現行のまま変えない | 確定 | C-27、NTF-07 |
| U-WM-04 | MIDI の素材のチャンネルと楽器の対応。素材が決まらないと編成を確定できない。合成器のライブラリ（spessasynth_lib）でチャンネルごとの音量を動かす方法は、`library-selection` と実装で確かめる | ライブラリ選定のあと | `EnsembleProfile` |
| U-WM-05 | 3.1 の値の型の置き場所。tech-spec の型定義ディレクトリに TypeScript 側を追加する | `types` の担当 | 3.1 |
| U-WM-06 | `propellerTargets` を `mixer.ts` から C-28 側へ移すか（3.3.2 末尾） | `web-audio-cues` の判断 | `mixer.ts` |
| U-WM-07 | `SituationClass` と `NavMode` の型名・値の表記は、`bridge` と `web-shell`（C-20）が決めた名前に合わせて直す | 並列の設計の確定後 | 3.1 |
| U-WM-09 | （閉じた）取得先の照合の決め方は、infra の案（3.2 の「許可する取得先との照合」）で決めた |  | C-26 |
| U-WM-10 | (a) stg で `credentials: 'include'` と CORS の組み合わせで素材を取得できるか（infra 未確定事項 9）。実装の前に stg で確かめ、できなければ同一オリジンの小さい素材へ切り替える。(b) （解決）手元の開発では、音声素材も同一オリジン（開発サーバー）から読み、`/config.json` の取得先を同じオリジンにする。取得先がページと同じオリジンのときは照合を通さない（3.2）。(a) は stg を構築するときに確かめる（Cloudflare の構築は後回し） | 確かめてから決める（a） | C-26 |
| U-WM-08 | （解決）代替の BGM になったことを、状況欄に小さな 1 行で知らせる（basic-design U-12、確定）。C-26 は種別を通知し、C-31 が `bgm_fallback` として C-23 へ渡す（3.2） | 確定 | C-26、C-23 |
