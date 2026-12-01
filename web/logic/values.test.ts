// 値の型の生成関数 toCount（web/logic/values.ts）の単体テスト。件数・要素数。0 以上の整数（Rust の `Count` と対応）。
// 出典: docs/tech-spec.md「型の制約チェック」（生成関数は違反を null で返し、例外を投げない）、values.ts の toCount の定義。
// 関連 FR: 件数を使う表示（FR-009 の無線ログの件数など）。値の検査は外部から来る数値に対して行う。

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import {
  extensionOf,
  toBrightness,
  toByteLimit,
  toContentTypeValue,
  toDeployOrigin,
  toDevLogMessage,
  toEventLimit,
  toFileExtension,
  toFileName,
  toFilePath,
  toHeaderName,
  toHeaderTemplate,
  toHeaderValue,
  toMilliseconds,
  toPixelCoord,
  toTimeoutMs,
  toWebOrigin,
  toCount,
} from "./values";
import type { FileName } from "./values";

describe("toCount（0 以上の整数）", () => {
  // 正常系と境界値: 0 は件数として有効（空の一覧）、1 はその次
  it.each([0, 1, 2, 50, 120, 1_000_000, Number.MAX_SAFE_INTEGER])("%p は件数として作れ、値は変わらない", (raw) => {
    expect(toCount(raw)).toBe(raw);
  });

  // 境界値: 0 の 1 つ外側（負）
  it.each([-1, -2, -1_000_000, Number.MIN_SAFE_INTEGER])("負の整数 %p は作れない（null）", (raw) => {
    expect(toCount(raw)).toBeNull();
  });

  // 異常系: 整数でない
  it.each([0.5, 1.5, 49.999, 1e-9, -0.5])("小数 %p は作れない（null）", (raw) => {
    expect(toCount(raw)).toBeNull();
  });

  // 異常系: 有限でない（JSON は NaN・無限大を null にするため、外から来る値の検査で必ず通る道）
  it.each([Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])("有限でない %p は作れない（null）", (raw) => {
    expect(toCount(raw)).toBeNull();
  });

  it("例外を投げない（どの入力でも値か null を返す）", () => {
    for (const raw of [0, -1, 0.1, Number.NaN, Number.POSITIVE_INFINITY, 1e300]) {
      expect(() => toCount(raw)).not.toThrow();
    }
  });

  // 出典: 値の定義「0 以上の整数」。値域: 安全な整数の全体（負も正も）
  it("プロパティ: 0 以上の整数は同じ値で作れ、負の整数は作れない", () => {
    fc.assert(
      fc.property(fc.integer({ min: Number.MIN_SAFE_INTEGER, max: Number.MAX_SAFE_INTEGER }), (n) => {
        const made = toCount(n);
        if (n >= 0) expect(made).toBe(n);
        else expect(made).toBeNull();
      }),
    );
  });

  // 出典: 値の定義「整数」。値域: 有限の double のうち整数でないもの
  it("プロパティ: 整数でない有限の数は作れない", () => {
    fc.assert(
      fc.property(
        fc.double({ noNaN: true, noDefaultInfinity: true }).filter((x) => !Number.isInteger(x)),
        (x) => toCount(x) === null,
      ),
    );
  });
});

// ---- 時間・画面・音の値（web-hud 2.3・3.1・3.4・3.5、web-audio-music 3.1、web-shell 2.2。type-consolidation.md の TS の節）----
const NON_FINITE = [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY];

describe("toMilliseconds（有限で 0 以上）", () => {
  it.each([0, 0.5, 80, 1e9])("%p は作れ、値は変わらない", (raw) => expect(toMilliseconds(raw)).toBe(raw));
  it.each([-1, -0.001, ...NON_FINITE])("%p は作れない（null）", (raw) => expect(toMilliseconds(raw)).toBeNull());
  it("プロパティ: 有限で 0 以上なら作れ、負なら作れない", () => {
    fc.assert(fc.property(fc.double({ noNaN: true, noDefaultInfinity: true }), (x) => (toMilliseconds(x) === null) === (x < 0)));
  });
});

describe("toTimeoutMs（1 以上の整数）", () => {
  it.each([1, 2, 2000, Number.MAX_SAFE_INTEGER])("%p は作れる", (raw) => expect(toTimeoutMs(raw)).toBe(raw));
  it.each([0, -1, 0.5, 1.5, ...NON_FINITE])("%p は作れない（null）", (raw) => expect(toTimeoutMs(raw)).toBeNull());
});

describe("toPixelCoord（有限の実数）", () => {
  it.each([0, -3.5, 600, 1e9, -1e9])("%p は作れる（負・小数も可）", (raw) => expect(toPixelCoord(raw)).toBe(raw));
  it.each(NON_FINITE)("%p は作れない（null）", (raw) => expect(toPixelCoord(raw)).toBeNull());
  it("プロパティ: 有限の数はすべて作れる", () => {
    fc.assert(fc.property(fc.double({ noNaN: true, noDefaultInfinity: true }), (x) => toPixelCoord(x) === x));
  });
});

describe("toBrightness（0〜255。範囲外は端へ丸める。NaN は 0）", () => {
  it.each([
    [0, 0],
    [128, 128],
    [255, 255],
    [-0.1, 0],
    [-1000, 0],
    [255.1, 255],
    [1e9, 255],
    [Number.POSITIVE_INFINITY, 255],
    [Number.NEGATIVE_INFINITY, 0],
    [Number.NaN, 0],
  ])("toBrightness(%p) は %p", (raw, expected) => expect(toBrightness(raw)).toBe(expected));
  it("プロパティ: 結果は常に 0〜255 で、範囲内の値は変わらない", () => {
    fc.assert(
      fc.property(fc.double({ noNaN: true }), (x) => {
        const b = toBrightness(x);
        expect(b).toBeGreaterThanOrEqual(0);
        expect(b).toBeLessThanOrEqual(255);
        // 明るさでは -0 と 0 に意味の違いが無いので、Object.is ではなく === で比べる
        if (x >= 0 && x <= 255) expect(b === x).toBe(true);
      }),
    );
  });
});

describe("toByteLimit・toEventLimit（1 以上の整数）", () => {
  it.each([toByteLimit, toEventLimit])("1 と大きな整数は作れる", (to) => {
    expect(to(1)).toBe(1);
    expect(to(1_000_000)).toBe(1_000_000);
  });
  it.each([toByteLimit, toEventLimit])("0・負・小数・有限でない値は作れない（null）", (to) => {
    for (const raw of [0, -1, 0.5, 1.5, ...NON_FINITE]) expect(to(raw)).toBeNull();
  });
});

describe("toDevLogMessage（1 文字以上）", () => {
  it("1 文字以上は作れる", () => {
    expect(toDevLogMessage("a")).toBe("a");
    expect(toDevLogMessage("起動に失敗した")).toBe("起動に失敗した");
  });
  it("空文字は作れない（null）", () => expect(toDevLogMessage("")).toBeNull());
});

describe("toWebOrigin（new URL(raw).origin と一致するページのオリジン。http も通す）", () => {
  it.each(["https://a.example", "http://a.example", "http://localhost:5173", "https://a.example:8443"])("%p は通す", (raw) => {
    expect(toWebOrigin(raw)).toBe(raw);
  });
  it.each(["https://a.example/", "https://a.example/x", "https://a.example?q=1", "https://u:p@a.example", "", "a.example", "not a url", "//a.example"])(
    "%p は null（末尾の / ・パス・クエリ・認証情報・URL でないもの）",
    (raw) => expect(toWebOrigin(raw)).toBeNull(),
  );
  it("例外を投げない", () => expect(() => toWebOrigin("::::")).not.toThrow());
});

// ---- 応答ヘッダー・配信の値（security-policy 4.5、infra 1 節）----
describe("toHeaderName（HTTP の token）", () => {
  it.each(["Cache-Control", "X-Content-Type-Options", "a", "A_b.c~d", "!#$%&'*+-.^_`|~"])("%p は通す", (raw) => expect(toHeaderName(raw)).toBe(raw));
  it.each(["", " ", "a b", "a:b", "a\nb", "a\r\n", "Cache-Control:", "日本語", "a(b)"])("%p は null", (raw) => expect(toHeaderName(raw)).toBeNull());
});

describe("toHeaderValue（印字可能な ASCII と水平タブ。前後の空白なし。空は可）", () => {
  it.each([
    "",
    "nosniff",
    "()",
    "max-age=31536000",
    "default-src 'self'; frame-ancestors 'none'",
    "camera=(), autoplay=(self)",
    "a\tb",
  ])("%p は通す", (raw) => expect(toHeaderValue(raw)).toBe(raw));
  it.each(["a\rb", "a\nb", "a\r\nSet-Cookie: x=1", "a\0b", " a", "a ", "\ta", "a\t", "日本語", "a\u007fb"])("%j は null（制御文字・前後の空白・非 ASCII）", (raw) =>
    expect(toHeaderValue(raw)).toBeNull(),
  );
  it("プロパティ: CR・LF・NUL を 1 つでも含む値は通さない（ヘッダー注入）", () => {
    fc.assert(
      fc.property(fc.string(), fc.constantFrom("\r", "\n", "\0"), fc.string(), (a, c, b) => toHeaderValue(`${a}${c}${b}`) === null),
    );
  });
});

describe("toDeployOrigin（https のみ、小文字のホスト、ポート・パス・認証情報なし）", () => {
  it.each(["https://stg.example.test", "https://a.b-c.example", "https://example", "https://a1.example"])("%p は通す", (raw) =>
    expect(toDeployOrigin(raw)).toBe(raw),
  );
  it.each([
    "http://stg.example.test",
    "https://stg.example.test/",
    "https://stg.example.test:8443",
    "https://stg.example.test/x",
    "https://u:p@stg.example.test",
    "https://STG.example.test",
    "https://-a.example",
    "https://a-.example",
    "https://a..example",
    "https://",
    "",
    "stg.example.test",
  ])("%p は null", (raw) => expect(toDeployOrigin(raw)).toBeNull());
});

describe("toFileName（英数字・_・-・.。先頭は . でない。.. なし。拡張子あり。/ と \\ なし）", () => {
  it.each(["index.html", "a.b.wav", "sfx-ping.wav", "a_b-c.JS", "x.1", "voice-helm-ack_heading.wav"])("%p は通す", (raw) => expect(toFileName(raw)).toBe(raw));
  it.each([".env", "a/b.js", "a\\b.js", "a..wav", "x.", "noext", "", ".", "..", "a b.js", "日本語.js", "../x.js", "a.b-"])("%p は null", (raw) =>
    expect(toFileName(raw)).toBeNull(),
  );
});

describe("toFileExtension と extensionOf", () => {
  it.each(["html", "wasm", "js", "mp3", "7z"])("拡張子 %p は通す", (raw) => expect(toFileExtension(raw)).toBe(raw));
  it.each(["", "HTML", "a.b", ".js", "j s"])("拡張子 %p は null（小文字の英数字だけ）", (raw) => expect(toFileExtension(raw)).toBeNull());
  const name = (raw: string): FileName => {
    const n = toFileName(raw);
    if (n === null) throw new Error("テストの前提の名前を作れなかった");
    return n;
  };
  it("extensionOf は最後の . の後ろを小文字にして取る（A.HTML は html）", () => {
    expect(extensionOf(name("A.HTML"))).toBe("html");
    expect(extensionOf(name("a.b.wav"))).toBe("wav");
    expect(extensionOf(name("index.html"))).toBe("html");
  });
});

describe("toContentTypeValue（型/部分型 に「; 名前=値」を続けてよい）", () => {
  it.each(["text/html; charset=utf-8", "application/wasm", "audio/wav", "image/svg+xml", "text/plain; charset=utf-8; format=flowed"])("%p は通す", (raw) =>
    expect(toContentTypeValue(raw)).toBe(raw),
  );
  it.each(["text/html;charset=utf-8", "text/html; charset=utf-8\n", "text/html\r\nX: y", "text", "/html", "text/", "", "text/html; ", "text/html; charset", "text html"])(
    "%j は null",
    (raw) => expect(toContentTypeValue(raw)).toBeNull(),
  );
});

describe("toHeaderTemplate（{assetOrigin}・{crossOriginResourcePolicy} の印だけを含んでよい。改行・NUL・ほかの { } は拒む）", () => {
  it.each([
    "default-src 'self' {assetOrigin}",
    "{crossOriginResourcePolicy}",
    "{assetOrigin}{assetOrigin}",
    "connect-src 'self' {assetOrigin}; img-src {assetOrigin}",
    "max-age=63072000; includeSubDomains",
    "same-origin",
    "",
  ])("%j は通す", (raw) => expect(toHeaderTemplate(raw)).toBe(raw));
  it.each([
    "{other}",
    "{",
    "}",
    "{assetOrigin",
    "assetOrigin}",
    "{{assetOrigin}}",
    "{ assetOrigin }",
    "{AssetOrigin}",
    "a {assetOrigin} {other}",
    "a\nb",
    "a\rb",
    "a\u0000b",
    "{assetOrigin}\n",
  ])("%j は null", (raw) => expect(toHeaderTemplate(raw)).toBeNull());
  it("プロパティ: 改行・CR・NUL を含む文字列は必ず null で、例外を投げない", () => {
    fc.assert(
      fc.property(fc.string(), fc.constantFrom("\r", "\n", "\u0000"), fc.string(), (a, c, b) => toHeaderTemplate(`${a}${c}${b}`) === null),
    );
  });
  it("プロパティ: 通った値に、印以外の { } は残らない", () => {
    fc.assert(
      fc.property(fc.string(), (s) => {
        const t = toHeaderTemplate(s);
        return t === null || !/[{}]/.test(s.replace(/\{(?:assetOrigin|crossOriginResourcePolicy)\}/g, ""));
      }),
    );
  });
});

describe("toFilePath（空でなく / 始まりか C:\\ C:/ 始まり。.. の区間と NUL を含まない）", () => {
  it.each(["/a/b.json", "/", "C:\\x\\y", "C:/x/y", "c:\\x", "/a/..b", "/a/b..", "/a/./b", "/a/.../b"])("%j は通す", (raw) =>
    expect(toFilePath(raw)).toBe(raw),
  );
  it.each([
    "",
    "a/b",
    "./a",
    "../a",
    "/..",
    "/a/../b",
    "/a/b/..",
    "/a\\..\\b",
    "C:\\a\\..\\b",
    "C:/a/..",
    "C:\\..",
    "C:",
    "C:x",
    "\\\\server\\share",
    "/a\u0000b",
    "C:\\a\u0000",
  ])("%j は null", (raw) => expect(toFilePath(raw)).toBeNull());
  it("プロパティ: 通った値は .. の区間と NUL を含まず、例外を投げない", () => {
    fc.assert(
      fc.property(fc.string(), (s) => {
        const p = toFilePath(s);
        return p === null || (!s.includes("\u0000") && !s.split(/[\\/]/).includes(".."));
      }),
    );
  });
});
