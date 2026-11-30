// assets/audio/ の各ファイルの名前・SHA-256・バイト数を assets/asset-manifest.json に書く。
// 形は web-audio-music.md 3.2 の素材の一覧（名前 -> { hash, bytes }）。C-26 はこの一覧だけを正とする。
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const audioDir = join(root, "assets", "audio");
const outPath = join(root, "assets", "asset-manifest.json");
// AssetName の形（`/`・`..`・`:` を含まない）。
const SAFE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

const manifest = {};
for (const name of readdirSync(audioDir).sort()) {
  const path = join(audioDir, name);
  if (!statSync(path).isFile()) continue;
  if (!SAFE_NAME.test(name) || name.includes("..")) {
    console.error(`error: 素材の名前が AssetName の形ではありません: ${name}`);
    process.exit(1);
  }
  const body = readFileSync(path);
  manifest[name] = { hash: createHash("sha256").update(body).digest("hex"), bytes: body.length };
}

writeFileSync(outPath, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`asset-manifest: ${Object.keys(manifest).length} files`);
