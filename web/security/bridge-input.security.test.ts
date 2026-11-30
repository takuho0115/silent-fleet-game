// @vitest-environment jsdom
// セキュリティテスト（攻撃者の視点）: ブリッジの通知の受け口 `window.__sfBridge.onEvent`（AF-07）と、下令の送り口（AF-06）のブラウザ側。
//
// 前提: ページ内のどのスクリプトも、任意の文字列を通知として受け口へ渡せる。実装は見ず、公開された入口
// （createBridgeClient・createInstruments）だけを使う。
// 表の言葉は「ゲーム内アクション」「ゲーム内オブジェクト」「対戦相手の NPC」に統一する。
//
// 対応する SR: SR-016、SR-019、SR-020、SR-022、SR-023、SR-024。

import { describe, it, expect, beforeEach } from "vitest";
import fc from "fast-check";
import { createBridgeClient } from "../logic/events";
import type { Notification } from "../logic/events";
import type { FaultKind } from "../logic/types";
import { createInstruments } from "../hud/instruments";
import { AREA_A, area, contact, makeHarness, must, ntfCrew, ntfReady, ntfTactical, ntfTelemetry } from "../testing/bridge";
import { toAreaId } from "../logic/values";

type Json = Record<string, unknown>;

function plain(n: Notification): Json {
  return JSON.parse(JSON.stringify(n)) as Json;
}

function mountHud(): void {
  document.body.innerHTML = `
    <div id="status"></div>
    <span id="mode-badge"></span>
    <span id="v-heading"></span><span id="t-heading"></span>
    <span id="v-depth"></span><span id="t-depth"></span>
    <span id="v-speed"></span><span id="t-speed"></span>
    <span id="v-pitch"></span>
    <div id="noise-fill"></div><div id="noise-meter"></div><span id="v-noise"></span>
    <div id="compass-tape"></div>
    <ol id="crew-log"></ol>`;
}

beforeEach(() => {
  document.body.innerHTML = "";
});

const MARKUP_PAYLOADS: readonly string[] = [
  "<img src=x onerror=window.__pwned=1>",
  "<script>window.__pwned=1</script>",
  "<svg onload=window.__pwned=1>",
  "<iframe srcdoc='<script>1</script>'></iframe>",
  "<a href=javascript:window.__pwned=1>x</a>",
  "&lt;b&gt;&amp;",
  "</li></ol><img src=x onerror=1>",
  "‮<b>反転</b>",
];

describe("SR-022: 通知の文字列は HTML として解釈されない", () => {
  // SR-022: 報告の本文にマークアップを入れても、無線ログに要素もイベント属性も増えず、本文は文字のまま残る
  it.each(MARKUP_PAYLOADS)("報告の本文 %j は文字として表示される", (payload) => {
    mountHud();
    const h = makeHarness();
    createInstruments(h.client);
    h.emit(ntfCrew("helm", "ack_heading", payload));
    const row = document.querySelector("#crew-log li");
    expect(row).not.toBeNull();
    expect(document.querySelectorAll("#crew-log img, #crew-log script, #crew-log iframe, #crew-log svg, #crew-log a, #crew-log b").length).toBe(0);
    expect(document.querySelector("[onerror], [onload], [srcdoc]")).toBeNull();
    expect(row?.querySelector(".text")?.textContent).toBe(payload);
    expect((globalThis as { __pwned?: unknown }).__pwned).toBeUndefined();
  });

  // SR-022: 状況欄に、未知の障害の種別（文字列）を渡されても、要素を作らず、決めた文言だけが出る
  it("状況欄は、想定外の種別に対してマークアップを出さない", () => {
    mountHud();
    const h = makeHarness();
    const instruments = createInstruments(h.client);
    instruments.showFault("<img src=x onerror=window.__pwned=1>" as unknown as FaultKind);
    expect(document.querySelectorAll("#status img, #status script").length).toBe(0);
    expect(document.querySelector("#status [onerror]")).toBeNull();
    expect((globalThis as { __pwned?: unknown }).__pwned).toBeUndefined();
  });

  // SR-022: 役職に未知の値や、オブジェクトの組み込みの名前を入れても、無線ログに載らない
  it.each(["__proto__", "constructor", "toString", "hasOwnProperty", "<b>", "admin", ""])("役職 %j の報告は捨てられる", (role) => {
    mountHud();
    const h = makeHarness();
    createInstruments(h.client);
    const base = plain(ntfCrew("helm", "ack_heading", "針路了解"));
    h.client.receive(JSON.stringify({ ...base, role }));
    expect(document.querySelectorAll("#crew-log li").length).toBe(0);
    expect(h.client.droppedCount("invalid_field")).toBe(1);
  });
});

describe("SR-022・SR-019: 受け口に不正な通知を渡しても、配信されず、例外も出ない", () => {
  function counting(): { client: ReturnType<typeof createBridgeClient>; seen: Notification[] } {
    const client = createBridgeClient();
    const seen: Notification[] = [];
    client.subscribeAll((n) => seen.push(n));
    return { client, seen };
  }

  // SR-022: JSON として読めないものは unreadable として数え、何も配らない
  it.each(["", "{", "undefined", "NaN", "{'type':'mode'}", "\u0000", "[1,2"])("読めない入力 %j", (raw) => {
    const { client, seen } = counting();
    expect(() => client.receive(raw)).not.toThrow();
    expect(seen).toEqual([]);
    expect(client.droppedCount("unreadable")).toBe(1);
  });

  // SR-022: type が無い・文字列でない・組み込みの名前（__proto__ など）のものは unknown_type として捨てる
  it.each([
    "null",
    "1",
    "[]",
    "{}",
    '{"type": 1}',
    '{"type": null}',
    '{"type": "__proto__"}',
    '{"type": "constructor"}',
    '{"type": "toString"}',
    '{"type": "hasOwnProperty"}',
    '{"type": "TELEMETRY"}',
    '{"type": ["mode"]}',
  ])("type が不正な入力 %s", (raw) => {
    const { client, seen } = counting();
    client.receive(raw);
    expect(seen).toEqual([]);
    expect(client.droppedCount("unknown_type")).toBe(1);
  });

  // SR-022: 値が範囲外・型違い・欠落の通知は invalid_field として捨てる（有限でない値・範囲外の値を表示へ通さない）
  it.each<[string, (base: Json) => Json]>([
    ["heading が 360", (b) => ({ ...b, heading: 360 })],
    ["heading が -1", (b) => ({ ...b, heading: -1 })],
    ["depth が負", (b) => ({ ...b, depth: -0.5 })],
    ["noise が 1 を超える", (b) => ({ ...b, noise: 1.0001 })],
    ["pitch が 12 を超える", (b) => ({ ...b, pitch: 13 })],
    ["speed が文字列", (b) => ({ ...b, speed: "12" })],
    ["speed が null", (b) => ({ ...b, speed: null })],
    ["position が欠落", (b) => ({ ...b, position: undefined })],
    ["position が文字列", (b) => ({ ...b, position: "0,0" })],
  ])("telemetry: %s", (_label, mutate) => {
    const { client, seen } = counting();
    client.receive(JSON.stringify(mutate(plain(ntfTelemetry()))));
    expect(seen).toEqual([]);
    expect(client.droppedCount("invalid_field")).toBe(1);
  });

  // SR-022: 長さの上限（本文 120 文字、海域の名称 40 文字、目的 120 文字）を超える文字列、空の文字列は捨てる
  it("報告の本文の長さの上限（121 文字・空・巨大）", () => {
    const { client, seen } = counting();
    const base = plain(ntfCrew("helm", "ack_heading", "針路了解"));
    for (const text of ["あ".repeat(121), "", "x".repeat(5_000_000)]) {
      client.receive(JSON.stringify({ ...base, text }));
    }
    expect(seen).toEqual([]);
    expect(client.droppedCount("invalid_field")).toBe(3);
  });

  // SR-022: 海域の ID・名称・目的の不正（パス、大文字、長すぎる、数値）は ready ごと捨てる
  it.each([
    ["ID にパス", { id: "../x" }],
    ["ID に大文字", { id: "AREA" }],
    ["ID が 33 文字", { id: "a".repeat(33) }],
    ["ID が数値", { id: 1 }],
    ["名称が 41 文字", { name: "あ".repeat(41) }],
    ["目的が 121 文字", { objective: "あ".repeat(121) }],
  ])("ready の海域: %s", (_label, patch) => {
    const { client, seen } = counting();
    const base = plain(ntfReady([area(AREA_A)]));
    const areas = base.areas as Json[];
    client.receive(JSON.stringify({ ...base, areas: [{ ...areas[0], ...patch }] }));
    expect(seen).toEqual([]);
    expect(client.getDefinitions()).toBeNull();
  });

  // SR-022: 2 回目以降の ready は、海域の定義を書き換えられない（定義の乗っ取りを防ぐ）
  it("2 回目の ready は無視され、定義は最初のまま", () => {
    const { client } = counting();
    client.receive(JSON.stringify(ntfReady([area(AREA_A)])));
    const evil = must(toAreaId("evil"));
    client.receive(JSON.stringify(ntfReady([area(evil, "偽の海域")])));
    expect(client.getDefinitions()?.areas.map((a) => a.id)).toEqual([AREA_A]);
  });

  // SR-022: __proto__ や constructor を使ったプロトタイプ汚染の試みは、オブジェクトの既定を変えない
  it("プロトタイプ汚染を試みる通知は、既定のオブジェクトを変えない", () => {
    const { client } = counting();
    client.receive('{"type":"mode","mode":"silent","__proto__":{"polluted":"yes"}}');
    client.receive('{"type":"mode","mode":"silent","constructor":{"prototype":{"polluted":"yes"}}}');
    client.receive('{"__proto__":{"polluted":"yes"},"type":"situation","level":"calm"}');
    expect(({} as Json).polluted).toBeUndefined();
    expect(Object.prototype.hasOwnProperty.call(Object.prototype, "polluted")).toBe(false);
  });

  // SR-019: 任意の文字列を渡しても、受け口は例外を投げない（ゲーム全体を止めない）
  it("任意の文字列・任意の JSON を渡しても例外を投げない", () => {
    const client = createBridgeClient();
    fc.assert(
      fc.property(fc.oneof(fc.string(), fc.json(), fc.jsonValue().map((v) => JSON.stringify(v))), (raw) => {
        client.receive(raw);
        return true;
      }),
      { numRuns: 300 },
    );
  });

  // SR-019: 購読者が例外を投げても、受け口も後続の購読者も止まらない
  it("購読者の例外は後続の購読者を止めない", () => {
    const client = createBridgeClient();
    let reached = 0;
    client.subscribe("mode", () => {
      throw new Error("悪意のある購読者");
    });
    client.subscribe("mode", () => {
      reached += 1;
    });
    expect(() => client.receive('{"type":"mode","mode":"silent"}')).not.toThrow();
    expect(reached).toBe(1);
  });
});

describe("SR-023: 探知していない対戦相手の NPC の情報が、通知の形から増えない", () => {
  // SR-023: 戦術表示の通知に、規則の外の項目（隠れた NPC の一覧、真の位置）が付いていても、購読者へ届く値には残らない
  it("tactical の余分な項目は、購読者に届かない（届かないか、取り除かれる）", () => {
    const client = createBridgeClient();
    const seen: Json[] = [];
    client.subscribe("tactical", (n) => seen.push(n as unknown as Json));
    const base = plain(ntfTactical([contact(1)]));
    const contacts = base.contacts as Json[];
    const smuggled: Json = {
      ...base,
      hiddenContacts: [{ id: 99, eastM: 100, northM: 200 }],
      allVessels: [{ id: 5, trueEastM: 1, trueNorthM: 2 }],
      contacts: [{ ...contacts[0], trueEastM: 1234, trueNorthM: 5678, vesselId: 42 }],
    };
    client.receive(JSON.stringify(smuggled));
    for (const delivered of seen) {
      expect(Object.keys(delivered).sort()).toEqual(["contacts", "decoyStock", "torpedoStock", "type"]);
      for (const c of delivered.contacts as Json[]) {
        expect(Object.keys(c).sort()).toEqual(["bearing", "classification", "designated", "estimate", "id"]);
      }
    }
  });

  // SR-023: 目標の ID が整数でない・0 以下・巨大なものは捨てる（内部の番号や ID の総当たりの形にならない）
  it.each([0, -1, 1.5, "1", null])("目標の ID %j の通知は捨てられる", (id) => {
    const client = createBridgeClient();
    const seen: Notification[] = [];
    client.subscribeAll((n) => seen.push(n));
    const base = plain(ntfTactical([contact(1)]));
    const contacts = base.contacts as Json[];
    client.receive(JSON.stringify({ ...base, contacts: [{ ...contacts[0], id }] }));
    expect(seen).toEqual([]);
  });
});

describe("SR-020: 表示の件数の上限", () => {
  // SR-020: 大量の報告を受けても、無線ログは直近 50 件を超えない
  it("無線ログは 50 件までで、古いものから消える", () => {
    mountHud();
    const h = makeHarness();
    createInstruments(h.client);
    for (let i = 0; i < 2000; i += 1) h.emit(ntfCrew("sonar", "contact_new", `報告 ${i}`, i));
    const rows = document.querySelectorAll("#crew-log li");
    expect(rows.length).toBe(50);
    expect(rows[rows.length - 1]?.textContent).toContain("報告 1999");
  });
});

describe("SR-024: 失敗の詳細を画面に出さない", () => {
  const FAULTS: readonly FaultKind[] = ["core_load_failed", "engine_start_failed", "audio_start_failed", "bgm_fallback"];

  // SR-024: 状況欄に出るのは決めた文言だけで、URL・パス・例外の名前・スタックを含まない
  it.each(FAULTS)("%s の文言は URL・パス・スタックを含まない", (kind) => {
    mountHud();
    const h = makeHarness();
    createInstruments(h.client).showFault(kind);
    const shown = document.getElementById("status")?.textContent ?? "";
    expect(shown.length).toBeGreaterThan(0);
    expect(shown).not.toMatch(/https?:|\/[A-Za-z0-9_.-]+\/|\\|\bat\s+\S+:\d+|Error|Exception|\.ts\b|\.js\b|\.wasm\b|Mozilla|Chrome|Firefox/);
  });

  // SR-024: 状況欄の行数は上限（4 行）を超えない（繰り返し失敗を送りつけても画面を埋められない）
  it("障害の表示を繰り返しても 4 行を超えない", () => {
    mountHud();
    const h = makeHarness();
    const instruments = createInstruments(h.client);
    for (let i = 0; i < 200; i += 1) instruments.showFault(FAULTS[i % FAULTS.length] as FaultKind);
    expect(document.querySelectorAll("#status > *").length).toBeLessThanOrEqual(4);
  });
});

describe("SR-016・SR-022: 下令の送り口", () => {
  // SR-016: NaN・無限大は JSON で null になり、コアが数値でないものとして拒否できる形で送られる（例外にしない）
  it.each([Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])("heading に %s を入れても null で送られる", (value) => {
    const h = makeHarness();
    expect(h.client.send({ kind: "heading", value })).toEqual({ status: "sent" });
    expect(h.sent).toEqual([{ kind: "heading", value: null }]);
  });

  // SR-022: 受け口（コア側の送り先）は最初の 1 回だけ登録でき、後から別の送り先に差し替えられない
  it("attachCore は 2 回目以降を無視する（下令の横取りを防ぐ）", () => {
    const client = createBridgeClient();
    const first: string[] = [];
    const hijack: string[] = [];
    client.attachCore((json) => first.push(json));
    client.attachCore((json) => hijack.push(json));
    client.send({ kind: "ping" });
    expect(first.length).toBe(1);
    expect(hijack).toEqual([]);
  });

  // SR-019: 送り先が例外を投げても、送る側は例外を出さず、コアの停止として扱う
  it("送り先の例外は握りつぶされず、停止の状態になる", () => {
    const client = createBridgeClient();
    client.attachCore(() => {
      throw new Error("core panic");
    });
    const statuses: string[] = [];
    client.coreStatus((s) => statuses.push(s));
    expect(() => client.send({ kind: "ping" })).not.toThrow();
    expect(statuses.at(-1)).toBe("stopped");
    expect(client.send({ kind: "ping" }).status).toBe("failed");
  });
});
