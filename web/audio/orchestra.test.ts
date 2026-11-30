// C-27 BGM（web/audio/orchestra.ts）のテスト。担当は web-audio-music。
// 出典: docs/detailed-design/web-audio-music.md 3.3（start・setNavMode・setSituation・kind）、3.3.1（手順 1〜5）、3.3.2（目標値）、3.4（時間）、4 章 T-WM-02・04・05・06・08・09・10・11・12。
// 関連 AC: AC-006・AC-007・AC-076・AC-077・AC-078・AC-081。SR-025（曲名）。
//
// 取得（C-26 の fetchAsset）と合成器（spessasynth_lib）はインターフェイスだけを偽物にする。AudioContext・AudioNode は web/testing/audio.ts の偽物。
// 実装が足す公開物（このテストが仕様）:
//   web/audio/orchestra.ts: createBgm(deps): Bgm
//     deps = { fetchAsset(kind, name, magic): Promise<AssetResult>, synthFactory(): Synth, loadTimeoutMs: number }
//     Synth = { register(soundfont: ArrayBuffer): Promise<void>; play(songs: readonly ArrayBuffer[]): void（取得できた曲を順に、無限に繰り返す）;
//               playStringsChord(): void; dispose(): void }
//     Bgm = { start(output: AudioNode, context: AudioContext): Promise<BgmKind>; setNavMode(m: NavigationMode): void; setSituation(s: SituationClass): void;
//             readonly kind: BgmKind; readonly targets: MixerTargets }
//   targets は、いま適用している目標値（3.3.2 の MixerTargets。開始の前に届いた値は開始の完了時に適用される）。設計は kind だけを公開と書くが、
//   AC-077・AC-078・T-WM-08〜10 の期待（低域通過・音量・編成の値）は、観測できる口が無いと確かめられない。名前は設計の曖昧さとして返却に挙げる。
//   取得の呼び方: SoundFont は先頭 "RIFF"、MIDI は先頭 "MThd"。曲名の一覧（playlist）は JSON の文字列の配列。

import { describe, it, expect, vi } from "vitest";
import fc from "fast-check";
import { createBgm } from "./orchestra";
import { lenient } from "../testing/audio";
import type { AssetResult, BgmKind } from "../logic/types";
import type { NavigationMode, SituationNotification } from "../logic/events";

type SituationClass = SituationNotification["level"];
type Fetch = (kind: string, name: string, magic: string) => Promise<AssetResult>;

const enc = (s: string): ArrayBuffer => new TextEncoder().encode(s).buffer as ArrayBuffer;
const SF_BYTES = enc("RIFF-soundfont");
const SF_OK: AssetResult = { usable: true, kind: "soundfont", bytes: SF_BYTES };
const playlistOf = (names: readonly string[]): AssetResult => ({ usable: true, kind: "playlist", bytes: enc(JSON.stringify(names)) });
const midiOf = (label: string): AssetResult => ({ usable: true, kind: "midi", bytes: enc(`MThd-${label}`) });

interface Table {
  soundfont?: AssetResult;
  playlist?: AssetResult;
  /** 曲名 → 結果。無い曲名は取得できない。"*" は、どの曲名でも取得できる。 */
  midi?: Record<string, AssetResult>;
}

function fakeAssets(t: Table) {
  return vi.fn<Fetch>(async (kind, name) => {
    if (kind === "soundfont") return t.soundfont ?? { usable: false, kind: "soundfont" };
    if (kind === "playlist") return t.playlist ?? { usable: false, kind: "playlist" };
    if (kind === "midi") return t.midi?.[name] ?? t.midi?.["*"] ?? { usable: false, kind: "midi" };
    return { usable: false, kind: kind as never };
  });
}

interface SynthOpts {
  registerFails?: boolean;
  playFails?: boolean;
}

function fakeSynth(o: SynthOpts = {}) {
  return {
    register: vi.fn(async (_sf: ArrayBuffer) => {
      if (o.registerFails) throw new Error("not a soundfont");
    }),
    play: vi.fn((_songs: readonly ArrayBuffer[]) => {
      if (o.playFails) throw new Error("play failed");
    }),
    playStringsChord: vi.fn(),
    dispose: vi.fn(),
  };
}

function makeBgm(opts: { assets: ReturnType<typeof fakeAssets> | Fetch; loadTimeoutMs?: number } & SynthOpts) {
  const synths: Array<ReturnType<typeof fakeSynth>> = [];
  const synthFactory = vi.fn(() => {
    const s = fakeSynth(opts);
    synths.push(s);
    return s;
  });
  const bgm = createBgm({ fetchAsset: opts.assets, synthFactory, loadTimeoutMs: opts.loadTimeoutMs ?? 20000 } as never);
  return { bgm, synthFactory, synths };
}

const start = (bgm: ReturnType<typeof createBgm>): Promise<BgmKind> => bgm.start(lenient(), lenient());

const FULL: Table = { soundfont: SF_OK, playlist: playlistOf(["track1.mid", "track2.mid"]), midi: { "track1.mid": midiOf("1"), "track2.mid": midiOf("2") } };

describe("C-27 start の開始手順（3.3.1）", () => {
  it("AC-076 SoundFont と MIDI が揃えば orchestra で始まり、取得した曲を一覧の順に合成器へ渡す", async () => {
    const { bgm, synths } = makeBgm({ assets: fakeAssets(FULL) });
    expect(await start(bgm)).toBe("orchestra");
    expect(bgm.kind).toBe("orchestra");
    expect(synths[0]?.register).toHaveBeenCalledWith(SF_BYTES);
    const songs = synths[0]?.play.mock.calls[0]?.[0] ?? [];
    expect(songs.map((b) => new TextDecoder().decode(b))).toEqual(["MThd-1", "MThd-2"]);
  });

  it("SoundFont は先頭 RIFF、MIDI は先頭 MThd を期待して取得する（プロトタイプと同じ）", async () => {
    const assets = fakeAssets(FULL);
    await start(makeBgm({ assets }).bgm);
    expect(assets).toHaveBeenCalledWith("soundfont", expect.anything(), "RIFF");
    expect(assets).toHaveBeenCalledWith("midi", "track1.mid", "MThd");
  });

  it("T-WM-02 AC-006 SoundFont が取得できなければ fallback_drone（合成器は作らない）", async () => {
    const { bgm, synthFactory } = makeBgm({ assets: fakeAssets({}) });
    expect(await start(bgm)).toBe("fallback_drone");
    expect(bgm.kind).toBe("fallback_drone");
    expect(synthFactory).not.toHaveBeenCalled();
  });

  it("T-WM-04 AC-006 登録に失敗（先頭が RIFF でも SoundFont でない）→ fallback_drone。途中の合成器は破棄する", async () => {
    const { bgm, synths } = makeBgm({ assets: fakeAssets(FULL), registerFails: true });
    expect(await start(bgm)).toBe("fallback_drone");
    expect(synths[0]?.dispose).toHaveBeenCalled();
    expect(synths[0]?.play).not.toHaveBeenCalled();
  });

  it("T-WM-06 AC-081 期限内に SoundFont が届かなければ fallback_drone", async () => {
    const hang: Fetch = vi.fn(() => new Promise<AssetResult>(() => {}));
    const { bgm } = makeBgm({ assets: hang, loadTimeoutMs: 50 });
    expect(await start(bgm)).toBe("fallback_drone");
  }, 10000);

  it("AC-081 期限は取得・登録・準備完了の全体で 1 つ（登録が期限を超えても fallback_drone）", async () => {
    const synths: Array<ReturnType<typeof fakeSynth>> = [];
    const synthFactory = vi.fn(() => {
      const s = fakeSynth();
      s.register.mockImplementation(() => new Promise<void>(() => {}));
      synths.push(s);
      return s;
    });
    const bgm = createBgm({ fetchAsset: fakeAssets(FULL), synthFactory, loadTimeoutMs: 50 } as never);
    expect(await start(bgm)).toBe("fallback_drone");
    expect(synths[0]?.dispose).toHaveBeenCalled();
  }, 10000);

  it("3.4 時間切れのあとに SoundFont が届いても使わない（二重に鳴らさない）", async () => {
    let release: (r: AssetResult) => void = () => {};
    const late: Fetch = vi.fn((kind) => (kind === "soundfont" ? new Promise<AssetResult>((r) => (release = r)) : Promise.resolve({ usable: false, kind } as AssetResult)));
    const { bgm, synths } = makeBgm({ assets: late, loadTimeoutMs: 30 });
    expect(await start(bgm)).toBe("fallback_drone");
    release(SF_OK);
    await new Promise((r) => setTimeout(r, 20));
    expect(bgm.kind).toBe("fallback_drone");
    for (const s of synths) expect(s.play).not.toHaveBeenCalled();
  }, 10000);

  it("T-WM-05 AC-007 SoundFont はあるが MIDI が 0 曲なら strings_chord（弦の持続和音）", async () => {
    const { bgm, synths } = makeBgm({ assets: fakeAssets({ soundfont: SF_OK, playlist: playlistOf(["a.mid"]) }) });
    expect(await start(bgm)).toBe("strings_chord");
    expect(synths[0]?.playStringsChord).toHaveBeenCalledTimes(1);
    expect(synths[0]?.play).not.toHaveBeenCalled();
  });

  it("3.3.1 手順 3 曲名の一覧が無くても致命にしない。既定の曲名で MIDI を探し、取得できれば orchestra", async () => {
    const assets = fakeAssets({ soundfont: SF_OK, midi: { "*": midiOf("d") } });
    const { bgm } = makeBgm({ assets });
    expect(await start(bgm)).toBe("orchestra");
    const midiCalls = assets.mock.calls.filter((c) => c[0] === "midi");
    expect(midiCalls).toHaveLength(1); // 既定の曲名 1 つ
  });

  it.each([
    ["JSON として読めない", { usable: true, kind: "playlist", bytes: enc("{not json") } as AssetResult],
    ["文字列の配列でない", { usable: true, kind: "playlist", bytes: enc(JSON.stringify({ a: 1 })) } as AssetResult],
    ["配列に文字列でない要素がある", { usable: true, kind: "playlist", bytes: enc(JSON.stringify([1, 2])) } as AssetResult],
  ])("3.3.1 手順 3 曲名の一覧が壊れている（%s）ときも、既定の曲名で続ける", async (_label, playlist) => {
    const { bgm } = makeBgm({ assets: fakeAssets({ soundfont: SF_OK, playlist, midi: { "*": midiOf("d") } }) });
    expect(await start(bgm)).toBe("orchestra");
  });

  it("3.3.1 手順 5 再生の開始で例外が出たら fallback_drone", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets(FULL), playFails: true });
    expect(await start(bgm)).toBe("fallback_drone");
  });

  it("3.3.1 手順 1・2 のどこで失敗しても、途中まで作った合成器は破棄してから代替を始める", async () => {
    const { bgm, synths } = makeBgm({ assets: fakeAssets(FULL), playFails: true });
    await start(bgm);
    expect(synths.every((s) => s.dispose.mock.calls.length >= 1)).toBe(true);
  });

  it("T-WM-11 SR-025 曲名に ../x を含む一覧の曲は取得しない（通る曲だけ取得する）", async () => {
    const assets = fakeAssets({
      soundfont: SF_OK,
      playlist: playlistOf(["../x.mid", "a/b.mid", "c:d.mid", "track1.mid"]),
      midi: { "track1.mid": midiOf("1"), "../x.mid": midiOf("x") },
    });
    const { bgm } = makeBgm({ assets });
    expect(await start(bgm)).toBe("orchestra");
    const names = assets.mock.calls.filter((c) => c[0] === "midi").map((c) => c[1]);
    expect(names).toEqual(["track1.mid"]);
  });

  it("3.3.1 手順 4 曲名の個数には上限（32）を置く。40 個あっても取得は 32 個まで", async () => {
    const names = Array.from({ length: 40 }, (_, i) => `t${i}.mid`);
    const assets = fakeAssets({ soundfont: SF_OK, playlist: playlistOf(names), midi: { "*": midiOf("m") } });
    await start(makeBgm({ assets }).bgm);
    expect(assets.mock.calls.filter((c) => c[0] === "midi")).toHaveLength(32);
  });

  it("3.3.1 手順 5 取得できなかった曲があっても、ほかの曲は続ける", async () => {
    const assets = fakeAssets({ soundfont: SF_OK, playlist: playlistOf(["a.mid", "b.mid"]), midi: { "b.mid": midiOf("b") } });
    const { bgm, synths } = makeBgm({ assets });
    expect(await start(bgm)).toBe("orchestra");
    expect(synths[0]?.play.mock.calls[0]?.[0]).toHaveLength(1);
  });

  it("T-WM-12 start を 2 回呼んでも合成器を二重に作らず、最初の結果を返す", async () => {
    const { bgm, synthFactory } = makeBgm({ assets: fakeAssets(FULL) });
    const first = await start(bgm);
    const second = await start(bgm);
    expect(second).toBe(first);
    expect(synthFactory).toHaveBeenCalledTimes(1);
  });

  it("start は例外を投げない（取得の窓口が reject しても fallback_drone）", async () => {
    const boom: Fetch = vi.fn(async () => {
      throw new Error("boom");
    });
    const { bgm } = makeBgm({ assets: boom });
    await expect(start(bgm)).resolves.toBe("fallback_drone");
  });
});

describe("C-27 目標値の適用（AC-077・AC-078。3.3.2）", () => {
  it("T-WM-08 AC-077 静粛航行へ変えると低域通過 600 Hz・音量 0.35、戻すと 18000 Hz・0.8（平常）", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    await start(bgm);
    bgm.setNavMode("silent");
    expect(bgm.targets.cutoffHz).toBe(600);
    expect(bgm.targets.gain).toBeCloseTo(0.35, 6);
    bgm.setNavMode("normal");
    expect(bgm.targets.cutoffHz).toBe(18000);
    expect(bgm.targets.gain).toBeCloseTo(0.8, 6);
  });

  it("T-WM-09 AC-078 区分が変わると、区分ごとの設定に切り替わる（交戦は平常より音量が大きい）", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    await start(bgm);
    bgm.setSituation("calm");
    const calm = bgm.targets.gain;
    bgm.setSituation("engaged");
    const engaged = bgm.targets.gain;
    expect(engaged).toBeGreaterThan(calm);
    bgm.setSituation("detected");
    expect(bgm.targets.gain).toBeLessThanOrEqual(engaged);
    bgm.setSituation("calm");
    expect(bgm.targets.gain).toBeCloseTo(calm, 6);
  });

  it("T-WM-10 開始の前に届いた NTF-03・NTF-09 は、最新の値を保持し、開始の完了時に適用する", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    bgm.setNavMode("silent");
    bgm.setNavMode("normal");
    bgm.setNavMode("silent");
    bgm.setSituation("engaged");
    await start(bgm);
    expect(bgm.targets.cutoffHz).toBe(600);
    expect(bgm.targets.gain).toBeCloseTo(0.35 * 1.15, 6);
  });

  it("開始の後でも、代替の持続音（fallback_drone）のときも、目標値は適用される", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    expect(await start(bgm)).toBe("fallback_drone");
    bgm.setNavMode("silent");
    expect(bgm.targets.cutoffHz).toBe(600);
  });

  it("同じモード・同じ区分への設定は何もしない（目標値が変わらない。引き継ぎチェック 7）", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    await start(bgm);
    bgm.setNavMode("silent");
    const before = { ...bgm.targets };
    bgm.setNavMode("silent");
    bgm.setSituation("calm");
    expect(bgm.targets).toEqual(before);
  });

  it("未知の航行モード・区分が来ても例外を投げず、直前の設定を保つ（2.1 の表）", async () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    await start(bgm);
    bgm.setNavMode("silent");
    bgm.setSituation("engaged");
    const before = { ...bgm.targets };
    expect(() => bgm.setSituation("unknown" as SituationClass)).not.toThrow();
    expect(() => bgm.setNavMode("unknown" as NavigationMode)).not.toThrow();
    expect(bgm.targets).toEqual(before);
  });

  it("3.3 start の前に未知の値が来ても例外を投げない", () => {
    const { bgm } = makeBgm({ assets: fakeAssets({}) });
    expect(() => bgm.setNavMode("unknown" as NavigationMode)).not.toThrow();
    expect(() => bgm.setSituation("unknown" as SituationClass)).not.toThrow();
  });
});

describe("C-27 のプロパティ（出典: 3.3.2 の約束、AC-077・AC-078）", () => {
  const modes: readonly NavigationMode[] = ["normal", "silent"];
  const situations: readonly SituationClass[] = ["calm", "detected", "engaged"];

  // 値域: 操作の列は 0〜20 件、各操作は（航行モード 2 値 or 区分 3 値）のどちらか
  const op = fc.oneof(
    fc.constantFrom(...modes).map((m) => ({ mode: m }) as const),
    fc.constantFrom(...situations).map((s) => ({ situation: s }) as const),
  );

  it("任意の NTF-03・NTF-09 の操作列のあとも、静粛航行の間は低域通過が 600 Hz 以下で、型の範囲内（AC-077）", async () => {
    await fc.assert(
      fc.asyncProperty(fc.array(op, { maxLength: 20 }), fc.boolean(), async (ops, before) => {
        const { bgm } = makeBgm({ assets: fakeAssets({}) });
        const apply = (): void => {
          for (const o of ops) {
            if ("mode" in o) bgm.setNavMode(o.mode);
            else bgm.setSituation(o.situation);
          }
        };
        if (before) apply();
        await start(bgm);
        if (!before) apply();
        const lastMode = [...ops].reverse().find((o): o is { mode: NavigationMode } => "mode" in o)?.mode ?? "normal";
        const t = bgm.targets;
        if (lastMode === "silent") expect(t.cutoffHz).toBeLessThanOrEqual(600);
        expect(t.gain).toBeGreaterThanOrEqual(0);
        expect(t.gain).toBeLessThanOrEqual(1.5);
        expect(t.cutoffHz).toBeGreaterThanOrEqual(20);
        expect(t.cutoffHz).toBeLessThanOrEqual(20000);
      }),
      { numRuns: 40 },
    );
  });

  it("開始の前に操作を受けても後に受けても、同じ操作列なら同じ目標値になる（T-WM-10）", async () => {
    await fc.assert(
      fc.asyncProperty(fc.array(op, { maxLength: 12 }), async (ops) => {
        const run = async (beforeStart: boolean) => {
          const { bgm } = makeBgm({ assets: fakeAssets({}) });
          const apply = (): void => {
            for (const o of ops) {
              if ("mode" in o) bgm.setNavMode(o.mode);
              else bgm.setSituation(o.situation);
            }
          };
          if (beforeStart) apply();
          await start(bgm);
          if (!beforeStart) apply();
          return bgm.targets;
        };
        expect(await run(true)).toEqual(await run(false));
      }),
      { numRuns: 25 },
    );
  });
});
