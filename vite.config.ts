import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

const webRoot: string = fileURLToPath(new URL("./web", import.meta.url));
const stubEntry: string = fileURLToPath(new URL("./web/wasm/stub.ts", import.meta.url));
const VIRTUAL_PREFIX = "virtual:sf-core/";
const BACKENDS: readonly string[] = ["webgpu", "webgl2"];

// web/wasm/<方式>/ は Rust 側のビルド成果物で、無い状態でも `vite build` を通す必要がある。
// 動的 import の相対パスを直書きすると、無いファイルを解決できずビルドが落ちる。
// そのため仮想モジュール経由にし、存在するときだけ本物に、無いときは失敗するスタブに解決する。
function sfCore(): Plugin {
  return {
    name: "sf-core",
    resolveId(id: string): string | undefined {
      if (!id.startsWith(VIRTUAL_PREFIX)) return undefined;
      const backend: string = id.slice(VIRTUAL_PREFIX.length);
      if (!BACKENDS.includes(backend)) return undefined;
      const entry: string = fileURLToPath(new URL(`./web/wasm/${backend}/silent_fleet.js`, import.meta.url));
      return existsSync(entry) ? entry : stubEntry;
    },
  };
}

export default defineConfig({
  root: webRoot,
  publicDir: fileURLToPath(new URL("./assets", import.meta.url)),
  plugins: [sfCore()],
  build: {
    outDir: fileURLToPath(new URL("./dist", import.meta.url)),
    emptyOutDir: true,
    target: "es2022",
    // 配信物からソースの構造を読み取れないようにする（SR-004）。
    sourcemap: false,
    // spessasynth_lib 本体で 500kB を超える。分割しても初回読み込みの総量は変わらないので警告だけ抑える。
    chunkSizeWarningLimit: 700,
  },
  server: {
    fs: { allow: [fileURLToPath(new URL(".", import.meta.url))] },
  },
  test: {
    environment: "node",
    include: ["**/*.test.ts"],
    root: webRoot,
  },
});
