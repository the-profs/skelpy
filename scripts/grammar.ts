// Writes the published grammars from docs/spec/grammar.md: `bun scripts/grammar.ts`. With `--check`, writes nothing
// and exits 1 when one is not what the specification makes. `verdicts` prints, for each file of the programs of the
// conformance suite, its rule, whether the grammar takes it, and its path, for a check by another reader of them.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { buildCore, type Core } from "./lib/grammar/core.ts";
import { Recognizer } from "./lib/grammar/earley.ts";
import { programFiles } from "./lib/grammar/files.ts";
import { toGbnf, toLark } from "./lib/grammar/publish.ts";

const root = join(import.meta.dir, "..");
export const SPEC = join(root, "docs/spec/grammar.md");

export function grammarCore(): Core {
  return buildCore(readFileSync(SPEC, "utf8"));
}

// Each published file, by its path, and what it holds.
export function published(core: Core): Map<string, string> {
  const dir = join(root, "docs/spec/grammar");
  return new Map([
    [join(dir, "skelpy.gbnf"), toGbnf(core, "module")],
    [join(dir, "view.gbnf"), toGbnf(core, "view")],
    [join(dir, "icon.gbnf"), toGbnf(core, "icon")],
    [join(dir, "skelpy.lark"), toLark(core)],
  ]);
}

if (import.meta.main) {
  const core = grammarCore();
  const mode = process.argv[2];
  if (mode === "verdicts") {
    const recognizer = new Recognizer(core);
    for (const { path, entry } of programFiles(join(root, "conformance/cases"))) {
      const ok = recognizer.read(entry, readFileSync(path, "utf8")).ok;
      console.log(`${entry}\t${ok ? "takes" : "refuses"}\t${path}`);
    }
  } else {
    let stale = 0;
    for (const [path, text] of published(core)) {
      let old = "";
      try {
        old = readFileSync(path, "utf8");
      } catch {
        // Written below.
      }
      if (old === text) continue;
      if (mode === "--check") {
        console.error(`${path} is not what docs/spec/grammar.md makes: run bun scripts/grammar.ts`);
        stale++;
      } else writeFileSync(path, text);
    }
    if (stale) process.exit(1);
  }
}
