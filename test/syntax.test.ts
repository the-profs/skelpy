// The record of what the parser reads (conformance/spec/syntax.jsonl), which the parser of the build in Rust is held
// to (docs/foundation-roadmap.md, step B2), is what this parser reads today: a change of the parser or of the cases
// writes it again, with `bun scripts/syntax.ts`.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { SYNTAX, syntaxRecord } from "../scripts/syntax.ts";

test("the record of what the parser reads is current", () => {
  const written = readFileSync(SYNTAX, "utf8").replaceAll("\r\n", "\n");
  const now = syntaxRecord();
  const lines = written.split("\n");
  const differs = now.split("\n").find((line, i) => line !== lines[i]) ?? null;
  expect({ current: written === now, first: differs?.slice(0, 300) ?? null }).toEqual({ current: true, first: null });
}, 60_000);
