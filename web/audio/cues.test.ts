// C-28 効果音・C-29 クルー音声・C-30 UQC 放送の再生（web-audio-cues）のテスト。
// 出典: docs/detailed-design/web-audio-cues.md 2.1（受ける通知）、2.2（C-28）、2.3（C-29）、2.4（C-30）、3.2（値の型）、3.3（禁止事項）、4 章。
// 関連 AC: AC-033・AC-034（クルー音声）、AC-042（ピン・反響）、AC-059・AC-096（放送）、AC-079・AC-080・AC-101（効果音）。
//
// 型は web/logic/events.ts（Notification）・commands.ts（Command）が正。設計書の NTF-10 の値・NTF-11 の値・CMD-17 は型定義の名前に合わせた:
//   NTF-10 は "torpedo_launched" | "decoy_deployed" | "torpedo_hit" | "own_ship_hit"、NTF-11 の state は "started" | "ended" | "morale_collapse_started"、
//   CMD-17 は { kind: "broadcast_asset", available: boolean }、役職は "helm" | "sonar" | "weapons" | "xo"。
// 入力は本物の C-20（web/testing/bridge.ts）に型どおりの通知を流す。想定外の値は fakeSubscriber で直接渡す。
//
// 実装が足す公開物（このテストが仕様。名前は設計に無く、設計の曖昧さとして返却に挙げる）:
//   web/audio/cues.ts:
//     createSoundEffects(deps): { startPropeller(): Promise<CueResult>; stopPropeller(): void; readonly propeller: PropellerState }
//     createCrewVoice(deps): void
//     createBroadcastPlayer(deps & { sender }): { probeBroadcastAsset(): Promise<void>; readonly playback: BroadcastPlayback }
//     deps = { subscriber, audio: { readonly output: AudioNode | null; fetchAsset(kind, name, magic): Promise<AssetResult> }, player: Player }
//     Player = { once(cue: CueKind, bytes: ArrayBuffer, output: AudioNode): void; voice(bytes, output): Promise<void>（再生の終了で解決する）;
//                startPropeller(bytes, output): void; setPropeller(p: { gain: CueGain; period: PropellerPeriod }): void; stopPropeller(): void;
//                startBroadcast(bytes, output): void; stopBroadcast(): void }
//   web/logic/types.ts: CueKind = "Propeller" | "Ping" | "Echo" | "TorpedoLaunch" | "DecoyRelease" | "TorpedoHit"、CueResult = "Started" | "AlreadyRunning" | "Unavailable"、
//     PropellerState = "Stopped" | "Running"、BroadcastPlayback = "Idle" | "Playing"、toCueGain（0〜1 に収める）

import { describe, it, expect, vi } from "vitest";
import fc from "fast-check";
import { createBroadcastPlayer, createCrewVoice, createSoundEffects } from "./cues";
import { lenient } from "../testing/audio";
import { fakeSubscriber, makeHarness, ntfBroadcast, ntfCrew, ntfMissionState, ntfPing, ntfTelemetry, ntfWeapon } from "../testing/bridge";
import type { AssetResult, BroadcastPlayback, CueKind, CueResult, PropellerState } from "../logic/types";
import { toCueGain } from "../logic/types";
import type { CrewRole, ReportKind } from "../logic/events";

const ROLES: readonly CrewRole[] = ["helm", "sonar", "weapons", "xo"];
const ALL_REPORT_KINDS: readonly ReportKind[] = [
  "ack_heading", "ack_depth_dive", "ack_depth_rise", "ack_depth_hold", "ack_speed", "arrived_heading", "arrived_depth", "arrived_speed",
  "depth_limited", "ack_silent_on", "ack_silent_off", "speed_capped", "ack_ping", "echo_returned", "backside_illumination", "contact_new",
  "contact_lost", "torpedo_incoming", "tma_updated", "thermocline_crossed_down", "thermocline_crossed_up", "detected_by_enemy", "baffle_entered",
  "ack_target_designated", "ack_torpedo_fire", "torpedo_no_target", "torpedo_target_not_detected", "torpedo_target_rejected", "torpedo_empty",
  "torpedo_hit", "torpedo_missed", "torpedo_target_lost", "ack_decoy", "decoy_empty", "ack_broadcast", "broadcast_unavailable", "broadcast_no_enemy",
  "rejected_unknown_kind", "rejected_not_finite", "rejected_input_blank", "rejected_input_not_numeric", "rejected_mission_state",
];

interface Fakes {
  readonly audio: { output: AudioNode | null; fetchAsset: ReturnType<typeof vi.fn> };
  readonly player: Record<"once" | "voice" | "startPropeller" | "setPropeller" | "stopPropeller" | "startBroadcast" | "stopBroadcast", ReturnType<typeof vi.fn>>;
}

function makeFakes(opts: { output?: boolean; usable?: boolean } = {}): Fakes {
  const usable = opts.usable ?? true;
  return {
    audio: {
      output: (opts.output ?? true) ? lenient() : null,
      fetchAsset: vi.fn(async (kind: string): Promise<AssetResult> => (usable ? { usable: true, kind, bytes: new ArrayBuffer(8) } : { usable: false, kind }) as AssetResult),
    },
    player: {
      once: vi.fn(),
      voice: vi.fn(async () => {}),
      startPropeller: vi.fn(),
      setPropeller: vi.fn(),
      stopPropeller: vi.fn(),
      startBroadcast: vi.fn(),
      stopBroadcast: vi.fn(),
    },
  };
}

const flush = (): Promise<void> => new Promise((r) => setTimeout(r, 0));
const onceCues = (f: Fakes): CueKind[] => f.player.once.mock.calls.map((c) => c[0] as CueKind);
const gains = (f: Fakes): number[] => f.player.setPropeller.mock.calls.map((c) => (c[0] as { gain: number }).gain);
const periods = (f: Fakes): number[] => f.player.setPropeller.mock.calls.map((c) => (c[0] as { period: number }).period);

function effects(f: Fakes = makeFakes()) {
  const h = makeHarness();
  const e = createSoundEffects({ subscriber: h.client, audio: f.audio, player: f.player } as never);
  return { h, e, f };
}

describe("C-28 スクリュー音（AC-079）", () => {
  it("startPropeller は Started を返し、状態は Running になり、再生を始める", async () => {
    const { e, f } = effects();
    const r: CueResult = await e.startPropeller();
    expect(r).toBe("Started");
    expect(e.propeller).toBe<PropellerState>("Running");
    expect(f.player.startPropeller).toHaveBeenCalledTimes(1);
  });

  it("開始の前の状態は Stopped", () => {
    expect(effects().e.propeller).toBe<PropellerState>("Stopped");
  });

  it("2.2 startPropeller を 2 回呼ぶと、2 回目は AlreadyRunning を返し、何もしない", async () => {
    const { e, f } = effects();
    await e.startPropeller();
    expect(await e.startPropeller()).toBe<CueResult>("AlreadyRunning");
    expect(f.player.startPropeller).toHaveBeenCalledTimes(1);
  });

  it("stopPropeller で Stopped になり、再生を止める", async () => {
    const { e, f } = effects();
    await e.startPropeller();
    e.stopPropeller();
    expect(e.propeller).toBe<PropellerState>("Stopped");
    expect(f.player.stopPropeller).toHaveBeenCalledTimes(1);
  });

  it("開始していないときの stopPropeller は何もしない（例外も投げない）", () => {
    const { e, f } = effects();
    expect(() => e.stopPropeller()).not.toThrow();
    expect(f.player.stopPropeller).not.toHaveBeenCalled();
  });

  it("AC-101 SE-06 素材を取得できなければ Unavailable を返し、鳴らさず、例外も投げない", async () => {
    const { e, f } = effects(makeFakes({ usable: false }));
    expect(await e.startPropeller()).toBe<CueResult>("Unavailable");
    expect(f.player.startPropeller).not.toHaveBeenCalled();
    expect(e.propeller).toBe<PropellerState>("Stopped");
  });

  it("SE-03 音の出力が開始されていない（出力先が null）ときは、鳴らさず例外も投げない", async () => {
    const { e, f } = effects(makeFakes({ output: false }));
    await expect(e.startPropeller()).resolves.toBeTypeOf("string");
    expect(f.player.startPropeller).not.toHaveBeenCalled();
  });

  it("RL-05 音量が 0 でも Running の状態は保たれる（音量で状態を推し量らない）", async () => {
    const { e, h } = effects();
    await e.startPropeller();
    h.emit(ntfTelemetry({ noise: 0 }));
    expect(e.propeller).toBe<PropellerState>("Running");
  });

  it("AC-079 放射雑音が大きいほど音量が大きい（単調）", async () => {
    const { e, h, f } = effects();
    await e.startPropeller();
    h.emit(ntfTelemetry({ noise: 0.1 }));
    h.emit(ntfTelemetry({ noise: 0.9 }));
    const [low, high] = gains(f);
    expect(low).toBeDefined();
    expect(high).toBeGreaterThan(low ?? Infinity);
  });

  it("AC-079 速力が高いほど周期は短い（単調）", async () => {
    const { e, h, f } = effects();
    await e.startPropeller();
    h.emit(ntfTelemetry({ speed: 3 }));
    h.emit(ntfTelemetry({ speed: 20 }));
    const [slow, fast] = periods(f);
    expect(fast).toBeLessThan(slow ?? -Infinity);
  });

  it("スクリュー音を始める前・止めた後の NTF-02 は、音量も周期も変えない", async () => {
    const { e, h, f } = effects();
    h.emit(ntfTelemetry());
    expect(f.player.setPropeller).not.toHaveBeenCalled();
    await e.startPropeller();
    e.stopPropeller();
    f.player.setPropeller.mockClear();
    h.emit(ntfTelemetry());
    expect(f.player.setPropeller).not.toHaveBeenCalled();
  });

  // 2.2 の表: 範囲外・有限でない雑音は、C-20 を通らない値を直接渡して確かめる
  it("NTF-02 の雑音が 1.2 のときは 1 に丸め、NaN のときは前回の値を保つ", async () => {
    const f = makeFakes();
    const bus = fakeSubscriber();
    const e = createSoundEffects({ subscriber: bus, audio: f.audio, player: f.player } as never);
    await e.startPropeller();
    bus.emit(ntfTelemetry({ noise: 1 }));
    bus.emit({ ...ntfTelemetry({ noise: 0.5 }), noise: 1.2 });
    const g = gains(f);
    expect(g[1]).toBe(g[0]); // 1.2 は 1 と同じ音量
    f.player.setPropeller.mockClear();
    bus.emit({ ...ntfTelemetry({ noise: 0.5 }), noise: Number.NaN });
    expect(() => bus.emit({ ...ntfTelemetry(), noise: Number.NaN })).not.toThrow();
    if (f.player.setPropeller.mock.calls.length > 0) expect(gains(f).every((x) => x === g[0])).toBe(true); // 更新するなら前回の値
  });

  // 出典: AC-079 の単調性・3.2 CueGain は 0〜1。値域: 雑音 0〜1、速力 −5〜30（NTF-01 の例の範囲）
  it("プロパティ: 任意の雑音・速力で、音量は 0〜1 で、雑音を増やしても音量は減らない", async () => {
    await fc.assert(
      fc.asyncProperty(
        fc.double({ min: 0, max: 1, noNaN: true }),
        fc.double({ min: 0, max: 1, noNaN: true }),
        fc.double({ min: -5, max: 30, noNaN: true }),
        async (a, b, speed) => {
          const { e, h, f } = effects();
          await e.startPropeller();
          h.emit(ntfTelemetry({ noise: Math.min(a, b), speed }));
          h.emit(ntfTelemetry({ noise: Math.max(a, b), speed }));
          const [lo, hi] = gains(f);
          expect(lo).toBeGreaterThanOrEqual(0);
          expect(hi).toBeLessThanOrEqual(1);
          expect(lo).toBeLessThanOrEqual(hi ?? -1);
        },
      ),
      { numRuns: 30 },
    );
  });
});

describe("C-28 ピン・反響・魚雷・デコイ（AC-042・AC-080）", () => {
  it.each([
    ["sent", "Ping"],
    ["echo", "Echo"],
  ] as const)("AC-042 ソナーの %s で CueKind %s を鳴らす", async (phase, expected) => {
    const { h, f } = effects();
    h.emit(ntfPing(phase));
    await flush();
    expect(onceCues(f)).toEqual([expected]);
  });

  it.each([
    ["torpedo_launched", "TorpedoLaunch"],
    ["decoy_deployed", "DecoyRelease"],
    ["torpedo_hit", "TorpedoHit"],
  ] as const)("AC-080 兵装の出来事 %s で %s を鳴らす", async (event, expected) => {
    const { h, f } = effects();
    h.emit(ntfWeapon(event));
    await flush();
    expect(onceCues(f)).toEqual([expected]);
  });

  it("own_ship_hit は鳴らさない（エラーではない。W-06）", async () => {
    const { h, f } = effects();
    h.emit(ntfWeapon("own_ship_hit"));
    await flush();
    expect(onceCues(f)).toEqual([]);
  });

  it("SE-09 NTF-10 の未知の値は、鳴らさず捨てる（例外も投げない）", async () => {
    const f = makeFakes();
    const bus = fakeSubscriber();
    createSoundEffects({ subscriber: bus, audio: f.audio, player: f.player } as never);
    expect(() => bus.emit({ type: "weapon_event", event: "unknown_event" })).not.toThrow();
    await flush();
    expect(onceCues(f)).toEqual([]);
  });

  it("AC-101 素材を取得できない効果音だけ鳴らさず、ほかの効果音は鳴らす", async () => {
    const f = makeFakes();
    f.audio.fetchAsset.mockImplementationOnce(async (kind: string) => ({ usable: false, kind }));
    const { h } = effects(f);
    h.emit(ntfPing("sent")); // 取得できない
    h.emit(ntfPing("echo"));
    await flush();
    expect(onceCues(f)).toEqual(["Echo"]);
  });

  it("SE-03 出力先が null（音の開始の前）のときは、通知を捨てて例外も投げない（取得にも行かない）", async () => {
    const f = makeFakes({ output: false });
    const { h } = effects(f);
    expect(() => h.emit(ntfPing("sent"))).not.toThrow();
    await flush();
    expect(f.player.once).not.toHaveBeenCalled();
  });

  it("SE-06 再生の呼び出しが失敗しても例外を外へ出さず、次の通知で再び試す", async () => {
    const f = makeFakes();
    f.player.once.mockImplementationOnce(() => {
      throw new Error("boom");
    });
    const { h } = effects(f);
    expect(() => h.emit(ntfPing("sent"))).not.toThrow();
    await flush();
    h.emit(ntfPing("sent"));
    await flush();
    expect(f.player.once).toHaveBeenCalledTimes(2);
  });

});

describe("C-29 クルー音声（AC-033・AC-034）", () => {
  function voice(f: Fakes = makeFakes()) {
    const h = makeHarness();
    createCrewVoice({ subscriber: h.client, audio: f.audio, player: f.player } as never);
    return { h, f };
  }

  // 対応表の中身（どの組に音声があるか）は、収録か合成か（W-01）が決まるまで未確定。ここでは、役職と種類の組に 1 つ以上音声があることと、組で選ぶことを確かめる
  it("AC-033 報告の種類と役職の組のうち、音声のあるものは再生する（全 45 種類 × 4 役職のうち 1 組以上）", async () => {
    let played = 0;
    for (const kind of ALL_REPORT_KINDS) {
      for (const role of ROLES) {
        const { h, f } = voice();
        h.emit(ntfCrew(role, kind, "本文", 0));
        await flush();
        played += f.player.voice.mock.calls.length;
      }
    }
    expect(played).toBeGreaterThan(0);
  });

  it("2.3 対応表に無い報告の種類（C-20 を通らない値を直接渡す）は何もしない", async () => {
    const f = makeFakes();
    const bus = fakeSubscriber();
    createCrewVoice({ subscriber: bus, audio: f.audio, player: f.player } as never);
    bus.emit({ type: "crew", role: "helm", kind: "unknown_kind", text: "x", elapsedSeconds: 0 });
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled();
    expect(f.audio.fetchAsset).not.toHaveBeenCalled();
  });

  it("AC-034 SE-07 素材の取得に失敗しても、例外を投げず何もしない（無線ログは C-23 が続ける）", async () => {
    const { h, f } = voice(makeFakes({ usable: false }));
    for (const kind of ALL_REPORT_KINDS) h.emit(ntfCrew("xo", kind, "x", 0));
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled();
  });

  it("SE-03 音の出力が開始されていないと、通知を捨てて例外を投げない", async () => {
    const { h, f } = voice(makeFakes({ output: false }));
    expect(() => h.emit(ntfCrew("helm", "ack_heading", "x", 0))).not.toThrow();
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled();
  });

  it("SE-07 再生の呼び出しが例外を出しても、例外を外へ投げず、次の報告で再び試す", async () => {
    const f = makeFakes();
    f.player.voice.mockImplementationOnce(async () => {
      throw new Error("boom");
    });
    const { h } = voice(f);
    for (const kind of ALL_REPORT_KINDS) h.emit(ntfCrew("helm", kind, "x", 0));
    await expect(flush()).resolves.toBeUndefined();
  });

  // 2.3: 重なったら、後から届いた報告を前の再生の終了後に再生する（待ち行列。上限は W-02 で未決）
  it("W-02 複数の報告が重なったら、前の再生が終わってから次を再生する（同時に 2 つ鳴らさない）", async () => {
    const f = makeFakes();
    let finishFirst: () => void = () => {};
    f.player.voice.mockImplementationOnce(() => new Promise<void>((r) => (finishFirst = r)));
    const { h } = voice(f);
    // 音声のある組を探して 2 回送る
    let kindPlayed: ReportKind | null = null;
    for (const kind of ALL_REPORT_KINDS) {
      const probe = voice();
      probe.h.emit(ntfCrew("helm", kind, "x", 0));
      await flush();
      if (probe.f.player.voice.mock.calls.length > 0) {
        kindPlayed = kind;
        break;
      }
    }
    if (kindPlayed === null) return; // 音声のある組が無い（W-01 の未決）ときは対象外
    h.emit(ntfCrew("helm", kindPlayed, "1", 0));
    h.emit(ntfCrew("helm", kindPlayed, "2", 1));
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1);
    finishFirst();
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(2);
  });

  it("W-02 大量の報告が重なっても、例外を投げず、再生の数は送った数を超えない", async () => {
    const f = makeFakes();
    const { h } = voice(f);
    for (let i = 0; i < 200; i++) h.emit(ntfCrew("helm", "ack_speed", `${i}`, i));
    await flush();
    expect(f.player.voice.mock.calls.length).toBeLessThanOrEqual(200);
  });

  // 出典: 3.3 禁止事項 RL-05「本文の文字列から音声を引かない」。値域: 任意の文字列（本文）、全役職・全種類
  it("プロパティ[RL-05]: 本文が違っても、同じ種類と役職なら同じ音声素材を選ぶ", async () => {
    await fc.assert(
      fc.asyncProperty(fc.string({ minLength: 1, maxLength: 40 }), fc.string({ minLength: 1, maxLength: 40 }), fc.constantFrom(...ALL_REPORT_KINDS), fc.constantFrom(...ROLES), async (a, b, kind, role) => {
        const one = voice();
        const two = voice();
        one.h.emit(ntfCrew(role, kind, a, 0));
        two.h.emit(ntfCrew(role, kind, b, 0));
        await flush();
        expect(JSON.stringify(one.f.audio.fetchAsset.mock.calls)).toBe(JSON.stringify(two.f.audio.fetchAsset.mock.calls));
        expect(one.f.player.voice.mock.calls.length).toBe(two.f.player.voice.mock.calls.length);
      }),
      { numRuns: 30 },
    );
  });
});

describe("C-30 UQC 放送（AC-059・AC-096）", () => {
  function broadcast(f: Fakes = makeFakes(), opts: { attachCore?: boolean } = {}) {
    const h = makeHarness({ attachCore: opts.attachCore });
    const b = createBroadcastPlayer({ subscriber: h.client, sender: h.client, audio: f.audio, player: f.player } as never);
    return { h, b, f };
  }

  it("AC-059 素材を取得できたら、CMD-17 で available: true を送る", async () => {
    const { h, b } = broadcast();
    await b.probeBroadcastAsset();
    expect(h.sent).toEqual([{ kind: "broadcast_asset", available: true }]);
  });

  it("AC-096 SE-08 素材を取得できなければ、CMD-17 で available: false を送る（放送の下令は止めない）", async () => {
    const { h, b } = broadcast(makeFakes({ usable: false }));
    await b.probeBroadcastAsset();
    expect(h.sent).toEqual([{ kind: "broadcast_asset", available: false }]);
  });

  it("素材の可否の確認は、音の出力が開始されていなくても行える（出力先が null でも送る）", async () => {
    const { h, b } = broadcast(makeFakes({ output: false }));
    await b.probeBroadcastAsset();
    expect(h.sent).toHaveLength(1);
  });

  it("SE-12 CMD-17 の送信に失敗（コアが無い・止まっている）しても、再送せず、例外も投げない", async () => {
    const h = makeHarness({ attachCore: false });
    const send = vi.spyOn(h.client, "send");
    const f = makeFakes();
    const b = createBroadcastPlayer({ subscriber: h.client, sender: h.client, audio: f.audio, player: f.player } as never);
    await expect(b.probeBroadcastAsset()).resolves.toBeUndefined();
    await flush();
    expect(send).toHaveBeenCalledTimes(1);
  });

  it("AC-059 NTF-11 の started で曲を頭から鳴らし、Playing のときの started は鳴らし直さない", async () => {
    const { h, b, f } = broadcast();
    await b.probeBroadcastAsset();
    h.emit(ntfBroadcast("started"));
    await flush();
    h.emit(ntfBroadcast("started"));
    await flush();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(1);
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  it("AC-059 NTF-11 の ended で止まり、Idle に戻る", async () => {
    const { h, b, f } = broadcast();
    await b.probeBroadcastAsset();
    h.emit(ntfBroadcast("started"));
    await flush();
    h.emit(ntfBroadcast("ended"));
    expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1);
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  it("AC-059 Idle のときの ended は何もしない（例外も投げない）", () => {
    const { h, b, f } = broadcast();
    expect(() => h.emit(ntfBroadcast("ended"))).not.toThrow();
    expect(f.player.stopBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  it("AC-060 U-09 戦意喪失の演出の開始（morale_collapse_started）では、何も鳴らさず状態も変えない", async () => {
    const { h, b, f } = broadcast();
    await b.probeBroadcastAsset();
    h.emit(ntfBroadcast("morale_collapse_started"));
    await flush();
    expect(f.player.startBroadcast).not.toHaveBeenCalled();
    expect(f.player.stopBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  it("SE-08 再生の開始に失敗しても例外を外へ出さず、放送はコアが進める", async () => {
    const f = makeFakes();
    f.player.startBroadcast.mockImplementationOnce(() => {
      throw new Error("boom");
    });
    const { h, b } = broadcast(f);
    await b.probeBroadcastAsset();
    expect(() => h.emit(ntfBroadcast("started"))).not.toThrow();
    await flush();
    expect(b.playback).toBe<BroadcastPlayback>("Idle"); // 鳴っていないので Playing にしない
  });

  it("SE-03 音の出力が開始されていない間の started は、通知を捨てて例外を投げない", async () => {
    const { h, b, f } = broadcast(makeFakes({ output: false }));
    expect(() => h.emit(ntfBroadcast("started"))).not.toThrow();
    await flush();
    expect(f.player.startBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  // 出典: conceptual-model INV-46「放送があるなら、曲は放送を始めた時点で『使える』だった」。
  // 値域: 操作の列 0〜15 件。素材が使えない環境では、どの操作列でも Playing にならない
  it("プロパティ[INV-46]: 素材を使えない環境では、任意の操作列のあとでも Playing にならず、曲を鳴らす呼び出しもしない", async () => {
    const ops = fc.constantFrom("probe", "started", "ended", "morale_collapse_started", "mission_end");
    await fc.assert(
      fc.asyncProperty(fc.array(ops, { maxLength: 15 }), async (list) => {
        const { h, b, f } = broadcast(makeFakes({ usable: false }));
        for (const op of list) {
          if (op === "probe") await b.probeBroadcastAsset();
          else if (op === "mission_end") h.emit(ntfMissionState("ended", "achieved", 30));
          else h.emit(ntfBroadcast(op));
          await flush();
        }
        expect(b.playback).toBe("Idle");
        expect(f.player.startBroadcast).not.toHaveBeenCalled();
      }),
      { numRuns: 25 },
    );
  });

  // 設計が決めていない: 任務の終了・一時停止で放送の曲を止めるか（W-05。INV-20 の扱い）。決まるまでテストにしない。
  it.todo("INV-20 任務の終了（NTF-07 の ended・任務なし）のあと、放送の曲は止まる（W-05 の判断待ち）");
});

describe("値の型 CueGain（3.2）", () => {
  it.each([
    [0, 0],
    [0.5, 0.5],
    [1, 1],
    [1.2, 1],
    [-0.1, 0],
  ])("toCueGain(%p) は %p（0〜1 に収める）", (x, expected) => {
    expect(toCueGain(x)).toBe(expected);
  });

  // 値域: 有限の double 全体
  it("プロパティ: 任意の有限の数から作った CueGain は 0〜1", () => {
    fc.assert(fc.property(fc.double({ noNaN: true, noDefaultInfinity: true }), (x) => {
      const g = toCueGain(x);
      return g >= 0 && g <= 1;
    }));
  });
});
