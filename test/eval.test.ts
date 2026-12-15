// The record of what the evaluator gives (conformance/spec/eval.jsonl), which the virtual machine of the build in
// Rust is held to (docs/foundation-roadmap.md, step B4), is what this evaluator gives today: a change of the
// evaluator or of the cases writes it again, with `bun scripts/eval.ts`.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { EVAL, evalRecord } from "../scripts/eval.ts";

test("the record of what the evaluator gives is current", () => {
  const written = readFileSync(EVAL, "utf8").replaceAll("\r\n", "\n");
  const now = evalRecord();
  const lines = written.split("\n");
  const differs = now.split("\n").find((line, i) => line !== lines[i]) ?? null;
  expect({ current: written === now, first: differs?.slice(0, 300) ?? null }).toEqual({ current: true, first: null });
}, 60_000);
