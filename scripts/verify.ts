// Runs everything that can be run on one machine: the suite, the program tests, the benchmarks, the build the
// release uses, and the checks in a real browser when Playwright is installed. It stops at the first failure, and
// runs on Linux, macOS, and Windows: `bun run verify`. `bun run bench` runs the benchmarks alone.
import { existsSync, mkdtempSync, renameSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join, resolve } from "path";
import { benches, PROGRAMS } from "./lib/checks.ts";

const root = resolve(import.meta.dir, "..");
const step = (what: string) => console.log(`\n== ${what}`);
function run(...cmd: string[]) {
  const proc = Bun.spawnSync([process.execPath, ...cmd], { cwd: root, stdout: "inherit", stderr: "inherit" });
  // A failure is thrown, not an exit, so what was put away is put back before verify ends.
  if (proc.exitCode !== 0) throw new Error(`bun ${cmd.join(" ")} failed`);
}

if (process.argv[2] === "bench") {
  for (const bench of benches(root)) {
    step(bench);
    run(bench);
  }
  process.exit(0);
}

step(`bun ${Bun.version}`);
step("interpreter suite");
run("test");
step("program tests");
// The folders that hold programs; conformance/cases holds programs that are wrong on purpose.
for (const folder of PROGRAMS) run("src/serve/cli.ts", "test", folder);
step("benchmarks");
for (const bench of benches(root)) run(bench);
step("release build");
// The release script replaces dist/ and release/, so what was there is put away first and put back after.
const kept = mkdtempSync(join(tmpdir(), "skelpy-verify-"));
const away = ["dist", "release"].filter((dir) => existsSync(join(root, dir)));
for (const dir of away) renameSync(join(root, dir), join(kept, dir));
try {
  run("scripts/release.ts", "--host");
} finally {
  for (const dir of ["dist", "release"]) rmSync(join(root, dir), { recursive: true, force: true });
  for (const dir of away) renameSync(join(kept, dir), join(root, dir));
  rmSync(kept, { recursive: true, force: true });
}

// The checks in a browser run on Node, with the Playwright of scripts/package.json.
if (existsSync(join(root, "scripts/node_modules/playwright"))) {
  step("browser");
  const proc = Bun.spawnSync(["node", "scripts/browsers.ts"], { cwd: root, stdout: "inherit", stderr: "inherit" });
  if (proc.exitCode !== 0) throw new Error("node scripts/browsers.ts failed");
} else {
  step("browser: skipped, Playwright is not installed (npm ci --prefix scripts, then scripts/node_modules/.bin/playwright install)");
}
console.log("\nall checks passed");
