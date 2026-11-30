// テスト用の共有部品（テストではない。`*.test.ts` ではないので vitest は単独では実行しない）。
// 通知の値を型の名前（Notification）で組み立て、本物の C-20（createBridgeClient）の receive に JSON で流す。
// 下令は attachCore の受け口で JSON を受けて、Command に戻して記録する。
// こうすると、web-hud・web-audio-cues・web-shell のテストは、型定義どおりの通知だけを入力にでき、
// 通知の検証（C-20）と下令の JSON 化も同じ経路で確かめられる。担当は TS の tests。

import { createBridgeClient } from "../logic/events";
import type {
  AreaInfo,
  BroadcastNotification,
  CrewRole,
  FailureCause,
  MissionResultNotification,
  MissionStateNotification,
  MissionTrigger,
  NavigationMode,
  Notification,
  ReportKind,
  TacticTag,
  TargetClassification,
  TargetContact,
  TargetEstimate,
  TelemetryNotification,
  WeaponEventNotification,
} from "../logic/events";
import type { Command } from "../logic/commands";
import {
  toAreaId,
  toAreaName,
  toBearing,
  toDecoyStock,
  toDepthM,
  toDistanceM,
  toElapsedSeconds,
  toEstimatedSpeedKt,
  toFinite,
  toHeading,
  toNoiseLevel,
  toObjective,
  toProtocolVersion,
  toReportText,
  toSpeedKt,
  toTargetId,
  toTorpedoStock,
  toTrim,
} from "../logic/values";
import type { AreaId, ElapsedSeconds, HorizontalPosition, TargetId } from "../logic/values";

export function must<T>(v: T | null): T {
  if (v === null) throw new Error("テストの前提の値を作れなかった");
  return v;
}

export type Client = ReturnType<typeof createBridgeClient>;

export interface Harness {
  readonly client: Client;
  /** 受け口に届いた下令（JSON を Command に戻したもの）。 */
  readonly sent: Command[];
  /** 通知を型の名前で受け取り、JSON にして C-20 の receive へ流す。 */
  emit(n: Notification): void;
}

/** 本物の C-20 に受け口をつけて返す。attachCore: false なら受け口をつけない。 */
export function makeHarness(opts: { attachCore?: boolean } = {}): Harness {
  const client = createBridgeClient();
  const sent: Command[] = [];
  if (opts.attachCore ?? true) client.attachCore((json: string) => sent.push(JSON.parse(json) as Command));
  return { client, sent, emit: (n: Notification) => client.receive(JSON.stringify(n)) };
}

/**
 * 購読の口だけを持つ偽物（インターフェイスに対するモック）。C-20 の検証を通らない値（想定外の値）を、
 * 購読者へ直接渡すときに使う。WH-07・SE-09 の「検証済みのはずの値が想定外だったとき」の保険を確かめるため。
 */
export function fakeSubscriber(): { subscribe: Client["subscribe"]; emit(n: unknown): void } {
  const table = new Map<string, Array<(n: unknown) => void>>();
  const subscribe = ((type: string, listener: (n: unknown) => void): (() => void) => {
    const list = table.get(type) ?? [];
    list.push(listener);
    table.set(type, list);
    return () => {
      const i = list.indexOf(listener);
      if (i >= 0) list.splice(i, 1);
    };
  }) as unknown as Client["subscribe"];
  return {
    subscribe,
    emit(n: unknown): void {
      const type = (n as { type?: string }).type;
      for (const l of table.get(String(type)) ?? []) l(n);
    },
  };
}

export const AREA_A: AreaId = must(toAreaId("area-a"));
export const AREA_B: AreaId = must(toAreaId("area-b"));
export const AREA_C: AreaId = must(toAreaId("area-c"));

export const pos = (eastM: number, northM: number): HorizontalPosition => ({ eastM: must(toFinite(eastM)), northM: must(toFinite(northM)) });
export const secs = (n: number): ElapsedSeconds => must(toElapsedSeconds(n));
export const targetId = (n: number): TargetId => must(toTargetId(n));

export function area(id: AreaId, name = `海域 ${id}`, objective = `任務の目的 ${id}`): AreaInfo {
  return {
    id,
    name: must(toAreaName(name)),
    objective: must(toObjective(objective)),
    goal: { kind: "surfacing_point", center: pos(0, 1000), radiusM: must(toDistanceM(500)) },
  };
}

export function ntfReady(areas: readonly AreaInfo[] = [area(AREA_A), area(AREA_B), area(AREA_C)]): Notification {
  const range = (min: number, max: number) => ({ min: must(toFinite(min)), max: must(toFinite(max)) });
  return {
    type: "ready",
    protocolVersion: must(toProtocolVersion(2)),
    limits: { heading: range(0, 360), depth: range(0, 600), speed: range(-5, 30) },
    areas,
  };
}

export function ntfTelemetry(over: Partial<Record<"heading" | "depth" | "speed" | "pitch" | "targetHeading" | "targetDepth" | "targetSpeed" | "noise", number>> & { position?: HorizontalPosition } = {}): TelemetryNotification {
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

export const ntfMode = (mode: NavigationMode): Notification => ({ type: "mode", mode });

export function ntfCrew(role: CrewRole, kind: ReportKind, text: string, elapsed = 0): Notification {
  return { type: "crew", role, kind, text: must(toReportText(text)), elapsedSeconds: secs(elapsed) };
}

export const ntfPing = (phase: "sent" | "echo"): Notification => ({ type: "ping", phase });

export function estimate(over: { east?: number; north?: number; course?: number; speed?: number } | null = null): TargetEstimate {
  if (over === null) return { position: null, course: null, speed: null };
  return {
    position: over.east === undefined || over.north === undefined ? null : { eastM: must(toFinite(over.east)), northM: must(toFinite(over.north)) },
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

export function ntfTactical(contacts: readonly TargetContact[], torpedoStock = 4, decoyStock = 4): Notification {
  return { type: "tactical", contacts, torpedoStock: must(toTorpedoStock(torpedoStock)), decoyStock: must(toDecoyStock(decoyStock)) };
}

export type MissionStateValue = "in_progress" | "paused" | "ended" | null;

export function ntfMissionState(state: MissionStateValue, trigger: MissionTrigger, elapsed = 0, areaId: AreaId = AREA_A): MissionStateNotification {
  const base = { type: "mission_state" as const, trigger, elapsedSeconds: secs(elapsed) };
  return state === null ? { ...base, state: null, areaId: null } : { ...base, state, areaId };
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

export const ntfSituation = (level: "calm" | "detected" | "engaged"): Notification => ({ type: "situation", level });
export const ntfWeapon = (event: WeaponEventNotification["event"]): Notification => ({ type: "weapon_event", event });
export const ntfBroadcast = (state: BroadcastNotification["state"]): Notification => ({ type: "broadcast", state });
