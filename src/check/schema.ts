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

// What the log says of each record: its version, the migrations that made it, and the fields it has at that
// version. A record whose fields change without a migration would load rows that lack the new fields, which
// every effect that reads one would fail on; so that is refused when the log is opened, with what changed.
export type SchemaHeader = { records: { name: string; version: number; hash: string; fields?: string[] }[] };

function typeText(type: { name: string; arg?: { name: string; arg?: unknown } }): string {
  return type.arg ? `${type.name}[${typeText(type.arg as { name: string })}]` : type.name;
}

export function schemaHeader(prog: Program): SchemaHeader {
  const records = [...prog.records.keys()].sort().map((name) => ({
    name,
    version: prog.version.get(name) ?? 1,
    hash: migrateHash(prog, name),
    fields: prog.records.get(name)!.fields.map((field) => `${field.personal ? "personal " : ""}${field.name}: ${typeText(field.type)}`),
  }));
  return { records };
}

// Each record of the log the program cannot read as it was written, one line each: one it no longer has, at its
// version or later, unless it retired it; or one whose migrations or fields changed at the same version.
export function schemaProblems(prog: Program, prior: SchemaHeader): string[] {
  const header = schemaHeader(prog);
  const problems: string[] = [];
  for (const record of prior.records) {
    if (prog.retired.has(record.name)) continue;
    const current = header.records.find((item) => item.name === record.name);
    if (!current) {
      problems.push(`schema header does not match: missing ${record.name} version ${record.version}: the log holds record ${record.name}, which the program no longer has; declare it, name it with was, or give it up with retired ${record.name}`);
      continue;
    }
    if (current.version < record.version) problems.push(`schema header does not match: missing ${record.name} version ${record.version}: the program has ${record.name} at version ${current.version}`);
    else if (current.version === record.version && !sameMigrations(prog, current.name, record.hash)) problems.push(`schema header does not match: ${record.name}`);
    else if (current.version === record.version && record.fields && record.fields.join("\n") !== current.fields!.join("\n")) {
      const added = current.fields!.filter((field) => !record.fields!.includes(field));
      const removed = record.fields.filter((field) => !current.fields!.includes(field));
      const said = [added.length ? `adds ${added.join(", ")}` : "", removed.length ? `removes ${removed.join(", ")}` : ""].filter(Boolean).join(" and ");
      problems.push(`record ${record.name} ${said || "changes its fields"} without a migration, and the log holds rows of it as they were: write migrate ${record.name} ${record.version} -> ${record.version + 1} { ${record.name} { ... } }`);
    }
  }
  return problems;
}

// The hash of a record's migrations, so a log is not opened by a program whose migrations of it say something else.
// It covers what the steps say and not where they are written. `before` maps a name of the program to the one the
// log knew, so a migration that names a renamed record hashes as it did when the log was written.
export function migrateHash(prog: Program, name: string, before?: Map<string, string>): string {
  const steps = prog.migrates.filter((step) => step.record === name).sort((a, b) => a.from - b.from);
  if (steps.length === 0) return "";
  const text = (value: unknown) => (typeof value === "string" && before?.has(value) ? before.get(value) : value);
  return `2:${hashText(steps.map((step) => JSON.stringify(step.body, (key, value) => (key === "span" || key === "at" ? undefined : typeof value === "bigint" ? value.toString() : text(value)))).join("\n"))}`;
}

// The hash that logs written before 0.4 hold: it also covered the columns of the fields of a record in a step.
export function legacyHash(prog: Program, name: string): string {
  const steps = prog.migrates.filter((step) => step.record === name).sort((a, b) => a.from - b.from);
  if (steps.length === 0) return "";
  return hashText(steps.map((step) => JSON.stringify(step.body, (key, value) => (key === "span" ? undefined : typeof value === "bigint" ? value.toString() : value))).join("\n"));
}

// Whether the migrations of a record are the ones the log was written with. A log written before the hash left out
// where a step is written cannot be checked for a record renamed since, whose steps now name it otherwise: its
// version and fields are still checked.
function sameMigrations(prog: Program, name: string, hash: string): boolean {
  const before = new Map<string, string>();
  for (const [old, now] of prog.renames) if (!before.has(now)) before.set(now, old);
  if (hash === "" || hash.startsWith("2:")) return migrateHash(prog, name) === hash || (before.size > 0 && migrateHash(prog, name, before) === hash);
  if (legacyHash(prog, name) === hash) return true;
  return [...prog.renames.values()].includes(name);
}

export function hashText(text: string): string {
  let hash = 5381;
  for (let i = 0; i < text.length; i++) hash = ((hash << 5) + hash + text.charCodeAt(i)) >>> 0;
  return hash.toString(16);
}
