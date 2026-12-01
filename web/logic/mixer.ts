// BGM の目標値（C-27。docs/detailed-design/web-audio-music.md 3.3.2）。DOM と Web Audio に触れない純粋な関数だけを持つ。
// 区分ごとの値は初期値の案（U-WM-02）。聞いて調整するときはこの表だけを直す。

import type { NavigationMode, SituationNotification } from "./events";
import { toCutoffHz, toLinearGain } from "./types";
import type { CutoffHz, LinearGain } from "./types";

type Brand<T, B extends string> = T & { readonly __brand: B };

/** 戦況の区分（NTF-09 の値）。 */
export type SituationClass = SituationNotification["level"];

/** MIDI のチャンネル。0 以上 15 以下の整数。 */
export type MidiChannel = Brand<number, "MidiChannel">;

/** 有効にする MIDI チャンネルの集合（重複なし、昇順）。チャンネルと楽器の対応は素材が決まってから確定する（U-WM-04）。 */
export type EnsembleProfile = readonly MidiChannel[];

export interface MixerTargets {
  readonly cutoffHz: CutoffHz;
  readonly gain: LinearGain;
  readonly ensemble: EnsembleProfile;
}

function channelRange(last: MidiChannel): EnsembleProfile {
  const out: MidiChannel[] = [];
  for (let ch = 0; ch <= last; ch++) out.push(ch as MidiChannel);
  return out;
}

const MODE_TABLE = {
  normal: { baseGain: toLinearGain(0.8), cutoffHz: toCutoffHz(18000) },
  silent: { baseGain: toLinearGain(0.35), cutoffHz: toCutoffHz(600) },
} as const satisfies Record<NavigationMode, { baseGain: LinearGain; cutoffHz: CutoffHz }>;

// 編成は 平常 ⊆ 被探知 ⊆ 交戦。MIDI の素材が決まるまでは、番号の若いチャンネルから順に足す仮の対応にする
const SITUATION_TABLE = {
  calm: { gainFactor: 1.0, cutoffHz: toCutoffHz(18000), ensemble: channelRange(3 as MidiChannel) },
  detected: { gainFactor: 1.0, cutoffHz: toCutoffHz(18000), ensemble: channelRange(5 as MidiChannel) },
  engaged: { gainFactor: 1.15, cutoffHz: toCutoffHz(18000), ensemble: channelRange(15 as MidiChannel) },
} as const satisfies Record<SituationClass, { gainFactor: number; cutoffHz: CutoffHz; ensemble: EnsembleProfile }>;

/** 航行モードと戦況の区分から、BGM に適用する目標値を決める。 */
export function mixerTargets(mode: NavigationMode, situation: SituationClass): MixerTargets {
  const m = MODE_TABLE[mode];
  const s = SITUATION_TABLE[situation];
  return {
    gain: toLinearGain(m.baseGain * s.gainFactor),
    cutoffHz: toCutoffHz(Math.min(m.cutoffHz, s.cutoffHz)),
    ensemble: s.ensemble,
  };
}

// ---- 代替の持続音（fallback_drone）と弦の持続和音の音程 ----

/** MIDI のノート番号。0 以上 127 以下の整数。 */
export type MidiNote = Brand<number, "MidiNote">;

/** 音の高さ（Hz）。正の有限の数。 */
export type ToneHz = Brand<number, "ToneHz">;

export function noteToHz(note: MidiNote): ToneHz {
  return (440 * Math.pow(2, (note - 69) / 12)) as ToneHz;
}

// Dm9 → Bbmaj7 → Gm7 → A7sus のゆっくりした進行
function notes(...raw: readonly MidiNote[]): readonly MidiNote[] {
  return raw;
}
export const DRONE_CHORD_NOTES: readonly (readonly MidiNote[])[] = [
  notes(38 as MidiNote, 45 as MidiNote, 50 as MidiNote, 53 as MidiNote, 57 as MidiNote, 60 as MidiNote),
  notes(34 as MidiNote, 41 as MidiNote, 50 as MidiNote, 53 as MidiNote, 57 as MidiNote, 60 as MidiNote),
  notes(31 as MidiNote, 43 as MidiNote, 50 as MidiNote, 53 as MidiNote, 58 as MidiNote, 62 as MidiNote),
  notes(33 as MidiNote, 40 as MidiNote, 50 as MidiNote, 55 as MidiNote, 59 as MidiNote, 64 as MidiNote),
];

export const DRONE_CHORDS: readonly (readonly ToneHz[])[] = DRONE_CHORD_NOTES.map((chord) => chord.map(noteToHz));

// ---- スクリュー音（C-28 の責務。置き場所の移動は U-WM-06 の判断待ち）----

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
