// C-31 起動シェル。起動の手順・描画の方式の選択・障害の転送・音の開始の配線（web-shell 2.3）。
// 外部の依存（navigator.gpu・コアの読み込み・DOM・各コンポーネント）はすべて引数で受ける。例外は外へ投げない。

import type { BridgeClient, Notification } from "./logic/events";
import type { AudioFailure, AudioOutcome, CueResult, FaultKind, RenderBackend } from "./logic/types";

/** 時間の長さ（ミリ秒）。 */
export type DurationMs = number; // primitive-ok: 型定義に 待ち時間（ミリ秒）の型が無い
/** 開発者向けの記録 1 件。種別の名前だけを入れる（4.3）。 */
export type DevEntry = Readonly<Record<string, string | number>>; // primitive-ok: 開発者向けの記録の形は自由
/** 入れ物の有無。 */
export type Presence = boolean; // primitive-ok: 型定義に 入れ物の有無の型が無い

/** 購読者の数。 */
export type SubscriberCount = number; // primitive-ok: 型定義に 購読者の数の型が無い
/** catch で受ける値。言語の約束で型が決まる。 */
export type Thrown = unknown; // primitive-ok: catch の値は言語の約束で型が決まる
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
  readonly adapterTimeoutMs: DurationMs;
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

/** 2.1.2 の表の購読者の数。C-20 が自分で持つ ready の購読は含めない。 */
const EXPECTED_SUBSCRIBERS: Readonly<Record<Notification["type"], SubscriberCount>> = {
  ready: 3,
  telemetry: 4,
  mode: 3,
  crew: 2,
  ping: 2,
  tactical: 1,
  mission_state: 6,
  mission_result: 1,
  situation: 1,
  weapon_event: 1,
  broadcast: 1,
};

export function mapAudioFailure(failure: AudioFailure): FaultKind {
  return failure === "start_failed" ? "audio_start_failed" : "bgm_fallback";
}

/** winit はイベントループへ入る際に制御フロー用の例外を投げる。異常ではない。 */
function isControlFlow(error: Thrown): Presence {
  const message = error instanceof Error ? error.message : String(error);
  return message.includes("control flow");
}

async function adapterAvailable(gpu: ShellDeps["gpu"], timeoutMs: DurationMs): Promise<Presence> {
  if (gpu === undefined) return false;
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
    return adapter !== null && adapter !== undefined;
  } finally {
    clearTimeout(timer);
  }
}

async function chooseBackend(deps: ShellDeps): Promise<RenderBackend | null> {
  if (await adapterAvailable(deps.gpu, deps.adapterTimeoutMs)) return "webgpu";
  // Bevy のキャンバスで文脈を取ると、あとの起動が失敗する。別のキャンバスで調べる
  try {
    return deps.createProbeCanvas().getContext("webgl2") === null ? null : "webgl2";
  } catch {
    return null;
  }
}

function checkSubscriptions(deps: ShellDeps): void {
  for (const type of Object.keys(EXPECTED_SUBSCRIBERS) as Array<Notification["type"]>) {
    const expected: SubscriberCount = EXPECTED_SUBSCRIBERS[type];
    const actual: SubscriberCount = deps.client.subscriberCount(type);
    if (expected !== actual) deps.reportDev({ check: "subscription_count", type, expected, actual });
  }
}

export async function startShell(deps: ShellDeps): Promise<void> {
  try {
    await run(deps);
  } catch {
    // 起動の途中の想定外は、種別だけを渡して続ける（文言・パスは出さない）
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: "startup", fault: "engine_start_failed" });
  }
}

async function run(deps: ShellDeps): Promise<void> {
  // 手順 1: 入れ物の確認
  if (!deps.hasHudContainers()) {
    deps.reportDev({ stage: "containers", missing: "hud" });
    return;
  }
  if (deps.canvas === null) {
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: "containers", fault: "engine_start_failed" });
    return;
  }

  // 手順 2: コンポーネントを作る
  try {
    deps.createComponents(deps.client);
  } catch {
    deps.notifyFault("engine_start_failed");
    deps.reportDev({ stage: "components", fault: "engine_start_failed" });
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
    deps.reportDev({ stage: "backend", fault: "engine_start_failed" });
    return;
  }

  // 手順 6: コアの読み込み
  let core: CoreHandle;
  try {
    core = await deps.loadCore(backend);
  } catch {
    deps.notifyFault("core_load_failed");
    deps.reportDev({ stage: "core_load", fault: "core_load_failed", backend });
    return;
  }

  // 手順 7: 受け口を渡す。起動中の下令を「コアが無い」にしない
  deps.client.attachCore((json) => core.sendCommand(json));

  // 手順 8: 起動
  try {
    core.start();
  } catch (error) {
    if (!isControlFlow(error)) {
      deps.notifyFault("engine_start_failed");
      deps.reportDev({ stage: "start", fault: "engine_start_failed", backend });
      return;
    }
  }

  deps.broadcast.probeBroadcastAsset().catch(() => {
    // 素材の可否の確認の失敗は起動を止めない
  });
}
