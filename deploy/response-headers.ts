// 応答ヘッダーの一式の生成（security-policy 4.5、infra 1 節）。
// 唯一の定義は deploy/response-headers.json。ここはその定義から、本体用・素材用・ローカル（Vite）の値を作るだけで、値を手で持たない。
// 値は web/logic の型（HeaderTemplate・HeaderValue・Enablement など）で持つ。プリミティブは、Pages の `_headers` の本文（外部の書式）だけに置く。

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import {
  extensionOf,
  toContentTypeValue,
  toFileName,
  toHeaderName,
  toHeaderValue,
  type ContentTypeValue,
  type HeaderName,
  type HeaderTemplate,
  type HeaderValue,
} from "../web/logic/values";
import {
  fillHeaderTemplate,
  type CrossOriginResourcePolicy,
  type DeployOrigins,
  type DeployTarget,
  type Enablement,
  type HeaderTemplateValues,
  type LocalMode,
} from "../web/logic/types";

// 定義の JSON の形（deploy/response-headers.json）。値は HeaderTemplate で、置き換えの印を含んでよい。
interface HeaderSet {
  readonly "Content-Security-Policy": HeaderTemplate;
  readonly "X-Content-Type-Options": HeaderTemplate;
  readonly "Referrer-Policy": HeaderTemplate;
  readonly "Cross-Origin-Resource-Policy": HeaderTemplate;
}

interface Definition {
  readonly page: HeaderSet;
  readonly asset: HeaderSet;
  readonly strictTransportSecurity: HeaderTemplate;
  readonly permissionsPolicy: {
    readonly stop: readonly HeaderTemplate[];
    readonly allow: { readonly autoplay: HeaderTemplate };
  };
  readonly contentTypes: {
    readonly html: HeaderTemplate;
    readonly js: HeaderTemplate;
    readonly css: HeaderTemplate;
    readonly wasm: HeaderTemplate;
    readonly json: HeaderTemplate;
    readonly wav: HeaderTemplate;
  };
  readonly development: { readonly connectSrcExtra: HeaderTemplate };
}

// JSON は実行時に検査されないため、読んだ値はこの形だと約束して受け取る（形が違えば生成が例外で止まる）。
const definition: Definition = JSON.parse(
  readFileSync(fileURLToPath(new URL("./response-headers.json", import.meta.url)), "utf8"),
);

// 生成関数の中の検査。違反は設定の誤りなので、生成を失敗させる（配置しない）。
function must<T>(value: T | null): T {
  if (value === null) throw new Error("応答ヘッダーの値が型の制約に合わない（定義か環境の正本を確かめる）");
  return value;
}

export type HeaderMap = Partial<Record<HeaderName, HeaderValue>>;

// 配信するヘッダーの名前（定義と Permissions-Policy・HSTS を含む、固定の 6 つ）
type FixedHeaderName =
  | "Content-Security-Policy"
  | "X-Content-Type-Options"
  | "Referrer-Policy"
  | "Cross-Origin-Resource-Policy"
  | "Permissions-Policy"
  | "Strict-Transport-Security";

export interface TransformRules {
  readonly rules: readonly {
    readonly description: HeaderValue;
    readonly expression: HeaderValue;
    readonly action: "rewrite";
    readonly action_parameters: {
      readonly headers: Readonly<
        Partial<Record<FixedHeaderName, { readonly operation: "set"; readonly value: HeaderValue }>>
      >;
    };
  }[];
}

// 同じオリジンなら same-origin、同じサイトの別オリジンなら same-site（infra 1 節）。サイトが違えば生成を失敗させる。
function crossOriginResourcePolicy(origins: DeployOrigins): CrossOriginResourcePolicy {
  if (origins.pageOrigin === origins.assetOrigin) return "same-origin";
  const siteOf = (origin: DeployOrigins["pageOrigin"]) => new URL(origin).hostname.split(".").slice(-2).join(".");
  if (siteOf(origins.pageOrigin) === siteOf(origins.assetOrigin)) return "same-site";
  throw new Error("本体と素材が同じサイトではない（CORP を決められない）");
}

function valuesFor(origins: DeployOrigins): HeaderTemplateValues {
  return { assetOrigin: origins.assetOrigin, crossOriginResourcePolicy: crossOriginResourcePolicy(origins) };
}

// 条件の並びを正規化する（空の指令や余分な空白を消す）。ローカルで素材のオリジンが空のときに使う。
function normalizePolicy(policy: HeaderValue): HeaderValue {
  const text = policy
    .split(";")
    .map((directive) => directive.trim().split(/\s+/).filter((token) => token !== "").join(" "))
    .filter((directive) => directive !== "")
    .join("; ");
  return must(toHeaderValue(text));
}

interface Plan {
  readonly values: HeaderTemplateValues;
  readonly hsts: Enablement;
  // 開発のときだけ、HMR の WebSocket 用の接続先を connect-src に足す（infra 1 節）。
  readonly connectExtra: HeaderTemplate | null;
}

function permissionsValue(): HeaderValue {
  const stop = definition.permissionsPolicy.stop.map((feature) => `${feature}=()`);
  const allow = Object.entries(definition.permissionsPolicy.allow).map(([feature, value]) => `${feature}=${value}`);
  return must(toHeaderValue([...stop, ...allow].join(", ")));
}

function entriesFor(target: DeployTarget, plan: Plan): [FixedHeaderName, HeaderValue][] {
  const set = target === "page" ? definition.page : definition.asset;
  const filled = (template: HeaderTemplate): HeaderValue => must(fillHeaderTemplate(template, plan.values));
  const extra = plan.connectExtra;
  const withExtra = filled(set["Content-Security-Policy"])
    .split(";")
    .map((directive) => (directive.trim().startsWith("connect-src") && extra !== null ? `${directive} ${extra}` : directive))
    .join(";");
  const out: [FixedHeaderName, HeaderValue][] = [
    ["Content-Security-Policy", normalizePolicy(must(toHeaderValue(withExtra)))],
    ["X-Content-Type-Options", filled(set["X-Content-Type-Options"])],
    ["Referrer-Policy", filled(set["Referrer-Policy"])],
    ["Cross-Origin-Resource-Policy", filled(set["Cross-Origin-Resource-Policy"])],
    ["Permissions-Policy", permissionsValue()],
  ];
  if (plan.hsts === "on") out.push(["Strict-Transport-Security", filled(definition.strictTransportSecurity)]);
  return out;
}

function toHeaderMap(entries: readonly [FixedHeaderName, HeaderValue][]): HeaderMap {
  const out: HeaderMap = {};
  for (const [name, value] of entries) out[must(toHeaderName(name))] = value;
  return out;
}

// 本体用・素材用の一式。Content-Type は含めない（拡張子ごとの値は contentTypeFor が決める）。
export function generateHeaders(
  target: DeployTarget,
  origins: DeployOrigins,
  options: { readonly hsts: Enablement },
): HeaderMap {
  return toHeaderMap(entriesFor(target, { values: valuesFor(origins), hsts: options.hsts, connectExtra: null }));
}

// 本体の `_headers`。先頭の `/*` の 1 規則だけに、HSTS つきの本体用の一式を置く（個別のパスの規則を足さない）。
// primitive-ok: 外部の API の型（Pages の `_headers` の本文。Cloudflare の書式の文字列）
export function generateHeadersFile(origins: DeployOrigins): string {
  const lines = entriesFor("page", { values: valuesFor(origins), hsts: "on", connectExtra: null }).map(
    ([name, value]) => `  ${name}: ${value}`,
  );
  return ["/*", ...lines].join("\n") + "\n";
}

// 素材用の Response Header Transform Rules（R2 のカスタムドメイン）。条件は、ホスト名が素材のオリジンのホストと等しいこと。
export function generateTransformRules(origins: DeployOrigins): TransformRules {
  const host = new URL(origins.assetOrigin).host;
  const headers = Object.fromEntries(
    entriesFor("asset", { values: valuesFor(origins), hsts: "on", connectExtra: null }).map(([name, value]) => [
      name,
      { operation: "set" as const, value },
    ]),
  );
  return {
    rules: [
      {
        description: must(toHeaderValue(`asset headers for ${host}`)),
        expression: must(toHeaderValue(`(http.host eq "${host}")`)),
        action: "rewrite",
        action_parameters: { headers },
      },
    ],
  };
}

// Vite の server.headers・preview.headers に渡す値。HSTS は付けない（localhost は HTTP）。
// 素材は同じオリジンから配るので、素材のオリジンは空にして connect-src を 'self' だけにする。
export function generateLocalHeaders(mode: LocalMode): HeaderMap {
  return toHeaderMap(
    entriesFor("page", {
      values: { assetOrigin: null, crossOriginResourcePolicy: "same-origin" },
      hsts: "off",
      connectExtra: mode === "dev" ? definition.development.connectSrcExtra : null,
    }),
  );
}

// 拡張子の表から Content-Type を引く。表に無い拡張子・不正なファイル名は例外（配置せず、生成が失敗する）。
export function contentTypeFor(
  // primitive-ok: 外部の API の型（呼び出し元のファイル名の文字列。ここで FileName に検査する）
  raw: string,
): ContentTypeValue {
  const ext = must(extensionOf(must(toFileName(raw))));
  const hit = Object.entries(definition.contentTypes).find(([key]) => key === ext);
  return must(hit === undefined ? null : toContentTypeValue(hit[1]));
}
