// The table of the measure: every file under measure/results/, summed by model, task, and language, written in
// docs/measure.md between its markers. Nothing is estimated: a cell with no runs says so.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Run } from "./agent.ts";

const BEGIN = "<!-- measure:begin -->";
const END = "<!-- measure:end -->";

// A run of before the sessions was cold, and did not count its cached tokens or its turns before writing.
const startOf = (run: Run) => run.start ?? "cold";
// The tokens a task added: what the model read that was not in its provider's cache, and what it wrote. What it read
// again from the cache is the conversation before, which a warm task carries whole, and is counted apart.
const newTokens = (run: Run) => run.tokens.input + run.tokens.output;
const mean = (xs: number[]) => xs.reduce((a, b) => a + b, 0) / xs.length;
const fixed = (n: number) => n.toFixed(1);

export function table(all: Run[]): string {
  if (!all.length) return "No run has been made yet: the numbers come from `node measure/run.ts`, with a key of the model's API.";
  // A run the model's API ended is not the language's to win or lose: it is said, and not counted.
  const runs = all.filter((run) => !run.error);
  const lost = all.filter((run) => run.error);
  const rows: string[] = ["| Model | Task | Language | Start | Runs | Compiles | Checks passed | Leaks | Failed checks per run | Leaks refused per run | Turns before writing | Turns per run | Review calls per run | Tokens per run | Read again per run |", "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"];
  for (const [key, group] of groupBy(runs, (run) => [run.model, run.task, run.language, startOf(run)])) {
    const [model, task, language, start] = key;
    const passed = group.reduce((sum, run) => sum + run.passed, 0);
    const total = group.reduce((sum, run) => sum + run.total, 0);
    const counted = group.filter((run) => run.before && run.tokens.cached !== undefined);
    const before = counted.length ? fixed(mean(counted.map((run) => run.before.turns))) : "-";
    const cached = counted.length ? String(Math.round(mean(counted.map((run) => run.tokens.cached)))) : "-";
    rows.push(`| ${model} | ${task} | ${language} | ${start} | ${group.length} | ${group.filter((run) => run.compiles).length} of ${group.length} | ${passed} of ${total} | ${group.reduce((sum, run) => sum + run.leaked, 0)} | ${fixed(mean(group.map((run) => run.failedChecks)))} | ${fixed(mean(group.map((run) => run.leaksRefused)))} | ${before} | ${fixed(mean(group.map((run) => run.turns)))} | ${counted.length ? fixed(mean(counted.map((run) => run.reviews ?? 0))) : "-"} | ${Math.round(mean(group.map(newTokens)))} | ${cached} |`);
  }
  const said = lost.length ? `${lost.length} run${lost.length === 1 ? "" : "s"} ended by the model's API, and not counted: ${lost.map((run) => `${run.task} in ${run.language}`).join(", ")}.` : "";
  return [rows.join("\n"), ratios(runs), said].filter(Boolean).join("\n\n");
}

// How many times the turns and the tokens of TypeScript Skelpy took, for each task that has both, cold and warm apart:
// the least and the most over the tasks. The turns after writing leave out what the model spent before its first
// file, which in Skelpy is mostly learning it.
export function ratios(runs: Run[]): string {
  const rows: string[] = [];
  for (const [key, group] of groupBy(runs, (run) => [run.model, startOf(run)])) {
    const measures: Record<string, number[]> = { turns: [], after: [], tokens: [] };
    for (const [, task] of groupBy(group, (run) => [run.task])) {
      const skelpy = task.filter((run) => run.language === "skelpy");
      const typescript = task.filter((run) => run.language === "typescript");
      if (!skelpy.length || !typescript.length) continue;
      const of = (side: Run[], value: (run: Run) => number) => mean(side.map(value));
      measures.turns!.push(of(skelpy, (run) => run.turns) / of(typescript, (run) => run.turns));
      measures.tokens!.push(of(skelpy, newTokens) / of(typescript, newTokens));
      if ([...skelpy, ...typescript].every((run) => run.before)) measures.after!.push(of(skelpy, (run) => run.turns - run.before.turns) / Math.max(1, of(typescript, (run) => run.turns - run.before.turns)));
    }
    if (!measures.turns!.length) continue;
    const span = (xs: number[]) => (!xs.length ? "-" : `${fixed(Math.min(...xs))} to ${fixed(Math.max(...xs))}`);
    rows.push(`| ${key[0]} | ${key[1]} | ${measures.turns!.length} | ${span(measures.turns!)} | ${span(measures.after!)} | ${span(measures.tokens!)} |`);
  }
  if (!rows.length) return "";
  return ["Skelpy over TypeScript, in times:", "", "| Model | Start | Tasks | Turns | Turns after writing | Tokens |", "| --- | --- | --- | --- | --- | --- |", ...rows].join("\n");
}

function groupBy(runs: Run[], key: (run: Run) => string[]): [string[], Run[]][] {
  const groups = new Map<string, Run[]>();
  for (const run of runs) {
    const k = key(run).join("\0");
    groups.set(k, [...(groups.get(k) ?? []), run]);
  }
  return [...groups].sort(([a], [b]) => a.localeCompare(b)).map(([k, group]) => [k.split("\0"), group]);
}

export function readResults(dir: string): Run[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((name) => name.endsWith(".json")).sort().flatMap((name) => (JSON.parse(readFileSync(join(dir, name), "utf8")) as { runs: Run[] }).runs);
}

if (process.argv[1] === import.meta.filename) {
  const doc = join(import.meta.dirname, "../docs/measure.md");
  const text = readFileSync(doc, "utf8");
  const begin = text.indexOf(BEGIN);
  const end = text.indexOf(END);
  if (begin < 0 || end < begin) throw new Error(`docs/measure.md has no ${BEGIN} ... ${END}`);
  const written = table(readResults(join(import.meta.dirname, "results")));
  writeFileSync(doc, `${text.slice(0, begin + BEGIN.length)}\n${written}\n${text.slice(end)}`);
  // The table in the log too, which is read where the artifact of a run cannot be downloaded.
  console.log(`docs/measure.md written:\n${written}`);
}
