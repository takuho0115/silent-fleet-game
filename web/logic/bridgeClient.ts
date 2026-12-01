// C-20 ブリッジクライアント。コアからの通知を検証して購読者に配り、下令を受け口へ JSON で渡す。
// 出典: docs/detailed-design/web-shell.md 2.1・2.2.6・3.1、bridge.md 3 章。公開は events.ts から行う。

import type { Notification, ReadyNotification } from "./events";
import type { Command } from "./commands";
import type { CoreStatus, Definitions, DropReason, SendResult } from "./types";
import { toCount } from "./values";
import type { Count } from "./values";
import { isNotificationType, validateNotification } from "./notificationSchema";

// 型の正は types.ts（テストと他の画面が types.ts から読む）。ここからも従来の名前で出す。
export type { CoreStatus, Definitions, DropReason, SendResult } from "./types";

export type NotificationListener<T extends Notification["type"]> = (n: Extract<Notification, { type: T }>) => void;

export interface BridgeClient {
  receive(json: string): void;
  subscribe<T extends Notification["type"]>(type: T, listener: NotificationListener<T>): () => void;
  subscribeAll(listener: (n: Notification) => void): () => void;
  subscriberCount(type: Notification["type"]): Count;
  droppedCount(reason: DropReason): number;
  getDefinitions(): Definitions | null;
  send(command: Command): SendResult;
  attachCore(sink: (json: string) => void): void;
  coreStatus(listener: (status: CoreStatus) => void): () => void;
}

type AnyListener = (n: Notification) => void;

/** 購読者の例外は外へ投げない（後続の購読者へ配り続ける）。 */
function callSafely<A>(listener: (arg: A) => void, arg: A): void {
  try {
    listener(arg);
  } catch {
    // 購読者の失敗は他の購読者に影響させない（web-shell 2.1.2）。
  }
}

export function createBridgeClient(): BridgeClient {
  const byType = new Map<Notification["type"], Set<AnyListener>>();
  const all = new Set<(n: Notification) => void>();
  const statusListeners = new Set<(status: CoreStatus) => void>();
  const dropped: Record<DropReason, number> = { unreadable: 0, unknown_type: 0, invalid_field: 0 };
  let readyNotification: ReadyNotification | null = null;
  let sink: ((json: string) => void) | null = null;
  let status: CoreStatus = "running";

  function drop(reason: DropReason): void {
    dropped[reason] += 1;
  }

  function deliver(n: Notification): void {
    const typed: readonly AnyListener[] = [...(byType.get(n.type) ?? [])];
    const everyone: readonly AnyListener[] = [...all];
    for (const listener of typed) {
      if (byType.get(n.type)?.has(listener) === true) callSafely(listener, n);
    }
    for (const listener of everyone) {
      if (all.has(listener)) callSafely(listener, n);
    }
  }

  function markStopped(): void {
    if (status === "stopped") return;
    status = "stopped";
    for (const listener of [...statusListeners]) callSafely(listener, status);
  }

  function receive(json: string): void {
    let value: unknown;
    try {
      value = JSON.parse(json);
    } catch {
      drop("unreadable");
      return;
    }
    const type: unknown = typeof value === "object" && value !== null ? (value as { type?: unknown }).type : undefined;
    if (!isNotificationType(type)) {
      drop("unknown_type");
      return;
    }
    // NTF-01 は 2 回目以降を無視する（捨てた数にも数えない）。
    if (type === "ready" && readyNotification !== null) return;
    const notification: Notification | null = validateNotification(type, value);
    if (notification === null) {
      drop("invalid_field");
      return;
    }
    if (notification.type === "ready") readyNotification = notification;
    deliver(notification);
  }

  function subscribe<T extends Notification["type"]>(type: T, listener: NotificationListener<T>): () => void {
    const wrapped: AnyListener = listener as AnyListener; // 配布側が type で振り分けるため、型は T に絞られている
    let set: Set<AnyListener> | undefined = byType.get(type);
    if (set === undefined) {
      set = new Set<AnyListener>();
      byType.set(type, set);
    }
    set.add(wrapped);
    // 定義が既にあるときの ready の購読は、すぐに 1 回呼ぶ（web-shell 2.1.3）。
    if (type === "ready" && readyNotification !== null) callSafely(wrapped, readyNotification);
    return (): void => {
      byType.get(type)?.delete(wrapped);
    };
  }

  return {
    receive,
    subscribe,
    subscribeAll(listener: (n: Notification) => void): () => void {
      all.add(listener);
      return (): void => {
        all.delete(listener);
      };
    },
    subscriberCount(type: Notification["type"]): Count {
      // Set の大きさは 0 以上の整数なので toCount は null を返さない。型を合わせるための既定値。
      const count = toCount(byType.get(type)?.size ?? 0);
      return count ?? (0 as Count);
    },
    droppedCount(reason: DropReason): number {
      return dropped[reason];
    },
    getDefinitions(): Definitions | null {
      return readyNotification === null ? null : { limits: readyNotification.limits, areas: readyNotification.areas };
    },
    send(command: Command): SendResult {
      if (sink === null) return { status: "failed", reason: "no_core" };
      try {
        // 有限でない数は JSON で null になる。範囲の判定はしない（RL-01、DE-02）。
        sink(JSON.stringify(command));
        return { status: "sent" };
      } catch {
        markStopped();
        return { status: "failed", reason: "sink_failed" };
      }
    },
    attachCore(newSink: (json: string) => void): void {
      if (sink === null) sink = newSink;
    },
    coreStatus(listener: (s: CoreStatus) => void): () => void {
      statusListeners.add(listener);
      callSafely(listener, status);
      return (): void => {
        statusListeners.delete(listener);
      };
    },
  };
}
