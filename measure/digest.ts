// What the runs of a measure did, as text for a log that is read where the folders of the runs cannot be: each tool
// a model called and the start of what it answered, the kinds of the mistakes, and the files it wrote at the end.
//
//   node measure/digest.ts [measure/work/<stamp>]
//
// Without a folder, the last one under measure/work/.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import type { Message } from "./agent.ts";

const WIDTH = 600;

const work = join(import.meta.dirname, "work");
const stamp = process.argv[2] ?? (existsSync(work) ? readdirSync(work).sort().at(-1) : undefined);
if (!stamp) {
  console.log("no run under measure/work/");
  process.exit(0);
}
// A folder that is there, as a path on any system, or the name of a measure under measure/work/.
const root = existsSync(stamp) ? stamp : join(work, stamp);

const short = (text: string) => (text.length > WIDTH ? `${text.slice(0, WIDTH)} [... ${text.length - WIDTH} more]` : text);

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (name === "node_modules" || name.startsWith(".")) return [];
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

for (const name of readdirSync(root).filter((item) => item.endsWith(".transcript.json")).sort()) {
  const run = name.replace(/\.transcript\.json$/, "");
  const { messages } = JSON.parse(readFileSync(join(root, name), "utf8")) as { messages: Message[] };
  console.log(`\n==== ${run}`);
  const answers = new Map<string, { content: string; is_error?: boolean }>();
  for (const message of messages) for (const block of message.content) if (block.type === "tool_result") answers.set(block.tool_use_id, block);
  let turn = 0;
  for (const message of messages) {
    if (message.role !== "assistant") continue;
    turn++;
    for (const block of message.content) {
      if (block.type === "text" && block.text.trim()) console.log(`[${turn}] says: ${short(block.text.trim())}`);
      if (block.type !== "tool_use") continue;
      const input = { ...block.input };
      if (typeof input.text === "string") input.text = `<${input.text.length} chars>`;
      const answer = answers.get(block.id);
      console.log(`[${turn}] ${block.name} ${JSON.stringify(input)}${answer?.is_error ? " -> ERROR" : " ->"} ${short(answer?.content ?? "(no answer)")}`);
    }
  }
  const dir = join(root, run);
  if (!existsSync(dir)) continue;
  for (const file of files(dir)) {
    console.log(`\n---- ${relative(root, file)}`);
    console.log(readFileSync(file, "utf8"));
  }
}

const results = join(import.meta.dirname, "results");
if (existsSync(results)) {
  for (const name of readdirSync(results).sort()) {
    const { runs } = JSON.parse(readFileSync(join(results, name), "utf8")) as { runs: { task: string; language: string; kinds?: Record<string, number> }[] };
    for (const run of runs) if (run.kinds && Object.keys(run.kinds).length) console.log(`kinds ${run.task} ${run.language}: ${JSON.stringify(run.kinds)}`);
  }
}
