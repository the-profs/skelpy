// The names of the time zones a program may write, `every 1.day at "03:00" in "Europe/Rome"`, written to
// crates/skelpy-core/data/zones.txt, which the build in Rust reads (docs/foundation-roadmap.md, step B3): each name of
// the time-zone database this system has, and each one the TypeScript build's calendar knows, that the calendar
// accepts. A name is read without regard to case, and an offset, `+01:00`, is a zone too; neither is listed.
// `bun scripts/zones.ts` writes it.
import { existsSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { knownZone } from "../src/runtime/calendar.ts";

export const ZONES = join(import.meta.dir, "..", "crates/skelpy-core/data/zones.txt");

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
  return [...found].filter((name) => knownZone(name)).sort();
}

if (import.meta.main) {
  const names = zoneNames();
  writeFileSync(ZONES, `${names.join("\n")}\n`);
  console.log(`${names.length} zones in ${ZONES}`);
}
