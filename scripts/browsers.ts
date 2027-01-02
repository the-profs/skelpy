// Every check that drives a real browser (scripts/lib/checks.ts finds them), one after another, against the command
// `SKELPY_BIN` names, or the one `cargo build --release -p skelpy` built: what CI runs in each engine. A check that
// starts the server of a program runs on `skelpy dev` and then on the server `skelpy build` makes of the program
// (scripts/lib/dev.ts, `built`), whose page is the compiled one where every screen of the program is compiled. It
// exits with 1 when any of them failed.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { browserChecks } from "./lib/checks.ts";

const root = join(import.meta.dirname, "..");
const checks = browserChecks(root);
// What only `skelpy dev` does is checked on it alone: a program that changes as it is written.
const ofDev = ["scripts/live.ts"];
const served = checks.filter((check) => /\bstartServer\b/.test(readFileSync(join(root, check), "utf8")) && !ofDev.includes(check));

const failed: string[] = [];
const run = (check: string, env: NodeJS.ProcessEnv, said: string) => {
  console.log(`\n== ${said}`);
  if (spawnSync(process.execPath, [join(root, check)], { stdio: "inherit", env }).status !== 0) failed.push(said);
};
for (const check of checks) run(check, { ...process.env, SKELPY_SERVES: "dev" }, check);
for (const check of served) run(check, { ...process.env, SKELPY_SERVES: "built" }, `${check}, on the built server`);
const all = checks.length + served.length;
console.log(failed.length ? `\n${failed.length} failed: ${failed.join(", ")}` : `\nall ${all} passed`);
process.exit(failed.length ? 1 : 0);
