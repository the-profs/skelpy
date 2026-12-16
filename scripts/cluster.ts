// What `skelpy test --simulate --nodes` of the TypeScript build does with the tests of the programs of the conformance
// suite, written to conformance/spec/cluster.jsonl, which the simulated network of another build is held to
// (docs/foundation-roadmap.md, step B6): each test of each program that compiles, run on two and on three nodes with
// the first seeds, each line one run: why it broke, or null, how many steps the network took, and the start of the
// SHA-256 of the steps, which `bun scripts/cluster.ts --show <file>` prints whole for the runs of that program.
// `bun scripts/cluster.ts` writes it; with `--check`, it writes nothing and exits 1 when it is not current.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { Program } from "../src/check/program.ts";
import { resolveProgram } from "../src/package/package.ts";
import { placeOf } from "../src/check/place.ts";
import { clusterRun } from "../src/runtime/simulate.ts";
import { programs } from "./eval.ts";

const root = join(import.meta.dir, "..");
export const CLUSTER = join(root, "conformance/spec/cluster.jsonl");
const CASES = join(root, "conformance/cases");
// The clusters each test is run on, and the seeds of each.
const NODES = [2, 3];
const SEEDS = [1, 2, 3];

export function clusterRecord(showing = ""): string {
  // What the worlds say in the server's log is not the record's, and not printed.
  const say = console.error;
  console.error = () => {};
  const lines: string[] = [];
  try {
    for (const file of programs().filter((file) => !showing || file === showing)) {
      const path = join(CASES, file);
      let prog: Program;
      try {
        prog = resolveProgram(readFileSync(path, "utf8"), dirname(path), basename(path));
      } catch {
        continue;
      }
      if (!prog.tests.length || placeOf(prog).problems.length) continue;
      for (const test of prog.tests) {
        for (const nodes of NODES) {
          for (const seed of SEEDS) {
            const run = clusterRun(prog, test, seed, nodes);
            if (showing) {
              lines.push(`${test.name}, ${nodes} nodes, seed ${seed}: ${run.reason ?? "held"}`, ...run.trace.map((step) => `  ${step}`));
              continue;
            }
            const steps = createHash("sha256").update(run.trace.join("\n")).digest("hex").slice(0, 24);
            lines.push(JSON.stringify({ file, test: test.name, nodes, seed, broken: run.reason, steps: run.trace.length, trace: steps }));
          }
        }
      }
    }
  } finally {
    console.error = say;
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  const show = process.argv.indexOf("--show");
  if (show >= 0) {
    process.stdout.write(clusterRecord(process.argv[show + 1] ?? ""));
  } else {
    const text = clusterRecord();
    if (process.argv.includes("--check")) {
      if (readFileSync(CLUSTER, "utf8") !== text) {
        console.log(`${CLUSTER} is not what the runtime gives: run bun scripts/cluster.ts`);
        process.exit(1);
      }
    } else writeFileSync(CLUSTER, text);
  }
}
