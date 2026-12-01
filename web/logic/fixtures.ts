// テスト用の値の生成関数（型定義ディレクトリ。テストではない）。
// 数値・文字列を検査付きの値の型へ変換して、通知の型（Notification など）の値を組み立てる。
// 本番のコードから import しない（web/testing/bridge.ts が再エクスポートし、テストだけが使う）。

import type {
  CrewRole,
  FailureCause,
  MissionResultNotification,
  Notification,
  ReportKind,
  TacticTag,
  TargetClassification,
  TargetContact,
  TargetEstimate,
  TelemetryNotification,
} from "./events";
import {
  toBearing,
  toDepthM,
  toElapsedSeconds,
  toEstimatedSpeedKt,
  toFinite,
  toHeading,
  toNoiseLevel,
  toReportText,
  toSpeedKt,
  toTargetId,
  toTrim,
} from "./values";
import type { ElapsedSeconds, Finite, HorizontalPosition, TargetId } from "./values";

export function must<T>(v: T | null): T {
  if (v === null) throw new Error("テストの前提の値を作れなかった");
  return v;
}

export const pos = (eastM: number, northM: number): HorizontalPosition => ({
  eastM: must(toFinite(eastM)),
  northM: must(toFinite(northM)),
});

export const secs = (n: number): ElapsedSeconds => must(toElapsedSeconds(n));

export const targetId = (n: number): TargetId => must(toTargetId(n));

/** 下限と上限の組（有限の数）。 */
export const limitRange = (min: number, max: number): { min: Finite; max: Finite } => ({
  min: must(toFinite(min)),
  max: must(toFinite(max)),
});

export function ntfTelemetry(
  over: Partial<Record<"heading" | "depth" | "speed" | "pitch" | "targetHeading" | "targetDepth" | "targetSpeed" | "noise", number>> & {
    position?: HorizontalPosition;
  } = {},
): TelemetryNotification {
  return {
    type: "telemetry",
    heading: must(toHeading(over.heading ?? 123.4)),
    depth: must(toDepthM(over.depth ?? 87)),
    speed: must(toSpeedKt(over.speed ?? 12.3)),
    pitch: must(toTrim(over.pitch ?? -3.2)),
    targetHeading: must(toHeading(over.targetHeading ?? 130)),
    targetDepth: must(toDepthM(over.targetDepth ?? 100)),
    targetSpeed: must(toSpeedKt(over.targetSpeed ?? 15)),
    noise: must(toNoiseLevel(over.noise ?? 0.42)),
    position: over.position ?? pos(-350, 640),
  };
}

export function ntfCrew(role: CrewRole, kind: ReportKind, text: string, elapsed = 0): Notification {
  return { type: "crew", role, kind, text: must(toReportText(text)), elapsedSeconds: secs(elapsed) };
}

export function estimate(over: { east?: number; north?: number; course?: number; speed?: number } | null = null): TargetEstimate {
  if (over === null) return { position: null, course: null, speed: null };
  return {
    position:
      over.east === undefined || over.north === undefined ? null : { eastM: must(toFinite(over.east)), northM: must(toFinite(over.north)) },
    course: over.course === undefined ? null : must(toHeading(over.course)),
    speed: over.speed === undefined ? null : must(toEstimatedSpeedKt(over.speed)),
  };
}

export function contact(
  id: number,
  over: { bearing?: number; classification?: TargetClassification; estimate?: TargetEstimate; designated?: boolean } = {},
): TargetContact {
  return {
    id: targetId(id),
    bearing: must(toBearing(over.bearing ?? 0)),
    classification: over.classification ?? "merchant_ship",
    estimate: over.estimate ?? estimate(null),
    designated: over.designated ?? false,
  };
}

export function ntfMissionResult(
  outcome: "success" | "failure",
  elapsed: number,
  tactics: readonly TacticTag[] = [],
  cause: FailureCause = "enemy_torpedo",
): MissionResultNotification {
  const base = { type: "mission_result" as const, elapsedSeconds: secs(elapsed), tacticsUsed: tactics };
  return outcome === "success" ? { ...base, outcome, failureCause: null } : { ...base, outcome, failureCause: cause };
}
