// 下令欄の文字列の読み取り（web-hud 2.1.1）。純粋関数で、範囲は見ない（RL-01）。

import { toFinite } from "./values";
import type { Finite } from "./values";

/** 下令欄に打たれた文字列。長さ 0〜16 文字（コードポイント数。入力欄の maxlength）。 */
export type OrderInputText = string & { readonly __brand: "OrderInputText" };

const MAX_LENGTH = 16;

export function toOrderInputText(raw: string): OrderInputText | null {
  return [...raw].length <= MAX_LENGTH ? (raw as OrderInputText) : null;
}

/** 項目の読み取り結果。値の中身（0 や NaN）で種類を見分けない（RL-05）。 */
export type ParsedOrderField =
  | { readonly kind: "blank" }
  | { readonly kind: "number"; readonly value: Finite }
  | { readonly kind: "not_numeric" };

// 符号・整数部・小数部だけ。指数・16 進・桁区切りは数値の書き方に含まない。
const NUMBER_PATTERN = /^[+-]?(?:\d+\.?\d*|\.\d+)$/;

export function parseOrderValue(text: OrderInputText): ParsedOrderField {
  // 全角の数字・記号は半角にそろえる（日本語入力のまま打たれても数値として扱う）。
  const normalized: string = text.normalize("NFKC").trim();
  if (normalized === "") return { kind: "blank" };
  if (!NUMBER_PATTERN.test(normalized)) return { kind: "not_numeric" };
  const finite: Finite | null = toFinite(Number(normalized));
  if (finite === null) return { kind: "not_numeric" };
  // -0 を 0 にそろえる。
  return { kind: "number", value: (finite + 0) as Finite };
}
