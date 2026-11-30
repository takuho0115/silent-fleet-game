import { Sequencer, WorkletSynthesizer } from "spessasynth_lib";
import processorUrl from "spessasynth_lib/dist/spessasynth_processor.min.js?url";
import type { NavMode } from "../logic/events";
import { mixerTargetsForMode } from "../logic/mixer";
import { fetchBinary } from "./assets";

const SF2_URL = "/audio/orchestra.sf2";
// ブラウザからはディレクトリの一覧が取れないので、曲名は playlist.json（文字列の配列）で任意に指定し、無ければ bgm.mid を探す。
const PLAYLIST_URL = "/audio/playlist.json";
const DEFAULT_MIDI = "bgm.mid";

/** 減衰する雑音から作る、ホールの残響用インパルス応答。 */
export function createHallImpulse(ctx: BaseAudioContext, seconds: number, decay: number): AudioBuffer {
  const length: number = Math.floor(ctx.sampleRate * seconds);
  const buf: AudioBuffer = ctx.createBuffer(2, length, ctx.sampleRate);
  for (let ch = 0; ch < 2; ch++) {
    const data: Float32Array = buf.getChannelData(ch);
    for (let i = 0; i < length; i++) {
      data[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / length, decay);
    }
  }
  return buf;
}

// Dm9 → Bbmaj7 → Gm7 → A7sus のゆっくりした進行（MIDI ノート）
const CHORDS: readonly (readonly number[])[] = [
  [38, 45, 50, 53, 57, 60],
  [34, 41, 50, 53, 57, 60],
  [31, 43, 50, 53, 58, 62],
  [33, 40, 50, 55, 59, 64],
];
const CHORD_SECONDS = 12;

function midiToHz(n: number): number {
  return 440 * Math.pow(2, (n - 69) / 12);
}

export class Orchestra {
  kind: "sf2" | "drone" = "drone";

  private readonly filter: BiquadFilterNode;
  private readonly convolver: ConvolverNode;
  private readonly dry: GainNode;
  private readonly wet: GainNode;
  private readonly bus: GainNode;
  private droneTimer: number | null = null;

  constructor(
    private readonly ctx: AudioContext,
    destination: AudioNode,
  ) {
    // 入力（sf2 でもドローンでも）→ ローパス → コンボルバー（と原音）→ BGM ゲイン → マスター
    this.filter = ctx.createBiquadFilter();
    this.filter.type = "lowpass";
    this.filter.Q.value = 0.7;
    this.filter.frequency.value = mixerTargetsForMode("normal").cutoffHz;

    this.convolver = ctx.createConvolver();
    this.convolver.buffer = createHallImpulse(ctx, 3.2, 3);

    this.dry = ctx.createGain();
    this.dry.gain.value = 0.7;
    this.wet = ctx.createGain();
    this.wet.gain.value = 0.45;
    this.bus = ctx.createGain();
    this.bus.gain.value = mixerTargetsForMode("normal").gain;

    this.filter.connect(this.dry).connect(this.bus);
    this.filter.connect(this.convolver).connect(this.wet).connect(this.bus);
    this.bus.connect(destination);
  }

  setMode(mode: NavMode): void {
    const t = mixerTargetsForMode(mode);
    const now: number = this.ctx.currentTime;
    this.filter.frequency.setTargetAtTime(t.cutoffHz, now, 0.6);
    this.bus.gain.setTargetAtTime(t.gain, now, 0.8);
  }

  async start(): Promise<"sf2" | "drone"> {
    try {
      if (await this.startSoundFont()) {
        this.kind = "sf2";
        return "sf2";
      }
    } catch (e: unknown) {
      console.warn("sf2 の再生を始められなかったのでドローンで代替する", e);
    }
    this.startDrone();
    this.kind = "drone";
    return "drone";
  }

  private async startSoundFont(): Promise<boolean> {
    const sf2: ArrayBuffer | null = await fetchBinary(SF2_URL, "RIFF");
    if (!sf2) return false;

    await this.ctx.audioWorklet.addModule(processorUrl);
    const synth: WorkletSynthesizer = new WorkletSynthesizer(this.ctx);
    await synth.soundBankManager.addSoundBank(sf2, "main");
    await synth.isReady;
    synth.connect(this.filter);

    const midis: ArrayBuffer[] = await this.loadMidis();
    if (midis.length > 0) {
      const seq: Sequencer = new Sequencer(synth);
      seq.loadNewSongList(midis.map((binary: ArrayBuffer) => ({ binary })));
      seq.loopCount = Infinity;
      seq.play();
    } else {
      // MIDI が無いときは弦のパッドを 1 つ鳴らし続ける
      synth.programChange(0, 48);
      for (const n of CHORDS[0] ?? []) synth.noteOn(0, n, 70);
    }
    return true;
  }

  private async loadMidis(): Promise<ArrayBuffer[]> {
    let names: string[] = [DEFAULT_MIDI];
    try {
      const res: Response = await fetch(PLAYLIST_URL);
      if (res.ok) {
        const json: unknown = await res.json();
        if (Array.isArray(json) && json.every((x: unknown) => typeof x === "string")) {
          names = json as string[];
        }
      }
    } catch {
      // playlist.json が無い・壊れているときは既定の名前で探す
    }
    const out: ArrayBuffer[] = [];
    for (const name of names) {
      const buf: ArrayBuffer | null = await fetchBinary(`/audio/${encodeURIComponent(name)}`, "MThd");
      if (buf) out.push(buf);
    }
    return out;
  }

  private startDrone(): void {
    let index = 0;
    const voices: { osc: OscillatorNode; osc2: OscillatorNode }[] = [];
    const voiceGain: GainNode = this.ctx.createGain();
    voiceGain.gain.value = 0.05;
    // のこぎり波の高域を落として弦らしい丸みを出す
    const tone: BiquadFilterNode = this.ctx.createBiquadFilter();
    tone.type = "lowpass";
    tone.frequency.value = 1400;
    voiceGain.connect(tone).connect(this.filter);

    const chord: readonly number[] = CHORDS[0] ?? [];
    for (const n of chord) {
      const osc: OscillatorNode = this.ctx.createOscillator();
      const osc2: OscillatorNode = this.ctx.createOscillator();
      osc.type = "sawtooth";
      osc2.type = "sawtooth";
      osc.frequency.value = midiToHz(n);
      osc2.frequency.value = midiToHz(n);
      osc2.detune.value = 9;
      osc.connect(voiceGain);
      osc2.connect(voiceGain);
      osc.start();
      osc2.start();
      voices.push({ osc, osc2 });
    }

    const change = (): void => {
      index = (index + 1) % CHORDS.length;
      const next: readonly number[] = CHORDS[index] ?? [];
      const now: number = this.ctx.currentTime;
      voices.forEach((v, i) => {
        const hz: number = midiToHz(next[i] ?? 50);
        v.osc.frequency.setTargetAtTime(hz, now, 2.5);
        v.osc2.frequency.setTargetAtTime(hz, now, 2.5);
      });
    };
    this.droneTimer = window.setInterval(change, CHORD_SECONDS * 1000);
  }
}
