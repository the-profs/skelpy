// What the TypeScript build says a log holds of each record of each program of the conformance suite, written to
// conformance/spec/schema.jsonl, which the build in Rust is held to (docs/foundation-roadmap.md, step B6): its version,
// the hash of its migrations as a log writes it, the hash a log written before 0.4 holds, the hash under the names the
// program's renames had, and its fields as the header says them. A log is opened by a program only when these agree.
// `bun scripts/schema.ts` writes it; with `--check`, it writes nothing and exits 1 when it is not current.
import { readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { Program } from "../src/check/program.ts";
import { legacyHash, migrateHash, schemaHeader } from "../src/check/schema.ts";
import { resolveProgram } from "../src/package/package.ts";
import { programs } from "./eval.ts";

const root = join(import.meta.dir, "..");
export const SCHEMA = join(root, "conformance/spec/schema.jsonl");
const CASES = join(root, "conformance/cases");

export function schemaRecord(): string {
  const lines: string[] = [];
  for (const file of programs()) {
    const path = join(CASES, file);
    let prog: Program;
    try {
      prog = resolveProgram(readFileSync(path, "utf8"), dirname(path), basename(path));
    } catch {
      continue;
    }
    if (prog.records.size === 0) continue;
    const before = new Map<string, string>();
    for (const [old, now] of prog.renames) if (!before.has(now)) before.set(now, old);
    const records = schemaHeader(prog).records.map((record) => ({
      ...record,
      legacy: legacyHash(prog, record.name),
      ...(before.size > 0 ? { renamed: migrateHash(prog, record.name, before) } : {}),
    }));
    lines.push(JSON.stringify({ file, records }));
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  const text = schemaRecord();
  if (process.argv[2] === "--check") {
    const written = readFileSync(SCHEMA, "utf8").replaceAll("\r\n", "\n");
    process.exit(written === text ? 0 : 1);
  }
  writeFileSync(SCHEMA, text);
}
