import { buildNumericCommand, type Command } from "../logic/commands";
import type { CrewEvent, NavMode, TelemetryEvent } from "../logic/events";
import {
  compassTicks,
  formatClock,
  formatDepth,
  formatHeading,
  formatPitch,
  formatSpeed,
  headingDelta,
  ROLE_LABELS,
} from "../logic/format";
import { RingBuffer } from "../logic/ringBuffer";
import { SonarWaterfall } from "./sonarCanvas";

const MAX_CREW_LINES = 50;
const TAPE_SPAN_DEG = 90;

function byId<T extends HTMLElement>(id: string): T {
  const el: HTMLElement | null = document.getElementById(id);
  if (!el) throw new Error(`#${id} が無い`);
  return el as T;
}

export class Hud {
  private readonly crewLines: RingBuffer<{ time: string; role: string; text: string }> =
    new RingBuffer(MAX_CREW_LINES);
  private readonly waterfall: SonarWaterfall;
  private silent = false;
  private lastTelemetry: TelemetryEvent | null = null;

  constructor(private readonly send: (cmd: Command) => void) {
    this.waterfall = new SonarWaterfall(byId<HTMLCanvasElement>("sonar-canvas"));
    this.waterfall.start();

    byId<HTMLFormElement>("orders").addEventListener("submit", (e: SubmitEvent) => {
      e.preventDefault();
      for (const kind of ["heading", "depth", "speed"] as const) {
        const cmd: Command | null = buildNumericCommand(kind, byId<HTMLInputElement>(`in-${kind}`).value);
        if (cmd) this.send(cmd);
      }
    });
    byId<HTMLButtonElement>("btn-silent").addEventListener("click", () => {
      this.send({ kind: "silent", value: this.silent ? 0 : 1 });
    });
    byId<HTMLButtonElement>("btn-ping").addEventListener("click", () => {
      this.send({ kind: "ping", value: 0 });
    });
    this.renderTape(0, null);
  }

  setStatus(text: string): void {
    byId("status").textContent = text;
  }

  setMode(mode: NavMode): void {
    this.silent = mode === "silent";
    const badge: HTMLElement = byId("mode-badge");
    badge.textContent = this.silent ? "静粛航行" : "通常航行";
    badge.classList.toggle("silent", this.silent);
    byId("btn-silent").setAttribute("aria-pressed", String(this.silent));
  }

  ping(): void {
    this.waterfall.ping();
  }

  pushCrew(ev: CrewEvent): void {
    this.crewLines.push({ time: formatClock(new Date()), role: ROLE_LABELS[ev.role], text: ev.text });
    const ol: HTMLElement = byId("crew-log");
    ol.replaceChildren(
      ...this.crewLines.toArray().map((l) => {
        const li: HTMLLIElement = document.createElement("li");
        const time: HTMLSpanElement = document.createElement("span");
        time.className = "time";
        time.textContent = l.time;
        const role: HTMLSpanElement = document.createElement("span");
        role.className = "role";
        role.textContent = `[${l.role}]`;
        li.append(time, role, document.createTextNode(l.text));
        return li;
      }),
    );
    ol.scrollTop = ol.scrollHeight;
  }

  updateTelemetry(t: TelemetryEvent): void {
    this.lastTelemetry = t;
    byId("v-heading").textContent = formatHeading(t.heading);
    byId("t-heading").textContent = formatHeading(t.targetHeading);
    byId("v-depth").textContent = formatDepth(t.depth);
    byId("t-depth").textContent = formatDepth(t.targetDepth);
    byId("v-speed").textContent = formatSpeed(t.speed);
    byId("t-speed").textContent = formatSpeed(t.targetSpeed);
    byId("v-pitch").textContent = formatPitch(t.pitch);
    byId("noise-fill").style.width = `${(t.noise * 100).toFixed(0)}%`;
    byId("noise-meter").setAttribute("aria-valuenow", t.noise.toFixed(2));
    byId("v-noise").textContent = t.noise.toFixed(2);
    this.waterfall.setNoise(t.noise);
    this.renderTape(t.heading, t.targetHeading);
  }

  get telemetry(): TelemetryEvent | null {
    return this.lastTelemetry;
  }

  private renderTape(heading: number, target: number | null): void {
    const tape: HTMLElement = byId("compass-tape");
    const nodes: HTMLElement[] = compassTicks(heading, TAPE_SPAN_DEG).map((t) => {
      const el: HTMLDivElement = document.createElement("div");
      el.className = t.major ? "tick major" : "tick";
      el.style.left = `${50 + (t.offset / TAPE_SPAN_DEG) * 100}%`;
      if (t.label) {
        const s: HTMLSpanElement = document.createElement("span");
        s.textContent = t.label;
        el.append(s);
      }
      return el;
    });
    if (target !== null) {
      const off: number = headingDelta(heading, target);
      if (Math.abs(off) <= TAPE_SPAN_DEG / 2) {
        const el: HTMLDivElement = document.createElement("div");
        el.className = "tick target";
        el.style.left = `${50 + (off / TAPE_SPAN_DEG) * 100}%`;
        nodes.push(el);
      }
    }
    tape.replaceChildren(...nodes);
  }
}
