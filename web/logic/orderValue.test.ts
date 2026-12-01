// 下令欄の文字列の読み取り（parseOrderValue）と OrderInputText の生成関数のテスト。担当は web-hud（C-22）。
// 出典: docs/detailed-design/web-hud.md 2.1.1（下令欄の送り方）、3.1（OrderInputText: 0〜16 文字）、3.2（parseOrderValue は純粋関数で web/logic/ に置く）、FR-004 AC-018。
//
// 実装が足す公開物（このテストが仕様。置き場所のファイル名は設計に無いため、設計の曖昧さとして返却に挙げる）:
//   web/logic/orderValue.ts:
//     toOrderInputText(raw: string): OrderInputText | null        0〜16 文字（コードポイント数）。超えれば null
//     parseOrderValue(text: OrderInputText): ParsedOrderField
//     ParsedOrderField = { kind: "blank" } | { kind: "number"; value: Finite } | { kind: "not_numeric" }

import { describe, it, expect } from "vitest";
import fc from "fast-check";
import { parseOrderValue, toOrderInputText } from "./orderValue";
import type { OrderInputText } from "./orderValue";

function text(raw: string): OrderInputText {
  const t = toOrderInputText(raw);
  if (t === null) throw new Error("テストの前提の値を作れなかった");
  return t;
}

describe("toOrderInputText（長さ 0〜16 の境界）", () => {
  it("0 文字（空）と 16 文字は作れる", () => {
    expect(toOrderInputText("")).not.toBeNull();
    expect(toOrderInputText("1".repeat(16))).not.toBeNull();
  });

  it("17 文字は作れない（null）", () => {
    expect(toOrderInputText("1".repeat(17))).toBeNull();
  });

  it("全角文字も 1 文字と数える（16 文字の全角は作れ、17 文字は作れない）", () => {
    expect(toOrderInputText("１".repeat(16))).not.toBeNull();
    expect(toOrderInputText("１".repeat(17))).toBeNull();
  });
});

describe("parseOrderValue（AC-018。2.1.1 の表）", () => {
  it.each(["", "   ", "\t", "　"])("空欄（前後の空白だけ。%j）は「空欄」", (raw) => {
    expect(parseOrderValue(text(raw))).toEqual({ kind: "blank" });
  });

  // 範囲は見ない（RL-01。丸めと拒否はコア）。720 も -50 も数値
  it.each([
    ["130", 130],
    ["-10", -10],
    ["+5", 5],
    ["720", 720],
    ["0", 0],
    ["12.5", 12.5],
    [".5", 0.5],
    ["  130  ", 130],
    ["9999999999999999", 9999999999999999],
  ])("数値の書き方 %j は数値 %p", (raw, value) => {
    expect(parseOrderValue(text(raw))).toEqual({ kind: "number", value });
  });

  // 全角の数字・記号は NFKC で半角にそろえる
  it.each([
    ["１３０", 130],
    ["－５", -5],
    ["１２．５", 12.5],
    ["　１３０　", 130],
  ])("全角 %j は半角にそろえて数値 %p", (raw, value) => {
    expect(parseOrderValue(text(raw))).toEqual({ kind: "number", value });
  });

  // 数値の書き方でないもの（指数・16 進・桁区切り・文字混じり・有限にならないもの）は「数値でない」
  it.each(["abc", "12abc", "1e999", "1e3", "0x1F", "1,000", "NaN", "Infinity", "-Infinity", "-", ".", "+", "1.2.3", "--5", "1 2"])(
    "数値の書き方でない %j は「数値でない」",
    (raw) => {
      expect(parseOrderValue(text(raw))).toEqual({ kind: "not_numeric" });
    },
  );

  // 値の中身で種類を見分けない（0 は空欄ではない。RL-05）
  it("0 は「空欄」ではなく数値 0", () => {
    expect(parseOrderValue(text("0")).kind).toBe("number");
  });

  it("空欄と「数値でない」を見分ける（type=number にしない理由）", () => {
    expect(parseOrderValue(text("")).kind).toBe("blank");
    expect(parseOrderValue(text("abc")).kind).toBe("not_numeric");
  });
});

describe("parseOrderValue のプロパティ（出典: 2.1.1）", () => {
  // 値域: 任意の 16 文字以下の文字列
  it("任意の文字列で例外を投げず、数値と読んだ値は常に有限", () => {
    fc.assert(
      fc.property(fc.string({ maxLength: 16 }), (raw) => {
        const t = toOrderInputText(raw);
        if (t === null) return; // 16 文字を超えるものはここでは作れない（コードポイント数の数え方の違い）
        const r = parseOrderValue(t);
        if (r.kind === "number") expect(Number.isFinite(r.value)).toBe(true);
      }),
    );
  });

  // 値域: 絶対値が 10^7 未満の整数。書いたとおりの値に読む（往復）
  it("任意の整数を書いたとおりに読む", () => {
    fc.assert(
      fc.property(fc.integer({ min: -9_999_999, max: 9_999_999 }), (n) => {
        expect(parseOrderValue(text(String(n)))).toEqual({ kind: "number", value: n });
      }),
    );
  });

  // 値域: 空白（半角・全角）の数 0〜4
  it("前後の空白の数によらず、結果は変わらない", () => {
    fc.assert(
      fc.property(fc.constantFrom("12.5", "abc", "", "-3"), fc.nat(4), fc.nat(4), (core, left, right) => {
        const padded = " ".repeat(left) + core + "　".repeat(right);
        expect(parseOrderValue(text(padded))).toEqual(parseOrderValue(text(core)));
      }),
    );
  });
});
