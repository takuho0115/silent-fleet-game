import { describe, expect, it } from "vitest";
import { startsWithAscii } from "./assets";

function bytes(s: string): ArrayBuffer {
  return new TextEncoder().encode(s).buffer as ArrayBuffer;
}

describe("startsWithAscii", () => {
  it("先頭バイトが一致すれば true", () => {
    expect(startsWithAscii(bytes("RIFF....sfbk"), "RIFF")).toBe(true);
  });
  it("index.html が返ってきた場合は false", () => {
    expect(startsWithAscii(bytes("<!doctype html>"), "RIFF")).toBe(false);
  });
  it("短すぎるデータは false", () => {
    expect(startsWithAscii(bytes("RI"), "RIFF")).toBe(false);
  });
});
