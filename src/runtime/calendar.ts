// The wall time of a place, for `every 1.day at "03:00" in "Europe/Rome"`. An instant is milliseconds since the
// epoch, as every time of the log is. The offsets of each time zone from 1970 to 2100 are one table that both builds
// read (crates/skelpy-core/data/offsets.txt, which `node scripts/zones.ts` writes from the time-zone database), so a
// change of the clocks for summer is where the zone says it is, and a job at a time of day runs at the same instant
// on every system.

import offsetsText from "../../crates/skelpy-core/data/offsets.txt" with { type: "text" };
import zonesText from "../../crates/skelpy-core/data/zones.txt" with { type: "text" };

const DAY = 86_400_000;
const formats = new Map<string, Intl.DateTimeFormat>();

// The names of the time zones a program may write, the same for every build and on every system: those each system's
// calendar knows (crates/skelpy-core/data/zones.txt, which `node scripts/zones.ts` writes), read without regard to case.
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

// The changes of a zone's offset: the instant of each, in seconds since the epoch, and the offset in seconds before the
// first and from each one on.
type Changes = { at: number[]; offset: number[] };

// The table starts at 1970, and each change is counted from the one before.
const FROM = Date.UTC(1970, 0, 1) / 1000;
let table: Map<string, Changes> | null = null;

function readTable(): Map<string, Changes> {
  const found = new Map<string, Changes>();
  const links: [string, string][] = [];
  for (const line of offsetsText.trim().split("\n")) {
    const parts = line.split(" ");
    if (parts.length === 1) {
      const [name, same] = line.split("=");
      links.push([name!, same!]);
      continue;
    }
    const changes: Changes = { at: [], offset: [Number(parts[1])] };
    let at = FROM;
    for (const piece of parts.slice(2)) {
      const cut = piece.indexOf(":");
      at += parseInt(piece.slice(0, cut), 36);
      changes.at.push(at);
      changes.offset.push(Number(piece.slice(cut + 1)));
    }
    found.set(parts[0]!.toLowerCase(), changes);
  }
  for (const [name, same] of links) found.set(name.toLowerCase(), found.get(same.toLowerCase())!);
  return found;
}

// An offset from UTC a program writes as its zone, `+01:00`, `-0530`, or `+01`, in seconds; null for a name.
function fixedOffset(zone: string): number | null {
  const match = /^([+-])([01]\d|2[0-3])(?::?([0-5]\d))?$/.exec(zone);
  if (!match) return null;
  return (match[1] === "-" ? -1 : 1) * (Number(match[2]) * 3600 + Number(match[3] ?? 0) * 60);
}

// How far the zone's clock is ahead of UTC at an instant, to the second.
function offsetAt(instant: number, zone: string): number {
  const fixed = fixedOffset(zone);
  if (fixed !== null) return fixed * 1000;
  table ??= readTable();
  const changes = table.get(zone.toLowerCase());
  if (!changes) return 0;
  const seconds = Math.floor(instant / 1000);
  // The last change at or before the instant.
  let low = 0;
  let high = changes.at.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (changes.at[middle]! <= seconds) low = middle + 1;
    else high = middle;
  }
  return changes.offset[low]! * 1000;
}

// The wall time in the zone at an instant, to the second, written as if it were UTC.
function wall(instant: number, zone: string): number {
  return Math.floor(instant / 1000) * 1000 + offsetAt(instant, zone);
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
