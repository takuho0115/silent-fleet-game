// セキュリティテスト（攻撃者の視点）: 配信物・ソース・依存の「攻撃面が増えていないこと」を、リポジトリのファイルから機械的に確かめる。
//
// 前提: 攻撃者は、配信物を読める第三者、依存の配布元を侵害した者、権限を持たないまま秘密情報を探す者。
// ここで見るのは「入ってはいけないものが入っていない」ことで、実装の振る舞いは見ない。
// 対象のうち生成物（web/pkg、web/wasm/*、dist）は、ビルドのたびに作り直すため見ない（配信物の検査は
// scripts/check-release-artifacts.ts と web/screens/release-artifacts.test.ts が担う）。
//
// 対応する SR: SR-003、SR-004、SR-015、SR-022、SR-029、SR-030、SR-031、SR-032、SR-036、SR-044、SR-051（SR-006・SR-025 は素材の一覧）。

import { describe, it, expect } from "vitest";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const ROOT: string = join(__dirname, "..", "..");
const WEB: string = join(ROOT, "web");

const SKIP_DIRS: ReadonlySet<string> = new Set(["node_modules", "pkg", "wasm", "target", "dist", ".git", "security", "testing"]);

function walk(dir: string, accept: (file: string) => boolean, skip: ReadonlySet<string> = SKIP_DIRS): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    if (skip.has(entry)) continue;
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) out.push(...walk(path, accept, skip));
    else if (accept(path)) out.push(path);
  }
  return out;
}

const isProductionSource = (file: string): boolean => /\.(ts|html|css|js|mjs)$/.test(file) && !/\.test\.ts$/.test(file);
const read = (file: string): string => readFileSync(file, "utf8");
const rel = (file: string): string => relative(ROOT, file);

function sources(): { file: string; text: string }[] {
  const files = [...walk(WEB, isProductionSource), ...walk(join(ROOT, "scripts"), isProductionSource, new Set(["node_modules"])), join(ROOT, "vite.config.ts")];
  return files.map((file) => ({ file: rel(file), text: read(file) }));
}

function offenders(pattern: RegExp, allow: ReadonlySet<string> = new Set()): string[] {
  const hits: string[] = [];
  for (const { file, text } of sources()) {
    if (allow.has(file)) continue;
    const m = pattern.exec(text);
    if (m !== null) hits.push(`${file}: ${m[0]}`);
  }
  return hits;
}

describe("SR-022: 文字列を HTML や実行可能な文字列として扱う書き方がない", () => {
  // SR-022: HTML として解釈させる API（innerHTML など）を、配信されるコードが使わない
  it("innerHTML・outerHTML・insertAdjacentHTML・document.write・srcdoc・DOMParser・createContextualFragment を使わない", () => {
    expect(offenders(/\binnerHTML\b|\bouterHTML\b|insertAdjacentHTML|document\.write(ln)?\s*\(|\bsrcdoc\b|\bDOMParser\b|createContextualFragment/)).toEqual([]);
  });

  // SR-022: 文字列からコードを作る書き方（eval・Function・文字列の setTimeout）を使わない（CSP の unsafe-eval を要らなくする）
  it("eval・new Function・文字列の setTimeout/setInterval を使わない", () => {
    expect(offenders(/\beval\s*\(|new\s+Function\s*\(|\bFunction\s*\(\s*["'`]|set(Timeout|Interval)\s*\(\s*["'`]/)).toEqual([]);
  });

  // SR-022: 配信する HTML に、インラインのスクリプト・イベント属性・javascript: がない（CSP でインラインを止められる）
  it("index.html にインラインのスクリプトとイベント属性がない", () => {
    const html = read(join(WEB, "index.html"));
    const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
    for (const [, attrs, body] of scripts) {
      expect(attrs).toMatch(/\bsrc\s*=/);
      expect((body ?? "").trim()).toBe("");
    }
    expect(html).not.toMatch(/\son[a-z]+\s*=/i);
    expect(html).not.toMatch(/javascript:/i);
    expect(html).not.toMatch(/<style\b[^>]*>[\s\S]*?(expression\(|url\(\s*["']?javascript:)/i);
  });
});

describe("SR-029: 外部への通信と、端末への保存の機能を持たない", () => {
  // SR-029: 配信されるコードに、外部の URL（http(s)・プロトコル相対）が書かれていない
  it("外部の URL を書かない", () => {
    expect(offenders(/https?:\/\/|["'`(]\/\/[A-Za-z0-9]/)).toEqual([]);
  });

  // SR-029: 利用状況の送信・永続化に使える API（Beacon・XHR・WebSocket・Storage・Cookie・IndexedDB）を使わない
  it("sendBeacon・XMLHttpRequest・WebSocket・EventSource・Storage・Cookie・IndexedDB・Service Worker を使わない", () => {
    expect(
      offenders(
        /sendBeacon|XMLHttpRequest|new\s+WebSocket|new\s+EventSource|\blocalStorage\b|\bsessionStorage\b|\bindexedDB\b|document\.cookie|serviceWorker|caches\.open|navigator\.credentials|RTCPeerConnection|RTCDataChannel/,
      ),
    ).toEqual([]);
  });

  // SR-029: fetch を呼ぶ場所が、設定と素材の一覧の取得（main.ts）と、素材の取得（audio/assets.ts）だけに限られる
  it("fetch の呼び出しは許可した 2 か所に限る", () => {
    const hits = offenders(/(?<![A-Za-z_.])fetch\s*\(|\bdeps\.fetch\s*\(/, new Set(["web/main.ts", "web/audio/assets.ts"]));
    expect(hits).toEqual([]);
    const main = read(join(WEB, "main.ts"));
    const urls = [...main.matchAll(/(?<![A-Za-z_.])fetch\s*\(\s*([^)]*)\)/g)].map((m) => (m[1] ?? "").trim());
    expect(urls.sort()).toEqual(['"/asset-manifest.json"', '"/config.json"']);
  });

  // SR-029: HTML・CSS が外部のリソース（スクリプト・スタイル・フォント・画像・prefetch）を読み込まない
  it("HTML と CSS の読み込み先が同じオリジンだけ", () => {
    const html = read(join(WEB, "index.html"));
    const refs = [...html.matchAll(/\b(?:src|href|action|poster|data)\s*=\s*["']([^"']*)["']/gi)].map((m) => m[1] ?? "");
    for (const ref of refs) expect(ref, ref).not.toMatch(/^([a-z][a-z0-9+.-]*:|\/\/)/i);
    for (const file of walk(WEB, (f) => f.endsWith(".css"))) {
      expect(read(file), rel(file)).not.toMatch(/url\(\s*["']?(https?:|\/\/|data:text\/html)/i);
      expect(read(file), rel(file)).not.toMatch(/@import\s+(url\()?["']?(https?:|\/\/)/i);
    }
  });
});

describe("SR-051: 開発用の機能の入口がない", () => {
  // SR-051: URL のクエリ・フラグメントで動作を切り替える機能を置かない
  it("location.search・location.hash・URLSearchParams を読まない", () => {
    expect(offenders(/location\.(search|hash)|\bURLSearchParams\b|document\.URL|document\.referrer/)).toEqual([]);
  });

  // SR-051: ビルドの環境変数で動作を切り替える口（import.meta.env）や、開発用の条件を、配信されるコードに残さない
  it("import.meta.env・process.env・__DEV__・debugger を使わない", () => {
    expect(offenders(/import\.meta\.env|process\.env|__DEV__|\bdebugger\b/)).toEqual([]);
  });

  // SR-051: ページの外へ公開するグローバルは `__sfBridge` の 1 つだけ（状態を書き換える開発用の口を足さない）
  it("window へ公開するのは __sfBridge だけ", () => {
    const names = new Set<string>();
    for (const { file, text } of sources()) {
      for (const m of text.matchAll(/\b(?:window|globalThis|self)\s*(?:\.\s*([A-Za-z_$][\w$]*)|\[\s*["'`]([^"'`]+)["'`]\s*\])\s*=[^=]/g)) {
        names.add(`${file}:${m[1] ?? m[2] ?? ""}`);
      }
    }
    expect([...names].sort()).toEqual(["web/main.ts:__sfBridge"]);
  });

  // SR-051・SR-027: 実行時の設定ファイルは取得先 1 項目だけ（動作を切り替える項目を足さない）
  it("assets/config.json のキーは assetOrigin だけ", () => {
    const config = JSON.parse(read(join(ROOT, "assets", "config.json"))) as Record<string, unknown>;
    expect(Object.keys(config)).toEqual(["assetOrigin"]);
  });

  // SR-051: Rust 側の Cargo の機能に、release へ入りうる開発用の機能（dev・debug など）を足さない
  it("Cargo.toml の default 機能は空で、開発用の機能名がない", () => {
    const cargo = read(join(ROOT, "Cargo.toml"));
    expect(cargo).toMatch(/^default\s*=\s*\[\s*\]/m);
    const features = /\[features\]([\s\S]*?)(\n\[|$)/.exec(cargo)?.[1] ?? "";
    expect(features).not.toMatch(/^\s*(dev|debug|cheat|god|devtools|inspector)\w*\s*=/im);
  });
});

describe("SR-003・SR-036: 秘密情報の形の文字列が、配信される側にも設定にもない", () => {
  const SECRET_SHAPES: readonly RegExp[] = [
    /AKIA[0-9A-Z]{16}/,
    /-----BEGIN [A-Z ]*PRIVATE KEY-----/,
    /\bgh[pousr]_[A-Za-z0-9]{36,}\b/,
    /\bgithub_pat_[A-Za-z0-9_]{20,}\b/,
    /\bxox[abprs]-[A-Za-z0-9-]{10,}\b/,
    /CLOUDFLARE_API_TOKEN|CF_API_TOKEN|CLOUDFLARE_ACCOUNT_ID|R2_(ACCESS|SECRET)/i,
    /\b(api[_-]?key|secret|passwd|password|bearer)\b\s*[:=]\s*["'][^"']{8,}["']/i,
  ];

  const files = (): string[] => [
    ...sources().map((s) => join(ROOT, s.file)),
    join(ROOT, "assets", "config.json"),
    join(ROOT, "assets", "asset-manifest.json"),
    join(ROOT, "package.json"),
    join(ROOT, "Cargo.toml"),
  ];

  // SR-003: ビルドで JS に埋め込まれうる環境変数（VITE_ で始まるもの）を、コードも設定も使わない
  it("VITE_ の環境変数を使わない", () => {
    expect(offenders(/VITE_[A-Z0-9_]+/)).toEqual([]);
    expect(read(join(ROOT, "vite.config.ts"))).not.toMatch(/envPrefix|loadEnv|define\s*:/);
  });

  // SR-003・SR-036: 配信される側のコード・設定に、トークン・鍵・パスワードの形の文字列がない
  it("秘密情報の形の文字列を含まない", () => {
    const hits: string[] = [];
    for (const file of files()) {
      const text = read(file);
      for (const shape of SECRET_SHAPES) {
        const m = shape.exec(text);
        if (m !== null) hits.push(`${rel(file)}: ${shape.source}`);
      }
    }
    expect(hits).toEqual([]);
  });

  // SR-015: 秘密情報を置きやすいファイル（.env・鍵・証明書）が、リポジトリの作業ツリーにない
  it(".env・秘密鍵・証明書のファイルがない", () => {
    const risky = walk(ROOT, (f) => /(^|\/)\.env(\..+)?$|\.(pem|key|p12|pfx|jks)$|(^|\/)id_(rsa|ed25519|ecdsa)(\.pub)?$/.test(f), new Set(["node_modules", "target", ".git", "dist"]));
    expect(risky.map(rel)).toEqual([]);
  });

  // SR-015: .gitignore が .env を除外している（秘密情報を誤ってコミットしにくくする）
  it(".gitignore が .env を無視する", () => {
    const ignore = read(join(ROOT, ".gitignore")).split("\n").map((l) => l.trim());
    expect(ignore.some((l) => l === ".env" || l === ".env*" || l === ".env.*" || l === "*.env")).toBe(true);
  });
});

describe("SR-004: 素材のメタ情報から、制作側の個人につながる情報が漏れない", () => {
  const audioDir = join(ROOT, "assets", "audio");
  const PERSONAL: RegExp = /\/home\/[^\s/]+|\/Users\/[^\s/]+|[A-Za-z]:\\Users\\|[\w.+-]+@[\w-]+\.[\w.-]+|\/root\//;

  // SR-004: 配信する音声ファイルに、PC のパス・ユーザー名・メールアドレスが埋め込まれていない
  it("assets/audio の中身に PC のパスやメールアドレスの形の文字列がない", () => {
    const hits: string[] = [];
    for (const name of readdirSync(audioDir)) {
      const text = readFileSync(join(audioDir, name)).toString("latin1");
      const m = PERSONAL.exec(text);
      if (m !== null) hits.push(`${name}: ${m[0]}`);
    }
    expect(hits).toEqual([]);
  });

  // SR-004: 音声ファイルの INFO チャンク（作者・ソフト名・コメント）が、配信の対象に残っていない
  it("WAV に LIST/INFO のチャンク（作者・コメント）がない", () => {
    const hits: string[] = [];
    for (const name of readdirSync(audioDir).filter((n) => n.endsWith(".wav"))) {
      const data = readFileSync(join(audioDir, name));
      let pos = 12;
      while (pos + 8 <= data.byteLength) {
        const id = data.toString("latin1", pos, pos + 4);
        const size = data.readUInt32LE(pos + 4);
        if (id === "LIST" && data.toString("latin1", pos + 8, pos + 12) === "INFO") hits.push(name);
        pos += 8 + size + (size & 1);
      }
    }
    expect(hits).toEqual([]);
  });
});

describe("SR-006・SR-025・SR-044: 素材の一覧・権利の記録と、置いてある素材が食い違わない", () => {
  type Manifest = Record<string, { hash: string; bytes: number }>;
  const manifest = (): Manifest => JSON.parse(read(join(ROOT, "assets", "asset-manifest.json"))) as Manifest;

  // SR-006・SR-025: 一覧の名前は素材の名前の形、ハッシュは SHA-256 の形で、置いてあるファイルの中身と一致する
  it("一覧の各項目が、実際のファイルの SHA-256・大きさと一致する", () => {
    const hits: string[] = [];
    for (const [name, entry] of Object.entries(manifest())) {
      if (!/^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,63}$/.test(name) || name.includes("..")) hits.push(`${name}: 名前の形`);
      if (!/^[0-9a-f]{64}$/.test(entry.hash)) hits.push(`${name}: ハッシュの形`);
      const file = join(ROOT, "assets", "audio", name);
      if (!existsSync(file)) {
        hits.push(`${name}: ファイルが無い`);
        continue;
      }
      const data = readFileSync(file);
      if (createHash("sha256").update(data).digest("hex") !== entry.hash) hits.push(`${name}: ハッシュが違う`);
      if (data.byteLength !== entry.bytes) hits.push(`${name}: 大きさが違う`);
    }
    expect(hits).toEqual([]);
  });

  // SR-006: 一覧に無い素材が、配信される素材の置き場に紛れていない
  it("assets/audio の全ファイルが一覧にある", () => {
    const listed = new Set(Object.keys(manifest()));
    const extra = readdirSync(join(ROOT, "assets", "audio")).filter((n) => !listed.has(n));
    expect(extra).toEqual([]);
  });

  // SR-044: 配信する素材ごとに、入手元・ライセンスの記録（CREDITS.md）がある
  it("全素材が CREDITS.md に、入手元の URL とライセンスつきで載っている", () => {
    const credits = read(join(ROOT, "assets", "CREDITS.md"));
    const missing: string[] = [];
    for (const name of Object.keys(manifest())) {
      const row = credits.split("\n").find((line) => line.includes(`assets/audio/${name}`));
      if (row === undefined) {
        missing.push(`${name}: 行が無い`);
        continue;
      }
      if (!/https:\/\/\S+/.test(row)) missing.push(`${name}: 入手元の URL が無い`);
      if (!/CC0|CC-BY|CC BY|MIT|Apache|パブリックドメイン/.test(row)) missing.push(`${name}: ライセンスが無い`);
    }
    expect(missing).toEqual([]);
  });
});

describe("SR-030・SR-031・SR-032: 依存とビルドの道具が、確かめた範囲から増えていない", () => {
  const pkg = JSON.parse(read(join(ROOT, "package.json"))) as {
    dependencies?: Record<string, string>;
    devDependencies?: Record<string, string>;
    scripts?: Record<string, string>;
  };

  // SR-030: 配信物に入る依存（dependencies）は、確かめた 2 つだけ。増やすときは、名前・配布元・公開日を確かめてここを直す
  it("dependencies は spessasynth_lib と valibot だけ", () => {
    expect(Object.keys(pkg.dependencies ?? {}).sort()).toEqual(["spessasynth_lib", "valibot"]);
  });

  // SR-030: 開発時の依存も、確かめた名前だけ（似た名前のパッケージの混入を、増えた時点で気づく）
  it("devDependencies は確かめた名前だけ", () => {
    expect(Object.keys(pkg.devDependencies ?? {}).sort()).toEqual(["@types/node", "binaryen", "fast-check", "jsdom", "typescript", "vite", "vitest"]);
  });

  // SR-031: 利用者の端末・ビルドで自動実行される npm のライフサイクル（install 系）を、自分のパッケージに持たない
  it("package.json に install 系の自動実行スクリプトがない", () => {
    const names = Object.keys(pkg.scripts ?? {});
    expect(names.filter((n) => /^(pre|post)?(install|prepare|prepublish|prepack|postpack)$/.test(n))).toEqual([]);
  });

  type Lock = { lockfileVersion: number; packages: Record<string, { resolved?: string; integrity?: string; hasInstallScript?: boolean; link?: boolean }> };
  const lock = (): Lock => JSON.parse(read(join(ROOT, "package-lock.json"))) as Lock;

  // SR-030・SR-031: ロックファイルの全パッケージが、公式レジストリの https で、内容のハッシュつき（git や任意の URL を指さない）
  it("package-lock.json の全パッケージが registry.npmjs.org と integrity を持つ", () => {
    const bad: string[] = [];
    for (const [key, value] of Object.entries(lock().packages)) {
      if (key === "" || value.link === true) continue;
      if (value.resolved === undefined || !value.resolved.startsWith("https://registry.npmjs.org/")) bad.push(`${key}: ${value.resolved ?? "resolved なし"}`);
      if (value.integrity === undefined || !/^sha(256|384|512)-/.test(value.integrity)) bad.push(`${key}: integrity なし`);
    }
    expect(bad).toEqual([]);
  });

  // SR-031: インストール時にスクリプトが動くパッケージが、確かめたもの（fsevents。macOS 用の任意の依存）から増えていない
  it("install スクリプトを持つパッケージは fsevents だけ", () => {
    const names = Object.entries(lock().packages)
      .filter(([, v]) => v.hasInstallScript === true)
      .map(([k]) => k)
      .sort();
    expect(names).toEqual(["node_modules/fsevents"]);
  });

  // SR-030・SR-031: Cargo.lock の全 crate が crates.io の registry で、チェックサムつき（git・path の依存を足していない）
  it("Cargo.lock の外部の crate は crates.io の registry と checksum を持つ", () => {
    const text = read(join(ROOT, "Cargo.lock"));
    const blocks = text.split("[[package]]").slice(1);
    const bad: string[] = [];
    for (const block of blocks) {
      const name = /^name = "([^"]+)"/m.exec(block)?.[1] ?? "?";
      if (name === "silent_fleet") continue;
      if (!/^source = "registry\+https:\/\/github\.com\/rust-lang\/crates\.io-index"/m.test(block)) bad.push(`${name}: source`);
      if (!/^checksum = "[0-9a-f]{64}"/m.test(block)) bad.push(`${name}: checksum`);
    }
    expect(bad).toEqual([]);
  });

  // SR-032: wasm-bindgen-cli を Cargo.lock のバージョンに合わせる確認が、ビルドスクリプトに残っている
  it("build-wasm.sh が wasm-bindgen のバージョンの一致を確かめ、不一致なら止まる", () => {
    const script = read(join(ROOT, "scripts", "build-wasm.sh"));
    expect(script).toMatch(/set -euo pipefail/);
    expect(script).toMatch(/LOCKED_VERSION/);
    expect(script).toMatch(/INSTALLED_VERSION[^\n]*!=[^\n]*LOCKED_VERSION|LOCKED_VERSION[^\n]*!=[^\n]*INSTALLED_VERSION/);
    expect(script).toMatch(/cargo install wasm-bindgen-cli --version \$\{LOCKED_VERSION\} --locked/);
  });

  // SR-032: ビルドスクリプトが、外部から取得したコードをそのまま実行しない（curl | sh、wget | bash）
  it("ビルドスクリプトに curl|sh のような取得したものの直接実行がない", () => {
    for (const file of walk(join(ROOT, "scripts"), () => true, new Set(["node_modules"]))) {
      expect(read(file), rel(file)).not.toMatch(/(curl|wget)[^\n|]*\|\s*(sudo\s+)?(ba)?sh\b/);
    }
  });

  // SR-032・SR-036・SR-037: CI の定義が現れたときは、アクションをコミットのハッシュで固定し、シークレットを出力に出さない
  // （今は .github/workflows が無いので、空の確認になる。作られた時点から効く）
  it("ワークフローがあれば、uses が 40 文字のハッシュ固定で、デバッグとシークレットの出力がない", () => {
    const dir = join(ROOT, ".github", "workflows");
    if (!existsSync(dir)) return;
    const bad: string[] = [];
    for (const name of readdirSync(dir).filter((n) => /\.ya?ml$/.test(n))) {
      const text = read(join(dir, name));
      for (const m of text.matchAll(/^\s*-?\s*uses:\s*(\S+)/gm)) {
        const ref = m[1] ?? "";
        if (ref.startsWith("./")) continue;
        if (!/@[0-9a-f]{40}$/.test(ref)) bad.push(`${name}: ${ref}`);
      }
      if (/ACTIONS_STEP_DEBUG|ACTIONS_RUNNER_DEBUG|\bset\s+-[a-z]*x/.test(text)) bad.push(`${name}: デバッグの出力`);
      if (/echo\s+[^\n]*\$\{\{\s*secrets\./.test(text)) bad.push(`${name}: シークレットの echo`);
    }
    expect(bad).toEqual([]);
  });
});
