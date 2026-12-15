// The bytes of a value (docs/spec/values.md): each example of conformance/spec/values.json is read back as the value
// it was written from and written again to the same bytes, and each of its refused bytes is refused. The runner of
// the conformance suite reads the same examples with a reader of its own, so the two agree with the specification.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "fs";
import { join } from "path";
import { decode, encode } from "../src/value/codec.ts";

const spec = JSON.parse(readFileSync(join(import.meta.dir, "../conformance/spec/values.json"), "utf8")) as { values: { text: string; hex: string }[]; refused: { why: string; hex: string }[] };
const bytes = (hex: string) => Uint8Array.from(Buffer.from(hex, "hex"));

describe("the bytes of a value", () => {
  test("every kind is read back and written again to the same bytes", () => {
    expect(spec.values.length).toBeGreaterThan(20);
    for (const example of spec.values) expect(Buffer.from(encode(decode(bytes(example.hex)))).toString("hex")).toBe(example.hex);
  });

  test("bytes that are not a value are refused, and not guessed at", () => {
    for (const example of spec.refused) expect(() => decode(bytes(example.hex)), example.why).toThrow();
  });

  test("a bool written with a byte that is not 1 reads as false", () => {
    expect(decode(bytes("0102"))).toEqual({ t: "bool", v: false });
  });
});
