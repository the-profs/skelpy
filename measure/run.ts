// The measure (roadmap 2.3): each task, in Skelpy and in TypeScript, given to the same model the same number of
// times. Run it with a key of the provider, in the environment:
//
//   ANTHROPIC_API_KEY=... node measure/run.ts --model <model> [--runs 3] [--task bookings] [--language skelpy]
//   DEEPSEEK_API_KEY=... node measure/run.ts --provider deepseek --model deepseek-flash [--runs 3] [--parallel 4] [--alone]
//
// It runs the command and the checks of the Rust build, `cargo build --release -p skelpy -p skelpy-measure`, and the
// type checker of `npm ci --prefix scripts`.
//
// Each run of a language is a session: the tasks one after the other in one conversation, the first cold and the
// others warm, starting each run at the next task, so with as many runs as tasks each task is once cold and else warm.
// `--alone` gives each task a conversation of its own, cold every time. The sessions go on together, `--parallel` of
// them at once.
//
// Each task works in a folder of its own under measure/work/, which is kept so what the agent wrote can be read. The
// runs are written to measure/results/<date>-<model>.json, and `node measure/report.ts` writes the table of every
// result in docs/measure.md.
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { MessagesModel, PROVIDERS, runSession, withoutKeys, type Provider, type Run } from "./agent.ts";
import { TASKS, type Language, type Task } from "./tasks.ts";

const args = process.argv.slice(2);
const flag = (name: string): string | undefined => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const provider = (flag("--provider") ?? "anthropic") as Provider;
if (!(provider in PROVIDERS)) throw new Error(`no provider ${provider}; the providers are ${Object.keys(PROVIDERS).join(", ")}`);
const model = flag("--model");
const key = process.env[PROVIDERS[provider].key] ?? "";
if (!model || !key) {
  console.error(`usage: ${PROVIDERS[provider].key}=... node measure/run.ts [--provider ${Object.keys(PROVIDERS).join("|")}] --model <model> [--runs 3] [--task <id>] [--language skelpy|typescript] [--parallel 4] [--alone]`);
  process.exit(2);
}
// The key is held by the model alone: the programs a run writes, and the tools that run them, find none.
const kept = withoutKeys(process.env);
for (const name of Object.keys(process.env)) if (!(name in kept)) delete process.env[name];
const whole = (name: string, fallback: string): number => {
  const n = Number(flag(name) ?? fallback);
  if (!Number.isInteger(n) || n < 1) throw new Error(`${name} is a whole number, 1 or more`);
  return n;
};
const runs = whole("--runs", "3");
const parallel = whole("--parallel", "4");
const tasks = TASKS.filter((task) => !flag("--task") || task.id === flag("--task"));
if (!tasks.length) throw new Error(`no task ${flag("--task")}; the tasks are ${TASKS.map((task) => task.id).join(", ")}`);
const languages: Language[] = flag("--language") ? [flag("--language") as Language] : ["skelpy", "typescript"];

const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
// Run i of a language starts at task i, so the tasks take the cold place in turn.
const sessions: { language: Language; tasks: Task[]; i: number }[] = languages.flatMap((language) =>
  Array.from({ length: runs }, (_, at) => {
    const order = [...tasks.slice(at % tasks.length), ...tasks.slice(0, at % tasks.length)];
    return args.includes("--alone") ? order.map((task) => ({ language, tasks: [task], i: at + 1 })) : [{ language, tasks: order, i: at + 1 }];
  }).flat(),
);

const all: Run[] = [];
const queue = [...sessions];
await Promise.all(Array.from({ length: Math.min(parallel, queue.length) }, async () => {
  for (let session = queue.shift(); session; session = queue.shift()) {
    const dirs = session.tasks.map((task) => join(import.meta.dirname, "work", stamp, `${task.id}-${session.language}-${session.i}`));
    for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
    const done = await runSession(session.tasks, session.language, new MessagesModel(model, key, provider), dirs);
    all.push(...done);
    for (const run of done) console.log(`${run.task} ${run.language} ${session.i} ${run.start}: ${run.compiles ? "compiles" : "does not compile"}, ${run.passed}/${run.total} checks, ${run.leaked} leaked, ${run.failedChecks} failed checks of ${run.checks}, ${run.turns} turns, ${run.before.turns} before writing${run.error ? `, ${run.error}` : ""}`);
    for (const task of session.tasks.slice(done.length)) console.log(`${task.id} ${session.language} ${session.i}: not run, the session stopped before it`);
  }
}));
mkdirSync(join(import.meta.dirname, "results"), { recursive: true });
const out = join(import.meta.dirname, "results", `${stamp}-${model.replace(/[^A-Za-z0-9._-]/g, "_")}.json`);
writeFileSync(out, `${JSON.stringify({ provider, model, date: new Date().toISOString(), runs: all }, null, 2)}\n`);
console.log(`written ${out}; node measure/report.ts writes the table`);
