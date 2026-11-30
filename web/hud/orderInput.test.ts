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

function setup(opts: { inProgress?: boolean } = {}): Setup {
  document.body.innerHTML = `
    <form id="orders">
      <input id="in-heading" type="text" inputmode="decimal" maxlength="16" />
      <input id="in-depth" type="text" inputmode="decimal" maxlength="16" />
      <input id="in-speed" type="text" inputmode="decimal" maxlength="16" />
      <button id="btn-silent" type="button"></button>
      <button id="btn-ping" type="button"></button>
      <button id="btn-torpedo" type="button"></button>
      <button id="btn-decoy" type="button"></button>
      <button id="btn-uqc" type="button"></button>
    </form>`;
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
    const bare = makeHarness({ attachCore: false });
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
