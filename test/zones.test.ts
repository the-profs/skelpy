// The names of the time zones (crates/skelpy-core/data/zones.txt), which both builds read: each is one the calendar
// of this system knows, and each it lists is there, but those some system does not know. `bun scripts/zones.ts` writes
// it again.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { knownZone, systemZone } from "../src/runtime/calendar.ts";
import { NOT_EVERYWHERE, OFFSETS, ZONES } from "../scripts/zones.ts";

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

test("the offsets of each zone listed are in the table the calendar reads, and agree with this system's calendar", async () => {
  const table = readFileSync(OFFSETS, "utf8").trim().split("\n");
  const names = table.map((line) => line.split(/[ =]/)[0]);
  expect(names).toEqual(listed);
  // A few instants of a few years, each read by the table and by this system's calendar: where a system's time-zone
  // database is older than the one the table was made from, a zone whose rules changed since may differ, which the
  // table, made once, settles for every system.
  const { instantOf } = await import("../src/runtime/calendar.ts");
  for (const zone of ["Europe/Rome", "America/New_York", "Australia/Lord_Howe", "Asia/Kolkata", "UTC"]) {
    const format = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" });
    for (const year of [2000, 2026, 2050]) {
      for (const month of [0, 6]) {
        const local = Date.UTC(year, month, 15, 12, 0);
        const instant = instantOf(local, zone);
        const parts: Record<string, number> = {};
        for (const part of format.formatToParts(new Date(instant))) if (part.type !== "literal") parts[part.type] = Number(part.value);
        expect(Date.UTC(parts.year!, parts.month! - 1, parts.day!, parts.hour!, parts.minute!)).toBe(local);
      }
    }
  }
});
