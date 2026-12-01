// 通知の実行時の検証（C-20。bridge.md 3.2・3.4、web-shell.md 2.1）。valibot はこのファイルの内側だけで使う。
// 検証を通ったものだけが events.ts の型（Notification）の値になる。値の制約は values.ts の生成関数に委ねる。

import * as v from "valibot";
import type {
  AreaInfo,
  BroadcastNotification,
  CrewNotification,
  GoalShape,
  LimitRange,
  MissionResultNotification,
  MissionStateNotification,
  ModeNotification,
  Notification,
  PingNotification,
  ReadyNotification,
  SituationNotification,
  TacticalNotification,
  TargetContact,
  TargetEstimate,
  TelemetryNotification,
  WeaponEventNotification,
} from "./events";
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
} from "./values";
import type { HorizontalPosition } from "./values";

type Schema<T> = v.GenericSchema<unknown, T>;

/** 数値を検査用の生成関数で型付きの値にする。範囲外・有限でない値（null を含む）は不正。 */
function numberVia<T>(convert: (raw: number) => T | null): Schema<T> {
  return v.pipe(
    v.number(),
    v.rawTransform(({ dataset, addIssue, NEVER }) => {
      const converted: T | null = convert(dataset.value);
      if (converted === null) {
        addIssue({ message: "値の制約に合わない" });
        return NEVER;
      }
      return converted;
    }),
  );
}

function stringVia<T>(convert: (raw: string) => T | null): Schema<T> {
  return v.pipe(
    v.string(),
    v.rawTransform(({ dataset, addIssue, NEVER }) => {
      const converted: T | null = convert(dataset.value);
      if (converted === null) {
        addIssue({ message: "値の制約に合わない" });
        return NEVER;
      }
      return converted;
    }),
  );
}

const finite = numberVia(toFinite);
const position: Schema<HorizontalPosition> = v.object({ eastM: finite, northM: finite });
const nullable = <T>(schema: Schema<T>): Schema<T | null> => v.nullable(schema);

const limitRange: Schema<LimitRange> = v.pipe(
  v.object({ min: finite, max: finite }),
  v.check((r: LimitRange): boolean => r.min <= r.max, "最小が最大を超える"),
);

const goal: Schema<GoalShape> = v.variant("kind", [
  v.object({ kind: v.literal("crossing_line"), from: position, to: position }),
  v.object({ kind: v.literal("encirclement_exit"), center: position, radiusM: numberVia(toDistanceM) }),
  v.object({ kind: v.literal("surfacing_point"), center: position, radiusM: numberVia(toDistanceM) }),
]);

const areaInfo: Schema<AreaInfo> = v.object({
  id: stringVia(toAreaId),
  name: stringVia(toAreaName),
  objective: stringVia(toObjective),
  goal,
});

// 海域は 1 件以上で、ID は重複しない（GL-015、Definitions の制約）。
const areas: Schema<readonly AreaInfo[]> = v.pipe(
  v.array(areaInfo),
  v.minLength(1, "海域が 0 件"),
  v.check((list: AreaInfo[]): boolean => new Set(list.map((a: AreaInfo) => a.id)).size === list.length, "海域の ID が重複"),
  v.readonly(),
);

const ready: Schema<ReadyNotification> = v.object({
  type: v.literal("ready"),
  protocolVersion: numberVia(toProtocolVersion),
  limits: v.object({ heading: limitRange, depth: limitRange, speed: limitRange }),
  areas,
});

const telemetry: Schema<TelemetryNotification> = v.object({
  type: v.literal("telemetry"),
  heading: numberVia(toHeading),
  depth: numberVia(toDepthM),
  speed: numberVia(toSpeedKt),
  pitch: numberVia(toTrim),
  targetHeading: numberVia(toHeading),
  targetDepth: numberVia(toDepthM),
  targetSpeed: numberVia(toSpeedKt),
  noise: numberVia(toNoiseLevel),
  position,
});

const mode: Schema<ModeNotification> = v.object({
  type: v.literal("mode"),
  mode: v.picklist(["normal", "silent"]),
});

const crew: Schema<CrewNotification> = v.object({
  type: v.literal("crew"),
  role: v.picklist(["helm", "sonar", "weapons", "xo"]),
  kind: v.picklist([
    "ack_heading",
    "ack_depth_dive",
    "ack_depth_rise",
    "ack_depth_hold",
    "ack_speed",
    "arrived_heading",
    "arrived_depth",
    "arrived_speed",
    "heading_adjusted",
    "depth_adjusted",
    "speed_adjusted",
    "depth_limited",
    "ack_silent_on",
    "ack_silent_off",
    "speed_capped",
    "ack_ping",
    "echo_returned",
    "backside_illumination",
    "contact_new",
    "contact_lost",
    "torpedo_incoming",
    "tma_updated",
    "thermocline_crossed_down",
    "thermocline_crossed_up",
    "detected_by_enemy",
    "baffle_entered",
    "ack_target_designated",
    "ack_torpedo_fire",
    "torpedo_no_target",
    "torpedo_target_not_detected",
    "torpedo_target_rejected",
    "torpedo_empty",
    "torpedo_hit",
    "torpedo_missed",
    "torpedo_target_lost",
    "ack_decoy",
    "decoy_empty",
    "ack_broadcast",
    "broadcast_unavailable",
    "broadcast_no_enemy",
    "rejected_unknown_kind",
    "rejected_not_finite",
    "rejected_input_blank",
    "rejected_input_not_numeric",
    "rejected_mission_state",
  ]),
  text: stringVia(toReportText),
  elapsedSeconds: numberVia(toElapsedSeconds),
});

const ping: Schema<PingNotification> = v.object({
  type: v.literal("ping"),
  phase: v.picklist(["sent", "echo"]),
});

const estimate: Schema<TargetEstimate> = v.object({
  position: nullable(v.object({ eastM: finite, northM: finite })),
  course: nullable(numberVia(toHeading)),
  speed: nullable(numberVia(toEstimatedSpeedKt)),
});

const contact: Schema<TargetContact> = v.object({
  id: numberVia(toTargetId),
  bearing: numberVia(toBearing),
  classification: v.picklist(["unidentified", "submarine", "surface_ship", "merchant_ship", "iceberg"]),
  estimate,
  designated: v.boolean(),
});

const tactical: Schema<TacticalNotification> = v.object({
  type: v.literal("tactical"),
  contacts: v.array(contact),
  torpedoStock: numberVia(toTorpedoStock),
  decoyStock: numberVia(toDecoyStock),
});

const missionTrigger = v.picklist([
  "sortie",
  "retry",
  "pause_requested",
  "pause_tab_hidden",
  "resume",
  "achieved",
  "ship_lost",
  "return_to_selection",
]);

// 任務が無い（state も areaId も null）か、任務がある（areaId を必ず持つ）かのどちらか。
const missionState: Schema<MissionStateNotification> = v.union([
  v.object({
    type: v.literal("mission_state"),
    trigger: missionTrigger,
    elapsedSeconds: numberVia(toElapsedSeconds),
    state: v.null(),
    areaId: v.null(),
  }),
  v.object({
    type: v.literal("mission_state"),
    trigger: missionTrigger,
    elapsedSeconds: numberVia(toElapsedSeconds),
    state: v.picklist(["in_progress", "paused", "ended"]),
    areaId: stringVia(toAreaId),
  }),
]);

const tacticTags = v.array(
  v.picklist(["silent_running", "thermocline", "baffle", "acoustic_camouflage", "decoy", "backside_illumination", "uqc_broadcast"]),
);

// 成功は failureCause が null、失敗は原因が必須（INV-17）。
const missionResult: Schema<MissionResultNotification> = v.union([
  v.object({
    type: v.literal("mission_result"),
    elapsedSeconds: numberVia(toElapsedSeconds),
    tacticsUsed: tacticTags,
    outcome: v.literal("success"),
    failureCause: v.null(),
  }),
  v.object({
    type: v.literal("mission_result"),
    elapsedSeconds: numberVia(toElapsedSeconds),
    tacticsUsed: tacticTags,
    outcome: v.literal("failure"),
    failureCause: v.picklist(["enemy_torpedo", "enemy_collision", "seabed_collision"]),
  }),
]);

const situation: Schema<SituationNotification> = v.object({
  type: v.literal("situation"),
  level: v.picklist(["calm", "detected", "engaged"]),
});

const weaponEvent: Schema<WeaponEventNotification> = v.object({
  type: v.literal("weapon_event"),
  event: v.picklist(["torpedo_launched", "decoy_deployed", "torpedo_hit", "own_ship_hit"]),
});

const broadcast: Schema<BroadcastNotification> = v.object({
  type: v.literal("broadcast"),
  state: v.picklist(["started", "ended", "morale_collapse_started"]),
});

/** 通知の種類ごとの検証。キーは `type` の値。 */
export const NOTIFICATION_SCHEMAS: { readonly [K in Notification["type"]]: Schema<Extract<Notification, { type: K }>> } = {
  ready,
  telemetry,
  mode,
  crew,
  ping,
  tactical,
  mission_state: missionState,
  mission_result: missionResult,
  situation,
  weapon_event: weaponEvent,
  broadcast,
};

export function isNotificationType(raw: unknown): raw is Notification["type"] {
  return typeof raw === "string" && Object.prototype.hasOwnProperty.call(NOTIFICATION_SCHEMAS, raw);
}

/** 種類が分かっている通知を検証する。不正なら null。 */
export function validateNotification(type: Notification["type"], value: unknown): Notification | null {
  const schema: Schema<Notification> = NOTIFICATION_SCHEMAS[type] as Schema<Notification>;
  const result = v.safeParse(schema, value);
  return result.success ? result.output : null;
}
