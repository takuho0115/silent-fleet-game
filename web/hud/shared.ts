// HUD の 4 つのコンポーネント（C-22〜C-25）が共有する小さな部品。
// 通知は C-20 の購読で受け、JSON を直接扱わない（WH-08）。

import type { BridgeClient } from "../logic/events";
import type { MissionStateNotification } from "../logic/events";

/** 通知の購読の口。C-20 のクライアントを渡せる。 */
export type Subscriber = Pick<BridgeClient, "subscribe">;

/** 下令の送り口。送信の失敗は C-20 が扱うので、戻り値を見ない（SE-12）。 */
export type OrderSender = Pick<BridgeClient, "send">;

/** 画面上の座標・長さ（ピクセル）。 */
export type PixelCoord = number; // primitive-ok: 型定義に 画面上の座標（ピクセル）の型が無い

/** 経過した時間（ミリ秒）。 */
export type Milliseconds = number; // primitive-ok: 型定義に 画面の更新で使うミリ秒の型が無い

/** 描画の明るさ（0〜255 の目安）。 */
export type Brightness = number; // primitive-ok: 型定義に 描画の明るさの型が無い

/** HUD が結び付ける要素の ID（web-hud 3.6）。 */
export type HudElementId =
  | "orders"
  | "in-heading"
  | "in-depth"
  | "in-speed"
  | "btn-silent"
  | "btn-ping"
  | "btn-torpedo"
  | "btn-decoy"
  | "btn-uqc"
  | "status"
  | "mode-badge"
  | "v-heading"
  | "t-heading"
  | "v-depth"
  | "t-depth"
  | "v-speed"
  | "t-speed"
  | "v-pitch"
  | "noise-fill"
  | "noise-meter"
  | "v-noise"
  | "compass-tape"
  | "crew-log"
  | "sonar-canvas"
  | "tactical-canvas"
  | "tactical-targets"
  | "weapon-stock";

/**
 * 要素を探す。無いときは例外を投げず null を返し、開発者向けの記録に出す（WH-07）。
 * 記録にはファイルパスを含めない。
 */
export function findElement<T extends HTMLElement>(id: HudElementId): T | null {
  const el: HTMLElement | null = document.getElementById(id);
  if (el === null) {
    console.warn(`[hud] 要素 #${id} が無いので、その処理を飛ばします`);
    return null;
  }
  return el as T;
}

/** 任務の状態（E-06）。「待機」は状態ではなく、任務が無いこと。 */
export type MissionPhase = "in_progress" | "paused" | "ended";

/** 任務の有無（RL-05）。「なし」を状態の値や空文字で表さない。 */
export type MissionPresence = { readonly kind: "absent" } | { readonly kind: "present"; readonly phase: MissionPhase };

export const ABSENT: MissionPresence = { kind: "absent" };

/**
 * NTF-07 → 任務の有無。W-17: null が「なし」、3 つの文字列が「あり」。それ以外は捨てる（null を返す）。
 */
export function toMissionPresence(n: MissionStateNotification): MissionPresence | null {
  const state: MissionStateNotification["state"] = n.state;
  if (state === null) return ABSENT;
  if (state === "in_progress" || state === "paused" || state === "ended") return { kind: "present", phase: state };
  return null;
}

export function isInProgress(p: MissionPresence) {
  return p.kind === "present" && p.phase === "in_progress";
}
