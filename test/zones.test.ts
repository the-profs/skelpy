// The names of the time zones (crates/skelpy-core/data/zones.txt), which the build in Rust reads: each is one the
// calendar knows, and each the calendar lists is there. `bun scripts/zones.ts` writes it again.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { knownZone } from "../src/runtime/calendar.ts";
import { ZONES } from "../scripts/zones.ts";

const listed = readFileSync(ZONES, "utf8").trim().split("\n");

test("each zone listed is one the calendar knows", () => {
  expect(listed.filter((name) => !knownZone(name))).toEqual([]);
});

test("each zone the calendar lists is listed", () => {
  const all = new Set(listed);
  expect(Intl.supportedValuesOf("timeZone").filter((name) => !all.has(name))).toEqual([]);
});

test("a zone is read without regard to case, and an offset is one", () => {
  expect(knownZone("europe/rome")).toBe(true);
  expect(["+01:00", "-05:30", "+0100", "+01", "-00:00"].every(knownZone)).toBe(true);
  expect(["+24:00", "+23:60", "+1", "+01:0", "+01:00:00", " +01:00", "Z"].some(knownZone)).toBe(false);
});
