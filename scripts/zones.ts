// The names of the time zones a program may write, `every 1.day at "03:00" in "Europe/Rome"`, written to
// crates/skelpy-core/data/zones.txt, which both builds read (docs/foundation-roadmap.md, step B3): each name of the
// time-zone database this system has, and each one its calendar knows, that the calendar accepts, but those some
// system's calendar does not know, so a program that compiles on one system compiles on each. A name is read without
// regard to case, and an offset, `+01:00`, is a zone too; neither is listed.
// And the offset from UTC of each of them from 1970 to 2100, written to crates/skelpy-core/data/offsets.txt, which the
// calendar of both builds reads, so a job at a time of day runs at the same instant on every system (step B6): a line
// for each zone, its name, the offset in seconds it starts 1970 with, and each change after, as the seconds since the
// change before in base 36 and the offset from then; a zone whose changes are another's says only `=` and that name.
// `bun scripts/zones.ts` writes both; the offsets take a few minutes.
import { existsSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { systemZone } from "../src/runtime/calendar.ts";

export const ZONES = join(import.meta.dir, "..", "crates/skelpy-core/data/zones.txt");
export const OFFSETS = join(import.meta.dir, "..", "crates/skelpy-core/data/offsets.txt");

// The years the offsets cover: from 1970, to 2100. Before the first change a zone keeps the offset it starts with,
// and after the last the one it ends with.
const FROM = Date.UTC(1970, 0, 1) / 1000;
const TO = Date.UTC(2100, 0, 1) / 1000;
// How far apart the offsets are looked at; a change between two looks is found to the second.
const LOOK = 12 * 3600;

// The offset of a zone at an instant, in seconds, as this system's calendar says it.
function systemOffset(format: Intl.DateTimeFormat, seconds: number): number {
  const parts: Record<string, number> = {};
  for (const part of format.formatToParts(new Date(seconds * 1000))) if (part.type !== "literal") parts[part.type] = Number(part.value);
  const wall = new Date(Date.UTC(2000, parts.month! - 1, parts.day!, parts.hour!, parts.minute!, parts.second!));
  wall.setUTCFullYear(parts.year!);
  return wall.getTime() / 1000 - seconds;
}

// Each zone's offsets as the file writes them.
export function zoneOffsets(names: string[]): string {
  const lines: string[] = [];
  const first = new Map<string, string>();
  for (const name of names) {
    const format = new Intl.DateTimeFormat("en-US", { timeZone: name, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" });
    let offset = systemOffset(format, FROM);
    let last = FROM;
    const changes: string[] = [String(offset)];
    for (let at = FROM + LOOK; at <= TO; at += LOOK) {
      const next = systemOffset(format, at);
      if (next === offset) continue;
      let low = at - LOOK;
      let high = at;
      while (high - low > 1) {
        const middle = Math.floor((low + high) / 2);
        if (systemOffset(format, middle) === offset) low = middle;
        else high = middle;
      }
      changes.push(`${(high - last).toString(36)}:${next}`);
      offset = next;
      last = high;
    }
    const data = changes.join(" ");
    const same = first.get(data);
    if (same) lines.push(`${name}=${same}`);
    else {
      first.set(data, name);
      lines.push(`${name} ${data}`);
    }
  }
  return `${lines.join("\n")}\n`;
}

// Names some systems' calendars do not know: the zones of POSIX rules that the time-zone database of 2024b made
// links, which the calendar of macOS no longer has.
export const NOT_EVERYWHERE = new Set(["CST6CDT", "EST5EDT", "MST7MDT", "PST8PDT"]);

export function zoneNames(): string[] {
  const found = new Set<string>(Intl.supportedValuesOf("timeZone"));
  const root = "/usr/share/zoneinfo";
  const walk = (dir: string, prefix: string) => {
    for (const name of readdirSync(dir)) {
      // `posix` and `right` hold the same zones again, by other rules of leap seconds.
      if (!prefix && (name === "posix" || name === "right")) continue;
      const path = join(dir, name);
      const full = prefix ? `${prefix}/${name}` : name;
      if (statSync(path).isDirectory()) walk(path, full);
      else found.add(full);
    }
  };
  if (existsSync(root)) walk(root, "");
  return [...found].filter((name) => systemZone(name) && !NOT_EVERYWHERE.has(name)).sort();
}

if (import.meta.main) {
  const names = zoneNames();
  writeFileSync(ZONES, `${names.join("\n")}\n`);
  console.log(`${names.length} zones in ${ZONES}`);
  writeFileSync(OFFSETS, zoneOffsets(names));
  console.log(`their offsets in ${OFFSETS}`);
}
