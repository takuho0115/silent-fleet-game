// 無線ログの直近 50 件に使う RingBuffer（web/logic/ringBuffer.ts）のテスト。担当は web-hud（C-23）。
// 出典: docs/detailed-design/web-hud.md 3.3（上限は 50 件の定数 1 つで、RingBuffer を引き継ぐ）、AC-032。
// 既存のプロトタイプのテスト（logic.test.ts）の RingBuffer の部分は、ここへ取り込んだ。

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import { RingBuffer } from "./ringBuffer";

describe("RingBuffer（AC-032）", () => {
  it("50 件ちょうどは全部残る（境界値）", () => {
    const buf = new RingBuffer<number>(50);
    for (let i = 0; i < 50; i++) buf.push(i);
    expect(buf.toArray()).toHaveLength(50);
    expect(buf.toArray()[0]).toBe(0);
  });

  it("51 件目で最も古い 1 件が消え、直近 50 件を残す", () => {
    const buf = new RingBuffer<number>(50);
    for (let i = 0; i < 51; i++) buf.push(i);
    const arr = buf.toArray();
    expect(arr).toHaveLength(50);
    expect(arr[0]).toBe(1);
    expect(arr[49]).toBe(50);
  });

  it("容量を超えたら古い順に捨てる", () => {
    const b = new RingBuffer<number>(3);
    for (let i = 1; i <= 5; i++) b.push(i);
    expect(b.toArray()).toEqual([3, 4, 5]);
    expect(b.length).toBe(3);
  });

  it("空の状態から 1 件入れると 1 件になる", () => {
    const buf = new RingBuffer<string>(50);
    expect(buf.toArray()).toEqual([]);
    expect(buf.length).toBe(0);
    buf.push("a");
    expect(buf.toArray()).toEqual(["a"]);
  });

  it("toArray は読み取り専用のコピーで、変えても内部に影響しない", () => {
    const buf = new RingBuffer<number>(3);
    buf.push(1);
    (buf.toArray() as number[]).push(99);
    expect(buf.toArray()).toEqual([1]);
  });

  it.each([0, -1, 1.5, Number.NaN])("異常系: 容量 %p の生成は RangeError で拒否する", (cap) => {
    expect(() => new RingBuffer<number>(cap)).toThrow(RangeError);
  });

  it("容量 1 は最後の 1 件だけを残す（境界値）", () => {
    const buf = new RingBuffer<number>(1);
    buf.push(1);
    buf.push(2);
    expect(buf.toArray()).toEqual([2]);
  });

  // 値域: 容量 1〜60、追加の件数 0〜200
  it("プロパティ: 任意の容量・件数で、残るのは直近 min(件数, 容量) 件で順序は保たれる", () => {
    fc.assert(
      fc.property(fc.integer({ min: 1, max: 60 }), fc.integer({ min: 0, max: 200 }), (cap, n) => {
        const buf = new RingBuffer<number>(cap);
        for (let i = 0; i < n; i++) buf.push(i);
        const expected = Array.from({ length: Math.min(n, cap) }, (_, k) => n - Math.min(n, cap) + k);
        expect(buf.toArray()).toEqual(expected);
        expect(buf.length).toBe(expected.length);
      }),
    );
  });
});
