# 詳細設計: acoustics-sonar（C-04 音響伝搬、C-07 ソナーと目標運動解析）

この文書は `docs/basic-design.md` の 2.3 で決めた C-04 と C-07 の内側を詳細化する。
このシステムに HTTP の API は無い。「API 設計」には、担当コンポーネントが受け付ける要求、出す出来事、持つ状態、答える照会を書く（basic-design 4.1）。
エンティティ名と番号は `docs/conceptual-model.md`（E-01〜E-04、E-09、E-13、E-16、E-19、E-20）に従う。型名は basic-design 2.2 の C-01 の表に従う。

## 1. 担当グループの概要

| コンポーネント | 責務 | 対応 FR |
|---|---|---|
| C-04 音響伝搬 | 音源の雑音が聞き手に届いて探知になるかを判定する。自艦と敵艦を区別しない | FR-007、FR-011（AC-035）、FR-015（音波の到達）、FR-017（AC-046）、FR-018（AC-047）、FR-019（AC-048）、FR-020（AC-049） |
| C-07 ソナーと目標運動解析 | 探知中の目標の一覧を持ち、種別の特定と距離・針路・速力の推定を進める。アクティブソナーの発信と反響を扱う | FR-011（AC-036、AC-090）、FR-012（AC-037）、FR-014（AC-041 の一覧）、FR-015（AC-042、AC-043）、FR-016（AC-044、AC-045） |

報告の文言・役職（AC-036、AC-037、AC-043、AC-044、AC-085〜AC-087、AC-090 の本文）は C-13、通知への載せ方は C-14、サーモクラインの通過の検出（AC-086）は C-05 の担当で、この文書では決めない。

### 1.1 共通の前提

- 時間の進み: 両コンポーネントは、C-01 の `MissionClock` が「進む」のフレームだけ状態を進め、出来事を出す（RL-07、basic-design 1.7）。「止まっている」フレームでは判定もタイマーも動かない（AC-102、INV-14）。進んだ時間は `MissionClock` の `FrameDeltaSeconds` から読む。C-11 の状態は読まない
- 処理の順序: basic-design 1.7 の F3 に従い、C-04 → C-05 → C-07 の順に動く。C-04 の判定が読む自艦の位置と雑音は前フレームの値になり、1 フレームの遅れを許容する。C-07 は C-04 の判定と同じフレームの `Observation` を使い、位置から距離を計算し直さない
- 準備と片付け: 両コンポーネントは basic-design 2.3 の共通の「準備（海域定義を受け取る）」と「片付け」を持つ。片付けでは、組ごとの判定の履歴、目標の一覧、予定していた反響、通知済みの魚雷の記録をすべて消す。再挑戦の開始時に前の任務の目標が残らないようにする（AC-068）
- パニックしない: 実体や部品が無い、座標が有限でない、といった内部の不整合は、その組・その目標の処理を飛ばして続ける（RL-09、SE-11）
- 数値は初期値である。プレイで調整する。調整は定数の変更だけで済むよう、本文の数値は 4.2 の表にまとめて名前を付ける

## 2. API 設計（要求・出来事・状態・照会）

### 2.1 C-04 音響伝搬

#### 2.1.1 部品（実体に付けて使う）

| 部品 | 持つ値 | 付けるコンポーネント |
|---|---|---|
| `SoundSource`（音源） | `NoiseLevel` の雑音、`SourceKind` の音の種別 | C-05（自艦。雑音は毎フレーム C-05 が `own_radiated_noise` で更新する）、C-06（敵艦・民間船・氷山）、C-08（魚雷・デコイ） |
| `Listener`（聞き手） | `ListenerPreset`（しきい値と周囲の雑音の組） | C-05（自艦のソナー）、C-06（敵艦） |
| `RearBaffle`（後方の死角） | `BaffleHalfAngle` と `Distance` の最大距離 | `Listener` を持つ実体のうち死角を持つもの。C-06 が敵原潜に付ける |

- 位置と向きは実体の `Transform` から読む。深度は `Transform` の高さ方向から求め、水上艦は 0 m とする（C-04 は C-03 を通じて海面の位置を引かない）
- 音源の針路と速力は、C-04 が前回の判定時の位置との差と経過時間から求める。艦艇側に速度の部品を要求しない。最初の判定では「なし」になり、次の判定から値が入る
- 聞き手が自艦か敵艦かは区別しない。解釈は C-06・C-07・C-10・C-13 が行う（basic-design 1.3）

#### 2.1.2 `SourceKind`（音の種別の一覧）

要件 9.2 の 13「音源の種別の一覧」は次の 7 つにする。

| 値 | 意味 | 付ける側 |
|---|---|---|
| `Submarine` | 潜水艦（自艦、敵原潜） | C-05、C-06 |
| `SurfaceShip` | 水上艦 | C-06 |
| `Helicopter` | 対潜ヘリ | C-06 |
| `MerchantShip` | 民間船 | C-06 |
| `Iceberg` | 氷山 | C-06 |
| `Torpedo` | 魚雷（自艦のもの、敵のもの） | C-08 |
| `Decoy` | デコイ | C-08 |

雑音源（音響カモフラージュの陰になれる音源。AC-049）は `MerchantShip` と `Iceberg` だけである。

#### 2.1.3 純粋な関数

**F-01 `own_radiated_noise(speed, mode) -> NoiseLevel`**（FR-007、AC-028、AC-029）

- 目的: 自艦の放射雑音を速力と航行モードから求める。Bevy に依存しない関数で、プロトタイプの `radiated_noise` を引き継ぐ
- 入力: `Speed`（符号付き。後進は絶対値で扱う）、`NavigationMode`（通常航行 / 静粛航行。C-05 の列挙）
- 出力: `NoiseLevel`
- 規則: 床 0.05、`|speed| / 30 kt`（1 で頭打ち）の 1.6 乗で床から 1.0 まで増やす。静粛航行は 0.35 倍する（AC-028、AC-029。プロトタイプの値）
- 例: 通常 5 kt は約 0.104、通常 15 kt は約 0.364、静粛 5 kt は約 0.036、通常 30 kt は 1.0
- エラーケース: 範囲外の速力は上限に頭打ちするだけで、エラーにしない。`Speed` は有限の値だけを作れる型なので、有限でない値は届かない（C-01）

**F-02 `evaluate_detection(listener, source, environment) -> DetectionBreakdown`**（FR-011、FR-017〜FR-020）

- 目的: 聞き手 1 つと音源 1 つについて、探知できるかを判定し、その内訳を返す。自艦が聞く場合と敵が聞く場合で同じ関数を使う
- 入力:
  - `listener`: 位置、向き、`ListenerPreset`、`RearBaffle` の有無
  - `source`: 位置、`NoiseLevel`、`SourceKind`、実体
  - `environment`: サーモクラインの深度と `ThermoclineStrength`（C-03 から引いた値）、雑音源の一覧（位置と `NoiseLevel`）、直前の判定が「探知中」だったか（`DetectionState`）
- 出力: `DetectionBreakdown`（下の表）

`DetectionBreakdown` の中身:

| 項目 | 型 | 意味 |
|---|---|---|
| `verdict` | `DetectionVerdict` | `Detected` / `NotDetected(NotDetectedReason)` |
| `signal` | `SignalLevel` | 音源の雑音に距離と層の減衰を掛けた聞き手での大きさ |
| `required` | `DetectionThreshold` | 探知に要る大きさ（しきい値と周囲の雑音と陰の分の合計） |
| `layer` | `LayerRelation` | `SameSide`（同じ側）/ `Separated`（層を挟む） |
| `baffle` | `BaffleRelation` | `NoBaffle`（聞き手に死角が無い）/ `Outside` / `Inside` |
| `masking` | `Masking` | `NotMasked` / `Masked`（雑音源の陰） |

`NotDetectedReason` は `BelowThreshold`（大きさが足りない）、`InsideBaffle`（死角の中）、`OutOfConsideration`（判定の対象にしない距離、または不整合）の 3 つ。

判定の規則（AC-035、AC-046〜AC-049）:

1. 距離 `d` が `CONSIDERATION_RANGE`（10 000 m）を超えるなら `OutOfConsideration`。聞き手の自分自身の組も対象にしない
2. 死角: 聞き手が `RearBaffle` を持ち、聞き手の真後ろの方向と音源の方向の差が `half_angle` 以内で、`d` が最大距離以内なら `InsideBaffle`（AC-048）。ほかの条件にかかわらず探知しない。能動の反響には死角を適用しない
3. 距離による減衰: `attenuated = noise / (1 + (d / REFERENCE_DISTANCE)^2)`
4. 層: 聞き手と音源の深度が層の深度を挟んで反対側にあれば `Separated`。`attenuated` に `(1 − strength)` を掛ける（AC-047）
5. 陰: 音源から `MASKING_RANGE`（600 m）以内にいる雑音源（音源自身を除く）ごとに `masker_noise × MASKING_GAIN × (1 − d_m / MASKING_RANGE)` を求め、合計を周囲の雑音に足す（AC-049）。合計が `MASKED_ENTER`（0.02）以上のとき `Masked` とする
6. 探知の条件: `signal ≥ required`、`required = ListenerPreset のしきい値 + AMBIENT_NOISE + 陰の合計`
7. 履歴: 直前に探知中だった組は、`signal ≥ required × LOSS_RATIO`（0.8）の間は探知中のままにする。境界での出入りの繰り返しを防ぐ

単調性（`proptest` の対象。tech-spec）: ほかの条件が同じなら、`noise` が大きいほど、`d` が小さいほど `Detected` になりやすい（AC-035）。`strength` が大きいほど層を挟んだ組は探知されにくい。

エラーケース:

| ケース | 結果 |
|---|---|
| 位置・向きが有限でない | `NotDetected(OutOfConsideration)`。SE-11 として開発者向けの記録に出す |
| `d = 0` | 減衰の式が有限なので通常どおり判定する（死角は方向が定まらないため `Outside` とする） |
| 層の情報が無い海域 | `strength = 0` とみなし `SameSide` として扱う（C-03 が「層なし」を返す場合） |

#### 2.1.4 判定の実行と出来事

**S-01 `detection_system`**（毎フレーム、任務の時計が進んだとき）

- 全ての `Listener` と全ての `SoundSource` の組（聞き手自身を除く）に `evaluate_detection` を呼び、組ごとの `PairState`（探知中か、死角の中か、陰の中か）を更新する。状態が変わった組だけ、次の出来事を出す
- 組の数が増えたときの性能は未解決事項 U-A9 に書く

| 出来事 | 載せるもの | 契機 |
|---|---|---|
| `SourceDetected` | 聞き手の実体、音源の実体、`Bearing`（聞き手から見た方位） | 組が探知中になった |
| `SourceLost` | 聞き手の実体、音源の実体 | 組が探知中でなくなった |
| `SourceEnteredBaffle` | 聞き手の実体、音源の実体 | 音源が聞き手の死角に入った |
| `SourceLeftBaffle` | 聞き手の実体、音源の実体 | 音源が聞き手の死角から出た |
| `SourceMasked` | 聞き手の実体、音源の実体 | 音源が雑音源の陰に入った |
| `SourceUnmasked` | 聞き手の実体、音源の実体 | 音源が雑音源の陰から出た |

- 出来事には距離を載せない。距離は照会（2.1.5）で C-07 だけが引く（RL-03。C-13・C-14 が C-04 の出来事から未探知の目標の位置を読めないようにする）
- 解釈の例: 聞き手が敵艦で音源が自艦の `SourceDetected` は「敵に探知された」（AC-085）、聞き手が敵艦で音源が自艦の `SourceEnteredBaffle` は「自艦が敵艦の死角に入った」（AC-087）。この解釈は C-13 が行う
- 死角の出入りは、音源の探知とは別に、位置の関係だけで出す。出入りの判定にも履歴を持たせる（角度 +3°、距離 +10 % を超えて外れたときに出る）
- エラーケース: 部品の欠けた実体は、その組を飛ばす（SE-11）。ドメインエラーは無い

型での表し方（コードは CR-015）: 上の 6 つの出来事は、場合ごとの型（`SourceDetected`・`SourceLost`・`SourceEnteredBaffle`・`SourceLeftBaffle`・`SourceMasked`・`SourceUnmasked`）にする。共通の trait は `DetectionFact`（`deliver`）で、出来事は出した順に `Vec<Box<dyn DetectionFact>>` へ溜める。読む側（C-06・C-07・C-13・C-10 など）は、場合ごとにメソッドを 1 つ持つ受け手の trait `DetectionReceiver`（`source_detected`・`source_lost`・`source_entered_baffle`・`source_left_baffle`・`source_masked`・`source_unmasked`。既定の実装なし）を実装し、使わない場合は空の実装を書く。出来事に距離を載せない規則（RL-03）は、型の項目に距離を置かないことで保つ。判定の結果（`DetectionVerdict`）は、場合ごとの型にせず、`Detected` と `NotDetected(NotDetectedReason)` の列挙のまま残した。判定の結果は C-04 の評価の中で作って読むだけで、他のコンポーネントへ出す出来事ではないため、受け手の trait を作る意味が無いからである。

#### 2.1.5 照会

| ID | 照会 | 入力 | 出力 | 使う側 |
|---|---|---|---|---|
| Q-01 | `breakdown` | 聞き手の実体、音源の実体 | `Option<DetectionBreakdown>`（直近の判定の内訳。組が無ければ `None`） | C-10（サーモクライン・バッフル・音響カモフラージュを「使った」と数える条件）。C-13 は使わない（basic-design 1.8） |
| Q-02 | `observe` | 聞き手の実体、音源の実体 | `Option<Observation>` | C-07 のみ |
| Q-03 | `active_echo_candidates` | 発信した聞き手の実体 | `Vec<EchoCandidate>` | C-07 のみ |
| Q-04 | `listeners_with_baffle_containing` | 音源の実体 | `Vec<Entity>`（その音源を死角の中に置いている聞き手） | C-07 のみ |

- `Observation`: `Bearing`（方位）、`Distance`（真の距離）、音源の `Option<Heading>` の針路、`Option<Speed>` の速力、`SourceKind`。真の値を含むので、C-07 の外へ出さない（RL-03）
- `EchoCandidate`: 音源の実体、`Bearing`、`Distance`、`SourceKind`。条件は次のとおり（AC-043、FR-015 の「音波が届く距離」）
  - 距離が `ACTIVE_RANGE`（3 000 m）以内。層を挟む場合は `ACTIVE_RANGE × (1 − 0.5 × strength)` に縮める
  - `SourceKind` が `Submarine`、`SurfaceShip`、`MerchantShip`、`Iceberg` のどれか。`Helicopter`（海面の上）、`Torpedo`、`Decoy` は反響を返さない
  - 死角は適用しない
- 入力の実体が存在しない、または部品が無いとき、Q-01・Q-02 は `None`、Q-03・Q-04 は空の一覧を返す（SE-11。パニックしない）

#### 2.1.6 準備と片付け

| 名前 | 内容 |
|---|---|
| 準備 | 海域定義を受け取り、`PairState` の入れ物を空で作る。C-04 は海域定義の個別の値を使わない |
| 片付け | `PairState` と、音源ごとの前回位置を消す。部品そのものは各コンポーネントが片付ける |

### 2.2 C-07 ソナーと目標運動解析

#### 2.2.1 要求

**R-01 アクティブソナーの発信**（CMD-06 → C-12 → C-07。FR-015、FR-016）

- 目的: 自艦のアクティブソナーを 1 回発信する（AC-042）
- 要求の中身: なし。値は載せない。C-12 の「値を使わない下令は、値が何であっても受け付ける」に従う（basic-design 3.2 のチェック 5）
- 処理:
  1. `PingEmitted` を出す
  2. 自艦の聞き手に対し Q-03 で反響の候補を求め、距離ごとに `EchoDelay = 2 × 距離 / 1500 m/s` 後に返す予定を積む。予定の時刻は任務の時計で数える
  3. Q-04 で、自艦を死角の中に置いている聞き手の一覧を求め、反響の予定の中にその聞き手の実体が含まれるものに「背後からの照射」の印を付ける（AC-044）。一覧が空なら印は付けない（AC-045）
  4. 予定の時刻になったら `EchoReturned` を出し、印のある予定は続けて `RearIlluminationJudged` を出す
- 反響の距離の誤差: 真の距離に ±2 %（目標ごとに固定の偏り）を載せる。方位は真の方位に ±1° を載せる
- 反響した相手は、探知中の一覧に `ActiveEcho` として入れ、`ECHO_HOLD`（10 秒）の間は探知中として扱う（魚雷の目標に選べる）。パッシブで探知している間はその探知を優先する
- エラーケース:

| ケース | 結果 |
|---|---|
| 反響の候補が 0 件 | 反響の出来事は出ない。ドメインエラーではなく、「受付（効果なし）」に当たる通常の結果として扱う。報告するかは未解決事項 U-A6 |
| 予定の途中で音源の実体が消えた（撃沈など） | その予定を捨てる（SE-11 に当たらない通常の動作） |
| 自艦の実体が無い | 何もしない（SE-11） |
| 発信を連続して受けた | 全て受け付ける。発信の間隔の制限は設けない（U-A10） |
| 任務の状態が受け付けない状態 | C-12 が DE-14 で拒否する。C-07 には届かない |

#### 2.2.2 状態

**探知中の目標の一覧 `TrackedTargets`**（E-09。C-14 が NTF-06 の材料として、C-08 が魚雷の入口の確認で読む）

各目標（`TrackedTarget`）が持つもの:

| 項目 | 型 | 意味 |
|---|---|---|
| `id` | `TargetId` | 目標の ID。ブラウザ側へ出す値（CMD-07 で戻ってくる） |
| `bearing` | `Bearing` | 自艦から見た方位。探知中は毎フレーム更新する |
| `kind` | `TargetKind` | `Unidentified` / `Submarine` / `SurfaceShip` / `MerchantShip` / `Iceberg`。特定前と、デコイは `Unidentified` |
| `origin` | `DetectionOrigin` | `Passive` / `ActiveEcho` |
| `estimate` | `TargetEstimate` | 推定。下の表 |
| `confidence` | `EstimateConfidence` | 推定の確からしさ 0〜1 |

`TargetEstimate`:

| 項目 | 型 |
|---|---|
| `position` | `Option<EstimatedPosition>` |
| `course` | `Option<Heading>` |
| `speed` | `Option<EstimatedSpeed>` |

推定がまだ無い項目は `None` とする。0 や空の値で表さない（RL-05）。

- 魚雷（`SourceKind::Torpedo`）は一覧に入れない。探知した魚雷は `TorpedoInbound` だけで伝える
- 一覧に載せる最大数は `MAX_TRACKED_TARGETS`（32）。超えた新しい目標は一覧に入れず、SE-11 として開発者向けの記録に出す（U-A9）
- 一覧は、探知を失った目標（概念モデル E-09 の「失探」）を取り除く。目標の ID と音源の対応、最後に推定した位置、観測時間は、任務の間は消さない。再び探知したときは同じ `TargetId` に戻す（INV-34）。失探の間の推定値を持ち続けるかは概念モデルで未決（U-CM-04）なので、観測時間だけを `RESUME_RATIO` で減らして持ち、推定値は再探知まで公開しない。

**目標の ID の付け方**: 音源が最初に探知（または反響）されたとき、C-07 が 1 から順に `TargetId` を割り当てる。音源の実体の番号をそのまま使わない（basic-design 1.8。探知していない艦の存在を数からも漏らさないため）。ほかのコンポーネントは、目標の ID と音源の実体が同じ値だとは仮定しない。

#### 2.2.3 推定の進め方（FR-012、AC-037）

プレイヤーの操作なしに進める。推定は真の値に誤差を載せて作る擬似的な方式とし、方位だけを手がかりにした逆算は行わない。

- 観測時間 `t`: その目標を連続して探知している任務の時計の時間。探知を失ったあとに再び探知したときは、`t` を `RESUME_RATIO`（0.5）倍にして続ける
- `EstimateConfidence` = `min(t / FULL_ESTIMATE_TIME, 1)`。`FULL_ESTIMATE_TIME` は 90 秒。`ActiveEcho` の目標は、反響の時点で `ECHO_CONFIDENCE`（0.8）以上から始める
- 最初の推定は、`t` が `FIRST_ESTIMATE_TIME`（20 秒）に達した時点で `position`・`course`・`speed` が同時に入る。反響の目標は `position` だけ反響の時点から入り、`course` と `speed` は `t` が 20 秒に達してから入る
- 誤差（`confidence = q`）:

| 項目 | 誤差の大きさ |
|---|---|
| 距離 | 真の距離の ±(50 % → 8 %)。`q = 0` の 50 % から `q = 1` の 8 % へ直線で小さくする |
| 針路 | ±(60° → 8°) |
| 速力 | ±(6 kt → 1 kt) |

- 誤差の向きは、目標ごとに `TargetId` から決めた固定の値（−1〜1 の 3 つ）に大きさを掛けて求める。毎フレームの乱数は使わない。推定がフレームごとにぶれず、テストが決定的になる
- 位置の推定: 自艦の位置から、方位と「真の距離 × (1 + 距離の誤差)」の方向に置く
- 報告の間隔: `EstimateUpdated` は最初の推定の時点で 1 回、その後は `ESTIMATE_REPORT_INTERVAL`（30 秒）ごとに 1 回出す（要件 9.2 の 13「報告の間隔」）。状態の推定値は毎フレーム更新する
- 種別の特定: 連続して探知した時間が `IDENTIFICATION_TIME`（8 秒）に達したとき、`kind` を音源の `SourceKind` に対応する値にして `TargetAcquired` を出す。`Decoy` は特定せず `Unidentified` のままにする。`Helicopter` は `SurfaceShip` として扱う（ブラウザ側に出す種別を 4 つに絞る）。特定前に探知を失った目標には `TargetAcquired` を出さない

#### 2.2.4 出来事

| 出来事 | 載せるもの | 契機 |
|---|---|---|
| `TargetAcquired` | `TargetId`、`Bearing`、`TargetKind` | 新しい目標の特定が済んだ（`IDENTIFICATION_TIME` を経過した）。AC-036 |
| `TargetLost` | `TargetId`、最後に推定した `Option<EstimatedPosition>` | 探知中の一覧から外れた。C-08 が魚雷を最後の位置へ向かわせるのに使う（AC-093） |
| `TorpedoInbound` | `Bearing` | 自艦に向かう魚雷を探知した。1 本につき 1 回。AC-090 |
| `EstimateUpdated` | `TargetId` | 推定を報告する時点になった（上の間隔）。AC-037 |
| `PingEmitted` | なし | 発信した瞬間。NTF-05 の「発信」の材料。AC-042、AC-039 |
| `EchoReturned` | `TargetId`、`Bearing`、`Distance` | 反響が戻った。AC-043、NTF-05 の「反響」の材料 |
| `RearIlluminationJudged` | `TargetId` | 背後からの照射と判定した。反響の戻りと同時に出す。AC-044 |

- 自艦に向かう魚雷の判定: 魚雷の針路と、魚雷から自艦への方位の差が `INBOUND_ANGLE`（25°）以内で、距離が縮まっているとき。針路が「なし」の最初の判定では出さず、次の判定で出す
- 探知中の魚雷が自艦に向かっていなければ、何も出さない
- `RearIlluminationJudged` の `TargetId` は、死角の中に自艦を置いている敵艦を指す。その敵艦が反響を返さなかった（`ACTIVE_RANGE` の外）場合は出さない。AC-044 の「判定」は発信の時点で行い、報告できる状態になる反響の戻りの時点で出す
- ブラウザ側へ「背後からの照射」を指示する下令は設けない（security-policy 3.4。CMD-06 に値が無い）

型での表し方（コードは CR-015）: 2.2.4 の出来事は、2.1.4 と同じ決まりで、場合ごとの型 7 個（`TargetAcquired`・`TargetLost`・`TorpedoInbound`・`EstimateUpdated`・`PingEmitted`・`EchoReturned`・`RearIlluminationJudged`）と、共通の trait `SonarFact`（`deliver`）にする。受け手の trait は `SonarReceiver`（場合ごとにメソッド 1 つ、既定の実装なし）で、出来事は出した順に `Vec<Box<dyn SonarFact>>` へ溜める。

#### 2.2.5 照会

| ID | 照会 | 入力 | 出力 |
|---|---|---|---|
| Q-05 | `is_tracking` | `TargetId` | `bool`（探知中か。反響の保持中を含む）。C-08 が DE-07 の確認に使う |
| Q-06 | `source_of` | `TargetId` | `Option<Entity>`（探知中のときだけ音源の実体。失探中・未知の ID は `None`）。C-08 が魚雷の誘導先を決めるために使う。`None` は目標の探知を失ったものとして扱う（AC-093） |
| Q-07 | `target_of` | 音源の `Entity` | `Option<TargetId>`（探知中の目標のときだけ。それ以外は `None`）。C-13 が basic-design 1.8 の確認（探知中の目標だけを報告にする）に使う |

- Q-06・Q-07 が返す実体から、R3 は真の位置を読まない（basic-design 2.3 C-07）。C-07 は実体の番号から `TargetId` を作らず、対応表で引く
- ブラウザ側から渡された `TargetId` は信用しない。一覧に無い ID は `false` / `None` を返す（security-policy 3.4）

#### 2.2.5.1 目標の種別 `TargetKind` の値の一覧（`bridge` U-B2、`web-hud` W-02 への回答）

NTF-06 の目標の `classification` と、`TargetAcquired` の種別は、次の 5 値だけを使う。これ以外の値は出さない。JSON での綴りは `bridge` が決める。

| 値 | 意味 | 元になる `SourceKind` |
|---|---|---|
| `Unidentified` | 特定前、またはデコイ（特定しない） | 特定前の全て、`Decoy` |
| `Submarine` | 潜水艦（敵原潜） | `Submarine` |
| `SurfaceShip` | 水上艦と対潜ヘリ | `SurfaceShip`、`Helicopter` |
| `MerchantShip` | 民間船 | `MerchantShip` |
| `Iceberg` | 氷山 | `Iceberg` |

- 魚雷は一覧に入れないため、種別の値を持たない
- 特定前の目標も一覧には載るので、ブラウザ側は `Unidentified` を表示できる値として扱う
- 値の追加が要るときは、このグループが 2.2.5.1 を更新し、`bridge` と `web-hud` へ知らせる

型での表し方（change-design branching の CR-002、コードは CR-006・CR-008）: 上の表は、値を持たない列挙の値の一覧として残す。値ごとに引く値は、表の列として持つ。

| `TargetKind` の値 | 元になる `SourceKind`（`SourceKind` から引く `const` の表） | JSON の名前を引く先 |
|---|---|---|
| `Unidentified` | 特定前の全て、`Decoy` | bridge.md 3.2 の「型での表し方」の表（`classification`）。内側の層はこの名前を持たない |
| `Submarine` | `Submarine` | 同上 |
| `SurfaceShip` | `SurfaceShip`、`Helicopter` | 同上 |
| `MerchantShip` | `MerchantShip` | 同上 |
| `Iceberg` | `Iceberg` | 同上 |

- 表は宣言順の添字で引く。表の長さは値の数で固定し、値と行の対応は、値ごとに期待する中身を網羅の `match` で書いたテストと、表を引いた結果を全部の値で比べて確かめる
- 探知の種類（`DetectionOrigin`）、追跡の状態（`TrackState`）、位置の確かさ（`Fix`）、種別の特定（`Identification`）、後方の印（`RearMark`）も、値を持たない列挙で、値ごとの処理は表で引く。2 つの列挙の組で分ける処理は 2 次元の表にする

#### 2.2.6 準備と片付け

| 名前 | 内容 |
|---|---|
| 準備 | 海域定義を受け取り、空の一覧と空の予定を作る。`TargetId` の次の番号を 1 に戻す |
| 片付け | 一覧、音源と `TargetId` の対応、反響の予定、通知済みの魚雷の記録を消す |

### 2.3 ブリッジとの対応

| ブリッジ | このグループでの扱い |
|---|---|
| CMD-06 アクティブソナーの発信 | C-12 が R-01 へ渡す。形と JSON は `bridge` が決める |
| CMD-07 魚雷の目標の指定 | 受け口は C-08。C-07 は Q-05 で探知中かを答える |
| NTF-02 自艦の状態（放射雑音） | 値は C-05 が `own_radiated_noise` で作る。C-14 が載せる |
| NTF-05 アクティブソナーの発信と反響 | `PingEmitted`、`EchoReturned` を C-14 が組み立てる |
| NTF-06 戦術の状況 | `TrackedTargets` を C-14 が読む。C-06 の位置は読まない（RL-03） |
| NTF-04 クルーの報告 | C-13 が、C-04 の `SourceDetected` などと C-07 の出来事から作る。役職・種類・本文は `bridge` が決める |

## 3. 内部インターフェイス詳細（呼び出し契約）

| 呼ぶ側 | 呼ぶ先 | 契約 |
|---|---|---|
| C-05 | C-04 `own_radiated_noise` | 自艦の `SoundSource.noise` を毎フレーム更新するために呼ぶ。F3 の順で C-04 の判定のあとになるので、判定は前フレームの雑音を読む |
| C-05 / C-06 / C-08 | C-04 部品 | 実体を生成するときに `SoundSource`・`Listener`・`RearBaffle` を付ける。後から外すのは実体を消すときだけ |
| C-04 | C-03 | 毎フレーム、サーモクラインの深度と `ThermoclineStrength` を 1 回引く（組ごとには引かない）。「層なし」が返る場合の扱いは 2.1.3 |
| C-07 | C-04 Q-02、Q-03、Q-04 | 2.1.5 のとおり。真の距離・針路・速力を受け取るが、外へ出さない |
| C-07 | C-04 の出来事 | `SourceDetected`・`SourceLost` のうち、聞き手が自艦（C-05 の印）のものだけを読む。敵艦が聞き手のものは読まない |
| C-07 | C-05 | 自艦の位置を読む（反響の遅れの起点、推定位置の起点）。自艦の聞き手の実体は C-05 の印で引く |
| C-08 | C-07 `is_tracking`、`source_of`、`TrackedTargets` | 魚雷の発射と目標指定の入口の確認、誘導先の音源の取得。ブラウザ側の ID をそのまま信じない。`source_of` が `None` なら探知を失ったものとして扱う |
| C-13 | C-07 `target_of` | 敵艦に関する報告が探知中の目標についてかを確かめる（basic-design 1.8） |
| C-10 | C-04 Q-01、出来事 | 戦術の「使った」の条件に使う。条件の定義は C-10 |
| C-10 | C-07 `RearIlluminationJudged` | 背後からの照射の種類を数える |
| C-13 | C-04・C-07 の出来事 | 報告にする。出来事に載っていない値（距離など）を C-04 の照会で引かない |
| C-14 | C-07 `TrackedTargets`、`PingEmitted`、`EchoReturned` | 通知を組み立てる |

呼び出しの規則:

- 出来事の順序は、同じフレームの中で C-04 → C-07 の順になる。C-07 は同じフレームの C-04 の出来事を読む
- 任務の時計は C-01 の `MissionClock` を読む。「止まっている」フレームは何もしない（RL-07）。値が 0 かどうかでは判定しない（RL-05）

## 4. 型と制約

tech-spec の「型の制約チェック」に従い、引数・戻り値・フィールドは値の型の名前で書く。`types` がこの表から型と生成関数を作る。
「C-01」と書いた型の名前は basic-design 2.2 の表に合わせた。制約の細部・生成関数は `ownship` が決める（U-A1）。

### 4.1 値の型

| 型 | 制約 | 出典 | 置き場所 |
|---|---|---|---|
| `NoiseLevel` | 有限、0 以上 1 以下 | basic-design 2.2（雑音の大きさ 0〜1）、AC-028 | C-01 |
| `Bearing` | 有限、0° 以上 360° 未満（360° は 0°） | AC-011 の針路の範囲と同じ折り返し | C-01 |
| `Distance` | 有限、0 m 以上 | basic-design 2.2 | C-01 |
| `Heading` | 有限、0° 以上 360° 未満（北が 0、時計回り）。針路に使う | basic-design 2.2 | C-01 |
| `Speed` | 有限、前進が正の kt。音源の速力と `own_radiated_noise` の入力に使う。下令の範囲（−5〜30 kt）は C-05 の `SpeedOrder` が持ち、この型には持たせない | basic-design 2.2 | C-01 |
| `Seconds` | 有限、0 以上（時間の長さ） | basic-design 2.2 | C-01 |
| `MissionClock` | 「進む（`FrameDeltaSeconds`）」/「止まっている」 | basic-design 1.7 | C-01 |
| `TargetId` | 1 以上の整数。任務ごとに 1 から順に C-07 が割り当てる。「なし」は `Option` で表す | conceptual-model E-09・INV-34、basic-design 2.2 | C-01 |
| `HorizontalPosition` | 海域の中心を原点にした東・北の距離（m）。有限 | basic-design 2.2 | C-01 |
| `EstimatedSpeed` | 有限、0 kt 以上（推定した目標の速力。後進を表さない） | 本文 2.2.3 | `src/units.rs`（C-07 が `pub use` で再公開） |
| `LayerStrength`（旧称 `ThermoclineStrength`） | 有限、0 以上 1 以下（探知を妨げる強さ。1 で完全に遮る） | requirements 12 章 E-13、basic-design 2.3 C-03 | `src/units.rs`（C-03 が `pub use` で再公開。`ocean-scenario` が確定） |
| `SignalLevel` | 有限、0 以上 1 以下 | 本文 2.1.3 | `src/units.rs`（C-04 が `pub use` で再公開） |
| `DetectionThreshold` | 有限、0 より大きく 1 以下 | 本文 2.1.3、要件 9.2 の 13・16 | `src/units.rs`（C-04 が `pub use` で再公開） |
| `BaffleHalfAngle` | 有限、0° より大きく 90° 以下 | 本文 2.1.3、要件 9.2 の 17 | `src/units.rs`（C-04 が `pub use` で再公開） |
| `EstimateConfidence` | 有限、0 以上 1 以下 | 本文 2.2.3 | `src/units.rs`（C-07 が `pub use` で再公開） |
| `EstimatedPosition` | 推定した水平位置。有限。真の位置（`HorizontalPosition`・`Position`）とは別の型にし、推定を通さない代入を型で防ぐ。通知への載せ方（自艦からの `HorizontalOffset`）は C-14 が変換する | 本文 2.2.3、conceptual-model E-09、basic-design 2.2 | C-07 |
| `EchoDelay` | 有限、0 より大きい秒 | 本文 2.2.1 | `src/units.rs`（C-07 が `pub use` で再公開） |

上の表で置き場所を `src/units.rs` とした型は、定義を 1 か所（C-01 のファイル）にまとめた。C-03・C-04・C-07 の各モジュールは `pub use` で再公開するので、各モジュールの公開の名前は変わらない。

### 4.2 列挙と定数

列挙（状態は列挙で持つ。値の中身から推し量らない。RL-05）:

`SourceKind`（7 値）、`ListenerPreset`（`OwnSonar` / `EnemySubmarine` / `EnemySurfaceShip` / `EnemyHelicopter`）、`DetectionVerdict`、`NotDetectedReason`（3 値）、`LayerRelation`、`BaffleRelation`、`Masking`（旧称 `MaskingRelation`。`src/units.rs` の既存の `Masking` に統合）、`TargetKind`（5 値）、`DetectionOrigin`（2 値）、`NavigationMode`（C-05）。

型での表し方（change-design branching の CR-002、コードは CR-006）: 値を持たない列挙は残し、値ごとの定数と結果（`ListenerPreset` ごとのしきい値、バッフルの角度と距離など）は、宣言順の添字で引く `const` の表にする。`LayerRelation`・`BaffleRelation`・`Masking` のように、2 つの列挙の組で結果が決まる処理は、2 次元の表（全部の組を 1 回ずつ引くテスト付き）にする。下の定数の表が、`const` の表の期待する値の出典になる。`DetectionVerdict` は、場合ごとの型にせず列挙のまま残した（理由は 2.1.4 の「型での表し方」）。

定数（初期値。要件 9.2 の 13・15・16・17 でこのグループが決める項目）:

| 定数 | 値 | 意味 |
|---|---|---|
| `REFERENCE_DISTANCE` | 1 500 m | 減衰が半分になる距離 |
| `CONSIDERATION_RANGE` | 10 000 m | 判定の対象にする最大距離 |
| `AMBIENT_NOISE` | 0.01 | 周囲の雑音（全海域で共通） |
| しきい値 `OwnSonar` | 0.015 | 自艦のソナー |
| しきい値 `EnemySubmarine` | 0.020 | 敵原潜 |
| しきい値 `EnemySurfaceShip` | 0.025 | 敵水上艦 |
| しきい値 `EnemyHelicopter` | 0.030 | 対潜ヘリ |
| `LOSS_RATIO` | 0.8 | 探知を失う境界の係数 |
| `MASKING_RANGE` | 600 m | 雑音源の陰になる距離 |
| `MASKING_GAIN` | 0.5 | 雑音源の雑音を周囲の雑音に足す割合 |
| `MASKED_ENTER` | 0.02 | `Masked` とみなす足し分 |
| バッフル（敵原潜） | 半角 30°、最大距離 1 500 m | 真後ろから左右 30°（合わせて 60°） |
| `ACTIVE_RANGE` | 3 000 m | アクティブソナーの届く距離 |
| 音速 | 1 500 m/s | 反響の遅れの計算 |
| `FIRST_ESTIMATE_TIME` | 20 秒 | 最初の推定が出るまで |
| `FULL_ESTIMATE_TIME` | 90 秒 | 推定の精度が上限になるまで |
| `ESTIMATE_REPORT_INTERVAL` | 30 秒 | 推定の報告の間隔 |
| `IDENTIFICATION_TIME` | 8 秒 | 種別の特定までの探知時間 |
| `ECHO_HOLD` | 10 秒 | 反響した目標を探知中に残す時間 |
| `ECHO_CONFIDENCE` | 0.8 | 反響の時点の確からしさ |
| `INBOUND_ANGLE` | 25° | 自艦に向かう魚雷とみなす角度 |
| `MAX_TRACKED_TARGETS` | 32 | 探知中の一覧の最大数 |

自艦の後方の死角、水上艦・対潜ヘリの死角は、初期値では設けない（要件 6.4 で未確定。U-A5）。

探知される距離の目安（`EnemySubmarine`、層なし、陰なし、`required` = 0.03。FR-017 の「探知される距離」）:

| 自艦の状態 | `NoiseLevel` | 探知される距離の目安 |
|---|---|---|
| 通常 30 kt | 1.0 | 約 8 500 m |
| 通常 15 kt | 約 0.364 | 約 5 000 m |
| 通常 5 kt | 約 0.104 | 約 2 400 m |
| 通常 0 kt | 0.05 | 約 1 200 m |
| 静粛 5 kt | 約 0.036 | 約 700 m |
| 静粛 0 kt | 約 0.018 | 探知されない（床の雑音が 0.03 を下回る） |

## 5. エラーケースの整理

basic-design 3 章の一覧のうち、このグループが判定するドメインエラー（DE）は無い。C-07 の発信は常に受け付け、魚雷の目標の確認（DE-07）は C-08 が Q-05 を使って行う。

| ケース | 種別 | 規則 | 動作 |
|---|---|---|---|
| 実体・部品・自艦が無い | システム（SE-11） | 3.3 | その組・その要求の処理を飛ばして続ける。開発者向けの記録にだけ出す |
| 座標・向きが有限でない | システム（SE-11） | 3.3、RL-09 | 探知しない扱いにして続ける |
| 一覧の上限を超えた | システム（SE-11） | 3.3 | 新しい目標を入れず続ける |
| 発信しても反響が無い | （エラーではない） | 3.2「受付（効果なし）」に当たる | 出来事を出さない。報告するかは U-A6 |
| 一覧に無い `TargetId` の照会 | （エラーではない） | — | `false` を返す |

このグループ独自の新しいエラー形式は設けない。ブラウザ側へエラーを伝える経路も作らない（3.2）。

## 6. 未解決事項

| # | 事項 | 解決の契機 |
|---|---|---|
| U-A1 | 4.1 で「C-01」とした型の制約の細部と生成関数は `ownship` が確定する。違いが出たらこの表を合わせる | `ownship` の確定後 |
| U-A2 | 解決済み。目標の ID と音源の実体の照会（Q-06、Q-07）を 2.2.5 に足した | — |
| U-A3 | 解決済み。再探知で同じ `TargetId` に戻す（conceptual-model INV-34）。失探の間の推定値を持ち続けるか（U-CM-04）だけが未決で、2.2.2 では観測時間だけを持つ形にした | — |
| U-A4 | 解決済み。任務の時計は C-01 の `MissionClock` を読む（basic-design 1.7） | — |
| U-A5 | 自艦の後方の死角、水上艦・対潜ヘリの死角を設けるか（要件 6.4 の未確定、9.2 の 17）。設ける場合は `ListenerPreset` ごとに `RearBaffle` を足すだけでよい | 人の判断 |
| U-A6 | 発信しても反響が無かったときに報告するか。探知を失ったときと、種別を特定できない目標の報告（要件 9.2 の 13）。C-07 は `TargetLost` を出し、`Unidentified` の `TargetAcquired` を出す。報告の有無と文言は C-13 | `bridge` |
| U-A7 | アクティブソナーの発信が自艦の被探知に与える影響（要件 9.2 の 15）。現在は与えない。与える場合は、発信の間だけ自艦の `SoundSource` の雑音を上げる要求が C-05 に要る | 人の判断 |
| U-A8 | 背後からの照射が敵艦に与える効果（basic-design U-09）。C-07 は判定の出来事 `RearIlluminationJudged` を出すところまでで、効果は決めない。効果を持たせる側（C-06）が出来事を読む | 人の判断 |
| U-A9 | 同時に動かす艦艇・魚雷・デコイの最大数（basic-design U-20）。組の数は聞き手数 × 音源数で増えるため、`MAX_TRACKED_TARGETS` と `CONSIDERATION_RANGE` の見直しの材料にする。距離による事前の絞り込みを入れる余地がある | 数の確定後、性能の計測後 |
| U-A10 | アクティブソナーの発信の最小間隔を設けるか。要件に無いため設けていない。連続して発信すると予定が増える（上限は 1 回につき反響の候補数） | 人の判断 |
| U-A11 | 4.2 の定数はプレイで調整する値である。海域ごとの `AMBIENT_NOISE` の差は、海域定義（C-02）が持つ値には含まれていないので、設けていない | プレイテスト後 |
| U-A12 | TMA の報告を担当する役職、報告の種類の値（要件 9.2 の 13）。`EstimateUpdated` を何の報告にするかは `bridge` が決める | `bridge` |
| U-A13 | 反響を返す音源の範囲（概念モデル U-CM-07）。2.1.5 は潜水艦・水上艦・民間船・氷山を返し、ヘリ・魚雷・デコイを返さないと決めている。変わったら `ACTIVE_RANGE` の候補条件だけを直す | 人の判断 |
