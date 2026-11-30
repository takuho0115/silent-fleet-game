import { propellerTargets } from "../logic/mixer";

function noiseBuffer(ctx: BaseAudioContext, seconds: number): AudioBuffer {
  const length: number = Math.floor(ctx.sampleRate * seconds);
  const buf: AudioBuffer = ctx.createBuffer(1, length, ctx.sampleRate);
  const data: Float32Array = buf.getChannelData(0);
  for (let i = 0; i < length; i++) data[i] = Math.random() * 2 - 1;
  return buf;
}

export class SonarAudio {
  private readonly propGain: GainNode;
  private readonly lfo: OscillatorNode;

  constructor(
    private readonly ctx: AudioContext,
    private readonly destination: AudioNode,
  ) {
    // スクリュー音: ローパスしたノイズに、回転数に応じた速さの振幅変調をかける
    const src: AudioBufferSourceNode = ctx.createBufferSource();
    src.buffer = noiseBuffer(ctx, 4);
    src.loop = true;
    const lp: BiquadFilterNode = ctx.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.value = 280;
    const am: GainNode = ctx.createGain();
    am.gain.value = 0.7;
    this.lfo = ctx.createOscillator();
    this.lfo.frequency.value = 1;
    const lfoDepth: GainNode = ctx.createGain();
    lfoDepth.gain.value = 0.3;
    this.lfo.connect(lfoDepth).connect(am.gain);

    this.propGain = ctx.createGain();
    this.propGain.gain.value = 0.02;
    src.connect(lp).connect(am).connect(this.propGain).connect(destination);
    src.start();
    this.lfo.start();
  }

  setTelemetry(noise: number, speed: number): void {
    const t = propellerTargets(noise, speed);
    const now: number = this.ctx.currentTime;
    this.propGain.gain.setTargetAtTime(t.gain, now, 0.4);
    this.lfo.frequency.setTargetAtTime(t.modHz, now, 0.4);
  }

  /** アクティブソナーのピン音。約 1.5kHz のサインを鋭く立ち上げ、長く減衰させ、遅れて 2 回のエコーを返す。 */
  ping(): void {
    const t0: number = this.ctx.currentTime;
    const echoes: readonly { delay: number; level: number }[] = [
      { delay: 0, level: 0.35 },
      { delay: 1.1, level: 0.12 },
      { delay: 2.3, level: 0.05 },
    ];
    for (const e of echoes) {
      const osc: OscillatorNode = this.ctx.createOscillator();
      osc.type = "sine";
      osc.frequency.setValueAtTime(1500, t0 + e.delay);
      osc.frequency.exponentialRampToValueAtTime(1470, t0 + e.delay + 2.5);
      const g: GainNode = this.ctx.createGain();
      g.gain.setValueAtTime(0.0001, t0 + e.delay);
      g.gain.exponentialRampToValueAtTime(e.level, t0 + e.delay + 0.004);
      g.gain.exponentialRampToValueAtTime(0.0001, t0 + e.delay + 2.8);
      osc.connect(g).connect(this.destination);
      osc.start(t0 + e.delay);
      osc.stop(t0 + e.delay + 3);
    }
  }
}
