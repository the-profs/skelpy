// The browser's runtime the server of the build in Rust carries (docs/foundation-roadmap.md, step B8),
// crates/skelpy-server/runtime.js: the client of `src/client/` bundled as this build bundles it for `/runtime.js`, so
// a window of either build runs the same code. `bun scripts/runtime.ts` writes it; with `--check`, it writes nothing
// and exits 1 when it is not current.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bundleRuntime } from "../src/serve/http.ts";

export const RUNTIME = join(import.meta.dir, "../crates/skelpy-server/runtime.js");

export async function runtimeText(): Promise<string> {
  return await bundleRuntime();
}

if (import.meta.main) {
  const now = await runtimeText();
  if (process.argv.includes("--check")) {
    const current = readFileSync(RUNTIME, "utf8") === now;
    console.log(current ? "runtime.js is current" : "runtime.js is not current: bun scripts/runtime.ts");
    process.exit(current ? 0 : 1);
  }
  writeFileSync(RUNTIME, now);
  console.log(`wrote ${RUNTIME}, ${now.length} bytes`);
}
