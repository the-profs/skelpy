// The record of what a log holds of each record of each program of the cases (conformance/spec/schema.jsonl), which the
// build in Rust is held to (docs/foundation-roadmap.md, step B6), is what this build says today: a change of the
// schema, of the parser, of the checker, or of the cases writes it again, with `bun scripts/schema.ts`.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { SCHEMA, schemaRecord } from "../scripts/schema.ts";

test("the record of the schema of each program is current", () => {
  const written = readFileSync(SCHEMA, "utf8").replaceAll("\r\n", "\n");
  const now = schemaRecord();
  const lines = written.split("\n");
  const differs = now.split("\n").find((line, i) => line !== lines[i]) ?? null;
  expect({ current: written === now, first: differs?.slice(0, 300) ?? null }).toEqual({ current: true, first: null });
}, 60_000);
