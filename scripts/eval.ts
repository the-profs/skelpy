// What the evaluator of the TypeScript build gives of the programs of the conformance suite, written to
// conformance/spec/eval.jsonl, which the virtual machine of another build is held to (docs/foundation-roadmap.md,
// step B4): of each program that compiles, the value each shared starts with, and each pure called on arguments made
// at random from the kinds of its parameters, with a seed, as a server calls it: with the shared state and its
// arguments, and the start as a server works it out, with the pures and the versions of the records. A value is written as its bytes (docs/spec/values.md), in hex, and a call that stops as what it says.
// `bun scripts/eval.ts` writes it; with `--check`, it writes nothing and exits 1 when it is not current.
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join, relative } from "node:path";
import { Glob } from "bun";
import type { Program } from "../src/check/program.ts";
import { evalExpr, type Env, type EvalHooks } from "../src/eval/eval.ts";
import { entryOf, resolveProgram } from "../src/package/package.ts";
import type { SType } from "../src/syntax/expr.ts";
import { encode } from "../src/value/codec.ts";
import { hexOf, NONE, rec, vbool, vint, vtext, type Value } from "../src/value/value.ts";

const root = join(import.meta.dir, "..");
export const EVAL = join(root, "conformance/spec/eval.jsonl");
const CASES = join(root, "conformance/cases");
// How many times each pure is called, each on arguments of its own.
const CALLS = 10;
// How deep pures may call each other, as a server allows.
const DEPTH = 32;

// The numbers drawn from: small ones, and the ends of what 64 bits hold.
const INTS = [0n, 1n, -1n, 2n, 3n, 7n, 10n, 42n, 100n, -100n, 1_000_000n, 9_223_372_036_854_775_807n, -9_223_372_036_854_775_808n];
const CENTS = [0n, 1n, 99n, 150n, -250n, 100_000n, 9_223_372_036_854_775_807n];
const TEXTS = ["", "a", "abc", "  padded  ", "Ünïcödé", "ß", "😀 smile", "42", "-7", "Mixed Case", "a".repeat(2100)];

// A generator of 32 bits from a seed (mulberry32), so the record is the same each time it is written.
export function random(seed: number): (below: number) => number {
  let state = seed >>> 0;
  return (below: number): number => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return (((t ^ (t >>> 14)) >>> 0) % below);
  };
}

// Four identities, so that a key a call is given is often a row's.
export const IDS: Value[] = [1, 2, 3, 4].map((n) => ({ t: "id", b: Uint8Array.from({ length: 16 }, (_, i) => (i === 15 ? n : i === 0 ? 0x5e : 0)) }));

// A value of a kind, or null for a kind this record does not make; an identity is one of `ids`.
export function valueOf(prog: Program, type: SType, draw: (below: number) => number, depth = 0, ids: Value[] = IDS): Value | null {
  if (depth > 4) return null;
  switch (type.name) {
    case "Int":
      return vint(INTS[draw(INTS.length)]!);
    case "Text":
      return vtext(TEXTS[draw(TEXTS.length)]!);
    case "Bool":
      return vbool(draw(2) === 0);
    case "Id":
      return ids[draw(ids.length)]!;
    case "Money":
      return type.arg ? { t: "money", cents: CENTS[draw(CENTS.length)]!, cur: type.arg.name.toUpperCase() } : null;
    case "Option": {
      if (!type.arg) return null;
      if (draw(3) === 0) return NONE;
      const inner = valueOf(prog, type.arg, draw, depth + 1, ids);
      return inner && { t: "some", v: inner };
    }
    case "List": {
      if (!type.arg) return null;
      const xs: Value[] = [];
      for (let n = draw(5); n > 0; n--) {
        const item = valueOf(prog, type.arg, draw, depth + 1, ids);
        if (!item) return null;
        xs.push(item);
      }
      return { t: "list", xs };
    }
  }
  const record = prog.records.get(type.name);
  if (record) {
    const fields: Record<string, Value> = {};
    for (const field of record.fields) {
      const value = valueOf(prog, field.type, draw, depth + 1, ids);
      if (!value) return null;
      fields[field.name] = field.personal ? { t: "personal", subject: ids[draw(ids.length)]!, v: value } : value;
    }
    return { ...rec(fields), type: type.name, ver: prog.version.get(type.name) ?? 1 };
  }
  const kind = prog.enums.get(type.name);
  if (kind && kind.tags.length > 0) return { t: "tag", name: kind.tags[draw(kind.tags.length)]! };
  return null;
}

export const bytes = (value: Value) => hexOf(encode(value));

function outcome(run: () => Value): { value: string } | { error: string } {
  try {
    return { value: bytes(run()) };
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) };
  }
}

// What a server evaluates with: the versions of the records, and the pures, each seeing its arguments and the shared
// state, and the pures it calls the same.
function hooksOf(prog: Program, shared: Env): EvalHooks {
  let depth = 0;
  const hooks: EvalHooks = {
    versions: prog.version,
    pure: (name, args) => {
      const pure = prog.pures.get(name);
      if (!pure) return undefined;
      if (depth >= DEPTH) throw new Error(`${name} calls pures too deep`);
      const env: Env = new Map(shared);
      pure.params.forEach((param, index) => env.set(param.name, args[index] ?? NONE));
      depth++;
      try {
        return evalExpr(pure.body, env, hooks);
      } finally {
        depth--;
      }
    },
  };
  return hooks;
}

// Each program a step of a case runs, by its file from the folder of the cases: a file a command is given, or the
// `app.sky` of a folder a server is started in.
export function programs(): string[] {
  const found = new Set<string>();
  for (const name of new Glob("**/case.toml").scanSync(CASES)) {
    const dir = dirname(name.replaceAll("\\", "/"));
    for (const [, words] of readFileSync(join(CASES, name), "utf8").matchAll(/^(?:run|serve) = (\[.*\])$/gm)) {
      for (const word of JSON.parse(words!) as string[]) {
        const at = join(CASES, dir, word);
        // A folder is its program's, as its sky.json names it, or its app.sky.
        let entry: string | null = word.endsWith(".sky") ? at : null;
        if (!entry && !word.startsWith("-") && existsSync(join(at, "sky.json"))) {
          try {
            entry = entryOf(at);
          } catch {
            // A folder whose sky.json names no program is not one.
          }
        } else if (!entry && !word.startsWith("-") && existsSync(at) && statSync(at).isDirectory()) entry = join(at, "app.sky");
        if (entry && existsSync(entry) && statSync(entry).isFile()) found.add(relative(CASES, entry).replaceAll("\\", "/"));
      }
    }
  }
  return [...found].sort();
}

export function evalRecord(): string {
  const lines: string[] = [];
  for (const file of programs()) {
    const path = join(CASES, file);
    let prog: Program;
    try {
      prog = resolveProgram(readFileSync(path, "utf8"), dirname(path), basename(path));
    } catch {
      continue;
    }
    const shared: Env = new Map();
    const hooks = hooksOf(prog, shared);
    for (const item of prog.shared.values()) {
      // A start that stops leaves its name out of what the pures see.
      const start = outcome(() => {
        const value = evalExpr(item.init, new Map(), hooks);
        shared.set(item.name, value);
        return value;
      });
      lines.push(JSON.stringify({ file, shared: item.name, ...start }));
    }
    let seed = 0;
    for (const ch of file) seed = (Math.imul(seed, 31) + ch.charCodeAt(0)) >>> 0;
    for (const pure of prog.pures.values()) {
      const draw = random(seed ^ pure.span.line);
      for (let n = 0; n < CALLS; n++) {
        // The first call is given the first of each kind's values, zero and the empty ones, and the second the last,
        // the ends of 64 bits and the longest text, so the edges are reached whatever the seed draws.
        const pick = n === 0 ? () => 0 : n === 1 ? (below: number) => below - 1 : draw;
        const args = pure.params.map((param) => valueOf(prog, param.type, pick));
        if (args.some((arg) => arg === null)) break;
        lines.push(JSON.stringify({ file, pure: pure.name, args: (args as Value[]).map(bytes), ...outcome(() => hooks.pure!(pure.name, args as Value[], new Map())!) }));
      }
    }
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  const text = evalRecord();
  if (process.argv[2] === "--check") {
    let old = "";
    try {
      old = readFileSync(EVAL, "utf8");
    } catch {
      // Said below.
    }
    if (old !== text) {
      console.error(`${EVAL} is not what the evaluator gives: run bun scripts/eval.ts`);
      process.exit(1);
    }
  } else writeFileSync(EVAL, text);
}
