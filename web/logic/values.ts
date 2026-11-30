// 値の型（web/logic/ は型定義ディレクトリ）。Rust 側 src/units.rs と同じ制約を課す。
// プリミティブ（number・string）は、この型の中身と、下の生成関数の引数だけに使う。
// 生成関数は検査だけを持ち、違反は null を返す（例外を投げない）。
// 値の検査は外部から来る JSON に対して行う。検査を通った値だけを型の名前で渡す。

type Brand<T, B extends string> = T & { readonly __brand: B };

/** 有限の数値（NaN と無限大でない）。 */
export type Finite = Brand<number, "Finite">;

/** 針路・方位（度）。0 以上 360 未満。北が 0、時計回り。 */
export type Heading = Brand<number, "Heading">;
export type Bearing = Brand<number, "Bearing">;

/** 深度（m）。0 以上。下が正。 */
export type DepthM = Brand<number, "Depth">;

/** 距離（m）。0 以上。 */
export type DistanceM = Brand<number, "Distance">;

/** 速力（kt）。有限。前進が正。 */
export type SpeedKt = Brand<number, "Speed">;

/** 推定した速力（kt）。0 以上。 */
export type EstimatedSpeedKt = Brand<number, "EstimatedSpeed">;

/** トリム（度）。−12 以上 12 以下。艦首上げが正。 */
export type Trim = Brand<number, "Trim">;

/** 時間（秒）。0 以上。任務の時計の経過時間にも使う。 */
export type ElapsedSeconds = Brand<number, "Seconds">;

/** 雑音の大きさ。0 以上 1 以下。 */
export type NoiseLevel = Brand<number, "NoiseLevel">;

/** 探知した目標の ID。1 以上の整数。 */
export type TargetId = Brand<number, "TargetId">;

/** 魚雷・デコイの残り。0 以上 4 以下の整数。 */
export type TorpedoStock = Brand<number, "TorpedoStock">;
export type DecoyStock = Brand<number, "DecoyStock">;

/** 海域の ID。英小文字・数字・ハイフン、1〜32 文字。既知かどうかは C-02 が判定する。 */
export type AreaId = Brand<string, "AreaId">;

/** 海域の名称（1〜40 文字）と任務の目的（1〜120 文字）。 */
export type AreaName = Brand<string, "AreaName">;
export type Objective = Brand<string, "Objective">;

/** 乗組員の報告の本文（1〜120 文字）。固定の文言と数値の埋め込みだけ。 */
export type ReportText = Brand<string, "ReportText">;

/** 通知の形式のバージョン（1 以上の整数）。 */
export type ProtocolVersion = Brand<number, "ProtocolVersion">;

/**
 * ブラウザから出す数値の入力。有限とは限らず、「なし」も含む。
 * JSON.stringify は NaN と無限大を null にするため、null は「数値でない」として扱う（DE-02）。
 */
export type WireNumber = number | null;

/** 2 つの位置の水平成分（m）。東向き・北向きの正。`HorizontalPosition` は海域の中心が原点。 */
export interface HorizontalPosition {
  readonly eastM: Finite;
  readonly northM: Finite;
}

/** 自艦からの相対位置（m）。推定した目標の位置の表示に使う。 */
export interface HorizontalOffset {
  readonly eastM: Finite;
  readonly northM: Finite;
}

/** 有限の数値を検査する。NaN と無限大は null。 */
export function toFinite(raw: number): Finite | null {
  return Number.isFinite(raw) ? (raw as Finite) : null;
}

/** 針路・方位。有限で 0 以上 360 未満。範囲外は null（丸めは呼び出し側が行う）。 */
export function toHeading(raw: number): Heading | null {
  return Number.isFinite(raw) && raw >= 0 && raw < 360 ? (raw as Heading) : null;
}

export function toBearing(raw: number): Bearing | null {
  return Number.isFinite(raw) && raw >= 0 && raw < 360 ? (raw as Bearing) : null;
}

export function toDepthM(raw: number): DepthM | null {
  return Number.isFinite(raw) && raw >= 0 ? (raw as DepthM) : null;
}

export function toDistanceM(raw: number): DistanceM | null {
  return Number.isFinite(raw) && raw >= 0 ? (raw as DistanceM) : null;
}

export function toSpeedKt(raw: number): SpeedKt | null {
  return Number.isFinite(raw) ? (raw as SpeedKt) : null;
}

export function toEstimatedSpeedKt(raw: number): EstimatedSpeedKt | null {
  return Number.isFinite(raw) && raw >= 0 ? (raw as EstimatedSpeedKt) : null;
}

export function toTrim(raw: number): Trim | null {
  return Number.isFinite(raw) && raw >= -12 && raw <= 12 ? (raw as Trim) : null;
}

export function toElapsedSeconds(raw: number): ElapsedSeconds | null {
  return Number.isFinite(raw) && raw >= 0 ? (raw as ElapsedSeconds) : null;
}

export function toNoiseLevel(raw: number): NoiseLevel | null {
  return Number.isFinite(raw) && raw >= 0 && raw <= 1 ? (raw as NoiseLevel) : null;
}

export function toTargetId(raw: number): TargetId | null {
  return Number.isInteger(raw) && raw >= 1 ? (raw as TargetId) : null;
}

export function toTorpedoStock(raw: number): TorpedoStock | null {
  return Number.isInteger(raw) && raw >= 0 && raw <= 4 ? (raw as TorpedoStock) : null;
}

export function toDecoyStock(raw: number): DecoyStock | null {
  return Number.isInteger(raw) && raw >= 0 && raw <= 4 ? (raw as DecoyStock) : null;
}

/** 海域の ID の形式（英小文字・数字・ハイフン、1〜32 文字）。既知の海域かは見ない。 */
export function toAreaId(raw: string): AreaId | null {
  return /^[a-z0-9-]{1,32}$/.test(raw) ? (raw as AreaId) : null;
}

export function toAreaName(raw: string): AreaName | null {
  const n = [...raw].length;
  return n >= 1 && n <= 40 ? (raw as AreaName) : null;
}

export function toObjective(raw: string): Objective | null {
  const n = [...raw].length;
  return n >= 1 && n <= 120 ? (raw as Objective) : null;
}

export function toReportText(raw: string): ReportText | null {
  const n = [...raw].length;
  return n >= 1 && n <= 120 ? (raw as ReportText) : null;
}

export function toProtocolVersion(raw: number): ProtocolVersion | null {
  return Number.isInteger(raw) && raw >= 1 ? (raw as ProtocolVersion) : null;
}
