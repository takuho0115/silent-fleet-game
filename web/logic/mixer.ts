import type { NavMode } from "./events";

export interface MixerTargets {
  /** BGM ローパスのカットオフ（Hz） */
  readonly cutoffHz: number;
  /** BGM マスターの線形ゲイン */
  readonly gain: number;
}

export const NORMAL_TARGETS: MixerTargets = { cutoffHz: 18000, gain: 0.8 };
export const SILENT_TARGETS: MixerTargets = { cutoffHz: 600, gain: 0.35 };

export function mixerTargetsForMode(mode: NavMode): MixerTargets {
  return mode === "silent" ? SILENT_TARGETS : NORMAL_TARGETS;
}

export interface PropellerTargets {
  /** スクリュー音の線形ゲイン */
  readonly gain: number;
  /** 振幅変調の速さ（Hz） */
  readonly modHz: number;
}

/** noise は 0〜1、speed はノット。範囲外は丸める。 */
export function propellerTargets(noise: number, speed: number): PropellerTargets {
  const n: number = Math.min(1, Math.max(0, noise));
  const s: number = Math.min(30, Math.max(0, Math.abs(speed)));
  return {
    gain: 0.02 + 0.28 * n * n,
    modHz: 0.8 + s * 0.45,
  };
}
