// ビルドの段階（infra 3 節の 3）で、環境ごとの配置の物を build/deploy/<環境>/ に出す。
// dist（成果物）は環境に依らず 1 つに保ち、ここで作るものは配置の工程がそのまま置く。

import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseDeployOrigins, type DeployOrigins } from "../web/logic/types";
import { toFilePath, type FilePath } from "../web/logic/values";
import { generateHeadersFile, generateTransformRules } from "./response-headers";

export type DeployEnv = "stg" | "prod";

// Node の fs・Vite が返す絶対パスの文字列を、FilePath に検査して渡す（外部の API の境界）。
export function asFilePath(
  // primitive-ok: 外部の API の型（Node の fs・Vite の出力先が返すパスの文字列）
  raw: string,
): FilePath {
  const path = toFilePath(raw);
  if (path === null) throw new Error("配信の出力先が絶対パスではない");
  return path;
}

export function readOrigins(env: DeployEnv): DeployOrigins {
  const file = fileURLToPath(new URL(`./env/${env}.json`, import.meta.url));
  const origins = parseDeployOrigins(JSON.parse(readFileSync(file, "utf8")));
  if (origins === null) throw new Error(`deploy/env/${env}.json の形が正しくない（pageOrigin・assetOrigin の 2 つだけ）`);
  return origins;
}

// 配置の物を outDir に書く。404.html は web/404.html をそのまま写す。
export function writeDeployFiles(env: DeployEnv, outDir: FilePath): void {
  mkdirSync(outDir, { recursive: true });
  const origins = readOrigins(env);
  writeFileSync(join(outDir, "_headers"), generateHeadersFile(origins));
  writeFileSync(join(outDir, `transform-rules.${env}.json`), JSON.stringify(generateTransformRules(origins), null, 2) + "\n");
  writeFileSync(join(outDir, "config.json"), JSON.stringify({ assetOrigin: origins.assetOrigin }, null, 2) + "\n");
  copyFileSync(fileURLToPath(new URL("../web/404.html", import.meta.url)), join(outDir, "404.html"));
}
