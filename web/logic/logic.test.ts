import { describe, expect, it } from "vitest";
import { buildNumericCommand } from "./commands";
import { parseBridgeEvent } from "./events";
import { compassTicks, formatHeading, headingDelta, normalizeAngle } from "./format";
import { mixerTargetsForMode, propellerTargets } from "./mixer";
import { RingBuffer } from "./ringBuffer";

const TELEMETRY: string = JSON.stringify({
  type: "telemetry",
  heading: 123.4, depth: 87, speed: 12.3, pitch: -3.2,
  targetHeading: 130, targetDepth: 100, targetSpeed: 15, noise: 0.42,
});

describe("parseBridgeEvent", () => {
  it("telemetry を受け取る", () => {
    const ev = parseBridgeEvent(TELEMETRY);
    expect(ev?.type).toBe("telemetry");
    if (ev?.type === "telemetry") expect(ev.noise).toBeCloseTo(0.42);
  });
  it("noise を 0〜1 に丸める", () => {
    const ev = parseBridgeEvent(TELEMETRY.replace("0.42", "7"));
    expect(ev?.type === "telemetry" && ev.noise).toBe(1);
  });
  it("mode / ping / crew を受け取る", () => {
    expect(parseBridgeEvent('{"type":"mode","mode":"silent"}')).toEqual({ type: "mode", mode: "silent" });
    expect(parseBridgeEvent('{"type":"ping"}')).toEqual({ type: "ping" });
    expect(parseBridgeEvent('{"type":"crew","role":"xo","text":"了解"}')).toEqual({
      type: "crew", role: "xo", text: "了解",
    });
  });
  it("不正な入力は null", () => {
    for (const s of [
      "not json", "", "null", "[]", "42", '{"type":"unknown"}', '{}',
      '{"type":"mode","mode":"dive"}',
      '{"type":"crew","role":"cook","text":"x"}',
      '{"type":"crew","role":"xo"}',
      '{"type":"telemetry","heading":1}',
      '{"type":"telemetry","heading":"1","depth":0,"speed":0,"pitch":0,"targetHeading":0,"targetDepth":0,"targetSpeed":0,"noise":0}',
    ]) {
      expect(parseBridgeEvent(s)).toBeNull();
    }
  });
});

describe("RingBuffer", () => {
  it("容量を超えたら古い順に捨てる", () => {
    const b = new RingBuffer<number>(3);
    for (let i = 1; i <= 5; i++) b.push(i);
    expect(b.toArray()).toEqual([3, 4, 5]);
    expect(b.length).toBe(3);
  });
  it("不正な容量は拒否する", () => {
    expect(() => new RingBuffer<number>(0)).toThrow(RangeError);
  });
});

describe("mixer", () => {
  it("silent は低いカットオフと小さいゲイン", () => {
    const s = mixerTargetsForMode("silent");
    const n = mixerTargetsForMode("normal");
    expect(s.cutoffHz).toBe(600);
    expect(n.cutoffHz).toBe(18000);
    expect(s.gain).toBeLessThan(n.gain);
  });
  it("スクリュー音は雑音と速力で単調に増える", () => {
    expect(propellerTargets(0.8, 10).gain).toBeGreaterThan(propellerTargets(0.1, 10).gain);
    expect(propellerTargets(0.5, 20).modHz).toBeGreaterThan(propellerTargets(0.5, 5).modHz);
    expect(propellerTargets(9, 99).gain).toBe(propellerTargets(1, 30).gain);
  });
});

describe("format", () => {
  it("針路を 3 桁で整形する", () => {
    expect(formatHeading(5)).toBe("005°");
    expect(formatHeading(359.6)).toBe("000°");
    expect(formatHeading(-10)).toBe("350°");
    expect(normalizeAngle(725)).toBe(5);
  });
  it("最短回頭量", () => {
    expect(headingDelta(350, 10)).toBe(20);
    expect(headingDelta(10, 350)).toBe(-20);
    expect(headingDelta(0, 180)).toBe(180);
  });
  it("コンパステープは北をまたいでも方位ラベルを出す", () => {
    const ticks = compassTicks(355, 60);
    expect(ticks.find((t) => t.label === "N")?.offset).toBe(5);
    expect(ticks.every((t) => Math.abs(t.offset) <= 30)).toBe(true);
  });
});

describe("buildNumericCommand", () => {
  it("範囲に丸める", () => {
    expect(buildNumericCommand("depth", "900")).toEqual({ kind: "depth", value: 600 });
    expect(buildNumericCommand("speed", "-50")).toEqual({ kind: "speed", value: -5 });
    expect(buildNumericCommand("heading", "360")).toEqual({ kind: "heading", value: 0 });
  });
  it("空欄・非数は null", () => {
    expect(buildNumericCommand("heading", "")).toBeNull();
    expect(buildNumericCommand("heading", "abc")).toBeNull();
  });
});
