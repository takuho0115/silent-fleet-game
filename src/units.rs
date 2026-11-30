//! C-01 値と単位。ドメインの値を、制約を課した型と検査付きの生成関数で表す。
//!
//! 型定義ディレクトリ（tech-spec「型の制約チェック」）。プリミティブ（f32・u32・String）は
//! 型の中身と生成関数の引数だけに使う。公開インターフェイスの引数・戻り値・フィールドは
//! ここで定めた型の名前で書く。生成関数は検査と正規化だけを持つ（副作用・外部依存を持たない）。
//! 出典は詳細設計 `docs/detailed-design/ownship.md` 3.1 の表（C-01）。

use std::num::NonZeroU32;

/// 1 ノットあたりの m/s。単位の換算はこの 1 か所に置く（`Speed::to_mps`）。
pub const KNOT_TO_MPS: f32 = 0.514_444;

/// 針路・方位の周期（度）。
pub const FULL_TURN_DEG: f32 = 360.0;

/// 1 フレームで進める時間の上限（秒）。要件 8.2。
pub const FRAME_DELTA_MAX_SECONDS: f32 = 1.0;

/// 海域 ID の文字数の上限。
pub const AREA_ID_MAX_LEN: usize = 32;

/// 有限でない（NaN・無限大）値を表す失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotFinite;

/// 深度が水面より浅い（負）値を表す失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BelowSurface;

/// 負の値を表す失敗（距離・時間）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Negative;

/// 単位の範囲（0〜1）の外を表す失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfUnit;

/// 海域 ID の形式が違うことを表す失敗（文字種・長さ）。既知かどうかは C-02 が判定する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadId;

/// フレームで進める時間が 0〜1 秒の外であることを表す失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfRange;

/// 有限の浮動小数。ブラウザ側や外部から来る値は、まずこの型を通してから各型にする。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Finite(f32);

impl Finite {
    /// NaN と無限大は作れない。
    pub fn new(raw: f32) -> Result<Finite, NotFinite> {
        if raw.is_finite() {
            Ok(Finite(raw))
        } else {
            Err(NotFinite)
        }
    }

    /// 中身の値（計算の入力に限る。公開の引数・戻り値には使わない）。
    pub fn get(self) -> f32 {
        self.0
    }
}

/// 針路（度）。0 以上 360 未満。北が 0、時計回り。範囲を満たさない値は作れない。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Heading(f32);

impl Heading {
    /// 折り返す（−10 は 350、360 は 0）。
    pub fn wrap(value: Finite) -> Heading {
        Heading(wrap_degrees(value.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }

    /// 針路の差（−180 超 180 以下。右回りが正）。
    pub fn delta_to(self, target: Heading) -> HeadingDelta {
        let raw = (target.0 - self.0).rem_euclid(FULL_TURN_DEG);
        let folded = if raw > FULL_TURN_DEG / 2.0 { raw - FULL_TURN_DEG } else { raw };
        HeadingDelta(folded)
    }
}

/// 針路の差（度）。−180 超 180 以下。右回りが正。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct HeadingDelta(f32);

impl HeadingDelta {
    pub fn get(self) -> f32 {
        self.0
    }
}

/// 方位（度）。0 以上 360 未満。真方位。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Bearing(f32);

impl Bearing {
    /// 折り返す（360 は 0）。
    pub fn wrap(value: Finite) -> Bearing {
        Bearing(wrap_degrees(value.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 度の値を 0 以上 360 未満に折り返す。丸めの結果が 360 になる値は 0 にする。
fn wrap_degrees(raw: f32) -> f32 {
    let folded = raw.rem_euclid(FULL_TURN_DEG);
    if folded >= FULL_TURN_DEG { 0.0 } else { folded }
}

/// 深度（m）。有限で 0 以上。下が正。上限は持たない（海底の深さに従う）。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Depth(f32);

impl Depth {
    pub fn new(raw: Finite) -> Result<Depth, BelowSurface> {
        if raw.0 < 0.0 {
            Err(BelowSurface)
        } else {
            Ok(Depth(raw.0))
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 距離（m）。有限で 0 以上。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Distance(f32);

impl Distance {
    pub fn new(raw: Finite) -> Result<Distance, Negative> {
        if raw.0 < 0.0 {
            Err(Negative)
        } else {
            Ok(Distance(raw.0))
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 速力（kt）。前進が正、後進は負。範囲の制限は持たない（下令の範囲は `SpeedOrder` が持つ）。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Speed(f32);

impl Speed {
    pub fn new(raw: Finite) -> Speed {
        Speed(raw.0)
    }

    pub fn get(self) -> f32 {
        self.0
    }

    /// 換算は `KNOT_TO_MPS` を使う。
    pub fn to_mps(self) -> MetersPerSecond {
        MetersPerSecond(self.0 * KNOT_TO_MPS)
    }
}

/// 速さ（m/s）。`Speed::to_mps` の戻り値。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MetersPerSecond(f32);

impl MetersPerSecond {
    pub fn get(self) -> f32 {
        self.0
    }
}

/// 時間（秒）。有限で 0 以上。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Seconds(f32);

impl Seconds {
    pub fn new(raw: Finite) -> Result<Seconds, Negative> {
        if raw.0 < 0.0 {
            Err(Negative)
        } else {
            Ok(Seconds(raw.0))
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 雑音の大きさ。0 以上 1 以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct NoiseLevel(f32);

impl NoiseLevel {
    pub fn new(raw: Finite) -> Result<NoiseLevel, OutOfUnit> {
        if (0.0..=1.0).contains(&raw.0) {
            Ok(NoiseLevel(raw.0))
        } else {
            Err(OutOfUnit)
        }
    }

    /// 0〜1 の外は端に丸める。
    pub fn saturating(raw: Finite) -> NoiseLevel {
        NoiseLevel(raw.0.clamp(0.0, 1.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 海域の ID。英小文字・数字・ハイフンのみ、1〜32 文字。既知かどうかは C-02 が判定する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaId(String);

impl AreaId {
    pub fn parse(raw: &str) -> Result<AreaId, BadId> {
        let len = raw.chars().count();
        let shape_ok = raw
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if (1..=AREA_ID_MAX_LEN).contains(&len) && shape_ok {
            Ok(AreaId(raw.to_owned()))
        } else {
            Err(BadId)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 1 フレームで進む時間（秒）。0 以上 1 以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FrameDeltaSeconds(f32);

impl FrameDeltaSeconds {
    pub fn new(raw: Finite) -> Result<FrameDeltaSeconds, OutOfRange> {
        if (0.0..=FRAME_DELTA_MAX_SECONDS).contains(&raw.0) {
            Ok(FrameDeltaSeconds(raw.0))
        } else {
            Err(OutOfRange)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 任務の時計。進む（1 フレームで進む時間を持つ）か、止まっている。0 で止まりを表さない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MissionClock {
    Running(FrameDeltaSeconds),
    Stopped,
}

/// 水平の位置（m）。東・北の成分。海域の中心が原点。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct HorizontalPosition {
    east: Finite,
    north: Finite,
}

impl HorizontalPosition {
    pub fn new(east: Finite, north: Finite) -> HorizontalPosition {
        HorizontalPosition { east, north }
    }

    pub fn east(self) -> Finite {
        self.east
    }

    pub fn north(self) -> Finite {
        self.north
    }
}

/// 水平の位置の差（m）。東・北の成分。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct HorizontalOffset {
    east: Finite,
    north: Finite,
}

impl HorizontalOffset {
    pub fn new(east: Finite, north: Finite) -> HorizontalOffset {
        HorizontalOffset { east, north }
    }

    pub fn east(self) -> Finite {
        self.east
    }

    pub fn north(self) -> Finite {
        self.north
    }
}

/// 位置。水平の位置と深度の組。エンジンの座標との変換はここの 1 か所に置く。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Position {
    horizontal: HorizontalPosition,
    depth: Depth,
}

impl Position {
    pub fn new(horizontal: HorizontalPosition, depth: Depth) -> Position {
        Position { horizontal, depth }
    }

    pub fn horizontal(self) -> HorizontalPosition {
        self.horizontal
    }

    pub fn depth(self) -> Depth {
        self.depth
    }
}

/// 推定した水平位置（C-07）。真の位置（`HorizontalPosition`・`Position`）とは別の型にし、推定を通さない代入を型で防ぐ。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct EstimatedPosition(HorizontalPosition);

impl EstimatedPosition {
    pub fn new(position: HorizontalPosition) -> EstimatedPosition {
        EstimatedPosition(position)
    }

    pub fn position(self) -> HorizontalPosition {
        self.0
    }
}

/// 範囲（上下限）の外を表す失敗。有限でない値（NaN・無限大）も含む。範囲は各型の制約が決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfBounds;

/// 値を範囲に丸める。NaN は下限に寄せる（比較が偽になり丸められないため）。
fn clamp_or_low(raw: f32, low: f32, high: f32) -> f32 {
    if raw.is_nan() { low } else { raw.clamp(low, high) }
}

/// トリム（度）。艦首上げが正。−12 以上 12 以下。範囲の保証は C-05 が持つ。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Trim(f32);

impl Trim {
    const LIMIT_DEG: f32 = 12.0;

    pub fn new(raw: Finite) -> Result<Trim, OutOfBounds> {
        if (-Self::LIMIT_DEG..=Self::LIMIT_DEG).contains(&raw.get()) {
            Ok(Trim(raw.get()))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// スクリューの翼の枚数。7 枚だけを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BladeCount(u8);

impl BladeCount {
    const FIXED: u8 = 7;

    pub fn new(raw: u8) -> Result<BladeCount, OutOfBounds> {
        if raw == Self::FIXED {
            Ok(BladeCount(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// スクリューの翼のスキュー角（度）。40 以上 50 以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct BladeSkew(f32);

impl BladeSkew {
    pub fn new(raw: f32) -> Result<BladeSkew, OutOfBounds> {
        if (40.0..=50.0).contains(&raw) {
            Ok(BladeSkew(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 舵の先端の比（軸からの距離 ÷ 艦体の最大半径）。0.95 以上 1.05 以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FinTipRatio(f32);

impl FinTipRatio {
    pub fn new(raw: f32) -> Result<FinTipRatio, OutOfBounds> {
        if (0.95..=1.05).contains(&raw) {
            Ok(FinTipRatio(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 見た目の回転数（rpm）。−40 以上 120 以下。負は後進の回り。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct PropellerRpm(f32);

impl PropellerRpm {
    pub fn new(raw: Finite) -> Result<PropellerRpm, OutOfBounds> {
        if (-40.0..=120.0).contains(&raw.get()) {
            Ok(PropellerRpm(raw.get()))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 0 以上 1 以下の割合（半径比、弦に沿った位置、強さ）。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct UnitFraction(f32);

impl UnitFraction {
    pub fn new(raw: Finite) -> Result<UnitFraction, OutOfUnit> {
        if (0.0..=1.0).contains(&raw.get()) {
            Ok(UnitFraction(raw.get()))
        } else {
            Err(OutOfUnit)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 下令できる深度（m）。0 以上 600 以下。範囲へ丸めるのは `OrderRanges` が行う。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct DepthOrder(f32);

impl DepthOrder {
    pub fn new(raw: Finite) -> Result<DepthOrder, OutOfBounds> {
        if (0.0..=600.0).contains(&raw.get()) {
            Ok(DepthOrder(raw.get()))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 下令できる速力（kt）。−5 以上 30 以下。範囲へ丸めるのは `OrderRanges` が行う。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct SpeedOrder(f32);

impl SpeedOrder {
    pub fn new(raw: Finite) -> Result<SpeedOrder, OutOfBounds> {
        if (-5.0..=30.0).contains(&raw.get()) {
            Ok(SpeedOrder(raw.get()))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 視程（m）。緑の透過率が 5% になる距離。200 以上 3000 以下。範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FogVisibility(f32);

impl FogVisibility {
    pub fn from_raw_clamped(raw: f32) -> FogVisibility {
        FogVisibility(clamp_or_low(raw, 200.0, 3000.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }

    /// 視程を距離として扱う（透過率の計算の入力に使う）。値は 200 以上 3000 以下のまま。
    pub fn as_distance(self) -> Distance {
        Distance(self.0)
    }
}

/// 艦体の全長（m）。105 以上 115 以下。範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct HullLength(f32);

impl HullLength {
    pub fn from_raw_clamped(raw: f32) -> HullLength {
        HullLength(clamp_or_low(raw, 105.0, 115.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 艦体の最大直径（m）。10 以上 11 以下。範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct HullDiameter(f32);

impl HullDiameter {
    pub fn from_raw_clamped(raw: f32) -> HullDiameter {
        HullDiameter(clamp_or_low(raw, 10.0, 11.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// カメラの仰角（度。水平から見下ろす角）。0 以上 90 以下。既定は 14。範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct CameraElevation(f32);

impl CameraElevation {
    pub fn from_raw_clamped(raw: f32) -> CameraElevation {
        CameraElevation(clamp_or_low(raw, 0.0, 90.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

impl Default for CameraElevation {
    fn default() -> CameraElevation {
        CameraElevation(14.0)
    }
}

/// カメラの画角（度）。20 以上 90 以下。既定は 45。範囲外は端に丸める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FieldOfView(f32);

impl FieldOfView {
    pub fn from_raw_clamped(raw: f32) -> FieldOfView {
        FieldOfView(clamp_or_low(raw, 20.0, 90.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

impl Default for FieldOfView {
    fn default() -> FieldOfView {
        FieldOfView(45.0)
    }
}

/// 整数 ID を作るマクロ。値は 1 以上。「なし」は `Option` で表し、0 で表さない。
macro_rules! positive_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(NonZeroU32);

        impl $name {
            /// 0 は `None`。
            pub fn new(raw: u32) -> Option<$name> {
                NonZeroU32::new(raw).map($name)
            }

            pub fn get(self) -> u32 {
                self.0.get()
            }
        }
    };
}

positive_id!(
    /// 探知した目標の ID（C-07 が振る。任務ごとに 1 から）。音源の実体の番号とは別の値。
    TargetId
);
positive_id!(
    /// 艦艇・民間船・氷山の ID（C-06 が振る。コアの外へ出さない）。
    VesselId
);
positive_id!(
    /// 魚雷の ID（C-08 が振る）。
    TorpedoId
);
positive_id!(
    /// デコイの ID（C-08 が振る）。
    DecoyId
);
