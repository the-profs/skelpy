// The wall time of a place, for `every 1.day at "03:00" in "Europe/Rome"`. An instant is milliseconds since the
// epoch, as every time of the log is. The rules of a time zone come from the system's time zone data (Intl), so a
// change of the clocks for summer is where the zone says it is, and not a fixed offset.

import zonesText from "../../crates/skelpy-core/data/zones.txt" with { type: "text" };

const DAY = 86_400_000;
const formats = new Map<string, Intl.DateTimeFormat>();

// The names of the time zones a program may write, the same for every build and on every system: those each system's
// calendar knows (crates/skelpy-core/data/zones.txt, which `bun scripts/zones.ts` writes), read without regard to case.
const NAMES = new Set(zonesText.trim().split("\n").map((name) => name.toLowerCase()));

// Whether a program may name a time zone: a name of the list, such as `Europe/Rome` or `UTC`, or an offset from UTC,
// `+01:00`, `-0530`, or `+01`, with hours below 24 and minutes below 60.
export function knownZone(zone: string): boolean {
  return /^[+-](?:[01]\d|2[0-3])(?::?[0-5]\d)?$/.test(zone) || NAMES.has(zone.toLowerCase());
}

// Whether this system's calendar knows a zone, which the list is made of.
export function systemZone(zone: string): boolean {
  try {
    formatOf(zone);
    return true;
  } catch {
    return false;
  }
}

function formatOf(zone: string): Intl.DateTimeFormat {
  let format = formats.get(zone);
  if (!format) {
    format = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" });
    formats.set(zone, format);
  }
  return format;
}

// The wall time in the zone at an instant, written as if it were UTC: its year, month, day, hour, and minute.
function wall(instant: number, zone: string): number {
  const parts: Record<string, number> = {};
  for (const part of formatOf(zone).formatToParts(new Date(instant))) if (part.type !== "literal") parts[part.type] = Number(part.value);
  // Date.UTC reads a year below 100 as one of the 1900s, so the year is set on its own.
  const date = new Date(Date.UTC(2000, parts.month! - 1, parts.day!, parts.hour!, parts.minute!, parts.second!));
  date.setUTCFullYear(parts.year!);
  return date.getTime();
}

// How far the zone's clock is ahead of UTC at an instant.
function offsetAt(instant: number, zone: string): number {
  return wall(Math.floor(instant / 1000) * 1000, zone) - Math.floor(instant / 1000) * 1000;
}

// The instant at which the clocks of the zone show a wall time. A wall time that happens twice, when the clocks go
// back, is its first. One that does not happen, when they go forward, is the instant the gap ends at: a job set for
// 02:30 on the night the clocks go from 02:00 to 03:00 runs at 03:00, and is not skipped.
export function instantOf(local: number, zone: string): number {
  const before = offsetAt(local - DAY / 2, zone);
  const after = offsetAt(local + DAY / 2, zone);
  const found = [local - before, local - after].filter((instant) => wall(instant, zone) === local);
  if (found.length > 0) return Math.min(...found);
  // The clocks changed between the two instants that would have shown it. The change is found by halves, to the
  // second, where the offset stops being the one before.
  let low = local - after;
  let high = local - before;
  while (high - low > 1000) {
    const middle = low + Math.floor((high - low) / 2000) * 1000;
    if (offsetAt(middle, zone) === before) low = middle;
    else high = middle;
  }
  return high;
}

// The first instant after `after` at which the job is due: the minute of the day in the zone, on a day whose count
// from the epoch in that zone is a multiple of `days`.
export function nextAt(after: number, minute: number, days: number, zone: string): number {
  const today = Math.floor(wall(after, zone) / DAY);
  for (let day = today - 1; day <= today + days + 1; day++) {
    if (((day % days) + days) % days !== 0) continue;
    const at = instantOf(day * DAY + minute * 60_000, zone);
    if (at > after) return at;
  }
  throw new Error("no next time");
}
