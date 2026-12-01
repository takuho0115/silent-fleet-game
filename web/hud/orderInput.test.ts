// @vitest-environment jsdom
// C-22 下令の入力（web-hud）のテスト。DOM の下令欄・ボタン・キーを下令（CMD）にして送る。
// 出典: docs/detailed-design/web-hud.md 2.1（送る下令）、2.1.1（下令欄の送り方）、2.1.2（キー）、2.2（NTF-01・NTF-03・NTF-07）、3.2、3.6。
// 関連 AC: AC-011・AC-015・AC-018（FR-004）、AC-024・AC-026（FR-006）、AC-083（操作の説明の元データ）、AC-092・AC-094・AC-095。
//
// 入力は本物の C-20（web/testing/bridge.ts の makeHarness）に型どおりの通知を流して作る。送信は受け口に届いた JSON を見る。
// 実装が足す公開物（このテストが仕様）:
//   web/hud/orderInput.ts: createOrderInput(subscriber, sender): { shortcutList(): readonly ShortcutRow[] }
//     subscriber / sender には C-20 のクライアントを渡せる（web-shell 2.3.2 の Subscriber・OrderSender）。
//     キーの購読は document に、生成の中で張る。ボタン・下令欄は要素の ID（web-hud 3.6）で結ぶ。
//   ShortcutRow は少なくとも { code: string（KeyboardEvent.code）, label: string（表示するキー名）, kind: Command["kind"] } を持つ。

import { describe, it, expect, beforeEach } from "vitest";
import fc from "fast-check";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createOrderInput } from "./orderInput";
import { makeHarness, ntfMissionState, ntfMode, ntfReady } from "../testing/bridge";
import type { Harness } from "../testing/bridge";
import type { Command } from "../logic/commands";

function el<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (e === null) throw new Error(`要素 ${id} が無い`);
  return e as T;
}

interface Setup {
  readonly h: Harness;
  readonly input: ReturnType<typeof createOrderInput>;
}

// web-shell 2.3.6 / web-hud 3.6: range-*・order-error・order-note は HTML に最初から置き、C-22 は中身だけを入れ替える（WCAG 4.1.3）。
// ボタンの見えるラベルとキーの表示は、index.html と同じ形（ラベルの文字 + .key-hint）で置く。
const ORDERS_HTML = `
    <form id="orders">
      <label>針路 <input id="in-heading" type="text" inputmode="decimal" maxlength="16" /></label><small id="range-heading"></small>
      <label>深度 <input id="in-depth" type="text" inputmode="decimal" maxlength="16" /></label><small id="range-depth"></small>
      <label>速力 <input id="in-speed" type="text" inputmode="decimal" maxlength="16" /></label><small id="range-speed"></small>
      <div id="order-error" role="alert"></div>
      <div id="order-note" role="status"></div>
      <div class="buttons">
        <button id="btn-silent" type="button" aria-pressed="false">静粛航行<span class="key-hint">C</span></button>
        <button id="btn-ping" type="button">ピン<span class="key-hint">Space</span></button>
        <button id="btn-torpedo" type="button">魚雷<span class="key-hint">T</span></button>
        <button id="btn-decoy" type="button">デコイ<span class="key-hint">V</span></button>
        <button id="btn-uqc" type="button">UQC 放送<span class="key-hint">U</span></button>
      </div>
    </form>`;

function setup(opts: { inProgress?: boolean } = {}): Setup {
  document.body.innerHTML = ORDERS_HTML;
  const h = makeHarness();
  const input = createOrderInput(h.client, h.client);
  if (opts.inProgress ?? true) h.emit(ntfMissionState("in_progress", "sortie"));
  return { h, input };
}

function submit(): Event {
  const ev = new Event("submit", { bubbles: true, cancelable: true });
  el("orders").dispatchEvent(ev);
  return ev;
}

function setFields(heading: string, depth: string, speed: string): void {
  el<HTMLInputElement>("in-heading").value = heading;
  el<HTMLInputElement>("in-depth").value = depth;
  el<HTMLInputElement>("in-speed").value = speed;
}

function keydown(code: string, opts: { focus?: "body" | "input" | "button"; ctrl?: boolean; alt?: boolean; meta?: boolean; repeat?: boolean } = {}): KeyboardEvent {
  const focus = opts.focus ?? "body";
  (document.activeElement as HTMLElement | null)?.blur();
  let target: HTMLElement = document.body;
  if (focus === "input") target = el("in-heading");
  if (focus === "button") target = el("btn-ping");
  if (focus !== "body") target.focus();
  const ev = new KeyboardEvent("keydown", {
    code,
    ctrlKey: opts.ctrl ?? false,
    altKey: opts.alt ?? false,
    metaKey: opts.meta ?? false,
    repeat: opts.repeat ?? false,
    bubbles: true,
    cancelable: true,
  });
  target.dispatchEvent(ev);
  return ev;
}

beforeEach(() => {
  document.body.innerHTML = "";
});

describe("下令欄の送り方（2.1.1）: 3 項目の組み合わせ（All-Pairs）", () => {
  // 状態: B = 空欄、N = 数値、X = 数値でない。3 値 × 3 項目。9 行で全ペア（9 組 × 3 項目の対）を覆う。
  type S = "B" | "N" | "X";
  const rows: ReadonlyArray<{ h: S; d: S; s: S }> = [
    { h: "B", d: "B", s: "B" },
    { h: "N", d: "N", s: "N" },
    { h: "X", d: "X", s: "X" },
    { h: "N", d: "B", s: "X" },
    { h: "X", d: "N", s: "B" },
    { h: "B", d: "X", s: "N" },
    { h: "N", d: "X", s: "B" },
    { h: "B", d: "N", s: "X" },
    { h: "X", d: "B", s: "N" },
  ];

  it("この表は 3 項目の組（項目 2 つ × 状態 3 値 × 3 値）のすべてを覆っている", () => {
    const keys = ["h", "d", "s"] as const;
    for (let a = 0; a < 3; a++) {
      for (let b = a + 1; b < 3; b++) {
        for (const x of ["B", "N", "X"] as const) {
          for (const y of ["B", "N", "X"] as const) {
            const ka = keys[a];
            const kb = keys[b];
            if (ka === undefined || kb === undefined) throw new Error("添字");
            expect(rows.some((r) => r[ka] === x && r[kb] === y), `${ka}=${x} ${kb}=${y}`).toBe(true);
          }
        }
      }
    }
  });

  const toText = (c: S, numeric: string): string => (c === "N" ? numeric : c === "B" ? "" : "abc");

  it.each(rows)("AC-018 針路=$h 深度=$d 速力=$s", ({ h, d, s }) => {
    const { h: bridge } = setup();
    setFields(toText(h, "130"), toText(d, "100"), toText(s, "12"));
    submit();

    if (h === "B" && d === "B" && s === "B") {
      // 3 項目すべて空欄は CMD-16（all_blank）を 1 つだけ送り、ほかは送らない
      expect(bridge.sent).toHaveLength(1);
      expect(bridge.sent[0]).toMatchObject({ kind: "input_fault", fault: "all_blank" });
      return;
    }
    const states = { heading: h, depth: d, speed: s } as const;
    const items = ["heading", "depth", "speed"] as const;
    const numeric = items.filter((i) => states[i] === "N");
    const bad = items.filter((i) => states[i] === "X");
    const numericValues = { heading: 130, depth: 100, speed: 12 } as const;
    // 数値の項目は CMD-01〜03
    for (const item of numeric) expect(bridge.sent).toContainEqual({ kind: item, value: numericValues[item] });
    // 数値でない項目は CMD-16 を 1 つにまとめ、項目名を針路・深度・速力の順に持つ
    const faults = bridge.sent.filter((c) => c.kind === "input_fault");
    if (bad.length > 0) expect(faults).toEqual([{ kind: "input_fault", fault: "not_numeric", items: bad }]);
    else expect(faults).toEqual([]);
    // 空欄の項目は送らない・報告もしない
    expect(bridge.sent).toHaveLength(numeric.length + (bad.length > 0 ? 1 : 0));
  });

  it("2.1.1 規則 6: 数値になった項目は、送ったあとも入力欄を空にしない", () => {
    setup();
    setFields("130", "", "abc");
    submit();
    expect(el<HTMLInputElement>("in-heading").value).toBe("130");
  });

  it("全角の数字も NFKC で半角にして数値として送る（１３０ → 130）", () => {
    const { h } = setup();
    setFields("１３０", "", "");
    submit();
    expect(h.sent).toEqual([{ kind: "heading", value: 130 }]);
  });

  // RL-01: 範囲外の値も判定せずに送る
  it("RL-01 範囲外の針路 720 や深度 -5 もそのまま送る（丸めと拒否はコア）", () => {
    const { h } = setup();
    setFields("720", "-5", "");
    submit();
    expect(h.sent).toEqual([
      { kind: "heading", value: 720 },
      { kind: "depth", value: -5 },
    ]);
  });

  it("有限にならない文字列（1e999）は CMD-16（数値でない）で伝える", () => {
    const { h } = setup();
    setFields("1e999", "", "");
    submit();
    expect(h.sent).toEqual([{ kind: "input_fault", fault: "not_numeric", items: ["heading"] }]);
  });

  it("フォームの送信は既定の動作（ページの読み込み直し）を止める", () => {
    setup();
    setFields("130", "", "");
    expect(submit().defaultPrevented).toBe(true);
  });

  it("WH-03 入力の不備を無線ログへ書かず、CMD-16 だけで伝える（本文を作らない）", () => {
    const { h } = setup();
    setFields("abc", "", "");
    submit();
    expect(h.sent.every((c) => c.kind === "input_fault")).toBe(true);
    expect(document.getElementById("crew-log")).toBeNull();
  });
});

describe("入力欄の属性（2.1.1、3.2、WH-02）", () => {
  it("入力欄は type=text、inputmode=decimal（type=number にしない）", () => {
    setup();
    for (const id of ["in-heading", "in-depth", "in-speed"]) {
      expect(el<HTMLInputElement>(id).type).toBe("text");
      expect(el<HTMLInputElement>(id).getAttribute("inputmode")).toBe("decimal");
    }
  });

  it("AC-011 NTF-01 が届く前は min・max を付けず、届いた後は NTF-01 の範囲を付ける", () => {
    const { h } = setup();
    for (const id of ["in-heading", "in-depth", "in-speed"]) {
      expect(el(id).hasAttribute("min")).toBe(false);
      expect(el(id).hasAttribute("max")).toBe(false);
    }
    h.emit(ntfReady());
    expect(el("in-heading").getAttribute("min")).toBe("0");
    expect(el("in-heading").getAttribute("max")).toBe("360");
    expect(el("in-depth").getAttribute("max")).toBe("600");
    expect(el("in-speed").getAttribute("min")).toBe("-5");
    expect(el("in-speed").getAttribute("max")).toBe("30");
  });

  it("RL-04 範囲の数値をブラウザ側に書かない: 範囲外の値も min・max を超えたまま送れる", () => {
    const { h } = setup();
    h.emit(ntfReady());
    setFields("361", "", "");
    submit();
    expect(h.sent).toEqual([{ kind: "heading", value: 361 }]);
  });
});

describe("キーの下令（AC-015、2.1.2）: 4 パラメータの All-Pairs", () => {
  type KeyKind = "step" | "once" | "none";
  type Focus = "body" | "input" | "button";
  type Mod = "none" | "ctrl" | "alt" | "meta";
  // キーの種類: step = A（針路を減らす。増減）、once = Space（単発）、none = 割り当てなし（KeyX）
  const rows: ReadonlyArray<readonly [KeyKind, Focus, Mod, boolean]> = [
    ["step", "body", "none", false],
    ["step", "input", "ctrl", true],
    ["step", "button", "alt", false],
    ["step", "body", "meta", true],
    ["once", "body", "none", false],
    ["once", "input", "none", true],
    ["once", "button", "none", false],
    ["once", "body", "ctrl", true],
    ["once", "input", "alt", false],
    ["none", "body", "alt", true],
    ["none", "input", "meta", false],
    ["none", "button", "ctrl", true],
    ["step", "button", "meta", false],
    ["once", "body", "meta", false],
    ["none", "body", "none", true],
    ["step", "body", "ctrl", false],
    ["none", "input", "none", false],
  ];

  it("この表は 4 パラメータの全ペアを覆っている", () => {
    const kinds: KeyKind[] = ["step", "once", "none"];
    const focuses: Focus[] = ["body", "input", "button"];
    const mods: Mod[] = ["none", "ctrl", "alt", "meta"];
    const repeats = [false, true];
    const domains: ReadonlyArray<readonly unknown[]> = [kinds, focuses, mods, repeats];
    for (let a = 0; a < 4; a++) {
      for (let b = a + 1; b < 4; b++) {
        for (const x of domains[a] ?? []) {
          for (const y of domains[b] ?? []) {
            expect(rows.some((r) => r[a] === x && r[b] === y), `列${a}=${String(x)} 列${b}=${String(y)}`).toBe(true);
          }
        }
      }
    }
  });

  it.each(rows)("キー=%s フォーカス=%s 修飾=%s 押しっぱなし=%s", (kind, focus, mod, repeat) => {
    const { h } = setup();
    const code = kind === "step" ? "KeyA" : kind === "once" ? "Space" : "KeyX";
    keydown(code, { focus, ctrl: mod === "ctrl", alt: mod === "alt", meta: mod === "meta", repeat });

    const modifier = mod !== "none";
    const blocked = modifier || focus === "input" || (focus === "button" && kind === "once");
    if (kind === "none" || blocked) {
      expect(h.sent).toEqual([]); // Ctrl・Alt・Meta・入力欄・ボタン上の Space は下令にしない
      return;
    }
    if (kind === "step") {
      // 押しっぱなしは増減だけ繰り返す。1 回の keydown ごとに 1 件
      expect(h.sent).toEqual([{ kind: "adjust", item: "heading", direction: "decrease" }]);
    } else {
      // 単発の下令は押しっぱなしでは送らない
      expect(h.sent).toEqual(repeat ? [] : [{ kind: "ping" }]);
    }
  });

  // AC-015: 物理キー（code）で判定する。日本語入力中でも同じ
  it.each<readonly [string, Command]>([
    ["KeyA", { kind: "adjust", item: "heading", direction: "decrease" }],
    ["KeyD", { kind: "adjust", item: "heading", direction: "increase" }],
    ["KeyW", { kind: "adjust", item: "speed", direction: "increase" }],
    ["KeyS", { kind: "adjust", item: "speed", direction: "decrease" }],
    ["KeyQ", { kind: "adjust", item: "depth", direction: "decrease" }],
    ["KeyE", { kind: "adjust", item: "depth", direction: "increase" }],
    ["Space", { kind: "ping" }],
    ["KeyT", { kind: "fire_torpedo" }],
    ["KeyV", { kind: "deploy_decoy" }],
    ["KeyU", { kind: "start_broadcast" }],
  ])("AC-015 物理キー %s の下令", (code, expected) => {
    const { h } = setup();
    keydown(code);
    expect(h.sent).toEqual([expected]);
  });

  it.each(["KeyA", "KeyD", "KeyW", "KeyS", "KeyQ", "KeyE"])("増減のキー %s は押しっぱなしで繰り返し送る", (code) => {
    const { h } = setup();
    keydown(code, { repeat: true });
    keydown(code, { repeat: true });
    expect(h.sent).toHaveLength(2);
  });

  it.each(["Space", "KeyC", "KeyT", "KeyV", "KeyU"])("単発のキー %s は押しっぱなしでは送らない（魚雷を連射しない）", (code) => {
    const { h } = setup();
    keydown(code, { repeat: true });
    expect(h.sent).toEqual([]);
  });

  it.each([
    ["normal", true],
    ["silent", false],
  ] as const)("AC-024・AC-026 直前の航行モードが %s のとき、C キーは静粛航行の enabled=%s を送る", (mode, enabled) => {
    const { h } = setup();
    h.emit(ntfMode(mode));
    keydown("KeyC");
    expect(h.sent).toEqual([{ kind: "silent", enabled }]);
  });

  it("2.1.2 下令にした Space は、ブラウザの既定の動作（スクロール）を止める", () => {
    setup();
    expect(keydown("Space").defaultPrevented).toBe(true);
  });

  it("2.1.2 下令にしないキー（割り当てなし）は既定の動作を止めない", () => {
    setup();
    expect(keydown("KeyX").defaultPrevented).toBe(false);
  });

  it("2.1.2 ボタンにフォーカスがあるときの Enter は下令にしない（ボタン本来の動作と二重にしない）", () => {
    const { h } = setup();
    keydown("Enter", { focus: "button" });
    expect(h.sent).toEqual([]);
  });

  it("2.1.2 ボタンをマウスで押したあと、そのボタンからフォーカスが外れる", () => {
    setup();
    const btn = el<HTMLButtonElement>("btn-ping");
    btn.focus();
    btn.click();
    expect(document.activeElement).not.toBe(btn);
  });
});

describe("ボタン（AC-092・AC-094・AC-095、web-hud 3.6）", () => {
  it("AC-092・AC-094・AC-095 魚雷・デコイ・UQC のボタンが CMD-08・09・10 を送る", () => {
    const { h } = setup();
    el<HTMLButtonElement>("btn-torpedo").click();
    el<HTMLButtonElement>("btn-decoy").click();
    el<HTMLButtonElement>("btn-uqc").click();
    expect(h.sent).toEqual([{ kind: "fire_torpedo" }, { kind: "deploy_decoy" }, { kind: "start_broadcast" }]);
  });

  it("アクティブソナーのボタンが CMD-06 を送る", () => {
    const { h } = setup();
    el<HTMLButtonElement>("btn-ping").click();
    expect(h.sent).toEqual([{ kind: "ping" }]);
  });

  // WH-01: 目標が指定されているかを見て送るかを決めない（クルーの報告で理由を伝えるため）
  it("WH-01 魚雷の目標が無くても CMD-08 を送る（判定はコア）", () => {
    const { h } = setup();
    el<HTMLButtonElement>("btn-torpedo").click();
    expect(h.sent).toHaveLength(1);
  });

  it.each([
    ["normal", true],
    ["silent", false],
  ] as const)("AC-024・AC-026 直前のモード %s で静粛航行ボタンを押すと、enabled=%s を送る", (mode, enabled) => {
    const { h } = setup();
    h.emit(ntfMode(mode));
    el<HTMLButtonElement>("btn-silent").click();
    expect(h.sent).toEqual([{ kind: "silent", enabled }]);
  });

  it("静粛航行ボタンの押下状態は NTF-03 に従う（aria-pressed）", () => {
    const { h } = setup();
    h.emit(ntfMode("silent"));
    expect(el("btn-silent").getAttribute("aria-pressed")).toBe("true");
    h.emit(ntfMode("normal"));
    expect(el("btn-silent").getAttribute("aria-pressed")).toBe("false");
  });
});

describe("任務の状態で操作を使えるようにする（NTF-07。2.2、RL-01 の操作のしやすさだけ）", () => {
  const buttons = ["btn-silent", "btn-ping", "btn-torpedo", "btn-decoy", "btn-uqc"] as const;

  it.each([
    ["状態が届く前（任務なしと同じ）", null, false],
    ["任務なし（state が null）", "none", false],
    ["進行中", "in_progress", true],
    ["一時停止", "paused", false],
    ["終了", "ended", false],
  ] as const)("%s のとき、ボタンの使用可否は %s", (_label, state, enabled) => {
    const { h } = setup({ inProgress: false });
    if (state === "none") h.emit(ntfMissionState(null, "return_to_selection"));
    else if (state !== null) h.emit(ntfMissionState(state, "sortie"));
    for (const id of buttons) expect(el<HTMLButtonElement>(id).disabled, id).toBe(!enabled);
  });

  it.each(["paused", "ended"] as const)("%s のときはキーを下令にしない", (state) => {
    const { h } = setup({ inProgress: false });
    h.emit(ntfMissionState(state, "pause_requested"));
    keydown("Space");
    keydown("KeyA");
    expect(h.sent).toEqual([]);
  });

  it("任務が進行中でない間のキーは何も送らず、既定の動作も止めない", () => {
    setup({ inProgress: false });
    expect(keydown("Space").defaultPrevented).toBe(false);
  });

  it("進行中 → 一時停止 → 再開で、操作の可否が元に戻る", () => {
    const { h } = setup();
    h.emit(ntfMissionState("paused", "pause_requested", 10));
    expect(el<HTMLButtonElement>("btn-ping").disabled).toBe(true);
    h.emit(ntfMissionState("in_progress", "resume", 10));
    expect(el<HTMLButtonElement>("btn-ping").disabled).toBe(false);
  });
});

describe("要素が無いとき（WH-07）", () => {
  it("下令欄・ボタンの要素が無くても、生成も購読の通知も例外を投げない", () => {
    document.body.innerHTML = "";
    const h = makeHarness();
    expect(() => createOrderInput(h.client, h.client)).not.toThrow();
    expect(() => h.emit(ntfMissionState("in_progress", "sortie"))).not.toThrow();
    expect(() => h.emit(ntfMode("silent"))).not.toThrow();
    expect(() => h.emit(ntfReady())).not.toThrow();
  });

  it("一部のボタンだけ無いとき、そのボタンだけ働かず、ほかは動く", () => {
    setup();
    el("btn-torpedo").remove();
    const h = makeHarness();
    createOrderInput(h.client, h.client);
    h.emit(ntfMissionState("in_progress", "sortie"));
    el<HTMLButtonElement>("btn-ping").click();
    expect(h.sent).toEqual([{ kind: "ping" }]);
  });

  it("送信が失敗しても（コアが無い）例外を投げない（SE-12。C-20 が扱う）", () => {
    setup();
    const bare = makeHarness({ attachCore: "absent" });
    createOrderInput(bare.client, bare.client);
    bare.emit(ntfMissionState("in_progress", "sortie"));
    expect(() => el<HTMLButtonElement>("btn-ping").click()).not.toThrow();
  });
});

describe("shortcutList（AC-083 の元データ。C-21 が読む。2.1.2、3.2）", () => {
  it("同じ物理キーは 1 行だけで、増減の幅の数値を含まない（WH-02）", () => {
    const { input } = setup();
    const list = input.shortcutList();
    const codes = list.map((r) => r.code);
    expect(new Set(codes).size).toBe(codes.length);
    expect(JSON.stringify(list)).not.toMatch(/\d+\s*(°|m\b|kt)/);
  });

  it("2.1.2 の割り当て（A・D・W・S・Q・E・Space・C・T・V・U）の物理キーがすべて載る", () => {
    const { input } = setup();
    const codes = input.shortcutList().map((r) => r.code);
    for (const code of ["KeyA", "KeyD", "KeyW", "KeyS", "KeyQ", "KeyE", "Space", "KeyC", "KeyT", "KeyV", "KeyU"]) {
      expect(codes, code).toContain(code);
    }
  });

  it("表示するキー名は QWERTY の表記（Key 接頭辞を除く）で、下令の種類を持つ", () => {
    const { input } = setup();
    const list = input.shortcutList();
    expect(list.find((r) => r.code === "KeyT")).toMatchObject({ label: "T", kind: "fire_torpedo" });
    expect(list.find((r) => r.code === "KeyU")).toMatchObject({ label: "U", kind: "start_broadcast" });
    expect(list.find((r) => r.code === "KeyC")).toMatchObject({ kind: "silent" });
    expect(list.find((r) => r.code === "KeyA")).toMatchObject({ label: "A", kind: "adjust" });
  });

  it("実際に keydown で送る下令の種類と、一覧の下令の種類が一致する（割り当てが 2 か所にならない）", () => {
    const { h, input } = setup();
    for (const row of input.shortcutList()) {
      h.sent.length = 0;
      keydown(row.code);
      expect(h.sent.map((c) => c.kind), row.code).toEqual([row.kind]);
    }
  });
});

// ---- 以下は web-hud 2.1.3（範囲の常時表示・調整の知らせ・形式の不備）と 3.2（buttonLabel）の作り直し分 ----

const norm = (s: string | null | undefined): string => (s ?? "").replace(/\s+/g, "");
const textOf = (id: string): string => el(id).textContent ?? "";
const tokens = (id: string, attr: string): string[] => (el(id).getAttribute(attr) ?? "").split(/\s+/).filter((t) => t !== "");

// ReportKind の型に調整報告の 3 種がまだ無いので、通知は JSON の文字列で C-20 に流す。
function crewRaw(h: Harness, kind: string, body: string, role = "helm"): void {
  h.client.receive(JSON.stringify({ type: "crew", role, kind, text: body, elapsedSeconds: 1 }));
}

type Limits = Readonly<Record<"heading" | "depth" | "speed", readonly [number, number]>>;
function readyRaw(h: Harness, limits: Limits): void {
  const range = (k: keyof Limits): { min: number; max: number } => ({ min: limits[k][0], max: limits[k][1] });
  h.client.receive(
    JSON.stringify({
      type: "ready",
      protocolVersion: 2,
      limits: { heading: range("heading"), depth: range("depth"), speed: range("speed") },
      areas: [{ id: "area-a", name: "海域", objective: "目的", goal: { kind: "surfacing_point", center: { eastM: 0, northM: 0 }, radiusM: 100 } }],
    }),
  );
}

describe("範囲の常時表示（2.1.3 決定 1。WH-02、AC-011、WCAG 3.3.2・2.5.3）", () => {
  it("RL-05 NTF-01 が届く前は、range-* の中身は空（0〜0 などを出さない）", () => {
    setup();
    for (const id of ["range-heading", "range-depth", "range-speed"]) expect(textOf(id), id).toBe("");
  });

  it("AC-011 NTF-01 のあと、針路は「0°以上 360°未満」、深度は「0〜600 m」、速力は「-5〜30 kt」の形で出す", () => {
    const { h } = setup();
    h.emit(ntfReady());
    expect(norm(textOf("range-heading"))).toBe("0°以上360°未満");
    expect(norm(textOf("range-depth"))).toBe("0〜600m");
    expect(norm(textOf("range-speed"))).toBe("-5〜30kt");
  });

  it("2.1.3 針路の上限は含まないので、「〜」「359」「0〜360」とは書かない", () => {
    const { h } = setup();
    h.emit(ntfReady());
    const heading = norm(textOf("range-heading"));
    expect(heading).not.toContain("〜");
    expect(heading).not.toContain("359");
    expect(heading).toContain("以上");
    expect(heading).toContain("未満");
  });

  // WH-02・RL-04: 数値は NTF-01 のまま（360 を 359 に直すなどの計算をしない。ブラウザ側に範囲の値を書かない）
  it.each<readonly [string, Limits, string, string, string]>([
    ["針路の上限が 270", { heading: [0, 270], depth: [0, 600], speed: [-5, 30] }, "0°以上270°未満", "0〜600m", "-5〜30kt"],
    ["深度の上限が 700", { heading: [0, 360], depth: [0, 700], speed: [-5, 30] }, "0°以上360°未満", "0〜700m", "-5〜30kt"],
    ["速力が -8〜25", { heading: [0, 360], depth: [0, 600], speed: [-8, 25] }, "0°以上360°未満", "0〜600m", "-8〜25kt"],
  ])("WH-02 範囲の数値は NTF-01 の値をそのまま使う（%s）", (_label, limits, heading, depth, speed) => {
    const { h } = setup();
    readyRaw(h, limits);
    expect(norm(textOf("range-heading"))).toBe(heading);
    expect(norm(textOf("range-depth"))).toBe(depth);
    expect(norm(textOf("range-speed"))).toBe(speed);
  });

  it("WCAG 2.5.3 欄の名前は見えるラベル（針路・深度・速力）で付け、aria-label で上書きしない", () => {
    const { h } = setup();
    h.emit(ntfReady());
    const names = { "in-heading": "針路", "in-depth": "深度", "in-speed": "速力" } as const;
    for (const [id, name] of Object.entries(names)) {
      expect(el(id).hasAttribute("aria-label"), id).toBe(false);
      expect(el<HTMLInputElement>(id).labels?.[0]?.textContent, id).toContain(name);
    }
  });

  it("WCAG 3.3.2 範囲は aria-describedby で欄に結ぶ（range-* の ID が入る）", () => {
    const { h } = setup();
    h.emit(ntfReady());
    expect(tokens("in-heading", "aria-describedby")).toContain("range-heading");
    expect(tokens("in-depth", "aria-describedby")).toContain("range-depth");
    expect(tokens("in-speed", "aria-describedby")).toContain("range-speed");
  });

  it("2.1.3 プレースホルダーを範囲の表示に使わない（値を打つと消えるため）", () => {
    const { h } = setup();
    h.emit(ntfReady());
    for (const id of ["in-heading", "in-depth", "in-speed"]) expect(el<HTMLInputElement>(id).placeholder, id).toBe("");
  });

  it("要素を作り足さない: range-* は HTML にあるものを使い、ID の重複を作らない", () => {
    const { h } = setup();
    const before = el("range-heading");
    h.emit(ntfReady());
    expect(el("range-heading")).toBe(before);
    for (const id of ["range-heading", "range-depth", "range-speed"]) expect(document.querySelectorAll(`#${id}`)).toHaveLength(1);
  });

  it("WH-07 range-* の要素が無くても、NTF-01 の受信で例外を投げず、下令欄の min・max は付く", () => {
    const { h } = setup();
    el("range-heading").remove();
    expect(() => h.emit(ntfReady())).not.toThrow();
    expect(el("in-heading").getAttribute("max")).toBe("360");
  });
});

describe("調整の知らせ order-note（2.1.3 決定 2。WH-03・WH-05・WH-09、AC-017・AC-018）", () => {
  const FIVE: ReadonlyArray<readonly [string, string, string, string]> = [
    ["heading_adjusted", "helm", "面舵、針路 010 ヨーソロー。範囲外のため折り返しました", "in-heading"],
    ["depth_adjusted", "helm", "範囲外のため、深度 600 に調整して受け付けました", "in-depth"],
    ["speed_adjusted", "helm", "範囲外のため、速力 30 ノットに調整して受け付けました", "in-speed"],
    ["depth_limited", "helm", "深度 500 には達せません。深度 120 に留めます", "in-depth"],
    ["speed_capped", "xo", "静粛航行中のため、速力は 5 ノットに制限します", "in-speed"],
  ];

  it.each(FIVE)("AC-017 %s の報告の本文を、order-note にそのまま写す", (kind, role, body) => {
    const { h } = setup();
    crewRaw(h, kind, body, role);
    expect(el("order-note").textContent).toBe(body);
  });

  it("WH-03 画面が作る文言を足さない: 「入れ直してください」を付けず、範囲の数値も本文に重ねない", () => {
    const { h } = setup();
    h.emit(ntfReady());
    crewRaw(h, "speed_adjusted", "範囲外のため、速力 30 ノットに調整して受け付けました");
    expect(textOf("order-note")).toBe("範囲外のため、速力 30 ノットに調整して受け付けました");
    expect(textOf("order-note")).not.toContain("入れ直");
  });

  it.each(["ack_heading", "ack_speed", "arrived_heading", "ack_silent_on", "torpedo_empty", "rejected_not_finite", "rejected_input_blank"])(
    "AC-017 上の 5 つ以外の kind（%s）は order-note に写さない",
    (kind) => {
      const { h } = setup();
      crewRaw(h, kind, "範囲外のため折り返しました");
      expect(textOf("order-note")).toBe("");
      expect(textOf("order-error")).toBe("");
    },
  );

  it("WH-05 写すかどうかは kind で決め、本文からは引かない（ack_heading に調整の本文があっても写さない）", () => {
    const { h } = setup();
    crewRaw(h, "ack_heading", "面舵、針路 010 ヨーソロー。範囲外のため折り返しました");
    expect(textOf("order-note")).toBe("");
  });

  it("2.1.3 *_adjusted に続けて depth_limited が届くときは、置き換えず、届いた順に別の行として重ねる", () => {
    const { h } = setup();
    crewRaw(h, "depth_adjusted", "範囲外のため、深度 600 に調整して受け付けました");
    crewRaw(h, "depth_limited", "深度 600 には達せません。深度 120 に留めます");
    const note = el("order-note");
    expect(note.children).toHaveLength(2);
    expect(note.children[0]?.textContent).toBe("範囲外のため、深度 600 に調整して受け付けました");
    expect(note.children[1]?.textContent).toBe("深度 600 には達せません。深度 120 に留めます");
  });

  it("2.1.3 speed_adjusted → speed_capped の順でも同じく 2 行で、順序は届いた順", () => {
    const { h } = setup();
    crewRaw(h, "speed_adjusted", "範囲外のため、速力 30 ノットに調整して受け付けました");
    crewRaw(h, "speed_capped", "静粛航行中のため、速力は 5 ノットに制限します", "xo");
    expect([...el("order-note").children].map((c) => c.textContent)).toEqual([
      "範囲外のため、速力 30 ノットに調整して受け付けました",
      "静粛航行中のため、速力は 5 ノットに制限します",
    ]);
  });

  it("2.1.3 行数の上限は設けない: 5 件続けて届けば 5 行になる（同じ下令かどうかは画面が判定しない）", () => {
    const { h } = setup();
    for (const [kind, role, body] of FIVE) crewRaw(h, kind, body, role);
    expect([...el("order-note").children].map((c) => c.textContent)).toEqual(FIVE.map(([, , body]) => body));
  });

  it("4.1.3 調整の欄は HTML にあるものを使う: role=status のまま、同じ要素に中身を入れ替え、ID を重複させない", () => {
    const { h } = setup();
    const note = el("order-note");
    crewRaw(h, "heading_adjusted", "針路を折り返しました");
    expect(el("order-note")).toBe(note);
    expect(note.getAttribute("role")).toBe("status");
    expect(document.querySelectorAll("#order-note")).toHaveLength(1);
    expect(document.querySelectorAll("#order-error")).toHaveLength(1);
    expect(el("order-error").getAttribute("role")).toBe("alert");
  });

  it("2.1.3 範囲外には aria-invalid を付けない（値は受け付けられているため）。エラーの欄も使わない", () => {
    const { h } = setup();
    for (const [kind, role, body] of FIVE) crewRaw(h, kind, body, role);
    for (const id of ["in-heading", "in-depth", "in-speed"]) expect(el(id).hasAttribute("aria-invalid"), id).toBe(false);
    expect(textOf("order-error")).toBe("");
  });

  it("WH-04 本文に HTML が含まれても、要素として解釈せず文字列で出す", () => {
    const { h } = setup();
    crewRaw(h, "heading_adjusted", "<img src=x onerror=alert(1)>");
    expect(document.querySelector("#order-note img")).toBeNull();
    expect(textOf("order-note")).toContain("<img");
  });

  // 消すとき: 該当の欄を編集したとき、次に送信したとき、任務の状態が進行中でなくなったとき
  it.each(FIVE)("2.1.3 消すとき: %s の知らせのあと、対応する欄を編集したら消す", (kind, role, body, fieldId) => {
    const { h } = setup();
    crewRaw(h, kind, body, role);
    expect(textOf("order-note")).toBe(body); // 消す前に出ていること
    el<HTMLInputElement>(fieldId).value = "1";
    el(fieldId).dispatchEvent(new Event("input", { bubbles: true }));
    expect(textOf("order-note")).toBe("");
  });

  it("2.1.3 該当しない欄（深度の知らせのとき針路の欄）を編集しても、知らせは消さない", () => {
    const { h } = setup();
    crewRaw(h, "depth_limited", "深度 500 には達せません。深度 120 に留めます");
    el<HTMLInputElement>("in-heading").value = "90";
    el("in-heading").dispatchEvent(new Event("input", { bubbles: true }));
    expect(textOf("order-note")).toBe("深度 500 には達せません。深度 120 に留めます");
  });

  it("2.1.3 消すとき: 次に送信したとき（空欄の送信でも）調整の知らせを消す", () => {
    const { h } = setup();
    crewRaw(h, "heading_adjusted", "針路を折り返しました");
    expect(textOf("order-note")).toBe("針路を折り返しました"); // 消す前に出ていること
    setFields("130", "", "");
    submit();
    expect(textOf("order-note")).toBe("");
  });

  it.each([
    ["終了", "ended", "ship_lost"],
    ["任務なし", null, "return_to_selection"],
  ] as const)("2.1.3 消すとき: 任務が終了・なくなったら（%s）、調整の知らせを消す", (_label, state, trigger) => {
    const { h } = setup();
    crewRaw(h, "depth_limited", "深度 500 には達せません。深度 120 に留めます");
    expect(textOf("order-note")).toBe("深度 500 には達せません。深度 120 に留めます"); // 消す前に出ていること
    h.emit(ntfMissionState(state, trigger, 20));
    expect(textOf("order-note")).toBe("");
  });

  it("2.1.3 一時停止では調整の知らせを消さず、paused のままでも残る（UX-V16）", () => {
    const { h } = setup();
    crewRaw(h, "depth_limited", "深度 500 には達せません。深度 120 に留めます");
    h.emit(ntfMissionState("paused", "pause_requested", 20));
    expect(textOf("order-note")).toBe("深度 500 には達せません。深度 120 に留めます");
  });

  it("2.1.3 進行中 → 一時停止 → 進行中で、note・error の文字と aria-invalid が変わらず残る（UX-V16）", () => {
    const { h } = setup();
    crewRaw(h, "depth_limited", "深度 500 には達せません。深度 120 に留めます");
    setFields("abc", "", "");
    submit();
    const errorText = textOf("order-error");
    expect(errorText).not.toBe("");
    // submit は note を消すので、送信のあとにもう一度 note を出す
    crewRaw(h, "depth_adjusted", "範囲外のため、深度 600 に調整して受け付けました");
    h.emit(ntfMissionState("paused", "pause_requested", 20));
    h.emit(ntfMissionState("in_progress", "resume", 21));
    expect(textOf("order-note")).toBe("範囲外のため、深度 600 に調整して受け付けました");
    expect(textOf("order-error")).toBe(errorText);
    expect(el("in-heading").getAttribute("aria-invalid")).toBe("true");
  });

  it("2.1.3 order-error も一時停止では消えず、ended で消えて aria-invalid と describedby の order-error も外れる", () => {
    const { h } = setup();
    h.emit(ntfReady());
    setFields("abc", "", "");
    submit();
    h.emit(ntfMissionState("paused", "pause_requested", 20));
    expect(textOf("order-error")).not.toBe("");
    expect(el("in-heading").getAttribute("aria-invalid")).toBe("true");
    expect(tokens("in-heading", "aria-describedby")).toContain("order-error");
    h.emit(ntfMissionState("ended", "ship_lost", 30));
    expect(textOf("order-error")).toBe("");
    expect(el("in-heading").hasAttribute("aria-invalid")).toBe(false);
    expect(tokens("in-heading", "aria-describedby")).not.toContain("order-error");
    expect(tokens("in-heading", "aria-describedby")).toContain("range-heading");
  });

  it("2.1.3 任務なし（null）でも order-error と aria-invalid・describedby の追加が外れる", () => {
    const { h } = setup();
    h.emit(ntfReady());
    setFields("abc", "", "");
    submit();
    h.emit(ntfMissionState(null, "return_to_selection", 20));
    expect(textOf("order-error")).toBe("");
    expect(el("in-heading").hasAttribute("aria-invalid")).toBe(false);
    expect(tokens("in-heading", "aria-describedby")).not.toContain("order-error");
  });

  it("2.1.3 進行中のままの NTF-07（再開など）では、調整の知らせを消さない", () => {
    const { h } = setup();
    crewRaw(h, "depth_limited", "深度 500 には達せません。深度 120 に留めます");
    h.emit(ntfMissionState("in_progress", "resume", 20));
    expect(textOf("order-note")).toBe("深度 500 には達せません。深度 120 に留めます");
  });

  it("WH-07 order-note の要素が無くても、調整の報告で例外を投げず、下令は動く", () => {
    const { h } = setup();
    el("order-note").remove();
    expect(() => crewRaw(h, "heading_adjusted", "針路を折り返しました")).not.toThrow();
    el<HTMLButtonElement>("btn-ping").click();
    expect(h.sent).toEqual([{ kind: "ping" }]);
  });

  // 出典: 2.1.3 決定 2（5 種だけを届いた順に重ねる）。値域: 全 kind 48 種のうち任意の列 0〜12 件
  it("プロパティ: 任意の kind の列を受けても、order-note の行は 5 種の kind の件数と同じで、順序は届いた順", () => {
    const five = new Set(FIVE.map(([k]) => k));
    const kinds = ["ack_heading", "ack_speed", "arrived_depth", "torpedo_empty", ...five];
    fc.assert(
      fc.property(fc.array(fc.constantFrom(...kinds), { maxLength: 12 }), (list) => {
        const { h } = setup();
        list.forEach((kind, i) => crewRaw(h, kind, `本文${i}`));
        const expected = list.flatMap((kind, i) => (five.has(kind) ? [`本文${i}`] : []));
        expect([...el("order-note").children].map((c) => c.textContent)).toEqual(expected);
      }),
      { numRuns: 30 },
    );
  });
});

describe("形式の不備 order-error と aria-invalid（2.1.3 決定 2。AC-018、WCAG 3.3.1）", () => {
  it("AC-018 数値でない項目があれば、order-error に定型文を出し、その欄に aria-invalid=true を付ける", () => {
    const { h } = setup();
    setFields("abc", "", "");
    submit();
    expect(textOf("order-error")).not.toBe("");
    expect(el("in-heading").getAttribute("aria-invalid")).toBe("true");
    expect(el("in-depth").hasAttribute("aria-invalid")).toBe(false);
    expect(el("in-speed").hasAttribute("aria-invalid")).toBe(false);
    expect(h.sent).toEqual([{ kind: "input_fault", fault: "not_numeric", items: ["heading"] }]);
  });

  it("AC-018 数値でない項目が 2 つなら、2 つの欄に aria-invalid を付け、数値の欄には付けない", () => {
    setup();
    setFields("130", "x", "y");
    submit();
    expect(el("in-heading").hasAttribute("aria-invalid")).toBe(false);
    expect(el("in-depth").getAttribute("aria-invalid")).toBe("true");
    expect(el("in-speed").getAttribute("aria-invalid")).toBe("true");
  });

  it("WCAG 3.3.1 該当する欄の aria-describedby に order-error を加える（範囲の ID は残す）", () => {
    const { h } = setup();
    h.emit(ntfReady());
    setFields("abc", "", "");
    submit();
    expect(tokens("in-heading", "aria-describedby")).toEqual(expect.arrayContaining(["range-heading", "order-error"]));
    expect(tokens("in-depth", "aria-describedby")).not.toContain("order-error");
  });

  it("AC-018 全項目が空欄のときも、order-error に定型文を出し、CMD-16（all_blank）を 1 つだけ送る", () => {
    const { h } = setup();
    setFields("", "", "");
    submit();
    expect(textOf("order-error")).not.toBe("");
    expect(h.sent).toEqual([{ kind: "input_fault", fault: "all_blank", items: ["heading", "depth", "speed"] }]);
  });

  it("2.1.3 次の送信で数値になれば、エラーの欄・aria-invalid・describedby の order-error を消す", () => {
    const { h } = setup();
    h.emit(ntfReady());
    setFields("abc", "", "");
    submit();
    setFields("130", "", "");
    submit();
    expect(textOf("order-error")).toBe("");
    expect(el("in-heading").hasAttribute("aria-invalid")).toBe(false);
    expect(tokens("in-heading", "aria-describedby")).not.toContain("order-error");
    expect(tokens("in-heading", "aria-describedby")).toContain("range-heading");
  });

  it("WH-03 形式の不備は調整の欄（order-note）に出さず、打たれた文字列を文言に写さない", () => {
    setup();
    setFields("zzz-secret", "", "");
    submit();
    expect(textOf("order-note")).toBe("");
    expect(textOf("order-error")).not.toContain("zzz-secret");
  });

  it("2.1.3 範囲外の値（針路 720・深度 -5）は形式の不備ではない: order-error を出さず、aria-invalid も付けない", () => {
    setup();
    setFields("720", "-5", "");
    submit();
    expect(textOf("order-error")).toBe("");
    for (const id of ["in-heading", "in-depth", "in-speed"]) expect(el(id).hasAttribute("aria-invalid"), id).toBe(false);
  });

  it("4.1.3 エラーの欄は HTML にあるものを使う: role=alert のまま、同じ要素の中身を入れ替える", () => {
    setup();
    const box = el("order-error");
    setFields("abc", "", "");
    submit();
    expect(el("order-error")).toBe(box);
    expect(box.getAttribute("role")).toBe("alert");
    expect(document.querySelectorAll("#order-error")).toHaveLength(1);
  });

  it("WH-07 order-error の要素が無くても、不備の送信で例外を投げず、CMD-16 は送る", () => {
    const { h } = setup();
    el("order-error").remove();
    setFields("abc", "", "");
    expect(() => submit()).not.toThrow();
    expect(h.sent).toEqual([{ kind: "input_fault", fault: "not_numeric", items: ["heading"] }]);
  });
});

// AC-020: 自艦の動きを変える手段を、針路・深度・速力の目標値と静粛航行の下令だけに限る（舵角や推進の出力を直接操作する入力を設けない）。
// 画面側で確かめられるのは、C-22 が送れる下令の種類と、下令欄の入力の種類。コアが受ける範囲の確認は Rust 側のテスト（ownship）が行う。
describe("AC-020 自艦の動きを変える手段は、目標値と静粛航行の下令だけ（C-22）", () => {
  // 自艦の動きを変える下令の種類（CMD-01〜05）と、動きに関わらない種類（ソナー・兵装・放送・入力の不備）
  const MOTION: readonly string[] = ["heading", "depth", "speed", "adjust", "silent"];
  const OTHER: readonly string[] = ["ping", "fire_torpedo", "deploy_decoy", "start_broadcast", "input_fault"];

  const allCodes: readonly string[] = [
    ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("").map((c) => `Key${c}`),
    ..."0123456789".split("").map((c) => `Digit${c}`),
    "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Space", "Enter", "Tab", "Escape", "Backspace", "Home", "End", "PageUp", "PageDown",
    "ShiftLeft", "BracketLeft", "BracketRight", "Comma", "Period", "Minus", "Equal", "NumpadAdd", "NumpadSubtract",
  ];

  it("AC-020 どの物理キーを押しても、送る下令は動きを変える 5 種か、動きに関わらない 5 種のどれかだけ（舵角・推進を直接操作する種類が無い）", () => {
    const { h } = setup();
    for (const code of allCodes) keydown(code);
    const kinds = new Set(h.sent.map((c) => c.kind));
    for (const kind of kinds) expect([...MOTION, ...OTHER], kind).toContain(kind);
  });

  it("AC-020 キーで動きを変える下令は、針路・深度・速力の増減（adjust）と静粛航行（silent）だけで、adjust の対象も 3 項目に限る", () => {
    const { h } = setup();
    for (const code of allCodes) keydown(code);
    for (const c of h.sent) {
      if (c.kind === "adjust") expect(["heading", "depth", "speed"], JSON.stringify(c)).toContain(c.item);
    }
    const motion = h.sent.filter((c) => MOTION.includes(c.kind)).map((c) => c.kind);
    expect(new Set(motion)).toEqual(new Set(["adjust", "silent"]));
  });

  it("AC-020 shortcutList の下令の種類も、同じ 10 種だけ", () => {
    const { input } = setup();
    for (const row of input.shortcutList()) expect([...MOTION, ...OTHER], row.code).toContain(row.kind);
  });

  // 出典: AC-020。値域: 下令欄の任意の文字列（0〜16 文字）3 項目
  it("プロパティ: 下令欄に何を打って送信しても、送る下令は heading・depth・speed・input_fault だけ", () => {
    fc.assert(
      fc.property(fc.string({ maxLength: 16 }), fc.string({ maxLength: 16 }), fc.string({ maxLength: 16 }), (a, b, c) => {
        const { h } = setup();
        setFields(a, b, c);
        submit();
        for (const cmd of h.sent) expect(["heading", "depth", "speed", "input_fault"]).toContain(cmd.kind);
      }),
      { numRuns: 40 },
    );
  });

  it("AC-020 ボタンも、動きを変えるのは静粛航行（silent）だけ。ほかのボタンは動きを変える下令を送らない", () => {
    const { h } = setup();
    for (const id of ["btn-silent", "btn-ping", "btn-torpedo", "btn-decoy", "btn-uqc"]) el<HTMLButtonElement>(id).click();
    expect(h.sent.filter((c) => MOTION.includes(c.kind)).map((c) => c.kind)).toEqual(["silent"]);
  });
});

describe("shortcutList の buttonLabel（3.2。AC-083、web-shell 2.2.4）", () => {
  const ROWS: ReadonlyArray<readonly [string, string, string | null]> = [
    ["KeyA", "なし", null],
    ["KeyD", "なし", null],
    ["KeyW", "なし", null],
    ["KeyS", "なし", null],
    ["KeyQ", "なし", null],
    ["KeyE", "なし", null],
    ["Space", "ピン", "btn-ping"],
    ["KeyC", "静粛航行", "btn-silent"],
    ["KeyT", "魚雷", "btn-torpedo"],
    ["KeyV", "デコイ", "btn-decoy"],
    ["KeyU", "UQC 放送", "btn-uqc"],
  ];

  it.each(ROWS)("AC-083 物理キー %s の行のボタンの表示名は「%s」（ボタンが無い操作は「なし」）", (code, label) => {
    const { input } = setup();
    expect(input.shortcutList().find((r) => r.code === code)).toMatchObject({ buttonLabel: label });
  });

  it("AC-083 全 11 行が buttonLabel を持ち、空欄の行が無い", () => {
    const { input } = setup();
    const list = input.shortcutList() as ReadonlyArray<{ buttonLabel?: unknown }>;
    expect(list).toHaveLength(11);
    for (const row of list) expect(typeof row.buttonLabel === "string" && row.buttonLabel !== "").toBe(true);
  });

  // 3.2: ボタンの表示名は、ボタン自身の見えるラベルと同じ 1 か所の定義から取る（説明とボタンで文字がずれない）。実際の index.html で確かめる
  function mountRealIndex(): void {
    const html = readFileSync(join(__dirname, "..", "index.html"), "utf8");
    document.body.innerHTML = new DOMParser().parseFromString(html, "text/html").body.innerHTML;
  }
  const visibleLabel = (button: HTMLElement): string => {
    const copy = button.cloneNode(true) as HTMLElement;
    copy.querySelector(".key-hint")?.remove();
    return (copy.textContent ?? "").trim();
  };

  it.each(ROWS.filter(([, , id]) => id !== null))("AC-083 index.html の %s のボタンの見えるラベルは、buttonLabel「%s」と同じ文字", (code, label, id) => {
    mountRealIndex();
    const h = makeHarness();
    const input = createOrderInput(h.client, h.client);
    const row = input.shortcutList().find((r) => r.code === code);
    expect(row).toMatchObject({ buttonLabel: label });
    expect(visibleLabel(el(String(id)))).toBe(label);
  });

  it.each(ROWS.filter(([, , id]) => id !== null))("web-hud 3.6 index.html の %s のボタンにキーの表示を添え、aria-keyshortcuts を付ける", (code, _label, id) => {
    mountRealIndex();
    const h = makeHarness();
    const row = createOrderInput(h.client, h.client).shortcutList().find((r) => r.code === code);
    const button = el(String(id));
    expect(button.querySelector(".key-hint")?.textContent).toBe(row?.label);
    expect(button.getAttribute("aria-keyshortcuts")).toBe(row?.label);
  });

  it("WH-02 buttonLabel に増減の幅の数値や内部の識別子（kind）を載せない", () => {
    const { input } = setup();
    for (const row of input.shortcutList() as ReadonlyArray<{ buttonLabel?: string; kind: string }>) {
      expect(row.buttonLabel).not.toMatch(/\d/);
      expect(row.buttonLabel).not.toContain(row.kind);
    }
  });
});
