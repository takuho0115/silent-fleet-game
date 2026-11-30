// C-26 素材の取得（docs/detailed-design/web-audio-music.md 3.2）。
// 取得先の決定、大きさの上限、先頭バイト、内容の SHA-256、構造の上限をここで確かめる。呼ぶ側は URL を渡さず、確認も任せない。
// どこで落ちても usable: false を返し、例外を投げない。

import { toAssetName, toAssetOrigin, toContentHash, toMagicBytes } from "../logic/types";
import type { AssetKind, AssetName, AssetResult, ContentHash, MagicBytes } from "../logic/types";

// 測る前の仮の値（U-WM-01・U-WM-11）。値が変わったらここだけ直す
const KIND_BYTE_LIMIT = {
  soundfont: 256 * 1024 * 1024,
  midi: 4 * 1024 * 1024,
  playlist: 64 * 1024,
  sfx: 4 * 1024 * 1024,
  voice: 4 * 1024 * 1024,
  broadcast: 32 * 1024 * 1024,
};
const SOUNDFONT_SAMPLE_LIMIT = 4096;
const SHDR_ITEM_BYTES = 46;
const MIDI_TRACK_LIMIT = 64;
const MIDI_EVENT_LIMIT = 500000;
const PLAYLIST_NAME_LIMIT = 32;

function requireValue<T>(value: T | null): T {
  if (value === null) throw new Error("定数の検査に通らなかった");
  return value;
}
const RIFF = requireValue(toMagicBytes("RIFF"));
const SFBK = requireValue(toMagicBytes("sfbk"));
const LIST = requireValue(toMagicBytes("LIST"));
const PDTA = requireValue(toMagicBytes("pdta"));
const SHDR = requireValue(toMagicBytes("shdr"));
const MTHD = requireValue(toMagicBytes("MThd"));
const MTRK = requireValue(toMagicBytes("MTrk"));

class MalformedAsset extends Error {}

function bytesStartWith(data: Uint8Array, magic: MagicBytes) {
  if (data.byteLength < magic.length) return false;
  for (let i = 0; i < magic.length; i++) {
    if (data[i] !== magic.charCodeAt(i)) return false;
  }
  return true;
}

// primitive-ok: 既存の呼び出し（プロトタイプのテスト）が文字列のまま渡す
export function startsWithAscii(buf: ArrayBuffer, magic: string) {
  const checked = toMagicBytes(magic);
  return checked !== null && bytesStartWith(new Uint8Array(buf), checked);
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

/** トラックのイベント数を数える。running status と可変長の長さをたどり、壊れていれば MalformedAsset。 */
function countTrackEvents(track: Uint8Array) {
  let pos = 0;
  let events = 0;
  let running = 0;
  const readVlq = () => {
    let value = 0;
    for (let i = 0; i < 4; i++) {
      const b = track[pos];
      if (b === undefined) throw new MalformedAsset();
      pos += 1;
      value = (value << 7) | (b & 0x7f);
      if ((b & 0x80) === 0) return value;
    }
    throw new MalformedAsset();
  };
  while (pos < track.byteLength) {
    readVlq();
    let status = track[pos];
    if (status === undefined) throw new MalformedAsset();
    if (status >= 0x80) {
      pos += 1;
    } else {
      if (running === 0) throw new MalformedAsset();
      status = running;
    }
    if (status === 0xff) {
      pos += 1;
      const metaLength = readVlq();
      pos += metaLength;
      running = 0;
    } else if (status === 0xf0 || status === 0xf7) {
      const sysexLength = readVlq();
      pos += sysexLength;
      running = 0;
    } else {
      running = status;
      const kind = status & 0xf0;
      pos += kind === 0xc0 || kind === 0xd0 ? 1 : 2;
    }
    if (pos > track.byteLength) throw new MalformedAsset();
    events += 1;
  }
  return events;
}

function midiWithinLimits(buf: ArrayBuffer) {
  const data = new Uint8Array(buf);
  let headerSeen = false;
  for (const header of chunkBodies(data, MTHD, "midi")) {
    if (header.byteLength < 6) return false;
    const declared = new DataView(header.buffer, header.byteOffset, header.byteLength).getUint16(2, false);
    if (declared > MIDI_TRACK_LIMIT) return false;
    headerSeen = true;
    break;
  }
  if (!headerSeen) return false;
  let tracks = 0;
  let events = 0;
  for (const track of chunkBodies(data, MTRK, "midi")) {
    tracks += 1;
    if (tracks > MIDI_TRACK_LIMIT) return false;
    events += countTrackEvents(track);
    if (events > MIDI_EVENT_LIMIT) return false;
  }
  return true;
}

function playlistWithinLimits(buf: ArrayBuffer) {
  const parsed = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(buf));
  if (!Array.isArray(parsed) || parsed.length > PLAYLIST_NAME_LIMIT) return false;
  return parsed.every((entry) => typeof entry === "string" && toAssetName(entry) !== null);
}

/** 素材の種類ごとの構造の上限。sfx・voice・broadcast は素材の形の確定待ち（U-01・U-02）で、大きさの上限だけを見る。 */
function structureWithinLimits(kind: AssetKind, buf: ArrayBuffer) {
  try {
    switch (kind) {
      case "soundfont":
        return soundfontWithinLimits(buf);
      case "midi":
        return midiWithinLimits(buf);
      case "playlist":
        return playlistWithinLimits(buf);
      default:
        return true;
    }
  } catch {
    return false;
  }
}

interface ManifestEntry {
  readonly hash: ContentHash;
  // primitive-ok: 型定義に 素材の大きさ（ByteLimit）の型が無い
  readonly bytes: number;
}

export interface AssetConfig {
  // primitive-ok: 型定義に 未検証の取得先（/config.json の値）の型が無い
  readonly assetOrigin: string;
}

export interface AssetLoaderDeps {
  /** 素材の一覧。ビルドが作る。これだけが正で、素材の取得先には置かない。 */
  readonly manifest: Readonly<Record<AssetName, ManifestEntry>>;
  // primitive-ok: 型定義に ページのオリジンの型が無い
  readonly pageOrigin: string;
  /** `/config.json` の中身。読めなければ null。 */
  readonly config: AssetConfig | null;
  readonly fetch: typeof fetch;
  readonly digest: (bytes: ArrayBuffer) => Promise<ContentHash>;
  // primitive-ok: 型定義に LoadTimeoutMs の型が無い
  readonly loadTimeoutMs: number;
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
    const raw = deps.config?.assetOrigin;
    if (typeof raw !== "string") return null;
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
    if (raw === deps.pageOrigin) {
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
    entry: ManifestEntry,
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
    const timeout = new Promise<AssetResult>((resolve) => {
      timer = setTimeout(() => {
        controller.abort();
        resolve(fail);
      }, deps.loadTimeoutMs);
    });
    try {
      return await Promise.race([load(kind, checked, magic, entry, target, controller.signal).catch(() => fail), timeout]);
    } finally {
      clearTimeout(timer);
    }
  };

  return { fetchAsset };
}
