import type { CrewRole } from "./events";

export const ROLE_LABELS: Readonly<Record<CrewRole, string>> = {
  helm: "操舵",
  sonar: "ソナー",
  weapons: "水雷",
  xo: "副長",
};

/** 角度を [0, 360) に正規化する。 */
export function normalizeAngle(deg: number): number {
  const m: number = deg % 360;
  return m < 0 ? m + 360 : m;
}

/** 針路を 3 桁ゼロ詰めの度表記にする。例: 5 → "005°"、359.6 → "000°" */
export function formatHeading(deg: number): string {
  const r: number = Math.round(normalizeAngle(deg)) % 360;
  return `${String(r).padStart(3, "0")}°`;
}

/** 針路 → 目標への最短回頭量（-180〜180、正が右回頭）。 */
export function headingDelta(from: number, to: number): number {
  const d: number = normalizeAngle(to - from);
  return d > 180 ? d - 360 : d;
}

export function formatDepth(m: number): string {
  return `${m.toFixed(0)} m`;
}

export function formatSpeed(kt: number): string {
  return `${kt.toFixed(1)} kt`;
}

export function formatPitch(deg: number): string {
  const sign: string = deg > 0.05 ? "+" : "";
  return `${sign}${deg.toFixed(1)}°`;
}

/** HH:MM:SS（ローカル時刻） */
export function formatClock(d: Date): string {
  const p = (n: number): string => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

const CARDINALS: Readonly<Record<number, string>> = { 0: "N", 90: "E", 180: "S", 270: "W" };

export interface TapeTick {
  /** 中央を 0 とした横位置（度）。-span/2〜span/2 */
  readonly offset: number;
  readonly label: string;
  readonly major: boolean;
}

/** コンパステープの目盛り。10 度ごとに刻み、30 度ごとに数字、90 度ごとに方位を出す。 */
export function compassTicks(heading: number, span: number): TapeTick[] {
  const h: number = normalizeAngle(heading);
  const half: number = span / 2;
  const first: number = Math.ceil((h - half) / 10) * 10;
  const ticks: TapeTick[] = [];
  for (let a = first; a <= h + half; a += 10) {
    const abs: number = normalizeAngle(a);
    const cardinal: string | undefined = CARDINALS[abs];
    const major: boolean = abs % 30 === 0;
    const label: string = cardinal ?? (major ? String(abs).padStart(3, "0") : "");
    ticks.push({ offset: a - h, label, major });
  }
  return ticks;
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}
