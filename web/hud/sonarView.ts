// C-24 ソナー表示。ウォーターフォールを Canvas 2D に描く（web-hud 3.4）。
// 一定の間隔で上端に 1 行を足し、既存の内容を 1 行ぶん下へ送る。背景の明るさは放射雑音から決める（AC-038）。

import type { Milliseconds, NoiseLevel } from "../logic/values";
import { toBrightness, toMilliseconds, toNoiseLevel } from "../logic/values";
import type { Brightness } from "../logic/values";
import { ABSENT, isInProgress, toMissionPresence } from "./shared";
import type { MissionPresence, Subscriber } from "./shared";

/** 1 行を足す間隔。値は実機で調整する（W-12）。80 は有限なので null にならない。 */
const ROW_INTERVAL_MS: Milliseconds = toMilliseconds(80)!;
/** 1 回に足す行の上限。タブが隠れて止まったあとでも、まとめて足しすぎない。 */
const MAX_ROWS_PER_ADVANCE = 20;
/** 発信の線の行数（AC-039）。 */
const PING_LINE_ROWS = 2;
/** 雑音の通知が届く前の背景。 */
const INITIAL_NOISE: NoiseLevel | null = toNoiseLevel(0.2);
const DARKEST: Brightness = toBrightness(12);
/** 0 ミリ秒。0 は有限なので null にならない。 */
const ZERO_MS: Milliseconds = toMilliseconds(0)!;

/** 雑音が大きいほど背景が明るい（単調非減少）。ばらつきは含まない。範囲外・NaN は 0 として扱う（WH-07）。 */
export function brightnessFromNoise(noise: NoiseLevel): Brightness {
  const level: NoiseLevel | null = toNoiseLevel(noise);
  return toBrightness(12 + (level ?? 0) * 70);
}

export interface SonarView {
  /** 経過した時間ぶんの行を足す。80 ミリ秒に 1 行、1 回に最大 20 行。 */
  advance(elapsedMs: Milliseconds): void;
}

export function createSonarView(subscriber: Subscriber, canvas: HTMLCanvasElement): SonarView {
  let ctx: CanvasRenderingContext2D | null = null;
  try {
    ctx = canvas.getContext("2d");
  } catch {
    ctx = null;
  }
  if (ctx === null) {
    console.warn("[hud] ソナー表示の描画面を得られないので、描きません");
  } else {
    ctx.fillStyle = "#010507";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
  }

  let noise: NoiseLevel | null = INITIAL_NOISE;
  let presence: MissionPresence = ABSENT;
  let pingRows = 0;
  let pending: Milliseconds = ZERO_MS;

  subscriber.subscribe("telemetry", (n) => {
    const next: NoiseLevel | null = toNoiseLevel(n.noise);
    if (next !== null) noise = next;
  });
  subscriber.subscribe("mission_state", (n) => {
    const next: MissionPresence | null = toMissionPresence(n);
    if (next !== null) presence = next;
  });
  subscriber.subscribe("ping", (n) => {
    // 発信だけが線になる。2 回続けても積み重ねない。一時停止の間に受けた発信も落とさない。
    if (n.phase === "sent") pingRows = PING_LINE_ROWS;
  });

  function addRow(g: CanvasRenderingContext2D): void {
    const width = canvas.width;
    g.drawImage(canvas, 0, 1);
    const row: ImageData = g.createImageData(width, 1);
    const base: Brightness = noise === null ? DARKEST : brightnessFromNoise(noise);
    const line = pingRows > 0;
    for (let x = 0; x < width; x++) {
      // 表示のためだけの乱数。状態の判定には使わない。
      const v = line ? 255 : Math.min(255, base * (0.4 + Math.random() * 1.2));
      const i = x * 4;
      row.data[i] = line ? v : v * 0.25;
      row.data[i + 1] = v;
      row.data[i + 2] = v * 0.8;
      row.data[i + 3] = 255;
    }
    if (line) pingRows -= 1;
    g.putImageData(row, 0, 0);
  }

  function advance(elapsedMs: Milliseconds): void {
    // 任務の時計に合わせる。進行中でなければ行を足さず、経過も持ち越さない（RL-07、AC-102）。
    if (!isInProgress(presence)) {
      pending = ZERO_MS;
      return;
    }
    const rest = pending + (Number.isFinite(elapsedMs) && elapsedMs > 0 ? elapsedMs : 0);
    const due = Math.floor(rest / ROW_INTERVAL_MS);
    pending = toMilliseconds(rest - due * ROW_INTERVAL_MS) ?? ZERO_MS;
    if (ctx === null) return;
    for (let i = 0; i < Math.min(due, MAX_ROWS_PER_ADVANCE); i++) addRow(ctx);
  }

  let last = Date.now();
  setInterval(() => {
    const now = Date.now();
    const elapsed = now - last;
    last = now;
    advance(toMilliseconds(elapsed) ?? ZERO_MS);
  }, ROW_INTERVAL_MS);

  return { advance };
}
