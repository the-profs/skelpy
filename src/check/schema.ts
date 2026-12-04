import { fail } from "../errors/errors.ts";
import type { Item } from "../syntax/parser.ts";
import type { Program } from "./program.ts";

export function checkMigrates(prog: Program) {
  const byRecord = new Map<string, Array<Item & { k: "migrate" }>>();
  for (const step of prog.migrates) {
    const list = byRecord.get(step.record) ?? [];
    list.push(step);
    byRecord.set(step.record, list);
  }
  for (const record of prog.records.values()) prog.version.set(record.name, 1);
  for (const [name, steps] of byRecord) {
    if (!prog.records.has(name)) fail(steps[0]!.span, `unknown record ${name}`);
    steps.sort((a, b) => a.from - b.from);
    let expect = 1;
    for (const step of steps) {
      if (step.from !== expect || step.to !== step.from + 1) fail(step.span, `migrate ${name} must step from ${expect} to ${expect + 1}`);
      expect = step.to;
    }
    prog.version.set(name, expect);
  }
}

export type SchemaHeader = { records: { name: string; version: number; hash: string }[] };

export function schemaHeader(prog: Program): SchemaHeader {
  const records = [...prog.records.keys()].sort().map((name) => ({
    name,
    version: prog.version.get(name) ?? 1,
    hash: migrateHash(prog, name),
  }));
  return { records };
}

export function assertSchema(prog: Program, prior: SchemaHeader) {
  const header = schemaHeader(prog);
  for (const record of prior.records) {
    const current = header.records.find((item) => item.name === record.name);
    if (!current || current.version < record.version) throw new Error(`schema header does not match: missing ${record.name} version ${record.version}`);
    if (current.version === record.version && current.hash !== record.hash) throw new Error(`schema header does not match: ${record.name}`);
  }
}

function migrateHash(prog: Program, name: string): string {
  const steps = prog.migrates.filter((step) => step.record === name).sort((a, b) => a.from - b.from);
  if (steps.length === 0) return "";
  return hashText(steps.map((step) => JSON.stringify(step.body, (key, value) => (key === "span" ? undefined : typeof value === "bigint" ? value.toString() : value))).join("\n"));
}

function hashText(text: string): string {
  let hash = 5381;
  for (let i = 0; i < text.length; i++) hash = ((hash << 5) + hash + text.charCodeAt(i)) >>> 0;
  return hash.toString(16);
}
