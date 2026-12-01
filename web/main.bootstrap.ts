// C-31 起動シェル。起動の手順・描画の方式の選択・障害の転送・音の開始の配線（web-shell 2.3）。
// 外部の依存（navigator.gpu・コアの読み込み・DOM・各コンポーネント）はすべて引数で受ける。例外は外へ投げない。

import type { BridgeClient, Notification } from "./logic/events";
import type { AudioFailure, AudioOutcome, CueResult, DevEntry, FaultKind, Presence, RenderBackend, Thrown, ThrownKind } from "./logic/types";
import { presenceOf } from "./logic/types";
import type { Count, DevLogMessage, TimeoutMs } from "./logic/values";
import { toCount, toDevLogMessage } from "./logic/values";

/** catch で受ける値の型は logic/types.ts の Thrown（言語の約束で決まらないため unknown のまま）。 */
/** requestAdapter の結果。アダプタが無ければ null。 */
export type GpuAdapterResult = object | null;

export interface GpuLike {
  requestAdapter(): Promise<GpuAdapterResult>;
}

export interface CoreHandle {
  start(): void;
  sendCommand(json: Parameters<Parameters<BridgeClient["attachCore"]>[0]>[0]): void;
}

export interface ShellDeps {
  readonly canvas: HTMLCanvasElement | null;
  hasHudContainers(): Presence;
  createProbeCanvas(): HTMLCanvasElement;
  readonly gpu: GpuLike | undefined;
  readonly adapterTimeoutMs: TimeoutMs;
  readonly client: BridgeClient;
  createComponents(client: BridgeClient): void;
  attachOnEvent(receive: (json: Parameters<BridgeClient["receive"]>[0]) => void): void;
  loadCore(backend: RenderBackend): Promise<CoreHandle>;
  readonly screen: { onEnter(listener: () => void): void; recordAudioStart(outcome: AudioOutcome): void };
  readonly engine: { start(): Promise<AudioOutcome>; onFailure(listener: (failure: AudioFailure) => void): () => void };
  readonly effects: { startPropeller(): Promise<CueResult> };
  readonly broadcast: { probeBroadcastAsset(): Promise<void> };
  notifyFault(kind: FaultKind): void;
  reportDev(entry: DevEntry): void;
}

/** 値の定義が範囲外なら起動時に投げる（定数だけに使う）。 */
function must<T>(value: T | null): T {
  if (value === null) throw new Error("定数の値が範囲外");
  return value;
}

/** 2.1.2 の表の購読者の数。C-20 が自分で持つ ready の購読は含めない。mission_state は C-28〜C-30 を含めて 9。 */
const EXPECTED_SUBSCRIBERS: Readonly<Record<Notification["type"], Count>> = {
  ready: must(toCount(3)),
  telemetry: must(toCount(4)),
  mode: must(toCount(3)),
  crew: must(toCount(2)),
  ping: must(toCount(2)),
  tactical: must(toCount(1)),
  mission_state: must(toCount(9)),
  mission_result: must(toCount(1)),
  situation: must(toCount(1)),
  weapon_event: must(toCount(1)),
  broadcast: must(toCount(1)),
};

/** 開発者向けの記録の種別（stage）。種別の名前だけを入れる（4.3）。 */
function devStage(name: "startup" | "containers" | "components" | "backend" | "core_load" | "start"): DevLogMessage {
  return must(toDevLogMessage(name));
}

export function mapAudioFailure(failure: AudioFailure): FaultKind {
  return failure === "start_failed" ? "audio_start_failed" : "bgm_fallback";
}

/** winit はイベントループへ入る際に制御フロー用の例外を投げる。異常ではない。 */
function thrownKind(error: Thrown): ThrownKind {
  const message = error instanceof Error ? error.message : String(error);
  return message.includes("control flow") ? "control_flow" : "failure";
}

async function adapterAvailable(gpu: ShellDeps["gpu"], timeoutMs: TimeoutMs): Promise<Presence> {
  if (gpu === undefined) return "absent";
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout: Promise<null> = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), timeoutMs);
  });
  const request: Promise<GpuAdapterResult> = (async (): Promise<GpuAdapterResult> => {
    try {
      return await gpu.requestAdapter();
    } catch {
      return null;
    }
  })();
  try {
    const adapter: GpuAdapterResult = await Promise.race([request, timeout]);
    return presenceOf(adapter !== null && adapter !== undefined);
  } finally {
    clearTimeout(timer);
  }
}

async function chooseBackend(deps: ShellDeps): Promise<RenderBackend | null> {
  if ((await adapterAvailable(deps.gpu, deps.adapterTimeoutMs)) === "present") return "webgpu";
  // Bevy のキャンバスで文脈を取ると、あとの起動が失敗する。別のキャンバスで調べる
  try {
    return deps.createProbeCanvas().getContext("webgl2") === null ? null : "webgl2";
  } catch {
    return null;
  }
}

function checkSubscriptions(deps: ShellDeps): void {
  for (const type of Object.keys(EXPECTED_SUBSCRIBERS) as Array<Notification["type"]>) {
    const expected: Count = EXPECTED_SUBSCRIBERS[type];
    const actual: Count = deps.client.subscriberCount(type);
    if (expected !== actual) deps.reportDev({ check: "subscription_count", type, expected, actual });
  }
}

export async function startShell(deps: ShellDeps): Promise<void> {
  try {
    await run(deps);
  } catch {
    // 起動の途中の想定外は、種別だけを渡して続ける（文言・パスは出さない）
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: devStage("startup"), fault: "engine_start_failed" });
  }
}

async function run(deps: ShellDeps): Promise<void> {
  // 手順 1: 入れ物の確認
  if (deps.hasHudContainers() === "absent") {
    deps.reportDev({ stage: devStage("containers"), missing: "hud" });
    return;
  }
  if (deps.canvas === null) {
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: devStage("containers"), fault: "engine_start_failed" });
    return;
  }

  // 手順 2: コンポーネントを作る
  try {
    deps.createComponents(deps.client);
  } catch {
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: devStage("components"), fault: "engine_start_failed" });
    return;
  }

  // 音の開始は押された操作の中で同期的に呼ぶ（AC-005）。結果は非同期に待つ
  deps.engine.onFailure((failure: AudioFailure) => deps.notifyFault(mapAudioFailure(failure)));
  deps.screen.onEnter(() => {
    let started: Promise<AudioOutcome>;
    try {
      started = deps.engine.start();
    } catch {
      return;
    }
    started
      .then((outcome: AudioOutcome) => {
        deps.screen.recordAudioStart(outcome);
        return deps.effects.startPropeller();
      })
      .catch(() => {
        // 音の失敗はゲームの進行に影響させない（AC-008）
      });
  });

  // 手順 3・4: onEvent の取り付けと購読の数の確認
  deps.attachOnEvent((json) => deps.client.receive(json));
  checkSubscriptions(deps);

  // 手順 5: 描画の方式
  const backend: RenderBackend | null = await chooseBackend(deps);
  if (backend === null) {
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: devStage("backend"), fault: "engine_start_failed" });
    return;
  }

  // 手順 6: コアの読み込み
  let core: CoreHandle;
  try {
    core = await deps.loadCore(backend);
  } catch {
    deps.notifyFault("core_load_failed");
    deps.reportDev({ stage: devStage("core_load"), fault: "core_load_failed", backend });
    return;
  }

  // 手順 7: 受け口を渡す。起動中の下令を「コアが無い」にしない
  deps.client.attachCore((json) => core.sendCommand(json));

  // 手順 8: 起動
  try {
    core.start();
  } catch (error) {
    if (thrownKind(error) === "failure") {
      deps.notifyFault("engine_start_failed");
      deps.reportDev({ stage: devStage("start"), fault: "engine_start_failed", backend });
      return;
    }
  }

  deps.broadcast.probeBroadcastAsset().catch(() => {
    // 素材の可否の確認の失敗は起動を止めない
  });
}
