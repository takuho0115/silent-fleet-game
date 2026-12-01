import { existsSync, writeFileSync } from "node:fs";
import type { IncomingMessage, ServerResponse } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { ConfigEnv, Plugin } from "vite";
import { defineConfig } from "vitest/config";
import { asFilePath, writeDeployFiles } from "./deploy/build-deploy-files";
import { generateLocalHeaders, type HeaderMap } from "./deploy/response-headers";

const ROOT = fileURLToPath(new URL(".", import.meta.url));
const webRoot = fileURLToPath(new URL("./web", import.meta.url));
const stubEntry = fileURLToPath(new URL("./web/wasm/stub.ts", import.meta.url));
const VIRTUAL_PREFIX = "virtual:sf-core/";
const BACKENDS = ["webgpu", "webgl2"] as const;

// web/wasm/<方式>/ は Rust 側のビルド成果物で、無い状態でも `vite build` を通す必要がある。
// 動的 import の相対パスを直書きすると、無いファイルを解決できずビルドが落ちる。
// そのため仮想モジュール経由にし、存在するときだけ本物に、無いときは失敗するスタブに解決する。
function sfCore(): Plugin {
  return {
    name: "sf-core",
    // primitive-ok: 外部の API の型（Vite のプラグインフック resolveId の引数）
    resolveId(id: string): string | undefined {
      if (!id.startsWith(VIRTUAL_PREFIX)) return undefined;
      const backend = id.slice(VIRTUAL_PREFIX.length);
      if (!BACKENDS.some((known) => known === backend)) return undefined;
      const entry = fileURLToPath(new URL(`./web/wasm/${backend}/silent_fleet.js`, import.meta.url));
      return existsSync(entry) ? entry : stubEntry;
    },
  };
}

// ビルドの段階で、配置の物（_headers・transform-rules・config.json・404.html）を出す（infra 3 節の 3）。
// 環境は DEPLOY_ENV（stg か prod）で選ぶ。無いときは build/deploy を作らず、dist の config.json を空の設定にする。
// dist は環境に依らず 1 つに保つ（配置の工程が環境ごとの config.json を置く）。
function deployFiles(mode: ConfigEnv["mode"]): Plugin {
  let outDir = "";
  return {
    name: "sf-deploy-files",
    apply: "build",
    configResolved(config) {
      outDir = config.build.outDir;
    },
    closeBundle() {
      writeFileSync(join(outDir, "config.json"), "{}\n");
      if (mode === "stg" || mode === "prod") writeDeployFiles(mode, asFilePath(join(ROOT, "build", "deploy", mode)));
    },
  };
}

// Vite の server.headers・preview.headers は静的ファイルの応答にしか付かず、404 には付かない。
// そのため同じ値を、Vite の内部の処理より前の段階で、すべての応答に付ける（infra 1 節「ローカル（Vite）」）。
function setLocalHeaders(headers: HeaderMap): (req: IncomingMessage, res: ServerResponse, next: () => void) => void {
  return (_req, res, next) => {
    for (const [name, value] of Object.entries(headers)) {
      if (value !== undefined) res.setHeader(name, value);
    }
    next();
  };
}

function localHeaders(): Plugin {
  return {
    name: "sf-local-headers",
    configureServer(server) {
      server.middlewares.use(setLocalHeaders(generateLocalHeaders("dev")));
    },
    configurePreviewServer(server) {
      server.middlewares.use(setLocalHeaders(generateLocalHeaders("preview")));
    },
  };
}

// 環境は `vite build --mode stg` か `--mode prod` で選ぶ（環境変数は読まない。配信物の検査の対象になるため）。
export default defineConfig(({ mode }) => ({
  root: webRoot,
  // 見つからないパスを index.html の 200 にせず、404 にする（infra 1 節。SPA の代替は使わない）。
  appType: "mpa",
  publicDir: fileURLToPath(new URL("./assets", import.meta.url)),
  plugins: [sfCore(), deployFiles(mode), localHeaders()],
  build: {
    outDir: fileURLToPath(new URL("./dist", import.meta.url)),
    emptyOutDir: true,
    target: "es2022",
    // 404.html は入力に明記しないと配信物に出ない（web/ の静的ファイルは自動では複製されない）。
    rollupOptions: {
      input: {
        index: fileURLToPath(new URL("./web/index.html", import.meta.url)),
        notFound: fileURLToPath(new URL("./web/404.html", import.meta.url)),
      },
    },
    // 配信物からソースの構造を読み取れないようにする（SR-004）。
    sourcemap: false,
    // spessasynth_lib 本体で 500kB を超える。分割しても初回読み込みの総量は変わらないので警告だけ抑える。
    chunkSizeWarningLimit: 700,
  },
  server: {
    fs: { allow: [ROOT] },
    // 応答ヘッダーの一式は deploy/response-headers.ts の生成値（dev の CSP だけ HMR 用の接続先を足す）。
    headers: generateLocalHeaders("dev"),
  },
  preview: {
    headers: generateLocalHeaders("preview"),
  },
  test: {
    environment: "node",
    include: ["**/*.test.ts"],
    root: webRoot,
  },
}));
