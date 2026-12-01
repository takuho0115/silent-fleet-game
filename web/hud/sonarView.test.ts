// @vitest-environment jsdom
// C-24 ソナー表示（web-hud）のテスト。ウォーターフォールを Canvas 2D に描く。
// 出典: docs/detailed-design/web-hud.md 3.4（表示の規則）、2.2（NTF-02・NTF-05・NTF-07）、WH-07。関連 AC: AC-038・AC-039（FR-013・FR-015）、AC-102（一時停止）。
//
// 描画は 2D の文脈の偽物（インターフェイスに対するモック）で見る。プロトタイプ（web/hud/sonarCanvas.ts）の描き方を引き継ぐ:
// 既存の内容を drawImage で 1 行下へ送り、createImageData(幅, 1) で作った 1 行を putImageData(行, 0, 0) で上端に置く。
// 実装が足す公開物（このテストが仕様）:
//   web/hud/sonarView.ts:
//     brightnessFromNoise(noise: NoiseLevel): number    雑音が大きいほど明るい（単調非減少）。ばらつきは含まない
//     createSonarView(subscriber, canvas: HTMLCanvasElement): { advance(elapsed: Milliseconds): void }
//       advance は、経過した時間ぶんの行を足す（80 ミリ秒に 1 行。1 回に足す行は最大 20 行）。
//       生成のとき 80 ミリ秒ごとの繰り返しを始め、その各回が advance(80) に当たる（タイマー経由の経路は別のテストで確かめる）。

import { describe, it, expect, vi, afterEach } from "vitest";
import fc from "fast-check";
import { brightnessFromNoise, createSonarView } from "./sonarView";
import { makeHarness, must, ntfMissionState, ntfPing, ntfTelemetry } from "../testing/bridge";
import type { Harness } from "../testing/bridge";
import { toMilliseconds, toNoiseLevel } from "../logic/values";
import type { Milliseconds } from "../logic/values";

const ms = (n: number): Milliseconds => must(toMilliseconds(n));

const WIDTH = 300;

interface FakeCtx {
  readonly ctx: CanvasRenderingContext2D;
  /** putImageData で置かれた行ごとの、各画素の明るさ（R・G・B の最大）。 */
  readonly rows: number[][];
  readonly shifts: () => number;
}

function makeCanvas(withContext: boolean): { canvas: HTMLCanvasElement; fake: FakeCtx | null } {
  if (!withContext) {
    return { canvas: { width: WIDTH, height: 200, getContext: vi.fn(() => null) } as unknown as HTMLCanvasElement, fake: null };
  }
  const rows: number[][] = [];
  let shifts = 0;
  const ctx = {
    fillStyle: "",
    fillRect: vi.fn(),
    drawImage: vi.fn(() => {
      shifts += 1;
    }),
    createImageData: (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h }),
    putImageData: (img: { data: Uint8ClampedArray; width: number }) => {
      const row: number[] = [];
      for (let x = 0; x < img.width; x++) row.push(Math.max(img.data[x * 4] ?? 0, img.data[x * 4 + 1] ?? 0, img.data[x * 4 + 2] ?? 0));
      rows.push(row);
    },
  } as unknown as CanvasRenderingContext2D;
  const canvas = { width: WIDTH, height: 200, getContext: vi.fn(() => ctx) } as unknown as HTMLCanvasElement;
  return { canvas, fake: { ctx, rows, shifts: () => shifts } };
}

function setup(opts: { inProgress?: boolean; withContext?: boolean } = {}): { h: Harness; view: ReturnType<typeof createSonarView>; fake: FakeCtx } {
  const { canvas, fake } = makeCanvas(opts.withContext ?? true);
  const h = makeHarness();
  const view = createSonarView(h.client, canvas);
  if (opts.inProgress ?? true) h.emit(ntfMissionState("in_progress", "sortie"));
  if (fake === null) throw new Error("文脈なしの確認は setupWithoutContext を使う");
  return { h, view, fake };
}

const mean = (xs: readonly number[]): number => xs.reduce((a, b) => a + b, 0) / Math.max(1, xs.length);
const rowMean = (row: readonly number[]): number => mean(row);
const rowMin = (row: readonly number[]): number => Math.min(...row);
const isLine = (row: readonly number[]): boolean => rowMin(row) >= 250;

afterEach(() => {
  vi.useRealTimers();
});

describe("背景の明るさ（AC-038）", () => {
  const n = (v: number) => must(toNoiseLevel(v));

  it("雑音 0 は最も暗く、雑音 1 は最も明るい（境界値）", () => {
    expect(brightnessFromNoise(n(0))).toBeLessThan(brightnessFromNoise(n(0.5)));
    expect(brightnessFromNoise(n(1))).toBeGreaterThan(brightnessFromNoise(n(0.5)));
  });

  // 異常系: 0〜1 の外の値は C-20 が捨てているが、WH-07 のため例外を投げない
  it.each([-0.1, 1.2, Number.NaN])("範囲外の雑音 %p でも例外を投げない（WH-07）", (v) => {
    expect(() => brightnessFromNoise(v as never)).not.toThrow();
  });

  // 出典: AC-038 の単調性。値域: 雑音 0〜1
  it("プロパティ: 雑音 a ≤ b なら、明るさは a のほうが b 以下（単調非減少）", () => {
    fc.assert(
      fc.property(fc.double({ min: 0, max: 1, noNaN: true }), fc.double({ min: 0, max: 1, noNaN: true }), (a, b) => {
        expect(brightnessFromNoise(n(Math.min(a, b)))).toBeLessThanOrEqual(brightnessFromNoise(n(Math.max(a, b))));
      }),
    );
  });
});

describe("流れ・発信の線・一時停止（AC-038・AC-039・AC-102）: All-Pairs", () => {
  // 3 パラメータ（任務の状態 3 × 発信の通知 3 × 経過時間 3）の全ペアを 9 行で覆う
  type Mission = "in_progress" | "paused" | "none";
  type Ping = "sent" | "echo" | "none";
  type Gap = "one_row" | "several_rows" | "huge";
  const cases: ReadonlyArray<readonly [Mission, Ping, Gap]> = [
    ["in_progress", "sent", "one_row"],
    ["in_progress", "echo", "several_rows"],
    ["in_progress", "none", "huge"],
    ["paused", "sent", "huge"],
    ["paused", "echo", "one_row"],
    ["paused", "none", "several_rows"],
    ["none", "sent", "several_rows"],
    ["none", "echo", "huge"],
    ["none", "none", "one_row"],
  ];
  const gapMs: Record<Gap, number> = { one_row: 80, several_rows: 80 * 5, huge: 80 * 500 };

  it.each(cases)("任務 %s、発信 %s、経過 %s", (mission, ping, gap) => {
    const { h, view, fake } = setup({ inProgress: false });
    if (mission === "in_progress") h.emit(ntfMissionState("in_progress", "sortie"));
    if (mission === "paused") h.emit(ntfMissionState("paused", "pause_requested"));
    if (mission === "none") h.emit(ntfMissionState(null, "return_to_selection"));
    if (ping !== "none") h.emit(ntfPing(ping));
    const before = fake.rows.length;
    view.advance(ms(gapMs[gap]));
    const added = fake.rows.slice(before);

    if (mission !== "in_progress") {
      expect(added).toHaveLength(0); // 任務の時計に合わせる。進行中でなければ行を足さない
      return;
    }
    // 進行中: 経過した時間ぶんの行を足す。1 回に足す行は最大 20 行
    const expectedRows = gap === "one_row" ? 1 : gap === "several_rows" ? 5 : 20;
    expect(added).toHaveLength(expectedRows);
    const lines = added.filter(isLine);
    if (ping === "sent") expect(lines.length).toBe(Math.min(2, expectedRows)); // AC-039 発信の線は次に足す 2 行（足す行が 1 行なら 1 行）
    else expect(lines).toHaveLength(0); // 反響・なしでは線を出さない
  });
});

describe("流れの規則（3.4）", () => {
  it("AC-038 行を足すたびに、既存の内容を 1 行ぶん下へ送る", () => {
    const { view, fake } = setup();
    view.advance(ms(80 * 3));
    expect(fake.shifts()).toBe(3);
    expect(fake.rows).toHaveLength(3);
  });

  it("経過が 80 ミリ秒に満たないときは行を足さず、端数は次に持ち越す", () => {
    const { view, fake } = setup();
    view.advance(ms(50));
    expect(fake.rows).toHaveLength(0);
    view.advance(ms(50));
    expect(fake.rows).toHaveLength(1);
  });

  it("1 回に足す行は最大 20 行で止める（境界値 20・21 行ぶん）", () => {
    const a = setup();
    a.view.advance(ms(80 * 20));
    expect(a.fake.rows).toHaveLength(20);
    const b = setup();
    b.view.advance(ms(80 * 21));
    expect(b.fake.rows).toHaveLength(20);
  });

  it("AC-102 再開したら続ける（一時停止の間に足した行は 0、再開後は足す）", () => {
    const { h, view, fake } = setup();
    h.emit(ntfMissionState("paused", "pause_requested", 5));
    view.advance(ms(800));
    expect(fake.rows).toHaveLength(0);
    h.emit(ntfMissionState("in_progress", "resume", 5));
    view.advance(ms(80));
    expect(fake.rows).toHaveLength(1);
  });

  it("タイマーで自動的に流れる（80 ミリ秒ごと）", () => {
    vi.useFakeTimers();
    const { fake } = setup();
    vi.advanceTimersByTime(80 * 4);
    expect(fake.rows.length).toBeGreaterThanOrEqual(3);
    expect(fake.rows.length).toBeLessThanOrEqual(4);
  });
});

describe("背景の明るさと発信の線（AC-038・AC-039）", () => {
  it("AC-038 放射雑音が大きいほど、足す行は明るい", () => {
    const quiet = setup();
    quiet.h.emit(ntfTelemetry({ noise: 0 }));
    quiet.view.advance(ms(80 * 20));
    const loud = setup();
    loud.h.emit(ntfTelemetry({ noise: 1 }));
    loud.view.advance(ms(80 * 20));
    expect(mean(loud.fake.rows.map(rowMean))).toBeGreaterThan(mean(quiet.fake.rows.map(rowMean)));
  });

  it("AC-038 同じ雑音でも行ごとにばらつく（流れて見えるように）", () => {
    const { h, view, fake } = setup();
    h.emit(ntfTelemetry({ noise: 0.5 }));
    view.advance(ms(80 * 20));
    const means = new Set(fake.rows.map((r) => Math.round(rowMean(r))));
    expect(means.size).toBeGreaterThan(1);
  });

  it("AC-039 発信の線は、最も雑音の大きい背景の行より明るく、全幅にわたる", () => {
    const { h, view, fake } = setup();
    h.emit(ntfTelemetry({ noise: 1 }));
    view.advance(ms(80 * 20));
    const backgroundMax = Math.max(...fake.rows.flat());
    h.emit(ntfPing("sent"));
    fake.rows.length = 0;
    view.advance(ms(80 * 3));
    const [first, second, third] = fake.rows;
    expect(first?.length).toBe(WIDTH);
    expect(rowMin(first ?? [])).toBeGreaterThan(backgroundMax);
    expect(rowMin(second ?? [])).toBeGreaterThan(backgroundMax);
    expect(third && isLine(third)).toBe(false); // 線は 2 行で終わる
  });

  it("AC-039 発信を 2 回続けて受けても、線は次の 2 行（積み重ねない）", () => {
    const { h, view, fake } = setup();
    h.emit(ntfPing("sent"));
    h.emit(ntfPing("sent"));
    view.advance(ms(80 * 5));
    expect(fake.rows.filter(isLine)).toHaveLength(2);
  });

  it("AC-039 反響では線を出さない", () => {
    const { h, view, fake } = setup();
    h.emit(ntfPing("echo"));
    view.advance(ms(80 * 5));
    expect(fake.rows.filter(isLine)).toHaveLength(0);
  });

  it("一時停止の間に受けた発信は、再開後の次の行を線にする（受けた通知を落とさない）", () => {
    const { h, view, fake } = setup();
    h.emit(ntfMissionState("paused", "pause_requested", 3));
    h.emit(ntfPing("sent"));
    view.advance(ms(800));
    expect(fake.rows).toHaveLength(0);
    h.emit(ntfMissionState("in_progress", "resume", 3));
    view.advance(ms(160));
    expect(fake.rows.filter(isLine)).toHaveLength(2);
  });
});

describe("描画面の異常（WH-07）", () => {
  it("2D の文脈を得られないときは、例外を投げずに何も描かない", () => {
    const { canvas } = makeCanvas(false);
    const h = makeHarness();
    expect(() => {
      const view = createSonarView(h.client, canvas);
      h.emit(ntfMissionState("in_progress", "sortie"));
      h.emit(ntfTelemetry({ noise: 0.5 }));
      h.emit(ntfPing("sent"));
      view.advance(ms(80));
    }).not.toThrow();
  });
});
