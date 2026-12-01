// web/logic/fixtures.ts（テストの試験データの生成関数）の単体テスト。
// 出典: .claude/records/plans/type-consolidation.md の TS の節（fixtures.test.ts の依頼）。
// 試験データの関数が、値の型の制約を通る値だけを作り、通らない値では must が投げること（テストの前提の取り違えに気づく）を確かめる。

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import { contact, estimate, limitRange, must, ntfCrew, ntfMissionResult, ntfTelemetry, pos, secs, targetId } from "./fixtures";
import { toBearing, toDepthM, toElapsedSeconds, toFinite, toHeading, toNoiseLevel, toSpeedKt, toTrim } from "./values";

describe("must", () => {
  it("null でない値はそのまま返す（0・空文字・false も）", () => {
    expect(must(0)).toBe(0);
    expect(must("")).toBe("");
    expect(must(false)).toBe(false);
  });
  it("null なら投げる", () => {
    expect(() => must(null)).toThrow();
  });
});

describe("pos・secs・targetId・limitRange は、範囲外で must が投げる", () => {
  it("pos は有限の座標を作り、NaN・無限大で投げる", () => {
    expect(pos(-350, 640)).toEqual({ eastM: -350, northM: 640 });
    expect(() => pos(Number.NaN, 0)).toThrow();
    expect(() => pos(0, Number.POSITIVE_INFINITY)).toThrow();
    expect(() => pos(Number.NEGATIVE_INFINITY, 0)).toThrow();
  });

  it("secs は 0 以上の有限の数を作り、負・有限でない値で投げる（境界: 0 は通す）", () => {
    expect(secs(0)).toBe(0);
    expect(secs(12.5)).toBe(12.5);
    expect(() => secs(-0.001)).toThrow();
    expect(() => secs(Number.NaN)).toThrow();
    expect(() => secs(Number.POSITIVE_INFINITY)).toThrow();
  });

  it("targetId は 1 以上の整数を作り、0・負・小数で投げる（境界: 1 は通す）", () => {
    expect(targetId(1)).toBe(1);
    expect(targetId(1_000_000)).toBe(1_000_000);
    expect(() => targetId(0)).toThrow();
    expect(() => targetId(-1)).toThrow();
    expect(() => targetId(1.5)).toThrow();
    expect(() => targetId(Number.NaN)).toThrow();
  });

  it("limitRange は下限と上限の組を作り、有限でない値で投げる", () => {
    expect(limitRange(-5, 30)).toEqual({ min: -5, max: 30 });
    expect(() => limitRange(Number.NaN, 1)).toThrow();
    expect(() => limitRange(0, Number.POSITIVE_INFINITY)).toThrow();
  });

  it("プロパティ: 範囲内の入力では投げず、値を変えない", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 1e6, noNaN: true }), fc.integer({ min: 1, max: 1_000_000 }), (s, id) => {
        expect(secs(s)).toBe(s);
        expect(targetId(id)).toBe(id);
      }),
    );
  });
});

describe("ntfTelemetry の既定値は、各値の型の制約を通る", () => {
  const t = ntfTelemetry();

  it("通知の種別は telemetry", () => expect(t.type).toBe("telemetry"));

  it("針路・目標針路は 0 以上 360 未満、深度・目標深度は 0 以上、トリムは −12〜12、雑音は 0〜1、速力は有限", () => {
    expect(toHeading(t.heading)).not.toBeNull();
    expect(toHeading(t.targetHeading)).not.toBeNull();
    expect(toDepthM(t.depth)).not.toBeNull();
    expect(toDepthM(t.targetDepth)).not.toBeNull();
    expect(toTrim(t.pitch)).not.toBeNull();
    expect(toNoiseLevel(t.noise)).not.toBeNull();
    expect(toSpeedKt(t.speed)).not.toBeNull();
    expect(toSpeedKt(t.targetSpeed)).not.toBeNull();
  });

  it("位置は有限", () => {
    expect(toFinite(t.position.eastM)).not.toBeNull();
    expect(toFinite(t.position.northM)).not.toBeNull();
  });

  it("上書きした値は反映される", () => {
    expect(ntfTelemetry({ noise: 0, speed: -5 })).toMatchObject({ noise: 0, speed: -5 });
    expect(ntfTelemetry({ position: pos(1, 2) }).position).toEqual({ eastM: 1, northM: 2 });
  });

  it.each([
    ["noise", 1.01],
    ["noise", -0.01],
    ["heading", 360],
    ["depth", -1],
    ["pitch", 12.01],
    ["speed", Number.NaN],
  ] as const)("範囲外の %s=%p を上書きすると投げる", (key, value) => {
    expect(() => ntfTelemetry({ [key]: value })).toThrow();
  });
});

describe("そのほかの試験データ", () => {
  it("contact の既定は、方位 0・商船・推定なし・指定なし", () => {
    const c = contact(3);
    expect(c.id).toBe(3);
    expect(toBearing(c.bearing)).not.toBeNull();
    expect(c.classification).toBe("merchant_ship");
    expect(c.estimate).toEqual({ position: null, course: null, speed: null });
    expect(c.designated).toBe(false);
    expect(() => contact(0)).toThrow();
    expect(() => contact(1, { bearing: 360 })).toThrow();
  });

  it("estimate は、位置の片方だけでは位置を null にし、速力は 0 以上だけを通す", () => {
    expect(estimate({ east: 1 }).position).toBeNull();
    expect(estimate({ east: 1, north: 2 }).position).toEqual({ eastM: 1, northM: 2 });
    expect(estimate({ speed: 0 }).speed).toBe(0);
    expect(() => estimate({ speed: -1 })).toThrow();
    expect(() => estimate({ course: 360 })).toThrow();
  });

  it("ntfCrew は本文 1〜120 文字を通し、空と 121 文字で投げる", () => {
    expect(ntfCrew("helm", "ack_heading", "a".repeat(120), 0)).toMatchObject({ type: "crew", role: "helm" });
    expect(() => ntfCrew("helm", "ack_heading", "", 0)).toThrow();
    expect(() => ntfCrew("helm", "ack_heading", "a".repeat(121), 0)).toThrow();
    expect(() => ntfCrew("helm", "ack_heading", "x", -1)).toThrow();
  });

  it("ntfMissionResult は成功なら失敗原因なし、失敗なら原因を持つ", () => {
    expect(ntfMissionResult("success", 10)).toMatchObject({ outcome: "success", failureCause: null });
    expect(ntfMissionResult("failure", 10, [], "enemy_torpedo")).toMatchObject({ outcome: "failure", failureCause: "enemy_torpedo" });
    expect(toElapsedSeconds(ntfMissionResult("success", 10).elapsedSeconds)).toBe(10);
    expect(() => ntfMissionResult("success", -1)).toThrow();
  });
});
