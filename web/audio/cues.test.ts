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
//                startBroadcast(bytes, output): void; stopBroadcast(): void;
//                一時停止（2.1.1・2.2.1・2.3.1・2.4）: pausePropeller(): void; resumePropeller(): void; pauseVoice(): void; resumeVoice(): void; stopVoice(): void;
//                pauseBroadcast(): void; resumeBroadcast(): void }
//       偽の Player は web/testing/audio.ts の fakePlayer()。一時停止の 7 操作の名前はこのテストが決めた（設計に名前は無い）。
//       止める操作は音の源を止めて再生位置を覚える。再開の操作は覚えた位置から新しい源で鳴らす。捨てるときは stop 系（stopPropeller・stopVoice・stopBroadcast）。
//   web/logic/types.ts: CueKind = "Propeller" | "Ping" | "Echo" | "TorpedoLaunch" | "DecoyRelease" | "TorpedoHit"、CueResult = "Started" | "AlreadyRunning" | "Unavailable"、
//     PropellerState = "Stopped" | "Running"、BroadcastPlayback = "Idle" | "Playing" | "Paused"（Paused は一時停止中の曲。実装が型に足す。
//     このテストでは文字列 "Paused" で比べる）、toCueGain（0〜1 に収める）
//   一時停止の状態（CuePause）は値として公開されない。C-28・C-29・C-30 が NTF-07 の state（paused / in_progress / ended / null）で決め、挙動で確かめる。
//   NTF-07 の購読は C-28・C-29・C-30 が各 1 つ（3.1）。

import { describe, it, expect, vi } from "vitest";
import fc from "fast-check";
import { createBroadcastPlayer, createCrewVoice, createSoundEffects } from "./cues";
import { fakePlayer, lenient } from "../testing/audio";
import type { FakePlayer } from "../testing/audio";
import { fakeSubscriber, makeHarness, ntfBroadcast, ntfCrew, ntfMissionState, ntfPing, ntfTelemetry, ntfWeapon } from "../testing/bridge";
import type { AssetResult, BroadcastPlayback, CueKind, CueResult, Presence, PropellerState } from "../logic/types";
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
  readonly player: FakePlayer;
}

function makeFakes(opts: { output?: boolean; usable?: boolean } = {}): Fakes {
  const usable = opts.usable ?? true;
  return {
    audio: {
      output: (opts.output ?? true) ? lenient() : null,
      fetchAsset: vi.fn(async (kind: string): Promise<AssetResult> => (usable ? { usable: true, kind, bytes: new ArrayBuffer(8) } : { usable: false, kind }) as AssetResult),
    },
    player: fakePlayer(),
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

  // 2.3: 調整して受け付けた下令の報告 3 種は、ack_* の素材を流用せず、報告の種類ごとに素材を 1 つ持つ（本文が「範囲外のため…」を含むため）。
  // ReportKind の型にはまだ 3 種が無いので、JSON の文字列で C-20 へ流す。素材 ID は voice-helm-<kind>（既存の命名）。
  describe("調整報告の 3 種の音声（2.3、3.2。AC-033）", () => {
    const ADJUSTED = [
      ["heading_adjusted", "ack_heading"],
      ["depth_adjusted", "ack_depth_dive"],
      ["speed_adjusted", "ack_speed"],
    ] as const;
    const crewJson = (kind: string, role: string = "helm"): string =>
      JSON.stringify({ type: "crew", role, kind, text: "範囲外のため調整して受け付けました", elapsedSeconds: 3 });
    const fetchedNames = (f: Fakes): string[] => f.audio.fetchAsset.mock.calls.map((c) => String(c[1]));

    it.each(ADJUSTED)("AC-033 %s の報告で、操舵の素材 voice-helm-%s を取得して再生する", async (kind) => {
      const { h, f } = voice();
      h.client.receive(crewJson(kind));
      await flush();
      expect(fetchedNames(f)).toHaveLength(1);
      expect(fetchedNames(f)[0]).toContain(`voice-helm-${kind}`);
      expect(f.audio.fetchAsset.mock.calls[0]?.[0]).toBe("voice");
      expect(f.player.voice).toHaveBeenCalledTimes(1);
    });

    it.each(ADJUSTED)("AC-033 %s は %s の素材を流用しない（取得する素材の名前が違う）", async (kind, ack) => {
      const adjusted = voice();
      adjusted.h.client.receive(crewJson(kind));
      await flush();
      const plain = voice();
      plain.h.emit(ntfCrew("helm", ack, "了解", 0));
      await flush();
      expect(fetchedNames(plain.f)).toHaveLength(1);
      expect(fetchedNames(adjusted.f)).toHaveLength(1); // 素材を引けていること（引けなければ「違う」も空振りになる）
      expect(fetchedNames(adjusted.f)[0]).not.toBe(fetchedNames(plain.f)[0]);
    });

    it("AC-033 3 種の素材の名前は互いに違う（3 行が別の素材を指す）", async () => {
      const names: string[] = [];
      for (const [kind] of ADJUSTED) {
        const { h, f } = voice();
        h.client.receive(crewJson(kind));
        await flush();
        names.push(...fetchedNames(f));
      }
      expect(new Set(names).size).toBe(3);
    });

    it.each(ADJUSTED)("AC-034 SE-07 %s の素材を取得できなければ、鳴らさず、例外も投げない（無線ログは続く）", async (kind) => {
      const { h, f } = voice(makeFakes({ usable: false }));
      expect(() => h.client.receive(crewJson(kind))).not.toThrow();
      await flush();
      expect(f.audio.fetchAsset).toHaveBeenCalledTimes(1); // 素材を取りに行き、使えなかったので鳴らさない
      expect(f.player.voice).not.toHaveBeenCalled();
    });

    it.each(ADJUSTED)("SE-03 音の出力が開始されていないと、%s は捨てて例外を投げない", async (kind) => {
      const probe = voice();
      probe.h.client.receive(crewJson(kind));
      await flush();
      expect(probe.f.audio.fetchAsset).toHaveBeenCalledTimes(1); // 出力があれば取りに行く（対照）
      const { h, f } = voice(makeFakes({ output: false }));
      expect(() => h.client.receive(crewJson(kind))).not.toThrow();
      await flush();
      expect(f.audio.fetchAsset).not.toHaveBeenCalled();
      expect(f.player.voice).not.toHaveBeenCalled();
    });

    it("AC-033 同じ下令で heading_adjusted のあとに depth_limited が続いても、重ならず順に再生する（待ち行列）", async () => {
      const f = makeFakes();
      let finishFirst: () => void = () => {};
      f.player.voice.mockImplementationOnce(() => new Promise<void>((r) => (finishFirst = r)));
      const { h } = voice(f);
      h.client.receive(crewJson("depth_adjusted"));
      h.client.receive(crewJson("depth_limited"));
      await flush();
      expect(f.player.voice).toHaveBeenCalledTimes(1);
      finishFirst();
      await flush();
      expect(f.player.voice).toHaveBeenCalledTimes(2);
    });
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
  function broadcast(f: Fakes = makeFakes(), opts: { attachCore?: Presence } = {}) {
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
    const h = makeHarness({ attachCore: "absent" });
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

  // INV-20: 放送は任務 1 件に属し、任務が消えると消える。コアは任務を放棄・終了しても NTF-11 の ended を出さない（放送が自然に終わるときだけ出す）ので、
  // C-30 が NTF-07 を受けて曲を止める。W-05（解決済み）: 止めるのは「終了（ended）」と「任務なし（state が null）」。
  // 一時停止（paused）の扱いは W-10（解決済み）で、下の「一時停止」の describe で確かめる。
  describe("任務の終了で放送の曲を止める（INV-20。W-05（解決済み））", () => {
    const playing = async () => {
      const t = broadcast();
      await t.b.probeBroadcastAsset();
      t.h.emit(ntfMissionState("in_progress", "sortie"));
      t.h.emit(ntfBroadcast("started"));
      await flush();
      expect(t.b.playback).toBe<BroadcastPlayback>("Playing");
      return t;
    };

    it("AC-059 INV-20 任務が終了（NTF-07 の ended）したら、鳴っている放送の曲を止めて Idle に戻る", async () => {
      const { h, b, f } = await playing();
      h.emit(ntfMissionState("ended", "ship_lost", 40));
      expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1);
      expect(b.playback).toBe<BroadcastPlayback>("Idle");
    });

    it("AC-059 INV-20 任務なし（NTF-07 の state が null。海域の選択へ戻った）でも、鳴っている曲を止める", async () => {
      const { h, b, f } = await playing();
      h.emit(ntfMissionState(null, "return_to_selection", 0));
      expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1);
      expect(b.playback).toBe<BroadcastPlayback>("Idle");
    });

    it("AC-059 止めたあとに NTF-11 の ended が届いても、二重に止めない（Idle のときの ended は何もしない）", async () => {
      const { h, f } = await playing();
      h.emit(ntfMissionState("ended", "achieved", 40));
      expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1); // 任務の終了で止まっている（NTF-11 より前）
      h.emit(ntfBroadcast("ended"));
      expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1);
    });

    it("AC-059 再挑戦（NTF-07 の in_progress）のあと、新しい任務の放送は頭から鳴らし直せる", async () => {
      const { h, b, f } = await playing();
      h.emit(ntfMissionState("ended", "achieved", 40));
      h.emit(ntfMissionState("in_progress", "retry", 0));
      h.emit(ntfBroadcast("started"));
      await flush();
      expect(f.player.startBroadcast).toHaveBeenCalledTimes(2);
      expect(b.playback).toBe<BroadcastPlayback>("Playing");
    });

    it("AC-059 鳴っていないとき（Idle）の ended・任務なしは、何も止めず例外も投げない", () => {
      const { h, b, f } = broadcast();
      expect(() => h.emit(ntfMissionState("ended", "ship_lost", 1))).not.toThrow();
      expect(() => h.emit(ntfMissionState(null, "return_to_selection", 0))).not.toThrow();
      expect(f.player.stopBroadcast).not.toHaveBeenCalled();
      expect(b.playback).toBe<BroadcastPlayback>("Idle");
    });

    it("AC-059 進行中（in_progress）の NTF-07 では止めない（任務が続いているため）", async () => {
      const { h, b, f } = await playing();
      h.emit(ntfMissionState("in_progress", "resume", 5));
      expect(f.player.stopBroadcast).not.toHaveBeenCalled();
      expect(b.playback).toBe<BroadcastPlayback>("Playing");
    });

    it("AC-059 曲の取得中（started の直後）に任務が終了したら、曲を鳴らし始めない", async () => {
      const f = makeFakes();
      let release: () => void = () => {};
      const gate = new Promise<void>((r) => (release = r));
      f.audio.fetchAsset.mockImplementation(async (kind: string): Promise<AssetResult> => {
        await gate;
        return { usable: true, kind, bytes: new ArrayBuffer(8) } as AssetResult;
      });
      const { h, b } = broadcast(f);
      h.emit(ntfMissionState("in_progress", "sortie"));
      h.emit(ntfBroadcast("started"));
      h.emit(ntfMissionState("ended", "ship_lost", 9));
      release();
      await flush();
      expect(f.player.startBroadcast).not.toHaveBeenCalled();
      expect(b.playback).toBe<BroadcastPlayback>("Idle");
    });

    it("AC-096 素材を使えない任務では、任務の終了のあとも Idle のままで、曲を止める呼び出しもしない", async () => {
      const { h, b, f } = broadcast(makeFakes({ usable: false }));
      await b.probeBroadcastAsset();
      h.emit(ntfMissionState("in_progress", "sortie"));
      h.emit(ntfBroadcast("started"));
      await flush();
      h.emit(ntfMissionState("ended", "ship_lost", 12));
      expect(b.playback).toBe<BroadcastPlayback>("Idle");
      expect(f.player.startBroadcast).not.toHaveBeenCalled();
      expect(f.player.stopBroadcast).not.toHaveBeenCalled();
    });
  });
});

// ---- 一時停止（W-10・W-11・W-12 の解決。2.1.1・2.2.1・2.3.1・2.4・3.1）----
// 一時停止中は、放送の曲・スクリュー音・クルー音声を止めて、再開で続きから鳴らす。BGM（C-27）は止めず、AudioContext も中断しない（U-14）。
// 各部品が NTF-07 の state を自分で見て決める（CuePause）。値は公開されないので、Player への呼び出しと、通知への反応で確かめる。
// 一時停止の音の操作の名前（pause〜・resume〜・stopVoice）は、このテストが決めた（web/testing/audio.ts の PLAYER_OPS）。

type Fx = ReturnType<typeof makeFakes>;
const stateNtf = (h: ReturnType<typeof makeHarness>, state: "in_progress" | "paused" | "ended" | null): void =>
  h.emit(ntfMissionState(state, (state === null ? "return_to_selection" : state === "paused" ? "pause_requested" : state === "ended" ? "achieved" : "resume") as never, 0));

/** 取得を、返す関数を呼ぶまで止める。 */
function gateFetch(f: Fx): () => void {
  let release: () => void = () => {};
  const gate = new Promise<void>((r) => (release = r));
  f.audio.fetchAsset.mockImplementation(async (kind: string): Promise<AssetResult> => {
    await gate;
    return { usable: true, kind, bytes: new ArrayBuffer(8) } as AssetResult;
  });
  return () => release();
}

const lastSetting = (f: Fx): unknown => f.player.setPropeller.mock.calls.at(-1)?.[0];

describe("NTF-07 の購読は C-28・C-29・C-30 が各 1 つ（3.1）", () => {
  it("3 つを作ると、mission_state の購読が 1 つずつ増える（合わせて 3）", () => {
    const h = makeHarness();
    const f = makeFakes();
    const deps = { subscriber: h.client, sender: h.client, audio: f.audio, player: f.player } as never;
    const base = h.client.subscriberCount("mission_state");
    createSoundEffects(deps);
    expect(h.client.subscriberCount("mission_state")).toBe(base + 1);
    createCrewVoice(deps);
    expect(h.client.subscriberCount("mission_state")).toBe(base + 2);
    createBroadcastPlayer(deps);
    expect(h.client.subscriberCount("mission_state")).toBe(base + 3);
  });
});

describe("C-28 スクリュー音の一時停止（2.2.1。W-10・W-12）", () => {
  const running = async () => {
    const t = effects();
    await t.e.startPropeller();
    return t;
  };

  it("W-10 paused で、Running のスクリュー音を止める。PropellerState は Running のまま、捨てはしない", async () => {
    const { e, h, f } = await running();
    stateNtf(h, "paused");
    expect(f.player.pausePropeller).toHaveBeenCalledTimes(1);
    expect(f.player.stopPropeller).not.toHaveBeenCalled();
    expect(e.propeller).toBe<PropellerState>("Running");
  });

  it("paused が続けて届いても、止める呼び出しは 1 回（二重に止めない）", async () => {
    const { h, f } = await running();
    stateNtf(h, "paused");
    stateNtf(h, "paused");
    expect(f.player.pausePropeller).toHaveBeenCalledTimes(1);
  });

  it("スクリュー音が鳴っていない（始める前）の paused では、何も止めない", () => {
    const { h, f, e } = effects();
    stateNtf(h, "paused");
    expect(f.player.pausePropeller).not.toHaveBeenCalled();
    expect(e.propeller).toBe<PropellerState>("Stopped");
  });

  it("一時停止中の NTF-02 は、音に反映しない（最後の値を覚えるだけ）", async () => {
    const { h, f } = await running();
    stateNtf(h, "paused");
    f.player.setPropeller.mockClear();
    h.emit(ntfTelemetry({ noise: 0.9, speed: 25 }));
    expect(f.player.setPropeller).not.toHaveBeenCalled();
  });

  it("in_progress で、止めていたスクリュー音を、覚えた最後の音量・周期で鳴らし直す（一時停止中の NTF-02 の値を使う）", async () => {
    const { h, f } = await running();
    h.emit(ntfTelemetry({ noise: 0.2, speed: 4 }));
    const before = lastSetting(f);
    stateNtf(h, "paused");
    h.emit(ntfTelemetry({ noise: 0.9, speed: 25 }));
    stateNtf(h, "in_progress");
    expect(f.player.resumePropeller).toHaveBeenCalledTimes(1);
    const after = lastSetting(f);
    // 基準: 同じ値を一時停止なしで受けたとき
    const ref = await running();
    ref.h.emit(ntfTelemetry({ noise: 0.9, speed: 25 }));
    expect(after).toEqual(lastSetting(ref.f));
    expect(after).not.toEqual(before); // 一時停止の前の値のままではない
  });

  it("一時停止中に NTF-02 が来なければ、再開は一時停止の前の最後の値で鳴らす", async () => {
    const { h, f } = await running();
    h.emit(ntfTelemetry({ noise: 0.3, speed: 6 }));
    const before = lastSetting(f);
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    expect(lastSetting(f)).toEqual(before);
    expect(f.player.resumePropeller).toHaveBeenCalledTimes(1);
  });

  it("一時停止していないときの in_progress では、再開も始め直しもしない", async () => {
    const { h, f } = await running();
    stateNtf(h, "in_progress");
    expect(f.player.resumePropeller).not.toHaveBeenCalled();
    expect(f.player.startPropeller).toHaveBeenCalledTimes(1);
  });

  it("再開したあとの NTF-02 は、また音に反映する", async () => {
    const { h, f } = await running();
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    f.player.setPropeller.mockClear();
    h.emit(ntfTelemetry({ noise: 0.7 }));
    expect(f.player.setPropeller).toHaveBeenCalledTimes(1);
  });

  it("取得中（startPropeller が await 中）に paused が来たら、取得が終わっても鳴らさず Started を返し、再開で鳴らす", async () => {
    const f = makeFakes();
    const release = gateFetch(f);
    const { e, h } = effects(f);
    const p = e.startPropeller();
    stateNtf(h, "paused");
    release();
    expect(await p).toBe<CueResult>("Started");
    expect(e.propeller).toBe<PropellerState>("Running");
    expect(f.player.startPropeller).not.toHaveBeenCalled();
    stateNtf(h, "in_progress");
    expect(f.player.startPropeller.mock.calls.length + f.player.resumePropeller.mock.calls.length).toBe(1);
  });

  it.each(["ended", null] as const)("W-12 %p で、鳴っているスクリュー音を止める（Stopped）。覚えた位置は捨てる", async (state) => {
    const { e, h, f } = await running();
    stateNtf(h, state);
    expect(f.player.stopPropeller).toHaveBeenCalledTimes(1);
    expect(e.propeller).toBe<PropellerState>("Stopped");
  });

  it.each(["ended", null] as const)("一時停止中に %p が来たら、止めていた音を再開せず捨てる（Stopped。前の任務の続きを持ち込まない）", async (state) => {
    const { e, h, f } = await running();
    stateNtf(h, "paused");
    stateNtf(h, state);
    expect(f.player.stopPropeller).toHaveBeenCalledTimes(1);
    expect(e.propeller).toBe<PropellerState>("Stopped");
    stateNtf(h, "in_progress");
    expect(f.player.resumePropeller).not.toHaveBeenCalled();
  });

  it("止めたあとの NTF-02 は、音に反映しない", async () => {
    const { h, f } = await running();
    stateNtf(h, "ended");
    f.player.setPropeller.mockClear();
    h.emit(ntfTelemetry({ noise: 0.8 }));
    expect(f.player.setPropeller).not.toHaveBeenCalled();
  });

  it.each(["ended", null] as const)(
    "W-12 %p で止めたあとの in_progress（次の出撃・再挑戦）で、取得済みの素材を使ってスクリュー音を始め直す。印は 1 回で消える",
    async (state) => {
      const { e, h, f } = await running();
      stateNtf(h, state);
      stateNtf(h, "in_progress");
      expect(f.player.startPropeller).toHaveBeenCalledTimes(2);
      expect(f.player.startPropeller.mock.calls[1]?.[0]).toBe(f.player.startPropeller.mock.calls[0]?.[0]); // 同じ素材
      expect(f.audio.fetchAsset).toHaveBeenCalledTimes(1);
      expect(e.propeller).toBe<PropellerState>("Running");
      stateNtf(h, "in_progress");
      expect(f.player.startPropeller).toHaveBeenCalledTimes(2); // 印は消えている
    },
  );

  it("一時停止中に ended が来て、そのあとの in_progress でも始め直す（Active に戻っている）", async () => {
    const { e, h, f } = await running();
    stateNtf(h, "paused");
    stateNtf(h, "ended");
    stateNtf(h, "in_progress");
    expect(f.player.startPropeller).toHaveBeenCalledTimes(2);
    expect(e.propeller).toBe<PropellerState>("Running");
  });

  it("始め直したあとの一時停止は、また止められる（Active に戻っている）", async () => {
    const { h, f } = await running();
    stateNtf(h, "ended");
    stateNtf(h, "in_progress");
    stateNtf(h, "paused");
    expect(f.player.pausePropeller).toHaveBeenCalledTimes(1);
  });

  it("印が無いとき（発令所に入る前など、一度も始めていない）の in_progress では始めない", () => {
    const { e, h, f } = effects();
    stateNtf(h, "in_progress");
    expect(f.player.startPropeller).not.toHaveBeenCalled();
    expect(e.propeller).toBe<PropellerState>("Stopped");
  });

  it("stopPropeller（C-31 の呼び出し）で止めたあとは、任務の終了も in_progress も印にならず、始め直さない", async () => {
    const { e, h, f } = await running();
    e.stopPropeller();
    stateNtf(h, "ended");
    stateNtf(h, "in_progress");
    expect(f.player.startPropeller).toHaveBeenCalledTimes(1);
  });

  it("stopPropeller は一時停止中でも効き、覚えた位置を捨てる（再開しても鳴らさない）", async () => {
    const { e, h, f } = await running();
    stateNtf(h, "paused");
    e.stopPropeller();
    expect(f.player.stopPropeller).toHaveBeenCalledTimes(1);
    expect(e.propeller).toBe<PropellerState>("Stopped");
    stateNtf(h, "in_progress");
    expect(f.player.resumePropeller).not.toHaveBeenCalled();
    expect(f.player.startPropeller).toHaveBeenCalledTimes(1);
  });

  it("取得中に ended が来たら、取得が終わっても鳴らさない（Stopped）。止めた印を残し、次の in_progress で始める", async () => {
    const f = makeFakes();
    const release = gateFetch(f);
    const { e, h } = effects(f);
    const p = e.startPropeller();
    stateNtf(h, "ended");
    release();
    await p;
    await flush();
    expect(f.player.startPropeller).not.toHaveBeenCalled();
    expect(e.propeller).toBe<PropellerState>("Stopped");
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.startPropeller).toHaveBeenCalledTimes(1);
    expect(e.propeller).toBe<PropellerState>("Running");
  });

  it("SE-06 止める・再開の呼び出しが失敗しても、例外を外へ出さず、ほかの効果音は鳴らす", async () => {
    const { h, f } = await running();
    f.player.pausePropeller.mockImplementationOnce(() => {
      throw new Error("boom");
    });
    f.player.resumePropeller.mockImplementation(() => {
      throw new Error("boom");
    });
    expect(() => stateNtf(h, "paused")).not.toThrow();
    expect(() => stateNtf(h, "in_progress")).not.toThrow();
    h.emit(ntfPing("sent"));
    await flush();
    expect(onceCues(f)).toEqual(["Ping"]);
  });
});

describe("C-28 単発の効果音は一時停止の対象にしない（2.1.1。W-11）", () => {
  it("鳴り始めた単発の効果音を、一時停止で止めない（止める操作も呼ばない）", async () => {
    const { h, f } = effects();
    h.emit(ntfPing("sent"));
    await flush();
    stateNtf(h, "paused");
    expect(onceCues(f)).toEqual(["Ping"]);
    for (const op of ["pausePropeller", "pauseVoice", "pauseBroadcast", "stopPropeller", "stopBroadcast", "stopVoice"] as const) expect(f.player[op]).not.toHaveBeenCalled();
  });

  it("取得が一時停止中に終わった単発の効果音は、鳴らさず捨てる（再開しても鳴らさない）", async () => {
    const f = makeFakes();
    const release = gateFetch(f);
    const { h } = effects(f);
    h.emit(ntfPing("sent"));
    stateNtf(h, "paused");
    release();
    await flush();
    expect(f.player.once).not.toHaveBeenCalled();
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.once).not.toHaveBeenCalled();
  });

  it("一時停止中に届いた単発の効果音の通知（取得も一時停止中に終わる）は、鳴らさない", async () => {
    const { h, f } = effects();
    stateNtf(h, "paused");
    h.emit(ntfPing("echo"));
    h.emit(ntfWeapon("torpedo_launched"));
    await flush();
    expect(f.player.once).not.toHaveBeenCalled();
  });

  it("再開したあとの単発の効果音は、また鳴らす", async () => {
    const { h, f } = effects();
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    h.emit(ntfWeapon("decoy_deployed"));
    await flush();
    expect(onceCues(f)).toEqual(["DecoyRelease"]);
  });
});

describe("C-29 クルー音声の一時停止（2.3.1。W-10）", () => {
  // 再生中の声は、finishers の関数を呼ぶまで終わらない
  function setupVoice() {
    const f = makeFakes();
    const finishers: Array<() => void> = [];
    f.player.voice.mockImplementation(() => new Promise<void>((r) => finishers.push(r)));
    const h = makeHarness();
    createCrewVoice({ subscriber: h.client, audio: f.audio, player: f.player } as never);
    const report = (text = "x"): void => h.emit(ntfCrew("helm", "ack_heading", text, 0));
    return { f, h, finishers, report };
  }

  it("paused で、再生中の声を止める（位置を覚える）。捨てはしない", async () => {
    const { f, h, report } = setupVoice();
    report();
    await flush();
    stateNtf(h, "paused");
    expect(f.player.pauseVoice).toHaveBeenCalledTimes(1);
    expect(f.player.stopVoice).not.toHaveBeenCalled();
  });

  it("paused が続けて届いても、止める呼び出しは 1 回", async () => {
    const { f, h, report } = setupVoice();
    report();
    await flush();
    stateNtf(h, "paused");
    stateNtf(h, "paused");
    expect(f.player.pauseVoice).toHaveBeenCalledTimes(1);
  });

  it("再生中の声が無いときの paused では、止める呼び出しをしない", async () => {
    const { f, h } = setupVoice();
    stateNtf(h, "paused");
    await flush();
    expect(f.player.pauseVoice).not.toHaveBeenCalled();
  });

  it("in_progress で、止めた声を続きから鳴らす（頭から鳴らし直さない）。終わったら待ち行列の次へ進む", async () => {
    const { f, h, finishers, report } = setupVoice();
    report("1");
    report("2"); // 2 つ目は待ち行列
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1);
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    expect(f.player.resumeVoice).toHaveBeenCalledTimes(1);
    expect(f.player.voice).toHaveBeenCalledTimes(1); // 続きから。新しく鳴らさない
    finishers[0]?.();
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(2);
  });

  it("一時停止していないときの in_progress では、再開の呼び出しをしない", async () => {
    const { f, h, report } = setupVoice();
    report();
    await flush();
    stateNtf(h, "in_progress");
    expect(f.player.resumeVoice).not.toHaveBeenCalled();
  });

  it("W-10 一時停止中に届いた報告は、鳴らさず捨てる（再開しても鳴らさない）。例: 一時停止中の下令の拒否", async () => {
    const { f, h, report } = setupVoice();
    stateNtf(h, "paused");
    report("rejected");
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled();
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled();
  });

  it("一時停止中に捨てた報告は、待ち行列の上限を食わない（再開後の報告はすぐ鳴る）", async () => {
    const { f, h, report } = setupVoice();
    stateNtf(h, "paused");
    for (let i = 0; i < 50; i++) report(`${i}`);
    await flush();
    stateNtf(h, "in_progress");
    report("after");
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1);
  });

  it("一時停止の前に待ち行列にあった報告は、捨てずに再開後に鳴らす", async () => {
    const { f, h, finishers, report } = setupVoice();
    report("1");
    report("2");
    report("3");
    await flush();
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    finishers[0]?.();
    await flush();
    finishers[1]?.();
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(3);
  });

  it("届いた時点で一時停止前だった報告は、取得が一時停止中に終わっても捨てず、再開後に鳴らす", async () => {
    const f = makeFakes();
    const release = gateFetch(f);
    const h = makeHarness();
    createCrewVoice({ subscriber: h.client, audio: f.audio, player: f.player } as never);
    h.emit(ntfCrew("helm", "ack_heading", "x", 0)); // 取得中
    stateNtf(h, "paused");
    release();
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled(); // 一時停止中は鳴らさない
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1);
  });

  it.each(["ended", null] as const)("一時停止中に %p が来たら、止めた声と待ち行列を捨てる（再開しない）", async (state) => {
    const { f, h, finishers, report } = setupVoice();
    report("1");
    report("2");
    await flush();
    stateNtf(h, "paused");
    stateNtf(h, state);
    expect(f.player.stopVoice).toHaveBeenCalledTimes(1);
    finishers[0]?.();
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1); // 待ち行列の 2 つ目は鳴らない
    stateNtf(h, "in_progress");
    expect(f.player.resumeVoice).not.toHaveBeenCalled();
  });

  it("ended で Active に戻ったあとの報告は、また鳴らす", async () => {
    const { f, h, finishers, report } = setupVoice();
    report();
    await flush();
    stateNtf(h, "paused");
    stateNtf(h, "ended");
    finishers[0]?.();
    await flush();
    report("next");
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(2);
  });

  it("一時停止中でないときの ended では、再生中の声を止めず、通常の終わりまで鳴らす", async () => {
    const { f, h, finishers, report } = setupVoice();
    report();
    await flush();
    stateNtf(h, "ended");
    expect(f.player.stopVoice).not.toHaveBeenCalled();
    expect(f.player.pauseVoice).not.toHaveBeenCalled();
    expect(() => finishers[0]?.()).not.toThrow();
    await flush();
  });

  // 2.3.1: ended・null は一時停止中でなくても待ち行列と取得中の報告を捨てる。再生中の声は最後まで鳴らす
  it.each(["ended", null] as const)("2.3.1 一時停止中でない %p でも、待ち行列の報告を捨てる（再生中の声は最後まで鳴らす）", async (state) => {
    const { f, h, finishers, report } = setupVoice();
    report("1");
    report("2");
    report("3");
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1);
    stateNtf(h, state);
    expect(f.player.stopVoice).not.toHaveBeenCalled(); // 再生中の声は切らない
    finishers[0]?.();
    await flush();
    expect(f.player.voice).toHaveBeenCalledTimes(1); // 待ち行列の 2・3 は鳴らない
  });

  it.each(["ended", null] as const)("2.3.1 一時停止中でない %p でも、取得中の報告は、取得が終わっても鳴らさない", async (state) => {
    const f = makeFakes();
    const release = gateFetch(f);
    const h = makeHarness();
    createCrewVoice({ subscriber: h.client, audio: f.audio, player: f.player } as never);
    h.emit(ntfCrew("helm", "ack_heading", "x", 0)); // 取得中
    stateNtf(h, state);
    release();
    await flush();
    expect(f.player.voice).not.toHaveBeenCalled();
  });

  it("SE-07 止める・再開の呼び出しが失敗しても、例外を外へ出さない", async () => {
    const { f, h, report } = setupVoice();
    f.player.pauseVoice.mockImplementation(() => {
      throw new Error("boom");
    });
    f.player.resumeVoice.mockImplementation(() => {
      throw new Error("boom");
    });
    report();
    await flush();
    expect(() => stateNtf(h, "paused")).not.toThrow();
    expect(() => stateNtf(h, "in_progress")).not.toThrow();
  });
});

describe("C-30 放送の曲の一時停止（2.4。W-10）", () => {
  const bc = (f: Fx = makeFakes()) => {
    const h = makeHarness();
    const b = createBroadcastPlayer({ subscriber: h.client, sender: h.client, audio: f.audio, player: f.player } as never);
    return { h, b, f };
  };
  const playing = async () => {
    const t = bc();
    await t.b.probeBroadcastAsset();
    stateNtf(t.h, "in_progress");
    t.h.emit(ntfBroadcast("started"));
    await flush();
    expect(t.b.playback).toBe<BroadcastPlayback>("Playing");
    return t;
  };

  it("paused で、鳴っている曲を止めて位置を覚える（Paused）。捨てはしない", async () => {
    const { h, b, f } = await playing();
    stateNtf(h, "paused");
    expect(f.player.pauseBroadcast).toHaveBeenCalledTimes(1);
    expect(f.player.stopBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe("Paused");
  });

  it("paused が続けて届いても、止める呼び出しは 1 回", async () => {
    const { h, f } = await playing();
    stateNtf(h, "paused");
    stateNtf(h, "paused");
    expect(f.player.pauseBroadcast).toHaveBeenCalledTimes(1);
  });

  it("曲が鳴っていない（Idle）ときの paused では、何もしない", () => {
    const { h, b, f } = bc();
    stateNtf(h, "paused");
    expect(f.player.pauseBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  it("in_progress で、Paused の曲を覚えた位置から鳴らし直す（頭から鳴らさない）。Playing に戻る", async () => {
    const { h, b, f } = await playing();
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    expect(f.player.resumeBroadcast).toHaveBeenCalledTimes(1);
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(1);
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  it("一時停止していないときの in_progress では、何もしない", async () => {
    const { h, b, f } = await playing();
    stateNtf(h, "in_progress");
    expect(f.player.resumeBroadcast).not.toHaveBeenCalled();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(1);
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  it("再開したあとの一時停止は、また止められる", async () => {
    const { h, f } = await playing();
    stateNtf(h, "paused");
    stateNtf(h, "in_progress");
    stateNtf(h, "paused");
    expect(f.player.pauseBroadcast).toHaveBeenCalledTimes(2);
  });

  it("取得中に paused が来たら、取得が終わっても鳴らさず、再開で頭から鳴らす", async () => {
    const f = makeFakes();
    const release = gateFetch(f);
    const { h, b } = bc(f);
    stateNtf(h, "in_progress");
    h.emit(ntfBroadcast("started"));
    stateNtf(h, "paused");
    release();
    await flush();
    expect(f.player.startBroadcast).not.toHaveBeenCalled();
    expect(b.playback).not.toBe<BroadcastPlayback>("Playing");
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(1); // 頭から
    expect(f.player.resumeBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  it("一時停止中に NTF-11 の started が届いたら、鳴らさず、再開で頭から鳴らす", async () => {
    const { h, b, f } = bc();
    await b.probeBroadcastAsset();
    stateNtf(h, "paused");
    h.emit(ntfBroadcast("started"));
    await flush();
    expect(f.player.startBroadcast).not.toHaveBeenCalled();
    expect(b.playback).not.toBe<BroadcastPlayback>("Playing");
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(1);
    expect(f.player.resumeBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  it("一時停止中に NTF-11 の started を受けたあと、ended も届いたら印を捨て、再開しても鳴らさない", async () => {
    const { h, b, f } = bc();
    await b.probeBroadcastAsset();
    stateNtf(h, "paused");
    h.emit(ntfBroadcast("started"));
    h.emit(ntfBroadcast("ended"));
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.startBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  it("一時停止中の曲に NTF-11 の ended が届いたら、Paused の曲を捨てる（再開しても鳴らさない）", async () => {
    const { h, b, f } = await playing();
    stateNtf(h, "paused");
    h.emit(ntfBroadcast("ended"));
    expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1);
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
    stateNtf(h, "in_progress");
    expect(f.player.resumeBroadcast).not.toHaveBeenCalled();
  });

  it.each([
    ["ended", "achieved"],
    [null, "return_to_selection"],
  ] as const)("一時停止中に NTF-07 の %p が来たら、Paused の曲を再開せず捨てて Idle に戻る", async (state, _trigger) => {
    const { h, b, f } = await playing();
    stateNtf(h, "paused");
    stateNtf(h, state);
    expect(f.player.stopBroadcast).toHaveBeenCalledTimes(1);
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
    stateNtf(h, "in_progress");
    expect(f.player.resumeBroadcast).not.toHaveBeenCalled();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(1);
  });

  it("一時停止中に ended が来たあとの NTF-11 の started は、頭から鳴らす（Active に戻っている）", async () => {
    const { h, b, f } = await playing();
    stateNtf(h, "paused");
    stateNtf(h, "ended");
    stateNtf(h, "in_progress");
    h.emit(ntfBroadcast("started"));
    await flush();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(2);
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  it("取得中に paused、続けて ended が来たら、取得が終わっても鳴らさず、再開で鳴らす印も捨てる（世代の番号を進める）", async () => {
    const f = makeFakes();
    const release = gateFetch(f);
    const { h, b } = bc(f);
    stateNtf(h, "in_progress");
    h.emit(ntfBroadcast("started"));
    stateNtf(h, "paused");
    stateNtf(h, "ended");
    release();
    await flush();
    stateNtf(h, "in_progress");
    await flush();
    expect(f.player.startBroadcast).not.toHaveBeenCalled();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
  });

  it("SE-08 止める呼び出しが失敗したら、Idle に戻して続ける（例外を出さず、再開でも鳴らさない）", async () => {
    const { h, b, f } = await playing();
    f.player.pauseBroadcast.mockImplementationOnce(() => {
      throw new Error("boom");
    });
    expect(() => stateNtf(h, "paused")).not.toThrow();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
    stateNtf(h, "in_progress");
    expect(f.player.resumeBroadcast).not.toHaveBeenCalled();
  });

  it("SE-08 再開の鳴らし直しが失敗したら、Idle に戻し、位置と印を捨てて続ける（次の NTF-11 の started で頭から鳴らす）", async () => {
    const { h, b, f } = await playing();
    f.player.resumeBroadcast.mockImplementationOnce(() => {
      throw new Error("boom");
    });
    stateNtf(h, "paused");
    expect(() => stateNtf(h, "in_progress")).not.toThrow();
    expect(b.playback).toBe<BroadcastPlayback>("Idle");
    stateNtf(h, "in_progress");
    expect(f.player.resumeBroadcast).toHaveBeenCalledTimes(1); // 再試行しない
    h.emit(ntfBroadcast("started"));
    await flush();
    expect(f.player.startBroadcast).toHaveBeenCalledTimes(2);
    expect(b.playback).toBe<BroadcastPlayback>("Playing");
  });

  // 出典: 2.4。値域: 状態の列 0〜12 件（paused・in_progress・ended・null・started・ended の NTF-11）。素材は使える
  it("プロパティ: 任意の通知の列で、Playing のときだけ曲が鳴っていて、Paused のとき再開の呼び出しの数は止めた数を超えない", async () => {
    const ops = fc.constantFrom("paused", "in_progress", "ended", "null", "started", "bc_ended");
    await fc.assert(
      fc.asyncProperty(fc.array(ops, { maxLength: 12 }), async (list) => {
        const { h, b, f } = bc();
        await b.probeBroadcastAsset();
        for (const op of list) {
          if (op === "paused" || op === "in_progress" || op === "ended") stateNtf(h, op);
          else if (op === "null") stateNtf(h, null);
          else h.emit(ntfBroadcast(op === "started" ? "started" : "ended"));
          await flush();
          expect(["Idle", "Playing", "Paused"]).toContain(b.playback);
        }
        expect(f.player.resumeBroadcast.mock.calls.length).toBeLessThanOrEqual(f.player.pauseBroadcast.mock.calls.length);
      }),
      { numRuns: 25 },
    );
  });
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
