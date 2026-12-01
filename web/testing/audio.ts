import { vi } from "vitest";
import type { Mock } from "vitest";

/**
 * 偽の Player（web/audio/cues.ts の Player）の操作の名前。
 * 一時停止の 7 つ（pause〜・resume〜・stopVoice）は web-audio-cues 2.1.1・2.2.1・2.3.1・2.4 のテストが仕様として決めた名前で、実装の Player が持つ。
 *   pausePropeller / resumePropeller: スクリュー音を止める・覚えた位置（音量・周期は C-28 が覚える）から鳴らし直す
 *   pauseVoice / resumeVoice: 再生中の声を止める・続きから鳴らす（voice() の Promise は再開後の終わりで解決する）。stopVoice: 止めた声を捨てる
 *   pauseBroadcast / resumeBroadcast: 放送の曲を止める・覚えた位置から鳴らし直す。捨てるときは stopBroadcast
 */
export const PLAYER_OPS = [
  "once",
  "voice",
  "startPropeller",
  "setPropeller",
  "stopPropeller",
  "startBroadcast",
  "stopBroadcast",
  "pausePropeller",
  "resumePropeller",
  "pauseVoice",
  "resumeVoice",
  "stopVoice",
  "pauseBroadcast",
  "resumeBroadcast",
] as const;

export type PlayerOp =
  | "once"
  | "voice"
  | "startPropeller"
  | "setPropeller"
  | "stopPropeller"
  | "startBroadcast"
  | "stopBroadcast"
  | "pausePropeller"
  | "resumePropeller"
  | "pauseVoice"
  | "resumeVoice"
  | "stopVoice"
  | "pauseBroadcast"
  | "resumeBroadcast";
export type FakePlayer = Record<PlayerOp, Mock>;

/** 呼び出しを記録するだけの偽の Player（インターフェイスに対するモック）。voice は即座に終わる。 */
export function fakePlayer(): FakePlayer {
  const player = {} as Record<PlayerOp, Mock>; // primitive-ok: テスト用の偽物。操作名から作る
  for (const op of PLAYER_OPS) player[op] = op === "voice" ? vi.fn(async () => {}) : vi.fn();
  return player;
}

// テスト用の共有部品（テストではない）。Web Audio の AudioContext・AudioNode の「何を呼んでもよい」偽物。
// 呼び出しを記録せず、例外も投げない。再生の中身ではなく、C-26〜C-30 の制御（何を取得し、何を開始し、何を通知したか）を確かめるテストで使う。
// 担当は TS の tests。

/** どのプロパティを読んでも、どの関数を呼んでも、同じ種類の偽物を返す。`then` は持たない（await しても止まらない）。 */
export function lenient(): never {
  const target = function lenientTarget(): void {} as unknown as object; // primitive-ok: 外部の API の型（ProxyHandler の target は object）
  const store = new Map<PropertyKey, unknown>(); // primitive-ok: 外部の API の型（ProxyHandler.set が受ける値は任意）
  return new Proxy(target, {
    get(_t, prop): unknown { // primitive-ok: 外部の API の型（ProxyHandler.get の戻り値）
      if (prop === "then") return undefined;
      if (store.has(prop)) return store.get(prop);
      const child: unknown = lenient(); // primitive-ok: 外部の API の型（ProxyHandler.get が返す値）
      store.set(prop, child);
      return child;
    },
    set(_t, prop, value): boolean { // primitive-ok: 外部の API の型（ProxyHandler.set の戻り値）
      store.set(prop, value);
      return true;
    },
    apply(): unknown { // primitive-ok: 外部の API の型（ProxyHandler.apply の戻り値）
      return lenient();
    },
    construct(): object { // primitive-ok: 外部の API の型（ProxyHandler.construct の戻り値は object）
      return lenient() as unknown as object; // primitive-ok: 外部の API の型（ProxyHandler.construct の戻り値は object）
    },
  }) as never;
}
