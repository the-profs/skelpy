// What the parser of the TypeScript build reads in each file of the programs of the conformance suite, and in texts
// the grammar writes at random, written to conformance/spec/syntax.jsonl, which a parser of another build is held to
// (docs/foundation-roadmap.md, step B2): of each text, its items, each by its kind, its name, its place, and the
// expressions that stand alone written back, or its mistake, with its place, its help, and how many mistakes it is.
// `bun scripts/syntax.ts` writes it; with `--check`, it writes nothing and exits 1 when it is not current.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { hashText } from "../src/check/schema.ts";
import { CompileError } from "../src/errors/errors.ts";
import type { SExpr } from "../src/syntax/expr.ts";
import { parse, type Item } from "../src/syntax/parser.ts";
import { showExpr } from "../src/syntax/show.ts";
import { parseIcon, parseView } from "../src/syntax/view.ts";
import { programFiles, type Entry } from "./lib/grammar/files.ts";
import { Sampler } from "./lib/grammar/sample.ts";
import { grammarCore } from "./grammar.ts";

const root = join(import.meta.dir, "..");
export const SYNTAX = join(root, "conformance/spec/syntax.jsonl");

// An expression as this build writes it as JSON, without where it is but with where its parts are, hashed as a log
// before 0.4 hashed the steps of a migration: what the build in Rust writes of it is held to this.
function written(e: SExpr): string {
  return hashText(JSON.stringify(e, (key, value) => (key === "span" ? undefined : typeof value === "bigint" ? value.toString() : value)));
}

// An item as the record says it: its kind, its name, its place, and its expression when it stands alone, shown and
// written as JSON.
function sketch(item: Item): unknown {
  const named = item as { name?: string; module?: string; package?: string; record?: string; exported?: boolean };
  const alone = item.k === "shared" ? item.init : item.k === "pure" ? item.body : item.k === "invariant" ? item.expr : item.k === "migrate" ? item.body : undefined;
  return { kind: item.k, name: named.name ?? named.module ?? named.package ?? named.record ?? "", at: `${item.span.line}:${item.span.col}`, ...(alone ? { shown: showExpr(alone), json: written(alone) } : {}), ...(named.exported ? { exported: true } : {}) };
}

function verdict(entry: Entry, text: string, file: string): unknown {
  try {
    const items = entry === "module" ? parse(text, file) : entry === "view" ? parseView(text, file) : [parseIcon(text, file)];
    return { items: items.map(sketch) };
  } catch (err) {
    if (!(err instanceof CompileError)) throw err;
    const all = "all" in err ? (err.all as CompileError[]).length : 1;
    return { mistake: { reason: err.reason, at: `${err.span.line}:${err.span.col}`, ...(err.help ? { help: err.help } : {}), count: all } };
  }
}

export function syntaxRecord(): string {
  const lines: string[] = [];
  for (const { path, name, entry } of programFiles(join(root, "conformance/cases"))) {
    lines.push(JSON.stringify({ file: name, entry, ...(verdict(entry, readFileSync(path, "utf8"), name) as object) }));
  }
  // The texts the grammar writes at random, as test/grammar.test.ts gives them to the parser.
  const core = grammarCore();
  for (const [entry, file] of [["module", "s.sky"], ["view", "Sample.skyview"], ["icon", "icons/Sample.svg"]] as const) {
    const sampler = new Sampler(core, 20261215);
    for (let i = 0; i < 300; i++) {
      const text = sampler.sample(entry);
      lines.push(JSON.stringify({ file, entry, text, ...(verdict(entry, text, file) as object) }));
    }
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  const text = syntaxRecord();
  if (process.argv[2] === "--check") {
    let old = "";
    try {
      old = readFileSync(SYNTAX, "utf8");
    } catch {
      // Said below.
    }
    if (old !== text) {
      console.error(`${SYNTAX} is not what the parser reads: run bun scripts/syntax.ts`);
      process.exit(1);
    }
  } else writeFileSync(SYNTAX, text);
}
