// @vitest-environment jsdom
// C-23 計器と無線ログ（web-hud）のテスト。計器・航行モード・無線ログ・状況欄（障害の表示）。
// 出典: docs/detailed-design/web-hud.md 2.2（NTF-02・03・04・07）、2.3（障害の表示）、3.3（表示の規則）、WH-03・WH-04・WH-05・WH-07。
// 関連 AC: AC-030（計器）、AC-031・AC-032（無線ログ）、AC-002・AC-003・AC-008（障害の表示）、AC-024（モード）。
//
// 実装が足す公開物（このテストが仕様）:
//   web/hud/instruments.ts: createInstruments(subscriber): { showFault(kind: FaultKind): void }
//   FaultKind は web/logic/types.ts（置き場所は設計の未決。web-shell 3.2・web-hud 2.3）。値は 4 つ:
//     "core_load_failed" | "engine_start_failed" | "audio_start_failed" | "bgm_fallback"
// 計器の書式は web/logic/format.ts（format.test.ts）。ここでは、通知が表示に届くことを確かめる。

import { describe, it, expect, beforeEach } from "vitest";
import fc from "fast-check";
import { createInstruments } from "./instruments";
import type { FaultKind } from "../logic/types";
import { fakeSubscriber, makeHarness, ntfCrew, ntfMissionState, ntfMode, ntfTelemetry } from "../testing/bridge";
import type { Harness } from "../testing/bridge";
import type { CrewRole, MissionTrigger } from "../logic/events";

function el<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (e === null) throw new Error(`要素 ${id} が無い`);
  return e as T;
}
const text = (id: string): string => el(id).textContent ?? "";
const rows = (): NodeListOf<Element> => document.querySelectorAll("#crew-log li");

function mount(): void {
  // role・aria-live は付けずに用意する（これらは C-23 が付ける。web-hud 3.3 読み上げ）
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

function setup(): { h: Harness; instruments: ReturnType<typeof createInstruments> } {
  mount();
  const h = makeHarness();
  const instruments = createInstruments(h.client);
  return { h, instruments };
}

beforeEach(() => {
  document.body.innerHTML = "";
});

describe("計器（NTF-02。AC-030）", () => {
  it("AC-030 NTF-02 を受けると、針路・深度・速力・トリム・各目標値・雑音が表示に入る", () => {
    const { h } = setup();
    h.emit(ntfTelemetry());
    expect(text("v-heading")).toBe("123°");
    expect(text("t-heading")).toBe("130°");
    expect(text("v-depth")).toBe("87 m");
    expect(text("t-depth")).toBe("100 m");
    expect(text("v-speed")).toBe("12.3 kt");
    expect(text("t-speed")).toBe("15.0 kt");
    expect(text("v-pitch")).toBe("-3.2°");
    expect(text("v-noise")).toBe("0.42");
  });

  it("AC-030 NTF-02 を受けるたびに更新する", () => {
    const { h } = setup();
    h.emit(ntfTelemetry({ heading: 10 }));
    h.emit(ntfTelemetry({ heading: 20 }));
    expect(text("v-heading")).toBe("020°");
  });

  it.each([
    [0, "0%"],
    [0.42, "42%"],
    [1, "100%"],
  ])("放射雑音 %p は割合の帯の幅 %s と読み上げの値で表す", (noise, width) => {
    const { h } = setup();
    h.emit(ntfTelemetry({ noise }));
    expect(el("noise-fill").style.width).toBe(width);
    expect(el("noise-meter").getAttribute("aria-valuenow")).toBe(noise.toFixed(2));
  });

  it("WH-05 針路が 0 のときも「値あり」で表示する（0 を「無い」と扱わない）", () => {
    const { h } = setup();
    h.emit(ntfTelemetry({ heading: 0 }));
    expect(text("v-heading")).toBe("000°");
  });

  it("NTF-02 が届く前は、計器は空のまま（0 と書かない。RL-05）", () => {
    setup();
    expect(text("v-heading")).toBe("");
    expect(text("v-depth")).toBe("");
  });

  // web-hud 2.2: 想定外の値の項目だけ前の値を残す（C-20 を通らない値を直接渡す）
  it("想定外の項目（針路が NaN）は前の値のままにし、他の項目は更新する", () => {
    mount();
    const bus = fakeSubscriber();
    createInstruments(bus);
    bus.emit({ ...ntfTelemetry({ heading: 100, depth: 50 }) });
    bus.emit({ ...ntfTelemetry({ depth: 60 }), heading: Number.NaN });
    expect(text("v-heading")).toBe("100°");
    expect(text("v-depth")).toBe("60 m");
  });

  it("コンパステープは針路を中心に目盛りを出し、目標針路が幅の中にあれば目印を出す", () => {
    const { h } = setup();
    h.emit(ntfTelemetry({ heading: 123.4, targetHeading: 130 }));
    expect(document.querySelectorAll("#compass-tape .tick").length).toBeGreaterThan(0);
    expect(document.querySelectorAll("#compass-tape .tick.target")).toHaveLength(1);
  });

  it("目標針路が幅（90°）の外なら目印を出さない", () => {
    const { h } = setup();
    h.emit(ntfTelemetry({ heading: 0, targetHeading: 180 }));
    expect(document.querySelectorAll("#compass-tape .tick.target")).toHaveLength(0);
  });

  it("目標針路が幅の端（針路から 45°）の内側 44° では目印を出す", () => {
    const { h } = setup();
    h.emit(ntfTelemetry({ heading: 100, targetHeading: 144 }));
    expect(document.querySelectorAll("#compass-tape .tick.target")).toHaveLength(1);
  });
});

describe("航行モード（NTF-03。AC-024）", () => {
  it.each([
    ["normal", "通常航行"],
    ["silent", "静粛航行"],
  ] as const)("NTF-03 の mode=%s で表示は「%s」", (mode, label) => {
    const { h } = setup();
    h.emit(ntfMode(mode));
    expect(text("mode-badge")).toBe(label);
  });

  it("静粛航行のとき、モード表示の見た目が変わる（silent クラス）", () => {
    const { h } = setup();
    h.emit(ntfMode("silent"));
    expect(el("mode-badge").classList.contains("silent")).toBe(true);
    h.emit(ntfMode("normal"));
    expect(el("mode-badge").classList.contains("silent")).toBe(false);
  });

  it("モードを速力や雑音から推し量らない（NTF-03 が無いまま低速・低雑音を受けても表示を変えない）", () => {
    const { h } = setup();
    h.emit(ntfMode("normal"));
    h.emit(ntfTelemetry({ speed: 0, noise: 0 }));
    expect(text("mode-badge")).toBe("通常航行");
  });

  // web-hud 2.2: 列挙に無い値は捨てる（C-20 が検証済みだが WH-07 のため）
  it("NTF-03 の列挙に無い値は表示を変えない", () => {
    mount();
    const bus = fakeSubscriber();
    createInstruments(bus);
    bus.emit({ type: "mode", mode: "silent" });
    bus.emit({ type: "mode", mode: "fast" });
    expect(text("mode-badge")).toBe("静粛航行");
  });
});

describe("無線ログ（NTF-04・NTF-07。AC-031・AC-032）", () => {
  it("AC-031 NTF-04 を受けると、任務の時計の時刻・役職・本文を末尾に追加する", () => {
    const { h } = setup();
    h.emit(ntfCrew("helm", "ack_heading", "面舵、針路 130 ヨーソロー", 95.4));
    const last = document.querySelector("#crew-log li:last-child");
    expect(last?.textContent).toContain("00:01:35");
    expect(last?.textContent).toContain("操舵");
    expect(last?.textContent).toContain("面舵、針路 130 ヨーソロー");
  });

  it.each<readonly [CrewRole, string]>([
    ["helm", "操舵"],
    ["sonar", "ソナー"],
    ["weapons", "水雷"],
    ["xo", "副長"],
  ])("AC-031 役職 %s は「%s」と表示する", (role, label) => {
    const { h } = setup();
    h.emit(ntfCrew(role, "ack_speed", "了解", 0));
    expect(rows()[0]?.textContent).toContain(label);
  });

  it("U-CM-03 時刻は端末の時刻ではなく通知の elapsedSeconds で決まる（同じ値は同じ表示）", () => {
    const { h } = setup();
    h.emit(ntfCrew("xo", "ack_speed", "一", 5));
    h.emit(ntfCrew("xo", "ack_speed", "二", 5));
    const times = [...rows()].map((r) => r.querySelector(".time")?.textContent);
    expect(times).toEqual(["00:00:05", "00:00:05"]);
  });

  // WH-04 / WH-03
  it("WH-04 本文に HTML が含まれても、要素として解釈せず文字列で出す", () => {
    const { h } = setup();
    h.emit(ntfCrew("sonar", "contact_new", "<img src=x onerror=alert(1)>", 0));
    expect(document.querySelector("#crew-log img")).toBeNull();
    expect(text("crew-log")).toContain("<img");
  });

  it("WH-03 本文を作らず、受け取った本文だけを表示する（種類が同じでも本文が違えばそのまま出る）", () => {
    const { h } = setup();
    h.emit(ntfCrew("helm", "ack_speed", "A", 0));
    h.emit(ntfCrew("helm", "ack_speed", "B", 1));
    expect([...rows()].map((r) => r.textContent).join("|")).toMatch(/A.*\|.*B/);
  });

  // bridge.md 3.4「調整報告の種類の一覧」: 5 種とも無線ログにも出す（欄の近くへの写しは C-22 の担当）。型に 3 種がまだ無いので JSON で渡す
  it.each([
    ["heading_adjusted", "helm", "操舵", "面舵、針路 010 ヨーソロー。範囲外のため折り返しました"],
    ["depth_adjusted", "helm", "操舵", "範囲外のため、深度 600 に調整して受け付けました"],
    ["speed_adjusted", "helm", "操舵", "範囲外のため、速力 30 ノットに調整して受け付けました"],
    ["depth_limited", "helm", "操舵", "深度 500 には達せません。深度 120 に留めます"],
    ["speed_capped", "xo", "副長", "静粛航行中のため、速力は 5 ノットに制限します"],
  ])("AC-017 AC-031 調整報告 %s は、時刻・役職「%s」・本文のまま無線ログに追加する", (kind, role, label, body) => {
    const { h } = setup();
    h.client.receive(JSON.stringify({ type: "crew", role, kind, text: body, elapsedSeconds: 65 }));
    expect(rows()).toHaveLength(1);
    expect(rows()[0]?.textContent).toContain("00:01:05");
    expect(rows()[0]?.textContent).toContain(label);
    expect(rows()[0]?.textContent).toContain(body);
  });

  it("AC-017 *_adjusted のあとに depth_limited が続くとき、無線ログにも 2 行が届いた順に並ぶ（置き換えない）", () => {
    const { h } = setup();
    h.client.receive(JSON.stringify({ type: "crew", role: "helm", kind: "depth_adjusted", text: "調整一", elapsedSeconds: 1 }));
    h.client.receive(JSON.stringify({ type: "crew", role: "helm", kind: "depth_limited", text: "留め二", elapsedSeconds: 1 }));
    expect([...rows()].map((r) => r.textContent)).toEqual([expect.stringContaining("調整一"), expect.stringContaining("留め二")]);
  });

  it("役職が列挙に無いときは追加しない（WH-07）", () => {
    mount();
    const bus = fakeSubscriber();
    createInstruments(bus);
    bus.emit({ type: "crew", role: "captain", kind: "ack_heading", text: "x", elapsedSeconds: 0 });
    expect(rows()).toHaveLength(0);
  });

  it("AC-032 51 件目を追加すると、表示は 50 件のまま最も古い行が消える", () => {
    const { h } = setup();
    for (let i = 0; i < 51; i++) h.emit(ntfCrew("helm", "ack_speed", `行${i}`, i));
    expect(rows()).toHaveLength(50);
    expect(rows()[0]?.textContent).toContain("行1");
    expect(rows()[49]?.textContent).toContain("行50");
  });

  it("AC-032 50 件ちょうどは全部残る（境界値）", () => {
    const { h } = setup();
    for (let i = 0; i < 50; i++) h.emit(ntfCrew("helm", "ack_speed", `行${i}`, i));
    expect(rows()).toHaveLength(50);
    expect(rows()[0]?.textContent).toContain("行0");
  });

  // U-CM-02: 出撃・再挑戦で消す。それ以外の契機では消さない
  it.each<readonly [MissionTrigger, number]>([
    ["sortie", 0],
    ["retry", 0],
    ["pause_requested", 1],
    ["pause_tab_hidden", 1],
    ["resume", 1],
    ["achieved", 1],
    ["ship_lost", 1],
    ["return_to_selection", 1],
  ])("U-CM-02 契機 %s の NTF-07 のあと、無線ログに残る件数は %p 件", (trigger, remain) => {
    const { h } = setup();
    h.emit(ntfCrew("helm", "ack_speed", "a", 0));
    h.emit(ntfMissionState("in_progress", trigger));
    expect(rows()).toHaveLength(remain);
  });

  it("出撃で消したあとに届いた報告は、新しい任務の最初の行になる", () => {
    const { h } = setup();
    h.emit(ntfCrew("helm", "ack_speed", "前", 0));
    h.emit(ntfMissionState("in_progress", "sortie"));
    h.emit(ntfCrew("helm", "ack_speed", "後", 0));
    expect(rows()).toHaveLength(1);
    expect(rows()[0]?.textContent).toContain("後");
  });

  it("読み上げの属性（role=log、aria-live=polite）を C-23 が付ける", () => {
    setup();
    expect(el("crew-log").getAttribute("role")).toBe("log");
    expect(el("crew-log").getAttribute("aria-live")).toBe("polite");
  });

  // 値域: 件数 0〜120、行の本文は任意の文字列（1〜120 文字）
  it("プロパティ: 任意の件数の報告のあと、表示は直近 min(件数, 50) 件で、HTML 要素は増えない", () => {
    fc.assert(
      fc.property(fc.array(fc.string({ minLength: 1, maxLength: 20 }), { maxLength: 120 }), (bodies) => {
        const { h } = setup();
        bodies.forEach((b, i) => h.emit(ntfCrew("xo", "ack_speed", b, i)));
        expect(rows()).toHaveLength(Math.min(bodies.length, 50));
        expect(document.querySelectorAll("#crew-log li > :not(span)").length).toBe(0);
      }),
      { numRuns: 30 },
    );
  });
});

describe("状況欄（障害の表示。web-hud 2.3、AC-002・AC-003・AC-008）", () => {
  it.each<readonly [FaultKind, string]>([
    ["core_load_failed", "エンジンを読み込めませんでした"],
    ["engine_start_failed", "エンジンの起動に失敗しました"],
    ["audio_start_failed", "オーディオを開始できません"],
  ])("障害 %s の状況欄の文言は「%s」", (kind, message) => {
    const { instruments } = setup();
    instruments.showFault(kind);
    expect(text("status")).toContain(message);
  });

  it("bgm_fallback は、代替の BGM を鳴らしている旨を 1 行で出す（文言は案。BGM を含む）", () => {
    const { instruments } = setup();
    instruments.showFault("bgm_fallback");
    expect(document.querySelectorAll("#status > *")).toHaveLength(1);
    expect(text("status")).toContain("BGM");
  });

  it("PC-07 例外の文言や開発者向けの手順（npm run build:wasm）は出さない", () => {
    const { instruments } = setup();
    instruments.showFault("core_load_failed");
    expect(text("status")).not.toMatch(/npm|build:wasm|wasm 未ビルド/);
  });

  it("同じ種別の障害は 1 行にまとめる", () => {
    const { instruments } = setup();
    instruments.showFault("audio_start_failed");
    instruments.showFault("audio_start_failed");
    expect(document.querySelectorAll("#status > *")).toHaveLength(1);
  });

  it("複数の障害は、起きた順に並べる（最大 4 行）", () => {
    const { instruments } = setup();
    instruments.showFault("audio_start_failed");
    instruments.showFault("core_load_failed");
    instruments.showFault("bgm_fallback");
    instruments.showFault("engine_start_failed");
    const lines = [...document.querySelectorAll("#status > *")].map((n) => n.textContent ?? "");
    expect(lines).toHaveLength(4);
    expect(lines[0]).toContain("オーディオ");
    expect(lines[1]).toContain("読み込めません");
    expect(lines[2]).toContain("BGM");
    expect(lines[3]).toContain("起動に失敗");
  });

  it("列挙に無い種別は、状況欄に何も出さず例外も投げない（WH-07）", () => {
    const { instruments } = setup();
    expect(() => instruments.showFault("something_else" as FaultKind)).not.toThrow();
    expect(text("status")).toBe("");
  });

  it("TOBE-18 障害の表示は、任務の出撃・再挑戦でも消さない（ページを開き直すまで残す）", () => {
    const { h, instruments } = setup();
    instruments.showFault("core_load_failed");
    h.emit(ntfMissionState("in_progress", "sortie"));
    expect(text("status")).toContain("エンジンを読み込めませんでした");
  });

  it("WH-07 状況欄の要素が無くても、生成も showFault も例外を投げない", () => {
    document.body.innerHTML = "";
    const h = makeHarness();
    expect(() => {
      const i = createInstruments(h.client);
      i.showFault("core_load_failed");
    }).not.toThrow();
  });

  it("WH-07 計器の要素が一部無くても、通知を受けて例外を投げない", () => {
    mount();
    el("v-depth").remove();
    const h = makeHarness();
    createInstruments(h.client);
    expect(() => h.emit(ntfTelemetry())).not.toThrow();
    expect(text("v-heading")).toBe("123°");
  });
});

describe("WH-06 保存しない", () => {
  it("localStorage・sessionStorage・Cookie に何も書かない", () => {
    const { h, instruments } = setup();
    h.emit(ntfTelemetry());
    h.emit(ntfCrew("helm", "ack_speed", "x", 0));
    instruments.showFault("audio_start_failed");
    expect(window.localStorage.length).toBe(0);
    expect(window.sessionStorage.length).toBe(0);
    expect(document.cookie).toBe("");
  });
});
