/** 容量を超えたら古いものから捨てる固定長のバッファ。 */
export class RingBuffer<T> {
  private items: T[] = [];

  constructor(private readonly capacity: number) {
    if (!Number.isInteger(capacity) || capacity < 1) {
      throw new RangeError("capacity は 1 以上の整数");
    }
  }

  push(item: T): void {
    this.items.push(item);
    if (this.items.length > this.capacity) {
      this.items.splice(0, this.items.length - this.capacity);
    }
  }

  /** 古い順の読み取り専用コピー。 */
  toArray(): readonly T[] {
    return this.items.slice();
  }

  get length(): number {
    return this.items.length;
  }
}
