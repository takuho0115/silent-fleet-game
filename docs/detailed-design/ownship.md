# 詳細設計: ownship（C-01 値と単位、C-05 自艦）

入力は `docs/basic-design.md`、`docs/requirements.md`、`docs/tech-spec.md`、プロトタイプの `src/units.rs`・`src/submarine/control.rs`・`src/submarine/arrival.rs` である。
概念モデルは `docs/conceptual-model.md`（E-01 自艦、INV-21〜28）に合わせた。型名は basic-design 2.2 の C-01 の表を正とする。

このシステムに HTTP の API は無い。「API 設計」には、C-05 が受け付ける要求と出す出来事を書く（basic-design 4.1）。
エラーは basic-design 3 章の ID（DE・SE）で参照し、理由は列挙値、伝え方は出来事の経路だけにする。

## 1. 担当グループの概要

| コンポーネント | 設計する内容 | 対応 FR |
|---|---|---|
| C-01 値と単位 | 値の型と、作るときの検査 | 全 FR の値（特に FR-004、FR-005、FR-007） |
| C-05 自艦 | 目標値・自動操艦・到達・静粛航行・内部で適用する作用・通過と接触の出来事・準備と片付け | FR-004、FR-005、FR-006、FR-007（音源の面）、FR-018（通過の検出）、FR-026（海流）、FR-027（氷盤）、FR-030、FR-032（トリム） |

このグループが決める値（basic-design 4.2）:

- 接触の出来事に載せる量（要件 9.2 の 23）: 相手の実体と、接触したときの速さ（OS-EV-07）。C-05 は大きさのしきい値を持たず、喪失とみなす条件は `mission` が決める
- 目標深度を海底・氷盤から空ける間隔（要件 9.2 の 31）: 初期値 30 m。実機の挙動で確かめる（4 章 U-OS-01）

## 2. API 設計（C-05 の要求と出来事）

### 2.1 共通の規則

- 要求は ECS のメッセージで受ける。送るのは C-12 だけである（RL-06 のとおり、自艦の動きを変える入口はこの 2 種類の要求だけ）
- 要求に載る値は、C-12 が C-05 の定義（3.3）で丸めた型付きの値である。C-05 は受け取った値を再検査し、不正でもパニックさせない（RL-09）
- C-05 は拒否を出さない。範囲外の値は C-12 が調整して受け付け（DE-04）、C-05 が調整して受け付けるのは DE-05 と DE-06 である
- 範囲外を丸めたかどうかは、C-12 が 3.3 の丸めの関数から得た `RangeAdjustment` を OS-REQ-01〜03 に載せて渡し、C-05 は `TargetUpdated` にそのまま写すだけである。C-05 は値の範囲を見て丸めたかどうかを判定しない（判定は 3.3 の関数だけ。basic-design の C-12 と C-05 の境界を変えない）。bridge U-B10 への回答
- 状態を進める時間は、C-01 の `MissionClock`（書くのは C-11）から読む。止まっている間は進めない。C-05 は C-11 を知らない（RL-07、basic-design 1.7）
- 要求と出来事の名前は提案である。型名の最終形は実装で変えてよいが、種類と載せる情報は変えない

### 2.2 要求

| ID | 要求 | 載せる情報 | 元の下令 | 対応 FR |
|---|---|---|---|---|
| OS-REQ-01 | 目標針路の設定 | `Heading`、`RangeAdjustment` | CMD-01 | FR-004 |
| OS-REQ-02 | 目標深度の設定 | `DepthOrder`、`RangeAdjustment` | CMD-02 | FR-004 |
| OS-REQ-03 | 目標速力の設定 | `SpeedOrder`、`RangeAdjustment` | CMD-03 | FR-004 |
| OS-REQ-04 | 目標の増減 | 項目（針路・深度・速力）、向き（増・減） | CMD-04 | FR-004（AC-015） |
| OS-REQ-05 | 静粛航行の開始・解除 | 開始か解除か（`SilentSwitch`） | CMD-05 | FR-006 |

#### OS-REQ-01 目標針路の設定（AC-012、AC-016）

- 動作: 目標針路を置き換え、針路の到達判定を「待ち」にする（前の下令への到達は報告しない）
- 出す出来事: `TargetUpdated`（項目 = 針路、値、受け取った時点の現在値、受け取った `RangeAdjustment`。針路で取りうるのは範囲内 / 折り返した）
- エラーケース: 無し（C-12 が DE-01、DE-02、DE-03、DE-04 を済ませている）。値が `Heading` の型の制約を満たさない場合は構築が失敗し、C-12 が DE-02 として拒否する

#### OS-REQ-02 目標深度の設定（AC-013、AC-084、AC-023）

- 動作: 現在位置の海底の深度と氷盤の下面の深度を C-03 から引き、目標深度を許される範囲に留めて置き換える。深度の到達判定を「待ち」にする
- 許される範囲: 下限 = 氷盤の下面の深度 + 間隔（氷盤が「なし」なら 0 m）、上限 = 海底の深度 − 間隔
- 出す出来事: `TargetUpdated`（項目 = 深度、留めた後の値、現在値、受け取った `RangeAdjustment`。深度で取りうるのは範囲内 / 端に丸めた。DE-06 で留めたことは `RangeAdjustment` に含めない）。範囲に留めたときは続けて `DepthTargetHeld`（下令された深度、留めた深度、原因: 海底 / 氷盤）
- エラーケース:

| ケース | ドメインエラー | 結果 |
|---|---|---|
| 下令された深度が、海底から間隔を引いた深度より深い | DE-06 | 調整して受付（海底の側に留める） |
| 下令された深度が、氷盤の下面に間隔を足した深度より浅い | DE-06 | 調整して受付（氷盤の側に留める） |
| 海底と氷盤の間が間隔の 2 倍より狭く、範囲が空になる | DE-06 | 調整して受付（範囲の中間に留め、原因は海底。U-OS-02） |
| C-03 から海底の深度を引けない（あるはずの実体が無い） | SE-11 | その要求を飛ばして続ける。目標は変えず、出来事も出さない |

#### OS-REQ-03 目標速力の設定（AC-014、AC-025、AC-027）

- 動作: 命令された速力（`SpeedOrder`）を保持し、到達判定を「待ち」にする。静粛航行の間は、操艦に使う目標速力を 5 kt に抑える（保持した速力は変えない）
- 出す出来事: `TargetUpdated`（項目 = 速力、命令された速力、現在値、受け取った `RangeAdjustment`。速力で取りうるのは範囲内 / 端に丸めた。静粛航行の抑えは含めない）。静粛航行の間に命令された速力が 5 kt を超えるときは続けて `SilentSpeedLimited`（命令された速力、制限値）
- エラーケース:

| ケース | ドメインエラー | 結果 |
|---|---|---|
| 静粛航行の間に 5 kt を超える速力 | DE-05 | 調整して受付（操艦に使う目標を 5 kt にする） |

#### OS-REQ-04 目標の増減（AC-015、AC-016）

- 動作: C-05 が持つ目標値に、決まった幅を足し引きして、OS-REQ-01〜03 と同じ処理にする。もとにする値は C-05 の目標値で、ブラウザ側が計算した値は受けない
- 幅: 針路 10°、速力 5 kt、深度 25 m。向きは A / D = 針路の減 / 増、W / S = 速力の増 / 減、Q / E = 深度の減 / 増（C-22 の割り当て。ここでは項目と向きだけを受ける）
- 範囲: 結果は C-05 の定義（3.3）で丸める（針路は折り返し、深度と速力は端）。速力のもとの値は、静粛航行の間も「命令された速力」にする
- 出す出来事: OS-REQ-01〜03 のうち、増減した項目のもの。`RangeAdjustment` は常に範囲内にする（キー操作で針路が 0° をまたぐ折り返しや端での頭打ちは、下令の範囲外ではないので `*_adjusted` の報告にしない。端で値が変わらないときは通常の復唱）
- エラーケース: OS-REQ-01〜03 と同じ。端に達して値が変わらないときも、`TargetUpdated` を出して復唱させる（下令の受領を示す）

#### OS-REQ-05 静粛航行の開始・解除（AC-024〜AC-027）

- 動作: 航行モードを切り替える。開始で、命令された速力が 5 kt を超えていれば操艦に使う目標速力を 5 kt に抑える。解除で、命令された速力を操艦に使う目標速力に戻す（AC-026）
- 出す出来事: `ModeChanged`（新しいモード）。開始時に命令された速力が 5 kt を超えているときは続けて `SilentSpeedLimited`
- エラーケース:

| ケース | ドメインエラー | 結果 |
|---|---|---|
| 現在と同じモードへの切り替え | なし（basic-design 3.2 の引き継ぐチェック 7） | 何もしない。出来事も出さない |
| 開始時に 5 kt を超える速力が命令済み | DE-05 | 調整して受付 |

### 2.3 出来事

| ID | 出来事 | 載せる情報 | 出す契機 | 主な受け手 | 対応 FR |
|---|---|---|---|---|---|
| OS-EV-01 | `TargetUpdated` | 項目、丸めた（留めた）後の値、受け取った時点の現在値、丸めたかどうか（`RangeAdjustment`） | OS-REQ-01〜04 のたび | C-13（復唱） | FR-004 |
| OS-EV-02 | `SilentSpeedLimited` | 命令された速力、制限値 | DE-05 が起きたとき | C-13（副長の報告） | FR-006（AC-027） |
| OS-EV-03 | `DepthTargetHeld` | 下令された深度、留めた深度、原因（海底 / 氷盤） | DE-06 が起きたとき | C-13（操舵の報告） | FR-004（AC-084） |
| OS-EV-04 | `ModeChanged` | 新しいモード（通常 / 静粛） | モードが実際に変わったとき | C-13、C-14（NTF-03）、C-10 | FR-006 |
| OS-EV-05 | `Arrived` | 項目、到達した値 | 到達の範囲に入ったとき。1 回の下令につき 1 回 | C-13（到達の報告） | FR-005（AC-022） |
| OS-EV-06 | `ThermoclineCrossed` | 向き（上から下 / 下から上） | サーモクラインを通過したとき | C-13（AC-086）、C-10 | FR-018 |
| OS-EV-07 | `Contacted` | 相手の実体、接触したときの速さ（`ContactSpeed`） | 接触が始まったとき | C-11（喪失の判定） | FR-030 |

クルー報告に使う値（bridge U-B3 への回答。フィールド名は提案）:

| 出来事 | フィールド | 型 |
|---|---|---|
| `TargetUpdated` | `item`、`new_target`（針路は `Heading`、深度は `Depth`、速力は `SpeedOrder`。深度は留めた後の値）、`current`（項目と同じ型の現在値）、`adjustment`（C-12 が渡した値の写し） | `TargetItem`、`RangeAdjustment` ほか |
| `DepthTargetHeld` | `requested`（下令された深度。C-12 が丸めた後の `DepthOrder`）、`held`（留めた `Depth`）、`cause` | `DepthOrder`、`Depth`、`HoldCause` |
| `SilentSpeedLimited` | `requested`（`SpeedOrder`）、`limit`（`Speed`） | |

`depth_limited` の報告は、`requested`、`held`、`cause` の 3 つで組み立てられる。足りない値は無い。

`heading_adjusted`・`depth_adjusted`・`speed_adjusted` の報告は、`TargetUpdated` 1 つ（項目、`new_target`、`adjustment`）で組み立てられる。C-13 は項目と `adjustment` が範囲内以外のときに、`ack_*` の代わりにこの 3 つを選ぶ。C-14 が下令と出来事を対にする必要は無い。

出来事の規則:

- `adjustment` は C-12 から受けた値の写しで、C-05 は変えない。C-12 を通らない経路（OS-REQ-04）は常に範囲内である
- `TargetUpdated` の値は、深度が DE-06 で留められたとき留めた後の値、速力は命令された速力（静粛航行の抑えを掛ける前の値）である。抑えた結果は `SilentSpeedLimited` が伝える
- `DepthTargetHeld` と `SilentSpeedLimited` は、必ず対応する `TargetUpdated`（または `ModeChanged`）の後に出す
- 到達の報告は、静粛航行の切り替えだけでは待ちに入れない（切り替えで操艦に使う目標が変わっても、新しい下令が無い限り報告しない。U-OS-03）
- `Arrived` の速力の値は、操艦に使う目標速力（静粛航行の抑えを掛けた後）である（AC-022 とプロトタイプの `silent_cap_is_the_speed_that_counts_as_arrival` に合わせる）
- 理由・原因は列挙値（海底 / 氷盤、通常 / 静粛、上から下 / 下から上）で運び、文字列を載せない。本文は C-13 が作る（RL-02）

#### 型での表し方（change-design branching の CR-002、コードは CR-007・CR-015）

上の出来事の表と規則は、振る舞いの仕様として残す。以下は実装（CR-007・CR-015）で確定した名前である。

出来事の型（コードは CR-015）。共通の trait は `OwnShipFact`（`deliver`）で、出来事は出した順に `Vec<Box<dyn OwnShipFact>>` へ溜める。OS-EV-01 と OS-EV-05 は、載せる値の型が項目ごとに違うので、項目ごとの型に分けた（11 型）:

| ID | 型 | 受け手の trait `OwnShipReceiver` のメソッド |
|---|---|---|
| OS-EV-01 | `HeadingTargetUpdated`・`DepthTargetUpdated`・`SpeedTargetUpdated` | `heading_target_updated`・`depth_target_updated`・`speed_target_updated` |
| OS-EV-02 | `SilentSpeedLimited` | `silent_speed_limited` |
| OS-EV-03 | `DepthTargetHeld` | `depth_target_held` |
| OS-EV-04 | `ModeChanged` | `mode_changed` |
| OS-EV-05 | `HeadingArrived`・`DepthArrived`・`SpeedArrived` | `heading_arrived`・`depth_arrived`・`speed_arrived` |
| OS-EV-06 | `ThermoclineCrossed` | `thermocline_crossed` |
| OS-EV-07 | `Contacted` | `contacted` |

- 受け手（C-13・C-14・C-10・C-11）は、`OwnShipReceiver`（11 メソッド、既定の実装なし）を実装する。その場合を使わない受け手は空の実装を書く（例: C-11 は `Contacted` だけに反応し、ほかは空の実装）。受け手ごとに、全部の場合を 1 回ずつ渡して、反応する場合が元の枝と同じであることを確かめるテストを置く
- 要求（OS-REQ-01〜05）も、場合ごとの型 5 個（`SetHeading`・`SetDepth`・`SetSpeed`・`StepTarget`・`SwitchSilent`）にした。共通の trait は `OwnShipOrder`（`deliver`）、受け手は `OrderReceiver`（5 メソッド）である。旧 `TargetValue`（項目ごとの値を 1 つの列挙にしたもの）は無くし、項目ごとの型（`Heading`・`Depth`・`SpeedOrder`）をそのまま使う。`StepTarget` は項目 `TargetItem` を持ち、増減は `TargetItem` の添字の表 `STEP_ACTIONS` から `OrderRanges::step_heading`・`step_depth`・`step_speed` を引く

値を持たない列挙（3.2。コードは CR-007）: `NavigationMode`・`HoldCause`・`TargetItem`・`StepDirection`・`CrossingDirection`・`RangeAdjustment` は列挙のまま残す。値ごとに引く値（目標の項目ごとの丸め方、モードごとの速力の上限など）は、宣言順の添字で引く `const` の表にする。「航行モードが前と変わったか」は、前と今のモードの 2 次元の表で引き、値どうしの比較は書かない。

到達の待ち（OS-EV-05。「1 回の下令につき 1 回」）は、`ArrivalTracker` が `[Option<Armed>; 3]`（添字は `TargetItem` の宣言順。`Some(Armed)` が待っている、`None` が待っていない）で持つ。1 フレームの到達は `Arrivals`（項目ごとの `Option`）で返し、`into_facts` が針路・深度・速力の順に出来事へ変える。状態ごとの型と trait にしなかったのは、`Armed` が値を持たず、待っているか待っていないかの 2 つしか無いため、型を分けても `Option` の有無以上の区別が生まれないからである。静粛航行の切り替えだけでは待ちに入れない規則（U-OS-03）は変えない。

外部の列挙の境界（E-3）: 物理エンジンが出す衝突の出来事（`CollisionEvent`）は、中の値を取り出すメソッドが無い。`Contacted`（OS-EV-07）を作るところで、受け取った直後の 1 か所だけ、「接触が始まった（2 つの実体）」を表す自前の型に変える。この箇所だけに `branch-ok` と理由を書く。接触が始まったのではない出来事は、今と同じく捨てる。変えた後は、自前の型のメソッドと `Option` のメソッドだけで読む。

### 2.4 内部で適用する作用（要求の入口を持たない。RL-06）

| 作用 | 動作 | 対応 AC |
|---|---|---|
| 自動操艦 | 目標値と現在値の偏差から加速度を求めて動かす。旋回率は 3°/秒、潜航率は 2 m/秒を超えない | AC-021 |
| 海流 | 自艦の位置の海流の向きと速さを C-03 から引き、位置を流す。海流が無い海域は 0 | AC-063 |
| 水面の制限 | 深度が 0 m 未満にならないようにする | AC-023 |
| 氷盤の制限 | 氷盤の下面より上へ出ないようにする（ポリニアの上は制限しない） | AC-065 |
| 海底との接触 | 衝突形状で通り抜けないようにする | AC-070 |
| 放射雑音の更新 | 速力とモードから C-04 の関数で `NoiseLevel` を求め、音源に反映する | AC-028、AC-029 |

これらは、出来事に載せず、要求も受けない。C-04・C-06・C-07 など他のコンポーネントが自艦の動きを変える経路は設けない。

位置と速度の進め方（任務の時計に従う。spec-review Critical 1）:

- 位置・速度を積分するのは、物理エンジンの剛体ではなく C-05 である。F3 で `MissionClock::running()` が `Some(dt)` のときだけ、`dt` の分、自動操艦・海流・水面の制限・氷盤の制限を適用して位置と速度を進める
- 物理エンジンは接触の検出だけに使い、自艦の剛体に速度を持たせて積分させない。物理エンジンに渡す時間は、C-19 が `MissionClock` から決める（止まっているとき 0。`MissionClock::delta()` が 0 を返す。上限は `FrameDeltaSeconds` と同じ 1 秒にそろえる。C-19 の責務で、rendering が書く）。方式は basic-design の決定に合わせる（物理の進行を時計に従わせる方式 (1)）
- 時計が止まっている（`running()` が `None`）フレーム: 位置・速度・トリム・到達判定・通過の検出を変えない。速度は保たれた値のまま（再開で続きから進む）で、エンジンの慣性で動かない。`Contacted` は出さない（接触の判定は時計が進んでいるフレームだけ。一時停止の間に接触が起きない）
- 再開した最初のフレームで、停止の間に溜まった時間を進めない（`dt` は 1 フレームの実時間の差で、上限 1 秒）

エラーケース（SE-11）: C-03 の海洋環境（海底・氷盤・海流）や自艦の実体が引けないとき、そのフレームの該当する作用を飛ばして続ける。パニックしない。

## 3. 内部インターフェイス詳細

### 3.1 C-01 値の型

引数・戻り値・フィールドは、プリミティブ型ではなく次の型で書く。「出典」は制約の根拠である（概念モデルの確定後に項目名を合わせる）。

| 型 | 中身 | 制約 | 作り方 | 出典 |
|---|---|---|---|---|
| `Finite` | 浮動小数 | NaN と無限大でない | `Finite::new(f32) -> Result<Finite, NotFinite>` | AC-019、DE-02 |
| `Heading` | 針路（度） | 0 以上 360 未満。北 = 0、時計回り | `Heading::wrap(Finite) -> Heading`（折り返す。360 は 0）。範囲を満たさない値は作れない | AC-011、AC-017 |
| `HeadingDelta` | 針路の差（度） | −180 超 180 以下。右回りが正 | `Heading::delta_to(self, Heading) -> HeadingDelta` | プロトタイプ `heading_error_deg` |
| `Depth` | 深度（m） | 有限で 0 以上。下が正。上限は無い（海底の深さに従う） | `Depth::new(Finite) -> Result<Depth, BelowSurface>` | AC-023 |
| `Distance` | 距離（m） | 有限で 0 以上 | `Distance::new(Finite) -> Result<Distance, Negative>` | basic-design 2.2 |
| `Speed` | 速力（kt）。前進が正 | 有限。範囲の制限は持たない（下令の範囲は `SpeedOrder`） | `Speed::new(Finite) -> Speed`、`Speed::to_mps()` | AC-011 |
| `Seconds` | 時間（秒） | 有限で 0 以上 | `Seconds::new(Finite) -> Result<Seconds, Negative>` | 要件 8.2 |
| `NoiseLevel` | 雑音の大きさ | 0 以上 1 以下 | `NoiseLevel::new(Finite) -> Result<NoiseLevel, OutOfUnit>`、`NoiseLevel::saturating(Finite)` | AC-028 |
| `AreaId` | 海域の ID | 英小文字・数字・ハイフン 1〜32 文字。既知かどうかは C-02 が判定する | `AreaId::parse(&str) -> Result<AreaId, BadId>` | DE-12 |
| `Bearing` | 方位（度） | 0 以上 360 未満。真方位 | `Bearing::wrap(Finite) -> Bearing` | basic-design 2.2 |
| `FrameDeltaSeconds` | 1 フレームで進む時間（秒） | 0 以上 1 以下 | `FrameDeltaSeconds::new(Finite) -> Result<_, OutOfRange>` | 要件 8.2、RL-08 |
| `MissionClock` | 任務の時計 | 構造体（中身は `Option<FrameDeltaSeconds>`）: 進む（`FrameDeltaSeconds`）/ 止まっている。0 で止まりを表さない。読むだけで、書くのは C-11。列挙の 2 値（`Running`・`Stopped`）にしなかったのは、進んでいるときの時間を取り出す読み方（`running`・`delta`・`presence`）を型に持たせ、読む側が `match` を書かずに済むようにするためである | 作る: `MissionClock::with_delta(FrameDeltaSeconds)`、`MissionClock::stopped()`。読む: `running()`（`Option<FrameDeltaSeconds>`）、`delta()`（止まっているとき 0）、`presence()`（`Presence`） | basic-design 1.7、RL-05 |
| `HorizontalPosition` | 水平の位置（m） | 東・北の成分（有限）。海域の中心が原点 | `HorizontalPosition::new(east: Finite, north: Finite)` | basic-design 2.2 |
| `Position` | 位置 | `HorizontalPosition` と `Depth` の組。エンジンの座標との変換はここの 1 か所 | `Position::new(HorizontalPosition, Depth)` | basic-design 2.2 |
| `HorizontalOffset` | 水平の位置の差（m） | 東・北の成分（有限） | `HorizontalOffset::new(Finite, Finite)` | basic-design 2.2 |
| `TargetId` | 探知した目標の ID | 値は 1 以上の整数。C-07 が振る。「なし」は `Option<TargetId>` で表し、0 で表さない。音源の実体の番号を使わない | `TargetId::new(u32) -> Option<TargetId>` | RL-05、INV-34 |
| `VesselId` | 艦艇・民間船・氷山の ID | 1 以上の整数。C-06 が振る。コアの外へ出さない | `VesselId::new(u32) -> Option<VesselId>` | RL-03 |
| `TorpedoId`、`DecoyId` | 魚雷・デコイの ID | `VesselId` と同じ。C-08 が振る | `new(u32) -> Option<_>` | RL-03 |

共通の規則:

- 構築が失敗したときの戻り値は、理由の列挙値の `Err` にする。パニックしない（RL-09）。呼び出し側（C-12 など）が DE-02 などに写す
- 単位の換算は 1 か所に置く: `Speed::to_mps()`（1 kt = 0.514444 m/s。プロトタイプの `KNOT_TO_MPS`）
- ブラウザ側から来る値は、まず `Finite` を通してから各型にする。型を通らない値は C-05 に入らない
- 公開インターフェイスの引数・戻り値に `f32`・`u32`・`bool` を直接使わない。`bool` で表していた状態は列挙値にする（`SilentSwitch`、`NavigationMode`）

### 3.2 C-05 の型

| 型 | 中身 | 制約 | 出典 |
|---|---|---|---|
| `DepthOrder` | 下令できる深度 | 0 以上 600 m 以下 | AC-011、RL-04 |
| `SpeedOrder` | 下令できる速力 | −5 以上 30 kt 以下 | AC-011、RL-04 |
| `Trim` | トリム（度）。艦首上げが正 | −12 以上 12 以下 | プロトタイプ `MAX_VISUAL_PITCH_DEG`、PC-04 |
| `ContactSpeed` | 接触したときの速さ（kt。自艦の対地の速さ）。定義は `src/units.rs`（C-05 のモジュールが `pub use` で再公開。公開の名前は変わらない）。同じ移設で `TurnRate`・`DescentRate`（`not_up`・`not_down` を含む）も `src/units.rs` に置く | 0 以上 | basic-design 4.2（要件 9.2 の 23） |
| `NavigationMode` | 航行モード | 列挙: 通常 / 静粛 | AC-024 |
| `SilentSwitch` | 静粛航行の操作 | 列挙: 開始 / 解除 | CMD-05 |
| `TargetItem` | 目標の項目 | 列挙: 針路 / 深度 / 速力 | CMD-04 |
| `StepDirection` | 増減の向き | 列挙: 増 / 減 | CMD-04 |
| `HoldCause` | 深度を留めた原因 | 列挙: 海底 / 氷盤 | DE-06 |
| `CrossingDirection` | サーモクラインの通過の向き | 列挙: 上から下 / 下から上 | AC-086 |
| `RangeAdjustment` | 範囲外の下令を丸めたかどうか | 列挙: 範囲内 / 折り返した（針路だけ）/ 端に丸めた（深度・速力だけ）。項目と合わない組は 3.3 の関数が作らない | AC-017、DE-04 |

### 3.3 C-05 の定義（RL-04 の唯一の正）

C-12 と C-14（NTF-01 の「下令の範囲」）は、ここだけを読む。ブラウザ側のコードに同じ値を書かない。

| 定義 | 値 | 出典 |
|---|---|---|
| 針路の範囲 | 0 以上 360 未満（折り返す） | AC-011 |
| 深度の範囲 | 0〜600 m（端に丸める） | AC-011 |
| 速力の範囲 | −5〜30 kt（端に丸める） | AC-011 |
| 静粛航行の速力の上限 | 5 kt | AC-025 |
| 増減の幅 | 針路 10°、速力 5 kt、深度 25 m | AC-015 |
| 旋回率の上限 | 3°/秒 | AC-021 |
| 深度の変化率の上限 | 2 m/秒 | AC-021 |
| 到達の範囲 | 針路: 偏差 1° 未満かつ旋回率 0.3°/秒未満、深度: 偏差 2 m 未満、速力: 偏差 0.4 kt 未満 | AC-022 |
| 目標深度を空ける間隔 | 海底から 30 m、氷盤の下面から 30 m（初期値） | AC-084、U-OS-01 |
| 通過の検出の幅 | サーモクラインの深度の上下 2 m（初期値。揺れで繰り返し出さないため） | AC-086、U-OS-04 |

丸めの関数（純粋な関数。Bevy に依存しない）:

| 関数 | 入力 | 出力 |
|---|---|---|
| `OrderRanges::heading(Finite)` | 下令された針路 | `Heading`（折り返す）と `RangeAdjustment`（0 以上 360 未満の外だったときだけ「折り返した」） |
| `OrderRanges::depth(Finite)` | 下令された深度 | `DepthOrder`（端に丸める）と `RangeAdjustment`（0〜600 m の外だったときだけ「端に丸めた」） |
| `OrderRanges::speed(Finite)` | 下令された速力 | `SpeedOrder`（端に丸める）と `RangeAdjustment`（−5〜30 kt の外だったときだけ「端に丸めた」） |
| `OrderRanges::step(TargetItem, StepDirection, current_target)` | 項目、向き、現在の目標値 | 丸めた後の目標値（`RangeAdjustment` は返さない。常に範囲内として扱う） |

### 3.4 C-05 の状態（読み取り専用の公開。C-14、C-16、C-17、C-18 が読む）

| 項目 | 型 | 補足 |
|---|---|---|
| 針路 | `Heading` | 現在値 |
| 深度 | `Depth` | 現在値 |
| 速力 | `Speed` | 前進方向。後進は負 |
| トリム | `Trim` | C-05 が計算して持つ。C-18 は読むだけ（PC-04、RL-12） |
| 目標針路 | `Heading` | |
| 目標深度 | `Depth` | DE-06 で留めた後の値 |
| 命令された速力 | `SpeedOrder` | 静粛航行の抑えを掛ける前 |
| 操艦に使う目標速力 | `Speed` | 静粛航行の間は 5 kt 以下。NTF-02 の「目標速力」はこちらを指す（確定は bridge。U-OS-05） |
| 航行モード | `NavigationMode` | |
| 放射雑音 | `NoiseLevel` | NTF-02 に載る |
| 位置 | `Position` | エンジンの座標との変換は C-01 の 1 か所 |

自艦には次を付ける: 印 `OwnShip`（「自艦である」。C-10 や C-14 などが自艦を見分ける）、C-04 の「音源」（放射雑音）と「聞き手」（自艦のソナー）。音源の種別と聞き手の設定値は acoustics-sonar が決める。

### 3.5 準備と片付け（C-11 が呼ぶ）

| 操作 | 内容 |
|---|---|
| 準備 | C-02 の海域定義から、自艦の開始位置・針路・深度を受け取る。速力 0 kt、目標針路・目標深度は開始値、命令された速力は 0 kt、航行モードは通常、トリムは 0°、到達判定は「待ちなし」、通過の検出は開始位置から決める。出来事は出さない |
| 片付け | 自艦の実体と、C-05 が持つ到達判定・保持した速力・通過の検出の状態をすべて消す。次の準備で何も引き継がない |

エラーケース: 海域定義に自艦の開始が無いとき（C-02 の不整合）は SE-11 として準備を中止し、自艦を作らない。

### 3.6 他コンポーネントとの呼び出し契約

| 相手 | 方向 | 契約 |
|---|---|---|
| C-02 | C-05 → C-02 | 準備で自艦の開始位置・針路・深度を受け取る |
| C-03 | C-05 → C-03 | 位置から海底の深度、氷盤の下面の深度（「なし」を含む）、海流の向きと速さ、サーモクラインの深度を引く。海底の衝突形状と「海底である」印は、接触の相手の見分けに使う |
| C-04 | C-05 → C-04 | 純粋な関数 `own_radiated_noise(Speed, NavigationMode) -> NoiseLevel` を呼ぶ。自艦か敵艦かを C-04 に教えない。出来事の解釈は外側が行う |
| C-07・C-08・C-09 | 参照される | 自艦の位置・針路を読む。C-05 は読まない |
| C-12 | C-12 → C-05 | OS-REQ-01〜05 を送る。値は C-05 の定義（3.3）で丸めたものを渡す |
| C-13 | C-05 → C-13 | OS-EV-01〜06 を受けて報告の文言にする。C-05 は文言を作らない（RL-02） |
| C-11 | C-05 → C-11 | OS-EV-07 を受けて、相手の実体が海底の印または敵艦の印を持つかを C-11 が判定する。C-05 は相手が何かを判定しない |
| C-01 の `MissionClock` | C-05 が読む | F3 で C-03 の次、C-07 の前に動く（basic-design 1.7）。時計が止まっているフレームは位置・到達判定・通過の検出・接触の出来事を変えない。進んでいるフレームは、その時間だけ進める。要求（F1）は時計が止まっていても処理する（C-12 が受け付けを決める）。C-11 の状態は読まない |

## 4. 未解決事項

ライブラリ選定のあとで解決するもの:

| # | 事項 |
|---|---|
| U-OS-06 | 物理の接触の取り方。接触の検出だけを bevy_rapier3d に任せ、積分は C-05 が行う前提（2.4）で、イベントが取れるかを実装で確かめる。取れなければ、位置の進行を物理に戻すかを basic-design と合わせて決める。時計が止まっている間の物理の時間は 0（basic-design の方式の決定待ち） |

概念モデルの設計のあとで解決するもの:

| # | 事項 |
|---|---|
| U-OS-07 | `TargetId`・`VesselId` などの型の中身（整数）。概念モデルでは探知した目標が音源と別の識別子を持ち、再探知で同じ目標に戻る（INV-34）ことだけが決まっている。付け方は `acoustics-sonar` が決める |

人の判断・測ってから決めるもの:

| # | 事項 |
|---|---|
| U-OS-01 | 目標深度を空ける間隔の 30 m と接触したときの速さの扱い。実際の艦の大きさと海底の傾斜で、衝突を起こさず目標深度に着けるかを確かめて決める |
| U-OS-02 | 海底と氷盤の間が狭く、許される範囲が空になるときの扱い（中間に留める案）。海域の配置が決まる `ocean-scenario` の結果を見て確かめる |
| U-OS-03 | 静粛航行の切り替えで操艦に使う目標速力が変わったとき、速力の到達を報告するか。要件に定めが無いため、当面は報告しない |
| U-OS-04 | サーモクラインの通過の検出の幅（2 m）。波打つ深度での出来事の重なりを確かめて決める |
| U-OS-05 | NTF-02 の「目標速力」が、命令された速力と操艦に使う目標速力のどちらか。`bridge` が決める。C-05 は両方を状態に持つ |
| U-OS-08 | 進むにつれて海底が浅くなり、目標深度を超えて留める必要が出たとき（AC-084 は下令の時点だけを扱う）に、報告を出すか。出来事を出さず、内部で目標を留め続ける。海底や敵艦に近づいたことのクルーの警告は足さない（basic-design U-17、確定）ので、この報告も足さない |
| U-OS-09 | （解決）民間船・氷山・氷盤との接触は失敗にしない。喪失になるのは海底と敵艦への接触だけ（basic-design U-17、確定）。C-05 は相手の実体を添えた `Contacted` を出すところまでを決めている。喪失の判定は C-11 |
| U-OS-10 | （解決）`TorpedoStock`・`DecoyStock` の意味と値は C-08 が決め、定義は `src/units.rs` に置いて C-08 が `pub use` で再公開する（`vessels-weapons` 3.2。basic-design 2.2）。C-05 と C-01 の表には置かない |
