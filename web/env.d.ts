/// <reference types="vite/client" />

// コアの出力は 2 つ（rendering.md）。方式ごとに静的な文字列で import し、ビルドが両方を含められるようにする。
declare module "virtual:sf-core/webgpu" {
  const init: (input?: unknown) => Promise<unknown>;
  export default init;
  export function start(): void;
  export function send_command(json: string): void;
}

declare module "virtual:sf-core/webgl2" {
  const init: (input?: unknown) => Promise<unknown>;
  export default init;
  export function start(): void;
  export function send_command(json: string): void;
}
