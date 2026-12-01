// C-27 BGM の目標値（web/logic/mixer.ts）と、音の値の型の生成関数のテスト。純粋関数だけ。DOM と Web Audio には触れない。
// 出典: docs/detailed-design/web-audio-music.md 3.1（値の型）、3.3.2（mixerTargets の約束）、AC-077・AC-078。
//
// 実装が足す公開物（このテストが仕様）:
//   web/logic/types.ts（音の値の型。設計 U-WM-05 の置き場所）: toLinearGain / toCutoffHz（範囲外は端へ丸める）
//   web/logic/mixer.ts: mixerTargets(mode, situation): { cutoffHz, gain, ensemble }、propellerTargets(noise, speed): { gain, modHz }
// 型の名前: 航行モードは events.ts の NavigationMode、戦況の区分は SituationNotification["level"]（calm / detected / engaged）。
// 設計書は区分の交戦を `combat` と書くが、bridge の確定（型定義）は `engaged`。U-WM-07 の指示どおり型定義に合わせた。

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import { mixerTargets, propellerTargets } from "./mixer";
import { toLinearGain, toCutoffHz } from "./types";
import type { LinearGain, CutoffHz } from "./types";
import type { NavigationMode, SituationNotification } from "./events";
import { toNoiseLevel, toSpeedKt } from "./values";
import type { NoiseLevel, SpeedKt } from "./values";

type SituationClass = SituationNotification["level"];

const NAV_MODES: readonly NavigationMode[] = ["normal", "silent"];
const SITUATIONS: readonly SituationClass[] = ["calm", "detected", "engaged"];

// 航行モード 2 × 区分 3 の全 6 組。パラメータは 2 つなので All-Pairs の適用基準（3 つ以上）には届かず、全組を明示する。
const ALL_PAIRS: ReadonlyArray<readonly [NavigationMode, SituationClass]> = NAV_MODES.flatMap((m) =>
  SITUATIONS.map((s): readonly [NavigationMode, SituationClass] => [m, s]),
);

function must<T>(v: T | null): T {
  if (v === null) throw new Error("テストの前提の値を作れなかった");
  return v;
}

describe("mixerTargets 通常航行・平常（プロトタイプの通常の値）", () => {
  // AC-077: 通常航行へ戻したとき元の音量・低域通過に戻る
  it("AC-077 音量 0.8、低域通過 18000 Hz を返す", () => {
    const t = mixerTargets("normal", "calm");
    expect(t.gain).toBeCloseTo(0.8, 6);
    expect(t.cutoffHz).toBe(18000);
  });

  it("AC-077 静粛航行へ変えてから通常航行へ戻すと、元の目標値に戻る", () => {
    const before = mixerTargets("normal", "calm");
    mixerTargets("silent", "calm");
    expect(mixerTargets("normal", "calm")).toEqual(before);
  });
});

describe("mixerTargets 静粛航行", () => {
  it("AC-077 静粛航行・平常は音量 0.35、低域通過 600 Hz", () => {
    const t = mixerTargets("silent", "calm");
    expect(t.gain).toBeCloseTo(0.35, 6);
    expect(t.cutoffHz).toBe(600);
  });

  it.each(SITUATIONS)("AC-077 静粛航行・区分 %s でも低域通過は 600 Hz 以下", (situation) => {
    expect(mixerTargets("silent", situation).cutoffHz).toBeLessThanOrEqual(600);
  });

  it.each(SITUATIONS)("AC-077 区分 %s で静粛航行は通常航行より音量が小さい", (situation) => {
    expect(mixerTargets("silent", situation).gain).toBeLessThan(mixerTargets("normal", situation).gain);
  });
});

describe("mixerTargets 区分ごとの設定（AC-078）", () => {
  // 係数の値（1.15）は初期値の案（U-WM-02）。区分で音量が変わることを確かめる
  it.each(NAV_MODES)("AC-078 航行モード %s で、交戦は平常より音量が大きい", (mode) => {
    expect(mixerTargets(mode, "engaged").gain).toBeGreaterThan(mixerTargets(mode, "calm").gain);
  });

  it("AC-078 被探知は平常と同じ音量（係数 1.0 の案）で、交戦より小さい", () => {
    expect(mixerTargets("normal", "detected").gain).toBeLessThan(mixerTargets("normal", "engaged").gain);
  });

  it.each(ALL_PAIRS)("AC-078 %s / %s の編成は 0〜15 の重複しないチャンネルの集合", (mode, situation) => {
    const channels: number[] = [...mixerTargets(mode, situation).ensemble];
    expect(new Set(channels).size).toBe(channels.length);
    for (const ch of channels) expect(Number.isInteger(ch) && ch >= 0 && ch <= 15).toBe(true);
  });

  // 3.3.2 の表: 被探知は平常に低弦と金管を足し、交戦は全編成。素材が決まらず対応が取れないとき（U-WM-04）は
  // 編成を変えないことが許されるので、「増えることはあっても減らない」（部分集合）で確かめる。
  it.each(NAV_MODES)("AC-078 航行モード %s で、編成は 平常 ⊆ 被探知 ⊆ 交戦（減らない）", (mode) => {
    const calm = new Set(mixerTargets(mode, "calm").ensemble);
    const detected = new Set(mixerTargets(mode, "detected").ensemble);
    const engaged = new Set(mixerTargets(mode, "engaged").ensemble);
    for (const ch of calm) expect(detected.has(ch)).toBe(true);
    for (const ch of detected) expect(engaged.has(ch)).toBe(true);
  });

  // 3.3.2: 静粛航行でも編成は区分に従う（こもらせるのは低域通過と音量だけ）
  it.each(SITUATIONS)("AC-077 区分 %s の編成は、航行モードによって変わらない", (situation) => {
    expect([...mixerTargets("silent", situation).ensemble].sort()).toEqual([...mixerTargets("normal", situation).ensemble].sort());
  });

  // 3.3.2: gain = baseGain × situationGainFactor（0〜1.5 に丸める）。初期値の案に対する式の確認
  it("3.3.2 通常航行・交戦の音量は 0.8 × 1.15（初期値の案）", () => {
    expect(mixerTargets("normal", "engaged").gain).toBeCloseTo(0.92, 6);
  });

  // 3.3.2: cutoffHz = min(modeCutoff, situationCutoff)。通常航行の区分の低域通過は 18000 Hz（案）
  it.each(SITUATIONS)("3.3.2 通常航行・区分 %s の低域通過は 18000 Hz（案）", (situation) => {
    expect(mixerTargets("normal", situation).cutoffHz).toBe(18000);
  });
});

describe("mixerTargets の約束（全組で確かめる）", () => {
  it.each(ALL_PAIRS)("%s / %s は同じ入力に同じ出力を返す", (mode, situation) => {
    expect(mixerTargets(mode, situation)).toEqual(mixerTargets(mode, situation));
  });

  it.each(ALL_PAIRS)("%s / %s の出力は型の範囲内（音量 0〜1.5、低域通過 20〜20000）", (mode, situation) => {
    const t = mixerTargets(mode, situation);
    expect(t.gain).toBeGreaterThanOrEqual(0);
    expect(t.gain).toBeLessThanOrEqual(1.5);
    expect(t.cutoffHz).toBeGreaterThanOrEqual(20);
    expect(t.cutoffHz).toBeLessThanOrEqual(20000);
  });
});

describe("mixerTargets のプロパティ（出典: 3.3.2 の約束、3.1 の範囲）", () => {
  // 出典: 3.3.2「静粛航行の低域通過は、どの区分でも 600 Hz 以下」（AC-077）。値域: 区分 3 値
  it("静粛航行では任意の区分で低域通過が 600 Hz 以下", () => {
    fc.assert(fc.property(fc.constantFrom(...SITUATIONS), (s) => mixerTargets("silent", s).cutoffHz <= 600));
  });

  // 出典: 3.3.2「出力の値は常に型の制約の範囲内」。値域: 全 6 組
  it("任意の組で出力は LinearGain・CutoffHz の範囲内", () => {
    fc.assert(
      fc.property(fc.constantFrom(...NAV_MODES), fc.constantFrom(...SITUATIONS), (m, s) => {
        const t = mixerTargets(m, s);
        return t.gain >= 0 && t.gain <= 1.5 && t.cutoffHz >= 20 && t.cutoffHz <= 20000;
      }),
    );
  });

  // 出典: 3.3.2「同じ入力には常に同じ出力」。呼び出しの順序に依存しない（状態を持たない）ことを、無関係な呼び出しを挟んで確かめる
  it("任意の呼び出しの列を挟んでも、同じ入力には同じ出力", () => {
    fc.assert(
      fc.property(
        fc.constantFrom(...NAV_MODES),
        fc.constantFrom(...SITUATIONS),
        fc.array(fc.tuple(fc.constantFrom(...NAV_MODES), fc.constantFrom(...SITUATIONS)), { maxLength: 10 }),
        (m, s, noise) => {
          const first = mixerTargets(m, s);
          for (const [nm, ns] of noise) mixerTargets(nm, ns);
          expect(mixerTargets(m, s)).toEqual(first);
        },
      ),
    );
  });
});

describe("生成関数 LinearGain・CutoffHz（3.1: 範囲外は端に丸める）", () => {
  it.each([
    [2, 1.5],
    [1.5, 1.5],
    [1.5000001, 1.5],
    [0, 0],
    [-0.3, 0],
    [0.8, 0.8],
  ])("LinearGain: %p は %p", (x, expected) => {
    expect(toLinearGain(x)).toBe(expected);
  });

  it.each([
    [5, 20],
    [19.999, 20],
    [20, 20],
    [30000, 20000],
    [20000, 20000],
    [600, 600],
    [18000, 18000],
  ])("CutoffHz: %p は %p", (x, expected) => {
    expect(toCutoffHz(x)).toBe(expected);
  });

  it.each([Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])("無限大 %p は端に丸める", (x) => {
    expect(toLinearGain(x)).toBe(x > 0 ? 1.5 : 0);
    expect(toCutoffHz(x)).toBe(x > 0 ? 20000 : 20);
  });

  // 設計が決めていない（3.1 は NaN の扱いを書かない）。例外を投げないことと、返すなら範囲内であることだけを確かめる
  it("NaN を渡しても例外を投げず、値を返すなら範囲内（設計の曖昧さ: NaN の扱い）", () => {
    const g: number | null = toLinearGain(Number.NaN);
    const c: number | null = toCutoffHz(Number.NaN);
    expect(g === null || (g >= 0 && g <= 1.5)).toBe(true);
    expect(c === null || (c >= 20 && c <= 20000)).toBe(true);
  });

  // 出典: 3.1。値域: 有限の double 全体
  it("プロパティ: 任意の有限の数から作った LinearGain は 0〜1.5、CutoffHz は 20〜20000", () => {
    fc.assert(
      fc.property(fc.double({ noNaN: true, noDefaultInfinity: true }), (x) => {
        const g: LinearGain = toLinearGain(x);
        const c: CutoffHz = toCutoffHz(x);
        return g >= 0 && g <= 1.5 && c >= 20 && c <= 20000;
      }),
    );
  });

  // 範囲内の値は丸めずにそのまま返す（冪等）
  it("プロパティ: 範囲内の値は変えずに返す", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 1.5, noNaN: true }), (x) => toLinearGain(x) === x),
    );
  });
});

// スクリュー音の目標値（AC-079。C-28 の責務だが、プロトタイプの都合で mixer.ts にある。移すか否かは U-WM-06 の未決のため、
// 置き場所が変わったら import だけを直す）。曲線は実装が決める（web-audio-cues 2.2）ので、単調性だけを確かめる。
describe("propellerTargets（AC-079。単調性。U-WM-06 の置き場所は未決）", () => {
  const noise = (v: number): NoiseLevel => must(toNoiseLevel(v));
  const speed = (v: number): SpeedKt => must(toSpeedKt(v));

  it("放射雑音が大きいほど音量が大きい", () => {
    expect(propellerTargets(noise(0.8), speed(10)).gain).toBeGreaterThan(propellerTargets(noise(0.1), speed(10)).gain);
  });

  it("速力が高いほど変調が速い（周期が短い）", () => {
    expect(propellerTargets(noise(0.5), speed(20)).modHz).toBeGreaterThan(propellerTargets(noise(0.5), speed(5)).modHz);
  });

  // 出典: AC-079「放射雑音が大きいほど音量が大きい」。値域: 雑音 0〜1、速力 −5〜30（NTF-01 の例の範囲。テストの値域であり実装の定数ではない）
  it("プロパティ: 速力を固定すると、雑音が増えても音量は減らない", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 1, noNaN: true }), fc.double({ min: 0, max: 1, noNaN: true }), fc.double({ min: -5, max: 30, noNaN: true }), (a, b, v) => {
        const lo = Math.min(a, b);
        const hi = Math.max(a, b);
        expect(propellerTargets(noise(lo), speed(v)).gain).toBeLessThanOrEqual(propellerTargets(noise(hi), speed(v)).gain);
      }),
    );
  });
});
