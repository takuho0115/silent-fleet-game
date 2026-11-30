// release の配信物の検査（web-shell 2.4）。ソースの構造とビルドした PC の情報が配信物から読み取れないことを確かめる。
// 実行は CI の配信物に対して行い、終了コードで合否を返す。失敗の出力には、見つけたパスの文字列そのものを含めない（4.3）。

import { readdir, readFile } from "node:fs/promises";
import { join, relative, sep } from "node:path";
import { pathToFileURL } from "node:url";

export type CheckNumber = 1 | 2 | 3 | 4;

export interface Finding {
  readonly check: CheckNumber;
  /** 配信物の中の相対パス（区切りは `/`）。 */
  readonly file: string;
}

export interface CheckResult {
  readonly ok: boolean;
  readonly exitCode: 0 | 1;
  readonly findings: readonly Finding[];
  /** 配信物を読めなかったとき。デプロイしない側に倒すため、失敗として返す。 */
  readonly error?: "dist_unreadable";
}

const TEXT_SOURCE = /\.(?:m?js|css)$/;
const PATH_LEAK_TARGET = /\.(?:m?js|wasm|html?)$/;

// ホームディレクトリの形・Cargo のレジストリ・CI の作業ディレクトリ。相対パス（src/main.rs）は許す。
// バックスラッシュは、そのままの形と JS の文字列としてエスケープされた形（2 つ）の両方を見る。
const PATH_LEAKS: readonly RegExp[] = [
  /(?:^|[^A-Za-z0-9_.-])\/(?:home|Users|root)\//,
  /[A-Za-z]:\\{1,2}Users\\{1,2}/,
  /\.cargo[\\/]+registry/,
  /(?:^|[^A-Za-z0-9_.-])\/(?:github\/workspace|__w)\//,
];

async function listFiles(dir: string): Promise<string[]> {
  const entries = await readdir(dir, { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries) {
    const full: string = join(dir, entry.name);
    if (entry.isDirectory()) files.push(...(await listFiles(full)));
    else if (entry.isFile()) files.push(full);
  }
  return files;
}

/** LEB128 の符号なし整数を読む。壊れていれば null。 */
function readLeb(bytes: Uint8Array, start: number): { value: number; next: number } | null {
  let value = 0;
  let shift = 0;
  for (let i = start; i < bytes.length && shift <= 28; i++) {
    const byte: number = bytes[i] ?? 0;
    value += (byte & 0x7f) * 2 ** shift;
    if ((byte & 0x80) === 0) return { value, next: i + 1 };
    shift += 7;
  }
  return null;
}

/** wasm のカスタム節の名前を読む。壊れた wasm は、読めたところまでを返す（例外を投げない）。 */
function customSectionNames(bytes: Uint8Array): string[] {
  const names: string[] = [];
  const decoder = new TextDecoder("utf-8", { fatal: false });
  let at = 8;
  while (at < bytes.length) {
    const id: number = bytes[at] ?? 0;
    const size = readLeb(bytes, at + 1);
    if (size === null) break;
    const end: number = size.next + size.value;
    if (end > bytes.length) break;
    if (id === 0) {
      const nameLength = readLeb(bytes, size.next);
      if (nameLength !== null && nameLength.next + nameLength.value <= end) {
        names.push(decoder.decode(bytes.subarray(nameLength.next, nameLength.next + nameLength.value)));
      }
    }
    at = end;
  }
  return names;
}

function hasWasmDebugSection(bytes: Uint8Array): boolean {
  const magic: boolean = bytes.length >= 8 && bytes[0] === 0x00 && bytes[1] === 0x61 && bytes[2] === 0x73 && bytes[3] === 0x6d;
  if (!magic) return false;
  return customSectionNames(bytes).some((name: string) => name === "name" || name.startsWith(".debug_"));
}

export async function checkReleaseArtifacts(distDir: string): Promise<CheckResult> {
  let files: string[];
  try {
    files = await listFiles(distDir);
  } catch {
    return { ok: false, exitCode: 1, findings: [], error: "dist_unreadable" };
  }

  const findings: Finding[] = [];
  for (const full of files.sort()) {
    const file: string = relative(distDir, full).split(sep).join("/");
    if (file.endsWith(".map")) findings.push({ check: 1, file });

    let body: Buffer;
    try {
      body = await readFile(full);
    } catch {
      return { ok: false, exitCode: 1, findings, error: "dist_unreadable" };
    }
    // バイト列を 1 バイト 1 文字で見る。wasm の中の文字列も同じ正規表現で探すため
    const text: string = body.toString("latin1");
    if (TEXT_SOURCE.test(file) && text.includes("sourceMappingURL")) findings.push({ check: 2, file });
    if (file.endsWith(".wasm") && hasWasmDebugSection(body)) findings.push({ check: 3, file });
    if (PATH_LEAK_TARGET.test(file) && PATH_LEAKS.some((pattern: RegExp) => pattern.test(text))) findings.push({ check: 4, file });
  }

  const ok: boolean = findings.length === 0;
  return { ok, exitCode: ok ? 0 : 1, findings };
}

async function main(): Promise<void> {
  const dist: string = process.argv[2] ?? "dist";
  const result: CheckResult = await checkReleaseArtifacts(dist);
  for (const f of result.findings) console.error(`検査 ${f.check} に失敗: ${f.file}`);
  if (result.error !== undefined) console.error("配信物を読めませんでした");
  process.exit(result.exitCode);
}

const entry: string | undefined = process.argv[1];
if (entry !== undefined && import.meta.url === pathToFileURL(entry).href) void main();
