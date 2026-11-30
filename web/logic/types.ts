// web/logic/ の型定義（型定義ディレクトリ。プリミティブはこのファイルの中身と生成関数の引数だけに使う）。
// 値の型（LinearGain・CutoffHz など）は生成関数（to〜）が検査を持ち、違反は null か範囲の端への丸めで返す（例外を投げない）。
// 出典: docs/detailed-design/web-audio-music.md 3.1・3.3.2、web-audio-cues.md 2.2・3.1（値の型の表）、
//       web-shell.md 2.2.1・3.2、web-hud.md 2.3、bridge-protocol（切断の理由・送信の結果は bridgeClient の契約）。

import type { AreaInfo, ReadyNotification } from "./events";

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

/** 取得先のオリジン。HTTPS のオリジン 1 つ（パス・クエリ・認証情報・ポートを含まない）（RL-10、SR-027）。 */
export type AssetOrigin = Brand<string, "AssetOrigin">;

export function toAssetOrigin(raw: string): AssetOrigin | null {
  return /^https:\/\/[A-Za-z0-9.-]+$/.test(raw) ? (raw as AssetOrigin) : null;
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

/** 放送の再生の状態（NTF-11）。 */
export type BroadcastPlayback = "Idle" | "Playing";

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
