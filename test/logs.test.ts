// The record of what this build reads of the logs of the conformance suite (conformance/spec/logs.jsonl), which the
// reader of the build in Rust is held to (docs/foundation-roadmap.md, step B5), is what it reads today: a change of
// the reading of a log, or of the logs, writes it again, with `bun scripts/logs.ts`.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { LOGS, logsRecord } from "../scripts/logs.ts";

test("the record of what the logs read as is current", () => {
  const written = readFileSync(LOGS, "utf8").replaceAll("\r\n", "\n");
  const now = logsRecord();
  const lines = written.split("\n");
  const differs = now.split("\n").find((line, i) => line !== lines[i]) ?? null;
  expect({ current: written === now, first: differs?.slice(0, 300) ?? null }).toEqual({ current: true, first: null });
}, 60_000);
