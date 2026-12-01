# 詳細設計: bridge グループ

担当は C-12 下令の受付、C-13 クルー報告、C-14 状況の送出、C-15 wasm 境界である。
ブリッジを通るメッセージ（CMD-01〜CMD-17、NTF-01〜NTF-11）のフィールド名と JSON の形は、この文書が唯一の正である。ほかのグループは、基本設計 2.7 の番号と項目の名前で参照する。

先取りの前提: conceptual-model.md の確定を待っていない。エンティティは requirements.md 12 章（E-07 下令、E-08 無線ログ、E-09 探知した目標）を使った。確定後に表記を合わせる。

## 1. 担当グループの概要

| コンポーネント | 対応する FR |
|---|---|
| C-12 下令の受付 | FR-003、FR-004、FR-015、FR-022〜FR-024、FR-029、FR-035（すべての下令の入口） |
| C-13 クルー報告 | FR-004〜FR-006、FR-009、FR-011、FR-012、FR-015〜FR-019、FR-022〜FR-024 |
| C-14 状況の送出 | FR-008、FR-009、FR-013、FR-014、FR-028、FR-033、FR-034 |
| C-15 wasm 境界 | FR-001（コアの起動）、FR-004 ほか全下令・全通知の経路 |

HTTP の API は無い。2 章がブラウザ側 → コア、3 章がコア → ブラウザ側のメッセージである。4 章が C-12〜C-15 の間の契約、5 章がエラー、6 章が `docs/bridge-protocol.md` の改訂方針、7 章が未解決事項である。

### 1.1 メッセージ全体の規則

| 項目 | 決めたこと |
|---|---|
| 符号化 | JSON（UTF-8）。1 メッセージが 1 つのオブジェクト |
| 判別子 | 下令は `kind`、通知は `type` |
| 名前の付け方 | フィールド名は lowerCamelCase。`kind`・`type`・列挙値は snake_case の英語。プロトタイプの `targetHeading`、`mode`、`crew` などと同じ流儀 |
| 単位 | 角度は度（北 = 0、時計回り）、深度・距離は m、速力は kt、時間は秒。単位はフィールド名に入れない（この文書の表で示す） |
| 未知のフィールド | 受け側は無視する。送り側は表に無いフィールドを足さない |
| 状態が無い値 | 省略せず `null` を置く（RL-05。0 や空文字で「なし」を表さない） |
| 戻り値 | 下令に戻り値は無い。結果は NTF-04 だけで伝える（基本設計 3.2、1.6） |
| プロトコルのバージョン | NTF-01 に `protocolVersion`（整数、現在 2。プロトタイプを 1 とする）を載せる |

## 2. API 設計: 下令・操作（ブラウザ側 → コア）

### 2.1 wasm の入口

| 関数 | 引数 | 意味 |
|---|---|---|
| `start()` | なし | コアを起動する。通知の受け口 `window.__sfBridge.onEvent` を定義したあとで、1 回だけ呼ぶ。プロトタイプから変えない |
| `send_command(json: string)` | 下令の JSON 文字列 1 つ | 下令・操作をキューに積む。戻り値なし |

プロトタイプの `send_command(kind, value)` は廃止する。`CMD-04` のように項目を 2 つ持つ下令と、`CMD-16` のように複数の項目名を運ぶ下令を、2 引数では表せないためである。数値の `NaN`・無限大は `JSON.stringify` が `null` にするので、`null` と「数値でない値」はコア側で「有限でない」（DE-02）として拒否する。

### 2.2 共通の形

```jsonc
{ "kind": "<名前>", ...フィールド }
```

- `kind` が文字列でない、または一覧に無い、JSON として読めない、サイズの上限（1024 バイト）を超える、のどれかなら、`unknown_kind`（DE-01）として拒否する
- 値を使う下令で、値のフィールドが無い・数値でない・`null`・有限でない・整数が要る所で整数でない、のどれかなら `not_finite`（DE-02）として拒否する。一覧に無い列挙値のときは `unknown_kind` とする
- 値を使わない下令（`ping` など）は、ほかのフィールドが何であっても受け付ける（引き継ぐチェック 5）
- キューに積めるのは 64 件まで。超えた分は捨てる（SE-11。ブラウザ側が暴走しても、コアが止まらないようにするため）。通常の操作では 1 フレームに数件を超えない

### 2.3 下令の一覧

| ID | `kind` | フィールド（型、制約） | 渡す先と動作 |
|---|---|---|---|
| CMD-01 | `heading` | `value`: 数値。目標針路 | C-05 へ「目標針路の設定」。針路は 0° 以上 360° 未満に折り返す（−10 は 350、360 は 0） |
| CMD-02 | `depth` | `value`: 数値。目標深度 | C-05 へ「目標深度の設定」。0〜600 m の端に丸める |
| CMD-03 | `speed` | `value`: 数値。目標速力 | C-05 へ「目標速力の設定」。−5〜30 kt の端に丸める |
| CMD-04 | `adjust` | `item`: `heading` / `depth` / `speed`。`direction`: `increase` / `decrease` | C-05 へ「決まった幅の増減」。`increase` は、針路で時計回り、深度で深く、速力で速く。幅は C-05 の定義（AC-015 は針路 10°、深度 25 m、速力 5 kt） |
| CMD-05 | `silent` | `enabled`: 真偽値 | C-05 へ「静粛航行の開始・解除」。すでにその状態なら何もしない |
| CMD-06 | `ping` | なし | C-07 へ「アクティブソナーの発信」 |
| CMD-07 | `designate_target` | `targetId`: 1 以上の整数（0・`null`・整数でない値は `not_finite` として拒否する。「目標なし」を ID の 0 で表さない。RL-05） | C-08 へ「魚雷の目標の指定」。探知中かどうかは C-08 が判定する（DE-07） |
| CMD-08 | `fire_torpedo` | なし | C-08 へ「自艦の魚雷の発射」 |
| CMD-09 | `deploy_decoy` | なし | C-08 へ「デコイの展開」 |
| CMD-10 | `start_broadcast` | なし | C-09 へ「放送の開始」 |
| CMD-11 | `sortie` | `areaId`: 文字列（C-02 の `AreaId` の値。`tokyo-sagami`、`okinawa`、`arctic-bering` の形で、半角小文字・数字・`-`、32 文字以内） | C-11 へ「出撃」。海域が既知かは C-11 が判定する（DE-12） |
| CMD-12 | `retry` | なし | C-11 へ「再挑戦」 |
| CMD-13 | `return_to_selection` | なし | C-11 へ「海域の選択へ戻る」 |
| CMD-14 | `pause` | `trigger`: `requested` / `tab_hidden` | C-11 へ「一時停止」 |
| CMD-15 | `resume` | なし | C-11 へ「再開」 |
| CMD-16 | `input_fault` | `fault`: `all_blank` / `not_numeric`。`items`: `heading` / `depth` / `speed` の配列 | C-12 自身が拒否にする（DE-03）。`not_numeric` では `items` が 1 つ以上要る。`all_blank` では `items` を見ない |
| CMD-17 | `broadcast_asset` | `available`: 真偽値 | C-09 へ「放送する曲を使えるかどうかの設定」 |

例:

```jsonc
{ "kind": "heading", "value": 130 }
{ "kind": "adjust", "item": "depth", "direction": "increase" }
{ "kind": "silent", "enabled": true }
{ "kind": "input_fault", "fault": "not_numeric", "items": ["depth"] }
```

下令ごとの目的と FR:

| ID | 目的 | FR / AC |
|---|---|---|
| CMD-01〜03 | 目標値を数値で下令する | FR-004、AC-011、AC-017 |
| CMD-04 | キーの増減を、コアが持つ目標値からの増減として渡す（古い値から足し引きしない） | FR-004、AC-015 |
| CMD-05 | 静粛航行を切り替える | FR-006、AC-024、AC-026 |
| CMD-06 | アクティブソナーを 1 回発信する | FR-015、AC-042 |
| CMD-07〜08 | 目標を指定して魚雷を撃つ | FR-022、AC-054 |
| CMD-09 | デコイを放出する | FR-023、AC-056 |
| CMD-10、17 | 放送を始める。曲の素材の可否を伝える | FR-024、AC-059、AC-096 |
| CMD-11〜13 | 出撃・再挑戦・海域の選択へ戻る | FR-003、FR-029 |
| CMD-14〜15 | 一時停止と再開 | FR-035、AC-104 |
| CMD-16 | 下令欄の不備をコアに伝え、報告を出させる（ブラウザ側は無線ログを書かない） | FR-004、AC-018 |

### 2.4 エラーケース

C-12 が判定するエラー（結果はすべて「拒否」で、状態を変えない）。

| 条件 | ドメインエラー | C-12 の理由（列挙値） | 出る報告（3.4 の報告の種類） |
|---|---|---|---|
| `kind` が分からない、JSON が読めない、サイズ超過、列挙値が一覧に無い | DE-01 | `unknown_kind` | `rejected_unknown_kind` |
| 値が数値でない・有限でない・整数が要る所で整数でない | DE-02 | `not_finite` | `rejected_not_finite` |
| CMD-16 `all_blank` | DE-03 | `input_blank` | `rejected_input_blank` |
| CMD-16 `not_numeric` | DE-03 | `input_not_numeric`（項目を添える） | `rejected_input_not_numeric` |
| いまの任務の状態では受け付けない（2.5） | DE-14 | `mission_state_mismatch` | `rejected_mission_state` |
| 範囲外の値（CMD-01〜03） | DE-04 | 理由なし。調整して受付。復唱の値が丸めた後の値になる（AC-017） | 丸めたとき（針路は折り返したとき）だけ `heading_adjusted` / `depth_adjusted` / `speed_adjusted`。範囲内なら通常の `ack_*` |

次のエラーは C-12 の外で判定し、下令は C-12 を通り抜けて渡す先に着く。報告は 3.4 で決める。

| 条件 | ドメインエラー | 判定 |
|---|---|---|
| 静粛航行の間の 5 kt を超える速力 | DE-05 | C-05 |
| 海底より深い・氷盤の下面より浅い目標深度 | DE-06 | C-05 |
| 魚雷の目標が無い・探知中でない | DE-07 | C-08 |
| 魚雷・デコイの残りが無い | DE-08、DE-09 | C-08 |
| 放送する曲を使えない、放送の範囲に敵艦がいない | DE-10、DE-11 | C-09 |
| 知らない海域の ID、任務の状態に合わない操作 | DE-12、DE-13 | C-11 |

CMD-11〜15 の拒否（DE-12、DE-13）は、無線ログにも通知にも出さず、状態を変えないだけにする。基本設計 3.2 が `mission` と `bridge` に任せた項目である。ブラウザ側の画面は、受け付けられる状態のボタンしか出さないので、プレイヤーが拒否に出会うのは、通知が遅れて古い画面で押した場合だけである。無線ログに出すと「復唱できません」が任務の外の画面の操作に出てしまう。`mission` の詳細設計と食い違わないか、7 章 U-B1 で確かめる。

#### 型での表し方（change-design branching の CR-002、コードは CR-012・CR-017）

上の 2 つの表は振る舞いの仕様として残す。以下は実装（CR-012・CR-017）で確定した名前である。

- 指示は、種類（CMD-01〜17）ごとの型 17 個（`HeadingCommand`・`DepthCommand`・`SpeedCommand`・`AdjustCommand`・`SilentCommand`・`PingCommand`・`DesignateTargetCommand`・`FireTorpedoCommand`・`DeployDecoyCommand`・`StartBroadcastCommand`・`SortieCommand`・`RetryCommand`・`ReturnToSelectionCommand`・`PauseCommand`・`ResumeCommand`・`InputFaultCommand`・`BroadcastAssetCommand`）にする。共通の trait は `Instruction`（`deliver`）で、持ち主は `Box<dyn Instruction>` である。読む側は trait `InstructionReceiver`（17 メソッド、既定の実装なし）を実装し、`dispatch.rs` の `Receiving` がその実装である。`kind` の文字列から読み取りの関数を引く表は `COMMAND_TABLE`（`CommandRow` が名前〈`WireName`〉・グループ・読み取りの関数を持つ）で、`find` で引く。表の中で名前が重ならないことと、例のファイル（`rejected` を含まないもの）の `kind` が全部引けることを、テストで確かめる。`const` ではなく `static` にしたのは、`const` の配列が `find` のたびに一時値になり、`interpret` の借用が通らないためである
- 解釈前の指示 `RawCommand` は消し、`Result<Value, Rejection>` にした（大きさの超過・JSON の誤り・オブジェクトでないものは `Err`）。JSON の読み取りは `serde_json::Value` の `as_f64`・`as_str`・`as_bool`・`as_object`・`as_array` で行い、`Value` の列挙を `match` で読まない
- 拒否は、値を持たない列挙 `RejectKind`（上の表の「C-12 の理由」列の 5 値）と、構造体 `Rejection { kind, items }` に分けた。`CommandRejectReason` という名前は無い。`HudItem`（`heading` / `depth` / `speed`）、`StepDirection`、`CrewRole`、`ReportKind` は、値を持たない列挙のまま残す。入力の不備の種類は `FaultKind`（`AllBlank`・`NotNumeric`）で、`InputFaultCommand::rejection()` が `RejectKind` へ引く。値ごとの JSON の名前と報告の種類は、上の表と 3.4 の表を 1 対 1 の `const` の表にして、宣言順の添字で引く（拒否の報告は `REJECTION_REPORTS`）。表と値の対応は、列挙ごとのテストで確かめる。`tests/fixtures/bridge/**` の値と突き合わせる
- 拒否の型に、指示から読んだ文字列を持たせない。持ってよいのは `HudItem` の一覧だけである（`Rejection::items`。`input_not_numeric` の項目）。`Rejection` の `Debug` は手で書き、列挙だったころと同じ形にしている（replay の記録を変えないため）
- CMD-05 の `enabled` と CMD-17 の `available` の真偽値は、外部から来る値なので、受け取った直後の 1 か所で `Enablement` に変える（E-2。`src/units.rs` の関数 1 つ）。その先は `SilentSwitch`・`Availability` に表で変える。項目が無い・真偽でないときは、今と同じ DE-02（`not_finite`）の拒否にし、偽に倒さない
- 検査の順（件数の上限、大きさの上限、JSON の解析）は、型にしても変えない（2.2 の上限）

### 2.5 任務の状態ごとの受付の対応表（確定）

C-12 が 1 つの表として持つ（要件 9.2 の 10、30 は basic-design U-08 で確定した。変えるときはこの 1 か所だけ直す）。○は受け付ける、×は DE-14 として拒否する、「通す」は C-11 が判定する。

| 下令 | 任務なし | 進行中 | 一時停止 | 終了 |
|---|---|---|---|---|
| CMD-01〜10、CMD-16 | × | ○ | × | × |
| CMD-11〜15 | 通す | 通す | 通す | 通す |
| CMD-17 | ○ | ○ | ○ | ○ |

クルーへの下令（CMD-01〜10、CMD-16）は、任務の進行中だけ受け付ける（basic-design U-08、確定）。一時停止中に受け付けないのは、一時停止は時間が止まる（AC-102）ことと、一時停止が解けた瞬間に溜まった下令が一斉に効くのを避けるためである。任務なし・終了のときも受け付けない。CMD-17（素材の可否）は、セッション単位の状態を変えるだけなので、どの状態でも受け付ける。

#### 型での表し方（change-design branching の CR-002、コードは CR-016・CR-017）

上の表は振る舞いの仕様として残す。コードは、表を次のとおり写す（CR-012・CR-016・CR-017）。

- 任務の状態の種類は、値を持たない列挙 `PhaseKind`（`Standby`・`Running`・`Paused`・`Ended`。宣言順が表の列の順。mission.md 2.1）で持つ。表の列が `PhaseKind`、行が下令のグループである
- 行のグループは、値を持たない 3 値の列挙 `CommandGroup`（`InProgressOnly` = CMD-01〜10・16 / `MissionDecides` = CMD-11〜15 / `AnyState` = CMD-17）で表す。種類 17 個がどのグループかは、`COMMAND_TABLE` の行（`CommandRow::group`）が持つ
- 「○・×・通す」は、`accepts(group, kind) -> Acceptance` が、`CommandGroup` の宣言順の添字で引く関数の表（`ACCEPTANCE_BY_GROUP`）で決める。`Acceptance` は `Accepted`（○と「通す」）と `Refused`（×。DE-14〈`mission_state_mismatch`〉として拒否する）の 2 値で、「通す」の中身の判定は C-11 が行う。進行中かどうかは `PhaseKind::is_in_progress`（`Option<()>` を返す値の表）で引く。「状態の型にグループを渡して ○・×・通す を返させる」形は採らなかった。受付が `PhaseKind` だけで決まり、状態の型が持つ値（海域・結果）を使わないため、状態の型 4 つに同じ受付を書き散らさず 1 か所の表に置いた
- 実装は `src/bridge/commands.rs` に置く。この表が、種類 17 個 × 状態 4 つの全 68 組のテストの期待する値の出典になる
- 状態が `Standby`（`PhaseKind::Standby`）のときの NTF-07 の `state` は `null` のまま変えない（3.2）

## 3. API 設計: 通知（コア → ブラウザ側）

### 3.1 受け口

コアは `window.__sfBridge.onEvent(json: string)` を呼ぶ。1 回の呼び出しに通知 1 つを渡す。プロトタイプから変えない。ブラウザ側は `start()` より前に定義する。未定義、または呼び出しが例外を投げたときは、その通知を捨てて続ける（SE-10）。

通知の順序は、コアが出した順を保つ。同じフレームで複数出るときは、出来事の順（下令の拒否、C-05 の更新、…の順）に並べる。

### 3.2 通知の一覧

| ID | `type` | フィールド | 出すタイミング |
|---|---|---|---|
| NTF-01 | `ready` | `protocolVersion`: 整数。`limits`: `{ heading, depth, speed }`、それぞれ `{ min, max }`（針路は `max` 未満の折り返し、深度と速力は端に丸める）。`areas`: `{ id, name, objective, goal }` の配列（`id`・`name`・`objective` は文字列。`goal` は達成条件の場所で、下記） | コアの起動後、最初のフレームで 1 回 |
| NTF-02 | `telemetry` | `heading`、`depth`、`speed`、`pitch`、`targetHeading`、`targetDepth`、`targetSpeed`、`noise`（0〜1）、`position`（自艦の位置。`{ eastM, northM }`。海域の中心を原点にした東向き・北向きの m） | 任務が進行中・一時停止の間、実時間で 0.1 秒ごと |
| NTF-03 | `mode` | `mode`: `normal` / `silent` | モードが変わったとき。任務が進行中になったときにも 1 回 |
| NTF-04 | `crew` | `role`: `helm` / `sonar` / `weapons` / `xo`。`kind`: 報告の種類（3.4）。`text`: 本文。`elapsedSeconds`: 報告した時刻（任務の時計の経過時間。一時停止の間は進まない） | 報告のたび |
| NTF-05 | `ping` | `phase`: `sent` / `echo` | 発信の瞬間（`sent`）、反響が戻ったとき（`echo`） |
| NTF-06 | `tactical` | `contacts`: 探知中の目標の配列。要素は `id`（整数）、`bearing`（度）、`classification`（文字列）、`estimate`（下記）、`designated`（真偽値）。`torpedoStock`: 魚雷の残り（0 以上の整数）。`decoyStock`: デコイの残り（0 以上の整数） | 実時間で 0.5 秒ごと、および一覧・指定・残りが変わったとき |
| NTF-07 | `mission_state` | `state`: `in_progress` / `paused` / `ended` / `null`（`null` は任務が無いこと。任務の状態ではなく、任務の有無で表す。conceptual-model E-06。`standby` という値は使わない）。`areaId`: 文字列または `null`（`state` が `null` のとき `null`）。`trigger`: `sortie` / `retry` / `pause_requested` / `pause_tab_hidden` / `resume` / `achieved` / `ship_lost` / `return_to_selection`。`elapsedSeconds`: 数値 | 変わったとき |
| NTF-08 | `mission_result` | `outcome`: `success` / `failure`。`elapsedSeconds`: 数値。`tacticsUsed`: 戦術の種類の配列。`failureCause`: `enemy_torpedo` / `enemy_collision` / `seabed_collision` / `null`（成功のとき `null`） | 任務が終わったとき。同じフレームの NTF-07（`ended`）より先 |
| NTF-09 | `situation` | `level`: `calm` / `detected` / `engaged` | 変わったとき。任務が進行中になったときにも 1 回（`calm`） |
| NTF-10 | `weapon_event` | `event`: `torpedo_launched` / `decoy_deployed` / `torpedo_hit`（自艦の魚雷の命中）/ `own_ship_hit`（自艦への命中）。敵艦の発射は載せない | 起きたとき |
| NTF-11 | `broadcast` | `state`: `started` / `ended` / `morale_collapse_started` | 変わったとき |

`estimate`（NTF-06）は `{ position, course, speed }` の 3 つで、推定がまだ無い項目は `null` にする。`position` は自艦からの相対位置 `{ eastM, northM }` である（探知した目標の絶対位置を渡さない。RL-03）。`course` は度、`speed` は kt。

NTF-02 の `position`（U-10 の確定）は自艦の位置で、プレイヤーが知ってよい事実なので、絶対の位置（海域の中心からの東・北）で載せる。探知した目標の位置は、これまでどおり相対位置だけである。

`goal`（NTF-01 の海域ごとの達成条件の場所。U-10 の確定）は、次のどれか 1 つで、位置は海域の中心を原点にした東・北の m である。C-02 の達成条件の図形から C-14 が作る。

| `kind` | フィールド | 図形 |
|---|---|---|
| `crossing_line` | `from`、`to`（どちらも `{ eastM, northM }`） | 突破線（線分） |
| `encirclement_exit` | `center`（`{ eastM, northM }`）、`radiusM` | 包囲網の範囲（円。外へ出ると達成） |
| `surfacing_point` | `center`（`{ eastM, northM }`）、`radiusM` | 浮上位置（円） |

`torpedoStock` と `decoyStock`（NTF-06）は、C-08 の `TorpedoStock`・`DecoyStock`（定義は `src/units.rs`、C-08 が再公開）をそのまま載せる（U-12 の確定）。

`tacticsUsed`（NTF-08）の要素は次の 7 つのどれかで、重複せず、次の順に並べる: `silent_running`、`thermocline`、`baffle`、`acoustic_camouflage`、`decoy`、`backside_illumination`、`uqc_broadcast`。数える条件は C-10 が決める（要件 9.2 の 22）。

`classification`（NTF-06）の値は、C-07 の種別の列挙値を C-14 が snake_case の名前にしたものである。種別が特定できていないものは `unidentified`。値は `unidentified` / `submarine` / `surface_ship` / `merchant_ship` / `iceberg` の 5 つで、`acoustics-sonar` 2.2.5.1 の `TargetKind` を snake_case にしたものである（`web/logic/events.ts` の `TargetClassification` と綴りが一致することを確かめた）。

#### 型での表し方（change-design branching の CR-002、コードは CR-013・CR-018）

上の NTF の表と値の一覧は、振る舞いの仕様として残す。以下は実装（CR-013・CR-018）で確定した名前である。

- 通知は NTF-01〜11 ごとの型（`ReadyNotice`・`TelemetryFrame`・`ModeNotice`・`CrewNotice`・`PingNotice`・`TacticalFrame`・`MissionStateNotice`・`MissionResultNotice`・`SituationNotice`・`WeaponEventNotice`・`BroadcastStateNotice`）にし、共通の trait `Notification`（`type_name`・`fields`）が持つ。送る前の JSON は `impl dyn Notification` の `to_value`・`to_json` が作り、読む側は `downcast_ref::<T>()` で型を取り出す。`Notification` を `match` で JSON にする形は採らない。NTF-01 の `goal`（図形）の JSON は、図形の受け手 `GoalJson`（`FigureReceiver` の実装。scenario の `Figure` を読む）が組む
- 値を持たない列挙の値ごとに引く JSON の名前は、次の表を 1 対 1 の `const` の表にする。C-14（R3）が持ち、内側の層（R2）には名前を持たせない

| 列挙 | NTF | 値と JSON の名前（宣言順） |
|---|---|---|
| 任務の状態の種類（`PhaseKind`） | NTF-07 `state` | 待機 = `null`、進行中 = `in_progress`、一時停止 = `paused`、終了 = `ended` |
| `TransitionCause` | NTF-07 `trigger` | 出撃 = `sortie`、再挑戦 = `retry`、一時停止の指示 = `pause_requested`、一時停止のタブ = `pause_tab_hidden`、再開 = `resume`、達成 = `achieved`、自艦の喪失 = `ship_lost`、海域の選択へ戻る = `return_to_selection` |
| `MissionOutcome` | NTF-08 `outcome`・`failureCause` | 成功 = `success` と `null`、敵の魚雷 = `failure` と `enemy_torpedo`、敵艦との衝突 = `failure` と `enemy_collision`、海底との衝突 = `failure` と `seabed_collision` |
| `TargetKind` | NTF-06 `classification` | 特定前 = `unidentified`、潜水艦 = `submarine`、水上艦 = `surface_ship`、民間船 = `merchant_ship`、氷山 = `iceberg` |
| `NavigationMode` | NTF-03 `mode` | 通常 = `normal`、静粛 = `silent` |
| `PingPhase` | NTF-05 `phase` | 発信 = `sent`、反響 = `echo` |
| `SituationLevel` | NTF-09 `level` | 平常 = `calm`、被探知 = `detected`、交戦 = `engaged` |
| `WeaponNotice` | NTF-10 `event` | `torpedo_launched`、`decoy_deployed`、`torpedo_hit`、`own_ship_hit` |
| `BroadcastNotice` | NTF-11 `state` | `started`、`ended`、`morale_collapse_started` |

- 上の表の名前は、`tests/fixtures/bridge/notifications/` の値と突き合わせるテストで確かめる（RL-13）
- 「任務が無い」を `null` で出すことは変えない。コアの中では `Standby` の型で、種類が待機を返したとき、C-14 が `state` と `areaId` を `null` にする
- C-13（報告）と C-14（送出）は、R2 の出来事の受け手の trait（`OwnShipReceiver`・`DetectionReceiver`・`SonarReceiver`・`WeaponsReceiver`・`UqcReceiver`・`MissionReceiver`・`SituationReceiver`）を実装する側である。C-13 の実装は `OwnShipReport`・`WeaponsCrew`・`UqcCrew`、C-14 の実装は `WeaponNotices`・`BroadcastNotices`・`MissionNotices`・`SituationNotices` である。出来事の場合ごとにメソッドが 1 つあり、その場合を使わない受け手は空の実装を書く。元のコードで捨てていた出来事も、空の実装として残し、どれを出さないかが読めるようにする
- C-13・C-14 のテストの期待する値の出典は 2 つにする。元の `match` の枝と、basic-design 1.8（出してよい事実の一覧）である。元の枝だけから写すと、捨てていた出来事に中身を書いても「出してよいか」を確かめたことにならない

例:

```jsonc
{ "type": "ready", "protocolVersion": 2,
  "limits": { "heading": { "min": 0, "max": 360 }, "depth": { "min": 0, "max": 600 }, "speed": { "min": -5, "max": 30 } },
  "areas": [ { "id": "tokyo-sagami", "name": "…", "objective": "…",
    "goal": { "kind": "crossing_line", "from": { "eastM": -2000, "northM": 1800 }, "to": { "eastM": 2000, "northM": 1800 } } } ] }
{ "type": "telemetry", "heading": 123.4, "depth": 87.0, "speed": 12.3, "pitch": -3.2,
  "targetHeading": 130, "targetDepth": 100, "targetSpeed": 15, "noise": 0.42,
  "position": { "eastM": -350, "northM": 640 } }
{ "type": "crew", "role": "helm", "kind": "ack_heading", "text": "面舵、針路 130 ヨーソロー", "elapsedSeconds": 95.4 }
{ "type": "tactical", "contacts": [
  { "id": 12, "bearing": 45.0, "classification": "merchant_ship",
    "estimate": { "position": { "eastM": 800, "northM": 1200 }, "course": null, "speed": null },
    "designated": false } ],
  "torpedoStock": 4, "decoyStock": 3 }
{ "type": "mission_result", "outcome": "failure", "elapsedSeconds": 412.5, "tacticsUsed": ["silent_running", "decoy"], "failureCause": "enemy_torpedo" }
{ "type": "mission_result", "outcome": "success", "elapsedSeconds": 380.0, "tacticsUsed": ["silent_running"], "failureCause": null }
```

### 3.3 間隔と出し方の規則

| 規則 | 内容 |
|---|---|
| NTF-02 の間隔 | 0.1 秒（AC-030 の 0.2 秒以内に対し、フレームの揺れの分の余裕を持たせる）。1 フレームで複数回分遅れても、1 回だけ出す |
| NTF-06 の間隔 | 0.5 秒。推定の更新は C-07 が進めるので、これより細かくしない。一覧・指定・魚雷とデコイの残りに変化があったフレームでは、間隔を待たず出す |
| 任務の開始時 | 任務が進行中になった最初のフレームで、NTF-03（現在のモード）、NTF-09（`calm`）、NTF-02、NTF-06（`contacts` が空）を 1 回出す。再挑戦で、前の任務の表示がブラウザ側に残らないようにするため。無線ログは、NTF-07 の契機が出撃・再挑戦のとき C-23 が消す（概念モデル U-CM-02、確定）。コアはこの契機の NTF-07 を、新しい任務の最初の NTF-04 より先に出す |
| 一時停止中 | NTF-02 と NTF-06 は出し続ける（HUD の表示を保つ）。値は変わらない |
| 任務なし・終了 | NTF-02 と NTF-06 は出さない |
| 目標の情報 | NTF-06 は C-07 の「探知中の目標の一覧」からだけ作る。C-06 の艦艇の位置を読まない（RL-03） |
| `targetSpeed` の意味（ownship U-OS-05） | 操艦に使う目標速力（静粛航行の上限で丸めた後の値）を載せる。命令された速力は載せない。HUD の目標値が艦の実際の向かう先と一致し、静粛航行を解除すると復元した値に戻るのが見えるため。命令された速力が要る画面が出たら、項目を足す（追加のみで互換） |
| 任務の終了の順序（mission M-05） | 任務が終わるフレームでは、NTF-08 を NTF-07（`ended`）より先に出す。C-14 は同じフレームの通知を、NTF-08、NTF-07 の順にキューへ積み、C-15 は積まれた順に `onEvent` を呼ぶ。結果画面が `ended` を受けた時点で結果を持っているようにするため |
| NTF-04 の重なり | 同じフレームの報告は、出来事の順にすべて出す。間引かない。再生の順はブラウザ側が決める（要件 9.2 の 12） |

### 3.4 報告の種類と役職の割り当て（C-13）

報告の種類は NTF-04 の `kind` に載せる。ブラウザ側は `kind` で音声を引き、本文の文字列から引かない（RL-05）。任務の状態ごとの受付（2.5）で拒否された下令の報告は `rejected_mission_state` で出る。役職の割り当て（要件 9.2 の 13、16、17、19、20）は、この表だけで決める。

`{…}` は埋め込む値である。数値は整数に丸めて書き、方位は 3 桁、距離は m の整数で書く。

| `kind` | 役職 | 契機となる出来事 | 本文 | FR / AC |
|---|---|---|---|---|
| `ack_heading` | 操舵 `helm` | C-05「目標を更新した」（針路） | 針路が右寄りなら「面舵」、左寄りなら「取舵」（現在値からの短い向き）。「{面舵/取舵}、針路 {値} ヨーソロー」 | AC-017 |
| `ack_depth_dive` / `ack_depth_rise` / `ack_depth_hold` | 操舵 | C-05「目標を更新した」（深度） | 「深度 {値} まで潜航します」/「…まで浮上します」/「深度 {値} を維持します」 | FR-004 |
| `ack_speed` | 操舵 | C-05「目標を更新した」（速力） | 「速力 {値} ノット、ヨーソロー」 | FR-004 |
| `arrived_heading` / `arrived_depth` / `arrived_speed` | 操舵 | C-05「目標に到達した」 | 「針路 {値} に達しました」「深度 {値} に達しました」「速力 {値} ノットに達しました」 | AC-022 |
| `depth_limited` | 操舵 | C-05「海底または氷盤のため目標深度を留めた」 | 「深度 {要求値} には達せません。深度 {留めた値} に留めます」 | AC-084 |
| `heading_adjusted` | 操舵 | C-05「目標を更新した」（針路）。`RangeAdjustment` が「折り返した」（DE-04）のとき、`ack_heading` の代わりに出す | 「{面舵/取舵}、針路 {折り返した後の値} ヨーソロー。範囲外のため折り返しました」 | AC-017 |
| `depth_adjusted` | 操舵 | C-05「目標を更新した」（深度）。C-12 が 0〜600 m の端へ丸めた（DE-04）とき、`ack_depth_*` の代わりに出す | 「範囲外のため、深度 {丸めた後の値} に調整して受け付けました」 | AC-017 |
| `speed_adjusted` | 操舵 | C-05「目標を更新した」（速力）。C-12 が −5〜30 kt の端へ丸めた（DE-04）とき、`ack_speed` の代わりに出す | 「範囲外のため、速力 {丸めた後の値} ノットに調整して受け付けました」 | AC-017 |
| `ack_silent_on` / `ack_silent_off` | 副長 `xo` | C-05「航行モードが変わった」 | 「静粛航行に移行します」「静粛航行を解除します」 | AC-024 |
| `speed_capped` | 副長 | C-05「静粛航行のため速力を制限した」 | 「静粛航行中のため、速力は {上限} ノットに制限します」 | AC-027 |
| `ack_ping` | ソナー `sonar` | C-07「発信した」 | 「ピン打ちます」 | AC-042 |
| `echo_returned` | ソナー | C-07「反響が戻った」 | 「方位 {方位}、距離 {距離} m に反響があります」 | AC-043 |
| `backside_illumination` | ソナー | C-07「背後からの照射と判定した」 | 「背後からの照射です」 | AC-044 |
| `contact_new` | ソナー | C-07「新しい目標を探知した」 | 「方位 {方位}、{種別名}を探知しました」。種別が特定できないときは「方位 {方位}、音源を探知しました」 | FR-011 |
| `contact_lost` | ソナー | C-07「目標の探知を失った」 | 「目標 {id} の探知を失いました」 | FR-011 |
| `torpedo_incoming` | ソナー | C-07「自艦へ向かう魚雷を探知した」 | 「方位 {方位}、魚雷が接近中です」 | FR-011 |
| `tma_updated` | ソナー | C-07「推定を更新した」 | 「目標 {id}、解析を更新しました」 | FR-012 |
| `thermocline_crossed_down` / `thermocline_crossed_up` | ソナー | C-05「サーモクラインを通過した」 | 「サーモクラインを下へ抜けました」「サーモクラインを上へ抜けました」 | AC-086 |
| `detected_by_enemy` | ソナー | C-04「探知した」のうち、聞き手が敵艦で音源が自艦のもの | 「敵に探知されました」 | AC-085 |
| `baffle_entered` | ソナー | C-04「後方の死角に入った」のうち、聞き手が敵艦で音源が自艦のもの | 「敵艦の後方の死角に入りました」 | AC-087 |
| `ack_target_designated` | 水雷 `weapons` | C-08「目標を指定した」 | 「目標 {id}、指定しました」 | FR-022 |
| `ack_torpedo_fire` | 水雷 | C-08「魚雷を発射した」 | 「魚雷、発射します」 | FR-022 |
| `torpedo_no_target` / `torpedo_target_not_detected` | 水雷 | C-08「発射できない」（理由: 目標が指定されていない / 探知中でない） | 「発射できません。目標が指定されていません」「発射できません。目標を探知していません」 | AC-054 |
| `torpedo_target_rejected` | 水雷 | C-08「目標を指定できない」（探知中でない ID） | 「目標を指定できません。探知中の目標ではありません」 | AC-054 |
| `torpedo_empty` | 水雷 | C-08「発射できない」（理由: 残りが無い） | 「発射できません。魚雷の残りがありません」 | AC-055 |
| `torpedo_hit` | 水雷 | C-08「命中した」のうち、当たった実体が敵艦のもの | 「魚雷、命中しました」 | FR-022 |
| `torpedo_missed` | 水雷 | C-08「目標に届かずに航走を終えた」 | 「魚雷は目標に届きませんでした」 | FR-022 |
| `torpedo_target_lost` | 水雷 | C-08「目標の探知を失い最後に探知した位置へ向かう」 | 「目標を見失いました。最後の位置へ向かいます」 | FR-022 |
| `ack_decoy` | 水雷 | C-08「デコイを放出した」 | 「デコイ、放出します」 | AC-056 |
| `decoy_empty` | 水雷 | C-08「放出できない」 | 「放出できません。デコイの残りがありません」 | AC-058 |
| `ack_broadcast` | 副長 | C-09「放送を始めた」 | 「UQC で放送を始めます」 | AC-059 |
| `broadcast_unavailable` | 副長 | C-09「放送できない」 | 「放送できません。放送用の曲を読み込めていないため、この任務では放送を使えません」 | AC-096 |
| `broadcast_no_enemy` | 副長 | C-09「届く範囲に敵艦がいない」 | 「放送は敵に届いていません」 | AC-097 |
| `rejected_unknown_kind` | 操舵 | C-12「下令を受け付けられない」（`unknown_kind`） | 「復唱できません。命令の種類が分かりません」 | AC-019 |
| `rejected_not_finite` | 操舵 | 同（`not_finite`） | 「復唱できません。数値が正しくありません」 | AC-019 |
| `rejected_input_blank` | 操舵 | 同（`input_blank`） | 「復唱できません。針路・深度・速力が空欄です」 | AC-018 |
| `rejected_input_not_numeric` | 操舵 | 同（`input_not_numeric`） | 「復唱できません。{針路/深度/速力を「、」でつなぐ}の数値が正しくありません」 | AC-018 |
| `rejected_mission_state` | 副長 | 同（`mission_state_mismatch`） | 「復唱できません。いまは下令を受け付けられません」 | 要件 4.5 |

#### 調整報告の種類の一覧（DE-04、DE-05、DE-06）

範囲外・制限に当たったのに受け付けた下令を、通常の復唱と見分けるための一覧である。ブラウザ側（web-hud W-18）は、この 5 つの `kind` だけを「調整して受付」として、欄の近くへ本文を写す。復唱の値は、どれも調整した後の値である。

| `kind` | DE | 判定 | 画面の欄 | 本文の例 | 画面での扱い |
|---|---|---|---|---|---|
| `heading_adjusted` | DE-04 | C-12（針路が 0 以上 360 未満の外） | 針路 | 「面舵、針路 010 ヨーソロー。範囲外のため折り返しました」 | 針路の欄の近くへ本文を写す。無線ログにも出す |
| `depth_adjusted` | DE-04 | C-12（深度が 0〜600 m の外） | 深度 | 「範囲外のため、深度 600 に調整して受け付けました」 | 深度の欄の近くへ写す |
| `speed_adjusted` | DE-04 | C-12（速力が −5〜30 kt の外） | 速力 | 「範囲外のため、速力 30 ノットに調整して受け付けました」 | 速力の欄の近くへ写す |
| `depth_limited` | DE-06 | C-05（海底・氷盤） | 深度 | 「深度 500 には達せません。深度 120 に留めます」 | 深度の欄の近くへ写す |
| `speed_capped` | DE-05 | C-05（静粛航行の上限） | 速力 | 「静粛航行中のため、速力は 5 ノットに制限します」 | 速力の欄の近くへ写す |

- `depth_adjusted` と `depth_limited` は別である。前者は下令の値が操艦の範囲（0〜600 m）の外だったとき、後者は範囲内でも海底・氷盤が許さないときである。同じ下令で両方に当たるときは、`depth_adjusted`、`depth_limited` の順に 2 つ出す（`depth_limited` の要求値は、丸めた後の値）。`speed_adjusted` と `speed_capped` も同じ関係で、`speed_adjusted`、`speed_capped` の順に出す
- C-13 は C-05 の `TargetUpdated` が持つ `RangeAdjustment`（折り返した / 端に丸めた）を見て `*_adjusted` を選ぶ。範囲内なら `ack_*` である。キー操作の増減（CMD-04、OS-REQ-04）は常に「範囲内」なので、`*_adjusted` は出ない
- 調整した下令では `ack_*` を出さない（二重に復唱しない）。範囲内の下令は、これまでどおり `ack_*` だけである
- 「調整して受付」の表示対象の判定は `kind` だけで行い、本文からは引かない（RL-05）。上の 5 つ以外の `kind` は、画面が欄の近くへ写さない

規則:

- 本文は、上の決めた文言と、数値・既知の列挙値の埋め込みだけで組み立てる。入力の文字列（海域の ID など）、例外の文言、内部の名前を埋め込まない（RL-02、security-policy 4.3）
- 「復唱できません」で始まる報告は、上の 5 つの `rejected_*` だけである（AC-019）
- 種別名（`{種別名}`）は C-07 の種別の列挙値ごとに、C-13 が持つ表で引く。列挙値が増えたときにこの表の更新を忘れないよう、`match` はワイルドカードなしの網羅にする
- 同じ航行モードへの切り替え（CMD-05）は C-05 が出来事を出さないので、報告も出ない（引き継ぐチェック 7）
- 敵艦の聞き手と自艦の音源の組かどうかは、C-04 の出来事が持つ聞き手・音源の印（C-05 の「自艦である」、C-06 の「敵艦である」）で見分ける

## 4. 内部インターフェイス詳細

型は `docs/tech-spec.md` の「型の制約チェック」に従い、プリミティブ型を使わず値の型の名前で書く。`types` がこの記述から値の型と生成関数を作る。C-01 にある型は名前だけ参照し、制約はそちらを正とする。

### 4.1 値の型

置き場所を `src/units.rs` とした型は、型の統合で定義を 1 か所にまとめた。C-08・C-12・C-13 のモジュールは `pub use` で再公開するので、各モジュールの公開の名前は変わらない。

| 型 | 置き場所 | 制約 | 出典 |
|---|---|---|---|
| `Heading`（目標針路） | C-01 | 0 以上 360 未満。生成時に折り返す | C-05 の定義（AC-011、AC-017） |
| `DepthOrder`（目標深度） | C-01 | 0〜600 m | 同上 |
| `SpeedOrder`（目標速力） | C-01 | −5〜30 kt | 同上 |
| `TargetId` | C-01 | 1 以上の整数（`src/units.rs` と概念モデルに合わせる。「なし」は `Option` の `None`、JSON では `null`）。音源の識別子とは別の値で、再探知で同じ目標に戻る（conceptual-model E-09、INV-34） | conceptual-model |
| `AreaId` | C-01（値の一覧は C-02） | `tokyo-sagami`、`okinawa`、`arctic-bering` の 3 値。外から来る文字列は一致したときだけ生成できる | ocean-scenario、2.3 CMD-11 |
| `UncheckedNumber` | `src/units.rs`（C-12 が `pub use` で再公開） | 有限とは限らない数値、または「なし」。`finite()` で有限の `f64` を取り出す | 2.2 |
| `RawCommand` | C-12 | 解釈前の下令 1 件（`kind` と各フィールドの `UncheckedNumber` や文字列） | 2.2 |
| `RejectKind`（`Rejection` の種類） | C-12 | `unknown_kind` / `not_finite` / `input_blank` / `input_not_numeric` / `mission_state_mismatch` | 2.4 |
| `HudItem` | C-12 | `heading` / `depth` / `speed` | CMD-04、CMD-16 |
| `StepDirection` | C-12 | `increase` / `decrease` | CMD-04 |
| `CrewRole` | C-13 | `helm` / `sonar` / `weapons` / `xo` | 3.4 |
| `ReportKind` | C-13 | 3.4 の `kind` の値すべて（網羅した列挙） | 3.4 |
| `ReportText` | `src/units.rs`（C-13 が `pub use` で再公開） | 1〜120 文字。固定の文言と数値の埋め込みだけ | 3.4 |
| `Bearing` | C-01 | 0 以上 360 未満の度。本文では 3 桁に丸める。丸めて 360 になるときは 000 | 3.4 |
| `HorizontalPosition` | C-01 | 海域の中心を原点にした東・北の m。NTF-02 の `position`、NTF-01 の `goal` に使う | basic-design 2.2、U-10 |
| `TorpedoStock`、`DecoyStock` | `src/units.rs`（C-08 が `pub use` で再公開） | 0 以上 4 以下の整数。意味と値は C-08 が決める。C-14 は NTF-06 に載せるために読む | `vessels-weapons` 3.2、U-12 |
| `ReportElapsed` | C-14 | `Seconds`（任務の時計の経過時間）。NTF-04 の `elapsedSeconds` | U-CM-03 |
| `TelemetryInterval` | C-14 | 0.1 秒（実時間） | 3.3 |
| `TacticalInterval` | C-14 | 0.5 秒（実時間） | 3.3 |
| `PendingLimit` | C-12 | 64 件 | 2.2 |

`ReportKind` と `CrewRole` は、JSON の値（snake_case）との相互の変換を 1 か所に持つ。ブラウザ側 C-20 が同じ値の一覧を持つ（`web-shell` が型にする）。

### 4.2 C-12 下令の受付

公開するもの:

| 項目 | 内容 |
|---|---|
| `push_command(json: &str)` | C-15 が呼ぶ。サイズ・件数の上限を確かめて `RawCommand` として未解釈のキューに積む。読めないものは「種類不明」の印を付けて積む（拒否の報告を出すため）。パニックしない |
| 取り出しの処理 | 毎フレーム、時間を進める処理より前に、キューを積まれた順にすべて取り出す（RL-08）。一時停止の要求が同じフレームの時間の進みより先に効く |
| 判定の順 | ① 種類 ② 数値 ③ CMD-16 の拒否 ④ 2.5 の表による状態の確認 ⑤ 範囲の丸め ⑥ 要求として渡す。①〜④で拒否したら、以後は見ない |
| 出来事 | `CommandRejected`（中身は `Rejection { kind: RejectKind, items: 項目の一覧（`input_not_numeric` のときだけ中身がある） }`） |

渡す要求は 2.3 の表のとおりで、C-05・C-07・C-08・C-09・C-11 の公開インターフェイスにある名前だけを使う。2 章に無い要求は足さない。

C-11 の状態は読むだけで、書かない。状態を引くのは 4 の判定の時点で、同じフレームで先の下令が状態を変えても、後の下令はその新しい状態で判定する（積まれた順に処理するため）。

### 4.3 C-13 クルー報告

| 項目 | 内容 |
|---|---|
| 入力 | 3.4 の「契機となる出来事」の列にある、R2 と C-12 の出来事 |
| 出力 | 出来事 `CrewReported { role: CrewRole, kind: ReportKind, text: ReportText }` |
| 振る舞い | 出来事 1 件につき、報告 0 件または 1 件。出来事から報告を決める関数は純粋にし、Bevy に依存させない（`acknowledge`・`reject`・`arrived` の形を引き継ぐ） |
| 時刻 | 持たない。C-14 が NTF-04 を作るとき、C-11 の状態の所要時間（任務の時計の経過時間）を `elapsedSeconds` として付ける。無線ログの時刻（時:分:秒）は、C-23 がこの値から作る（概念モデル U-CM-03、確定。端末の時刻は使わない） |
| 依存 | C-01、C-04〜C-09、C-11、C-12。C-11 の「要求を受け付けられない」は報告にしない（2.4） |

### 4.4 C-14 状況の送出

| 項目 | 内容 |
|---|---|
| 入力 | C-05 の状態と出来事、C-07 の探知中の一覧と出来事、C-08・C-09 の出来事、C-10 の状態と出来事、C-11 の状態と出来事、C-02 の海域の一覧、C-05 の下令の範囲、C-13 の `CrewReported` |
| 出力 | 出来事 `NotificationReady { notification: Notification }`。`Notification` は NTF-01〜NTF-11 に 1 対 1 に対応する列挙 |
| 対応の規則 | NTF-10 の `torpedo_hit` は、C-08「命中した」のうち発射した側が自艦で当たった実体が敵艦のもの。`own_ship_hit` は、当たった実体が自艦のもの。発射した側が敵艦の「魚雷を発射した」は通知にしない。`torpedo_launched` は C-08「魚雷を発射した」、`decoy_deployed` は C-08「デコイを放出した」。NTF-11 の `started` は C-09「放送を始めた」、`ended` は「放送が終わった」、`morale_collapse_started` は C-09「放送が敵艦に届いた」 |
| 推定位置の変換 | C-07 の `EstimatedPosition`（推定した位置）を、自艦の位置との差である `HorizontalOffset`（東向き・北向きの m）に変換して、NTF-06 の `estimate.position`（`eastM`、`northM`）に載せる。探知した目標の絶対位置は載せない（RL-03）。推定が「なし」のときは `null`。自艦の位置は C-05 の状態から読み、NTF-02 の `position` に絶対の位置で載せる（U-10、確定） |
| 達成条件の場所・残り | NTF-01 の `goal` は C-02 の達成条件の図形から、NTF-06 の `torpedoStock`・`decoyStock` は C-08 の状態から作る（U-10、U-12、確定）。C-08 の状態は残りの値だけを読み、航走中の魚雷の位置は読まない |
| 読まないもの | C-06（RL-03） |

### 4.5 C-15 wasm 境界

| 項目 | 内容 |
|---|---|
| `send_command(json)` | C-12 の `push_command` に渡すだけ。判定を置かない |
| 通知の送出 | `NotificationReady` を受けて JSON にし、`onEvent` を呼ぶ。シリアライズの失敗と、`onEvent` が無い・例外を投げた場合は、その通知を捨てる。`unwrap` と `expect` を使わない（RL-09） |
| 起動 | `start()` が Bevy の App を作って走らせる（C-19 が組み立てる）。NTF-01 は起動後の最初のフレームで出す |
| ビルド | wasm32 のときだけ入れる。デスクトップ用 bin は `push_command` を直接呼べる |
| release | 開発用の下令（状態の書き換えなど）を足さない（RL-11） |

## 5. エラーハンドリング

3 章の方針に従い、独自の形は作らない。

| 種別 | 内容 | この文書での扱い |
|---|---|---|
| ドメインエラー | DE-01〜DE-04（C-12）、DE-14（C-12）。DE-05〜DE-13 は判定するコンポーネントが出来事にし、C-13 が報告にする | 2.4、3.4 |
| システムエラー | SE-10（通知の受け口が未定義）、SE-11（キュー超過・シリアライズ失敗・内部の不整合） | C-15 が捨てて続ける。C-12・C-13・C-14 は、あるはずの状態や実体が無いときはその処理を飛ばして続ける。理由の文字列を外へ出さない |

ドメインエラーをブラウザ側へ伝える経路は NTF-04 だけである。戻り値・例外・専用の通知を作らない。

## 6. docs/bridge-protocol.md の改訂方針（U-23）

| 項目 | 方針 |
|---|---|
| 後方互換性のレベル | 破壊変更。`send_command` の引数が変わり、`ping` 通知に `phase`、`crew` 通知に `kind` が加わる。ただしコアとブラウザ側は同じビルドで配信するため、新旧の併存期間は設けない |
| 時期 | この文書が承認されたあと、`types` と `implement` の前に改める。それまでは、基本設計 2.7 とこの文書を正とし、`bridge-protocol.md` は「フェーズ 1 の記録」とする |
| 改訂後の役割 | メッセージの形の正典。この文書の 2 章と 3 章の表とフィールドの例を移し、1 つの文書にする。この文書の 2・3 章は、改訂後は設計の理由と判定の規則だけを残し、フィールドの表は `bridge-protocol.md` へのリンクにする。2 か所に同じ表を置くと、片方だけ直される |
| 章の構成 | 1 ビルド成果物（WebGPU 用・WebGL2 用の 2 つの出力は `rendering` の決定に合わせる）、2 下令（2.1〜2.3）、3 通知（3.1〜3.2）、4 変更履歴（プロトタイプ → バージョン 2） |
| 削る章 | 旧 4 章「Web 側の音の振る舞い（参考）」。音の振る舞いは `web-audio-*` の詳細設計の担当である |
| 変更履歴に書くこと | `send_command(kind, value)` の廃止、`silent` の値の 1 / 0 から `enabled`、新しい下令 12 種、`ping` と `crew` への項目の追加（`crew` は `kind` と `elapsedSeconds`）、新しい通知 7 種、NTF-02 の間隔 0.2 秒 → 0.1 秒、NTF-02 の `position`、NTF-01 の `goal`、NTF-06 の `torpedoStock`・`decoyStock` |
| 検証 | 2 章と 3 章の例を、ブラウザ側とコアの両方のテストが同じ JSON ファイルとして読む。置き場所は `tests/fixtures/bridge/`（7 章 U-B6） |

## 7. 未解決事項

### 7.1 他グループの確定を待つもの

| # | 事項 | 影響 |
|---|---|---|
| U-B1 | CMD-11〜15 の拒否（DE-12、DE-13）を、無線ログにも通知にも出さない扱いが、`mission` の詳細設計の「要求を受け付けられない（理由）」の使い方と合うか | 2.4、C-13 |
| U-B2 | `classification` の値の一覧と、C-13 の種別名の表（`acoustics-sonar` が決める音源の種別の一覧） | 3.2、3.4 |
| U-B3 | C-05 の「目標を更新した」「海底または氷盤のため目標深度を留めた」の出来事が持つ値（`depth_limited` が要求値と留めた値の両方を使う）。足りなければ `ownship` が足す | 3.4 |
| U-B4 | C-08・C-09 の「発射できない（理由）」「放出できない（理由）」「放送できない（理由）」の列挙値の名前（`vessels-weapons` が決める）。3.4 の `kind` はその値ごとに分けている | 3.4 |
| U-B5 | （解決）失敗の原因は基本設計の更新で NTF-08 に載ることになり、`failureCause` として反映した。結果画面が表示するかは基本設計 2.7 のとおり未決 | NTF-08 |

| U-B10 | （解決）丸めたかどうかは `RangeAdjustment`（範囲内 / 折り返した / 端に丸めた。ownship 2.1〜3.3）として C-05 の `TargetUpdated` に載る。判定は C-12 が使う丸めの関数だけが行い、C-05 は要求に載って届いた値を写す。C-13 は `TargetUpdated` 1 つから `*_adjusted` を組み立てる。C-14 が下令と出来事を対にする処理は要らない。web-hud W-18 の「針路の折り返しの種類」は `heading_adjusted` で解決 | 3.4、C-13 |

### 7.2 人の判断・測ってから決めるもの

| # | 事項 | 影響 |
|---|---|---|
| U-B6 | （解決。基本設計 RL-13）契約の例の JSON ファイルを置く。置き場所は `tests/fixtures/bridge/`（リポジトリ直下）。`commands/` に CMD-01〜17 の正常例と拒否例、`notifications/` に NTF-01〜11 の例を、1 メッセージ 1 ファイル（`cmd-01-heading.json`、`ntf-04-crew-ack-heading.json` の形）で置く。コアは `cargo test`、ブラウザ側は `npm test` が同じファイルを読む。`docs/` には置かない（配信物とドキュメントに混ぜないため）。2・3 章の例は、このファイルと同じ内容にする | 6 章 |
| U-B7 | （解決）一時停止中・任務の開始前・終了後の下令は受け付けない。クルーへの下令は進行中だけ（基本設計 U-08、確定）。2.5 の表を正とする | C-12 |
| U-B8 | （解決）契機と所要時間は基本設計の更新で NTF-07 に載ることになり、`trigger`・`elapsedSeconds` として反映した。C-11 の「任務の状態が変わった」が契機と所要時間を持つ形に直す必要がある（`mission` が確認） | NTF-07 |
| U-B9 | （解決）自艦の位置は NTF-02 の `position`、達成条件の場所は NTF-01 の `areas[].goal` に載せる（基本設計 U-10、確定）。どちらも追加のみで互換 | NTF-01、NTF-02 |
| U-B10 | （解決）魚雷・デコイの残りを NTF-06 の `torpedoStock`・`decoyStock` に載せる（基本設計 U-12、確定）。追加のみ | NTF-06 |
| U-B11 | NTF-02 を 0.1 秒、NTF-06 を 0.5 秒にした場合のフレームレートへの影響。JSON の生成と受け口の呼び出しの費用を、性能試験（基本設計 U-19）で測る | 3.3 |
| U-B12 | `tma_updated` を推定のたびに報告すると、無線ログが 50 件の上限に早く達する。報告の間隔は `acoustics-sonar` が決めた値に従う（要件 9.2 の 13） | 3.4 |
