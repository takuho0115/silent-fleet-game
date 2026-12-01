// C-26 音の基盤（web/audio/engine.ts）のテスト。担当は web-audio-music。
// 出典: docs/detailed-design/web-audio-music.md 3.2（start・output・context・fetchAsset・onFailure）、4 章 T-WM-01・T-WM-07・T-WM-12。
// 関連 AC: AC-004（開始の前は鳴らさない）・AC-005・AC-006・AC-007・AC-008（再生を開始できないとき）。
//
// 依存（AudioContext の生成・C-27 の生成・素材の取得）は引数で差し替える（インターフェイスだけを偽物にする）。
// 実装が足す公開物（このテストが仕様）:
//   web/audio/engine.ts: createAudioEngine(deps): AudioEngine
//     deps = { createContext(): AudioContext（例外を投げうる）, createBgm(): { start(output, context): Promise<BgmKind> }, assets: { fetchAsset(kind, name, magic): Promise<AssetResult> } }
//     AudioEngine = { start(): Promise<AudioOutcome>, readonly output: AudioNode | null, readonly context: AudioContext | null, readonly started: boolean,
//                     fetchAsset(kind, name, magic): Promise<AssetResult>, onFailure(l: (f: AudioFailure) => void): () => void }
//   web/logic/types.ts: AudioFailure = "start_failed" | "soundfont_unavailable" | "midi_unavailable" | "config_unavailable"
//                       AudioOutcome = "orchestra" | "fallback" | "silent"、BgmKind = "orchestra" | "strings_chord" | "fallback_drone"

import { describe, it, expect, vi } from "vitest";
import { createAudioEngine } from "./engine";
import type { AssetResult, AudioFailure, AudioOutcome, BgmKind } from "../logic/types";
import { toAssetName, toMagicBytes } from "../logic/types";

interface FakeContext {
  state: "suspended" | "running";
  resume(): Promise<void>;
  destination: object;
  createGain(): { gain: { value: number }; connect: ReturnType<typeof vi.fn> };
}

function makeDeps(opts: { contextFails?: boolean; resumeFails?: boolean; bgm?: BgmKind } = {}) {
  const gain = { gain: { value: 1 }, connect: vi.fn() };
  const context: FakeContext = {
    state: "suspended",
    resume: vi.fn(async () => {
      if (opts.resumeFails) throw new Error("not allowed");
      context.state = "running";
    }),
    destination: {},
    createGain: () => gain,
  };
  const createContext = vi.fn(() => {
    if (opts.contextFails) throw new Error("AudioContext unavailable");
    return context as unknown as AudioContext;
  });
  const bgmStart = vi.fn(async (_output: unknown, _context: unknown): Promise<BgmKind> => opts.bgm ?? "orchestra");
  const createBgm = vi.fn(() => ({ start: bgmStart }));
  const fetchAsset = vi.fn(async (kind: string): Promise<AssetResult> => ({ usable: false, kind } as AssetResult));
  return { deps: { createContext, createBgm, assets: { fetchAsset } }, createContext, createBgm, bgmStart, context, gain, fetchAsset };
}

function collect(engine: ReturnType<typeof createAudioEngine>): AudioFailure[] {
  const seen: AudioFailure[] = [];
  engine.onFailure((f) => seen.push(f));
  return seen;
}

describe("C-26 start（プレイヤーの操作で 1 回だけ呼ぶ）", () => {
  it("T-WM-01 AC-004 start の前は AudioContext を作らず、output と context は null で、started は偽", () => {
    const d = makeDeps();
    const engine = createAudioEngine(d.deps as never);
    expect(d.createContext).not.toHaveBeenCalled();
    expect(d.createBgm).not.toHaveBeenCalled();
    expect(engine.output).toBeNull();
    expect(engine.context).toBeNull();
    expect(engine.started).toBe("not_started");
  });

  it("AC-005 start で AudioContext を再開し、BGM を開始して、結果 orchestra を返す", async () => {
    const d = makeDeps({ bgm: "orchestra" });
    const engine = createAudioEngine(d.deps as never);
    const outcome: AudioOutcome = await engine.start();
    expect(outcome).toBe("orchestra");
    expect(d.context.resume).toHaveBeenCalled();
    expect(d.bgmStart).toHaveBeenCalledTimes(1);
    expect(engine.started).toBe("started");
    expect(engine.context).not.toBeNull();
    expect(engine.output).not.toBeNull();
  });

  it("C-27 には C-26 の出力先と AudioContext を渡し、出力先は出力装置につながる", async () => {
    const d = makeDeps();
    const engine = createAudioEngine(d.deps as never);
    await engine.start();
    expect(d.bgmStart.mock.calls[0]?.[0]).toBe(engine.output);
    expect(d.bgmStart.mock.calls[0]?.[1]).toBe(engine.context);
    expect(d.gain.connect).toHaveBeenCalledWith(d.context.destination);
  });

  // 3.2 の表: C-27 が代替で始まったとき、結果は fallback。該当の種別を通知する
  it.each<readonly [BgmKind, AudioOutcome, AudioFailure | null]>([
    ["orchestra", "orchestra", null],
    ["strings_chord", "fallback", "midi_unavailable"],
    ["fallback_drone", "fallback", "soundfont_unavailable"],
  ])("AC-006 AC-007 BGM %s で始まると、結果 %s、通知する種別 %s", async (bgm, outcome, failure) => {
    const d = makeDeps({ bgm });
    const engine = createAudioEngine(d.deps as never);
    const seen = collect(engine);
    expect(await engine.start()).toBe(outcome);
    expect(seen).toEqual(failure === null ? [] : [failure]);
  });

  it("T-WM-07 AC-008 AudioContext を作れなければ silent。start_failed を 1 回通知し、BGM は始めない", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    const seen = collect(engine);
    expect(await engine.start()).toBe("silent");
    expect(seen).toEqual(["start_failed"]);
    expect(d.bgmStart).not.toHaveBeenCalled();
    expect(engine.output).toBeNull();
  });

  it("AC-008 AudioContext を再開できなければ（resume が失敗）silent。start_failed を 1 回通知する", async () => {
    const d = makeDeps({ resumeFails: true });
    const engine = createAudioEngine(d.deps as never);
    const seen = collect(engine);
    expect(await engine.start()).toBe("silent");
    expect(seen).toEqual(["start_failed"]);
    expect(d.bgmStart).not.toHaveBeenCalled();
  });

  it("AC-008 silent のあとの start は何もせず、同じ結果を返す（以後の音の呼び出しは何もしない）", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    expect(await engine.start()).toBe("silent");
    expect(await engine.start()).toBe("silent");
    expect(d.createContext).toHaveBeenCalledTimes(1);
  });

  it("T-WM-12 start を 2 回呼んでも 2 回目は最初の結果を返し、AudioContext も BGM も二重に作らない", async () => {
    const d = makeDeps({ bgm: "strings_chord" });
    const engine = createAudioEngine(d.deps as never);
    const first = await engine.start();
    const second = await engine.start();
    expect(second).toBe(first);
    expect(d.createBgm).toHaveBeenCalledTimes(1);
    expect(d.createContext).toHaveBeenCalledTimes(1);
    expect(d.bgmStart).toHaveBeenCalledTimes(1);
  });

  it("T-WM-12 完了を待たずに start を続けて呼んでも、1 回だけ開始する", async () => {
    const d = makeDeps();
    const engine = createAudioEngine(d.deps as never);
    const results = await Promise.all([engine.start(), engine.start(), engine.start()]);
    expect(new Set(results).size).toBe(1);
    expect(d.createContext).toHaveBeenCalledTimes(1);
    expect(d.bgmStart).toHaveBeenCalledTimes(1);
  });

  it("start は例外を外へ投げない（BGM の開始が例外を出しても silent か fallback で返る）", async () => {
    const d = makeDeps();
    d.bgmStart.mockRejectedValueOnce(new Error("boom"));
    const engine = createAudioEngine(d.deps as never);
    await expect(engine.start()).resolves.toMatch(/^(fallback|silent)$/);
  });
});

describe("C-26 onFailure（障害の通知）", () => {
  it("同じ種別は 2 回通知しない（状況欄の文言が重ならないように）", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    const seen = collect(engine);
    await engine.start();
    await engine.start();
    expect(seen.filter((f) => f === "start_failed")).toHaveLength(1);
  });

  it("戻り値の関数で購読を解除できる", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    const seen: AudioFailure[] = [];
    const unsubscribe = engine.onFailure((f) => seen.push(f));
    unsubscribe();
    await engine.start();
    expect(seen).toEqual([]);
  });

  it("複数の購読者に、購読した順に通知する", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    const order: string[] = [];
    engine.onFailure(() => order.push("a"));
    engine.onFailure(() => order.push("b"));
    await engine.start();
    expect(order).toEqual(["a", "b"]);
  });

  it("購読者が例外を出しても、ほかの購読者へ通知を続け、start は例外を投げない", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    const after = vi.fn();
    engine.onFailure(() => {
      throw new Error("boom");
    });
    engine.onFailure(after);
    await expect(engine.start()).resolves.toBe("silent");
    expect(after).toHaveBeenCalledWith("start_failed");
  });

  it("通知するのは種別だけで、例外の文言・URL・パスを渡さない", async () => {
    const d = makeDeps({ contextFails: true });
    const engine = createAudioEngine(d.deps as never);
    const seen = collect(engine);
    await engine.start();
    expect(JSON.stringify(seen)).not.toContain("AudioContext unavailable"); // 例外の文言
    expect(seen.every((f) => typeof f === "string" && /^[a-z_]+$/.test(f))).toBe(true);
  });
});

describe("C-26 fetchAsset の呼び出し口（取得の窓口。3.2）", () => {
  const SF = toAssetName("sf.sf2");
  const RIFF = toMagicBytes("RIFF");

  it("AssetName・MagicBytes を取得の窓口へそのまま渡し、結果を返す（呼ぶ側は URL を渡さない）", async () => {
    const d = makeDeps();
    d.fetchAsset.mockResolvedValueOnce({ usable: true, kind: "soundfont", bytes: new ArrayBuffer(4) });
    const engine = createAudioEngine(d.deps as never);
    const r = await engine.fetchAsset("soundfont", SF as never, RIFF as never);
    expect(d.fetchAsset).toHaveBeenCalledWith("soundfont", SF, RIFF);
    expect(r).toMatchObject({ usable: true, kind: "soundfont" });
  });

  it("開始の前でも素材を取得できる（C-30 の素材の可否の確認は、音の出力と無関係に行える）", async () => {
    const d = makeDeps();
    const engine = createAudioEngine(d.deps as never);
    await engine.fetchAsset("broadcast", SF as never, RIFF as never);
    expect(d.fetchAsset).toHaveBeenCalledTimes(1);
    expect(d.createContext).not.toHaveBeenCalled();
  });

  it("取得の窓口が例外を出しても、例外を外へ投げず usable: false を返す", async () => {
    const d = makeDeps();
    d.fetchAsset.mockRejectedValueOnce(new Error("boom"));
    const engine = createAudioEngine(d.deps as never);
    await expect(engine.fetchAsset("sfx", SF as never, RIFF as never)).resolves.toMatchObject({ usable: false, kind: "sfx" });
  });
});
