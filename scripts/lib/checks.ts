// Each check in a real browser, found in the folders and not listed by hand, so one that is added runs where the
// others run: `node scripts/browsers.ts`, in CI in each engine, and the test that holds CI to it
// (crates/skelpy/tests/alignment.rs).
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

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
