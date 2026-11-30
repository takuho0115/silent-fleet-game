export type NavMode = "normal" | "silent";
export type CrewRole = "helm" | "sonar" | "weapons" | "xo";

export interface ModeEvent {
  readonly type: "mode";
  readonly mode: NavMode;
}
export interface PingEvent {
  readonly type: "ping";
}
export interface TelemetryEvent {
  readonly type: "telemetry";
  readonly heading: number;
  readonly depth: number;
  readonly speed: number;
  readonly pitch: number;
  readonly targetHeading: number;
  readonly targetDepth: number;
  readonly targetSpeed: number;
  readonly noise: number;
}
export interface CrewEvent {
  readonly type: "crew";
  readonly role: CrewRole;
  readonly text: string;
}

export type BridgeEvent = ModeEvent | PingEvent | TelemetryEvent | CrewEvent;

const ROLES: readonly CrewRole[] = ["helm", "sonar", "weapons", "xo"];

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function num(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

/** JSON 文字列を検証して BridgeEvent にする。不正な JSON・未知の type・欠けた項目は null を返し、例外は投げない。 */
export function parseBridgeEvent(json: string): BridgeEvent | null {
  let raw: unknown;
  try {
    raw = JSON.parse(json);
  } catch {
    return null;
  }
  if (!isRecord(raw)) return null;

  switch (raw["type"]) {
    case "mode": {
      const mode = raw["mode"];
      return mode === "normal" || mode === "silent" ? { type: "mode", mode } : null;
    }
    case "ping":
      return { type: "ping" };
    case "telemetry": {
      const heading = num(raw["heading"]);
      const depth = num(raw["depth"]);
      const speed = num(raw["speed"]);
      const pitch = num(raw["pitch"]);
      const targetHeading = num(raw["targetHeading"]);
      const targetDepth = num(raw["targetDepth"]);
      const targetSpeed = num(raw["targetSpeed"]);
      const noise = num(raw["noise"]);
      if (
        heading === null || depth === null || speed === null || pitch === null ||
        targetHeading === null || targetDepth === null || targetSpeed === null || noise === null
      ) {
        return null;
      }
      return {
        type: "telemetry",
        heading, depth, speed, pitch,
        targetHeading, targetDepth, targetSpeed,
        noise: Math.min(1, Math.max(0, noise)),
      };
    }
    case "crew": {
      const role = raw["role"];
      const text = raw["text"];
      if (typeof text !== "string") return null;
      if (typeof role !== "string" || !ROLES.includes(role as CrewRole)) return null;
      return { type: "crew", role: role as CrewRole, text };
    }
    default:
      return null;
  }
}
