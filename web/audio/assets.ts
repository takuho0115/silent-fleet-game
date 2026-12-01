// C-26 素材の取得（docs/detailed-design/web-audio-music.md 3.2）。
// 取得先の決定、大きさの上限、先頭バイト、内容の SHA-256、構造の上限をここで確かめる。呼ぶ側は URL を渡さず、確認も任せない。
// どこで落ちても usable: false を返し、例外を投げない。

import { toAssetName, toAssetOrigin, toContentHash, toMagicBytes } from "../logic/types";
import type { AssetEntry, AssetKind, AssetManifest, AssetName, AssetOrigin, AssetResult, ContentHash, MagicBytes, RawPayload } from "../logic/types";
import { toElapsedSeconds, toTimeoutMs } from "../logic/values";
import type { ElapsedSeconds, TimeoutMs, WebOrigin } from "../logic/values";

// 測る前の仮の値（U-WM-01・U-WM-11）。値が変わったらここだけ直す
const KIND_BYTE_LIMIT = {
  soundfont: 256 * 1024 * 1024,
  midi: 4 * 1024 * 1024,
  playlist: 64 * 1024,
  sfx: 4 * 1024 * 1024,
  voice: 4 * 1024 * 1024,
  broadcast: 64 * 1024 * 1024,
};
const SOUNDFONT_SAMPLE_LIMIT = 4096;
const SHDR_ITEM_BYTES = 46;
const MIDI_TRACK_LIMIT = 64;
const MIDI_EVENT_LIMIT = 500000;
const PLAYLIST_NAME_LIMIT = 32;
const WAV_CHUNK_LIMIT = 16;

function requireValue<T>(value: T | null): T {
  if (value === null) throw new Error("定数の検査に通らなかった");
  return value;
}
const RIFF = requireValue(toMagicBytes("RIFF"));
const WAVE = requireValue(toMagicBytes("WAVE"));
const FMT = requireValue(toMagicBytes("fmt "));
const DATA = requireValue(toMagicBytes("data"));
const SFBK = requireValue(toMagicBytes("sfbk"));
const LIST = requireValue(toMagicBytes("LIST"));
const PDTA = requireValue(toMagicBytes("pdta"));
const SHDR = requireValue(toMagicBytes("shdr"));
const MTHD = requireValue(toMagicBytes("MThd"));
const MTRK = requireValue(toMagicBytes("MTrk"));

// WAV の長さの上限（3.2。sfx・voice は 30 秒、broadcast は 300 秒）
const SHORT_CUE_SECONDS: ElapsedSeconds = requireValue(toElapsedSeconds(30));
const BROADCAST_SECONDS: ElapsedSeconds = requireValue(toElapsedSeconds(300));
// 放送曲の読み込みの期限（3.2。仮の値）。呼ぶ側が渡さないときに使う
const DEFAULT_BROADCAST_TIMEOUT: TimeoutMs = requireValue(toTimeoutMs(60000));

class MalformedAsset extends Error {}

function bytesStartWith(data: Uint8Array, magic: MagicBytes) {
  if (data.byteLength < magic.length) return false;
  for (let i = 0; i < magic.length; i++) {
    if (data[i] !== magic.charCodeAt(i)) return false;
  }
  return true;
}

export function startsWithAscii(buf: ArrayBuffer, magic: MagicBytes) {
  return bytesStartWith(new Uint8Array(buf), magic);
}

type ChunkLayout = "riff" | "midi";

/** チャンク（4 バイトの種別 + 4 バイトの長さ + 本文）を順にたどり、種別が wanted の本文を返す。範囲を超える長さは MalformedAsset。 */
function* chunkBodies(data: Uint8Array, wanted: MagicBytes, layout: ChunkLayout): Generator<Uint8Array> {
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const littleEndian = layout === "riff";
  let pos = 0;
  while (pos + 8 <= data.byteLength) {
    const size = view.getUint32(pos + 4, littleEndian);
    const start = pos + 8;
    const end = start + size;
    if (end > data.byteLength) throw new MalformedAsset();
    if (bytesStartWith(data.subarray(pos, pos + 4), wanted)) yield data.subarray(start, end);
    pos = end + (layout === "riff" ? size & 1 : 0);
  }
}

function soundfontWithinLimits(buf: ArrayBuffer) {
  const data = new Uint8Array(buf);
  if (!bytesStartWith(data, RIFF)) return false;
  // sfbk 形式でない RIFF は、ここでは上限を数えられない。登録に失敗すれば C-27 が代替にする（SE-04）。内容のハッシュは通っている
  if (data.byteLength < 12 || !bytesStartWith(data.subarray(8), SFBK)) return true;
  const riffSize = new DataView(buf).getUint32(4, true);
  if (8 + riffSize > data.byteLength) return false;
  const form = data.subarray(8, 8 + riffSize);
  for (const list of chunkBodies(form.subarray(4), LIST, "riff")) {
    if (!bytesStartWith(list, PDTA)) continue;
    for (const shdr of chunkBodies(list.subarray(4), SHDR, "riff")) {
      if (shdr.byteLength === 0 || shdr.byteLength % SHDR_ITEM_BYTES !== 0) return false;
      return shdr.byteLength / SHDR_ITEM_BYTES <= SOUNDFONT_SAMPLE_LIMIT;
    }
  }
  return false;
}

/**
 * MIDI の構造（3.2「MIDI のイベント数の数え方」）。MThd から MTrk を 1 回だけ走査し、イベントの合計を数える。
 * 数が上限を超えた時点で止める。壊れていれば false（例外は投げない）。
 */
function midiWithinLimits(buf: ArrayBuffer) {
  const data = new Uint8Array(buf);
  const view = new DataView(buf);
  if (data.byteLength < 14 || !bytesStartWith(data, MTHD)) return false;
  const headLen = view.getUint32(4, false);
  if (headLen < 6 || 8 + headLen > data.byteLength) return false;
  const declared = view.getUint16(10, false);
  if (declared < 1 || declared > MIDI_TRACK_LIMIT) return false;

  let tracks = 0;
  let events = 0;
  let pos = 8 + headLen;
  while (pos < data.byteLength) {
    if (data.byteLength - pos < 8) return false;
    const size = view.getUint32(pos + 4, false);
    const start = pos + 8;
    if (start + size > data.byteLength) return false;
    if (bytesStartWith(data.subarray(pos, pos + 4), MTRK)) {
      tracks += 1;
      if (tracks > declared) return false;
      const end = start + size;
      let p = start;
      let running = -1; // 直前のチャンネルメッセージの状態。-1 は無い
      let endOfTrack = false;
      // 可変長の値。4 バイトを超える、または範囲を超えるときは -1
      const vlq = () => {
        let value = 0;
        for (let i = 0; i < 4; i++) {
          if (p >= end) return -1;
          const b = data[p] ?? 0;
          p += 1;
          value = value * 128 + (b & 0x7f);
          if ((b & 0x80) === 0) return value;
        }
        return -1;
      };
      while (p < end) {
        if (vlq() < 0) return false;
        if (p >= end) return false;
        let status = data[p] ?? 0;
        if (status >= 0x80) {
          p += 1;
        } else {
          if (running < 0) return false; // 直前の状態が無いランニングステータス
          status = running;
        }
        events += 1;
        if (events > MIDI_EVENT_LIMIT) return false;
        if (status === 0xff) {
          if (p >= end) return false;
          const type = data[p] ?? 0;
          p += 1;
          const len = vlq();
          if (len < 0 || p + len > end) return false;
          p += len;
          running = -1;
          if (type === 0x2f) endOfTrack = true;
        } else if (status === 0xf0 || status === 0xf7) {
          const len = vlq();
          if (len < 0 || p + len > end) return false;
          p += len;
          running = -1;
        } else if (status >= 0x80 && status < 0xf0) {
          const n = (status & 0xf0) === 0xc0 || (status & 0xf0) === 0xd0 ? 1 : 2;
          if (p + n > end) return false;
          p += n;
          running = status;
        } else {
          return false; // 未定義の状態バイト
        }
      }
      if (!endOfTrack) return false;
    }
    pos = start + size;
  }
  return tracks === declared;
}

function playlistWithinLimits(buf: ArrayBuffer) {
  const parsed = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(buf));
  if (!Array.isArray(parsed) || parsed.length > PLAYLIST_NAME_LIMIT) return false;
  return parsed.every((entry) => typeof entry === "string" && toAssetName(entry) !== null);
}

/**
 * WAV の形と長さ（3.2「音声素材（WAV）の形と長さ」）。デコードはせず、ヘッダーと本文の大きさから長さを求める。
 * 宣言が実際より大きい・形が合わない・上限（秒数）を 1 サンプルフレームでも超える場合は false。
 */
function wavWithinLength(buf: ArrayBuffer, maxSeconds: ElapsedSeconds) {
  const data = new Uint8Array(buf);
  const view = new DataView(buf);
  if (data.byteLength < 12 || !bytesStartWith(data, RIFF) || !bytesStartWith(data.subarray(8), WAVE)) return false;
  const riffEnd = 8 + view.getUint32(4, true);
  if (riffEnd > data.byteLength) return false;

  let pos = 12;
  let chunks = 0;
  let fmtSeen = false;
  let dataSeen = false;
  let rate = 0;
  let align = 0;
  let dataLen = 0;
  while (pos + 8 <= riffEnd) {
    chunks += 1;
    if (chunks > WAV_CHUNK_LIMIT) return false;
    const size = view.getUint32(pos + 4, true);
    const body = pos + 8;
    if (body + size > riffEnd) return false;
    if (bytesStartWith(data.subarray(pos, pos + 4), FMT)) {
      if (fmtSeen || dataSeen || size < 16) return false;
      const tag = view.getUint16(body, true);
      const channels = view.getUint16(body + 2, true);
      const sampleRate = view.getUint32(body + 4, true);
      const byteRate = view.getUint32(body + 8, true);
      const blockAlign = view.getUint16(body + 12, true);
      const bits = view.getUint16(body + 14, true);
      if (tag !== 1 || bits !== 16) return false;
      if (channels !== 1 && channels !== 2) return false;
      if (sampleRate !== 44100 && sampleRate !== 48000) return false;
      if (blockAlign !== channels * 2 || byteRate !== sampleRate * blockAlign) return false;
      fmtSeen = true;
      rate = sampleRate;
      align = blockAlign;
    } else if (bytesStartWith(data.subarray(pos, pos + 4), DATA)) {
      if (!fmtSeen || dataSeen) return false;
      // 宣言が実際より小さければ宣言の範囲だけを使う。宣言の範囲は上で riffEnd の内側と確かめている
      if (size === 0 || size % align !== 0) return false;
      dataSeen = true;
      dataLen = size;
    }
    pos = body + size + (size & 1);
  }
  if (!fmtSeen || !dataSeen) return false;
  return dataLen <= maxSeconds * rate * align;
}

/** 素材の種類ごとの構造の上限。sfx・voice・broadcast は WAV の形と長さ、midi は MIDI のイベント数。 */
function structureWithinLimits(kind: AssetKind, buf: ArrayBuffer) {
  try {
    switch (kind) {
      case "soundfont":
        return soundfontWithinLimits(buf);
      case "midi":
        return midiWithinLimits(buf);
      case "playlist":
        return playlistWithinLimits(buf);
      case "sfx":
      case "voice":
        return wavWithinLength(buf, SHORT_CUE_SECONDS);
      case "broadcast":
        return wavWithinLength(buf, BROADCAST_SECONDS);
      default:
        return false;
    }
  } catch {
    return false;
  }
}

export interface AssetConfig {
  /** 検査を通った取得先（main.ts が toAssetOriginFor で作る）。 */
  readonly assetOrigin: AssetOrigin;
}

export interface AssetLoaderDeps {
  /** 素材の一覧。ビルドが作る。これだけが正で、素材の取得先には置かない。 */
  readonly manifest: AssetManifest;
  readonly pageOrigin: WebOrigin;
  /** `/config.json` の中身。読めなければ null。 */
  readonly config: AssetConfig | null;
  readonly fetch: typeof fetch;
  readonly digest: (bytes: ArrayBuffer) => Promise<ContentHash>;
  readonly loadTimeoutMs: TimeoutMs;
  /** 放送曲（broadcast）だけの読み込みの期限。省略時は 60000 ms（3.2 の仮の値）。 */
  readonly broadcastLoadTimeoutMs?: TimeoutMs;
}

export interface AssetLoader {
  fetchAsset(kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult>;
}

interface AssetTarget {
  readonly origin: URL;
  readonly credentials: RequestCredentials | undefined;
}

/** SHA-256 を計算する。`crypto.subtle` が使えない環境では例外（呼ぶ側が使えない素材として扱う）。 */
export async function digestSha256(bytes: ArrayBuffer): Promise<ContentHash> {
  const out = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  const hash = toContentHash(Array.from(out, (b) => b.toString(16).padStart(2, "0")).join(""));
  if (hash === null) throw new Error("ハッシュを作れなかった");
  return hash;
}

export function createAssetLoader(deps: AssetLoaderDeps): AssetLoader {
  /** 取得先を 1 回だけ決める。使えなければ null（SE-13）。 */
  const resolveTarget = (): AssetTarget | null => {
    const configured: RawPayload = deps.config?.assetOrigin;
    if (typeof configured !== "string") return null;
    const raw = configured;
    let origin: URL;
    try {
      origin = new URL(raw);
    } catch {
      return null;
    }
    const plain =
      raw === origin.origin && origin.pathname === "/" && origin.search === "" && origin.hash === "" && origin.username === "" && origin.password === "";
    if (!plain) return null;

    // ページと同じオリジンは照合を通さない。ローカルの開発サーバーに限り http でもよい
    if (raw === String(deps.pageOrigin)) {
      return origin.protocol === "http:" || toAssetOrigin(raw) !== null ? { origin, credentials: undefined } : null;
    }
    if (toAssetOrigin(raw) === null) return null;
    let pageUrl: URL;
    try {
      pageUrl = new URL(deps.pageOrigin);
    } catch {
      return null;
    }
    const pageHost = pageUrl.hostname;
    const allowedHost = pageHost.startsWith("stg.") ? `assets-stg.${pageHost.slice("stg.".length)}` : `assets.${pageHost}`;
    if (origin.hostname !== allowedHost) return null;
    return { origin, credentials: allowedHost.startsWith("assets-stg.") ? "include" : undefined };
  };
  const target = resolveTarget();

  const load = async (
    kind: AssetKind,
    name: AssetName,
    magic: MagicBytes,
    entry: AssetEntry,
    found: AssetTarget,
    signal: AbortSignal,
  ): Promise<AssetResult> => {
    const fail: AssetResult = { usable: false, kind };
    const limit = Math.min(KIND_BYTE_LIMIT[kind], entry.bytes);
    const init: RequestInit = found.credentials === undefined ? { signal } : { signal, credentials: found.credentials };
    const res = await deps.fetch(`${found.origin.origin}/${name}`, init);
    if (!res.ok) return fail;
    const declared = res.headers.get("content-length");
    if (declared !== null && Number(declared) > limit) {
      await res.body?.cancel().catch(() => undefined);
      return fail;
    }

    // 本文を読みながら数え、上限を超えた時点で読みを打ち切る（宣言が無い・嘘の場合を含む）
    const readLimited = async (): Promise<ArrayBuffer | null> => {
      if (res.body === null) {
        const whole = await res.arrayBuffer();
        return whole.byteLength > limit ? null : whole;
      }
      const reader = res.body.getReader();
      const chunks: Uint8Array[] = [];
      let total = 0;
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        total += value.byteLength;
        if (total > limit) {
          await reader.cancel().catch(() => undefined);
          return null;
        }
        chunks.push(value);
      }
      const out = new Uint8Array(total);
      let at = 0;
      for (const chunk of chunks) {
        out.set(chunk, at);
        at += chunk.byteLength;
      }
      return out.buffer;
    };
    const buf = await readLimited();
    if (buf === null || signal.aborted) return fail;
    if (!startsWithAscii(buf, magic)) return fail;
    const actual = await deps.digest(buf);
    if (signal.aborted || actual !== entry.hash) return fail;
    if (!structureWithinLimits(kind, buf)) return fail;
    return { usable: true, kind, bytes: buf };
  };

  const fetchAsset = async (kind: AssetKind, name: AssetName, magic: MagicBytes): Promise<AssetResult> => {
    const fail: AssetResult = { usable: false, kind };
    if (target === null) return fail;
    const checked = typeof name === "string" ? toAssetName(name) : null;
    if (checked === null || !Object.hasOwn(deps.manifest, checked)) return fail;
    const entry = deps.manifest[checked];
    if (entry === undefined) return fail;

    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const limitMs = kind === "broadcast" ? (deps.broadcastLoadTimeoutMs ?? DEFAULT_BROADCAST_TIMEOUT) : deps.loadTimeoutMs;
    const timeout = new Promise<AssetResult>((resolve) => {
      timer = setTimeout(() => {
        controller.abort();
        resolve(fail);
      }, limitMs);
    });
    try {
      return await Promise.race([load(kind, checked, magic, entry, target, controller.signal).catch(() => fail), timeout]);
    } finally {
      clearTimeout(timer);
    }
  };

  return { fetchAsset };
}
