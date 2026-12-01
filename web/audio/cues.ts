// C-28 効果音・C-29 クルー音声・C-30 UQC 放送の再生（docs/detailed-design/web-audio-cues.md）。
// 素材の取得と出力先は C-26（engine）から、通知と下令は C-20（bridgeClient）から、依存として受け取る。例外は外へ投げない。
// 一時停止（2.1.1・2.2.1・2.3.1・2.4）: 各部品が NTF-07 の state から自分の CuePause を決め、音の源を止めて位置を覚える。AudioContext は止めない（U-14）。

import type { BridgeClient, CrewRole, ReportKind } from "../logic/events";
import { propellerTargets } from "../logic/mixer";
import {
  toAssetName,
  toCueGain,
  toMagicBytes,
  toPlaybackOffset,
  toPropellerPeriod,
} from "../logic/types";
import type {
  AssetKind,
  AssetName,
  AssetResult,
  BroadcastPlayback,
  CueGain,
  CueKind,
  CuePause,
  CueResult,
  Looping,
  MagicBytes,
  PlaybackOffset,
  PropellerPeriod,
  PropellerState,
  Thrown,
} from "../logic/types";
import { toDevLogMessage } from "../logic/values";
import type { DevLogMessage } from "../logic/values";

function requireValue<T>(value: T | null): T {
  if (value === null) throw new Error("定数の検査に通らなかった");
  return value;
}

// 素材の形（U-01・U-02・W-04）が決まるまでは WAV を仮定する
const MAGIC_AUDIO: MagicBytes = requireValue(toMagicBytes("RIFF"));
const ZERO_OFFSET: PlaybackOffset = requireValue(toPlaybackOffset(0));
// 止める・始めるときの利得の減衰（秒）。ぷつっという音を出さないための時間の仮の値
const FADE_SECONDS = 0.03;
const PROPELLER_START_LEVEL: CueGain = toCueGain(0.02);

const LOG = {
  effectFetch: requireValue(toDevLogMessage("効果音の取得に失敗した")),
  effectPlay: requireValue(toDevLogMessage("効果音の再生に失敗した")),
  effectDecode: requireValue(toDevLogMessage("効果音を復号できなかった")),
  propellerUpdate: requireValue(toDevLogMessage("スクリュー音の更新に失敗した")),
  propellerStart: requireValue(toDevLogMessage("スクリュー音を始められなかった")),
  propellerStop: requireValue(toDevLogMessage("スクリュー音を止められなかった")),
  propellerPause: requireValue(toDevLogMessage("スクリュー音の一時停止・再開に失敗した")),
  propellerDecode: requireValue(toDevLogMessage("スクリュー音を復号できなかった")),
  voicePlay: requireValue(toDevLogMessage("クルー音声の再生に失敗した")),
  voiceHandle: requireValue(toDevLogMessage("クルー音声を扱えなかった")),
  voicePause: requireValue(toDevLogMessage("クルー音声の一時停止・再開に失敗した")),
  broadcastStart: requireValue(toDevLogMessage("放送の曲を鳴らせなかった")),
  broadcastHandle: requireValue(toDevLogMessage("放送の曲を扱えなかった")),
  broadcastStop: requireValue(toDevLogMessage("放送の曲を止められなかった")),
  broadcastPause: requireValue(toDevLogMessage("放送の曲の一時停止・再開に失敗した")),
  broadcastDecode: requireValue(toDevLogMessage("放送の曲を復号できなかった")),
  broadcastProbe: requireValue(toDevLogMessage("放送の曲の確認に失敗した")),
  broadcastSend: requireValue(toDevLogMessage("素材の可否を送れなかった")),
} as const;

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
  "heading_adjusted", "depth_adjusted", "speed_adjusted",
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
  /** 再生の終了で解決する（止めたときも解決する）。 */
  voice(bytes: ArrayBuffer, output: AudioNode): Promise<void>;
  pauseVoice(): void;
  resumeVoice(): void;
  stopVoice(): void;
  startPropeller(bytes: ArrayBuffer, output: AudioNode): void;
  setPropeller(setting: PropellerSetting): void;
  pausePropeller(): void;
  resumePropeller(): void;
  stopPropeller(): void;
  startBroadcast(bytes: ArrayBuffer, output: AudioNode): void;
  stopBroadcast(): void;
  pauseBroadcast(): void;
  resumeBroadcast(): void;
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

function logFailure(what: DevLogMessage, error: Thrown): void {
  console.warn(`[audio] ${what}`, error);
}

export interface SoundEffects {
  startPropeller(): Promise<CueResult>;
  stopPropeller(): void;
  readonly propeller: PropellerState;
}

export function createSoundEffects(deps: CueDeps): SoundEffects {
  // phase: 始めていない・取得中・鳴っている。session は始めた・止めたときに進め、古い取得の結果を捨てる
  let phase: "idle" | "starting" | "running" = "idle";
  let session = 0;
  let pause: CuePause = "Active";
  // 任務の終了（ended・null）で止めた印。次の in_progress で取得済みの素材を使って始め直す（2.2.1）
  let mark = false;
  // 一時停止中に取得が終わった。音の源はまだ無く、再開で始める
  let pendingStart = false;
  let bytes: ArrayBuffer | null = null;
  let output: AudioNode | null = null;
  let lastNoise = 0;
  let lastSpeed = 0;

  const applySetting = (): void => {
    const target = propellerTargets(lastNoise, lastSpeed);
    const period = toPropellerPeriod(1 / target.modHz);
    if (period === null) return;
    try {
      deps.player.setPropeller({ gain: toCueGain(target.gain), period });
    } catch (error: Thrown) {
      logFailure(LOG.propellerUpdate, error);
    }
  };

  const dropPropeller = (): void => {
    session += 1;
    phase = "idle";
    pause = "Active";
    pendingStart = false;
  };

  // 単発の効果音は止めない。一時停止中に届いたもの、取得が一時停止中に終わったものは捨てる（2.1.1）
  let sfxPaused = false;

  const playOnce = async (cue: CueKind): Promise<void> => {
    if (deps.audio.output === null || sfxPaused) return;
    const asset = await deps.audio.fetchAsset("sfx", CUE_NAMES[cue], MAGIC_AUDIO);
    const out = deps.audio.output;
    if (!asset.usable || out === null || sfxPaused) return;
    try {
      deps.player.once(cue, asset.bytes, out);
    } catch (error: Thrown) {
      logFailure(LOG.effectPlay, error);
    }
  };
  const fire = (cue: CueKind): void => {
    playOnce(cue).catch((error: Thrown) => logFailure(LOG.effectFetch, error));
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
    if (Number.isFinite(n.noise)) lastNoise = Math.min(1, Math.max(0, n.noise));
    if (Number.isFinite(n.speed)) lastSpeed = n.speed;
    if (phase !== "running" || pause === "Paused") return;
    applySetting();
  });

  // 取得してから始める。一時停止中に取得が終わったら、音の源は作らず再開で始める
  const begin = async (): Promise<CueResult> => {
    if (phase !== "idle") return "AlreadyRunning";
    if (deps.audio.output === null) return "Unavailable";
    phase = "starting";
    const mine = session;
    try {
      let data = bytes;
      if (data === null) {
        const asset = await deps.audio.fetchAsset("sfx", CUE_NAMES.Propeller, MAGIC_AUDIO);
        if (!asset.usable) {
          if (mine === session) phase = "idle";
          return "Unavailable";
        }
        data = asset.bytes;
        bytes = data;
      }
      const out = deps.audio.output;
      // 取得の間に止められたら始めない（止めた印は残す）
      if (mine !== session || out === null) return "Unavailable";
      output = out;
      phase = "running";
      mark = false;
      if (pause === "Paused") {
        pendingStart = true;
        return "Started";
      }
      deps.player.startPropeller(data, out);
      return "Started";
    } catch (error: Thrown) {
      logFailure(LOG.propellerStart, error);
      if (mine === session) phase = "idle";
      return "Unavailable";
    }
  };

  const pauseNow = (): void => {
    if (phase === "idle" || pause === "Paused") return;
    pause = "Paused";
    if (phase !== "running" || pendingStart) return;
    try {
      deps.player.pausePropeller();
    } catch (error: Thrown) {
      logFailure(LOG.propellerPause, error);
      dropPropeller();
      try {
        deps.player.stopPropeller();
      } catch (stopError: Thrown) {
        logFailure(LOG.propellerStop, stopError);
      }
    }
  };

  const resumeNow = (): void => {
    if (pause === "Paused") {
      pause = "Active";
      if (phase !== "running") return;
      try {
        const data = bytes;
        const out = output;
        if (pendingStart && data !== null && out !== null) {
          pendingStart = false;
          deps.player.startPropeller(data, out);
        } else {
          deps.player.resumePropeller();
        }
        applySetting();
      } catch (error: Thrown) {
        logFailure(LOG.propellerPause, error);
        dropPropeller();
      }
      return;
    }
    // 任務の終了で止めた印があれば、次の出撃・再挑戦で始め直す
    if (mark) {
      mark = false;
      begin().catch((error: Thrown) => logFailure(LOG.propellerStart, error));
    }
  };

  const endMission = (): void => {
    if (phase === "idle") return;
    const hadSource = phase === "running" && !pendingStart;
    dropPropeller();
    mark = true;
    if (!hadSource) return;
    try {
      deps.player.stopPropeller();
    } catch (error: Thrown) {
      logFailure(LOG.propellerStop, error);
    }
  };

  deps.subscriber.subscribe("mission_state", (n) => {
    sfxPaused = n.state === "paused";
    if (n.state === "paused") pauseNow();
    else if (n.state === "in_progress") resumeNow();
    else if (n.state === "ended" || n.state === null) endMission();
  });

  return {
    startPropeller: begin,
    stopPropeller(): void {
      const hadSource = phase === "running" && !pendingStart;
      dropPropeller();
      mark = false;
      if (!hadSource) return;
      try {
        deps.player.stopPropeller();
      } catch (error: Thrown) {
        logFailure(LOG.propellerStop, error);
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
  let pause: CuePause = "Active";
  // 再生中の声を一時停止で止めている（再開で続きから鳴らす）
  let voiceHeld = false;
  // 任務の終了（ended・null）で増え、取得中の報告を捨てるための番号
  let generation = 0;

  const pump = async (): Promise<void> => {
    if (playing) return;
    playing = true;
    try {
      while (pause === "Active") {
        const next = queue.shift();
        if (next === undefined) break;
        const output = deps.audio.output;
        if (output === null) continue;
        try {
          await deps.player.voice(next, output);
        } catch (error: Thrown) {
          logFailure(LOG.voicePlay, error);
        }
      }
    } finally {
      playing = false;
    }
  };

  const handle = async (role: CrewRole, kind: ReportKind): Promise<void> => {
    // 届いた時点で一時停止中なら捨てる（再開後に古い報告が流れないため）
    if (pause === "Paused") return;
    if (deps.audio.output === null) return;
    const name = CREW_VOICE_TABLE.get(`${role}:${kind}`);
    if (name === undefined) return;
    const mine = generation;
    const asset = await deps.audio.fetchAsset("voice", name, MAGIC_AUDIO);
    if (!asset.usable || mine !== generation || queue.length >= CREW_VOICE_QUEUE_LENGTH) return;
    queue.push(asset.bytes);
    await pump();
  };

  deps.subscriber.subscribe("crew", (n) => {
    handle(n.role, n.kind).catch((error: Thrown) => logFailure(LOG.voiceHandle, error));
  });

  deps.subscriber.subscribe("mission_state", (n) => {
    if (n.state === "paused") {
      if (pause === "Paused") return;
      pause = "Paused";
      if (!playing || voiceHeld) return;
      try {
        deps.player.pauseVoice();
        voiceHeld = true;
      } catch (error: Thrown) {
        logFailure(LOG.voicePause, error);
        voiceHeld = false;
      }
    } else if (n.state === "in_progress") {
      if (pause === "Active") return;
      pause = "Active";
      if (voiceHeld) {
        voiceHeld = false;
        try {
          deps.player.resumeVoice();
        } catch (error: Thrown) {
          logFailure(LOG.voicePause, error);
        }
      }
      pump().catch((error: Thrown) => logFailure(LOG.voicePlay, error));
    } else if (n.state === "ended" || n.state === null) {
      // 任務の終了では、待ち行列と取得中の報告を一時停止にかかわらず捨てる。再生中の声は、一時停止中なら止めて捨てる
      generation += 1;
      queue.length = 0;
      pause = "Active";
      if (!voiceHeld) return;
      voiceHeld = false;
      try {
        deps.player.stopVoice();
      } catch (error: Thrown) {
        logFailure(LOG.voicePlay, error);
      }
    }
  });
}

export interface BroadcastPlayer {
  probeBroadcastAsset(): Promise<void>;
  readonly playback: BroadcastPlayback;
}

export function createBroadcastPlayer(deps: BroadcastDeps): BroadcastPlayer {
  let playback: BroadcastPlayback = "Idle";
  let cached: ArrayBuffer | null = null;
  // 止める契機（NTF-11 の終了・NTF-07 の終了・任務なし）ごとに進め、取得中の曲を鳴らさないために使う
  let generation = 0;
  let starting = false;
  let pause: CuePause = "Active";
  // 一時停止中に開始が届いた。再開で頭から鳴らす
  let pendingStart = false;

  const start = async (): Promise<void> => {
    if (playback !== "Idle" || starting || deps.audio.output === null) return;
    starting = true;
    const mine = generation;
    try {
      let data = cached;
      if (data === null) {
        const asset = await deps.audio.fetchAsset("broadcast", BROADCAST_NAME, MAGIC_AUDIO);
        if (!asset.usable) return;
        data = asset.bytes;
        cached = data;
      }
      const out = deps.audio.output;
      if (mine !== generation || out === null) return;
      if (pause === "Paused") {
        pendingStart = true;
        return;
      }
      deps.player.startBroadcast(data, out);
      playback = "Playing";
    } catch (error: Thrown) {
      logFailure(LOG.broadcastStart, error);
    } finally {
      starting = false;
    }
  };

  // 曲を捨てる（鳴っていれば止める）。世代の番号を進めて、取得中の曲を鳴らさない
  const drop = (): void => {
    generation += 1;
    pendingStart = false;
    const was = playback;
    playback = "Idle";
    if (was === "Idle") return;
    try {
      deps.player.stopBroadcast();
    } catch (error: Thrown) {
      logFailure(LOG.broadcastStop, error);
    }
  };

  deps.subscriber.subscribe("broadcast", (n) => {
    if (n.state === "started") {
      start().catch((error: Thrown) => logFailure(LOG.broadcastHandle, error));
    } else if (n.state === "ended") {
      drop();
    }
  });

  deps.subscriber.subscribe("mission_state", (n) => {
    if (n.state === "paused") {
      if (pause === "Paused") return;
      pause = "Paused";
      if (playback !== "Playing") return;
      try {
        deps.player.pauseBroadcast();
        playback = "Paused";
      } catch (error: Thrown) {
        logFailure(LOG.broadcastPause, error);
        drop();
      }
    } else if (n.state === "in_progress") {
      if (pause === "Active") return;
      pause = "Active";
      if (playback === "Paused") {
        try {
          deps.player.resumeBroadcast();
          playback = "Playing";
        } catch (error: Thrown) {
          logFailure(LOG.broadcastPause, error);
          drop();
        }
        return;
      }
      if (pendingStart) {
        pendingStart = false;
        start().catch((error: Thrown) => logFailure(LOG.broadcastHandle, error));
      }
    } else if (n.state === "ended" || n.state === null) {
      pause = "Active";
      drop();
    }
  });

  return {
    async probeBroadcastAsset(): Promise<void> {
      let usable = false;
      try {
        const asset = await deps.audio.fetchAsset("broadcast", BROADCAST_NAME, MAGIC_AUDIO);
        usable = asset.usable;
        if (asset.usable) cached = asset.bytes;
      } catch (error: Thrown) {
        logFailure(LOG.broadcastProbe, error);
      }
      try {
        deps.sender.send({ kind: "broadcast_asset", available: usable });
      } catch (error: Thrown) {
        logFailure(LOG.broadcastSend, error);
      }
    },
    get playback(): BroadcastPlayback {
      return playback;
    },
  };
}

// ---- Web Audio による Player ----

/** 再生中の音の源 1 つ分。止めたあとは位置（offset）を持ち、再開で新しい源から鳴らす。 */
interface Track {
  readonly buffer: AudioBuffer;
  readonly output: AudioNode;
  readonly loop: Looping;
  /** 声の終わりを待つ呼び出し側へ知らせる（自然に終わったとき・止めたとき） */
  readonly onEnd: (() => void) | null;
  /** 鳴っている源。止めていれば null */
  source: AudioBufferSourceNode | null;
  gain: GainNode | null;
  /** 再生位置 0 に当たる AudioContext の時刻（秒） */
  startedAt: number; // primitive-ok: 外部の API の型（AudioContext.currentTime の秒）
  offset: PlaybackOffset;
  level: CueGain;
  period: PropellerPeriod | null;
}

function makeTrack(buffer: AudioBuffer, output: AudioNode, loop: Looping, onEnd: (() => void) | null): Track {
  return { buffer, output, loop, onEnd, source: null, gain: null, startedAt: 0, offset: ZERO_OFFSET, level: toCueGain(1), period: null };
}

function startTrack(t: Track, from: PlaybackOffset): void {
  const ctx = t.output.context;
  const now = ctx.currentTime;
  const source = ctx.createBufferSource();
  source.buffer = t.buffer;
  source.loop = t.loop === "loop";
  if (t.period !== null) source.playbackRate.value = Math.min(2, 0.6 + 0.2 / t.period);
  const gain = ctx.createGain();
  gain.gain.setValueAtTime(0, now);
  gain.gain.setTargetAtTime(t.level, now, FADE_SECONDS);
  source.connect(gain).connect(t.output);
  source.onended = () => {
    if (t.source !== source) return;
    t.source = null;
    t.gain = null;
    t.onEnd?.();
  };
  source.start(0, from);
  t.source = source;
  t.gain = gain;
  t.startedAt = now - from;
}

/** 音の源を止め、再生位置を覚える。 */
function holdTrack(t: Track): void {
  if (t.source === null || t.gain === null) return;
  const now = t.output.context.currentTime;
  const elapsed = now - t.startedAt;
  const len = t.buffer.duration;
  const pos = t.loop === "loop" ? elapsed % len : Math.min(elapsed, len);
  t.offset = toPlaybackOffset(pos) ?? t.offset;
  const source = t.source;
  t.source = null;
  source.onended = null;
  t.gain.gain.setTargetAtTime(0, now, FADE_SECONDS);
  source.stop(now + FADE_SECONDS * 4);
  t.gain = null;
}

/** 音の源を止めて捨てる（位置は残さない）。 */
function stopTrack(t: Track): void {
  if (t.source === null) return;
  const now = t.output.context.currentTime;
  const source = t.source;
  t.source = null;
  source.onended = null;
  if (t.gain !== null) t.gain.gain.setTargetAtTime(0, now, FADE_SECONDS);
  source.stop(now + FADE_SECONDS * 4);
  t.gain = null;
}

/** 出力先の AudioContext で素材を復号して鳴らす。デコードは bytes を消費するため、複製してから渡す。 */
export function createWebAudioPlayer(): Player {
  let propeller: Track | null = null;
  let voiceTrack: Track | null = null;
  let broadcast: Track | null = null;
  let propellerGeneration = 0;
  let broadcastGeneration = 0;

  const decode = (bytes: ArrayBuffer, output: AudioNode): Promise<AudioBuffer> => output.context.decodeAudioData(bytes.slice(0));

  return {
    once(_cue, bytes, output): void {
      decode(bytes, output)
        .then((buffer) => {
          const t = makeTrack(buffer, output, "once", null);
          startTrack(t, ZERO_OFFSET);
        })
        .catch((error: Thrown) => logFailure(LOG.effectDecode, error));
    },
    async voice(bytes, output): Promise<void> {
      const buffer = await decode(bytes, output);
      await new Promise<void>((resolve) => {
        const t = makeTrack(buffer, output, "once", () => resolve());
        voiceTrack = t;
        startTrack(t, ZERO_OFFSET);
      });
    },
    pauseVoice(): void {
      if (voiceTrack !== null) holdTrack(voiceTrack);
    },
    resumeVoice(): void {
      const t = voiceTrack;
      if (t === null || t.source !== null) return;
      startTrack(t, t.offset);
    },
    stopVoice(): void {
      const t = voiceTrack;
      voiceTrack = null;
      if (t === null) return;
      stopTrack(t);
      t.onEnd?.();
    },
    startPropeller(bytes, output): void {
      propellerGeneration += 1;
      const mine = propellerGeneration;
      decode(bytes, output)
        .then((buffer) => {
          if (mine !== propellerGeneration) return;
          const t = makeTrack(buffer, output, "loop", null);
          t.level = PROPELLER_START_LEVEL;
          propeller = t;
          startTrack(t, ZERO_OFFSET);
        })
        .catch((error: Thrown) => logFailure(LOG.propellerDecode, error));
    },
    setPropeller(setting): void {
      const t = propeller;
      if (t === null) return;
      t.level = setting.gain;
      t.period = setting.period;
      if (t.gain === null || t.source === null) return;
      const now = t.output.context.currentTime;
      t.gain.gain.setTargetAtTime(setting.gain, now, 0.4);
      t.source.playbackRate.setTargetAtTime(Math.min(2, 0.6 + 0.2 / setting.period), now, 0.4);
    },
    pausePropeller(): void {
      if (propeller !== null) holdTrack(propeller);
    },
    resumePropeller(): void {
      // スクリュー音は雑音の繰り返しなので、再生位置の意味は無く、素材の頭から鳴らす（2.2.1）
      const t = propeller;
      if (t === null || t.source !== null) return;
      startTrack(t, ZERO_OFFSET);
    },
    stopPropeller(): void {
      propellerGeneration += 1;
      if (propeller !== null) stopTrack(propeller);
      propeller = null;
    },
    startBroadcast(bytes, output): void {
      broadcastGeneration += 1;
      const mine = broadcastGeneration;
      decode(bytes, output)
        .then((buffer) => {
          if (mine !== broadcastGeneration) return;
          const t = makeTrack(buffer, output, "once", null);
          broadcast = t;
          startTrack(t, ZERO_OFFSET);
        })
        .catch((error: Thrown) => logFailure(LOG.broadcastDecode, error));
    },
    stopBroadcast(): void {
      broadcastGeneration += 1;
      if (broadcast !== null) stopTrack(broadcast);
      broadcast = null;
    },
    pauseBroadcast(): void {
      if (broadcast !== null) holdTrack(broadcast);
    },
    resumeBroadcast(): void {
      const t = broadcast;
      if (t === null || t.source !== null) return;
      startTrack(t, t.offset);
    },
  };
}
