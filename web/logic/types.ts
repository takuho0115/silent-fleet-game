// web/logic/ の型定義（型定義ディレクトリ。プリミティブはこのファイルの中身と生成関数の引数だけに使う）。
// 値の型（LinearGain・CutoffHz など）は生成関数（to〜）が検査を持ち、違反は null か範囲の端への丸めで返す（例外を投げない）。
// 出典: docs/detailed-design/web-audio-music.md 3.1・3.3.2、web-audio-cues.md 2.2・3.1（値の型の表）、
//       web-shell.md 2.2.1・3.2、web-hud.md 2.3、bridge-protocol（切断の理由・送信の結果は bridgeClient の契約）。

import type { AreaInfo, Notification, ReadyNotification } from "./events";
import type { ByteLimit, Count, DeployOrigin, DevLogMessage, HeaderTemplate, HeaderValue, WebOrigin } from "./values";
import { toByteLimit, toDeployOrigin, toHeaderValue } from "./values";

type Brand<T, B extends string> = T & { readonly __brand: B };

// ---- 音の値（web-audio-music 3.1）----

/** 音量（線形の利得）。0 以上 1.5 以下。範囲外は端へ丸める。NaN は 0 にする（設計は NaN を決めていない）。 */
export type LinearGain = Brand<number, "LinearGain">;

export function toLinearGain(raw: number): LinearGain {
  if (Number.isNaN(raw)) return 0 as LinearGain;
  return Math.min(1.5, Math.max(0, raw)) as LinearGain;
}

/** 低域通過のカットオフ（Hz）。20 以上 20000 以下。範囲外は端へ丸める。NaN は 20 にする（設計は NaN を決めていない）。 */
export type CutoffHz = Brand<number, "CutoffHz">;

export function toCutoffHz(raw: number): CutoffHz {
  if (Number.isNaN(raw)) return 20 as CutoffHz;
  return Math.min(20000, Math.max(20, raw)) as CutoffHz;
}

/** 効果音・スクリュー音などの利得。0 以上 1 以下の有限の数。範囲外は端へ丸める。NaN は 0（web-audio-cues 3.1）。 */
export type CueGain = Brand<number, "CueGain">;

export function toCueGain(raw: number): CueGain {
  if (Number.isNaN(raw)) return 0 as CueGain;
  return Math.min(1, Math.max(0, raw)) as CueGain;
}

/** スクリュー音の周期（秒）。正の有限の数。上下限は W-04 が決まってから決める（未記載の部分は検査しない）。 */
export type PropellerPeriod = Brand<number, "PropellerPeriod">;

export function toPropellerPeriod(raw: number): PropellerPeriod | null {
  return Number.isFinite(raw) && raw > 0 ? (raw as PropellerPeriod) : null;
}

// ---- 素材（web-audio-music 3.1・3.2）----

/** 素材の名前。英数字・`_`・`-`・`.` の 1〜64 文字。先頭は `.` にしない。`/`・`..`・`:` を含まない（SR-025）。 */
export type AssetName = Brand<string, "AssetName">;

export function toAssetName(raw: string): AssetName | null {
  if (raw.includes("..")) return null;
  return /^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,63}$/.test(raw) ? (raw as AssetName) : null;
}

/**
 * 取得先のオリジン（web-audio-music 3.1 の AssetOrigin）。HTTPS のオリジン 1 つ（パス・クエリ・認証情報・ポートを含まない）。
 * ローカルでは `toAssetOriginFor` が、ページと同じ http のオリジンだけを足して通す（RL-10、SR-027）。
 */
export type AssetOrigin = Brand<string, "AssetOrigin">;

export function toAssetOrigin(raw: string): AssetOrigin | null {
  return /^https:\/\/[A-Za-z0-9.-]+$/.test(raw) ? (raw as AssetOrigin) : null;
}

const LOCAL_HOSTNAMES: ReadonlySet<string> = new Set(["localhost", "127.0.0.1", "[::1]"]);

/**
 * 取得先のオリジンを、ページのオリジンとの関係まで見て検査する。
 * HTTPS のオリジンは通す。http は、ページと同じオリジンで、ホストがローカル（localhost・127.0.0.1・[::1]）のときだけ通す。
 */
export function toAssetOriginFor(raw: string, pageOrigin: WebOrigin): AssetOrigin | null {
  const https = toAssetOrigin(raw);
  if (https !== null) return https;
  try {
    const u = new URL(raw);
    if (u.protocol !== "http:" || u.origin !== raw || raw !== pageOrigin) return null;
    return LOCAL_HOSTNAMES.has(u.hostname) ? (raw as AssetOrigin) : null;
  } catch {
    return null;
  }
}

/** 内容の SHA-256。64 文字の小文字 16 進（SR-006）。 */
export type ContentHash = Brand<string, "ContentHash">;

export function toContentHash(raw: string): ContentHash | null {
  return /^[0-9a-f]{64}$/.test(raw) ? (raw as ContentHash) : null;
}

/** 先頭バイトの期待値。1 文字以上の印字可能な ASCII。 */
export type MagicBytes = Brand<string, "MagicBytes">;

export function toMagicBytes(raw: string): MagicBytes | null {
  return /^[\x20-\x7E]+$/.test(raw) ? (raw as MagicBytes) : null;
}

/** 素材の種別（概念モデル E-21）。 */
export type AssetKind = "soundfont" | "midi" | "playlist" | "sfx" | "voice" | "broadcast";

/** 素材の取得の結果。取得できなければ bytes を持たない（例外は投げない）。 */
export type AssetResult =
  | { readonly usable: true; readonly kind: AssetKind; readonly bytes: ArrayBuffer }
  | { readonly usable: false; readonly kind: AssetKind };

// ---- 音の障害・結果（web-audio-music 3.1、web-audio-cues 3.1）----

/** 音の障害の種別（SE-03・SE-04・SE-05・SE-13）。種別だけを渡し、文言・URL・パスは含めない。 */
export type AudioFailure = "start_failed" | "soundfont_unavailable" | "midi_unavailable" | "config_unavailable";

/** 音の開始の結果（EV-01）。 */
export type AudioOutcome = "orchestra" | "fallback" | "silent";

/** BGM の種類。 */
export type BgmKind = "orchestra" | "strings_chord" | "fallback_drone";

/** 効果音の種類（web-audio-cues 2.2）。 */
export type CueKind = "Propeller" | "Ping" | "Echo" | "TorpedoLaunch" | "DecoyRelease" | "TorpedoHit";

/** 効果音の再生の結果。 */
export type CueResult = "Started" | "AlreadyRunning" | "Unavailable";

/** スクリュー音が鳴っているか（音量が 0 かどうかでは決めない）。 */
export type PropellerState = "Stopped" | "Running";

/** 放送の再生の状態（NTF-11）。Paused は一時停止（NTF-07 の paused）で止めた曲で、再生位置を持つ（web-audio-cues 2.4）。 */
export type BroadcastPlayback = "Idle" | "Playing" | "Paused";

/** 部品ごとの一時停止の状態（web-audio-cues 2.1.1）。NTF-07 の state から決める。 */
export type CuePause = "Active" | "Paused";

/** 止めた音の再生位置（秒）。0 以上の有限の数。素材の長さを超えない（web-audio-cues 3.2）。 */
export type PlaybackOffset = Brand<number, "PlaybackOffset">;

export function toPlaybackOffset(raw: number): PlaybackOffset | null {
  return Number.isFinite(raw) && raw >= 0 ? (raw as PlaybackOffset) : null;
}

// ---- 画面・障害（web-shell 2.2.1・3.2、web-hud 2.3）----

/** 画面の区分（web-shell 2.2.1 の決定表の結果）。 */
export type Screen = "SCR-001" | "core_stopped" | "SCR-004" | "paused_overlay" | "none" | "SCR-002" | "SCR-005";

/** 任務の状態の写し（NTF-07 の最後の値）。「まだ受け取っていない」は unreceived。 */
export type MissionMirror = "none" | "running" | "paused" | "ended" | "unreceived";

/** 描画の方式。値は bootstrap のテストと loadCore の引数に合わせて小文字（設計書の表記は WebGPU / WebGL2）。 */
export type RenderBackend = "webgpu" | "webgl2";

/** 障害の種別（C-23 の障害の表示の入力）。 */
export type FaultKind = "core_load_failed" | "engine_start_failed" | "audio_start_failed" | "bgm_fallback";

// ---- ブリッジ（web-shell 2.1、bridgeClient の契約）----

/** コアの状態。一度 stopped になったら running に戻らない。 */
export type CoreStatus = "running" | "stopped";

/** 通知を捨てた理由（SE-09）。 */
export type DropReason = "unreadable" | "unknown_type" | "invalid_field";

/** 送信の結果。「送れなかった」は例外にしない。 */
export type SendResult =
  | { readonly status: "sent" }
  | { readonly status: "failed"; readonly reason: "no_core" | "sink_failed" };

/** NTF-01 で受け取った定義。受け取る前は null。 */
export interface Definitions {
  readonly limits: ReadyNotification["limits"];
  readonly areas: readonly AreaInfo[];
}

// ---- 有無・状態の列挙（真偽のフラグを置き換える。web-hud 3.5、web-shell 2.2、web-audio-music 3.2、web-audio-cues 2.2）----

/** 有る・無い（推定の位置、達成条件の描画、受け口の有無など。使う側が意味の名前を持つ）。 */
export type Presence = "present" | "absent";

export function presenceOf(has: boolean): Presence {
  return has ? "present" : "absent";
}

/** 目標を指定中か（AC-091）。 */
export type Designation = "designated" | "not_designated";

/** 画面の開閉（導入・確認の画面。web-shell 2.2.1）。 */
export type OpenState = "open" | "closed";

/** 海域を選べるか（web-shell 2.2）。 */
export type Selectability = "selectable" | "unavailable";

/** 音の再生を開始したか（web-audio-music 3.2）。 */
export type AudioStartState = "not_started" | "started";

/** 素材を繰り返すか（web-audio-cues 2.2 の継続 / 単発）。source.loop へ渡すときだけ真偽に戻す。 */
export type Looping = "loop" | "once";

/** catch した値が winit の制御フローか（web-shell 2.3）。 */
export type ThrownKind = "control_flow" | "failure";

/** catch・Promise の reject の値。言語の約束で型が決まらないため unknown のまま置く（外部の API）。 */
export type Thrown = unknown;

/** 検証の前の通知の値（JSON.parse の結果）。C-20 の検証を通るまで型を決めない（web-shell 2.1.2）。 */
export type RawPayload = unknown;

// ---- 素材の目録（web-audio-music 3.2）----

/** 素材 1 件の内容の指紋とバイト数。 */
export interface AssetEntry {
  readonly hash: ContentHash;
  readonly bytes: ByteLimit;
}

/** 素材の一覧。キーは AssetName の形式に合うものだけ、値は検査を通ったものだけを載せる。 */
export type AssetManifest = Readonly<Record<string, AssetEntry>>;

function parseAssetEntry(raw: unknown): AssetEntry | null {
  if (typeof raw !== "object" || raw === null) return null;
  const hash: unknown = "hash" in raw ? raw.hash : undefined;
  const bytes: unknown = "bytes" in raw ? raw.bytes : undefined;
  if (typeof hash !== "string" || typeof bytes !== "number") return null;
  const h = toContentHash(hash);
  const b = toByteLimit(bytes);
  return h === null || b === null ? null : { hash: h, bytes: b };
}

/** 外から来た素材の目録を読む。読めない項目は載せず、目録そのものが読めないときだけ null。 */
export function parseAssetManifest(raw: unknown): AssetManifest | null {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return null;
  const out: Record<string, AssetEntry> = {};
  for (const [name, value] of Object.entries(raw)) {
    const entry = parseAssetEntry(value);
    if (toAssetName(name) !== null && entry !== null) out[name] = entry;
  }
  return out;
}

/** 開発者向けの記録（web-shell 4.3）。種別の名前と件数だけを持つ。 */
export type DevEntry =
  | {
      readonly check: "subscription_count";
      readonly type: Notification["type"];
      readonly expected: Count;
      readonly actual: Count;
    }
  | {
      readonly stage: DevLogMessage;
      readonly fault?: FaultKind;
      readonly missing?: "hud";
      readonly backend?: RenderBackend;
    };

// ---- 配信（security-policy 4.5、infra 1 節。deploy/response-headers.ts が使う）----

/** 配信の対象。本体（Pages）と素材（R2 のカスタムドメイン）で、付ける一式の CSP などが違う。 */
export type DeployTarget = "page" | "asset";

/** ローカルの配信の種類。`dev` は Vite の開発サーバー（`npm run dev`）、`preview` は配信物（`npm run preview`）。 */
export type LocalMode = "dev" | "preview";

/** 有効・無効（HSTS を付けるかどうか。security-policy 4.5）。Rust の units.rs の Enablement（Enabled・Disabled）と同じ意味。 */
export type Enablement = "on" | "off";

/** Cross-Origin-Resource-Policy の値。本体と素材が同じオリジンなら same-origin、同じサイトの別オリジンなら same-site（infra 1 節）。 */
export type CrossOriginResourcePolicy = "same-origin" | "same-site";

/**
 * 雛形の印に入れる値。`assetOrigin` が null のときは素材を同じオリジンから配る（ローカルの配信）ので、印は空に置き換える。
 */
export interface HeaderTemplateValues {
  readonly assetOrigin: DeployOrigin | null;
  readonly crossOriginResourcePolicy: CrossOriginResourcePolicy;
}

/**
 * 雛形の印を置き換えて、配信する値として検査する。置き換えた後の値が `toHeaderValue` を通らなければ null。
 * 置き換えは関数の形で渡すので、値に `$` が入っても解釈されない。
 */
export function fillHeaderTemplate(template: HeaderTemplate, values: HeaderTemplateValues): HeaderValue | null {
  const filled = template
    .replaceAll("{assetOrigin}", () => values.assetOrigin ?? "")
    .replaceAll("{crossOriginResourcePolicy}", () => values.crossOriginResourcePolicy);
  return toHeaderValue(filled);
}

/** 配信元の 2 つのオリジン（deploy/env/<環境>.json の 2 つのキーだけ）。 */
export interface DeployOrigins {
  readonly pageOrigin: DeployOrigin;
  readonly assetOrigin: DeployOrigin;
}

/** 外から来た配信元の設定（JSON の値）を読む。キーがちょうど 2 つで、両方が DeployOrigin の形のときだけ返す。 */
export function parseDeployOrigins(raw: unknown): DeployOrigins | null {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return null;
  const keys = Object.keys(raw).sort();
  if (keys.length !== 2 || keys[0] !== "assetOrigin" || keys[1] !== "pageOrigin") return null;
  const page: unknown = "pageOrigin" in raw ? raw.pageOrigin : undefined;
  const asset: unknown = "assetOrigin" in raw ? raw.assetOrigin : undefined;
  if (typeof page !== "string" || typeof asset !== "string") return null;
  const p = toDeployOrigin(page);
  const a = toDeployOrigin(asset);
  return p === null || a === null ? null : { pageOrigin: p, assetOrigin: a };
}
