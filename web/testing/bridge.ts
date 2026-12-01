// テスト用の共有部品（テストではない。`*.test.ts` ではないので vitest は単独では実行しない）。
// 通知の値を型の名前（Notification）で組み立て、本物の C-20（createBridgeClient）の receive に JSON で流す。
// 下令は attachCore の受け口で JSON を受けて、Command に戻して記録する。
// こうすると、web-hud・web-audio-cues・web-shell のテストは、型定義どおりの通知だけを入力にでき、
// 通知の検証（C-20）と下令の JSON 化も同じ経路で確かめられる。担当は TS の tests。
// 数値・文字列から値の型を作る試験データの関数は型定義ディレクトリの web/logic/fixtures.ts にあり、ここから再エクスポートする。

import { createBridgeClient } from "../logic/events";
import type {
  AreaInfo,
  BroadcastNotification,
  MissionStateNotification,
  MissionTrigger,
  NavigationMode,
  Notification,
  TargetContact,
  WeaponEventNotification,
} from "../logic/events";
import type { Command } from "../logic/commands";
import type { Presence, RawPayload } from "../logic/types";
import { toAreaId, toAreaName, toDecoyStock, toDistanceM, toObjective, toProtocolVersion, toTorpedoStock } from "../logic/values";
import type { AreaId } from "../logic/values";
import { limitRange, must, pos, secs } from "../logic/fixtures";

export {
  contact,
  estimate,
  must,
  ntfCrew,
  ntfMissionResult,
  ntfTelemetry,
  pos,
  secs,
  targetId,
} from "../logic/fixtures";

export type Client = ReturnType<typeof createBridgeClient>;

export interface Harness {
  readonly client: Client;
  /** 受け口に届いた下令（JSON を Command に戻したもの）。 */
  readonly sent: Command[];
  /** 通知を型の名前で受け取り、JSON にして C-20 の receive へ流す。 */
  emit(n: Notification): void;
}

/** 本物の C-20 に受け口をつけて返す。attachCore: "absent" なら受け口をつけない。 */
export function makeHarness(opts: { attachCore?: Presence } = {}): Harness {
  const client = createBridgeClient();
  const sent: Command[] = [];
  if ((opts.attachCore ?? "present") === "present") client.attachCore((json) => sent.push(JSON.parse(json) as Command));
  return { client, sent, emit: (n: Notification) => client.receive(JSON.stringify(n)) };
}

/**
 * 購読の口だけを持つ偽物（インターフェイスに対するモック）。C-20 の検証を通らない値（想定外の値）を、
 * 購読者へ直接渡すときに使う。WH-07・SE-09 の「検証済みのはずの値が想定外だったとき」の保険を確かめるため。
 */
export function fakeSubscriber(): { subscribe: Client["subscribe"]; emit(n: RawPayload): void } {
  const table = new Map<Notification["type"], Array<(n: RawPayload) => void>>();
  const subscribe = ((type: Notification["type"], listener: (n: RawPayload) => void): (() => void) => {
    const list = table.get(type) ?? [];
    list.push(listener);
    table.set(type, list);
    return () => {
      const i = list.indexOf(listener);
      if (i >= 0) list.splice(i, 1);
    };
  }) as Client["subscribe"];
  return {
    subscribe,
    emit(n: RawPayload): void {
      const type = (n as { type?: Notification["type"] }).type;
      if (type === undefined) return;
      for (const l of table.get(type) ?? []) l(n);
    },
  };
}

export const AREA_A: AreaId = must(toAreaId("area-a"));
export const AREA_B: AreaId = must(toAreaId("area-b"));
export const AREA_C: AreaId = must(toAreaId("area-c"));

export function area(id: AreaId, name = `海域 ${id}`, objective = `任務の目的 ${id}`): AreaInfo {
  return {
    id,
    name: must(toAreaName(name)),
    objective: must(toObjective(objective)),
    goal: { kind: "surfacing_point", center: pos(0, 1000), radiusM: must(toDistanceM(500)) },
  };
}

export function ntfReady(areas: readonly AreaInfo[] = [area(AREA_A), area(AREA_B), area(AREA_C)]): Notification {
  return {
    type: "ready",
    protocolVersion: must(toProtocolVersion(2)),
    limits: { heading: limitRange(0, 360), depth: limitRange(0, 600), speed: limitRange(-5, 30) },
    areas,
  };
}

export const ntfMode = (mode: NavigationMode): Notification => ({ type: "mode", mode });

export const ntfPing = (phase: "sent" | "echo"): Notification => ({ type: "ping", phase });

export type MissionStateValue = "in_progress" | "paused" | "ended" | null;

export function ntfMissionState(state: MissionStateValue, trigger: MissionTrigger, elapsed = 0, areaId: AreaId = AREA_A): MissionStateNotification {
  const base = { type: "mission_state" as const, trigger, elapsedSeconds: secs(elapsed) };
  return state === null ? { ...base, state: null, areaId: null } : { ...base, state, areaId };
}

export function ntfTactical(
  contacts: readonly TargetContact[],
  torpedoStock = 4,
  decoyStock = 4,
): Notification {
  return { type: "tactical", contacts, torpedoStock: must(toTorpedoStock(torpedoStock)), decoyStock: must(toDecoyStock(decoyStock)) };
}

export const ntfSituation = (level: "calm" | "detected" | "engaged"): Notification => ({ type: "situation", level });
export const ntfWeapon = (event: WeaponEventNotification["event"]): Notification => ({ type: "weapon_event", event });
export const ntfBroadcast = (state: BroadcastNotification["state"]): Notification => ({ type: "broadcast", state });
