// The record of what the runtime does with the programs of the cases (conformance/spec/world.jsonl), which the
// runtime of the build in Rust is held to (docs/foundation-roadmap.md, step B6), is what this runtime does today: a
// change of the runtime, of what a window is sent, or of the cases writes it again, with `bun scripts/world.ts`.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { WORLD, worldRecord } from "../scripts/world.ts";

test("the record of what the runtime does is current", () => {
  const written = readFileSync(WORLD, "utf8").replaceAll("\r\n", "\n");
  const now = worldRecord();
  const lines = written.split("\n");
  const differs = now.split("\n").find((line, i) => line !== lines[i]) ?? null;
  expect({ current: written === now, first: differs?.slice(0, 300) ?? null }).toEqual({ current: true, first: null });
}, 120_000);
