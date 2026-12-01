// 計器の書式（web/logic/format.ts）の純粋関数のテスト。担当は web-hud（C-23）。
// 出典: docs/detailed-design/web-hud.md 3.3（計器の規則: 書式は format.ts の純粋な関数を引き継ぐ）、web-shell.md 2.2.4（所要時間）。
// 既存のプロトタイプのテスト（logic.test.ts）の format の部分は、ここへ取り込んだ。
//
// 実装が足す公開物（このテストが仕様）:
//   formatNoise(noise: NoiseLevel): string          小数 2 桁（"0.42"）
//   formatMissionClock(t: ElapsedSeconds): string   無線ログの時刻。時:分:秒（"00:01:35"）。切り捨て。端末の時刻は使わない（U-CM-03）
//   formatDuration(t: ElapsedSeconds): string       結果画面の所要時間。mm:ss（分は 2 桁以上）。切り捨て
// 既存の formatHeading / formatDepth / formatSpeed / formatPitch / normalizeAngle / headingDelta / compassTicks は引き継ぐ。
// 既存の formatClock(Date)（端末の時刻）は、設計（U-CM-03）で使わない。作り替えて formatMissionClock にする。

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import {
  compassTicks,
  formatDepth,
  formatDuration,
  formatHeading,
  formatMissionClock,
  formatNoise,
  formatPitch,
  formatSpeed,
  headingDelta,
  normalizeAngle,
} from "./format";
import { toDepthM, toElapsedSeconds, toHeading, toNoiseLevel, toSpeedKt, toTrim } from "./values";
import type { ElapsedSeconds } from "./values";

function must<T>(v: T | null): T {
  if (v === null) throw new Error("テストの前提の値を作れなかった");
  return v;
}
const secs = (n: number): ElapsedSeconds => must(toElapsedSeconds(n));

describe("formatHeading（針路は 3 桁ゼロ詰めの度。AC-030）", () => {
  it.each([
    [0, "000°"],
    [5, "005°"],
    [123.4, "123°"],
    [359.4, "359°"],
    [359.6, "000°"], // 丸めて 360 になるときは 000
  ])("針路 %p は %s", (deg, text) => {
    expect(formatHeading(must(toHeading(deg)))).toBe(text);
  });

  // 値域: 0 以上 360 未満の double。出力は常に 3 桁（000〜359）
  it("プロパティ: 任意の針路で、出力は 000°〜359° の形", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 360, maxExcluded: true, noNaN: true }), (deg) => {
        const text = formatHeading(must(toHeading(deg)));
        expect(text).toMatch(/^\d{3}°$/);
        expect(Number(text.slice(0, 3))).toBeLessThan(360);
      }),
    );
  });
});

describe("normalizeAngle・headingDelta（最短回頭量）", () => {
  it.each([
    [725, 5],
    [-10, 350],
    [360, 0],
    [0, 0],
  ])("normalizeAngle(%p) は %p", (deg, expected) => {
    expect(normalizeAngle(deg)).toBe(expected);
  });

  it("最短回頭量は北をまたいでも小さい向きになる", () => {
    expect(headingDelta(350, 10)).toBe(20);
    expect(headingDelta(10, 350)).toBe(-20);
    expect(headingDelta(0, 180)).toBe(180);
  });

  // 値域: 任意の 2 つの針路。差は −180 超 180 以下
  it("プロパティ: 回頭量は −180 超 180 以下", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 359.99, noNaN: true }), fc.double({ min: 0, max: 359.99, noNaN: true }), (a, b) => {
        const d = headingDelta(a, b);
        expect(d).toBeGreaterThan(-180 - 1e-9);
        expect(d).toBeLessThanOrEqual(180 + 1e-9);
      }),
    );
  });
});

describe("formatDepth・formatSpeed・formatPitch・formatNoise（単位と桁）", () => {
  it("深度は m、速力は kt を付ける", () => {
    expect(formatDepth(must(toDepthM(87)))).toBe("87 m");
    expect(formatSpeed(must(toSpeedKt(12.3)))).toBe("12.3 kt");
    expect(formatSpeed(must(toSpeedKt(-3)))).toBe("-3.0 kt"); // 後進
  });

  it.each([
    [3.24, "+3.2°"],
    [-3.24, "-3.2°"],
    [12, "+12.0°"],
    [-12, "-12.0°"],
  ])("トリム %p は符号つきの度 %s", (deg, text) => {
    expect(formatPitch(must(toTrim(deg)))).toBe(text);
  });

  it.each([
    [0, "0.00"],
    [0.42, "0.42"],
    [1, "1.00"],
    [0.999, "1.00"],
  ])("AC-030 放射雑音 %p は小数 2 桁の %s", (n, text) => {
    expect(formatNoise(must(toNoiseLevel(n)))).toBe(text);
  });
});

describe("formatMissionClock（無線ログの時刻。時:分:秒。任務の時計。AC-031）", () => {
  it.each([
    [0, "00:00:00"],
    [59.9, "00:00:59"],
    [60, "00:01:00"],
    [95.4, "00:01:35"],
    [3599, "00:59:59"],
    [3600, "01:00:00"],
    [36000, "10:00:00"],
  ])("%p 秒は %s", (sec, text) => {
    expect(formatMissionClock(secs(sec))).toBe(text);
  });

  // 値域: 0〜100 時間。形は常に時:分:秒（時は 2 桁以上、分と秒は 2 桁で 60 未満）
  it("プロパティ: 任意の経過時間で、分と秒は 2 桁で 60 未満", () => {
    fc.assert(
      fc.property(fc.integer({ min: 0, max: 360_000 }), (sec) => {
        const text = formatMissionClock(secs(sec));
        expect(text).toMatch(/^\d{2,}:[0-5]\d:[0-5]\d$/);
      }),
    );
  });

  // 一時停止の間は時計が進まない（端末の時刻を使わない）。同じ入力には同じ出力
  it("端末の時刻に依存しない（同じ入力は同じ出力）", () => {
    expect(formatMissionClock(secs(95.4))).toBe(formatMissionClock(secs(95.4)));
  });
});

describe("formatDuration（結果画面の所要時間。mm:ss。分は 2 桁以上。AC-098）", () => {
  it.each([
    [0, "00:00"],
    [59.9, "00:59"],
    [60, "01:00"],
    [93, "01:33"],
    [412.5, "06:52"],
    [3600, "60:00"],
    [6000, "100:00"],
  ])("%p 秒は %s", (sec, text) => {
    expect(formatDuration(secs(sec))).toBe(text);
  });

  // 値域: 0〜10,000,000 秒の整数（約 115 日）
  it("プロパティ: 任意の経過時間で、mm:ss の形（分は 2 桁以上、秒は 2 桁で 60 未満）", () => {
    fc.assert(
      fc.property(fc.integer({ min: 0, max: 10_000_000 }), (sec) => {
        expect(formatDuration(secs(sec))).toMatch(/^\d{2,}:[0-5]\d$/);
      }),
    );
  });

  // WH-07: C-20 の検証で捨てられるはずの値が来ても、例外を投げない
  it.each([-1, Number.NaN, Number.POSITIVE_INFINITY])("異常な所要時間 %p でも例外を投げない（WH-07）", (sec) => {
    expect(() => formatDuration(sec as ElapsedSeconds)).not.toThrow();
    expect(() => formatMissionClock(sec as ElapsedSeconds)).not.toThrow();
  });
});

describe("compassTicks（コンパステープ。針路を中心に 90°の幅）", () => {
  it("北をまたいでも方位ラベルを出す", () => {
    const ticks = compassTicks(355, 60);
    expect(ticks.find((t) => t.label === "N")?.offset).toBe(5);
    expect(ticks.every((t) => Math.abs(t.offset) <= 30)).toBe(true);
  });

  it("10 度ごとに刻み、30 度ごとに数字、90 度ごとに方位を出す", () => {
    const ticks = compassTicks(0, 60);
    expect(ticks.filter((t) => t.major).map((t) => t.label)).toEqual(["330", "N", "030"]);
    expect(ticks.filter((t) => !t.major).every((t) => t.label === "")).toBe(true);
  });
});
