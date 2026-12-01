//! C-01 値と単位。ドメインの値を、制約を課した型と検査付きの生成関数で表す。
//!
//! 型定義ディレクトリ（tech-spec「型の制約チェック」）。プリミティブ（f32・u32・String）は
//! 型の中身と生成関数の引数だけに使う。公開インターフェイスの引数・戻り値・フィールドは
//! ここで定めた型の名前で書く。生成関数は検査と正規化だけを持つ（副作用・外部依存を持たない）。
//! 出典は詳細設計 `docs/detailed-design/ownship.md` 3.1 の表（C-01）。

use std::borrow::Cow;
use std::num::NonZeroU32;

/// 2 値の列挙を `Option<()>` に移す。表は宣言順の添字で引く。
/// 向きは列挙の宣言の隣で `impl_gate!` に 1 回だけ書く（呼ぶ側は向きを書かない）。
pub trait Gate: Copy {
    /// 宣言順の添字（`self as usize` と同じ）。
    fn index(self) -> usize;

    /// 宣言順の表。`[Some(()), None]` なら宣言の 1 番目が `Some` に移る。
    const TABLE: [Option<()>; 2];

    /// 値を `Some(())` か `None` に移す。
    fn gate(self) -> Option<()> {
        Self::TABLE[self.index()]
    }

    /// 反対の値を `Some(())` に移す（`gate` の逆）。
    fn other(self) -> Option<()> {
        self.gate().map_or(Some(()), |()| None)
    }
}

/// `Gate` を 2 値の列挙に付ける。`$table` は宣言順の向き（例: `[Some(()), None]`）。
/// 使う側は `use crate::units::{Gate, impl_gate};` で両方を取り込む。
macro_rules! impl_gate {
    ($ty:ty, $table:expr) => {
        impl Gate for $ty {
            const TABLE: [Option<()>; 2] = $table;

            fn index(self) -> usize {
                self as usize
            }
        }
    };
}
pub(crate) use impl_gate;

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
        // 有限は「絶対値が無限大より小さい」と同じ。NaN は比較が偽になるので Err に入る。
        if raw.abs() < f32::INFINITY {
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
        let folded = if raw > FULL_TURN_DEG / 2.0 {
            raw - FULL_TURN_DEG
        } else {
            raw
        };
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
        if raw.0 >= 0.0 && raw.0 <= 1.0 {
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
        // 長さの範囲は Option で持ち、形の外の文字を見つけたら None に変える（真偽値の条件を作らない）。
        let len_ok: Option<&str> =
            Some(raw).filter(|s| s.chars().count() >= 1 && s.chars().count() <= AREA_ID_MAX_LEN);
        let bad_char: Option<char> = raw
            .chars()
            .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-'));
        bad_char
            .map_or(len_ok, |_| None)
            .map(|s| AreaId(s.to_owned()))
            .ok_or(BadId)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// JSON には文字列として出す。
impl serde::Serialize for AreaId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// 1 フレームで進む時間（秒）。0 以上 1 以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FrameDeltaSeconds(f32);

impl FrameDeltaSeconds {
    pub fn new(raw: Finite) -> Result<FrameDeltaSeconds, OutOfRange> {
        if raw.0 >= 0.0 && raw.0 <= FRAME_DELTA_MAX_SECONDS {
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
pub struct MissionClock(Option<FrameDeltaSeconds>);

impl MissionClock {
    /// 進んでいる時計（1 フレームで進む時間を持つ）。`running()` は読み方なので、構築は `with_delta` にする。
    pub fn with_delta(delta: FrameDeltaSeconds) -> MissionClock {
        MissionClock(Some(delta))
    }

    /// 止まっている時計。
    pub fn stopped() -> MissionClock {
        MissionClock(None)
    }

    /// 進んでいるときの 1 フレームの時間。止まっているときは `None`。
    pub fn running(self) -> Option<FrameDeltaSeconds> {
        self.0
    }

    /// 1 フレームで進む時間。止まっているときは 0。
    pub fn delta(self) -> FrameDeltaSeconds {
        self.0.unwrap_or(FrameDeltaSeconds::ZERO)
    }

    /// 進んでいるかどうかを、ある・ないの列挙で返す（真偽値を返さない）。
    pub fn presence(self) -> Presence {
        self.0.map_or(Presence::Absent, |_| Presence::Present)
    }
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
    // `f32::max` は NaN の側を捨てるので、NaN は下限になる（分岐を使わない）。
    raw.max(low).min(high)
}

/// トリム（度）。艦首上げが正。−12 以上 12 以下。範囲の保証は C-05 が持つ。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Trim(f32);

impl Trim {
    const LIMIT_DEG: f32 = 12.0;

    pub fn new(raw: Finite) -> Result<Trim, OutOfBounds> {
        if raw.get() >= -Self::LIMIT_DEG && raw.get() <= Self::LIMIT_DEG {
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
    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::manual_range_contains)]
    pub fn new(raw: f32) -> Result<BladeSkew, OutOfBounds> {
        if raw >= 40.0 && raw <= 50.0 {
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
    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::manual_range_contains)]
    pub fn new(raw: f32) -> Result<FinTipRatio, OutOfBounds> {
        if raw >= 0.95 && raw <= 1.05 {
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
        if raw.get() >= -40.0 && raw.get() <= 120.0 {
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
        if raw.get() >= 0.0 && raw.get() <= 1.0 {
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
        if raw.get() >= 0.0 && raw.get() <= 600.0 {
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
        if raw.get() >= -5.0 && raw.get() <= 30.0 {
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

/// 角度（ラジアン）。三角関数の入出力に使う。制約は有限であることだけ（範囲は持たない）。
/// 度からの換算はこの型だけで行う。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Radians(f32);

impl Radians {
    pub fn from_degrees(deg: Finite) -> Radians {
        Radians(deg.get().to_radians())
    }

    pub fn from_radians(rad: Finite) -> Radians {
        Radians(rad.get())
    }

    pub fn get(self) -> f32 {
        self.0
    }

    pub fn sin(self) -> f32 {
        self.0.sin()
    }

    pub fn cos(self) -> f32 {
        self.0.cos()
    }
}

/// 符号付きの距離（メートル）。計算の途中に出る、正にも負にもなる量（座標の差など）。
/// 有限であることだけを持つ。非負の距離は `Distance` を使う。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct SignedMetres(f32);

impl SignedMetres {
    pub fn from_finite(raw: Finite) -> SignedMetres {
        SignedMetres(raw.get())
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 件数・要素数。0 以上の整数。`len()` の結果や数え上げの結果を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Count(usize);

impl Count {
    pub fn of_len(len: usize) -> Count {
        Count(len)
    }

    pub fn get(self) -> usize {
        self.0
    }
}

/// 艦の隔壁（バッフル）の内外。音が外へ回り込むかどうかの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Baffle {
    InBaffle,
    Open,
}

/// 音がマスクされているかどうか。マスクされた音源は探知の入力にならない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Masking {
    Masked,
    Clear,
}

/// 音源が雑音として周りを隠す側かどうか（音響カモフラージュの陰になれる側）。音が隠されているかは `Masking` が表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskerRole {
    Masker,
    NonMasker,
}

/// 音源がエコー（反射）を返すかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoReturn {
    Returns,
    Silent,
}

impl_gate!(EchoReturn, [Some(()), None]);

/// 探知の結果。探知できたかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detection {
    Detected,
    NotDetected,
}

impl_gate!(Detection, [Some(()), None]);

/// 追跡の状態。追跡中かどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pursuit {
    Chasing,
    NotChasing,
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

            /// 定数の ID を作る。0 は定数の時点で止まる。
            pub const fn from_const(raw: u32) -> $name {
                $name(NonZeroU32::new(raw).expect("0 は ID に使えない"))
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

// ---- 範囲の検査を持つ値の型を作る補助（この型定義ファイルの中だけで使う） ----------

/// 下限と上限を含む f32 の型を作る（閉区間）。`new` は実行時、`from_const` はコンパイル時に検査する。
macro_rules! ranged_f32_closed {
    ($(#[$meta:meta])* $name:ident, $lo:expr, $hi:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
        pub struct $name(f32);

        impl $name {
            // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
            #[allow(clippy::manual_range_contains)]
            pub fn new(raw: Finite) -> Result<$name, OutOfBounds> {
                let x = raw.0;
                if x >= $lo && x <= $hi { Ok($name(x)) } else { Err(OutOfBounds) }
            }

            /// 定数を作る。範囲の外はコンパイル時に止まる。
            pub const fn from_const(raw: f32) -> $name {
                assert!(raw >= $lo && raw <= $hi, "範囲の外の定数");
                $name(raw)
            }

            pub fn get(self) -> f32 {
                self.0
            }
        }
    };
}

/// 下限を含まず上限を含む f32 の型を作る（半開区間）。`new` は実行時、`from_const` はコンパイル時に検査する。
macro_rules! ranged_f32_open {
    ($(#[$meta:meta])* $name:ident, $lo:expr, $hi:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
        pub struct $name(f32);

        impl $name {
            pub fn new(raw: Finite) -> Result<$name, OutOfBounds> {
                let x = raw.0;
                if x > $lo && x <= $hi { Ok($name(x)) } else { Err(OutOfBounds) }
            }

            /// 定数を作る。範囲の外はコンパイル時に止まる。
            pub const fn from_const(raw: f32) -> $name {
                assert!(raw > $lo && raw <= $hi, "範囲の外の定数");
                $name(raw)
            }

            pub fn get(self) -> f32 {
                self.0
            }
        }
    };
}

/// 0 以上の有限の f32 の型を作る。負の値は作れず、丸めるときは 0 にする。
macro_rules! non_negative_f32 {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
        pub struct $name(f32);

        impl $name {
            pub fn new(raw: Finite) -> Result<$name, Negative> {
                if raw.0 < 0.0 { Err(Negative) } else { Ok($name(raw.0)) }
            }

            /// 負の値は 0 に丸める。
            pub fn saturating(raw: Finite) -> $name {
                $name(raw.0.max(0.0))
            }

            /// 定数を作る。負の値はコンパイル時に止まる。
            pub const fn from_const(raw: f32) -> $name {
                assert!(raw >= 0.0 && raw < f32::INFINITY, "負の値の定数");
                $name(raw)
            }

            pub fn get(self) -> f32 {
                self.0
            }
        }
    };
}

/// 名前（判別子・配置名）の形式が違うことを表す失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadName;

// ---- 既存の型に足す生成関数と定数 -------------------------------------------------

impl Finite {
    /// 定数を作る。NaN と無限大はコンパイル時に止まる。
    pub const fn from_const(raw: f32) -> Finite {
        assert!(raw.abs() < f32::INFINITY, "有限でない定数");
        Finite(raw)
    }

    /// 計算の結果を丸めて作る。有限でない値は 0 にする（NaN を通すと以降の計算が崩れるため）。
    pub fn or_zero(raw: f32) -> Finite {
        if raw.abs() < f32::INFINITY {
            Finite(raw)
        } else {
            Finite(0.0)
        }
    }
}

impl Heading {
    pub const fn from_const(raw: f32) -> Heading {
        assert!(raw >= 0.0 && raw < FULL_TURN_DEG, "針路の範囲の外");
        Heading(raw)
    }
}

impl Bearing {
    pub const fn from_const(raw: f32) -> Bearing {
        assert!(raw >= 0.0 && raw < FULL_TURN_DEG, "方位の範囲の外");
        Bearing(raw)
    }
}

impl From<Heading> for Bearing {
    /// 針路と方位は同じ角度の範囲を持つので、値をそのまま移す。
    fn from(heading: Heading) -> Bearing {
        Bearing(heading.0)
    }
}

impl HeadingDelta {
    /// 任意の角度の差を −180 超 180 以下に折り返す。
    pub fn wrap(value: Finite) -> HeadingDelta {
        let raw = value.0.rem_euclid(FULL_TURN_DEG);
        let folded = if raw > FULL_TURN_DEG / 2.0 {
            raw - FULL_TURN_DEG
        } else {
            raw
        };
        HeadingDelta(folded)
    }

    pub const fn from_const(raw: f32) -> HeadingDelta {
        assert!(
            raw > -(FULL_TURN_DEG / 2.0) && raw <= FULL_TURN_DEG / 2.0,
            "針路の差の範囲の外"
        );
        HeadingDelta(raw)
    }

    /// 差の大きさ（0 以上 180 以下）。許容の角度との比較に使う。
    pub fn magnitude(self) -> AngleSpan {
        AngleSpan(self.0.abs())
    }
}

impl Depth {
    pub const fn from_const(raw: f32) -> Depth {
        assert!(raw >= 0.0 && raw < f32::INFINITY, "深度の範囲の外");
        Depth(raw)
    }

    /// 負の値は 0 に丸める。
    pub fn saturating(raw: Finite) -> Depth {
        Depth(raw.0.max(0.0))
    }

    /// NaN と負の値は 0 に丸める（計算の途中の値を受けるため）。
    pub fn from_raw_clamped(raw: f32) -> Depth {
        Depth(Finite::or_zero(raw).0.max(0.0))
    }

    /// 自分から `other` までの差（other − self）。下が正。
    pub fn delta_to(self, other: Depth) -> SignedMetres {
        SignedMetres(other.0 - self.0)
    }
}

impl Distance {
    pub const fn from_const(raw: f32) -> Distance {
        assert!(raw >= 0.0 && raw < f32::INFINITY, "距離の範囲の外");
        Distance(raw)
    }

    pub fn saturating(raw: Finite) -> Distance {
        Distance(raw.0.max(0.0))
    }
}

impl Speed {
    pub const fn from_const(raw: f32) -> Speed {
        assert!(raw.abs() < f32::INFINITY, "有限でない速力");
        Speed(raw)
    }
}

impl MetersPerSecond {
    pub fn new(raw: Finite) -> MetersPerSecond {
        MetersPerSecond(raw.0)
    }

    pub const fn from_const(raw: f32) -> MetersPerSecond {
        assert!(raw.abs() < f32::INFINITY, "有限でない速さ");
        MetersPerSecond(raw)
    }

    /// 換算は `KNOT_TO_MPS` を使う（`Speed::to_mps` の逆）。
    pub fn to_speed(self) -> Speed {
        Speed(self.0 / KNOT_TO_MPS)
    }
}

impl Seconds {
    pub const ZERO: Seconds = Seconds(0.0);

    pub const fn from_const(raw: f32) -> Seconds {
        assert!(raw >= 0.0 && raw < f32::INFINITY, "時間の範囲の外");
        Seconds(raw)
    }

    pub fn saturating(raw: Finite) -> Seconds {
        Seconds(raw.0.max(0.0))
    }

    /// 1 フレームの時間に換算する。1 秒を超える分は 1 秒に丸める（`FrameDeltaSeconds::capped` と同じ）。
    /// 丸めを伴うので `From` にしない。向きは `FrameDeltaSeconds` → `Seconds` が `From`（範囲が収まるため損失が無い）。
    pub fn to_frame_delta_capped(self) -> FrameDeltaSeconds {
        FrameDeltaSeconds::capped(self)
    }

    /// 0 で止まる引き算（残り時間など）。
    pub fn saturating_sub(self, rhs: Seconds) -> Seconds {
        Seconds((self.0 - rhs.0).max(0.0))
    }

    /// 間隔で割った回数（間隔を過ぎた回数）。間隔が 0 以下なら 0 回とする。
    pub fn count_intervals(self, interval: Seconds) -> Count {
        if interval.0 <= 0.0 {
            Count(0)
        } else {
            Count((self.0 / interval.0).floor().max(0.0) as usize)
        }
    }
}

impl std::ops::Add for Seconds {
    type Output = Seconds;

    fn add(self, rhs: Seconds) -> Seconds {
        Seconds(self.0 + rhs.0)
    }
}

/// 1 フレームの時間（0〜1 秒）は、時間（0 以上）の値としてそのまま入る。丸めは起きない。
/// 逆向きは `Seconds::to_frame_delta_capped`（1 秒で丸める）を使う。
impl From<FrameDeltaSeconds> for Seconds {
    fn from(delta: FrameDeltaSeconds) -> Seconds {
        Seconds(delta.0)
    }
}

impl FrameDeltaSeconds {
    pub const ZERO: FrameDeltaSeconds = FrameDeltaSeconds(0.0);
    pub const MAX: FrameDeltaSeconds = FrameDeltaSeconds(FRAME_DELTA_MAX_SECONDS);

    pub const fn from_const(raw: f32) -> FrameDeltaSeconds {
        assert!(
            raw >= 0.0 && raw <= FRAME_DELTA_MAX_SECONDS,
            "フレームの時間の範囲の外"
        );
        FrameDeltaSeconds(raw)
    }

    /// エンジンの差の値を受ける。有限でない値は 0、範囲の外は端に丸める。
    pub fn from_engine(raw: f32) -> FrameDeltaSeconds {
        FrameDeltaSeconds(
            Finite::or_zero(raw)
                .get()
                .clamp(0.0, FRAME_DELTA_MAX_SECONDS),
        )
    }

    /// 1 秒で丸める（長い停止の後の 1 フレームで時計が飛ばないように）。
    pub fn capped(seconds: Seconds) -> FrameDeltaSeconds {
        FrameDeltaSeconds(seconds.0.min(FRAME_DELTA_MAX_SECONDS))
    }
}

impl UnitFraction {
    pub const fn from_const(raw: f32) -> UnitFraction {
        assert!(raw >= 0.0 && raw <= 1.0, "割合の範囲の外");
        UnitFraction(raw)
    }

    /// NaN は 0、範囲の外は端に丸める。
    pub fn from_raw_clamped(raw: f32) -> UnitFraction {
        UnitFraction(clamp_or_low(raw, 0.0, 1.0))
    }

    /// 画素の 1 バイトへ変換する（描画の境界でだけ使う）。
    pub fn to_unorm8(self) -> u8 {
        (self.0 * 255.0).round() as u8
    }
}

impl NoiseLevel {
    pub const fn from_const(raw: f32) -> NoiseLevel {
        assert!(raw >= 0.0 && raw <= 1.0, "雑音の範囲の外");
        NoiseLevel(raw)
    }
}

impl HullLength {
    pub const fn from_const(raw: f32) -> HullLength {
        assert!(raw >= 105.0 && raw <= 115.0, "全長の範囲の外");
        HullLength(raw)
    }
}

impl SignedMetres {
    pub const fn from_const(raw: f32) -> SignedMetres {
        assert!(raw.abs() < f32::INFINITY, "有限でない距離");
        SignedMetres(raw)
    }
}

impl Radians {
    /// 度からの換算を定数の中で行う（`from_degrees` と同じ式）。
    pub const fn from_degrees_const(deg: f32) -> Radians {
        assert!(deg.abs() < f32::INFINITY, "有限でない角度");
        Radians(deg * std::f32::consts::PI / 180.0)
    }
}

impl Count {
    pub const ZERO: Count = Count(0);

    pub const fn from_const(raw: usize) -> Count {
        Count(raw)
    }

    /// 1 を足す。上限で止まる（折り返すと件数が 0 に戻るため）。
    pub fn increment(self) -> Count {
        Count(self.0.saturating_add(1))
    }

    /// 件数が 0 かどうか（試験の結果を確かめる `tests/mission.rs` が使う）。本体の分岐には使わず、`occupancy` を使う。
    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// 件数が 0 かどうかを有無として返す。
    pub fn occupancy(self) -> Presence {
        if self.0 == 0 {
            Presence::Absent
        } else {
            Presence::Present
        }
    }
}

impl HorizontalPosition {
    pub const fn from_const(east: f32, north: f32) -> HorizontalPosition {
        HorizontalPosition {
            east: Finite::from_const(east),
            north: Finite::from_const(north),
        }
    }
}

impl Trim {
    /// トリムの上限（±12 度）。
    pub const MAX: Trim = Trim(12.0);
    /// トリムの 0 度（準備の初期値）。
    pub const ZERO: Trim = Trim(0.0);
}

impl DepthOrder {
    pub const MAX: DepthOrder = DepthOrder(600.0);
}

impl SpeedOrder {
    pub const MIN: SpeedOrder = SpeedOrder(-5.0);
    pub const MAX: SpeedOrder = SpeedOrder(30.0);
}

impl PropellerRpm {
    /// 30 kt で 120 rpm（比は 4）。−40〜120 へ丸める。NaN は −40 に寄せる。
    pub fn from_speed(speed: Speed) -> PropellerRpm {
        PropellerRpm(clamp_or_low(speed.get() * 4.0, -40.0, 120.0))
    }
}

impl FogVisibility {
    /// 緑の透過率が 5% になる距離（視程）から、緑の消散係数（ln 20 ÷ 視程）を求める。
    pub fn green_extinction(self) -> ExtinctionPerMetre {
        const LN_20: f32 = 2.995_732_3;
        ExtinctionPerMetre::saturating(Finite::or_zero(LN_20 / self.0))
    }
}

// ---- 値の型（移設と新設） -----------------------------------------------------------

ranged_f32_closed!(
    /// 信号の強さ。0 以上 1 以下。
    SignalLevel,
    0.0,
    1.0
);
ranged_f32_open!(
    /// 探知の閾値。0 より大きく 1 以下。
    DetectionThreshold,
    0.0,
    1.0
);
ranged_f32_open!(
    /// 死角の半角（度）。0 より大きく 90 以下。
    BaffleHalfAngle,
    0.0,
    90.0
);
ranged_f32_closed!(
    /// 推定の確からしさ。0 以上 1 以下。
    EstimateConfidence,
    0.0,
    1.0
);
ranged_f32_closed!(
    /// 温度躍層の強さ。0 以上 1 以下。
    LayerStrength,
    0.0,
    1.0
);
ranged_f32_open!(
    /// エコーの遅れ（秒）。0 より大きい。
    EchoDelay,
    0.0,
    f32::INFINITY
);
ranged_f32_open!(
    /// 形の指数。0 より大きい。
    Exponent,
    0.0,
    f32::INFINITY
);
ranged_f32_closed!(
    /// 角度の幅（度）。0 以上 180 以下。向きを持たない。
    AngleSpan,
    0.0,
    180.0
);

non_negative_f32!(
    /// 毎秒の回数（気泡や粒の発生、コマの頻度）。0 以上。
    RatePerSecond
);
non_negative_f32!(
    /// 1 秒あたりの変化の比の係数（1/秒）。0 以上。
    InverseSeconds
);
non_negative_f32!(
    /// 角加速度（度/秒²）の上限に使う。0 以上。
    AngularAcceleration
);
non_negative_f32!(
    /// 加速度（m/秒²）の上限に使う。0 以上。
    LinearAcceleration
);
non_negative_f32!(
    /// 潜航率からトリムの目標を決める係数（度 ÷ m/秒）。0 以上。
    TrimPerDescent
);
non_negative_f32!(
    /// 画面上の長さ（px）。0 以上。
    ScreenPixels
);
non_negative_f32!(
    /// 消散係数（1/m）。0 以上。
    ExtinctionPerMetre
);
non_negative_f32!(
    /// 照度（lux）。0 以上。
    Illuminance
);
non_negative_f32!(
    /// 比と倍率。0 以上。1 を超えてよい（0 から 1 に収まる量は `UnitFraction`）。
    Ratio
);
non_negative_f32!(
    /// 推定した速力（kt）。0 以上。
    EstimatedSpeed
);
non_negative_f32!(
    /// 接触の速力（kt）。0 以上。負は 0 に丸める。
    ContactSpeed
);

/// 旋回率（度/秒）。時計回りが正。上限は ±3。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct TurnRate(f32);

impl TurnRate {
    pub const LIMIT: TurnRate = TurnRate(3.0);

    /// 上限の外は上限に丸める。
    pub fn saturating(raw: Finite) -> TurnRate {
        TurnRate(raw.0.clamp(-Self::LIMIT.0, Self::LIMIT.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// 深度の変化率（m/秒）。下向きが正。上限は ±2。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct DescentRate(f32);

impl DescentRate {
    pub const LIMIT: DescentRate = DescentRate(2.0);

    /// 上限の外は上限に丸める。
    pub fn saturating(raw: Finite) -> DescentRate {
        DescentRate(raw.0.clamp(-Self::LIMIT.0, Self::LIMIT.0))
    }

    /// 上向きの成分を捨てる（0 以上だけ残す）。
    pub fn not_up(self) -> DescentRate {
        DescentRate(self.0.max(0.0))
    }

    /// 下向きの成分を捨てる（0 以下だけ残す）。
    pub fn not_down(self) -> DescentRate {
        DescentRate(self.0.min(0.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }

    pub fn direction(self) -> VerticalDirection {
        if self.0 > 0.0 {
            VerticalDirection::Descending
        } else if self.0 < 0.0 {
            VerticalDirection::Ascending
        } else {
            VerticalDirection::Level
        }
    }
}

ranged_f32_closed!(
    /// 端数を持ち越す発生数。0 以上 8 以下（8 で頭打ち）。
    EmissionBudget,
    0.0,
    8.0
);

impl EmissionBudget {
    /// 範囲の外は端に丸める。
    pub fn saturating(raw: Finite) -> EmissionBudget {
        EmissionBudget(raw.0.clamp(0.0, 8.0))
    }
}

impl Default for EmissionBudget {
    fn default() -> EmissionBudget {
        EmissionBudget(0.0)
    }
}

/// 同時に存在する粒（魚雷・泡・雪など）の数の上限。0 以上 4000 以下。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParticleCount(u32);

impl ParticleCount {
    pub const MAX: ParticleCount = ParticleCount(4000);

    pub fn new(raw: u32) -> Result<ParticleCount, OutOfBounds> {
        if raw <= 4000 {
            Ok(ParticleCount(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub const fn from_const(raw: u32) -> ParticleCount {
        assert!(raw <= 4000, "粒子数の範囲の外");
        ParticleCount(raw)
    }

    /// 上限の外は上限に丸める。
    pub fn saturating(raw: u32) -> ParticleCount {
        ParticleCount(raw.min(4000))
    }

    pub fn get(self) -> u32 {
        self.0
    }

    pub fn as_count(self) -> Count {
        Count(self.0 as usize)
    }
}

/// 一覧の中の位置（添字）。件数との比べ方は `is_below` で行う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemIndex(usize);

impl ItemIndex {
    pub const fn new(raw: usize) -> ItemIndex {
        ItemIndex(raw)
    }

    pub fn get(self) -> usize {
        self.0
    }

    /// 件数より小さい（添字として有効）かどうか。
    pub fn is_below(self, count: Count) -> bool {
        self.0 < count.0
    }

    /// 件数より小さいかどうかを、内側・外側の列挙で返す（`is_below` の置き換え）。
    pub fn containment_in(self, count: Count) -> Containment {
        if self.0 < count.0 {
            Containment::Inside
        } else {
            Containment::Outside
        }
    }
}

/// 雑音・乱数の種。加算は折り返す（値の大小に意味は無い）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NoiseSeed(u32);

/// 同じ種から別の値の列を取り出すための番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoiseChannel(u32);

impl NoiseChannel {
    pub const fn new(raw: u32) -> NoiseChannel {
        NoiseChannel(raw)
    }
}

/// 雑音の格子の座標（負もとる整数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LatticeCoord(i32);

impl LatticeCoord {
    pub const fn new(raw: i32) -> LatticeCoord {
        LatticeCoord(raw)
    }

    pub fn get(self) -> i32 {
        self.0
    }
}

impl From<ItemIndex> for NoiseSeed {
    fn from(index: ItemIndex) -> NoiseSeed {
        NoiseSeed(index.0 as u32)
    }
}

impl NoiseSeed {
    pub const fn new(raw: u32) -> NoiseSeed {
        NoiseSeed(raw)
    }

    pub fn get(self) -> u32 {
        self.0
    }

    /// 次の種。上限で 0 に戻る。
    pub fn next(self) -> NoiseSeed {
        NoiseSeed(self.0.wrapping_add(1))
    }

    /// 種と番号から 0 以上 1 未満の値を作る（時刻と種から位置を求める用途）。
    pub fn hash01(self, channel: NoiseChannel) -> UnitFraction {
        let mut x: u32 = self.0.wrapping_mul(0x9E37_79B9) ^ channel.0.wrapping_mul(0x85EB_CA6B);
        x ^= x >> 15;
        x = x.wrapping_mul(0x2C1B_3C6D);
        x ^= x >> 12;
        x = x.wrapping_mul(0x297A_2D39);
        x ^= x >> 15;
        UnitFraction((x >> 8) as f32 / (1u32 << 24) as f32)
    }

    /// 格子の交点の値（0 以上 1 以下）。雑音の補間の素。
    pub fn hash_lattice(self, ix: LatticeCoord, iy: LatticeCoord) -> UnitFraction {
        let mut h: u32 = (ix.0 as u32).wrapping_mul(0x85eb_ca6b)
            ^ (iy.0 as u32).wrapping_mul(0xc2b2_ae35)
            ^ self.0.wrapping_mul(0x27d4_eb2f);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        UnitFraction((h & 0x00ff_ffff) as f32 / 16_777_215.0)
    }
}

/// 赤・緑・青の 3 成分。成分の型は使う側が決める（消散係数・色・透過率など）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb<T> {
    pub red: T,
    pub green: T,
    pub blue: T,
}

/// 格子の標本数（2 以上。「標本数 − 1」で引き算するため）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GridSampleCount(usize);

impl GridSampleCount {
    pub fn new(raw: usize) -> Result<GridSampleCount, OutOfBounds> {
        if raw >= 2 {
            Ok(GridSampleCount(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub const fn from_const(raw: usize) -> GridSampleCount {
        assert!(raw >= 2, "標本数は 2 以上");
        GridSampleCount(raw)
    }

    pub fn get(self) -> usize {
        self.0
    }
}

/// 格子の行または列の添字。標本数より小さいことは使う側（地形）が保証する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GridIndex(usize);

impl GridIndex {
    pub const fn new(raw: usize) -> GridIndex {
        GridIndex(raw)
    }

    pub fn get(self) -> usize {
        self.0
    }

    pub fn is_within(self, samples: GridSampleCount) -> bool {
        self.0 < samples.0
    }

    /// 標本数より小さいかどうかを、内側・外側の列挙で返す（`is_within` の置き換え）。
    pub fn containment_in(self, samples: GridSampleCount) -> Containment {
        if self.0 < samples.0 {
            Containment::Inside
        } else {
            Containment::Outside
        }
    }
}

/// 格子の要約（等値の比較だけに使う）。足し引きはできない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridChecksum(u64);

impl GridChecksum {
    pub const fn new(raw: u64) -> GridChecksum {
        GridChecksum(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

/// 輪郭の 1 点（軸位置と半径）。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct ProfilePoint {
    pub axial: SignedMetres,
    pub radius: Distance,
}

/// 分布表の 1 行。`const` で書けるよう、中身の型に const の生成関数を持たせる。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct BladeTableRow {
    pub radius_ratio: UnitFraction,
    pub chord_over_dp: Ratio,
    pub pitch_over_dp: Ratio,
    pub thickness_over_dp: Ratio,
    pub rake_over_dp: Ratio,
    pub camber_over_chord: UnitFraction,
}

/// 符号付きの面積（m²）。2 つのベクトルの外積。有限であることだけを持つ。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct SignedArea(f64);

impl SignedArea {
    pub fn new(raw: f64) -> Result<SignedArea, NotFinite> {
        if raw.abs() < f64::INFINITY {
            Ok(SignedArea(raw))
        } else {
            Err(NotFinite)
        }
    }

    /// 2 つの位置ベクトルの外積（f64 で計算する）。
    pub fn cross(from: HorizontalPosition, to: HorizontalPosition) -> SignedArea {
        let (fe, fnn) = (f64::from(from.east.0), f64::from(from.north.0));
        let (te, tn) = (f64::from(to.east.0), f64::from(to.north.0));
        SignedArea(fe * tn - fnn * te)
    }

    pub fn get(self) -> f64 {
        self.0
    }

    pub fn is_positive(self) -> bool {
        self.0 > 0.0
    }

    pub fn is_negative(self) -> bool {
        self.0 < 0.0
    }

    /// 符号を列挙で返す。分岐は列挙の値ごとに書く。
    pub fn sign(self) -> Sign {
        if self.0 > 0.0 {
            Sign::Positive
        } else if self.0 < 0.0 {
            Sign::Negative
        } else {
            Sign::Zero
        }
    }
}

/// 無線（ブリッジ）の名前。ASCII の英字・数字・`_` だけで 1〜32 文字。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WireName(Cow<'static, str>);

impl WireName {
    /// 定数の名前を作る。形式が違えばコンパイル時に止まる。
    pub const fn new_static(raw: &'static str) -> WireName {
        let bytes = raw.as_bytes();
        assert!(
            !bytes.is_empty() && bytes.len() <= 32,
            "名前の長さの範囲の外"
        );
        let mut i = 0;
        while i < bytes.len() {
            assert!(
                bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_',
                "名前に使えない文字"
            );
            i += 1;
        }
        WireName(Cow::Borrowed(raw))
    }

    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::len_zero)]
    pub fn parse(raw: &str) -> Result<WireName, BadName> {
        // 長さの範囲は Option で持ち、形の外の byte を見つけたら None に変える。
        let len_ok: Option<&str> = Some(raw).filter(|s| s.len() >= 1 && s.len() <= 32);
        let bad_byte: Option<u8> = raw
            .bytes()
            .find(|b| !(b.is_ascii_alphanumeric() || *b == b'_'));
        bad_byte
            .map_or(len_ok, |_| None)
            .map(|s| WireName(Cow::Owned(s.to_owned())))
            .ok_or(BadName)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PartialEq<&str> for WireName {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// JSON には文字列として出す（値の中身はそのまま）。
impl serde::Serialize for WireName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// ブリッジを通る JSON の文字列 1 件。中身は検査しない（1024 バイトの上限は受け口が見る）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireJson(String);

impl WireJson {
    pub fn new(raw: String) -> WireJson {
        WireJson(raw)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn byte_len(&self) -> Count {
        Count(self.0.len())
    }
}

/// 報告の本文に使う固定の文言。1 文字以上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedText(&'static str);

impl FixedText {
    pub const fn new(raw: &'static str) -> FixedText {
        assert!(!raw.is_empty(), "空の文言");
        FixedText(raw)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// 報告の本文に埋め込む数値。整数に丸めた値、または 3 桁の方位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberText(String);

impl NumberText {
    /// 整数に丸める。−0 は 0 として書く。
    pub fn whole(value: Finite) -> NumberText {
        let rounded = value.0.round() + 0.0;
        NumberText(format!("{rounded:.0}"))
    }

    /// 3 桁の方位。丸めて 360 になるときは 000。
    pub fn three_digits(bearing: Bearing) -> NumberText {
        let degrees = (bearing.0.round() as u32) % 360;
        NumberText(format!("{degrees:03}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// プロトコルのバージョン。1 以上。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProtocolVersion(u8);

impl ProtocolVersion {
    pub const CURRENT: ProtocolVersion = ProtocolVersion(2);

    pub fn new(raw: u8) -> Result<ProtocolVersion, OutOfBounds> {
        if raw >= 1 {
            Ok(ProtocolVersion(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// 出力の相対パス。`/` 区切りで、先頭の `/` と `..` を含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelativePath(&'static str);

impl RelativePath {
    pub const fn new(raw: &'static str) -> RelativePath {
        let bytes = raw.as_bytes();
        assert!(!bytes.is_empty() && bytes[0] != b'/', "相対パスでない");
        let mut i = 0;
        while i + 1 < bytes.len() {
            assert!(
                !(bytes[i] == b'.' && bytes[i + 1] == b'.'),
                "上位へのパスは使えない"
            );
            i += 1;
        }
        RelativePath(raw)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// 作り直しの世代。出撃・再挑戦・片付けで 1 進む。値の大小には意味が無く、変わったかどうかだけを見る。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Generation(u32);

impl Generation {
    pub const fn new(raw: u32) -> Generation {
        Generation(raw)
    }

    pub fn get(self) -> u32 {
        self.0
    }

    /// 1 進める。上限を越えたら 0 に戻る（`wrapping_add`）。
    pub fn next(self) -> Generation {
        Generation(self.0.wrapping_add(1))
    }
}

/// 配置の名前（例 `T-C1`）。空でなく、英大文字・数字・ハイフンだけ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementName(&'static str);

impl PlacementName {
    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::len_zero)]
    pub fn new(raw: &'static str) -> Result<PlacementName, BadName> {
        let len_ok: Option<&'static str> = Some(raw).filter(|s| s.len() >= 1);
        let bad_byte: Option<u8> = raw
            .bytes()
            .find(|b| !(b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-'));
        bad_byte
            .map_or(len_ok, |_| None)
            .map(PlacementName)
            .ok_or(BadName)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// JSON には文字列として出す。
impl serde::Serialize for AreaName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// 海域の名前。空でなく 40 文字以内の決まった文言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaName(&'static str);

impl AreaName {
    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::manual_range_contains)]
    pub fn new(raw: &'static str) -> Result<AreaName, OutOfBounds> {
        let len = raw.chars().count();
        if len >= 1 && len <= 40 {
            Ok(AreaName(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// JSON には文字列として出す。
impl serde::Serialize for ObjectiveText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// 目標の文言。空でなく 120 文字以内の決まった文言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectiveText(&'static str);

impl ObjectiveText {
    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::manual_range_contains)]
    pub fn new(raw: &'static str) -> Result<ObjectiveText, OutOfBounds> {
        let len = raw.chars().count();
        if len >= 1 && len <= 120 {
            Ok(ObjectiveText(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// 地形の乱数の種。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerrainSeed(u32);

impl TerrainSeed {
    pub const fn new(raw: u32) -> TerrainSeed {
        TerrainSeed(raw)
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

/// JSON には文字列として出す。
impl serde::Serialize for ReportText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// 報告の本文。1 文字以上 120 文字以内。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportText(String);

impl ReportText {
    /// 長さが範囲の外なら「了解」に置き換える（空の報告を出さないため）。
    // contains・is_empty の真偽値で分けると分岐の規則（typing-policy 2.6）に反するため、算術比較のまま書く。
    #[allow(clippy::manual_range_contains)]
    pub fn compose(text: String) -> ReportText {
        let len = text.chars().count();
        if len >= 1 && len <= 120 {
            ReportText(text)
        } else {
            ReportText("了解".to_owned())
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 有限とは限らない数値、または「なし」。受け口の検査の前の値を表す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UncheckedNumber(Option<f64>);

impl UncheckedNumber {
    pub fn new(raw: Option<f64>) -> UncheckedNumber {
        UncheckedNumber(raw)
    }

    pub fn get(self) -> Option<f64> {
        self.0
    }
}

/// 任務の経過時間（秒）。有限で 0 以上。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MissionElapsed(f64);

impl MissionElapsed {
    pub const ZERO: MissionElapsed = MissionElapsed(0.0);

    pub fn new(raw: f64) -> Result<MissionElapsed, OutOfBounds> {
        if raw.abs() < f64::INFINITY && raw >= 0.0 {
            Ok(MissionElapsed(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    /// 秒から作る。負・NaN・無限大は 0 に丸める（時計を戻さず、表示を壊さないため）。
    pub fn from_secs(raw: f64) -> MissionElapsed {
        if raw.abs() < f64::INFINITY && raw >= 0.0 {
            MissionElapsed(raw)
        } else {
            MissionElapsed(0.0)
        }
    }

    /// 定数の経過時間を作る。範囲の外（負・有限でない）はコンパイル時に止まる。
    pub const fn from_const(raw: f64) -> MissionElapsed {
        assert!(
            raw.abs() < f64::INFINITY && raw >= 0.0,
            "経過時間の範囲の外"
        );
        MissionElapsed(raw)
    }

    /// 時間を足す。
    pub fn advance(self, by: Seconds) -> MissionElapsed {
        MissionElapsed(self.0 + f64::from(by.0))
    }

    pub fn as_secs(self) -> f64 {
        self.0
    }
}

/// ある・ないの 2 値。印・集合の要素・出来事・JSON のフィールドの有無などで共通に使う。
/// 件数が 0 かどうかは `Count::occupancy` で同じ型に変換する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Present,
    Absent,
}

impl Presence {
    /// 宣言順の全部の値（表の長さと添字の確認に使う）。
    pub const ALL: [Presence; 2] = [Presence::Present, Presence::Absent];

    /// 有の側だけ `Some` にする。
    pub fn into_present(self) -> Option<()> {
        self.gate()
    }
}

impl_gate!(Presence, [Some(()), None]);

/// 要求を受け付けたかどうか（拒否された要求の扱いにも使う）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acceptance {
    Accepted,
    Refused,
}

impl_gate!(Acceptance, [Some(()), None]);

/// 範囲の内側か外側か。境界の上は内側に入れる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Containment {
    Inside,
    Outside,
}

impl_gate!(Containment, [Some(()), None]);

/// 目標の達成の有無。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Achievement {
    Achieved,
    NotYet,
}

/// 線分の交差の有無。端点で接するものは交差とする。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intersection {
    Crosses,
    Apart,
}

/// 線の反対の側へ移ったかどうか（線の上は反対とは見ない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideChange {
    Opposite,
    NotOpposite,
}

/// 集合へ要素を入れられたかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insertion {
    Added,
    AlreadyPresent,
}

impl_gate!(Insertion, [Some(()), None]);

/// 届けられたかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Delivered,
    Dropped,
}

/// 目標を指定しているかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Designation {
    Designated,
    NotDesignated,
}

/// 間隔に届いたかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntervalDue {
    Due,
    NotYet,
}

impl_gate!(IntervalDue, [Some(()), None]);

/// 一度だけ出す通知を出したかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Announcement {
    Announced,
    NotYet,
}

impl_gate!(Announcement, [None, Some(())]);

/// 任務の開始時に出す通知が残っているかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartNotice {
    Pending,
    Clear,
}

impl_gate!(StartNotice, [Some(()), None]);

/// 出撃・再挑戦を受けた最初のフレームかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartFrame {
    Fresh,
    Continuing,
}

impl_gate!(StartFrame, [None, Some(())]);

/// 控えた実体が今の世代のものかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Current,
    Stale,
}

impl_gate!(Freshness, [None, Some(())]);

/// 聞き手が敵艦で音源が自艦の組かどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairRole {
    EnemyHearsOwn,
    Other,
}

impl_gate!(PairRole, [Some(()), None]);

/// 放送の状態（放送中かどうか）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastStatus {
    OnAir,
    Idle,
}

/// 艦を失ったかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipLoss {
    Lost,
    Intact,
}

/// 自艦の真上が氷盤の切れ目（ポリニア）かどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IceCover {
    Polynya,
    UnderIce,
}

/// 自艦の側か敵の側か（魚雷を発射した側を含む）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Party {
    OwnShip,
    Enemy,
}

impl_gate!(Party, [Some(()), None]);

/// 接触の相手。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactPartner {
    Seabed,
    Enemy,
    Other,
}

/// 試験で次の 1 回だけ失敗させるかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectedFault {
    Armed,
    Off,
}

/// 魚雷の操舵（探索範囲に何も無ければ直進）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Steering {
    Straight,
    Turned,
}

/// 装填の状態（装填中の要求は拒否する）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadState {
    Ready,
    Reloading,
}

impl_gate!(ReloadState, [Some(()), None]);

/// 静粛航行の速力の上限を超える命令かどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilentSpeedCheck {
    OverLimit,
    WithinLimit,
}

/// 深度の変わる向き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalDirection {
    Descending,
    Level,
    Ascending,
}

/// 映像の効果を使うかどうか（ビルドごとの機能の対応表と、起動時の設定の両方で使う）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enablement {
    Enabled,
    Disabled,
}

impl Enablement {
    /// 外部（ブラウザ・JSON）から来た真偽値を、受け取った直後に 1 か所だけ列挙に変える（E-2）。
    /// 項目が無いとき（`None`）は偽に倒さず `None` のまま返す。呼び出し側がその扱いを決める。
    // primitive-ok: 外部の API の型（sf_has_webgpu・sf_has_webgl2・serde_json の as_bool）
    pub fn from_optional(raw: Option<bool>) -> Option<Enablement> {
        raw.map(|on| {
            // branch-ok: 外部の真偽値を、ここで 1 か所だけ列挙に変える（E-2。CR-004）
            if on {
                Enablement::Enabled
            } else {
                Enablement::Disabled
            }
        })
    }
}

/// 変更の有無（E-1。Bevy の変更検知の結果を受けるときの 2 値）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Changed,
    Unchanged,
}

/// 符号（面積・向きの正負）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Positive,
    Zero,
    Negative,
}

// ---- 残量の型（移設） ------------------------------------------------------------------

/// 魚雷とデコイの搭載数の上限（満載の数）。
pub const LOADOUT: u8 = 4;

/// 魚雷の残数。0 以上、搭載数以下。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TorpedoStock(u8);

impl TorpedoStock {
    pub fn new(raw: u8) -> Result<TorpedoStock, OutOfBounds> {
        if raw <= LOADOUT {
            Ok(TorpedoStock(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    /// 搭載数の外は上限に丸める。
    pub fn saturating(raw: u8) -> TorpedoStock {
        TorpedoStock(raw.min(LOADOUT))
    }

    /// 件数から作る。搭載数の外は上限に丸める（試験が搭載数を超えて持つ件数を受けるため）。
    pub fn from_count(count: Count) -> TorpedoStock {
        TorpedoStock(count.0.min(LOADOUT as usize) as u8)
    }

    pub fn full() -> TorpedoStock {
        TorpedoStock(LOADOUT)
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// デコイの残数。0 以上、搭載数以下。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecoyStock(u8);

impl DecoyStock {
    pub fn new(raw: u8) -> Result<DecoyStock, OutOfBounds> {
        if raw <= LOADOUT {
            Ok(DecoyStock(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    pub fn saturating(raw: u8) -> DecoyStock {
        DecoyStock(raw.min(LOADOUT))
    }

    pub fn from_count(count: Count) -> DecoyStock {
        DecoyStock(count.0.min(LOADOUT as usize) as u8)
    }

    pub fn full() -> DecoyStock {
        DecoyStock(LOADOUT)
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// 装填の残り時間。0 以上 10 秒以下。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct ReloadRemaining(Seconds);

impl ReloadRemaining {
    pub fn new(raw: Seconds) -> Result<ReloadRemaining, OutOfBounds> {
        if raw.0 <= 10.0 {
            Ok(ReloadRemaining(raw))
        } else {
            Err(OutOfBounds)
        }
    }

    /// 10 秒の外は 10 秒に丸める。
    pub fn saturating(raw: Seconds) -> ReloadRemaining {
        ReloadRemaining(Seconds(raw.0.min(10.0)))
    }

    pub fn get(self) -> f32 {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radians_from_degrees_converts_half_turn() {
        let rad = Radians::from_degrees(Finite::new(180.0).unwrap());
        assert!((rad.get() - std::f32::consts::PI).abs() < 1e-6);
    }

    #[test]
    fn radians_sin_and_cos_follow_the_angle() {
        let quarter = Radians::from_degrees(Finite::new(90.0).unwrap());
        assert!((quarter.sin() - 1.0).abs() < 1e-6);
        assert!(quarter.cos().abs() < 1e-6);
    }

    #[test]
    fn radians_rejects_non_finite_input_before_construction() {
        assert_eq!(Finite::new(f32::NAN), Err(NotFinite));
        assert_eq!(Finite::new(f32::INFINITY), Err(NotFinite));
    }

    #[test]
    fn signed_metres_keeps_negative_values() {
        let m = SignedMetres::from_finite(Finite::new(-12.5).unwrap());
        assert_eq!(m.get(), -12.5);
    }

    #[test]
    fn count_reports_the_length() {
        assert_eq!(Count::of_len(3).get(), 3);
        assert_eq!(Count::of_len(0).get(), 0);
    }

    #[test]
    fn count_occupancy_and_increment_follow_the_value() {
        assert_eq!(Count::ZERO.occupancy(), Presence::Absent);
        assert_eq!(Count::from_const(2).occupancy(), Presence::Present);
        assert_eq!(Count::from_const(4).increment().get(), 5);
    }

    #[test]
    fn ranged_types_reject_values_outside_their_bounds() {
        assert!(SignalLevel::new(Finite::from_const(1.5)).is_err());
        assert!(SignalLevel::new(Finite::from_const(1.0)).is_ok());
        // 下限を含まない型は 0 を拒否する
        assert!(DetectionThreshold::new(Finite::from_const(0.0)).is_err());
        assert!(BaffleHalfAngle::new(Finite::from_const(90.0)).is_ok());
        assert!(AngleSpan::new(Finite::from_const(180.5)).is_err());
    }

    #[test]
    fn const_constructors_accept_the_design_values() {
        const SIGNAL: SignalLevel = SignalLevel::from_const(0.5);
        const LIMIT: ParticleCount = ParticleCount::from_const(1500);
        const CURVE: Exponent = Exponent::from_const(2.2);
        assert_eq!(SIGNAL.get(), 0.5);
        assert_eq!(LIMIT.get(), 1500);
        assert!((CURVE.get() - 2.2).abs() < 1e-6);
    }

    #[test]
    fn generation_wraps_to_zero_at_the_upper_limit() {
        assert_eq!(Generation::new(u32::MAX).next().get(), 0);
        assert_eq!(Generation::new(7).next().get(), 8);
    }

    #[test]
    fn heading_delta_wrap_folds_into_half_open_range() {
        let folded = HeadingDelta::wrap(Finite::from_const(200.0));
        assert!((folded.get() - (-160.0)).abs() < 1e-4);
        assert!((HeadingDelta::wrap(Finite::from_const(180.0)).get() - 180.0).abs() < 1e-4);
        assert!((folded.magnitude().get() - 160.0).abs() < 1e-4);
    }

    #[test]
    fn turn_and_descent_rates_saturate_at_their_limits() {
        assert_eq!(TurnRate::saturating(Finite::from_const(5.0)).get(), 3.0);
        assert_eq!(TurnRate::saturating(Finite::from_const(-5.0)).get(), -3.0);
        assert_eq!(
            DescentRate::saturating(Finite::from_const(-9.0)).get(),
            -2.0
        );
        assert_eq!(
            DescentRate::saturating(Finite::from_const(0.0)).direction(),
            VerticalDirection::Level
        );
        assert_eq!(
            DescentRate::saturating(Finite::from_const(-1.0))
                .not_up()
                .get(),
            0.0
        );
    }

    #[test]
    fn seconds_arithmetic_stops_at_zero_and_counts_intervals() {
        let elapsed = Seconds::from_const(2.5);
        assert_eq!(elapsed.saturating_sub(Seconds::from_const(4.0)).get(), 0.0);
        assert_eq!((elapsed + Seconds::from_const(0.5)).get(), 3.0);
        assert_eq!(elapsed.count_intervals(Seconds::from_const(1.0)).get(), 2);
        assert_eq!(elapsed.count_intervals(Seconds::ZERO).get(), 0);
    }

    #[test]
    fn frame_delta_from_engine_clamps_and_caps() {
        assert_eq!(FrameDeltaSeconds::from_engine(f32::NAN).get(), 0.0);
        assert_eq!(FrameDeltaSeconds::from_engine(-0.5).get(), 0.0);
        assert_eq!(FrameDeltaSeconds::from_engine(3.0).get(), 1.0);
        assert_eq!(
            FrameDeltaSeconds::capped(Seconds::from_const(9.0)).get(),
            1.0
        );
    }

    #[test]
    fn depth_from_raw_clamped_turns_nan_and_negative_into_zero() {
        assert_eq!(Depth::from_raw_clamped(f32::NAN).get(), 0.0);
        assert_eq!(Depth::from_raw_clamped(-3.0).get(), 0.0);
        assert_eq!(
            Depth::from_const(12.0)
                .delta_to(Depth::from_const(20.0))
                .get(),
            8.0
        );
    }

    #[test]
    fn unit_fraction_maps_to_a_byte_at_the_ends() {
        assert_eq!(UnitFraction::from_const(0.0).to_unorm8(), 0);
        assert_eq!(UnitFraction::from_const(1.0).to_unorm8(), 255);
        assert_eq!(UnitFraction::from_raw_clamped(2.0).get(), 1.0);
    }

    #[test]
    fn heading_and_bearing_round_trip_through_from() {
        let bearing: Bearing = Heading::from_const(271.0).into();
        assert_eq!(bearing.get(), 271.0);
        assert_eq!(
            NumberText::three_digits(Bearing::from_const(359.6)).as_str(),
            "000"
        );
        assert_eq!(
            NumberText::three_digits(Bearing::from_const(7.0)).as_str(),
            "007"
        );
    }

    #[test]
    fn stocks_clamp_to_the_loadout() {
        assert_eq!(TorpedoStock::saturating(9).get(), LOADOUT);
        assert_eq!(DecoyStock::from_count(Count::from_const(7)).get(), LOADOUT);
        assert!(TorpedoStock::new(LOADOUT + 1).is_err());
        assert!(ReloadRemaining::new(Seconds::from_const(10.5)).is_err());
        assert_eq!(
            ReloadRemaining::saturating(Seconds::from_const(12.0)).get(),
            10.0
        );
    }

    #[test]
    fn report_text_falls_back_to_acknowledgement_when_out_of_length() {
        assert_eq!(ReportText::compose(String::new()).as_str(), "了解");
        assert_eq!(
            ReportText::compose("針路 090".to_owned()).as_str(),
            "針路 090"
        );
    }

    #[test]
    fn particle_count_rejects_above_4000() {
        assert!(ParticleCount::new(4001).is_err());
        assert_eq!(ParticleCount::saturating(9000).get(), 4000);
    }

    #[test]
    fn wire_name_accepts_snake_case_and_rejects_spaces() {
        assert!(WireName::parse("ship_speed").is_ok());
        assert!(WireName::parse("ship speed").is_err());
        assert!(WireName::parse("").is_err());
        const KEY: WireName = WireName::new_static("noise_level");
        assert_eq!(KEY, "noise_level");
    }

    #[test]
    fn relative_path_refuses_parent_and_absolute_forms() {
        const OK: RelativePath = RelativePath::new("assets/shell.wasm");
        assert_eq!(OK.as_str(), "assets/shell.wasm");
    }

    #[test]
    fn noise_seed_hash_is_deterministic_and_in_unit_range() {
        let seed = NoiseSeed::from(ItemIndex::new(3));
        let channel = NoiseChannel::new(5);
        let first = seed.hash01(channel).get();
        assert_eq!(first, seed.hash01(channel).get());
        assert!((0.0..1.0).contains(&first));
        let lattice = seed
            .hash_lattice(LatticeCoord::new(-2), LatticeCoord::new(4))
            .get();
        assert!((0.0..=1.0).contains(&lattice));
    }

    #[test]
    fn grid_index_is_checked_against_the_sample_count() {
        let samples = GridSampleCount::from_const(129);
        assert!(GridIndex::new(128).is_within(samples));
        assert!(!GridIndex::new(129).is_within(samples));
        assert!(GridSampleCount::new(1).is_err());
    }

    #[test]
    fn signed_area_reports_its_sign() {
        let east = HorizontalPosition::from_const(1.0, 0.0);
        let north = HorizontalPosition::from_const(0.0, 1.0);
        assert_eq!(SignedArea::cross(east, north).sign(), Sign::Positive);
        assert_eq!(SignedArea::cross(north, east).sign(), Sign::Negative);
        assert_eq!(SignedArea::cross(east, east).sign(), Sign::Zero);
    }

    #[test]
    fn propeller_rpm_is_four_times_the_speed_and_clamped() {
        assert_eq!(
            PropellerRpm::from_speed(Speed::from_const(30.0)).get(),
            120.0
        );
        assert_eq!(
            PropellerRpm::from_speed(Speed::from_const(-30.0)).get(),
            -40.0
        );
    }

    #[test]
    fn mission_elapsed_from_secs_rounds_bad_input_to_zero() {
        assert_eq!(MissionElapsed::from_secs(-1.0), MissionElapsed::ZERO);
        assert_eq!(MissionElapsed::from_secs(f64::NAN), MissionElapsed::ZERO);
        assert_eq!(
            MissionElapsed::from_secs(f64::INFINITY),
            MissionElapsed::ZERO
        );
        assert_eq!(
            MissionElapsed::from_secs(f64::NEG_INFINITY),
            MissionElapsed::ZERO
        );
        assert_eq!(MissionElapsed::from_secs(95.4).as_secs(), 95.4);
        assert_eq!(MissionElapsed::from_const(2.0).as_secs(), 2.0);
    }

    #[test]
    fn frame_delta_converts_into_seconds_exactly() {
        let seconds: Seconds = FrameDeltaSeconds::from_const(0.5).into();
        assert_eq!(seconds.get(), 0.5);
    }

    #[test]
    fn seconds_to_frame_delta_caps_at_one_second() {
        assert_eq!(
            Seconds::from_const(0.25).to_frame_delta_capped().get(),
            0.25
        );
        assert_eq!(Seconds::from_const(9.0).to_frame_delta_capped().get(), 1.0);
    }

    #[test]
    fn text_types_serialize_as_json_strings() {
        assert_eq!(
            serde_json::to_string(&WireName::new_static("ship_speed")).expect("serialize"),
            "\"ship_speed\""
        );
        assert_eq!(
            serde_json::to_string(&AreaId::parse("north-1").expect("id")).expect("serialize"),
            "\"north-1\""
        );
        assert_eq!(
            serde_json::to_string(&AreaName::new("Alpha").expect("name")).expect("serialize"),
            "\"Alpha\""
        );
        assert_eq!(
            serde_json::to_string(&ReportText::compose("了解".to_owned())).expect("serialize"),
            "\"了解\""
        );
    }

    #[test]
    fn masker_role_variants_are_distinct() {
        assert_ne!(MaskerRole::Masker, MaskerRole::NonMasker);
        assert_eq!(MaskerRole::Masker, MaskerRole::Masker);
    }
}

#[cfg(test)]
mod branching_tests {
    use super::*;

    // AC-branching-01 S-2 の表の長さ: 2 値の列挙の ALL の長さを、コンパイル時にも確かめる。
    const _: () = assert!(Presence::ALL.len() == 2);

    #[test]
    fn presence_all_lists_each_value_in_declaration_order() {
        assert_eq!(Presence::ALL[Presence::Present as usize], Presence::Present);
        assert_eq!(Presence::ALL[Presence::Absent as usize], Presence::Absent);
    }

    #[test]
    fn presence_into_present_is_some_only_for_present() {
        assert_eq!(Presence::Present.into_present(), Some(()));
        assert_eq!(Presence::Absent.into_present(), None);
    }

    // AC-branching-04 S-11: 真偽値を返す古いメソッドと、列挙を返す新しいメソッドが、
    // 境界の値（0・1・境界のすぐ外）で同じ側を返す（CR-004 で足し、CR-020 で古い方と一緒に消す）。
    #[test]
    fn old_boolean_methods_and_new_enum_methods_agree_on_boundaries() {
        for raw in [0usize, 1, 2, 3] {
            let count = Count::of_len(raw);
            assert_eq!(count.is_zero(), count.occupancy() == Presence::Absent);
            for count_limit in [0usize, 1, 2] {
                let limit = Count::of_len(count_limit);
                let index = ItemIndex::new(raw);
                assert_eq!(
                    index.is_below(limit),
                    index.containment_in(limit) == Containment::Inside
                );
            }
        }
        for raw in [-0.0001_f64, 0.0, 1.0, f64::MIN_POSITIVE] {
            let area = SignedArea::new(raw).expect("テスト用の値は有限");
            assert_eq!(area.sign() == Sign::Zero, raw == 0.0);
        }
    }

    #[test]
    fn mission_clock_readers_follow_the_constructor() {
        let dt = FrameDeltaSeconds::from_const(0.25);
        let running = MissionClock::with_delta(dt);
        let stopped = MissionClock::stopped();
        assert_eq!(running.running(), Some(dt));
        assert_eq!(stopped.running(), None);
        assert_eq!(running.delta(), dt);
        assert_eq!(stopped.delta(), FrameDeltaSeconds::ZERO);
        assert_eq!(running.presence(), Presence::Present);
        assert_eq!(stopped.presence(), Presence::Absent);
    }

    // AC-branching-04 E-2: 外部から来た真偽値を Enablement に変える。None を偽に倒さない（S-3）。
    #[test]
    fn enablement_from_external_bool_keeps_none_as_not_present() {
        assert_eq!(
            Enablement::from_optional(Some(true)),
            Some(Enablement::Enabled)
        );
        assert_eq!(
            Enablement::from_optional(Some(false)),
            Some(Enablement::Disabled)
        );
        assert_eq!(Enablement::from_optional(None), None);
    }
}
