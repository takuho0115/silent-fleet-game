// ブラウザ側 → コアの下令（bridge.md 2.2・2.3）。`send_command(json)` に渡す JSON の形。
// 下令の値は、ブラウザ側では検査せず、そのまま渡す（範囲の丸めと拒否はコアが行う）。
// そのため数値のフィールドは `WireNumber`（有限とは限らない数値または null）にする。

import type { AreaId, WireNumber } from "./values";

/** 1 件の下令の JSON の上限（バイト）。超えたものはコアが拒否する（DE-01）。 */
export const COMMAND_MAX_BYTES = 1024;

/** コアのキューに積める件数の上限。超えた分は捨てる（SE-11）。 */
export const PENDING_LIMIT = 64;

/** 増減の対象の項目（CMD-04、CMD-16）。 */
export type HudItem = "heading" | "depth" | "speed";

/** 増減の向き（CMD-04）。 */
export type StepDirection = "increase" | "decrease";

/** 一時停止の契機（CMD-14）。 */
export type PauseTrigger = "requested" | "tab_hidden";

/** 下令欄の不備（CMD-16）。 */
export type InputFault = "all_blank" | "not_numeric";

/** 下令の種類の名前（`kind` の値）。 */
export type CommandKind =
  | "heading"
  | "depth"
  | "speed"
  | "adjust"
  | "silent"
  | "ping"
  | "designate_target"
  | "fire_torpedo"
  | "deploy_decoy"
  | "start_broadcast"
  | "sortie"
  | "retry"
  | "return_to_selection"
  | "pause"
  | "resume"
  | "input_fault"
  | "broadcast_asset";

/**
 * 下令 1 件。判別共用体で、`kind` ごとに持つフィールドが決まる。
 * `items` は `not_numeric` のとき 1 つ以上要るため、タプルで表す。
 */
export type Command =
  | { readonly kind: "heading"; readonly value: WireNumber }
  | { readonly kind: "depth"; readonly value: WireNumber }
  | { readonly kind: "speed"; readonly value: WireNumber }
  | { readonly kind: "adjust"; readonly item: HudItem; readonly direction: StepDirection }
  | { readonly kind: "silent"; readonly enabled: boolean }
  | { readonly kind: "ping" }
  | { readonly kind: "designate_target"; readonly targetId: WireNumber }
  | { readonly kind: "fire_torpedo" }
  | { readonly kind: "deploy_decoy" }
  | { readonly kind: "start_broadcast" }
  | { readonly kind: "sortie"; readonly areaId: AreaId }
  | { readonly kind: "retry" }
  | { readonly kind: "return_to_selection" }
  | { readonly kind: "pause"; readonly trigger: PauseTrigger }
  | { readonly kind: "resume" }
  | {
      readonly kind: "input_fault";
      readonly fault: "not_numeric";
      readonly items: readonly [HudItem, ...HudItem[]];
    }
  | { readonly kind: "input_fault"; readonly fault: "all_blank"; readonly items: readonly HudItem[] }
  | { readonly kind: "broadcast_asset"; readonly available: boolean };
