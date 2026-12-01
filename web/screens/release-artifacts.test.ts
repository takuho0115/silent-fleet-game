// release のビルドの設定と配信物の検査（C-31 の置き場所）のテスト。
// 出典: docs/detailed-design/web-shell.md 2.4（release のビルドの設定。SR-004）、配信物の検査 1〜4、4.3（開発者向けの記録にパスを出さない）。
// 関連: SR-004、RL-11。
//
// 実装が足す公開物（このテストが仕様）:
//   scripts/check-release-artifacts.ts: checkReleaseArtifacts(distDir: string): Promise<{ ok: boolean; exitCode: 0 | 1; findings: readonly { check: 1 | 2 | 3 | 4; file: string }[] }>
//     file は配信物の中の相対パス。見つけた文字列そのもの（絶対パスなど）は結果に含めない（設計 4.3 の趣旨。設計の曖昧さとして返却に挙げる）。
//     検査 1: *.map がある／2: JS・CSS に sourceMappingURL／3: wasm に .debug_* または name の節／4: JS・wasm・HTML にホームディレクトリの形のパス・Cargo のレジストリのパス
//   vite.config.ts: release のビルドで build.sourcemap が false
// 下の「release の設定」の build-wasm.sh と Cargo.toml の検査は、core-assembly（scripts/build-wasm.sh・Cargo.toml の持ち主）の完了後に通る。

import { describe, it, expect, afterAll } from "vitest";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { checkReleaseArtifacts } from "../../scripts/check-release-artifacts";

const ROOT: string = join(__dirname, "..", "..");
const made: string[] = [];

afterAll(() => {
  for (const dir of made) rmSync(dir, { recursive: true, force: true });
});

function makeDist(files: Record<string, string | Uint8Array>): string {
  const dir = mkdtempSync(join(tmpdir(), "sf-dist-"));
  made.push(dir);
  for (const [name, body] of Object.entries(files)) {
    const path = join(dir, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, body);
  }
  return dir;
}

// 最小の wasm: マジック・バージョンのあとに、名前つきのカスタム節（id 0）を並べる
function wasm(customSections: readonly string[]): Uint8Array {
  const out: number[] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
  const enc = new TextEncoder();
  for (const name of customSections) {
    const nameBytes = [...enc.encode(name)];
    const payload = [nameBytes.length, ...nameBytes, 0x00];
    out.push(0x00, payload.length, ...payload);
  }
  return new Uint8Array(out);
}

const CLEAN_FILES: Record<string, string> = { "index.html": "<!doctype html><title>x</title>", "assets/app.js": "console.log(1)", "assets/app.css": "body{margin:0}" };

describe("配信物の検査（2.4 の検査 1〜4）", () => {
  it("すべての検査を通る配信物は ok で、終了コード 0 と findings 0 件", async () => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "core.wasm": wasm([]) }));
    expect(r).toMatchObject({ ok: true, exitCode: 0, findings: [] });
  });

  // 検査 1
  it("検査 1: 配信物に .map があれば失敗する", async () => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "assets/app.js.map": "{}" }));
    expect(r.ok).toBe(false);
    expect(r.findings).toContainEqual({ check: 1, file: "assets/app.js.map" });
  });

  it("検査 1: 深い階層の .map も見つける", async () => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "a/b/c/x.css.map": "{}" }));
    expect(r.ok).toBe(false);
  });

  // 検査 2
  it.each(["assets/app.js", "assets/app.css"])("検査 2: %s に sourceMappingURL が含まれれば失敗する", async (file) => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, [file]: "x=1;\n//# sourceMappingURL=app.js.map" }));
    expect(r.ok).toBe(false);
    expect(r.findings).toContainEqual({ check: 2, file });
  });

  it("検査 2 の正常系: sourceMappingURL の無い JS・CSS・HTML は通る", async () => {
    expect((await checkReleaseArtifacts(makeDist(CLEAN_FILES))).ok).toBe(true);
  });

  // 検査 3
  it.each([".debug_info", ".debug_line", ".debug_str", "name"])("検査 3: wasm に %s の節があれば失敗する", async (section) => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "core.wasm": wasm([section]) }));
    expect(r.ok).toBe(false);
    expect(r.findings).toContainEqual({ check: 3, file: "core.wasm" });
  });

  it("検査 3: 許す節（producers や target_features）だけの wasm は通る", async () => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "core.wasm": wasm(["producers", "target_features"]) }));
    expect(r.ok).toBe(true);
  });

  it("検査 3: 名前が「name」で始まるだけの別の節（names）は失敗にしない（完全一致で見る）", async () => {
    expect((await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "core.wasm": wasm(["names"]) }))).ok).toBe(true);
  });

  it("検査 3: 壊れた wasm でも例外を投げず、結果を返す", async () => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "core.wasm": new Uint8Array([1, 2, 3]) }));
    expect(typeof r.ok).toBe("boolean");
  });

  // 検査 4
  it.each([
    ["/home/runner/work/x.rs"],
    ["/Users/dev/proj/src/a.rs"],
    ["/root/.cargo/registry/src/a.rs"],
    ["C:\\Users\\dev\\a.rs"], // バックスラッシュ 1 つ（そのままの形）
    ["C:\\\\Users\\\\dev\\\\a.rs"], // JS の文字列としてエスケープされた形（2 つ）
    ["/home/user/silent-fleet-game/web/main.ts"],
    ["/x/.cargo/registry/src/index/a.rs"],
  ])("検査 4: JS に %s を含むと失敗する", async (leak) => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "assets/app.js": `const p = "${leak}";` }));
    expect(r.ok).toBe(false);
    expect(r.findings).toContainEqual({ check: 4, file: "assets/app.js" });
  });

  it.each(["index.html", "core.wasm"])("検査 4: %s の中の文字列も検査する", async (file) => {
    const body = file.endsWith(".wasm") ? new Uint8Array([...wasm([]), ...new TextEncoder().encode("/home/runner/work/a.rs")]) : "<p>/Users/dev/a.rs</p>";
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, [file]: body }));
    expect(r.findings).toContainEqual({ check: 4, file });
  });

  it("検査 4 の許す文字列: リポジトリの相対パス（src/main.rs）は失敗にしない", async () => {
    expect((await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "assets/app.js": 'const p = "src/main.rs";' }))).ok).toBe(true);
  });

  it("検査 4: CSS と画像などは対象にしない（JS・wasm・HTML だけ）", async () => {
    const r = await checkReleaseArtifacts(makeDist({ ...CLEAN_FILES, "assets/app.css": "/* /home/user/x */ body{}" }));
    expect(r.findings.filter((f) => f.check === 4)).toEqual([]);
  });

  it("2.4 検査は終了コードで合否を返す（失敗は 1、成功は 0）", async () => {
    expect((await checkReleaseArtifacts(makeDist({ "a.js.map": "{}" }))).exitCode).toBe(1);
    expect((await checkReleaseArtifacts(makeDist({ "a.js": "x" }))).exitCode).toBe(0);
  });

  it("複数の検査に当たるときは、すべての findings を返す", async () => {
    const r = await checkReleaseArtifacts(makeDist({ "a.js": "//# sourceMappingURL=a.js.map\nconst p='/home/runner/a.rs'", "a.js.map": "{}" }));
    expect(new Set(r.findings.map((f) => f.check))).toEqual(new Set([1, 2, 4]));
  });

  it("4.3 失敗の出力に、見つけた絶対パスの文字列そのものを含めない（種別と相対の位置だけ）", async () => {
    const r = await checkReleaseArtifacts(makeDist({ "assets/app.js": 'const p="/home/runner/work/secret-project/x.rs";' }));
    expect(JSON.stringify(r)).not.toContain("secret-project");
    expect(JSON.stringify(r)).not.toContain("/home/runner");
  });

  it("空の配信物（ファイルが無い）は通る（検査対象が無い）", async () => {
    expect((await checkReleaseArtifacts(makeDist({}))).exitCode).toBe(0);
  });

  it("存在しないディレクトリを渡しても例外を投げず、失敗として返す（デプロイしない側に倒す）", async () => {
    const r = await checkReleaseArtifacts(join(tmpdir(), "sf-dist-does-not-exist"));
    expect(r.exitCode).toBe(1);
  });
});

describe("release の設定（2.4 の表）", () => {
  it("Vite（JS）: release のビルドで build.sourcemap が false", async () => {
    const mod = (await import("../../vite.config")) as { default: unknown };
    const cfg = typeof mod.default === "function" ? await (mod.default as (e: unknown) => unknown)({ command: "build", mode: "production" }) : mod.default;
    expect((cfg as { build?: { sourcemap?: unknown } }).build?.sourcemap).toBe(false);
  });

  const script = (): string => readFileSync(join(ROOT, "scripts", "build-wasm.sh"), "utf8");

  it("wasm のデバッグ情報: build-wasm.sh は wasm-bindgen に --debug・--keep-debug を付けない", () => {
    expect(script()).not.toMatch(/--keep-debug|wasm-bindgen[^\n]*--debug/);
  });

  it("wasm のデバッグ情報: wasm-opt の工程で DWARF と name の節を除く（--strip-debug）", () => {
    expect(script()).toContain("--strip-debug");
  });

  it("ビルドした PC のパス: RUSTFLAGS に --remap-path-prefix を渡す", () => {
    expect(script()).toMatch(/RUSTFLAGS[^\n]*--remap-path-prefix|--remap-path-prefix[^\n]*RUSTFLAGS/);
  });

  it("Cargo の release プロファイルで debug = false と strip が指定されている", () => {
    const cargo = readFileSync(join(ROOT, "Cargo.toml"), "utf8");
    const profile = /\[profile\.release\]([\s\S]*?)(\n\[|$)/.exec(cargo)?.[1] ?? "";
    expect(profile).toMatch(/^\s*debug\s*=\s*false/m);
    expect(profile).toMatch(/^\s*strip\s*=/m);
  });
});
