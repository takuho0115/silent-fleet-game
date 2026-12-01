// web/logic/types.ts の生成関数・読み取り関数の単体テスト。
// 対象: toAssetOriginFor、presenceOf、parseAssetManifest、parseDeployOrigins。
// 出典: .claude/records/plans/type-consolidation.md の TS の節（単体テストの依頼）、docs/detailed-design/web-audio-music.md 3.1・3.2、
//       security-policy 4.5（RL-10・SR-027: 素材の取得先は HTTPS。ローカルだけ、ページと同じ http を通す）。
// 検査関数は違反を null で返し、例外を投げない。

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import { fillHeaderTemplate, parseAssetManifest, parseDeployOrigins, presenceOf, toAssetOriginFor, toPlaybackOffset } from "./types";
import { toDeployOrigin, toHeaderTemplate, toWebOrigin } from "./values";
import type { DeployOrigin, WebOrigin } from "./values";

const page = (raw: string): WebOrigin => {
  const o = toWebOrigin(raw);
  if (o === null) throw new Error("テストの前提のオリジンを作れなかった");
  return o;
};

describe("toPlaybackOffset（止めた音の再生位置。0 以上の有限の数。web-audio-cues 3.2）", () => {
  it.each([0, 0.5, 12.25, 1e6])("%p は通す", (raw) => {
    expect(toPlaybackOffset(raw)).toBe(raw);
  });

  it.each([-0.001, -1, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])("%p は拒む（null）", (raw) => {
    expect(toPlaybackOffset(raw)).toBeNull();
  });

  it("任意の有限の 0 以上は通し、負の数は拒む", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 1e9, noNaN: true }), (n) => toPlaybackOffset(n) === n),
    );
    fc.assert(
      fc.property(fc.double({ max: -Number.MIN_VALUE, noNaN: true }), (n) => toPlaybackOffset(n) === null),
    );
  });
});

describe("toAssetOriginFor（取得先をページのオリジンとの関係まで見て検査する。RL-10・SR-027）", () => {
  it.each(["https://assets.example", "https://a.b-c.example", "https://assets.example.test"])("HTTPS の %p は、ページが何であっても通す", (raw) => {
    expect(toAssetOriginFor(raw, page("https://app.example"))).toBe(raw);
    expect(toAssetOriginFor(raw, page("http://localhost:5173"))).toBe(raw);
  });

  it("http://localhost:5173 は、ページのオリジンが同じときだけ通す", () => {
    expect(toAssetOriginFor("http://localhost:5173", page("http://localhost:5173"))).toBe("http://localhost:5173");
    expect(toAssetOriginFor("http://localhost:5173", page("http://localhost:5174"))).toBeNull();
    expect(toAssetOriginFor("http://localhost:5173", page("https://app.example"))).toBeNull();
  });

  it.each(["http://127.0.0.1:5174", "http://[::1]:5173"])("ローカルの %p も、ページと同じオリジンのときだけ通し、違えば null", (raw) => {
    expect(toAssetOriginFor(raw, page(raw))).toBe(raw);
    expect(toAssetOriginFor(raw, page("http://127.0.0.1:5173"))).toBeNull();
  });

  it("ローカルでないホストの http は、ページと同じオリジンでも通さない（http://assets.example は null）", () => {
    expect(toAssetOriginFor("http://assets.example", page("http://assets.example"))).toBeNull();
    expect(toAssetOriginFor("http://assets.example", page("https://app.example"))).toBeNull();
  });

  it.each(["https://a.example/x", "https://a.example/", "https://a.example?q=1", "https://u:p@a.example", "", "assets.example", "ftp://a.example", "javascript:alert(1)", "https://"])(
    "形が違う %j は null（パス・末尾の /・クエリ・認証情報・別のスキーム）",
    (raw) => {
      expect(toAssetOriginFor(raw, page("https://app.example"))).toBeNull();
    },
  );

  it("例外を投げない", () => {
    expect(() => toAssetOriginFor("::::", page("http://localhost:5173"))).not.toThrow();
  });

  // 出典: SR-027。値域: 任意の文字列。http で始まるものは、ページと同じ・ローカルのとき以外は通らない
  it("プロパティ: 結果が null でなければ、HTTPS か、ページと同じ文字列である", () => {
    const p = page("http://localhost:5173");
    fc.assert(
      fc.property(fc.string(), (raw) => {
        const r = toAssetOriginFor(raw, p);
        if (r !== null) expect(raw.startsWith("https://") || raw === p).toBe(true);
      }),
    );
  });
});

describe("presenceOf（真偽 → 有る・無い）", () => {
  it("true は present、false は absent", () => {
    expect(presenceOf(true)).toBe("present");
    expect(presenceOf(false)).toBe("absent");
  });
});

describe("parseAssetManifest（外から来た素材の目録を読む）", () => {
  const HASH = "a".repeat(64);
  const entry = { hash: HASH, bytes: 1234 };

  it("正しい目録はそのまま読める", () => {
    expect(parseAssetManifest({ "sfx-ping.wav": entry, "broadcast.wav": { hash: "0".repeat(64), bytes: 1 } })).toEqual({
      "sfx-ping.wav": entry,
      "broadcast.wav": { hash: "0".repeat(64), bytes: 1 },
    });
  });

  it("空の目録は空のまま読める（null ではない）", () => {
    expect(parseAssetManifest({})).toEqual({});
  });

  it.each([null, undefined, "text", 1, true, [], [entry]])("オブジェクトでない %j は null", (raw) => {
    expect(parseAssetManifest(raw)).toBeNull();
  });

  it("読めない項目は落とし、読める項目は残す（目録全体は null にしない）", () => {
    const m = parseAssetManifest({
      "ok.wav": entry,
      "short-hash.wav": { hash: "a".repeat(63), bytes: 10 },
      "upper-hash.wav": { hash: "A".repeat(64), bytes: 10 },
      "zero-bytes.wav": { hash: HASH, bytes: 0 },
      "frac-bytes.wav": { hash: HASH, bytes: 1.5 },
      "str-bytes.wav": { hash: HASH, bytes: "10" },
      "no-hash.wav": { bytes: 10 },
      "null-entry.wav": null,
      "str-entry.wav": "x",
    });
    expect(m).toEqual({ "ok.wav": entry });
  });

  it.each(["a/b.wav", "../x.wav", "..", "a..b.wav", ".hidden.wav", "", "a:b.wav", "a b.wav", "x".repeat(65)])(
    "AssetName の形式に合わないキー %j は落とす（.. や / を含むもの）",
    (key) => {
      expect(parseAssetManifest({ [key]: entry, "ok.wav": entry })).toEqual({ "ok.wav": entry });
    },
  );

  it("キーの長さの境界: 64 文字は残し、65 文字は落とす", () => {
    const k64 = `${"x".repeat(60)}.wav`;
    expect(Object.keys(parseAssetManifest({ [k64]: entry }) ?? {})).toEqual([k64]);
    expect(parseAssetManifest({ [`${"x".repeat(61)}.wav`]: entry })).toEqual({});
  });

  it("例外を投げない", () => {
    expect(() => parseAssetManifest({ "a.wav": { hash: {}, bytes: [] } })).not.toThrow();
  });
});

describe("parseDeployOrigins（deploy/env/<環境>.json の正本の形）", () => {
  const ok = { pageOrigin: "https://stg.example.test", assetOrigin: "https://assets.stg.example.test" };

  it("キーがちょうど 2 つで、両方が DeployOrigin なら読める", () => {
    expect(parseDeployOrigins(ok)).toEqual(ok);
  });

  it("キーの順が違っても読める", () => {
    expect(parseDeployOrigins({ assetOrigin: ok.assetOrigin, pageOrigin: ok.pageOrigin })).toEqual(ok);
  });

  it.each([null, undefined, "x", 1, [], [ok]])("オブジェクトでない %j は null", (raw) => {
    expect(parseDeployOrigins(raw)).toBeNull();
  });

  it("キーが 2 つでなければ null（足りない・余分）", () => {
    expect(parseDeployOrigins({})).toBeNull();
    expect(parseDeployOrigins({ pageOrigin: ok.pageOrigin })).toBeNull();
    expect(parseDeployOrigins({ assetOrigin: ok.assetOrigin })).toBeNull();
    expect(parseDeployOrigins({ ...ok, extra: "https://c.example" })).toBeNull();
  });

  it("キーの名前が違えば null（2 つでも別の名前）", () => {
    expect(parseDeployOrigins({ pageOrigin: ok.pageOrigin, assets: ok.assetOrigin })).toBeNull();
  });

  it.each([
    "http://stg.example.test",
    "https://stg.example.test/",
    "https://stg.example.test:8443",
    "https://STG.example.test",
    "https://u:p@stg.example.test",
    "",
  ])("どちらかの値が DeployOrigin でなければ null（%j）", (bad) => {
    expect(parseDeployOrigins({ ...ok, pageOrigin: bad })).toBeNull();
    expect(parseDeployOrigins({ ...ok, assetOrigin: bad })).toBeNull();
  });

  it("値が文字列でなければ null", () => {
    expect(parseDeployOrigins({ pageOrigin: 1, assetOrigin: ok.assetOrigin })).toBeNull();
    expect(parseDeployOrigins({ pageOrigin: ok.pageOrigin, assetOrigin: null })).toBeNull();
  });

  it("例外を投げない", () => {
    expect(() => parseDeployOrigins({ pageOrigin: {}, assetOrigin: [] })).not.toThrow();
  });
});

describe("fillHeaderTemplate（雛形の印を置き換え、toHeaderValue で検査する）", () => {
  const tpl = (raw: string) => {
    const t = toHeaderTemplate(raw);
    if (t === null) throw new Error("テストの前提の雛形を作れなかった");
    return t;
  };
  const origin = toDeployOrigin("https://assets.example.test");
  if (origin === null) throw new Error("テストの前提のオリジンを作れなかった");
  const values = { assetOrigin: origin, crossOriginResourcePolicy: "same-site" as const };
  const withOrigin = (raw: string) => ({ assetOrigin: raw as unknown as DeployOrigin, crossOriginResourcePolicy: "same-origin" as const }); // 型の迂回: 生成関数が拒む値を渡す

  it("{assetOrigin} を取得先に置き換える", () => {
    expect(fillHeaderTemplate(tpl("default-src 'self' {assetOrigin}"), values)).toBe("default-src 'self' https://assets.example.test");
  });
  it("{crossOriginResourcePolicy} を置き換える", () => {
    expect(fillHeaderTemplate(tpl("{crossOriginResourcePolicy}"), values)).toBe("same-site");
    expect(fillHeaderTemplate(tpl("{crossOriginResourcePolicy}"), { ...values, crossOriginResourcePolicy: "same-origin" })).toBe("same-origin");
  });
  it("同じ印が複数あれば全部置き換える。印の無い雛形はそのまま", () => {
    expect(fillHeaderTemplate(tpl("{assetOrigin} {assetOrigin}"), values)).toBe("https://assets.example.test https://assets.example.test");
    expect(fillHeaderTemplate(tpl("max-age=63072000"), values)).toBe("max-age=63072000");
  });
  it("assetOrigin が null なら印を空に置き換える", () => {
    const nul = { ...values, assetOrigin: null };
    expect(fillHeaderTemplate(tpl("{assetOrigin}"), nul)).toBe("");
    expect(fillHeaderTemplate(tpl("connect-src 'self' {assetOrigin}; img-src 'self'"), nul)).toBe("connect-src 'self' ; img-src 'self'");
  });
  it("置き換えた後に末尾が空白になる値は null（空白の整理は呼ぶ側の仕事）", () => {
    expect(fillHeaderTemplate(tpl("default-src 'self' {assetOrigin}"), { ...values, assetOrigin: null })).toBeNull();
  });
  it.each(["$&", "$'", "$`", "$1", "$$"])("値の %s は置き換えの記法として解釈せず、そのまま入る", (raw) => {
    expect(fillHeaderTemplate(tpl("a {assetOrigin} b"), withOrigin(raw))).toBe(`a ${raw} b`);
  });
  it.each(["https://a.test\r\nX: y", "https://a.test\n", "a\u0000b"])("置き換え後に改行・NUL を含む値（%j）は null", (raw) => {
    expect(fillHeaderTemplate(tpl("x {assetOrigin} y"), withOrigin(raw))).toBeNull();
  });
  it("例外を投げない", () => {
    expect(() => fillHeaderTemplate(tpl("{assetOrigin}"), withOrigin("\r\n"))).not.toThrow();
  });
});
