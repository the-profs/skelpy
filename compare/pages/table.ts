// The screens side by side, as tables (docs/compare.md): what compare/pages/measure.ts measured of each side of each
// program, the middle value of the rounds it was measured in.
//
//   node compare/pages/table.ts <results.jsonl>           the tables, in Markdown
//   node compare/pages/table.ts <results.jsonl> --json    the same numbers, for the site (site/compare.json)
import { readFileSync } from "node:fs";

type Asked = { kind: string; carried: number; unpacked: number; kept: boolean };
type Visit = { asked: Asked[]; carried: number; unpacked: number; frames: number[]; paint_ms: number[] };
type Trips = { frames: number[][]; middle_ms: number[]; last_ms: number[]; task_us: number[]; script_us: number[]; idle_us: number[] };
type Line = {
  program: string;
  side: string;
  browser: string;
  first: Visit;
  first_again: Visit;
  phone: Visit;
  phone_again: Visit;
  memory_mb: number;
  blank_mb: number;
  click_us?: number;
  changes: Record<string, Trips>;
  screen?: { painted_ms: number[]; task_us: number[]; script_us: number[]; idle_us: number[] };
};

const [file, how] = process.argv.slice(2);
if (!file) {
  console.error("usage: node compare/pages/table.ts <results.jsonl> [--json]");
  process.exit(2);
}
const lines = readFileSync(file, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line) as Line);

// The middle of some values: of an even number of them, the mean of the two in the middle.
function middle(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const half = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[half]! : (sorted[half - 1]! + sorted[half]!) / 2;
}
const sum = (values: number[]) => values.reduce((total, one) => total + one, 0);
// A number as a table says it: three digits that count, and none after the point from a hundred on.
const said = (value: number) => (value >= 100 ? Math.round(value).toLocaleString("en-US") : String(Number(value.toPrecision(3))));
const kb = (bytes: number) => bytes / 1000;

// What the browser asked for on a visit, of some kinds or of all but them: the bytes the network carried.
const carried = (visit: Visit, kinds: string[], but = false) => sum(visit.asked.filter((one) => kinds.includes(one.kind) !== but).map((one) => one.carried));
// The time a main thread spent on what was in a span: the middle of the spans it was in, less that of those it was not.
const work = (of: { task_us: number[]; idle_us: number[] }) => middle(of.task_us) - middle(of.idle_us);

// The rows of a program: the name the site finds each by, what it says, and the number of a line of results for it,
// or nothing where a side or a program has no such measure.
type Row = [string, string, (line: Line) => number | undefined];
const files = ["Document", "Stylesheet", "Script", "WebAssembly"];
const rows: Row[] = [
  ["first_kb", "A first visit: KB the network carried, the first frames of the socket with them", (line) => kb(line.first.carried + sum(line.first.frames))],
  ["first_page_kb", "of them the page and its styles", (line) => kb(carried(line.first, ["Document", "Stylesheet"]))],
  ["first_script_kb", "of them script", (line) => kb(carried(line.first, ["Script"]))],
  ["first_wasm_kb", "of them WebAssembly", (line) => kb(carried(line.first, ["WebAssembly"]))],
  ["first_other_kb", "of them anything else", (line) => kb(carried(line.first, files, true))],
  ["first_frames_kb", "of them the first frames of the socket", (line) => kb(sum(line.first.frames))],
  ["first_unpacked_kb", "A first visit: KB of what was asked for, once unpacked", (line) => kb(line.first.unpacked)],
  ["first_ms", "A first visit: ms to the first paint of the screen", (line) => middle(line.first.paint_ms)],
  ["phone_ms", "A first visit on a phone: ms to the first paint of the screen", (line) => middle(line.phone.paint_ms)],
  ["again_kb", "A visit again: KB the network carried, the first frames of the socket with them", (line) => kb(line.first_again.carried + sum(line.first_again.frames))],
  ["again_ms", "A visit again: ms to the first paint of the screen", (line) => middle(line.first_again.paint_ms)],
  ["phone_again_ms", "A visit again on a phone: ms to the first paint of the screen", (line) => middle(line.phone_again.paint_ms)],
  ["memory_mb", "MB of memory of the tab at its first screen, more than a tab that shows nothing", (line) => line.memory_mb - line.blank_mb],
  ["click_us", "A click that changes only the page: µs until the page changed", (line) => line.click_us],
  ["hundred_ms", "A screen of a hundred rows: ms from the click until it was painted", (line) => line.screen && middle(line.screen.painted_ms)],
  ["hundred_thread_ms", "A screen of a hundred rows: ms of its main thread", (line) => line.screen && work(line.screen) / 1000],
];
// Of each change a program makes: the bytes a window that watches is sent, when the others had painted it, the
// middle one of them and the last, and the time the main thread of each of them spent on it.
const changeRows = (name: string, nth: number): Row[] => [
  [`change_${nth}_bytes`, `${name}: bytes a window is sent`, (line) => line.changes[name] && middle(line.changes[name].frames.map(sum))],
  [`change_${nth}_middle_ms`, `${name}: ms from the click until the middle one of the others painted it`, (line) => line.changes[name] && middle(line.changes[name].middle_ms)],
  [`change_${nth}_last_ms`, `${name}: ms from the click until the last of the others painted it`, (line) => line.changes[name] && middle(line.changes[name].last_ms)],
  [`change_${nth}_thread_us`, `${name}: µs of the main thread of a window`, (line) => line.changes[name] && work(line.changes[name])],
];

const sides = [...new Set(lines.map((line) => line.side))];
const programs = [...new Set(lines.map((line) => line.program))];
const named = (side: string) => side[0]!.toUpperCase() + side.slice(1);

// The middle of the rounds of a measure of a side of a program.
function measured(program: string, side: string, read: Row[2]): number | undefined {
  const values = lines.filter((line) => line.program === program && line.side === side).map(read);
  const found = values.filter((value): value is number => value !== undefined);
  return found.length ? middle(found) : undefined;
}

const tables = programs.map((program) => {
  const changes = [...new Set(lines.filter((line) => line.program === program).flatMap((line) => Object.keys(line.changes)))];
  const all = [...rows, ...changes.flatMap(changeRows)];
  const kept = all
    .map(([key, name, read]) => ({ key, name, values: sides.map((side) => measured(program, side, read)) }))
    .filter((row) => row.values.some((value) => value !== undefined));
  return { program, rows: kept };
});

if (how === "--json") {
  const rounds = Math.max(...sides.map((side) => lines.filter((line) => line.program === programs[0] && line.side === side).length));
  // For the site, each number as the tables say it, so a page and a table of the documents say the same.
  const told = tables.map(({ program, rows }) => ({
    program,
    rows: rows.map(({ key, name, values }) => ({ key, name, values: values.map((value) => (value === undefined ? null : Number(value >= 100 ? Math.round(value) : value.toPrecision(3)))) })),
  }));
  console.log(JSON.stringify({ browser: lines[0]?.browser, rounds, sides: sides.map(named), programs: told }));
} else {
  for (const { program, rows } of tables) {
    console.log(`### ${program}\n`);
    console.log(`| | ${sides.map(named).join(" | ")} |`);
    console.log(`| --- | ${sides.map(() => "---:").join(" | ")} |`);
    for (const row of rows) {
      console.log(`| ${row.name} | ${row.values.map((value) => (value === undefined ? "" : said(value))).join(" | ")} |`);
    }
    console.log("");
  }
}
