import { AudioEngine } from "./audio/engine";
import { Hud } from "./hud/hud";
import type { Command } from "./logic/commands";
import { parseBridgeEvent, type BridgeEvent } from "./logic/events";

interface SfBridge {
  onEvent: (json: string) => void;
}
declare global {
  interface Window {
    __sfBridge?: SfBridge;
  }
}

type CoreModule = typeof import("virtual:sf-core");

const audio: AudioEngine = new AudioEngine();
let core: CoreModule | null = null;

const hud: Hud = new Hud((cmd: Command): void => {
  if (!core) {
    hud.setStatus("wasm 未ビルド: npm run build:wasm");
    return;
  }
  try {
    core.send_command(cmd.kind, cmd.value);
  } catch (e: unknown) {
    console.error("send_command に失敗", e);
  }
});

function handle(ev: BridgeEvent): void {
  switch (ev.type) {
    case "mode":
      hud.setMode(ev.mode);
      audio.setMode(ev.mode);
      break;
    case "ping":
      hud.ping();
      audio.ping();
      break;
    case "telemetry":
      hud.updateTelemetry(ev);
      audio.setTelemetry(ev.noise, ev.speed);
      break;
    case "crew":
      hud.pushCrew(ev);
      break;
  }
}

// start() より前に定義する（bridge-protocol §3）。不正なイベントは捨てて続行する。
window.__sfBridge = {
  onEvent: (json: string): void => {
    const ev: BridgeEvent | null = parseBridgeEvent(json);
    if (ev) handle(ev);
  },
};

const enterButton: HTMLElement | null = document.getElementById("btn-enter");
enterButton?.addEventListener("click", () => {
  document.getElementById("intro")?.classList.add("hidden");
  audio
    .start()
    .then((kind: "sf2" | "drone") => {
      console.info(`BGM: ${kind}`);
    })
    .catch((e: unknown) => {
      console.error("オーディオを開始できない", e);
      hud.setStatus("オーディオを開始できません");
    });
});

async function boot(): Promise<void> {
  let mod: CoreModule;
  try {
    mod = await import("virtual:sf-core");
    await mod.default();
  } catch (e: unknown) {
    console.warn("wasm を読み込めない", e);
    hud.setStatus("wasm 未ビルド: npm run build:wasm");
    return;
  }
  core = mod;
  try {
    mod.start();
  } catch (e: unknown) {
    // winit は終了せずにイベントループへ入るため、制御フロー用の例外を投げる。これは異常ではない。
    const msg: string = e instanceof Error ? e.message : String(e);
    if (!msg.includes("control flow")) {
      console.error("start に失敗", e);
      hud.setStatus("エンジンの起動に失敗しました");
    }
  }
}

void boot();
