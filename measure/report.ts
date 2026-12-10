// The table of the measure: every file under measure/results/, summed by model, task, and language, written in
// docs/measure.md between its markers. Nothing is estimated: a cell with no runs says so.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "fs";
import { join } from "path";
import type { Run } from "./agent.ts";

const BEGIN = "<!-- measure:begin -->";
const END = "<!-- measure:end -->";

export function table(runs: Run[]): string {
  if (!runs.length) return "No run has been made yet: the numbers come from `bun measure/run.ts`, with a key of the model's API.";
  const rows: string[] = ["| Model | Task | Language | Runs | Compiles | Checks passed | Leaks | Failed checks per run | Leaks refused per run | Turns per run | Tokens per run |", "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"];
  const groups = new Map<string, Run[]>();
  for (const run of runs) {
    const key = `${run.model}\0${run.task}\0${run.language}`;
    groups.set(key, [...(groups.get(key) ?? []), run]);
  }
  const mean = (xs: number[]) => (xs.reduce((a, b) => a + b, 0) / xs.length).toFixed(1);
  for (const [key, group] of [...groups].sort(([a], [b]) => a.localeCompare(b))) {
    const [model, task, language] = key.split("\0");
    const passed = group.reduce((sum, run) => sum + run.passed, 0);
    const total = group.reduce((sum, run) => sum + run.total, 0);
    rows.push(`| ${model} | ${task} | ${language} | ${group.length} | ${group.filter((run) => run.compiles).length} of ${group.length} | ${passed} of ${total} | ${group.reduce((sum, run) => sum + run.leaked, 0)} | ${mean(group.map((run) => run.failedChecks))} | ${mean(group.map((run) => run.leaksRefused))} | ${mean(group.map((run) => run.turns))} | ${mean(group.map((run) => run.tokens.input + run.tokens.output))} |`);
  }
  return rows.join("\n");
}

export function readResults(dir: string): Run[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((name) => name.endsWith(".json")).sort().flatMap((name) => (JSON.parse(readFileSync(join(dir, name), "utf8")) as { runs: Run[] }).runs);
}

if (import.meta.main) {
  const doc = join(import.meta.dir, "../docs/measure.md");
  const text = readFileSync(doc, "utf8");
  const begin = text.indexOf(BEGIN);
  const end = text.indexOf(END);
  if (begin < 0 || end < begin) throw new Error(`docs/measure.md has no ${BEGIN} ... ${END}`);
  const written = table(readResults(join(import.meta.dir, "results")));
  writeFileSync(doc, `${text.slice(0, begin + BEGIN.length)}\n${written}\n${text.slice(end)}`);
  // The table in the log too, which is read where the artifact of a run cannot be downloaded.
  console.log(`docs/measure.md written:\n${written}`);
}
