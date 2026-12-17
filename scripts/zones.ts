// The names of the time zones a program may write, `every 1.day at "03:00" in "Europe/Rome"`, written to
// crates/skelpy-core/data/zones.txt, which both builds read (docs/foundation-roadmap.md, step B3): each name of the
// time-zone database this system has, and each one its calendar knows, that the calendar accepts, but those some
// system's calendar does not know, so a program that compiles on one system compiles on each. A name is read without
// regard to case, and an offset, `+01:00`, is a zone too; neither is listed.
// And the offset from UTC of each of them from 1970 to 2100, written to crates/skelpy-core/data/offsets.txt, which the
// calendar of both builds reads, so a job at a time of day runs at the same instant on every system (step B6): a line
// for each zone, its name, the offset in seconds it starts 1970 with, and each change after, as the seconds since the
// change before in base 36 and the offset from then; a zone whose changes are another's says only `=` and that name.
// `node scripts/zones.ts` writes both; the offsets take a few minutes. With `--check`, it writes nothing and exits 1
// when the names are not those of this system's calendar, or the offsets of a few zones are not what it says of them.
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ZONES = join(import.meta.dirname, "..", "crates/skelpy-core/data/zones.txt");
const OFFSETS = join(import.meta.dirname, "..", "crates/skelpy-core/data/offsets.txt");

// The years the offsets cover: from 1970, to 2100. Before the first change a zone keeps the offset it starts with,
// and after the last the one it ends with.
const FROM = Date.UTC(1970, 0, 1) / 1000;
const TO = Date.UTC(2100, 0, 1) / 1000;
// How far apart the offsets are looked at; a change between two looks is found to the second.
const LOOK = 12 * 3600;

// The calendar of a zone, as this system has it, to the second; none for a zone it does not know.
function formatOf(zone: string): Intl.DateTimeFormat | undefined {
  try {
    return new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" });
  } catch {
    return undefined;
  }
}

// The offset of a zone at an instant, in seconds, as this system's calendar says it.
function systemOffset(format: Intl.DateTimeFormat, seconds: number): number {
  const parts: Record<string, number> = {};
  for (const part of format.formatToParts(new Date(seconds * 1000))) if (part.type !== "literal") parts[part.type] = Number(part.value);
  const wall = new Date(Date.UTC(2000, parts.month! - 1, parts.day!, parts.hour!, parts.minute!, parts.second!));
  wall.setUTCFullYear(parts.year!);
  return wall.getTime() / 1000 - seconds;
}

// Each zone's offsets as the file writes them.
function zoneOffsets(names: string[]): string {
  const lines: string[] = [];
  const first = new Map<string, string>();
  for (const name of names) {
    const format = formatOf(name)!;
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
const NOT_EVERYWHERE = new Set(["CST6CDT", "EST5EDT", "MST7MDT", "PST8PDT"]);

function zoneNames(): string[] {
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
  return [...found].filter((name) => formatOf(name) && !NOT_EVERYWHERE.has(name)).sort();
}

// What the files hold against what this system's calendar says: each name listed is one it knows, each it lists is
// listed but those some system does not know, and a few zones have the offsets it gives them. Where a system's
// time-zone database is older than the one the table was made from, a zone whose rules changed since may differ, which
// the table, made once, settles for every system; these do not.
function check(): string[] {
  const wrong: string[] = [];
  const listed = readFileSync(ZONES, "utf8").trim().split("\n");
  const all = new Set(listed);
  for (const name of listed) if (!formatOf(name)) wrong.push(`${name} is listed, and this system's calendar does not know it`);
  for (const name of Intl.supportedValuesOf("timeZone")) {
    if (!all.has(name) && !NOT_EVERYWHERE.has(name)) wrong.push(`${name} is a zone of this system's calendar, and is not listed`);
  }
  const table = new Map<string, string>();
  for (const line of readFileSync(OFFSETS, "utf8").trim().split("\n")) {
    const same = /^([^ =]+)=(.+)$/.exec(line);
    const at = line.indexOf(" ");
    if (same) table.set(same[1]!, table.get(same[2]!) ?? "");
    else table.set(line.slice(0, at), line.slice(at + 1));
  }
  if ([...table.keys()].join("\n") !== listed.join("\n")) wrong.push("the table of offsets is not of the zones listed, in their order");
  for (const zone of ["Europe/Rome", "America/New_York", "Australia/Lord_Howe", "Asia/Kolkata", "UTC"]) {
    const made = zoneOffsets([zone]).trim().slice(zone.length + 1);
    if (table.get(zone) !== made) wrong.push(`the offsets of ${zone} are not those this system's calendar gives it`);
  }
  return wrong;
}

if (process.argv[2] === "--check") {
  const wrong = check();
  for (const line of wrong) console.error(line);
  if (wrong.length) {
    console.error("node scripts/zones.ts writes them again");
    process.exit(1);
  }
  console.log("the zones and their offsets are this system's calendar's");
} else {
  const names = zoneNames();
  writeFileSync(ZONES, `${names.join("\n")}\n`);
  console.log(`${names.length} zones in ${ZONES}`);
  writeFileSync(OFFSETS, zoneOffsets(names));
  console.log(`their offsets in ${OFFSETS}`);
}
