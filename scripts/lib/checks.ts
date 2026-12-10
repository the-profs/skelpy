// What this repository runs to check itself, found in its folders and not listed by hand, so a bench or a check in a
// browser that is added runs where the others run: `bun run verify`, `bun run bench`, and the test that holds CI to
// the same list (test/alignment.test.ts).
import { existsSync, readdirSync, readFileSync, statSync } from "fs";
import { join } from "path";

// Each bench: a file of `bench/` but `program.ts`, the program a bench measures.
export function benches(root: string): string[] {
  return readdirSync(join(root, "bench"))
    .filter((name) => name.endsWith(".ts") && name !== "program.ts")
    .sort()
    .map((name) => `bench/${name}`);
}

// Each check in a real browser: a script of `scripts/` that opens one, and the `browser.ts` of each project.
export function browserChecks(root: string): string[] {
  const scripts = readdirSync(join(root, "scripts"))
    .filter((name) => name.endsWith(".ts") && /\bloadBrowser\b/.test(readFileSync(join(root, "scripts", name), "utf8")))
    .map((name) => `scripts/${name}`);
  const projects = readdirSync(join(root, "projects"))
    .filter((name) => statSync(join(root, "projects", name)).isDirectory() && existsSync(join(root, "projects", name, "browser.ts")))
    .map((name) => `projects/${name}/browser.ts`);
  return [...scripts.sort(), ...projects.sort()];
}
