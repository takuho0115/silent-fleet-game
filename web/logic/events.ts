// コア → ブラウザ側の通知（bridge.md 3.2・3.4）。`window.__sfBridge.onEvent(json)` に 1 件ずつ届く JSON の形。
// 通知は実行時に検証してからこの型にする（検証は web-client が行う）。型は検証の後の形を表す。

import type {
  AreaId,
  AreaName,
  Bearing,
  DecoyStock,
  DistanceM,
  DepthM,
  EstimatedSpeedKt,
  ElapsedSeconds,
  Finite,
  Heading,
  HorizontalOffset,
  HorizontalPosition,
  NoiseLevel,
  Objective,
  ProtocolVersion,
  ReportText,
  SpeedKt,
  TargetId,
  Trim,
  TorpedoStock,
} from "./values";

// ブリッジクライアント（C-20）の実装は bridgeClient.ts。公開はここから行う。
export { createBridgeClient } from "./bridgeClient";
export type { BridgeClient, CoreStatus, Definitions, DropReason, NotificationListener, SendResult } from "./bridgeClient";

/** 乗組員の役職（C-13）。 */
export type CrewRole = "helm" | "sonar" | "weapons" | "xo";

/** 報告の種類（bridge.md 3.4 の `kind` の値）。音声はこの値で引く。 */
export type ReportKind =
  | "ack_heading"
  | "ack_depth_dive"
  | "ack_depth_rise"
  | "ack_depth_hold"
  | "ack_speed"
  | "arrived_heading"
  | "arrived_depth"
  | "arrived_speed"
  | "heading_adjusted"
  | "depth_adjusted"
  | "speed_adjusted"
  | "depth_limited"
  | "ack_silent_on"
  | "ack_silent_off"
  | "speed_capped"
  | "ack_ping"
  | "echo_returned"
  | "backside_illumination"
  | "contact_new"
  | "contact_lost"
  | "torpedo_incoming"
  | "tma_updated"
  | "thermocline_crossed_down"
  | "thermocline_crossed_up"
  | "detected_by_enemy"
  | "baffle_entered"
  | "ack_target_designated"
  | "ack_torpedo_fire"
  | "torpedo_no_target"
  | "torpedo_target_not_detected"
  | "torpedo_target_rejected"
  | "torpedo_empty"
  | "torpedo_hit"
  | "torpedo_missed"
  | "torpedo_target_lost"
  | "ack_decoy"
  | "decoy_empty"
  | "ack_broadcast"
  | "broadcast_unavailable"
  | "broadcast_no_enemy"
  | "rejected_unknown_kind"
  | "rejected_not_finite"
  | "rejected_input_blank"
  | "rejected_input_not_numeric"
  | "rejected_mission_state";

/** 航行モード（NTF-03）。 */
export type NavigationMode = "normal" | "silent";

/** 目標の種別（NTF-06 の `classification`）。特定できないものは `unidentified`。 */
export type TargetClassification =
  | "unidentified"
  | "submarine"
  | "surface_ship"
  | "merchant_ship"
  | "iceberg";

/** 目標の推定。推定がまだ無い項目は null。`position` は自艦からの相対位置。 */
export interface TargetEstimate {
  readonly position: HorizontalOffset | null;
  readonly course: Heading | null;
  readonly speed: EstimatedSpeedKt | null;
}

/** 探知中の目標 1 件（NTF-06）。 */
export interface TargetContact {
  readonly id: TargetId;
  readonly bearing: Bearing;
  readonly classification: TargetClassification;
  readonly estimate: TargetEstimate;
  readonly designated: boolean;
}

/** 海域の達成条件の図形（NTF-01）。位置は海域の中心を原点にした東・北の m。 */
export type GoalShape =
  | { readonly kind: "crossing_line"; readonly from: HorizontalPosition; readonly to: HorizontalPosition }
  | { readonly kind: "encirclement_exit"; readonly center: HorizontalPosition; readonly radiusM: DistanceM }
  | { readonly kind: "surfacing_point"; readonly center: HorizontalPosition; readonly radiusM: DistanceM };

/** 海域の一覧の 1 件（NTF-01）。 */
export interface AreaInfo {
  readonly id: AreaId;
  readonly name: AreaName;
  readonly objective: Objective;
  readonly goal: GoalShape;
}

/** 下令の範囲の 1 項目（NTF-01 の `limits`）。 */
export interface LimitRange {
  readonly min: Finite;
  readonly max: Finite;
}

/** 任務の契機（NTF-07 の `trigger`）。 */
export type MissionTrigger =
  | "sortie"
  | "retry"
  | "pause_requested"
  | "pause_tab_hidden"
  | "resume"
  | "achieved"
  | "ship_lost"
  | "return_to_selection";

/** 任務で使った戦術の種類（NTF-08 の `tacticsUsed`）。 */
export type TacticTag =
  | "silent_running"
  | "thermocline"
  | "baffle"
  | "acoustic_camouflage"
  | "decoy"
  | "backside_illumination"
  | "uqc_broadcast";

/** 失敗の原因（NTF-08 の `failureCause`）。 */
export type FailureCause = "enemy_torpedo" | "enemy_collision" | "seabed_collision";

/** NTF-01 `ready`。コアの起動後、最初のフレームで 1 回。 */
export interface ReadyNotification {
  readonly type: "ready";
  readonly protocolVersion: ProtocolVersion;
  readonly limits: {
    readonly heading: LimitRange;
    readonly depth: LimitRange;
    readonly speed: LimitRange;
  };
  readonly areas: readonly AreaInfo[];
}

/** NTF-02 `telemetry`。任務の進行中・一時停止の間、0.1 秒ごと。 */
export interface TelemetryNotification {
  readonly type: "telemetry";
  readonly heading: Heading;
  readonly depth: DepthM;
  readonly speed: SpeedKt;
  readonly pitch: Trim;
  readonly targetHeading: Heading;
  readonly targetDepth: DepthM;
  readonly targetSpeed: SpeedKt;
  readonly noise: NoiseLevel;
  readonly position: HorizontalPosition;
}

/** NTF-03 `mode`。 */
export interface ModeNotification {
  readonly type: "mode";
  readonly mode: NavigationMode;
}

/** NTF-04 `crew`。報告のたび。 */
export interface CrewNotification {
  readonly type: "crew";
  readonly role: CrewRole;
  readonly kind: ReportKind;
  readonly text: ReportText;
  readonly elapsedSeconds: ElapsedSeconds;
}

/** NTF-05 `ping`。 */
export interface PingNotification {
  readonly type: "ping";
  readonly phase: "sent" | "echo";
}

/** NTF-06 `tactical`。0.5 秒ごと、および変化したとき。 */
export interface TacticalNotification {
  readonly type: "tactical";
  readonly contacts: readonly TargetContact[];
  readonly torpedoStock: TorpedoStock;
  readonly decoyStock: DecoyStock;
}

/**
 * NTF-07 `mission_state`。任務が無いときは `state` が null で、`areaId` も null。
 * 任務があるときは海域の ID を必ず持つ。
 */
export type MissionStateNotification = {
  readonly type: "mission_state";
  readonly trigger: MissionTrigger;
  readonly elapsedSeconds: ElapsedSeconds;
} & (
  | { readonly state: null; readonly areaId: null }
  | { readonly state: "in_progress" | "paused" | "ended"; readonly areaId: AreaId }
);

/**
 * NTF-08 `mission_result`。任務が終わったとき、同じフレームの `ended` より先に出る。
 * 成功のときは失敗の原因を持たない。
 */
export type MissionResultNotification = {
  readonly type: "mission_result";
  readonly elapsedSeconds: ElapsedSeconds;
  readonly tacticsUsed: readonly TacticTag[];
} & (
  | { readonly outcome: "success"; readonly failureCause: null }
  | { readonly outcome: "failure"; readonly failureCause: FailureCause }
);

/** NTF-09 `situation`。 */
export interface SituationNotification {
  readonly type: "situation";
  readonly level: "calm" | "detected" | "engaged";
}

/** NTF-10 `weapon_event`。敵艦の発射は載せない。 */
export interface WeaponEventNotification {
  readonly type: "weapon_event";
  readonly event: "torpedo_launched" | "decoy_deployed" | "torpedo_hit" | "own_ship_hit";
}

/** NTF-11 `broadcast`。 */
export interface BroadcastNotification {
  readonly type: "broadcast";
  readonly state: "started" | "ended" | "morale_collapse_started";
}

/** コアからブラウザ側へ届く通知の全体。`type` で判別する。 */
export type Notification =
  | ReadyNotification
  | TelemetryNotification
  | ModeNotification
  | CrewNotification
  | PingNotification
  | TacticalNotification
  | MissionStateNotification
  | MissionResultNotification
  | SituationNotification
  | WeaponEventNotification
  | BroadcastNotification;
