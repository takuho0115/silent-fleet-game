// @vitest-environment jsdom
// C-31 起動シェルのテスト。起動の手順・描画の方式の選択・障害の転送・音の開始の配線。
// 出典: docs/detailed-design/web-shell.md 2.3（C-31）、2.3.1 の起動の手順、2.3.2 の作る順と購読の確認、2.3.3 の描画の方式、2.3.4 の障害の転送、2.3.5 の音の開始、3.1、4.2、4.3。
// 関連 AC: AC-001・AC-002・AC-003・AC-005・AC-008・AC-099・AC-100（FR-001・FR-002・FR-031）。
// 計測イベント（EV-10）は定義だけで、コードに記録の関数を置かない（U-15、確定）ので、記録そのものはテストしない。
//
// 外部の依存（navigator.gpu・コアの読み込み・DOM・各コンポーネント）はすべて引数で差し替える（インターフェイスだけを偽物にする）。
// 実装が足す公開物（このテストが仕様。名前は設計に無く、設計の曖昧さとして返却に挙げる）:
//   web/main.bootstrap.ts:
//     startShell(deps: ShellDeps): Promise<void>        例外を投げない
//     mapAudioFailure(f: AudioFailure): FaultKind        soundfont_unavailable・midi_unavailable・config_unavailable → "bgm_fallback"、start_failed → "audio_start_failed"
//     ShellDeps = {
//       canvas: HTMLCanvasElement | null; hasHudContainers(): boolean; createProbeCanvas(): HTMLCanvasElement
//       gpu: { requestAdapter(): Promise<unknown> } | undefined; adapterTimeoutMs: number（2000）
//       client: C-20 のクライアント; createComponents(client): void（手順 2。購読はコンポーネントが自分で行う）; attachOnEvent(receive: (json: string) => void): void
//       loadCore(backend: RenderBackend): Promise<{ start(): void; sendCommand(json: string): void }>
//       screen: { onEnter(l: () => void): void; recordAudioStart(o: AudioOutcome): void }
//       engine: { start(): Promise<AudioOutcome>; onFailure(l: (f: AudioFailure) => void): () => void }
//       effects: { startPropeller(): Promise<unknown> }; broadcast: { probeBroadcastAsset(): Promise<void> }
//       notifyFault(kind: FaultKind): void; reportDev(entry: Record<string, unknown>): void
//     }
//   制御フロー用の例外の見分け方: winit が投げる文言（"control flow" を含む。プロトタイプの web/main.ts と同じ）。

import { describe, it, expect, vi, afterEach } from "vitest";
import fc from "fast-check";
import { mapAudioFailure, startShell } from "../main.bootstrap";
import type { AudioFailure, AudioOutcome, FaultKind, RenderBackend } from "../logic/types";
import { makeHarness, ntfReady } from "../testing/bridge";
import type { Notification } from "../logic/events";

const CONTROL_FLOW = "Using exceptions for control flow, don't mind me. This isn't actually an error!";

type Adapter = "ok" | "null" | "reject" | "throw" | "hang";

interface Env {
  hasCanvas: boolean;
  hasHud: boolean;
  gpu: boolean;
  adapter: Adapter;
  webgl2: boolean;
  coreLoadFails: boolean;
  coreStartError: "none" | "control_flow" | "other";
  componentsThrow: boolean;
}

function makeDeps(over: Partial<Env> = {}) {
  const env: Env = { hasCanvas: true, hasHud: true, gpu: true, adapter: "ok", webgl2: true, coreLoadFails: false, coreStartError: "none", componentsThrow: false, ...over };
  const calls: string[] = [];
  const faults: FaultKind[] = [];
  const dev: Array<Record<string, unknown>> = [];
  const harness = makeHarness({ attachCore: "absent" });
  const sendCommand = vi.fn<(json: string) => void>();

  const bevyCanvas = document.createElement("canvas");
  const bevyGetContext = vi.spyOn(bevyCanvas, "getContext");
  const probeCanvas = document.createElement("canvas");
  const probeGetContext = vi.spyOn(probeCanvas, "getContext").mockImplementation(((type: string) => (type === "webgl2" && env.webgl2 ? {} : null)) as never);

  let receive: ((json: string) => void) | null = null;
  let onEnterListener: (() => void) | null = null;
  let failureListener: ((f: AudioFailure) => void) | null = null;

  const adapterCalls = vi.fn();
  const gpu = env.gpu
    ? {
        requestAdapter: () => {
          adapterCalls();
          if (env.adapter === "throw") throw new Error("sync");
          if (env.adapter === "reject") return Promise.reject(new Error("no"));
          if (env.adapter === "null") return Promise.resolve(null);
          if (env.adapter === "hang") return new Promise(() => {});
          return Promise.resolve({});
        },
      }
    : undefined;

  const loadCore = vi.fn(async (backend: RenderBackend) => {
    calls.push(`loadCore:${backend}`);
    if (env.coreLoadFails) throw new Error("network https://cdn.example/secret.wasm");
    return {
      start: () => {
        calls.push("start");
        if (env.coreStartError === "control_flow") throw new Error(CONTROL_FLOW);
        if (env.coreStartError === "other") throw new Error("boom /home/user/secret.rs");
      },
      sendCommand: (json: string) => {
        calls.push("sendCommand");
        sendCommand(json);
      },
    };
  });

  const engine = {
    start: vi.fn(async (): Promise<AudioOutcome> => {
      calls.push("engine.start");
      return "orchestra";
    }),
    onFailure: vi.fn((l: (f: AudioFailure) => void) => {
      failureListener = l;
      return () => {};
    }),
  };
  const screen = {
    onEnter: vi.fn((l: () => void) => {
      onEnterListener = l;
    }),
    recordAudioStart: vi.fn(),
  };
  const effects = { startPropeller: vi.fn(async () => (calls.push("startPropeller"), "Started")) };
  const broadcast = { probeBroadcastAsset: vi.fn(async () => void calls.push("probeBroadcastAsset")) };

  const deps = {
    canvas: env.hasCanvas ? bevyCanvas : null,
    hasHudContainers: () => env.hasHud,
    createProbeCanvas: () => probeCanvas,
    gpu,
    adapterTimeoutMs: 2000,
    client: harness.client,
    createComponents: vi.fn(() => {
      calls.push("createComponents");
      if (env.componentsThrow) throw new Error("component");
    }),
    attachOnEvent: vi.fn((fn: (json: string) => void) => {
      calls.push("attachOnEvent");
      receive = fn;
    }),
    loadCore,
    screen,
    engine,
    effects,
    broadcast,
    notifyFault: vi.fn((f: FaultKind) => {
      faults.push(f);
    }),
    reportDev: vi.fn((e: Record<string, unknown>) => {
      dev.push(e);
    }),
  };
  return {
    deps,
    env,
    calls,
    faults,
    dev,
    harness,
    sendCommand,
    adapterCalls,
    bevyGetContext,
    probeGetContext,
    engine,
    screen,
    effects,
    broadcast,
    getReceive: () => receive,
    enter: () => onEnterListener?.(),
    audioFailure: (f: AudioFailure) => failureListener?.(f),
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("起動の手順（2.3.1）: 順序は変えない", () => {
  it("手順 2 → 3 → 6 → 7 → 8 の順に行う（コンポーネント作成 → onEvent の取り付け → コア読み込み → 受け口 → 起動）", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    const [create, attach, load, start] = ["createComponents", "attachOnEvent", "loadCore:webgpu", "start"].map((c) => t.calls.indexOf(c));
    expect(create).toBeGreaterThanOrEqual(0);
    expect(create).toBeLessThan(attach ?? -1);
    expect(attach).toBeLessThan(load ?? -1);
    expect(load).toBeLessThan(start ?? -1);
  });

  it("手順 3 の onEvent の取り付けは、コアの読み込みより前（コアが起動の途中で NTF-01 を出しても取りこぼさない）", async () => {
    const t = makeDeps();
    t.deps.loadCore.mockImplementationOnce(async () => {
      // 読み込みの最中にコアが NTF-01 を出したと見立てる
      t.getReceive()?.(JSON.stringify(ntfReady() satisfies Notification));
      return { start: () => {}, sendCommand: () => {} };
    });
    await startShell(t.deps as never);
    expect(t.harness.client.getDefinitions()).not.toBeNull();
  });

  it("onEvent に取り付ける関数は C-20 の receive で、通知を受けて定義を保持する", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.getReceive()?.(JSON.stringify(ntfReady()));
    expect(t.harness.client.getDefinitions()?.areas.length).toBeGreaterThan(0);
  });

  it("手順 7: 読み込みが終わった時点で受け口を渡し、start より前に下令が届く（起動中の下令を「コアが無い」にしない）", async () => {
    const t = makeDeps();
    t.deps.loadCore.mockImplementationOnce(async () => ({
      start: () => {
        t.calls.push("start");
        t.calls.push(`send:${t.harness.client.send({ kind: "ping" }).status}`);
      },
      sendCommand: t.sendCommand,
    }));
    await startShell(t.deps as never);
    expect(t.calls).toContain("send:sent");
    expect(t.sendCommand).toHaveBeenCalledTimes(1);
  });

  it("受け口を渡す前の送信は「送れなかった（コアが無い）」で、起動前の下令を後から送り直さない", async () => {
    const t = makeDeps();
    expect(t.harness.client.send({ kind: "ping" })).toEqual({ status: "failed", reason: "no_core" });
    await startShell(t.deps as never);
    expect(t.sendCommand).not.toHaveBeenCalled();
  });

  it("AC-001 手順 1 で入れ物（#bevy-canvas と HUD の入れ物）が揃っていれば、障害を通知せずに起動する", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    expect(t.faults).toEqual([]);
    expect(t.calls).toContain("start");
  });

  it("手順 1: #bevy-canvas が無ければ engine_start_failed（SE-02）とし、コアを読み込まない", async () => {
    const t = makeDeps({ hasCanvas: false });
    await startShell(t.deps as never);
    expect(t.faults).toEqual(["engine_start_failed"]);
    expect(t.deps.loadCore).not.toHaveBeenCalled();
  });

  it("手順 1: HUD の入れ物が無いときは、表示できないので開発者向けの記録だけで、障害の表示は渡さず、例外も投げない", async () => {
    const t = makeDeps({ hasHud: false });
    await expect(startShell(t.deps as never)).resolves.toBeUndefined();
    expect(t.faults).toEqual([]);
    expect(t.dev.length).toBeGreaterThan(0);
  });

  it("手順 2: コンポーネントの作成が例外を投げたら engine_start_failed とし、コアを読み込まない", async () => {
    const t = makeDeps({ componentsThrow: true });
    await expect(startShell(t.deps as never)).resolves.toBeUndefined();
    expect(t.faults).toEqual(["engine_start_failed"]);
    expect(t.deps.loadCore).not.toHaveBeenCalled();
  });

  it("AC-002 SE-01 コアを読み込めなければ core_load_failed を C-23 へ渡す（例外は投げない。受け口は渡さず、start もしない）", async () => {
    const t = makeDeps({ coreLoadFails: true });
    await expect(startShell(t.deps as never)).resolves.toBeUndefined();
    expect(t.faults).toEqual(["core_load_failed"]);
    expect(t.calls).not.toContain("start");
    expect(t.harness.client.send({ kind: "ping" })).toEqual({ status: "failed", reason: "no_core" });
  });

  it("AC-003 SE-02 start が通常の例外を出したら engine_start_failed", async () => {
    const t = makeDeps({ coreStartError: "other" });
    await startShell(t.deps as never);
    expect(t.faults).toEqual(["engine_start_failed"]);
  });

  it("制御フロー用の例外（winit のイベントループ）は障害にしない", async () => {
    const t = makeDeps({ coreStartError: "control_flow" });
    await startShell(t.deps as never);
    expect(t.faults).toEqual([]);
  });

  it("TOBE-18 起動の失敗では再試行せず、読み込みは 1 回だけ", async () => {
    const t = makeDeps({ coreLoadFails: true });
    await startShell(t.deps as never);
    expect(t.deps.loadCore).toHaveBeenCalledTimes(1);
  });

  it("AC-002 失敗しても HUD と導入画面は続ける（購読・onEnter の配線は失敗の後も残る）", async () => {
    const t = makeDeps({ coreLoadFails: true });
    await startShell(t.deps as never);
    expect(t.screen.onEnter).toHaveBeenCalledTimes(1);
  });
});

describe("購読の数の確認（2.3.2 の手順 4）", () => {
  // 2.1.2 の表の購読者の数（C-20 が自分で持つ ready を除く）
  const EXPECTED: Record<string, number> = {
    ready: 3,
    telemetry: 4,
    mode: 3,
    crew: 2,
    ping: 2,
    tactical: 1,
    mission_state: 9, // web-shell 2.3.2: C-21・C-22・C-23・C-24・C-25・C-27・C-28・C-29・C-30
    mission_result: 1,
    situation: 1,
    weapon_event: 1,
    broadcast: 1,
  };
  const subscribeCounts = (t: ReturnType<typeof makeDeps>, counts: Record<string, number>): void => {
    t.deps.createComponents.mockImplementation(() => {
      t.calls.push("createComponents");
      for (const [type, n] of Object.entries(counts)) for (let i = 0; i < n; i++) t.harness.client.subscribe(type as never, () => {});
    });
  };

  it("購読の数が 2.1.2 の表と同じなら、開発者向けの記録に何も出さない", async () => {
    const t = makeDeps();
    subscribeCounts(t, EXPECTED);
    await startShell(t.deps as never);
    expect(JSON.stringify(t.dev)).not.toContain("subscri");
  });

  it("購読が足りない種類があるときは、その種類の名前を開発者向けの記録に出す（画面には出さない）", async () => {
    const t = makeDeps();
    subscribeCounts(t, { ...EXPECTED, tactical: 0 });
    await startShell(t.deps as never);
    expect(JSON.stringify(t.dev)).toContain("tactical");
    expect(t.faults).toEqual([]);
  });

  it("購読の確認は、起動を止めない（コアは読み込まれる）", async () => {
    const t = makeDeps();
    subscribeCounts(t, {});
    await startShell(t.deps as never);
    expect(t.calls).toContain("start");
  });
});

describe("描画の方式の選択（2.3.3。AC-099・AC-100）", () => {
  // navigator.gpu が無い（アダプタを求めない）2 通りと、あるときのアダプタ 5 通り × WebGL2 の有無 2 通り、全 12 通りを確かめる
  type Row = readonly [gpu: boolean, adapter: Adapter, webgl2: boolean, expected: RenderBackend | "engine_start_failed"];
  const rows: readonly Row[] = [
    [false, "ok", true, "webgl2"],
    [false, "ok", false, "engine_start_failed"],
    [true, "ok", true, "webgpu"],
    [true, "ok", false, "webgpu"],
    [true, "null", true, "webgl2"],
    [true, "null", false, "engine_start_failed"],
    [true, "reject", true, "webgl2"],
    [true, "reject", false, "engine_start_failed"],
    [true, "throw", true, "webgl2"],
    [true, "throw", false, "engine_start_failed"],
    [true, "hang", true, "webgl2"],
    [true, "hang", false, "engine_start_failed"],
  ];

  it.each(rows)("AC-099 AC-100 gpu=%s adapter=%s webgl2=%s → %s", async (gpu, adapter, webgl2, expected) => {
    vi.useFakeTimers();
    const t = makeDeps({ gpu, adapter, webgl2 });
    const done = startShell(t.deps as never);
    await vi.advanceTimersByTimeAsync(2500);
    await done;
    if (expected === "engine_start_failed") {
      expect(t.faults).toEqual(["engine_start_failed"]); // SE-02。コアを読み込まない
      expect(t.deps.loadCore).not.toHaveBeenCalled();
    } else {
      expect(t.deps.loadCore).toHaveBeenCalledTimes(1);
      expect(t.deps.loadCore).toHaveBeenCalledWith(expected);
      expect(t.faults).toEqual([]);
    }
  });

  it("「WebGPU が使える」の定義はアダプタが得られること: navigator.gpu があるだけでは使わない", async () => {
    const t = makeDeps({ gpu: true, adapter: "null" });
    await startShell(t.deps as never);
    expect(t.calls).not.toContain("loadCore:webgpu");
  });

  it("navigator.gpu が無いときは、アダプタを求めない", async () => {
    const t = makeDeps({ gpu: false });
    await startShell(t.deps as never);
    expect(t.adapterCalls).not.toHaveBeenCalled();
  });

  it("U-WS-07 アダプタの待ち時間は 2 秒: 1999 ミリ秒で解決すれば WebGPU、解決しなければ 2000 ミリ秒で WebGL2", async () => {
    vi.useFakeTimers();
    const t = makeDeps({ adapter: "hang" });
    let resolveAdapter: (v: unknown) => void = () => {};
    (t.deps as { gpu: unknown }).gpu = { requestAdapter: () => new Promise((r) => (resolveAdapter = r)) };
    const done = startShell(t.deps as never);
    await vi.advanceTimersByTimeAsync(1999);
    expect(t.deps.loadCore).not.toHaveBeenCalled(); // まだ待っている
    resolveAdapter({});
    await done;
    expect(t.deps.loadCore).toHaveBeenCalledWith("webgpu");

    const u = makeDeps({ adapter: "hang" });
    let late: (v: unknown) => void = () => {};
    (u.deps as { gpu: unknown }).gpu = { requestAdapter: () => new Promise((r) => (late = r)) };
    const doneU = startShell(u.deps as never);
    await vi.advanceTimersByTimeAsync(2000);
    late({}); // 期限のあとに解決しても使わない
    await doneU;
    expect(u.deps.loadCore).toHaveBeenCalledWith("webgl2");
  });

  it("3 の検査は Bevy の描画用キャンバスでは行わず、別のキャンバスで webgl2 を調べる", async () => {
    const t = makeDeps({ gpu: false });
    await startShell(t.deps as never);
    expect(t.bevyGetContext).not.toHaveBeenCalled();
    expect(t.probeGetContext).toHaveBeenCalledWith("webgl2");
  });

  it("WebGPU を選んだときは、WebGL2 の検査をしない", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    expect(t.probeGetContext).not.toHaveBeenCalled();
  });

  it("U-WS-08 アダプタは得たが start でデバイス取得に失敗しても、WebGL2 へ切り替えない（再読み込みしない）", async () => {
    const t = makeDeps({ coreStartError: "other" });
    await startShell(t.deps as never);
    expect(t.deps.loadCore).toHaveBeenCalledTimes(1);
    expect(t.deps.loadCore).toHaveBeenCalledWith("webgpu");
    expect(t.faults).toEqual(["engine_start_failed"]);
  });
});

describe("障害の転送（2.3.4、4.3）", () => {
  it("GL-012 種別だけを渡し、例外の文言・URL・パスを含めない（画面にも、開発者向けの記録にも）", async () => {
    const t = makeDeps({ coreLoadFails: true });
    await startShell(t.deps as never);
    const everything = JSON.stringify([t.faults, t.dev]);
    expect(everything).not.toContain("network");
    expect(everything).not.toContain("cdn.example");
    expect(everything).not.toContain("secret.wasm");
    expect(everything).toContain("core_load_failed"); // 種別の名前は出す
  });

  it("start の例外の文言（パスを含む）も、開発者向けの記録に出さない", async () => {
    const t = makeDeps({ coreStartError: "other" });
    await startShell(t.deps as never);
    expect(JSON.stringify(t.dev)).not.toContain("/home/user");
    expect(JSON.stringify(t.dev)).not.toContain("boom");
  });

  it("4.3 通知の本文（JSON の全体）や userAgent を開発者向けの記録に出さない", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.getReceive()?.(JSON.stringify(ntfReady()));
    expect(JSON.stringify(t.dev)).not.toContain("tokyo");
    expect(JSON.stringify(t.dev)).not.toContain(navigator.userAgent);
  });

  it.each<readonly [AudioFailure, FaultKind]>([
    ["soundfont_unavailable", "bgm_fallback"],
    ["midi_unavailable", "bgm_fallback"],
    ["config_unavailable", "bgm_fallback"],
    ["start_failed", "audio_start_failed"],
  ])("C-26 の障害 %s は FaultKind %s に写す", (from, expected) => {
    expect(mapAudioFailure(from)).toBe(expected);
  });

  it.each<readonly [AudioFailure, FaultKind]>([
    ["start_failed", "audio_start_failed"],
    ["soundfont_unavailable", "bgm_fallback"],
  ])("C-26 の障害の通知 %s を C-23 の障害の表示 %s へ転送する（SE-03・SE-04）", async (from, expected) => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.audioFailure(from);
    expect(t.faults).toContain(expected);
  });

  it("audio_start_failed は起動の失敗（core_load_failed・engine_start_failed）ではない（記録の種別を分ける）", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.audioFailure("start_failed");
    expect(t.faults).toEqual(["audio_start_failed"]);
  });

  // 出典: 2.3.4 の表。値域: C-26 の障害 4 値の任意の列。写しは全域で定義され、種別以外を渡さない
  it("プロパティ: 任意の障害の列を転送しても、渡すのは FaultKind の 4 値だけ", async () => {
    const kinds: readonly FaultKind[] = ["core_load_failed", "engine_start_failed", "audio_start_failed", "bgm_fallback"];
    await fc.assert(
      fc.asyncProperty(fc.array(fc.constantFrom<AudioFailure>("start_failed", "soundfont_unavailable", "midi_unavailable", "config_unavailable"), { maxLength: 12 }), async (list) => {
        const t = makeDeps();
        await startShell(t.deps as never);
        for (const f of list) t.audioFailure(f);
        expect(t.faults.every((f) => kinds.includes(f))).toBe(true);
        expect(t.faults).toHaveLength(list.length);
      }),
      { numRuns: 20 },
    );
  });
});

describe("音の開始・素材の可否の配線（2.3.5。AC-005・AC-008）", () => {
  it("AC-005 「発令所に入る」の購読（onEnter）の中で、C-26 の start を同期的に呼ぶ（await や setTimeout をはさまない）", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    expect(t.engine.start).not.toHaveBeenCalled(); // 押される前は呼ばない（AC-004）
    t.enter();
    expect(t.engine.start).toHaveBeenCalledTimes(1);
  });

  it("開始の結果を C-21 の recordAudioStart へ渡す", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.engine.start.mockResolvedValueOnce("fallback");
    t.enter();
    await new Promise((r) => setTimeout(r, 0));
    expect(t.screen.recordAudioStart).toHaveBeenCalledWith("fallback");
  });

  it("スクリュー音の開始は、C-26 の音の開始が済んだあと（AC-005）", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.enter();
    await new Promise((r) => setTimeout(r, 0));
    expect(t.calls.indexOf("engine.start")).toBeGreaterThanOrEqual(0);
    expect(t.calls.indexOf("startPropeller")).toBeGreaterThan(t.calls.indexOf("engine.start"));
  });

  it("AC-008 音の開始が silent でも、導入画面を閉じる処理や任務の進行に影響しない（例外を投げない）", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.engine.start.mockResolvedValueOnce("silent");
    expect(() => t.enter()).not.toThrow();
    await new Promise((r) => setTimeout(r, 0));
    expect(t.screen.recordAudioStart).toHaveBeenCalledWith("silent");
  });

  it("AC-008 音の開始が reject しても、例外を外へ出さない", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.engine.start.mockRejectedValueOnce(new Error("boom"));
    expect(() => t.enter()).not.toThrow();
    await new Promise((r) => setTimeout(r, 0));
  });

  it("放送の素材の可否の確認（probeBroadcastAsset）は、コアの起動の後に 1 回だけ呼ぶ", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    expect(t.broadcast.probeBroadcastAsset).toHaveBeenCalledTimes(1);
    expect(t.calls.indexOf("probeBroadcastAsset")).toBeGreaterThan(t.calls.indexOf("start"));
  });

  it("コアを読み込めなかったときは、素材の可否の確認を送らない（送り先が無い）", async () => {
    const t = makeDeps({ coreLoadFails: true });
    await startShell(t.deps as never);
    expect(t.broadcast.probeBroadcastAsset).not.toHaveBeenCalled();
  });
});

describe("保存しない（3.3、RL-10）", () => {
  it("起動しても localStorage・sessionStorage・Cookie に何も書かない", async () => {
    const t = makeDeps();
    await startShell(t.deps as never);
    t.enter();
    expect(window.localStorage.length).toBe(0);
    expect(window.sessionStorage.length).toBe(0);
    expect(document.cookie).toBe("");
  });
});
