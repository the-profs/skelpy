// The measure (roadmap 2.3): each task, in Skelpy and in TypeScript, given to the same model the same number of
// times. Run it with a key of the Messages API:
//
//   ANTHROPIC_API_KEY=... bun measure/run.ts --model <model> [--runs 3] [--task bookings] [--language skelpy]
//
// Each run works in a folder of its own under measure/work/, which is kept so what the agent wrote can be read. The
// runs are written to measure/results/<date>-<model>.json, and `bun measure/report.ts` writes the table of every
// result in docs/measure.md.
import { mkdirSync, rmSync, writeFileSync } from "fs";
import { join } from "path";
import { AnthropicModel, runOnce, TASKS, type Run } from "./agent.ts";
import type { Language } from "./tasks.ts";

const args = process.argv.slice(2);
const flag = (name: string): string | undefined => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const model = flag("--model");
const key = process.env.ANTHROPIC_API_KEY ?? "";
if (!model || !key) {
  console.error("usage: ANTHROPIC_API_KEY=... bun measure/run.ts --model <model> [--runs 3] [--task <id>] [--language skelpy|typescript]");
  process.exit(2);
}
const runs = Number(flag("--runs") ?? "3");
if (!Number.isInteger(runs) || runs < 1) throw new Error("--runs is a whole number, 1 or more");
const tasks = TASKS.filter((task) => !flag("--task") || task.id === flag("--task"));
if (!tasks.length) throw new Error(`no task ${flag("--task")}; the tasks are ${TASKS.map((task) => task.id).join(", ")}`);
const languages: Language[] = flag("--language") ? [flag("--language") as Language] : ["skelpy", "typescript"];

const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
const all: Run[] = [];
for (const task of tasks) {
  for (const language of languages) {
    for (let i = 1; i <= runs; i++) {
      const dir = join(import.meta.dir, "work", stamp, `${task.id}-${language}-${i}`);
      rmSync(dir, { recursive: true, force: true });
      const run = await runOnce(task, language, new AnthropicModel(model, key), dir);
      all.push(run);
      console.log(`${task.id} ${language} ${i}: ${run.compiles ? "compiles" : "does not compile"}, ${run.passed}/${run.total} checks, ${run.leaked} leaked, ${run.failedChecks} failed checks of ${run.checks}, ${run.turns} turns${run.error ? `, ${run.error}` : ""}`);
    }
  }
}
mkdirSync(join(import.meta.dir, "results"), { recursive: true });
const out = join(import.meta.dir, "results", `${stamp}-${model.replace(/[^A-Za-z0-9._-]/g, "_")}.json`);
writeFileSync(out, `${JSON.stringify({ model, date: new Date().toISOString(), runs: all }, null, 2)}\n`);
console.log(`written ${out}; bun measure/report.ts writes the table`);
