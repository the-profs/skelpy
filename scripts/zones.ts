// The names of the time zones a program may write, `every 1.day at "03:00" in "Europe/Rome"`, written to
// crates/skelpy-core/data/zones.txt, which both builds read (docs/foundation-roadmap.md, step B3): each name of the
// time-zone database this system has, and each one its calendar knows, that the calendar accepts, but those some
// system's calendar does not know, so a program that compiles on one system compiles on each. A name is read without
// regard to case, and an offset, `+01:00`, is a zone too; neither is listed.
// `bun scripts/zones.ts` writes it.
import { existsSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { systemZone } from "../src/runtime/calendar.ts";

export const ZONES = join(import.meta.dir, "..", "crates/skelpy-core/data/zones.txt");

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
}
