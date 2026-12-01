// C-26 音の基盤の素材取得（web/audio/assets.ts）のテスト。担当は web-audio-music。
// 出典: docs/detailed-design/web-audio-music.md 3.1（値の型）、3.2（fetchAsset の検査の順序・種類ごとの上限・取得先の決め方・SE-13）、4 章 T-WM-02・03・11。
// 関連 AC: AC-005・AC-006・AC-081。SR-006（内容の照合）・SR-025（名前）・SR-026（上限）・SR-027（取得先）。
// 既存のプロトタイプのテスト（startsWithAscii）は、ここへ取り込んだ。
//
// 実装が足す公開物（このテストが仕様）:
//   web/logic/types.ts: toAssetName / toContentHash / toMagicBytes / toAssetOrigin（形に合わなければ null）と、型 AssetKind・AssetName・ContentHash・MagicBytes・AssetOrigin・AssetResult
//     AssetKind = "soundfont" | "midi" | "playlist" | "sfx" | "voice" | "broadcast"
//     AssetResult = { usable: true; kind: AssetKind; bytes: ArrayBuffer } | { usable: false; kind: AssetKind }
//   web/audio/assets.ts: startsWithAscii(bytes, magic)（既存）、createAssetLoader(deps): { fetchAsset(kind, name, magic): Promise<AssetResult> }
//     deps = { manifest: Record<AssetName, { hash: ContentHash; bytes: number }>（素材の一覧。ビルドが作る。これだけが正）,
//              pageOrigin: string, config: { assetOrigin: string } | null（/config.json の中身。読めなければ null）,
//              fetch, digest(bytes) → 64 文字の小文字 16 進（SHA-256）, now, loadTimeoutMs }
//   名前は AssetName の形だけ（`/`・`..`・`:` を含まない）。曲名は素材の名前なので、ディレクトリを持たない平らな名前にする。
// 上限の値（仮の値。U-WM-01・U-WM-11 で測って決める）は、下の LIMITS にまとめた。値が変わったらここだけ直す。

import { describe, it, expect, vi, afterEach } from "vitest";
import fc from "fast-check";
import { createAssetLoader, startsWithAscii } from "./assets";
import { toAssetName, toAssetOrigin, toContentHash, toMagicBytes } from "../logic/types";
import type { AssetKind, AssetName } from "../logic/types";

const LIMITS = {
  soundfontBytes: 256 * 1024 * 1024,
  soundfontSamples: 4096,
  midiTracks: 64,
  playlistNames: 32,
} as const;

function must<T>(v: T | null): T {
  if (v === null) throw new Error("テストの前提の値を作れなかった");
  return v;
}
function bytes(s: string): ArrayBuffer {
  return new TextEncoder().encode(s).buffer as ArrayBuffer;
}

describe("startsWithAscii（プロトタイプから引き継ぎ。先頭バイトの確認）", () => {
  it("先頭バイトが一致すれば true", () => {
    expect(startsWithAscii(bytes("RIFF....sfbk"), must(toMagicBytes("RIFF")))).toBe(true);
  });
  it("index.html が返ってきた場合は false", () => {
    expect(startsWithAscii(bytes("<!doctype html>"), must(toMagicBytes("RIFF")))).toBe(false);
  });
  it("短すぎるデータは false", () => {
    expect(startsWithAscii(bytes("RI"), must(toMagicBytes("RIFF")))).toBe(false);
  });
  it("ちょうど同じ長さで一致すれば true（境界値）", () => {
    expect(startsWithAscii(bytes("RIFF"), must(toMagicBytes("RIFF")))).toBe(true);
  });
});

describe("値の生成関数（3.1）", () => {
  it.each(["sf.sf2", "list.json", "track1.mid", "a-b_c.d"])("AssetName: %s は作れる", (name) => {
    expect(toAssetName(name)).not.toBeNull();
  });

  it.each(["../x", "a/../b", "sf:x", "/abs", "a/b", "..", "", "a..b"])("AssetName: %j は作れない（null）", (name) => {
    expect(toAssetName(name)).toBeNull();
  });

  it("ContentHash: 64 文字の小文字 16 進だけ", () => {
    expect(toContentHash("a".repeat(64))).not.toBeNull();
    expect(toContentHash("0123456789abcdef".repeat(4))).not.toBeNull();
    expect(toContentHash("a".repeat(63))).toBeNull();
    expect(toContentHash("a".repeat(65))).toBeNull();
    expect(toContentHash("A".repeat(64))).toBeNull();
    expect(toContentHash("g".repeat(64))).toBeNull();
    expect(toContentHash("")).toBeNull();
  });

  it("MagicBytes: 1 文字以上の ASCII 文字列だけ", () => {
    expect(toMagicBytes("RIFF")).not.toBeNull();
    expect(toMagicBytes("M")).not.toBeNull();
    expect(toMagicBytes("")).toBeNull();
    expect(toMagicBytes("日本")).toBeNull();
  });

  it("AssetOrigin: HTTPS のオリジン 1 つだけ", () => {
    expect(toAssetOrigin("https://assets.example")).not.toBeNull();
  });

  it.each([
    "https://assets.example/path",
    "https://assets.example/?q=1",
    "https://user:pw@assets.example",
    "https://assets.example:8443",
    "http://assets.example",
    "assets.example",
    "",
  ])("AssetOrigin: %j は形に合わず null（生成関数は例外を投げない）", (origin) => {
    expect(() => toAssetOrigin(origin)).not.toThrow();
    expect(toAssetOrigin(origin)).toBeNull();
  });

  // 出典: 3.1「AssetName は / ・ .. ・ : を含まない」（SR-025）。値域: 任意の文字列
  it("プロパティ[SR-025]: 任意の文字列から作れた AssetName は / .. : を含まない", () => {
    fc.assert(
      fc.property(fc.string(), (s) => {
        const n = toAssetName(s);
        if (n === null) return true;
        return !s.includes("/") && !s.includes("..") && !s.includes(":");
      }),
    );
  });

  // 出典: 3.1「AssetOrigin は HTTPS のオリジン 1 つ（パス・クエリ・認証情報を含まない）」（RL-10、SR-027）。値域: 任意の URL
  it("プロパティ[SR-027]: 任意の URL から作れた AssetOrigin は、HTTPS でパス・クエリ・認証情報・ポートを持たない", () => {
    fc.assert(
      fc.property(fc.webUrl(), (u) => {
        const o = toAssetOrigin(u);
        if (o === null) return true;
        const url = new URL(String(o));
        return url.protocol === "https:" && url.pathname === "/" && url.search === "" && url.username === "" && url.password === "" && url.port === "";
      }),
    );
  });

  // 出典: 3.1「ContentHash は 64 文字の小文字 16 進」。値域: 任意の 16 進 64 文字は作れ、1 文字でも外れれば作れない
  it("プロパティ[SR-006]: 小文字 16 進の 64 文字は必ず作れる", () => {
    fc.assert(fc.property(fc.stringMatching(/^[0-9a-f]{64}$/), (s) => toContentHash(s) !== null));
  });
});

// --- fetchAsset ---

const PAGE_ORIGIN = "https://game.example";
const ASSET_ORIGIN = "https://assets.game.example"; // ページ game.example の許可先（assets.<base>）
const HASH_OK = "a".repeat(64);
const SF = must(toAssetName("sf.sf2"));
const RIFF = must(toMagicBytes("RIFF"));
const SF_BODY = "RIFFxxxxxxxxxxxx"; // 16 バイト

interface FakeResponse {
  ok: boolean;
  status: number;
  headers: { get(name: string): string | null };
  body: ReadableStream<Uint8Array> | null;
  arrayBuffer(): Promise<ArrayBuffer>;
}
type FetchLike = (url: string, init?: { credentials?: "include" | "same-origin"; signal?: AbortSignal }) => Promise<FakeResponse>;

function okResponse(body: string, contentLength: string | null = String(body.length)): FakeResponse {
  const buf = bytes(body);
  return { ok: true, status: 200, headers: { get: () => contentLength }, body: null, arrayBuffer: async () => buf };
}

function manifestFor(entries: ReadonlyArray<readonly [string, number]>): Record<string, { hash: ReturnType<typeof must>; bytes: number }> {
  const m: Record<string, { hash: ReturnType<typeof must>; bytes: number }> = {};
  for (const [name, size] of entries) m[name] = { hash: must(toContentHash(HASH_OK)), bytes: size };
  return m;
}

interface Opts {
  fetch?: FetchLike;
  digest?: (b: ArrayBuffer) => Promise<string>;
  manifest?: Record<string, { hash: ReturnType<typeof must>; bytes: number }>;
  pageOrigin?: string;
  config?: { assetOrigin: string } | null;
  loadTimeoutMs?: number;
  broadcastLoadTimeoutMs?: number; // 放送曲（broadcast）だけの期限。仮の値 60000（3.2）
}

function makeLoader(o: Opts = {}) {
  const fetch: FetchLike = o.fetch ?? (vi.fn(async () => okResponse(SF_BODY)) as unknown as FetchLike);
  const digest = o.digest ?? vi.fn(async () => HASH_OK);
  const loader = createAssetLoader({
    manifest: (o.manifest ?? manifestFor([["sf.sf2", SF_BODY.length]])) as never,
    pageOrigin: o.pageOrigin ?? PAGE_ORIGIN,
    config: o.config === undefined ? { assetOrigin: ASSET_ORIGIN } : o.config,
    fetch: fetch as never,
    digest,
    now: () => 0,
    loadTimeoutMs: o.loadTimeoutMs ?? 20000,
    broadcastLoadTimeoutMs: o.broadcastLoadTimeoutMs ?? 60000,
  } as never);
  return { loader, fetch, digest };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("fetchAsset 正常系（3.2）", () => {
  it("AC-005 一覧にあり、先頭バイト・大きさ・ハッシュが合えば usable: true で本文を返す", async () => {
    const { loader } = makeLoader();
    const r = await loader.fetchAsset("soundfont", SF, RIFF);
    expect(r).toMatchObject({ usable: true, kind: "soundfont" });
    expect(r.usable && new TextDecoder().decode(r.bytes)).toBe(SF_BODY);
  });

  it("URL は「取得先 + 素材の名前」で C-26 が組み立てる（呼ぶ側は URL を渡さない）", async () => {
    const fetch = vi.fn(async () => okResponse(SF_BODY));
    await makeLoader({ fetch: fetch as unknown as FetchLike }).loader.fetchAsset("soundfont", SF, RIFF);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(String((fetch.mock.calls[0] as unknown[])[0])).toBe(`${ASSET_ORIGIN}/sf.sf2`);
  });

  it("宣言の大きさ（Content-Length）がちょうど一覧の大きさなら通る（境界値）", async () => {
    const { loader } = makeLoader({ fetch: vi.fn(async () => okResponse(SF_BODY, "16")) as unknown as FetchLike });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(true);
  });

  it("Content-Length が無い応答も、実際の大きさが一覧と同じなら通る", async () => {
    const { loader } = makeLoader({ fetch: vi.fn(async () => okResponse(SF_BODY, null)) as unknown as FetchLike });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(true);
  });
});

describe("fetchAsset 異常系（どこで落ちても usable: false。例外を投げない）", () => {
  it("T-WM-02 AC-006 ステータスが 404 なら usable: false（ハッシュは計算しない）", async () => {
    const fetch = vi.fn(async () => ({ ok: false, status: 404, headers: { get: () => null }, body: null, arrayBuffer: async () => new ArrayBuffer(0) }));
    const { loader, digest } = makeLoader({ fetch: fetch as unknown as FetchLike });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(digest).not.toHaveBeenCalled();
  });

  it("ネットワークの失敗（fetch が reject）でも例外を投げず usable: false", async () => {
    const { loader } = makeLoader({ fetch: vi.fn(async () => Promise.reject(new TypeError("network"))) as unknown as FetchLike });
    await expect(loader.fetchAsset("soundfont", SF, RIFF)).resolves.toMatchObject({ usable: false, kind: "soundfont" });
  });

  it("T-WM-03 AC-006 先頭バイトが magic と違う（HTML が返る）なら usable: false（ハッシュは計算しない）", async () => {
    const html = "<!doctype html>"; // 15 バイト
    const { loader, digest } = makeLoader({
      fetch: vi.fn(async () => okResponse(html)) as unknown as FetchLike,
      manifest: manifestFor([["sf.sf2", html.length]]),
    });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(digest).not.toHaveBeenCalled();
  });

  it("AC-081 宣言の Content-Length が種類の上限を超えたら、本文を読まずに止める", async () => {
    const arrayBuffer = vi.fn(async () => new ArrayBuffer(0));
    const res = { ok: true, status: 200, headers: { get: () => String(LIMITS.soundfontBytes + 1) }, body: null, arrayBuffer };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(arrayBuffer).not.toHaveBeenCalled();
  });

  it("AC-081 宣言の Content-Length が一覧の大きさを超えたら（上限未満でも）、本文を読まずに止める", async () => {
    const arrayBuffer = vi.fn(async () => bytes(SF_BODY));
    const res = { ok: true, status: 200, headers: { get: () => "17" }, body: null, arrayBuffer };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(arrayBuffer).not.toHaveBeenCalled();
  });

  // 3.2 の表 3: 宣言が無い（または嘘）のとき、読みながら数えて、超えた時点で読みを打ち切る
  it("AC-081 宣言が無く、実際の本文が一覧の大きさを超えたら、読みを打ち切って usable: false", async () => {
    let pulled = 0;
    const body = new ReadableStream<Uint8Array>({
      pull(controller) {
        pulled += 1;
        if (pulled > 10) {
          controller.close();
          return;
        }
        controller.enqueue(new Uint8Array(10).fill(82)); // 10 バイトずつ。一覧の大きさは 16 バイト
      },
    });
    const res = { ok: true, status: 200, headers: { get: () => null }, body, arrayBuffer: async () => new ArrayBuffer(0) };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(pulled).toBeLessThan(10); // 最後まで読まない
  });

  it("AC-006 内容の SHA-256 が一覧と違えば usable: false", async () => {
    const { loader } = makeLoader({ digest: async () => "f".repeat(64) });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
  });

  it("crypto.subtle が使えない環境（ハッシュの計算が例外）では、素材を使えないものとして usable: false", async () => {
    const { loader } = makeLoader({
      digest: async () => {
        throw new Error("no subtle");
      },
    });
    await expect(loader.fetchAsset("soundfont", SF, RIFF)).resolves.toMatchObject({ usable: false });
  });

  // T-WM-11 / SR-025: 形に合わない名前・一覧に無い名前は通信しない
  it.each(["../x", "a/../b", "sf:x", "/abs", "nope.sf2"])("T-WM-11 名前 %s は通信せず usable: false", async (bad) => {
    const { loader, fetch } = makeLoader();
    const r = await loader.fetchAsset("soundfont", bad as unknown as AssetName, RIFF);
    expect(r.usable).toBe(false);
    expect(fetch).not.toHaveBeenCalled();
  });

  it("AC-081 期限（LoadTimeoutMs）内に終わらなければ中断して usable: false（時間切れ後の応答は使わない）", async () => {
    vi.useFakeTimers();
    const fetch = vi.fn(() => new Promise<never>(() => {})) as unknown as FetchLike;
    const { loader } = makeLoader({ fetch, loadTimeoutMs: 20000 });
    const pending = loader.fetchAsset("soundfont", SF, RIFF);
    await vi.advanceTimersByTimeAsync(19999);
    let settled = false;
    void pending.then(() => {
      settled = true;
    });
    await Promise.resolve();
    expect(settled).toBe(false); // 期限の 1 ミリ秒前はまだ待つ（境界値）
    await vi.advanceTimersByTimeAsync(1);
    await expect(pending).resolves.toMatchObject({ usable: false, kind: "soundfont" });
  });

  it("時間切れのあとで応答が届いても、結果は usable: false のまま", async () => {
    vi.useFakeTimers();
    let release: (r: FakeResponse) => void = () => {};
    const fetch = vi.fn(() => new Promise<FakeResponse>((resolve) => (release = resolve))) as unknown as FetchLike;
    const { loader } = makeLoader({ fetch, loadTimeoutMs: 1000 });
    const pending = loader.fetchAsset("soundfont", SF, RIFF);
    await vi.advanceTimersByTimeAsync(1000);
    release(okResponse(SF_BODY));
    await expect(pending).resolves.toMatchObject({ usable: false });
  });
});

describe("fetchAsset 種類ごとの構造の上限（3.2 の表。値は仮。U-WM-11）", () => {
  // 最小の SoundFont: RIFF/sfbk の中に LIST/pdta があり、その中の shdr（項目 1 つ 46 バイト）の数を数える
  function soundfont(records: number, itemSize = 46): ArrayBuffer {
    const u32 = (n: number): number[] => [n & 255, (n >> 8) & 255, (n >> 16) & 255, (n >>> 24) & 255];
    const ascii = (s: string): number[] => [...s].map((c) => c.charCodeAt(0));
    const shdrBody = new Array<number>(records * itemSize).fill(0);
    const shdr = [...ascii("shdr"), ...u32(shdrBody.length), ...shdrBody];
    const pdta = [...ascii("pdta"), ...shdr];
    const list = [...ascii("LIST"), ...u32(pdta.length), ...pdta];
    const riff = [...ascii("sfbk"), ...list];
    return new Uint8Array([...ascii("RIFF"), ...u32(riff.length), ...riff]).buffer as ArrayBuffer;
  }
  async function loadSoundfont(buf: ArrayBuffer) {
    const res: FakeResponse = { ok: true, status: 200, headers: { get: () => String(buf.byteLength) }, body: null, arrayBuffer: async () => buf };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike, manifest: manifestFor([["sf.sf2", buf.byteLength]]) });
    return loader.fetchAsset("soundfont", SF, RIFF);
  }

  it("soundfont: サンプル数が上限ちょうど（4096）なら通る", async () => {
    expect((await loadSoundfont(soundfont(LIMITS.soundfontSamples))).usable).toBe(true);
  });

  it("AC-081 soundfont: サンプル数が上限を 1 つ超える（4097）と usable: false", async () => {
    expect((await loadSoundfont(soundfont(LIMITS.soundfontSamples + 1))).usable).toBe(false);
  });

  it("AC-081 soundfont: shdr の項目の大きさが合わない（46 バイトの倍数でない）と usable: false", async () => {
    expect((await loadSoundfont(soundfont(10, 45))).usable).toBe(false);
  });

  it("AC-081 soundfont: shdr が無い（RIFF/sfbk だけ）と usable: false", async () => {
    const empty = new TextEncoder().encode("RIFF\u0004\u0000\u0000\u0000sfbk").buffer as ArrayBuffer;
    expect((await loadSoundfont(empty)).usable).toBe(false);
  });

  function midi(tracks: number): ArrayBuffer {
    const out: number[] = [...[..."MThd"].map((c) => c.charCodeAt(0)), 0, 0, 0, 6, 0, 1, (tracks >> 8) & 255, tracks & 255, 0, 96];
    for (let i = 0; i < tracks; i++) out.push(...[..."MTrk"].map((c) => c.charCodeAt(0)), 0, 0, 0, 4, 0, 0xff, 0x2f, 0);
    return new Uint8Array(out).buffer as ArrayBuffer;
  }
  async function loadMidi(buf: ArrayBuffer) {
    const name = must(toAssetName("track1.mid"));
    const res: FakeResponse = { ok: true, status: 200, headers: { get: () => String(buf.byteLength) }, body: null, arrayBuffer: async () => buf };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike, manifest: manifestFor([["track1.mid", buf.byteLength]]) });
    return loader.fetchAsset("midi", name, must(toMagicBytes("MThd")));
  }

  it("midi: トラック数が上限ちょうど（64）なら通る", async () => {
    expect((await loadMidi(midi(LIMITS.midiTracks))).usable).toBe(true);
  });

  it("midi: ヘッダーのトラック数が上限を 1 つ超える（65）と usable: false", async () => {
    expect((await loadMidi(midi(LIMITS.midiTracks + 1))).usable).toBe(false);
  });

  const playlist = (n: number): ArrayBuffer => bytes(JSON.stringify(Array.from({ length: n }, (_, i) => `t${i}.mid`)));
  async function loadPlaylist(buf: ArrayBuffer) {
    const name = must(toAssetName("list.json"));
    const res: FakeResponse = { ok: true, status: 200, headers: { get: () => String(buf.byteLength) }, body: null, arrayBuffer: async () => buf };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike, manifest: manifestFor([["list.json", buf.byteLength]]) });
    return loader.fetchAsset("playlist", name, must(toMagicBytes("[")));
  }

  it("playlist: 曲名が上限ちょうど（32 個）なら通る", async () => {
    expect((await loadPlaylist(playlist(LIMITS.playlistNames))).usable).toBe(true);
  });

  it("playlist: 曲名が 33 個のときは、構造の上限を超えるものとして usable: false", async () => {
    expect((await loadPlaylist(playlist(LIMITS.playlistNames + 1))).usable).toBe(false);
  });

  // MIDI のイベント数・WAV の形と長さは、下の「T-WM-13〜16」の describe で確かめる。
});

// ---- T-WM-13〜16（3.2「MIDI のイベント数の数え方」「音声素材（WAV）の形と長さ」「種類ごとの上限」）----
// 大きな本文は 1 回の確保（new Uint8Array(n)）で作り、ハッシュは digest のダミー（常に一覧と同じ値）で返す。

type Part = ArrayLike<number> | number; // number は 0 で埋めた長さ
function cat(...parts: readonly Part[]): Uint8Array {
  const len = parts.reduce<number>((n, p) => n + (typeof p === "number" ? p : p.length), 0);
  const out = new Uint8Array(len);
  let at = 0;
  for (const p of parts) {
    if (typeof p === "number") at += p;
    else {
      out.set(p, at);
      at += p.length;
    }
  }
  return out;
}
const asc = (s: string): number[] => [...s].map((c) => c.charCodeAt(0));
const le32 = (n: number): number[] => [n & 255, (n >>> 8) & 255, (n >>> 16) & 255, (n >>> 24) & 255];
const be32 = (n: number): number[] => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
const le16 = (n: number): number[] => [n & 255, (n >>> 8) & 255];
const exact = (u: Uint8Array): ArrayBuffer => u.buffer as ArrayBuffer; // cat は必ず新しい配列を返す（offset 0・ちょうどの大きさ）

async function loadBuf(kind: AssetKind, name: string, magic: string, buf: ArrayBuffer, o: Opts = {}) {
  const arrayBuffer = vi.fn(async () => buf);
  const res: FakeResponse = { ok: true, status: 200, headers: { get: () => String(buf.byteLength) }, body: null, arrayBuffer };
  const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike, manifest: manifestFor([[name, buf.byteLength]]), ...o });
  const result = await loader.fetchAsset(kind, must(toAssetName(name)), must(toMagicBytes(magic)));
  return { result, arrayBuffer };
}

describe("T-WM-13 MIDI のイベント数（3.2。FR・AC-081、SR-026）", () => {
  const noteOn = [0x00, 0x90, 0x40, 0x40];
  const running = [0x00, 0x40, 0x40];
  const sysex = [0x00, 0xf0, 0x02, 0x01, 0xf7];
  const sysexEscape = [0x00, 0xf7, 0x02, 0x01, 0x02];
  const meta = [0x00, 0xff, 0x01, 0x02, 0x61, 0x62];
  const eot = [0x00, 0xff, 0x2f, 0x00];
  const repeat = (unit: readonly number[], n: number): Uint8Array => {
    const out = new Uint8Array(unit.length * n);
    for (let i = 0; i < n; i++) out.set(unit, i * unit.length);
    return out;
  };
  const trk = (...body: Part[]): Uint8Array => {
    const b = cat(...body);
    return cat(asc("MTrk"), be32(b.length), b);
  };
  const smf = (declared: number, ...chunks: Part[]): ArrayBuffer =>
    exact(cat(asc("MThd"), be32(6), [0, 1, (declared >> 8) & 255, declared & 255, 0x01, 0xe0], ...chunks));
  const ok = async (buf: ArrayBuffer): Promise<boolean> => (await loadBuf("midi", "track1.mid", "MThd", buf)).result.usable;

  it("対照: 最小の MIDI（ノートオンとトラック終端）は通る", async () => {
    expect(await ok(smf(1, trk(noteOn, eot)))).toBe(true);
  });

  it("AC-081 イベントが 500000 件ちょうど（ランニングステータス・トラック終端を含む）なら通る", async () => {
    expect(await ok(smf(1, trk(noteOn, repeat(running, 499998), eot)))).toBe(true);
  });

  it("AC-081 イベントが 500001 件なら usable: false", async () => {
    expect(await ok(smf(1, trk(noteOn, repeat(running, 499999), eot)))).toBe(false);
  });

  it("SysEx・メタイベントも 1 件と数える（500000 ちょうどは通り、500001 は止める）", async () => {
    // noteOn + running×k + sysex + sysex(F7) + meta + eot = k + 5
    expect(await ok(smf(1, trk(noteOn, repeat(running, 499995), sysex, sysexEscape, meta, eot)))).toBe(true);
    expect(await ok(smf(1, trk(noteOn, repeat(running, 499996), sysex, sysexEscape, meta, eot)))).toBe(false);
  });

  it("イベント数は複数のトラックの合計で数える（250000 + 250000 は通り、250000 + 250001 は止める）", async () => {
    const half = (n: number): Uint8Array => trk(noteOn, repeat(running, n - 2), eot);
    expect(await ok(smf(2, half(250000), half(250000)))).toBe(true);
    expect(await ok(smf(2, half(250000), half(250001)))).toBe(false);
  });

  it("MTrk 以外のチャンクは読み飛ばし、イベントとして数えない", async () => {
    const alien = cat(asc("XXXX"), be32(6), [0x00, 0x90, 0x40, 0x40, 0x00, 0x90]);
    expect(await ok(smf(1, alien, trk(noteOn, repeat(running, 499998), eot)))).toBe(true);
  });

  it("ランニングステータスは直前のチャンネルメッセージの状態を使う 1 件として通る", async () => {
    expect(await ok(smf(1, trk(noteOn, running, running, eot)))).toBe(true);
  });
});

describe("T-WM-14 壊れた MIDI（すべて usable: false。例外を投げない）", () => {
  const noteOn = [0x00, 0x90, 0x40, 0x40];
  const eot = [0x00, 0xff, 0x2f, 0x00];
  const trk = (...body: Part[]): Uint8Array => {
    const b = cat(...body);
    return cat(asc("MTrk"), be32(b.length), b);
  };
  const head = (declared: number): Uint8Array => cat(asc("MThd"), be32(6), [0, 1, (declared >> 8) & 255, declared & 255, 0x01, 0xe0]);
  const smf = (declared: number, ...chunks: Part[]): ArrayBuffer => exact(cat(head(declared), ...chunks));
  const bad = async (buf: ArrayBuffer): Promise<void> => {
    const { result } = await loadBuf("midi", "track1.mid", "MThd", buf);
    expect(result).toMatchObject({ usable: false, kind: "midi" });
  };

  it("ヘッダーの長さが 6 未満", async () => {
    await bad(exact(cat(asc("MThd"), be32(4), [0, 1, 0, 1], trk(noteOn, eot))));
  });
  it("チャンクの長さが残りのバイト数を超える", async () => {
    await bad(exact(cat(head(1), asc("MTrk"), be32(100), noteOn, eot)));
  });
  it("イベントの途中で終わる（ノートオンのデータが足りない）", async () => {
    await bad(smf(1, trk([0x00, 0x90, 0x40])));
  });
  it("メタイベントの長さが残りを超える", async () => {
    await bad(smf(1, trk([0x00, 0xff, 0x01, 0x10, 0x61])));
  });
  it("直前の状態が無いランニングステータス", async () => {
    await bad(smf(1, trk([0x00, 0x40, 0x40], eot)));
  });
  it("メタイベントのあとのランニングステータス（メタは状態を解除する）", async () => {
    await bad(smf(1, trk(noteOn, [0x00, 0xff, 0x01, 0x00], [0x00, 0x40, 0x40], eot)));
  });
  it("SysEx のあとのランニングステータス（SysEx は状態を解除する）", async () => {
    await bad(smf(1, trk(noteOn, [0x00, 0xf0, 0x01, 0xf7], [0x00, 0x40, 0x40], eot)));
  });
  it("可変長の値が 4 バイトを超える", async () => {
    await bad(smf(1, trk([0x81, 0x81, 0x81, 0x81, 0x01, 0x90, 0x40, 0x40], eot)));
  });
  it.each([0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf8, 0xfa, 0xfe])("未定義の状態バイト 0x%s", async (status) => {
    await bad(smf(1, trk([0x00, status], eot)));
  });
  it("トラックの終端（FF 2F 00）が無い", async () => {
    await bad(smf(1, trk(noteOn)));
  });
  it("MTrk が 0 個（宣言も 0 個）", async () => {
    await bad(smf(0));
  });
  it("MTrk が 0 個（宣言は 1 個）", async () => {
    await bad(smf(1));
  });
  it("最後のチャンクの後に 8 バイト未満の余りがある", async () => {
    await bad(smf(1, trk(noteOn, eot), [0, 0, 0]));
  });
  it("ヘッダーが無い（先頭が MThd でない）", async () => {
    await bad(exact(cat(trk(noteOn, eot))));
  });
  it("トラック数の宣言が実際より多い（2 と 1）", async () => {
    await bad(smf(2, trk(noteOn, eot)));
  });
  it("トラック数の宣言が実際より少ない（1 と 2）", async () => {
    await bad(smf(1, trk(noteOn, eot), trk(noteOn, eot)));
  });
  it("宣言が 65 なら（実際が 64 でも）止める", async () => {
    await bad(smf(65, ...Array.from({ length: 64 }, () => trk(eot))));
  });
  it("トラック数 64（宣言も実数も 64）は通る", async () => {
    const { result } = await loadBuf("midi", "track1.mid", "MThd", smf(64, ...Array.from({ length: 64 }, () => trk(eot))));
    expect(result.usable).toBe(true);
  });
});

// ---- WAV ----

interface WavSpec {
  readonly rate?: number;
  readonly channels?: number;
  readonly bits?: number;
  readonly tag?: number;
  readonly blockAlign?: number;
  readonly byteRate?: number;
  readonly dataBytes: number; // 実際に置く data の本文の長さ
  readonly dataDeclared?: number;
  readonly riffDeclared?: number;
  readonly form?: string;
  readonly fmt?: "none" | "after-data";
  readonly before?: readonly Part[]; // fmt の前に置くチャンク（整形済み）
  readonly secondData?: boolean;
  readonly tail?: number; // data の後ろの余りのバイト数
}

const chunkLE = (id: string, body: ArrayLike<number>): number[] => [...asc(id), ...le32(body.length), ...Array.from(body), ...(body.length & 1 ? [0] : [])];

function wav(s: WavSpec): ArrayBuffer {
  const rate = s.rate ?? 44100;
  const channels = s.channels ?? 1;
  const align = s.blockAlign ?? channels * 2;
  const fmtBody = [...le16(s.tag ?? 1), ...le16(channels), ...le32(rate), ...le32(s.byteRate ?? rate * align), ...le16(align), ...le16(s.bits ?? 16)];
  const fmt = chunkLE("fmt ", fmtBody);
  const dataParts: Part[] = [asc("data"), le32(s.dataDeclared ?? s.dataBytes), s.dataBytes];
  const second: Part[] = s.secondData ? [chunkLE("data", [0, 0])] : [];
  const before = s.before ?? [];
  const body: Part[] =
    s.fmt === "none"
      ? [...before, ...dataParts, ...second]
      : s.fmt === "after-data"
        ? [...before, ...dataParts, fmt, ...second]
        : [...before, fmt, ...dataParts, ...second];
  const bodyLen = body.reduce<number>((n, p) => n + (typeof p === "number" ? p : p.length), 0);
  return exact(cat(asc("RIFF"), le32(s.riffDeclared ?? 4 + bodyLen + (s.tail ?? 0)), asc(s.form ?? "WAVE"), ...body, s.tail ?? 0));
}

describe("T-WM-15 WAV の長さの上限（3.2。sfx・voice は 30 秒、broadcast は 300 秒。AC-081、SR-026）", () => {
  const kindsShort: readonly AssetKind[] = ["sfx", "voice"];
  const wavOk = async (kind: AssetKind, s: WavSpec): Promise<boolean> => (await loadBuf(kind, "se.wav", "RIFF", wav(s))).result.usable;

  it.each(kindsShort.flatMap((k) => [[k, 44100, 2646000] as const, [k, 48000, 2880000] as const]))(
    "%s 30 秒ちょうど（%i Hz モノラル、data %i バイト）は通り、1 フレーム（blockAlign）超えると usable: false",
    async (kind, rate, bytes) => {
      expect(await wavOk(kind, { rate, dataBytes: bytes })).toBe(true);
      expect(await wavOk(kind, { rate, dataBytes: bytes + 2 })).toBe(false);
    },
  );

  it.each(kindsShort.flatMap((k) => [[k, 44100, 5292000] as const, [k, 48000, 5760000] as const]))(
    "%s のステレオ 30 秒ちょうど（%i Hz、data %i バイト）は 4 MiB の上限が先に効き、本文を読まずに止める",
    async (kind, rate, bytes) => {
      const { result, arrayBuffer } = await loadBuf(kind, "se.wav", "RIFF", wav({ rate, channels: 2, dataBytes: bytes }));
      expect(result.usable).toBe(false);
      expect(arrayBuffer).not.toHaveBeenCalled();
    },
  );

  it("大きさの上限 4 MiB（4194304）ちょうどの素材は、長さが 30 秒未満なら通る。1 フレーム（4 バイト）増えると大きさで止まる", async () => {
    const header = 44;
    expect(await wavOk("sfx", { rate: 44100, channels: 2, dataBytes: 4194304 - header })).toBe(true);
    const over = await loadBuf("sfx", "se.wav", "RIFF", wav({ rate: 44100, channels: 2, dataBytes: 4194304 - header + 4 }));
    expect(over.result.usable).toBe(false);
    expect(over.arrayBuffer).not.toHaveBeenCalled();
  });

  it.each([
    [48000, 2, 57600000],
    [44100, 2, 52920000],
    [48000, 1, 28800000],
    [44100, 1, 26460000],
  ] as const)("broadcast 300 秒ちょうど（%i Hz、%i ch、data %i バイト）は通り、1 フレーム超えると usable: false", async (rate, channels, bytes) => {
    const r = await loadBuf("broadcast", "radio.wav", "RIFF", wav({ rate, channels, dataBytes: bytes }));
    expect(r.result.usable).toBe(true);
    expect(r.result.usable && r.result.bytes.byteLength).toBe(bytes + 44);
    const over = await loadBuf("broadcast", "radio.wav", "RIFF", wav({ rate, channels, dataBytes: bytes + channels * 2 }));
    expect(over.result.usable).toBe(false);
  });

  it("同じ 40 秒の素材（48000 Hz モノラル）は broadcast なら通り、voice・sfx は長さで止まる", async () => {
    const s: WavSpec = { rate: 48000, dataBytes: 40 * 96000 };
    expect(await wavOk("broadcast", s)).toBe(true);
    expect(await wavOk("voice", s)).toBe(false);
    expect(await wavOk("sfx", s)).toBe(false);
  });

  it("broadcast の大きさの上限は 64 MiB（67108864）。一覧がそれを超えて宣言していても、宣言が 64 MiB を超える応答は本文を読まない", async () => {
    const limit = 64 * 1024 * 1024;
    const arrayBuffer = vi.fn(async () => new ArrayBuffer(0));
    const res: FakeResponse = { ok: true, status: 200, headers: { get: () => String(limit + 1) }, body: null, arrayBuffer };
    const { loader } = makeLoader({ fetch: vi.fn(async () => res) as unknown as FetchLike, manifest: manifestFor([["radio.wav", limit + 1]]) });
    expect((await loader.fetchAsset("broadcast", must(toAssetName("radio.wav")), RIFF)).usable).toBe(false);
    expect(arrayBuffer).not.toHaveBeenCalled();
  });

  it("長さは data の宣言の範囲だけで決める（宣言が実際より小さければ、後ろの余りは無視して通る）", async () => {
    expect(await wavOk("sfx", { dataBytes: 2646000, tail: 6 })).toBe(true);
    expect(await wavOk("sfx", { dataBytes: 2646002, dataDeclared: 2646000 })).toBe(true);
  });

  it("正常な形は 44100・48000 Hz のモノラル・ステレオすべて通り、本文をそのまま返す", async () => {
    for (const rate of [44100, 48000]) {
      for (const channels of [1, 2]) {
        const buf = wav({ rate, channels, dataBytes: channels * 2 * 100 });
        const { result } = await loadBuf("sfx", "se.wav", "RIFF", buf);
        expect(result).toMatchObject({ usable: true, kind: "sfx" });
        expect(result.usable && result.bytes).toBe(buf);
      }
    }
  });

  it("fmt の前の LIST チャンクと、奇数長のチャンクの詰めを読み飛ばして通る", async () => {
    expect(await wavOk("sfx", { dataBytes: 200, before: [chunkLE("LIST", [1, 2, 3])] })).toBe(true);
  });

  it("チャンクの数は 16 個まで（fmt・data を含めて 16 個は通り、17 個は止める）", async () => {
    const extra = (n: number): Part[] => Array.from({ length: n }, () => chunkLE("junk", [1, 2]));
    expect(await wavOk("sfx", { dataBytes: 200, before: extra(14) })).toBe(true);
    expect(await wavOk("sfx", { dataBytes: 200, before: extra(15) })).toBe(false);
  });
});

describe("T-WM-16 WAV の形が合わない・ヘッダーが嘘をつく素材（usable: false。例外を投げない）", () => {
  const rejected: ReadonlyArray<readonly [string, WavSpec]> = [
    ["サンプルレート 22050", { rate: 22050, dataBytes: 2000 }],
    ["サンプルレート 96000", { rate: 96000, dataBytes: 2000 }],
    ["byteRate が合わない", { byteRate: 88201, dataBytes: 2000 }],
    ["blockAlign が合わない（モノラルで 4）", { blockAlign: 4, dataBytes: 2000 }],
    ["PCM でない（形式タグ 3）", { tag: 3, dataBytes: 2000 }],
    ["8 bit", { bits: 8, dataBytes: 2000 }],
    ["24 bit", { bits: 24, dataBytes: 2000 }],
    ["チャンネル数 3", { channels: 3, dataBytes: 2000 }],
    ["チャンネル数 0", { channels: 0, blockAlign: 0, byteRate: 0, dataBytes: 2000 }],
    ["data が 0 バイト", { dataBytes: 0 }],
    ["data が blockAlign の倍数でない（ステレオで 1002）", { channels: 2, dataBytes: 1002 }],
    ["fmt が無い", { fmt: "none", dataBytes: 2000 }],
    ["fmt が data より後ろ", { fmt: "after-data", dataBytes: 2000 }],
    ["data が 2 つ", { secondData: true, dataBytes: 2000 }],
    ["data の宣言が実際より大きい（切れた WAV）", { dataBytes: 2000, dataDeclared: 5000 }],
    ["data の宣言を大きく偽る（4294967295）", { dataBytes: 2000, dataDeclared: 0xffffffff }],
    ["RIFF の大きさ + 8 が実際より大きい", { dataBytes: 2000, riffDeclared: 4 + 8 + 16 + 8 + 2000 + 100 }],
    ["8〜12 バイト目が WAVE でない", { form: "AVI ", dataBytes: 2000 }],
  ];

  it.each(rejected)("%s", async (_label, spec) => {
    const { result } = await loadBuf("sfx", "se.wav", "RIFF", wav(spec));
    expect(result).toMatchObject({ usable: false, kind: "sfx" });
  });

  it("ヘッダーの途中で終わる（12 バイト）", async () => {
    const { result } = await loadBuf("sfx", "se.wav", "RIFF", exact(cat(asc("RIFF"), le32(4), asc("WAVE"))));
    expect(result.usable).toBe(false);
  });

  it("broadcast でも同じ形の検査が当たる（22050 Hz は止まる）", async () => {
    const { result } = await loadBuf("broadcast", "radio.wav", "RIFF", wav({ rate: 22050, dataBytes: 2000 }));
    expect(result.usable).toBe(false);
  });
});

describe("放送曲の読み込みの期限（3.2「読み込みの時間切れ」。broadcast は別の期限 broadcastLoadTimeoutMs、仮に 60000）", () => {
  const radio = must(toAssetName("radio.wav"));
  const small = wav({ dataBytes: 200 });

  it("broadcast は loadTimeoutMs（20000）では切らず、broadcastLoadTimeoutMs（60000）で切る（境界値）", async () => {
    vi.useFakeTimers();
    const fetch = vi.fn(() => new Promise<never>(() => {})) as unknown as FetchLike;
    const { loader } = makeLoader({ fetch, manifest: manifestFor([["radio.wav", small.byteLength]]), loadTimeoutMs: 20000, broadcastLoadTimeoutMs: 60000 });
    const pending = loader.fetchAsset("broadcast", radio, RIFF);
    let settled = false;
    void pending.then(() => {
      settled = true;
    });
    await vi.advanceTimersByTimeAsync(20000);
    expect(settled).toBe(false);
    await vi.advanceTimersByTimeAsync(39999);
    expect(settled).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await expect(pending).resolves.toMatchObject({ usable: false, kind: "broadcast" });
  });

  it("30000 ミリ秒で届く応答は、broadcast なら使え、sfx（20000）なら時間切れで使えない", async () => {
    vi.useFakeTimers();
    const slow = (): Promise<FakeResponse> =>
      new Promise((resolve) => setTimeout(() => resolve({ ok: true, status: 200, headers: { get: () => String(small.byteLength) }, body: null, arrayBuffer: async () => small }), 30000));
    const m = manifestFor([["radio.wav", small.byteLength]]);
    const b = makeLoader({ fetch: vi.fn(slow) as unknown as FetchLike, manifest: m, loadTimeoutMs: 20000, broadcastLoadTimeoutMs: 60000 }).loader;
    const s = makeLoader({ fetch: vi.fn(slow) as unknown as FetchLike, manifest: m, loadTimeoutMs: 20000, broadcastLoadTimeoutMs: 60000 }).loader;
    const pb = b.fetchAsset("broadcast", radio, RIFF);
    const ps = s.fetchAsset("sfx", radio, RIFF);
    await vi.advanceTimersByTimeAsync(30000);
    await expect(pb).resolves.toMatchObject({ usable: true, kind: "broadcast" });
    await expect(ps).resolves.toMatchObject({ usable: false, kind: "sfx" });
  });
});

describe("取得先の決め方（/config.json。SE-13、3.2）", () => {
  it("SE-13 設定が読めない（config が null）なら、素材の通信をせず usable: false", async () => {
    const { loader, fetch } = makeLoader({ config: null });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(fetch).not.toHaveBeenCalled();
  });

  it("SE-13 設定の形が違う（取得先が文字列でない）なら、素材の通信をせず usable: false", async () => {
    const { loader, fetch } = makeLoader({ config: { assetOrigin: 42 } as never });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(fetch).not.toHaveBeenCalled();
  });

  it.each(["https://assets.example/path", "https://user:pw@assets.example", "https://assets.example:8443"])(
    "取得先 %s は AssetOrigin の形に合わず、通信しない",
    async (origin) => {
      const { loader, fetch } = makeLoader({ config: { assetOrigin: origin }, pageOrigin: origin });
      expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
      expect(fetch).not.toHaveBeenCalled();
    },
  );

  it("ページと同じオリジンなら、照合を通さずに使う（ローカル開発では http でもよい）", async () => {
    const { loader } = makeLoader({ pageOrigin: "http://localhost:5173", config: { assetOrigin: "http://localhost:5173" } });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(true);
  });

  it("同じオリジンかは完全一致で見る（ポートが違えば同じオリジンでない）", async () => {
    const { loader, fetch } = makeLoader({ pageOrigin: "http://localhost:5173", config: { assetOrigin: "http://localhost:5174" } });
    expect((await loader.fetchAsset("soundfont", SF, RIFF)).usable).toBe(false);
    expect(fetch).not.toHaveBeenCalled();
  });

  // 許可する取得先との照合（infra の案）。ページのホストから許可先を計算し、完全一致だけ使う
  it.each([
    ["https://stg.game.example", "https://assets-stg.game.example", true],
    ["https://stg.game.example", "https://assets.game.example", false],
    ["https://game.example", "https://assets.game.example", true],
    ["https://game.example", "https://assets-stg.game.example", false],
    ["https://game.example", "https://assets.evil.example", false],
    ["https://game.example", "https://xassets.game.example", false],
  ])("許可先の照合: ページ %s で取得先 %s は許可=%s", async (page, origin, allowed) => {
    const { loader, fetch } = makeLoader({ pageOrigin: page, config: { assetOrigin: origin } });
    const r = await loader.fetchAsset("soundfont", SF, RIFF);
    expect(r.usable).toBe(allowed);
    expect(fetch).toHaveBeenCalledTimes(allowed ? 1 : 0);
  });

  it("stg の許可先（assets-stg.）では credentials: include で取得する", async () => {
    const { loader, fetch } = makeLoader({ pageOrigin: "https://stg.game.example", config: { assetOrigin: "https://assets-stg.game.example" } });
    await loader.fetchAsset("soundfont", SF, RIFF);
    expect(((fetch as unknown as ReturnType<typeof vi.fn>).mock.calls[0] as unknown[])[1]).toMatchObject({ credentials: "include" });
  });

  it("prod の許可先（assets.）では credentials: include を使わない", async () => {
    const { loader, fetch } = makeLoader({ pageOrigin: "https://game.example", config: { assetOrigin: "https://assets.game.example" } });
    await loader.fetchAsset("soundfont", SF, RIFF);
    const init = ((fetch as unknown as ReturnType<typeof vi.fn>).mock.calls[0] as unknown[])[1] as { credentials?: string } | undefined;
    expect(init?.credentials).not.toBe("include");
  });

  it("同じオリジン（ローカル）のときも credentials: include を使わない", async () => {
    const { loader, fetch } = makeLoader({ pageOrigin: "http://localhost:5173", config: { assetOrigin: "http://localhost:5173" } });
    await loader.fetchAsset("soundfont", SF, RIFF);
    const init = ((fetch as unknown as ReturnType<typeof vi.fn>).mock.calls[0] as unknown[])[1] as { credentials?: string } | undefined;
    expect(init?.credentials).not.toBe("include");
  });
});

describe("fetchAsset のプロパティ（出典: 3.2 の検査の順序、SR-025・SR-026）", () => {
  // 値域: 任意の文字列（一覧に無い名前）。通信しない・例外を投げない
  it("任意の名前で、一覧に無ければ通信せず usable: false で、例外を投げない", async () => {
    await fc.assert(
      fc.asyncProperty(
        fc.string().filter((s) => s !== "sf.sf2"),
        fc.constantFrom<AssetKind>("soundfont", "midi", "playlist", "sfx", "voice", "broadcast"),
        async (name, kind) => {
          const { loader, fetch } = makeLoader();
          const r = await loader.fetchAsset(kind, name as unknown as AssetName, RIFF);
          expect(r.usable).toBe(false);
          expect(fetch).not.toHaveBeenCalled();
        },
      ),
      { numRuns: 40 },
    );
  });
});
