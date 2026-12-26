// The time zones a program may name, `every 1.day at "03:00" in "Europe/Rome"`, and the offset from UTC of each from 1970
// to 2100, written to crates/skelpy-core/data/offsets.txt, which the calendar reads, so an hour of a day is the same
// instant on every system. They are those of the time-zone database, but those some system's calendar does not know, so
// a program that compiles on one system compiles on each. A name is read without regard to case, and an offset,
// `+01:00`, is a zone too, and is not listed.
// The first line is the version of the database, `# 2026f`. Then a line for each zone: its name, the offset in seconds
// it starts 1970 with, and each change after, as the seconds since the change before in base 36 and the offset from
// then; a zone whose changes are another's says only `=` and that name.
// `node scripts/zones.ts <folder>` writes it from a compiled database: the folder `tzdata/zoneinfo` of the package
// tzdata of PyPI, `pip download tzdata`, which is the database as it is published. /usr/share/zoneinfo is what a system
// made of it. The reference says the version too ("Zones"), and a test holds it to the file.
// `node scripts/zones.ts --check` writes nothing and exits 1 when the names are not those of the calendar of Node.js, or
// the offsets of a few zones are not what it says of them: another reading of the same database.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const OFFSETS = join(import.meta.dirname, "..", "crates/skelpy-core/data/offsets.txt");

// The years the offsets cover: from 1970, to 2100. Before the first change a zone keeps the offset it starts with,
// and after the last the one it ends with.
const FROM = Date.UTC(1970, 0, 1) / 1000;
const TO = Date.UTC(2100, 0, 1) / 1000;

// Names some systems' calendars do not know: the zones of POSIX rules that the time-zone database of 2024b made
// links, which the calendar of macOS no longer has, and the one that says a system has none.
const NOT_EVERYWHERE = new Set(["CST6CDT", "EST5EDT", "MST7MDT", "PST8PDT", "Factory"]);

// An instant in seconds, and the offset from it on.
type Change = [number, number];

// The changes of a zone, and the rule of the years after them, of its compiled file (RFC 9636).
function compiled(path: string): { changes: Change[]; first: number; rule: string } {
  const file = readFileSync(path);
  const counts = (at: number) => {
    if (file.toString("latin1", at, at + 4) !== "TZif") throw new Error(`${path} is not a compiled zone`);
    const [isUt, isStd, leap, time, type, char] = [20, 24, 28, 32, 36, 40].map((n) => file.readUInt32BE(at + n));
    return { isUt: isUt!, isStd: isStd!, leap: leap!, time: time!, type: type!, char: char! };
  };
  // A first part of 32 bits, for old readers, and the one of 64 after it.
  const old = counts(0);
  const start = 44 + old.time * 5 + old.type * 6 + old.char + old.leap * 8 + old.isStd + old.isUt;
  const { isUt, isStd, leap, time, type, char } = counts(start);
  const times = start + 44;
  const places = times + time * 8;
  const types = places + time;
  const offsetOf = (n: number) => file.readInt32BE(types + n * 6);
  const changes: Change[] = [];
  for (let n = 0; n < time; n++) changes.push([Number(file.readBigInt64BE(times + n * 8)), offsetOf(file[places + n]!)]);
  const end = types + type * 6 + char + leap * 12 + isStd + isUt;
  return { changes, first: offsetOf(0), rule: file.toString("latin1", end).trim() };
}

// `3`, `-2:30`, or `167:59:59`, in seconds.
function seconds(text: string): number {
  const [hours, minutes, rest] = text.replace(/^[+-]/, "").split(":").map(Number);
  return (text.startsWith("-") ? -1 : 1) * (hours! * 3600 + (minutes ?? 0) * 60 + (rest ?? 0));
}

// The day a rule names in a year, `M3.2.0`, `J60`, or `59`, at midnight, and the hour after it, as if in UTC.
function dayOf(rule: string, year: number): number {
  const [day, hour] = rule.split("/");
  const at = hour === undefined ? 7200 : seconds(hour);
  const month = /^M(\d+)\.(\d)\.(\d)$/.exec(day!);
  if (!month) {
    const count = Number(day!.replace("J", ""));
    const leap = new Date(Date.UTC(year, 1, 29)).getUTCMonth() === 1;
    // `J60` is the first of March of every year, and `59` the sixtieth day of any.
    const skipped = day!.startsWith("J") ? count - 1 + (leap && count >= 60 ? 1 : 0) : count;
    return Date.UTC(year, 0, 1) / 1000 + skipped * 86400 + at;
  }
  const [, of, week, weekday] = month.map(Number);
  const first = new Date(Date.UTC(year, of! - 1, 1)).getUTCDay();
  const days = new Date(Date.UTC(year, of!, 0)).getUTCDate();
  let date = 1 + ((weekday! - first + 7) % 7) + (week! - 1) * 7;
  while (date > days) date -= 7;
  return Date.UTC(year, of! - 1, date) / 1000 + at;
}

// What a rule of POSIX, `CET-1CEST,M3.5.0,M10.5.0/3`, changes after an instant. Its offsets count to the west.
function ruled(rule: string, after: number): Change[] {
  const said = /^(?:<[^>]+>|[A-Za-z]+)([-+\d:]+)(?:(?:<[^>]+>|[A-Za-z]+)([-+\d:]+)?,([^,]+),([^,]+))?$/.exec(rule);
  if (!said) throw new Error(`${rule} is not a rule`);
  const [, west, summerWest, start, end] = said;
  if (!start) return [];
  const standard = -seconds(west!);
  const summer = summerWest ? -seconds(summerWest) : standard + 3600;
  const changes: Change[] = [];
  for (let year = new Date(after * 1000).getUTCFullYear(); year <= 2100; year++) {
    changes.push([dayOf(start, year) - standard, summer], [dayOf(end!, year) - summer, standard]);
  }
  return changes.filter(([at]) => at > after).sort((a, b) => a[0] - b[0]);
}

// A zone's offsets as a line writes them.
function offsetsOf(path: string): string {
  const { changes, first, rule } = compiled(path);
  const all = [...changes, ...ruled(rule, changes.at(-1)?.[0] ?? FROM - 1)];
  let offset = all.filter(([at]) => at <= FROM).at(-1)?.[1] ?? first;
  let last = FROM;
  const said = [String(offset)];
  for (const [at, next] of all) {
    if (at <= FROM || at > TO || next === offset) continue;
    said.push(`${(at - last).toString(36)}:${next}`);
    offset = next;
    last = at;
  }
  return said.join(" ");
}

// The file, of the database compiled in a folder, whose source, `tzdata.zi`, says its version and the names of it: `Z`
// for a zone, and `L` for another name of one.
function table(folder: string): string {
  const source = readFileSync(join(folder, "tzdata.zi"), "utf8").split("\n");
  const version = /^# version (\S+)$/.exec(source[0]!)?.[1];
  if (!version) throw new Error(`${folder}/tzdata.zi does not say its version`);
  const zones = new Map<string, string>();
  for (const line of source) {
    const [kind, one, other] = line.split(" ");
    if (kind === "Z") zones.set(one!, one!);
    if (kind === "L") zones.set(other!, one!);
  }
  const lines = [`# ${version}`];
  const first = new Map<string, string>();
  for (const name of [...zones.keys()].filter((name) => !NOT_EVERYWHERE.has(name)).sort()) {
    const offsets = offsetsOf(join(folder, zones.get(name)!));
    const same = first.get(offsets);
    if (!same) first.set(offsets, name);
    lines.push(same ? `${name}=${same}` : `${name} ${offsets}`);
  }
  return `${lines.join("\n")}\n`;
}

// The calendar of a zone, as Node.js has it, to the second; none for a zone it does not know.
function formatOf(zone: string): Intl.DateTimeFormat | undefined {
  try {
    return new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" });
  } catch {
    return undefined;
  }
}

// The offset of a zone at an instant, in seconds, as that calendar says it.
function calendarOffset(format: Intl.DateTimeFormat, at: number): number {
  const parts: Record<string, number> = {};
  for (const part of format.formatToParts(new Date(at * 1000))) if (part.type !== "literal") parts[part.type] = Number(part.value);
  const wall = new Date(Date.UTC(2000, parts.month! - 1, parts.day!, parts.hour!, parts.minute!, parts.second!));
  wall.setUTCFullYear(parts.year!);
  return wall.getTime() / 1000 - at;
}

// What the file holds against what the calendar says: each name listed is one it knows, each it lists is listed but
// those some system does not know, and a few zones change when it says they do. Where that calendar is of another
// version of the database, a zone whose rules changed between the two may differ; these do not.
function check(): string[] {
  const wrong: string[] = [];
  const zones = new Map<string, string>();
  for (const line of readFileSync(OFFSETS, "utf8").trim().split("\n").slice(1)) {
    const [, name, sign, rest] = /^([^ =]+)([ =])(.+)$/.exec(line)!;
    zones.set(name!, sign === "=" ? zones.get(rest!)! : rest!);
  }
  for (const name of zones.keys()) if (!formatOf(name)) wrong.push(`${name} is listed, and the calendar does not know it`);
  for (const name of Intl.supportedValuesOf("timeZone")) {
    if (!zones.has(name) && !NOT_EVERYWHERE.has(name)) wrong.push(`${name} is a zone of the calendar, and is not listed`);
  }
  for (const zone of ["Europe/Rome", "America/New_York", "Australia/Lord_Howe", "Asia/Kolkata", "Europe/Dublin", "UTC"]) {
    const format = formatOf(zone)!;
    const [start, ...changes] = zones.get(zone)!.split(" ");
    let [at, offset] = [FROM, Number(start)];
    const differs = (when: number) => calendarOffset(format, when) !== offset;
    let differ = differs(at);
    for (const change of changes) {
      const [since, next] = change.split(":");
      at += parseInt(since!, 36);
      // Just before each change, and from it on, and halfway since the one before, where nothing changes.
      differ ||= differs(at - 1) || differs(at - Math.floor(parseInt(since!, 36) / 2));
      offset = Number(next);
      differ ||= differs(at);
    }
    if (differ || differs(TO - 1)) wrong.push(`the offsets of ${zone} are not those the calendar gives it`);
  }
  return wrong;
}

const said = process.argv[2];
if (said === "--check") {
  const wrong = check();
  for (const line of wrong) console.error(line);
  if (wrong.length) process.exit(1);
  console.log("the zones and their offsets are the calendar's");
} else if (said) {
  const text = table(said);
  writeFileSync(OFFSETS, text);
  console.log(`${text.split("\n").length - 2} zones of ${text.slice(2, text.indexOf("\n"))} in ${OFFSETS}`);
} else {
  console.error("node scripts/zones.ts <the folder of a compiled database> | --check");
  process.exit(2);
}
