/// <reference types="vite/client" />

declare module "virtual:sf-core" {
  const init: (input?: unknown) => Promise<unknown>;
  export default init;
  export function start(): void;
  export function send_command(kind: string, value: number): void;
}
