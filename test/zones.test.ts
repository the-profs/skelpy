// The names of the time zones (crates/skelpy-core/data/zones.txt), which both builds read: each is one the calendar
// of this system knows, and each it lists is there, but those some system does not know. `bun scripts/zones.ts` writes
// it again.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { knownZone, systemZone } from "../src/runtime/calendar.ts";
import { NOT_EVERYWHERE, ZONES } from "../scripts/zones.ts";

const listed = readFileSync(ZONES, "utf8").trim().split("\n");

test("each zone listed is one the calendar knows", () => {
  expect(listed.filter((name) => !systemZone(name))).toEqual([]);
});

test("each zone the calendar lists is listed", () => {
  const all = new Set(listed);
  expect(Intl.supportedValuesOf("timeZone").filter((name) => !all.has(name) && !NOT_EVERYWHERE.has(name))).toEqual([]);
});

test("a zone some system does not know is not one a program may name, on any system", () => {
  expect([...NOT_EVERYWHERE].some(knownZone)).toBe(false);
});

test("a zone is read without regard to case, and an offset is one", () => {
  expect(knownZone("europe/rome")).toBe(true);
  expect(["+01:00", "-05:30", "+0100", "+01", "-00:00"].every(knownZone)).toBe(true);
  expect(["+24:00", "+23:60", "+1", "+01:0", "+01:00:00", " +01:00", "Z"].some(knownZone)).toBe(false);
});
