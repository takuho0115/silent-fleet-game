import { clamp } from "./format";

export type CommandKind = "heading" | "depth" | "speed" | "silent" | "ping";

export interface Command {
  readonly kind: CommandKind;
  readonly value: number;
}

export const RANGES = {
  heading: { min: 0, max: 360 },
  depth: { min: 0, max: 600 },
  speed: { min: -5, max: 30 },
} as const;

/** 入力欄の文字列から数値コマンドを作る。空欄・数値でない場合は null（送らない）。範囲外は丸める。 */
export function buildNumericCommand(
  kind: "heading" | "depth" | "speed",
  text: string,
): Command | null {
  const trimmed: string = text.trim();
  if (trimmed === "") return null;
  const v: number = Number(trimmed);
  if (!Number.isFinite(v)) return null;
  const r = RANGES[kind];
  const value: number = clamp(v, r.min, r.max);
  return { kind, value: kind === "heading" && value === 360 ? 0 : value };
}
