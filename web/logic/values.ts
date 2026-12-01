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

/** 件数・要素数。0 以上の整数（Rust の `Count` と対応）。 */
export type Count = Brand<number, "Count">;

export function toCount(raw: number): Count | null {
  return Number.isInteger(raw) && raw >= 0 ? (raw as Count) : null;
}

// ---- 時間・画面・音の値（web-hud 2.3・3.1・3.4・3.5、web-audio-music 3.1、web-shell 2.2）----

/** 経過時間・間隔（ミリ秒）。有限で 0 以上。 */
export type Milliseconds = Brand<number, "Milliseconds">;

export function toMilliseconds(raw: number): Milliseconds | null {
  return Number.isFinite(raw) && raw >= 0 ? (raw as Milliseconds) : null;
}

/** 待ち時間（setTimeout に渡すミリ秒）。1 以上の整数。 */
export type TimeoutMs = Brand<number, "TimeoutMs">;

export function toTimeoutMs(raw: number): TimeoutMs | null {
  return Number.isInteger(raw) && raw >= 1 ? (raw as TimeoutMs) : null;
}

/** 素材の読み込みの待ち時間（web-audio-music 3.1 の LoadTimeoutMs）。 */
export type LoadTimeoutMs = TimeoutMs;

/** canvas の座標・長さ（画素）。有限の実数。 */
export type PixelCoord = Brand<number, "PixelCoord">;

export function toPixelCoord(raw: number): PixelCoord | null {
  return Number.isFinite(raw) ? (raw as PixelCoord) : null;
}

/** 明るさ。0 以上 255 以下。範囲外は端へ丸める。NaN は 0 にする（設計は NaN を決めていない）。 */
export type Brightness = Brand<number, "Brightness">;

export function toBrightness(raw: number): Brightness {
  if (Number.isNaN(raw)) return 0 as Brightness;
  return Math.min(255, Math.max(0, raw)) as Brightness;
}

/** バイト数の上限（正の整数）。上限の具体値は設計が決めていないので、ここでは下限だけを検査する。 */
export type ByteLimit = Brand<number, "ByteLimit">;

export function toByteLimit(raw: number): ByteLimit | null {
  return Number.isInteger(raw) && raw >= 1 ? (raw as ByteLimit) : null;
}

/** 素材の種類ごとの構造の上限（正の整数。web-audio-music 3.1）。上限の具体値は 3.2 の表が決める。 */
export type EventLimit = Brand<number, "EventLimit">;

export function toEventLimit(raw: number): EventLimit | null {
  return Number.isInteger(raw) && raw >= 1 ? (raw as EventLimit) : null;
}

/** 画面に出す文言。HTML として解釈しない。設計は長さを決めていないので、ここでは検査しない。 */
export type DisplayText = Brand<string, "DisplayText">;

export function toDisplayText(raw: string): DisplayText {
  return raw as DisplayText;
}

/** 開発者向けの記録の 1 行（1 文字以上）。ファイルパスを含めないのは書く側の約束（WH-07）。 */
export type DevLogMessage = Brand<string, "DevLogMessage">;

export function toDevLogMessage(raw: string): DevLogMessage | null {
  return raw.length >= 1 ? (raw as DevLogMessage) : null;
}

/**
 * ページのオリジン 1 つ（スキーム・ホスト・ポートだけ。パス・クエリ・認証情報を含まない）。http も通す。
 * 素材の取得先の型は `AssetOrigin`（types.ts）で、HTTPS に限る（RL-10、SR-027）。
 */
export type WebOrigin = Brand<string, "WebOrigin">;

export function toWebOrigin(raw: string): WebOrigin | null {
  try {
    return new URL(raw).origin === raw ? (raw as WebOrigin) : null;
  } catch {
    return null;
  }
}

// ---- 応答ヘッダー・配信の値（security-policy 4.5、infra 1 節。deploy/response-headers.ts が使う）----

/** HTTP のヘッダー名（RFC 9110 の token）。英数字と `!#$%&'*+-.^_`|~` の 1 文字以上。コロン・空白・改行を含まない。 */
export type HeaderName = Brand<string, "HeaderName">;

export function toHeaderName(raw: string): HeaderName | null {
  return /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(raw) ? (raw as HeaderName) : null;
}

/**
 * HTTP のヘッダーの値。印字可能な ASCII と水平タブだけを通す（CR・LF・NUL などの制御文字は拒み、ヘッダー注入を止める）。
 * 前後の空白は拒む（受け手が落とすため、配信される値と生成した値が食い違うのを防ぐ）。空の値は通す。
 */
export type HeaderValue = Brand<string, "HeaderValue">;

export function toHeaderValue(raw: string): HeaderValue | null {
  if (!/^[\t\x20-\x7E]*$/.test(raw)) return null;
  return raw === raw.trim() ? (raw as HeaderValue) : null;
}

/**
 * 配信元のオリジン（deploy/env/<環境>.json の pageOrigin・assetOrigin）。HTTPS のみ、ホストは小文字の英数字とハイフンとドットだけ。
 * パス・クエリ・認証情報・ポートを含まない（env の検査で port は空と決める）。
 * ページの取得元の `WebOrigin`（http も通す）と、素材の取得先の `AssetOrigin`（ローカルの http を足す）とは検査の範囲が違うので、別の型にする。
 */
export type DeployOrigin = Brand<string, "DeployOrigin">;

export function toDeployOrigin(raw: string): DeployOrigin | null {
  return /^https:\/\/[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*$/.test(raw)
    ? (raw as DeployOrigin)
    : null;
}

/**
 * 配信するファイルの名前（拡張子を持つ 1 つの名前）。英数字・`_`・`-`・`.` の並び。先頭は `.` にしない、`..` を含まない、
 * 最後の `.` の後ろに英数字を 1 文字以上持つ。`/`・`\` を含まないので、名前からパスの別の場所を指せない（SR-025 と同じ考え）。
 */
export type FileName = Brand<string, "FileName">;

export function toFileName(raw: string): FileName | null {
  if (raw.includes("..")) return null;
  return /^[A-Za-z0-9_-][A-Za-z0-9_.-]*\.[A-Za-z0-9]+$/.test(raw) ? (raw as FileName) : null;
}

/** ファイルの拡張子（小文字の英数字 1 文字以上）。Content-Type の表を引くキーにする。 */
export type FileExtension = Brand<string, "FileExtension">;

export function toFileExtension(raw: string): FileExtension | null {
  return /^[a-z0-9]+$/.test(raw) ? (raw as FileExtension) : null;
}

/** 名前の最後の `.` の後ろを、小文字にして取り出す。`FileName` は拡張子を持つので、通常は null にならない。 */
export function extensionOf(name: FileName): FileExtension | null {
  return toFileExtension(name.slice(name.lastIndexOf(".") + 1).toLowerCase());
}

/**
 * Content-Type の値（media-type）。`型/部分型` の後に `; 名前=値` を続けてよい（区切りは「; 」の形だけ）。
 * 例: `text/html; charset=utf-8`・`application/wasm`。ASCII の token だけを通し、改行を含まない。
 */
export type ContentTypeValue = Brand<string, "ContentTypeValue">;

export function toContentTypeValue(raw: string): ContentTypeValue | null {
  return /^[A-Za-z0-9!#$&^_.+-]+\/[A-Za-z0-9!#$&^_.+-]+(; [A-Za-z0-9!#$&^_.+-]+=[A-Za-z0-9!#$&^_.+-]+)*$/.test(raw)
    ? (raw as ContentTypeValue)
    : null;
}

/**
 * 応答ヘッダーの値の雛形（deploy/response-headers.json の値）。`{assetOrigin}` と `{crossOriginResourcePolicy}` の印を含んでよい。
 * ほかの `{…}` と、改行・NUL を拒む（置き換えた後の値は `fillHeaderTemplate`（types.ts）が `toHeaderValue` で検査する）。
 */
export type HeaderTemplate = Brand<string, "HeaderTemplate">;

export function toHeaderTemplate(raw: string): HeaderTemplate | null {
  if (/[\r\n\u0000]/.test(raw)) return null;
  const rest = raw.replace(/\{(?:assetOrigin|crossOriginResourcePolicy)\}/g, "");
  return /[{}]/.test(rest) ? null : (raw as HeaderTemplate);
}

/**
 * ファイルの絶対パス（Node の fs と Vite の出力先に渡す値）。空でなく、POSIX の `/` 始まりか Windows の `C:\` `C:/` 始まり。
 * `..` の区間（`/` と `\` で区切った名前）と NUL を含まない。`.` の区間は拒まない（正規化は呼び出し側の約束）。
 */
export type FilePath = Brand<string, "FilePath">;

export function toFilePath(raw: string): FilePath | null {
  if (raw.includes("\u0000")) return null;
  if (!/^(\/|[A-Za-z]:[\\/])/.test(raw)) return null;
  return raw.split(/[\\/]/).includes("..") ? null : (raw as FilePath);
}

