// セキュリティテスト（攻撃者の視点）: 音声素材の取得と解析（AF-08）、実行時の設定ファイル `/config.json`（AF-09）。
//
// 前提: 攻撃者は、`/config.json` の中身、素材の一覧にある名前、R2 から返る素材の中身（同じ名前で上書きしたもの、
// 大きいもの、細工したもの）を差し替えられる。実装は見ず、公開された入口 `createAssetLoader().fetchAsset` だけを使う。
// 成功の基準は、どの攻撃でも「例外を出さず、usable: false を返し、許可していない先へ通信しない」こと。
//
// 対応する SR: SR-006、SR-025、SR-026、SR-027。

import { describe, it, expect, vi } from "vitest";
import { createAssetLoader, digestSha256 } from "../audio/assets";
import type { AssetConfig } from "../audio/assets";
import { toAssetName, toAssetOriginFor, toContentHash, toMagicBytes } from "../logic/types";
import type { AssetKind, AssetManifest, AssetName, ContentHash } from "../logic/types";
import { toByteLimit, toTimeoutMs, toWebOrigin } from "../logic/values";

function must<T>(v: T | null): T {
  if (v === null) throw new Error("テストの前提の値を作れなかった");
  return v;
}

const PAGE = must(toWebOrigin("https://game.example"));
const ASSET_ORIGIN = must(toAssetOriginFor("https://assets.game.example", PAGE));

function manifestOf(name: AssetName, hash: ContentHash, bytes: number): AssetManifest {
  return { [name]: { hash, bytes: must(toByteLimit(bytes)) } };
}

const enc = new TextEncoder();
const bytesOf = (s: string): Uint8Array => enc.encode(s);

function concat(...parts: readonly Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.byteLength, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.byteLength;
  }
  return out;
}
function u32(n: number, littleEndian: boolean): Uint8Array {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, n, littleEndian);
  return b;
}
function chunk(id: string, body: Uint8Array, littleEndian: boolean): Uint8Array {
  return concat(bytesOf(id), u32(body.byteLength, littleEndian), body);
}
function soundfontWithSamples(count: number): Uint8Array {
  const shdr = chunk("shdr", new Uint8Array(46 * count), true);
  const list = chunk("LIST", concat(bytesOf("pdta"), shdr), true);
  const form = concat(bytesOf("sfbk"), list);
  return concat(bytesOf("RIFF"), u32(form.byteLength, true), form);
}
function midiWithTracks(declared: number, tracks: readonly Uint8Array[]): Uint8Array {
  const header = chunk("MThd", new Uint8Array([0, 1, (declared >> 8) & 0xff, declared & 0xff, 0x01, 0xe0]), false);
  return concat(header, ...tracks.map((t) => chunk("MTrk", t, false)));
}
/** イベントの合計が count 件のトラック（最後の 1 件はトラック終端 FF 2F 00。3.2「MIDI のイベント数の数え方」）。 */
function midiTrackWithEvents(count: number): Uint8Array {
  const event = new Uint8Array([0x00, 0xc0, 0x05]);
  const end = new Uint8Array([0x00, 0xff, 0x2f, 0x00]);
  const body = new Uint8Array(event.byteLength * (count - 1) + end.byteLength);
  for (let i = 0; i < count - 1; i += 1) body.set(event, i * event.byteLength);
  body.set(end, event.byteLength * (count - 1));
  return body;
}

const buf = (b: Uint8Array): ArrayBuffer => b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;

interface Rig {
  readonly fetch: ReturnType<typeof vi.fn>;
  readonly name: AssetName;
  readonly run: (kind?: AssetKind, magic?: string) => ReturnType<ReturnType<typeof createAssetLoader>["fetchAsset"]>;
}

/** 素材 1 件の一覧（正しい中身のハッシュと大きさ）を持つ読み込み器と、差し替え可能な fetch を作る。 */
async function rig(options: {
  legit: Uint8Array;
  served?: (url: string, init?: RequestInit) => Response | Promise<Response>;
  config?: AssetConfig | null;
  name?: string;
  timeoutMs?: number;
  declaredBytes?: number;
}): Promise<Rig> {
  const name = must(toAssetName(options.name ?? "asset.bin"));
  const hash: ContentHash = await digestSha256(buf(options.legit));
  const served = options.served ?? (() => new Response(buf(options.legit)));
  const fetchMock = vi.fn(async (input: string | URL | Request, init?: RequestInit) => served(String(input), init));
  const loader = createAssetLoader({
    manifest: manifestOf(name, hash, options.declaredBytes ?? options.legit.byteLength),
    pageOrigin: PAGE,
    config: options.config === undefined ? { assetOrigin: ASSET_ORIGIN } : options.config,
    fetch: fetchMock as unknown as typeof fetch,
    digest: digestSha256,
    loadTimeoutMs: must(toTimeoutMs(options.timeoutMs ?? 2000)),
  });
  return {
    fetch: fetchMock,
    name,
    run: (kind: AssetKind = "sfx", magic = "RIFF") => loader.fetchAsset(kind, name, must(toMagicBytes(magic))),
  };
}

// 3.2「音声素材（WAV）の形と長さ」を満たす最小の WAV（44100 Hz・モノラル・16 bit、data 16 バイト）。sfx の既定の素材に使う
const WAV_LIKE: Uint8Array = (() => {
  const fmtBody = new Uint8Array(16);
  const view = new DataView(fmtBody.buffer);
  view.setUint16(0, 1, true);
  view.setUint16(2, 1, true);
  view.setUint32(4, 44100, true);
  view.setUint32(8, 88200, true);
  view.setUint16(12, 2, true);
  view.setUint16(14, 16, true);
  const fmt = chunk("fmt ", fmtBody, true);
  const data = chunk("data", new Uint8Array(16), true);
  return concat(bytesOf("RIFF"), u32(4 + fmt.byteLength + data.byteLength, true), bytesOf("WAVE"), fmt, data);
})();

describe("対照: 正規の素材は読み込める（このテストが空振りでないことの確認）", () => {
  // SR-006: 一覧どおりの中身は usable: true になる
  it("正しい取得先・名前・中身なら usable", async () => {
    const r = await rig({ legit: WAV_LIKE });
    const result = await r.run();
    expect(result.usable).toBe(true);
    expect(r.fetch).toHaveBeenCalledTimes(1);
    expect(String(r.fetch.mock.calls[0]?.[0])).toBe(`${ASSET_ORIGIN}/asset.bin`);
  });
});

describe("SR-027: /config.json の取得先を書き換えても、許可した素材用のドメイン以外へ通信しない", () => {
  const HOSTILE_ORIGINS: readonly string[] = [
    "https://evil.example",
    "http://assets.game.example",
    "https://assets.game.example/path",
    "https://assets.game.example/",
    "https://assets.game.example?x=1",
    "https://assets.game.example#x",
    "https://assets.game.example@evil.example",
    "https://evil.example@assets.game.example",
    "https://user:pw@assets.game.example",
    "https://assets.game.example:8443",
    "https://assets.game.example.evil.example",
    "https://evilassets.game.example",
    "https://assets.assets.game.example",
    "https://ASSETS.GAME.EXAMPLE.evil.example",
    "https://assets.game.example\\@evil.example",
    "//evil.example",
    "javascript:alert(1)",
    "data:text/plain,x",
    "file:///etc/passwd",
    "blob:https://assets.game.example/x",
    "ftp://assets.game.example",
    "",
    " https://assets.game.example",
    "https://assets.game.example ",
    "https://[::1]",
    "https://127.0.0.1",
  ];

  // 生成関数が拒む（null）ものは設定を読めなかった扱いにし、生成関数を通るものは読み込み側が取得先の規則で拒む。
  it.each(HOSTILE_ORIGINS)("取得先 %j では取得しない", async (origin) => {
    const made = toAssetOriginFor(origin, PAGE);
    const r = await rig({ legit: WAV_LIKE, config: made === null ? null : { assetOrigin: made } });
    const result = await r.run();
    expect(result.usable).toBe(false);
    expect(r.fetch).not.toHaveBeenCalled();
  });

  it.each<[string, unknown]>([
    ["null（読めなかった）", null],
    ["assetOrigin が数値", { assetOrigin: 1 }],
    ["assetOrigin が配列", { assetOrigin: ["https://assets.game.example"] }],
    ["assetOrigin が欠落", {}],
    ["別の項目だけ", { origin: ASSET_ORIGIN, assetOrigins: [ASSET_ORIGIN] }],
  ])("設定の形が不正: %s", async (_label, config) => {
    const r = await rig({ legit: WAV_LIKE, config: config as AssetConfig | null });
    expect((await r.run()).usable).toBe(false);
    expect(r.fetch).not.toHaveBeenCalled();
  });

  // SR-027: 取得先を許可するのは、ページのホストから決まる素材用のドメイン 1 つだけ（別のドメインの設定で上書きできない）
  it("設定の `__proto__` や追加の項目で取得先を変えられない", async () => {
    const config = JSON.parse('{"assetOrigin": "https://evil.example", "__proto__": {"assetOrigin": "https://assets.game.example"}}') as AssetConfig;
    const r = await rig({ legit: WAV_LIKE, config });
    expect((await r.run()).usable).toBe(false);
    expect(r.fetch).not.toHaveBeenCalled();
  });
});

describe("SR-025: 素材の名前から、外部の URL・別のパスを作れない", () => {
  const HOSTILE_NAMES: readonly string[] = [
    "../../etc/passwd",
    "..",
    "../asset.bin",
    "a/../asset.bin",
    "https://evil.example/x",
    "//evil.example/x",
    "evil.example/asset.bin",
    "a/b",
    "a%2f..%2fb",
    "a%00b",
    "a\\b",
    "a:b",
    "asset.bin?x=1",
    "asset.bin#x",
    "asset.bin ",
    " asset.bin",
    "asset .bin",
    ".hidden",
    "a..b",
    "x".repeat(65),
    "",
    "__proto__",
    "constructor",
    "toString",
    "hasOwnProperty",
    "ASSET.BIN",
    "asset.bin\n",
    "日本語.bin",
    "asset.bin\u0000",
  ];

  it.each(HOSTILE_NAMES)("名前 %j では取得しない（一覧にも形にも合わない）", async (name) => {
    const r = await rig({ legit: WAV_LIKE });
    const loader = createAssetLoader({
      manifest: manifestOf(must(toAssetName("asset.bin")), must(toContentHash("a".repeat(64))), WAV_LIKE.byteLength),
      pageOrigin: PAGE,
      config: { assetOrigin: ASSET_ORIGIN },
      fetch: r.fetch as unknown as typeof fetch,
      digest: digestSha256,
      loadTimeoutMs: must(toTimeoutMs(500)),
    });
    // 生成関数が通す名前（大文字・`__proto__` など）も、一覧に無いので読み込み側が拒む。生成関数が拒む名前は、型を迂回した入力として渡す。
    const made = toAssetName(name);
    expect(made === null || made === name).toBe(true);
    const result = await loader.fetchAsset("sfx", name as unknown as AssetName, must(toMagicBytes("RIFF")));
    expect(result.usable).toBe(false);
    expect(r.fetch).not.toHaveBeenCalled();
  });

  // SR-025: 名前が文字列でない値でも、例外を出さず取得しない
  it.each([null, undefined, 1, {}, ["asset.bin"], true])("名前が %j（文字列でない）", async (name) => {
    const r = await rig({ legit: WAV_LIKE });
    const loader = createAssetLoader({
      manifest: {},
      pageOrigin: PAGE,
      config: { assetOrigin: ASSET_ORIGIN },
      fetch: r.fetch as unknown as typeof fetch,
      digest: digestSha256,
      loadTimeoutMs: must(toTimeoutMs(500)),
    });
    const result = await loader.fetchAsset("sfx", name as unknown as AssetName, must(toMagicBytes("RIFF")));
    expect(result.usable).toBe(false);
    expect(r.fetch).not.toHaveBeenCalled();
  });

  // SR-025: 曲名の一覧（playlist）の中に URL やパスがあれば、その一覧ごと使わない
  it.each([
    '["https://evil.example/a.mid"]',
    '["../a.mid"]',
    '["a/b.mid"]',
    "[1]",
    '{"a": "b"}',
    '["ok.mid", null]',
    "not json",
    "\u0000",
  ])("playlist %s は使わない", async (body) => {
    const r = await rig({ legit: bytesOf(body) });
    expect((await r.run("playlist", body.charAt(0) === "\u0000" ? "RIFF" : "[")).usable).toBe(false);
  });

  // SR-025・SR-026: playlist の件数の上限（32 件）を超える一覧は使わない
  it("playlist が 33 件なら使わない、32 件なら使える", async () => {
    const names = (n: number): string => JSON.stringify(Array.from({ length: n }, (_, i) => `track${i}.mid`));
    expect((await (await rig({ legit: bytesOf(names(33)) })).run("playlist", "[")).usable).toBe(false);
    expect((await (await rig({ legit: bytesOf(names(32)) })).run("playlist", "[")).usable).toBe(true);
  });
});

describe("SR-006: 同じ名前で上書きされた素材を使わない", () => {
  // SR-006: 先頭の種別は正しいが、中身が違う（同じ大きさ）素材は、内容のハッシュで弾く
  it("先頭バイトと大きさが同じでも、中身が違えば使わない", async () => {
    const tampered = new Uint8Array(WAV_LIKE);
    tampered[tampered.byteLength - 1] = 0xff;
    const r = await rig({ legit: WAV_LIKE, served: () => new Response(buf(tampered)) });
    expect((await r.run()).usable).toBe(false);
  });

  // SR-006: 先頭バイトが違う（HTML のエラーページなど）素材は、ハッシュを見る前に弾く
  it("HTML が返ってきたら使わない", async () => {
    const r = await rig({ legit: WAV_LIKE, served: () => new Response("<!doctype html><script>alert(1)</script>") });
    expect((await r.run()).usable).toBe(false);
  });

  // SR-006: 失敗の応答（404・500・リダイレクト）は使わない
  it.each([404, 403, 500, 503])("HTTP %i は使わない", async (status) => {
    const r = await rig({ legit: WAV_LIKE, served: () => new Response(buf(WAV_LIKE), { status }) });
    expect((await r.run()).usable).toBe(false);
  });

  // SR-006: 通信の失敗・例外は、例外を投げず使えない素材として返す
  it("fetch が例外を投げても、読み込み器は例外を投げない", async () => {
    const r = await rig({
      legit: WAV_LIKE,
      served: () => {
        throw new TypeError("network down");
      },
    });
    await expect(r.run()).resolves.toMatchObject({ usable: false });
  });

  // SR-006: 本文を最後まで読む途中で失敗しても、同様に使えない
  it("本文の読み込み中の失敗", async () => {
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        controller.error(new Error("reset"));
      },
    });
    const r = await rig({ legit: WAV_LIKE, served: () => new Response(stream) });
    await expect(r.run()).resolves.toMatchObject({ usable: false });
  });
});

describe("SR-026: 大きい素材・細工した素材でメモリや時間を使い切らせない", () => {
  // SR-026: 宣言された大きさが一覧の大きさを超える応答は、本文を読まずに捨てる
  it("Content-Length が一覧より大きければ、本文を読まない", async () => {
    let pulled = 0;
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        pulled += 1;
        controller.enqueue(new Uint8Array(1024));
      },
    });
    const r = await rig({
      legit: WAV_LIKE,
      served: () => new Response(stream, { headers: { "content-length": String(10 * 1024 * 1024 * 1024) } }),
    });
    expect((await r.run()).usable).toBe(false);
    expect(pulled).toBeLessThanOrEqual(2);
  });

  // SR-026: Content-Length が嘘（小さく宣言して、実際は大量に送る）でも、上限で読みを打ち切る
  it("宣言を偽った無限の本文は、上限を超えた時点で打ち切る", async () => {
    let pulled = 0;
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        pulled += 1;
        controller.enqueue(new Uint8Array(64 * 1024));
      },
    });
    const r = await rig({ legit: WAV_LIKE, served: () => new Response(stream, { headers: { "content-length": "10" } }) });
    expect((await r.run()).usable).toBe(false);
    expect(pulled).toBeLessThan(8);
  });

  // SR-026: 応答が返らない（スロー攻撃）ときは、時間の上限で使えない素材にする
  it("応答が来なければ、読み込みの時間の上限で諦める", async () => {
    const r = await rig({ legit: WAV_LIKE, served: () => new Promise<Response>(() => undefined), timeoutMs: 50 });
    const start = Date.now();
    await expect(r.run()).resolves.toMatchObject({ usable: false });
    expect(Date.now() - start).toBeLessThan(2000);
  });

  // SR-026: 種類ごとの大きさの上限（playlist は 64 KiB）を、一覧が大きく宣言していても超えて読まない
  it("一覧の宣言が大きくても、種類ごとの上限を超える本文は使わない", async () => {
    const big = bytesOf(`["${"a".repeat(70 * 1024)}"]`);
    const r = await rig({ legit: big, declaredBytes: 10 * 1024 * 1024 });
    expect((await r.run("playlist", "[")).usable).toBe(false);
  });

  // SR-026: broadcast の大きさの上限は 64 MiB。一覧が超えて宣言していても、読みは 64 MiB を超えたところで打ち切る
  it("broadcast: 一覧が 128 MiB と宣言していても、64 MiB を超える本文は最後まで読まない", async () => {
    let pulled = 0;
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        pulled += 1;
        controller.enqueue(new Uint8Array(1024 * 1024));
      },
    });
    const r = await rig({ legit: WAV_LIKE, declaredBytes: 128 * 1024 * 1024, served: () => new Response(stream) });
    expect((await r.run("broadcast")).usable).toBe(false);
    expect(pulled).toBeLessThanOrEqual(70);
  });

  // SR-026: SoundFont のサンプル数が上限（4096）を超えるものは、合成器へ渡さない
  it("SoundFont のサンプル数 4097 は使わない、4096 は使える", async () => {
    expect((await (await rig({ legit: soundfontWithSamples(4097) })).run("soundfont", "RIFF")).usable).toBe(false);
    expect((await (await rig({ legit: soundfontWithSamples(4096) })).run("soundfont", "RIFF")).usable).toBe(true);
  });

  // SR-026: 構造が壊れた SoundFont（長さの宣言が全体を超える、項目の大きさが半端）は使わない
  it("壊れた SoundFont は例外を出さずに使わない", async () => {
    const lying = concat(bytesOf("RIFF"), u32(0xffffffff, true), bytesOf("sfbk"), new Uint8Array(32));
    const ragged = (() => {
      const shdr = chunk("shdr", new Uint8Array(45), true);
      const list = chunk("LIST", concat(bytesOf("pdta"), shdr), true);
      const form = concat(bytesOf("sfbk"), list);
      return concat(bytesOf("RIFF"), u32(form.byteLength, true), form);
    })();
    const none = concat(bytesOf("RIFF"), u32(4, true), bytesOf("sfbk"));
    for (const body of [lying, ragged, none]) {
      await expect((await rig({ legit: body })).run("soundfont", "RIFF")).resolves.toMatchObject({ usable: false });
    }
  });

  // SR-026: MIDI のトラック数・イベント数が上限を超えるもの、壊れたものは使わない
  it("MIDI: 宣言のトラック数 65 は使わない", async () => {
    expect((await (await rig({ legit: midiWithTracks(65, []) })).run("midi", "MThd")).usable).toBe(false);
  });
  it("MIDI: 実際のトラック数 65 は使わない", async () => {
    const tracks = Array.from({ length: 65 }, () => midiTrackWithEvents(1));
    expect((await (await rig({ legit: midiWithTracks(1, tracks) })).run("midi", "MThd")).usable).toBe(false);
  });
  it("MIDI: イベント数 500001 は使わない、500000 は使える", async () => {
    expect((await (await rig({ legit: midiWithTracks(1, [midiTrackWithEvents(500_001)]) })).run("midi", "MThd")).usable).toBe(false);
    expect((await (await rig({ legit: midiWithTracks(1, [midiTrackWithEvents(500_000)]) })).run("midi", "MThd")).usable).toBe(true);
  });
  it("MIDI: トラックの長さの宣言が全体を超える・可変長の数が途切れるものは使わない", async () => {
    const lying = concat(chunk("MThd", new Uint8Array([0, 1, 0, 1, 1, 0xe0]), false), bytesOf("MTrk"), u32(0x7fffffff, false), new Uint8Array(4));
    const vlq = midiWithTracks(1, [new Uint8Array([0x80, 0x80, 0x80, 0x80, 0x80])]);
    const noRunning = midiWithTracks(1, [new Uint8Array([0x00, 0x40, 0x40])]);
    for (const body of [lying, vlq, noRunning]) {
      await expect((await rig({ legit: body })).run("midi", "MThd")).resolves.toMatchObject({ usable: false });
    }
  });
});
