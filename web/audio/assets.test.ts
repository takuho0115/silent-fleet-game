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
    expect(startsWithAscii(bytes("RIFF....sfbk"), "RIFF")).toBe(true);
  });
  it("index.html が返ってきた場合は false", () => {
    expect(startsWithAscii(bytes("<!doctype html>"), "RIFF")).toBe(false);
  });
  it("短すぎるデータは false", () => {
    expect(startsWithAscii(bytes("RI"), "RIFF")).toBe(false);
  });
  it("ちょうど同じ長さで一致すれば true（境界値）", () => {
    expect(startsWithAscii(bytes("RIFF"), "RIFF")).toBe(true);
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

  // 設計が決めていない（曖昧さとして返却に挙げる）: イベント数の数え方（ヘッダーとトラックの長さの読み取りだけでは数えられない）、
  // sfx・voice・broadcast の構造の上限（web-audio-cues の素材の形の確定待ち。U-01・U-02）。
  it.todo("midi: イベント数の合計が 500000 を超える MIDI は usable: false（数え方が設計に無い。設計の曖昧さ）");
  it.todo("sfx・voice・broadcast: 音声の長さ 30 秒以下（素材の形の確定待ち）");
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
