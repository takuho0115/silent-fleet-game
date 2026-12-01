// C-31 起動シェルの実体。ブラウザの部品（DOM・WebGPU・Web Audio・コアの読み込み）を、起動の手順（main.bootstrap.ts）へ渡す。

import { createAssetLoader, digestSha256 } from "./audio/assets";
import type { AssetConfig, AssetLoader } from "./audio/assets";
import { createBroadcastPlayer, createCrewVoice, createSoundEffects, createWebAudioPlayer } from "./audio/cues";
import type { BroadcastPlayer, SoundEffects } from "./audio/cues";
import { createAudioEngine } from "./audio/engine";
import type { AudioEngine } from "./audio/engine";
import { createBgm, createSpessaSynth } from "./audio/orchestra";
import type { Bgm } from "./audio/orchestra";
import { createInstruments } from "./hud/instruments";
import type { Instruments } from "./hud/instruments";
import { createOrderInput } from "./hud/orderInput";
import type { OrderInput } from "./hud/orderInput";
import { createSonarView } from "./hud/sonarView";
import { createTacticalView } from "./hud/tacticalView";
import { createBridgeClient } from "./logic/events";
import type { BridgeClient } from "./logic/events";
import { parseAssetManifest, presenceOf, toAssetOriginFor } from "./logic/types";
import type { AssetKind, AssetManifest, AssetName, AssetResult, MagicBytes, RawPayload, RenderBackend } from "./logic/types";
import { toTimeoutMs, toWebOrigin } from "./logic/values";
import type { TimeoutMs, WebOrigin } from "./logic/values";
import { startShell } from "./main.bootstrap";
import type { CoreHandle, GpuLike, ShellDeps } from "./main.bootstrap";
import { createMissionScreen } from "./screens/missionScreen";
import type { MissionScreen } from "./screens/missionScreen";

interface SfBridge {
  onEvent: (json: Parameters<BridgeClient["receive"]>[0]) => void;
}
declare global {
  interface Window {
    __sfBridge?: SfBridge;
  }
}

interface Parts {
  readonly instruments: Instruments;
  readonly orderInput: OrderInput;
  readonly screen: MissionScreen;
  readonly engine: AudioEngine;
  readonly bgm: Bgm;
  readonly effects: SoundEffects;
  readonly broadcast: BroadcastPlayer;
}

/** 暫定値。素材の読み込みの待ち時間は、実測してから決める。 */
const ASSET_LOAD_TIMEOUT_MS: TimeoutMs = must(toTimeoutMs(10_000));
const ADAPTER_TIMEOUT_MS: TimeoutMs = must(toTimeoutMs(2000));

function must<T>(value: T | null): T {
  if (value === null) throw new Error("定数の値が範囲外");
  return value;
}

const client: BridgeClient = createBridgeClient();
let parts: Parts | null = null;

function requireParts(): Parts {
  if (parts === null) throw new Error("コンポーネントを作る前に呼ばれた");
  return parts;
}

function byId<T extends HTMLElement>(id: Parameters<Document["getElementById"]>[0]): T | null {
  return document.getElementById(id) as T | null;
}

/** 取得先は検査を通したものだけを使う（SR-027）。ページのオリジンが読めなければ null。 */
async function readConfig(page: WebOrigin): Promise<AssetConfig | null> {
  try {
    const res: Response = await fetch("/config.json");
    if (!res.ok) return null;
    const body: RawPayload = await res.json();
    const raw = typeof body === "object" && body !== null && "assetOrigin" in body ? body.assetOrigin : undefined;
    if (typeof raw !== "string") return null;
    const origin = toAssetOriginFor(raw, page);
    return origin === null ? null : { assetOrigin: origin };
  } catch {
    return null;
  }
}

/** ビルドが作る素材の一覧。読めない・形が不正な項目は載せない（検査は parseAssetManifest が行う）。 */
async function readManifest(): Promise<AssetManifest | null> {
  try {
    const res: Response = await fetch("/asset-manifest.json");
    if (!res.ok) return null;
    const raw: RawPayload = await res.json();
    return parseAssetManifest(raw);
  } catch {
    return null;
  }
}

function createComponents(bridge: BridgeClient): void {
  // 障害の通知先（C-23）を、ほかの作成より前に使えるようにする
  const instruments: Instruments = createInstruments(bridge);

  // 素材の取得先は /config.json で決まる。読めない（SE-13）ときは、素材を使えないものとして代替の BGM にする
  let loader: Promise<AssetLoader> | null = null;
  const getLoader = (): Promise<AssetLoader> => {
    const page = toWebOrigin(location.origin);
    // 2 つの小さなファイルは互いに依存しないので、直列にして起動を 1 往復ぶん遅らせない
    loader ??= Promise.all([readManifest(), page === null ? Promise.resolve(null) : readConfig(page)]).then(([manifest, config]): AssetLoader => {
      if (config === null || manifest === null) instruments.showFault("bgm_fallback");
      // ページのオリジンが読めなければ、どの素材も使えないものとして扱う（取得先を作らない）
      if (page === null) return { fetchAsset: async (kind) => ({ usable: false, kind }) };
      return createAssetLoader({
        manifest: manifest ?? {},
        pageOrigin: page,
        config,
        fetch: globalThis.fetch.bind(globalThis),
        digest: digestSha256,
        loadTimeoutMs: ASSET_LOAD_TIMEOUT_MS,
      });
    });
    return loader;
  };
  const fetchAsset = async (kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult> => (await getLoader()).fetchAsset(kind, name, magic);

  let bgm: Bgm | null = null;
  const engine: AudioEngine = createAudioEngine({
    createContext: (): AudioContext => new AudioContext(),
    createBgm: () => {
      if (bgm === null) throw new Error("BGM を作る前に呼ばれた");
      return bgm;
    },
    assets: { fetchAsset },
  });
  const createdBgm: Bgm = createBgm({ fetchAsset: (k, n, m) => engine.fetchAsset(k, n, m), synthFactory: createSpessaSynth, loadTimeoutMs: ASSET_LOAD_TIMEOUT_MS });
  bgm = createdBgm;

  const orderInput: OrderInput = createOrderInput(bridge, bridge);
  const screen: MissionScreen = createMissionScreen({
    client: bridge,
    root: byId("screens") ?? document.body,
    reload: () => location.reload(),
    // 操作の名前・キー・ボタンの表示名だけを渡す。内部の識別子（kind）は画面に出さない（2.2.4）
    shortcuts: () => orderInput.shortcutList(),
  });

  const sonarCanvas = byId<HTMLCanvasElement>("sonar-canvas");
  // 行送りのタイマーは createSonarView が持つ。ここでも advance を回すと 80 ミリ秒に 2 行になる（web-hud.md 3.4）。
  if (sonarCanvas !== null) createSonarView(bridge, sonarCanvas);
  const tacticalCanvas = byId<HTMLCanvasElement>("tactical-canvas");
  if (tacticalCanvas !== null) createTacticalView(bridge, bridge, tacticalCanvas);

  bridge.subscribe("mode", (n) => createdBgm.setNavMode(n.mode));
  // 設計 2.1.2 は C-27 を NTF-07 の購読者に数える。BGM は任務の状態で変えない（U-14）ので何もしない
  bridge.subscribe("mission_state", () => {});
  bridge.subscribe("situation", (n) => createdBgm.setSituation(n.level));

  const player = createWebAudioPlayer();
  const cueDeps = { subscriber: bridge, audio: engine, player };
  const effects: SoundEffects = createSoundEffects(cueDeps);
  createCrewVoice(cueDeps);
  const broadcast: BroadcastPlayer = createBroadcastPlayer({ ...cueDeps, sender: bridge });

  parts = { instruments, orderInput, screen, engine, bgm: createdBgm, effects, broadcast };
}

async function loadCore(backend: RenderBackend): Promise<CoreHandle> {
  // 2 つの出力を静的な文字列で書き分ける（ビルドが両方を含められるようにする）
  const mod = backend === "webgpu" ? await import("virtual:sf-core/webgpu") : await import("virtual:sf-core/webgl2");
  await mod.default();
  return { start: () => mod.start(), sendCommand: (json) => mod.send_command(json) };
}

const navigatorWithGpu = navigator as Navigator & { gpu?: GpuLike }; // DOM の型に WebGPU が無い環境がある

const bevyCanvas: HTMLCanvasElement | null = byId<HTMLCanvasElement>("bevy-canvas");
// エンジンが canvas に tabindex=0 を付け直すので、Tab の順から外し続ける（下令欄と画面のボタンに Tab を届けるため）
if (bevyCanvas !== null) {
  new MutationObserver(() => {
    if (bevyCanvas.getAttribute("tabindex") !== "-1") bevyCanvas.setAttribute("tabindex", "-1");
  }).observe(bevyCanvas, { attributes: true, attributeFilter: ["tabindex"] });
}

const deps: ShellDeps = {
  canvas: bevyCanvas,
  hasHudContainers: () => presenceOf(byId("hud-root") !== null && byId("screens") !== null && byId("status") !== null),
  createProbeCanvas: () => document.createElement("canvas"),
  gpu: navigatorWithGpu.gpu,
  adapterTimeoutMs: ADAPTER_TIMEOUT_MS,
  client,
  createComponents,
  attachOnEvent: (receive) => {
    window.__sfBridge = { onEvent: receive };
  },
  loadCore,
  screen: {
    onEnter: (listener) => requireParts().screen.onEnter(listener),
    recordAudioStart: (outcome) => requireParts().screen.recordAudioStart(outcome),
  },
  engine: {
    start: () => requireParts().engine.start(),
    onFailure: (listener) => requireParts().engine.onFailure(listener),
  },
  effects: { startPropeller: () => requireParts().effects.startPropeller() },
  broadcast: { probeBroadcastAsset: () => requireParts().broadcast.probeBroadcastAsset() },
  notifyFault: (kind) => parts?.instruments.showFault(kind),
  reportDev: (entry) => console.warn("[shell]", JSON.stringify(entry)),
};

void startShell(deps);
