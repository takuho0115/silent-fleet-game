// セキュリティテスト: すべての応答に付けるヘッダーの一式（SR-002・SR-052・SR-053・SR-054）を、ローカルで確かめられる範囲で確かめる。
// 出典: docs/security-policy.md 4.5「すべての応答に付けるヘッダーの一式」、docs/infra.md 1 節「応答ヘッダーの一式」「ローカル（Vite）」、3 節の 3・4、
//       docs/threat-model.md SR-052〜SR-054。
//
// 確かめるもの（infra 1 節「ローカルで確かめられる範囲」）:
//   1. 1 か所の定義（deploy/response-headers.json）と、環境の正本（deploy/env/<環境>.json）の形
//   2. 定義から作る一式（本体用・素材用）の中身: security-policy 4.5 の表と、止める機能の一覧（security-policy の本文と同期）
//   3. 生成物: `_headers`、transform-rules.<環境>.json、拡張子ごとの Content-Type の表
//   4. Vite の `server.headers`・`preview.headers` が、同じ生成関数の返り値であること（HSTS は付けない）
//   5. `npm run preview` に対して、ビルドした配信物の HTML・JS・wasm・/config.json・存在しないパス（404）の応答に、一式が値まで一致して付く
//      `npm run dev` に対して、HTML と存在しないパス（404）の応答で同じ確認をする
// 確かめられないもの（配置後の確認 infra 3 節の 8 だけで確かめる）: Cloudflare 側の挙動（_headers の 404 への適用、Transform Rule、R2 の Content-Type、HSTS）。
//
// 実装が足す公開物（このテストが仕様。名前は設計に無く、設計の曖昧さとして返却に挙げる）:
//   deploy/response-headers.ts（vite.config.ts と配置の工程が同じ生成コードとして import する）:
//     generateHeaders(target: "page" | "asset", origins: { pageOrigin: string; assetOrigin: string }, options: { hsts: boolean }): Record<string, string>
//       本体用・素材用の一式。Content-Type は含めない（拡張子ごとの値は contentTypeFor が決め、ファイルごとに付けるため）
//     generateHeadersFile(origins): string                 本体の `_headers`（先頭の `/*` の 1 規則に、HSTS つきの一式。個別のパスの規則は足さない）
//     generateTransformRules(origins): unknown             素材用の Response Header Transform Rules（JSON にできる値。ホスト名が assetOrigin のホストのとき一式を付ける）
//     generateLocalHeaders(mode: "dev" | "preview"): Record<string, string>   Vite の server.headers・preview.headers に渡す値（HSTS なし。dev だけ CSP の connect-src に ws://localhost を足す）
//     contentTypeFor(fileName: string): string             拡張子の表から引く。表に無い拡張子は例外（配置せず、生成が失敗する）
//   deploy/response-headers.json: 唯一の定義（ドメインを持たない。依存する値は {assetOrigin} などの置き換えの印）
//   deploy/env/stg.json・deploy/env/prod.json: { pageOrigin, assetOrigin } の 2 つだけ
//   vite.config.ts: server.headers = generateLocalHeaders("dev")、preview.headers = generateLocalHeaders("preview")、appType = "mpa"（存在しないパスを 404 にする）
//   web 側の配信物に 404.html（短い文言だけ）。SPA の代替（見つからないパスを index.html の 200 にする）は使わない

import { describe, it, expect, beforeAll, afterAll } from "vitest";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build, createServer, preview } from "vite";
import type { Enablement } from "../logic/types";

const ROOT: string = join(__dirname, "..", "..");
const CONFIG_FILE: string = join(ROOT, "vite.config.ts");
const read = (file: string): string => readFileSync(file, "utf8");

type HeaderMap = Readonly<Record<string, string>>;
interface Origins {
  readonly pageOrigin: string;
  readonly assetOrigin: string;
}
interface HeaderApi {
  generateHeaders(target: "page" | "asset", origins: Origins, options: { hsts: Enablement }): HeaderMap;
  generateHeadersFile(origins: Origins): string;
  generateTransformRules(origins: Origins): unknown;
  generateLocalHeaders(mode: "dev" | "preview"): HeaderMap;
  contentTypeFor(fileName: string): string;
}

// 実装がまだ無い間は import が失敗し、このファイルのテストは失敗する（型検査は通すため、指定を変数にして動的に読む）
async function api(): Promise<HeaderApi> {
  const file: string = join(ROOT, "deploy", "response-headers.ts");
  return (await import(/* @vite-ignore */ file)) as HeaderApi;
}

const STG: Origins = { pageOrigin: "https://stg.example.test", assetOrigin: "https://assets-stg.example.test" };
const PROD: Origins = { pageOrigin: "https://example.test", assetOrigin: "https://assets.example.test" };
const SAME_ORIGIN: Origins = { pageOrigin: "https://example.test", assetOrigin: "https://example.test" };

// ---- 小さな道具 ----
const pick = (headers: HeaderMap, name: string): string | undefined => Object.entries(headers).find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1];
const names = (headers: HeaderMap): string[] => Object.keys(headers).map((k) => k.toLowerCase()).sort();

function csp(headers: HeaderMap): Map<string, string[]> {
  const value: string = pick(headers, "Content-Security-Policy") ?? "";
  const out = new Map<string, string[]>();
  for (const part of value.split(";").map((p) => p.trim()).filter((p) => p !== "")) {
    const [directive, ...sources] = part.split(/\s+/);
    out.set(String(directive), sources);
  }
  return out;
}

function permissions(headers: HeaderMap): Map<string, string> {
  const out = new Map<string, string>();
  for (const part of (pick(headers, "Permissions-Policy") ?? "").split(",").map((p) => p.trim()).filter((p) => p !== "")) {
    const [feature, ...rest] = part.split("=");
    out.set(String(feature), rest.join("="));
  }
  return out;
}

// security-policy 4.5「止める機能」の本文から名前を取る（一覧は security-policy を先に直す。定義との同期を保つ）
function stopList(): string[] {
  const md: string = read(join(ROOT, "docs", "security-policy.md"));
  const line: string = /##### 止める機能\s+([^\n]+)/.exec(md)?.[1] ?? "";
  return [...line.matchAll(/`([a-z0-9-]+)`/g)].map((m) => String(m[1]));
}

describe("止める機能の一覧（security-policy 4.5 の本文が正）", () => {
  it("本文から 29 の機能名を読み取れる（このテストの前提）", () => {
    const list = stopList();
    expect(list).toHaveLength(29);
    expect(new Set(list).size).toBe(29);
    expect(list).toEqual(expect.arrayContaining(["camera", "microphone", "geolocation", "midi", "fullscreen", "gamepad", "clipboard-read", "interest-cohort"]));
  });
});

describe("1 か所の定義と環境の正本（SR-052〜SR-054。infra 1 節）", () => {
  const definitionPath: string = join(ROOT, "deploy", "response-headers.json");

  it("deploy/response-headers.json があり、JSON として読める", () => {
    expect(existsSync(definitionPath)).toBe(true);
    expect(() => JSON.parse(read(definitionPath))).not.toThrow();
  });

  it("定義はドメインを持たない（http(s):// の URL を書かず、依存する値は {assetOrigin} の置き換えの印にする）", () => {
    const text: string = read(definitionPath);
    expect(text).not.toMatch(/https?:\/\//);
    expect(text).toContain("{assetOrigin}");
  });

  it("SR-054 定義に、止める機能の一覧（security-policy 4.5 の 29 件）がすべて載る", () => {
    const text: string = read(definitionPath);
    for (const feature of stopList()) expect(text, feature).toContain(feature);
  });

  it("SR-052 定義に、拡張子ごとの Content-Type の表がある（html・js・css・wasm・json・wav）", () => {
    const text: string = read(definitionPath);
    for (const ext of ["html", "js", "css", "wasm", "json", "wav"]) expect(text, ext).toContain(ext);
  });

  it.each(["stg", "prod"])("deploy/env/%s.json は pageOrigin と assetOrigin の 2 つだけを持つ（正本）", (env) => {
    const file = join(ROOT, "deploy", "env", `${env}.json`);
    expect(existsSync(file)).toBe(true);
    const value = JSON.parse(read(file)) as Record<string, unknown>;
    expect(Object.keys(value).sort()).toEqual(["assetOrigin", "pageOrigin"]);
  });

  it.each(["stg", "prod"])("deploy/env/%s.json のオリジンは https のオリジンだけ（パス・クエリ・認証情報・ポートなし）", (env) => {
    const value = JSON.parse(read(join(ROOT, "deploy", "env", `${env}.json`))) as Record<string, string>;
    for (const key of ["pageOrigin", "assetOrigin"]) {
      const url = new URL(String(value[key]));
      expect(url.protocol, key).toBe("https:");
      expect(url.origin, key).toBe(value[key]);
      expect(url.port, key).toBe("");
      expect(url.username + url.password, key).toBe("");
    }
  });

  // web-shell 照合規則（infra 1 節）: stg は stg.<base> と assets-stg.<base>、prod は <base> と assets.<base>
  it("環境の正本の本体と素材のホストは、照合規則（stg. / assets-stg. / assets.）に合う", () => {
    const stg = JSON.parse(read(join(ROOT, "deploy", "env", "stg.json"))) as Origins;
    const prod = JSON.parse(read(join(ROOT, "deploy", "env", "prod.json"))) as Origins;
    const stgPage = new URL(stg.pageOrigin).hostname;
    const stgBase = stgPage.replace(/^stg\./, "");
    expect(stgPage.startsWith("stg.")).toBe(true);
    expect(new URL(stg.assetOrigin).hostname).toBe(`assets-stg.${stgBase}`);
    expect(new URL(prod.assetOrigin).hostname).toBe(`assets.${new URL(prod.pageOrigin).hostname}`);
  });
});

describe.each([
  ["stg", STG],
  ["prod", PROD],
] as const)("本体用の一式（%s）: security-policy 4.5 の表", (_env, origins) => {
  const page = async (): Promise<HeaderMap> => (await api()).generateHeaders("page", origins, { hsts: "on" });

  it("SR-052 X-Content-Type-Options は nosniff", async () => {
    expect(pick(await page(), "X-Content-Type-Options")).toBe("nosniff");
  });

  it("SR-053 Referrer-Policy は no-referrer（strict-origin-when-cross-origin ではない）", async () => {
    expect(pick(await page(), "Referrer-Policy")).toBe("no-referrer");
  });

  it("SR-002 Strict-Transport-Security は max-age=31536000 だけ（includeSubDomains と preload は付けない）", async () => {
    expect(pick(await page(), "Strict-Transport-Security")).toBe("max-age=31536000");
  });

  it("SR-005 Cross-Origin-Resource-Policy は、本体と素材が同じサイトの別オリジンなので same-site", async () => {
    expect(pick(await page(), "Cross-Origin-Resource-Policy")).toBe("same-site");
  });

  it("SR-001 CSP は default-src 'self' を基にし、frame-ancestors 'none' をヘッダーで付ける", async () => {
    const policy = csp(await page());
    expect(policy.get("default-src")).toEqual(["'self'"]);
    expect(policy.get("frame-ancestors")).toEqual(["'none'"]);
  });

  it("SR-022 CSP の script-src は 'wasm-unsafe-eval' を足し、'unsafe-inline'・'unsafe-eval' を使わない", async () => {
    const headers = await page();
    expect(csp(headers).get("script-src")).toEqual(expect.arrayContaining(["'self'", "'wasm-unsafe-eval'"]));
    const all: string = pick(headers, "Content-Security-Policy") ?? "";
    expect(all).not.toContain("'unsafe-inline'");
    expect(all).not.toContain("'unsafe-eval'");
  });

  it("SR-029 CSP の connect-src・media-src は、配信元と素材用のオリジン 1 つだけ。外部の URL はそれ以外に現れない", async () => {
    const headers = await page();
    const policy = csp(headers);
    for (const directive of ["connect-src", "media-src"]) {
      expect([...(policy.get(directive) ?? [])].sort(), directive).toEqual(["'self'", origins.assetOrigin].sort());
    }
    const urls = [...(pick(headers, "Content-Security-Policy") ?? "").matchAll(/https?:\/\/[^\s;]+/g)].map((m) => m[0]);
    for (const url of urls) expect(url).toBe(origins.assetOrigin);
    expect(pick(headers, "Content-Security-Policy")).not.toMatch(/(^|[\s;])\*([\s;]|$)/);
  });

  it("SR-054 Permissions-Policy は止める機能 29 件をすべて () にし、許すのは autoplay=(self) だけ", async () => {
    const map = permissions(await page());
    for (const feature of stopList()) expect(map.get(feature), feature).toBe("()");
    expect(map.get("autoplay")).toBe("(self)");
    expect([...map.keys()].sort()).toEqual([...stopList(), "autoplay"].sort());
  });

  it("Content-Type はここに含めない（拡張子ごとの値は表から、ファイルごとに付ける）。個別のパス用のヘッダーも無い", async () => {
    const headers = await page();
    expect(pick(headers, "Content-Type")).toBeUndefined();
    expect(names(headers)).toEqual(
      ["content-security-policy", "cross-origin-resource-policy", "permissions-policy", "referrer-policy", "strict-transport-security", "x-content-type-options"].sort(),
    );
  });

  it("HSTS を付けない指定（hsts: false）では、Strict-Transport-Security だけが外れる", async () => {
    const without = (await api()).generateHeaders("page", origins, { hsts: "off" });
    expect(pick(without, "Strict-Transport-Security")).toBeUndefined();
    expect(names(without)).toEqual(names(await page()).filter((n) => n !== "strict-transport-security"));
  });
});

describe.each([
  ["stg", STG],
  ["prod", PROD],
] as const)("素材用の一式（%s）: security-policy 4.5 の表", (_env, origins) => {
  const asset = async (): Promise<HeaderMap> => (await api()).generateHeaders("asset", origins, { hsts: "on" });

  it("SR-052 CSP は default-src 'none'; sandbox; frame-ancestors 'none' だけ（文書として開かれても、スクリプトを動かさず何も読み込ませない）", async () => {
    const policy = csp(await asset());
    expect([...policy.keys()].sort()).toEqual(["default-src", "frame-ancestors", "sandbox"]);
    expect(policy.get("default-src")).toEqual(["'none'"]);
    expect(policy.get("sandbox")).toEqual([]);
    expect(policy.get("frame-ancestors")).toEqual(["'none'"]);
  });

  it("SR-052・SR-053・SR-002・SR-005 nosniff・no-referrer・HSTS・same-site を本体と同じ値で付ける", async () => {
    const headers = await asset();
    expect(pick(headers, "X-Content-Type-Options")).toBe("nosniff");
    expect(pick(headers, "Referrer-Policy")).toBe("no-referrer");
    expect(pick(headers, "Strict-Transport-Security")).toBe("max-age=31536000");
    expect(pick(headers, "Cross-Origin-Resource-Policy")).toBe("same-site");
  });

  it("SR-054 Permissions-Policy は本体と同じ（止める機能 29 件は () 、autoplay=(self)）", async () => {
    const lib = await api();
    expect(pick(lib.generateHeaders("asset", origins, { hsts: "on" }), "Permissions-Policy")).toBe(
      pick(lib.generateHeaders("page", origins, { hsts: "on" }), "Permissions-Policy"),
    );
  });

  it("素材用の一式に、本体の CSP の許可先（素材用ドメイン）や Access-Control-Allow-Origin: * を含めない", async () => {
    const headers = await asset();
    expect(JSON.stringify(headers)).not.toContain(origins.assetOrigin);
    expect(pick(headers, "Access-Control-Allow-Origin")).toBeUndefined();
  });

  it("Content-Type は含めない（R2 に置くときに表から指定する）", async () => {
    expect(pick(await asset(), "Content-Type")).toBeUndefined();
  });
});

describe("Cross-Origin-Resource-Policy の決め方（infra 1 節）", () => {
  it("本体と素材が同じオリジンなら same-origin", async () => {
    const lib = await api();
    for (const target of ["page", "asset"] as const) {
      expect(pick(lib.generateHeaders(target, SAME_ORIGIN, { hsts: "on" }), "Cross-Origin-Resource-Policy"), target).toBe("same-origin");
    }
  });

  it("同じサイトの別オリジンなら same-site（本体・素材の両方）", async () => {
    const lib = await api();
    for (const target of ["page", "asset"] as const) {
      expect(pick(lib.generateHeaders(target, PROD, { hsts: "on" }), "Cross-Origin-Resource-Policy"), target).toBe("same-site");
    }
  });
});

describe("生成物: `_headers`（infra 1 節、3 節の 4）", () => {
  const parse = (text: string): { rules: string[]; headers: Record<string, string> } => {
    const rules: string[] = [];
    const headers: Record<string, string> = {};
    for (const line of text.split("\n")) {
      if (line.trim() === "" || line.trim().startsWith("#")) continue;
      if (/^\s/.test(line)) {
        const at = line.indexOf(":");
        headers[line.slice(0, at).trim().toLowerCase()] = line.slice(at + 1).trim();
      } else {
        rules.push(line.trim());
      }
    }
    return { rules, headers };
  };

  it.each([
    ["stg", STG],
    ["prod", PROD],
  ] as const)("SR-052〜054 %s の `_headers` は先頭の `/*` の 1 規則だけで、個別のパスの規則を足さない", async (_env, origins) => {
    const { rules } = parse((await api()).generateHeadersFile(origins));
    expect(rules).toEqual(["/*"]);
  });

  it.each([
    ["stg", STG],
    ["prod", PROD],
  ] as const)("%s の `_headers` の一式は、定義から作った本体用の一式（HSTS つき）と、全ヘッダー・値まで一致する", async (_env, origins) => {
    const lib = await api();
    const expected = Object.fromEntries(Object.entries(lib.generateHeaders("page", origins, { hsts: "on" })).map(([k, v]) => [k.toLowerCase(), v]));
    expect(parse(lib.generateHeadersFile(origins)).headers).toEqual(expected);
  });

  it("`_headers` に SPA の代替（/* /index.html 200）を書かない（見つからないパスを 200 にしない）", async () => {
    const text = (await api()).generateHeadersFile(PROD);
    expect(text).not.toMatch(/index\.html\s+200/);
    expect(text).not.toMatch(/^\/\*\s+\/\S+\s+\d{3}/m);
  });

  it("環境が違えば許可先だけが違う（stg の `_headers` に prod の素材用ドメインを入れない）", async () => {
    const lib = await api();
    expect(lib.generateHeadersFile(STG)).toContain(STG.assetOrigin);
    expect(lib.generateHeadersFile(STG)).not.toContain(PROD.assetOrigin);
    expect(lib.generateHeadersFile(PROD)).not.toContain(STG.assetOrigin);
  });
});

describe("生成物: transform-rules.<環境>.json（素材用。infra 1 節）", () => {
  it.each([
    ["stg", STG],
    ["prod", PROD],
  ] as const)("%s: JSON にでき、素材用ドメインのホスト名を条件に、素材用の一式をすべて含む", async (_env, origins) => {
    const lib = await api();
    const rules = lib.generateTransformRules(origins);
    const text = JSON.stringify(rules);
    expect(text).toContain(new URL(origins.assetOrigin).host);
    for (const [name, value] of Object.entries(lib.generateHeaders("asset", origins, { hsts: "on" }))) {
      expect(text, name).toContain(name);
      expect(text, `${name} の値`).toContain(JSON.stringify(value).slice(1, -1));
    }
  });

  it("本体用の CSP（connect-src など）を素材のドメインに付けない", async () => {
    const text = JSON.stringify((await api()).generateTransformRules(PROD));
    expect(text).not.toContain("connect-src");
    expect(text).not.toContain("wasm-unsafe-eval");
  });
});

describe("拡張子ごとの Content-Type の表（SR-052。infra 1 節）", () => {
  it.each<readonly [string, RegExp]>([
    ["index.html", /^text\/html/],
    ["app.js", /^(text|application)\/javascript/],
    ["app.css", /^text\/css/],
    ["core.wasm", /^application\/wasm$/],
    ["config.json", /^application\/json/],
    ["sfx-ping.wav", /^audio\/(x-)?wav/],
  ])("%s の Content-Type は %s に合う", async (file, expected) => {
    expect((await api()).contentTypeFor(file)).toMatch(expected);
  });

  it.each(["tool.exe", "archive.zip", "noextension", "page.html.exe", ".hidden"])("表に無い拡張子（%s）は配置せず、生成が失敗する（例外）", async (file) => {
    const lib = await api();
    expect(() => lib.contentTypeFor(file)).toThrow();
  });

  it("配置する素材（assets/audio）の拡張子は、すべて表にある", async () => {
    const lib = await api();
    const files = readdirSync(join(ROOT, "assets", "audio"));
    expect(files.length).toBeGreaterThan(0);
    for (const file of files) expect(() => lib.contentTypeFor(file), file).not.toThrow();
  });
});

describe("Vite の開発・プレビューのヘッダー（infra 1 節「ローカル（Vite）」）", () => {
  async function config(): Promise<{ appType?: string; server?: { headers?: HeaderMap }; preview?: { headers?: HeaderMap } }> {
    const mod = (await import("../../vite.config")) as { default: unknown };
    const cfg = typeof mod.default === "function" ? await (mod.default as (e: unknown) => unknown)({ command: "serve", mode: "development" }) : mod.default;
    return cfg as { appType?: string; server?: { headers?: HeaderMap }; preview?: { headers?: HeaderMap } };
  }

  it("server.headers は生成関数の dev の返り値、preview.headers は preview の返り値と一致する", async () => {
    const lib = await api();
    const cfg = await config();
    expect(cfg.server?.headers).toEqual(lib.generateLocalHeaders("dev"));
    expect(cfg.preview?.headers).toEqual(lib.generateLocalHeaders("preview"));
  });

  it("appType は mpa（存在しないパスを index.html の 200 にせず、404 にする）", async () => {
    expect((await config()).appType).toBe("mpa");
  });

  it.each(["dev", "preview"] as const)("%s: HSTS は付けない（localhost は HTTP のため）", async (mode) => {
    expect(pick((await api()).generateLocalHeaders(mode), "Strict-Transport-Security")).toBeUndefined();
  });

  it.each(["dev", "preview"] as const)("%s: nosniff・no-referrer・same-origin・止める機能 29 件と autoplay=(self) を付ける", async (mode) => {
    const headers = (await api()).generateLocalHeaders(mode);
    expect(pick(headers, "X-Content-Type-Options")).toBe("nosniff");
    expect(pick(headers, "Referrer-Policy")).toBe("no-referrer");
    expect(pick(headers, "Cross-Origin-Resource-Policy")).toBe("same-origin");
    const map = permissions(headers);
    for (const feature of stopList()) expect(map.get(feature), feature).toBe("()");
    expect(map.get("autoplay")).toBe("(self)");
  });

  it.each(["dev", "preview"] as const)("%s: CSP は default-src 'self'・frame-ancestors 'none'・'wasm-unsafe-eval' で、unsafe-inline・unsafe-eval を足さない", async (mode) => {
    const headers = (await api()).generateLocalHeaders(mode);
    const policy = csp(headers);
    expect(policy.get("default-src")).toEqual(["'self'"]);
    expect(policy.get("frame-ancestors")).toEqual(["'none'"]);
    expect(policy.get("script-src")).toEqual(expect.arrayContaining(["'self'", "'wasm-unsafe-eval'"]));
    expect(pick(headers, "Content-Security-Policy")).not.toContain("'unsafe-inline'");
    expect(pick(headers, "Content-Security-Policy")).not.toContain("'unsafe-eval'");
  });

  it("素材は同じオリジンから配るので、CSP に外部の https の URL を入れない（dev・preview とも）", async () => {
    const lib = await api();
    for (const mode of ["dev", "preview"] as const) expect(pick(lib.generateLocalHeaders(mode), "Content-Security-Policy"), mode).not.toMatch(/https:\/\//);
  });

  it("dev だけ、CSP の connect-src に HMR の WebSocket（ws://localhost）を足す。preview には足さない", async () => {
    const lib = await api();
    expect(csp(lib.generateLocalHeaders("dev")).get("connect-src")?.join(" ")).toMatch(/ws:\/\/localhost/);
    expect(pick(lib.generateLocalHeaders("preview"), "Content-Security-Policy")).not.toMatch(/ws:/);
  });

  it("dev と preview の違いは CSP の connect-src だけ（ほかのヘッダーは同じ値）", async () => {
    const lib = await api();
    const dev = lib.generateLocalHeaders("dev");
    const prev = lib.generateLocalHeaders("preview");
    expect(names(dev)).toEqual(names(prev));
    for (const name of names(dev).filter((n) => n !== "content-security-policy")) expect(pick(dev, name), name).toBe(pick(prev, name));
    const devPolicy = csp(dev);
    const prevPolicy = csp(prev);
    for (const [directive, sources] of prevPolicy) if (directive !== "connect-src") expect(devPolicy.get(directive), directive).toEqual(sources);
    expect(devPolicy.get("connect-src")).toEqual(expect.arrayContaining(prevPolicy.get("connect-src") ?? []));
  });
});

// ---- 実際の応答（vite preview / vite dev を起動して確かめる）----
// ビルドは一時のディレクトリに作る（npm test は配信物のビルドより前の段階でも動く。infra 3 節の 2）。
describe("実際の応答（npm run preview / npm run dev）", () => {
  const out: string = mkdtempSync(join(tmpdir(), "sf-headers-"));
  const distDir: string = join(out, "dist");
  let previewBase = "";
  let devBase = "";
  let closePreview: (() => Promise<void>) | null = null;
  let closeDev: (() => Promise<void>) | null = null;

  const base = (address: string | AddressInfo | null): string => {
    if (address === null || typeof address === "string") throw new Error("サーバーのアドレスを得られなかった");
    return `http://127.0.0.1:${address.port}`;
  };

  beforeAll(async () => {
    await build({ configFile: CONFIG_FILE, logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    // ビルドの成果に wasm があるとは限らない（コアを作る前は無い）ので、wasm の応答を確かめるための最小のファイルを置く
    mkdirSync(join(distDir, "probe"), { recursive: true });
    writeFileSync(join(distDir, "probe", "probe.wasm"), new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]));

    const previewServer = await preview({ configFile: CONFIG_FILE, logLevel: "silent", build: { outDir: distDir }, preview: { port: 0, host: "127.0.0.1" } });
    previewBase = base(previewServer.httpServer.address());
    closePreview = async (): Promise<void> => {
      await new Promise<void>((resolve) => previewServer.httpServer.close(() => resolve()));
    };

    const devServer = await createServer({
      configFile: CONFIG_FILE,
      logLevel: "silent",
      server: { port: 0, host: "127.0.0.1" },
      optimizeDeps: { noDiscovery: true, include: [] },
    });
    await devServer.listen();
    devBase = base(devServer.httpServer?.address() ?? null);
    closeDev = (): Promise<void> => devServer.close();
  }, 240_000);

  afterAll(async () => {
    await closePreview?.();
    await closeDev?.();
    rmSync(out, { recursive: true, force: true });
  });

  const firstFile = (dir: string, ext: string): string => {
    const found = readdirSync(dir).find((f) => f.endsWith(ext));
    if (found === undefined) throw new Error(`${dir} に ${ext} が無い`);
    return found;
  };

  async function expectedFor(mode: "dev" | "preview"): Promise<HeaderMap> {
    return (await api()).generateLocalHeaders(mode);
  }

  async function expectFullSet(res: Response, mode: "dev" | "preview", label: string): Promise<void> {
    const expected = await expectedFor(mode);
    for (const [name, value] of Object.entries(expected)) expect(res.headers.get(name), `${label}: ${name}`).toBe(value);
    // 生成関数の値と、security-policy の方針（独立の確認）
    expect(res.headers.get("x-content-type-options"), label).toBe("nosniff");
    expect(res.headers.get("referrer-policy"), label).toBe("no-referrer");
    expect(res.headers.get("cross-origin-resource-policy"), label).toBe("same-origin");
    expect(res.headers.get("permissions-policy"), label).toContain("camera=()");
    expect(res.headers.get("permissions-policy"), label).toContain("autoplay=(self)");
    expect(res.headers.get("content-security-policy"), label).toContain("default-src 'self'");
    expect(res.headers.get("content-security-policy"), label).toContain("frame-ancestors 'none'");
    expect(res.headers.get("content-security-policy"), label).not.toContain("'unsafe-inline'");
    expect(res.headers.get("content-security-policy"), label).not.toContain("'unsafe-eval'");
    // HSTS は localhost（HTTP）では付けない
    expect(res.headers.get("strict-transport-security"), label).toBeNull();
  }

  describe("npm run preview（ビルドした配信物）", () => {
    it("SR-052〜054 HTML（/）の応答に一式が値まで一致して付く", async () => {
      const res = await fetch(`${previewBase}/`);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toContain("text/html");
      await expectFullSet(res, "preview", "HTML");
    });

    it("SR-052〜054 JS の応答に一式が付き、Content-Type は JavaScript", async () => {
      const res = await fetch(`${previewBase}/assets/${firstFile(join(distDir, "assets"), ".js")}`);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toMatch(/javascript/);
      await expectFullSet(res, "preview", "JS");
    });

    it("SR-052〜054 wasm の応答に一式が付き、Content-Type は application/wasm", async () => {
      const res = await fetch(`${previewBase}/probe/probe.wasm`);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toBe("application/wasm");
      await expectFullSet(res, "preview", "wasm");
    });

    it("SR-052〜054 /config.json の応答に一式が付き、Content-Type は JSON", async () => {
      const res = await fetch(`${previewBase}/config.json`);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toContain("application/json");
      await expectFullSet(res, "preview", "config.json");
    });

    it("SR-052〜054 存在しないパスは 404 で、404 の応答にも一式が付く（成功の応答だけに付けない）", async () => {
      const res = await fetch(`${previewBase}/no-such-path`);
      expect(res.status).toBe(404);
      await expectFullSet(res, "preview", "404");
    });

    it("SR-052 存在しない拡張子つきのパスも 404 で、一式が付く", async () => {
      const res = await fetch(`${previewBase}/no-such-file.js`);
      expect(res.status).toBe(404);
      await expectFullSet(res, "preview", "404（.js）");
    });

    it("配信物に 404.html があり、短い文言だけ（スクリプトを含まない）。見つからないパスを予測できる形で返す", () => {
      const file = join(distDir, "404.html");
      expect(existsSync(file)).toBe(true);
      expect(statSync(file).size).toBeLessThan(2048);
      expect(read(file)).not.toMatch(/<script/i);
    });

    it("preview の CSP に dev 用の ws:// を含めない", async () => {
      const res = await fetch(`${previewBase}/`);
      expect(res.headers.get("content-security-policy") ?? "").not.toMatch(/ws:/);
      expect(res.headers.get("content-security-policy")).not.toBeNull();
    });
  });

  describe("npm run dev（開発サーバー）", () => {
    it("SR-052〜054 HTML（/）の応答に一式が値まで一致して付く（CSP の connect-src に ws://localhost を足した以外は preview と同じ）", async () => {
      const res = await fetch(`${devBase}/`);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toContain("text/html");
      await expectFullSet(res, "dev", "dev HTML");
      expect(res.headers.get("content-security-policy")).toMatch(/connect-src[^;]*ws:\/\/localhost/);
    });

    it("SR-052〜054 存在しないパスは 404 で、404 の応答にも一式が付く", async () => {
      const res = await fetch(`${devBase}/no-such-path`);
      expect(res.status).toBe(404);
      await expectFullSet(res, "dev", "dev 404");
    });
  });
});
