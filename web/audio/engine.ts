import type { NavMode } from "../logic/events";
import { Orchestra } from "./orchestra";
import { SonarAudio } from "./sonar";

/** AudioContext と各音源をまとめる。ユーザー操作の中で 1 回だけ start() する。 */
export class AudioEngine {
  private ctx: AudioContext | null = null;
  private orchestra: Orchestra | null = null;
  private sonar: SonarAudio | null = null;
  private pendingMode: NavMode = "normal";
  private pendingTelemetry: { noise: number; speed: number } = { noise: 0.2, speed: 0 };

  /** BGM の種類（sf2 が読めたか、ドローンで代替したか）を返す。 */
  async start(): Promise<"sf2" | "drone"> {
    if (this.ctx) return this.orchestra?.kind ?? "drone";
    const ctx: AudioContext = new AudioContext();
    this.ctx = ctx;
    await ctx.resume();

    const master: GainNode = ctx.createGain();
    master.gain.value = 0.9;
    master.connect(ctx.destination);

    this.sonar = new SonarAudio(ctx, master);
    this.sonar.setTelemetry(this.pendingTelemetry.noise, this.pendingTelemetry.speed);

    this.orchestra = new Orchestra(ctx, master);
    this.orchestra.setMode(this.pendingMode);
    return this.orchestra.start();
  }

  setMode(mode: NavMode): void {
    this.pendingMode = mode;
    this.orchestra?.setMode(mode);
  }

  ping(): void {
    this.sonar?.ping();
  }

  setTelemetry(noise: number, speed: number): void {
    this.pendingTelemetry = { noise, speed };
    this.sonar?.setTelemetry(noise, speed);
  }

  get started(): boolean {
    return this.ctx !== null;
  }
}
