// コアの出力（web/wasm/webgpu・webgl2）が無いときに仮想モジュールが解決される先。
// 実物と同じ export の形を持たせ、init() で必ず失敗させて「未ビルド」を呼び出し側に伝える。
export default async function init(): Promise<void> {
  throw new Error("wasm 未ビルド");
}

export function start(): void {
  throw new Error("wasm 未ビルド");
}

export function send_command(_json: string): void {
  throw new Error("wasm 未ビルド");
}
