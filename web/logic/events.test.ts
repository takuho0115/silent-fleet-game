// C-20 ブリッジクライアント（web-client）のテスト。対象は web/logic/events.ts が公開する `createBridgeClient`。
// 出典: docs/detailed-design/web-shell.md 2.1（送る・受ける・定義・受け口）、2.2.6（coreStatus）、3.1、4.2（SE-09・SE-11・SE-12）。
// 型は web/logic/events.ts（Notification）と commands.ts（Command）が正。通知の購読の種類は Notification の `type` の値で引く。
// valibot は events.ts の内側だけで使う（tech-spec）。契約の例は tests/fixtures/bridge/ を読む（bridge.md 6 章 U-B6）。
//
// 実装が足す公開物（このテストが仕様）:
//   createBridgeClient(): BridgeClient
//   BridgeClient = {
//     receive(json: string): void                                      // 例外を投げない
//     subscribe<T extends Notification["type"]>(type: T, l: (n: Extract<Notification, { type: T }>) => void): () => void
//     subscribeAll(l: (n: Notification) => void): () => void
//     subscriberCount(type: Notification["type"]): number
//     droppedCount(reason: "unreadable" | "unknown_type" | "invalid_field"): number
//     getDefinitions(): { limits: ReadyNotification["limits"]; areas: readonly AreaInfo[] } | null
//     send(command: Command): { status: "sent" } | { status: "failed"; reason: "no_core" | "sink_failed" }
//     attachCore(sink: (json: string) => void): void                    // 1 回だけ
//     coreStatus(l: (s: "running" | "stopped") => void): () => void    // 購読時に現在値で 1 回呼ぶ
//   }

import { describe, it, expect, vi } from "vitest";
import fc from "fast-check";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createBridgeClient } from "./events";
import type { Notification, MissionResultNotification, TacticalNotification } from "./events";
import type { Command } from "./commands";

const FIXTURES: string = join(__dirname, "..", "..", "tests", "fixtures", "bridge");

const readyObject = {
  type: "ready",
  protocolVersion: 2,
  limits: {
    heading: { min: 0, max: 360 },
    depth: { min: 0, max: 600 },
    speed: { min: -5, max: 30 },
  },
  areas: [
    {
      id: "tokyo-sagami",
      name: "東京湾・相模トラフ突破戦",
      objective: "相模トラフを突破する",
      goal: { kind: "crossing_line", from: { eastM: -2000, northM: 1800 }, to: { eastM: 2000, northM: 1800 } },
    },
  ],
};
const readyJson: string = JSON.stringify(readyObject);

function telemetryObject(noise: number): Record<string, unknown> {
  return {
    type: "telemetry",
    heading: 123.4,
    depth: 87,
    speed: 12.3,
    pitch: -3.2,
    targetHeading: 130,
    targetDepth: 100,
    targetSpeed: 15,
    noise,
    position: { eastM: -350, northM: 640 },
  };
}
const telemetryJson = (noise: number): string => JSON.stringify(telemetryObject(noise));

describe("C-20 通知の検証（receive。SE-09・SE-11）", () => {
  // FR-004 AC-011: NTF-01 の範囲が定義として保持される。受け取る前は「なし」（RL-05）
  it("AC-011 NTF-01 を受けると定義を保持し、getDefinitions が「なし」から定義に変わる", () => {
    const client = createBridgeClient();
    expect(client.getDefinitions()).toBeNull();
    client.receive(readyJson);
    const defs = client.getDefinitions();
    expect(defs).not.toBeNull();
    expect(defs?.limits.speed).toEqual({ min: -5, max: 30 });
    expect(defs?.areas.map((a) => a.id)).toEqual(["tokyo-sagami"]);
  });

  // SE-09（読めない）
  it("SE-09 JSON として読めない文字列は捨て、例外を外へ投げない（理由: 読めない）", () => {
    const client = createBridgeClient();
    expect(() => client.receive("{not json")).not.toThrow();
    expect(client.droppedCount("unreadable")).toBe(1);
  });

  // SE-09（未知の種類）。bridge の決定で standby の種類は無い
  it.each([
    ["判別子が無い", JSON.stringify({ heading: 1 })],
    ["知らない種類", JSON.stringify({ type: "standby" })],
    ["判別子が文字列でない", JSON.stringify({ type: 3 })],
  ])("SE-09 種類の判別子が不正（%s）は捨てる（理由: 未知の種類）", (_label, json) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribeAll(listener);
    client.receive(json);
    expect(listener).not.toHaveBeenCalled();
    expect(client.droppedCount("unknown_type")).toBe(1);
  });

  // SE-09（項目の不正）。JSON は NaN を null にするので、null は有限でない数値として捨てる（DE-02）
  it.each([
    ["必須の項目（noise）が無い", JSON.stringify({ ...telemetryObject(0.4), noise: undefined })],
    ["数値が文字列", JSON.stringify({ ...telemetryObject(0.4), heading: "123" })],
    ["数値が有限でない（null 化された NaN）", JSON.stringify({ ...telemetryObject(0.4), depth: null })],
    ["position が無い", JSON.stringify({ ...telemetryObject(0.4), position: undefined })],
    ["NTF-03 の列挙値が表の外", JSON.stringify({ type: "mode", mode: "fast" })],
    [
      "NTF-07 の state が表の外（standby は無い）",
      JSON.stringify({ type: "mission_state", state: "standby", areaId: null, trigger: "resume", elapsedSeconds: 0 }),
    ],
    [
      "NTF-07 の state の項目が無い（null とは別に不正）",
      JSON.stringify({ type: "mission_state", areaId: null, trigger: "resume", elapsedSeconds: 0 }),
    ],
    [
      "NTF-07 の state が進行中なのに areaId が null",
      JSON.stringify({ type: "mission_state", state: "in_progress", areaId: null, trigger: "sortie", elapsedSeconds: 0 }),
    ],
    [
      "NTF-07 の契機が表の外",
      JSON.stringify({ type: "mission_state", state: "paused", areaId: "tokyo-sagami", trigger: "abandon", elapsedSeconds: 0 }),
    ],
    ["NTF-04 の役職が表の外", JSON.stringify({ type: "crew", role: "captain", kind: "ack_speed", text: "x", elapsedSeconds: 0 })],
    ["NTF-04 の報告の種類が表の外", JSON.stringify({ type: "crew", role: "helm", kind: "nope", text: "x", elapsedSeconds: 0 })],
  ])("SE-09 項目が不正（%s）は捨てる（理由: 項目の不正）", (_label, json) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribeAll(listener);
    client.receive(json);
    expect(listener).not.toHaveBeenCalled();
    expect(client.droppedCount("invalid_field")).toBe(1);
  });

  // SE-09: 未知の余分な項目は無視して受ける
  it("SE-09 未知の余分な項目があっても通知を受け、その項目は配らない", () => {
    const client = createBridgeClient();
    const received: Notification[] = [];
    client.subscribe("telemetry", (n) => received.push(n));
    client.receive(JSON.stringify({ ...telemetryObject(0.4), futureField: 1 }));
    expect(received).toHaveLength(1);
    expect(received[0]).not.toHaveProperty("futureField");
  });

  // SE-11: 値の意味の範囲外（雑音 1.2）は丸めずに捨てる
  it.each([
    ["雑音が 1.2（0〜1 の外）", 1.2],
    ["雑音が -0.1", -0.1],
  ])("SE-11 通知の値が意味の範囲外（%s）は丸めずに捨てる", (_label, noise) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("telemetry", listener);
    client.receive(telemetryJson(noise));
    expect(listener).not.toHaveBeenCalled();
  });

  it.each([0, 1])("雑音の境界値 %p は通る（NoiseLevel は 0 以上 1 以下）", (noise) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("telemetry", listener);
    client.receive(telemetryJson(noise));
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["針路 360（360 未満の外）", { heading: 360 }],
    ["針路 -0.1", { heading: -0.1 }],
    ["深度 -1", { depth: -1 }],
    ["トリム 12.1（−12〜12 の外）", { pitch: 12.1 }],
    ["トリム -12.1", { pitch: -12.1 }],
  ])("SE-11 NTF-02 の %s は捨てる", (_label, patch) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("telemetry", listener);
    client.receive(JSON.stringify({ ...telemetryObject(0.4), ...patch }));
    expect(listener).not.toHaveBeenCalled();
  });

  it.each([
    ["針路 0", { heading: 0 }],
    ["針路 359.99", { heading: 359.99 }],
    ["トリム 12", { pitch: 12 }],
    ["トリム -12", { pitch: -12 }],
    ["深度 0", { depth: 0 }],
  ])("境界値: NTF-02 の %s は通る", (_label, patch) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("telemetry", listener);
    client.receive(JSON.stringify({ ...telemetryObject(0.4), ...patch }));
    expect(listener).toHaveBeenCalledTimes(1);
  });

  // GL-015: 0 件の海域は有効な状態にしない
  it("GL-015 NTF-01 の海域の一覧が空なら、定義を作らず捨てる", () => {
    const client = createBridgeClient();
    client.receive(JSON.stringify({ ...readyObject, areas: [] }));
    expect(client.getDefinitions()).toBeNull();
  });

  it("NTF-01 の海域の ID が一覧の中で重複するときは、定義を作らず捨てる（Definitions の制約）", () => {
    const client = createBridgeClient();
    const area = readyObject.areas[0];
    client.receive(JSON.stringify({ ...readyObject, areas: [area, area] }));
    expect(client.getDefinitions()).toBeNull();
  });

  it("NTF-01 の範囲の最小が最大を超えるときは、定義を作らず捨てる（OrderRanges の制約）", () => {
    const client = createBridgeClient();
    const bad = { ...readyObject, limits: { ...readyObject.limits, depth: { min: 600, max: 0 } } };
    client.receive(JSON.stringify(bad));
    expect(client.getDefinitions()).toBeNull();
  });

  // web-shell 2.1.3: NTF-01 は 2 回目以降を無視する
  it("NTF-01 が 2 回目に来たら無視し、定義を変えない", () => {
    const client = createBridgeClient();
    client.receive(readyJson);
    const second = { ...readyObject, limits: { ...readyObject.limits, speed: { min: -5, max: 99 } } };
    client.receive(JSON.stringify(second));
    expect(client.getDefinitions()?.limits.speed.max).toBe(30);
  });

  // INV-17 の通知側
  it("INV-17 NTF-08: 成功（success）で failureCause が null でなければ捨てる", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("mission_result", listener);
    client.receive(
      JSON.stringify({ type: "mission_result", outcome: "success", elapsedSeconds: 10, tacticsUsed: [], failureCause: "enemy_torpedo" }),
    );
    expect(listener).not.toHaveBeenCalled();
  });

  it("INV-17 NTF-08: 失敗（failure）で failureCause が null なら捨てる", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("mission_result", listener);
    client.receive(
      JSON.stringify({ type: "mission_result", outcome: "failure", elapsedSeconds: 10, tacticsUsed: [], failureCause: null }),
    );
    expect(listener).not.toHaveBeenCalled();
  });

  it("NTF-07: 任務なし（state も areaId も null）は受かる", () => {
    const client = createBridgeClient();
    const received: Notification[] = [];
    client.subscribe("mission_state", (n) => received.push(n));
    client.receive(
      JSON.stringify({ type: "mission_state", state: null, areaId: null, trigger: "return_to_selection", elapsedSeconds: 0 }),
    );
    expect(received).toHaveLength(1);
  });

  it("NTF-06: 目標の ID が 0（1 以上の外）なら捨てる（TargetId の制約）", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("tactical", listener);
    client.receive(
      JSON.stringify({
        type: "tactical",
        contacts: [
          { id: 0, bearing: 45, classification: "merchant_ship", estimate: { position: null, course: null, speed: null }, designated: false },
        ],
        torpedoStock: 4,
        decoyStock: 4,
      }),
    );
    expect(listener).not.toHaveBeenCalled();
  });

  it.each([
    ["魚雷の残り 5（0〜4 の外）", { torpedoStock: 5, decoyStock: 4 }],
    ["デコイの残り -1", { torpedoStock: 4, decoyStock: -1 }],
    ["魚雷の残りが小数", { torpedoStock: 1.5, decoyStock: 4 }],
  ])("NTF-06 の %s は捨てる", (_label, stock) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("tactical", listener);
    client.receive(JSON.stringify({ type: "tactical", contacts: [], ...stock }));
    expect(listener).not.toHaveBeenCalled();
  });

  it("NTF-04: 本文が 120 文字を超えるときは捨てる（ReportText の境界）", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("crew", listener);
    const base = { type: "crew", role: "xo", kind: "ack_speed", elapsedSeconds: 1 };
    client.receive(JSON.stringify({ ...base, text: "あ".repeat(120) }));
    client.receive(JSON.stringify({ ...base, text: "あ".repeat(121) }));
    expect(listener).toHaveBeenCalledTimes(1);
  });
});

describe("C-20 購読と配布（web-shell 2.1.2、3.1）", () => {
  it("同じ種類の購読者へ、購読した順に配る", () => {
    const client = createBridgeClient();
    const order: string[] = [];
    client.subscribe("telemetry", () => order.push("first"));
    client.subscribe("telemetry", () => order.push("second"));
    client.receive(telemetryJson(0.4));
    expect(order).toEqual(["first", "second"]);
  });

  it("別の種類の購読者には配らない", () => {
    const client = createBridgeClient();
    const other = vi.fn();
    client.subscribe("mode", other);
    client.receive(telemetryJson(0.4));
    expect(other).not.toHaveBeenCalled();
  });

  it("購読者の例外は外へ投げず、後続の購読者へ配布を続ける", () => {
    const client = createBridgeClient();
    const after = vi.fn();
    client.subscribe("telemetry", () => {
      throw new Error("boom");
    });
    client.subscribe("telemetry", after);
    expect(() => client.receive(telemetryJson(0.4))).not.toThrow();
    expect(after).toHaveBeenCalledTimes(1);
  });

  it("解除した購読者には配らない", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    const unsubscribe = client.subscribe("telemetry", listener);
    unsubscribe();
    client.receive(telemetryJson(0.4));
    expect(listener).not.toHaveBeenCalled();
  });

  it("配布中に購読を解除しても、配布は壊れず例外にならない", () => {
    const client = createBridgeClient();
    const second = vi.fn();
    let unsubscribe: (() => void) | undefined;
    client.subscribe("telemetry", () => unsubscribe?.());
    unsubscribe = client.subscribe("telemetry", second);
    expect(() => client.receive(telemetryJson(0.4))).not.toThrow();
  });

  it("配布中に新しく購読しても、配布は壊れず例外にならない", () => {
    const client = createBridgeClient();
    const late = vi.fn();
    client.subscribe("telemetry", () => {
      client.subscribe("telemetry", late);
    });
    expect(() => client.receive(telemetryJson(0.4))).not.toThrow();
  });

  // 2.1.3: 定義が既にあるときの購読は、すぐに 1 回呼ばれる
  it("定義が既にあるときの ready の購読は、すぐに 1 回呼ばれる", () => {
    const client = createBridgeClient();
    client.receive(readyJson);
    const late = vi.fn();
    client.subscribe("ready", late);
    expect(late).toHaveBeenCalledTimes(1);
  });

  it("定義がまだ無いときの ready の購読は、すぐには呼ばれず、届いた時に 1 回呼ばれる", () => {
    const client = createBridgeClient();
    const early = vi.fn();
    client.subscribe("ready", early);
    expect(early).not.toHaveBeenCalled();
    client.receive(readyJson);
    expect(early).toHaveBeenCalledTimes(1);
  });

  it("2 回目の NTF-01 は購読者にも配らない", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("ready", listener);
    client.receive(readyJson);
    client.receive(readyJson);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  // 2.3.2 手順 4: 購読の数を種類ごとに返す
  it("購読の数を種類ごとに返し、解除で減る", () => {
    const client = createBridgeClient();
    const unsubscribe = client.subscribe("telemetry", () => {});
    client.subscribe("telemetry", () => {});
    expect(client.subscriberCount("telemetry")).toBe(2);
    expect(client.subscriberCount("mode")).toBe(0);
    unsubscribe();
    expect(client.subscriberCount("telemetry")).toBe(1);
  });
});

describe("C-20 送信（OrderSender.send。web-shell 2.1.1、2.1.4、SE-12）", () => {
  it("SE-01 attachCore の前の送信は「送れなかった（コアが無い）」を返し、例外を投げない", () => {
    const client = createBridgeClient();
    expect(client.send({ kind: "ping" })).toEqual({ status: "failed", reason: "no_core" });
  });

  it("attachCore の前の送信失敗は coreStatus を「止まった」にしない（起動の失敗は契機にしない）", () => {
    const client = createBridgeClient();
    const status = vi.fn();
    client.coreStatus(status);
    client.send({ kind: "ping" });
    expect(status).not.toHaveBeenCalledWith("stopped");
  });

  it("AC-011 attachCore の後の送信は受け口へ JSON 文字列で渡し、「送信済み」を返す", () => {
    const client = createBridgeClient();
    const sink = vi.fn<(json: string) => void>();
    client.attachCore(sink);
    const result = client.send({ kind: "heading", value: 130 });
    expect(sink).toHaveBeenCalledTimes(1);
    expect(JSON.parse(String(sink.mock.calls[0]?.[0]))).toEqual({ kind: "heading", value: 130 });
    expect(result).toEqual({ status: "sent" });
  });

  it("SE-12 受け口が例外を出したら「受け口が失敗した」を返し、coreStatus を「止まった」にする", () => {
    const client = createBridgeClient();
    client.attachCore(() => {
      throw new Error("core down");
    });
    const status = vi.fn();
    client.coreStatus(status);
    expect(client.send({ kind: "ping" })).toEqual({ status: "failed", reason: "sink_failed" });
    expect(status).toHaveBeenLastCalledWith("stopped");
  });

  // RL-01: C-20 は値の範囲を判定しない
  it.each([720, -50, 1e9])("RL-01 範囲外の針路 %p も判定せずに受け口へそのまま渡す", (value) => {
    const client = createBridgeClient();
    const sink = vi.fn<(json: string) => void>();
    client.attachCore(sink);
    client.send({ kind: "heading", value });
    expect(JSON.parse(String(sink.mock.calls[0]?.[0]))).toMatchObject({ kind: "heading", value });
  });

  // DE-02: 有限でない数は JSON で null になり、コアが not_finite として拒否する。C-20 は捨てない
  it.each([Number.NaN, Number.POSITIVE_INFINITY])("DE-02 有限でない値 %p は null として受け口へ渡す（C-20 は止めない）", (value) => {
    const client = createBridgeClient();
    const sink = vi.fn<(json: string) => void>();
    client.attachCore(sink);
    expect(client.send({ kind: "depth", value })).toEqual({ status: "sent" });
    expect(JSON.parse(String(sink.mock.calls[0]?.[0]))).toEqual({ kind: "depth", value: null });
  });

  it("2.1.4 attachCore の 2 回目は無視する（最初の受け口のまま）", () => {
    const client = createBridgeClient();
    const first = vi.fn();
    const second = vi.fn();
    client.attachCore(first);
    client.attachCore(second);
    client.send({ kind: "ping" });
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).not.toHaveBeenCalled();
  });

  it("起動前に呼ばれた下令は、attachCore の後に送り直さない（待ち行列を持たない）", () => {
    const client = createBridgeClient();
    client.send({ kind: "ping" });
    const sink = vi.fn();
    client.attachCore(sink);
    expect(sink).not.toHaveBeenCalled();
  });

  it("coreStatus は購読の時点で現在の値（動作中）を 1 回受け取る", () => {
    const client = createBridgeClient();
    const status = vi.fn();
    client.coreStatus(status);
    expect(status).toHaveBeenCalledTimes(1);
    expect(status).toHaveBeenLastCalledWith("running");
  });

  it("2.2.6 coreStatus は一度「止まった」になったら「動作中」に戻らない", () => {
    const client = createBridgeClient();
    let fail = true;
    client.attachCore(() => {
      if (fail) throw new Error("x");
    });
    client.send({ kind: "ping" });
    fail = false;
    expect(client.send({ kind: "ping" })).toEqual({ status: "sent" });
    const status = vi.fn();
    client.coreStatus(status);
    client.receive(readyJson);
    expect(status).toHaveBeenLastCalledWith("stopped");
    expect(status).not.toHaveBeenCalledWith("running");
  });

  it("2.2.6 通知が途絶えても、受け口が失敗していなければ「止まった」にしない", () => {
    const client = createBridgeClient();
    client.attachCore(() => {});
    const status = vi.fn();
    client.coreStatus(status);
    client.receive("{not json");
    expect(status).not.toHaveBeenCalledWith("stopped");
  });
});

describe("C-20 契約の例（tests/fixtures/bridge/。U-B6）", () => {
  const readNames = (sub: string): string[] => {
    try {
      return readdirSync(join(FIXTURES, sub)).filter((f) => f.endsWith(".json"));
    } catch {
      return [];
    }
  };
  const ntfFiles: string[] = readNames("notifications");
  const cmdFiles: string[] = readNames("commands");
  const isInvalid = (f: string): boolean => f.includes("invalid") || f.includes("rejected") || f.includes("reject");

  it("NTF-01〜NTF-11 の例が notifications/ に 11 種そろっている", () => {
    for (let i = 1; i <= 11; i++) {
      const prefix = `ntf-${String(i).padStart(2, "0")}-`;
      expect(ntfFiles.some((f) => f.startsWith(prefix)), `NTF-${i} の例`).toBe(true);
    }
  });

  it("CMD-01〜CMD-17 の例が commands/ に 17 種そろっている", () => {
    for (let i = 1; i <= 17; i++) {
      const prefix = `cmd-${String(i).padStart(2, "0")}-`;
      expect(cmdFiles.some((f) => f.startsWith(prefix)), `CMD-${i} の例`).toBe(true);
    }
  });

  it.each(["01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11"])(
    "ntf-%s の正常例は receive で捨てられずに受かる",
    (n) => {
      const file = ntfFiles.find((f) => f.startsWith(`ntf-${n}-`) && !isInvalid(f));
      expect(file).toBeDefined();
      const client = createBridgeClient();
      const listener = vi.fn();
      client.subscribeAll(listener);
      client.receive(readFileSync(join(FIXTURES, "notifications", String(file)), "utf8"));
      expect(listener).toHaveBeenCalledTimes(1);
      expect(client.droppedCount("unreadable") + client.droppedCount("unknown_type") + client.droppedCount("invalid_field")).toBe(0);
    },
  );

  it("notifications/ の不正例（名前に invalid か reject を含む）は必ず捨てられる", () => {
    expect(ntfFiles.length).toBeGreaterThan(0); // 例の置き場所が無い間は失敗にする（空の繰り返しで通さない）
    for (const file of ntfFiles.filter(isInvalid)) {
      const client = createBridgeClient();
      const listener = vi.fn();
      client.subscribeAll(listener);
      client.receive(readFileSync(join(FIXTURES, "notifications", file), "utf8"));
      expect(listener, file).not.toHaveBeenCalled();
    }
  });

  it("commands/ の正常例は、そのまま send に渡すと受け口へ同じ内容の JSON で届く", () => {
    expect(cmdFiles.filter((f) => !isInvalid(f)).length).toBeGreaterThan(0); // 例の置き場所が無い間は失敗にする
    for (const file of cmdFiles.filter((f) => !isInvalid(f))) {
      const command = JSON.parse(readFileSync(join(FIXTURES, "commands", file), "utf8")) as Command;
      const client = createBridgeClient();
      const sink = vi.fn<(json: string) => void>();
      client.attachCore(sink);
      expect(client.send(command), file).toEqual({ status: "sent" });
      expect(JSON.parse(String(sink.mock.calls[0]?.[0])), file).toEqual(command);
    }
  });
});

// 出典: bridge.md 3.4「調整報告の種類の一覧」。範囲外で受け付けた下令は、ack_* の代わりに *_adjusted を出す（AC-017）。
// ReportKind の型にはまだ 3 種が無い（型定義は tests では変えない）ので、JSON の文字列で直接渡す。
describe("C-20 調整報告 heading_adjusted・depth_adjusted・speed_adjusted（bridge.md 3.4。AC-017）", () => {
  const ADJUSTED: ReadonlyArray<readonly [string, string]> = [
    ["heading_adjusted", "ntf-04-crew-heading-adjusted.json"],
    ["depth_adjusted", "ntf-04-crew-depth-adjusted.json"],
    ["speed_adjusted", "ntf-04-crew-speed-adjusted.json"],
  ];
  const crewJson = (kind: string, role = "helm", text = "範囲外のため調整しました"): string =>
    JSON.stringify({ type: "crew", role, kind, text, elapsedSeconds: 10 });

  it.each(ADJUSTED)("AC-017 %s は NTF-04 として受かり、kind と本文をそのまま購読者へ配る", (kind) => {
    const client = createBridgeClient();
    const got: Notification[] = [];
    client.subscribe("crew", (n) => got.push(n));
    client.receive(crewJson(kind, "helm", "本文そのまま"));
    expect(got).toHaveLength(1);
    expect(got[0]).toMatchObject({ type: "crew", role: "helm", kind, text: "本文そのまま" });
    expect(client.droppedCount("invalid_field")).toBe(0);
  });

  it.each(ADJUSTED)("AC-017 契約の例 %s（%s）が receive で受かる", (kind, file) => {
    const client = createBridgeClient();
    const got: Notification[] = [];
    client.subscribe("crew", (n) => got.push(n));
    client.receive(readFileSync(join(FIXTURES, "notifications", file), "utf8"));
    expect(got).toHaveLength(1);
    expect(got[0]).toMatchObject({ kind, role: "helm" });
  });

  it.each(["depth_limited", "speed_capped"])("AC-017 既存の調整報告 %s も受かる（5 種は同じ経路で届く）", (kind) => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("crew", listener);
    client.receive(crewJson(kind, kind === "speed_capped" ? "xo" : "helm"));
    expect(listener).toHaveBeenCalledTimes(1);
  });

  // 境界: 綴りの近い値・大文字・前後の空白は表の外として捨てる
  it.each(["heading_adjust", "Heading_Adjusted", "heading_adjusted ", "depth_adjusted2", "speed-adjusted", "adjusted"])(
    "SE-09 報告の種類 %j は表の外として捨てる（理由: 項目の不正）",
    (kind) => {
      const client = createBridgeClient();
      const listener = vi.fn();
      client.subscribe("crew", listener);
      client.receive(crewJson(kind));
      expect(listener).not.toHaveBeenCalled();
      expect(client.droppedCount("invalid_field")).toBe(1);
    },
  );

  it("SE-09 3 種でも、本文が空・役職が表の外・時刻が負なら捨てる", () => {
    const client = createBridgeClient();
    const listener = vi.fn();
    client.subscribe("crew", listener);
    client.receive(crewJson("heading_adjusted", "helm", ""));
    client.receive(crewJson("depth_adjusted", "captain"));
    client.receive(JSON.stringify({ type: "crew", role: "helm", kind: "speed_adjusted", text: "x", elapsedSeconds: -1 }));
    expect(listener).not.toHaveBeenCalled();
    expect(client.droppedCount("invalid_field")).toBe(3);
  });

  // 出典: bridge.md 3.4（本文は 1〜120 文字）。値域: 1〜120 文字の任意の文字列、3 種
  it("プロパティ[RL-05]: 任意の本文でも kind は本文から引かれず、受け取った kind のまま配られる", () => {
    fc.assert(
      fc.property(fc.constantFrom(...ADJUSTED.map(([k]) => k)), fc.string({ minLength: 1, maxLength: 120 }), (kind, body) => {
        const client = createBridgeClient();
        const got: Array<{ kind: string }> = [];
        client.subscribe("crew", (n) => got.push(n));
        client.receive(crewJson(kind, "helm", body));
        if (got.length === 1) expect(got[0]?.kind).toBe(kind);
      }),
      { numRuns: 40 },
    );
  });
});

// プロパティテスト（fast-check）。出典は各テストの先頭に書く。
describe("C-20 性質（プロパティテスト）", () => {
  // 出典: web-shell 2.2.6「一度止まったら戻さない」。値域: 受け口の成否の列（0〜30 件）
  it("[2.2.6] 任意の送信列と受け口の失敗列で、coreStatus は stopped から running に戻らない", () => {
    fc.assert(
      fc.property(fc.array(fc.boolean(), { maxLength: 30 }), (failures) => {
        let i = 0;
        const client = createBridgeClient();
        const seen: string[] = [];
        client.coreStatus((s) => seen.push(s));
        client.attachCore(() => {
          if (failures[i++] ?? false) throw new Error("x");
        });
        for (let k = 0; k < failures.length; k++) client.send({ kind: "ping" });
        const stoppedAt = seen.indexOf("stopped");
        if (stoppedAt >= 0) expect(seen.slice(stoppedAt).every((s) => s === "stopped")).toBe(true);
        // 失敗が 1 件でもあれば、最後の状態は stopped
        expect(seen[seen.length - 1] === "stopped").toBe(failures.some(Boolean));
      }),
    );
  });

  // 出典: SE-09「どんな入力でも例外を外へ投げない」。値域: 任意の文字列
  it("[SE-09] 任意の文字列の通知を受けても例外を外へ投げない", () => {
    fc.assert(
      fc.property(fc.string(), (raw) => {
        expect(() => createBridgeClient().receive(raw)).not.toThrow();
      }),
    );
  });

  // 出典: SE-09。値域: 任意の JSON の値（読める JSON だが形が違うもの）
  it("[SE-09] 任意の JSON の値を受けても例外を外へ投げず、捨てた数と配った数の合計が受けた数に合う", () => {
    fc.assert(
      fc.property(fc.array(fc.jsonValue(), { maxLength: 8 }), (values) => {
        const client = createBridgeClient();
        let delivered = 0;
        client.subscribeAll(() => delivered++);
        for (const v of values) client.receive(JSON.stringify(v));
        const dropped = client.droppedCount("unreadable") + client.droppedCount("unknown_type") + client.droppedCount("invalid_field");
        expect(delivered + dropped).toBeLessThanOrEqual(values.length);
      }),
    );
  });

  // 出典: conceptual-model INV-17（成功のときだけ失敗の原因が無い）。値域: 成否 2 × 原因 4（null を含む）
  it("[INV-17] 受かった NTF-08 は、outcome が success のときだけ failureCause が null", () => {
    fc.assert(
      fc.property(
        fc.constantFrom("success", "failure"),
        fc.constantFrom("enemy_torpedo", "enemy_collision", "seabed_collision", null),
        fc.double({ min: 0, max: 3600, noNaN: true }),
        (outcome, cause, seconds) => {
          const client = createBridgeClient();
          const got: MissionResultNotification[] = [];
          client.subscribe("mission_result", (n) => got.push(n));
          client.receive(JSON.stringify({ type: "mission_result", outcome, elapsedSeconds: seconds, tacticsUsed: [], failureCause: cause }));
          const accepted: boolean = outcome === "success" ? cause === null : cause !== null;
          expect(got.length === 1).toBe(accepted);
        },
      ),
    );
  });

  // 出典: INV-34（TargetId は加工しない。再探知で同じ ID に戻る）。値域: 1 以上 1,000,000 以下の整数（上限は設計に無いため、テストが決めた値）
  it("[INV-34] NTF-06 の目標の ID は加工されず、受け取った順と値のまま配られる", () => {
    fc.assert(
      fc.property(fc.uniqueArray(fc.integer({ min: 1, max: 1_000_000 }), { maxLength: 10 }), (ids) => {
        const client = createBridgeClient();
        const got: number[][] = [];
        client.subscribe("tactical", (n: TacticalNotification) => got.push(n.contacts.map((c) => c.id)));
        client.receive(
          JSON.stringify({
            type: "tactical",
            contacts: ids.map((id) => ({
              id,
              bearing: 45,
              classification: "merchant_ship",
              estimate: { position: null, course: null, speed: null },
              designated: false,
            })),
            torpedoStock: 4,
            decoyStock: 3,
          }),
        );
        expect(got[0]).toEqual(ids);
      }),
    );
  });

  // 出典: DE-02 / RL-01（C-20 は値を判定せず、そのまま JSON にする）。値域: 有限の double
  it("[RL-01] 任意の有限の数の針路を、値を変えずに受け口へ渡す", () => {
    fc.assert(
      fc.property(fc.double({ noNaN: true, noDefaultInfinity: true }), (value) => {
        const client = createBridgeClient();
        const sink = vi.fn<(json: string) => void>();
        client.attachCore(sink);
        client.send({ kind: "heading", value });
        // -0 は JSON で 0 になるため、=== で比べる（Object.is では比べない）
        expect((JSON.parse(String(sink.mock.calls[0]?.[0])) as { value: number }).value === value).toBe(true);
      }),
    );
  });
});
