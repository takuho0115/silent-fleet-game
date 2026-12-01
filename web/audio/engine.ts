// C-26 音の基盤（docs/detailed-design/web-audio-music.md 3.2）。
// プレイヤーの操作の中で start() が呼ばれるまで AudioContext を作らない（AC-004）。依存は引数で受け取る。

import type { AssetKind, AssetName, AssetResult, AudioFailure, AudioOutcome, AudioStartState, BgmKind, MagicBytes } from "../logic/types";

export interface BgmStarter {
  start(output: AudioNode, context: AudioContext): Promise<BgmKind>;
}

export interface AudioEngineDeps {
  /** 作れなければ例外を投げてよい。 */
  createContext(): AudioContext;
  createBgm(): BgmStarter;
  assets: { fetchAsset(kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult> };
}

export interface AudioEngine {
  start(): Promise<AudioOutcome>;
  readonly output: AudioNode | null;
  readonly context: AudioContext | null;
  readonly started: AudioStartState;
  fetchAsset(kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult>;
  onFailure(listener: (failure: AudioFailure) => void): () => void;
}

const MASTER_GAIN = 0.9;

export function createAudioEngine(deps: AudioEngineDeps): AudioEngine {
  let context: AudioContext | null = null;
  let output: AudioNode | null = null;
  let startPromise: Promise<AudioOutcome> | null = null;
  const listeners: Array<(failure: AudioFailure) => void> = [];
  const notified = new Set<AudioFailure>();

  // 状況欄の文言が重ならないよう、同じ種別は 1 回だけ通知する。購読者の例外はほかの購読者へ波及させない
  const notify = (failure: AudioFailure): void => {
    if (notified.has(failure)) return;
    notified.add(failure);
    for (const listener of [...listeners]) {
      try {
        listener(failure);
      } catch {
        // 購読者の不具合で音の開始を止めない
      }
    }
  };

  const run = async (): Promise<AudioOutcome> => {
    let ctx: AudioContext;
    let master: GainNode;
    try {
      ctx = deps.createContext();
      await ctx.resume();
      master = ctx.createGain();
      master.gain.value = MASTER_GAIN;
      master.connect(ctx.destination);
    } catch {
      notify("start_failed");
      return "silent";
    }
    context = ctx;
    output = master;

    let kind: BgmKind;
    try {
      kind = await deps.createBgm().start(master, ctx);
    } catch {
      // C-27 は例外を投げない契約だが、破れても音なしにはせず代替として扱う
      kind = "fallback_drone";
    }
    if (kind === "orchestra") return "orchestra";
    notify(kind === "strings_chord" ? "midi_unavailable" : "soundfont_unavailable");
    return "fallback";
  };

  return {
    start(): Promise<AudioOutcome> {
      startPromise ??= run();
      return startPromise;
    },
    get output(): AudioNode | null {
      return output;
    },
    get context(): AudioContext | null {
      return context;
    },
    get started(): AudioStartState {
      return context === null ? "not_started" : "started";
    },
    async fetchAsset(kind, name, magic): Promise<AssetResult> {
      try {
        return await deps.assets.fetchAsset(kind, name, magic);
      } catch {
        return { usable: false, kind };
      }
    },
    onFailure(listener): () => void {
      listeners.push(listener);
      return () => {
        const at = listeners.indexOf(listener);
        if (at >= 0) listeners.splice(at, 1);
      };
    },
  };
}
