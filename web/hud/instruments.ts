// C-23 計器と無線ログ。計器・航行モード・無線ログ・状況欄（障害の表示）を表示する（web-hud 2.3、3.3）。
// 無線ログの本文は作らず、受け取った本文を表示するだけにする（WH-03）。文字列は textContent で挿入する（WH-04）。

import type { CrewRole } from "../logic/events";
import type { FaultKind } from "../logic/types";
import { compassTicks, formatDepth, formatHeading, formatMissionClock, formatNoise, formatPitch, formatSpeed, headingDelta, ROLE_LABELS } from "../logic/format";
import { RingBuffer } from "../logic/ringBuffer";
import { toDepthM, toElapsedSeconds, toHeading, toNoiseLevel, toSpeedKt, toTrim } from "../logic/values";
import type { ElapsedSeconds, Heading, NoiseLevel, ReportText } from "../logic/values";
import { findElement } from "./shared";
import type { Subscriber } from "./shared";

/** 無線ログに残す件数（AC-032）。 */
const MAX_CREW_LINES = 50;
/** コンパステープの幅（度）。 */
const TAPE_SPAN_DEG = 90;
/** 障害の表示の最大行数。 */
const MAX_FAULT_LINES = 4;

/** 障害の定型文。呼ぶ側の例外のメッセージは受け取らない。開発者向けの手順は出さない（PC-07）。 */
const FAULT_MESSAGES = {
  core_load_failed: "エンジンを読み込めませんでした",
  engine_start_failed: "エンジンの起動に失敗しました",
  audio_start_failed: "オーディオを開始できません",
  bgm_fallback: "代替の BGM を鳴らしています",
} as const;

interface LogLine {
  readonly elapsed: ElapsedSeconds;
  readonly role: CrewRole;
  readonly text: ReportText;
}

export interface Instruments {
  showFault(kind: FaultKind): void;
}

function isCrewRole(role: CrewRole) {
  return Object.hasOwn(ROLE_LABELS, role);
}

function span(className: "time" | "role" | "text", text: Node["textContent"]): HTMLSpanElement {
  const s: HTMLSpanElement = document.createElement("span");
  s.className = className;
  s.textContent = text;
  return s;
}

export function createInstruments(subscriber: Subscriber): Instruments {
  const status = findElement<HTMLElement>("status");
  const badge = findElement<HTMLElement>("mode-badge");
  const noiseFill = findElement<HTMLElement>("noise-fill");
  const noiseMeter = findElement<HTMLElement>("noise-meter");
  const tape = findElement<HTMLElement>("compass-tape");
  const log = findElement<HTMLElement>("crew-log");
  const text = {
    heading: findElement<HTMLElement>("v-heading"),
    targetHeading: findElement<HTMLElement>("t-heading"),
    depth: findElement<HTMLElement>("v-depth"),
    targetDepth: findElement<HTMLElement>("t-depth"),
    speed: findElement<HTMLElement>("v-speed"),
    targetSpeed: findElement<HTMLElement>("t-speed"),
    pitch: findElement<HTMLElement>("v-pitch"),
    noise: findElement<HTMLElement>("v-noise"),
  };

  // 読み上げ（プロトタイプを引き継ぐ）。
  log?.setAttribute("role", "log");
  log?.setAttribute("aria-live", "polite");
  // メーターに名前と値を持たせる（aria-required-attr、aria-meter-name）。
  noiseMeter?.setAttribute("aria-label", "自艦放射雑音");
  noiseMeter?.setAttribute("aria-valuenow", "0");

  let heading: Heading | null = null;
  let targetHeading: Heading | null = null;

  function renderTape(): void {
    if (tape === null || heading === null) return;
    const nodes: HTMLElement[] = compassTicks(heading, TAPE_SPAN_DEG).map((t) => {
      const el: HTMLDivElement = document.createElement("div");
      el.className = t.major ? "tick major" : "tick";
      el.style.left = `${50 + (t.offset / TAPE_SPAN_DEG) * 100}%`;
      if (t.label !== "") {
        const label: HTMLSpanElement = document.createElement("span");
        label.textContent = t.label;
        el.append(label);
      }
      return el;
    });
    if (targetHeading !== null) {
      const off = headingDelta(heading, targetHeading);
      // 目標針路が幅の中にあれば目印を出す。
      if (Math.abs(off) <= TAPE_SPAN_DEG / 2) {
        const el: HTMLDivElement = document.createElement("div");
        el.className = "tick target";
        el.style.left = `${50 + (off / TAPE_SPAN_DEG) * 100}%`;
        nodes.push(el);
      }
    }
    tape.replaceChildren(...nodes);
  }

  // 計器。想定外の値の項目だけ、前の表示のままにする。
  subscriber.subscribe("telemetry", (n) => {
    const h: Heading | null = toHeading(n.heading);
    const th: Heading | null = toHeading(n.targetHeading);
    const depth = toDepthM(n.depth);
    const targetDepth = toDepthM(n.targetDepth);
    const speed = toSpeedKt(n.speed);
    const targetSpeed = toSpeedKt(n.targetSpeed);
    const pitch = toTrim(n.pitch);
    const noise: NoiseLevel | null = toNoiseLevel(n.noise);
    if (h !== null && text.heading !== null) text.heading.textContent = formatHeading(h);
    if (th !== null && text.targetHeading !== null) text.targetHeading.textContent = formatHeading(th);
    if (depth !== null && text.depth !== null) text.depth.textContent = formatDepth(depth);
    if (targetDepth !== null && text.targetDepth !== null) text.targetDepth.textContent = formatDepth(targetDepth);
    if (speed !== null && text.speed !== null) text.speed.textContent = formatSpeed(speed);
    if (targetSpeed !== null && text.targetSpeed !== null) text.targetSpeed.textContent = formatSpeed(targetSpeed);
    if (pitch !== null && text.pitch !== null) text.pitch.textContent = formatPitch(pitch);
    if (noise !== null) {
      if (noiseFill !== null) noiseFill.style.width = `${(noise * 100).toFixed(0)}%`;
      noiseMeter?.setAttribute("aria-valuenow", formatNoise(noise));
      if (text.noise !== null) text.noise.textContent = formatNoise(noise);
    }
    if (h !== null) heading = h;
    if (th !== null) targetHeading = th;
    if (h !== null || th !== null) renderTape();
  });

  // 航行モード。モードを速力や雑音から推し量らない（WH-05）。
  subscriber.subscribe("mode", (n) => {
    if (n.mode !== "normal" && n.mode !== "silent") return;
    const silent = n.mode === "silent";
    if (badge === null) return;
    badge.textContent = silent ? "静粛航行" : "通常航行";
    badge.classList.toggle("silent", silent);
  });

  // 無線ログ
  let lines: RingBuffer<LogLine> = new RingBuffer<LogLine>(MAX_CREW_LINES);

  function renderLog(): void {
    if (log === null) return;
    log.replaceChildren(
      ...lines.toArray().map((l) => {
        const li: HTMLLIElement = document.createElement("li");
        // role=log の中の li は list の子にならないため、役割を外す（axe listitem）。
        li.setAttribute("role", "none");
        li.append(span("time", formatMissionClock(l.elapsed)), span("role", `[${ROLE_LABELS[l.role]}]`), span("text", l.text));
        return li;
      }),
    );
    log.scrollTop = log.scrollHeight;
  }

  subscriber.subscribe("crew", (n) => {
    // 役職が列挙に無いとき、時刻が想定外のときは追加しない（WH-07）。
    if (!isCrewRole(n.role) || typeof n.text !== "string") return;
    const elapsed: ElapsedSeconds | null = toElapsedSeconds(n.elapsedSeconds);
    if (elapsed === null) return;
    lines.push({ elapsed, role: n.role, text: n.text });
    renderLog();
  });

  subscriber.subscribe("mission_state", (n) => {
    // 出撃・再挑戦のときだけ、無線ログをすべて消す（U-CM-02）。
    if (n.trigger !== "sortie" && n.trigger !== "retry") return;
    lines = new RingBuffer<LogLine>(MAX_CREW_LINES);
    renderLog();
  });

  // 障害の表示。ページを開き直すまで消さない（TOBE-18）。
  const faults: FaultKind[] = [];

  function renderFaults(): void {
    if (status === null) return;
    status.replaceChildren(
      ...faults.map((kind) => {
        const line: HTMLDivElement = document.createElement("div");
        line.textContent = FAULT_MESSAGES[kind];
        // 障害ではなくゲームが続く通知のため、補足の大きさで出す（UX-006）。
        if (kind === "bgm_fallback") line.className = "minor";
        return line;
      }),
    );
  }

  return {
    showFault(kind: FaultKind): void {
      if (!Object.hasOwn(FAULT_MESSAGES, kind)) {
        console.warn("[hud] 列挙に無い障害の種別を受け取ったので、表示しません");
        return;
      }
      if (faults.includes(kind) || faults.length >= MAX_FAULT_LINES) return;
      faults.push(kind);
      renderFaults();
    },
  };
}
