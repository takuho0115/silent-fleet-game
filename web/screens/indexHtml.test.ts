// @vitest-environment jsdom
// web/index.html の骨組み（C-31 の置き場所）のテスト。実際のファイルを読んで、要素・属性・DOM の順を確かめる。
// 出典: docs/detailed-design/web-shell.md 2.3.6（骨組みの要素表）、2.2.7（hud-root・SCR-002 の見出し）、
//       web-hud.md 2.1.3（範囲・調整・エラーの欄）、3.6（要素の ID）、3.8.2（HUD の配置と DOM の順）、WH-07。
// 関連: AC-011・AC-018・AC-083、RL-04（HTML に範囲の値を書かない）、WCAG 1.3.2・2.4.3・4.1.3。
//
// 実装が直すファイル: web/index.html（hud-root・range-*・order-note・aria 属性・DOM の順）。

import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const html: string = readFileSync(join(__dirname, "..", "index.html"), "utf8");
const doc: Document = new DOMParser().parseFromString(html, "text/html");
const byId = (id: string): HTMLElement | null => doc.getElementById(id);
const need = (id: string): HTMLElement => {
  const e = byId(id);
  if (e === null) throw new Error(`index.html に #${id} が無い`);
  return e;
};

// 2.3.6 の表（画面・帯の入れ物の ID は実装で決めるので含めない）
const REQUIRED_IDS: readonly string[] = [
  "bevy-canvas",
  "hud-root",
  "orders",
  "in-heading",
  "in-depth",
  "in-speed",
  "range-heading",
  "range-depth",
  "range-speed",
  "order-error",
  "order-note",
  "btn-silent",
  "btn-ping",
  "btn-torpedo",
  "btn-decoy",
  "btn-uqc",
  "status",
  "mode-badge",
  "v-heading",
  "t-heading",
  "v-depth",
  "t-depth",
  "v-speed",
  "t-speed",
  "v-pitch",
  "noise-fill",
  "noise-meter",
  "v-noise",
  "compass-tape",
  "crew-log",
  "sonar-canvas",
  "tactical-canvas",
  "tactical-targets",
  "weapon-stock",
];

describe("index.html の要素（2.3.6。JS で後から作らない）", () => {
  it.each(REQUIRED_IDS)("#%s が最初から 1 つだけある", (id) => {
    expect(doc.querySelectorAll(`[id="${id}"]`)).toHaveLength(1);
  });

  it("2.3.6 hud-root は tabindex=-1（Tab の順に入らず、スクリプトからだけフォーカスできる）", () => {
    expect(need("hud-root").getAttribute("tabindex")).toBe("-1");
  });

  it("2.3.6 HUD の要素（計器・下令・ソナー・戦術表示・無線ログ・状況欄）はすべて hud-root の中にある", () => {
    const hud = need("hud-root");
    const inside = REQUIRED_IDS.filter((id) => !["bevy-canvas", "hud-root"].includes(id));
    for (const id of inside) expect(hud.contains(need(id)), id).toBe(true);
  });

  it("2.3.6 描画の入れ物 bevy-canvas は hud-root の外（HUD の入れ物にフォーカスを置いても描画面に影響しない）", () => {
    expect(need("hud-root").contains(need("bevy-canvas"))).toBe(false);
  });

  it("2.3.6 画面（導入・海域選択など）を出す入れ物が hud-root の外にある（フォーカスの移し先と別）", () => {
    const screens = doc.getElementById("screens");
    expect(screens).not.toBeNull();
    expect(need("hud-root").contains(screens)).toBe(false);
  });
});

describe("下令欄の周りの欄（2.1.3。AC-011・AC-018、RL-04、WCAG 4.1.3）", () => {
  it("order-error は role=alert、order-note は role=status（ページを開いた時点から HTML にあり、中身だけを入れ替える）", () => {
    expect(need("order-error").getAttribute("role")).toBe("alert");
    expect(need("order-note").getAttribute("role")).toBe("status");
  });

  it.each(["range-heading", "range-depth", "range-speed", "order-error", "order-note"])("RL-04 #%s の中身は空（範囲の値・文言を HTML に書かない）", (id) => {
    expect((need(id).textContent ?? "").trim()).toBe("");
  });

  it("下令欄は type=text・inputmode=decimal（type=number にしない。空欄と数値でないを見分けるため）", () => {
    for (const id of ["in-heading", "in-depth", "in-speed"]) {
      expect(need(id).getAttribute("type"), id).toBe("text");
      expect(need(id).getAttribute("inputmode"), id).toBe("decimal");
    }
  });

  it("下令欄は見えるラベル（針路・深度・速力）で名前が付く（aria-label で上書きしない。WCAG 2.5.3）", () => {
    const names: Record<string, string> = { "in-heading": "針路", "in-depth": "深度", "in-speed": "速力" };
    for (const [id, name] of Object.entries(names)) {
      const input = need(id);
      expect(input.hasAttribute("aria-label"), id).toBe(false);
      expect(input.closest("label")?.textContent, id).toContain(name);
    }
  });

  it("下令の入力欄は 3 つだけ（針路・深度・速力）。舵角や推進の出力を直接操作する入力を置かない（AC-020）", () => {
    const orders = need("orders");
    const fields = [...orders.querySelectorAll("input, select, textarea")].map((e) => e.id);
    expect(fields).toEqual(["in-heading", "in-depth", "in-speed"]);
  });

  it("web-hud 3.6 静粛航行・ピン・魚雷・デコイ・UQC のボタンは type=button で、aria-keyshortcuts を付け、キーの表示を添える", () => {
    const keys: Record<string, string> = { "btn-silent": "C", "btn-ping": "Space", "btn-torpedo": "T", "btn-decoy": "V", "btn-uqc": "U" };
    for (const [id, key] of Object.entries(keys)) {
      const button = need(id);
      expect(button.getAttribute("type"), id).toBe("button");
      expect(button.getAttribute("aria-keyshortcuts"), id).toBe(key);
      expect(button.querySelector(".key-hint")?.textContent, id).toBe(key);
    }
  });
});

describe("DOM の順（web-hud 3.8.2。WCAG 1.3.2・2.4.3: Tab の順を見た目と一致させる）", () => {
  const before = (a: string, b: string): boolean => (need(a).compareDocumentPosition(need(b)) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;

  it("右の列は上から ソナー → 戦術表示 → 下令（フォーカスが下から上へ飛ばない）", () => {
    expect(before("sonar-canvas", "tactical-canvas")).toBe(true);
    expect(before("tactical-canvas", "orders")).toBe(true);
  });

  it("狭い画面の 1 列も同じ順: 針路 → 計器 → ソナー → 戦術表示 → 下令 → 無線ログ", () => {
    const chain: readonly string[] = ["compass-tape", "v-depth", "sonar-canvas", "tactical-canvas", "orders", "crew-log"];
    for (let i = 0; i + 1 < chain.length; i++) {
      const [a, b] = [chain[i], chain[i + 1]];
      expect(before(String(a), String(b)), `${a} → ${b}`).toBe(true);
    }
  });

  it("戦術表示の中: 図 → 魚雷・デコイの残り・目標の一覧（tactical-targets）は図のあと", () => {
    expect(before("tactical-canvas", "tactical-targets")).toBe(true);
  });
});

describe("index.html の安全（WH-04・SR-022 と同じ前提を、新しい欄にも当てる）", () => {
  it("新しい欄（range-*・order-error・order-note）にイベント属性・インラインのスクリプトが無い", () => {
    for (const id of ["range-heading", "range-depth", "range-speed", "order-error", "order-note", "hud-root"]) {
      const attrs = [...need(id).attributes].map((a) => a.name);
      expect(attrs.filter((n) => /^on/i.test(n)), id).toEqual([]);
    }
    expect(doc.querySelectorAll("script:not([src])")).toHaveLength(0);
  });
});
