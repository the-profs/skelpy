// Every check that drives a real browser (scripts/lib/checks.ts finds them), one after another, against the build
// `SKELPY_BIN` names, or the first build when it names none: what CI runs in each engine, for each build. It exits with
// 1 when any of them failed.
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { browserChecks } from "./lib/checks.ts";

const root = join(import.meta.dirname, "..");
const checks = browserChecks(root);

const failed: string[] = [];
for (const check of checks) {
  console.log(`\n== ${check}`);
  const run = spawnSync(process.execPath, [join(root, check)], { stdio: "inherit", env: process.env });
  if (run.status !== 0) failed.push(check);
}
console.log(failed.length ? `\n${failed.length} failed: ${failed.join(", ")}` : `\nall ${checks.length} passed`);
process.exit(failed.length ? 1 : 0);
