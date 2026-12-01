// @vitest-environment jsdom
// C-25 戦術表示（web-hud）のテスト。図（Canvas 2D）・魚雷とデコイの残り・目標の一覧・CMD-07（魚雷の目標の指定）の送信。
// 出典: docs/detailed-design/web-hud.md 2.1（CMD-07）、2.2（NTF-01・02・06・07）、3.1、3.5（表示する内容・縮尺・目標の選択）、3.6。
// 関連 AC: AC-041（FR-014）、AC-091（FR-022）。INV-34（TargetId は不透明）、INV-35（失探の間は載らない）。
//
// 実装が足す公開物（このテストが仕様。名前は設計に無く、設計の曖昧さとして返却に挙げる）:
//   web/hud/tacticalView.ts:
//     chooseScaleStage(input: { farthestM: DistanceM | null; nearestGoalM: DistanceM | null; current: ScaleStage }): ScaleStage
//       ScaleStage は 1〜5（半径 2・5・10・20・50 km）。「なし」の入力は 0 でなく null（RL-05）
//     hitTestContact(marks: readonly { id: TargetId; x: PixelCoord; y: PixelCoord }[], press: { x: PixelCoord; y: PixelCoord }): { id: TargetId } | null
//     classificationMark(classification: TargetClassification): MarkShape   図形の名前。表に無い種別は "diamond"
//     createTacticalView(subscriber, sender, canvas: HTMLCanvasElement): TacticalView
//       TacticalView = {
//         marks(): readonly { id: TargetId; x: PixelCoord; y: PixelCoord; designated: Designation; estimated: Presence }[]   描いた目標の記号の位置（canvas の座標）
//         scaleStage(): ScaleStage
//         goalDrawn(): Presence                                                                                   達成条件の場所を描いているか
//       }
//     図の目標の押下は canvas の click で受ける。一覧の要素 #tactical-targets の各目標はボタン。
//     描き直しは NTF-06・NTF-02 を受けたとき requestAnimationFrame で 1 回にまとめる。通知の出どころ（海域の達成条件）は ready の購読で得る。

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import fc from "fast-check";
import { chooseScaleStage, classificationMark, createTacticalView, hitTestContact } from "./tacticalView";
import { createOrderInput } from "./orderInput";
import {
  AREA_A,
  AREA_B,
  area,
  contact,
  estimate,
  fakeSubscriber,
  makeHarness,
  must,
  ntfMissionState,
  ntfReady,
  ntfTactical,
  ntfTelemetry,
  pos,
  targetId,
} from "../testing/bridge";
import type { Harness } from "../testing/bridge";
import { toAreaId, toDistanceM, toPixelCoord } from "../logic/values";
import type { DistanceM, PixelCoord } from "../logic/values";
import type { TargetClassification } from "../logic/events";

const px = (n: number): PixelCoord => must(toPixelCoord(n));

type Stage = 1 | 2 | 3 | 4 | 5;
const RADIUS_M: Record<Stage, number> = { 1: 2000, 2: 5000, 3: 10000, 4: 20000, 5: 50000 };
const dist = (v: number): DistanceM => must(toDistanceM(v));
const stageOf = (farthestM: number | null, current: Stage, nearestGoalM: number | null = null): number =>
  chooseScaleStage({ farthestM: farthestM === null ? null : dist(farthestM), nearestGoalM: nearestGoalM === null ? null : dist(nearestGoalM), current });

const SIZE = 600;
const CENTER = SIZE / 2;

function fakeContext(): CanvasRenderingContext2D {
  const store: Record<string, unknown> = { measureText: () => ({ width: 10 }) };
  return new Proxy(store, {
    get: (t, p: string) => (p in t ? t[p] : () => undefined),
    set: (t, p: string, v: unknown) => {
      t[p] = v;
      return true;
    },
  }) as unknown as CanvasRenderingContext2D;
}

const frame = (): Promise<void> => new Promise((resolve) => requestAnimationFrame(() => resolve()));

interface Setup {
  readonly h: Harness;
  readonly view: ReturnType<typeof createTacticalView>;
  readonly canvas: HTMLCanvasElement;
}

function setup(opts: { inProgress?: boolean; ready?: boolean } = {}): Setup {
  document.body.innerHTML = `
    <canvas id="tactical-canvas" width="${SIZE}" height="${SIZE}"></canvas>
    <div id="tactical-targets"></div>
    <div id="weapon-stock"></div>`;
  const canvas = document.getElementById("tactical-canvas") as HTMLCanvasElement;
  vi.spyOn(canvas, "getContext").mockReturnValue(fakeContext() as never);
  const h = makeHarness();
  const view = createTacticalView(h.client, h.client, canvas);
  if (opts.ready ?? true) h.emit(ntfReady([area(AREA_A), area(AREA_B)]));
  if (opts.inProgress ?? true) h.emit(ntfMissionState("in_progress", "sortie"));
  return { h, view, canvas };
}

function press(canvas: HTMLCanvasElement, x: number, y: number): void {
  canvas.dispatchEvent(new MouseEvent("click", { clientX: x, clientY: y, bubbles: true }));
}

const stockText = (): string => document.getElementById("weapon-stock")?.textContent ?? "";
const listButtons = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>("#tactical-targets button")];

beforeEach(() => {
  document.body.innerHTML = "";
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe("縮尺の段階（chooseScaleStage。3.5。AC-041）", () => {
  // 収まる最小の段階。ちょうど境界は収まる
  it.each([
    [0, 1],
    [1999, 1],
    [2000, 1],
    [2001, 2],
    [5000, 2],
    [5001, 3],
    [10000, 3],
    [20000, 4],
    [20001, 5],
    [50000, 5],
  ])("遠い目標 %p m のとき（現在の段階 1）、段階は %p", (far, stage) => {
    expect(stageOf(far, 1)).toBe(stage);
  });

  it.each([50001, 60000, 1e9])("段階 5 の半径を超える距離 %p m でも段階 5（収まらなければ 5）", (far) => {
    expect(stageOf(far, 5)).toBe(5);
    expect(stageOf(far, 1)).toBe(5);
  });

  // 70% の規則: 小さくするのは、1 つ小さい段階の半径の 70% 以下になったときだけ
  it.each([
    [3500, 2],
    [3501, 3],
    [4000, 3],
  ])("現在の段階 3（10 km）で遠い目標 %p m のとき、段階は %p（1 つ小さい段階 5 km の 70% = 3500 m が境界）", (far, stage) => {
    expect(stageOf(far, 3)).toBe(stage);
  });

  it("大きくするのは、収まらなくなったときすぐにする（ヒステリシスなし）", () => {
    expect(stageOf(5001, 2)).toBe(3);
    expect(stageOf(5000, 2)).toBe(2);
  });

  // 達成条件の場所: 自艦にいちばん近い点が収まる段階を下限にする
  it.each([
    [1000, 12000, 4],
    [1000, 2000, 1],
    [1000, 2001, 2],
    [30000, 12000, 5],
  ])("遠い目標 %p m、達成条件の最も近い点 %p m のとき、段階は %p（下限）", (far, goal, stage) => {
    expect(stageOf(far, 1, goal)).toBe(stage);
  });

  it("推定の無い目標だけなら（遠い目標が null）縮尺を目標では決めず、達成条件だけで決まる", () => {
    expect(stageOf(null, 1, 12000)).toBe(4);
  });

  // 出典: 3.5 の規則。値域: 距離 0〜60 km、現在の段階 1〜5
  it("プロパティ: 段階は 1〜5 で、収まる（50 km 以内なら半径が距離以上）。小さくなるのは 70% 以下のときだけ", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 60000, noNaN: true }), fc.constantFrom<Stage>(1, 2, 3, 4, 5), (far, current) => {
        const s = stageOf(far, current) as Stage;
        expect(s).toBeGreaterThanOrEqual(1);
        expect(s).toBeLessThanOrEqual(5);
        if (far <= 50000) expect(RADIUS_M[s]).toBeGreaterThanOrEqual(far);
        if (s < current) expect(far).toBeLessThanOrEqual(0.7 * RADIUS_M[(current - 1) as Stage] + 1e-9);
      }),
    );
  });

  // 出典: 3.5「境界で縮尺が行き来しないように」。値域: 距離 0〜60 km。同じ距離を与え続けても、段階は一方向にしか動かない
  it("プロパティ: 同じ距離を与え続けると、段階は増える一方か減る一方で、往復しない", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 60000, noNaN: true }), fc.constantFrom<Stage>(1, 2, 3, 4, 5), (far, start) => {
        let stage: Stage = start;
        const seq: number[] = [stage];
        for (let i = 0; i < 8; i++) {
          stage = stageOf(far, stage) as Stage;
          seq.push(stage);
        }
        const diffs = seq.slice(1).map((v, i) => Math.sign(v - (seq[i] ?? v))).filter((d) => d !== 0);
        expect(new Set(diffs).size).toBeLessThanOrEqual(1);
      }),
    );
  });
});

describe("hitTestContact（当たりの範囲。3.5）", () => {
  // 記号の中心から 12 ピクセルの範囲を当たりとする。境界値
  it.each([
    [0, true],
    [12, true],
    [12.01, false],
    [40, false],
  ])("中心から %p px の押下は当たり=%p", (d, hit) => {
    const res = hitTestContact([{ id: targetId(1), x: px(0), y: px(0) }], { x: px(d), y: px(0) });
    expect(res !== null).toBe(hit);
  });

  it("縦・斜めも距離で判定する（3-4-5 の斜めで 5 px、12.5 px の斜めは外れ）", () => {
    expect(hitTestContact([{ id: targetId(1), x: px(0), y: px(0) }], { x: px(3), y: px(4) })).not.toBeNull();
    expect(hitTestContact([{ id: targetId(1), x: px(0), y: px(0) }], { x: px(9), y: px(9) })).toBeNull(); // 12.73 px
  });

  it("重なったときは中心に近い方の目標を選ぶ", () => {
    const marks = [
      { id: targetId(1), x: px(0), y: px(0) },
      { id: targetId(2), x: px(8), y: px(0) },
    ];
    expect(hitTestContact(marks, { x: px(6), y: px(0) })).toEqual({ id: targetId(2) });
    expect(hitTestContact(marks, { x: px(3), y: px(0) })).toEqual({ id: targetId(1) });
  });

  it("目標が 0 件のとき、何も当たらない（例外を投げない）", () => {
    expect(hitTestContact([], { x: px(0), y: px(0) })).toBeNull();
  });

  // 出典: 3.5。値域: 座標 −100〜100、目標 1〜6 件。結果は、当たりの範囲内で最も近いもの
  it("プロパティ: 当たったものは範囲内で最も近い目標で、当たらなければ範囲内に 1 つも無い", () => {
    const pt = fc.record({ x: fc.integer({ min: -100, max: 100 }), y: fc.integer({ min: -100, max: 100 }) });
    fc.assert(
      fc.property(fc.array(pt, { minLength: 1, maxLength: 6 }), pt, (pts, p) => {
        const marks = pts.map((q, i) => ({ id: targetId(i + 1), x: px(q.x), y: px(q.y) }));
        const d = (m: { x: number; y: number }): number => Math.hypot(m.x - p.x, m.y - p.y);
        const within = marks.filter((m) => d(m) <= 12);
        const res = hitTestContact(marks, { x: px(p.x), y: px(p.y) });
        if (within.length === 0) {
          expect(res).toBeNull();
        } else {
          const best = Math.min(...within.map(d));
          const picked = marks.find((m) => m.id === res?.id);
          expect(picked && d(picked)).toBe(best);
        }
      }),
    );
  });
});

describe("種別の記号（classificationMark。3.5、W-02）", () => {
  it("表に無い種別は汎用の記号（菱形）を返し、例外を投げない", () => {
    expect(classificationMark("something_new" as never)).toBe("diamond"); // 検証を通らない値を直接渡す
  });

  it("特定できていない種別（unidentified）は汎用の記号（菱形）", () => {
    expect(classificationMark("unidentified")).toBe("diamond");
  });

  it.each<TargetClassification>(["submarine", "surface_ship", "merchant_ship", "iceberg"])("種別 %s は空でない図形の名前を返す（色だけで区別しない）", (kind) => {
    expect(classificationMark(kind)).not.toBe("");
  });
});

describe("目標の選択（All-Pairs。3.5、AC-091）", () => {
  // 目標の数（1 / 2 / 重なり）× 押した位置（中心 / 12 px 内 / 12 px 外）× 指定中か（有 / 無）の全ペアを 9 行で覆う
  type Count = "one" | "two" | "overlap";
  type Press = "center" | "inside" | "outside";
  type Designated = "yes" | "no";
  const cases: ReadonlyArray<readonly [Count, Press, Designated]> = [
    ["one", "center", "no"],
    ["one", "inside", "yes"],
    ["one", "outside", "no"],
    ["two", "center", "yes"],
    ["two", "inside", "no"],
    ["two", "outside", "yes"],
    ["overlap", "center", "no"],
    ["overlap", "inside", "yes"],
    ["overlap", "outside", "yes"],
  ];

  it.each(cases)("AC-091 目標 %s、押す位置 %s、指定中 %s", async (count, where, designated) => {
    const { h, view, canvas } = setup();
    const near = estimate({ east: 1000, north: 0, course: 90, speed: 10 });
    const list = [contact(7, { bearing: 90, estimate: near, designated: designated === "yes" })];
    if (count === "two") list.push(contact(8, { bearing: 270, estimate: estimate({ east: -3000, north: 0 }) }));
    if (count === "overlap") list.push(contact(9, { bearing: 90, estimate: near }));
    h.emit(ntfTactical(list));
    await frame();

    const target = view.marks().find((m) => m.id === targetId(7));
    expect(target).toBeDefined();
    const dx = where === "center" ? 0 : where === "inside" ? 10 : 40;
    press(canvas, (target?.x ?? 0) + dx, target?.y ?? 0);

    if (where === "outside") {
      expect(h.sent).toEqual([]); // 12 px の外は当たりではない
      return;
    }
    expect(h.sent).toHaveLength(1);
    const sentCmd = h.sent[0];
    expect(sentCmd?.kind).toBe("designate_target");
    // 目標が重なったときは、どちらかを選ぶ（同じ位置なので近さは同じ）。そうでなければ 7
    const id = sentCmd?.kind === "designate_target" ? sentCmd.targetId : null;
    expect(count === "overlap" ? [7, 9] : [7]).toContain(id);
  });

  it("AC-091 すでに指定中の目標を押したときも CMD-07 を送る", async () => {
    const { h, view, canvas } = setup();
    h.emit(ntfTactical([contact(7, { estimate: estimate({ east: 500, north: 500 }), designated: true })]));
    await frame();
    const m = view.marks()[0];
    press(canvas, m?.x ?? 0, m?.y ?? 0);
    expect(h.sent).toEqual([{ kind: "designate_target", targetId: 7 }]);
  });

  it("2 つの目標が離れているとき、押した方の ID だけを送る", async () => {
    const { h, view, canvas } = setup();
    h.emit(ntfTactical([contact(7, { estimate: estimate({ east: 1000, north: 0 }) }), contact(8, { estimate: estimate({ east: -3000, north: 0 }) })]));
    await frame();
    const m8 = view.marks().find((m) => m.id === targetId(8));
    press(canvas, m8?.x ?? 0, m8?.y ?? 0);
    expect(h.sent).toEqual([{ kind: "designate_target", targetId: 8 }]);
  });

  it("目標の一覧のボタンを押すと、図の目標を押したときと同じ CMD-07 を送る", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(7), contact(8)]));
    listButtons()[1]?.click();
    expect(h.sent).toEqual([{ kind: "designate_target", targetId: 8 }]);
  });

  it("3.5 押した直後は、NTF-06 が届くまで指定中の表示を変えない（選んだつもりを持たない）", async () => {
    const { h, view, canvas } = setup();
    h.emit(ntfTactical([contact(7, { estimate: estimate({ east: 500, north: 0 }) })]));
    await frame();
    const m = view.marks()[0];
    press(canvas, m?.x ?? 0, m?.y ?? 0);
    await frame();
    expect(view.marks()[0]?.designated).toBe("not_designated");
    h.emit(ntfTactical([contact(7, { estimate: estimate({ east: 500, north: 0 }), designated: true })]));
    await frame();
    expect(view.marks()[0]?.designated).toBe("designated");
  });

  // 出典: INV-34（TargetId は不透明で、加工しない）。値域: 1 以上 1,000,000 以下の整数
  it("プロパティ[INV-34]: 押した目標の ID は、NTF-06 の ID をそのまま CMD-07 に載せる", () => {
    fc.assert(
      fc.property(fc.integer({ min: 1, max: 1_000_000 }), (id) => {
        const { h } = setup();
        h.emit(ntfTactical([contact(id)]));
        listButtons()[0]?.click();
        expect(h.sent).toEqual([{ kind: "designate_target", targetId: id }]);
      }),
      { numRuns: 25 },
    );
  });
});

describe("目標の一覧と図（3.5、INV-35）", () => {
  it("AC-041 探知中の目標を一覧に 1 件ずつボタンで出し、図にも記号を出す", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 1000, north: 0 }) }), contact(2)]));
    await frame();
    expect(listButtons()).toHaveLength(2);
    expect(view.marks().map((m) => m.id)).toEqual([targetId(1), targetId(2)]);
  });

  it("INV-35 探知を失った目標は、NTF-06 から消えた時点で図からも一覧からも消える", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(1), contact(2)]));
    h.emit(ntfTactical([contact(2)]));
    await frame();
    expect(listButtons()).toHaveLength(1);
    expect(view.marks().map((m) => m.id)).toEqual([targetId(2)]);
  });

  it("INV-34 再探知で同じ ID の目標が戻っても、同じ ID で一覧に出る（番号の並びから意味を読まない）", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(5)]));
    h.emit(ntfTactical([]));
    h.emit(ntfTactical([contact(5)]));
    expect(listButtons()).toHaveLength(1);
    listButtons()[0]?.click();
    expect(h.sent).toEqual([{ kind: "designate_target", targetId: 5 }]);
  });

  it("目標の ID が重複したときは、先の 1 つだけを使う", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(3, { bearing: 10 }), contact(3, { bearing: 200 })]));
    await frame();
    expect(listButtons()).toHaveLength(1);
    expect(view.marks()).toHaveLength(1);
  });

  // UX-V14: 目標の更新のたびにボタンを作り直すと、フォーカスが BODY に落ち、Tab で下令欄へ届かない（WCAG 2.1.1・2.4.3）
  it("UX-V14 目標の更新のあとも、フォーカスしていたボタンは同じ要素のまま残り、フォーカスを保つ", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(1), contact(2)]));
    const second = listButtons()[1];
    second?.focus();
    expect(document.activeElement).toBe(second);
    h.emit(ntfTactical([contact(1, { bearing: 40 }), contact(2, { bearing: 50, designated: true })]));
    h.emit(ntfTactical([contact(1), contact(2), contact(3)]));
    expect(listButtons()[1]).toBe(second);
    expect(document.activeElement).toBe(second);
  });

  it("UX-V14 フォーカスしていない目標のボタンも、更新で別の要素に置き換えない", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(1), contact(2)]));
    const before = listButtons();
    h.emit(ntfTactical([contact(1, { bearing: 100 }), contact(2, { bearing: 200 })]));
    expect(listButtons()).toEqual(before);
    listButtons().forEach((b, i) => expect(b).toBe(before[i]));
  });

  it("UX-V14 フォーカスした目標が消えたとき、同じ位置の次のボタンへフォーカスが移り、BODY にならない", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(1), contact(2), contact(3)]));
    listButtons()[1]?.focus();
    h.emit(ntfTactical([contact(1), contact(3)]));
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement).toBe(listButtons()[1]);
  });

  it("UX-V14 最後の目標が消えたときは、手前のボタンへ移る", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(1), contact(2)]));
    listButtons()[1]?.focus();
    h.emit(ntfTactical([contact(1)]));
    expect(document.activeElement).toBe(listButtons()[0]);
  });

  it("UX-V14 すべての目標が消えたときは、一覧の入れ物へ移り、BODY にならない", () => {
    const { h } = setup();
    h.emit(ntfTactical([contact(1)]));
    listButtons()[0]?.focus();
    h.emit(ntfTactical([]));
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement).toBe(document.getElementById("tactical-targets"));
  });

  it("UX-V14 目標のボタンは本物の button で、Enter・Space で押せる（ボタン本来の動作。下令のキーが奪わない）", () => {
    const { h } = setup();
    document.body.insertAdjacentHTML("beforeend", `<form id="orders"><button id="btn-ping" type="button">ピン</button></form>`);
    createOrderInput(h.client, h.client);
    h.emit(ntfTactical([contact(7)]));
    const b = listButtons()[0];
    expect(b?.tagName).toBe("BUTTON");
    expect(b?.disabled).toBe(false);
    expect(b?.tabIndex).toBeGreaterThanOrEqual(0);
    b?.focus();
    for (const code of ["Enter", "Space"]) {
      const down = new KeyboardEvent("keydown", { code, key: code === "Space" ? " " : "Enter", bubbles: true, cancelable: true });
      b?.dispatchEvent(down);
      expect(down.defaultPrevented, code).toBe(false); // ブラウザが click を起こせる
    }
    expect(h.sent).toEqual([]); // Space を ping として横取りしない
    b?.click(); // ブラウザが Enter・Space から起こす click と同じ
    expect(h.sent).toEqual([{ kind: "designate_target", targetId: 7 }]);
  });

  it("探知中の目標が 0 件でも、図と一覧は例外を投げずに空になる", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([]));
    await frame();
    expect(listButtons()).toHaveLength(0);
    expect(view.marks()).toEqual([]);
  });

  it("真方位が上: 推定位置が北の目標は自艦の記号（中心）より上、東の目標は右にある", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 0, north: 1500 }) }), contact(2, { estimate: estimate({ east: 1500, north: 0 }) })]));
    await frame();
    const [north, east] = [view.marks().find((m) => m.id === targetId(1)), view.marks().find((m) => m.id === targetId(2))];
    expect(north?.y).toBeLessThan(CENTER);
    expect(Math.abs((north?.x ?? 0) - CENTER)).toBeLessThan(1);
    expect(east?.x).toBeGreaterThan(CENTER);
    expect(Math.abs((east?.y ?? 0) - CENTER)).toBeLessThan(1);
  });

  it("推定位置の「なし」の目標は、位置を描かず、方位の向きの図の縁に記号を出す（estimated=false）", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(4, { bearing: 90, estimate: estimate(null) })]));
    await frame();
    const m = view.marks()[0];
    expect(m?.estimated).toBe("absent");
    expect(m?.x).toBeGreaterThan(CENTER + CENTER / 2); // 東（90°）の縁
    expect(Math.abs((m?.y ?? 0) - CENTER)).toBeLessThan(1);
  });

  it("推定位置が「あり」の目標は estimated=true", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(4, { estimate: estimate({ east: 100, north: 100 }) })]));
    await frame();
    expect(view.marks()[0]?.estimated).toBe("present");
  });

  it("縮尺: 推定の「あり」のいちばん遠い目標で段階が決まり、「なし」の目標は縮尺を決めない", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 3000, north: 4000 }) }), contact(2, { estimate: estimate(null) })]));
    await frame();
    expect(view.scaleStage()).toBe(2); // 5000 m ちょうどは段階 2 に収まる
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 6000, north: 0 }) })]));
    await frame();
    expect(view.scaleStage()).toBe(3);
  });

  it("縮尺: 小さくするのは 70% 以下になったときだけ（境界で行き来しない）", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 4500, north: 0 }) })]));
    await frame();
    expect(view.scaleStage()).toBe(2);
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 1500, north: 0 }) })]));
    await frame();
    expect(view.scaleStage()).toBe(2); // 1500 m > 2000 m の 70%（1400 m）
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 1400, north: 0 }) })]));
    await frame();
    expect(view.scaleStage()).toBe(1);
  });

  it("描き直しは、次の描画のときにまとめて 1 回（requestAnimationFrame）", () => {
    const { h } = setup();
    const raf = vi.spyOn(window, "requestAnimationFrame");
    h.emit(ntfTactical([contact(1)]));
    h.emit(ntfTelemetry());
    h.emit(ntfTactical([contact(1), contact(2)]));
    expect(raf).toHaveBeenCalledTimes(1);
  });
});

describe("魚雷とデコイの残り（weapon-stock。U-12、RL-05）", () => {
  it("NTF-06 の残りが届く前は、残りの表示を空にする（0 と書かない）", () => {
    setup();
    expect(stockText()).toBe("");
  });

  it("残りを「魚雷 {n}」「デコイ {n}」で出す", () => {
    const { h } = setup();
    h.emit(ntfTactical([], 3, 2));
    expect(stockText()).toContain("魚雷 3");
    expect(stockText()).toContain("デコイ 2");
  });

  it("残りが 0 のときは 0 と書き、残りがあるときとは見た目も変える（色だけに頼らない）", () => {
    const { h } = setup();
    h.emit(ntfTactical([], 0, 4));
    expect(stockText()).toContain("魚雷 0");
    const zeroHtml = document.getElementById("weapon-stock")?.innerHTML;
    h.emit(ntfTactical([], 4, 4));
    expect(document.getElementById("weapon-stock")?.innerHTML).not.toBe(zeroHtml);
  });

  it.each([0, 4])("境界値: 残り %p でも書く", (n) => {
    const { h } = setup();
    h.emit(ntfTactical([], n, n));
    expect(stockText()).toContain(`魚雷 ${n}`);
    expect(stockText()).toContain(`デコイ ${n}`);
  });
});

describe("任務の状態で図と一覧を空にする（3.5。W-17）", () => {
  const withTargets = (h: Harness): void => {
    h.emit(ntfTactical([contact(1, { estimate: estimate({ east: 100, north: 100 }) })], 2, 1));
  };

  it.each([
    ["任務なし（state が null）", null],
    ["終了", "ended"],
  ] as const)("任務の状態 %s になったら、目標の一覧・達成条件の場所・残りの表示を空にする", async (_label, state) => {
    const { h, view } = setup();
    h.emit(ntfTelemetry());
    withTargets(h);
    h.emit(ntfMissionState(state, state === null ? "return_to_selection" : "achieved"));
    await frame();
    expect(listButtons()).toHaveLength(0);
    expect(view.marks()).toEqual([]);
    expect(view.goalDrawn()).toBe("absent");
    expect(stockText()).toBe("");
  });

  it("一時停止中は目標の一覧と残りを残す", () => {
    const { h } = setup();
    withTargets(h);
    h.emit(ntfMissionState("paused", "pause_requested", 10));
    expect(listButtons()).toHaveLength(1);
    expect(stockText()).toContain("魚雷 2");
  });

  it("任務の状態の通知が届く前は、任務なしと同じに扱う（一覧は空）", () => {
    const { h } = setup({ inProgress: false });
    withTargets(h);
    expect(listButtons()).toHaveLength(0);
  });
});

describe("達成条件の場所（3.5。U-10）", () => {
  it("NTF-01 の goal と NTF-02 の position の両方が揃い、任務の海域が一覧にあれば描く", async () => {
    const { h, view } = setup();
    h.emit(ntfTelemetry({ position: pos(100, 200) }));
    await frame();
    expect(view.goalDrawn()).toBe("present");
  });

  it("自艦の位置（NTF-02 の position）がまだ無いときは描かない", async () => {
    const { view } = setup();
    await frame();
    expect(view.goalDrawn()).toBe("absent");
  });

  it("goal（NTF-01）がまだ無いときは描かない（コア未起動）", async () => {
    const { h, view } = setup({ ready: false });
    h.emit(ntfTelemetry());
    await frame();
    expect(view.goalDrawn()).toBe("absent");
  });

  it("任務の海域の ID が NTF-01 の一覧に無いときは描かない（例外も投げない）", async () => {
    const { h, view } = setup({ inProgress: false });
    h.emit(ntfMissionState("in_progress", "sortie", 0, must(toAreaId("area-zzz"))));
    h.emit(ntfTelemetry());
    await frame();
    expect(view.goalDrawn()).toBe("absent");
  });

  it("探知の有無によらず描く（目標が 0 件でも描く）", async () => {
    const { h, view } = setup();
    h.emit(ntfTactical([]));
    h.emit(ntfTelemetry());
    await frame();
    expect(view.goalDrawn()).toBe("present");
  });
});

describe("WH-07 描画面と要素の異常", () => {
  it("2D の文脈を得られないときは、例外を投げず何も描かない", () => {
    document.body.innerHTML = `<canvas id="tactical-canvas"></canvas><div id="tactical-targets"></div><div id="weapon-stock"></div>`;
    const canvas = document.getElementById("tactical-canvas") as HTMLCanvasElement;
    vi.spyOn(canvas, "getContext").mockReturnValue(null);
    const h = makeHarness();
    expect(() => {
      createTacticalView(h.client, h.client, canvas);
      h.emit(ntfMissionState("in_progress", "sortie"));
      h.emit(ntfTactical([contact(1)]));
      h.emit(ntfTelemetry());
    }).not.toThrow();
  });

  it("目標の一覧・残りの要素が無くても、例外を投げない", () => {
    document.body.innerHTML = `<canvas id="tactical-canvas"></canvas>`;
    const canvas = document.getElementById("tactical-canvas") as HTMLCanvasElement;
    vi.spyOn(canvas, "getContext").mockReturnValue(fakeContext() as never);
    const h = makeHarness();
    createTacticalView(h.client, h.client, canvas);
    expect(() => {
      h.emit(ntfMissionState("in_progress", "sortie"));
      h.emit(ntfTactical([contact(1)]));
    }).not.toThrow();
  });

  it("想定外の種別が来ても、汎用の記号で描いて例外を投げない（検証を通らない値を直接渡す）", () => {
    document.body.innerHTML = `<canvas id="tactical-canvas"></canvas><div id="tactical-targets"></div><div id="weapon-stock"></div>`;
    const canvas = document.getElementById("tactical-canvas") as HTMLCanvasElement;
    vi.spyOn(canvas, "getContext").mockReturnValue(fakeContext() as never);
    const bus = fakeSubscriber();
    createTacticalView(bus, makeHarness().client, canvas);
    bus.emit(ntfMissionState("in_progress", "sortie"));
    expect(() => bus.emit({ ...ntfTactical([]), contacts: [{ ...contact(1), classification: "ufo" }] })).not.toThrow();
  });
});
