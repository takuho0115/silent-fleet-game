// C-27 BGM（docs/detailed-design/web-audio-music.md 3.3）。
// 信号の経路: 合成器（または代替の持続音）→ 低域通過 → [原音 + 残響] → BGM のゲイン → 出力先。
// 取得は C-26 の fetchAsset、合成器は Synth を通して差し替える。BGM の失敗はすべて代替の音にして、例外を外へ投げない。

import { DRONE_CHORDS, DRONE_CHORD_NOTES, mixerTargets } from "../logic/mixer";
import type { MixerTargets, SituationClass } from "../logic/mixer";
import { toAssetName, toMagicBytes } from "../logic/types";
import type { AssetKind, AssetName, AssetResult, BgmKind, MagicBytes } from "../logic/types";
import type { NavigationMode } from "../logic/events";
import type { TimeoutMs } from "../logic/values";

export interface Synth {
  /** SoundFont を登録して準備完了を待つ。SoundFont でなければ reject。 */
  register(soundfont: ArrayBuffer): Promise<void>;
  /** 取得できた曲を順に、無限に繰り返す。 */
  play(songs: readonly ArrayBuffer[]): void;
  playStringsChord(): void;
  dispose(): void;
}

export interface BgmDeps {
  fetchAsset(kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult>;
  /** input は低域通過の入力。合成器の出力をここへつなぐ。 */
  synthFactory(context: AudioContext, input: AudioNode): Synth;
  loadTimeoutMs: TimeoutMs;
}

export interface Bgm {
  start(output: AudioNode, context: AudioContext): Promise<BgmKind>;
  setNavMode(mode: NavigationMode): void;
  setSituation(situation: SituationClass): void;
  readonly kind: BgmKind;
  /** いま適用している目標値（開始の前に届いた値は開始の完了時に適用される）。 */
  readonly targets: MixerTargets;
}

function requireValue<T>(value: T | null): T {
  if (value === null) throw new Error("定数の検査に通らなかった");
  return value;
}
const SOUNDFONT_NAME = requireValue(toAssetName("orchestra.sf2"));
const PLAYLIST_NAME = requireValue(toAssetName("playlist.json"));
// ブラウザからはディレクトリの一覧が取れないので、曲名は playlist.json で指定し、無ければ bgm.mid を探す
const DEFAULT_MIDI_NAME = requireValue(toAssetName("bgm.mid"));
const MAGIC_SOUNDFONT = requireValue(toMagicBytes("RIFF"));
const MAGIC_MIDI = requireValue(toMagicBytes("MThd"));
const MAGIC_PLAYLIST = requireValue(toMagicBytes("["));

const PLAYLIST_LENGTH_LIMIT = 32;
const NAV_MODES: readonly NavigationMode[] = ["normal", "silent"];
const SITUATIONS: readonly SituationClass[] = ["calm", "detected", "engaged"];

// 時定数（秒）。鳴っている音を途中で切らないよう、値は不連続に切り替えず動かす
const FILTER_TIME_CONSTANT = 0.6;
const GAIN_TIME_CONSTANT = 0.8;
const CHORD_SECONDS = 12;
const HALL_SECONDS = 3.2;
const HALL_DECAY = 3;
const EXPIRED = Symbol("expired");

interface BgmGraph {
  readonly filter: BiquadFilterNode;
  readonly bus: GainNode;
  readonly context: AudioContext;
}

/** 減衰する雑音から作る、ホールの残響用インパルス応答。作れなければ残響なしで続ける。 */
function createHallImpulse(context: BaseAudioContext): AudioBuffer | null {
  try {
    const length = Math.floor(context.sampleRate * HALL_SECONDS);
    const buf = context.createBuffer(2, length, context.sampleRate);
    for (let ch = 0; ch < 2; ch++) {
      const data = buf.getChannelData(ch);
      for (let i = 0; i < length; i++) {
        data[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / length, HALL_DECAY);
      }
    }
    return buf;
  } catch {
    return null;
  }
}

function buildGraph(context: AudioContext, output: AudioNode, targets: MixerTargets): BgmGraph {
  const filter = context.createBiquadFilter();
  filter.type = "lowpass";
  filter.Q.value = 0.7;
  filter.frequency.value = targets.cutoffHz;
  const dry = context.createGain();
  dry.gain.value = 0.7;
  const bus = context.createGain();
  bus.gain.value = targets.gain;
  filter.connect(dry);
  dry.connect(bus);
  const impulse = createHallImpulse(context);
  if (impulse !== null) {
    const convolver = context.createConvolver();
    convolver.buffer = impulse;
    const wet = context.createGain();
    wet.gain.value = 0.45;
    filter.connect(convolver);
    convolver.connect(wet);
    wet.connect(bus);
  }
  bus.connect(output);
  return { filter, bus, context };
}

/** 代替の持続音。のこぎり波の和音を低域通過に通し、約 12 秒ごとに次の和音へゆっくり移る。 */
function startDrone(graph: BgmGraph): void {
  const { context, filter } = graph;
  const voiceGain = context.createGain();
  voiceGain.gain.value = 0.05;
  // のこぎり波の高域を落として弦らしい丸みを出す
  const tone = context.createBiquadFilter();
  tone.type = "lowpass";
  tone.frequency.value = 1400;
  voiceGain.connect(tone);
  tone.connect(filter);

  const voices: OscillatorNode[] = [];
  for (const hz of DRONE_CHORDS[0] ?? []) {
    for (const detune of [0, 9]) {
      const osc = context.createOscillator();
      osc.type = "sawtooth";
      osc.frequency.value = hz;
      osc.detune.value = detune;
      osc.connect(voiceGain);
      osc.start();
      voices.push(osc);
    }
  }

  let index = 0;
  globalThis.setInterval(() => {
    index = (index + 1) % DRONE_CHORDS.length;
    const next = DRONE_CHORDS[index] ?? [];
    const now = context.currentTime;
    voices.forEach((osc, i) => {
      const hz = next[Math.floor(i / 2)];
      if (hz !== undefined) osc.frequency.setTargetAtTime(hz, now, 2.5);
    });
  }, CHORD_SECONDS * 1000);
}

/** spessasynth_lib による合成器。重い読み込みは register の中まで遅らせる。 */
export function createSpessaSynth(context: AudioContext, input: AudioNode): Synth {
  type Lib = typeof import("spessasynth_lib");
  let lib: Lib | null = null;
  let synth: InstanceType<Lib["WorkletSynthesizer"]> | null = null;
  let sequencer: InstanceType<Lib["Sequencer"]> | null = null;
  return {
    async register(soundfont): Promise<void> {
      const loaded = await import("spessasynth_lib");
      const processor = await import("spessasynth_lib/dist/spessasynth_processor.min.js?url");
      await context.audioWorklet.addModule(processor.default);
      const created = new loaded.WorkletSynthesizer(context);
      synth = created;
      lib = loaded;
      await created.soundBankManager.addSoundBank(soundfont, "main");
      await created.isReady;
      created.connect(input);
    },
    play(songs): void {
      if (lib === null || synth === null) throw new Error("合成器が準備できていない");
      const seq = new lib.Sequencer(synth);
      sequencer = seq;
      seq.loadNewSongList(songs.map((binary) => ({ binary })));
      seq.loopCount = Infinity;
      seq.play();
    },
    playStringsChord(): void {
      if (synth === null) throw new Error("合成器が準備できていない");
      synth.programChange(0, 48);
      for (const note of DRONE_CHORD_NOTES[0] ?? []) synth.noteOn(0, note, 70);
    },
    dispose(): void {
      try {
        sequencer?.pause();
        synth?.destroy();
      } catch {
        // 破棄の失敗で代替の開始を止めない
      }
      sequencer = null;
      synth = null;
    },
  };
}

export function createBgm(deps: BgmDeps): Bgm {
  let mode: NavigationMode = "normal";
  let situation: SituationClass = "calm";
  let currentKind: BgmKind = "fallback_drone";
  let graph: BgmGraph | null = null;
  let startPromise: Promise<BgmKind> | null = null;

  const applyTargets = (): void => {
    if (graph === null) return;
    const t = mixerTargets(mode, situation);
    const now = graph.context.currentTime;
    graph.filter.frequency.setTargetAtTime(t.cutoffHz, now, FILTER_TIME_CONSTANT);
    graph.bus.gain.setTargetAtTime(t.gain, now, GAIN_TIME_CONSTANT);
  };

  const droneKind = (built: BgmGraph): BgmKind => {
    try {
      startDrone(built);
    } catch {
      // 持続音も始められないときは音なしで続ける
    }
    return "fallback_drone";
  };

  const disposeQuietly = (synth: Synth | null): void => {
    try {
      synth?.dispose();
    } catch {
      // 破棄の失敗は無視する
    }
  };

  /** 手順 3: 曲名の一覧。無い・壊れている場合は既定の曲名。素材由来の文字列は AssetName の検査を通ったものだけ使う。 */
  const loadSongNames = async (): Promise<readonly AssetName[]> => {
    try {
      const list = await deps.fetchAsset("playlist", PLAYLIST_NAME, MAGIC_PLAYLIST);
      if (!list.usable) return [DEFAULT_MIDI_NAME];
      const parsed = JSON.parse(new TextDecoder().decode(list.bytes));
      if (!Array.isArray(parsed) || !parsed.every((entry) => typeof entry === "string")) return [DEFAULT_MIDI_NAME];
      return parsed.slice(0, PLAYLIST_LENGTH_LIMIT).flatMap((entry) => {
        const name = toAssetName(entry);
        return name === null ? [] : [name];
      });
    } catch {
      return [DEFAULT_MIDI_NAME];
    }
  };

  const loadSongs = async (): Promise<readonly ArrayBuffer[]> => {
    const names = await loadSongNames();
    const results = await Promise.all(
      names.map((name) => deps.fetchAsset("midi", name, MAGIC_MIDI).catch((): AssetResult => ({ usable: false, kind: "midi" }))),
    );
    return results.flatMap((r) => (r.usable ? [r.bytes] : []));
  };

  const chooseKind = async (built: BgmGraph): Promise<BgmKind> => {
    let expired = false;
    let created: Synth | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const deadline = new Promise<typeof EXPIRED>((resolve) => {
      timer = setTimeout(() => {
        expired = true;
        resolve(EXPIRED);
      }, deps.loadTimeoutMs);
    });

    // 手順 1・2: SoundFont の取得・登録・準備完了は 1 つの期限に収める
    const prepare = async (): Promise<Synth | null> => {
      const soundfont = await deps.fetchAsset("soundfont", SOUNDFONT_NAME, MAGIC_SOUNDFONT);
      if (!soundfont.usable) return null;
      if (expired) return null;
      const synth = deps.synthFactory(built.context, built.filter);
      created = synth;
      await synth.register(soundfont.bytes);
      if (expired) {
        // 時間切れのあとに届いたものは使わない（二重に鳴らさない）
        disposeQuietly(synth);
        return null;
      }
      return synth;
    };

    let synth: Synth | typeof EXPIRED | null;
    try {
      synth = await Promise.race([prepare(), deadline]);
    } catch {
      synth = null;
    } finally {
      clearTimeout(timer);
    }
    if (synth === null || synth === EXPIRED) {
      disposeQuietly(created);
      return droneKind(built);
    }

    try {
      const songs = await loadSongs();
      if (songs.length === 0) {
        synth.playStringsChord();
        return "strings_chord";
      }
      synth.play(songs);
      return "orchestra";
    } catch {
      disposeQuietly(synth);
      return droneKind(built);
    }
  };

  const run = async (output: AudioNode, context: AudioContext): Promise<BgmKind> => {
    let built: BgmGraph;
    try {
      built = buildGraph(context, output, mixerTargets(mode, situation));
    } catch {
      return currentKind;
    }
    graph = built;
    try {
      currentKind = await chooseKind(built);
    } catch {
      currentKind = droneKind(built);
    }
    // 開始の途中で届いた値を反映する
    applyTargets();
    return currentKind;
  };

  return {
    start(output, context): Promise<BgmKind> {
      startPromise ??= run(output, context);
      return startPromise;
    },
    setNavMode(next): void {
      if (!NAV_MODES.includes(next) || next === mode) return;
      mode = next;
      applyTargets();
    },
    setSituation(next): void {
      if (!SITUATIONS.includes(next) || next === situation) return;
      situation = next;
      applyTargets();
    },
    get kind(): BgmKind {
      return currentKind;
    },
    get targets(): MixerTargets {
      return mixerTargets(mode, situation);
    },
  };
}
