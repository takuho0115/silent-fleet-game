// テスト用の共有部品（テストではない）。Web Audio の AudioContext・AudioNode の「何を呼んでもよい」偽物。
// 呼び出しを記録せず、例外も投げない。再生の中身ではなく、C-26〜C-30 の制御（何を取得し、何を開始し、何を通知したか）を確かめるテストで使う。
// 担当は TS の tests。

/** どのプロパティを読んでも、どの関数を呼んでも、同じ種類の偽物を返す。`then` は持たない（await しても止まらない）。 */
export function lenient(): never {
  const target = function lenientTarget(): void {} as unknown as object;
  const store = new Map<PropertyKey, unknown>();
  return new Proxy(target, {
    get(_t, prop): unknown {
      if (prop === "then") return undefined;
      if (store.has(prop)) return store.get(prop);
      const child: unknown = lenient();
      store.set(prop, child);
      return child;
    },
    set(_t, prop, value): boolean {
      store.set(prop, value);
      return true;
    },
    apply(): unknown {
      return lenient();
    },
    construct(): object {
      return lenient() as unknown as object;
    },
  }) as never;
}
