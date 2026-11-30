// C-28 効果音・C-29 クルー音声・C-30 UQC 放送の再生（docs/detailed-design/web-audio-cues.md）。
// 素材の取得と出力先は C-26（engine）から、通知と下令は C-20（bridgeClient）から、依存として受け取る。例外は外へ投げない。

import type { BridgeClient, CrewRole, ReportKind } from "../logic/events";
import { propellerTargets } from "../logic/mixer";
import { toAssetName, toCueGain, toMagicBytes, toPropellerPeriod } from "../logic/types";
import type {
  AssetKind,
  AssetName,
  AssetResult,
  BroadcastPlayback,
  CueGain,
  CueKind,
  CueResult,
  MagicBytes,
  PropellerPeriod,
  PropellerState,
} from "../logic/types";

function requireValue<T>(value: T | null): T {
  if (value === null) throw new Error("定数の検査に通らなかった");
  return value;
}

// 素材の形（U-01・U-02・W-04）が決まるまでは WAV を仮定する
const MAGIC_AUDIO: MagicBytes = requireValue(toMagicBytes("RIFF"));

const CUE_NAMES: Readonly<Record<CueKind, AssetName>> = {
  Propeller: requireValue(toAssetName("sfx-propeller.wav")),
  Ping: requireValue(toAssetName("sfx-ping.wav")),
  Echo: requireValue(toAssetName("sfx-echo.wav")),
  TorpedoLaunch: requireValue(toAssetName("sfx-torpedo-launch.wav")),
  DecoyRelease: requireValue(toAssetName("sfx-decoy-release.wav")),
  TorpedoHit: requireValue(toAssetName("sfx-torpedo-hit.wav")),
};
const BROADCAST_NAME: AssetName = requireValue(toAssetName("broadcast.wav"));

const CREW_ROLES: readonly CrewRole[] = ["helm", "sonar", "weapons", "xo"];
const REPORT_KINDS: readonly ReportKind[] = [
  "ack_heading", "ack_depth_dive", "ack_depth_rise", "ack_depth_hold", "ack_speed", "arrived_heading", "arrived_depth", "arrived_speed",
  "depth_limited", "ack_silent_on", "ack_silent_off", "speed_capped", "ack_ping", "echo_returned", "backside_illumination", "contact_new",
  "contact_lost", "torpedo_incoming", "tma_updated", "thermocline_crossed_down", "thermocline_crossed_up", "detected_by_enemy", "baffle_entered",
  "ack_target_designated", "ack_torpedo_fire", "torpedo_no_target", "torpedo_target_not_detected", "torpedo_target_rejected", "torpedo_empty",
  "torpedo_hit", "torpedo_missed", "torpedo_target_lost", "ack_decoy", "decoy_empty", "ack_broadcast", "broadcast_unavailable", "broadcast_no_enemy",
  "rejected_unknown_kind", "rejected_not_finite", "rejected_input_blank", "rejected_input_not_numeric", "rejected_mission_state",
];

/** 役職と報告の種類の組から音声の素材名への対応。本文は見ない（RL-05）。 */
export type CrewVoiceTable = ReadonlyMap<`${CrewRole}:${ReportKind}`, AssetName>;

function buildCrewVoiceTable(): CrewVoiceTable {
  const table = new Map<`${CrewRole}:${ReportKind}`, AssetName>();
  for (const role of CREW_ROLES) {
    for (const kind of REPORT_KINDS) {
      const name = toAssetName(`voice-${role}-${kind}.wav`);
      if (name !== null) table.set(`${role}:${kind}`, name);
    }
  }
  return table;
}
const CREW_VOICE_TABLE: CrewVoiceTable = buildCrewVoiceTable();

// W-02 が決まるまでの仮の上限。超えた分は、新しい報告を捨てる
const CREW_VOICE_QUEUE_LENGTH = 8;

export interface PropellerSetting {
  readonly gain: CueGain;
  readonly period: PropellerPeriod;
}

export interface Player {
  once(cue: CueKind, bytes: ArrayBuffer, output: AudioNode): void;
  /** 再生の終了で解決する。 */
  voice(bytes: ArrayBuffer, output: AudioNode): Promise<void>;
  startPropeller(bytes: ArrayBuffer, output: AudioNode): void;
  setPropeller(setting: PropellerSetting): void;
  stopPropeller(): void;
  startBroadcast(bytes: ArrayBuffer, output: AudioNode): void;
  stopBroadcast(): void;
}

export interface CueAudio {
  readonly output: AudioNode | null;
  fetchAsset(kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult>;
}

export interface CueDeps {
  readonly subscriber: Pick<BridgeClient, "subscribe">;
  readonly audio: CueAudio;
  readonly player: Player;
}

export interface BroadcastDeps extends CueDeps {
  readonly sender: Pick<BridgeClient, "send">;
}

function logFailure(what: string, error: unknown): void {
  console.warn(`[audio] ${what}`, error);
}

export interface SoundEffects {
  startPropeller(): Promise<CueResult>;
  stopPropeller(): void;
  readonly propeller: PropellerState;
}

type PropellerPhase = "idle" | "starting" | "running";

export function createSoundEffects(deps: CueDeps): SoundEffects {
  let phase: PropellerPhase = "idle";
  let lastNoise = 0;
  let lastSpeed = 0;

  const playOnce = async (cue: CueKind): Promise<void> => {
    if (deps.audio.output === null) return;
    const asset = await deps.audio.fetchAsset("sfx", CUE_NAMES[cue], MAGIC_AUDIO);
    const output = deps.audio.output;
    if (!asset.usable || output === null) return;
    try {
      deps.player.once(cue, asset.bytes, output);
    } catch (error) {
      logFailure("効果音の再生に失敗した", error);
    }
  };
  const fire = (cue: CueKind): void => {
    playOnce(cue).catch((error: unknown) => logFailure("効果音の取得に失敗した", error));
  };

  deps.subscriber.subscribe("ping", (n) => {
    if (n.phase === "sent") fire("Ping");
    else if (n.phase === "echo") fire("Echo");
  });
  deps.subscriber.subscribe("weapon_event", (n) => {
    switch (n.event) {
      case "torpedo_launched":
        fire("TorpedoLaunch");
        break;
      case "decoy_deployed":
        fire("DecoyRelease");
        break;
      case "torpedo_hit":
        fire("TorpedoHit");
        break;
      default:
        break;
    }
  });
  deps.subscriber.subscribe("telemetry", (n) => {
    if (phase !== "running") return;
    if (Number.isFinite(n.noise)) lastNoise = Math.min(1, Math.max(0, n.noise));
    if (Number.isFinite(n.speed)) lastSpeed = n.speed;
    const target = propellerTargets(lastNoise, lastSpeed);
    const period = toPropellerPeriod(1 / target.modHz);
    if (period === null) return;
    try {
      deps.player.setPropeller({ gain: toCueGain(target.gain), period });
    } catch (error) {
      logFailure("スクリュー音の更新に失敗した", error);
    }
  });

  return {
    async startPropeller(): Promise<CueResult> {
      if (phase !== "idle") return "AlreadyRunning";
      if (deps.audio.output === null) return "Unavailable";
      phase = "starting";
      try {
        const asset = await deps.audio.fetchAsset("sfx", CUE_NAMES.Propeller, MAGIC_AUDIO);
        const output = deps.audio.output;
        // 取得の間に stopPropeller が呼ばれたら始めない
        if (phase !== "starting" || !asset.usable || output === null) {
          phase = "idle";
          return "Unavailable";
        }
        deps.player.startPropeller(asset.bytes, output);
        phase = "running";
        return "Started";
      } catch (error) {
        logFailure("スクリュー音を始められなかった", error);
        phase = "idle";
        return "Unavailable";
      }
    },
    stopPropeller(): void {
      const was = phase;
      phase = "idle";
      if (was !== "running") return;
      try {
        deps.player.stopPropeller();
      } catch (error) {
        logFailure("スクリュー音を止められなかった", error);
      }
    },
    get propeller(): PropellerState {
      return phase === "running" ? "Running" : "Stopped";
    },
  };
}

export function createCrewVoice(deps: CueDeps): void {
  const queue: ArrayBuffer[] = [];
  let playing = false;

  const pump = async (): Promise<void> => {
    if (playing) return;
    playing = true;
    try {
      for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
        const output = deps.audio.output;
        if (output === null) continue;
        try {
          await deps.player.voice(next, output);
        } catch (error) {
          logFailure("クルー音声の再生に失敗した", error);
        }
      }
    } finally {
      playing = false;
    }
  };

  const handle = async (role: CrewRole, kind: ReportKind): Promise<void> => {
    if (deps.audio.output === null) return;
    const name = CREW_VOICE_TABLE.get(`${role}:${kind}`);
    if (name === undefined) return;
    const asset = await deps.audio.fetchAsset("voice", name, MAGIC_AUDIO);
    if (!asset.usable || queue.length >= CREW_VOICE_QUEUE_LENGTH) return;
    queue.push(asset.bytes);
    await pump();
  };

  deps.subscriber.subscribe("crew", (n) => {
    handle(n.role, n.kind).catch((error: unknown) => logFailure("クルー音声を扱えなかった", error));
  });
}

export interface BroadcastPlayer {
  probeBroadcastAsset(): Promise<void>;
  readonly playback: BroadcastPlayback;
}

export function createBroadcastPlayer(deps: BroadcastDeps): BroadcastPlayer {
  let playback: BroadcastPlayback = "Idle";
  let cached: ArrayBuffer | null = null;
  // started の取得中に ended が来たら鳴らさない
  let generation = 0;
  let starting = false;

  const start = async (): Promise<void> => {
    if (playback === "Playing" || starting || deps.audio.output === null) return;
    starting = true;
    const mine = generation;
    try {
      let bytes = cached;
      if (bytes === null) {
        const asset = await deps.audio.fetchAsset("broadcast", BROADCAST_NAME, MAGIC_AUDIO);
        if (!asset.usable) return;
        bytes = asset.bytes;
        cached = bytes;
      }
      const output = deps.audio.output;
      if (mine !== generation || output === null) return;
      deps.player.startBroadcast(bytes, output);
      playback = "Playing";
    } catch (error) {
      logFailure("放送の曲を鳴らせなかった", error);
    } finally {
      starting = false;
    }
  };

  deps.subscriber.subscribe("broadcast", (n) => {
    if (n.state === "started") {
      start().catch((error: unknown) => logFailure("放送の曲を扱えなかった", error));
    } else if (n.state === "ended") {
      generation += 1;
      if (playback !== "Playing") return;
      playback = "Idle";
      try {
        deps.player.stopBroadcast();
      } catch (error) {
        logFailure("放送の曲を止められなかった", error);
      }
    }
  });

  return {
    async probeBroadcastAsset(): Promise<void> {
      let usable = false;
      try {
        const asset = await deps.audio.fetchAsset("broadcast", BROADCAST_NAME, MAGIC_AUDIO);
        usable = asset.usable;
        if (asset.usable) cached = asset.bytes;
      } catch (error) {
        logFailure("放送の曲の確認に失敗した", error);
      }
      try {
        deps.sender.send({ kind: "broadcast_asset", available: usable });
      } catch (error) {
        logFailure("素材の可否を送れなかった", error);
      }
    },
    get playback(): BroadcastPlayback {
      return playback;
    },
  };
}

// ---- Web Audio による Player ----

/** 出力先の AudioContext で素材を復号して鳴らす。デコードは bytes を消費するため、複製してから渡す。 */
export function createWebAudioPlayer(): Player {
  let propeller: { readonly source: AudioBufferSourceNode; readonly gain: GainNode } | null = null;
  let broadcast: AudioBufferSourceNode | null = null;
  let propellerGeneration = 0;
  let broadcastGeneration = 0;

  const decode = (bytes: ArrayBuffer, output: AudioNode): Promise<AudioBuffer> => output.context.decodeAudioData(bytes.slice(0));

  const spawn = (buffer: AudioBuffer, output: AudioNode, loop: boolean): { source: AudioBufferSourceNode; gain: GainNode } => {
    const source = output.context.createBufferSource();
    source.buffer = buffer;
    source.loop = loop;
    const gain = output.context.createGain();
    source.connect(gain).connect(output);
    return { source, gain };
  };

  return {
    once(_cue, bytes, output): void {
      decode(bytes, output)
        .then((buffer) => spawn(buffer, output, false).source.start())
        .catch((error: unknown) => logFailure("効果音を復号できなかった", error));
    },
    async voice(bytes, output): Promise<void> {
      const buffer = await decode(bytes, output);
      const { source } = spawn(buffer, output, false);
      await new Promise<void>((resolve) => {
        source.onended = () => resolve();
        source.start();
      });
    },
    startPropeller(bytes, output): void {
      propellerGeneration += 1;
      const mine = propellerGeneration;
      decode(bytes, output)
        .then((buffer) => {
          if (mine !== propellerGeneration) return;
          const made = spawn(buffer, output, true);
          made.gain.gain.value = 0.02;
          made.source.start();
          propeller = made;
        })
        .catch((error: unknown) => logFailure("スクリュー音を復号できなかった", error));
    },
    setPropeller(setting): void {
      if (propeller === null) return;
      const now = propeller.gain.context.currentTime;
      propeller.gain.gain.setTargetAtTime(setting.gain, now, 0.4);
      propeller.source.playbackRate.setTargetAtTime(Math.min(2, 0.6 + 0.2 / setting.period), now, 0.4);
    },
    stopPropeller(): void {
      propellerGeneration += 1;
      propeller?.source.stop();
      propeller = null;
    },
    startBroadcast(bytes, output): void {
      broadcastGeneration += 1;
      const mine = broadcastGeneration;
      decode(bytes, output)
        .then((buffer) => {
          if (mine !== broadcastGeneration) return;
          const made = spawn(buffer, output, false);
          made.source.start();
          broadcast = made.source;
        })
        .catch((error: unknown) => logFailure("放送の曲を復号できなかった", error));
    },
    stopBroadcast(): void {
      broadcastGeneration += 1;
      broadcast?.stop();
      broadcast = null;
    },
  };
}
